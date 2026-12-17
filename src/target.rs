use crate::join_all::join_all;
use crate::text_match::{contains_ci, name_score, role_matches, title_score};
use crate::tree::{RawTree, StateBits};
use atspi::proxy::accessible::ObjectRefExt;
use atspi::ObjectRefOwned;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

// Element targeting: turn a selector sent by the agent
//   {"ref": 12}
//   {"name": "Save", "role": "push button", "app": "mousepad", "nth": 0}
//   {"contains": "Incr", "window": "Compteur"}
// into one live AT-SPI object with its screen rectangle.
// Search order: the focused window, then the other windows of the
// focused app (popup menus, dialogs), then every other app (unless
// "scope":"focused"). Showing elements win over hidden ones.

#[derive(Clone, Default, Debug)]
pub struct Selector {
    pub r#ref: Option<usize>,
    pub name: Option<String>,
    pub contains: Option<String>,
    pub role: Option<String>,
    pub app: Option<String>,
    pub window: Option<String>,
    pub nth: usize,
    pub showing_only: bool,
    pub exact: bool,
    pub focused_only: bool,
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string())
}

impl Selector {
    // Accepts {"target": {...}} or the selector keys at top level
    // ("name" for compatibility with the first protocol).
    pub fn parse(req: &Value) -> Option<Selector> {
        let t = match req.get("target") {
            Some(t) if t.is_object() => t,
            Some(Value::Number(n)) => {
                return Some(Selector {
                    r#ref: n.as_u64().map(|x| x as usize),
                    ..Default::default()
                })
            }
            _ => req,
        };
        let sel = Selector {
            r#ref: t.get("ref").and_then(|x| x.as_u64()).map(|x| x as usize),
            name: s(t, "name"),
            contains: s(t, "contains"),
            role: s(t, "role"),
            app: s(t, "app"),
            window: s(t, "window"),
            nth: t.get("nth").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
            showing_only: t.get("showing").and_then(|x| x.as_bool()).unwrap_or(false),
            exact: t.get("exact").and_then(|x| x.as_bool()).unwrap_or(false),
            focused_only: s(t, "scope").as_deref() == Some("focused"),
        };
        if sel.r#ref.is_none() && sel.name.is_none() && sel.contains.is_none() && sel.role.is_none() {
            return None;
        }
        Some(sel)
    }

    pub fn describe(&self) -> String {
        let mut parts = Vec::new();
        if let Some(r) = self.r#ref { parts.push(format!("ref={r}")); }
        if let Some(n) = &self.name { parts.push(format!("name={n:?}")); }
        if let Some(n) = &self.contains { parts.push(format!("contains={n:?}")); }
        if let Some(n) = &self.role { parts.push(format!("role={n:?}")); }
        if let Some(n) = &self.app { parts.push(format!("app={n:?}")); }
        if let Some(n) = &self.window { parts.push(format!("window={n:?}")); }
        if self.nth > 0 { parts.push(format!("nth={}", self.nth)); }
        parts.join(" ")
    }
}

#[derive(Clone)]
pub struct FrameInfo {
    pub obj: ObjectRefOwned,
    pub app: String,
    pub pid: i32,
    pub title: String,
    pub role: String,
    pub states: StateBits,
    pub in_focused_app: bool,
    pub focused: bool,
    pub offset: (i32, i32),
}

#[derive(Clone)]
pub struct Found {
    pub obj: ObjectRefOwned,
    pub name: String,
    pub role: String,
    pub app: String,
    pub window: String,
    pub pid: i32,
    pub states: StateBits,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub offset: (i32, i32),
}

impl Found {
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.width / 2, self.y + self.height / 2)
    }
    pub fn has_area(&self) -> bool {
        self.width > 0 && self.height > 0
    }
    // X11: the element is showing, on screen, and the topmost window
    // under its center belongs to its app (not covered by another
    // window), so a real pointer click lands on it.
    pub fn clickable(&self) -> bool {
        if !crate::detect::is_x11() || !self.has_area() || (self.states.known && !self.states.showing) {
            return false;
        }
        let (cx, cy) = self.center();
        let Some(d) = crate::x11_windows::snapshot() else {
            return false;
        };
        if cx < 0 || cy < 0 || cx >= d.screen_w || cy >= d.screen_h {
            return false;
        }
        let top = d.windows.iter().rev().find(|w| {
            !w.minimized
                && (w.desktop == d.current_desktop || w.desktop < 0)
                && cx >= w.x
                && cy >= w.y
                && cx < w.x + w.width
                && cy < w.y + w.height
        });
        match top {
            Some(w) => w.pid == self.pid || self.pid == 0,
            // Nothing managed there: an override-redirect popup (menu).
            None => true,
        }
    }
    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "name": self.name, "role": self.role, "app": self.app, "window": self.window,
            "x": self.x, "y": self.y, "width": self.width, "height": self.height,
            "showing": self.states.showing, "sensitive": self.states.sensitive,
            "focused": self.states.focused, "selected": self.states.selected,
            "checked": self.states.checked, "expanded": self.states.expanded,
        })
    }
}

