//! Nur Zahlen auf der lokalen Diagnoseleitung. Keine Texte aus dem Netz übernehmen.
use depot_kern::json::{self, Json};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Instant;

#[derive(Default)]
pub(super) struct Stand {
    zuletzt: Option<(Instant, u64, u64)>,
}

impl Stand {
    pub(super) fn melden(&mut self, bytes: u64, gesamt: u64) {
        if gesamt == 0 || bytes > gesamt {
            return;
        }
        let jetzt = Instant::now();
        let mut rate = 0;
        if let Some((t, alt, groesse)) = self.zuletzt
            && groesse == gesamt
            && bytes >= alt
        {
            let ms = jetzt.saturating_duration_since(t).as_millis();
            if ms < 1000 && bytes < gesamt || bytes == gesamt && alt == gesamt {
                return;
            }
            rate = u128::from(bytes.saturating_sub(alt))
                .saturating_mul(1000)
                .checked_div(ms)
                .unwrap_or_default();
        }
        self.zuletzt = Some((jetzt, bytes, gesamt));
        let _ = writeln!(std::io::stderr().lock(), "Transfer {bytes} {gesamt} {rate}");
    }
}

// Ollama meldet pro Schicht einen eigenen Gesamtumfang. Nur ein abschließendes
// success zählt. Der Aufrufer prüft anschließend nochmals den Modell-Digest.
pub(in crate::lokal) fn modell(quelle: impl Read) -> Result<(), &'static str> {
    let mut r = BufReader::new(quelle);
    let mut zeile = String::new();
    let mut stand = Stand::default();
    let mut fertig = false;
    loop {
        zeile.clear();
        let n = (&mut r)
            .take(super::super::ANTWORT_MAX)
            .read_line(&mut zeile)
            .map_err(|_| "downloadfrist")?;
        if n == 0 {
            break;
        }
        if u64::try_from(n).map_or(true, |v| v >= super::super::ANTWORT_MAX) || fertig {
            return Err("format");
        }
        let j = json::lies(zeile.trim()).map_err(|_| "format")?;
        if j.doppelte_felder() {
            return Err("format");
        }
        if let Some(e) = j.feld("error").and_then(Json::text) {
            return Err(super::super::serverfehler(500, e));
        }
        fertig = j.feld("status").and_then(Json::text) == Some("success");
        if let (Some(b), Some(g)) = (
            j.feld("completed").and_then(Json::anzahl),
            j.feld("total").and_then(Json::anzahl),
        ) {
            stand.melden(b, g);
        }
    }
    if fertig { Ok(()) } else { Err("laden") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abgerissener_datenstrom_ohne_erfolg() {
        let text = b"{\"status\":\"pulling\"}\n{\"status\":\"succ";
        assert_eq!(modell(text.as_slice()), Err("format"));
    }
    #[test]
    fn fortschritt_ist_keine_quittung() {
        let teil = r#"{"status":"pulling","completed":8,"total":8}"#;
        let ok = r#"{"status":"success"}"#;
        assert_eq!(modell(teil.as_bytes()), Err("laden"));
        assert_eq!(modell(format!("{teil}\n{ok}\n").as_bytes()), Ok(()));
        assert_eq!(modell(br#"{"error":"disk full"}"#.as_slice()), Err("platz"));
        assert_eq!(modell(format!("{ok}\n{teil}").as_bytes()), Err("format"));
    }
}
