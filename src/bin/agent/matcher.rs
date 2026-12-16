// Choix de l'élément visé, côté agent : nom flou, rôle (avec alias),
// app, fenêtre, visibilité, position. Tout est du code déterministe.

use crate::observe::{El, Obs};
use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Want {
    pub name: Option<String>,
    pub contains: Option<String>,
    pub role: Option<String>,
    pub app: Option<String>,
    pub window: Option<String>,
    pub nth: Option<usize>,
    pub exact: bool,
}

impl Want {
    pub fn from_value(v: &Value) -> Want {
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
        Want {
            name: s("name"),
            contains: s("contains"),
            role: s("role"),
            app: s("app"),
            window: s("window"),
            nth: v.get("nth").and_then(|x| x.as_u64()).map(|x| x as usize),
            exact: v.get("exact").and_then(|x| x.as_bool()).unwrap_or(false),
        }
    }

    pub fn to_value(&self) -> Value {
        let mut v = serde_json::json!({});
        for (k, x) in [("name", &self.name), ("contains", &self.contains), ("role", &self.role), ("app", &self.app), ("window", &self.window)] {
            if let Some(x) = x {
                v[k] = serde_json::json!(x);
            }
        }
        if let Some(n) = self.nth {
            v["nth"] = serde_json::json!(n);
        }
        if self.exact {
            v["exact"] = serde_json::json!(true);
        }
        v
    }

    pub fn describe(&self) -> String {
        let mut p = Vec::new();
        if let Some(r) = &self.role {
            p.push(r.clone());
        }
        if let Some(n) = &self.name {
            p.push(format!("'{n}'"));
        }
        if let Some(c) = &self.contains {
            p.push(format!("~'{c}'"));
        }
        if let Some(a) = &self.app {
            p.push(format!("app={a}"));
        }
        if let Some(w) = &self.window {
            p.push(format!("fenêtre={w}"));
        }
        if let Some(n) = self.nth {
            p.push(format!("n°{n}"));
        }
        p.join(" ")
    }
}

fn fold(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ÿ' => 'y',
        'ñ' => 'n',
        '_' => ' ',
        _ => c,
    }
}

// minuscules, accents retirés, "…"/"..." et ":" final retirés, espaces réduits
pub fn normalize(s: &str) -> String {
    let low: String = s.to_lowercase().chars().map(fold).collect();
    let low = low.replace("...", "").replace('…', "");
    let low = low.trim().trim_end_matches(':').to_string();
    low.split_whitespace().collect::<Vec<_>>().join(" ")
}

// 100 identique, 90 casse, 80 normalisé, 60 préfixe, 50 contient,
// 30 tous les mots voulus présents, 0 sinon.
pub fn name_score(cand: &str, want: &str) -> u32 {
    if cand == want {
        return 100;
    }
    if cand.to_lowercase() == want.to_lowercase() {
        return 90;
    }
    let (nc, nw) = (normalize(cand), normalize(want));
    if nw.is_empty() {
        return 0;
    }
    if nc == nw {
        return 80;
    }
    if nc.starts_with(&nw) {
        return 60;
    }
    if nc.contains(&nw) {
        return 50;
    }
    let toks: Vec<&str> = nc.split_whitespace().collect();
    if nw.split_whitespace().all(|t| toks.contains(&t)) {
        return 30;
    }
    0
}

pub fn role_ok(cand: &str, want: &str) -> bool {
    let c = cand.to_lowercase();
    let w = want.to_lowercase().replace(['_', '-'], " ");
    if c == w {
        return true;
    }
    match w.as_str() {
        "button" => c == "push button" || c == "toggle button",
        "menu item" | "menuitem" => c.ends_with("menu item"),
        "text" | "entry" | "input" => c == "text" || c == "entry" || c == "password text" || c == "text box",
        "item" => c.ends_with(" item") || c == "table cell" || c == "icon",
        "cell" => c == "table cell",
        "tab" => c == "page tab",
        "checkbox" => c == "check box",
        _ => false,
    }
}

pub struct Ranked {
    pub idx: usize,
    pub ns: u32,
    pub score: i64,
    pub why: String,
}

// Candidats triés du meilleur au moins bon. Critères : qualité du nom,
// visible avec une surface, dans la fenêtre active ou un menu ouvert,
// actif (sensitive), puis l'ordre du document.
pub fn rank(obs: &Obs, want: &Want) -> Vec<Ranked> {
    let mut out = Vec::new();
    for (i, e) in obs.els.iter().enumerate() {
        if let Some(r) = &want.role {
            if !role_ok(&e.role, r) {
                continue;
            }
        }
        if let Some(a) = &want.app {
            if !normalize(&e.app).contains(&normalize(a)) {
                continue;
            }
        }
        if let Some(w) = &want.window {
            if !normalize(&e.window).contains(&normalize(w)) {
                continue;
            }
        }
        let mut ns = 0;
        if let Some(n) = &want.name {
            ns = name_score(&e.name, n);
            if ns == 0 || (want.exact && ns < 90) {
                continue;
            }
        }
        if let Some(c) = &want.contains {
            let hay = format!("{} {}", e.name, e.text.clone().unwrap_or_default());
            if !normalize(&hay).contains(&normalize(c)) {
                continue;
            }
            ns = ns.max(50);
        }
        let mut score = ns as i64 * 10;
        let mut why = vec![format!("nom {ns}")];
        if e.showing && e.has_area() {
            score += 60;
            why.push("visible".into());
        }
        if e.popup {
            score += 50;
            why.push("menu ouvert".into());
        } else if e.window_focused {
            score += 40;
            why.push("fenêtre active".into());
        }
        if e.sensitive {
            score += 10;
        } else {
            why.push("grisé".into());
        }
        out.push(Ranked { idx: i, ns, score, why: why.join(", ") });
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then(obs.els[a.idx].order.cmp(&obs.els[b.idx].order)));
    if let Some(n) = want.nth {
        // n-ième dans l'ordre du document parmi les meilleurs noms
        let top = out.first().map(|r| r.ns).unwrap_or(0);
        let mut same: Vec<Ranked> = out.into_iter().filter(|r| r.ns == top).collect();
        same.sort_by_key(|r| obs.els[r.idx].order);
        return same.into_iter().skip(n).take(1).collect();
    }
    out
}

pub fn best<'a>(obs: &'a Obs, want: &Want) -> Option<(&'a El, String)> {
    rank(obs, want).into_iter().next().map(|r| (&obs.els[r.idx], r.why))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scores() {
        assert_eq!(name_score("Save As…", "save as"), 80);
        assert_eq!(name_score("Incrémenter", "incrementer"), 80);
        assert_eq!(name_score("New Tab", "New"), 60);
        assert_eq!(name_score("Open Tab", "tab open"), 30);
        assert_eq!(name_score("Close", "Open"), 0);
        assert!(role_ok("push button", "button"));
        assert!(role_ok("text box", "text"));
    }
}
