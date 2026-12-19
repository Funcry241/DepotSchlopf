//! Gemeinsamer Einstieg ohne vorausgewähltes Handelskonto.

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::bereichshalt;
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::http::{Anfrage, antwort};
use crate::ibkr_abgleich::Anzeigenstand;
use crate::werkbank::Dienst;
use crate::{
    HTML, Umwelt, analyse::instrumente, anzeige, aufgaben, betriebskopf, echtstand, ibkr_abgleich,
    ibkr_papier, seiten, update_leiste,
};

pub(super) fn get(d: &Dienst, u: &dyn Umwelt, a: &Anfrage, jetzt: Zeitpunkt) -> Option<Vec<u8>> {
    match a.pfad.as_str() {
        "/" => Some(startseite(d, u, &a.abfrage, jetzt)),
        "/depot" => Some(auswahl(d, "/depot", "Depot", &a.abfrage)),
        "/gespraeche" => Some(auswahl(d, "/gespraeche", "KI-Gespräche", &a.abfrage)),
        "/teil/gemeinsam" => Some(antwort(200, HTML, uebersicht(d, u, jetzt).as_bytes())),
        _ => None,
    }
}

pub(super) enum Befund {
    Offen,
    Gut,
    Eingriff,
    Gesperrt,
    Freigegeben,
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

pub(super) fn bereichsstaende(d: &Dienst, jetzt: Zeitpunkt) -> (Bereichsstand, Bereichsstand) {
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
        Bereichsstand::neu("IBKR-Papierkonto nicht eingerichtet", "/papier/", Offen)
    };
    let echt = if let Err(grund) = bereichshalt::pruefe(&daten, &daten.join("echt")) {
        Bereichsstand::neu(grund, "/echt/", Eingriff)
    } else {
        match Bereich::<Echt>::laden(&daten) {
            Ok(Some(_)) => {
                let s = crate::echtstand::lesen(d, jetzt).status;
                let befund = if s.ungeklaert() || s.fehler {
                    Eingriff
                } else if s.freigabe == crate::echtstand::Freigabe::Gueltig {
                    Befund::Freigegeben
                } else if s.offen() || s.freigabe == crate::echtstand::Freigabe::Wartet {
                    Offen
                } else {
                    Gesperrt
                };
                Bereichsstand::neu(s.grund, "/echt/", befund)
            }
            Ok(None) => Bereichsstand::neu("Echtgeld nicht eingerichtet", "/echt/", Offen),
            Err(_) => Bereichsstand::neu("Echtkonto nicht lesbar", "/echt/", Eingriff),
        }
    };
    (papier, echt)
}

fn uebersicht(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let inhalt = anzeige::baustein(
        d,
        jetzt,
        |s| &mut s.uebersicht,
        true,
        || inhalt(d, u, jetzt),
    )
    .unwrap_or_else(|| {
        r#"<p class="offen">OFFEN · Die Depotstände werden gerade aktualisiert.</p>"#.to_owned()
    });
    format!("{}{}", seiten::marke(&d.start), inhalt)
}

