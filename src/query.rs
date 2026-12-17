use crate::target::Selector;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

// Read-only requests besides observe:
//   {"type":"find","target":{...},"limit":10}  -> matching elements
//       with ref, rectangle, states, AT-SPI actions, text and value.
//   {"type":"wait", ...}                       -> poll until true:
//       {"for":"window","title":"Mousepad"}            (+ "gone":true)
//       {"for":"focus","title":"Save As"}
//       {"for":"element","target":{...}}               (+ "gone":true)
//       {"for":"text","target":{...},"contains":"2475"}
//       {"ms":500}                                     plain pause
//     "timeout_ms" (default 5000), "interval_ms" (default 150).

pub async fn find(conn: &zbus::Connection, req: &Value) -> Value {
    let Some(sel) = Selector::parse(req) else {
        return json!({"ok": false, "error": "find needs a target (ref, name, contains or role)"});
    };
    let limit = req.get("limit").and_then(|v| v.as_u64()).unwrap_or(10) as usize;
    let text_max = req.get("text_max").and_then(|v| v.as_u64()).unwrap_or(2000) as usize;
    let found = if sel.r#ref.is_some() {
        crate::target::resolve(conn, &sel).await.into_iter().collect()
    } else {
        crate::target::resolve_all(conn, &sel, limit).await
    };
    let mut out = Vec::new();
    for f in &found {
        let mut v = f.to_json();
        v["ref"] = json!(crate::target::register(f));
        v["actions"] = json!(crate::element_act::action_names(conn, &f.obj).await);
        if let Some(t) = crate::element_act::get_text(conn, &f.obj, &f.role, text_max).await {
            v["text"] = json!(t);
        }
        // Asking another widget makes GTK 3 log a critical error.
        let selection = match crate::tree::has_text_content(&f.role) {
            true => crate::element_act::selection(conn, &f.obj).await,
            false => None,
        };
        if let Some((sel, caret)) = selection {
            v["caret"] = json!(caret);
            v["selection"] = json!(sel
                .iter()
                .map(|(a, b, s)| json!({"start": a, "end": b, "text": s}))
                .collect::<Vec<_>>());
        }
        if let Some(val) = crate::element_act::get_value(conn, &f.obj).await {
            v["value"] = json!(val);
        }
        out.push(v);
    }
    json!({"ok": true, "type": "found", "query": sel.describe(), "count": out.len(), "elements": out})
}

async fn element_text(conn: &zbus::Connection, sel: &Selector) -> Option<String> {
    let f = crate::target::resolve(conn, sel).await.ok()?;
    let t = crate::element_act::get_text(conn, &f.obj, &f.role, 20000).await.unwrap_or_default();
    Some(format!("{}\n{}", f.name, t))
}

async fn window_present(title: Option<&str>, class: Option<&str>) -> Option<Value> {
    if crate::detect::is_x11() {
        let d = crate::x11_windows::snapshot()?;
        let w = d.windows.iter().rev().find(|w| {
            title.map(|t| crate::text_match::contains_ci(&w.title, t)).unwrap_or(true)
                && class.map(|c| crate::text_match::contains_ci(&w.class, c)).unwrap_or(true)
        })?;
        return Some(crate::window_act::win_json(w, d.active));
    }
    let wins = crate::focus_gnome::windows().await;
    let w = wins.iter().find(|w| title.map(|t| crate::text_match::contains_ci(&w.title, t)).unwrap_or(true))?;
    Some(crate::window_wayland::win_json(w))
}

async fn focus_title() -> Option<String> {
    crate::target::active_window().await.map(|a| a.1)
}

pub async fn wait(conn: &zbus::Connection, req: &Value) -> Value {
    let timeout = Duration::from_millis(req.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(5000));
    let interval = Duration::from_millis(req.get("interval_ms").and_then(|v| v.as_u64()).unwrap_or(150));
    let kind = req.get("for").and_then(|v| v.as_str()).unwrap_or("");
    let gone = req.get("gone").and_then(|v| v.as_bool()).unwrap_or(false);
    let t0 = Instant::now();
    if kind.is_empty() {
        let ms = req.get("ms").and_then(|v| v.as_u64()).unwrap_or(500).min(60000);
        std::thread::sleep(Duration::from_millis(ms));
        return json!({"ok": true, "type": "waited", "waited_ms": ms});
    }
    let title = req.get("title").and_then(|v| v.as_str());
    let class = req.get("class").and_then(|v| v.as_str());
    let sel = Selector::parse(req);
    let contains = req.get("contains").and_then(|v| v.as_str());
    loop {
        crate::tree::invalidate_memo();
        let (hit, detail): (bool, Value) = match kind {
            "window" => {
                let w = window_present(title, class).await;
                (w.is_some() != gone, w.unwrap_or(Value::Null))
            }
            "focus" => {
                let t = focus_title().await.unwrap_or_default();
                let ok = title.map(|x| crate::text_match::contains_ci(&t, x)).unwrap_or(false);
                (ok != gone, json!({"title": t}))
            }
            "element" => match &sel {
                Some(s) => {
                    let f = crate::target::resolve(conn, s).await.ok();
                    let showing = f.as_ref().map(|f| !f.states.known || f.states.showing).unwrap_or(false);
                    (showing != gone, f.map(|f| f.to_json()).unwrap_or(Value::Null))
                }
                None => return json!({"ok": false, "error": "wait for element needs a target"}),
            },
            "text" => match (&sel, contains) {
                (Some(s), Some(c)) => {
                    let t = element_text(conn, s).await.unwrap_or_default();
                    let ok = t.contains(c) || crate::text_match::contains_ci(&t, c);
                    (ok != gone, json!({"text": t.chars().take(500).collect::<String>()}))
                }
                _ => return json!({"ok": false, "error": "wait for text needs target and contains"}),
            },
            other => return json!({"ok": false, "error": format!("unknown wait kind {other:?}")}),
        };
        if hit {
            return json!({"ok": true, "type": "waited", "for": kind, "waited_ms": t0.elapsed().as_millis() as u64, "match": detail});
        }
        if t0.elapsed() >= timeout {
            return json!({"ok": false, "type": "waited", "for": kind, "error": "timeout", "waited_ms": t0.elapsed().as_millis() as u64, "last": detail});
        }
        std::thread::sleep(interval);
    }
}
