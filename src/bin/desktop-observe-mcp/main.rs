// MCP server: exposes desktop-observe to AI agents (Claude, Jarvis...)
// as four tools. Speaks MCP on stdin/stdout, one JSON message per
// line, and forwards each tool call to the desktop-observe server.
//
//   backend.rs  one request to desktop-observe over TCP
//   rpc.rs      MCP messages (initialize, tools/list, tools/call)
//   tools.rs    tool names, descriptions and schemas

// The act schema is one long json! literal.
#![recursion_limit = "256"]

mod backend;
mod rpc;
mod tools;

use std::io::{BufRead, Write};

fn main() {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { return };
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = rpc::handle(&line, backend::call) {
            if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
                return;
            }
        }
    }
}
