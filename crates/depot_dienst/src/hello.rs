//! Der lokale WebAuthn-Prüfstand hält seinen Zustand nur für diesen Dienststart.

mod budget;
mod oberflaeche;
mod schluesselregister;
mod webauthn;

use std::fmt::Write as _;
use std::sync::Mutex;

use ring::rand::{SecureRandom, SystemRandom};

use crate::http::{self, Anfrage};
use crate::werkbank::Dienst;
use webauthn::{Schluessel, Zugang};

pub(crate) use budget::BudgetFreigabe;
pub(crate) use budget::budgetstatus;
pub(crate) use budget::jahresrahmen::{behandle as behandle_jahresrahmen, echt_uebersicht};

pub(super) const ORIGIN: &str = "http://localhost:47410";
pub(super) const RP_ID: &str = "localhost";
const HOST: &str = "localhost:47410";
const IP_HOST: &str = "127.0.0.1:47410";
const SEITE: &str = "/echt/windows-hello";
const ANFRAGE: &str = "/echt/windows-hello/anfrage";
const ANTWORT: &str = "/echt/windows-hello/antwort";
const SCHLUESSEL_ANFRAGE: &str = "/echt/sicherheitsschluessel/anfrage";
const SCHLUESSEL_ANTWORT: &str = "/echt/sicherheitsschluessel/antwort";

#[derive(Default)]
pub(crate) struct Probe {
    challenge: Option<[u8; 32]>,
    zugang: Option<Zugang<Schluessel>>,
}

impl Probe {
    fn anfrage(&mut self) -> Option<String> {
        let mut challenge = [0; 32];
        SystemRandom::new().fill(&mut challenge).ok()?;
        self.challenge = Some(challenge);
        let challenge = hex_text(&challenge);
        Some(match &self.zugang {
            None => format!(r#"{{"art":"registrieren","challenge":"{challenge}"}}"#),
            Some(zugang) => format!(
                r#"{{"art":"bestaetigen","challenge":"{challenge}","kennung":"{}"}}"#,
                hex_text(&zugang.id)
            ),
        })
    }

    fn antwort(&mut self, f: &[(String, String)]) -> Option<()> {
        let challenge = self.challenge.take()?;
        let clientdaten = hex_feld(f, "clientdaten", 1024)?;
        let kennung = hex_feld(f, "kennung", 1023)?;
        match self.zugang.as_mut() {
            None if f.len() == 4 => {
                let attestierung = hex_feld(f, "attestierung", webauthn::MAX_ATTESTIERUNG)?;
                self.zugang = Some(webauthn::registriere_probe(
                    &challenge,
                    &clientdaten,
                    &attestierung,
                    &kennung,
                )?);
            }
            Some(zugang) if f.len() == 5 => {
                let authentifikatordaten = hex_feld(f, "authentifikatordaten", 256)?;
                let signatur = hex_feld(f, "signatur", webauthn::MAX_RSA_BYTES)?;
                zugang.zaehler = webauthn::bestaetige(
                    &challenge,
                    &clientdaten,
                    &authentifikatordaten,
                    &signatur,
                    &kennung,
                    zugang,
                )?;
            }
            _ => return None,
        }
        Some(())
    }
}

pub(crate) fn testlink() -> &'static str {
    "<a href=\"/echt/windows-hello\">Windows Hello und Sicherheitsschlüssel testen</a>"
}

pub(super) fn behandle(d: &Dienst, a: &Anfrage) -> Option<Vec<u8>> {
    let formular = match a.pfad.as_str() {
        SEITE => None,
        ANFRAGE => Some((&d.hello_probe, true)),
        ANTWORT => Some((&d.hello_probe, false)),
        SCHLUESSEL_ANFRAGE => Some((&d.fido2_probe, true)),
        SCHLUESSEL_ANTWORT => Some((&d.fido2_probe, false)),
        _ => return budget::behandle(d, a),
    };
    if a.methode == "GET" && a.pfad == SEITE && a.kopf("host") == Some(IP_HOST) {
        return Some(http::umleitung("http://localhost:47410/echt/windows-hello"));
    }
    if a.kopf("host") != Some(HOST) {
        return Some(http::text(403, "Öffne die Probe über localhost."));
    }
    Some(match (a.methode.as_str(), formular) {
        ("GET", None) => http::antwort(
            200,
            super::HTML,
            oberflaeche::seite(&d.token, d.version.as_deref()).as_bytes(),
        ),
        ("POST", Some((probe, anfrage))) => post(d, a, probe, anfrage),
        _ => http::text(405, "Diese Methode ist für die Probe nicht vorgesehen."),
    })
}

fn post(d: &Dienst, a: &Anfrage, probe: &Mutex<Probe>, anfrage: bool) -> Vec<u8> {
    if a.kopf("origin") != Some(ORIGIN) {
        return http::text(
            403,
            "Die Probe akzeptiert nur ihre eigene Seite auf localhost.",
        );
    }
    let f = match super::geprueftes_formular(d, a) {
        Ok(f) => f,
        Err((status, grund)) => return http::text(status, grund),
    };
    let Ok(mut probe) = probe.lock() else {
        return http::text(503, "Die Probe ist nicht verfügbar.");
    };
    if anfrage {
        if f.len() != 1 {
            return http::text(400, "Die Testanfrage ist ungültig.");
        }
        return probe.anfrage().map_or_else(
            || http::text(503, "Die Testanfrage konnte nicht erstellt werden."),
            |daten| http::antwort(200, "application/json", daten.as_bytes()),
        );
    }
    match probe.antwort(&f) {
        Some(()) => http::text(200, "Testnachweis angenommen."),
        None => http::text(409, "Der Testnachweis passt nicht zur aktuellen Anfrage."),
    }
}

fn hex_text(bytes: &[u8]) -> String {
    let mut text = String::new();
    for wert in bytes {
        let _ = write!(text, "{wert:02x}");
    }
    text
}

fn hex_feld(f: &[(String, String)], name: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let mut werte = f.iter().filter(|(feld, _)| feld == name);
    let (_, text) = werte.next()?;
    if werte.next().is_some() {
        return None;
    }
    lies_hex(text, max_bytes)
}

fn lies_hex(text: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let (paare, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || paare.is_empty() || paare.len() > max_bytes {
        return None;
    }
    paare
        .iter()
        .map(|[a, b]| ziffer(*a)?.checked_mul(16)?.checked_add(ziffer(*b)?))
        .collect()
}

fn ziffer(wert: u8) -> Option<u8> {
    match wert {
        b'0'..=b'9' => wert.checked_sub(b'0'),
        b'a'..=b'f' => wert.checked_sub(b'a')?.checked_add(10),
        _ => None,
    }
}
