//! Die lokale Einrichtung und Bedienung der getrennten Handelsbereiche.

use std::path::Path;

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::bereichshalt;
use depot_lage::html::maskiere;

use crate::http::{self, Anfrage};
use crate::seiten::{self, Betriebsprofil};
use crate::werkbank::Dienst;

pub(super) fn dialogtext(grund: &str) -> String {
    format!(
        "Halt nur für Papier aufheben?\nBei Ja endet der angezeigte Halt ({grund}), bei Nein bleibt er bestehen."
    )
}

fn identitaetsproben(daten: &Path) -> String {
    let papier = "<li>Papier (Port 4002) · <code>run.cmd ibkr papier prüfen</code></li>";
    let (titel, echt) = match Bereich::<Echt>::laden(daten) {
        Ok(Some(_)) => (
            "Prüfe beide Konten",
            "<li>Echtgeld (Port 4001) · <a href=\"/echt/einrichtung#echt-gateway\">Kontoprüfung öffnen</a></li>",
        ),
        Ok(None) => ("Prüfe das Papierkonto", ""),
        Err(_) => {
            return "<p>Echtkonto nicht lesbar.</p><a href=\"/echt/\">Prüfe die Einrichtung</a>"
                .into();
        }
    };
    format!("<details open><summary>{titel}</summary><ul>{papier}{echt}</ul></details>")
}

fn wiederanlauf(d: &Dienst, profil: Betriebsprofil, jetzt: depot_kern::Zeitpunkt) -> String {
    if matches!(profil, Betriebsprofil::Echtgeld) {
        return "<p>Die Aufhebung des Echtgeldhalts braucht einen eigenen persönlichen Freigabebeleg.</p>".into();
    }
    let daten = d.wurzel.join("daten");
    let angebot = match bereichshalt::papier_angebot(&daten, jetzt) {
        Ok(Some(angebot)) => angebot,
        Ok(None) => {
            return match bereichshalt::ist_kontoverwechslung(&daten) {
                Ok(true) => identitaetsproben(&daten),
                Ok(false) => String::new(),
                Err(grund) => format!("<p>{}</p>", maskiere(&grund)),
            };
        }
        Err(grund) => return format!("<p>{}</p>", maskiere(&grund)),
    };
    format!(
        "<form method=\"post\" action=\"/papier/halt-aufheben\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\"><input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <button>Hebe den Halt auf</button></form><p>Bestätige am Windows-Rechner.</p>",
        maskiere(&d.token),
        maskiere(angebot.abdruck()),
    )
}

fn haltbedienung(
    d: &Dienst,
    bereichsdaten: &Path,
    profil: Betriebsprofil,
    jetzt: depot_kern::Zeitpunkt,
) -> String {
    let (name, pfad, stopp) = match profil {
        Betriebsprofil::Papiergeld => ("Papierbereich", "/papier", "Halte Papier an"),
        Betriebsprofil::Echtgeld => ("Echtgeldbereich", "/echt", "Halte Echtgeld an"),
    };
    let token = maskiere(&d.token);
    let daten = d.wurzel.join("daten");
    let haltformular = || {
        format!(
            "<form method=\"post\" action=\"{pfad}/halt\"><input type=\"hidden\" name=\"t\" value=\"{token}\"><button>{stopp}</button></form>"
        )
    };
    let bedienung = match bereichshalt::pruefe(&daten, bereichsdaten) {
        Ok(()) => haltformular(),
        Err(_) if matches!(profil, Betriebsprofil::Papiergeld) => wiederanlauf(d, profil, jetzt),
        Err(grund) => {
            let aktion = if bereichshalt::pruefe_gemeinsam(&daten).is_ok()
                && bereichshalt::ist_bereichshalt(&daten, bereichsdaten) == Ok(false)
            {
                haltformular()
            } else {
                wiederanlauf(d, profil, jetzt)
            };
            let grund = if grund.contains("Kontoart unbekannt")
                || grund.contains("Margin-Konto erkannt")
            {
                let ziel = if crate::echtstand::lesen(d, jetzt).status.konto
                    == crate::echtstand::Kontoschritt::Portal
                {
                    "/aufgaben#echt-kontoart"
                } else {
                    "/aufgaben#echtweg"
                };
                format!(
                    r#" · Echtgeld bleibt gesperrt. Die Kontoart ist nicht als Cash-Konto bestätigt. <a href="{ziel}">Kontoart prüfen</a></p><details id="echt-kontoart-befund"><summary>Technischer Befund</summary>{}</details><p>"#,
                    maskiere(&grund)
                )
            } else if grund == depot_journal::bereich::KONTOART_FEHLT {
                String::new()
            } else {
                format!(" · {}", maskiere(&grund))
            };
            format!("<p role=\"status\"><strong>Halt</strong>{grund}</p>{aktion}")
        }
    };
    format!(
        r#"<section id="bereichshalt"><details id="einzelhalt"><summary>Halt · Handel im {name}</summary>{bedienung}</details></section>"#
    )
}

