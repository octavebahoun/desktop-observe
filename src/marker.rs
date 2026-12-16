use crate::agent_state;
use std::sync::OnceLock;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

// Visual marker for the agent cursor: a small always-on-top X11 window
// (red square, black crosshair) following agent_state. It does not move
// the real Wayland pointer; it only makes the agent position visible.
// Started lazily on the first act, lives in this process.
static STARTED: OnceLock<()> = OnceLock::new();

// DESKTOP_OBSERVE_MARKER=0 disables the marker window.
pub fn ensure_started() {
    if std::env::var("DESKTOP_OBSERVE_MARKER").map(|v| v == "0").unwrap_or(false) {
        return;
    }
    if STARTED.get().is_none() {
        let _ = STARTED.set(());
        std::thread::spawn(run);
    }
}

fn draw<C: Connection>(conn: &C, win: u32, gc: u32) {
    let _ = conn.poly_line(
        CoordMode::ORIGIN,
        win,
        gc,
        &[Point { x: 0, y: 17 }, Point { x: 34, y: 17 }],
    );
    let _ = conn.poly_line(
        CoordMode::ORIGIN,
        win,
        gc,
        &[Point { x: 17, y: 0 }, Point { x: 17, y: 34 }],
    );
    let _ = conn.poly_fill_rectangle(win, gc, &[Rectangle { x: 15, y: 15, width: 5, height: 5 }]);
}

fn run() {
    let Ok((conn, screen_num)) = x11rb::connect(None) else {
        return;
    };
    let screen = &conn.setup().roots[screen_num];
    let Ok(win) = conn.generate_id() else { return };
    let Ok(gc) = conn.generate_id() else { return };
    let Ok(red) = conn.alloc_color(screen.default_colormap, 0xffff, 0, 0) else {
        return;
    };
    let Ok(red) = red.reply() else { return };
    let aux = CreateWindowAux::new()
        .override_redirect(1u32)
        .background_pixel(red.pixel)
        .event_mask(EventMask::EXPOSURE);
    if conn
        .create_window(
            screen.root_depth,
            win,
            screen.root,
            0,
            0,
            35,
            35,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )
        .is_err()
    {
        return;
    }
    let _ = conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_NAME,
        AtomEnum::STRING,
        b"agent-marker",
    );
    let _ = conn.change_property8(
        PropMode::REPLACE,
        win,
        AtomEnum::WM_CLASS,
        AtomEnum::STRING,
        b"agent-marker\0agent-marker\0",
    );
    let gc_aux = CreateGCAux::new()
        .foreground(screen.black_pixel)
        .line_width(3);
    let _ = conn.create_gc(gc, win, &gc_aux);
    // Click-through: empty input shape, so pointer events pass to the
    // window below instead of being swallowed by the marker.
    if let Ok(region) = conn.generate_id() {
        let _ = x11rb::protocol::xfixes::create_region(&conn, region, &[]);
        let _ = conn.xfixes_set_window_shape_region(
            win,
            x11rb::protocol::shape::SK::INPUT,
            0,
            0,
            region,
        );
    }
    let _ = conn.map_window(win);
    let _ = conn.flush();

    let mut last: Option<(i32, i32)> = None;
    loop {
        std::thread::sleep(Duration::from_millis(80));
        let s = agent_state::snapshot();
        let (Some(x), Some(y)) = (s.x, s.y) else {
            continue;
        };
        if last == Some((x, y)) {
            continue;
        }
        last = Some((x, y));
        let cfg = ConfigureWindowAux::new()
            .x(x - 17)
            .y(y - 17)
            .stack_mode(StackMode::ABOVE);
        let _ = conn.configure_window(win, &cfg);
        let _ = conn.map_window(win);
        draw(&conn, win, gc);
        let _ = conn.flush();
    }
}
