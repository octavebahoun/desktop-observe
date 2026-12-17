use crate::agent_state;
use crate::element_act as ea;
use crate::input;
use crate::target::{Found, Selector};
use serde_json::{json, Value};
use std::time::Duration;

// Actions. One JSON object per request, "action" picks the verb.
// Pointer verbs take coordinates or a "target" element selector
// (see target.rs); element verbs go through AT-SPI first and fall
// back to pointer/keyboard when the app does not implement them.
// Every result reports the strategy used, the element touched, and
// the agent cursor (agent_state). Full list in PROTOCOLE.md.

fn geti(v: &Value, k: &str) -> Option<i32> {
    v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64))).map(|x| x as i32)
}

fn gets<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str())
}

fn ok(action: &str, extra: Value) -> String {
    crate::tree::invalidate_memo();
    let mut v = json!({"ok": true, "type": "act_result", "action": action});
    if let (Some(o), Value::Object(e)) = (v.as_object_mut(), extra) {
        for (k, val) in e {
            o.insert(k, val);
        }
    }
    agent_state::inject(v.to_string())
}

fn err(action: &str, msg: impl std::fmt::Display) -> String {
    json!({"ok": false, "type": "act_result", "action": action, "error": msg.to_string()}).to_string()
}

async fn conn() -> Result<zbus::Connection, String> {
    crate::atspi_conn::conn()
        .await
        .ok_or_else(|| "accessibility bus unavailable".to_string())
}

async fn resolve(req: &Value) -> Result<(zbus::Connection, Found), String> {
    let sel = Selector::parse(req).ok_or("needs a target (ref, name, contains or role)")?;
    let c = conn().await?;
    let f = crate::target::resolve(&c, &sel).await?;
    Ok((c, f))
}

