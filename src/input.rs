use crate::input_gnome as gnome;
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

// Input injection backends.
// - xdotool (XTEST): default on X11, exact pixel coordinates, keysym
//   remapping for any unicode character.
// - gnome (Shell extension, input_gnome.rs): default under GNOME
//   Wayland, exact positions and the user's keyboard layout.
// - ydotool (uinput, kernel level): other Wayland desktops, when the
//   daemon socket exists. Types as on a US keyboard, and reaches a
//   point through the top-left corner (opens GNOME's hot corner).
// DESKTOP_OBSERVE_INPUT=xdotool|gnome|ydotool forces one.

fn run_xdotool(args: &[&str]) -> bool {
    Command::new("xdotool")
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn ydotool_up() -> bool {
    if let Ok(p) = std::env::var("YDOTOOL_SOCKET") {
        return std::path::Path::new(&p).exists();
    }
    if let Ok(x) = std::env::var("XDG_RUNTIME_DIR") {
        if std::path::Path::new(&format!("{x}/.ydotool_socket")).exists() {
            return true;
        }
    }
    std::path::Path::new("/tmp/.ydotool_socket").exists()
}

pub fn backend_name() -> &'static str {
    match std::env::var("DESKTOP_OBSERVE_INPUT").unwrap_or_default().as_str() {
        "gnome" => "gnome",
        "ydotool" => "ydotool",
        "xdotool" => "xdotool",
        _ if crate::detect::is_x11() => "xdotool",
        _ if gnome::available() => "gnome",
        _ if ydotool_up() => "ydotool",
        _ => "xdotool",
    }
}

fn use_gnome() -> bool {
    backend_name() == "gnome"
}

fn use_ydotool() -> bool {
    backend_name() == "ydotool"
}

