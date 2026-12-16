use crate::join_all::join_all;
use crate::target::FrameInfo;
use crate::text_match::title_score;
use crate::tree::Element;
use crate::x11_windows::XWin;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

// X11 observe, same shape as the Wayland one ("apps" -> "windows" ->
// "elements") plus X11 extras:
// - window list from EWMH (_NET_CLIENT_LIST_STACKING): id, title,
//   class, pid, client geometry, workspace, minimized/maximized,
//   window type; the active window is flagged focused;
// - each X window is matched to its AT-SPI frame by pid + title;
// - the pruned tree (tree.rs) of the focused window, with true screen
//   coordinates, plus open popups of the same app (menus, combo
//   lists), flagged "popup": true;
// - every element carries "ref": n for {"type":"act","target":{"ref":n}}.
// Request options: "window_id" (extract that window instead),
// "all_trees": true (every visible window), "text_max" (chars of
// text content per element, default 400, 0 = none).

fn element_json(e: &Element, r: usize) -> Value {
    let mut v = json!({
        "ref": r, "name": e.name, "role": e.role, "focused": e.focused,
        "selected": e.selected, "expanded": e.expanded, "sensitive": e.sensitive,
        "showing": e.showing, "checked": e.checked, "depth": e.depth,
        "x": e.x, "y": e.y, "width": e.width, "height": e.height,
    });
    if let Some(t) = &e.text {
        v["text"] = json!(t);
    }
    v
}

fn match_frame(w: &XWin, frames: &[FrameInfo], used: &[bool]) -> Option<usize> {
    if w.pid == 0 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    for (i, f) in frames.iter().enumerate() {
        if used[i] || f.pid != w.pid {
            continue;
        }
        let sc = if f.title == w.title {
            2.0
        } else {
            title_score(&f.title, &w.title)
        };
        let role_ok = matches!(f.role.as_str(), "frame" | "dialog" | "window" | "alert" | "file chooser");
        let sc = sc + if role_ok { 0.05 } else { 0.0 };
        if best.map(|b| sc > b.1).unwrap_or(true) {
            best = Some((i, sc));
        }
    }
    best.filter(|b| b.1 >= 0.5).map(|b| b.0)
}

async fn extract(conn: &zbus::Connection, f: &FrameInfo, text_max: usize) -> (Vec<Element>, Vec<Option<atspi::ObjectRefOwned>>, bool) {
    let (mut els, refs, tr) = crate::tree::extract_window_full(conn, &f.obj, f.offset).await;
    if text_max > 0 {
        let mut futs: Vec<BoxFut<Option<String>>> = Vec::new();
        for (e, r) in els.iter().zip(refs.iter()) {
            let conn = conn.clone();
            let r = r.clone();
            let role = e.role.clone();
            let want = crate::tree::has_text_content(&e.role);
            futs.push(Box::pin(async move {
                match (want, r) {
                    (true, Some(r)) => crate::element_act::get_text(&conn, &r, &role, text_max).await,
                    _ => None,
                }
            }));
        }
        let texts = join_all(futs).await;
        for (e, t) in els.iter_mut().zip(texts) {
            e.text = t;
        }
    }
    (els, refs, tr)
}

