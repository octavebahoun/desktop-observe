use crate::json::esc;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

// Cursor/state owned by the agent itself: every act we execute updates
// this state, and observe returns it. Under Wayland the agent cannot
// read the user's real cursor, but it always knows its own gestures.
// State goes stale if the user moves the mouse by hand; updated_at
// (unix seconds) lets the LLM judge freshness.
#[derive(Clone)]
pub struct AgentState {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub last_action: String,
    pub updated_at: u64,
}

impl AgentState {
    pub const fn new() -> Self {
        AgentState {
            x: None,
            y: None,
            last_action: String::new(),
            updated_at: 0,
        }
    }
}

static STATE: Mutex<AgentState> = Mutex::new(AgentState::new());

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn record(x: i32, y: i32, action: &str) {
    crate::marker::show(x, y, action);
    if let Ok(mut s) = STATE.lock() {
        s.x = Some(x);
        s.y = Some(y);
        s.last_action = action.to_string();
        s.updated_at = now_secs();
    }
}

pub fn record_move(x: i32, y: i32) {
    record(x, y, "move");
}

pub fn record_click(x: i32, y: i32) {
    record(x, y, "click");
}

pub fn record_action(x: i32, y: i32, action: &str) {
    record(x, y, action);
}

// Keyboard actions have no coordinates: keep the last known cursor
// (or none) instead of jumping to (0,0), only update the action.
fn record_no_point(action: &str) {
    if let Ok(mut s) = STATE.lock() {
        s.last_action = action.to_string();
        s.updated_at = now_secs();
        if let (Some(x), Some(y)) = (s.x, s.y) {
            crate::marker::show(x, y, action);
        }
    }
}

pub fn record_key() {
    record_no_point("key");
}

pub fn record_type() {
    record_no_point("type");
}

pub fn json_fields() -> String {
    let s = STATE.lock().map(|g| g.clone()).unwrap_or_else(|_| AgentState::new());
    let cursor = match (s.x, s.y) {
        (Some(x), Some(y)) => format!("{{\"x\":{x},\"y\":{y}}}"),
        _ => "null".to_string(),
    };
    format!(
        "\"agent_cursor\":{},\"last_action\":\"{}\",\"cursor_updated_at\":{}",
        cursor,
        esc(&s.last_action),
        s.updated_at
    )
}

// Append agent cursor fields inside an existing JSON object reply.
pub fn inject(json: String) -> String {
    match json.strip_suffix('}') {
        Some(prefix) => format!("{},{}}}", prefix, json_fields()),
        None => json,
    }
}
