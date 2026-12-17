use crate::focus_gnome::{activate, windows, MutterWindow};
use crate::text_match::contains_ci;
use serde_json::{json, Value};
use std::time::Duration;

// Window requests on GNOME Wayland, through the Shell extension.
// Only op "activate" for now. Same selector as X11 (window_act.rs):
// {"id": n} | {"title": "..."} | {"class": "..."} | {"pid": n}.

pub fn win_json(w: &MutterWindow) -> Value {
    json!({
        "id": w.id, "title": w.title, "class": w.app, "pid": w.pid,
        "focused": w.focused, "x": w.x, "y": w.y, "width": w.width,
        "height": w.height, "minimized": w.minimized, "workspace": w.workspace,
    })
}

fn select<'a>(wins: &'a [MutterWindow], sel: &Value) -> Option<&'a MutterWindow> {
    if let Some(id) = sel["id"].as_u64() {
        return wins.iter().find(|w| w.id == id);
    }
    let (title, class, pid) = (sel["title"].as_str(), sel["class"].as_str(), sel["pid"].as_i64());
    if title.is_none() && class.is_none() && pid.is_none() {
        return None;
    }
    // Mutter lists windows bottom to top: topmost match first.
    wins.iter().rev().find(|w| {
        title.is_none_or(|t| contains_ci(&w.title, t))
            && class.is_none_or(|c| contains_ci(&w.app, c))
            && pid.is_none_or(|p| w.pid as i64 == p)
    })
}

pub async fn window_act(req: &Value) -> Result<Value, String> {
    let op = req["op"].as_str().unwrap_or("activate");
    if !matches!(op, "activate" | "focus" | "raise") {
        return Err(format!("window op {op:?} is X11-only for now (Wayland: activate)"));
    }
    let wins = windows().await;
    if wins.is_empty() {
        return Err("no window list: GNOME extension desktop-observe-focus missing or outdated (install it, then log in again)".into());
    }
    let id = select(&wins, &req["window"]).ok_or("no window matches")?.id;
    if !activate(id).await? {
        return Err("the window was closed".into());
    }
    // Focus moves asynchronously: report success only once it is there.
    // An app that has just opened takes up to 2 s.
    for _ in 0..60 {
        if let Some(w) = windows().await.iter().find(|w| w.id == id && w.focused) {
            return Ok(json!({"op": op, "window": win_json(w)}));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("GNOME did not give the focus to the window".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn win(id: u64, title: &str) -> MutterWindow {
        MutterWindow {
            id, app: "org.gnome.TextEditor.desktop".into(), title: title.into(), pid: 7, x: 0, y: 0,
            width: 1, height: 1, minimized: false, focused: false, workspace: 0, monitor: 0,
            client_x: 0, client_y: 0,
        }
    }

    #[test]
    fn selects_by_id_or_topmost_match() {
        let wins = [win(1, "Notes"), win(2, "Notes (2)")];
        let pick = |sel: Value| select(&wins, &sel).map(|w| w.id);
        assert_eq!(pick(json!({"id": 1})), Some(1));
        assert_eq!(pick(json!({"title": "notes"})), Some(2));
        assert_eq!(pick(json!({"class": "texteditor", "title": "(2)"})), Some(2));
        assert_eq!(pick(json!({"id": 9})), None);
        assert_eq!(pick(json!({})), None);
    }
}
