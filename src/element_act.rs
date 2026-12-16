use crate::target::Found;
use atspi::proxy::action::ActionProxy;
use atspi::proxy::editable_text::EditableTextProxy;
use atspi::proxy::selection::SelectionProxy;
use atspi::proxy::text::TextProxy;
use atspi::proxy::value::ValueProxy;
use atspi::ObjectRefOwned;
use atspi::ScrollType;

// Operations on one resolved element through AT-SPI interfaces
// (Action, Component, EditableText, Text, Selection, Value). No
// pointer or keyboard involved: they work on X11 and on native
// Wayland apps alike.

macro_rules! proxy_for {
    ($ty:ident, $conn:expr, $obj:expr) => {{
        let bus: Option<zbus::names::BusName> = $obj.name().cloned().map(|n| n.into());
        match bus {
            None => None,
            Some(bus) => match $ty::builder($conn).destination(bus) {
                Err(_) => None,
                Ok(b) => match b.path($obj.path()) {
                    Err(_) => None,
                    Ok(b) => b.build().await.ok(),
                },
            },
        }
    }};
}

pub async fn action_names(conn: &zbus::Connection, obj: &ObjectRefOwned) -> Vec<String> {
    let Some(p) = proxy_for!(ActionProxy, conn, obj) else {
        return Vec::new();
    };
    let n = p.n_actions().await.unwrap_or(0);
    let mut out = Vec::new();
    for i in 0..n {
        out.push(p.get_name(i).await.unwrap_or_default());
    }
    out
}

// Run the AT-SPI action matching hint, else the first of
// press/click/activate/toggle/select/open/jump. Returns its name.
pub async fn do_action(conn: &zbus::Connection, f: &Found, hint: Option<&str>) -> Result<String, String> {
    let p = proxy_for!(ActionProxy, conn, f.obj).ok_or("element has no Action interface")?;
    let n = p.n_actions().await.unwrap_or(0);
    let mut names = Vec::new();
    for i in 0..n {
        names.push(p.get_name(i).await.unwrap_or_default().to_lowercase());
    }
    let pick = match hint {
        Some(h) => {
            let h = h.to_lowercase();
            names.iter().position(|a| *a == h).or_else(|| names.iter().position(|a| a.contains(&h)))
        }
        None => ["press", "click", "activate", "toggle", "select", "open", "jump"]
            .iter()
            .find_map(|want| names.iter().position(|a| a.contains(want))),
    };
    let Some(i) = pick else {
        return Err(format!("no matching action, available: {names:?}"));
    };
    match p.do_action(i as i32).await {
        Ok(true) => Ok(names[i].clone()),
        Ok(false) => Err(format!("action {:?} refused by the app", names[i])),
        Err(e) => Err(format!("action {:?} failed: {e}", names[i])),
    }
}

pub async fn grab_focus(conn: &zbus::Connection, f: &Found) -> bool {
    match crate::tree::component_proxy(conn, &f.obj).await {
        Some(p) => p.grab_focus().await.unwrap_or(false),
        None => false,
    }
}

pub async fn scroll_into_view(conn: &zbus::Connection, f: &Found) -> bool {
    match crate::tree::component_proxy(conn, &f.obj).await {
        Some(p) => p.scroll_to(ScrollType::Anywhere).await.unwrap_or(false),
        None => false,
    }
}

// Replace the whole content of an editable text. Falls back to
// delete + insert when SetTextContents is refused.
pub async fn set_text(conn: &zbus::Connection, f: &Found, text: &str) -> Result<(), String> {
    let p = proxy_for!(EditableTextProxy, conn, f.obj).ok_or("element is not editable text")?;
    if p.set_text_contents(text).await.unwrap_or(false) {
        return Ok(());
    }
    let len = match proxy_for!(TextProxy, conn, f.obj) {
        Some(t) => t.character_count().await.unwrap_or(0),
        None => 0,
    };
    let _ = p.delete_text(0, len).await;
    if p.insert_text(0, text, text.chars().count() as i32).await.unwrap_or(false) {
        Ok(())
    } else {
        Err("set_text refused by the app".into())
    }
}

// Insert at the caret (or at position) without clearing.
pub async fn insert_text(conn: &zbus::Connection, f: &Found, text: &str, position: Option<i32>) -> Result<(), String> {
    let p = proxy_for!(EditableTextProxy, conn, f.obj).ok_or("element is not editable text")?;
    let pos = match position {
        Some(p) => p,
        None => match proxy_for!(TextProxy, conn, f.obj) {
            Some(t) => t.caret_offset().await.unwrap_or(0),
            None => 0,
        },
    };
    if p.insert_text(pos, text, text.chars().count() as i32).await.unwrap_or(false) {
        Ok(())
    } else {
        Err("insert_text refused by the app".into())
    }
}

