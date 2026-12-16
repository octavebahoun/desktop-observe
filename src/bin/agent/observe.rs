// Lecture d'une réponse "observe" du serveur : éléments à plat avec
// leur fenêtre, liste des fenêtres, empreinte pour détecter un changement.

use serde_json::Value;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Clone, Debug)]
pub struct El {
    pub r: Option<u64>,
    pub name: String,
    pub role: String,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
    pub showing: bool,
    pub sensitive: bool,
    pub focused: bool,
    pub checked: bool,
    pub selected: bool,
    pub text: Option<String>,
    pub app: String,
    pub window: String,
    pub window_focused: bool,
    pub popup: bool,
    pub order: usize,
}

impl El {
    pub fn center(&self) -> (i64, i64) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }
    pub fn has_area(&self) -> bool {
        self.w > 0 && self.h > 0
    }
    pub fn label(&self) -> String {
        format!("{} '{}'", self.role, self.name)
    }
}

#[derive(Clone, Debug)]
pub struct Win {
    pub id: u64,
    pub title: String,
    pub class: String,
    pub app: String,
    pub pid: i64,
    pub minimized: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Obs {
    pub els: Vec<El>,
    pub wins: Vec<Win>,
    pub focused_title: String,
    pub focused_app: String,
    pub focused_id: u64,
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}
fn i(v: &Value, k: &str) -> i64 {
    v.get(k).and_then(|x| x.as_i64()).unwrap_or(0)
}
fn b(v: &Value, k: &str) -> bool {
    v.get(k).and_then(|x| x.as_bool()).unwrap_or(false)
}

pub fn parse(v: &Value) -> Obs {
    let mut o = Obs::default();
    if let Some(f) = v.get("focused_window") {
        o.focused_title = s(f, "title");
        o.focused_app = s(f, "app");
        o.focused_id = f.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
    }
    let mut order = 0;
    for app in v.get("apps").and_then(|a| a.as_array()).into_iter().flatten() {
        let app_name = if app.get("app").is_some() { s(app, "app") } else { s(app, "name") };
        for w in app.get("windows").and_then(|a| a.as_array()).into_iter().flatten() {
            let popup = b(w, "popup");
            let title = s(w, "title");
            let focused = b(w, "focused");
            if !popup {
                o.wins.push(Win {
                    id: w.get("id").and_then(|x| x.as_u64()).unwrap_or(0),
                    title: title.clone(),
                    class: s(w, "class"),
                    app: app_name.clone(),
                    pid: i(w, "pid"),
                    minimized: b(w, "minimized"),
                    maximized: b(w, "maximized"),
                    fullscreen: b(w, "fullscreen"),
                });
            }
            for e in w.get("elements").and_then(|a| a.as_array()).into_iter().flatten() {
                let r = e.get("ref").and_then(|x| x.as_u64()).filter(|r| *r != u64::MAX);
                o.els.push(El {
                    r,
                    name: s(e, "name"),
                    role: s(e, "role"),
                    x: i(e, "x"),
                    y: i(e, "y"),
                    w: i(e, "width"),
                    h: i(e, "height"),
                    showing: e.get("showing").and_then(|x| x.as_bool()).unwrap_or(true),
                    sensitive: e.get("sensitive").and_then(|x| x.as_bool()).unwrap_or(true),
                    focused: b(e, "focused"),
                    checked: b(e, "checked"),
                    selected: b(e, "selected"),
                    text: e.get("text").and_then(|x| x.as_str()).map(|t| t.to_string()),
                    app: app_name.clone(),
                    window: title.clone(),
                    window_focused: focused,
                    popup,
                    order,
                });
                order += 1;
            }
        }
    }
    o
}

// Élément d'une réponse "find" du serveur.
pub fn element_from_find(e: &Value) -> Option<El> {
    let r = e.get("ref").and_then(|x| x.as_u64()).filter(|r| *r != u64::MAX)?;
    Some(El {
        r: Some(r),
        name: s(e, "name"),
        role: s(e, "role"),
        x: i(e, "x"),
        y: i(e, "y"),
        w: i(e, "width"),
        h: i(e, "height"),
        showing: e.get("showing").and_then(|x| x.as_bool()).unwrap_or(true),
        sensitive: e.get("sensitive").and_then(|x| x.as_bool()).unwrap_or(true),
        focused: b(e, "focused"),
        checked: b(e, "checked"),
        selected: b(e, "selected"),
        text: e.get("text").and_then(|x| x.as_str()).map(|t| t.to_string()),
        app: s(e, "app"),
        window: s(e, "window"),
        window_focused: false,
        popup: false,
        order: usize::MAX,
    })
}

impl Obs {
    // Empreinte de ce qui est visible : fenêtre active, fenêtres, et
    // pour chaque élément nom/rôle/texte/états. Sert à vérifier qu'une
    // action a eu un effet.
    pub fn digest(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.focused_id.hash(&mut h);
        self.focused_title.hash(&mut h);
        for w in &self.wins {
            (w.id, &w.title, w.minimized, w.maximized, w.fullscreen).hash(&mut h);
        }
        for e in &self.els {
            (&e.name, &e.role, &e.text, e.checked, e.selected, e.focused, e.popup).hash(&mut h);
        }
        h.finish()
    }

    // Tout le texte lisible de la fenêtre active (et de ses popups).
    pub fn visible_text_contains(&self, needle: &str) -> Option<&El> {
        let n = crate::matcher::normalize(needle);
        self.els.iter().find(|e| {
            (e.window_focused || e.popup)
                && (crate::matcher::normalize(&e.name).contains(&n)
                    || e.text.as_deref().map(|t| crate::matcher::normalize(t).contains(&n)).unwrap_or(false))
        })
    }
}
