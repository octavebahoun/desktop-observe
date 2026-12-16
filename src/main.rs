mod act;
mod agent_state;
mod detect;
mod filter;
mod focus_gnome;
mod join_all;
mod json;
mod marker;
mod observe_wayland;
mod observe_x11;
mod tree;

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

fn dispatch(line: &str) -> String {
    if line.contains("\"act\"") {
        act::act(line)
    } else if line.contains("observe_x11") {
        agent_state::inject(observe_x11::observe_x11())
    } else if line.contains("observe_wayland") {
        agent_state::inject(observe_wayland::observe_wayland())
    } else if line.contains("detect") {
        detect::detect_json()
    } else if line.contains("observe") {
        // Default: pick the adapter from the detected session.
        // Unknown falls back to AT-SPI, which works on X11 and Wayland.
        // Every observe also returns the agent's own cursor state.
        let reply = match detect::detect().preferred.as_str() {
            "x11" => observe_x11::observe_x11(),
            _ => observe_wayland::observe_wayland(),
        };
        agent_state::inject(reply)
    } else {
        "{\"ok\":false,\"error\":\"unknown type, send observe, observe_x11, observe_wayland or detect\"}"
            .to_string()
    }
}

fn handle(mut stream: TcpStream) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let _ = writeln!(stream, "{}", dispatch(&line));
}

fn main() {
    let listener = TcpListener::bind("127.0.0.1:8765").expect("bind 127.0.0.1:8765");
    eprintln!("desktop-observe listening on 127.0.0.1:8765");
    for stream in listener.incoming() {
        match stream {
            Ok(s) => handle(s),
            Err(_) => continue,
        }
    }
}
