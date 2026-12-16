use crate::join_all::join_all;
use atspi::proxy::accessible::AccessibleProxy;
use atspi::proxy::cache::CacheProxy;
use atspi::proxy::component::ComponentProxy;
use atspi::CoordType;
use atspi::{CacheItem, ObjectRefOwned, State, StateSet};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

// Pruned accessibility snapshot of one window: level-parallel walk of
// the AT-SPI tree, then keep only interactive or named-text elements
// (with focused/selected/expanded/sensitive states), dropping the
// unnamed structural containers that make up most nodes. Caps bound
// pathological trees (huge web pages).
// On X11 the subtrees that are not "showing" (closed menus, hidden
// stack pages) are pruned too: GTK3 keeps every menu item of a menu
// bar in the tree, which would drown the visible content.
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
    pub showing: bool,
    pub checked: bool,
    pub depth: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    // Text content (Text interface) for editable/text roles, X11 path.
    pub text: Option<String>,
}

struct RawNode {
    name: String,
    role: String,
    states: StateBits,
    depth: usize,
    obj_ref: Option<ObjectRefOwned>,
    children: Vec<usize>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct StateBits {
    pub focused: bool,
    pub selected: bool,
    pub expanded: bool,
    pub sensitive: bool,
    pub showing: bool,
    pub checked: bool,
    // True when the app answered GetState at all (false = unknown).
    pub known: bool,
}

impl StateBits {
    pub(crate) fn from_set(st: &StateSet) -> Self {
        StateBits {
            focused: st.contains(State::Focused),
            selected: st.contains(State::Selected),
            expanded: st.contains(State::Expanded),
            sensitive: st.contains(State::Sensitive),
            showing: st.contains(State::Showing),
            checked: st.contains(State::Checked) || st.contains(State::Pressed),
            known: true,
        }
    }
}

pub(crate) fn is_interactive(role: &str) -> bool {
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
            | "menu"
            | "menu item"
            | "check menu item"
            | "radio menu item"
            | "page tab"
            | "tree item"
            | "list item"
            | "terminal"
            | "document text"
            | "editbar"
    )
}

fn is_texty(role: &str) -> bool {
    matches!(
        role,
        "static" | "static text" | "label" | "heading" | "paragraph" | "article"
    )
}

// Named cells and icons (file managers, tables) are targets too.
fn is_named_item(role: &str) -> bool {
    matches!(role, "table cell" | "icon" | "tree table" | "table row")
}

// Roles whose Text content is worth returning in observe.
pub(crate) fn has_text_content(role: &str) -> bool {
    matches!(
        role,
        "text" | "entry" | "terminal" | "document text" | "editbar" | "spin button" | "paragraph"
    )
}

pub(crate) fn prune_hidden() -> bool {
    crate::detect::is_x11()
}

// X11 apps report true screen coordinates (except GTK4, below); under
// Wayland apps only know window-relative positions, so callers add the
// window offset.

// GTK4 does not implement screen coordinates (it answers 0,0 with the
// right size) even on X11: those apps are queried in window
// coordinates and their frames carry the window's screen offset.
// Keyed by the app's bus name; filled by target::frames().
static WINDOW_COORD_APPS: std::sync::Mutex<Vec<(String, bool)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn window_coords_known(bus: &str) -> Option<bool> {
    WINDOW_COORD_APPS.lock().ok()?.iter().find(|(b, _)| b == bus).map(|(_, v)| *v)
}