async fn collect(req: &Value) -> Value {
    let t0 = Instant::now();
    let Some(desk) = crate::x11_windows::snapshot() else {
        return json!({"type": "observation", "source": "x11", "ok": false, "error": "cannot open X11 display"});
    };
    let text_max = req.get("text_max").and_then(|v| v.as_u64()).unwrap_or(400) as usize;
    let want_win = req.get("window_id").and_then(|v| v.as_u64()).map(|v| v as u32);
    let all_trees = req.get("all_trees").and_then(|v| v.as_bool()).unwrap_or(false);
    let conn = crate::atspi_conn::conn().await;
    let frames = match &conn {
        Some(c) => crate::target::frames(c).await,
        None => Vec::new(),
    };
    let mut used = vec![false; frames.len()];
    // Topmost first: _NET_CLIENT_LIST_STACKING is bottom -> top.
    let mut wins = desk.windows.clone();
    wins.reverse();
    let matched: Vec<Option<usize>> = wins
        .iter()
        .map(|w| {
            let m = match_frame(w, &frames, &used);
            if let Some(i) = m {
                used[i] = true;
            }
            m
        })
        .collect();
    crate::registry::reset();
    let active = desk.active;
    let active_pid = wins.iter().find(|w| Some(w.id) == active).map(|w| w.pid).unwrap_or(0);
    // Group by app (AT-SPI name when matched, else WM_CLASS).
    let mut apps: Vec<(String, i32, Vec<Value>)> = Vec::new();
    let mut focused_summary = Value::Null;
    for (w, m) in wins.iter().zip(matched.iter()) {
        let app = match m {
            Some(i) => frames[*i].app.clone(),
            None => frames
                .iter()
                .find(|f| f.pid == w.pid && w.pid != 0)
                .map(|f| f.app.clone())
                .unwrap_or_else(|| if w.class.is_empty() { w.instance.clone() } else { w.class.clone() }),
        };
        let focused = Some(w.id) == active;
        let extract_this = match want_win {
            Some(id) => id == w.id,
            None => focused || (all_trees && !w.minimized && w.wtype == "normal"),
        };
        let mut wj = json!({
            "id": w.id, "title": w.title, "class": w.class, "pid": w.pid,
            "focused": focused, "x": w.x, "y": w.y, "width": w.width, "height": w.height,
            "minimized": w.minimized, "maximized": w.maximized, "fullscreen": w.fullscreen,
            "above": w.above, "workspace": w.desktop, "monitor": 0, "type": w.wtype,
            "accessible": m.is_some(),
        });
        if extract_this {
            if let (Some(c), Some(i)) = (&conn, m) {
                let (els, refs, tr) = extract(c, &frames[*i], text_max).await;
                let mut ej = Vec::new();
                for (e, r) in els.iter().zip(refs.iter()) {
                    let id = match r {
                        Some(obj) => crate::registry::push(crate::registry::Entry {
                            obj: obj.clone(),
                            name: e.name.clone(),
                            role: e.role.clone(),
                            app: app.clone(),
                            pid: w.pid,
                            offset: frames[*i].offset,
                        }),
                        None => usize::MAX,
                    };
                    ej.push(element_json(e, id));
                }
                wj["elements"] = Value::Array(ej);
                wj["truncated"] = json!(tr);
            } else {
                wj["elements"] = json!([]);
                wj["truncated"] = json!(false);
            }
        }
        if focused {
            focused_summary = json!({"id": w.id, "title": w.title, "app": app, "pid": w.pid, "class": w.class});
        }
        match apps.iter_mut().find(|a| a.0 == app && a.1 == w.pid) {
            Some(a) => a.2.push(wj),
            None => apps.push((app, w.pid, vec![wj])),
        }
    }
    // Popups of the focused app: showing AT-SPI windows with no X
    // client window (override-redirect menus, combo lists, tooltips).
    if let Some(c) = &conn {
        for (i, f) in frames.iter().enumerate() {
            if used[i] || f.pid != active_pid || active_pid == 0 || !f.states.showing {
                continue;
            }
            let (els, refs, tr) = extract(c, f, text_max).await;
            if els.is_empty() {
                continue;
            }
            let mut ej = Vec::new();
            for (e, r) in els.iter().zip(refs.iter()) {
                let id = match r {
                    Some(obj) => crate::registry::push(crate::registry::Entry {
                        obj: obj.clone(),
                        name: e.name.clone(),
                        role: e.role.clone(),
                        app: f.app.clone(),
                        pid: f.pid,
                        offset: f.offset,
                    }),
                    None => usize::MAX,
                };
                ej.push(element_json(e, id));
            }
            let (x, y, w, h) = crate::tree::extents(c, &f.obj).await;
            let wj = json!({
                "title": f.title, "role": f.role, "popup": true, "focused": false,
                "pid": f.pid, "x": x, "y": y, "width": w, "height": h,
                "elements": ej, "truncated": tr,
            });
            match apps.iter_mut().find(|a| a.1 == f.pid) {
                Some(a) => a.2.insert(0, wj),
                None => apps.push((f.app.clone(), f.pid, vec![wj])),
            }
        }
    }
    let apps_json: Vec<Value> = apps
        .into_iter()
        .map(|(a, pid, ws)| json!({"app": a, "pid": pid, "windows": ws}))
        .collect();
    json!({
        "type": "observation",
        "source": "x11",
        "session": "x11",
        "screen": {"width": desk.screen_w, "height": desk.screen_h},
        "workspace": desk.current_desktop,
        "workspaces": desk.desktops,
        "focused_window": focused_summary,
        "accessibility": conn.is_some(),
        "unresponsive_apps": crate::target::frozen_apps(),
        "apps": apps_json,
        "elapsed_ms": t0.elapsed().as_millis() as u64,
    })
}

pub fn observe_x11_with(req: &Value) -> String {
    futures_lite::future::block_on(collect(req)).to_string()
}
