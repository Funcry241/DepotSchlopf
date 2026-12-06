//! Die lokale Einrichtung und Bedienung der getrennten Handelsbereiche.

use std::path::Path;

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::bereichshalt;
use depot_lage::html::maskiere;

use crate::http::{self, Anfrage};
use crate::seiten::{self, Betriebsprofil};
use crate::werkbank::Dienst;

fn haltbedienung(d: &Dienst, bereichsdaten: &Path, profil: Betriebsprofil) -> String {
    let (name, pfad) = match profil {
        Betriebsprofil::Papiergeld => ("Papierbereich", "/papier"),
        Betriebsprofil::Echtgeld => ("Echtgeldbereich", "/echt"),
    };
    let stand = match bereichshalt::pruefe(&d.wurzel.join("daten"), bereichsdaten) {
        Ok(()) => String::new(),
        Err(grund) => format!(
            "<p role=\"status\"><strong>Halt</strong> · {}</p>",
            maskiere(&grund)
        ),
    };
    let token = maskiere(&d.token);
    format!(
        "<section id=\"bereichshalt\"><h2>Handel anhalten</h2>{stand}\
         <form method=\"post\" action=\"{pfad}/halt\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <button>{name} anhalten</button></form>\
         <form method=\"post\" action=\"{pfad}/not-halt\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <button>Not-Halt für beide Bereiche</button></form></section>"
    )
}

pub(super) fn papierhalt(d: &Dienst) -> String {
    haltbedienung(d, &d.wurzel.join("daten"), Betriebsprofil::Papiergeld)
}

pub(super) fn papier_anhalten(d: &Dienst, pfad: &str) -> Vec<u8> {
    let daten = d.wurzel.join("daten");
    let ergebnis = if pfad == "/not-halt" {
        bereichshalt::nothalt(&daten)
    } else {
        bereichshalt::setzen(&daten)
    };
    match ergebnis {
        Ok(()) => http::umleitung("/papier/#bereichshalt"),
        Err(grund) => seiten::fehler(409, &grund),
    }
}

fn fehler(status: u16, grund: &str) -> Vec<u8> {
    seiten::fehler_im_profil(Betriebsprofil::Echtgeld, status, grund)
}

fn seite(konto: Option<&str>, titel: &str, inhalt: &str) -> Vec<u8> {
    http::antwort(
        200,
        super::HTML,
        seiten::echtseite(konto, titel, inhalt).as_bytes(),
    )
}

const EINRICHTUNG: &str = "/echt/einrichtung";

pub(super) fn echt(d: &Dienst, a: &Anfrage) -> Vec<u8> {
    let daten = d.wurzel.join("daten");
    match a.methode.as_str() {
        "GET" => {
            if !matches!(a.pfad.as_str(), "/echt" | "/echt/" | EINRICHTUNG) {
                return fehler(404, "Diese Seite gibt es im Echtgeldbereich nicht.");
            }
            match Bereich::<Echt>::laden(&daten) {
                Ok(Some(bereich)) => {
                    let halt = haltbedienung(d, bereich.daten(), Betriebsprofil::Echtgeld);
                    let token = maskiere(&d.token);
                    seite(
                        Some(bereich.konto()),
                        "Echtgeldbereich eingerichtet",
                        &format!(
                            "<p>Das Echtkonto ist lokal zugeordnet. Echtgeldhandel ist noch nicht freigegeben.</p>\
                             <p>Mit <code>run.cmd ibkr echt pruefen</code> kannst du die Kontoidentität am lokalen Gateway prüfen.</p>\
                             <form method=\"post\" action=\"/echt/export\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
                             <button>Echtgeldbelege als ZIP herunterladen</button></form>{halt}"
                        ),
                    )
                }
                Ok(None) if a.pfad == EINRICHTUNG => {
                    let token = maskiere(&d.token);
                    seite(
                        None,
                        "Echtkonto einrichten",
                        &format!(
                            "<p>Ordne diesem Bereich dein IBKR-Echtkonto zu. Danach bleibt eine gesonderte Handelsfreigabe erforderlich.</p>\
                         <form method=\"post\" action=\"{EINRICHTUNG}\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
                         <label>Echtkontonummer <input name=\"konto\" required autocomplete=\"off\"></label> \
                         <button>Konto lokal zuordnen</button></form>"
                        ),
                    )
                }
                Ok(None) => seite(
                    None,
                    "Echtgeld nicht eingerichtet",
                    "<p><a href=\"/echt/einrichtung\">Echtkonto lokal zuordnen</a></p>",
                ),
                Err(grund) => fehler(409, &grund.to_string()),
            }
        }
        "POST" => {
            let f = match super::geprueftes_formular(d, a) {
                Ok(f) => f,
                Err((status, grund)) => return fehler(status, grund),
            };
            let ergebnis = match a.pfad.as_str() {
                EINRICHTUNG => {
                    let konto = http::feld(&f, "konto").unwrap_or_default();
                    return match Bereich::<Echt>::einrichten(&daten, konto) {
                        Ok(_) => http::umleitung("/echt/"),
                        Err(grund) => fehler(409, &grund.to_string()),
                    };
                }
                "/echt/not-halt" => bereichshalt::nothalt(&daten),
                "/echt/halt" | "/echt/export" => match Bereich::<Echt>::laden(&daten) {
                    Ok(Some(bereich)) if a.pfad == "/echt/export" => {
                        return crate::analyse::echt_exportieren(&bereich);
                    }
                    Ok(Some(bereich)) => bereichshalt::setzen(bereich.daten()),
                    Ok(None) => return fehler(409, "Das Echtkonto ist noch nicht eingerichtet."),
                    Err(grund) => return fehler(409, &grund.to_string()),
                },
                _ => return fehler(404, "Diese Aktion gibt es im Echtgeldbereich nicht."),
            };
            match ergebnis {
                Ok(()) => http::umleitung("/echt/#bereichshalt"),
                Err(grund) => fehler(409, &grund),
            }
        }
        _ => fehler(405, "Nur GET und POST"),
    }
}
