//! Belegte Kurse (R12, R20, Kap. 6): Jeder Kurs, der von aussen kommt, steht vor seiner
//! Verwendung im Journal, mit Quelle, Abrufzeit und dem Abdruck der rohen Antwort.
//!
//! Ein Eintrag `kurs` steht als `quelle;herkunft;abruf;roh;isin;preis;zeitpunkt`:
//!
//! - `quelle`: Name der Quelle, Kleinbuchstaben, Ziffern und `-`.
//! - `herkunft`: `Herkunft::name` des Kurses.
//! - `abruf`: wann der Rahmen die Antwort erhalten hat, in UTC (`Zeitpunkt`).
//! - `roh`: SHA-256 der rohen Antwort in Kleinbuchstaben-Hex. Wer die Antwort aufbewahrt, kann
//!   sie damit dem Kurs zuordnen; das Journal haelt nur den Abdruck.
//! - `isin`, `preis` in Cent, `zeitpunkt` des Kurses in UTC; sein Handelstag ist der Tag dieses
//!   Zeitpunkts. Ein Preis feiner als ein Cent steht exakt mit Nachkommastellen (`4115.5`,
//!   hoechstens vier), ohne Null am Ende (`Preis::cent_text`); ganze Cent stehen wie bisher ohne
//!   Punkt. Nichts wird gerundet.
//!
//! Der Kurs liegt nie nach dem Abruf, und die Abrufe im Journal fallen nie zurueck.

use depot_kern::{Boerse, Herkunft, Isin, Kurs, Preis, Zeitpunkt};
use sha2::{Digest, Sha256};

use crate::datei::hex;

pub(crate) const KURSGRUNDLAGE: &str = "Kursgrundlage";

/// Ein belegter Kurs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KursBeleg {
    quelle: String,
    abruf: Zeitpunkt,
    roh: String,
    isin: Isin,
    kurs: Kurs,
    eroeffnung: Option<Preis>,
}