// Probe (once per app) whether it needs window coordinates.
pub(crate) async fn probe_window_coords(conn: &zbus::Connection, bus: &str) -> bool {
    if !crate::detect::is_x11() {
        return true;
    }
    if let Some(v) = window_coords_known(bus) {
        return v;
    }
    let mut v = false;
    if let Ok(b) = atspi::proxy::application::ApplicationProxy::builder(conn).destination(bus.to_string()) {
        if let Ok(p) = b.cache_properties(zbus::proxy::CacheProperties::No).build().await {
            let tk = p.toolkit_name().await.unwrap_or_default();
            let ver = p.version().await.unwrap_or_default();
            v = tk.eq_ignore_ascii_case("gtk") && ver.starts_with('4');
        }
    }
    if let Ok(mut g) = WINDOW_COORD_APPS.lock() {
        g.retain(|(b, _)| b != bus);
        g.push((bus.to_string(), v));
    }
    v
}

fn coord_for(node: &ObjectRefOwned) -> CoordType {
    if crate::detect::is_x11() {
        match node.name_as_str().and_then(window_coords_known) {
            Some(true) => CoordType::Window,
            _ => CoordType::Screen,
        }
    } else {
        CoordType::Window
    }
}

// True when this element's coordinates are window-relative guesses
// (GTK4 on X11): pointer aim is approximate, prefer AT-SPI actions.
pub(crate) fn approx_coords(node: &ObjectRefOwned) -> bool {
    crate::detect::is_x11() && node.name_as_str().and_then(window_coords_known) == Some(true)
}

type BoxFut<T> = Pin<Box<dyn Future<Output = T> + Send>>;

fn ref_key(r: &ObjectRefOwned) -> (String, String) {
    (
        r.name_as_str().unwrap_or("").to_string(),
        r.path_as_str().to_string(),
    )
}

// GetItems field order is (…, name, role, description, …): atspi
// maps the accessible NAME to short_name and the DESCRIPTION to name.
// The name is what the user sees (menu label "Rename..."), the
// description is a tooltip ("Rename the selected file"): name first.
fn cache_item_name(item: &CacheItem) -> &str {
    if item.short_name.trim().is_empty() {
        &item.name
    } else {
        &item.short_name
    }
}

fn keep_node(role: &str, name: &str, st: &StateBits, parent_kept_name: Option<&str>) -> bool {
    let interactive = is_interactive(role) || (is_named_item(role) && !name.is_empty());
    let texty = is_texty(role) && !name.is_empty();
    let mut keep = interactive || texty || st.focused || st.selected;
    // A static/label child duplicating its kept parent's name is noise.
    if keep
        && (role == "static" || role == "static text" || role == "label")
        && parent_kept_name == Some(name)
    {
        keep = false;
    }
    keep
}

fn hidden(st: &StateBits, depth: usize) -> bool {
    depth > 0 && prune_hidden() && st.known && !st.showing
}

fn push_element(out: &mut Vec<Element>, name: &str, role: &str, st: &StateBits, depth: usize) {
    out.push(Element {
        name: name.to_string(),
        role: role.to_string(),
        focused: st.focused,
        selected: st.selected,
        expanded: st.expanded,
        sensitive: st.sensitive,
        showing: st.showing,
        checked: st.checked,
        depth,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        text: None,
    });
}

// Containers whose items are created lazily by the toolkit and are
// missing from the AT-SPI cache (GTK3 tree views: Thunar list, file
// chooser, places sidebar). Their subtree is walked live instead.
fn is_lazy_container(role: &str) -> bool {
    matches!(role, "tree table" | "table" | "tree" | "list" | "list box" | "layered pane")
}

type LazySpot = (usize, ObjectRefOwned, usize);

