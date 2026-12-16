use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

// EWMH window list and window management for X11 sessions, native
// via x11rb (no wmctrl/xdotool subprocess). Every call opens a short
// local connection: a few ms, and no shared state to go stale.

#[derive(Clone, Debug)]
pub struct XWin {
    pub id: u32,
    pub title: String,
    pub class: String,
    pub instance: String,
    pub pid: i32,
    // Client area on screen (without the WM frame).
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub desktop: i64,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub above: bool,
    pub wtype: String,
    // _GTK_FRAME_EXTENTS (left, right, top, bottom): invisible shadow
    // margins of client-side decorated windows, inside x/y/width/height.
    pub frame_extents: (i32, i32, i32, i32),
}

pub struct XDesk {
    pub windows: Vec<XWin>,
    pub active: Option<u32>,
    pub current_desktop: i64,
    pub desktops: i64,
    pub screen_w: i32,
    pub screen_h: i32,
}

fn connect() -> Option<(RustConnection, usize)> {
    x11rb::connect(None).ok()
}

fn atom(conn: &RustConnection, name: &str) -> u32 {
    conn.intern_atom(false, name.as_bytes())
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0)
}

fn atom_name(conn: &RustConnection, a: u32) -> String {
    conn.get_atom_name(a)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| String::from_utf8_lossy(&r.name).into_owned())
        .unwrap_or_default()
}

fn prop32(conn: &RustConnection, win: u32, prop: u32) -> Vec<u32> {
    if prop == 0 {
        return Vec::new();
    }
    conn.get_property(false, win, prop, AtomEnum::ANY, 0, 4096)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(|v| v.collect()))
        .unwrap_or_default()
}

fn prop_bytes(conn: &RustConnection, win: u32, prop: u32) -> Vec<u8> {
    if prop == 0 {
        return Vec::new();
    }
    conn.get_property(false, win, prop, AtomEnum::ANY, 0, 65536)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.value)
        .unwrap_or_default()
}

fn prop_string(conn: &RustConnection, win: u32, prop: u32) -> String {
    let b = prop_bytes(conn, win, prop);
    String::from_utf8_lossy(&b)
        .trim_end_matches('\0')
        .to_string()
}

fn root_of(conn: &RustConnection, screen: usize) -> u32 {
    conn.setup().roots[screen].root
}

pub fn root_string_property(name: &str) -> Option<String> {
    let (conn, screen) = connect()?;
    let root = root_of(&conn, screen);
    let s = prop_string(&conn, root, atom(&conn, name));
    if s.is_empty() { None } else { Some(s) }
}

pub fn screen_size() -> Option<(i32, i32)> {
    let (conn, screen) = connect()?;
    let s = &conn.setup().roots[screen];
    Some((s.width_in_pixels as i32, s.height_in_pixels as i32))
}

pub fn wm_name() -> Option<String> {
    let (conn, screen) = connect()?;
    let root = root_of(&conn, screen);
    let check = prop32(&conn, root, atom(&conn, "_NET_SUPPORTING_WM_CHECK"));
    let w = *check.first()?;
    let n = prop_string(&conn, w, atom(&conn, "_NET_WM_NAME"));
    Some(n)
}

