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

pub(super) enum Befund {
    Offen,
    Gut,
    Eingriff,
    Gesperrt,
}

pub(super) struct Bereichsstand {
    pub(super) text: String,
    pub(super) ziel: &'static str,
    pub(super) befund: Befund,
}

impl Bereichsstand {
    fn neu(text: impl Into<String>, ziel: &'static str, befund: Befund) -> Self {
        Self {
            text: text.into(),
            ziel,
            befund,
        }
    }

    fn warnung(&self) -> &'static str {
        if matches!(self.befund, Befund::Eingriff) {
            " bereichswarnung"
        } else {
            ""
        }
    }
}

pub(super) fn bereichsstaende(d: &Dienst) -> (Bereichsstand, Bereichsstand) {
    use Befund::{Eingriff, Gesperrt, Gut, Offen};
    let daten = d.wurzel.join("daten");
    let papierfreigabe = {
        let zustand = d.sperre();
        !zustand.lage_veraltet
            && zustand
                .lage
                .as_ref()
                .is_some_and(|lage| lage.bild.papierfreigabe_offen)
    };
    let abgleich = ibkr_abgleich::anzeigestand(d);
    let papier = if let Anzeigenstand::Bereichshalt(grund) = &abgleich {
        Bereichsstand::neu(
            format!("Papier-Halt prüfen · {grund}"),
            "/papier/#bereichshalt",
            Eingriff,
        )
    } else if abgleich.eingriff()
        && let Some((_, meldung, (pfad, _))) = abgleich.meldung()
    {
        Bereichsstand::neu(meldung, pfad, Eingriff)
    } else if papierfreigabe {
        Bereichsstand::neu(
            "Papierfreigabe prüfen",
            "/papier/einrichtung#papierfreigabe",
            Eingriff,
        )
    } else if let Some((_, meldung, (pfad, _))) = abgleich.meldung() {
        let befund = if matches!(abgleich, Anzeigenstand::Erfolgreich(_)) {
            Gut
        } else {
            Offen
        };
        Bereichsstand::neu(meldung, pfad, befund)
    } else if ibkr_papier::konto(d).is_some() {
        Bereichsstand::neu("Papierkonto zugeordnet", "/papier/", Offen)
    } else {
        Bereichsstand::neu("Papierkonto nicht eingerichtet", "/papier/", Offen)
    };
    let echt = if let Err(grund) = bereichshalt::pruefe(&daten, &daten.join("echt")) {
        Bereichsstand::neu(grund, "/echt/", Eingriff)
    } else {
        match Bereich::<Echt>::laden(&daten) {
            Ok(Some(_)) => Bereichsstand::neu("Handel noch nicht freigegeben", "/echt/", Gesperrt),
            Ok(None) => Bereichsstand::neu("Echtgeld nicht eingerichtet", "/echt/", Offen),
            Err(_) => Bereichsstand::neu("Echtkonto nicht lesbar", "/echt/", Eingriff),
        }
    };
    (papier, echt)
}

fn status(d: &Dienst) -> String {
    let (datenstand, datenwarnung) = {
        let zustand = d.sperre();
        if zustand.lage_veraltet {
            ("Datenstand veraltet", " bereichswarnung")
        } else if zustand.lage.is_some() {
            ("Datenstand verfügbar", "")
        } else {
            ("Datenstand fehlt", "")
        }
    };
    let (papier, echt) = bereichsstaende(d);
    format!(
        "<ul class=\"bereichsliste\">\
         <li class=\"bereichszeile{datenwarnung}\"><a href=\"/einrichtung#quellen\">Datenbasis</a> · {datenstand}</li>\
         <li class=\"bereichszeile papierzeile{}\"><a href=\"{}\">Papiergeld</a> · {}</li>\
         <li class=\"bereichszeile{}\"><a href=\"{}\">Echtgeld</a> · {}</li></ul>",
        papier.warnung(),
        papier.ziel,
        maskiere(&papier.text),
        echt.warnung(),
        echt.ziel,
        maskiere(&echt.text),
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