#[allow(clippy::too_many_arguments)]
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
    lazy: &mut Vec<LazySpot>,
) {
    if *visited >= MAX_VISITED || depth > MAX_DEPTH {
        *truncated = true;
        return;
    }
    *visited += 1;
    let item = &items[idx];
    let name = cache_item_name(item).trim();
    let role = item.role.name();
    let st = StateBits::from_set(&item.states);
    if hidden(&st, depth) {
        return;
    }
    let keep = keep_node(role, name, &st, parent_kept_name);
    let child_parent_name = if keep { Some(name) } else { None };
    if keep && out.len() < MAX_ELEMENTS {
        push_element(out, name, role, &st, depth);
        refs.push(Some(item.object.clone()));
    }
    if depth > 0 && is_lazy_container(role) {
        lazy.push((out.len(), item.object.clone(), depth));
        return;
    }
    for &c in &children[idx] {
        emit_cache(items, children, c, depth + 1, child_parent_name, out, refs, visited, truncated, lazy);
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
        if crate::atspi_conn::profile_on() {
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
    let mut lazy: Vec<LazySpot> = Vec::new();
    emit_cache(&items, &children, frame_idx, 0, None, &mut out, &mut refs, &mut visited, &mut truncated, &mut lazy);
    // Splice live walks of lazy containers, last first so earlier
    // insertion points stay valid.
    for (pos, obj, depth) in lazy.into_iter().rev() {
        let budget = Arc::new(AtomicUsize::new(0));
        let tr = Arc::new(AtomicBool::new(false));
        let tree = fetch_tree(conn.clone(), obj, depth, budget, tr.clone()).await;
        let mut nodes: Vec<RawNode> = Vec::new();
        flatten_tree(&tree, None, depth, &mut nodes);
        let mut sub_out: Vec<Element> = Vec::new();
        let mut sub_refs: Vec<Option<ObjectRefOwned>> = Vec::new();
        if let Some(root) = nodes.first() {
            for c in root.children.clone() {
                emit(&nodes, c, None, &mut sub_out, &mut sub_refs);
            }
        }
        if tr.load(Ordering::Relaxed) {
            truncated = true;
        }
        let room = MAX_ELEMENTS.saturating_sub(out.len());
        sub_out.truncate(room);
        sub_refs.truncate(room);
        let at = pos.min(out.len());
        out.splice(at..at, sub_out);
        refs.splice(at..at, sub_refs);
    }
    if out.len() >= MAX_ELEMENTS {
        truncated = true;
    }
    if crate::atspi_conn::profile_on() {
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
// ms; any action clears it (see act.rs), and a short TTL bounds
// staleness from the user's own typing between observes.
const MEMO_TTL: Duration = Duration::from_millis(2000);

type MemoKey = (String, String, i32, i32);
type MemoVal = (Instant, Vec<Element>, Vec<Option<ObjectRefOwned>>, bool);
static MEMO: OnceLock<Mutex<HashMap<MemoKey, MemoVal>>> = OnceLock::new();

type Extracted = (Vec<Element>, Vec<Option<ObjectRefOwned>>, bool);

fn memo_get(frame: &ObjectRefOwned, offset: (i32, i32)) -> Option<Extracted> {
    let map = MEMO.get()?;
    let guard = map.lock().ok()?;
    let k = ref_key(frame);
    let (at, els, refs, tr) = guard.get(&(k.0, k.1, offset.0, offset.1))?;
    if at.elapsed() < MEMO_TTL {
        if crate::atspi_conn::profile_on() {
            eprintln!("[tree] memo hit elements={}", els.len());
        }
        Some((els.clone(), refs.clone(), *tr))
    } else {
        None
    }
}

fn memo_put(frame: &ObjectRefOwned, offset: (i32, i32), x: &Extracted) {
    let map = MEMO.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(mut guard) = map.lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        let k = ref_key(frame);
        guard.insert(
            (k.0, k.1, offset.0, offset.1),
            (Instant::now(), x.0.clone(), x.1.clone(), x.2),
        );
    }
}

pub fn invalidate_memo() {
    if let Some(map) = MEMO.get() {
        if let Ok(mut guard) = map.lock() {
            guard.clear();
        }
    }
}

pub(crate) async fn component_proxy<'a>(
    conn: &zbus::Connection,
    node_ref: &'a ObjectRefOwned,
) -> Option<ComponentProxy<'a>> {
    let bus_name: zbus::names::BusName = node_ref.name().cloned()?.into();
    ComponentProxy::builder(conn)
        .destination(bus_name)
        .ok()?
        .path(node_ref.path())
        .ok()?
        .build()
        .await
        .ok()
}

// Toolkits answer (INT_MIN, INT_MIN, …) or (-1,-1,-1,-1) for widgets
// that are not on screen: normalized to an empty rectangle.
pub(crate) async fn extents(conn: &zbus::Connection, node_ref: &ObjectRefOwned) -> (i32, i32, i32, i32) {
    let r = match component_proxy(conn, node_ref).await {
        Some(p) => p.get_extents(coord_for(node_ref)).await.unwrap_or((0, 0, 0, 0)),
        None => (0, 0, 0, 0),
    };
    if r.0 <= -100_000 || r.1 <= -100_000 || r.2 <= 0 || r.3 <= 0 {
        return (0, 0, 0, 0);
    }
    r
}

// Per-element screen rectangles. Under Wayland apps report extents
// relative to their window (even for CoordType::Screen), so final
// coordinates are the Mutter window offset plus window extents; on
// X11 the offset is (0,0) and extents are real screen coordinates.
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
            match r {
                Some(node_ref) => extents(&conn, &node_ref).await,
                None => (0, 0, 0, 0),
            }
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

// Full extraction: elements, their object refs (same order) and the
// truncated flag. Memoized for MEMO_TTL.
pub async fn extract_window_full(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
    offset: (i32, i32),
) -> Extracted {
    if let Some(hit) = memo_get(frame, offset) {
        return hit;
    }
    // Cache is one bulk call but incomplete on some Electron apps
    // (only window controls). Fall back to the full walk when it
    // yields suspiciously few elements.
    let result = match extract_window_cache(conn, frame).await {
        Some((mut els, refs, tr)) if els.len() >= 10 => {
            apply_extents(conn, &mut els, &refs, offset).await;
            (els, refs, tr)
        }
        Some((cels, crefs, ctr)) => {
            let (mut wels, wrefs, wtr) = walk_window(conn, frame).await;
            if wels.len() > cels.len() {
                apply_extents(conn, &mut wels, &wrefs, offset).await;
                (wels, wrefs, wtr)
            } else {
                let mut e = cels;
                apply_extents(conn, &mut e, &crefs, offset).await;
                (e, crefs, ctr)
            }
        }
        None => {
            let (mut wels, wrefs, wtr) = walk_window(conn, frame).await;
            apply_extents(conn, &mut wels, &wrefs, offset).await;
            (wels, wrefs, wtr)
        }
    };
    // Cells of zero-width columns (tree expanders) cannot be clicked
    // and duplicate the visible cell: drop them. On X11, list/table
    // items scrolled out of view (no on-screen rectangle) are dropped
    // too: find still reaches them, scroll brings them in.
    let (mut els, mut refs, tr) = result;
    let x11 = crate::detect::is_x11();
    let mut i = 0;
    while i < els.len() {
        let item_role = matches!(els[i].role.as_str(), "table cell" | "list item" | "tree item" | "icon" | "table row");
        let zero_w = els[i].role == "table cell" && els[i].width == 0 && els[i].height > 0;
        let offscreen = x11 && item_role && els[i].width == 0 && els[i].height == 0;
        if zero_w || offscreen {
            els.remove(i);
            if i < refs.len() {
                refs.remove(i);
            }
        } else {
            i += 1;
        }
    }
    let result = (els, refs, tr);
    memo_put(frame, offset, &result);
    result
}

pub async fn extract_window(
    conn: &zbus::Connection,
    frame: &ObjectRefOwned,
    offset: (i32, i32),
) -> (Vec<Element>, bool) {
    let (els, _refs, tr) = extract_window_full(conn, frame, offset).await;
    (els, tr)
}

pub(crate) struct RawTree {
    pub name: String,
    pub role: String,
    pub states: StateBits,
    pub obj_ref: Option<ObjectRefOwned>,
    pub children: Vec<RawTree>,
}

fn empty_tree() -> RawTree {
    RawTree {
        name: String::new(),
        role: String::new(),
        states: StateBits::default(),
        obj_ref: None,
        children: Vec::new(),
    }
}

pub(crate) async fn accessible_proxy<'a>(
    conn: &zbus::Connection,
    node_ref: &'a ObjectRefOwned,
) -> Option<AccessibleProxy<'a>> {
    let bus_name: zbus::names::BusName = node_ref.name().cloned()?.into();
    AccessibleProxy::builder(conn)
        .destination(bus_name)
        .ok()?
        .path(node_ref.path())
        .ok()?
        .build()
        .await
        .ok()
}

