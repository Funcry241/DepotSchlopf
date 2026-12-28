//! Ein GPU-Auftrag je Modelllauf. Ansichten lesen ausschließlich den letzten Befund.
mod lauf;
mod leitung;
use super::speicher;
use crate::werkbank::schreibe_ganz;
use lauf::Lauf;
use leitung::{Leitung, Satz};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

type Resultat<T> = Result<T, &'static str>;
const FEHLER: &str = "tentakel";
const WARTEN: &str = "gpuwechsel";

// Nur für die unmittelbare Nachprüfung nach dem Schließen der Arbeitsleitung.
struct Nachpruefung {
    merker: String,
    generation: u64,
    letzter_schritt: Option<u64>,
}

#[derive(Clone, Copy)]
enum Licht {
    Aus,
    Ungeprueft,
    Bereit(Instant),
    Warten,
    Reserviert,
    Lauf(Instant),
    Ende,
    Fehler,
    Offen,
}
impl Licht {
    fn wert(self, jetzt: Instant) -> (&'static str, &'static str) {
        match self {
            Self::Aus => ("grau", "Aus"),
            Self::Ungeprueft => ("grau", "Noch ungeprüft"),
            Self::Bereit(bis) if jetzt < bis => ("gut", "Bereit"),
            Self::Bereit(_) => ("grau", "Zuletzt bereit"),
            Self::Warten => ("bernstein", "Wartet auf GPU"),
            Self::Reserviert => ("grau", "GPU reserviert"),
            Self::Lauf(bis) if jetzt < bis => ("blau", "Rechnet"),
            Self::Ende => ("bernstein", "Schließt ab"),
            Self::Offen | Self::Lauf(_) => ("rot", "Auftrag ungeklärt"),
            Self::Fehler => ("rot", "Nicht verfügbar"),
        }
    }
}

pub(crate) struct Steuerung {
    ort: PathBuf,
    verbinden: fn(bool) -> Resultat<Leitung>,
    an: AtomicBool,
    generation: AtomicU64,
    wechsel: Mutex<()>,
    arbeit: Mutex<Option<Lauf>>,
    licht: Mutex<Licht>,
}

fn nummer() -> Resultat<u64> {
    u64::from_str_radix(crate::neues_token().get(..16).ok_or(FEHLER)?, 16)
        .ok()
        .filter(|n| *n > 0)
        .ok_or(FEHLER)
}

