// La boucle de décision : pour chaque étape d'un objectif,
// observer -> trouver la cible -> choisir l'action -> agir ->
// réobserver -> vérifier -> réessayer autrement si besoin.
// Aucun modèle d'IA : des règles écrites et vérifiables.

use crate::client::Client;
use crate::matcher::{Want, best};
use crate::observe::{El, Obs, parse};
use serde_json::{Value, json};
use std::thread::sleep;
use std::time::{Duration, Instant};

pub struct Attempt {
    pub strategy: String,
    pub ok: bool,
    pub note: String,
}

pub struct StepReport {
    pub n: usize,
    pub what: String,
    pub ok: bool,
    pub optional: bool,
    pub ms: u128,
    pub attempts: Vec<Attempt>,
    pub detail: String,
}

pub struct Runner {
    pub c: Client,
    pub timeout_ms: u64,
    pub retries: u32,
    // Imprévus : [{"when": {conditions}, "do": étape}] ; testés quand
    // une cible reste introuvable (boîte de dialogue inattendue…).
    pub handlers: Vec<Value>,
    pub in_handler: bool,
    pub handled: Vec<String>,
}

fn gs<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(|x| x.as_str())
}
fn gu(v: &Value, k: &str) -> Option<u64> {
    v.get(k).and_then(|x| x.as_u64())
}
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

// Cible : soit "target": {...}, soit les champs directement dans l'étape.
fn want_of(st: &Value, key: &str) -> Want {
    match st.get(key) {
        Some(t) if t.is_object() => Want::from_value(t),
        Some(Value::String(n)) => Want { name: Some(n.clone()), ..Default::default() },
        _ => Want::from_value(st),
    }
}

// Un élément dont l'activation risque d'ouvrir une boîte modale
// ("Enregistrer sous…", "Renommer...") ou un élément de menu : sous
// GTK3 l'action AT-SPI bloquerait l'app, on clique donc d'abord.
fn opens_modal(e: &El) -> bool {
    e.name.ends_with("...") || e.name.ends_with('…') || e.role.contains("menu item")
}

// Ordre des moyens d'agir pour un clic gauche simple :
// AT-SPI d'abord (indépendant de la position), puis la souris aux
// coordonnées, puis le clavier (focus + Entrée/Espace).
fn choose_strategies(kind: &str, e: &El) -> Vec<String> {
    let v: Vec<&str> = if kind != "click" {
        vec!["pointer"]
    } else if !(e.showing && e.has_area()) {
        vec!["atspi", "keyboard"]
    } else if opens_modal(e) {
        vec!["pointer", "keyboard", "atspi"]
    } else {
        vec!["atspi", "pointer", "keyboard"]
    };
    v.into_iter().map(String::from).collect()
}

fn win_matches(w: &crate::observe::Win, sel: &Value) -> bool {
    let n = crate::matcher::normalize;
    if let Some(t) = gs(sel, "title") {
        if !n(&w.title).contains(&n(t)) {
            return false;
        }
    }
    if let Some(p) = sel.get("pid").and_then(|p| p.as_i64()) {
        if w.pid != p {
            return false;
        }
    }
    if let Some(c) = gs(sel, "class") {
        if !n(&w.class).contains(&n(c)) && !n(&w.app).contains(&n(c)) {
            return false;
        }
    }
    true
}

impl Runner {
    pub fn observe(&mut self, all: bool) -> Result<Obs, String> {
        let mut req = json!({"type": "observe", "text_max": 4000});
        if all {
            req["all_trees"] = json!(true);
        }
        let v = self.c.call(&req)?;
        if v.get("ok").and_then(|o| o.as_bool()) == Some(false) {
            return Err(gs(&v, "error").unwrap_or("observe en échec").to_string());
        }
        Ok(parse(&v))
    }

    // Empreinte de la fenêtre active seulement (fenêtres + éléments
    // de la fenêtre au premier plan et des menus ouverts).
    fn digest(&mut self) -> u64 {
        self.observe(false).map(|o| o.digest()).unwrap_or(0)
    }

