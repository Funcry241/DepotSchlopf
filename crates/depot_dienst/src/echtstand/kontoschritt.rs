//! Nur die Anzeige. Eine laufende Prüfung ist keine Aufgabe für den Nutzer.
use super::{Belege, Dienstlauf, Journalstand, Kontoart, Zeitplan, Zeitpunkt};
use depot_journal::bereich::GatewayKontoart;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kontoschritt {
    Keine,
    Anmelden { automatisch: bool },
    Portal,
    Einschalten,
    Abgleichen,
}

impl Belege {
    pub(super) fn kontoschritt(&self) -> Kontoschritt {
        use Kontoschritt::{Abgleichen, Anmelden, Einschalten, Keine, Portal};
        if self.fehler
            || self.gateway.lesen == Some(false)
            || self.gateway.halt
            || matches!(self.journal, Journalstand::Offen | Journalstand::Ungeklaert)
            || matches!(
                self.lauf,
                Dienstlauf::Liest | Dienstlauf::Vorgemerkt | Dienstlauf::Update
            )
        {
            return Keine;
        }
        let neu = self.journal == Journalstand::Fehlt;
        let automatisch = neu && self.plan == Zeitplan::An && self.gateway.lesen.is_none();
        match self.gateway.art {
            Kontoart::Unbestaetigt => Portal,
            Kontoart::Fehlt => Anmelden { automatisch },
            Kontoart::Cash if automatisch => Einschalten,
            Kontoart::Cash
                if neu && self.gateway.lesen == Some(true) && self.plan == Zeitplan::An =>
            {
                Abgleichen
            }
            Kontoart::Cash => Keine,
        }
    }
}

/// Ein Versuch ohne Ergebnis ist kein Kontaktbeleg. Bei einem jüngeren
/// Fehlversuch darf auch der vorige Erfolg nicht mehr grün leuchten.
pub(crate) fn letzter_kontakt(
    identitaet: Option<Zeitpunkt>,
    art: Option<&GatewayKontoart>,
) -> Option<Zeitpunkt> {
    match art {
        Some(a) if a.rohwert.is_some() => identitaet.max(Some(a.zeit)),
        Some(a) => identitaet.filter(|t| *t > a.zeit),
        None => identitaet,
    }
}
