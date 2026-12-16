use std::collections::HashSet;

// Name matching shared by observe (window/frame titles) and element
// targeting. Accessible names differ slightly from what an agent
// writes: mnemonic underscores, ellipses, accents, case, trailing
// colons. Matching goes from strict to loose, with a score.

fn fold_char(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' => 'e',
        'ì' | 'í' | 'î' | 'ï' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' => 'o',
        'ù' | 'ú' | 'û' | 'ü' => 'u',
        'ý' | 'ÿ' => 'y',
        '×' => 'x',
        c => c,
    }
}

pub fn normalize(s: &str) -> String {
    let low = s.to_lowercase().replace('…', "").replace("...", "");
    let folded: String = low
        .chars()
        .filter(|c| *c != '_')
        .map(fold_char)
        .collect();
    folded
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_end_matches(':')
        .trim()
        .to_string()
}

// Token-overlap similarity (Jaccard).
pub fn title_score(a: &str, b: &str) -> f64 {
    let sa: HashSet<&str> = a.split_whitespace().collect();
    let sb: HashSet<&str> = b.split_whitespace().collect();
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    let union = sa.union(&sb).count() as f64;
    inter / union
}

// 0 = no match. 100 exact, 90 case-insensitive, 80 normalized,
// 60 prefix, 50 contains, 30 token overlap >= 0.5 (fuzzy only).
pub fn name_score(candidate: &str, wanted: &str, fuzzy: bool) -> u32 {
    let c = candidate.trim();
    let w = wanted.trim();
    if c == w {
        return 100;
    }
    if c.to_lowercase() == w.to_lowercase() {
        return 90;
    }
    let (nc, nw) = (normalize(c), normalize(w));
    if nc.is_empty() || nw.is_empty() {
        return 0;
    }
    if nc == nw {
        return 80;
    }
    if !fuzzy {
        return 0;
    }
    if nc.starts_with(&nw) {
        return 60;
    }
    if nc.contains(&nw) {
        return 50;
    }
    // Every wanted word present, any order ("tab new" ~ "New Tab").
    // A candidate holding only part of the words ("New" for "New Tab")
    // does not match: that is how wrong menu items get pressed.
    let ctoks: HashSet<&str> = nc.split_whitespace().collect();
    if nw.split_whitespace().all(|t| ctoks.contains(t)) {
        return 30;
    }
    0
}

pub fn contains_ci(hay: &str, needle: &str) -> bool {
    normalize(hay).contains(&normalize(needle))
}

// Role equality with common aliases ("button" = "push button",
// "menu item" also matches check/radio menu items).
pub fn role_matches(candidate: &str, wanted: &str) -> bool {
    let c = candidate.trim().to_lowercase();
    let w = wanted.trim().to_lowercase().replace(['_', '-'], " ");
    if c == w {
        return true;
    }
    match w.as_str() {
        "button" => c == "push button" || c == "toggle button",
        "push button" => c == "button",
        "menuitem" | "menu item" => c.ends_with("menu item"),
        "checkbox" => c == "check box",
        "entry" | "textbox" | "text box" | "text field" | "input" => {
            c == "text" || c == "entry" || c == "password text" || c == "text box"
        }
        // GTK4 entries are "text box".
        "text" => c == "entry" || c == "password text" || c == "text box",
        "tab" => c == "page tab",
        "item" => c.ends_with(" item") || c == "table cell" || c == "icon",
        "cell" => c == "table cell",
        "radio" => c == "radio button",
        "window" => c == "frame" || c == "dialog" || c == "window" || c == "alert",
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scores() {
        assert_eq!(name_score("Incrémenter", "incrementer", true), 80);
        assert_eq!(name_score("_Save As…", "Save As", true), 80);
        assert_eq!(name_score("New Tab", "new tab", false), 90);
        assert_eq!(name_score("Open Tab in New Window", "open tab", true), 60);
        assert!(role_matches("push button", "button"));
        assert!(role_matches("check menu item", "menu item"));
        assert!(!role_matches("label", "button"));
        assert_eq!(name_score("New", "New Tab", true), 0);
        assert_eq!(name_score("Open Tab", "tab open", true), 30);
    }
}
