use atspi::ObjectRefOwned;
use std::sync::Mutex;

// Element references handed to the agent: every observe numbers its
// elements ("ref": n) and keeps their AT-SPI object refs here, so an
// act can target {"ref": n} directly. find appends to the same list.
// A stale ref (toolkit rebuilt the widget, e.g. GTK3 menus) is
// re-resolved by role + name + app (see target.rs).
#[derive(Clone)]
pub struct Entry {
    pub obj: ObjectRefOwned,
    pub name: String,
    pub role: String,
    pub app: String,
    pub pid: i32,
    pub offset: (i32, i32),
}

static REG: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

pub fn reset() {
    if let Ok(mut g) = REG.lock() {
        g.clear();
    }
}

pub fn push(e: Entry) -> usize {
    match REG.lock() {
        Ok(mut g) => {
            g.push(e);
            g.len() - 1
        }
        Err(_) => usize::MAX,
    }
}

pub fn get(i: usize) -> Option<Entry> {
    REG.lock().ok()?.get(i).cloned()
}
