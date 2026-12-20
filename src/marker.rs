mod art;
mod scene;

use scene::{Effect, Scene, SIZE};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use std::cell::Cell;
use x11rb::errors::ReplyError;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

// On-screen marker of the agent: a small cursor that glides to where the
// agent acts (scene.rs animates it, art.rs draws it, this file shows it).
// It never moves the real pointer and never takes a click. One X11
// window, shown by XWayland under Wayland.

const FRAME: Duration = Duration::from_millis(16);

type Act = (i32, i32, Effect);
static ACTS: OnceLock<Option<Sender<Act>>> = OnceLock::new();

// The agent does `action` at this point of the screen. Returns at once;
// the marker thread starts with the first call.
// DESKTOP_OBSERVE_MARKER=0 disables the marker.
pub fn show(x: i32, y: i32, action: &str) {
    let acts = ACTS.get_or_init(|| {
        if std::env::var("DESKTOP_OBSERVE_MARKER").is_ok_and(|v| v == "0") {
            return None;
        }
        let (tx, rx) = channel();
        std::thread::spawn(move || run(rx));
        Some(tx)
    });
    if let Some(acts) = acts {
        let _ = acts.send((x, y, Effect::of(action)));
    }
}

// Draws only while something moves, else sleeps until the next action.
fn run(acts: Receiver<Act>) -> Option<()> {
    let overlay = Overlay::open()?;
    let clock = Instant::now();
    let mut scene = Scene::new();
    loop {
        let act = match scene.still_for() {
            Some(secs) => acts.recv_timeout(Duration::from_secs_f32(secs).max(FRAME)).ok(),
            None => Some(acts.recv().ok()?),
        };
        let now = clock.elapsed().as_secs_f64();
        if let Some((x, y, effect)) = act {
            scene.act(x, y, effect, now);
        }
        scene.advance(now);
        if scene.visible() { overlay.draw(&scene) } else { overlay.hide() }.ok()?;
    }
}

struct Overlay {
    conn: RustConnection,
    win: Window,
    image: Pixmap,
    gc: Gcontext,
    composited: bool,
    frames: Cell<u32>,
}

// x11rb keeps every request it sends until the server is known to have
// processed it, and the marker never waits for a reply: without a round
// trip that queue grows for the whole life of the server (~7 requests a
// frame). A sync every SYNC_EVERY frames, and at the end of each
// animation, lets x11rb drop them.
const SYNC_EVERY: u32 = 60;

impl Overlay {
    fn open() -> Option<Self> {
        let (conn, n) = x11rb::connect(None).ok()?;
        let screen = &conn.setup().roots[n];
        let visual = screen.allowed_depths.iter().find(|d| d.depth == 32)?.visuals.first()?.visual_id;
        let id = || conn.generate_id().ok();
        let (win, image, gc, colors) = (id()?, id()?, id()?, id()?);
        let size = SIZE as u16;
        conn.create_colormap(ColormapAlloc::NONE, colors, screen.root, visual).ok()?;
        let aux = CreateWindowAux::new().override_redirect(1).colormap(colors).border_pixel(0);
        conn.create_window(32, win, screen.root, 0, 0, size, size, 0, WindowClass::INPUT_OUTPUT, visual, &aux).ok()?;
        conn.create_pixmap(32, image, win, size, size).ok()?;
        conn.create_gc(gc, image, &CreateGCAux::new()).ok()?;
        let (name, class) = (AtomEnum::WM_NAME, AtomEnum::WM_CLASS);
        conn.change_property8(PropMode::REPLACE, win, name, AtomEnum::STRING, b"agent-marker").ok()?;
        conn.change_property8(PropMode::REPLACE, win, class, AtomEnum::STRING, b"agent-marker\0agent-marker\0").ok()?;
        // Click-through: with an empty input shape the pointer is never
        // "on" the marker, so the app below misses no event either.
        conn.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, win, 0, 0, &[])
            .ok()?
            .check()
            .ok()?;
        let manager = conn.intern_atom(false, format!("_NET_WM_CM_S{n}").as_bytes()).ok()?.reply().ok()?.atom;
        let composited = conn.get_selection_owner(manager).ok()?.reply().ok()?.owner != x11rb::NONE;
        Some(Overlay { conn, win, image, gc, composited, frames: Cell::new(0) })
    }

    // Round trip to the server (see SYNC_EVERY).
    fn sync(&self) -> Result<(), ReplyError> {
        let t = Instant::now();
        self.conn.sync()?;
        self.frames.set(0);
        if crate::atspi_conn::profile_on() {
            eprintln!("[marker] sync {} us", t.elapsed().as_micros());
        }
        Ok(())
    }

    fn draw(&self, scene: &Scene) -> Result<(), ReplyError> {
        let (c, win, size) = (&self.conn, self.win, SIZE as u16);
        let mut pixels = scene.draw().take();
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2); // RGBA to the BGRA of X11
        }
        c.put_image(ImageFormat::Z_PIXMAP, self.image, self.gc, size, size, 0, 0, 0, 32, &pixels)?;
        if !self.composited {
            // No transparency without a compositor: cut the window.
            let solid = solid_runs(&pixels);
            c.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, win, 0, 0, &solid)?;
        }
        // As a background the server repaints it by itself when needed.
        c.change_window_attributes(win, &ChangeWindowAttributesAux::new().background_pixmap(self.image))?;
        let (x, y) = scene.corner();
        c.configure_window(win, &ConfigureWindowAux::new().x(x).y(y).stack_mode(StackMode::ABOVE))?;
        c.map_window(win)?;
        c.clear_area(false, win, 0, 0, 0, 0)?;
        self.frames.set(self.frames.get() + 1);
        if self.frames.get() >= SYNC_EVERY {
            return self.sync();
        }
        Ok(c.flush()?)
    }

    fn hide(&self) -> Result<(), ReplyError> {
        self.conn.unmap_window(self.win)?;
        self.sync()
    }
}

// Horizontal runs of pixels that are more than half opaque.
fn solid_runs(pixels: &[u8]) -> Vec<Rectangle> {
    let mut runs: Vec<Rectangle> = Vec::new();
    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = ((i as i32 % SIZE) as i16, (i as i32 / SIZE) as i16);
        if p[3] < 128 {
            continue;
        }
        match runs.last_mut() {
            Some(r) if r.y == y && r.x + r.width as i16 == x => r.width += 1,
            _ => runs.push(Rectangle { x, y, width: 1, height: 1 }),
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solid_runs_cover_opaque_pixels_only() {
        let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
        for (x, y, alpha) in [(3, 0, 255), (4, 0, 200), (5, 0, 90), (SIZE - 1, 1, 255), (0, 2, 255)] {
            pixels[((y * SIZE + x) * 4 + 3) as usize] = alpha;
        }
        let runs: Vec<_> = solid_runs(&pixels).iter().map(|r| (r.x, r.y, r.width, r.height)).collect();
        assert_eq!(runs, [(3, 0, 2, 1), (SIZE as i16 - 1, 1, 1, 1), (0, 2, 1, 1)]);
    }
}
