use crate::join_all::join_all;
use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::action::ActionProxy;
use atspi::proxy::component::ComponentProxy;
use atspi::CoordType;
use atspi::proxy::cache::CacheProxy;
use atspi::{CacheItem, ObjectRefOwned, State};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use std::future::Future;
use std::pin::Pin;

// Pruned accessibility snapshot of one window: level-parallel walk of
// the AT-SPI tree, then keep only interactive or named-text elements
// (with focused/selected/expanded/sensitive states), dropping the
// unnamed structural containers that make up most nodes. Caps bound
// pathological trees (huge web pages).
const MAX_VISITED: usize = 3000;
const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 250;

#[derive(Clone)]
pub struct Element {
    pub name: String,
    pub role: String,
    pub focused: bool,
    pub selected: bool,
    pub expanded: bool,
    pub sensitive: bool,
    pub depth: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

struct RawNode {
    name: String,
    role: String,
    focused: bool,
    selected: bool,
    expanded: bool,
    sensitive: bool,
    depth: usize,
    obj_ref: Option<ObjectRefOwned>,
    children: Vec<usize>,
}

fn is_interactive(role: &str) -> bool {
    matches!(
        role,
        "push button"
            | "button"
            | "toggle button"
            | "check box"
            | "radio button"
            | "text"
            | "entry"
            | "password text"
            | "combo box"
            | "slider"
            | "spin button"
            | "link"
            | "menu item"
            | "page tab"
            | "tree item"
            | "list item"
    )
}

fn is_texty(role: &str) -> bool {
    matches!(
        role,
        "static" | "static text" | "label" | "heading" | "paragraph" | "article"
    )
}

type NodeInfo = (String, String, bool, bool, bool, bool, Vec<ObjectRefOwned>);
type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

fn ref_key(r: &ObjectRefOwned) -> (String, String) {
    (
        r.name_as_str().unwrap_or("").to_string(),
        r.path_as_str().to_string(),
    )
}

fn cache_item_name(item: &CacheItem) -> &str {
    if item.name.trim().is_empty() {
        &item.short_name
    } else {
        &item.name
    }
}

fn emit_cache(
    items: &[CacheItem],
    children: &[Vec<usize>],
    idx: usize,
    depth: usize,
    parent_kept_name: Option<&str>,
    out: &mut Vec<Element>,
    refs: &mut Vec<Option<ObjectRefOwned>>,
    visited: &mut usize,
    truncated: &mut bool,
) {
    if *visited >= MAX_VISITED || depth > MAX_DEPTH {
        *truncated = true;
        return;
    }
    *visited += 1;
    let item = &items[idx];
    let name = cache_item_name(item).trim();
    let role = item.role.name();
    let interactive = is_interactive(role) || (role == "table cell" && !name.is_empty());
    let texty = is_texty(role) && !name.is_empty();
    let focused = item.states.contains(State::Focused);
    let selected = item.states.contains(State::Selected);
    let mut keep = interactive || texty || focused || selected;
    if keep
        && (role == "static" || role == "static text" || role == "label")
        && parent_kept_name == Some(name)
    {
        keep = false;
    }
    let child_parent_name = if keep { Some(name) } else { None };
    if keep && out.len() < MAX_ELEMENTS {
        out.push(Element {
            name: name.to_string(),
            role: role.to_string(),
            focused,
            selected,
            expanded: item.states.contains(State::Expanded),
            sensitive: item.states.contains(State::Sensitive),
            depth,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        });
        refs.push(Some(item.object.clone()));
    }
    for child in &children[idx] {
        emit_cache(items, children, *child, depth + 1, child_parent_name, out, refs, visited, truncated);
        if *visited >= MAX_VISITED {
            *truncated = true;
            return;
        }
    }
}

async fn extract_window_cache(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
) -> Option<(Vec<Element>, Vec<Option<ObjectRefOwned>>, bool)> {
    let bus_name = frame.name_as_str()?;
    let cache = CacheProxy::builder(conn)
        .destination(bus_name)
        .ok()?
        .build()
        .await
        .ok()?;
    let t0 = std::time::Instant::now();
    let items = cache.get_items().await.ok()?;
    let get_items_ms = t0.elapsed().as_millis();
    if items.is_empty() {
        return None;
    }
    let mut index_of: HashMap<(String, String), usize> = HashMap::new();
    for (i, item) in items.iter().enumerate() {
        index_of.insert(ref_key(&item.object), i);
    }
    let Some(&frame_idx) = index_of.get(&ref_key(frame)) else {
        if crate::observe_wayland::profile_on() {
            eprintln!(
                "[tree] cache frame NOT in items (items={}) bus={}",
                items.len(),
                frame.name_as_str().unwrap_or("?")
            );
        }
        return None;
    };
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); items.len()];
    for (i, item) in items.iter().enumerate() {
        if let Some(parent_idx) = index_of.get(&ref_key(&item.parent)) {
            children[*parent_idx].push(i);
        }
    }
    for c in children.iter_mut() {
        c.sort_by_key(|&i| items[i].index);
    }
    let mut out: Vec<Element> = Vec::new();
    let mut refs: Vec<Option<ObjectRefOwned>> = Vec::new();
    let mut visited = 0usize;
    let mut truncated = items.len() > MAX_VISITED;
    emit_cache(&items, &children, frame_idx, 0, None, &mut out, &mut refs, &mut visited, &mut truncated);
    if out.len() >= MAX_ELEMENTS {
        truncated = true;
    }
    if crate::observe_wayland::profile_on() {
        eprintln!(
            "[tree] cache get_items={}ms items={} elements={} visited={}",
            get_items_ms,
            items.len(),
            out.len(),
            visited
        );
    }
    Some((out, refs, truncated))
}

