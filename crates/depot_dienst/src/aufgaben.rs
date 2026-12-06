//! Aufgaben, die der Eigentümer am Rechner oder auf dem Handy erledigt.

use std::{fmt::Write as _, path::Path};

use depot_journal::{Journal, JournalFehler, Stand};
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::ib_gateway_start::{self, Anmeldung};
use crate::seiten;
use crate::werkbank::Dienst;

const APP_BELEG: &str = "Otter hat die Installation der ntfy-App bestätigt.";

fn app_installiert(stand: &Stand) -> bool {
    stand
        .beobachtungen()
        .iter()
        .any(|(_, text)| text == APP_BELEG)
}

fn app_beleg(pfad: &Path) -> Result<bool, JournalFehler> {
    if Journal::eingerichtet(pfad)? {
        Journal::pruefe_lesend(pfad, app_installiert)
    } else {
        Ok(false)
    }
}

pub(super) fn app_bestaetigen(d: &Dienst, jetzt: Zeitpunkt) -> Vec<u8> {
    let Some(tag) = jetzt.frankfurt_tag() else {
        return seiten::fehler(409, "Das Datum für deine Bestätigung ist unklar.");
    };
    let pfad = d.wurzel.join("daten/aufgaben-journal.txt");
    // Auch zwei gleichzeitige erste Klicks dürfen nur einen Beleg anlegen.
    let _wache = d.sperre();
    let speichern = || -> Result<(), JournalFehler> {
        if !Journal::eingerichtet(&pfad)? {
            Journal::einrichten(&pfad)?;
        }
        let mut journal = Journal::oeffnen(&pfad)?;
        if !app_installiert(journal.stand()) {
            journal.beobachte(tag, APP_BELEG)?;
        }
        Ok(())
    };
    match speichern() {
        Ok(()) => crate::http::umleitung("/aufgaben#ntfy-app"),
        Err(_) => seiten::fehler(
            409,
            "Deine Bestätigung konnte nicht im Aufgabenjournal gespeichert werden.",
        ),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StandDerAufgabe {
    Noetig,
    Spaeter,
    Erledigt,
}

struct Aufgabe {
    anker: &'static str,
    titel: &'static str,
    stand: StandDerAufgabe,
    anleitung: &'static str,
    aktion: String,
}

fn karten(aufgaben: &[Aufgabe]) -> String {
    use StandDerAufgabe::{Erledigt, Noetig, Spaeter};
    let mut html = String::from("<section><h2>Deine Aufgaben</h2>");
    if aufgaben.iter().all(|a| a.stand == Erledigt) {
        html.push_str("<p>Keine Aufgaben.</p>");
    } else if aufgaben.iter().all(|a| a.stand != Noetig) {
        html.push_str("<p>Im Moment ist kein Schritt nötig.</p>");
    }
    for stand in [Noetig, Spaeter, Erledigt] {
        for a in aufgaben.iter().filter(|a| a.stand == stand) {
            let (zustand, offen) = match a.stand {
                Noetig => ("Nötig", " open"),
                Spaeter => ("Später", " open"),
                Erledigt => ("Erledigt", ""),
            };
            let _ = write!(
                html,
                "<details class=\"aufgabe\" id=\"{}\"{offen}><summary><strong>{}</strong> · {zustand}</summary><p>{}</p>{}</details>",
                a.anker, a.titel, a.anleitung, a.aktion,
            );
        }
    }
    html.push_str("</section>");
    html
}

pub(super) fn seite(d: &Dienst, jetzt: Zeitpunkt, abfrage: &str) -> Vec<u8> {
    use StandDerAufgabe::{Erledigt, Noetig, Spaeter};
    let (stand, anleitung, aktion) = match ib_gateway_start::anmeldung(d, jetzt) {
        Anmeldung::Noetig => (
            Noetig,
            "Das Papier-Gateway nimmt keine Verbindung an. Starte es und prüfe die Anmeldung. Bestätige eine Anmeldeanfrage in der IBKR-App.",
            ib_gateway_start::aktionen(d, &d.token),
        ),
        Anmeldung::Erledigt => (
            Erledigt,
            "Der jüngste Abruf für dein Papierkonto war erfolgreich. Lass das Gateway geöffnet. Falls IBKR später eine neue Anmeldung verlangt, erscheint der Schritt hier wieder.",
            String::new(),
        ),
        Anmeldung::Offen => (
            Spaeter,
            "Für dein Papierkonto fehlt ein aktueller Verbindungsnachweis. Prüfe den Papierabruf in der Einrichtung. Eine nötige Anmeldung erscheint nach dem Prüfergebnis hier.",
            "<a href=\"/einrichtung#ibkr-papier\">Zum Papierabruf</a>".into(),
        ),
    };
    let gateway = Aufgabe {
        anker: "gateway",
        titel: "IB Gateway anmelden",
        stand,
        anleitung,
        aktion,
    };
    let (stand, anleitung, aktion) = match app_beleg(&d.wurzel.join("daten/aufgaben-journal.txt")) {
        Ok(false) => (
            Noetig,
            "Installiere die ntfy-App aus dem App-Store deines Handys. Öffne sie und erlaube Mitteilungen. Bestätige hier die Installation.",
            format!(
                "<form method=\"post\" action=\"/aufgaben/ntfy-app\"><input type=\"hidden\" name=\"t\" value=\"{}\"><button>App ist installiert</button></form>",
                maskiere(&d.token)
            ),
        ),
        Ok(true) => (
            Erledigt,
            "Du hast die Installation auf deinem Handy bestätigt. Für den Empfang braucht die App zusätzlich deinen persönlichen Kanal. Ob eine Meldung ankommt, zeigt ein gesonderter Zustelltest.",
            String::new(),
        ),
        Err(_) => (
            Spaeter,
            "Das Aufgabenjournal lässt sich gerade nicht lesen. Öffne die Seite nach dem laufenden Schreibvorgang erneut. Bleibt der Hinweis bestehen, prüfe die lokale Datensicherung.",
            String::new(),
        ),
    };
    let app = Aufgabe {
        anker: "ntfy-app",
        titel: "ntfy-App installieren",
        stand,
        anleitung,
        aktion,
    };
    let hello = Aufgabe {
        anker: "windows-hello",
        titel: "Windows Hello für Freigaben",
        stand: Spaeter,
        anleitung: "Für Echtgeldfreigaben muss DepotSchlopf deine Identität prüfen können. Die Anbindung für diese Prüfung steht noch aus. Sobald sie verfügbar ist, bestätigst du die Einrichtung am Windows-Rechner.",
        aktion: String::new(),
    };
    let konto = Aufgabe {
        anker: "echtkonto",
        titel: "Echtkonto mit 1.000 €",
        stand: Spaeter,
        anleitung: "Der Echtbereich zeigt, ob dein Konto lokal zugeordnet ist. Ein verlässlicher Nachweis über 1.000 € für den Handel steht noch aus. Über die Aufnahme des Echtgeldhandels entscheidest du gesondert.",
        aktion: "<a href=\"/echt/\">Echtgeldbereich ansehen</a>".into(),
    };
    let mut aufgaben = vec![gateway, app, hello, konto];
    {
        let z = d.sperre();
        let sperre = crate::update_sperre(d, &z);
        if crate::update_entscheidung_offen(d, &z, sperre.as_ref()) {
            aufgaben.push(Aufgabe {
                anker: "update-entscheidung", titel: "Neue Version prüfen", stand: Noetig,
                anleitung: "Eine neue Version steht bereit. Lies die Änderungen in der Einrichtung. Entscheide dort, ob du das Update einspielen möchtest.",
                aktion: "<a href=\"/einrichtung#update\">Zum Update</a>".into(),
            });
        }
        if z.lage.as_ref().is_some_and(|l| l.bild.papierfreigabe_offen) && !z.lage_veraltet {
            aufgaben.push(Aufgabe {
                anker: "papier-entscheidung", titel: "Papierfreigabe prüfen", stand: Noetig,
                anleitung: "Nach dem Papier-Halt wartet eine Entscheidung auf dich. Prüfe die letzte Abrechnung und den Wiederanlauf. Entscheide dann im Windows-Dialog über die Papierfreigabe.",
                aktion: "<a href=\"/einrichtung#papierfreigabe\">Zur Papierfreigabe</a>".into(),
            });
        }
    }
    let html = seiten::rahmen(
        "/aufgaben",
        None,
        seiten::meldung(abfrage),
        &karten(&aufgaben),
        d.version.as_deref(),
        (
            crate::profilkopf(d),
            &crate::betriebsleiste(d, jetzt),
            &crate::update_leiste(d),
        ),
        ("", ""),
    );
    crate::http::antwort(200, crate::HTML, html.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abgeschlossene_liste_bleibt_zugeklappt() {
        let erledigt = [Aufgabe {
            anker: "probe",
            titel: "Bestätigte Aufgabe",
            stand: StandDerAufgabe::Erledigt,
            anleitung: "Erledigt.",
            aktion: String::new(),
        }];
        let html = karten(&erledigt);
        assert!(html.contains("Keine Aufgaben."));
        assert!(html.contains("id=\"probe\"><summary>"));
    }
}
