//! S3: Prospektive Xetra-Kaufprobe. Keine Order und keine Änderung von KI-Vorgaben.
//! Die ausführbaren Brief- und Geldkurse enthalten den Spread bereits.
use depot_kern::{Boerse, Cent, Zeitpunkt};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ZeitpunktVerkauf {
    Schluss,
    Morgen,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Variante {
    pub abstand_bp: i64,
    pub frist: u8,
    pub verkauf: ZeitpunktVerkauf,
}

#[derive(Clone, Copy, Debug)]
pub struct Kaufprobe {
    start: Zeitpunkt,
    bezug: Cent,
    stueck: i64,
    ki: Cent,
}

#[derive(Clone, Copy, Debug)]
pub struct Ausstieg {
    pub zeit: Zeitpunkt,
    pub geld: Cent,
    pub gebuehr: Cent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ausgang {
    pub limit: Cent,
    pub gefuellt: bool,
    pub netto: Cent,
    /// Entgangenes Ergebnis nach Handelskosten, auch negativ bei vermiedenem Verlust.
    /// Im Paarvergleich nur die Nettowerte verwenden, nie doppelt abziehen.
    pub verpasst: Cent,
}

impl Kaufprobe {
    pub fn neu(start: Zeitpunkt, bezug: Cent, stueck: u64, ki: Cent) -> Option<Self> {
        if bezug.0 <= 0 || stueck == 0 || ki.0 < 0 {
            return None;
        }
        Some(Self {
            start,
            bezug,
            stueck: i64::try_from(stueck).ok()?,
            ki,
        })
    }

    /// Gleicher erster ausführbarer Brief für alle Limits. Nur vollständige
    /// Proben mit allen acht Ausstiegen zulassen. Fehlende Kurse sind kein Verfall.
    pub fn auswerten(
        &self,
        zeit: Zeitpunkt,
        brief: Cent,
        kaufgebuehr: Cent,
        ausstiege: &BTreeMap<(u8, ZeitpunktVerkauf), Ausstieg>,
    ) -> Option<BTreeMap<Variante, Ausgang>> {
        if zeit <= self.start || brief.0 <= 0 || kaufgebuehr.0 < 0 {
            return None;
        }
        let mut ergebnisse = BTreeMap::new();
        let kauf = zeit.frankfurt_tag()?;
        if !Boerse::Xetra.handelstag(kauf)
            || zeit < Zeitpunkt::frankfurt(kauf, 9, 0, 0)?
            || zeit > Boerse::Xetra.schluss(kauf)?
            || ausstiege.len() != 8
        {
            return None;
        }
        let mut zuletzt = zeit;
        for frist in [3, 5, 10, 20] {
            for verkauf in [ZeitpunktVerkauf::Schluss, ZeitpunktVerkauf::Morgen] {
                let aus = ausstiege.get(&(frist, verkauf))?;
                if aus.zeit <= zuletzt || aus.geld.0 <= 0 || aus.gebuehr.0 < 0 {
                    return None;
                }
                let mut tag = aus.zeit.frankfurt_tag()?;
                if !Boerse::Xetra.handelstag(tag) {
                    return None;
                }
                // Ein beliebiger Tageskurs darf nicht als Morgen- oder Schlusskurs gelten.
                match verkauf {
                    ZeitpunktVerkauf::Morgen => {
                        let beginn = Zeitpunkt::frankfurt(tag, 9, 0, 0)?;
                        let mittag = Zeitpunkt::frankfurt(tag, 12, 0, 0)?;
                        if !(beginn..mittag).contains(&aus.zeit) {
                            return None;
                        }
                        tag = Boerse::Xetra.bezugstag(tag)?;
                    }
                    ZeitpunktVerkauf::Schluss if aus.zeit != Boerse::Xetra.schluss(tag)? => {
                        return None;
                    }
                    ZeitpunktVerkauf::Schluss => {}
                }
                for _ in 0..frist {
                    tag = Boerse::Xetra.bezugstag(tag)?;
                }
                if tag != kauf {
                    return None;
                }
                zuletzt = aus.zeit;
                let ertrag = Cent(aus.geld.checked_sub(brief)?.0.checked_mul(self.stueck)?)
                    .checked_sub(kaufgebuehr)?
                    .checked_sub(aus.gebuehr)?;
                for abstand_bp in [50, 100, 150, 200, 300] {
                    let limit = self
                        .bezug
                        .checked_add(self.bezug.anteil_bp_ab(abstand_bp)?)?;
                    let gefuellt = brief <= limit;
                    let netto = if gefuellt { ertrag } else { Cent::NULL }.checked_sub(self.ki)?;
                    let verpasst = if gefuellt { Cent::NULL } else { ertrag };
                    ergebnisse.insert(
                        Variante {
                            abstand_bp,
                            frist,
                            verkauf,
                        },
                        Ausgang {
                            limit,
                            gefuellt,
                            netto,
                            verpasst,
                        },
                    );
                }
            }
        }
        Some(ergebnisse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raster_kostet_auch_bei_verfall_und_verlangt_alle_kurse() -> Result<(), String> {
        let start = Zeitpunkt::lies("2026-03-02T10:00:00Z").ok_or("Start")?;
        let zeit = Zeitpunkt::lies("2026-03-02T10:01:00Z").ok_or("Brief")?;
        let probe = Kaufprobe::neu(start, Cent(10000), 2, Cent(3)).ok_or("Probe")?;
        let mut aus = BTreeMap::new();
        for (frist, tag) in [(3, 5_u8), (5, 9), (10, 16), (20, 30)] {
            for (art, t) in [
                (ZeitpunktVerkauf::Schluss, tag),
                (ZeitpunktVerkauf::Morgen, tag.saturating_add(1)),
            ] {
                let datum = depot_kern::Datum::neu(2026, 3, t).ok_or("Tag")?;
                aus.insert(
                    (frist, art),
                    Ausstieg {
                        zeit: match art {
                            ZeitpunktVerkauf::Schluss => Boerse::Xetra.schluss(datum),
                            ZeitpunktVerkauf::Morgen => Zeitpunkt::frankfurt(datum, 9, 0, 0),
                        }
                        .ok_or("Zeit")?,
                        geld: Cent(10200),
                        gebuehr: Cent(5),
                    },
                );
            }
        }
        let reihe = probe
            .auswerten(zeit, Cent(10100), Cent(4), &aus)
            .ok_or("Reihe")?;
        assert_eq!(reihe.len(), 40);
        assert_eq!(reihe.values().filter(|x| x.gefuellt).count(), 32);
        for (v, x) in reihe {
            assert!(x.limit <= Cent(10300));
            assert_eq!(
                (x.netto, x.verpasst),
                if v.abstand_bp == 50 {
                    (Cent(-3), Cent(191))
                } else {
                    (Cent(188), Cent::NULL)
                }
            );
        }
        for art in [ZeitpunktVerkauf::Morgen, ZeitpunktVerkauf::Schluss] {
            let mut falsch = aus.clone();
            let zeile = falsch.get_mut(&(3, art)).ok_or("Ausstieg")?;
            zeile.zeit = Zeitpunkt::frankfurt(zeile.zeit.frankfurt_tag().ok_or("Tag")?, 12, 0, 0)
                .ok_or("Mittag")?;
            assert!(
                probe
                    .auswerten(zeit, Cent(10100), Cent(4), &falsch)
                    .is_none()
            );
        }
        let nacht = Zeitpunkt::lies("2026-03-02T22:00:00Z").ok_or("Nacht")?;
        assert!(probe.auswerten(nacht, Cent(10100), Cent(4), &aus).is_none());
        aus.pop_last();
        assert!(probe.auswerten(zeit, Cent(10100), Cent(4), &aus).is_none());
        Ok(())
    }
}