// Server-side memo of walk results: Electron apps answer the AT-SPI
// cache with a skeleton only, so every observe would re-walk ~500
// nodes (~1.2 s). A fresh memo hit serves repeat observes in a few
// ms; any click clears it (see act.rs), and a short TTL bounds
// staleness from the user's own typing between observes.
const MEMO_TTL: Duration = Duration::from_millis(2000);

static MEMO: OnceLock<
    Mutex<HashMap<(String, String, i32, i32), (Instant, Vec<Element>, bool)>>,
> = OnceLock::new();

fn memo_get(frame: &ObjectRefOwned, offset: (i32, i32)) -> Option<(Vec<Element>, bool)> {
    let map = MEMO.get()?;
    let guard = map.lock().ok()?;
    let k = ref_key(frame);
    let (at, els, tr) = guard.get(&(k.0, k.1, offset.0, offset.1))?;
    if at.elapsed() < MEMO_TTL {
        if crate::observe_wayland::profile_on() {
            eprintln!("[tree] memo hit elements={}", els.len());
        }
        Some((els.clone(), *tr))
    } else {
        None
    }
}

fn memo_put(frame: &ObjectRefOwned, offset: (i32, i32), els: &[Element], tr: bool) {
    let map = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        let k = ref_key(frame);
        guard.insert((k.0, k.1, offset.0, offset.1), (Instant::now(), els.to_vec(), tr));
    }
}

pub fn invalidate_memo() {
    if let Some(map) = MEMO.get() {
        if let Ok(mut guard) = map.lock() {
            guard.clear();
        }
    }
}

// Per-element screen rectangles. Apps report extents relative to
// their window (even for CoordType::Screen), so final coordinates
// are the Mutter window offset plus the window-relative extents.
async fn apply_extents(
    conn: &zbus::Connection,
    els: &mut [Element],
    refs: &[Option<ObjectRefOwned>],
    offset: (i32, i32),
) {
    let mut futs: Vec<BoxFut<(i32, i32, i32, i32)>> = Vec::new();
    for r in refs.iter().take(els.len()) {
        let conn = conn.clone();
        let r = r.clone();
        futs.push(Box::pin(async move {
            let Some(node_ref) = r else {
                return (0, 0, 0, 0);
            };
            let Some(bus_name) = node_ref.name().cloned() else {
                return (0, 0, 0, 0);
            };
            let bus_name: zbus::names::BusName = bus_name.into();
            let Ok(builder) = ComponentProxy::builder(&conn).destination(bus_name) else {
                return (0, 0, 0, 0);
            };
            let Ok(builder) = builder.path(node_ref.path()) else {
                return (0, 0, 0, 0);
            };
            let Ok(proxy) = builder.build().await else {
                return (0, 0, 0, 0);
            };
            proxy
                .get_extents(CoordType::Window)
                .await
                .unwrap_or((0, 0, 0, 0))
        }));
    }
    let results = join_all(futs).await;
    for (el, (x, y, w, h)) in els.iter_mut().zip(results) {
        el.x = offset.0 + x;
        el.y = offset.1 + y;
        el.width = w;
        el.height = h;
    }
}