// Where inside an element to aim: "anchor" center (default) | left |
// right | top | bottom (a few pixels in from that edge: file names
// sit at the left of wide list rows), then dx/dy offsets. Read from
// the request or from the target object itself.
fn aim(req: &Value, f: &Found) -> (i32, i32) {
    let t = req.get("target").filter(|t| t.is_object());
    let pick = |k: &str| t.and_then(|t| t.get(k)).or_else(|| req.get(k));
    let anchor = pick("anchor").and_then(|v| v.as_str()).unwrap_or("center");
    let (cx, cy) = f.center();
    let inset = |len: i32| (len / 2).min(30);
    let (x, y) = match anchor {
        "left" => (f.x + inset(f.width), cy),
        "right" => (f.x + f.width - inset(f.width), cy),
        "top" => (cx, f.y + inset(f.height)),
        "bottom" => (cx, f.y + f.height - inset(f.height)),
        _ => (cx, cy),
    };
    let dx = pick("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let dy = pick("dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    (x + dx, y + dy)
}

// Point to act on: explicit x/y, else a point of the target element
// (see aim).
async fn point(req: &Value) -> Result<((i32, i32), Option<Found>), String> {
    if let (Some(x), Some(y)) = (geti(req, "x"), geti(req, "y")) {
        return Ok(((x, y), None));
    }
    let (c, f) = resolve(req).await?;
    if !f.has_area() {
        // Off-screen in a scrolled view: ask the toolkit to scroll it
        // in (Component.ScrollTo); GTK3 tree cells ignore that but
        // scroll to the cursor when they take the focus.
        let mut ext = (0, 0, 0, 0);
        for attempt in 0..2 {
            let done = if attempt == 0 {
                ea::scroll_into_view(&c, &f).await
            } else {
                ea::grab_focus(&c, &f).await
            };
            if !done {
                continue;
            }
            // Wait for the (animated) scroll to settle: same rectangle
            // twice in a row, at most ~1.2 s.
            let mut prev = (i32::MIN, 0, 0, 0);
            for _ in 0..15 {
                std::thread::sleep(Duration::from_millis(80));
                ext = crate::tree::extents(&c, &f.obj).await;
                if ext == prev && ext.2 > 0 {
                    break;
                }
                prev = ext;
            }
            if ext.2 > 0 && ext.3 > 0 {
                break;
            }
        }
        let (x, y, w, h) = ext;
        if w <= 0 || h <= 0 {
            return Err(format!("element {:?} ({}) has no on-screen rectangle", f.name, f.role));
        }
        let f2 = Found { x: f.offset.0 + x, y: f.offset.1 + y, width: w, height: h, ..f };
        return Ok((aim(req, &f2), Some(f2)));
    }
    Ok((aim(req, &f), Some(f)))
}

// Under Wayland an open menu is a surface of its own, at a place only the
// compositor knows: the mouse would land beside its items.
fn in_wayland_menu(f: &Found) -> bool {
    !crate::detect::is_x11() && f.role.contains("menu item")
}

fn el(f: &Option<Found>) -> Value {
    f.as_ref().map(|f| f.to_json()).unwrap_or(Value::Null)
}

fn modifiers(req: &Value) -> Vec<String> {
    match req.get("modifiers") {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        Some(Value::String(s)) => s.split('+').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
        _ => Vec::new(),
    }
}

async fn act_async(req: &Value) -> String {
    let action = gets(req, "action").unwrap_or("");
    match action {
        "move" => match point(req).await {
            Ok(((x, y), f)) => {
                agent_state::record_move(x, y);
                input::move_pointer(x, y);
                agent_state::inject(json!({"ok": true, "type": "act_result", "action": action, "element": el(&f)}).to_string())
            }
            Err(e) => err(action, e),
        },
        "click" | "double_click" | "triple_click" | "right_click" | "middle_click" => {
            let ((x, y), f) = match point(req).await {
                Ok(p) => p,
                Err(e) => return err(action, e),
            };
            let button = match action {
                "right_click" => 3,
                "middle_click" => 2,
                _ => geti(req, "button").unwrap_or(1),
            };
            let count = match action {
                "double_click" => 2,
                "triple_click" => 3,
                _ => geti(req, "count").unwrap_or(1),
            };
            let mods = modifiers(req);
            agent_state::record_click(x, y);
            if let Some(f) = f.as_ref().filter(|f| (button, count) == (1, 1) && mods.is_empty() && in_wayland_menu(f)) {
                let pressed = match conn().await {
                    Ok(c) => ea::press_auto(&c, f, None, "atspi").await,
                    Err(e) => Err(e),
                };
                return match pressed {
                    Ok(s) => ok(action, json!({"strategy": s, "element": f.to_json()})),
                    Err(e) => err(action, e),
                };
            }
            for m in &mods {
                input::key_down(m);
            }
            input::click_at(x, y, button, count);
            for m in mods.iter().rev() {
                input::key_up(m);
            }
            ok(action, json!({"strategy": "pointer", "x": x, "y": y, "button": button, "count": count, "element": el(&f)}))
        }
        "long_press" => {
            let ((x, y), f) = match point(req).await {
                Ok(p) => p,
                Err(e) => return err(action, e),
            };
            let ms = geti(req, "ms").unwrap_or(800).max(0) as u64;
            agent_state::record_action(x, y, "long_press");
            input::long_press_at(x, y, geti(req, "button").unwrap_or(1), ms);
            ok(action, json!({"x": x, "y": y, "ms": ms, "element": el(&f)}))
        }
        "drag" => {
            let from = match (geti(req, "x1"), geti(req, "y1")) {
                (Some(x), Some(y)) => Ok(((x, y), None)),
                _ => match req.get("from") {
                    Some(sel) => point(&json!({"target": sel})).await,
                    None => Err("drag needs x1,y1 or from".to_string()),
                },
            };
            let to = match (geti(req, "x2"), geti(req, "y2")) {
                (Some(x), Some(y)) => Ok(((x, y), None)),
                _ => match req.get("to") {
                    Some(sel) => point(&json!({"target": sel})).await,
                    None => Err("drag needs x2,y2 or to".to_string()),
                },
            };
            let (((x1, y1), ff), ((x2, y2), tf)) = match (from, to) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => return err(action, e),
            };
            input::drag_at(
                x1,
                y1,
                x2,
                y2,
                geti(req, "button").unwrap_or(1),
                geti(req, "steps").unwrap_or(0),
                geti(req, "hold_ms").unwrap_or(150).max(0) as u64,
                &modifiers(req),
            );
            agent_state::record_action(x2, y2, "drag");
            ok(action, json!({"from": {"x": x1, "y": y1}, "to": {"x": x2, "y": y2}, "from_element": el(&ff), "to_element": el(&tf)}))
        }
        "scroll" => {
            let p = if geti(req, "x").is_some() || req.get("target").is_some() || req.get("ref").is_some() {
                match point(req).await {
                    Ok((p, _)) => Some(p),
                    Err(e) => return err(action, e),
                }
            } else {
                None
            };
            let dir = gets(req, "direction").unwrap_or("down");
            let amount = geti(req, "amount").unwrap_or(3);
            if !input::scroll_at(p, dir, amount) {
                return err(action, "scroll failed (direction: up/down/left/right)");
            }
            if let Some((x, y)) = p {
                agent_state::record_action(x, y, "scroll");
            }
            ok(action, json!({"direction": dir, "amount": amount}))
        }
        "type" => {
            let Some(text) = gets(req, "text") else {
                return err(action, "type needs text");
            };
            let mut target = Value::Null;
            if Selector::parse(req).is_some() {
                // Focus the field first: AT-SPI focus, else click it.
                match resolve(req).await {
                    Ok((c, f)) => {
                        if !ea::grab_focus(&c, &f).await && f.has_area() {
                            let (cx, cy) = f.center();
                            input::click_at(cx, cy, 1, 1);
                        }
                        std::thread::sleep(Duration::from_millis(120));
                        if f.has_area() {
                            let (cx, cy) = f.center();
                            agent_state::record_action(cx, cy, "type");
                        }
                        target = f.to_json();
                    }
                    Err(e) => return err(action, e),
                }
            }
            input::type_text(text, geti(req, "delay_ms").unwrap_or(12).max(0) as u64);
            agent_state::record_type();
            ok(action, json!({"chars": text.chars().count(), "element": target}))
        }
        "key" => {
            let Some(key) = gets(req, "key") else {
                return err(action, "key needs key, e.g. \"ctrl+s\"");
            };
            let repeat = geti(req, "repeat").unwrap_or(1);
            if !input::press_key(key, repeat) {
                return err(action, format!("key {key:?} rejected by the input backend"));
            }
            agent_state::record_key();
            ok(action, json!({"key": key, "repeat": repeat}))
        }
        "key_down" | "key_up" => {
            let Some(key) = gets(req, "key") else {
                return err(action, "needs key");
            };
            let r = if action == "key_down" { input::key_down(key) } else { input::key_up(key) };
            if !r {
                return err(action, "rejected");
            }
            ok(action, json!({"key": key}))
        }
        "focus" => match resolve(req).await {
            Ok((c, f)) => {
                let mut strategy = "atspi:grab_focus";
                if !ea::grab_focus(&c, &f).await {
                    if !f.has_area() {
                        return err(action, "focus refused and element has no rectangle");
                    }
                    let (cx, cy) = f.center();
                    input::click_at(cx, cy, 1, 1);
                    strategy = "pointer";
                }
                if f.has_area() {
                    let (cx, cy) = f.center();
                    agent_state::record_action(cx, cy, "focus");
                }
                ok(action, json!({"strategy": strategy, "element": f.to_json()}))
            }
            Err(e) => err(action, e),
        },
        "activate" | "press" => match resolve(req).await {
            Ok((c, f)) => {
                let hint = gets(req, "press_action").or_else(|| gets(req, "action_name"));
                let strategy = match ea::press_auto(&c, &f, hint, gets(req, "strategy").unwrap_or("auto")).await {
                    Ok(s) => s,
                    Err(e) => return err(action, e),
                };
                if f.has_area() {
                    let (cx, cy) = f.center();
                    agent_state::record_click(cx, cy);
                }
                ok(action, json!({"strategy": strategy, "element": f.to_json()}))
            }
            Err(e) => err(action, e),
        },
        "set_text" | "insert_text" => {
            let Some(text) = gets(req, "text") else {
                return err(action, "needs text");
            };
            match resolve(req).await {
                Ok((c, f)) => {
                    let r = if action == "set_text" {
                        ea::set_text(&c, &f, text).await
                    } else {
                        ea::insert_text(&c, &f, text, geti(req, "position")).await
                    };
                    let strategy = match r {
                        Ok(()) => "atspi:editable_text",
                        Err(e) => {
                            // Keyboard fallback: focus, select all, type.
                            if !ea::grab_focus(&c, &f).await && f.has_area() {
                                let (cx, cy) = f.center();
                                input::click_at(cx, cy, 1, 1);
                            } else if !f.has_area() {
                                return err(action, e);
                            }
                            std::thread::sleep(Duration::from_millis(100));
                            if action == "set_text" {
                                input::press_key("ctrl+a", 1);
                            }
                            input::type_text(text, 12);
                            "keyboard"
                        }
                    };
                    if f.has_area() {
                        let (cx, cy) = f.center();
                        agent_state::record_action(cx, cy, action);
                    }
                    ok(action, json!({"strategy": strategy, "element": f.to_json()}))
                }
                Err(e) => err(action, e),
            }
        }
        "select_text" | "caret" => match resolve(req).await {
            Ok((c, f)) => {
                let r = if action == "caret" {
                    ea::set_caret(&c, &f, geti(req, "offset").unwrap_or(-1)).await
                } else {
                    ea::select_text(&c, &f, geti(req, "start").unwrap_or(0), geti(req, "end").unwrap_or(-1)).await
                };
                match r {
                    Ok(()) => ok(action, json!({"strategy": "atspi:text", "element": f.to_json()})),
                    Err(e) => err(action, e),
                }
            }
            Err(e) => err(action, e),
        },
        "select" => match resolve(req).await {
            Ok((c, f)) => {
                let strategy = match ea::select_in_parent(&c, &f).await {
                    Ok(()) => "atspi:selection".to_string(),
                    Err(e1) => match ea::do_action(&c, &f, Some("select")).await {
                        Ok(a) => format!("atspi:{a}"),
                        Err(_) if f.has_area() => {
                            let (cx, cy) = f.center();
                            input::click_at(cx, cy, 1, 1);
                            "pointer".to_string()
                        }
                        Err(_) => return err(action, e1),
                    },
                };
                ok(action, json!({"strategy": strategy, "element": f.to_json()}))
            }
            Err(e) => err(action, e),
        },
        "set_value" => {
            let Some(v) = req.get("value").and_then(|v| v.as_f64()) else {
                return err(action, "needs numeric value");
            };
            match resolve(req).await {
                Ok((c, f)) => match ea::set_value(&c, &f, v).await {
                    Ok(now) => ok(action, json!({"value": now, "element": f.to_json()})),
                    Err(e) => err(action, e),
                },
                Err(e) => err(action, e),
            }
        }
        "scroll_to" => match resolve(req).await {
            Ok((c, f)) => {
                if ea::scroll_into_view(&c, &f).await {
                    ok(action, json!({"element": f.to_json()}))
                } else {
                    err(action, "scroll_to refused by the app")
                }
            }
            Err(e) => err(action, e),
        },
        "menu" => {
            let c = match conn().await {
                Ok(c) => c,
                Err(e) => return err(action, e),
            };
            match crate::menu::menu_path(&c, req).await {
                Ok(v) => ok(action, v),
                Err(e) => err(action, e),
            }
        }
        "open_app" => open_app(req).await,
        "window" => match crate::window_act::window_act(req).await {
            Ok(v) => ok(action, v),
            Err(e) => err(action, e),
        },
        "" => err(action, "act needs an action"),
        other => err(other, format!("unknown action {other:?}; see PROTOCOLE.md for the list")),
    }
}