pub(crate) struct NodeInfo {
    pub name: String,
    pub role: String,
    pub states: StateBits,
    pub children: Vec<ObjectRefOwned>,
}

pub(crate) async fn fetch_node(conn: &zbus::Connection, node_ref: &ObjectRefOwned) -> NodeInfo {
    let Some(proxy) = accessible_proxy(conn, node_ref).await else {
        return NodeInfo {
            name: String::new(),
            role: String::new(),
            states: StateBits::default(),
            children: Vec::new(),
        };
    };
    // Default zbus property caching: name/role/state then share one
    // GetAll round-trip per node.
    let name = proxy.name().await.unwrap_or_default();
    let role = proxy.get_role_name().await.unwrap_or_default();
    let states = match proxy.get_state().await {
        Ok(st) => StateBits::from_set(&st),
        Err(_) => StateBits::default(),
    };
    let children = proxy.get_children().await.unwrap_or_default();
    NodeInfo {
        name,
        role,
        states,
        children,
    }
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
        let info = fetch_node(&conn, &node_ref).await;
        let mut futs: Vec<BoxFut<RawTree>> = Vec::new();
        for child in info.children {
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
            name: info.name,
            role: info.role,
            states: info.states,
            obj_ref: Some(node_ref),
            children,
        }
    })
}