// Text content; when longer than max, keep the tail for terminals
// (latest output) and the head otherwise.
pub async fn get_text(conn: &zbus::Connection, obj: &ObjectRefOwned, role: &str, max: usize) -> Option<String> {
    let t = proxy_for!(TextProxy, conn, obj)?;
    let n = t.character_count().await.ok()?;
    if n <= 0 {
        return Some(String::new());
    }
    let max = max.max(1) as i32;
    let (a, b) = if n <= max {
        (0, n)
    } else if role == "terminal" {
        (n - max, n)
    } else {
        (0, max)
    };
    let s = t.get_text(a, b).await.ok()?;
    if role == "terminal" {
        // Terminals pad the screen with blank lines.
        let trimmed: Vec<&str> = s.lines().map(|l| l.trim_end()).collect();
        let joined = trimmed.join("\n");
        return Some(joined.trim_end().to_string());
    }
    Some(s)
}

pub async fn select_text(conn: &zbus::Connection, f: &Found, start: i32, end: i32) -> Result<(), String> {
    let t = proxy_for!(TextProxy, conn, f.obj).ok_or("element has no Text interface")?;
    let end = if end < 0 { t.character_count().await.unwrap_or(0) } else { end };
    let n = t.get_n_selections().await.unwrap_or(0);
    let ok = if n > 0 {
        t.set_selection(0, start, end).await.unwrap_or(false)
    } else {
        t.add_selection(start, end).await.unwrap_or(false)
    };
    if ok { Ok(()) } else { Err("selection refused by the app".into()) }
}

// Selected text ranges (start, end, text) and the caret offset.
pub async fn selection(conn: &zbus::Connection, obj: &ObjectRefOwned) -> Option<(Vec<(i32, i32, String)>, i32)> {
    let t = proxy_for!(TextProxy, conn, obj)?;
    let n = t.get_n_selections().await.ok()?;
    let mut out = Vec::new();
    for i in 0..n.min(8) {
        if let Ok((a, b)) = t.get_selection(i).await {
            let s = t.get_text(a, b).await.unwrap_or_default();
            out.push((a, b, s));
        }
    }
    let caret = t.caret_offset().await.unwrap_or(-1);
    Some((out, caret))
}

pub async fn set_caret(conn: &zbus::Connection, f: &Found, offset: i32) -> Result<(), String> {
    let t = proxy_for!(TextProxy, conn, f.obj).ok_or("element has no Text interface")?;
    let offset = if offset < 0 { t.character_count().await.unwrap_or(0) } else { offset };
    if t.set_caret_offset(offset).await.unwrap_or(false) { Ok(()) } else { Err("caret refused".into()) }
}

pub async fn set_value(conn: &zbus::Connection, f: &Found, v: f64) -> Result<f64, String> {
    let p = proxy_for!(ValueProxy, conn, f.obj).ok_or("element has no Value interface")?;
    p.set_current_value(v).await.map_err(|e| e.to_string())?;
    p.current_value().await.map_err(|e| e.to_string())
}

pub async fn get_value(conn: &zbus::Connection, obj: &ObjectRefOwned) -> Option<f64> {
    let p = proxy_for!(ValueProxy, conn, obj)?;
    p.current_value().await.ok()
}

// Select this element inside its parent container (list, combo,
// tabs, icon view) with the parent's Selection interface.
pub async fn select_in_parent(conn: &zbus::Connection, f: &Found) -> Result<(), String> {
    let acc = crate::tree::accessible_proxy(conn, &f.obj).await.ok_or("element gone")?;
    let idx = acc.get_index_in_parent().await.map_err(|e| e.to_string())?;
    let parent = acc.parent().await.map_err(|e| e.to_string())?;
    let sp = proxy_for!(SelectionProxy, conn, parent).ok_or("parent has no Selection interface")?;
    if sp.select_child(idx).await.unwrap_or(false) {
        Ok(())
    } else {
        Err("select_child refused by the app".into())
    }
}

// Press an element the safest way.
// strategy "auto" (default): on X11 a visible, uncovered element gets
// a real pointer click; otherwise the AT-SPI action. Reason: GTK runs
// some actions synchronously inside the AT-SPI call (menu item ->
// modal "Save As" dialog -> gtk_dialog_run), which freezes the app's
// whole accessibility interface until the dialog closes. A pointer
// click goes through the event loop and never blocks the bus.
// "atspi" / "pointer" force one path.
pub async fn press_auto(conn: &zbus::Connection, f: &Found, hint: Option<&str>, strategy: &str) -> Result<String, String> {
    let pointer = |f: &Found| {
        let (cx, cy) = f.center();
        crate::input::click_at(cx, cy, 1, 1);
        "pointer".to_string()
    };
    match strategy {
        "pointer" => {
            if f.has_area() {
                Ok(pointer(f))
            } else {
                Err("element has no on-screen rectangle".into())
            }
        }
        "atspi" => do_action(conn, f, hint).await.map(|a| format!("atspi:{a}")),
        _ => {
            if hint.is_none() && f.clickable() && !crate::tree::approx_coords(&f.obj) {
                return Ok(pointer(f));
            }
            match do_action(conn, f, hint).await {
                Ok(a) => Ok(format!("atspi:{a}")),
                Err(e) => {
                    if hint.is_none() && f.has_area() && (!f.states.known || f.states.showing) {
                        Ok(pointer(f))
                    } else {
                        Err(e)
                    }
                }
            }
        }
    }
}
