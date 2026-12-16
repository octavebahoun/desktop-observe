use crate::x11_windows::{WinOp, XWin};
use serde_json::{json, Value};

// Window management requests (X11 / EWMH):
//   {"type":"act","action":"window","op":"activate","window":{"title":"Mousepad"}}
// op: activate | close | minimize | maximize | unmaximize | fullscreen
//     | unfullscreen | above | unabove | move | resize | move_resize
//     | workspace (with "workspace": n)
// window selector: {"id": n} | {"title": "..."} (contains) |
//     {"class": "..."} | {"pid": n}; default = the active window.

pub fn win_json(w: &XWin, active: Option<u32>) -> Value {
    json!({
        "id": w.id, "title": w.title, "class": w.class, "pid": w.pid,
        "focused": Some(w.id) == active, "x": w.x, "y": w.y, "width": w.width,
        "height": w.height, "minimized": w.minimized, "maximized": w.maximized,
        "fullscreen": w.fullscreen, "workspace": w.desktop, "type": w.wtype,
    })
}

pub fn select_window(req: &Value) -> Option<XWin> {
    let desk = crate::x11_windows::snapshot()?;
    let sel = req.get("window").cloned().unwrap_or(Value::Null);
    let id = sel.get("id").and_then(|v| v.as_u64()).or_else(|| req.get("window_id").and_then(|v| v.as_u64()));
    if let Some(id) = id {
        return desk.windows.into_iter().find(|w| w.id as u64 == id);
    }
    let title = sel.get("title").and_then(|v| v.as_str()).or_else(|| sel.as_str());
    let class = sel.get("class").and_then(|v| v.as_str());
    let pid = sel.get("pid").and_then(|v| v.as_i64());
    if title.is_none() && class.is_none() && pid.is_none() {
        let a = desk.active?;
        return desk.windows.into_iter().find(|w| w.id == a);
    }
    // Topmost match first.
    desk.windows.into_iter().rev().find(|w| {
        title.map(|t| crate::text_match::contains_ci(&w.title, t)).unwrap_or(true)
            && class.map(|c| crate::text_match::contains_ci(&w.class, c) || crate::text_match::contains_ci(&w.instance, c)).unwrap_or(true)
            && pid.map(|p| w.pid as i64 == p).unwrap_or(true)
    })
}

pub fn window_act(req: &Value) -> Result<Value, String> {
    if !crate::detect::is_x11() {
        return Err("window management is X11-only for now (Wayland: needs the GNOME extension)".into());
    }
    let op = req.get("op").and_then(|v| v.as_str()).unwrap_or("activate");
    let geti = |k: &str| req.get(k).and_then(|v| v.as_i64()).map(|v| v as i32);
    if op == "switch_workspace" {
        let d = geti("workspace").ok_or("switch_workspace needs workspace")?;
        crate::x11_windows::switch_desktop(d as i64);
        return Ok(json!({"op": op, "workspace": d}));
    }
    let w = select_window(req).ok_or("no window matches")?;
    let wop = match op {
        "activate" | "focus" | "raise" => WinOp::Activate,
        "close" => WinOp::Close,
        "minimize" => WinOp::Minimize,
        "maximize" => WinOp::Maximize,
        "unmaximize" | "restore" => WinOp::Unmaximize,
        "fullscreen" => WinOp::Fullscreen(true),
        "unfullscreen" => WinOp::Fullscreen(false),
        "above" => WinOp::Above(true),
        "unabove" => WinOp::Above(false),
        "move" | "resize" | "move_resize" => WinOp::MoveResize {
            x: geti("x"),
            y: geti("y"),
            width: geti("width"),
            height: geti("height"),
        },
        "workspace" => WinOp::Desktop(geti("workspace").ok_or("workspace op needs workspace")? as i64),
        other => return Err(format!("unknown window op {other:?}")),
    };
    if !crate::x11_windows::apply(w.id, &wop) {
        return Err("window manager request failed".into());
    }
    // Let the window manager apply it, then report the new state.
    std::thread::sleep(std::time::Duration::from_millis(250));
    let desk = crate::x11_windows::snapshot();
    let after = desk
        .as_ref()
        .and_then(|d| d.windows.iter().find(|x| x.id == w.id).map(|x| win_json(x, d.active)));
    Ok(json!({"op": op, "window": after.unwrap_or(json!({"id": w.id, "closed": true}))}))
}
