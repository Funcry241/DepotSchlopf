//! Nur während eines Modelllaufs. Keine Sensorabfrage aus der Oberfläche.
use super::{LokaleKiStart, Zustand, ollama};
use depot_kern::json::Json;
use std::fmt::Write as _;
use std::sync::{
    Arc, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

#[derive(Debug, Default, Clone, Copy)]
struct Werte {
    grad: u64,
    watt: Option<u64>,
    luefter: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct Anzeige {
    anzahl: usize,
    zuletzt: Werte,
    spitze: Werte,
    stopp: u64,
    pub grund: Option<&'static str>,
}

impl Anzeige {
    fn erfassen(&mut self, daten: &Json) -> Option<bool> {
        let karten = daten.feld("karten")?.liste()?;
        let zuerst = self.anzahl == 0;
        if karten.is_empty() || (!zuerst && self.anzahl != karten.len()) || daten.doppelte_felder()
        {
            return None;
        }
        let mut knappste = None;
        let mut spitze = self.spitze;
        for karte in karten {
            let wert = |name| karte.feld(name)?.anzahl();
            let grad = wert("grad").filter(|g| (1..=150).contains(g))?;
            let stopp = wert("stopp").filter(|s| (11..=70).contains(s))?;
            let watt = wert("watt").filter(|v| *v <= 10000);
            let luefter = wert("luefter").filter(|v| *v <= 200);
            spitze.grad = spitze.grad.max(grad);
            spitze.watt = spitze.watt.max(watt);
            spitze.luefter = spitze.luefter.max(luefter);
            let abstand = stopp.saturating_sub(grad);
            if knappste.is_none_or(|(rest, _, _)| abstand < rest) {
                knappste = Some((
                    abstand,
                    stopp,
                    Werte {
                        grad,
                        watt,
                        luefter,
                    },
                ));
            }
        }
        let (abstand, stopp, zuletzt) = knappste?;
        self.anzahl = karten.len();
        self.zuletzt = zuletzt;
        self.stopp = stopp;
        self.spitze = spitze;
        Some(if zuerst { abstand >= 10 } else { abstand > 0 })
    }

    pub fn text(&self) -> String {
        let mut s = String::new();
        if self.anzahl > 0 {
            let zahl =
                |v: Option<u64>, e: &str| v.map_or_else(|| "–".to_owned(), |n| format!("{n} {e}"));
            let w = self.zuletzt;
            let m = self.spitze;
            let _ = write!(
                s,
                "GPU zuletzt {} °C · {} · Lüfter-Soll {} · Pause ab {} °C · Start bis {} °C. Spitzen im Lauf · {} °C · {} · Lüfter-Soll {}.",
                w.grad,
                zahl(w.watt, "W"),
                zahl(w.luefter, "%"),
                self.stopp,
                self.stopp.saturating_sub(10),
                m.grad,
                zahl(m.watt, "W"),
                zahl(m.luefter, "%")
            );
        }
        if let Some(grund) = self.grund {
            let _ = write!(s, " {}", super::fehlertext(grund));
        }
        s
    }
}

fn pruefen(start: &LokaleKiStart, a: &Zustand, stop: &AtomicBool) -> Result<(), &'static str> {
    let antwort = ollama::aufrufen(start, "temperatur", None, None, Some(stop));
    if stop.load(Ordering::Acquire) {
        return Err("abbruch");
    }
    let mut anzeige = a.lock().unwrap_or_else(PoisonError::into_inner);
    let gpu = &mut anzeige.gpu;
    let grund = match antwort.ok().and_then(|j| gpu.erfassen(&j)) {
        Some(true) => return Ok(()),
        Some(false) => "kuehlpause",
        None => "temperatur",
    };
    gpu.grund = Some(grund);
    stop.store(true, Ordering::Release);
    Err(grund)
}

/// Dasselbe Abbruchsignal wie bei Dienstvorrang beendet auch laufende Anfragen.
/// Der Besitzer des Servers bleibt allein für dessen Abbau zuständig.
pub(super) fn wache(
    start: LokaleKiStart,
    a: Zustand,
    stop: Arc<AtomicBool>,
) -> Result<(mpsc::Sender<()>, std::thread::JoinHandle<()>), &'static str> {
    pruefen(&start, &a, &stop)?;
    let (fertig, ende) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("GPU".into())
        .spawn(move || {
            while matches!(
                ende.recv_timeout(Duration::from_secs(3)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                if pruefen(&start, &a, &stop).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "temperatur")?;
    Ok((fertig, thread))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn messen(a: &mut Anzeige, t: u64) -> Option<bool> {
        let j = depot_kern::json::lies(&format!(
            r#"{{"karten":[{{"grad":{t},"stopp":70,"watt":230,"luefter":41}}]}}"#
        ))
        .ok()?;
        a.erfassen(&j)
    }
    #[test]
    fn startreserve_und_stoppgrenze() {
        let mut a = Anzeige::default();
        assert_eq!(messen(&mut a, 60), Some(true));
        assert_eq!(messen(&mut a, 69), Some(true));
        assert_eq!(messen(&mut a, 64), Some(true));
        assert!(a.text().contains("Spitzen im Lauf · 69 °C"));
        assert_eq!(messen(&mut a, 70), Some(false));
        assert_eq!(messen(&mut Anzeige::default(), 61), Some(false));
        assert_eq!(messen(&mut Anzeige::default(), 60), Some(true));
    }
    #[test]
    fn kleinste_reserve_zaehlt_und_fehlende_karte_stoppt() -> Result<(), String> {
        let mut a = Anzeige::default();
        let j = depot_kern::json::lies(
            r#"{"karten":[{"grad":59,"stopp":70},{"grad":57,"stopp":65}]}"#,
        )?;
        assert_eq!(a.erfassen(&j), Some(false));
        assert_eq!(a.zuletzt.grad, 57);
        assert_eq!(a.spitze.grad, 59);
        assert_eq!(messen(&mut a, 45), None);
        for text in [
            r#"{"karten":[]}"#,
            r#"{"karten":[{"grad":null,"stopp":70}]}"#,
            r#"{"karten":[{"grad":60,"stopp":71}]}"#,
        ] {
            assert_eq!(
                Anzeige::default().erfassen(&depot_kern::json::lies(text)?),
                None
            );
        }
        Ok(())
    }
}