    // Trouver la cible : fenêtre active et menus d'abord, puis toutes
    // les fenêtres ; on réobserve jusqu'au délai.
    pub fn locate(&mut self, want: &Want, timeout: Duration) -> Result<(El, String), String> {
        let t0 = Instant::now();
        loop {
            for all in [false, true] {
                let o = self.observe(all)?;
                if let Some((e, why)) = best(&o, want) {
                    if e.r.is_some() {
                        return Ok((e.clone(), why));
                    }
                }
            }
            if self.run_handlers() {
                continue;
            }
            // Pas dans l'arbre observé (ligne défilée hors champ,
            // fenêtre en arrière-plan) : recherche complète côté serveur.
            if let Some(e) = self.find(want) {
                return Ok((e, "trouvé par find (hors de l'observation)".into()));
            }
            if t0.elapsed() > timeout {
                return Err(format!("introuvable : {}", want.describe()));
            }
            sleep(ms(300));
        }
    }

    // Un imprévu reconnu est traité par son étape, puis on reprend.
    fn run_handlers(&mut self) -> bool {
        if self.in_handler || self.handlers.is_empty() {
            return false;
        }
        self.in_handler = true;
        let hs = self.handlers.clone();
        let mut done = false;
        for h in &hs {
            let Some(when) = h.get("when") else { continue };
            if self.check_once(when, 0).is_err() {
                continue;
            }
            let Some(step) = h.get("then") else { continue };
            let rep = self.run_step(0, step);
            let name = gs(h, "name").unwrap_or("imprévu").to_string();
            println!("        ! imprévu « {name} » : {} → {}", rep.what, if rep.ok { "traité" } else { "échec" });
            self.handled.push(format!("{name} : {}", rep.detail));
            done |= rep.ok;
        }
        self.in_handler = false;
        done
    }

    fn find(&mut self, want: &Want) -> Option<El> {
        let v = self.c.call(&json!({"type": "find", "target": want.to_value(), "limit": 1, "text_max": 4000})).ok()?;
        let e = v.get("elements")?.as_array()?.first()?;
        crate::observe::element_from_find(e)
    }

    // La cible principale, sinon chaque cible de "alternates" (autre
    // libellé, autre langue, autre rôle) ; délai partagé.
    fn locate_with_alternates(&mut self, st: &Value, to: Duration) -> Result<(Want, El, String), String> {
        let mut wants = vec![want_of(st, "target")];
        for a in st.get("alternates").and_then(|a| a.as_array()).into_iter().flatten() {
            wants.push(Want::from_value(a));
        }
        let each = if wants.len() > 1 { to / wants.len() as u32 } else { to };
        let mut errs = Vec::new();
        for (i, w) in wants.iter().enumerate() {
            match self.locate(w, each) {
                Ok((e, why)) => {
                    let why = if i > 0 { format!("{why}, cible de repli n°{i}") } else { why };
                    return Ok((w.clone(), e, why));
                }
                Err(e) => errs.push(e),
            }
        }
        Err(errs.join(" ; "))
    }

    fn front(&mut self, e: &El) {
        if !e.window_focused && !e.popup && !e.window.is_empty() {
            let _ = self.c.act(json!({"action": "window", "op": "activate", "window": {"title": e.window}}));
            sleep(ms(300));
        }
    }

    // Conditions de réussite ("expect"), toutes vérifiées ensemble,
    // réobservées jusqu'au délai.
    pub fn check(&mut self, cond: &Value, before: u64, timeout: Duration) -> Result<String, String> {
        let t0 = Instant::now();
        loop {
            let err = match self.check_once(cond, before) {
                Ok(s) => return Ok(s),
                Err(e) => e,
            };
            if self.run_handlers() {
                continue;
            }
            if t0.elapsed() > timeout {
                return Err(err);
            }
            sleep(ms(200));
        }
    }

