//! Zweitschlüssel und Ersatz aus einer einmaligen, an das Kassenbuch gebundenen Anfrage.

use depot_kern::json::zitiere;
use ring::rand::{SecureRandom, SystemRandom};

use crate::http;
use crate::werkbank::Dienst;

use super::super::schluesselregister::{Nachweis, Schluesselregister, Wechsel};
use super::super::webauthn::{self, Schluessel, Zugang};
use super::{
    Fehler, Kontext, ProgrammPruefer, Verfahren, beleg, hex_feld, hex_text, registerbeleg,
    speichere_budget,
};

pub(super) const ANFRAGE: &str = "/echt/ki-budget/schluessel/anfrage";
pub(super) const REGISTRIERUNG: &str = "/echt/ki-budget/schluessel/registrierung";
pub(super) const ANTWORT: &str = "/echt/ki-budget/schluessel/antwort";

struct Wahl {
    verfahren: Verfahren,
    freigabe: Vec<u8>,
    bisher: Option<Vec<u8>>,
}

impl Wahl {
    fn lesen(k: &Kontext, f: &[(String, String)]) -> Result<Self, Fehler> {
        if f.len() != 4 {
            return Err(Fehler::Anfrage);
        }
        let register = k.register.as_ref().ok_or(Fehler::Anfrage)?;
        let verfahren = http::feld(f, "verfahren")
            .and_then(Verfahren::lies)
            .ok_or(Fehler::Anfrage)?;
        let freigabe = hex_feld(f, "freigabe", webauthn::MAX_KENNUNG).ok_or(Fehler::Anfrage)?;
        if !register.aktive().any(|(_, z)| z.id == freigabe) {
            return Err(Fehler::Anfrage);
        }
        let bisher = match http::feld(f, "bisher").ok_or(Fehler::Anfrage)? {
            "" if register.aktive().count() == 1 => None,
            "" => return Err(Fehler::Anfrage),
            _ => {
                let id = hex_feld(f, "bisher", webauthn::MAX_KENNUNG).ok_or(Fehler::Anfrage)?;
                if !register.aktive().any(|(_, z)| z.id == id) {
                    return Err(Fehler::Anfrage);
                }
                Some(id)
            }
        };
        Ok(Self {
            verfahren,
            freigabe,
            bisher,
        })
    }

    fn aufgabe(&self, k: &Kontext) -> String {
        format!(
            "aktion=ki-budget-schluesselwechsel-v2\n{}freigabe={}\nzu_ersetzen={}\nverfahren={}\nneu={}\n",
            k.grundlage,
            hex_text(&self.freigabe),
            self.bisher.as_deref().map(hex_text).unwrap_or_default(),
            self.verfahren.kennung(),
            beleg::betragsfolge(k.budget.paket),
        )
    }

    fn wechsel<'a>(&'a self, neu: &'a Zugang<Schluessel>) -> Wechsel<'a> {
        let verfahren = self.verfahren.als_registerverfahren();
        match self.bisher.as_deref() {
            Some(bisher) => Wechsel::Ersetzen {
                bisher,
                verfahren,
                neu,
            },
            None => Wechsel::Hinzufuegen(verfahren, neu),
        }
    }
}

pub(super) struct Offen {
    wahl: Wahl,
    aufgabe: String,
    zufall: [u8; 32],
    neu: Option<Zugang<Schluessel>>,
}

impl Offen {
    fn starten(k: &Kontext, f: &[(String, String)]) -> Result<(Self, String), Fehler> {
        let wahl = Wahl::lesen(k, f)?;
        let aufgabe = wahl.aufgabe(k);
        let mut zufall = [0; 32];
        SystemRandom::new()
            .fill(&mut zufall)
            .map_err(|_| Fehler::NichtVerfuegbar)?;
        let challenge = hex_text(&beleg::challenge(aufgabe.as_bytes(), &zufall));
        let meldung = zitiere(&format!("{} einrichten", wahl.verfahren.name()));
        let antwort = format!(
            r#"{{"art":"registrieren","verfahren":"{}","challenge":"{challenge}","meldung":{meldung}}}"#,
            wahl.verfahren.kennung()
        );
        Ok((
            Self {
                wahl,
                aufgabe,
                zufall,
                neu: None,
            },
            antwort,
        ))
    }

