//! Gemeinsamer Einstieg ohne vorausgewähltes Handelskonto.

mod kreis;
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

// Die Ansicht vor dem ersten Seitenaufbau bestimmen. Eine direkte
// Bereichswahl führt weiterhin in den jeweiligen Kreislauf.
fn kreislauf(a: &Anfrage) -> bool {
    let mut bereich = false;
    for teil in a.abfrage.split('&') {
        match teil {
            "startseite=klassisch" => return false,
            "startseite=kreislauf" => return true,
            "bereich=papier" | "bereich=echt" => bereich = true,
            _ => {}
        }
    }
    bereich
        || a.kopf("Cookie").is_some_and(|werte| {
            werte
                .split(';')
                .any(|wert| wert.trim() == "depot_startseite_47410=kreislauf")
        })
}

pub(super) fn get(d: &Dienst, u: &dyn Umwelt, a: &Anfrage, jetzt: Zeitpunkt) -> Option<Vec<u8>> {
    match a.pfad.as_str() {
        "/" if kreislauf(a) => Some(kreis::seite(d, u, &a.abfrage, jetzt)),
        "/" => Some(startseite(d, u, &a.abfrage, jetzt)),
        "/teil/kreislauf" if matches!(a.abfrage.as_str(), "bereich=papier" | "bereich=echt") => {
            anzeige::vor_abruf(d, u, jetzt);
            Some(antwort(
                200,
                HTML,
                kreis::teil(d, u, jetzt, a.abfrage == "bereich=echt").as_bytes(),
            ))
        }
        "/depot" => Some(auswahl(d, "/depot", "Depot", &a.abfrage)),
        "/gespraeche" => Some(auswahl(d, "/gespraeche", "KI-Gespräche", &a.abfrage)),
        "/teil/gemeinsam" => {
            anzeige::vor_abruf(d, u, jetzt);
            Some(antwort(200, HTML, uebersicht(d, u, jetzt).as_bytes()))
        }
        _ => None,
    }
}

pub(super) enum Befund {
    Aus,
    Blau,
    Lauf,
    Fehler,
    Offen,
    Gut,
    Eingriff,
    Handgriff,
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
        if matches!(self.befund, Befund::Eingriff | Befund::Handgriff) {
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
        let befund = match abgleich {
            Anzeigenstand::Noetig
            | Anzeigenstand::GatewayAnmeldung
            | Anzeigenstand::KontoFehltNachHalt => Befund::Handgriff,
            _ => Eingriff,
        };
        Bereichsstand::neu(meldung, pfad, befund)
    } else if papierfreigabe {
        Bereichsstand::neu(
            "Papierfreigabe prüfen",
            "/papier/einrichtung#papierfreigabe",
            Befund::Handgriff,
        )
    } else if let Some((_, meldung, (pfad, _))) = abgleich.meldung() {
        let befund = match abgleich {
            Anzeigenstand::Erfolgreich(tag) if Some(tag) == jetzt.frankfurt_tag() => Gut,
            Anzeigenstand::Erfolgreich(_)
            | Anzeigenstand::JournalBelegt
            | Anzeigenstand::Vorgemerkt => Befund::Blau,
            Anzeigenstand::Laeuft => Befund::Lauf,
            _ => Offen,
        };
        Bereichsstand::neu(meldung, pfad, befund)
    } else if ibkr_papier::konto(d).is_some() {
        Bereichsstand::neu("Papierkonto zugeordnet", "/papier/", Offen)
    } else {
        Bereichsstand::neu(
            "IBKR-Papierkonto nicht eingerichtet",
            "/papier/",
            Befund::Aus,
        )
    };
    let echt = if let Err(grund) = bereichshalt::pruefe(&daten, &daten.join("echt")) {
        Bereichsstand::neu(grund, "/echt/", Eingriff)
    } else {
        match Bereich::<Echt>::laden(&daten) {
            Ok(Some(_)) => {
                let s = crate::echtstand::lesen(d, jetzt).status;
                let befund = if s.ungeklaert() || s.fehler {
                    Eingriff
                } else if s.kopf == "HALT" {
                    Befund::Fehler
                } else if s.freigabe == crate::echtstand::Freigabe::Gueltig {
                    Befund::Freigegeben
                } else if s.offen() || s.freigabe == crate::echtstand::Freigabe::Wartet {
                    if s.kopf == "AUS" {
                        Befund::Aus
                    } else {
                        Befund::Blau
                    }
                } else {
                    Gesperrt
                };
                Bereichsstand::neu(s.grund, "/echt/", befund)
            }
            Ok(None) => Bereichsstand::neu("Echtgeld nicht eingerichtet", "/echt/", Befund::Aus),
            Err(_) => Bereichsstand::neu("Echtkonto nicht lesbar", "/echt/", Eingriff),
        }
    };
    (papier, echt)
}

fn uebersicht(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let inhalt = anzeige::baustein(
        d,
        jetzt,
        crate::anzeige::Baustein::Uebersicht,
        |s| &mut s.uebersicht,
        true,
        || inhalt(d, u, jetzt),
    )
    .unwrap_or_else(|| {
        r#"<p class="offen">OFFEN · Die Depotstände werden gerade aktualisiert.</p>"#.to_owned()
    });
    format!("{}{}", seiten::marke(&d.start), inhalt)
}

