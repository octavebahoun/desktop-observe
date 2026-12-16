use crate::agent_state;
use std::process::Command;

// Minimal act v1 (X11/XWayland backend via xdotool):
//   {"type":"act","action":"move","x":100,"y":200}
//   {"type":"act","action":"click","x":100,"y":200}
// Every executed gesture is recorded in agent_state so observe can
// report the agent's own cursor and last action.
fn parse_int_after(line: &str, key: &str) -> Option<i32> {
    let pat = format!("\"{key}\"");
    let start = line.find(&pat)? + pat.len();
    let rest = &line[start..];
    let rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ':');
    let tok: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    tok.parse().ok()
}

fn unescape_json(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Some(ch) =
                        u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32)
                    {
                        out.push(ch);
                    }
                }
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_str_after(line: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\":");
    let start = line.find(&pat)? + pat.len();
    let rest = line[start..].trim_start_matches(|c: char| c.is_whitespace());
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(unescape_json(&rest[..end]))
}

fn parse_text(line: &str) -> Option<String> {
    parse_str_after(line, "text")
}

fn run_xdotool(args: &[&str]) {
    let _ = Command::new("xdotool").args(args).output();
}

// ydotool backend: virtual keyboard/mouse at kernel level (uinput),
// reaches native Wayland apps where XWayland injection cannot.
// Used only when the daemon socket exists; xdotool is the fallback.
fn ydotool_up() -> bool {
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

fn move_pointer(x: i32, y: i32) {
    if ydotool_up() {
        let (xs, ys) = (x.to_string(), y.to_string());
        run_ydo(&["mousemove", "-a", "-x", &xs, "-y", &ys]);
    } else {
        run_xdotool(&["mousemove", &x.to_string(), &y.to_string()]);
    }
}

fn click_at(x: i32, y: i32, button: i32) {
    if ydotool_up() {
        move_pointer(x, y);
        let hex = format!("{:#x}", 0xC0 | btn_code(button));
        run_ydo(&["click", &hex]);
    } else {
        let bs = button.to_string();
        run_xdotool(&["mousemove", &x.to_string(), &y.to_string(), "click", &bs]);
    }
}

fn long_press_at(x: i32, y: i32, button: i32, ms: u64) {
    if ydotool_up() {
        move_pointer(x, y);
        let (down, up) = (
            format!("{:#x}", 0x40 | btn_code(button)),
            format!("{:#x}", 0x80 | btn_code(button)),
        );
        run_ydo(&["click", &down]);
        std::thread::sleep(std::time::Duration::from_millis(ms));
        run_ydo(&["click", &up]);
    } else {
        let bs = button.to_string();
        run_xdotool(&["mousemove", &x.to_string(), &y.to_string(), "mousedown", &bs]);
        std::thread::sleep(std::time::Duration::from_millis(ms));
        run_xdotool(&["mouseup", &bs]);
    }
}

fn drag_at(x1: i32, y1: i32, x2: i32, y2: i32) {
    if ydotool_up() {
        move_pointer(x1, y1);
        run_ydo(&["click", "0x40"]);
        let steps = ((x2 - x1).abs().max((y2 - y1).abs()) / 40).clamp(1, 40);
        for i in 1..=steps {
            let x = x1 + (x2 - x1) * i / steps;
            let y = y1 + (y2 - y1) * i / steps;
            move_pointer(x, y);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        run_ydo(&["click", "0x80"]);
    } else {
        run_xdotool(&[
            "mousemove",
            &x1.to_string(),
            &y1.to_string(),
            "mousedown",
            "1",
            "mousemove",
            &x2.to_string(),
            &y2.to_string(),
            "mouseup",
            "1",
        ]);
    }
}

fn type_text(text: &str) {
    if ydotool_up() {
        run_ydo(&["type", "--key-delay", "30", text]);
    } else {
        run_xdotool(&["type", "--clearmodifiers", "--delay", "30", text]);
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

fn press_key(spec: &str) {
    if ydotool_up() {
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
            run_ydo(&full);
            return;
        }
    }
    run_xdotool(&["key", "--clearmodifiers", spec]);
}

pub fn act(line: &str) -> String {
    let compact: String = line.chars().filter(|c: &char| !c.is_whitespace()).collect();
    if compact.contains("\"action\":\"focus\"") {
        return match parse_str_after(line, "name") {
            Some(name) => {
                match futures_lite::future::block_on(crate::observe_wayland::focus_by_name(
                    &name,
                )) {
                    Some((x, y)) => {
                        agent_state::record_action(x, y, "focus");
                        crate::tree::invalidate_memo();
                        crate::marker::ensure_started();
                        format!(
                            "{{\"ok\":true,\"type\":\"act_result\",{}}}",
                            agent_state::json_fields()
                        )
                    }
                    None => {
                        "{\"ok\":false,\"error\":\"focus: element not found or grab failed\"}"
                            .to_string()
                    }
                }
            }
            None => "{\"ok\":false,\"error\":\"focus act needs a name string\"}".to_string(),
        };
    }
    if compact.contains("\"action\":\"activate\"") {
        return match parse_str_after(line, "name") {
            Some(name) => {
                match futures_lite::future::block_on(
                    crate::observe_wayland::activate_by_name(
                        &name,
                        parse_str_after(line, "press_action").as_deref(),
                    ),
                ) {
                    Some((x, y)) => {
                        agent_state::record_click(x, y);
                        crate::tree::invalidate_memo();
                        crate::marker::ensure_started();
                        format!(
                            "{{\"ok\":true,\"type\":\"act_result\",{}}}",
                            agent_state::json_fields()
                        )
                    }
                    None => {
                        "{\"ok\":false,\"error\":\"activate: element not found or press failed\"}"
                            .to_string()
                    }
                }
            }
            None => "{\"ok\":false,\"error\":\"activate act needs a name string\"}".to_string(),
        };
    }
    if compact.contains("\"action\":\"key\"") {
        return match parse_str_after(line, "key") {
            Some(key) => {
                press_key(&key);
                agent_state::record_key();
                crate::tree::invalidate_memo();
                crate::marker::ensure_started();
                format!(
                    "{{\"ok\":true,\"type\":\"act_result\",{}}}",
                    agent_state::json_fields()
                )
            }
            None => "{\"ok\":false,\"error\":\"key act needs a key string\"}".to_string(),
        };
    }
    if compact.contains("\"action\":\"type\"") {
        return match parse_text(line) {
            Some(text) => {
                type_text(&text);
                agent_state::record_type();
                crate::tree::invalidate_memo();
                crate::marker::ensure_started();
                format!(
                    "{{\"ok\":true,\"type\":\"act_result\",{}}}",
                    agent_state::json_fields()
                )
            }
            None => "{\"ok\":false,\"error\":\"type act needs a text string\"}".to_string(),
        };
    }
    if compact.contains("\"action\":\"long_press\"") {
        let (x, y) = match (parse_int_after(line, "x"), parse_int_after(line, "y")) {
            (Some(x), Some(y)) => (x, y),
            _ => return "{\"ok\":false,\"error\":\"long_press needs integer x and y\"}".to_string(),
        };
        let ms = parse_int_after(line, "ms").unwrap_or(800).max(0) as u64;
        long_press_at(x, y, 1, ms);
        agent_state::record_action(x, y, "long_press");
        crate::tree::invalidate_memo();
        crate::marker::ensure_started();
        return format!(
            "{{\"ok\":true,\"type\":\"act_result\",{}}}",
            agent_state::json_fields()
        );
    }
    if compact.contains("\"action\":\"drag\"") {
        let vals = (
            parse_int_after(line, "x1"),
            parse_int_after(line, "y1"),
            parse_int_after(line, "x2"),
            parse_int_after(line, "y2"),
        );
        let (x1, y1, x2, y2) = match vals {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
            _ => {
                return "{\"ok\":false,\"error\":\"drag needs integer x1,y1,x2,y2\"}".to_string()
            }
        };
        drag_at(x1, y1, x2, y2);
        agent_state::record_action(x2, y2, "drag");
        crate::tree::invalidate_memo();
        crate::marker::ensure_started();
        return format!(
            "{{\"ok\":true,\"type\":\"act_result\",{}}}",
            agent_state::json_fields()
        );
    }
    let (x, y) = match (parse_int_after(line, "x"), parse_int_after(line, "y")) {
        (Some(x), Some(y)) => (x, y),
        _ => return "{\"ok\":false,\"error\":\"act needs integer x and y\"}".to_string(),
    };
    if line.contains("\"click\"") {
        let button = parse_int_after(line, "button").unwrap_or(1);
        click_at(x, y, button);
        agent_state::record_click(x, y);
        // A click can change the tree: drop memoized walk results.
        crate::tree::invalidate_memo();
        crate::marker::ensure_started();
    } else if line.contains("\"move\"") {
        move_pointer(x, y);
        agent_state::record_move(x, y);
        crate::marker::ensure_started();
    } else {
        return "{\"ok\":false,\"error\":\"act needs action move or click\"}".to_string();
    }
    format!(
        "{{\"ok\":true,\"type\":\"act_result\",{}}}",
        agent_state::json_fields()
    )
}