    fn check_once(&mut self, cond: &Value, before: u64) -> Result<String, String> {
        let o = self.observe(false)?;
        let n = crate::matcher::normalize;
        let mut ok = Vec::new();
        if let Some(t) = gs(cond, "window") {
            if !o.wins.iter().any(|w| n(&w.title).contains(&n(t))) {
                return Err(format!("pas de fenêtre « {t} »"));
            }
            ok.push(format!("fenêtre « {t} » présente"));
        }
        if let Some(t) = gs(cond, "focused") {
            if !n(&o.focused_title).contains(&n(t)) {
                return Err(format!("fenêtre active « {} », attendu « {t} »", o.focused_title));
            }
            ok.push(format!("« {t} » au premier plan"));
        }
        if let Some(t) = gs(cond, "window_gone") {
            if o.wins.iter().any(|w| n(&w.title).contains(&n(t))) {
                return Err(format!("la fenêtre « {t} » est encore là"));
            }
            ok.push(format!("fenêtre « {t} » fermée"));
        }
        if let Some(t) = gs(cond, "text") {
            match o.visible_text_contains(t) {
                Some(e) => ok.push(format!("texte « {t} » vu dans {}", e.label())),
                None => return Err(format!("texte « {t} » absent")),
            }
        }
        if let Some(t) = cond.get("element") {
            let w = Want::from_value(t);
            let hit = best(&o, &w).map(|(e, _)| e.clone()).or_else(|| {
                self.observe(true).ok().and_then(|o2| best(&o2, &w).map(|(e, _)| e.clone()))
            });
            match hit {
                Some(e) => ok.push(format!("élément {} présent", e.label())),
                None => return Err(format!("élément absent : {}", w.describe())),
            }
        }
        if let Some(t) = cond.get("gone") {
            let w = Want::from_value(t);
            if let Some((e, _)) = best(&o, &w) {
                return Err(format!("{} encore présent", e.label()));
            }
            ok.push(format!("{} disparu", w.describe()));
        }
        if let Some(c) = cond.get("count") {
            let w = Want::from_value(c.get("target").unwrap_or(c));
            let k = crate::matcher::rank(&o, &w).len() as u64;
            if let Some(min) = gu(c, "min") {
                if k < min {
                    return Err(format!("{k} × {} (au moins {min} attendu)", w.describe()));
                }
            }
            if let Some(max) = gu(c, "max") {
                if k > max {
                    return Err(format!("{k} × {} (au plus {max} attendu)", w.describe()));
                }
            }
            ok.push(format!("{k} × {}", w.describe()));
        }
        if cond.get("change").and_then(|c| c.as_bool()).unwrap_or(false) {
            if o.digest() == before {
                return Err("aucun changement visible".into());
            }
            ok.push("l'écran a changé".into());
        }
        Ok(ok.join(" ; "))
    }

    // Condition par défaut quand l'étape n'en donne pas.
    fn expect_or(&self, st: &Value, default: Value) -> Value {
        match st.get("expect") {
            Some(e) => e.clone(),
            None => match gs(st, "verify") {
                Some("none") => json!({}),
                _ => default,
            },
        }
    }

    pub fn run_step(&mut self, n: usize, st: &Value) -> StepReport {
        let t0 = Instant::now();
        let kind = gs(st, "do").unwrap_or("").to_string();
        let what = match gs(st, "label") {
            Some(l) => format!("{kind} : {l}"),
            None => format!("{kind} {}", summary(st)),
        };
        let mut atts = Vec::new();
        let res = match kind.as_str() {
            "click" | "double_click" | "triple_click" | "right_click" | "middle_click" | "long_press" => {
                self.do_click(st, &kind, &mut atts)
            }
            "type" => self.do_type(st, &mut atts),
            "set_text" => self.do_set_text(st, &mut atts),
            "key" => self.do_key(st, &mut atts),
            "menu" => self.do_menu(st, &mut atts),
            "open_app" => self.do_open_app(st, &mut atts),
            "focus_window" | "window" => self.do_window(st, &mut atts),
            "drag" => self.do_drag(st, &mut atts),
            "wait" => {
                let to = ms(gu(st, "timeout_ms").unwrap_or(self.timeout_ms));
                if let Some(p) = gu(st, "ms") {
                    sleep(ms(p));
                    Ok(format!("pause {p} ms"))
                } else {
                    self.check(st, 0, to)
                }
            }
            "assert_text" => self.do_assert_text(st),
            "assert_file" => do_assert_file(st),
            "run" => do_run(st),
            "screenshot" => screenshot(gs(st, "path").unwrap_or("/tmp/agent.png")),
            other => Err(format!("étape inconnue « {other} »")),
        };
        let (ok, detail) = match res {
            Ok(d) => (true, d),
            Err(e) => (false, e),
        };
        StepReport {
            n,
            what,
            ok,
            optional: st.get("optional").and_then(|o| o.as_bool()).unwrap_or(false),
            ms: t0.elapsed().as_millis(),
            attempts: atts,
            detail,
        }
    }