    fn registrierung(&mut self, k: &Kontext, f: &[(String, String)]) -> Result<String, Fehler> {
        if f.len() != 4 || self.neu.is_some() {
            return Err(Fehler::Anfrage);
        }
        let register = self.pruefe_grundlage(k)?;
        let id = hex_feld(f, "kennung", webauthn::MAX_KENNUNG).ok_or(Fehler::Signatur)?;
        let clientdaten = hex_feld(f, "clientdaten", 1_024).ok_or(Fehler::Signatur)?;
        let attestierung =
            hex_feld(f, "attestierung", webauthn::MAX_ATTESTIERUNG).ok_or(Fehler::Signatur)?;
        let challenge = beleg::challenge(self.aufgabe.as_bytes(), &self.zufall);
        let neu = webauthn::registriere_probe(&challenge, &clientdaten, &attestierung, &id)
            .ok_or(Fehler::Signatur)?;
        let wechsel = self.wahl.wechsel(&neu);
        let zufall = registerbeleg::wechsel_zufall(&self.aufgabe, &self.zufall);
        let challenges = register
            .wechsel_challenges(wechsel, &self.wahl.freigabe, &zufall)
            .ok_or(Fehler::Signatur)?;
        let verfahren = register
            .aktive()
            .find(|(_, z)| z.id == self.wahl.freigabe)
            .map(|(verfahren, _)| Verfahren::vom_register(verfahren))
            .ok_or(Fehler::Signatur)?;
        let freigabe = pruefanfrage(verfahren, &self.wahl.freigabe, &challenges.bestaetigen);
        let besitz = pruefanfrage(
            self.wahl.verfahren,
            &neu.id,
            &challenges.neuer_schluessel.ok_or(Fehler::Signatur)?,
        );
        self.neu = Some(neu);
        Ok(format!(
            r#"{{"meldung":"Bestätige die Einrichtung und weise den Besitz des neuen Schlüssels nach.","freigabe":{freigabe},"besitz":{besitz}}}"#
        ))
    }

    fn bestaetigen(
        &self,
        d: &Dienst,
        programm: ProgrammPruefer,
        k: &Kontext,
        f: &[(String, String)],
    ) -> Result<(), Fehler> {
        if f.len() != 9 {
            return Err(Fehler::Anfrage);
        }
        let register = self.pruefe_grundlage(k)?;
        let neu = self.neu.as_ref().ok_or(Fehler::NeuAnfragen)?;
        let freigabe = Nachweisdaten::lesen(f, "freigabe")?;
        let besitz = Nachweisdaten::lesen(f, "besitz")?;
        if freigabe.id != self.wahl.freigabe || besitz.id != neu.id {
            return Err(Fehler::Signatur);
        }
        let paket = k.budget.paket;
        let (register, beleg) = registerbeleg::wechsel(
            register,
            registerbeleg::Auftrag {
                konto: k.bereich.konto(),
                paket,
                aufgabe: &self.aufgabe,
                zufall: &self.zufall,
            },
            self.wahl.wechsel(neu),
            &freigabe.nachweis(),
            Some(&besitz.nachweis()),
        )
        .ok_or(Fehler::Signatur)?;
        speichere_budget(d, programm, k, paket, &register, &beleg, |jetzt| {
            self.wahl.aufgabe(jetzt) == self.aufgabe
        })
    }

    fn pruefe_grundlage<'a>(&self, k: &'a Kontext) -> Result<&'a Schluesselregister, Fehler> {
        if self.wahl.aufgabe(k) != self.aufgabe {
            return Err(Fehler::NeuAnfragen);
        }
        k.register.as_ref().ok_or(Fehler::NeuAnfragen)
    }
}

fn pruefanfrage(verfahren: Verfahren, id: &[u8], challenge: &[u8; 32]) -> String {
    format!(
        r#"{{"art":"bestaetigen","verfahren":"{}","kennung":"{}","challenge":"{}"}}"#,
        verfahren.kennung(),
        hex_text(id),
        hex_text(challenge),
    )
}

struct Nachweisdaten {
    id: Vec<u8>,
    clientdaten: Vec<u8>,
    authentifikatordaten: Vec<u8>,
    signatur: Vec<u8>,
}

impl Nachweisdaten {
    fn lesen(f: &[(String, String)], praefix: &str) -> Result<Self, Fehler> {
        let lies =
            |name, max| hex_feld(f, &format!("{praefix}-{name}"), max).ok_or(Fehler::Signatur);
        Ok(Self {
            id: lies("kennung", webauthn::MAX_KENNUNG)?,
            clientdaten: lies("clientdaten", 1_024)?,
            authentifikatordaten: lies("authentifikatordaten", 256)?,
            signatur: lies("signatur", webauthn::MAX_RSA_BYTES)?,
        })
    }

    fn nachweis(&self) -> Nachweis<'_> {
        Nachweis {
            id: &self.id,
            clientdaten: &self.clientdaten,
            authentifikatordaten: &self.authentifikatordaten,
            signatur: &self.signatur,
        }
    }
}

pub(super) fn post(
    slot: &mut Option<Offen>,
    d: &Dienst,
    pfad: &str,
    f: &[(String, String)],
    programm: ProgrammPruefer,
) -> Result<(Vec<u8>, bool), Fehler> {
    let vorher = slot.take();
    let k = Kontext::lesen(d, programm)?;
    match pfad {
        ANFRAGE => {
            let (offen, antwort) = Offen::starten(&k, f)?;
            *slot = Some(offen);
            Ok((
                http::antwort(200, "application/json", antwort.as_bytes()),
                false,
            ))
        }
        REGISTRIERUNG => {
            let mut offen = vorher.ok_or(Fehler::NeuAnfragen)?;
            let antwort = offen.registrierung(&k, f)?;
            *slot = Some(offen);
            Ok((
                http::antwort(200, "application/json", antwort.as_bytes()),
                false,
            ))
        }
        ANTWORT => {
            vorher
                .ok_or(Fehler::NeuAnfragen)?
                .bestaetigen(d, programm, &k, f)?;
            Ok((http::text(200, "Freigabeschlüssel gespeichert."), true))
        }
        _ => Err(Fehler::Anfrage),
    }
}
