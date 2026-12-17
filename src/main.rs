mod act;
mod agent_state;
mod atspi_conn;
mod detect;
mod element_act;
mod filter;
mod focus_gnome;
mod input;
mod input_gnome;
mod join_all;
mod json;
mod launch;
mod marker;
mod menu;
mod observe_wayland;
mod observe_x11;
mod query;
mod registry;
mod target;
mod text_match;
mod tree;
mod window_act;
mod window_wayland;
mod x11_type;
mod x11_windows;

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

// Local server: one JSON object per line, one JSON line back.
//   {"type":"observe"}  {"type":"act","action":...}  {"type":"find",...}
//   {"type":"wait",...} {"type":"detect"}
// A connection may send several lines in a row (kept open until EOF
// or the first line that is not JSON, see handle).
// Listen address: DESKTOP_OBSERVE_ADDR (default 127.0.0.1:8765).

fn observe(req: &Value) -> String {
    // Explicit adapter, else the detected session. Unknown falls back
    // to AT-SPI (observe_wayland), which works on X11 and Wayland.
    match req.get("type").and_then(|t| t.as_str()).unwrap_or("observe") {
        "observe_x11" => agent_state::inject(observe_x11::observe_x11_with(req)),
        "observe_wayland" => agent_state::inject(observe_wayland::observe_wayland()),
        _ => match detect::preferred() {
            "x11" => agent_state::inject(observe_x11::observe_x11_with(req)),
            _ => agent_state::inject(observe_wayland::observe_wayland()),
        },
    }
}

async fn with_conn<F, Fut>(f: F) -> String
where
    F: FnOnce(zbus::Connection) -> Fut,
    Fut: std::future::Future<Output = Value>,
{
    match atspi_conn::conn().await {
        Some(c) => f(c).await.to_string(),
        None => json!({"ok": false, "error": "accessibility bus unavailable"}).to_string(),
    }
}

fn dispatch(req: Value) -> String {
    let ty = req.get("type").and_then(|t| t.as_str()).unwrap_or("");
    match ty {
        "act" => act::act(&req),
        "observe" | "observe_x11" | "observe_wayland" => observe(&req),
        "detect" => detect::detect_json(),
        "find" => futures_lite::future::block_on(with_conn(|c| async move { query::find(&c, &req).await })),
        "wait" => {
            let r = req.clone();
            futures_lite::future::block_on(with_conn(|c| async move { query::wait(&c, &r).await }))
        }
        "ping" => json!({"ok": true, "type": "pong"}).to_string(),
        _ => json!({
            "ok": false,
            "error": "unknown type, send observe, act, find, wait, detect (or observe_x11 / observe_wayland)"
        })
        .to_string(),
    }
}

fn handle(stream: TcpStream) {
    let mut writer = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        // Security: stop at the first line that is not JSON. A web page
        // can POST to this port; its HTTP request line and headers come
        // first, and skipping them would run the actions in the body.
        let req: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(writer, "{}", json!({"ok": false, "error": format!("invalid JSON: {e}")}));
                return;
            }
        };
        let t0 = std::time::Instant::now();
        let reply = dispatch(req);
        if atspi_conn::profile_on() {
            let head: String = line.chars().take(160).collect();
            eprintln!("[req] {}ms {}", t0.elapsed().as_millis(), head);
        }
        if writeln!(writer, "{reply}").is_err() {
            return;
        }
    }
}

fn main() {
    let addr = std::env::var("DESKTOP_OBSERVE_ADDR").unwrap_or_else(|_| "127.0.0.1:8765".into());
    let listener = TcpListener::bind(&addr).unwrap_or_else(|e| panic!("bind {addr}: {e}"));
    eprintln!("desktop-observe listening on {addr} (adapter: {})", detect::preferred());
    for stream in listener.incoming() {
        match stream {
            Ok(s) => handle(s),
            Err(_) => continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    // Send raw bytes to handle() over a real socket, return the replies.
    fn exchange(input: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.write_all(input.as_bytes()).unwrap();
        client.shutdown(std::net::Shutdown::Write).unwrap();
        handle(listener.accept().unwrap().0);
        // The server may close with unread input (reset): keep what came.
        let mut out = Vec::new();
        let _ = client.read_to_end(&mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn several_json_lines_on_one_connection() {
        let out = exchange("{\"type\":\"ping\"}\n\n{\"type\":\"ping\"}\n");
        assert_eq!(out.matches("pong").count(), 2);
    }

    #[test]
    fn http_request_body_is_never_run() {
        let out = exchange(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:8765\r\nContent-Type: text/plain\r\n\r\n{\"type\":\"ping\"}\n",
        );
        assert!(!out.contains("pong"), "{out}");
    }
}