    // Boucle générique : pour chaque tour, chaque stratégie ; agir,
    // vérifier ; la première qui passe gagne.
    fn attempt_loop<F>(&mut self, st: &Value, strategies: &[String], expect: &Value, atts: &mut Vec<Attempt>, mut act: F) -> Result<String, String>
    where
        F: FnMut(&mut Runner, &str) -> Result<String, String>,
    {
        // Taper ou appuyer sur une touche n'est pas rejouable sans
        // risque (texte en double) : pas de nouvel essai sauf demande.
        let replay_safe = !matches!(gs(st, "do"), Some("key") | Some("type"));
        let retries = gu(st, "retries").map(|r| r as u32).unwrap_or(if replay_safe { self.retries } else { 0 });
        let verify_to = ms(gu(st, "verify_ms").unwrap_or(2500));
        for round in 0..=retries {
            for s in strategies {
                let before = self.digest();
                match act(self, s) {
                    Err(e) => atts.push(Attempt { strategy: s.clone(), ok: false, note: e }),
                    Ok(done) => {
                        let empty = expect.as_object().map(|m| m.is_empty()).unwrap_or(true);
                        if empty {
                            atts.push(Attempt { strategy: s.clone(), ok: true, note: done.clone() });
                            return Ok(done);
                        }
                        match self.check(expect, before, verify_to) {
                            Ok(v) => {
                                atts.push(Attempt { strategy: s.clone(), ok: true, note: format!("{done} ; vérifié : {v}") });
                                return Ok(format!("{done} ; {v}"));
                            }
                            Err(e) => atts.push(Attempt { strategy: s.clone(), ok: false, note: format!("{done} ; non vérifié : {e}") }),
                        }
                    }
                }
            }
            if round < retries {
                sleep(ms(500));
            }
        }
        Err(atts.last().map(|a| a.note.clone()).unwrap_or_else(|| "aucune tentative".into()))
    }