fn spalte(
    d: &Dienst,
    jetzt: Zeitpunkt,
    bericht: &Bereichsstand,
    kurz: Option<&str>,
    ist_echt: bool,
) -> String {
    let (profil, titel, quelle) = if ist_echt {
        ("echt", "Echtgeld", "Handelsbudget ohne Reserve")
    } else {
        ("papier", "Papiergeld", "Internes Papierdepot")
    };
    let werte = kurz.unwrap_or(r#"<dl class="depotwerte"><div><dt>Depotwert</dt><dd>OFFEN</dd></div><div><dt>Bargeld</dt><dd>OFFEN</dd></div><div><dt>Gewinn/Verlust seit Start</dt><dd>OFFEN</dd></div></dl><p class="letzter-auftrag"><strong>Letzter Auftrag</strong> OFFEN</p>"#);
    let vergleich = if kurz.is_some() {
        instrumente::messung(d, jetzt, ist_echt)
    } else {
        instrumente::Messung::offen(if ist_echt {
            "Depotstand fehlt. Echtabgleich prüfen."
        } else {
            "Depotstand fehlt. Internes Papierjournal prüfen. Der IBKR-Abruf ist separat."
        })
    }
    .uebersicht(profil);
    let grund = maskiere(&bericht.text);
    let hilfe = if matches!(bericht.ziel, "/echt/" | "/papier/") {
        String::new()
    } else {
        format!(
            r#"<a id="{profil}-hinweis" href="{}">Ansehen ›</a>"#,
            bericht.ziel
        )
    };
    format!(
        r#"<section id="blick-{profil}" class="depotblick {profil}">
        <div class="titelzeile"><h2><a href="/{profil}/">{titel}</a></h2>
        <a id="{profil}-depot" href="/{profil}/depot">Depot ›</a><a id="{profil}-details" href="/{profil}/" aria-label="{titel} im Detail">Details ›</a></div>
        <p class="bereichsgrund{}">{grund} {hilfe}</p>
        <div class="messwerte"><div><p class="quelle">{quelle}</p>{werte}</div>{vergleich}</div></section>"#,
        bericht.warnung(),
    )
}

fn inhalt(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let (papier, echt) = bereichsstaende(d, jetzt);
    let stand = echtstand::lesen(d, jetzt);
    let echt = spalte(
        d,
        jetzt,
        &echt,
        stand.kurz.as_ref().map(|k| k.html.as_str()),
        true,
    );
    let lage = crate::lagezeile::lesen(d, jetzt);
    let papierwerte = &lage.papier;
    let termin = maskiere(lage.termin.as_deref().unwrap_or("–"));
    let papier = spalte(
        d,
        jetzt,
        &papier,
        papierwerte.as_ref().map(|k| k.html.as_str()),
        false,
    );
    let aufgaben = aufgaben::startseite(d, u, jetzt);
    let daten = d.wurzel.join("daten");
    let tag = jetzt.frankfurt_tag();
    let anmeldung = crate::ib_gateway_start::anmeldung(d, jetzt);
    let abgleich = ibkr_abgleich::anzeigestand(d);
    let kurssperre = seiten::kurssperre_status(&daten, tag);
    crate::mit_live_angaben(d, jetzt, |z, live| {
        let (datenstand, warnung) = if z.lage_veraltet {
            ("Datenstand veraltet", " bereichswarnung")
        } else if z.lage.is_some() {
            ("Datenstand verfügbar", "")
        } else {
            ("Datenstand fehlt", " offen")
        };
        let kopf = betriebskopf::Kopf::aus(
            anmeldung,
            abgleich,
            None,
            live.abgleich,
            jetzt.in_frankfurt().map(|(_, h, m, ..)| (h, m)),
            false,
        );
        let arbeit =
            betriebskopf::taetigkeit(z, tag, kurssperre.is_some(), live.update_sperre, &kopf);
        let zeitstrahl = seiten::zeitstrahl(z, jetzt, live);
        let ki = live.ausblick.map_or_else(String::new, |k| {
            k.kurz(z, jetzt, live.update_sperre.is_some())
        });
        format!(
            r#"<div class="uebersicht">
        <div class="betriebszeile"><p><strong>Aktuell</strong> {}</p><p class="datenquelle{warnung}"><a href="/einrichtung#quellen">Datenbasis</a> · {datenstand}</p></div>
        {echt}{papier}<p class="ereignistermin"><strong>Nächster Börsentermin</strong> {termin}</p>{zeitstrahl}
        <section id="offene-aufgaben">{aufgaben}</section>{ki}</div>"#,
            maskiere(&arbeit)
        )
    })
}

fn startseite(d: &Dienst, u: &dyn Umwelt, abfrage: &str, jetzt: Zeitpunkt) -> Vec<u8> {
    let zeilen = uebersicht(d, u, jetzt);
    let hash = depot_kern::abdruck::sha256_hex(zeilen.as_bytes());
    let inhalt = format!(
        r#"<div id="hauptseite" data-abdruck="{hash}" data-teil="/teil/gemeinsam">{zeilen}</div>"#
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