fn run_ydo(args: &[&str]) -> bool {
    Command::new("ydotool")
        .args(args)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn btn_code(button: i32) -> i32 {
    match button {
        2 => 0x02,
        3 => 0x01,
        _ => 0x00,
    }
}

pub fn move_pointer(x: i32, y: i32) {
    if use_gnome() {
        gnome::move_pointer(x, y);
        return;
    }
    if use_ydotool() {
        let (xs, ys) = (x.to_string(), y.to_string());
        run_ydo(&["mousemove", "-a", "-x", &xs, "-y", &ys]);
    } else {
        run_xdotool(&["mousemove", "--sync", &x.to_string(), &y.to_string()]);
    }
}

// Two single clicks on the same spot inside the double-click time
// would be read as one double click by the toolkit (galculator "5","5"
// gave "5"). Single clicks are spaced out past that window.
static LAST_CLICK: std::sync::Mutex<Option<(std::time::Instant, i32, i32, i32)>> = std::sync::Mutex::new(None);
const DOUBLE_CLICK_MS: u128 = 500;

fn space_out_click(x: i32, y: i32, button: i32, count: i32) {
    if let Ok(mut g) = LAST_CLICK.lock() {
        if count == 1 {
            if let Some((t, lx, ly, lb)) = *g {
                let el = t.elapsed().as_millis();
                if lb == button && (lx - x).abs() <= 4 && (ly - y).abs() <= 4 && el < DOUBLE_CLICK_MS {
                    sleep(Duration::from_millis((DOUBLE_CLICK_MS - el) as u64 + 20));
                }
            }
        }
        *g = Some((std::time::Instant::now() + Duration::from_millis(0), x, y, button));
    }
}

fn note_click_done(x: i32, y: i32, button: i32) {
    if let Ok(mut g) = LAST_CLICK.lock() {
        *g = Some((std::time::Instant::now(), x, y, button));
    }
}

// count = 2 for a double click, 3 for triple (select a line).
pub fn click_at(x: i32, y: i32, button: i32, count: i32) {
    let count = count.clamp(1, 5);
    space_out_click(x, y, button, count);
    click_now(x, y, button, count);
    note_click_done(x, y, button);
}

fn click_now(x: i32, y: i32, button: i32, count: i32) {
    crate::marker::hide_for_input();
    if use_gnome() {
        gnome::click(x, y, button, count);
        return;
    }
    if use_ydotool() {
        move_pointer(x, y);
        let hex = format!("{:#x}", 0xC0 | btn_code(button));
        for i in 0..count {
            if i > 0 {
                sleep(Duration::from_millis(60));
            }
            run_ydo(&["click", &hex]);
        }
    } else {
        let bs = button.to_string();
        let cs = count.to_string();
        // Approach from one pixel away: a real motion event makes the
        // widget see the pointer enter (GTK buttons ignore a release
        // when they missed the Enter, e.g. second click on the same
        // spot after a window was mapped or raised over it).
        run_xdotool(&["mousemove", "--sync", &(x + 1).to_string(), &(y + 1).to_string()]);
        sleep(Duration::from_millis(15));
        run_xdotool(&["mousemove", "--sync", &x.to_string(), &y.to_string()]);
        sleep(Duration::from_millis(40));
        run_xdotool(&["click", "--repeat", &cs, "--delay", "80", &bs]);
    }
}

pub fn long_press_at(x: i32, y: i32, button: i32, ms: u64) {
    crate::marker::hide_for_input();
    if use_gnome() {
        gnome::long_press(x, y, button, ms);
        return;
    }
    if use_ydotool() {
        move_pointer(x, y);
        let (down, up) = (
            format!("{:#x}", 0x40 | btn_code(button)),
            format!("{:#x}", 0x80 | btn_code(button)),
        );
        run_ydo(&["click", &down]);
        sleep(Duration::from_millis(ms));
        run_ydo(&["click", &up]);
    } else {
        let bs = button.to_string();
        run_xdotool(&["mousemove", "--sync", &x.to_string(), &y.to_string(), "mousedown", &bs]);
        sleep(Duration::from_millis(ms));
        run_xdotool(&["mouseup", &bs]);
    }
}

// Press, move in small steps (toolkits need real motion events past
// their drag threshold), hover on the drop target, release.
// modifiers: keys held during the drag ("ctrl" copies in file managers).
pub fn drag_at(x1: i32, y1: i32, x2: i32, y2: i32, button: i32, steps: i32, hold_ms: u64, modifiers: &[String]) {
    crate::marker::hide_for_input();
    let steps = if steps > 0 {
        steps.clamp(2, 200)
    } else {
        ((x2 - x1).abs().max((y2 - y1).abs()) / 20).clamp(8, 60)
    };
    if use_gnome() {
        for m in modifiers {
            key_down(m);
        }
        gnome::drag((x1, y1), (x2, y2), button, steps, hold_ms);
        for m in modifiers.iter().rev() {
            key_up(m);
        }
        return;
    }
    if use_ydotool() {
        move_pointer(x1, y1);
        let (down, up) = (
            format!("{:#x}", 0x40 | btn_code(button)),
            format!("{:#x}", 0x80 | btn_code(button)),
        );
        run_ydo(&["click", &down]);
        sleep(Duration::from_millis(hold_ms));
        for i in 1..=steps {
            let x = x1 + (x2 - x1) * i / steps;
            let y = y1 + (y2 - y1) * i / steps;
            move_pointer(x, y);
            sleep(Duration::from_millis(25));
        }
        sleep(Duration::from_millis(250));
        run_ydo(&["click", &up]);
        return;
    }
    let bs = button.to_string();
    for m in modifiers {
        run_xdotool(&["keydown", m]);
    }
    run_xdotool(&["mousemove", "--sync", &x1.to_string(), &y1.to_string()]);
    sleep(Duration::from_millis(60));
    run_xdotool(&["mousedown", &bs]);
    sleep(Duration::from_millis(hold_ms));
    for i in 1..=steps {
        let x = x1 + (x2 - x1) * i / steps;
        let y = y1 + (y2 - y1) * i / steps;
        run_xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
        sleep(Duration::from_millis(20));
    }
    // Wiggle on the target so the drop site registers the hover.
    run_xdotool(&["mousemove", &(x2 + 1).to_string(), &y2.to_string()]);
    sleep(Duration::from_millis(150));
    run_xdotool(&["mousemove", &x2.to_string(), &y2.to_string()]);
    sleep(Duration::from_millis(300));
    run_xdotool(&["mouseup", &bs]);
    for m in modifiers.iter().rev() {
        run_xdotool(&["keyup", m]);
    }
}

// direction: up/down/left/right; amount = wheel notches.
pub fn scroll_at(x: Option<(i32, i32)>, direction: &str, amount: i32) -> bool {
    crate::marker::hide_for_input();
    let amount = amount.clamp(1, 50);
    if use_gnome() {
        return gnome::scroll(x, direction, amount);
    }
    if use_ydotool() {
        if let Some((x, y)) = x {
            move_pointer(x, y);
        }
        let (dx, dy) = match direction {
            "up" => (0, amount),
            "down" => (0, -amount),
            "left" => (-amount, 0),
            "right" => (amount, 0),
            _ => return false,
        };
        let (dxs, dys) = (dx.to_string(), dy.to_string());
        return run_ydo(&["mousemove", "-w", "-x", &dxs, "-y", &dys]);
    }
    let btn = match direction {
        "up" => "4",
        "down" => "5",
        "left" => "6",
        "right" => "7",
        _ => return false,
    };
    if let Some((x, y)) = x {
        run_xdotool(&["mousemove", "--sync", &x.to_string(), &y.to_string()]);
    }
    run_xdotool(&["click", "--repeat", &amount.to_string(), "--delay", "30", btn])
}

pub fn type_text(text: &str, delay_ms: u64) {
    if use_gnome() {
        gnome::type_text(text);
        return;
    }
    if use_ydotool() {
        let d = delay_ms.to_string();
        run_ydo(&["type", "--key-delay", &d, text]);
    } else {
        // X11: native XTEST typing (exact unicode, see x11_type.rs).
        if crate::detect::is_x11() && crate::x11_type::type_text(text, delay_ms) {
            return;
        }
        // Newlines through xdotool type are flaky across toolkits:
        // send them as Return keys.
        let d = delay_ms.to_string();
        let mut first = true;
        for line in text.split('\n') {
            if !first {
                run_xdotool(&["key", "--clearmodifiers", "Return"]);
            }
            first = false;
            if !line.is_empty() {
                run_xdotool(&["type", "--clearmodifiers", "--delay", &d, "--", line]);
            }
        }
    }
}

// Translate an xdotool-style key spec ("ctrl+x", "Return", "Super_L")
// to Linux input keycodes for ydotool. Unknown names return None.
fn key_codes(spec: &str) -> Option<Vec<i32>> {
    fn one(part: &str) -> Option<i32> {
        let p = part.trim().to_lowercase();
        let named = match p.as_str() {
            "return" | "enter" | "kp_enter" => Some(28),
            "escape" | "esc" => Some(1),
            "tab" => Some(15),
            "space" => Some(57),
            "backspace" => Some(14),
            "delete" | "dc" => Some(111),
            "home" => Some(102),
            "end" => Some(107),
            "page_up" | "prior" => Some(104),
            "page_down" | "next" => Some(109),
            "up" => Some(103),
            "down" => Some(108),
            "left" => Some(105),
            "right" => Some(106),
            "super_l" | "super" | "meta" | "win" => Some(125),
            "super_r" => Some(126),
            "ctrl" | "control" | "control_l" => Some(29),
            "control_r" => Some(97),
            "shift_l" | "shift" => Some(42),
            "shift_r" => Some(54),
            "alt_l" | "alt" => Some(56),
            "alt_r" => Some(100),
            "caps_lock" | "capslock" => Some(58),
            "f1" => Some(59), "f2" => Some(60), "f3" => Some(61), "f4" => Some(62),
            "f5" => Some(63), "f6" => Some(64), "f7" => Some(65), "f8" => Some(66),
            "f9" => Some(67), "f10" => Some(68), "f11" => Some(87), "f12" => Some(88),
            _ => None,
        };
        if named.is_some() {
            return named;
        }
        let mut chars = p.chars();
        let c = chars.next()?;
        if chars.next().is_some() {
            return None;
        }
        match c {
            '1'..='9' => Some((c as u32 - '0' as u32 + 1) as i32),
            '0' => Some(11),
            'a'..='z' => Some(
                match c {
                    'a' => 30, 'b' => 48, 'c' => 46, 'd' => 32, 'e' => 18, 'f' => 33,
                    'g' => 34, 'h' => 35, 'i' => 23, 'j' => 36, 'k' => 37, 'l' => 38,
                    'm' => 50, 'n' => 49, 'o' => 24, 'p' => 25, 'q' => 16, 'r' => 19,
                    's' => 31, 't' => 20, 'u' => 22, 'v' => 47, 'w' => 17, 'x' => 45,
                    'y' => 21, _ => 44,
                },
            ),
            _ => None,
        }
    }
    let mut codes = Vec::new();
    for part in spec.split('+') {
        codes.push(one(part)?);
    }
    Some(codes)
}

// Normalize friendly names to X keysyms for xdotool ("ctrl+s" works
// as is; "Enter"/"Esc"/"PageDown" do not).
fn xdotool_spec(spec: &str) -> String {
    spec.split('+')
        .map(|p| {
            let t = p.trim();
            match t.to_lowercase().as_str() {
                "enter" => "Return".to_string(),
                "esc" => "Escape".to_string(),
                "del" => "Delete".to_string(),
                "pageup" | "page_up" => "Prior".to_string(),
                "pagedown" | "page_down" => "Next".to_string(),
                "win" | "super" | "meta" => "super".to_string(),
                "up" => "Up".to_string(),
                "down" => "Down".to_string(),
                "left" => "Left".to_string(),
                "right" => "Right".to_string(),
                "space" => "space".to_string(),
                "backspace" => "BackSpace".to_string(),
                "tab" => "Tab".to_string(),
                "home" => "Home".to_string(),
                "end" => "End".to_string(),
                _ => t.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub fn press_key(spec: &str, repeat: i32) -> bool {
    let repeat = repeat.clamp(1, 100);
    if use_gnome() {
        return gnome::press_key(spec, repeat);
    }
    if use_ydotool() {
        if let Some(codes) = key_codes(spec) {
            let mut args: Vec<String> = Vec::new();
            for c in &codes {
                args.push(format!("{c}:1"));
            }
            for c in codes.iter().rev() {
                args.push(format!("{c}:0"));
            }
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            let mut full: Vec<&str> = vec!["key", "--key-delay", "80"];
            full.extend(refs);
            let mut ok = true;
            for _ in 0..repeat {
                ok &= run_ydo(&full);
            }
            return ok;
        }
    }
    let spec = xdotool_spec(spec);
    let r = repeat.to_string();
    run_xdotool(&["key", "--clearmodifiers", "--repeat", &r, "--delay", "40", &spec])
}

// Hold keys down / release them (for modifier-click combos).
pub fn key_down(spec: &str) -> bool {
    if use_gnome() {
        return gnome::hold_key(spec, true);
    }
    run_xdotool(&["keydown", &xdotool_spec(spec)])
}

pub fn key_up(spec: &str) -> bool {
    if use_gnome() {
        return gnome::hold_key(spec, false);
    }
    run_xdotool(&["keyup", &xdotool_spec(spec)])
}