pub async fn extract_window(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
    offset: (i32, i32),
) -> (Vec<Element>, bool) {
    if let Some(hit) = memo_get(frame, offset) {
        return hit;
    }
    // Cache is one bulk call but incomplete on some Electron apps
    // (only window controls). Fall back to the full walk when it
    // yields suspiciously few elements.
    match extract_window_cache(conn, frame).await {
        Some((mut els, refs, tr)) if els.len() >= 10 => {
            apply_extents(conn, &mut els, &refs, offset).await;
            memo_put(frame, offset, &els, tr);
            (els, tr)
        }
        Some((cels, crefs, ctr)) => {
            let (mut wels, wrefs, wtr) = walk_window(conn, frame).await;
            if wels.len() > cels.len() {
                apply_extents(conn, &mut wels, &wrefs, offset).await;
                memo_put(frame, offset, &wels, wtr);
                (wels, wtr)
            } else {
                let mut e = cels;
                apply_extents(conn, &mut e, &crefs, offset).await;
                memo_put(frame, offset, &e, ctr);
                (e, ctr)
            }
        }
        None => {
            let (mut wels, wrefs, wtr) = walk_window(conn, frame).await;
            apply_extents(conn, &mut wels, &wrefs, offset).await;
            memo_put(frame, offset, &wels, wtr);
            (wels, wtr)
        }
    }
}

struct RawTree {
    name: String,
    role: String,
    focused: bool,
    selected: bool,
    expanded: bool,
    sensitive: bool,
    obj_ref: Option<ObjectRefOwned>,
    children: Vec<RawTree>,
}

fn empty_tree() -> RawTree {
    RawTree {
        name: String::new(),
        role: String::new(),
        focused: false,
        selected: false,
        expanded: false,
        sensitive: false,
        obj_ref: None,
        children: Vec::new(),
    }
}

async fn fetch_node(conn: &zbus::Connection, node_ref: &ObjectRefOwned) -> NodeInfo {
    let Some(bus_name) = node_ref.name().cloned() else {
        return (String::new(), String::new(), false, false, false, false, Vec::new());
    };
    let bus_name: zbus::names::BusName = bus_name.into();
    let Ok(builder) = AccessibleProxy::builder(conn).destination(bus_name) else {
        return (String::new(), String::new(), false, false, false, false, Vec::new());
    };
    let Ok(builder) = builder.path(node_ref.path()) else {
        return (String::new(), String::new(), false, false, false, false, Vec::new());
    };
    let Ok(proxy) = builder.build().await else {
        return (String::new(), String::new(), false, false, false, false, Vec::new());
    };
    // Default zbus property caching: name/role/state then share one
    // GetAll round-trip per node.
    let name = proxy.name().await.unwrap_or_default();
    let role = proxy.get_role_name().await.unwrap_or_default();
    let st = proxy.get_state().await;
    let has = |s: State| st.as_ref().map(|v| v.contains(s)).unwrap_or(false);
    let children = proxy.get_children().await.unwrap_or_default();
    (
        name,
        role,
        has(State::Focused),
        has(State::Selected),
        has(State::Expanded),
        has(State::Sensitive),
        children,
    )
}

