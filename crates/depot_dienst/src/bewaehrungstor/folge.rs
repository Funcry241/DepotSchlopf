//! Wiederanlauf aus vorab festgehaltenen Paaren, ohne historische Neuberechnung.
//! Der Aufrufer verwahrt den letzten bestätigten Abdruck getrennt von der Folge.
use super::{Abschluss, Phase, Prozess, SKALA, STOPP, Tor, Verfahren, Wechsel};
use depot_kern::{
    Cent, Datum,
    abdruck::{Sha256Abdruck, sha256_hex},
};

#[derive(Debug, Clone, Copy)]
pub struct Start {
    pub lauf: u32,
    /// Alle gleichzeitig geprüften Herausforderer des Verfahrens.
    pub varianten: u32,
    pub verfahren: Verfahren,
    pub versionen: (u32, u32),
    pub tag: Datum,
    pub kapital: Cent,
    /// Abdruck der festgelegten Verfahren, Varianten und ihrer Konfiguration.
    pub regeln: [u8; 32],
}

#[derive(Debug)]
pub struct Folge {
    tor: Tor,
    abdruck: String,
}

impl Folge {
    pub fn neu(start: Start) -> Option<Self> {
        if start.regeln == [0; 32] {
            return None;
        }
        let tor = Tor::start(
            start.verfahren,
            start.versionen,
            start.tag,
            start.kapital,
            start.lauf,
            start.varianten,
        )?;
        let mut hash = Sha256Abdruck::default();
        let kern = include_str!("../bewaehrungstor.rs").replace("\r\n", "\n");
        let art = match start.verfahren {
            Verfahren::Quellen => "S1",
            Verfahren::Urteil => "S2",
            Verfahren::Ausfuehrung => "S3",
            Verfahren::Lernteil => "S4",
        };
        hash.abschnitt(
            format!(
                "Papier-v2|{}|{art}|{}|{}|{}|{}|{}|{}|",
                sha256_hex(kern.as_bytes()),
                start.lauf,
                start.varianten,
                start.versionen.0,
                start.versionen.1,
                start.tag,
                start.kapital.0
            )
            .as_bytes(),
        );
        hash.abschnitt(&start.regeln);
        let abdruck = hash.abschliessen();
        Some(Self { tor, abdruck })
    }

    pub fn abdruck(&self) -> &str {
        &self.abdruck
    }

    pub fn buche(&mut self, tag: Abschluss) -> Result<Option<Wechsel>, &'static str> {
        let wechsel = self.tor.buche(tag)?;
        let rang = tag
            .rang
            .map_or_else(|| "-".to_owned(), |(alt, neu)| format!("{alt}:{neu}"));
        let beleg = wechsel.map(|w| w.journalzeile()).unwrap_or_default();
        self.abdruck = sha256_hex(
            format!(
                "{}|{}|{}|{}|{}|{rang}|{beleg}",
                self.abdruck, tag.tag, tag.alt.0, tag.neu.0, tag.faelle
            )
            .as_bytes(),
        );
        Ok(wechsel)
    }

    /// Kein erneutes Veröffentlichen alter Wechsel beim Wiederanlauf.
    pub fn fortsetzen(
        start: Start,
        belege: &[Abschluss],
        erwartet: &str,
    ) -> Result<Self, &'static str> {
        let mut folge = Self::neu(start).ok_or("Start ungültig")?;
        for &tag in belege {
            folge.buche(tag)?;
        }
        if folge.abdruck != erwartet {
            return Err("Regeln oder Tagesfolge geändert");
        }
        Ok(folge)
    }
}

