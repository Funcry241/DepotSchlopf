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

#[derive(Debug, Default, Clone, Copy, Hash)]
struct Werte {
    grad: u64,
    watt: Option<u64>,
    luefter: Option<u64>,
}

#[derive(Debug, Default, Clone, Hash)]
struct Karte {
    name: &'static str,
    zuletzt: Werte,
    spitze: Werte,
    stopp: u64,
    energie: Option<u128>,
}
impl Karte {
    fn messen(&mut self, karte: &Json, ms: Option<u128>) -> Option<u64> {
        let name = match karte.feld("name").and_then(Json::text) {
            Some("Tesla P40") => "Tesla P40",
            Some("RTX 3070") => "RTX 3070",
            _ => "NVIDIA",
        };
        if ms.is_some() && self.name != name {
            return None;
        }
        self.name = name;
        let wert = |name| karte.feld(name)?.anzahl();
        let grad = wert("grad").filter(|g| (1..=150).contains(g))?;
        self.stopp = wert("stopp").filter(|s| (11..=70).contains(s))?;
        let watt = wert("watt").filter(|v| *v <= 10000);
        let luefter = wert("luefter").filter(|v| *v <= 200);
        // Doppelte Milliwattsekunden, trapezförmig über die Messpunkte integriert.
        self.energie = match (ms, self.zuletzt.watt, watt) {
            (Some(dt), Some(a), Some(b)) => self
                .energie
                .map(|e| e.saturating_add(dt.saturating_mul(u128::from(a.saturating_add(b))))),
            (None, _, Some(_)) => Some(0),
            _ => None,
        };
        self.zuletzt = Werte {
            grad,
            watt,
            luefter,
        };
        self.spitze.grad = self.spitze.grad.max(grad);
        self.spitze.watt = self.spitze.watt.max(watt);
        self.spitze.luefter = self.spitze.luefter.max(luefter);
        Some(self.stopp.saturating_sub(grad))
    }
    fn zeigen(&self, s: &mut String) {
        let zahl =
            |v: Option<u64>, e: &str| v.map_or_else(|| "–".to_owned(), |n| format!("{n} {e}"));
        let w = self.zuletzt;
        let m = self.spitze;
        let _ = write!(
            s,
            "{} · GPU zuletzt {} °C · {} · Lüfter-Soll {} · Pause ab {} °C · Start bis {} °C. Spitzen im Lauf · {} °C · {} · Lüfter-Soll {}.",
            self.name,
            w.grad,
            zahl(w.watt, "W"),
            zahl(w.luefter, "%"),
            self.stopp,
            self.stopp.saturating_sub(10),
            m.grad,
            zahl(m.watt, "W"),
            zahl(m.luefter, "%")
        );
        if let Some(e) = self.energie.filter(|e| *e > 0) {
            let z = e.saturating_add(360_000) / 720_000;
            if z == 0 {
                s.push_str(" Unter 0,1 Wh.");
            } else {
                let _ = write!(s, " Geschätzt {},{} Wh.", z / 10, z % 10);
            }
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Anzeige {
    karten: Vec<Karte>,
    zeit: Option<std::time::Instant>,
    pub lade_ns: Option<u64>,
    intervalle: u64,
    luecke: bool,
    pub grund: Option<&'static str>,
}
impl Anzeige {
    pub(super) fn stand(&self) -> impl std::hash::Hash + '_ {
        (&self.karten, self.lade_ns, self.luecke, self.grund)
    }

    pub(super) fn laufreserve(&self) -> Option<u64> {
        self.startbereit().ok()?;
        if self.grund.is_some() {
            return None;
        }
        self.karten
            .iter()
            .map(|k| k.stopp.saturating_sub(k.spitze.grad))
            .min()
    }

    // Die Wache misst alle drei Sekunden. Eine überfällige Messung
    // darf keinen neuen Schritt freigeben, auch bei einer warmen Karte.
    pub(super) fn startbereit(&self) -> Result<(), &'static str> {
        if self.karten.is_empty()
            || self
                .zeit
                .is_none_or(|t| t.elapsed() > Duration::from_secs(6))
        {
            return Err("temperatur");
        }
        if self
            .karten
            .iter()
            .any(|k| k.stopp.saturating_sub(k.zuletzt.grad) < 10)
        {
            return Err("gpureserve");
        }
        Ok(())
    }
    fn erfassen(&mut self, daten: &Json) -> Option<bool> {
        self.um(daten, std::time::Instant::now())
    }
    fn um(&mut self, daten: &Json, jetzt: std::time::Instant) -> Option<bool> {
        let liste = daten.feld("karten")?.liste()?;
        let ms = self
            .zeit
            .map(|t| jetzt.saturating_duration_since(t).as_millis());
        if liste.is_empty()
            || (ms.is_some() && self.karten.len() != liste.len())
            || daten.doppelte_felder()
        {
            return None;
        }
        let mut neu = self.karten.clone();
        neu.resize_with(liste.len(), Karte::default);
        let mut frei = true;
        for (karte, j) in neu.iter_mut().zip(liste) {
            frei &= karte.messen(j, ms)? >= if ms.is_none() { 10 } else { 1 };
        }
        if let Some(dt) = ms {
            self.intervalle = self.intervalle.saturating_add(1);
            self.luecke |= dt > 6000;
        }
        self.karten = neu;
        self.zeit = Some(jetzt);
        Some(frei)
    }
    // Nur vollständige Intervalle aller Karten zusammenrechnen. Die
    // Einzeldarstellung bleibt auch bei lückenhaften Messungen verfügbar.
    pub(super) fn milliwh(&self) -> Option<u64> {
        if self.intervalle == 0
            || self.luecke
            || self.grund.is_some()
            || self.zeit?.elapsed() > Duration::from_secs(6)
        {
            return None;
        }
        let summe = self
            .karten
            .iter()
            .try_fold(0_u128, |s, k| s.checked_add(k.energie?))?;
        u64::try_from(summe.checked_add(3600)? / 7200).ok()
    }
    pub fn text(&self) -> String {
        let mut s = String::new();
        for k in &self.karten {
            if !s.is_empty() {
                s.push('\n');
            }
            k.zeigen(&mut s);
        }
        if let Some(ns) = self.lade_ns {
            let _ = write!(s, "\nOllama-Ladezeit · {} ms.", ns / 1_000_000);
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
    fn laufreserve_nutzt_alle_spitzen_und_frische_werte() -> Result<(), &'static str> {
        let mut a = Anzeige::default();
        assert_eq!(a.laufreserve(), None);
        for grad in [48, 51, 35] {
            let j = depot_kern::json::lies(&format!(
                r#"{{"karten":[{{"grad":40,"stopp":70}},{{"grad":{grad},"stopp":68}}]}}"#
            ))
            .map_err(|_| "JSON")?;
            assert_eq!(a.erfassen(&j), Some(true));
        }
        assert_eq!(a.laufreserve(), Some(17));
        a.zeit = std::time::Instant::now().checked_sub(Duration::from_secs(7));
        assert_eq!(a.laufreserve(), None);
        Ok(())
    }
    #[test]
    fn folgeschritt_braucht_frische_startreserve() {
        let mut a = Anzeige::default();
        assert_eq!(a.startbereit(), Err("temperatur"));
        assert_eq!(messen(&mut a, 60), Some(true));
        assert_eq!(a.startbereit(), Ok(()));
        for grad in [61, 69] {
            assert_eq!(messen(&mut a, grad), Some(true));
            assert_eq!(a.startbereit(), Err("gpureserve"));
        }
        assert_eq!(messen(&mut a, 60), Some(true));
        a.zeit = std::time::Instant::now().checked_sub(Duration::from_secs(7));
        assert_eq!(a.startbereit(), Err("temperatur"));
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
        assert!(a.text().contains("57 °C"));
        assert!(a.text().contains("59 °C"));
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

    #[test]
    fn aufwand_nur_mit_vollstaendiger_leistungsmessung() -> Result<(), String> {
        let mut a = Anzeige::default();
        let t = std::time::Instant::now();
        let j = depot_kern::json::lies(
            r#"{"karten":[{"grad":44,"stopp":70,"watt":100},{"grad":56,"stopp":70,"watt":20}]}"#,
        )?;
        assert_eq!(a.um(&j, t), Some(true));
        assert_eq!(a.milliwh(), None);
        assert_eq!(
            a.um(&j, t.checked_add(Duration::from_secs(3)).ok_or("Zeit")?),
            Some(true)
        );
        assert_eq!(a.milliwh(), Some(100));
        let frisch = a.zeit;
        a.zeit = t.checked_sub(Duration::from_secs(7));
        assert_eq!(a.milliwh(), None);
        a.zeit = frisch;
        assert_eq!(
            a.um(&j, t.checked_add(Duration::from_secs(10)).ok_or("Zeit")?),
            Some(true)
        );
        assert_eq!(a.milliwh(), None);
        Ok(())
    }

    #[test]
    fn karten_und_energie_getrennt() -> Result<(), String> {
        let mut a = Anzeige::default();
        let t = std::time::Instant::now();
        let j = depot_kern::json::lies(
            r#"{"karten":[{"name":"Tesla P40","grad":44,"stopp":70,"watt":100},{"name":"RTX 3070","grad":56,"stopp":70}]}"#,
        )?;
        assert_eq!(a.um(&j, t), Some(true));
        assert!(!a.text().contains("Wh"));
        assert_eq!(
            a.um(&j, t.checked_add(Duration::from_secs(36)).ok_or("Zeit")?),
            Some(true)
        );
        let s = a.text();
        assert_eq!(s.matches("1,0 Wh").count(), 1);
        assert!(s.contains("Tesla P40 · GPU zuletzt 44 °C"));
        assert!(s.contains("RTX 3070 · GPU zuletzt 56 °C"));
        Ok(())
    }
}