pub(super) fn papierhalt(d: &Dienst, jetzt: depot_kern::Zeitpunkt) -> String {
    haltbedienung(
        d,
        &d.wurzel.join("daten"),
        Betriebsprofil::Papiergeld,
        jetzt,
    )
}

pub(super) fn papier_anhalten(d: &Dienst, pfad: &str) -> Vec<u8> {
    let daten = d.wurzel.join("daten");
    let ergebnis = if http::papierpfad(pfad) == "/not-halt" {
        bereichshalt::nothalt(&daten)
    } else {
        bereichshalt::setzen(&daten)
    };
    match ergebnis {
        Ok(()) if pfad == "/not-halt" => http::umleitung("/#not-halt"),
        Ok(()) => http::umleitung("/papier/#bereichshalt"),
        Err(grund) => seiten::Seitenbereich::aus_pfad(pfad).fehler(409, &grund),
    }
}

fn fehler(status: u16, grund: &str) -> Vec<u8> {
    seiten::fehler_im_profil(Betriebsprofil::Echtgeld, status, grund)
}

fn seite(d: &Dienst, konto: Option<&str>, pfad: &str, titel: &str, inhalt: &str) -> Vec<u8> {
    http::antwort(
        200,
        super::HTML,
        seiten::echt_unterseite(konto, pfad, titel, inhalt, d.version.as_deref()).as_bytes(),
    )
}

pub(crate) fn echtkontoformular(token: &str) -> String {
    let token = maskiere(token);
    format!(
        "<form method=\"post\" action=\"{EINRICHTUNG}\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
        <label>Echtkontonummer <input name=\"konto\" required autocomplete=\"off\"></label> \
        <button>Echtkonto zuordnen</button></form>"
    )
}

const EINRICHTUNG: &str = "/echt/einrichtung";

pub(super) fn gateway_teil(d: &Dienst) -> String {
    let mut html = seiten::marke(&d.start);
    if let Ok(Some(bereich)) = Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        html.push_str(&echt_gateway_uebersicht(d, &bereich));
    } else {
        html.push_str("<p>Echtkonto nicht lesbar. Bitte Einrichtung neu öffnen.</p>");
    }
    html
}

fn echt_gateway_uebersicht(d: &Dienst, bereich: &Bereich<Echt>) -> String {
    let (offen, kontoart) = if bereich.kontoart_ungelesen() == Ok(true) {
        (
            " open",
            format!("<p>{}</p>", depot_journal::bereich::KONTOART_FEHLT),
        )
    } else {
        ("", String::new())
    };
    let z = d.sperre();
    let art = crate::werkbank::Art::IbkrEchtKontoart;
    let knopf = seiten::auftrag_knopf(&d.token, &z, art, "Kontoart prüfen", false);
    let abgleich = seiten::auftrag_knopf(
        &d.token,
        &z,
        crate::werkbank::Art::IbkrEchtAbgleich,
        "Echtgeld abgleichen",
        false,
    );
    let plan = match bereich.leseautomatik() {
        Ok(true) => ("aus", "Abgleich ausschalten und Handelsfreigabe verwerfen"),
        Ok(false) => ("an", "Automatischen Abgleich einschalten"),
        Err(_) => ("aus", "Unlesbare Einstellung zurücksetzen"),
    };
    let token = maskiere(&d.token);
    let automatik = format!(
        r#"<p>Bei aktiver Zeitplanung einmal beim Dienststart, an Xetra-Handelstagen ab 09:20 Uhr und nach Handelsschluss. Ein Start im jeweiligen Fenster zählt bereits. Für den späteren Handel prüft DepotSchlopf die öffentlichen Prüfbelege auf GitHub. Eine persönliche Freigabe über Aufgaben ist zusätzlich nötig. Der normale Erstabgleich richtet 1.000 € ein. Für 10.000 € die Leseautomatik ausschalten und unter <a href="/aufgaben#echtprofil">Aufgaben</a> den Wechsel bestätigen. Das bestätigte Cash-Konto muss vollständig gedeckt und frei von Positionen, Aufträgen und Ausführungen sein. Eine neue persönliche Signatur ist erforderlich.</p><p>Ohne Leseautomatik entfällt der automatische Schutz offener Kaufreste. Prüfe offene Aufträge direkt bei IBKR.</p><form method="post" action="/echt/leseabgleich"><input type="hidden" name="t" value="{token}"><button name="modus" value="{}">{}</button></form>"#,
        plan.0, plan.1
    );
    let ergebnis = match bereich.letzte_gatewaykontoart() {
        Ok(Some(beleg)) if beleg.ist_cash() && beleg.rohwert.as_deref() == Some("STKCASH") => {
            "<p>Wertpapierbereich als Cash eingestuft (TradingType-S = STKCASH). Das belegt keine Marginfreiheit für andere Kontosegmente.</p>"
        }
        Ok(Some(beleg)) if beleg.ist_cash() => "<p>Cash-Konto bestätigt.</p>",
        _ => "",
    };
    format!(
        "<details id=\"echt-gateway\"{offen}><summary>Prüfen, welches Konto angemeldet ist</summary>\
         {kontoart}{knopf}{ergebnis}<p>Vergleicht Bargeld, Bestände und gemeldete Ausführungen mit dem Journal. Sendet keine Aufträge.</p>{abgleich}{automatik}</details>"
    )
}