    fn do_click(&mut self, st: &Value, kind: &str, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let to = ms(gu(st, "timeout_ms").unwrap_or(self.timeout_ms));
        let (want, first, why) = self.locate_with_alternates(st, to)?;
        let strategies: Vec<String> = match st.get("strategies").and_then(|s| s.as_array()) {
            Some(a) => a.iter().filter_map(|x| x.as_str().map(String::from)).collect(),
            None => choose_strategies(kind, &first),
        };
        // Cible dans une fenêtre en arrière-plan : la mettre devant
        // avant tout, sinon l'effet de l'action ne serait pas visible
        // et la vérification rejouerait l'action par un autre moyen.
        if !first.window_focused && !first.popup && !first.window.is_empty() {
            self.front(&first);
        }
        let expect = self.expect_or(st, json!({"change": true}));
        let label = format!("{} ({why})", first.label());
        let kind = kind.to_string();
        let extra = st.clone();
        let r = self.attempt_loop(st, &strategies, &expect, atts, |me, s| {
            let (e, _) = me.locate(&want, ms(2000))?;
            let r = e.r.unwrap_or(u64::MAX);
            match s {
                "atspi" => me
                    .c
                    .act(json!({"action": "activate", "target": {"ref": r}, "strategy": "atspi"}))
                    .map(|v| format!("action AT-SPI {}", gs(&v, "strategy").unwrap_or(""))),
                "pointer" => {
                    me.front(&e);
                    let (e, _) = me.locate(&want, ms(2000))?;
                    if !e.has_area() {
                        // hors champ : le serveur le ramène à l'écran
                        let mut req = json!({"action": kind, "target": {"ref": e.r.unwrap_or(u64::MAX)}});
                        if let Some(m) = extra.get("ms") { req["ms"] = m.clone(); }
                        return me.c.act(req).map(|_| "souris (élément ramené à l'écran)".to_string());
                    }
                    let (x, y) = e.center();
                    let mut req = json!({"action": kind, "x": x, "y": y});
                    if let Some(m) = extra.get("ms") { req["ms"] = m.clone(); }
                    me.c.act(req).map(|_| format!("souris en ({x},{y})"))
                }
                "keyboard" => {
                    me.c.act(json!({"action": "focus", "target": {"ref": r}}))?;
                    let key = if e.role.contains("check") || e.role.contains("toggle") || e.role.contains("radio") { "space" } else { "Return" };
                    me.c.act(json!({"action": "key", "key": key})).map(|_| format!("clavier : focus + {key}"))
                }
                o => Err(format!("stratégie inconnue {o}")),
            }
        })?;
        Ok(format!("{label} → {r}"))
    }

    fn do_type(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let text = gs(st, "text").unwrap_or("").to_string();
        let has_target = st.get("target").is_some();
        let want = want_of(st, "target");
        let tail: String = text.lines().last().unwrap_or("").chars().rev().take(24).collect::<Vec<_>>().into_iter().rev().collect();
        let expect = match st.get("expect") {
            Some(e) => e.clone(),
            None if gs(st, "verify") == Some("none") => json!({}),
            None if has_target && !tail.trim().is_empty() => json!({"element": {"contains": tail.trim(), "role": want.role.clone().unwrap_or_default()}}),
            None => json!({}),
        };
        let expect = if expect.get("element").map(|e| e.get("role") == Some(&json!(""))).unwrap_or(false) {
            json!({"text": tail.trim()})
        } else {
            expect
        };
        let strategies: Vec<String> = if has_target { vec!["keyboard".into(), "insert_text".into()] } else { vec!["keyboard".into()] };
        let to = ms(gu(st, "timeout_ms").unwrap_or(self.timeout_ms));
        let mut typed_once = false;
        self.attempt_loop(st, &strategies, &expect, atts, |me, s| {
            let mut req = json!({"action": if s == "insert_text" { "insert_text" } else { "type" }, "text": text});
            if s == "insert_text" {
                req["position"] = json!(-1);
            }
            if has_target {
                let (e, _) = me.locate(&want, to)?;
                req["target"] = json!({"ref": e.r.unwrap_or(u64::MAX)});
            }
            if s == "keyboard" && typed_once {
                return Err("déjà tapé une fois, pas de doublon".into());
            }
            typed_once |= s == "keyboard";
            me.c.act(req).map(|_| format!("{} caractères ({s})", text.chars().count()))
        })
    }

    fn do_set_text(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let text = gs(st, "text").unwrap_or("").to_string();
        let want = want_of(st, "target");
        let to = ms(gu(st, "timeout_ms").unwrap_or(self.timeout_ms));
        let expect = self.expect_or(st, json!({}));
        let strategies = vec!["set_text".to_string()];
        let check_text = text.clone();
        let w2 = want.clone();
        let r = self.attempt_loop(st, &strategies, &expect, atts, |me, _| {
            let (e, _) = me.locate(&want, to)?;
            me.c.act(json!({"action": "set_text", "target": {"ref": e.r.unwrap_or(u64::MAX)}, "text": text}))?;
            // relire le champ
            sleep(ms(150));
            let (e2, _) = me.locate(&w2, ms(1000))?;
            let got = e2.text.clone().unwrap_or_default();
            if got.trim() == check_text.trim() || got.contains(check_text.trim()) {
                Ok(format!("champ {} = « {} »", e2.label(), short(&got)))
            } else {
                Err(format!("champ relu « {} »", short(&got)))
            }
        })?;
        Ok(r)
    }