// The window the user/agent is on: pid, title.
pub async fn active_window() -> Option<(i32, String)> {
    if crate::detect::is_x11() {
        let desk = crate::x11_windows::snapshot()?;
        let id = desk.active?;
        let w = desk.windows.iter().find(|w| w.id == id)?;
        return Some((w.pid, w.title.clone()));
    }
    let m = crate::focus_gnome::windows().await.into_iter().find(|w| w.focused)?;
    Some((m.pid, m.title))
}

type AppItem = Option<(String, i32, Vec<ObjectRefOwned>)>;

// Apps that stopped answering (deadlocked accessibility, modal loop
// inside an AT-SPI call...) are skipped for a while so one frozen app
// does not slow every observe down by the call timeout.
static FROZEN: std::sync::Mutex<Vec<(String, std::time::Instant)>> = std::sync::Mutex::new(Vec::new());
const FROZEN_FOR: std::time::Duration = std::time::Duration::from_secs(20);

fn is_frozen(bus: &str) -> bool {
    match FROZEN.lock() {
        Ok(mut g) => {
            g.retain(|(_, t)| t.elapsed() < FROZEN_FOR);
            g.iter().any(|(b, _)| b == bus)
        }
        Err(_) => false,
    }
}

fn mark_frozen(bus: &str) {
    if let Ok(mut g) = FROZEN.lock() {
        g.push((bus.to_string(), std::time::Instant::now()));
    }
}

// Bus names currently skipped as unresponsive (reported by observe).
pub fn frozen_apps() -> Vec<String> {
    FROZEN.lock().map(|g| g.iter().map(|(b, _)| b.clone()).collect()).unwrap_or_default()
}

// Every top-level AT-SPI window (frame, dialog, popup) of every app,
// with app name and pid, the focused one flagged.
pub async fn frames(conn: &zbus::Connection) -> Vec<FrameInfo> {
    let Some(root) = crate::atspi_conn::root(conn).await else {
        return Vec::new();
    };
    let Ok(apps) = root.get_children().await else {
        return Vec::new();
    };
    let mut futs: Vec<BoxFut<AppItem>> = Vec::new();
    for app_ref in apps {
        let conn = conn.clone();
        futs.push(Box::pin(async move {
            let bus = app_ref.name_as_str().unwrap_or("").to_string();
            if is_frozen(&bus) {
                return None;
            }
            let probe = crate::atspi_conn::with_timeout(std::time::Duration::from_millis(1200), async {
                let proxy = app_ref.as_accessible_proxy(&conn).await.ok()?;
                let name = proxy.name().await.ok()?;
                Some((proxy, name))
            })
            .await;
            let Some(Some((proxy, name))) = probe else {
                mark_frozen(&bus);
                return None;
            };
            if crate::filter::ignored(&name) || name == "gnome-shell" {
                return None;
            }
            let pid = match app_ref.name_as_str() {
                Some(b) => crate::atspi_conn::pid_of_bus_name(&conn, b).await.unwrap_or(0),
                None => 0,
            };
            let children = proxy.get_children().await.ok()?;
            crate::tree::probe_window_coords(&conn, &bus).await;
            Some((name.trim().to_string(), pid, children))
        }));
    }
    let apps = join_all(futs).await;
    let mut jobs: Vec<(String, i32, ObjectRefOwned)> = Vec::new();
    for (name, pid, children) in apps.into_iter().flatten() {
        for c in children {
            jobs.push((name.clone(), pid, c));
        }
    }
    let mut futs2: Vec<BoxFut<crate::tree::NodeInfo>> = Vec::new();
    for (_, _, obj) in &jobs {
        let conn = conn.clone();
        let obj = obj.clone();
        futs2.push(Box::pin(async move { crate::tree::fetch_node(&conn, &obj).await }));
    }
    let infos = join_all(futs2).await;
    let active = active_window().await;
    let mut out: Vec<FrameInfo> = jobs
        .into_iter()
        .zip(infos)
        .map(|((app, pid, obj), info)| FrameInfo {
            obj,
            app,
            pid,
            title: info.name.trim().to_string(),
            role: info.role,
            states: info.states,
            in_focused_app: false,
            focused: false,
            offset: (0, 0),
        })
        .collect();
    if crate::detect::is_x11() {
        x11_window_offsets(&mut out);
    } else {
        wayland_window_offsets(conn, &mut out).await;
    }
    if let Some((apid, atitle)) = active {
        let mut best: Option<(usize, f64)> = None;
        for (i, f) in out.iter_mut().enumerate() {
            if f.pid == apid && apid != 0 {
                f.in_focused_app = true;
                let sc = if f.title == atitle {
                    2.0
                } else {
                    title_score(&f.title, &atitle) + if f.states.known && f.states.showing { 0.01 } else { 0.0 }
                };
                if best.map(|b| sc > b.1).unwrap_or(true) {
                    best = Some((i, sc));
                }
            }
        }
        if let Some((i, _)) = best {
            out[i].focused = true;
        }
    }
    out
}

