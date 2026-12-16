use crate::json::esc;
use std::path::Path;

pub struct Detection {
    pub session_type: String,
    pub preferred: String,
    pub wayland_display: String,
    pub display: String,
    pub wayland_socket: bool,
    pub x11_socket: bool,
}

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

fn wayland_socket_exists() -> bool {
    let w = env("WAYLAND_DISPLAY");
    if w.is_empty() {
        return false;
    }
    if w.starts_with('/') {
        return Path::new(&w).exists();
    }
    let runtime = env("XDG_RUNTIME_DIR");
    if runtime.is_empty() {
        return false;
    }
    Path::new(&runtime).join(&w).exists()
}

fn x11_socket_exists(display: &str) -> bool {
    let Some(tail) = display.rsplit(':').next() else {
        return false;
    };
    let num: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    if num.is_empty() {
        return false;
    }
    Path::new("/tmp/.X11-unix")
        .join(format!("X{num}"))
        .exists()
}

pub fn detect() -> Detection {
    let session_type = env("XDG_SESSION_TYPE").to_lowercase();
    let wayland_display = env("WAYLAND_DISPLAY");
    let display = env("DISPLAY");
    let wayland_socket = wayland_socket_exists();
    let x11_socket = x11_socket_exists(&display);
    // Session type wins when both sockets exist (Wayland + XWayland case).
    // AT-SPI works on both, so it is the fallback when nothing is known.
    let preferred = if session_type == "wayland" {
        "wayland"
    } else if session_type == "x11" {
        "x11"
    } else if wayland_socket && !x11_socket {
        "wayland"
    } else if x11_socket {
        "x11"
    } else {
        "unknown"
    };
    Detection {
        session_type,
        preferred: preferred.to_string(),
        wayland_display,
        display,
        wayland_socket,
        x11_socket,
    }
}

pub fn detect_json() -> String {
    let d = detect();
    format!(
        "{{\"type\":\"detection\",\"session_type\":\"{}\",\"preferred\":\"{}\",\"wayland_display\":\"{}\",\"display\":\"{}\",\"wayland_socket\":{},\"x11_socket\":{}}}",
        esc(&d.session_type),
        esc(&d.preferred),
        esc(&d.wayland_display),
        esc(&d.display),
        d.wayland_socket,
        d.x11_socket
    )
}
