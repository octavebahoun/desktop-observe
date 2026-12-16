// Ligne JSON vers le serveur desktop-observe, une connexion gardée
// ouverte (reconnexion automatique si le serveur a redémarré).

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

pub struct Client {
    addr: String,
    conn: Option<(BufReader<TcpStream>, TcpStream)>,
    pub trace: bool,
}

impl Client {
    pub fn new(addr: &str) -> Self {
        Client { addr: addr.to_string(), conn: None, trace: false }
    }

    fn connect(&mut self) -> Result<(), String> {
        let s = TcpStream::connect(&self.addr).map_err(|e| format!("connexion {} : {e}", self.addr))?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(90)));
        let r = BufReader::new(s.try_clone().map_err(|e| e.to_string())?);
        self.conn = Some((r, s));
        Ok(())
    }

    pub fn call(&mut self, req: &Value) -> Result<Value, String> {
        let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        if self.trace {
            eprintln!("  -> {line}");
        }
        for _ in 0..2 {
            if self.conn.is_none() {
                self.connect()?;
            }
            let Some((r, w)) = self.conn.as_mut() else { continue };
            if writeln!(w, "{line}").and_then(|_| w.flush()).is_err() {
                self.conn = None;
                continue;
            }
            let mut buf = String::new();
            match r.read_line(&mut buf) {
                Ok(n) if n > 0 => {
                    if self.trace {
                        let short: String = buf.trim().chars().take(300).collect();
                        eprintln!("  <- {short}");
                    }
                    return serde_json::from_str(buf.trim()).map_err(|e| format!("réponse illisible : {e}"));
                }
                _ => self.conn = None,
            }
        }
        Err("serveur injoignable".into())
    }

    // {"type":"act", ...fields}; Ok only when the server says ok.
    pub fn act(&mut self, mut fields: Value) -> Result<Value, String> {
        fields["type"] = json!("act");
        let v = self.call(&fields)?;
        if v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false) {
            Ok(v)
        } else {
            Err(v.get("error").and_then(|e| e.as_str()).unwrap_or("échec sans message").to_string())
        }
    }
}
