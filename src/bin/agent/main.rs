// agent : boucle de décision déterministe au-dessus de desktop-observe.
//
//   cargo run --bin agent -- goals/galculator-2475.json [autres.json…]
//       [--addr 127.0.0.1:8765] [--report rapport.json] [--shots DIR] [--trace]
//
// Un objectif = un fichier JSON d'étapes. Pour chaque étape l'agent
// observe le bureau, choisit la cible et le moyen d'agir, agit,
// réobserve, vérifie, et réessaie autrement en cas d'échec. Aucun
// modèle d'IA, aucune API payante : seulement des règles.

mod client;
mod matcher;
mod observe;
mod runner;

use serde_json::{Value, json};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

// ${VAR} dans toutes les chaînes : GOAL_DIR, TS (horodatage du
// lancement), puis variables d'environnement.
fn expand(v: &mut Value, vars: &[(String, String)]) {
    match v {
        Value::String(s) => {
            let mut out = s.clone();
            for (k, val) in vars {
                out = out.replace(&format!("${{{k}}}"), val);
            }
            while let Some(a) = out.find("${") {
                let Some(b) = out[a..].find('}') else { break };
                let name = out[a + 2..a + b].to_string();
                let val = std::env::var(&name).unwrap_or_default();
                out.replace_range(a..a + b + 1, &val);
            }
            *s = out;
        }
        Value::Array(a) => a.iter_mut().for_each(|x| expand(x, vars)),
        Value::Object(o) => o.values_mut().for_each(|x| expand(x, vars)),
        _ => {}
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut files = Vec::new();
    let mut addr = std::env::var("DESKTOP_OBSERVE_ADDR").unwrap_or_else(|_| "127.0.0.1:8765".into());
    let mut report_path: Option<String> = None;
    let mut shots: Option<String> = None;
    let mut trace = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--addr" => addr = args.next().unwrap_or(addr),
            "--report" => report_path = args.next(),
            "--shots" => shots = args.next(),
            "--trace" => trace = true,
            "-h" | "--help" => {
                println!("usage : agent OBJECTIF.json… [--addr H:P] [--report F.json] [--shots DIR] [--trace]");
                return;
            }
            _ => files.push(a),
        }
    }
    if files.is_empty() {
        eprintln!("usage : agent OBJECTIF.json… (voir --help)");
        std::process::exit(2);
    }
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0).to_string();
    let mut all = Vec::new();
    let mut failed_goals = 0;
    for f in &files {
        let raw = match std::fs::read_to_string(f) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{f} : {e}");
                failed_goals += 1;
                continue;
            }
        };
        let mut goal: Value = match serde_json::from_str(&raw) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("{f} : JSON invalide : {e}");
                failed_goals += 1;
                continue;
            }
        };
        let dir = std::path::Path::new(f)
            .canonicalize()
            .ok()
            .and_then(|p| p.parent().map(|d| d.display().to_string()))
            .unwrap_or_else(|| ".".into());
        expand(&mut goal, &[("GOAL_DIR".into(), dir), ("TS".into(), ts.clone())]);
        let name = goal.get("name").and_then(|n| n.as_str()).unwrap_or(f).to_string();
        let mut client = client::Client::new(&addr);
        client.trace = trace;
        let mut r = runner::Runner {
            c: client,
            timeout_ms: goal.get("timeout_ms").and_then(|v| v.as_u64()).unwrap_or(6000),
            retries: goal.get("retries").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
            handlers: goal.get("handlers").and_then(|h| h.as_array()).cloned().unwrap_or_default(),
            in_handler: false,
            handled: Vec::new(),
        };
        println!("== Objectif : {name}");
        let t0 = Instant::now();
        let steps = goal.get("steps").and_then(|s| s.as_array()).cloned().unwrap_or_default();
        let total = steps.len();
        let mut reports = Vec::new();
        let mut goal_ok = true;
        for (i, st) in steps.iter().enumerate() {
            let rep = r.run_step(i + 1, st);
            let mark = if rep.ok { "OK " } else if rep.optional { "-- " } else { "ÉCHEC" };
            println!("  [{}/{}] {mark} {} ({} ms)", rep.n, total, rep.what, rep.ms);
            for a in &rep.attempts {
                println!("        {} {} : {}", if a.ok { "✓" } else { "✗" }, a.strategy, a.note);
            }
            println!("        → {}", rep.detail);
            let stop = !rep.ok && !rep.optional;
            reports.push(json!({
                "step": rep.n, "what": rep.what, "ok": rep.ok, "optional": rep.optional, "ms": rep.ms as u64,
                "detail": rep.detail,
                "attempts": rep.attempts.iter().map(|a| json!({"strategy": a.strategy, "ok": a.ok, "note": a.note})).collect::<Vec<_>>(),
            }));
            if stop {
                goal_ok = false;
                break;
            }
        }
        let mut shot = Value::Null;
        if let Some(d) = &shots {
            let _ = std::fs::create_dir_all(d);
            let slug: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
            let p = format!("{d}/agent-{slug}-{}.png", if goal_ok { "ok" } else { "echec" });
            if runner::screenshot(&p).is_ok() {
                println!("  capture : {p}");
                shot = json!(p);
            }
        }
        let secs = t0.elapsed().as_secs_f32();
        println!("== {name} : {} en {secs:.1} s\n", if goal_ok { "RÉUSSI" } else { "ÉCHOUÉ" });
        if !goal_ok {
            failed_goals += 1;
        }
        all.push(json!({"goal": name, "file": f, "ok": goal_ok, "seconds": secs, "screenshot": shot, "handled": r.handled, "steps": reports}));
    }
    if let Some(p) = report_path {
        let _ = std::fs::write(&p, serde_json::to_string_pretty(&json!({"goals": all})).unwrap_or_default());
        println!("rapport : {p}");
    }
    println!("{} objectif(s), {} échoué(s)", files.len(), failed_goals);
    std::process::exit(if failed_goals == 0 { 0 } else { 1 });
}
