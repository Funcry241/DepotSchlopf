//! Nur bestätigte TENTAKEL-Läufe dürfen den regulären Startabstand verkürzen.
use std::time::{Duration, Instant};

pub(super) const KURZ: Duration = Duration::from_secs(20);

// Ein Kaltstart darf ein zügiges Modell nicht auf Einzelbelege zurückwerfen.
// Ein unplausibler Wert oder eine kurze Restzeit erlaubt kein schnelleres Wachstum.
pub(super) fn warmzeit(gesamt: Duration, laden: Duration) -> Duration {
    if gesamt < Duration::from_secs(45) || laden >= gesamt {
        return gesamt;
    }
    gesamt.saturating_sub(laden).max(Duration::from_secs(16))
}

// Die beiden letzten erfolgreich gespeicherten Pakete müssen mit Reserve
// in das kurze Fenster passen. Ein Fehler oder Modellwechsel löscht die Probe.
#[derive(Default)]
pub(super) struct Folge {
    warm: Option<(usize, usize, Duration, Instant)>,
    vorher: Option<(usize, usize)>,
    grenze: Option<(usize, usize, Instant)>,
}

impl Folge {
    // Für GPU-Fenster immer die volle Dauer einschließlich Ladezeit ansetzen.
    pub fn paket(&mut self, n: usize, bytes: usize, dauer: Duration, bisher: usize) {
        if bisher > 0 {
            self.merken(n, bytes, dauer);
        }
        self.bestaetigt(n, bytes, dauer);
    }

    // Auch ein langsameres Paket kann noch eine kleine Folge erlauben.
    // Nur unmittelbar nach einer bestätigten Antwort mit geladenem Modell.
    pub fn bestaetigt(&mut self, n: usize, bytes: usize, dauer: Duration) {
        self.warm = Some((n, bytes, dauer, Instant::now()));
    }

    pub fn restpaket(&self, laufzeit: Duration) -> Option<(usize, usize)> {
        let (n, bytes, dauer, seit) = self.warm?;
        let bedarf = dauer
            .saturating_add(dauer.checked_div(2)?)
            .max(Duration::from_secs(30));
        (seit.elapsed() < Duration::from_secs(5)
            && laufzeit
                .saturating_add(bedarf)
                .saturating_add(Duration::from_secs(5))
                < super::auftrag::FRIST)
            .then_some(((n / 2).clamp(1, 3), bytes))
    }

    pub fn merken(&mut self, n: usize, bytes: usize, dauer: Duration) {
        if dauer > Duration::from_secs(12) {
            self.grenze = None;
            self.vorher = None;
            return;
        }
        self.grenze = self
            .vorher
            .replace((n, bytes))
            .map(|(alt, laenge)| (n.min(alt).min(3), bytes.min(laenge), Instant::now()));
    }

    pub fn kurz(&self, laufzeit: Duration) -> Option<(usize, usize)> {
        let (n, bytes, seit) = self.grenze?;
        (seit.elapsed() < Duration::from_secs(5)
            && laufzeit.saturating_add(KURZ) < super::auftrag::FRIST)
            .then_some((n, bytes))
    }
}

// Abstand ab Start, mindestens fünf Minuten Ruhe nach Abschluss.
// Eine längere vom Dienst gemeldete Budgetpause hat Vorrang.
pub(super) fn abstand(
    grund: &str,
    gespeichert: usize,
    reserve: u64,
    dauer: Duration,
    pause: Duration,
    vorher_leer: bool,
) -> Option<i64> {
    // Ein unplausibler Dienstwert darf keine dauerhafte Sperre schreiben.
    if pause > Duration::from_secs(780) {
        return None;
    }
    let minuten: i64 = match (grund, reserve) {
        ("zeitfenster", 20..) if gespeichert == 0 && !vorher_leer => 15,
        ("vorrang" | "gpubudget", 15..) => 10,
        ("fertig" | "zeitfenster" | "grenze", 20..) if gespeichert > 0 => 10,
        ("fertig" | "zeitfenster" | "grenze", 15..) if gespeichert > 0 => 15,
        _ => return None,
    };
    let ruhe = pause.max(Duration::from_secs(300));
    let bis = dauer.saturating_add(ruhe).as_millis().div_ceil(1000);
    Some(minuten.saturating_mul(60).max(i64::try_from(bis).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nur_zwei_schnelle_warme_pakete_mit_restzeit() -> Result<(), &'static str> {
        let s = Duration::from_secs;
        let mut f = Folge::default();
        assert_eq!(f.kurz(s(130)), None);
        f.merken(10, 2500, s(12));
        assert_eq!(f.kurz(s(130)), None);
        f.merken(6, 3000, s(10));
        assert_eq!(f.kurz(s(199)), Some((3, 2500)));
        assert_eq!(f.kurz(s(200)), None);
        f.merken(1, 200, s(13));
        assert_eq!(f.kurz(s(145)), None);
        f.merken(1, 100, s(1));
        assert_eq!(f.kurz(s(150)), None);
        f.merken(5, 2000, s(8));
        assert_eq!(f.kurz(s(160)), Some((1, 100)));
        f.grenze = Some((1, 100, Instant::now().checked_sub(s(6)).ok_or("Zeit")?));
        assert_eq!(f.kurz(s(170)), None);
        Ok(())
    }

    #[test]
    fn startabstand_nach_spitze_und_abschluss() {
        let s = Duration::from_secs;
        let takt = |grund, n, reserve| abstand(grund, n, reserve, s(170), s(0), false);
        assert_eq!(takt("zeitfenster", 5, 20), Some(600));
        assert_eq!(takt("grenze", 5, 19), Some(900));
        assert_eq!(takt("zeitfenster", 5, 15), Some(900));
        assert_eq!(takt("zeitfenster", 5, 14), None);
        assert_eq!(takt("zeitfenster", 0, 30), Some(900));
        assert_eq!(takt("zeitfenster", 0, 19), None);
        assert_eq!(abstand("zeitfenster", 0, 30, s(170), s(0), true), None);
        assert_eq!(takt("vorrang", 0, 15), Some(600));
        assert_eq!(
            abstand("gpubudget", 0, 25, s(90), Duration::MAX, false),
            None
        );
        assert_eq!(
            abstand(
                "gpubudget",
                0,
                25,
                s(120),
                Duration::from_millis(560_001),
                false
            ),
            Some(681)
        );
        assert_eq!(abstand("vorrang", 0, 25, s(500), s(0), false), Some(800));
        for grund in [
            "abbau",
            "abbruch",
            "tentakel",
            "gpuwechsel",
            "temperatur",
            "kuehlpause",
            "gpufrist",
            "gpuvorrang",
            "ablage",
        ] {
            assert_eq!(takt(grund, 20, 30), None, "{grund}");
        }
    }
}
