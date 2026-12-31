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
//! Das optionale achte Feld enthält den Rohpreis in Cent der Handelswährung.
//! Für USD folgt nach @ der EZB-Tageskurs in Millionsteln USD je EUR.
//! Ohne Eröffnung steht für Tiingo nur `ezb@<Millionstel>` im achten Feld.
//! Ältere USD-Eröffnungen ohne Referenz bleiben lesbar und unausgewertet.
//!
//! Der Kurs liegt nie nach dem Abruf, und die Abrufe im Journal fallen nie zurueck.

use depot_kern::{Boerse, Devisen, Herkunft, Isin, Kurs, Preis, Zeitpunkt};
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
    usd_je_eur: Option<Preis>,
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
            usd_je_eur: None,
        })
    }

    /// Nutzt dieselbe EZB-Reihe und denselben Handelstag wie der Schlusskurs.
    pub fn mit_eroeffnung(mut self, preis: Preis, devisen: &Devisen) -> Option<Self> {
        let usd_je_eur = match self.quelle.as_str() {
            depot_kern::liste::QUELLE_US => Some(devisen.usd_je_eur(self.kurs.handelstag())?),
            depot_kern::liste::QUELLE => None,
            _ => return None,
        };
        self.eroeffnung = Some(preis);
        self.usd_je_eur = usd_je_eur;
        self.eroeffnung()?;
        Some(self)
    }

    /// Bewahrt bei einem neuen Tiingo-Schluss ohne Eröffnung den zur Umrechnung
    /// verwendeten EZB-Kurs. Kein Ersatz durch Nachbartage oder spätere Belege.
    #[must_use]
    pub fn mit_ezb_ohne_eroeffnung(mut self, devisen: &Devisen) -> Self {
        if self.eroeffnung.is_none() && self.usd_je_eur.is_none() && self.ist_us_schluss() {
            self.usd_je_eur = devisen.usd_je_eur(self.kurs.handelstag());
        }
        self
    }

    fn ist_us_schluss(&self) -> bool {
        self.quelle == depot_kern::liste::QUELLE_US
            && self.kurs.herkunft() == Herkunft::Quelle
            && Boerse::Nyse.handelstag(self.kurs.handelstag())
            && Boerse::Nyse.schluss(self.kurs.handelstag()) == Some(self.kurs.zeitpunkt())
    }

    /// Tageskurs aus dem gespeicherten Tiingo-Beleg. Alte Belege ohne Kurs bleiben offen.
    pub fn usd_je_eur(&self) -> Option<Preis> {
        (self.quelle == depot_kern::liste::QUELLE_US).then_some(self.usd_je_eur)?
    }

    /// Eröffnung stets in EUR, bei fehlender Umrechnung bleibt sie offen.
    pub fn eroeffnung(&self) -> Option<(Boerse, Zeitpunkt, Preis)> {
        let platz = Boerse::ALLE
            .into_iter()
            .find(|b| depot_kern::liste::quelle(*b) == self.quelle)?;
        let tag = self.kurs.handelstag();
        let open = self.eroeffnung?;
        let preis = match (platz, self.usd_je_eur) {
            (Boerse::Xetra, None) => open,
            (Boerse::Nyse, Some(kurs)) => Devisen::mit_referenzkurs(open, kurs)?,
            _ => return None,
        };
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
    } else if b.usd_je_eur.is_some() {
        text.push_str(";ezb");
    }
    if let Some(rate) = b.usd_je_eur {
        text.push('@');
        text.push_str(&rate.fein().to_string());
    }
    text
}