pub(super) fn echt_pruefen(
    d: &Dienst,
    formular: &[(String, String)],
    jetzt: depot_kern::Zeitpunkt,
    art: crate::werkbank::Art,
) -> Vec<u8> {
    let aufgaben = art == crate::Art::IbkrEchtAbgleich
        && formular.len() == 3
        && http::feld(formular, "ziel") == Some("aufgaben");
    if !aufgaben && formular.len() != 2 {
        return fehler(400, "Die Gateway-Abfrage erwartet keine weiteren Eingaben.");
    }
    match Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        Ok(Some(_)) => {}
        Ok(None) => return fehler(409, "Ordne zuerst das Echtgeldkonto zu."),
        Err(grund) => return fehler(409, &grund.to_string()),
    }
    match d.von_hand(art, jetzt) {
        Ok(()) if aufgaben => http::umleitung("/aufgaben#echtweg"),
        Ok(()) => http::umleitung("/echt/einrichtung#echt-gateway"),
        Err(grund) => fehler(409, grund),
    }
}

fn profilwechsel(d: &Dienst, f: &[(String, String)]) -> Vec<u8> {
    if f.len() != 3 || http::feld(f, "einsatz") != Some("10000") {
        return fehler(400, "Bestätige den Wechsel auf 10.000 €.");
    }
    let Ok(Some(b)) = Bereich::<Echt>::laden(&d.wurzel.join("daten")) else {
        return fehler(409, "Kein bestätigtes Echtkonto.");
    };
    let Some(stand) = b
        .wechselstand()
        .filter(|s| http::feld(f, "stand") == Some(s.as_str()))
    else {
        return fehler(409, "Stand geändert. Öffne deine Aufgaben erneut.");
    };
    match d.echtprofil_wechseln(stand) {
        Ok(()) => http::umleitung("/aufgaben?m=auftrag#echtweg"),
        Err(grund) => fehler(409, grund),
    }
}

fn leseplan(d: &Dienst, f: &[(String, String)], jetzt: depot_kern::Zeitpunkt) -> Vec<u8> {
    let aufgaben = f.len() == 3 && http::feld(f, "ziel") == Some("aufgaben");
    let an = match (f.len(), http::feld(f, "modus")) {
        (3, Some("an")) if aufgaben => true,
        (2, Some("an")) => true,
        (2, Some("aus")) => false,
        _ => return fehler(400, "Unbekannte Einstellung für den Abgleich."),
    };
    let Ok(Some(b)) = Bereich::<Echt>::laden(&d.wurzel.join("daten")) else {
        return fehler(409, "Kein bestätigtes Echtkonto.");
    };
    // Die Startkarte darf nur eine erstmalige Einrichtung anstoßen.
    // Ein veraltetes Formular darf weder die Prüfung wiederholen noch
    // einen bereits eingerichteten, gestoppten Betrieb neu einschalten.
    if aufgaben && (!start_moeglich(d, &b, jetzt) || b.erster_leseplan().is_err()) {
        return fehler(
            409,
            "Die Startprüfung ist nicht mehr verfügbar. Öffne deine Aufgaben erneut.",
        );
    }
    if !aufgaben && b.setze_leseautomatik(an).is_err() {
        return fehler(409, "Einstellung nicht gespeichert.");
    }
    d.sperre().echt_lesefenster = None;
    if aufgaben {
        http::umleitung("/aufgaben#echtweg")
    } else {
        http::umleitung("/echt/einrichtung#echt-gateway")
    }
}