// Wayland apps only know window-relative coordinates: each frame gets
// the origin of its Mutter window (same process or title, best title).
async fn wayland_window_offsets(conn: &zbus::Connection, out: &mut [FrameInfo]) {
    let wins = crate::focus_gnome::windows().await;
    for f in out.iter_mut() {
        let score = |title: &str| if title == f.title { 2.0 } else { title_score(&f.title, title) };
        let best = wins
            .iter()
            .filter(|w| w.pid == f.pid || w.title == f.title)
            .max_by(|a, b| score(&a.title).total_cmp(&score(&b.title)));
        if let Some(w) = best {
            f.offset = w.origin(crate::tree::extents(conn, &f.obj).await);
        }
    }
}

// GTK4 frames on X11: window-relative coordinates, so the frame gets
// the screen origin of its X window. For client-side decorated
// windows the origin is the client area minus the shadow margins
// (_GTK_FRAME_EXTENTS) and GTK4's resize border, measured at 12 px on
// GTK 4.18 (DESKTOP_OBSERVE_GTK4_INSET overrides). Header bar
// widgets are reported a few px off by GTK itself: actions on such
// apps go through AT-SPI first (see element_act::press_auto).
fn x11_window_offsets(out: &mut [FrameInfo]) {
    let need: Vec<usize> = (0..out.len())
        .filter(|i| out[*i].obj.name_as_str().and_then(crate::tree::window_coords_known) == Some(true))
        .collect();
    if need.is_empty() {
        return;
    }
    let Some(desk) = crate::x11_windows::snapshot() else {
        return;
    };
    let inset: i32 = std::env::var("DESKTOP_OBSERVE_GTK4_INSET")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    for i in need {
        let f = &out[i];
        let mut best: Option<(&crate::x11_windows::XWin, f64)> = None;
        for w in desk.windows.iter().filter(|w| w.pid == f.pid && f.pid != 0) {
            let sc = if w.title == f.title { 2.0 } else { title_score(&f.title, &w.title) };
            if best.map(|b| sc > b.1).unwrap_or(true) {
                best = Some((w, sc));
            }
        }
        if let Some((w, _)) = best {
            let (l, _, t, _) = w.frame_extents;
            let (ix, iy) = if l > 0 || t > 0 { (inset, inset) } else { (0, 0) };
            out[i].offset = (w.x + l - ix, w.y + t - iy);
        }
    }
}

struct Cand {
    obj: ObjectRefOwned,
    name: String,
    role: String,
    states: StateBits,
    score: u32,
}

fn collect(tree: &RawTree, sel: &Selector, out: &mut Vec<Cand>) {
    let mut ok = true;
    let mut score = 10u32;
    if let Some(r) = &sel.role {
        ok &= role_matches(&tree.role, r);
    }
    if ok {
        if let Some(n) = &sel.name {
            let sc = name_score(&tree.name, n, !sel.exact);
            ok &= sc > 0;
            score = sc;
        }
    }
    if ok {
        if let Some(c) = &sel.contains {
            ok &= !tree.name.trim().is_empty() && contains_ci(&tree.name, c);
        }
    }
    if ok && sel.showing_only && tree.states.known && !tree.states.showing {
        ok = false;
    }
    // Skip unnamed matches on role-only selectors? No: "the text
    // field" by role alone is a valid target.
    if ok {
        if let Some(o) = &tree.obj_ref {
            out.push(Cand {
                obj: o.clone(),
                name: tree.name.trim().to_string(),
                role: tree.role.clone(),
                states: tree.states,
                score,
            });
        }
    }
    for c in &tree.children {
        collect(c, sel, out);
    }
}