// Parallel-by-subtree fetch: every branch recurses concurrently, so a
// slow node only delays its own subtree, not the whole level. Results
// are reassembled in document order by flatten_tree.
pub(crate) fn fetch_tree(
    conn: zbus::Connection,
    node_ref: ObjectRefOwned,
    depth: usize,
    budget: Arc<AtomicUsize>,
    truncated: Arc<AtomicBool>,
) -> BoxFut<RawTree> {
    Box::pin(async move {
        if depth > MAX_DEPTH || budget.fetch_add(1, Ordering::Relaxed) >= MAX_VISITED {
            truncated.store(true, Ordering::Relaxed);
            return empty_tree();
        }
        let (name, role, foc, sel, exp, sens, children) =
            fetch_node(&conn, &node_ref).await;
        let mut futs: Vec<BoxFut<RawTree>> = Vec::new();
        for child in children {
            futs.push(fetch_tree(
                conn.clone(),
                child,
                depth + 1,
                budget.clone(),
                truncated.clone(),
            ));
        }
        let children = join_all(futs).await;
        RawTree {
            name,
            role,
            focused: foc,
            selected: sel,
            expanded: exp,
            sensitive: sens,
            obj_ref: Some(node_ref),
            children,
        }
    })
}

fn flatten_tree(tree: &RawTree, parent_idx: Option<usize>, depth: usize, nodes: &mut Vec<RawNode>) {
    let idx = nodes.len();
    if let Some(p) = parent_idx {
        nodes[p].children.push(idx);
    }
    nodes.push(RawNode {
        name: tree.name.clone(),
        role: tree.role.clone(),
        focused: tree.focused,
        selected: tree.selected,
        expanded: tree.expanded,
        sensitive: tree.sensitive,
        depth,
        obj_ref: tree.obj_ref.clone(),
        children: Vec::new(),
    });
    for child in &tree.children {
        flatten_tree(child, Some(idx), depth + 1, nodes);
    }
}

async fn walk_window(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
) -> (Vec<Element>, Vec<Option<ObjectRefOwned>>, bool) {
    let budget = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    let tree = fetch_tree(
        conn.clone(),
        frame.clone(),
        0,
        budget,
        truncated.clone(),
    )
    .await;
    let mut nodes: Vec<RawNode> = Vec::new();
    flatten_tree(&tree, None, 0, &mut nodes);
    let mut out: Vec<Element> = Vec::new();
    let mut refs: Vec<Option<ObjectRefOwned>> = Vec::new();
    if !nodes.is_empty() {
        emit(&nodes, 0, None, &mut out, &mut refs);
    }
    let mut tr = truncated.load(Ordering::Relaxed);
    if out.len() >= MAX_ELEMENTS {
        out.truncate(MAX_ELEMENTS);
        tr = true;
    }
    if crate::observe_wayland::profile_on() {
        eprintln!(
            "[tree] walk nodes={} elements={} truncated={}",
            nodes.len(),
            out.len(),
            tr
        );
    }
    (out, refs, tr)
}

fn emit(
    nodes: &[RawNode],
    idx: usize,
    parent_kept_name: Option<&str>,
    out: &mut Vec<Element>,
    refs: &mut Vec<Option<ObjectRefOwned>>,
) {
    if out.len() >= MAX_ELEMENTS {
        return;
    }
    let node = &nodes[idx];
    let name = node.name.trim();
    let interactive =
        is_interactive(&node.role) || (node.role == "table cell" && !name.is_empty());
    let texty = is_texty(&node.role) && !name.is_empty();
    let mut keep = interactive || texty || node.focused || node.selected;
    // A static/label child duplicating its kept parent's name is noise.
    if keep
        && (node.role == "static" || node.role == "static text" || node.role == "label")
        && parent_kept_name == Some(name)
    {
        keep = false;
    }
    let child_parent_name = if keep { Some(name) } else { None };
    if keep {
        out.push(Element {
            name: name.to_string(),
            role: node.role.clone(),
            focused: node.focused,
            selected: node.selected,
            expanded: node.expanded,
            sensitive: node.sensitive,
            depth: node.depth,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        });
        refs.push(node.obj_ref.clone());
    }
    for child in &node.children {
        emit(nodes, *child, child_parent_name, out, refs);
        if out.len() >= MAX_ELEMENTS {
            return;
        }
    }
}

fn find_in_tree(tree: &RawTree, name: &str) -> Option<ObjectRefOwned> {
    if (tree.role == "button"
        || tree.role == "push button"
        || tree.role == "menu item"
        || tree.role == "list item"
        || tree.role == "tree item"
        || tree.role == "table cell")
        && tree.name.trim() == name
    {
        return tree.obj_ref.clone();
    }
    for child in &tree.children {
        if let Some(r) = find_in_tree(child, name) {
            return Some(r);
        }
    }
    None
}