pub(crate) fn quelle_gueltig(quelle: &str) -> bool {
    !quelle.is_empty()
        && quelle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn abdruck_gueltig(roh: &str) -> bool {
    roh.len() == 64
        && roh
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl KursBeleg {
    /// Ein Kurs aus der rohen Antwort `roh` der Quelle `quelle`, erhalten um `abruf`.
    ///
    /// # Errors
    /// Ungueltiger Name der Quelle, oder der Kurs liegt nach dem Abruf.
    pub fn neu(
        quelle: &str,
        abruf: Zeitpunkt,
        roh: &[u8],
        isin: Isin,
        kurs: Kurs,
    ) -> Result<KursBeleg, String> {
        KursBeleg::pruefe(quelle, abruf, hex(&Sha256::digest(roh)), isin, kurs)
    }

    fn pruefe(
        quelle: &str,
        abruf: Zeitpunkt,
        roh: String,
        isin: Isin,
        kurs: Kurs,
    ) -> Result<KursBeleg, String> {
        if !quelle_gueltig(quelle) {
            return Err(format!("Quelle `{quelle}` ungültig"));
        }
        if !abdruck_gueltig(&roh) {
            return Err("Abdruck der Antwort ungültig".into());
        }
        if kurs.zeitpunkt() > abruf {
            return Err(format!("Kurs von {isin} nach seinem Abruf"));
        }
        Ok(KursBeleg {
            quelle: quelle.to_string(),
            abruf,
            roh,
            isin,
            kurs,
            eroeffnung: None,
        })
    }

    /// Unbereinigter Preis in der Handelswährung der Quelle. Kein EUR-Schlusskurs.
    pub fn mit_eroeffnung(mut self, preis: Preis) -> Option<Self> {
        self.eroeffnung = Some(preis);
        self.eroeffnung()?;
        Some(self)
    }

    pub fn eroeffnung(&self) -> Option<(Boerse, Zeitpunkt, Preis)> {
        let platz = Boerse::ALLE
            .into_iter()
            .find(|b| depot_kern::liste::quelle(*b) == self.quelle)?;
        let tag = self.kurs.handelstag();
        let preis = self.eroeffnung?;
        if preis.fein() <= 0
            || !platz.handelstag(tag)
            || self.kurs.herkunft() != Herkunft::Quelle
            || platz.schluss(tag)? != self.kurs.zeitpunkt()
        {
            return None;
        }
        let zeit = match platz {
            Boerse::Xetra => Zeitpunkt::frankfurt(tag, 9, 0, 0)?,
            Boerse::Nyse => Zeitpunkt::new_york(tag, 9, 30, 0)?,
        };
        Some((platz, zeit, preis))
    }

    /// Retrospektiver Modellpreis der nächsten regulären Sitzung, kein Ausführungsbeleg.
    pub fn einstieg(
        &self,
        anker: Zeitpunkt,
        stand: Zeitpunkt,
    ) -> Option<(Boerse, Zeitpunkt, Preis)> {
        let (platz, zeit, preis) = self.eroeffnung()?;
        if self.abruf > stand || anker >= zeit {
            return None;
        }
        let tag = self.kurs.handelstag();
        let vorher = (1..=31).find_map(|i: i64| {
            tag.plus_tage(i.checked_neg()?)
                .filter(|d| platz.handelstag(*d))
        })?;
        let letzte = match platz {
            Boerse::Xetra => Zeitpunkt::frankfurt(vorher, 9, 0, 0)?,
            Boerse::Nyse => Zeitpunkt::new_york(vorher, 9, 30, 0)?,
        };
        (anker >= letzte).then_some((platz, zeit, preis))
    }

    pub fn quelle(&self) -> &str {
        &self.quelle
    }

    pub fn abruf(&self) -> Zeitpunkt {
        self.abruf
    }

    /// SHA-256 der rohen Antwort, Kleinbuchstaben-Hex.
    pub fn roh(&self) -> &str {
        &self.roh
    }

    pub fn isin(&self) -> &Isin {
        &self.isin
    }

    pub fn kurs(&self) -> &Kurs {
        &self.kurs
    }
}

pub(crate) fn kursbeleg_text(b: &KursBeleg) -> String {
    let mut text = format!(
        "{};{};{};{};{};{};{}",
        b.quelle,
        b.kurs.herkunft().name(),
        b.abruf,
        b.roh,
        b.isin,
        b.kurs.preis().cent_text(),
        b.kurs.zeitpunkt()
    );
    if let Some(p) = b.eroeffnung {
        text.push(';');
        text.push_str(&p.cent_text());
    }
    text
}

pub(crate) fn lies_kursbeleg(inhalt: &str) -> Result<KursBeleg, String> {
    let teile: Vec<&str> = inhalt.split(';').collect();
    let (felder, open) = match teile.as_slice() {
        [felder @ .., p] if felder.len() == 7 => (felder, Some(*p)),
        andere => (andere, None),
    };
    let [quelle, herkunft, abruf, roh, isin, preis, zeitpunkt] = felder else {
        return Err("Kurs: sieben oder acht Felder erwartet".into());
    };
    let herkunft = Herkunft::aus_name(herkunft).ok_or("Kurs: Herkunft unbekannt")?;
    let abruf = Zeitpunkt::lies(abruf).ok_or("Kurs: Abruf unlesbar")?;
    let isin = Isin::neu(isin).map_err(|e| format!("Kurs: ISIN {e:?}"))?;
    let preis = Preis::lies_cent_text(preis).ok_or("Kurs: Preis unlesbar")?;
    let zeitpunkt = Zeitpunkt::lies(zeitpunkt).ok_or("Kurs: Zeitpunkt unlesbar")?;
    let tag = zeitpunkt.datum().ok_or("Kurs: Zeitpunkt ohne Tag")?;
    let kurs = Kurs::exakt(preis, "EUR", tag, zeitpunkt, herkunft)
        .map_err(|e| format!("Kurs von {isin}: {e:?}"))?;
    let beleg = KursBeleg::pruefe(quelle, abruf, (*roh).to_string(), isin, kurs)?;
    match open {
        None => Ok(beleg),
        Some(p) => Preis::lies_cent_text(p)
            .and_then(|preis| beleg.mit_eroeffnung(preis))
            .ok_or_else(|| "Eröffnung ungültig".into()),
    }
}

#[test]
fn eroeffnung_ohne_rueckgriff() -> Result<(), String> {
    let alt = format!(
        "alphavantage;quelle;2026-11-02T18:00:00Z;{};DE0007164600;1000;2026-11-02T16:35:00Z",
        "a".repeat(64)
    );
    let b = lies_kursbeleg(&alt)?;
    assert_eq!(kursbeleg_text(&b), alt);
    assert_eq!(b.eroeffnung(), None);
    let b = lies_kursbeleg(&format!("{alt};950"))?;
    let (platz, t, p) = b.eroeffnung().ok_or("Eröffnung")?;
    assert_eq!((platz, p.cent_text()), (Boerse::Xetra, "950".into()));
    let vor = Zeitpunkt::lies("2026-11-02T07:59:59Z").ok_or("Zeit")?;
    assert!(b.einstieg(vor, b.abruf()).is_some());
    assert!(b.einstieg(vor, t).is_none());
    assert!(b.einstieg(t, b.abruf()).is_none());
    assert!(lies_kursbeleg(&format!("{alt};0")).is_err());
    Ok(())
}
