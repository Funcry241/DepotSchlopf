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
    ausfaelle: std::collections::VecDeque<bool>,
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
        Some(Self {
            tor,
            abdruck,
            ausfaelle: std::collections::VecDeque::new(),
        })
    }

    pub fn abdruck(&self) -> &str {
        &self.abdruck
    }

    pub fn buche(&mut self, tag: Abschluss) -> Result<Option<Wechsel>, &'static str> {
        let wechsel = self.tor.buche(tag)?;
        self.merke(false);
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

    fn merke(&mut self, ausfall: bool) {
        if self.tor.verfahren == Verfahren::Lernteil {
            self.ausfaelle.push_back(ausfall);
            if self.ausfaelle.len() >= 60 {
                self.ausfaelle.pop_front();
            }
        }
    }

    pub(crate) fn ausfall_erlaubt(&self) -> Result<(), &'static str> {
        if self.ausfaelle.iter().rev().take_while(|x| **x).count() >= 2
            || self.ausfaelle.iter().filter(|x| **x).count() >= 5
        {
            return Err(
                "S4-Störung · mehr als zwei Ausfälle in Folge oder fünf in 60 Handelstagen",
            );
        }
        Ok(())
    }

    /// Die Ausfallrendite zählt nur für den Rückfallschutz. Der erste
    /// Gegenbeleg bleibt bis zum nächsten zulässigen regulären Tag vorgemerkt.
    pub(crate) fn ausfall(&mut self, a: Abschluss, quelle: &str) -> Result<(), &'static str> {
        self.ausfall_erlaubt()?;
        let t = &mut self.tor;
        if t.verfahren != Verfahren::Lernteil
            || a.faelle != 0
            || a.rang.is_some()
            || !depot_kern::Boerse::Xetra.handelstag(a.tag)
            || depot_kern::Boerse::Xetra.bezugstag(a.tag) != Some(t.stand.0)
            || a.alt.0 <= 0
            || a.neu.0 <= 0
            || t.phase == Phase::Zurueck
        {
            return Err("Ungültiger S4-Ausfall");
        }
        if t.phase == Phase::Uebernommen && t.rueckfall.is_none() {
            let alt = i128::from(a.alt.0)
                .checked_mul(i128::from(t.stand.2.0))
                .ok_or("Rückfallgrenze")?;
            let neu = i128::from(a.neu.0)
                .checked_mul(i128::from(t.stand.1.0))
                .ok_or("Rückfallgrenze")?;
            let mut prozess = t.prozess.clone();
            prozess
                .fortsetzen(alt, neu)
                .ok_or("S4-Rückfall nicht prüfbar")?;
            if prozess.e >= STOPP {
                t.rueckfall = Some(Wechsel {
                    tag: a.tag,
                    verfahren: t.verfahren,
                    lauf: t.lauf,
                    varianten: t.varianten,
                    vorher: t.versionen.1,
                    nachher: t.versionen.0,
                    e_nano: prozess.e,
                    faelle: t.faelle,
                    phase: Phase::Zurueck,
                });
            }
            t.prozess = prozess;
        }
        t.stand = (a.tag, a.alt, a.neu);
        self.merke(true);
        self.abdruck = sha256_hex(
            format!(
                "{}|S4-Ausfall-v1|{}|{}|{}|{quelle}",
                self.abdruck, a.tag, a.alt.0, a.neu.0
            )
            .as_bytes(),
        );
        Ok(())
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

#[test]
fn ausfall_ohne_positive_evidenz_mit_rueckfallschutz() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    let mut folge = Folge::neu(Start {
        lauf: 1,
        varianten: 2,
        verfahren: Verfahren::Lernteil,
        versionen: (1, 2),
        tag,
        kapital: Cent(100),
        regeln: [1; 32],
    })
    .ok_or("Start")?;
    let ausfall = Abschluss {
        tag: tag.plus_tage(1).ok_or("Tag")?,
        alt: Cent(100),
        neu: Cent(10000),
        faelle: 0,
        rang: None,
    };
    folge.tor.faelle = 60;
    let vorher = folge.abdruck().to_owned();
    assert!(
        folge
            .ausfall(
                Abschluss {
                    faelle: 1,
                    ..ausfall
                },
                "x"
            )
            .is_err()
    );
    assert_eq!(folge.abdruck(), vorher);
    folge.ausfall(ausfall, "x")?;
    assert_ne!(folge.abdruck(), vorher);
    assert_eq!(
        (
            folge.tor.tage,
            folge.tor.faelle,
            folge.tor.prozess.e,
            folge.tor.prozess.summe,
            folge.tor.prozess.quadrate
        ),
        (0, 60, SKALA, 0, 0)
    );
    assert_eq!(folge.tor.phase, Phase::Schatten);
    assert!(folge.ausfall(ausfall, "x").is_err());
    // Ein unveränderter Folgetag darf keinen aufgestauten Gewinn verbuchen.
    let normal = Abschluss {
        tag: tag.plus_tage(2).ok_or("Tag")?,
        faelle: 1,
        ..ausfall
    };
    assert_eq!(folge.buche(normal)?, None);
    assert_eq!(folge.tor.prozess.e, SKALA);
    folge.tor.phase = Phase::Uebernommen;
    folge.tor.tage = 9;
    let verlust = Abschluss {
        tag: tag.plus_tage(3).ok_or("Tag")?,
        neu: Cent(100),
        ..ausfall
    };
    folge.ausfall(verlust, "y")?;
    assert_eq!(folge.tor.tage, 9);
    assert!(folge.tor.rueckfall.is_some());
    let frist = Abschluss {
        tag: tag.plus_tage(4).ok_or("Tag")?,
        ..verlust
    };
    assert_eq!(folge.buche(frist)?.ok_or("Rückfall")?.phase, Phase::Zurueck);
    Ok(())
}

#[test]
fn ausfallgrenzen_zaehlen_handelstage() -> Result<(), String> {
    for fehler in [3, 60, 61] {
        let mut tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
        let mut folge = Folge::neu(Start {
            lauf: 1,
            varianten: 2,
            verfahren: Verfahren::Lernteil,
            versionen: (1, 2),
            tag,
            kapital: Cent(100),
            regeln: [1; 32],
        })
        .ok_or("Start")?;
        for nr in 1..=fehler {
            loop {
                tag = tag.plus_tage(1).ok_or("Tag")?;
                if depot_kern::Boerse::Xetra.handelstag(tag) {
                    break;
                }
            }
            let a = Abschluss {
                tag,
                alt: Cent(100),
                neu: Cent(100),
                faelle: 0,
                rang: None,
            };
            if nr == fehler {
                let vorher = folge.abdruck().to_owned();
                let ergebnis = folge.ausfall(a, "Ende");
                if fehler == 61 {
                    ergebnis?;
                } else {
                    assert!(ergebnis.is_err_and(|e| e.contains("Störung")));
                    assert_eq!(folge.abdruck(), vorher);
                }
            } else if fehler == 3 || matches!(nr, 1 | 3 | 5 | 7 | 9) {
                folge.ausfall(a, "Test")?;
            } else {
                folge.buche(a)?;
            }
        }
    }
    Ok(())
}
