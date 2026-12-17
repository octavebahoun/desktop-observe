use crate::focus_gnome::{proxy, FocusProxy};
use crate::x11_type::keysym_for;
use futures_lite::future::block_on;
use std::thread::sleep;
use std::time::Duration;

// Mouse and keyboard through the GNOME extension, the default under
// GNOME Wayland. The extension only exposes press/release/move; the
// gestures and their timing are here. Every function returns false
// when the extension did not take the event.

// Time given to the app between two events of one gesture.
const STEP: Duration = Duration::from_millis(30);

fn service() -> Option<FocusProxy<'static>> {
    block_on(proxy())
}

// False when the extension is off, or too old to inject input.
pub fn available() -> bool {
    service().is_some_and(|p| {
        block_on(p.inner().introspect()).is_ok_and(|xml| xml.contains("\"TypeText\""))
    })
}

fn button(b: i32, pressed: bool) -> bool {
    let ok = service().is_some_and(|p| block_on(p.button(b as u32, pressed)).is_ok());
    sleep(STEP);
    ok
}

pub fn move_pointer(x: i32, y: i32) -> bool {
    let ok = service().is_some_and(|p| block_on(p.move_pointer(x, y)).is_ok());
    sleep(STEP);
    ok
}

pub fn click(x: i32, y: i32, b: i32, count: i32) -> bool {
    move_pointer(x, y) && (0..count).all(|_| button(b, true) && button(b, false))
}

pub fn long_press(x: i32, y: i32, b: i32, ms: u64) -> bool {
    if !(move_pointer(x, y) && button(b, true)) {
        return false;
    }
    sleep(Duration::from_millis(ms));
    button(b, false)
}

pub fn drag(from: (i32, i32), to: (i32, i32), b: i32, steps: i32, hold_ms: u64) -> bool {
    if !(move_pointer(from.0, from.1) && button(b, true)) {
        return false;
    }
    sleep(Duration::from_millis(hold_ms));
    for i in 1..=steps {
        let (x, y) = (from.0 + (to.0 - from.0) * i / steps, from.1 + (to.1 - from.1) * i / steps);
        crate::marker::show(x, y, "drag");
        move_pointer(x, y);
    }
    // Let the drop target notice the hover.
    sleep(Duration::from_millis(250));
    button(b, false)
}

pub fn scroll(at: Option<(i32, i32)>, direction: &str, amount: i32) -> bool {
    // Clutter.ScrollDirection
    let Some(dir) = ["up", "down", "left", "right"].iter().position(|d| *d == direction) else {
        return false;
    };
    let Some(p) = service() else { return false };
    if let Some((x, y)) = at {
        move_pointer(x, y);
    }
    (0..amount).all(|_| {
        let ok = block_on(p.scroll(dir as u32)).is_ok();
        sleep(STEP);
        ok
    })
}

// Newlines and tabs are keys; the rest goes as text.
pub fn type_text(text: &str) -> bool {
    let Some(p) = service() else { return false };
    text.split_inclusive(['\n', '\t']).all(|part| {
        let body = part.trim_end_matches(['\n', '\t']);
        (body.is_empty() || block_on(p.type_text(body)).is_ok())
            && part[body.len()..].chars().all(|c| {
                sleep(STEP);
                tap(&[keysym_for(c)])
            })
    })
}

fn key(keysym: u32, pressed: bool) -> bool {
    service().is_some_and(|p| block_on(p.key(keysym, pressed)).is_ok())
}

// Press in order, release in reverse; always release what was pressed.
fn tap(keysyms: &[u32]) -> bool {
    let down = keysyms.iter().all(|k| key(*k, true));
    sleep(STEP);
    // Not all(): it stops at the first failure and leaves the other keys down.
    let stuck = keysyms.iter().rev().filter(|k| !key(**k, false)).count();
    sleep(STEP);
    down && stuck == 0
}

pub fn press_key(spec: &str, repeat: i32) -> bool {
    keysyms(spec).is_some_and(|k| (0..repeat).all(|_| tap(&k)))
}

pub fn hold_key(spec: &str, pressed: bool) -> bool {
    keysyms(spec).is_some_and(|k| k.iter().all(|k| key(*k, pressed)))
}

// "ctrl+s", "Return", "F5" -> X keysyms. None for an unknown name.
fn keysyms(spec: &str) -> Option<Vec<u32>> {
    spec.split('+').map(|part| keysym(part.trim())).collect()
}

fn keysym(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(keysym_for(c));
    }
    let low = name.to_lowercase();
    if let Some(n) = low.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=12).contains(&n).then(|| 0xffbd + n);
    }
    Some(match low.as_str() {
        "return" | "enter" => 0xff0d,
        "escape" | "esc" => 0xff1b,
        "tab" => 0xff09,
        "space" => 0x20,
        "backspace" => 0xff08,
        "delete" | "del" => 0xffff,
        "insert" => 0xff63,
        "home" => 0xff50,
        "left" => 0xff51,
        "up" => 0xff52,
        "right" => 0xff53,
        "down" => 0xff54,
        "page_up" | "pageup" | "prior" => 0xff55,
        "page_down" | "pagedown" | "next" => 0xff56,
        "end" => 0xff57,
        "menu" => 0xff67,
        "plus" => 0x2b,
        "shift" | "shift_l" => 0xffe1,
        "shift_r" => 0xffe2,
        "ctrl" | "control" | "control_l" => 0xffe3,
        "control_r" => 0xffe4,
        "caps_lock" | "capslock" => 0xffe5,
        "alt" | "alt_l" => 0xffe9,
        "altgr" | "iso_level3_shift" => 0xfe03,
        "super" | "super_l" | "meta" | "win" => 0xffeb,
        "super_r" => 0xffec,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::keysyms;

    #[test]
    fn key_specs() {
        assert_eq!(keysyms("ctrl+a"), Some(vec![0xffe3, 0x61]));
        assert_eq!(keysyms("Alt+F4"), Some(vec![0xffe9, 0xffc1]));
        assert_eq!(keysyms("Return"), Some(vec![0xff0d]));
        assert_eq!(keysyms("f"), Some(vec![0x66]));
        assert_eq!(keysyms("ctrl+nope"), None);
    }
}