fn read_window(conn: &RustConnection, root: u32, id: u32) -> Option<XWin> {
    let geo = conn.get_geometry(id).ok()?.reply().ok()?;
    let tr = conn.translate_coordinates(id, root, 0, 0).ok()?.reply().ok()?;
    let mut title = prop_string(conn, id, atom(conn, "_NET_WM_NAME"));
    if title.is_empty() {
        title = prop_string(conn, id, u32::from(AtomEnum::WM_NAME));
    }
    let class_raw = prop_bytes(conn, id, u32::from(AtomEnum::WM_CLASS));
    let parts: Vec<String> = class_raw
        .split(|b| *b == 0)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let instance = parts.first().cloned().unwrap_or_default();
    let class = parts.get(1).cloned().unwrap_or_default();
    let pid = prop32(conn, id, atom(conn, "_NET_WM_PID"))
        .first()
        .map(|p| *p as i32)
        .unwrap_or(0);
    let desktop = prop32(conn, id, atom(conn, "_NET_WM_DESKTOP"))
        .first()
        .map(|d| if *d == 0xFFFF_FFFF { -1 } else { *d as i64 })
        .unwrap_or(0);
    let states: Vec<String> = prop32(conn, id, atom(conn, "_NET_WM_STATE"))
        .into_iter()
        .map(|a| atom_name(conn, a))
        .collect();
    let has = |s: &str| states.iter().any(|x| x == s);
    let wm_state = prop32(conn, id, atom(conn, "WM_STATE"));
    let iconic = wm_state.first() == Some(&3);
    let wtype = prop32(conn, id, atom(conn, "_NET_WM_WINDOW_TYPE"))
        .first()
        .map(|a| {
            atom_name(conn, *a)
                .trim_start_matches("_NET_WM_WINDOW_TYPE_")
                .to_lowercase()
        })
        .unwrap_or_else(|| "normal".to_string());
    Some(XWin {
        id,
        title,
        class,
        instance,
        pid,
        x: tr.dst_x as i32,
        y: tr.dst_y as i32,
        width: geo.width as i32,
        height: geo.height as i32,
        desktop,
        minimized: has("_NET_WM_STATE_HIDDEN") || iconic,
        maximized: has("_NET_WM_STATE_MAXIMIZED_VERT") && has("_NET_WM_STATE_MAXIMIZED_HORZ"),
        fullscreen: has("_NET_WM_STATE_FULLSCREEN"),
        above: has("_NET_WM_STATE_ABOVE"),
        wtype,
        frame_extents: {
            let fe = prop32(conn, id, atom(conn, "_GTK_FRAME_EXTENTS"));
            if fe.len() == 4 {
                (fe[0] as i32, fe[1] as i32, fe[2] as i32, fe[3] as i32)
            } else {
                (0, 0, 0, 0)
            }
        },
    })
}

// All managed windows (_NET_CLIENT_LIST, stacking order bottom->top
// when _NET_CLIENT_LIST_STACKING exists), the active one and desktops.
pub fn snapshot() -> Option<XDesk> {
    let (conn, screen) = connect()?;
    let root = root_of(&conn, screen);
    let s = &conn.setup().roots[screen];
    let (screen_w, screen_h) = (s.width_in_pixels as i32, s.height_in_pixels as i32);
    let mut ids = prop32(&conn, root, atom(&conn, "_NET_CLIENT_LIST_STACKING"));
    if ids.is_empty() {
        ids = prop32(&conn, root, atom(&conn, "_NET_CLIENT_LIST"));
    }
    let active = prop32(&conn, root, atom(&conn, "_NET_ACTIVE_WINDOW"))
        .first()
        .copied()
        .filter(|w| *w != 0);
    let current_desktop = prop32(&conn, root, atom(&conn, "_NET_CURRENT_DESKTOP"))
        .first()
        .map(|d| *d as i64)
        .unwrap_or(0);
    let desktops = prop32(&conn, root, atom(&conn, "_NET_NUMBER_OF_DESKTOPS"))
        .first()
        .map(|d| *d as i64)
        .unwrap_or(1);
    let windows: Vec<XWin> = ids
        .into_iter()
        .filter_map(|id| read_window(&conn, root, id))
        .filter(|w| w.title != "agent-marker")
        .collect();
    Some(XDesk {
        windows,
        active,
        current_desktop,
        desktops,
        screen_w,
        screen_h,
    })
}

