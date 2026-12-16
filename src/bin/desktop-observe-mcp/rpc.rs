use crate::tools;
use serde_json::{json, Value};

// Handshake versions (initialize). 2026-07-28 dropped the handshake:
// its clients probe server/discover, get "method not found" here, and
// fall back to initialize as the spec asks.
const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i32 = -32700;
const METHOD_NOT_FOUND: i32 = -32601;
const INVALID_PARAMS: i32 = -32602;

type RpcResult = Result<Value, (i32, String)>;

// One incoming line -> the reply to write, None for notifications.
pub fn handle(line: &str, backend: impl Fn(&Value) -> Result<Value, String>) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(reply(Value::Null, Err((PARSE_ERROR, e.to_string())))),
    };
    let id = msg.get("id")?.clone();
    let params = &msg["params"];
    let result = match msg["method"].as_str()? {
        "initialize" => Ok(initialize(params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools::list()})),
        "tools/call" => call_tool(params, backend),
        other => Err((METHOD_NOT_FOUND, format!("method not found: {other}"))),
    };
    Some(reply(id, result))
}

fn reply(id: Value, result: RpcResult) -> Value {
    match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    }
}

fn initialize(params: &Value) -> Value {
    let asked = params["protocolVersion"].as_str().unwrap_or("");
    let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "desktop-observe", "version": env!("CARGO_PKG_VERSION")},
        "instructions": tools::INSTRUCTIONS,
    })
}

// A failed action is a tool result with isError, not a protocol
// error: the agent reads the reason and tries something else.
fn call_tool(params: &Value, backend: impl Fn(&Value) -> Result<Value, String>) -> RpcResult {
    let name = params["name"].as_str().unwrap_or("");
    if !tools::exists(name) {
        return Err((INVALID_PARAMS, format!("unknown tool: {name}")));
    }
    let mut req = match &params["arguments"] {
        Value::Null => json!({}),
        a if a.is_object() => a.clone(),
        _ => return Err((INVALID_PARAMS, "arguments must be an object".into())),
    };
    // Tool names are the request types of the desktop-observe protocol.
    req["type"] = json!(name);
    let (text, failed) = match backend(&req) {
        Ok(v) => (v.to_string(), v["ok"] == json!(false)),
        Err(e) => (e, true),
    };
    Ok(json!({"content": [{"type": "text", "text": text}], "isError": failed}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(msg: Value, server_reply: Result<Value, String>) -> Option<Value> {
        handle(&msg.to_string(), |_| server_reply.clone())
    }

    #[test]
    fn handshake_keeps_known_version_else_offers_latest() {
        for (asked, got) in [("2025-06-18", "2025-06-18"), ("1900-01-01", VERSIONS[0])] {
            let r = send(json!({"id": 1, "method": "initialize", "params": {"protocolVersion": asked}}), Ok(json!({}))).unwrap();
            assert_eq!(r["result"]["protocolVersion"], got);
        }
        assert!(send(json!({"method": "notifications/initialized"}), Ok(json!({}))).is_none());
    }

    #[test]
    fn call_forwards_arguments_with_the_tool_as_type() {
        let msg = json!({"id": 7, "method": "tools/call", "params": {"name": "act", "arguments": {"action": "key", "key": "ctrl+s"}}});
        let r = handle(&msg.to_string(), |req| {
            assert_eq!(*req, json!({"type": "act", "action": "key", "key": "ctrl+s"}));
            Ok(json!({"ok": true}))
        })
        .unwrap();
        assert_eq!(r["id"], 7);
        assert_eq!(r["result"]["isError"], false);
    }

    #[test]
    fn failures_reach_the_agent() {
        let call = json!({"id": 1, "method": "tools/call", "params": {"name": "observe"}});
        for bad in [Ok(json!({"ok": false, "error": "no"})), Err("unreachable".to_string())] {
            assert_eq!(send(call.clone(), bad).unwrap()["result"]["isError"], true);
        }
        let unknown = json!({"id": 1, "method": "tools/call", "params": {"name": "rm"}});
        assert_eq!(send(unknown, Ok(json!({}))).unwrap()["error"]["code"], INVALID_PARAMS);
        let method = json!({"id": 1, "method": "server/discover"});
        assert_eq!(send(method, Ok(json!({}))).unwrap()["error"]["code"], METHOD_NOT_FOUND);
    }
}
