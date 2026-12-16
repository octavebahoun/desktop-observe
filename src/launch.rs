use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

// Open applications without the human: by shell command, or by name
// through the installed .desktop entries (what a desktop search does:
// Name, GenericName, Keywords, executable). The child is put in its
// own process group and reaped by a thread, so it outlives requests
// and never becomes a zombie of the server.

pub struct DesktopApp {
    pub name: String,
    pub exec: String,
    pub file: String,
}

fn app_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(h) = std::env::var("HOME") {
        v.push(std::path::PathBuf::from(h).join(".local/share/applications"));
    }
    let data = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for d in data.split(':').filter(|d| !d.is_empty()) {
        v.push(std::path::PathBuf::from(d).join("applications"));
    }
    v.push("/var/lib/flatpak/exports/share/applications".into());
    v
}

fn field<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let mut in_entry = false;
    for line in content.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if in_entry {
            if let Some(rest) = l.strip_prefix(key) {
                if let Some(v) = rest.strip_prefix('=') {
                    return Some(v.trim());
                }
            }
        }
    }
    None
}

// Remove %f %F %u %U %i %c %k field codes from Exec.
fn clean_exec(exec: &str) -> String {
    exec.split_whitespace()
        .filter(|t| !(t.len() == 2 && t.starts_with('%')))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn find_desktop_app(query: &str) -> Option<DesktopApp> {
    let q = crate::text_match::normalize(query);
    let mut best: Option<(u32, DesktopApp)> = None;
    for dir in app_dirs() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(content) = std::fs::read_to_string(&path) else { continue };
            if field(&content, "NoDisplay") == Some("true") || field(&content, "Hidden") == Some("true") {
                continue;
            }
            if field(&content, "Type").unwrap_or("Application") != "Application" {
                continue;
            }
            let Some(exec) = field(&content, "Exec") else { continue };
            let name = field(&content, "Name").unwrap_or("").to_string();
            let generic = field(&content, "GenericName").unwrap_or("");
            let keywords = field(&content, "Keywords").unwrap_or("");
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            let bin = clean_exec(exec).split_whitespace().next().unwrap_or("").rsplit('/').next().unwrap_or("").to_string();
            let n = crate::text_match::normalize(&name);
            let score = if n == q {
                100
            } else if crate::text_match::normalize(&bin) == q || crate::text_match::normalize(stem) == q {
                95
            } else if n.starts_with(&q) {
                70
            } else if crate::text_match::normalize(generic) == q {
                65
            } else if n.contains(&q) {
                60
            } else if keywords.split(';').any(|k| crate::text_match::normalize(k) == q) {
                50
            } else if crate::text_match::normalize(generic).contains(&q) {
                40
            } else {
                0
            };
            if score > 0 && best.as_ref().map(|b| score > b.0).unwrap_or(true) {
                best = Some((
                    score,
                    DesktopApp {
                        name,
                        exec: clean_exec(exec),
                        file: path.display().to_string(),
                    },
                ));
            }
        }
    }
    best.map(|b| b.1)
}

pub fn spawn(cmd: &str) -> Result<u32, String> {
    let mut c = Command::new("sh");
    c.arg("-c")
        .arg(format!("exec {cmd}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = c.spawn().map_err(|e| format!("spawn failed: {e}"))?;
    let pid = child.id();
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(pid)
}
