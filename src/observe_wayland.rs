use crate::join_all::join_all;
use crate::json::esc;
use atspi::proxy::accessible::ObjectRefExt;
use atspi::{ObjectRefOwned, State};
use crate::atspi_conn::{conn, profile_on, root};
use crate::text_match::title_score;
use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

// Native AT-SPI observe (works on Wayland and X11): desktop apps with
// ALL their windows (title + focused flag each), over D-Bus.
// No subprocess, no Python.
// The bus connection is opened on the first call and kept for the
// whole server lifetime; later calls only create cheap local proxies.
// App queries run concurrently in two phases: (1) app name + children
// refs, (2) title + focused state of every child window.
// Set DESKTOP_OBSERVE_PROFILE=1 to log per-phase/per-app timings to stderr.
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

async fn collect() -> Vec<(String, Vec<WindowInfo>)> {
    let mut out: Vec<(String, Vec<WindowInfo>)> = Vec::new();
    let Some(conn) = conn().await else {
        return out;
    };
    let t_root = Instant::now();
    let Some(root) = root(&conn).await else {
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
        p1.sort_by_key(|p| std::cmp::Reverse(p.0));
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
        p2.sort_by_key(|p| std::cmp::Reverse(p.0));
        for (ms, name) in p2.iter().take(5) {
            eprintln!("[profile] phase2 {ms}ms {name}");
        }
    }

    // Mutter (via the GNOME Shell extension) is authoritative for the
    // focused window; the AT-SPI frame state is only a fallback.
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
                let eff_focused = if mutter_windows.is_empty() {
                    *focused
                } else {
                    meta.as_ref().is_some_and(|m| m.focused)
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
    type Tree = (usize, usize, Vec<crate::tree::Element>, bool); // app, window, elements, truncated
    let mut ex_futs: Vec<BoxFut<Tree>> = Vec::new();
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
            let meta = entry.meta.clone();
            ex_futs.push(Box::pin(async move {
                let frame_extents = crate::tree::extents(&conn, &frame).await;
                let offset = meta.map_or((0, 0), |m| m.origin(frame_extents));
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
    // Windows without accessibility (or filtered, like Chrome) have no
    // elements but can still be activated: list them too.
    for (m, _) in mutter_windows.into_iter().zip(used).filter(|(_, used)| !used) {
        out.push((m.app.clone(), vec![(m.title.clone(), m.focused, Some(m), Vec::new(), false)]));
    }
    out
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
                            "{{\"id\":{},\"title\":\"{}\",\"focused\":{},\"x\":{},\"y\":{},\"width\":{},\"height\":{},\"minimized\":{},\"workspace\":{},\"monitor\":{},\"elements\":[{}],\"truncated\":{}}}",
                            m.id, esc(t), f, m.x, m.y, m.width, m.height, m.minimized, m.workspace, m.monitor, elems_json, tr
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
