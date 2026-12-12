//! Dauerhafte Absicht für einen einzelnen Echtgeldauftrag. Aus einem gelesenen
//! Beleg folgt nur die Referenz für den Abgleich.

use depot_kern::{Zeitpunkt, abdruck::sha256_hex};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versandabsicht {
    nr: u64,
    zeit: Zeitpunkt,
    frist: Zeitpunkt,
    referenz: String,
}

impl Versandabsicht {
    pub(crate) fn neu(konto: &str, nr: u64, zeit: Zeitpunkt, frist: Zeitpunkt) -> Option<Self> {
        if !crate::bereich::echtkonto_gueltig(konto) || nr == 0 || frist <= zeit {
            return None;
        }
        let abdruck = sha256_hex(format!("echt-versand-v1\n{konto}\n{nr}\n{zeit}\n").as_bytes());
        Some(Self {
            nr,
            zeit,
            frist,
            referenz: format!("e1-{}", abdruck.get(..24)?),
        })
    }

    pub fn nr(&self) -> u64 {
        self.nr
    }

    pub fn zeit(&self) -> Zeitpunkt {
        self.zeit
    }

    pub fn frist(&self) -> Zeitpunkt {
        self.frist
    }

    pub fn referenz(&self) -> &str {
        &self.referenz
    }

    pub(crate) fn text(&self, konto: &str, auftrag: &str) -> String {
        format!(
            "{konto};{};{};{};{};{auftrag}",
            self.nr, self.zeit, self.frist, self.referenz
        )
    }

    pub(crate) fn lesen(text: &str) -> Option<(Self, &str)> {
        let mut felder = text.splitn(6, ';');
        let konto = felder.next()?;
        let nr = felder.next()?.parse().ok()?;
        let zeit = Zeitpunkt::lies(felder.next()?)?;
        let frist = Zeitpunkt::lies(felder.next()?)?;
        let referenz = felder.next()?;
        let auftrag = felder.next()?;
        let versuch = Self::neu(konto, nr, zeit, frist)?;
        (referenz == versuch.referenz && versuch.text(konto, auftrag) == text)
            .then_some((versuch, auftrag))
    }
}

/// Der laufende Versuch hält das exklusive Journal offen. Eine nach Neustart
/// gelesene Absicht erlaubt nur Abgleich, keinen Vorversand-Abbruch.
#[derive(Debug)]
pub struct BegonnenerVersand<'a> {
    journal: &'a mut crate::Journal,
    absicht: Versandabsicht,
}

impl<'a> BegonnenerVersand<'a> {
    pub(crate) fn neu(journal: &'a mut crate::Journal, absicht: Versandabsicht) -> Self {
        Self { journal, absicht }
    }

    pub fn absicht(&self) -> &Versandabsicht {
        &self.absicht
    }

    pub fn nicht_gesendet(self) -> Result<(), crate::JournalFehler> {
        self.journal
            .schreibe_meldung(self.absicht.nr(), &crate::Meldung::NichtGesendet)
    }

    pub fn unklar(
        self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
    ) -> Result<(), crate::JournalFehler> {
        self.journal
            .halte_echtversand_an(bereich, self.absicht.nr())
    }

    pub fn in_absicht(self) -> Versandabsicht {
        self.absicht
    }
}

/// Liest ausschließlich das bestätigte Echtjournal. Ein leerer Brokerabruf
/// darf eine vorhandene Absicht nach einem Neustart nicht aufheben.
///
/// # Errors
/// Unlesbarer Stand, falsches Konto oder uneindeutige Referenzen.
pub fn offene_absichten(
    bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
) -> Result<Vec<(Versandabsicht, crate::AuftragsBeleg)>, crate::JournalFehler> {
    use crate::{Art, AuftragsZustand, Journal, JournalFehler};
    let pfad = bereich.daten().join("journal.txt");
    if !Journal::eingerichtet(&pfad)? {
        return Ok(Vec::new());
    }
    Journal::pruefe_lesend_mit_eintraegen(&pfad, 48 * 1024 * 1024, |stand, eintraege, _| {
        let fehler = || JournalFehler::Halt("Echtgeld-Versandabsicht nicht eindeutig.".into());
        let mut offen = Vec::new();
        for lage in stand.offene_auftraege().filter(|l| {
            matches!(
                l.zustand,
                AuftragsZustand::Gesendet | AuftragsZustand::Unbekannt
            )
        }) {
            let mut treffer = eintraege
                .iter()
                .filter(|(art, _)| *art == Art::EchtVersand)
                .filter_map(|(_, text)| {
                    Some((text.split(';').next()?, Versandabsicht::lesen(text)?.0))
                })
                .filter(|(_, a)| a.nr() == lage.beleg.nr);
            let (konto, absicht) = treffer.next().ok_or_else(fehler)?;
            if konto != bereich.konto() || treffer.next().is_some() {
                return Err(fehler());
            }
            offen.push((absicht, lage.beleg.clone()));
        }
        Ok(offen)
    })?
}
