use crate::join_all::join_all;
use crate::json::esc;
use atspi::connection::common::events::{
    FocusEvents, KeyboardEvents, MouseEvents, ObjectEvents, WindowEvents,
};
use atspi::proxy::accessible::ObjectRefExt;
use atspi::{AccessibilityConnection, ObjectRefOwned, State};
use std::future::Future;
use std::pin::Pin;
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::Instant;

// Native AT-SPI observe (works on Wayland and X11): desktop apps with
// ALL their windows (title + focused flag each), over D-Bus.
// No subprocess, no Python.
// The bus connection is opened on the first call and kept for the
// whole server lifetime; later calls only create cheap local proxies.
// App queries run concurrently in two phases: (1) app name + children
// refs, (2) title + focused state of every child window.
// Set DESKTOP_OBSERVE_PROFILE=1 to log per-phase/per-app timings to stderr.
static ATSPICONN: OnceLock<AccessibilityConnection> = OnceLock::new();

async fn atspi() -> Option<&'static AccessibilityConnection> {
    if let Some(c) = ATSPICONN.get() {
        return Some(c);
    }
    match AccessibilityConnection::new().await {
        Ok(c) => {
            // Silent screen-reader posture: declare accessibility enabled
            // and register as an event listener (like Orca, minus speech).
            // Some Electron apps only build their AX tree once a listener
            // exists. The event stream itself is not drained yet.
            let _ = atspi::connection::set_session_accessibility(true).await;
            let _ = c.register_event::<KeyboardEvents>().await;
            let _ = c.register_event::<MouseEvents>().await;
            let _ = c.register_event::<ObjectEvents>().await;
            let _ = c.register_event::<WindowEvents>().await;
            let _ = c.register_event::<FocusEvents>().await;
            let _ = ATSPICONN.set(c);
            ATSPICONN.get()
        }
        Err(_) => None,
    }
}

type Phase1Item = Option<(String, Vec<ObjectRefOwned>, u128)>;
type WindowInfo = (
    String,
    bool,
    Option<crate::focus_gnome::MutterWindow>,
    Vec<crate::tree::Element>,
    bool,
);

struct WinEntry {
    title: String,
    focused: bool,
    meta: Option<crate::focus_gnome::MutterWindow>,
    frame: ObjectRefOwned,
}
type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

// Token-overlap similarity (Jaccard): AT-SPI and Mutter titles for the
// same window differ (media suffixes, spinner glyphs), exact equality
// is too fragile to match them.
fn title_score(a: &str, b: &str) -> f64 {
    let sa: HashSet<&str> = a.split_whitespace().collect();
    let sb: HashSet<&str> = b.split_whitespace().collect();
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count() as f64;
    inter / union
}

pub(crate) fn profile_on() -> bool {
    std::env::var_os("DESKTOP_OBSERVE_PROFILE").is_some()
}