// Das Datum des Papierabgleichs steht bereits in Anzeigenstand::Erfolgreich.
// Der kurze Dienstverlauf ist weder kontogebunden noch ein Abschlussbeleg.
fn journalhinweis(s: &echtstand::Anzeige) -> &'static str {
    if s.zugeordnet && !s.fehler && s.abgeglichen() {
        "<br><small>Echtjournal · kein offener Auftrag</small>"
    } else {
        ""
    }
}

fn spalte(
    d: &Dienst,
    jetzt: Zeitpunkt,
    bericht: &Bereichsstand,
    kurz: Option<&crate::depotseite::Kurz>,
    echt: Option<&echtstand::Anzeige>,
) -> String {
    let ist_echt = echt.is_some();
    let (profil, titel, quelle) = if ist_echt {
        ("echt", "Echtgeld", "Handelsbudget ohne Reserve")
    } else {
        ("papier", "Papiergeld", "Internes Papierdepot")
    };
    let werte = kurz.map_or(r#"<dl class="depotwerte"><div><dt>Depotwert</dt><dd>OFFEN</dd></div><div><dt>Bargeld</dt><dd>OFFEN</dd></div><div><dt>Gewinn/Verlust seit Start</dt><dd>OFFEN</dd></div></dl><p class="leise">Depotstand nicht verfügbar</p><p class="letzter-auftrag"><strong>Letzter Auftrag</strong> OFFEN</p>"#, |k| k.html.as_str());
    let vergleich = if kurz.is_some() {
        instrumente::messung(d, jetzt, ist_echt).uebersicht(profil, kurz)
    } else {
        instrumente::Messung::offen(if ist_echt {
            "Depotstand fehlt. Echtabgleich prüfen."
        } else {
            "Depotstand fehlt. Internes Papierjournal prüfen. Der IBKR-Abruf ist separat."
        })
        .uebersicht(profil, None)
    };
    let grund = maskiere(&bericht.text);
    let hinweis = echt.map_or("", journalhinweis);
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
        <div class="messwerte"><div><p class="quelle">{quelle}{hinweis}</p>{werte}</div>{vergleich}</div></section>"#,
        bericht.warnung(),
    )
}

fn inhalt(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let (papier, echt) = bereichsstaende(d, jetzt);
    let stand = echtstand::lesen(d, jetzt);
    let echt = spalte(d, jetzt, &echt, stand.kurz.as_ref(), Some(&stand.status));
    let lage = crate::lagezeile::lesen(d, jetzt);
    let papierwerte = &lage.papier;
    let termin = maskiere(lage.termin.as_deref().unwrap_or("–"));
    let papier = spalte(d, jetzt, &papier, papierwerte.as_ref(), None);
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

// Nur abgeschlossene Läufe aus dem vorhandenen Verlauf, keine freien Protokolltexte.
fn rueckblick(d: &Dienst, jetzt: Zeitpunkt) -> String {
    use std::fmt::Write as _;
    let mut liste = String::new();
    let mut stand = 0;
    let z = d.sperre();
    for a in z
        .verlauf
        .iter()
        .filter(|a| !(a.art == crate::Art::UpdatePruefen && a.erfolg == Some(true)))
        .take(20)
    {
        if let (Some(t), Some(ok)) = (a.ende, a.erfolg) {
            stand = stand.max(t.sekunden());
            let _ = write!(
                liste,
                r#"<li data-ende="{}">{} · {} · {}</li>"#,
                t.sekunden(),
                depot_lage::zeit_text(t),
                maskiere(a.art.name()),
                if ok { "erfolgreich" } else { "fehlgeschlagen" }
            );
        }
    }
    format!(
        r#"<details class="besuchsbericht" data-besuch="{}"><summary data-fach="gemeinsam/laeufe" data-stand="{stand}">Letzte abgeschlossene Läufe</summary><p>Stand beim Öffnen · {} · höchstens 20 Läufe, erfolgreiche Updatesuchen ausgeblendet</p><ul>{liste}</ul></details>"#,
        jetzt.sekunden(),
        depot_lage::zeit_text(jetzt)
    )
}

fn startseite(d: &Dienst, u: &dyn Umwelt, abfrage: &str, jetzt: Zeitpunkt) -> Vec<u8> {
    let zeilen = uebersicht(d, u, jetzt);
    let bericht = rueckblick(d, jetzt);
    let hash = depot_kern::abdruck::sha256_hex(zeilen.as_bytes());
    let inhalt = format!(
        r#"<div id="hauptseite" data-abdruck="{hash}" data-teil="/teil/gemeinsam">{zeilen}</div>{bericht}<details class="statuslegende"><summary>Betriebszustände</summary>
    <p>Aktiv · Automatik läuft. Prüft · Prüfung läuft. Wartet · Zeitpunkt oder Voraussetzung fehlt. Offen · Stand ungeklärt. Gesperrt · Freigabe fehlt. Halt · Eingriff nötig. Aus · Automatik ausgeschaltet oder Konto fehlt.</p>
    <p>Der Betriebszustand ist keine Bestätigung einer Order.</p></details>"#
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
        r##"<section><h2>{titel}</h2><p><a href="#bereichswahl">Oben Papiergeld oder Echtgeld wählen</a></p></section>"##
    );
    let html = seiten::gemeinsamer_rahmen(
        pfad,
        None,
        &inhalt,
        d.version.as_deref(),
        &update_leiste(d),
        ("", ""),
    );
    // Bestehende Papierfilter bleiben auf die Papierseite begrenzt.
    let html = html.replacen(
        &format!(r#"href="/papier{pfad}""#),
        &format!(r#"href="/papier{pfad}{abfrage}""#),
        1,
    );
    antwort(200, HTML, html.as_bytes())
}
