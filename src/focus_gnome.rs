use std::sync::OnceLock;
use zbus::proxy;

// Client for the GNOME Shell extension `desktop-observe-focus@local`:
// it reads and focuses Mutter windows in-process, over D-Bus, and
// injects input (gestures: input_gnome.rs).
// The session connection is opened on first use and kept, like the
// AT-SPI connection. Empty/None when unavailable.
// Must match the GetWindows signature in extension.js.
type WindowTuple = (u64, String, String, i32, i32, i32, i32, i32, bool, bool, i32, i32, i32, i32);

#[proxy(
    interface = "org.desktop_observe.Focus",
    default_path = "/org/desktop_observe/Focus"
)]
pub(crate) trait Focus {
    fn get_windows(&self) -> zbus::Result<Vec<WindowTuple>>;
    fn activate_window(&self, id: u64) -> zbus::Result<bool>;
    fn move_pointer(&self, x: i32, y: i32) -> zbus::Result<()>;
    fn button(&self, button: u32, pressed: bool) -> zbus::Result<()>;
    fn scroll(&self, direction: u32) -> zbus::Result<()>;
    fn key(&self, keysym: u32, pressed: bool) -> zbus::Result<()>;
    fn type_text(&self, text: &str) -> zbus::Result<()>;
}

#[derive(Clone)]
pub struct MutterWindow {
    pub id: u64,
    pub app: String,
    pub title: String,
    pub pid: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
    pub focused: bool,
    pub workspace: i32,
    pub monitor: i32,
    pub client_x: i32,
    pub client_y: i32,
}

impl MutterWindow {
    // Screen origin of the window's AT-SPI coordinates, from the
    // extents AT-SPI gives to the whole window. Same size as the
    // visible frame (GTK4, X11 apps): align both. Else (GTK3 and
    // Chromium shadows) the app counts from its client area.
    pub fn origin(&self, (x, y, width, height): (i32, i32, i32, i32)) -> (i32, i32) {
        if (width, height) == (self.width, self.height) {
            (self.x - x, self.y - y)
        } else {
            (self.client_x, self.client_y)
        }
    }
}

static CONN: OnceLock<zbus::Connection> = OnceLock::new();

async fn conn() -> Option<zbus::Connection> {
    if let Some(c) = CONN.get() {
        return Some(c.clone());
    }
    match zbus::Connection::session().await {
        Ok(c) => {
            let _ = CONN.set(c);
            CONN.get().cloned()
        }
        Err(_) => None,
    }
}

pub(crate) async fn proxy() -> Option<FocusProxy<'static>> {
    let conn = conn().await?;
    FocusProxy::builder(&conn)
        .destination("org.desktop_observe.Focus")
        .ok()?
        .build()
        .await
        .ok()
}

pub async fn windows() -> Vec<MutterWindow> {
    let Some(proxy) = proxy().await else {
        return Vec::new();
    };
    let Ok(list) = proxy.get_windows().await else {
        return Vec::new();
    };
    list.into_iter()
        .map(|(id, app, title, pid, x, y, width, height, minimized, focused, workspace, monitor, client_x, client_y)| {
            MutterWindow {
                id,
                app,
                title: title.trim().to_string(),
                pid,
                x,
                y,
                width,
                height,
                minimized,
                focused,
                workspace,
                monitor,
                client_x,
                client_y,
            }
        })
        .collect()
}

// Ok(false) when the window is gone.
pub async fn activate(id: u64) -> Result<bool, String> {
    let proxy = proxy().await.ok_or("session bus unavailable")?;
    proxy.activate_window(id).await.map_err(|e| {
        format!("GNOME extension desktop-observe-focus missing or outdated (install it, then log in again): {e}")
    })
}

#[cfg(test)]
mod tests {
    use super::MutterWindow;

    // Rectangles measured on GNOME Shell 50.1.
    #[test]
    fn origin_per_toolkit() {
        let win = |frame: (i32, i32, i32, i32), client: (i32, i32)| MutterWindow {
            id: 1, app: String::new(), title: String::new(), pid: 1,
            x: frame.0, y: frame.1, width: frame.2, height: frame.3,
            minimized: false, focused: true, workspace: 0, monitor: 0,
            client_x: client.0, client_y: client.1,
        };
        let gtk3 = win((433, 182, 500, 437), (407, 159));
        assert_eq!(gtk3.origin((0, 0, 552, 489)), (407, 159));
        let gtk4 = win((483, 250, 400, 300), (469, 238));
        assert_eq!(gtk4.origin((0, 0, 400, 300)), (483, 250));
        let x11 = win((433, 182, 500, 437), (433, 219));
        assert_eq!(x11.origin((0, -37, 500, 437)), (433, 219));
    }
}