async fn open_app(req: &Value) -> String {
    let action = "open_app";
    let (cmd, resolved) = if let Some(c) = gets(req, "command") {
        (c.to_string(), Value::Null)
    } else if let Some(n) = gets(req, "name") {
        match crate::launch::find_desktop_app(n) {
            Some(app) => {
                let v = json!({"name": app.name, "desktop_file": app.file, "exec": app.exec});
                (app.exec, v)
            }
            None => return err(action, format!("no installed application matches {n:?}")),
        }
    } else {
        return err(action, "open_app needs command or name");
    };
    let before: Vec<u32> = if crate::detect::is_x11() {
        crate::x11_windows::snapshot().map(|d| d.windows.iter().map(|w| w.id).collect()).unwrap_or_default()
    } else {
        Vec::new()
    };
    let pid = match crate::launch::spawn(&cmd) {
        Ok(p) => p,
        Err(e) => return err(action, e),
    };
    let wait = req.get("wait").and_then(|v| v.as_bool()).unwrap_or(true);
    let mut window = Value::Null;
    if wait && crate::detect::is_x11() {
        let timeout = Duration::from_millis(req.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(10000));
        let t0 = std::time::Instant::now();
        while t0.elapsed() < timeout {
            std::thread::sleep(Duration::from_millis(150));
            if let Some(d) = crate::x11_windows::snapshot() {
                let new: Vec<_> = d.windows.iter().filter(|w| !before.contains(&w.id) && w.wtype == "normal").collect();
                if let Some(w) = new.iter().find(|w| w.pid as u32 == pid).or(new.last()) {
                    // Give focus to the new window (some WMs map it unfocused).
                    crate::x11_windows::apply(w.id, &crate::x11_windows::WinOp::Activate);
                    window = crate::window_act::win_json(w, Some(w.id));
                    break;
                }
            }
        }
        if window.is_null() {
            return err(action, format!("started {cmd:?} (pid {pid}) but no new window within {} ms", timeout.as_millis()));
        }
        // Let the toolkit register on the accessibility bus.
        std::thread::sleep(Duration::from_millis(300));
    }
    ok(action, json!({"command": cmd, "pid": pid, "app": resolved, "window": window}))
}

pub fn act(req: &Value) -> String {
    futures_lite::future::block_on(act_async(req))
}
