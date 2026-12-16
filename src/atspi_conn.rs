use atspi::connection::common::events::{
    FocusEvents, KeyboardEvents, MouseEvents, ObjectEvents, WindowEvents,
};
use atspi::proxy::accessible::AccessibleProxy;
use atspi::AccessibilityConnection;
use std::sync::OnceLock;
use std::time::Duration;

// AT-SPI bus access for the whole server lifetime, shared by the X11
// and Wayland adapters. Two connections to the same bus:
// - LISTENER (atspi::AccessibilityConnection) registers us as an
//   event listener, the silent screen-reader posture some Electron
//   apps need before they build their tree;
// - CALLS (plain zbus) carries every query/action with a method
//   timeout, so one frozen app (modal loop, busy main thread) can
//   never hang the server: its calls fail after the timeout.
// Bus address, in order: AT_SPI_BUS_ADDRESS, on X11 the AT_SPI_BUS
// property of the root window (what libatspi reads; right even when
// several sessions share one machine), org.a11y.Bus on the session bus.
static LISTENER: OnceLock<AccessibilityConnection> = OnceLock::new();
static CALLS: OnceLock<zbus::Connection> = OnceLock::new();

pub(crate) fn profile_on() -> bool {
    std::env::var_os("DESKTOP_OBSERVE_PROFILE").is_some()
}

fn call_timeout() -> Duration {
    let ms = std::env::var("DESKTOP_OBSERVE_CALL_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500u64);
    Duration::from_millis(ms)
}

pub fn bus_address_hint() -> Option<String> {
    if let Ok(a) = std::env::var("AT_SPI_BUS_ADDRESS") {
        if !a.trim().is_empty() {
            return Some(a.trim().to_string());
        }
    }
    if crate::detect::is_x11() {
        return crate::x11_windows::root_string_property("AT_SPI_BUS");
    }
    None
}

async fn session_bus_address() -> Option<String> {
    let session = zbus::Connection::session().await.ok()?;
    let proxy = atspi::proxy::bus::BusProxy::new(&session).await.ok()?;
    proxy.get_address().await.ok()
}

async fn address() -> Option<String> {
    match bus_address_hint() {
        Some(a) => Some(a),
        None => session_bus_address().await,
    }
}

// Query/action connection (with method timeout).
pub async fn conn() -> Option<zbus::Connection> {
    if let Some(c) = CALLS.get() {
        return Some(c.clone());
    }
    let addr = address().await?;
    let parsed = addr.parse::<zbus::Address>().ok()?;
    // Listener first: apps see a registered screen-reader client.
    // Bounded: registration goes through the registry daemon, which
    // can stall while an app sits in a modal loop.
    if LISTENER.get().is_none() {
        let p2 = parsed.clone();
        let done = with_timeout(Duration::from_secs(3), async move {
            let l = AccessibilityConnection::from_address(p2).await.ok()?;
            let _ = LISTENER.set(l.clone());
            let _ = atspi::connection::set_session_accessibility(true).await;
            let _ = l.register_event::<KeyboardEvents>().await;
            let _ = l.register_event::<MouseEvents>().await;
            let _ = l.register_event::<ObjectEvents>().await;
            let _ = l.register_event::<WindowEvents>().await;
            let _ = l.register_event::<FocusEvents>().await;
            Some(())
        })
        .await;
        if profile_on() {
            eprintln!("[atspi] listener registration complete={}", done.flatten().is_some());
        }
    }
    let c = zbus::connection::Builder::address(parsed)
        .ok()?
        .method_timeout(call_timeout())
        .build()
        .await
        .ok()?;
    if profile_on() {
        eprintln!("[atspi] bus {addr} timeout={:?}", call_timeout());
    }
    let _ = CALLS.set(c);
    CALLS.get().cloned()
}

// The registry's desktop root (children = accessible apps).
pub async fn root(conn: &zbus::Connection) -> Option<AccessibleProxy<'static>> {
    AccessibleProxy::builder(conn)
        .destination("org.a11y.atspi.Registry")
        .ok()?
        .path("/org/a11y/atspi/accessible/root")
        .ok()?
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .ok()
}

// Run a future with a deadline; None when it did not finish in time.
pub async fn with_timeout<T, F: std::future::Future<Output = T>>(d: Duration, fut: F) -> Option<T> {
    futures_lite::future::or(async { Some(fut.await) }, async {
        async_io::Timer::after(d).await;
        None
    })
    .await
}

// Unix pid of the process owning an AT-SPI bus name (one app).
pub async fn pid_of_bus_name(conn: &zbus::Connection, bus: &str) -> Option<i32> {
    let proxy = zbus::fdo::DBusProxy::new(conn).await.ok()?;
    let name = zbus::names::BusName::try_from(bus).ok()?;
    proxy
        .get_connection_unix_process_id(name)
        .await
        .ok()
        .map(|p| p as i32)
}