    fn do_key(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let key = gs(st, "key").unwrap_or("").to_string();
        let repeat = gu(st, "repeat").unwrap_or(1);
        let expect = self.expect_or(st, json!({}));
        self.attempt_loop(st, &["key".to_string()], &expect, atts, |me, _| {
            me.c.act(json!({"action": "key", "key": key, "repeat": repeat})).map(|_| format!("touche {key}"))
        })
    }

    fn do_menu(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let path: Vec<String> = match st.get("path") {
            Some(Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).collect(),
            Some(Value::String(s)) => s.split('>').map(|x| x.trim().to_string()).collect(),
            _ => return Err("menu sans chemin".into()),
        };
        let app = gs(st, "app").map(String::from);
        let expect = self.expect_or(st, json!({"change": true}));
        let strategies = vec!["menu".to_string(), "clicks".to_string()];
        self.attempt_loop(st, &strategies, &expect, atts, |me, s| {
            if s == "menu" {
                let mut req = json!({"action": "menu", "path": path});
                if let Some(a) = &app {
                    req["app"] = json!(a);
                }
                return me.c.act(req).map(|_| format!("menu {}", path.join(" > ")));
            }
            // repli : chaque niveau cliqué à la souris, cible retrouvée à chaque fois
            for (i, lvl) in path.iter().enumerate() {
                let want = Want {
                    name: Some(lvl.clone()),
                    role: Some(if i + 1 < path.len() { "menu".into() } else { "menu item".into() }),
                    app: app.clone(),
                    ..Default::default()
                };
                let (e, _) = me.locate(&want, ms(2500)).or_else(|_| {
                    let w = Want { role: None, ..want.clone() };
                    me.locate(&w, ms(1000))
                })?;
                let (x, y) = e.center();
                me.c.act(json!({"action": "click", "x": x, "y": y}))?;
                sleep(ms(400));
            }
            Ok(format!("clics successifs {}", path.join(" > ")))
        })
    }

    fn do_open_app(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let sel = st.get("window").cloned().unwrap_or(json!({}));
        let reuse = st.get("reuse").and_then(|r| r.as_bool()).unwrap_or(false);
        let to = ms(gu(st, "timeout_ms").unwrap_or(15000));
        let o = self.observe(false)?;
        if reuse {
            if let Some(w) = o.wins.iter().find(|w| win_matches(w, &sel) && sel.as_object().map(|m| !m.is_empty()).unwrap_or(false)) {
                let id = w.id;
                let title = w.title.clone();
                self.c.act(json!({"action": "window", "op": "activate", "window": {"id": id}}))?;
                let t0 = Instant::now();
                while t0.elapsed() < ms(3000) {
                    if self.observe(false)?.focused_id == id {
                        atts.push(Attempt { strategy: "réutiliser".into(), ok: true, note: format!("fenêtre {id}") });
                        return Ok(format!("déjà ouverte : « {title} », mise au premier plan"));
                    }
                    sleep(ms(200));
                }
            }
        }
        let before: Vec<u64> = o.wins.iter().map(|w| w.id).collect();
        let titles_before: Vec<(u64, String)> = o.wins.iter().map(|w| (w.id, w.title.clone())).collect();
        let mut strategies = Vec::new();
        if st.get("name").is_some() {
            strategies.push("name".to_string());
        }
        if st.get("command").is_some() {
            strategies.push("command".to_string());
        }
        let mut last = String::from("rien à lancer");
        for s in &strategies {
            let req = json!({"action": "open_app", s.as_str(): st.get(s.as_str()).cloned().unwrap_or(json!("")), "wait": false});
            if let Err(e) = self.c.act(req) {
                atts.push(Attempt { strategy: format!("lancer par {s}"), ok: false, note: e.clone() });
                last = e;
                continue;
            }
            // attendre une nouvelle fenêtre qui correspond
            let t0 = Instant::now();
            while t0.elapsed() < to {
                let o = self.observe(false)?;
                if let Some(w) = o.wins.iter().find(|w| !before.contains(&w.id) && win_matches(w, &sel)) {
                    let (id, title) = (w.id, w.title.clone());
                    if o.focused_id != id {
                        let _ = self.c.act(json!({"action": "window", "op": "activate", "window": {"id": id}}));
                        sleep(ms(300));
                    }
                    atts.push(Attempt { strategy: format!("lancer par {s}"), ok: true, note: format!("nouvelle fenêtre {id}") });
                    return Ok(format!("ouverte : « {title} »"));
                }
                // Apps à instance unique : le document s'ouvre dans une
                // fenêtre existante (nouvel onglet) qui passe au premier
                // plan avec un autre titre.
                if t0.elapsed() > ms(1500) {
                    if let Some(w) = o.wins.iter().find(|w| w.id == o.focused_id && win_matches(w, &sel)) {
                        let changed = titles_before.iter().any(|(i, t)| *i == w.id && *t != w.title);
                        if changed {
                            atts.push(Attempt { strategy: format!("lancer par {s}"), ok: true, note: format!("ouvert dans la fenêtre existante {}", w.id) });
                            return Ok(format!("ouvert dans la fenêtre existante : « {} »", w.title));
                        }
                    }
                }
                sleep(ms(300));
            }
            last = "aucune nouvelle fenêtre ne correspond".into();
            atts.push(Attempt { strategy: format!("lancer par {s}"), ok: false, note: last.clone() });
        }
        Err(last)
    }