async fn collect() -> Vec<(String, Vec<WindowInfo>)> {
    let mut out: Vec<(String, Vec<WindowInfo>)> = Vec::new();
    let Some(atspi) = atspi().await else {
        return out;
    };
    let conn = atspi.connection().clone();
    let t_root = Instant::now();
    let Ok(root) = atspi.root_accessible_on_registry().await else {
        return out;
    };
    let Ok(apps) = root.get_children().await else {
        return out;
    };
    let root_ms = t_root.elapsed().as_millis();

    // Phase 1: name + children refs of every app, concurrently.
    let mut futs1: Vec<BoxFut<Phase1Item>> = Vec::new();
    for app_ref in &apps {
        let conn = conn.clone();
        let app_ref = app_ref.clone();
        futs1.push(Box::pin(async move {
            let t0 = Instant::now();
            let proxy = app_ref.as_accessible_proxy(&conn).await.ok()?;
            let name = proxy.name().await.ok()?;
            if crate::filter::ignored(&name) {
                return None;
            }
            let children = proxy.get_children().await.ok()?;
            Some((name, children, t0.elapsed().as_millis()))
        }));
    }
    let t_ph1 = Instant::now();
    let phase1 = join_all(futs1).await;
    let ph1_ms = t_ph1.elapsed().as_millis();

    // Phase 2: title + focused state of every child window, concurrently.
    let mut jobs: Vec<(usize, ObjectRefOwned)> = Vec::new();
    for (i, item) in phase1.iter().enumerate() {
        if let Some((_, children, _)) = item {
            for child in children.iter() {
                jobs.push((i, child.clone()));
            }
        }
    }
    let mut futs2: Vec<BoxFut<Option<(String, bool, u128)>>> = Vec::new();
    for (_, child_ref) in &jobs {
        let conn = conn.clone();
        let child_ref = child_ref.clone();
        futs2.push(Box::pin(async move {
            let t0 = Instant::now();
            let proxy = child_ref.as_accessible_proxy(&conn).await.ok()?;
            let name = proxy.name().await.ok()?;
            let focused = proxy
                .get_state()
                .await
                .map(|s| s.contains(State::Focused))
                .unwrap_or(false);
            Some((name, focused, t0.elapsed().as_millis()))
        }));
    }
    let t_ph2 = Instant::now();
    let results = join_all(futs2).await;
    let ph2_ms = t_ph2.elapsed().as_millis();

    if profile_on() {
        eprintln!(
            "[profile] root={root_ms}ms phase1={ph1_ms}ms phase2={ph2_ms}ms"
        );
        let mut p1: Vec<(u128, String)> = phase1
            .iter()
            .filter_map(|item| item.as_ref().map(|(n, _, ms)| (*ms, n.clone())))
            .collect();
        p1.sort_by(|a, b| b.0.cmp(&a.0));
        for (ms, name) in p1.iter().take(5) {
            eprintln!("[profile] phase1 {ms}ms {name}");
        }
        let mut p2: Vec<(u128, String)> = jobs
            .iter()
            .zip(results.iter())
            .filter_map(|((idx, _), res)| {
                res.as_ref().map(|(_, _, ms)| {
                    let app = phase1
                        .get(*idx)
                        .and_then(|it| it.as_ref())
                        .map(|(n, _, _)| n.clone())
                        .unwrap_or_default();
                    (*ms, app)
                })
            })
            .collect();
        p2.sort_by(|a, b| b.0.cmp(&a.0));
        for (ms, name) in p2.iter().take(5) {
            eprintln!("[profile] phase2 {ms}ms {name}");
        }
    }

    // Mutter (via the GNOME Shell extension) is authoritative for the
    // focused window; the AT-SPI frame state is only a fallback.
    let focused_pid = crate::focus_gnome::focused_pid().await;
    let mutter_windows = crate::focus_gnome::windows().await;
    let mut used = vec![false; mutter_windows.len()];
    let mut entries_by_app: Vec<Vec<WinEntry>> =
        (0..phase1.len()).map(|_| Vec::new()).collect();
    for ((idx, frame_ref), res) in jobs.iter().zip(results.iter()) {
        if let Some((title, focused, _)) = res {
            let t = title.trim();
            if !t.is_empty() {
                let meta = mutter_windows
                    .iter()
                    .enumerate()
                    .filter(|(mi, _)| !used[*mi])
                    .map(|(mi, w)| (mi, w, title_score(t, &w.title)))
                    .filter(|(_, _, s)| *s > 0.5)
                    .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
                    .map(|(mi, w, _)| {
                        used[mi] = true;
                        w.clone()
                    });
                let eff_focused = if !mutter_windows.is_empty() || focused_pid.is_some() {
                    match (&meta, focused_pid) {
                        (Some(m), Some(fp)) => m.pid == fp,
                        _ => false,
                    }
                } else {
                    *focused
                };
                entries_by_app[*idx].push(WinEntry {
                    title: t.to_string(),
                    focused: eff_focused,
                    meta,
                    frame: frame_ref.clone(),
                });
            }
        }
    }
    // Phase 3: pruned accessibility tree of every window, concurrently.
    let t_ph3 = Instant::now();
    let mut ex_futs: Vec<BoxFut<(usize, usize, Vec<crate::tree::Element>, bool)>> = Vec::new();
    for (ai, entries) in entries_by_app.iter().enumerate() {
        // The shell's Main stage tree is enormous and not app content.
        let skip_tree = phase1
            .get(ai)
            .and_then(|it| it.as_ref())
            .map(|(n, _, _)| n == "gnome-shell")
            .unwrap_or(false);
        for (wi, entry) in entries.iter().enumerate() {
            // Tree extraction is expensive on Electron apps: only the
            // focused window's content is extracted by default.
            if skip_tree || !entry.focused {
                ex_futs.push(Box::pin(async move { (ai, wi, Vec::new(), false) }));
                continue;
            }
            let conn = conn.clone();
            let frame = entry.frame.clone();
            let offset = entry
                .meta
                .as_ref()
                .map(|m| (m.x, m.y))
                .unwrap_or((0, 0));
            ex_futs.push(Box::pin(async move {
                let (els, tr) = crate::tree::extract_window(&conn, &frame, offset).await;
                (ai, wi, els, tr)
            }));
        }
    }
    let extractions = join_all(ex_futs).await;
    let ph3_ms = t_ph3.elapsed().as_millis();
    if profile_on() {
        eprintln!("[profile] phase3={ph3_ms}ms");
    }
    let mut extracted: Vec<Vec<(Vec<crate::tree::Element>, bool)>> = entries_by_app
        .iter()
        .map(|es| vec![(Vec::new(), false); es.len()])
        .collect();
    for (ai, wi, els, tr) in extractions {
        extracted[ai][wi] = (els, tr);
    }
    let mut windows_by_app: Vec<Vec<WindowInfo>> = Vec::new();
    for (ai, entries) in entries_by_app.into_iter().enumerate() {
        let mut wins = Vec::new();
        for (wi, entry) in entries.into_iter().enumerate() {
            let (els, tr) = extracted[ai][wi].clone();
            wins.push((entry.title, entry.focused, entry.meta, els, tr));
        }
        windows_by_app.push(wins);
    }
    for (i, item) in phase1.iter().enumerate() {
        if let Some((app_name, _, _)) = item {
            if !windows_by_app[i].is_empty() {
                out.push((app_name.trim().to_string(), windows_by_app[i].clone()));
            }
        }
    }
    out
}