fn start_moeglich(d: &Dienst, b: &Bereich<Echt>, jetzt: depot_kern::Zeitpunkt) -> bool {
    let daten = d.wurzel.join("daten");
    let bereit = {
        let z = d.sperre();
        z.zeitplan.an
            && z.automatik_fehler().is_none()
            && z.verlauf_vermerkfehler.is_none()
            && !z.neustart
            && z.auftrag_stand(crate::Art::Update).is_none()
            && z.auftrag_stand(crate::Art::IbkrEchtAbgleich).is_none()
            && z.auftrag_stand(crate::Art::IbkrEchtKontoart).is_none()
    };
    bereit
        && !d.update_offen()
        && matches!(
            depot_journal::Journal::eingerichtet(&b.daten().join("journal.txt")),
            Ok(false)
        )
        && bereichshalt::pruefe_gemeinsam(&daten).is_ok()
        && bereichshalt::ist_bereichshalt(&daten, b.daten()) == Ok(false)
        && b.letzte_gatewaykontoart().is_ok_and(|a| {
            a.is_none_or(|a| a.zeit <= jetzt && (a.rohwert.is_none() || a.ist_cash()))
        })
}

fn auftragsstand(d: &Dienst, jetzt: depot_kern::Zeitpunkt) -> String {
    format!(
        r#"<div data-teil="/teil/echtstand">{}</div>"#,
        crate::echtstand::teil(d, jetzt)
    )
}

fn lernbericht(bereich: &Bereich<Echt>, jetzt: depot_kern::Zeitpunkt) -> String {
    let Some(text) = jetzt
        .frankfurt_tag()
        .and_then(|tag| bereich.lernbericht(tag))
    else {
        return "<p>Langzeitlernen · offen. Für den Bericht fehlt ein bestätigter Depotwert der letzten sieben abgeschlossenen Tage oder ein eindeutiger Kontobeleg.</p>".into();
    };
    format!(
        r#"<details open><summary>Langzeitlernen · Echtgeld · Beratungsgrundlage für Maus und Dachs</summary><pre>{}</pre><button type="button" data-protokoll-kopieren>Bericht kopieren</button> <span role="status"></span><p>Nur das Echtjournal zählt. Je Tag gilt der letzte beobachtete Wert. Der Vergleichswert liegt 30 bis 37 Tage zurück. Das Monatsziel darf um höchstens sieben Tage überschritten werden. Je Gruppe zählen mindestens drei vorherige Zeiträume. Vor jeder neuen Beobachtung erhält ein Anstieg die geschätzte Chance (Anstiege + 1) / (Fälle + 2). Die Gegenprobe vergleicht den mittleren quadratischen Fehler in Prozentpunkten zum Quadrat mit der Schätzung über alle Ausgangslagen.</p><p>Diese Ansicht versendet nichts. Externe Erstmeinungen benötigen ein freigegebenes KI-Profil und Budget. Der Handel bleibt regelbasiert.</p></details>"#,
        maskiere(&text)
    )
}

