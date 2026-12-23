//! Rein lesende Auswertung prospektiver Papierpaare je Variante.
//! Ein Lauf endet nach Rückfall. Neue Regeln brauchen einen neuen Lauf.
//! Keine Verbindung zu Orderversand oder Einstellungen.
pub mod ausschaltplan;
pub mod folge;
use depot_kern::{Boerse, Cent, Datum};
use std::collections::VecDeque;

pub(crate) const SKALA: i128 = 1_000_000_000;
pub(crate) const STOPP: i128 = 20 * SKALA;

#[derive(Clone, Debug)]
pub(crate) struct Prozess {
    pub(crate) e: i128,
    summe: i128,
    quadrate: i128,
    schritte: i128,
}

impl Default for Prozess {
    fn default() -> Self {
        Self {
            e: SKALA,
            summe: 0,
            quadrate: 0,
            schritte: 0,
        }
    }
}

/// ln(20) in Milliardsteln.
const LN_20: i128 = 2_995_732_274;

impl Prozess {
    // Nur Informationen bis t-1. Keine Kappung der eingetretenen Rendite.
    pub(crate) fn einsatz(&self) -> Option<i128> {
        if self.quadrate == 0 {
            return Some(SKALA / 2);
        }
        Some(
            // x liegt in Nanoteilen vor, x² in deren Quadrat. Erst bei
            // λ = Summe(x) / Summe(x²) auf die Ausgabeskala zurückrechnen.
            self.summe
                .checked_mul(SKALA)?
                .checked_mul(SKALA)?
                .checked_div(self.quadrate)?
                .clamp(0, SKALA),
        )
    }

    pub(crate) fn fortsetzen(&mut self, zaehler: i128, nenner: i128) -> Option<()> {
        if zaehler <= 0 || nenner <= 0 {
            return None;
        }
        let einsatz = self.einsatz()?;
        let x = zaehler
            .checked_mul(SKALA)?
            .checked_div(nenner)?
            .checked_sub(SKALA)?;
        // Auch bei negativen x nach unten runden, damit Rundung die Evidenz nicht erhöht.
        let faktor = SKALA.checked_add(einsatz.checked_mul(x)?.checked_div_euclid(SKALA)?)?;
        self.e = self.e.checked_mul(faktor)?.checked_div(SKALA)?;
        self.summe = self.summe.checked_add(x)?;
        self.quadrate = self.quadrate.checked_add(x.checked_mul(x)?)?;
        self.schritte = self.schritte.checked_add(1)?;
        Some(())
    }