// All frames, the focused-frame guess (best title match against the
// Mutter focused window), and that window's screen offset.
async fn frame_candidates(
    conn: &zbus::Connection,
) -> (Vec<ObjectRefOwned>, Option<ObjectRefOwned>, (i32, i32)) {
    let Some(atspi) = atspi().await else {
        return (Vec::new(), None, (0, 0));
    };
    let Ok(root) = atspi.root_accessible_on_registry().await else {
        return (Vec::new(), None, (0, 0));
    };
    let Ok(apps) = root.get_children().await else {
        return (Vec::new(), None, (0, 0));
    };
    let focused_pid = crate::focus_gnome::focused_pid().await;
    let mutter_windows = crate::focus_gnome::windows().await;
    let fmeta = mutter_windows
        .iter()
        .find(|w| Some(w.pid) == focused_pid)
        .cloned();
    let offset = fmeta.as_ref().map(|m| (m.x, m.y)).unwrap_or((0, 0));
    let mut frames: Vec<ObjectRefOwned> = Vec::new();
    for app_ref in &apps {
        let Ok(proxy) = app_ref.as_accessible_proxy(conn).await else {
            continue;
        };
        let Ok(app_name) = proxy.name().await else {
            continue;
        };
        if app_name == "gnome-shell" {
            continue;
        }
        if let Ok(children) = proxy.get_children().await {
            frames.extend(children);
        }
    }
    let mut best: Option<ObjectRefOwned> = None;
    if let Some(fm) = &fmeta {
        let mut best_score = 0.0f64;
        for fr in &frames {
            let Ok(p) = fr.as_accessible_proxy(conn).await else {
                continue;
            };
            let Ok(title) = p.name().await else {
                continue;
            };
            let s = title_score(title.trim(), &fm.title);
            if s > best_score {
                best_score = s;
                best = Some(fr.clone());
            }
        }
        if best.is_some() && profile_on() {
            eprintln!("[frame] focused match score={best_score:.2} offset={offset:?}");
        }
    }
    (frames, best, offset)
}

