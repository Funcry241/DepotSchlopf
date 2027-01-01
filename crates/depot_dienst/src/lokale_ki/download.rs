//! Die Uhr für die Analyse ruht ausschließlich während der beiden begrenzten
//! Hilfsaufrufe. Kühlung, Nutzereingriff und Vorrang behalten ihr Abbruchflag.
use super::{Betrieb, Zustand, ollama};
use crate::werkbank::LokaleKiStart;
use depot_kern::json::Json;
use std::sync::{
    Arc, PoisonError,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

pub(super) struct Uhr {
    pub start: Instant,
    a: Zustand,
    wechsel: mpsc::Sender<Option<Instant>>,
    wache: std::thread::JoinHandle<bool>,
}

impl Uhr {
    pub fn neu(a: &Zustand, stop: Arc<AtomicBool>, frist: Duration) -> Self {
        let start = Instant::now();
        let (wechsel, rx) = mpsc::channel::<Option<Instant>>();
        let wache = std::thread::spawn(move || {
            let mut bis = start.checked_add(frist).unwrap_or(start);
            loop {
                // Die Hilfsprozesse haben zusätzlich ihre eigenen Grenzen (32/63 Min.).
                match rx.recv_timeout(bis.saturating_duration_since(Instant::now())) {
                    Ok(Some(neu)) => bis = neu.checked_add(frist).unwrap_or(neu),
                    Ok(None) => {
                        bis = Instant::now()
                            .checked_add(Duration::from_secs(64 * 60))
                            .unwrap_or(start);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        return !stop.swap(true, Ordering::AcqRel);
                    }
                }
            }
        });
        Self {
            start,
            a: Arc::clone(a),
            wechsel,
            wache,
        }
    }

    fn getrennt<T>(&mut self, arbeit: impl FnOnce() -> T) -> T {
        let seit = Instant::now();
        let _ = self.wechsel.send(None);
        let antwort = arbeit();
        self.start = self.start.checked_add(seit.elapsed()).unwrap_or(self.start);
        let _ = self.wechsel.send(Some(self.start));
        antwort
    }

    pub fn holen(
        &mut self,
        start: &LokaleKiStart,
        klasse: Option<&str>,
        flag: &AtomicBool,
    ) -> Result<Json, &'static str> {
        let (modus, text) = if klasse.is_some() {
            ("modellholen", "Modell prüfen oder herunterladen")
        } else {
            ("laufzeit", "Ollama prüfen oder herunterladen")
        };
        let a = Arc::clone(&self.a);
        {
            let mut anzeige = a.lock().unwrap_or_else(PoisonError::into_inner);
            anzeige.schritt = text;
            anzeige.transfer = None;
        }
        let ergebnis = self.getrennt(|| ollama::holen(start, modus, klasse, flag, &a));
        let mut anzeige = a.lock().unwrap_or_else(PoisonError::into_inner);
        anzeige.transfer = None;
        if anzeige.betrieb == Betrieb::Analysiert && ergebnis.is_ok() {
            anzeige.schritt = "Ollama und Modell vorbereiten";
        }
        ergebnis
    }

    pub fn beendet(self) -> bool {
        drop(self.wechsel);
        self.wache.join().unwrap_or(true)
    }
}

#[derive(Debug)]
pub(super) struct Transfer {
    pub bytes: u64,
    pub gesamt: u64,
    pub rate: u64,
}

impl Transfer {
    pub(super) fn lesen(s: &str) -> Option<Self> {
        let mut zahlen = s.strip_prefix("Transfer ")?.split_whitespace();
        let bytes = zahlen.next()?.parse().ok()?;
        let gesamt = zahlen.next()?.parse().ok()?;
        let rate = zahlen.next()?.parse().ok()?;
        (gesamt > 0 && bytes <= gesamt && zahlen.next().is_none()).then_some(Self {
            bytes,
            gesamt,
            rate,
        })
    }

    pub fn text(&self) -> String {
        use std::fmt::Write as _;
        let mib = |b: u64| {
            let n = u128::from(b).saturating_mul(100) >> 20;
            format!("{},{:02}", n / 100, n % 100)
        };
        let mut text = format!(
            "Download · {} von {} MiB",
            mib(self.bytes),
            mib(self.gesamt)
        );
        if self.bytes == self.gesamt {
            text.push_str(" · Prüfen und Einrichten");
        } else if self.rate > 0 {
            let sek = self.gesamt.saturating_sub(self.bytes).div_ceil(self.rate);
            let _ = write!(text, " · {} MiB/s · noch etwa {sek} s", mib(self.rate));
        }
        text
    }
}

pub(super) fn lesen(pipe: std::process::ChildStderr, a: &Zustand) {
    use std::io::{BufRead, BufReader, Read};
    for zeile in BufReader::new(pipe.take(1_000_000))
        .lines()
        .map_while(Result::ok)
    {
        if let Some(t) = Transfer::lesen(&zeile) {
            a.lock().unwrap_or_else(PoisonError::into_inner).transfer = Some(t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zeitwache_unterscheidet_frist_und_regulaeres_ende() {
        let stop = Arc::new(AtomicBool::new(false));
        let a = Zustand::default();
        let mut u = Uhr::neu(&a, Arc::clone(&stop), Duration::from_millis(100));
        u.getrennt(|| std::thread::sleep(Duration::from_millis(140)));
        assert!(u.start.elapsed() < Duration::from_millis(100));
        assert!(!stop.load(Ordering::Acquire));
        std::thread::sleep(Duration::from_millis(140));
        assert!(u.beendet());
        assert!(stop.load(Ordering::Acquire));
        let stop = Arc::new(AtomicBool::new(false));
        assert!(!Uhr::neu(&a, Arc::clone(&stop), Duration::from_secs(220)).beendet());
        assert!(!stop.load(Ordering::Acquire));
    }

    #[cfg(unix)]
    #[test]
    fn langer_modelltransfer_laesst_genau_die_restzeit() {
        let d = crate::werkbank::Dienst::neu(
            std::env::temp_dir().join(crate::neues_token()),
            "lokal".into(),
            Box::new(|_, _| {
                let mut c = std::process::Command::new("sh");
                c.args(["-c", "sleep 1.5; printf '%s' '{}'", "probe"]);
                c
            }),
            crate::lagerechner(Arc::new(crate::System)),
        );
        let stop = Arc::new(AtomicBool::new(false));
        let mut u = Uhr::neu(
            &Zustand::default(),
            Arc::clone(&stop),
            Duration::from_secs(1),
        );
        std::thread::sleep(Duration::from_millis(400));
        assert!(
            u.holen(&d.lokale_ki_starter(), Some("klein"), &stop)
                .is_ok()
        );
        // Der Transfer dauert länger als die ganze Frist und zählt trotzdem nicht mit.
        assert!(!stop.load(Ordering::Acquire));
        assert!(u.start.elapsed() >= Duration::from_millis(400));
        // Danach gilt nur der Rest, keine neue volle Frist.
        std::thread::sleep(Duration::from_millis(800));
        assert!(stop.load(Ordering::Acquire));
        assert!(u.beendet());
    }

    #[test]
    fn transfer_ohne_erfundene_restzeit() {
        assert!(Transfer::lesen("Transfer 5 4 1").is_none());
        assert!(Transfer::lesen("Transfer 0 0 0").is_none());
        assert!(Transfer::lesen("Transfer 2 5 0").is_some_and(|t| !t.text().contains("noch")));
        assert!(
            Transfer::lesen("Transfer 2 5 2").is_some_and(|t| t.text().contains("noch etwa 2 s"))
        );
    }
}
