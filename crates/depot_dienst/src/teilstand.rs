//! Ein gemeinsamer Abgleich der sichtbaren Lesefelder nach einer Taktänderung.
//! Keine frei wählbaren Routen, kein Formularversand, kein Zustand je Browser.
use crate::{Dienst, Umwelt, Zeitpunkt, http};
use depot_kern::{abdruck::sha256_hex, json::zitiere};
use std::fmt::Write as _;

fn lese(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, url: &str) -> Option<Vec<u8>> {
    let (pfad, abfrage) = url.split_once('?').unwrap_or((url, ""));
    let a = http::Anfrage {
        methode: "GET".into(),
        pfad: pfad.into(),
        abfrage: abfrage.into(),
        kopf: vec![("X-Anzeigetakt".into(), "1".into())],
        rumpf: vec![],
    };
    match url {
        "/teil/gemeinsam" => crate::gemeinsam::get(d, u, &a, jetzt),
        "/teil/statuspanel?profil=papier"
        | "/teil/statuspanel?profil=echt"
        | "/teil/statuspanel?profil=gemeinsam"
        | "/teil/instrumente?profil=echt"
        | "/teil/instrumente?profil=papier"
        | "/teil/lage?seite=papier"
        | "/teil/lage?seite=echt"
        | "/teil/lage?seite=beide"
        | "/teil/lage?seite=aufgaben"
        | "/teil/lage?seite=ki"
        | "/teil/lage?seite=neuro"
        | "/teil/lage?seite=einrichtung"
        | "/teil/klappe" => crate::front::get(d, u, &a, jetzt, pfad),
        "/teil/live"
        | "/teil/kopf"
        | "/teil/kopf?ansicht=live"
        | "/teil/update-hinweis"
        | "/teil/quellen"
        | "/teil/ibkr-depot"
        | "/teil/neuroschlopf-lokal"
        | "/teil/neuroschlopf-aktivitaet"
        | "/teil/sicherung"
        | "/teil/journal" => Some(crate::get(d, u, &a, jetzt, pfad)),
        _ => None,
    }
}

fn inhalt(antwort: &[u8]) -> Option<&str> {
    let (kopf, text) = std::str::from_utf8(antwort).ok()?.split_once("\r\n\r\n")?;
    kopf.starts_with("HTTP/1.1 200 ").then_some(text)
}

pub(super) fn antwort(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, a: &http::Anfrage) -> Vec<u8> {
    let mut felder = std::collections::BTreeMap::new();
    for feld in a.kopf("x-teile").unwrap_or_default().split(',') {
        let Some((url, alt)) = feld.split_once(':') else {
            return http::text(400, "Teile fehlen");
        };
        if felder.len() >= 12
            || felder.insert(url, alt).is_some()
            || !(alt.is_empty() || alt.len() == 64 && alt.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return http::text(400, "Teilstand ungültig");
        }
    }
    let mut json = String::from("{");
    for (url, alt) in felder {
        let teil = lese(d, u, jetzt, url);
        let Some(text) = teil.as_deref().and_then(inhalt) else {
            return http::text(409, "Teilstand fehlt");
        };
        let neu = sha256_hex(text.as_bytes());
        if neu != alt {
            if json.len() > 1 {
                json.push(',');
            }
            let _ = write!(json, r#"{}:["{neu}",{}]"#, zitiere(url), zitiere(text));
        }
    }
    json.push('}');
    http::antwort(200, "application/json; charset=utf-8", json.as_bytes())
}