// Whole tree of one frame (no pruning), for name/role lookups.
pub(crate) async fn fetch_full_tree(conn: &zbus::Connection, frame: &ObjectRefOwned) -> RawTree {
    let budget = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    fetch_tree(conn.clone(), frame.clone(), 0, budget, truncated).await
}

fn flatten_tree(tree: &RawTree, parent_idx: Option<usize>, depth: usize, nodes: &mut Vec<RawNode>) {
    let idx = nodes.len();
    if let Some(p) = parent_idx {
        nodes[p].children.push(idx);
    }
    nodes.push(RawNode {
        name: tree.name.clone(),
        role: tree.role.clone(),
        states: tree.states,
        depth,
        obj_ref: tree.obj_ref.clone(),
        children: Vec::new(),
    });
    for child in &tree.children {
        flatten_tree(child, Some(idx), depth + 1, nodes);
    }
}

async fn walk_window(conn: &zbus::Connection, frame: &ObjectRefOwned) -> Extracted {
    let budget = Arc::new(AtomicUsize::new(0));
    let truncated = Arc::new(AtomicBool::new(false));
    let tree = fetch_tree(conn.clone(), frame.clone(), 0, budget, truncated.clone()).await;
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
        refs.truncate(MAX_ELEMENTS);
        tr = true;
    }
    if crate::atspi_conn::profile_on() {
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
    if hidden(&node.states, node.depth) {
        return;
    }
    let name = node.name.trim();
    let keep = keep_node(&node.role, name, &node.states, parent_kept_name);
    let child_parent_name = if keep { Some(name) } else { None };
    if keep {
        push_element(out, name, &node.role, &node.states, node.depth);
        refs.push(node.obj_ref.clone());
    }
    for child in &node.children {
        emit(nodes, *child, child_parent_name, out, refs);
        if out.len() >= MAX_ELEMENTS {
            return;
        }
    }
}