pub(crate) fn lies_kursbeleg(inhalt: &str) -> Result<KursBeleg, String> {
    let teile: Vec<&str> = inhalt.split(';').collect();
    let (felder, zusatz) = match teile.as_slice() {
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
    let mut beleg = KursBeleg::pruefe(quelle, abruf, (*roh).to_string(), isin, kurs)?;
    // Anbieter und Handelskalender können sich seit der Aufzeichnung geändert haben.
    if let Some(feld) = zusatz {
        let (wert, usd_je_eur) = if let Some((wert, rate)) = feld.split_once('@') {
            let rate = rate
                .parse::<i64>()
                .ok()
                .filter(|v| *v > 0)
                .ok_or("Referenzkurs ungültig")?;
            (wert, Some(Preis::aus_fein(rate)))
        } else {
            (feld, None)
        };
        beleg.usd_je_eur = usd_je_eur;
        if wert == "ezb" {
            // Den historischen Eintrag unabhängig vom heutigen Börsenkalender lesen.
            // Ob der Zeitpunkt als Börsenschluss zählt, prüft die Auswertung.
            if usd_je_eur.is_none() || *quelle != "tiingo" || herkunft != Herkunft::Quelle {
                return Err("EZB-Kurs ohne passenden US-Schluss".into());
            }
        } else {
            beleg.eroeffnung = Some(
                Preis::lies_cent_text(wert)
                    .filter(|p| p.fein() > 0)
                    .ok_or("Eröffnung ungültig")?,
            );
        }
    }
    Ok(beleg)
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

#[test]
fn alter_anbieter_oder_abweichender_schluss_bleibt_lesbar() -> Result<(), String> {
    for quelle in ["altanbieter", "alphavantage"] {
        let text = format!(
            "{quelle};quelle;2026-11-02T18:00:00Z;{};DE0007164600;1000;2026-11-02T14:00:00Z;950",
            "a".repeat(64)
        );
        let b = lies_kursbeleg(&text)?;
        assert_eq!(kursbeleg_text(&b), text);
        assert!(b.eroeffnung().is_none());
        assert!(
            b.mit_eroeffnung(Preis::aus_fein(1), &Devisen::keine())
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn gleicher_dollarkurs_ergibt_gleichen_eurowert() -> Result<(), String> {
    let alt = format!(
        "tiingo;quelle;2026-11-02T22:00:00Z;{};US0378331005;10000;2026-11-02T21:00:00Z",
        "b".repeat(64)
    );
    let roh = Preis::lies_euro("112.24").ok_or("USD")?;
    let b = lies_kursbeleg(&alt)?;
    let reihe = |tag: &str| {
        Devisen::lies_ezb(&format!(r#"<gesmes:Envelope xmlns:gesmes="x" xmlns="y"><Cube><Cube time="{tag}"><Cube currency="USD" rate="1.1224"/></Cube></Cube></gesmes:Envelope>"#)).map_err(|e|format!("{e:?}"))
    };
    assert!(
        b.clone()
            .mit_eroeffnung(roh, &reihe("2026-10-30")?)
            .is_none()
    );
    let ohne = format!("{alt};11224");
    let frueher = lies_kursbeleg(&ohne)?;
    assert_eq!(kursbeleg_text(&frueher), ohne);
    assert!(frueher.eroeffnung().is_none());
    for defekt in ["0", "-1", "x", "1@2", ""] {
        assert!(lies_kursbeleg(&format!("{ohne}@{defekt}")).is_err());
    }
    let fx = reihe("2026-11-02")?;
    assert_eq!(b.usd_je_eur(), None);
    assert_eq!(
        kursbeleg_text(&b.clone().mit_ezb_ohne_eroeffnung(&reihe("2026-10-30")?)),
        alt
    );
    let nur_fx = b.clone().mit_ezb_ohne_eroeffnung(&fx);
    let text = format!("{alt};ezb@1122400");
    assert_eq!(kursbeleg_text(&nur_fx), text);
    let gelesen = lies_kursbeleg(&text)?;
    assert_eq!(gelesen, nur_fx);
    assert_eq!(gelesen.usd_je_eur(), Preis::lies_euro("1.1224"));
    assert_eq!(gelesen.eroeffnung(), None);
    let vor = Zeitpunkt::lies("2026-11-02T14:29:59Z").ok_or("Anker")?;
    assert_eq!(gelesen.einstieg(vor, gelesen.abruf()), None);
    for feld in ["ezb", "ezb@0", "ezb@-1", "ezb@1@2", "ezb@", "@1122400"] {
        assert!(lies_kursbeleg(&format!("{alt};{feld}")).is_err());
    }
    assert!(lies_kursbeleg(&text.replace("tiingo", "alphavantage")).is_err());
    let schluss = fx.in_euro(roh, b.kurs().handelstag()).ok_or("Tageskurs")?;
    let b = b.mit_eroeffnung(roh, &fx).ok_or("Open")?;
    assert_eq!(kursbeleg_text(&b), format!("{ohne}@1122400"));
    let neu = lies_kursbeleg(&kursbeleg_text(&b))?;
    assert_eq!(neu, b);
    let anker = Zeitpunkt::lies("2026-11-02T14:29:59Z").ok_or("Anker")?;
    assert!(neu.einstieg(anker, anker).is_none());
    assert_eq!(neu.einstieg(anker, neu.abruf()).map(|x| x.2), Some(schluss));
    assert_eq!(schluss, neu.kurs().preis());
    Ok(())
}
