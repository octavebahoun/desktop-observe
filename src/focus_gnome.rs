use std::sync::OnceLock;
use zbus::proxy;

// Client for the GNOME Shell extension `desktop-observe-focus@local`:
// it reads and focuses Mutter windows in-process, over D-Bus.
// The session connection is opened on first use and kept, like the
// AT-SPI connection. Empty/None when unavailable.
// Must match the GetWindows signature in extension.js.
type WindowTuple = (u64, String, String, i32, i32, i32, i32, i32, bool, bool, i32, i32);

#[proxy(
    interface = "org.desktop_observe.Focus",
    default_path = "/org/desktop_observe/Focus"
)]
trait Focus {
    fn get_windows(&self) -> zbus::Result<Vec<WindowTuple>>;
    fn activate_window(&self, id: u64) -> zbus::Result<bool>;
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

async fn proxy() -> Option<FocusProxy<'static>> {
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
        .map(|(id, app, title, pid, x, y, width, height, minimized, focused, workspace, monitor)| {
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