// Press a button by exact name in the focused window through the
// AT-SPI Action interface. Returns the screen center of the element
// (Mutter window offset + window-relative extents) for the marker.
pub(crate) async fn activate_by_name(
    name: &str,
    action_hint: Option<&str>,
) -> Option<(i32, i32)> {
    let atspi = atspi().await?;
    let conn = atspi.connection().clone();
    let (frames, focused, offset) = frame_candidates(&conn).await;
    if let Some(fr) = &focused {
        let (cx, cy) = crate::tree::find_and_press(&conn, fr, name, action_hint).await?;
        return Some((offset.0 + cx, offset.1 + cy));
    }
    for fr in &frames {
        if let Some((cx, cy)) =
            crate::tree::find_and_press(&conn, fr, name, action_hint).await
        {
            return Some((offset.0 + cx, offset.1 + cy));
        }
    }
    None
}

// Give keyboard focus to an element by exact name in the focused
// window (Component.GrabFocus). Returns its screen center.
pub(crate) async fn focus_by_name(name: &str) -> Option<(i32, i32)> {
    let atspi = atspi().await?;
    let conn = atspi.connection().clone();
    let (frames, focused, offset) = frame_candidates(&conn).await;
    if let Some(fr) = &focused {
        let (cx, cy) = crate::tree::find_and_grab(&conn, fr, name).await?;
        return Some((offset.0 + cx, offset.1 + cy));
    }
    for fr in &frames {
        if let Some((cx, cy)) = crate::tree::find_and_grab(&conn, fr, name).await {
            return Some((offset.0 + cx, offset.1 + cy));
        }
    }
    None
}

pub fn observe_wayland() -> String {
    let apps = futures_lite::future::block_on(collect());
    let list: Vec<String> = apps
        .iter()
        .map(|(a, wins)| {
            let ws: Vec<String> = wins
                .iter()
                .map(|(t, f, meta, els, tr)| {
                    let elems: Vec<String> = els
                        .iter()
                        .map(|e| {
                            format!(
                                "{{\"name\":\"{}\",\"role\":\"{}\",\"focused\":{},\"selected\":{},\"expanded\":{},\"sensitive\":{},\"depth\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{}}}",
                                esc(&e.name), esc(&e.role), e.focused, e.selected, e.expanded, e.sensitive, e.depth, e.x, e.y, e.width, e.height
                            )
                        })
                        .collect();
                    let elems_json = elems.join(",");
                    match meta {
                        Some(m) => format!(
                            "{{\"title\":\"{}\",\"focused\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"minimized\":{},\"workspace\":{},\"monitor\":{},\"elements\":[{}],\"truncated\":{}}}",
                            esc(t), f, m.x, m.y, m.width, m.height, m.minimized, m.workspace, m.monitor, elems_json, tr
                        ),
                        None => format!(
                            "{{\"title\":\"{}\",\"focused\":{},\"elements\":[{}],\"truncated\":{}}}",
                            esc(t), f, elems_json, tr
                        ),
                    }
                })
                .collect();
            format!("{{\"app\":\"{}\",\"windows\":[{}]}}", esc(a), ws.join(","))
        })
        .collect();
    format!(
        "{{\"type\":\"observation\",\"source\":\"atspi\",\"apps\":[{}]}}",
        list.join(",")
    )
}