async fn window_center(conn: &zbus::Connection, node_ref: &ObjectRefOwned) -> (i32, i32) {
    let Some(bus_name) = node_ref.name().cloned() else {
        return (0, 0);
    };
    let bus_name: zbus::names::BusName = bus_name.into();
    let Ok(builder) = ComponentProxy::builder(conn).destination(bus_name) else {
        return (0, 0);
    };
    let Ok(builder) = builder.path(node_ref.path()) else {
        return (0, 0);
    };
    let Ok(proxy) = builder.build().await else {
        return (0, 0);
    };
    let (x, y, w, h) = proxy
        .get_extents(CoordType::Window)
        .await
        .unwrap_or((0, 0, 0, 0));
    (x + w / 2, y + h / 2)
}

fn find_by_name_any(tree: &RawTree, name: &str) -> Option<ObjectRefOwned> {
    if tree.name.trim() == name {
        return tree.obj_ref.clone();
    }
    for child in &tree.children {
        if let Some(r) = find_by_name_any(child, name) {
            return Some(r);
        }
    }
    None
}

// Find any element by exact name in the frame tree and give it
// keyboard focus (Component.GrabFocus). Returns the window-relative
// center for the visual marker.
pub(crate) async fn find_and_grab(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
    target: &str,
) -> Option<(i32, i32)> {
    let budget = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    let tree = fetch_tree(conn.clone(), frame.clone(), 0, budget, truncated).await;
    let node_ref = find_by_name_any(&tree, target);
    if crate::observe_wayland::profile_on() {
        eprintln!("[focus] target={target:?} found={}", node_ref.is_some());
    }
    let node_ref = node_ref?;
    let center = window_center(conn, &node_ref).await;
    let bus_name: zbus::names::BusName = node_ref.name().cloned()?.into();
    let builder = ComponentProxy::builder(conn).destination(bus_name).ok()?;
    let builder = builder.path(node_ref.path()).ok()?;
    let proxy = builder.build().await.ok()?;
    if proxy.grab_focus().await.unwrap_or(false) {
        Some(center)
    } else {
        None
    }
}

// Find a button by exact name in the frame tree and press it through
// the AT-SPI Action interface (no pointer involved). Returns the
// window-relative center of the button for the visual marker.
pub(crate) async fn find_and_press(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
    target: &str,
    action_hint: Option<&str>,
) -> Option<(i32, i32)> {
    let budget = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    let tree = fetch_tree(conn.clone(), frame.clone(), 0, budget, truncated).await;
    let node_ref = find_in_tree(&tree, target);
    if crate::observe_wayland::profile_on() {
        eprintln!(
            "[activate] target={target:?} found={}",
            node_ref.is_some()
        );
    }
    let node_ref = node_ref?;
    let bus_name: zbus::names::BusName = node_ref.name().cloned()?.into();
    // Center first: the element may vanish once pressed.
    let center = window_center(conn, &node_ref).await;
    let builder = ActionProxy::builder(conn).destination(bus_name).ok()?;
    let builder = builder.path(node_ref.path()).ok()?;
    let aproxy = builder.build().await.ok()?;
    let n = aproxy.n_actions().await.unwrap_or(0);
    for i in 0..n {
        let aname = aproxy.get_name(i).await.unwrap_or_default();
        let low = aname.to_lowercase();
        let matches = match action_hint {
            Some(hint) => low.contains(&hint.to_lowercase()),
            None => {
                low.contains("press")
                    || low.contains("click")
                    || low.contains("select")
                    || low.contains("activate")
            }
        };
        if matches {
            let done = aproxy.do_action(i).await.unwrap_or(false);
            if crate::observe_wayland::profile_on() {
                eprintln!("[activate] action {i} {aname:?} -> {done}");
            }
            if done {
                return Some(center);
            }
            return None;
        }
    }
    if crate::observe_wayland::profile_on() {
        eprintln!("[activate] no press/click action among {n}");
    }
    None
}