// Anzeige außerhalb der für den Wiederanlauf gebundenen Regeldatei.
// Die vorhandene Tageszahl der jeweiligen Phase genügt.
const LN_20: i128 = 2_995_732_274;
impl Prozess {
    /// Nur Anzeige: Schritte ab Start, nach denen e bei gleichbleibendem Mittel und
    /// Streuung etwa 20 erreicht. Näherung E[ln(1+λx)] ≈ λμ − λ²E[x²]/2 mit
    /// demselben gekappten Einsatz wie oben. `None`: kein positives Wachstum.
    pub(crate) fn schritte_bis_stopp(&self, schritte: i128) -> Option<i128> {
        if schritte < 2 || self.quadrate == 0 {
            return None;
        }
        let mittel = self.summe.checked_div(schritte)?;
        let quadrat = self.quadrate.checked_div(schritte)?;
        let einsatz = self.einsatz()?;
        let wachstum = einsatz
            .checked_mul(mittel)?
            .checked_div(SKALA)?
            .checked_sub(
                einsatz
                    .checked_mul(einsatz)?
                    .checked_mul(quadrat)?
                    .checked_div(
                        SKALA
                            .checked_mul(SKALA)?
                            .checked_mul(SKALA)?
                            .checked_mul(2)?,
                    )?,
            )?;
        if wachstum <= 0 {
            return None;
        }
        LN_20
            .checked_add(wachstum)?
            .checked_sub(1)?
            .checked_div(wachstum)
    }
    pub(crate) fn reichweite(&self, schritte: i128) -> String {
        if self.e >= STOPP {
            return "e = 20 erreicht".into();
        }
        if schritte < 2 {
            return "e = 20 · zu wenige Tage".into();
        }
        match self.schritte_bis_stopp(schritte) {
            Some(t) if t > schritte && t <= 9999 => {
                format!("e = 20 bei gleichem Verlauf etwa an Tag {t}")
            }
            _ => "e = 20 bei gleichem Verlauf nicht in Sicht".into(),
        }
    }
}

impl Tor {
    /// Nur die Marke 20. Fallzahl, Rang und Zahl der Varianten gelten zusätzlich.
    pub fn reichweite(&self) -> String {
        if self.phase == Phase::Zurueck {
            return "Rückfall abgeschlossen".into();
        }
        let text = self.prozess.reichweite(i128::from(self.tage));
        if self.phase == Phase::Uebernommen {
            return format!("Rückfall · {text}");
        }
        if self.varianten > 1 {
            let marke = u64::from(self.varianten).saturating_mul(20);
            return format!("{text} · Übernahme frühestens bei e = {marke}");
        }
        text
    }
}

impl Folge {
    pub fn reichweite(&self) -> String {
        self.tor.reichweite()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neustart_bindet_regeln_und_tage() -> Result<(), String> {
        let start = Start {
            lauf: 1,
            varianten: 1,
            verfahren: Verfahren::Urteil,
            versionen: (1, 2),
            tag: Datum::neu(2026, 1, 5).ok_or("Tag")?,
            kapital: Cent(100),
            regeln: [1; 32],
        };
        let mut folge = Folge::neu(start).ok_or("Start")?;
        let eins = Abschluss {
            tag: Datum::neu(2026, 1, 6).ok_or("Tag")?,
            alt: Cent(100),
            neu: Cent(3900),
            faelle: 29,
            rang: None,
        };
        let zwei = Abschluss {
            tag: Datum::neu(2026, 1, 7).ok_or("Tag")?,
            faelle: 1,
            ..eins
        };
        assert_eq!(folge.buche(eins)?, None);
        let fest = folge.abdruck().to_owned();
        assert!(folge.buche(eins).is_err());
        assert_eq!(folge.abdruck(), fest);
        assert!(Folge::fortsetzen(start, &[], &fest).is_err());
        assert!(
            Folge::fortsetzen(
                Start {
                    regeln: [2; 32],
                    ..start
                },
                &[eins],
                &fest
            )
            .is_err()
        );
        assert!(Folge::fortsetzen(start, &[Abschluss { faelle: 30, ..eins }], &fest).is_err());
        for anders in [
            Start { lauf: 2, ..start },
            Start {
                varianten: 2,
                ..start
            },
        ] {
            assert!(Folge::fortsetzen(anders, &[eins], &fest).is_err());
        }
        let mut neu = Folge::fortsetzen(start, &[eins], &fest)?;
        let wechsel = neu.buche(zwei)?;
        assert!(wechsel.is_some());
        assert_eq!(folge.buche(zwei)?, wechsel);
        assert_eq!(folge.abdruck(), neu.abdruck());
        Ok(())
    }
}
