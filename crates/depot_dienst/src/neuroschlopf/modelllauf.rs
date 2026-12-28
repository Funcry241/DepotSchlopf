//! Separater Modellprozess. Ohne im Dienstbau gebundenes Windows-Programm bleibt der Pilot offline.
use super::{Dienst, Duration, Instant, Path, PoisonError, Zeitpunkt, frei};
use crate::neuromodell::{self, Lernstand};
use std::fs;

const GRENZE: Duration = Duration::from_secs(300);
const ABSTAND: Duration = Duration::from_secs(3600);

fn melden(d: &Dienst, text: &str) {
    text.clone_into(
        &mut d
            .neuro
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .modell,
    );
}

#[derive(Default)]
pub(super) struct Plan {
    letzter: Option<Instant>,
    offen: bool,
    wartet_auf_bindung: bool,
}
impl Plan {
    fn merke(&mut self, neu: bool, gebunden: bool) {
        self.offen |= neu || (gebunden && self.wartet_auf_bindung);
        self.wartet_auf_bindung = !gebunden && (neu || self.wartet_auf_bindung);
    }

    pub(super) fn pruefen(&mut self, d: &Dienst, daten: &Path, jetzt: Zeitpunkt, neu: bool) {
        let gebunden = crate::waechter::neuro::bindung().is_some();
        self.merke(neu, gebunden);
        if self.offen && faellig(self.letzter) && frei(d, daten) {
            self.offen = false;
            nach_vergleich(d, daten, jetzt, &mut self.letzter);
        }
    }
}

fn faellig(letzter: Option<Instant>) -> bool {
    letzter.is_none_or(|t| t.elapsed() >= ABSTAND)
}

fn nach_vergleich(d: &Dienst, daten: &Path, jetzt: Zeitpunkt, letzter: &mut Option<Instant>) {
    if !cfg!(windows) || crate::waechter::neuro::bindung().is_none() {
        return;
    }
    if !faellig(*letzter) || !frei(d, daten) {
        return;
    }
    let Some(tag) = jetzt.frankfurt_tag() else {
        return;
    };
    let Ok(Some(s)) = neuromodell::lernstand(daten, tag) else {
        melden(
            d,
            "Modellprogramm gebunden. Trainingsdaten nicht bestätigt.",
        );
        return;
    };
    if let Some(grund) = s.fehlt() {
        melden(d, grund);
        return;
    }
    let start = Instant::now();
    *letzter = Some(start);
    let ort = daten.join(format!(
        "neuro-vergleich-{}-{}",
        std::process::id(),
        jetzt.sekunden()
    ));
    if fs::create_dir(&ort).is_err() {
        melden(d, "Kein freier Arbeitsordner.");
        return;
    }
    let status = lauf(d, daten, &ort, &s, start);
    melden(
        d,
        status
            .as_deref()
            .unwrap_or("Modelllauf angehalten. Der letzte Bericht bleibt erhalten."),
    );
    if fs::remove_dir_all(&ort).is_err() {
        eprintln!("[NeuroSchlopf] Arbeitsordner konnte nicht entfernt werden.");
    }
}

fn lauf(
    d: &Dienst,
    daten: &Path,
    ort: &Path,
    s: &Lernstand,
    start: Instant,
) -> Result<String, String> {
    let erlaubt = || start.elapsed() < GRENZE && frei(d, daten);
    let pruefen = || erlaubt().then_some(()).ok_or("Unterbrochen");
    pruefen()?;
    melden(d, "Trainingsdaten werden geprüft.");
    let vorbereiten = || neuromodell::beobachtung(daten, s.von, s.train_bis, s.bis, Some(ort));
    let _ = vorbereiten()?;
    for (op, text) in [
        ("train", "1 von 2 · Modell lernt."),
        ("rank", "2 von 2 · Modell bewertet spätere Belege."),
    ] {
        pruefen()?;
        melden(d, text);
        crate::werkbank::modellschritt(ort, op, erlaubt)?;
    }
    pruefen()?;
    let bericht = vorbereiten()?;
    let sha = bericht
        .modellabdruck
        .as_deref()
        .ok_or("Modellstand fehlt")?;
    let kurz: String = sha.chars().take(12).collect();
    let cpu = messung(ort).unwrap_or_else(|| "CPU nicht gemessen".into());
    pruefen()?;
    bericht.speichere(daten)?;
    Ok(format!(
        "2 von 2 abgeschlossen · Geladener Modellstand {kurz} · {cpu} · Grenze 10 %"
    ))
}