    fn do_window(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let op = gs(st, "op").unwrap_or("activate").to_string();
        let sel = st.get("window").cloned().unwrap_or(json!({}));
        let o = self.observe(false)?;
        let w = o.wins.iter().find(|w| win_matches(w, &sel)).cloned().ok_or("fenêtre introuvable")?;
        let mut req = json!({"action": "window", "op": op, "window": {"id": w.id}});
        for k in ["x", "y", "width", "height", "workspace"] {
            if let Some(v) = st.get(k) {
                req[k] = v.clone();
            }
        }
        let id = w.id;
        let expect = self.expect_or(st, json!({}));
        self.attempt_loop(st, &["window".to_string()], &expect, atts, |me, _| {
            me.c.act(req.clone())?;
            // état relu après coup
            let t0 = Instant::now();
            while t0.elapsed() < ms(3000) {
                let o = me.observe(false)?;
                let w = o.wins.iter().find(|w| w.id == id);
                let ok = match op.as_str() {
                    "activate" | "focus" | "raise" => o.focused_id == id,
                    "maximize" => w.map(|w| w.maximized).unwrap_or(false),
                    "unmaximize" | "restore" => w.map(|w| !w.maximized).unwrap_or(false),
                    "minimize" => w.map(|w| w.minimized).unwrap_or(false),
                    "fullscreen" => w.map(|w| w.fullscreen).unwrap_or(false),
                    "close" => w.is_none(),
                    _ => true,
                };
                if ok {
                    return Ok(format!("fenêtre {id} : {op} confirmé"));
                }
                sleep(ms(200));
            }
            Err(format!("{op} non confirmé"))
        })
    }

    fn do_drag(&mut self, st: &Value, atts: &mut Vec<Attempt>) -> Result<String, String> {
        let from = want_of(st, "from");
        let to_w = want_of(st, "to");
        let to = ms(gu(st, "timeout_ms").unwrap_or(self.timeout_ms));
        let expect = self.expect_or(st, json!({"change": true}));
        let steps = gu(st, "steps").unwrap_or(20);
        let hold = gu(st, "hold_ms").unwrap_or(300);
        self.attempt_loop(st, &["pointer".to_string()], &expect, atts, |me, _| {
            let (a, _) = me.locate(&from, to)?;
            me.front(&a);
            let (a, _) = me.locate(&from, to)?;
            let (b, _) = me.locate(&to_w, to)?;
            if !a.has_area() || !b.has_area() {
                return Err("source ou destination hors écran".into());
            }
            // saisir la source près de son bord gauche (le nom), viser le centre de la cible
            let (x1, y1) = (a.x + (a.w / 6).clamp(4, 40), a.y + a.h / 2);
            let (x2, y2) = b.center();
            me.c.act(json!({"action": "drag", "x1": x1, "y1": y1, "x2": x2, "y2": y2, "steps": steps, "hold_ms": hold}))
                .map(|_| format!("{} ({x1},{y1}) → {} ({x2},{y2})", a.label(), b.label()))
        })
    }