impl Steuerung {
    pub(crate) fn laden(wurzel: &Path) -> Arc<Self> {
        let ort = speicher::ordner(&wurzel.join("daten"));
        let an = !matches!(speicher::datei(&ort.join("tentakel-v1"), 8), Ok(Some(s)) if s == "aus");
        let licht = if !matches!(speicher::datei(&ort.join("gpu-offen"), 128), Ok(None)) {
            Licht::Offen
        } else if an {
            Licht::Ungeprueft
        } else {
            Licht::Aus
        };
        Arc::new(Self {
            ort,
            verbinden: Leitung::neu,
            generation: AtomicU64::new(0),
            an: AtomicBool::new(an),
            wechsel: Mutex::new(()),
            arbeit: Mutex::new(None),
            licht: Mutex::new(licht),
        })
    }
    fn aktiv(&self) -> bool {
        self.an.load(Ordering::Acquire)
    }
    /// Auch die erste Statusprüfung kann noch einen GPU-Abschluss nachtragen.
    pub(crate) fn bei_leerlauf<R>(&self, beenden: impl FnOnce() -> R) -> Option<R> {
        let _wechsel = self.wechsel.try_lock().ok()?;
        let arbeit = self.arbeit.try_lock().ok()?;
        arbeit.is_none().then(beenden)
    }
    fn zeige(&self, l: Licht) {
        *self.licht.lock().unwrap_or_else(PoisonError::into_inner) = l;
    }
    pub(crate) fn wert(&self) -> (&'static str, &'static str) {
        let l = *self.licht.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.aktiv() && !matches!(l, Licht::Offen | Licht::Aus) {
            return Licht::Ende.wert(Instant::now());
        }
        l.wert(Instant::now())
    }
    pub(crate) fn lampe(&self) -> String {
        let (farbe, text) = self.wert();
        format!(
            r#"<span class="tentakel" title="GPUSchlopf · GPU-Zuteilung für die lokale KI"><i class="glas {farbe}" aria-hidden="true"></i> TENTAKEL · <span>{text}</span></span>"#
        )
    }
    pub(crate) fn formular(&self, token: &str) -> String {
        let (aktion, titel) = if self.aktiv() {
            ("aus", "Ausschalten")
        } else {
            ("an", "Einschalten")
        };
        let token = depot_lage::html::maskiere(token);
        format!(
            r#"<section id="tentakel"><h2>GPUSchlopf</h2>{}<p>Die lokale KI benötigt im eingeschalteten Zustand eine GPU-Zusage. Beim Ausschalten endet zuerst der laufende Schritt. Danach arbeitet die lokale KI wieder eigenständig.</p><form method="post" action="/neuroschlopf/lokal"><input type="hidden" name="t" value="{token}"><button name="aktion" value="gpu-{aktion}">TENTAKEL {titel}</button> <button name="aktion" value="gpu-status">Status prüfen</button></form></section>"#,
            self.lampe()
        )
    }
    pub(super) fn schalten(&self, aktion: &str) -> Vec<u8> {
        let Ok(_wechsel) = self.wechsel.try_lock() else {
            return crate::seiten::gemeinsamer_fehler(409, "GPU-Einstellung belegt.");
        };
        if aktion != "gpu-status" {
            let an = aktion == "gpu-an";
            if schreibe_ganz(&self.ort.join("tentakel-v1"), if an { "an" } else { "aus" }).is_err()
            {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "GPU-Einstellung nicht gespeichert.",
                );
            }
            if !an {
                self.generation.fetch_add(1, Ordering::AcqRel);
            }
            self.an.store(an, Ordering::Release);
        }
        self.pruefen();
        crate::http::umleitung("/einrichtung#tentakel")
    }
    fn lesen(&self, name: &str) -> Resultat<Option<String>> {
        speicher::datei(&self.ort.join(name), 128).map_err(|_| FEHLER)
    }
    fn sichern(&self, name: &str, s: &str) -> Resultat<()> {
        schreibe_ganz(&self.ort.join(name), s).map_err(|_| FEHLER)
    }
    fn client(&self) -> Resultat<u64> {
        if let Some(s) = self.lesen("gpu-client")? {
            return s.parse::<u64>().ok().filter(|n| *n > 0).ok_or(FEHLER);
        }
        let c = nummer()?;
        self.sichern("gpu-client", &c.to_string())?;
        Ok(c)
    }
    pub(super) fn pruefen(&self) {
        let Ok(a) = self.arbeit.try_lock() else {
            return;
        };
        if a.is_some() {
            return;
        }
        self.aktualisieren();
    }
    fn aktualisieren(&self) {
        match self.klaeren() {
            Ok(true) => return,
            Err(_) => {
                self.zeige(Licht::Offen);
                return;
            }
            Ok(false) => {}
        }
        if !self.aktiv() {
            self.zeige(Licht::Aus);
            return;
        }
        let status = self.client().and_then(|c| self.auskunft(c, 0, None));
        self.zeige(match status {
            Ok([0, 1, 1, ms @ 1..=5000, 0, 2, 2, 0]) => Instant::now()
                .checked_add(Duration::from_millis(ms))
                .map_or(Licht::Fehler, Licht::Bereit),
            Ok([0, 3, 2, 1..=5000, 0, 2, 2, 0]) => Licht::Warten,
            _ => Licht::Fehler,
        });
    }
    fn klaeren(&self) -> Resultat<bool> {
        self.freigabe(None).map(|status| status.is_some())
    }
    fn freigabe(&self, lauf: Option<&Nachpruefung>) -> Resultat<Option<Satz>> {
        let Some(s) = self.lesen("gpu-offen")? else {
            return Ok(None);
        };
        if lauf.is_some_and(|l| l.merker != s) {
            return Err(FEHLER);
        }
        let werte = s
            .split_ascii_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| FEHLER)?;
        let &[
            c @ 1..=u64::MAX,
            a @ 1..=u64::MAX,
            sitzung @ 1..=u64::MAX,
            ende @ 0..=3,
        ] = werte.as_slice()
        else {
            return Err(FEHLER);
        };
        if self.lesen("gpu-client")?.as_deref() != Some(&c.to_string()) {
            return Err(FEHLER);
        }
        let mut status = self.auskunft(c, a, lauf)?;
        let mut abschluss = ende;
        if let [0, 4, 6, ms @ 1..=5000, 6, 1, 2, schritt @ 1..=u64::MAX] = status {
            // Der Dienst hat den Prozessbaum dieses Auftrags freigegeben.
            // Bei 3 fehlt der lokale Abschlussbeleg. Nur Abbruch nachmelden,
            // mit der ursprünglichen Sitzung und ohne den Merker umzuschreiben.
            let seit = Instant::now();
            let mut leitung = (self.verbinden)(false)?;
            if lauf.is_some_and(|l| l.generation != leitung.generation)
                || self.lesen("gpu-offen")?.as_ref() != Some(&s)
                || seit.elapsed() >= Duration::from_millis(ms)
            {
                return Err(FEHLER);
            }
            abschluss = if ende == 3 { 0 } else { ende };
            if leitung.ruf([26, c, a, abschluss, sitzung, 0, 0, 0])? != [0; 8] {
                return Err(FEHLER);
            }
            drop(leitung);
            status = self.auskunft(c, a, lauf)?;
            if status.last() != Some(&schritt) {
                return Err(FEHLER);
            }
        }
        if !frei(status, abschluss) || self.lesen("gpu-offen")?.as_ref() != Some(&s) {
            return Err(FEHLER);
        }
        std::fs::remove_file(self.ort.join("gpu-offen")).map_err(|_| FEHLER)?;
        // Die geprüfte Abschlussantwort enthält bereits den Gerätezustand.
        self.zeige(if self.aktiv() {
            match status {
                [0, 1, 1, ms, ..] => Instant::now()
                    .checked_add(Duration::from_millis(ms))
                    .map_or(Licht::Fehler, Licht::Bereit),
                [0, 3, 2, ..] => Licht::Warten,
                _ => Licht::Fehler,
            }
        } else {
            Licht::Aus
        });
        Ok(Some(status))
    }
    fn auskunft(&self, c: u64, a: u64, lauf: Option<&Nachpruefung>) -> Resultat<Satz> {
        let jetzt = Instant::now();
        let mut leitung = (self.verbinden)(true)?;
        if lauf.is_some_and(|l| l.generation != leitung.generation) {
            return Err(FEHLER);
        }
        let frage = [20, c, a, 0, 0, 0, 0, 0];
        let rest = || Duration::from_secs(3).saturating_sub(jetzt.elapsed());
        let schritt = lauf.and_then(|l| l.letzter_schritt);
        let mut lesen = || {
            let status = leitung.bis(frage, rest())?;
            if schritt.is_some_and(|n| status.last() != Some(&n)) {
                return Err(FEHLER);
            }
            Ok(status)
        };
        let mut status = lesen()?;
        // Arbeitspipe und Prozesswache schließen unabhängig. Nur den Übergang
        // des eigenen Auftrags nachlesen, mit einer gemeinsamen Dreisekundenfrist.
        for ms in [40, 80, 160, 320, 640] {
            let wartet = match status {
                [0, 3, 4, 1..=5000, 2, 0, 0, n] | [0, 4, 6, 1..=5000, 6, 0, 2, n] => {
                    schritt == Some(n)
                }
                [0, 3, 7, 1..=5000, 4, 0, 0 | 1, 1..=u64::MAX] => lauf.is_none(),
                [0, 3, 7, 1..=5000, 5, 0, 0, _] => true,
                _ => false,
            };
            let pause = Duration::from_millis(ms);
            if a == 0 || !wartet || rest() <= pause {
                break;
            }
            std::thread::sleep(pause);
            let [.., phase, _, ergebnis, n] = status;
            status = lesen()?;
            // Ein verbuchtes Ende darf nur noch seine Ressourcen freigeben.
            let [.., neu, _, ausgang, nummer] = status;
            if nummer != n
                || (phase == 6 && neu == 2)
                || (matches!(phase, 4 | 5) && (neu, ausgang) != (phase, ergebnis))
            {
                return Err(FEHLER);
            }
        }
        Ok(status)
    }
}
fn frei(status: Satz, ende: u64) -> bool {
    let [0, zustand, grund, 1..=5000, phase, 1, ergebnis, n] = status else {
        return false;
    };
    matches!((zustand, grund), (1, 1) | (3, 2) | (4, 3))
        && matches!(
            (phase, ergebnis, n, ende),
            (1, 0, 0, 3) | (5, 0, _, 0 | 3) | (4, 0, 1..=u64::MAX, 1) | (4, 1, 1..=u64::MAX, 2)
        )
}

#[cfg(test)]
mod tests;
