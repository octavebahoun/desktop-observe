use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

// Longer than any normal wait or open_app; only a stuck server hits it.
const REPLY_TIMEOUT: Duration = Duration::from_secs(120);

// One connection per request: the server handles one client at a
// time, so an idle agent must not keep the others waiting.
pub fn call(req: &Value) -> Result<Value, String> {
    let addr = std::env::var("DESKTOP_OBSERVE_ADDR").unwrap_or_else(|_| "127.0.0.1:8765".into());
    let mut stream = TcpStream::connect(&addr)
        .map_err(|e| format!("desktop-observe is not reachable on {addr} ({e}): start the desktop-observe server first"))?;
    let io = |e: std::io::Error| format!("desktop-observe did not answer: {e}");
    stream.set_read_timeout(Some(REPLY_TIMEOUT)).map_err(io)?;
    writeln!(stream, "{req}").map_err(io)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).map_err(io)?;
    serde_json::from_str(&line).map_err(|e| format!("unreadable desktop-observe reply: {e}"))
}