    fn do_assert_text(&mut self, st: &Value) -> Result<String, String> {
        let needle = gs(st, "contains").unwrap_or("").to_string();
        let to = ms(gu(st, "timeout_ms").unwrap_or(3000));
        let t0 = Instant::now();
        loop {
            if st.get("target").is_some() {
                let want = want_of(st, "target");
                if let Ok((e, _)) = self.locate(&want, ms(500)) {
                    let hay = format!("{}\n{}", e.name, e.text.clone().unwrap_or_default());
                    if crate::matcher::normalize(&hay).contains(&crate::matcher::normalize(&needle)) {
                        return Ok(format!("« {needle} » trouvé dans {}", e.label()));
                    }
                    if t0.elapsed() > to {
                        return Err(format!("{} contient « {} », pas « {needle} »", e.label(), short(&hay)));
                    }
                }
            } else {
                let o = self.observe(false)?;
                if let Some(e) = o.visible_text_contains(&needle) {
                    return Ok(format!("« {needle} » trouvé dans {}", e.label()));
                }
                let n = crate::matcher::normalize;
                if n(&o.focused_title).contains(&n(&needle)) {
                    return Ok(format!("« {needle} » trouvé dans le titre « {} »", o.focused_title));
                }
            }
            if t0.elapsed() > to {
                return Err(format!("« {needle} » introuvable à l'écran"));
            }
            sleep(ms(250));
        }
    }
}

fn short(s: &str) -> String {
    let t: String = s.replace('\n', "⏎").chars().take(60).collect();
    t
}

fn summary(st: &Value) -> String {
    let mut p = Vec::new();
    for k in ["name", "command", "path", "text", "key", "contains", "op"] {
        if let Some(v) = st.get(k) {
            let s = match v {
                Value::String(s) => s.clone(),
                o => o.to_string(),
            };
            p.push(short(&s));
        }
    }
    for k in ["target", "from", "to", "window"] {
        if let Some(t) = st.get(k) {
            if t.is_object() {
                p.push(Want::from_value(t).describe());
            }
        }
    }
    p.join(" ")
}

fn do_assert_file(st: &Value) -> Result<String, String> {
    let path = gs(st, "path").ok_or("assert_file sans path")?;
    let body = std::fs::read_to_string(path).map_err(|e| format!("{path} : {e}"))?;
    if let Some(c) = gs(st, "contains") {
        if !body.contains(c) {
            return Err(format!("{path} ne contient pas « {c} »"));
        }
    }
    Ok(format!("{path} existe ({} octets)", body.len()))
}

// Préparation de données de test (dossiers, fichiers) : une commande
// shell, qui doit réussir.
fn do_run(st: &Value) -> Result<String, String> {
    let cmd = gs(st, "command").ok_or("run sans command")?;
    let out = std::process::Command::new("sh").arg("-c").arg(cmd).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(format!("ok : {}", short(cmd)))
    } else {
        Err(format!("code {:?} : {}", out.status.code(), short(&String::from_utf8_lossy(&out.stderr))))
    }
}

pub fn screenshot(path: &str) -> Result<String, String> {
    let out = std::process::Command::new("import")
        .args(["-window", "root", path])
        .output()
        .map_err(|e| format!("import : {e}"))?;
    if out.status.success() { Ok(path.to_string()) } else { Err(String::from_utf8_lossy(&out.stderr).to_string()) }
}
