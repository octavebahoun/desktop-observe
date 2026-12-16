use crate::json::esc;
use std::process::Command;

fn run_xdotool(args: &[&str]) -> String {
    match Command::new("xdotool").args(args).output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).into_owned(),
        Err(_) => String::new(),
    }
}

// X11/XWayland only: visible window titles + active title via xdotool.
pub fn observe_x11() -> String {
    let raw = run_xdotool(&["search", "--onlyvisible", "--name", ".*", "getwindowname", "%@"]);
    let mut windows: Vec<&str> = raw
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty() && *l != "mutter guard window")
        .collect();
    windows.dedup();
    let active_raw = run_xdotool(&["getactivewindow", "getwindowname"]);
    let active = active_raw.lines().next().unwrap_or("").trim();
    let list: Vec<String> = windows.iter().map(|w| format!("\"{}\"", esc(w))).collect();
    format!(
        "{{\"type\":\"observation\",\"source\":\"x11\",\"active\":\"{}\",\"windows\":[{}]}}",
        esc(active),
        list.join(",")
    )
}