// Ein fehlender Gruppenmesswert darf niemals als Auslastung null erscheinen.
fn messung(ort: &Path) -> Option<String> {
    let mut last = Vec::new();
    for op in ["train", "rank"] {
        let pfad = ort.join(format!("{op}-cpu.txt"));
        if fs::metadata(&pfad).ok()?.len() > 96 {
            return None;
        }
        let text = fs::read_to_string(pfad).ok()?;
        let (cpu, dauer) = text.trim().split_once('/')?;
        let cpu = cpu.parse::<u128>().ok()?;
        let dauer = dauer.parse::<u128>().ok()?;
        if cpu > dauer {
            return None;
        }
        let wert = cpu.checked_mul(10_000)?.checked_div(dauer)?;
        last.push(format!("{},{:02} %", wert / 100, wert % 100));
    }
    Some(format!(
        "CPU für Training und Ranglauf {}",
        last.join(" / ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aufgeschobener_lauf_bleibt_bis_zum_stundenabstand_offen() {
        let jetzt = Instant::now();
        assert!(faellig(None));
        assert!(!faellig(Some(jetzt)));
        assert!(faellig(jetzt.checked_sub(ABSTAND)));
    }

    #[test]
    fn keine_erfundene_cpu_bei_unvollstaendiger_messung() -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-cpu-{}", std::process::id()));
        fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let schreiben =
            |name: &str, wert: &str| fs::write(ort.join(name), wert).map_err(|e| e.to_string());
        schreiben("train-cpu.txt", "980/10000")?;
        assert!(messung(&ort).is_none());
        schreiben("rank-cpu.txt", "0/0")?;
        assert!(messung(&ort).is_none());
        schreiben("rank-cpu.txt", "120/10000")?;
        assert!(messung(&ort).is_some_and(|s| s.contains("9,80 % / 1,20 %")));
        fs::remove_dir_all(ort).map_err(|e| e.to_string())
    }

    #[test]
    fn beide_klassen_und_spaetere_prueffaelle_sind_pflicht() -> Result<(), String> {
        let tag = depot_kern::Datum::lies("2026-12-21").ok_or("Testdatum")?;
        let mut s = Lernstand {
            von: tag,
            train_bis: tag,
            bis: tag,
            mit_bezug: 0,
            ohne_bezug: 3,
            prueffaelle: 1,
            pruefurteile: 0,
        };
        assert!(s.fehlt().is_some_and(|x| x.contains("mit Belegbezug")));
        s.mit_bezug = 1;
        assert!(s.fehlt().is_none());
        s.ohne_bezug = 0;
        assert!(s.fehlt().is_some_and(|x| x.contains("ohne Belegbezug")));
        s.ohne_bezug = 1;
        s.prueffaelle = 0;
        assert!(s.fehlt().is_some_and(|x| x.contains("Handelstagen")));
        s.prueffaelle = 5888;
        assert!(s.fehlt().is_none());
        s.prueffaelle = 5889;
        assert!(s.fehlt().is_some_and(|x| x.contains("P7")));
        Ok(())
    }
    #[test]
    fn spaete_bindung_holt_nur_einen_offenen_vergleich_nach() {
        let mut plan = Plan::default();
        plan.merke(false, true);
        assert!(!plan.offen);
        plan.merke(true, false);
        plan.offen = false;
        plan.merke(false, false);
        assert!(!plan.offen);
        plan.merke(false, true);
        assert!(plan.offen);
        plan.offen = false;
        plan.merke(false, true);
        assert!(!plan.offen);
    }
}
