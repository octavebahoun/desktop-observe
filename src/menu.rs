use crate::target::{Found, Selector};
use crate::text_match::{name_score, role_matches};
use crate::tree::RawTree;
use serde_json::{json, Value};
use std::time::Duration;

// Menu navigation: {"type":"act","action":"menu","path":["File","Save As"]}
// Each step is resolved inside the previous step's subtree first
// (submenus are children of their menu in GTK/Qt), then anywhere in
// the focused app, showing items first. Menus are re-resolved after
// every step because toolkits rebuild them when they open (GTK3
// GMenuModel menus: old object refs die). Each step is pressed via
// the AT-SPI action, with a pointer click as fallback.

fn is_menu_role(role: &str) -> bool {
    role == "menu" || role_matches(role, "menu item")
}

type Hit = (u32, bool, atspi::ObjectRefOwned, String, String, crate::tree::StateBits);

fn best_in(tree: &RawTree, step: &str) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    fn walk(t: &RawTree, step: &str, best: &mut Option<Hit>) {
        if is_menu_role(&t.role) {
            let sc = name_score(&t.name, step, true);
            if sc > 0 {
                if let Some(o) = &t.obj_ref {
                    let showing = !t.states.known || t.states.showing;
                    // A hidden item must match by name, not loosely.
                    if !showing && sc < 80 {
                        for c in &t.children {
                            walk(c, step, best);
                        }
                        return;
                    }
                    let better = match best {
                        None => true,
                        Some((bs, bsh, ..)) => (showing, sc) > (*bsh, *bs),
                    };
                    if better {
                        *best = Some((sc, showing, o.clone(), t.name.trim().to_string(), t.role.clone(), t.states));
                    }
                }
            }
        }
        for c in &t.children {
            walk(c, step, best);
        }
    }
    walk(tree, step, &mut best);
    best
}

async fn resolve_step(conn: &zbus::Connection, step: &str, within: Option<&Found>, app: Option<&str>) -> Option<Found> {
    if let Some(parent) = within {
        let tree = crate::tree::fetch_full_tree(conn, &parent.obj).await;
        // Skip the parent itself (same name possible).
        let mut best: Option<Hit> = None;
        for c in &tree.children {
            if let Some(b) = best_in(c, step) {
                let better = match &best {
                    None => true,
                    Some((bs, bsh, ..)) => (b.1, b.0) > (*bsh, *bs),
                };
                if better {
                    best = Some(b);
                }
            }
        }
        if let Some((_, _, obj, name, role, states)) = best {
            let (x, y, w, h) = crate::tree::extents(conn, &obj).await;
            return Some(Found {
                obj,
                name,
                role,
                app: parent.app.clone(),
                window: parent.window.clone(),
                pid: parent.pid,
                states,
                x: parent.offset.0 + x,
                y: parent.offset.1 + y,
                width: w,
                height: h,
                offset: parent.offset,
            });
        }
    }
    for role in ["menu", "menu item"] {
        let sel = Selector {
            name: Some(step.to_string()),
            role: Some(role.to_string()),
            app: app.map(|a| a.to_string()),
            ..Default::default()
        };
        let found = crate::target::resolve_all(conn, &sel, 4).await;
        // Prefer showing; resolve_all already sorts showing first.
        if let Some(f) = found.into_iter().next() {
            return Some(f);
        }
    }
    None
}

async fn press(conn: &zbus::Connection, f: &Found, last: bool) -> Result<String, String> {
    if last {
        // The final item may open a modal dialog: see press_auto.
        return crate::element_act::press_auto(conn, f, None, "auto").await;
    }
    match crate::element_act::do_action(conn, f, None).await {
        Ok(a) => Ok(format!("atspi:{a}")),
        Err(e) => {
            if f.has_area() && f.states.showing {
                let (cx, cy) = f.center();
                crate::input::click_at(cx, cy, 1, 1);
                crate::agent_state::record_click(cx, cy);
                Ok("pointer".into())
            } else {
                Err(e)
            }
        }
    }
}

pub async fn menu_path(conn: &zbus::Connection, req: &Value) -> Result<Value, String> {
    let path: Vec<String> = match req.get("path") {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
        Some(Value::String(s)) => s.split('>').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
        _ => return Err("menu needs path: [\"File\",\"Save As\"] or \"File > Save As\"".into()),
    };
    if path.is_empty() {
        return Err("empty menu path".into());
    }
    let app = req.get("app").and_then(|v| v.as_str());
    let delay = req.get("step_ms").and_then(|v| v.as_u64()).unwrap_or(350);
    let mut prev: Option<Found> = None;
    let mut steps = Vec::new();
    for (i, step) in path.iter().enumerate() {
        let last = i + 1 == path.len();
        let mut found = None;
        // Retry briefly: a submenu can take a moment to populate.
        for _ in 0..6 {
            found = resolve_step(conn, step, prev.as_ref(), app).await;
            if found.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let Some(f) = found else {
            // Tell the agent what the open menu offers, then close the
            // menus this request opened so the app is left as found.
            let mut avail: Vec<String> = Vec::new();
            if let Some(p) = &prev {
                let tree = crate::tree::fetch_full_tree(conn, &p.obj).await;
                fn names(t: &RawTree, out: &mut Vec<String>) {
                    if is_menu_role(&t.role) && t.states.showing && !t.name.trim().is_empty() {
                        out.push(t.name.trim().to_string());
                    }
                    for c in &t.children {
                        names(c, out);
                    }
                }
                for c in &tree.children {
                    names(c, &mut avail);
                }
            }
            if i > 0 {
                crate::input::press_key("Escape", i as i32);
            }
            return Err(format!(
                "menu step {:?} not found (after {:?}); open menu offers: {:?}",
                step,
                &path[..i],
                avail
            ));
        };
        // An intermediate step already open (expanded) is not toggled.
        let strategy = if !last && f.states.expanded {
            "already-open".to_string()
        } else {
            press(conn, &f, last).await.map_err(|e| format!("menu step {step:?}: {e}"))?
        };
        if f.has_area() {
            let (cx, cy) = f.center();
            crate::agent_state::record_action(cx, cy, "menu");
        }
        steps.push(json!({"step": step, "name": f.name, "role": f.role, "strategy": strategy, "x": f.x, "y": f.y}));
        crate::tree::invalidate_memo();
        std::thread::sleep(Duration::from_millis(delay));
        prev = Some(f);
    }
    Ok(json!({"steps": steps}))
}