fn echt_leseansicht(
    d: &Dienst,
    daten: &Path,
    pfad: &str,
    jetzt: depot_kern::Zeitpunkt,
) -> Option<Vec<u8>> {
    let (titel, hinweis) = match pfad {
        "/echt/depot" => ("Depot", "Hier siehst du den letzten Echtauftrag."),
        "/echt/gespraeche" => (
            "KI-Gespräche",
            "Für Echtgeld sind noch keine KI-Gespräche verfügbar.",
        ),
        _ => return None,
    };
    let bereich = match Bereich::<Echt>::laden(daten) {
        Ok(bereich) => bereich,
        Err(grund) => return Some(fehler(409, &grund.to_string())),
    };
    let inhalt = if bereich.is_some() && pfad == "/echt/depot" {
        format!(
            r#"{}<p><a href="/echt/gespraeche">Lernbericht für Maus und Dachs</a></p>"#,
            auftragsstand(d, jetzt)
        )
    } else if let Some(b) = &bereich {
        format!("<p>{hinweis}</p>{}", lernbericht(b, jetzt))
    } else {
        format!(r#"<p>{hinweis}</p><p><a href="{EINRICHTUNG}">Echtgeld einrichten</a></p>"#)
    };
    Some(seite(
        d,
        bereich.as_ref().map(Bereich::konto),
        pfad,
        titel,
        &inhalt,
    ))
}

pub(super) fn echt(d: &Dienst, a: &Anfrage, jetzt: depot_kern::Zeitpunkt) -> Vec<u8> {
    let daten = d.wurzel.join("daten");
    match a.methode.as_str() {
        "GET" => {
            if let Some(ansicht) = echt_leseansicht(d, &daten, &a.pfad, jetzt) {
                return ansicht;
            }
            if !matches!(a.pfad.as_str(), "/echt" | "/echt/" | EINRICHTUNG) {
                return fehler(404, "Diese Seite gibt es im Echtgeldbereich nicht.");
            }
            let ki_profil = if a.pfad == EINRICHTUNG {
                format!(
                    "{}<details><summary>Technische Details</summary><p>{}</p></details>{}",
                    crate::echtstand::betriebsstand::generalprobe(d, jetzt),
                    crate::hello::testlink(),
                    crate::ki_einstellungen::echt_einrichtung(d, jetzt.frankfurt_tag()),
                )
            } else {
                String::new()
            };
            match Bereich::<Echt>::laden(&daten) {
                Ok(Some(bereich)) => {
                    let halt = haltbedienung(d, bereich.daten(), Betriebsprofil::Echtgeld, jetzt);
                    let token = maskiere(&d.token);
                    seite(
                        d,
                        Some(bereich.konto()),
                        &a.pfad,
                        "Echtkonto zugeordnet",
                        &format!(
                            "<div class=\"echtkonfiguration\"><div>{}<p>\
                             <a href=\"/papier/einrichtung#echtgeld-nachweise\">Offene Nachweise ansehen</a></p>\
                             {}\
                             <form method=\"post\" action=\"/echt/export\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
                             <button>Herunterladen (ZIP mit Kontobelegen)</button></form></div>\
                             <div data-teil=\"/teil/echt-gateway\">{}</div></div>{halt}{ki_profil}",
                            auftragsstand(d, jetzt),
                            crate::hello::echt_uebersicht(d, bereich.konto(), jetzt),
                            echt_gateway_uebersicht(d, &bereich),
                        ),
                    )
                }
                Ok(None) if a.pfad == EINRICHTUNG => seite(
                    d,
                    None,
                    &a.pfad,
                    "Echtkonto nicht zugeordnet",
                    &format!(
                        "<p><a href=\"/aufgaben#echtkonto\">Deine Aufgaben</a></p>{ki_profil}"
                    ),
                ),
                Ok(None) => seite(
                    d,
                    None,
                    &a.pfad,
                    "Echtgeld nicht eingerichtet",
                    "<p><a href=\"/aufgaben#echtkonto\">Deine Aufgaben</a></p>",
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
                "/echt/profilwechsel" => return profilwechsel(d, &f),
                "/echt/leseabgleich" => return leseplan(d, &f, jetzt),
                EINRICHTUNG => {
                    let konto = http::feld(&f, "konto").unwrap_or_default();
                    return match Bereich::<Echt>::einrichten(&daten, konto) {
                        Ok(_) => http::umleitung("/aufgaben#echtweg"),
                        Err(grund) => fehler(409, &grund.to_string()),
                    };
                }
                "/echt/halt-aufheben" | "/echt/ki-einstellungen" => {
                    return fehler(
                        409,
                        "Diese Echtgeldaktion braucht einen eigenen persönlichen Freigabebeleg.",
                    );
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

#[cfg(test)]
mod tests {
    #[test]
    fn bestaetigung_nennt_grund_bereich_und_beide_folgen() {
        let text = super::dialogtext("Gemeinsamer Not-Halt");
        assert!(text.contains("Halt nur für Papier aufheben?"));
        assert!(text.contains("Bei Ja endet der angezeigte Halt (Gemeinsamer Not-Halt)"));
        assert!(text.contains("bei Nein bleibt er bestehen."));
    }
}