fn frame_order(frames: &[FrameInfo], sel: &Selector) -> Vec<Vec<FrameInfo>> {
    // Groups searched in order; the first group with a match wins.
    let pass = |f: &FrameInfo| -> bool {
        if let Some(a) = &sel.app {
            if !contains_ci(&f.app, a) {
                return false;
            }
        }
        if let Some(w) = &sel.window {
            if !contains_ci(&f.title, w) {
                return false;
            }
        }
        true
    };
    let mut g1: Vec<FrameInfo> = Vec::new();
    let mut g2: Vec<FrameInfo> = Vec::new();
    for f in frames.iter().filter(|f| pass(f)) {
        if f.focused {
            g1.insert(0, f.clone());
        } else if f.in_focused_app && (!f.states.known || f.states.showing) {
            g1.push(f.clone());
        } else if !sel.focused_only && (sel.app.is_some() || sel.window.is_some() || !f.states.known || f.states.showing) {
            g2.push(f.clone());
        }
    }
    // Hidden frames of the focused app (closed popups) last.
    if sel.app.is_none() && sel.window.is_none() {
        let mut g3: Vec<FrameInfo> = frames
            .iter()
            .filter(|f| f.in_focused_app && !f.focused && f.states.known && !f.states.showing)
            .cloned()
            .collect();
        g3.retain(|f| pass(f));
        return vec![g1, g2, g3];
    }
    vec![g1, g2]
}

pub async fn resolve_all(conn: &zbus::Connection, sel: &Selector, limit: usize) -> Vec<Found> {
    let all = frames(conn).await;
    let groups = frame_order(&all, sel);
    for group in groups {
        if group.is_empty() {
            continue;
        }
        let mut futs: Vec<BoxFut<RawTree>> = Vec::new();
        for f in &group {
            let conn = conn.clone();
            let obj = f.obj.clone();
            futs.push(Box::pin(async move { crate::tree::fetch_full_tree(&conn, &obj).await }));
        }
        let trees = join_all(futs).await;
        let mut cands: Vec<(usize, usize, Cand)> = Vec::new();
        for (fi, t) in trees.iter().enumerate() {
            let mut cs = Vec::new();
            collect(t, sel, &mut cs);
            for (di, c) in cs.into_iter().enumerate() {
                cands.push((fi, di, c));
            }
        }
        if cands.is_empty() {
            continue;
        }
        // Showing first, then best name score, then window, then
        // document order.
        cands.sort_by(|a, b| {
            let sa = !a.2.states.known || a.2.states.showing;
            let sb = !b.2.states.known || b.2.states.showing;
            sb.cmp(&sa)
                .then(b.2.score.cmp(&a.2.score))
                .then(a.0.cmp(&b.0))
                .then(a.1.cmp(&b.1))
        });
        let mut out = Vec::new();
        for (fi, _, c) in cands.into_iter().skip(sel.nth).take(limit.max(1)) {
            let f = &group[fi];
            let (x, y, w, h) = crate::tree::extents(conn, &c.obj).await;
            out.push(Found {
                obj: c.obj,
                name: c.name,
                role: c.role,
                app: f.app.clone(),
                window: f.title.clone(),
                pid: f.pid,
                states: c.states,
                x: f.offset.0 + x,
                y: f.offset.1 + y,
                width: w,
                height: h,
                offset: f.offset,
            });
        }
        return out;
    }
    Vec::new()
}

// One element. A ref is tried first; when its object is gone or now
// holds another widget, the ref's role+name+app are searched again.
pub async fn resolve(conn: &zbus::Connection, sel: &Selector) -> Result<Found, String> {
    if let Some(r) = sel.r#ref {
        let Some(e) = crate::registry::get(r) else {
            return Err(format!("unknown ref {r}: observe again (refs reset on every observe)"));
        };
        let info = crate::tree::fetch_node(conn, &e.obj).await;
        if info.states.known && info.role == e.role && info.name.trim() == e.name {
            let (x, y, w, h) = crate::tree::extents(conn, &e.obj).await;
            return Ok(Found {
                obj: e.obj,
                name: e.name,
                role: e.role,
                app: e.app,
                window: String::new(),
                pid: e.pid,
                states: info.states,
                x: e.offset.0 + x,
                y: e.offset.1 + y,
                width: w,
                height: h,
                offset: e.offset,
            });
        }
        let again = Selector {
            name: if e.name.is_empty() { None } else { Some(e.name.clone()) },
            role: Some(e.role.clone()),
            app: Some(e.app.clone()),
            exact: true,
            ..Default::default()
        };
        return resolve_all(conn, &again, 1)
            .await
            .into_iter()
            .next()
            .ok_or_else(|| format!("ref {r} is stale and {} was not found again", again.describe()));
    }
    resolve_all(conn, sel, 1)
        .await
        .into_iter()
        .next()
        .ok_or_else(|| format!("no element matches {}", sel.describe()))
}

pub fn register(f: &Found) -> usize {
    crate::registry::push(crate::registry::Entry {
        obj: f.obj.clone(),
        name: f.name.clone(),
        role: f.role.clone(),
        app: f.app.clone(),
        pid: f.pid,
        offset: f.offset,
    })
}