    /// Nur Anzeige: Schritte ab Start, nach denen e bei gleichbleibendem Mittel und
    /// Streuung etwa 20 erreicht. Näherung E[ln(1+λx)] ≈ λμ − λ²E[x²]/2 mit
    /// demselben gekappten Einsatz wie oben. `None`: kein positives Wachstum.
    pub(crate) fn schritte_bis_stopp(&self) -> Option<i128> {
        if self.schritte < 2 || self.quadrate == 0 {
            return None;
        }
        let mittel = self.summe.checked_div(self.schritte)?;
        let quadrat = self.quadrate.checked_div(self.schritte)?;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verfahren {
    Quellen,
    Urteil,
    Ausfuehrung,
    Lernteil,
}

/// Kapitalstände nach Spread, Gebühren, KI-Kosten und verpassten Füllungen.
/// Pro Xetra-Tag ein gemeinsamer Abschluss, auch an Tagen ohne neue Fälle.
#[derive(Debug, Clone, Copy)]
pub struct Abschluss {
    pub tag: Datum,
    pub alt: Cent,
    pub neu: Cent,
    pub faelle: u32,
    /// Mittlere nDCG@3 in Millionsteln (alt, neu), nur S1 an Auflösungstagen.
    pub rang: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Schatten,
    Uebernommen,
    Zurueck,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wechsel {
    pub lauf: u32,
    pub varianten: u32,
    pub tag: Datum,
    pub verfahren: Verfahren,
    pub vorher: u32,
    pub nachher: u32,
    pub e_nano: i128,
    pub faelle: u64,
    pub phase: Phase,
}

impl Wechsel {
    pub fn journalzeile(&self) -> String {
        format!(
            "{} · {:?} · {:?} · {} → {} · e {}.{:09} · {} Fälle · Lauf {} · K {}",
            self.tag,
            self.verfahren,
            self.phase,
            self.vorher,
            self.nachher,
            self.e_nano / SKALA,
            self.e_nano % SKALA,
            self.faelle,
            self.lauf,
            self.varianten
        )
    }
}

#[derive(Debug, Clone)]
pub struct Tor {
    lauf: u32,
    varianten: u32,
    verfahren: Verfahren,
    versionen: (u32, u32),
    phase: Phase,
    stand: (Datum, Cent, Cent),
    prozess: Prozess,
    tage: u32,
    faelle: u64,
    rang: VecDeque<(u32, i64)>,
    rueckfall: Option<Wechsel>,
}

impl Tor {
    pub fn start(
        verfahren: Verfahren,
        versionen: (u32, u32),
        tag: Datum,
        kapital: Cent,
        lauf: u32,
        varianten: u32,
    ) -> Option<Self> {
        if lauf == 0
            || varianten == 0
            || kapital.0 <= 0
            || versionen.0 == versionen.1
            || !Boerse::Xetra.handelstag(tag)
        {
            return None;
        }
        Some(Self {
            verfahren,
            versionen,
            lauf,
            varianten,
            phase: Phase::Schatten,
            stand: (tag, kapital, kapital),
            prozess: Prozess::default(),
            tage: 0,
            faelle: 0,
            rang: VecDeque::new(),
            rueckfall: None,
        })
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Bei einer Lücke oder einem Rechenfehler bleibt der letzte Stand erhalten.
    pub fn buche(&mut self, a: Abschluss) -> Result<Option<Wechsel>, &'static str> {
        if self.phase == Phase::Zurueck
            || !Boerse::Xetra.handelstag(a.tag)
            || Boerse::Xetra.bezugstag(a.tag) != Some(self.stand.0)
            || a.alt.0 <= 0
            || a.neu.0 <= 0
        {
            return Err("Abschluss nicht fortlaufend oder ungültig");
        }
        let mut kopie = self.clone();
        let mut ergebnis = None;
        kopie
            .schritt(a, &mut ergebnis)
            .ok_or("Ungültige Fallzahl, Rangdaten oder Rechengrenze")?;
        *self = kopie;
        Ok(ergebnis)
    }

    fn zaehle(&mut self, a: Abschluss) -> Option<bool> {
        self.faelle = self.faelle.checked_add(u64::from(a.faelle))?;
        if self.verfahren != Verfahren::Quellen && a.rang.is_some() {
            return None;
        }
        match self.verfahren {
            Verfahren::Quellen => {
                match (a.faelle, a.rang) {
                    (0, None) => {}
                    (1.., Some((alt @ 0..=1_000_000, neu @ 0..=1_000_000))) => {
                        self.rang
                            .push_back((a.faelle, i64::from(neu).checked_sub(i64::from(alt))?));
                        if self.rang.len() > 60 {
                            self.faelle = self
                                .faelle
                                .checked_sub(u64::from(self.rang.pop_front()?.0))?;
                        }
                    }
                    _ => return None,
                }
                Some(
                    // Jeder Auflösungstag zählt einmal, damit meldungsreiche Tage
                    // die Rangqualität nicht dominieren. Fallzahl separat prüfen.
                    self.rang.len() == 60
                        && self.faelle >= 200
                        && self.rang.iter().map(|p| p.1).sum::<i64>() > 0,
                )
            }
            Verfahren::Urteil => Some(self.faelle >= 30),
            Verfahren::Ausfuehrung => Some(self.faelle >= 40),
            Verfahren::Lernteil if a.faelle <= 1 => Some(self.faelle >= 60),
            Verfahren::Lernteil => None,
        }
    }

    fn schritt(&mut self, a: Abschluss, wechsel_aus: &mut Option<Wechsel>) -> Option<()> {
        let genug = self.zaehle(a)?;
        self.tage = self.tage.checked_add(1)?;
        let neu = i128::from(a.neu.0).checked_mul(i128::from(self.stand.1.0))?;
        let alt = i128::from(a.alt.0).checked_mul(i128::from(self.stand.2.0))?;
        self.stand = (a.tag, a.alt, a.neu);
        let (vorher, nachher) = self.versionen;
        if self.phase == Phase::Schatten {
            self.prozess.fortsetzen(neu, alt)?;
            // K vorab festgelegte Alternativen teilen sich die Übernahmeschwelle.
            if genug && self.prozess.e >= STOPP.checked_mul(i128::from(self.varianten))? {
                self.phase = Phase::Uebernommen;
                let wechsel = Wechsel {
                    tag: a.tag,
                    verfahren: self.verfahren,
                    lauf: self.lauf,
                    varianten: self.varianten,
                    vorher,
                    nachher,
                    e_nano: self.prozess.e,
                    faelle: self.faelle,
                    phase: self.phase,
                };
                self.prozess = Prozess::default();
                self.tage = 0;
                self.faelle = 0;
                self.rang.clear();
                *wechsel_aus = Some(wechsel);
                return Some(());
            }
        } else {
            // Ersten Nachweis während der Sperrfrist festhalten.
            if self.rueckfall.is_none() {
                self.prozess.fortsetzen(alt, neu)?;
                if self.prozess.e >= STOPP {
                    self.rueckfall = Some(Wechsel {
                        tag: a.tag,
                        verfahren: self.verfahren,
                        lauf: self.lauf,
                        varianten: self.varianten,
                        vorher: nachher,
                        nachher: vorher,
                        e_nano: self.prozess.e,
                        faelle: self.faelle,
                        phase: Phase::Zurueck,
                    });
                }
            }
            if self.tage >= 10
                && let Some(mut w) = self.rueckfall.take()
            {
                w.tag = a.tag;
                self.phase = Phase::Zurueck;
                *wechsel_aus = Some(w);
                return Some(());
            }
        }
        Some(())
    }
}

impl Abschluss {
    /// Übernimmt (Anzahl, alt, neu) aus Rangpaar::auswerten mit |z| als Relevanz.
    pub fn quellen(
        tag: Datum,
        alt: Cent,
        neu: Cent,
        (faelle, a, b): (u32, u32, u32),
    ) -> Option<Self> {
        if faelle == 0 || a > 1_000_000 || b > 1_000_000 {
            return None;
        }
        Some(Self {
            tag,
            alt,
            neu,
            faelle,
            rang: Some((a, b)),
        })
    }
}

#[cfg(test)]
mod tests;
