//! Gemeinsamer Einstieg ohne vorausgewähltes Handelskonto.

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::bereichshalt;
use depot_lage::html::maskiere;

use crate::http::{Anfrage, antwort};
use crate::ibkr_abgleich::Anzeigenstand;
use crate::werkbank::Dienst;
use crate::{HTML, ibkr_abgleich, ibkr_papier, seiten, update_leiste};

pub(super) fn get(d: &Dienst, a: &Anfrage) -> Option<Vec<u8>> {
    match a.pfad.as_str() {
        "/" => Some(live(d, &a.abfrage)),
        "/depot" => Some(auswahl(d, "/depot", "Depot", &a.abfrage)),
        "/gespraeche" => Some(auswahl(d, "/gespraeche", "KI-Gespräche", &a.abfrage)),
        "/teil/gemeinsam" => Some(antwort(200, HTML, status(d).as_bytes())),
        _ => None,
    }
}

fn status(d: &Dienst) -> String {
    let daten = d.wurzel.join("daten");
    let (datenstand, datenwarnung, papierfreigabe) = {
        let zustand = d.sperre();
        let (stand, warnung) = if zustand.lage_veraltet {
            ("Datenstand veraltet", " bereichswarnung")
        } else if zustand.lage.is_some() {
            ("Datenstand verfügbar", "")
        } else {
            ("Datenstand fehlt", "")
        };
        let freigabe = !zustand.lage_veraltet
            && zustand
                .lage
                .as_ref()
                .is_some_and(|lage| lage.bild.papierfreigabe_offen);
        (stand, warnung, freigabe)
    };
    let abgleich = ibkr_abgleich::anzeigestand(d);
    let (papierstand, papierpfad, papierwarnung) =
        if let Anzeigenstand::Bereichshalt(grund) = &abgleich {
            (
                format!("Papier-Halt prüfen · {}", maskiere(grund)),
                "/papier/#bereichshalt",
                " bereichswarnung",
            )
        } else if abgleich.eingriff()
            && let Some((_, meldung, (pfad, _))) = abgleich.meldung()
        {
            (maskiere(&meldung), pfad, " bereichswarnung")
        } else if papierfreigabe {
            (
                "Papierfreigabe prüfen".into(),
                "/papier/einrichtung#papierfreigabe",
                " bereichswarnung",
            )
        } else if let Some((_, meldung, (pfad, _))) = abgleich.meldung() {
            (maskiere(&meldung), pfad, "")
        } else if ibkr_papier::konto(d).is_some() {
            ("Papierkonto zugeordnet".into(), "/papier/", "")
        } else {
            ("Papierkonto nicht eingerichtet".into(), "/papier/", "")
        };
    let (echtstand, echtwarnung) =
        if let Err(grund) = bereichshalt::pruefe(&daten, &daten.join("echt")) {
            (maskiere(&grund), " bereichswarnung")
        } else {
            match Bereich::<Echt>::laden(&daten) {
                Ok(Some(_)) => ("Handel noch nicht freigegeben".into(), ""),
                Ok(None) => ("Echtgeld nicht eingerichtet".into(), ""),
                Err(_) => ("Echtkonto nicht lesbar".into(), " bereichswarnung"),
            }
        };
    format!(
        "<ul class=\"bereichsliste\">\
         <li class=\"bereichszeile{datenwarnung}\"><a href=\"/einrichtung#quellen\">Datenbasis</a> · {datenstand}</li>\
         <li class=\"bereichszeile papierzeile{papierwarnung}\"><a href=\"{papierpfad}\">Papiergeld</a> · {papierstand}</li>\
         <li class=\"bereichszeile{echtwarnung}\"><a href=\"/echt/\">Echtgeld</a> · {echtstand}</li></ul>"
    )
}

fn live(d: &Dienst, abfrage: &str) -> Vec<u8> {
    let token = maskiere(&d.token);
    let zeilen = status(d);
    let inhalt = format!(
        "<div data-teil=\"/teil/gemeinsam\">{zeilen}</div>\
         <section class=\"not-halt\" id=\"not-halt\">\
         <form method=\"post\" action=\"/not-halt\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <button>Not-Halt: Papiergeld und Echtgeld anhalten</button></form></section>"
    );
    let html = seiten::gemeinsamer_rahmen(
        "/",
        seiten::meldung(abfrage),
        &inhalt,
        d.version.as_deref(),
        &update_leiste(d),
        seiten::meldungs_aktion(abfrage),
    );
    antwort(200, HTML, html.as_bytes())
}

fn auswahl(d: &Dienst, pfad: &str, titel: &str, abfrage: &str) -> Vec<u8> {
    let abfrage = if abfrage.is_empty() {
        String::new()
    } else {
        format!("?{}", maskiere(abfrage))
    };
    let inhalt = format!(
        "<section><h2>{titel}</h2><p class=\"aktionszeile\">\
         <a class=\"aktion\" href=\"/papier{pfad}{abfrage}\">Papiergeld</a> \
         <a class=\"aktion\" href=\"/echt{pfad}\">Echtgeld</a></p></section>"
    );
    let html = seiten::gemeinsamer_rahmen(
        pfad,
        None,
        &inhalt,
        d.version.as_deref(),
        &update_leiste(d),
        ("", ""),
    );
    antwort(200, HTML, html.as_bytes())
}
