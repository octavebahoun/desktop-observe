use std::sync::OnceLock;
use zbus::proxy;

// Client for the GNOME Shell extension `desktop-observe-focus@local`:
// it reads Mutter windows in-process and answers over D-Bus.
// The session connection is opened on first use and kept, like the
// AT-SPI connection. Empty/None when unavailable.
#[proxy(
    interface = "org.desktop_observe.Focus",
    default_path = "/org/desktop_observe/Focus"
)]
trait Focus {
    fn get_focused_window(&self) -> zbus::Result<(String, String, i32, bool)>;
    fn get_windows(
        &self,
    ) -> zbus::Result<Vec<(String, String, i32, i32, i32, i32, i32, bool, i32, i32)>>;
}

#[derive(Clone)]
#[allow(dead_code)] // app/pid kept for future pid-based matching
pub struct MutterWindow {
    pub app: String,
    pub title: String,
    pub pid: i32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub minimized: bool,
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

pub async fn focused_pid() -> Option<i32> {
    let (_app, _title, pid, focused) = proxy().await?.get_focused_window().await.ok()?;
    if focused && pid > 0 {
        return Some(pid);
    }
    None
}

pub async fn windows() -> Vec<MutterWindow> {
    let Some(proxy) = proxy().await else {
        return Vec::new();
    };
    let Ok(list) = proxy.get_windows().await else {
        return Vec::new();
    };
    list.into_iter()
        .map(|(app, title, pid, x, y, width, height, minimized, workspace, monitor)| {
            MutterWindow {
                app,
                title: title.trim().to_string(),
                pid,
                x,
                y,
                width,
                height,
                minimized,
                workspace,
                monitor,
            }
        })
        .collect()
}
