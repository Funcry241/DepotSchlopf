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
        return seiten::gemeinsamer_fehler(409, "Das Datum für deine Bestätigung ist unklar.");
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
        Err(_) => {
            seiten::gemeinsamer_fehler(409, "Bestätigung fehlgeschlagen. Versuche es erneut.")
        }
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
    bereich: &'static str,
    stand: StandDerAufgabe,
    anleitung: &'static str,
    aktion: String,
}

fn echtgeld_aufgaben() -> [Aufgabe; 3] {
    [
        Aufgabe {
            anker: "windows-hello",
            titel: "Persönliche Bestätigung testen",
            bereich: "Echtgeld",
            stand: StandDerAufgabe::Spaeter,
            anleitung: "Teste Windows Hello oder einen FIDO2-Sicherheitsschlüssel im Browser.",
            aktion: crate::hello::testlink().into(),
        },
        Aufgabe {
            anker: "echtkonto",
            titel: "Echtkonto mit 1.000 €",
            bereich: "Echtgeld",
            stand: StandDerAufgabe::Spaeter,
            anleitung: "Noch nichts zu tun.",
            aktion: "<a href=\"/echt/\">Echtgeldbereich ansehen</a>".into(),
        },
        Aufgabe {
            anker: "echtgeld-ki-budget",
            titel: "Echtgeld-KI-Budget festlegen",
            bereich: "Echtgeld",
            stand: StandDerAufgabe::Spaeter,
            anleitung: "Bestätige Änderungen am Monatsbudget mit Windows Hello oder einem registrierten FIDO2-Sicherheitsschlüssel.",
            aktion: "<a href=\"/echt/einrichtung#ki-einstellungen\">KI-Profil ansehen</a>".into(),
        },
    ]
}

fn karten(aufgaben: &[Aufgabe]) -> String {
    use StandDerAufgabe::{Erledigt, Noetig, Spaeter};
    let mut html = String::from("<section><h2>Deine Aufgaben</h2>");
    if aufgaben.iter().all(|a| a.stand != Noetig) {
        html.push_str("<p>Du musst gerade nichts tun.</p>");
    }
    for stand in [Noetig, Spaeter, Erledigt] {
        for a in aufgaben.iter().filter(|a| a.stand == stand) {
            let (zustand, offen) = match a.stand {
                Noetig => ("Nötig", " open"),
                Spaeter => ("Später", ""),
                Erledigt => ("Erledigt", ""),
            };
            let _ = write!(
                html,
                "<details class=\"aufgabe\" id=\"{}\"{offen}><summary><strong>{}</strong> · {} · {zustand}</summary><p>{}</p>{}</details>",
                a.anker, a.titel, a.bereich, a.anleitung, a.aktion,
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
            "Papier-Gateway nicht verbunden. Starte es und bestätige die Anmeldung in der IBKR-App.",
            ib_gateway_start::aktionen(d, &d.token),
        ),
        Anmeldung::Erledigt => (Erledigt, "Verbunden.", String::new()),
        Anmeldung::Offen => (
            Spaeter,
            "Verbindung noch nicht geprüft.",
            "<a href=\"/papier/einrichtung#ibkr-papier\">Papierabruf prüfen</a>".into(),
        ),
    };
    let gateway = Aufgabe {
        anker: "gateway",
        titel: "IB Gateway anmelden",
        bereich: "Papiergeld",
        stand,
        anleitung,
        aktion,
    };
    let (stand, anleitung, aktion) = match app_beleg(&d.wurzel.join("daten/aufgaben-journal.txt")) {
        Ok(false) => (
            Noetig,
            "Installiere die ntfy-App und erlaube Mitteilungen.",
            format!(
                "<form method=\"post\" action=\"/aufgaben/ntfy-app\"><input type=\"hidden\" name=\"t\" value=\"{}\"><button>App ist installiert</button></form>",
                maskiere(&d.token)
            ),
        ),
        Ok(true) => (Erledigt, "Installiert.", String::new()),
        Err(_) => (
            Spaeter,
            "Gerade nicht lesbar. Lade die Seite neu.",
            String::new(),
        ),
    };
    let app = Aufgabe {
        anker: "ntfy-app",
        titel: "ntfy-App installieren",
        bereich: "Gemeinsam",
        stand,
        anleitung,
        aktion,
    };
    let mut aufgaben = vec![gateway, app];
    aufgaben.extend(echtgeld_aufgaben());
    {
        let z = d.sperre();
        let sperre = crate::update_sperre(d, &z);
        if crate::update_entscheidung_offen(d, &z, sperre.as_ref()) {
            aufgaben.push(Aufgabe {
                anker: "update-entscheidung",
                titel: "Neue Version prüfen",
                bereich: "Gemeinsam",
                stand: Noetig,
                anleitung: "Neue Version bereit.",
                aktion: "<a href=\"/einrichtung#update\">Änderungen ansehen</a>".into(),
            });
        }
        if z.lage.as_ref().is_some_and(|l| l.bild.papierfreigabe_offen) && !z.lage_veraltet {
            aufgaben.push(Aufgabe {
                anker: "papier-entscheidung",
                titel: "Papierfreigabe prüfen",
                bereich: "Papiergeld",
                stand: Noetig,
                anleitung: "Papier-Halt wartet auf deine Entscheidung.",
                aktion: "<a href=\"/papier/einrichtung#papierfreigabe\">Freigabe öffnen</a>".into(),
            });
        }
    }
    let html = seiten::gemeinsamer_rahmen(
        "/aufgaben",
        seiten::meldung(abfrage),
        &karten(&aufgaben),
        d.version.as_deref(),
        &crate::update_leiste(d),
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
            bereich: "Gemeinsam",
            stand: StandDerAufgabe::Erledigt,
            anleitung: "Erledigt.",
            aktion: String::new(),
        }];
        let html = karten(&erledigt);
        assert!(html.contains("Du musst gerade nichts tun."));
        assert!(html.contains("id=\"probe\"><summary>"));
    }
}