fn send_client_message(conn: &RustConnection, root: u32, win: u32, msg: &str, data: [u32; 5]) -> bool {
    let a = atom(conn, msg);
    if a == 0 {
        return false;
    }
    let ev = ClientMessageEvent::new(32, win, a, data);
    let ok = conn
        .send_event(
            false,
            root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ev,
        )
        .is_ok();
    // Round trip before the connection is dropped: without it the
    // server sometimes discarded the request of a client that had
    // already hung up (flaky maximize/unmaximize on Xfwm4).
    let _ = conn.sync();
    ok
}

// Window manager requests. Source indication 2 = pager/agent, which
// window managers honour without focus-stealing prevention.
pub enum WinOp {
    Activate,
    Close,
    Minimize,
    Maximize,
    Unmaximize,
    Fullscreen(bool),
    Above(bool),
    MoveResize {
        x: Option<i32>,
        y: Option<i32>,
        width: Option<i32>,
        height: Option<i32>,
    },
    Desktop(i64),
}

pub fn apply(id: u32, op: &WinOp) -> bool {
    let Some((conn, screen)) = connect() else {
        return false;
    };
    let root = root_of(&conn, screen);
    match op {
        WinOp::Activate => {
            // Switch to the window's desktop first, then activate.
            if let Some(d) = prop32(&conn, id, atom(&conn, "_NET_WM_DESKTOP")).first() {
                if *d != 0xFFFF_FFFF {
                    send_client_message(&conn, root, root, "_NET_CURRENT_DESKTOP", [*d, 0, 0, 0, 0]);
                }
            }
            let ok = send_client_message(&conn, root, id, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
            let _ = conn.configure_window(id, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
            let _ = conn.flush();
            ok
        }
        WinOp::Close => send_client_message(&conn, root, id, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0]),
        WinOp::Minimize => send_client_message(&conn, root, id, "WM_CHANGE_STATE", [3, 0, 0, 0, 0]),
        WinOp::Maximize | WinOp::Unmaximize => {
            let action = if matches!(op, WinOp::Maximize) { 1 } else { 0 };
            let v = atom(&conn, "_NET_WM_STATE_MAXIMIZED_VERT");
            let h = atom(&conn, "_NET_WM_STATE_MAXIMIZED_HORZ");
            send_client_message(&conn, root, id, "_NET_WM_STATE", [action, v, h, 2, 0])
        }
        WinOp::Fullscreen(on) => {
            let f = atom(&conn, "_NET_WM_STATE_FULLSCREEN");
            send_client_message(&conn, root, id, "_NET_WM_STATE", [*on as u32, f, 0, 2, 0])
        }
        WinOp::Above(on) => {
            let f = atom(&conn, "_NET_WM_STATE_ABOVE");
            send_client_message(&conn, root, id, "_NET_WM_STATE", [*on as u32, f, 0, 2, 0])
        }
        WinOp::MoveResize { x, y, width, height } => {
            // Gravity 1 (NorthWest): x/y place the frame's top-left.
            let mut flags: u32 = 1 | (2 << 12);
            let mut data = [0u32; 5];
            if let Some(v) = x {
                flags |= 1 << 8;
                data[1] = *v as u32;
            }
            if let Some(v) = y {
                flags |= 1 << 9;
                data[2] = *v as u32;
            }
            if let Some(v) = width {
                flags |= 1 << 10;
                data[3] = (*v).max(1) as u32;
            }
            if let Some(v) = height {
                flags |= 1 << 11;
                data[4] = (*v).max(1) as u32;
            }
            data[0] = flags;
            send_client_message(&conn, root, id, "_NET_MOVERESIZE_WINDOW", data)
        }
        WinOp::Desktop(d) => {
            send_client_message(&conn, root, id, "_NET_WM_DESKTOP", [*d as u32, 2, 0, 0, 0])
        }
    }
}

// Switch the visible desktop (workspace).
pub fn switch_desktop(d: i64) -> bool {
    let Some((conn, screen)) = connect() else {
        return false;
    };
    let root = root_of(&conn, screen);
    send_client_message(&conn, root, root, "_NET_CURRENT_DESKTOP", [d as u32, 0, 0, 0, 0])
}
