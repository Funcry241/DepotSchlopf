//! Seitenrahmen für die Übersicht, die Kontobereiche und die Einrichtung. Jeder Text ist maskiert.
//! Das einzige Skript ist `/app.js` (Auffrischen und Verbindungsanzeige).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use depot_kern::{Datum, Zeitpunkt};
use depot_lage::html::{STIL, maskiere};
use depot_lage::{Abhilfe, Ampel, Grenzwert, SchluesselStand, datum_text, ortszeit, zeit_text};

use crate::autostart;
use crate::http::feld;
use crate::kostenschutz;
use crate::otter;
use crate::schluessel::Wer;
use crate::werkbank::{Anlass, Art, Auftrag, Frueher, ZeitplanAbgelehnt, Zustand};
use crate::zeitplan::{Zeitplan, geplante_abrufe, lies_uhrzeit, naechster_fuer, uhrzeit_text};
use crate::zeitstrahl_ki::{self, Aufrufe};

type Datei = std::sync::LazyLock<(String, String)>;
fn mit_abdruck(name: &str, endung: &str, text: &str) -> (String, String) {
    let inhalt = text.replace("\r\n", "\n");
    let hash = depot_kern::abdruck::sha256_hex(inhalt.as_bytes());
    (format!("/{name}-{hash}.{endung}"), inhalt)
}
static SKRIPT: Datei = Datei::new(|| mit_abdruck("app", "js", APP_JS));
static STILPFAD: Datei = Datei::new(|| {
    mit_abdruck(
        "stil",
        "css",
        &[STIL, STIL_DIENST, otter::STIL, crate::schmuck::STIL].join("\n"),
    )
});
pub(super) fn datei(pfad: &str) -> Option<Vec<u8>> {
    if pfad.starts_with("/app-") && pfad == SKRIPT.0 {
        Some(crate::http::statisch(
            "text/javascript; charset=utf-8",
            &SKRIPT.1,
        ))
    } else if pfad.starts_with("/stil-") && pfad == STILPFAD.0 {
        Some(crate::http::statisch(
            "text/css; charset=utf-8",
            &STILPFAD.1,
        ))
    } else {
        None
    }
}

const STIL_DIENST: &str = include_str!("assets/stil.css");

fn passt_zum_auftrag(art: Art, lauf: Art) -> bool {
    lauf == art || (art == Art::Kurse && matches!(lauf, Art::KurseVon(_)))
}

fn aktueller_auftrag(z: &Zustand, art: Art) -> Option<(Art, &'static str)> {
    let lauf = z
        .laufend
        .iter()
        .map(|a| a.art)
        .chain(z.warteschlange.iter().map(|a| a.art))
        .find(|&a| passt_zum_auftrag(art, a))?;
    Some((lauf, z.auftrag_stand(lauf)?))
}

/// Ein Bedienelement zu einem Auftrag und seinem aktuellen Stand.
pub(crate) fn auftrag_knopf(
    token: &str,
    z: &Zustand,
    art: Art,
    text: &str,
    primaer: bool,
) -> String {
    if let Some((lauf, status)) = aktueller_auftrag(z, art) {
        let beschriftung = if lauf == art { text } else { lauf.name() };
        return format!(
            "<button type=\"button\" class=\"{}\" disabled>{} · {status}</button>",
            if status.starts_with("läuft") {
                "laeuft"
            } else {
                "wartet"
            },
            maskiere(beschriftung)
        );
    }
    if z.neustart || z.auftrag_stand(Art::Update).is_some() {
        return format!(
            "<button type=\"button\" disabled>{} · wartet auf Update</button>",
            maskiere(text)
        );
    }
    if art == Art::Simulation && z.simulation_belegt() {
        return format!(
            "<button type=\"button\" disabled>{} · Dienst belegt</button>",
            maskiere(text)
        );
    }
    if matches!(art, Art::Papier | Art::Vorbereiten | Art::Simulation) {
        return bestaetigungslink(art, text, None, primaer);
    }
    let klasse = if primaer { "primaer" } else { "" };
    let ziel = if art == Art::Einrichten {
        "<input type=\"hidden\" name=\"ziel\" value=\"aufgaben\">"
    } else {
        ""
    };
    let id = match art {
        Art::Kurse => " id=\"quellen-kurse\"",
        Art::Termine => " id=\"quellen-termine\"",
        Art::Nachrichten => " id=\"quellen-nachrichten\"",
        Art::IbkrAbgleich => " id=\"papierabgleich-starten\"",
        Art::IbkrKursprobe => " id=\"ibkr-kursprobe-starten\"",
        Art::IbkrNeustartVorschau => " id=\"papierabgleich-bestand-pruefen\"",
        _ => "",
    };
    format!(
        "<form class=\"knopf\" method=\"post\" action=\"/ausfuehren\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"art\" value=\"{}\">\
         {ziel}<button class=\"{klasse}\" type=\"submit\"{id}>{}</button></form>",
        maskiere(token),
        art.kurz(),
        maskiere(text)
    )
}

fn bestaetigungslink(art: Art, text: &str, sha: Option<&str>, primaer: bool) -> String {
    let klasse = if art == Art::Simulation {
        "aktion simulation-start"
    } else if primaer {
        "aktion primaer"
    } else {
        "aktion"
    };
    let stand = sha.map_or_else(String::new, |s| format!("&amp;sha={}", maskiere(s)));
    format!(
        "<a class=\"{klasse}\" href=\"/bestaetigen?art={}{stand}\">{}</a>",
        art.kurz(),
        maskiere(text)
    )
}

const ZEITFENSTER: &str = "von 08:00 bis vor 23:00 Uhr Frankfurter Zeit";
const VORBEREITUNG_HAEUFIGKEIT: &str = depot_lage::html::VORBEREITUNG_HAEUFIGKEIT;

pub(crate) fn auftrag_bestaetigen(
    token: &str,
    art: Art,
    sha: Option<&str>,
    simulationskosten: Result<depot_kern::Cent, &str>,
) -> String {
    let mut simulationspreis = String::new();
    let mut klasse = "primaer";
    let (titel, text, ziel, knopf, nein, haken) = if art == Art::Vorbereiten {
        (
            "Vorbereitung für den nächsten Handelstag",
            format!(
                "<p>Dachs und Maus arbeiten unabhängig. Dabei entstehen keine Orders.</p>\
                     <details><summary>Wann ist die Vorbereitung möglich?</summary><p>{VORBEREITUNG_HAEUFIGKEIT} Möglich {ZEITFENSTER}.</p></details>"
            ),
            "/papier/",
            "Ja, vorbereiten",
            "Nein, Vorbereitung auslassen",
            "Ich gebe echtes KI-Budget für die Vorbereitung frei.".to_owned(),
        )
    } else if art == Art::Simulation {
        let kosten = match simulationskosten {
            Ok(kosten) => kosten,
            Err(grund) => {
                return format!(
                    "<section><h2>KI-Simulation</h2><p role=\"status\">{}</p><a href=\"/neuroschlopf#ki-simulation\">Zurück zur KI-Simulation</a></section>",
                    maskiere(grund)
                );
            }
        };
        klasse = "simulation-start";
        simulationspreis = format!(
            "<input type=\"hidden\" name=\"simulationskosten\" value=\"{}\">",
            kosten.0
        );
        (
            "KI-Simulation",
            "<p>Dachs und Maus beraten anhand der letzten belegten Kurse. Dabei entstehen keine Orders.</p>".to_owned(),
            "/neuroschlopf#ki-simulation",
            "Ja, simulieren",
            "Nein, Budget behalten",
            format!("Ich erlaube eine KI-Reservierung bis {kosten} für diesen Lauf."),
        )
    } else if sha.is_some() {
        (
            "Neue Version",
            "<p>DepotSchlopf sichert deine Papierdaten und prüft das Update vor der Installation.</p>".to_owned(),
            "/einrichtung#update",
            "Ja, Update installieren",
            "Nein, bisherige Version behalten",
            "Ich erlaube den anschließenden Neustart.".to_owned(),
        )
    } else {
        (
            "Papiertag",
            "<p>DepotSchlopf handelt mit Papiergeld.</p>".to_owned(),
            "/papier/",
            "Ja, Papiertag starten",
            "Nein, Handstart auslassen",
            "Ich gebe für verfügbare KI-Beratung echtes KI-Budget frei.".to_owned(),
        )
    };
    let stand = sha.map_or_else(String::new, |sha| {
        format!(
            "<p>Version <code>{0}</code></p><input type=\"hidden\" name=\"sha\" value=\"{0}\">",
            maskiere(sha)
        )
    });
    format!(
        "<section><h2>{titel}</h2>{text}<form method=\"post\" action=\"/ausfuehren\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"art\" value=\"{}\">{stand}{simulationspreis}\
         <label><input type=\"checkbox\" name=\"geprueft\" value=\"ja\" required> {haken}</label>\
         <div class=\"aktionszeile\"><button class=\"{klasse}\" type=\"submit\">{knopf}</button> \
         <a href=\"{ziel}\">{nein}</a></div></form></section>",
        maskiere(token),
        art.kurz()
    )
}

/// Das Bedienelement zu einer Abhilfe des Lagebilds.
fn abhilfe_knopf(token: &str, z: &Zustand, a: Abhilfe, primaer: bool) -> Option<String> {
    match a {
        Abhilfe::JournalEinrichten => Some(auftrag_knopf(
            token,
            z,
            Art::Einrichten,
            Art::Einrichten.name(),
            primaer,
        )),
        Abhilfe::KurseAbrufen => Some(auftrag_knopf(
            token,
            z,
            Art::Kurse,
            Art::Kurse.name(),
            primaer,
        )),
        Abhilfe::Vorbereiten => Some(auftrag_knopf(
            token,
            z,
            Art::Vorbereiten,
            Art::Vorbereiten.name(),
            primaer,
        )),
        Abhilfe::TermineAbrufen => Some(auftrag_knopf(
            token,
            z,
            Art::Termine,
            Art::Termine.name(),
            primaer,
        )),
        Abhilfe::PapiertagStarten => Some(auftrag_knopf(
            token,
            z,
            Art::Papier,
            "Papiertag starten",
            primaer,
        )),
        Abhilfe::SchluesselKursquelle
        | Abhilfe::SchluesselKursquelleUs
        | Abhilfe::SchluesselBerater(_) => {
            Some("<a href=\"/einrichtung#schluessel\">Zugangsdaten prüfen</a>".into())
        }
        Abhilfe::KostenschutzPruefen => {
            Some("<a href=\"/einrichtung#kostenschutz\">Kostenschutz prüfen</a>".into())
        }
        Abhilfe::KurssperrePruefen => {
            Some("<a href=\"/einrichtung#kurssperre\">Kurssperre prüfen</a>".into())
        }
        Abhilfe::Pruefen | Abhilfe::Warten => None,
    }
}

/// Meldungen nach dem gefuehrten Aufheben einer Sperre: `kostenschutz_…` oder `kurssperre_…`.
fn sperr_meldung(code: &str) -> Option<(&'static str, &'static str)> {
    let (sperre, ausgang) = code.split_once('_')?;
    let kurse = match sperre {
        "kostenschutz" => false,
        "kurssperre" => true,
        _ => return None,
    };
    Some(match (ausgang, kurse) {
        ("aufgehoben", false) => (
            "gut",
            "Sperre aufgehoben, Grund festgehalten. Die Reservierung bleibt gebucht; jeder \
             weitere Aufruf durchläuft wieder die Kostenprüfung.",
        ),
        ("aufgehoben", true) => (
            "gut",
            "Kurssperre aufgehoben, Grund festgehalten. Der nächste Abruf holt alle Kurse neu.",
        ),
        ("unbestaetigt", false) => (
            "offen",
            "Nicht aufgehoben: Bitte zuerst bestätigen, dass du die Kosten beim Anbieter geprüft hast.",
        ),
        ("unbestaetigt", true) => (
            "offen",
            "Nicht aufgehoben: Bitte zuerst bestätigen, dass du den Schlüssel der Kursquelle \
             geprüft und bei Bedarf erneuert hast.",
        ),
        ("dialog_unbestaetigt", _) => (
            "leise",
            "Die Sperre bleibt aktiv. Im Windows-Dialog wurde kein Ja erfasst.",
        ),
        ("dialog_belegt", _) => (
            "offen",
            "Nicht aufgehoben: Ein anderer Windows-Freigabedialog ist bereits offen.",
        ),
        ("belegt", _) => (
            "offen",
            "Nicht aufgehoben: Es läuft oder wartet ein Auftrag. Danach erneut versuchen.",
        ),
        ("geaendert", _) => (
            "halt",
            "Nicht aufgehoben: Die Sperre hat sich inzwischen geändert. Bitte den neuen Grund prüfen.",
        ),
        ("frei", false) => ("gut", "Es liegt keine Sperre des Kostenschutzes vor."),
        ("frei", true) => ("gut", "Es liegt keine Kurssperre vor."),
        ("fehler", _) => (
            "halt",
            "Nicht aufgehoben: Datei nicht les- oder schreibbar. Die Sperre gilt weiter.",
        ),
        _ => return None,
    })
}

fn einstellungs_meldung(code: &str) -> Option<(&'static str, &'static str)> {
    Some(match code {
        "papierkonto_gespeichert" => ("gut", "Papierkontonummer gespeichert."),
        "papierkonto_format" => (
            "offen",
            "Gib die Papierkontonummer aus dem IBKR Client Portal ein.",
        ),
        "papierkonto_fehler" => (
            "offen",
            "Papierkontonummer nicht gespeichert. Warte gegebenenfalls auf den laufenden Auftrag und versuche es erneut.",
        ),
        "zeitplan" => (
            "gut",
            "Einstellungen gespeichert. Ob der Zeitplan an oder aus ist, bleibt unverändert.",
        ),
        "zeitplan_gespeichert_an" => (
            "gut",
            "Einstellungen gespeichert und Zeitplan eingeschaltet. DepotSchlopf führt die geplanten Läufe jetzt selbstständig aus, solange der Dienst läuft.",
        ),
        "zeitplan_an" => (
            "gut",
            "Zeitplan eingeschaltet. Die gespeicherten Einstellungen gelten.",
        ),
        "zeitplan_aus" => (
            "gut",
            "Zeitplan ausgeschaltet. Wartende automatische Aufträge wurden entfernt. Laufende Aufträge laufen zu Ende.",
        ),
        "zeitplan_neu_laden" => (
            "offen",
            "Zeitplan unverändert. Bitte lade die Einrichtung neu und wähle die gewünschte Aktion.",
        ),
        "zeitplan_update" => (
            "offen",
            "Zeitplan unverändert. Bitte nach dem automatischen Update erneut speichern. Ausschalten bleibt möglich.",
        ),
        "zeitplan_stand_geaendert" => (
            "offen",
            "Der gespeicherte Zeitplan hat sich inzwischen geändert. Deine Eingaben stehen als Entwurf im Formular. Prüfe den aktuellen Stand, bevor du erneut speicherst.",
        ),
        "zeitplan_kursfenster" => ("halt", "Kursabruf nur zwischen 07:00 und 08:30"),
        "zeitplan_ungueltig" => (
            "halt",
            "Zeitplan nicht gespeichert: Uhrzeit im Format hh:mm. Die übrigen Eingaben stehen \
             noch im Formular.",
        ),
        "zeitplan_einrichtung" => (
            "halt",
            "Zeitplan nicht eingeschaltet: Erst muss die Einrichtung vollständig sein. Was fehlt, \
             steht beim Zeitplan.",
        ),
        "zeitplan_lage" => (
            "offen",
            "Zeitplan nicht eingeschaltet: Der Stand wird gerade neu geprüft. Bitte in ein paar \
             Sekunden den Stand neu laden und erneut einschalten.",
        ),
        "zeitplan_fehler" => (
            "halt",
            "Zeitplan unverändert. Die Datei konnte nicht gespeichert werden.",
        ),
        "autostart_an" => (
            "gut",
            "Autostart eingerichtet. Bei deiner nächsten Windows-Anmeldung erscheint das DepotSchlopf-Symbol neben der Uhr.",
        ),
        "autostart_aus" => ("gut", "Autostart entfernt."),
        "autostart_bestaetigen" => (
            "offen",
            "Autostart unverändert. Setze erst den Haken zur Bestätigung.",
        ),
        "autostart_fehler" => (
            "halt",
            "Autostart unverändert. Prüfe den Stand unten. Falls er sich ändern lässt, versuche es erneut.",
        ),
        _ => return None,
    })
}

/// Feste Meldungen nach einem Formular; nur bekannte Kennungen erscheinen.
pub fn meldung(abfrage: &str) -> Option<(&'static str, &'static str)> {
    let code = abfrage
        .split('&')
        .find_map(|p| p.strip_prefix("m="))
        .unwrap_or_default();
    if let Some(grund) = vorbereitung_meldung(code) {
        return Some(("offen", grund));
    }
    if let Some(m) = sperr_meldung(code)
        .or_else(|| einstellungs_meldung(code))
        .or_else(|| auftrags_meldung(code))
    {
        return Some(m);
    }
    Some(match code {
        "split_gebucht" => ("gut", "Split in Journal und Papierkonto gebucht."),
        "splitverdacht_entwarnt" => ("gut", "Geprüfter Fehlalarm im Journal belegt."),
        "modelltest" => (
            "gut",
            "Modelltest eingereiht. Ergebnis im Verlauf. Öffne danach das KI-Profil erneut.",
        ),
        "ki_einstellungen_gespeichert" => ("gut", "KI-Einstellungen gespeichert."),
        "gatewayprogramm_gesetzt" => (
            "gut",
            "Der Programmpfad für das IB Gateway ist gespeichert.",
        ),
        "gatewayprogramm_abgebrochen" => ("leise", "Die Auswahl wurde abgebrochen."),
        "bereichshalt_aufgehoben" => (
            "gut",
            "Der bestätigte Halt im Papierbereich ist aufgehoben.",
        ),
        "bereichshalt_nicht_bestaetigt" => ("offen", "Nicht bestätigt. Der Halt bleibt bestehen."),
        "bereichshalt_dialog_belegt" => ("offen", "Schließe zuerst den offenen Windows-Dialog."),
        "gateway_gestartet" => (
            "gut",
            "Öffne das Gateway-Fenster, melde dich im Paper-Trading an und bestätige bei Bedarf am Handy.",
        ),
        "sicherung_ziel" => ("gut", "Sicherungsziel gespeichert."),
        "sicherung_aus" => ("gut", "Sicherung ausgeschaltet."),
        "auftrag" => ("gut", "Auftrag eingereiht. Er steht unter Tätigkeit."),
        "auftrag_belegt" => (
            "offen",
            "Nicht eingereiht: Dieser Auftrag läuft oder wartet schon, ist gerade erst fertig \
             geworden, oder es warten bereits zu viele. \
             Deine Anfrage ist angekommen. Nichts wurde doppelt gestartet; unter Tätigkeit steht, was läuft.",
        ),
        "schluessel" => (
            "gut",
            "Schlüssel in der Anmeldeinformationsverwaltung gespeichert. Er gilt ab dem nächsten Lauf.",
        ),
        "schluessel_protokoll" => (
            "offen",
            "Schlüssel gespeichert, aber das Anbieterprotokoll war nicht schreibbar. Der Stand \
             zeigt bis zum nächsten Aufruf den alten Befund.",
        ),
        "schluessel_ungueltig" => (
            "halt",
            "Schlüssel nicht gespeichert: Länge oder Zeichen passen nicht. Dein bisheriger Eintrag bleibt unverändert. Bitte gib den Schlüssel nach der Regel in seiner Zeile erneut ein; er wird zu deinem Schutz nicht auf der Fehlerseite ausgegeben.",
        ),
        "schluessel_fehler" => (
            "halt",
            "Schlüssel nicht gespeichert: Die Anmeldeinformationsverwaltung hat abgelehnt.",
        ),
        "dialogtest_ja" => ("gut", "Dialogtest: Ja. Es wurde nichts freigegeben."),
        "dialogtest_nein" => ("gut", "Dialogtest: Nein. Es wurde nichts freigegeben."),
        "sicherung_dialog_abgebrochen" => (
            "leise",
            "Die Ordnerwahl wurde geschlossen. Das Sicherungsziel bleibt unverändert.",
        ),
        "dialogtest_fehler" => ("offen", "Der Windows-Dialog konnte nicht geöffnet werden."),
        "dialogtest_belegt" => ("offen", "Es ist bereits ein Freigabedialog geöffnet."),
        "papierfreigabe_ok" => (
            "gut",
            "Papierhandel freigegeben. Die neue Verlustmessung beginnt beim bestätigten Bargeld. Der nächste reguläre Papiertag kann wieder handeln.",
        ),
        "papierfreigabe_unbestaetigt" => (
            "leise",
            "Die Sperre bleibt aktiv. Zur Freigabe bestätigst du im Formular und im Windows-Dialog.",
        ),
        "papierfreigabe_belegt" => (
            "offen",
            "Die Sperre gilt weiter. Warte, bis der laufende oder wartende Auftrag abgeschlossen ist.",
        ),
        "papierfreigabe_geaendert" => (
            "halt",
            "Der Journalstand hat sich geändert. Lade die Einrichtung neu und prüfe die aktuellen Beträge.",
        ),
        "papierfreigabe_fehler" => (
            "halt",
            "Die Freigabe konnte nicht bestätigt werden. Lade die Einrichtung neu und prüfe Journal und Papierkonto.",
        ),
        _ => return None,
    })
}

fn auftrags_meldung(code: &str) -> Option<(&'static str, &'static str)> {
    Some(match code {
        "papier_bestaetigen" => (
            "offen",
            "Papiertag unverändert. Öffne den Bestätigungsschritt und setze den Haken.",
        ),
        "simulation_bestaetigen" => (
            "offen",
            "Die KI-Simulation wurde nicht gestartet. Öffne den Bestätigungsschritt und bestätige den möglichen Verbrauch von KI-Budget.",
        ),
        "simulation_belegt" => (
            "offen",
            "Die KI-Simulation wurde nicht gestartet. Es läuft oder wartet bereits ein Auftrag, oder der Dienst startet nach einem Update neu.",
        ),
        "update_bestaetigen" => (
            "offen",
            "Update unverändert. Öffne den Bestätigungsschritt und setze den Haken.",
        ),
        "update_suche" => (
            "offen",
            "Kein passendes Update zur Bestätigung. Suche erneut nach einem Update.",
        ),
        "update_dialog" => (
            "leise",
            "Den Stand der Freigabe siehst du im Abschnitt Update.",
        ),
        "update_dialog_fehler" => (
            "offen",
            "Das Freigabefenster konnte nicht gestartet werden.",
        ),
        "update_dialog_belegt" => (
            "leise",
            "Ein anderes Freigabefenster ist noch offen. Schließe es, bevor du dieses Angebot freigibst.",
        ),
        "update_freigabe_fehlt" => ("leise", "Gib zuerst die Abhängigkeiten unter Update frei."),
        "update" => ("offen updateauftrag", "Auftragsstand wird geprüft …"),
        "updatesuche_eingereiht" => (
            "gut",
            "Updatesuche eingereiht. Das Ergebnis erscheint im Abschnitt Update.",
        ),
        "update_echt_offen" => (
            "offen",
            "Update nicht gestartet. Ein Echtgeldauftrag ist noch offen oder sein Stand ist unklar. Prüfe den Echtgeldabgleich.",
        ),
        "update_belegt" => (
            "offen",
            "Update nicht eingereiht: Es geht nur, wenn kein anderer Auftrag läuft oder wartet.",
        ),
        "updatesuche_belegt" => (
            "offen",
            "Updatesuche nicht eingereiht. Sie läuft oder wartet schon, ist gerade erst fertig geworden, die Warteschlange ist voll oder ein Update wird eingespielt. Den Stand siehst du unter Update.",
        ),
        _ => return None,
    })
}

fn vorbereitung_meldung(code: &str) -> Option<&'static str> {
    Some(match code {
        "vorbereitung_bestaetigen" => "Bitte bestätige zuerst die Vorbereitung und ihre KI-Kosten.",
        "vorbereitung_update" => {
            "Das Update wird noch geprüft. Die Vorbereitung ist erst nach bestätigtem Update verfügbar."
        }
        "vorbereitung_quellen" => {
            "Bitte für die automatische Vorbereitung auch die Schlagzeilen einschalten. Deine Eingaben sind noch nicht gespeichert."
        }
        "vorbereitung_uhrzeit" => {
            "Vorbereitung ist von 08:00 bis vor 23:00 Uhr Frankfurter Zeit möglich."
        }
        "vorbereitung_handelstag" => {
            "Heute ist Handelstag. Eine Vorbereitung gibt es nur an börsenfreien Tagen."
        }
        "vorbereitung_begonnen" => {
            "Vorbereitung heute bereits begonnen. DepotSchlopf fragt die KI heute dafür nicht erneut."
        }
        _ => return None,
    })
}

/// Feste Abhilfe direkt neben der Rückmeldung; niemals Eingabewerte als Ziel verwenden.
pub fn meldungs_aktion(abfrage: &str) -> (&'static str, &'static str) {
    let code = abfrage
        .split('&')
        .find_map(|p| p.strip_prefix("m="))
        .unwrap_or_default();
    match code {
        "zeitplan" | "zeitplan_an" | "zeitplan_gespeichert_an" | "zeitplan_aus" => {
            ("/papier/einrichtung#zeitplan", "Zeitplan ansehen")
        }
        "zeitplan_ungueltig"
        | "zeitplan_kursfenster"
        | "zeitplan_update"
        | "zeitplan_stand_geaendert"
        | "zeitplan_fehler"
        | "vorbereitung_quellen" => ("#zeitplan", "Zeitplan und Eingaben ansehen"),
        "zeitplan_lage" | "zeitplan_einrichtung" => ("#zeitplan", "Einrichtung prüfen"),
        "zeitplan_neu_laden" => ("/papier/einrichtung#zeitplan", "Einrichtung neu laden"),
        "simulation_belegt" => (
            "/papier/#taetigkeit",
            "Laufende und wartende Aufträge ansehen",
        ),
        "simulation_bestaetigen" => ("/neuroschlopf#ki-simulation", "Zur KI-Simulation"),
        "updatesuche_eingereiht" => ("#update", "Updatesuche ansehen"),
        "schluessel" | "schluessel_protokoll" | "schluessel_ungueltig" | "schluessel_fehler" => {
            ("/einrichtung#schluessel", "Zugangsdaten prüfen")
        }
        "update_suche" | "updatesuche_belegt" | "update_bestaetigen" | "vorbereitung_update" => {
            ("/einrichtung#update", "Zum Update")
        }
        "papier_bestaetigen" => (
            "/bestaetigen?art=papier",
            "Papiertag ansehen und bestätigen",
        ),
        "vorbereitung_bestaetigen" => (
            "/bestaetigen?art=vorbereiten",
            "Vorbereitung ansehen und bestätigen",
        ),
        "auftrag" | "auftrag_belegt" | "update" | "update_belegt" => {
            ("/papier/#taetigkeit", "Auftrag und Ergebnis ansehen")
        }
        c if c.starts_with("kostenschutz_") => ("/einrichtung#kostenschutz", "Kostenschutz prüfen"),
        c if c.starts_with("kurssperre_") => ("/einrichtung#kurssperre", "Kurssperre prüfen"),
        c if c.starts_with("papierfreigabe_") => (
            "/papier/einrichtung#papierfreigabe",
            "Papierfreigabe prüfen",
        ),
        c if c.starts_with("autostart_") => ("/einrichtung#autostart", "Autostart prüfen"),
        c if c.starts_with("dialogtest_") => {
            ("/papier/einrichtung#papierdialog-test", "Zum Dialogtest")
        }
        _ => ("", ""),
    }
}

/// Die durch den Anfragepfad ausgewählte Ansicht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Betriebsprofil {
    Papiergeld,
    Echtgeld,
}

impl Betriebsprofil {
    /// Nur das vollständige Pfadsegment „echt“ wählt den Echtgeldbereich.
    pub fn aus_pfad(pfad: &str) -> Self {
        if pfad == "/echt" || pfad.starts_with("/echt/") {
            Self::Echtgeld
        } else {
            Self::Papiergeld
        }
    }

    fn beschriftung(self) -> (&'static str, &'static str) {
        match self {
            Self::Papiergeld => ("papiergeld", "Papiergeld"),
            Self::Echtgeld => ("echtgeld", "Echtgeld"),
        }
    }

    fn anderes(self) -> Self {
        match self {
            Self::Papiergeld => Self::Echtgeld,
            Self::Echtgeld => Self::Papiergeld,
        }
    }

    fn startseite(self) -> &'static str {
        match self {
            Self::Papiergeld => "/papier/",
            Self::Echtgeld => "/echt/",
        }
    }
}

/// Der Rahmen einer Seite oder Fehlerantwort, unabhängig von der Auftragsroute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seitenbereich {
    Gemeinsam,
    Geld(Betriebsprofil),
}

impl Seitenbereich {
    pub fn aus_pfad(pfad: &str) -> Self {
        let profil = Betriebsprofil::aus_pfad(pfad);
        if matches!(profil, Betriebsprofil::Echtgeld) {
            return Self::Geld(profil);
        }
        let papierpfad = crate::http::papierpfad(pfad);
        if matches!(
            papierpfad,
            "/aufgaben"
                | "/aufgaben/ntfy-app"
                | "/neuroschlopf"
                | "/autostart"
                | "/gemini"
                | "/schluessel"
                | "/sicherung-ziel"
        ) || papierpfad.starts_with("/neuroschlopf/")
        {
            return Self::Gemeinsam;
        }
        if papierpfad != pfad
            || matches!(
                pfad,
                "/ausfuehren"
                    | "/bestaetigen"
                    | "/export"
                    | "/gespraeche/rohtext"
                    | "/halt"
                    | "/halt-aufheben"
                    | "/ki-einstellungen"
                    | "/mindesteinsatz"
                    | "/papierdialog-test"
                    | "/papierfreigabe"
                    | "/protokoll"
                    | "/protokoll.txt"
                    | "/splitverdacht"
                    | "/zeitplan"
            )
            || pfad.starts_with("/ibkr-")
            || pfad.starts_with("/ib-gateway/")
        {
            Self::Geld(profil)
        } else {
            Self::Gemeinsam
        }
    }

    pub fn fehler(self, status: u16, text: &str) -> Vec<u8> {
        match self {
            Self::Gemeinsam => gemeinsamer_fehler(status, text),
            Self::Geld(profil) => fehler_im_profil(profil, status, text),
        }
    }
}

/// Angaben des ausgewählten Bereichs für die Kopfzeile.
#[derive(Debug)]
pub struct Profilkopf {
    profil: Betriebsprofil,
    konto: Option<String>,
}

fn kontoendung(konto: &str) -> &str {
    let letzte_fuenf = konto.as_bytes().iter().rev().take(5);
    (letzte_fuenf.filter(|b| b.is_ascii_digit()).count() == 5)
        .then(|| konto.get(konto.len().saturating_sub(4)..))
        .flatten()
        .unwrap_or_default()
}

pub(crate) fn maskierte_kontonummer(konto: &str) -> String {
    format!("••••{}", kontoendung(konto))
}

impl Profilkopf {
    /// `konto` stammt aus dem angezeigten Bereich.
    pub fn neu(profil: Betriebsprofil, konto: Option<&str>) -> Self {
        let konto = konto.map(|konto| match profil {
            Betriebsprofil::Papiergeld => maskierte_kontonummer(konto),
            Betriebsprofil::Echtgeld => format!("U…{}", kontoendung(konto)),
        });
        Self { profil, konto }
    }

    fn html(&self, hier: &str) -> String {
        let (_, aktiv) = self.profil.beschriftung();
        let anderes = self.profil.anderes();
        let (_, inaktiv) = anderes.beschriftung();
        let ziel = profilziel(anderes, hier);
        let mitte = match hauptabschnitt(hier) {
            path @ ("/depot" | "/gespraeche" | "/einrichtung") => path,
            _ => "/",
        };
        let aktiv = format!("<strong aria-current=\"true\">{aktiv}</strong>");
        let inaktiv = format!("<a href=\"{ziel}\">{inaktiv}</a>");
        let (papier, echt) = match self.profil {
            Betriebsprofil::Papiergeld => (aktiv, inaktiv),
            Betriebsprofil::Echtgeld => (inaktiv, aktiv),
        };
        let aufgaben = match self.profil {
            Betriebsprofil::Echtgeld => {
                "<a href=\"/aufgaben#echtkonto\">Aufgaben zum Echtkonto</a>"
            }
            Betriebsprofil::Papiergeld => "",
        };
        let konto = match self.profil {
            Betriebsprofil::Papiergeld => {
                let stand = self.konto.as_deref().unwrap_or("nicht eingerichtet");
                format!("<span class=\"profilkonto\">IBKR-Papierkonto · {stand}</span>")
            }
            Betriebsprofil::Echtgeld => self.konto.as_ref().map_or_else(String::new, |konto| {
                format!("<span class=\"profilkonto\">IBKR-Echtkonto · {konto}</span>")
            }),
        };
        format!(
            "<div class=\"profilkopf\"><nav class=\"profilwahl\" id=\"bereichswahl\" aria-label=\"Ansicht wählen\">\
             {papier}{echt}</nav><a class=\"mittelstellung\" href=\"{mitte}\">Gemeinsam</a>{konto}{aufgaben}</div>"
        )
    }
}

fn profilziel(profil: Betriebsprofil, hier: &str) -> &'static str {
    let (depot, gespraeche) = bereichslinks(Some(profil));
    match hauptabschnitt(hier) {
        "/depot" => depot,
        "/gespraeche" => gespraeche,
        "/einrichtung" => match profil {
            Betriebsprofil::Papiergeld => "/papier/einrichtung",
            Betriebsprofil::Echtgeld => "/echt/einrichtung",
        },
        _ => profil.startseite(),
    }
}

fn neutral(hier: &str) -> String {
    let papier = profilziel(Betriebsprofil::Papiergeld, hier);
    let echt = profilziel(Betriebsprofil::Echtgeld, hier);
    format!(
        r#"<div class="profilkopf neutral"><nav class="profilwahl" id="bereichswahl" aria-label="Ansicht wählen" tabindex="-1"><a href="{papier}">Papiergeld</a><a href="{echt}">Echtgeld</a></nav><p class="gemeinsam-kopf">Gemeinsam</p></div>"#
    )
}

fn bereichslinks(profil: Option<Betriebsprofil>) -> (&'static str, &'static str) {
    match profil {
        Some(Betriebsprofil::Papiergeld) => ("/papier/depot", "/papier/gespraeche"),
        Some(Betriebsprofil::Echtgeld) => ("/echt/depot", "/echt/gespraeche"),
        None => ("/depot", "/gespraeche"),
    }
}

fn hauptabschnitt(hier: &str) -> &str {
    match hier {
        "/papier/depot" | "/echt/depot" => "/depot",
        "/papier/gespraeche" | "/echt/gespraeche" => "/gespraeche",
        "/papier/einrichtung" | "/echt/einrichtung" | "/aufgaben" => "/einrichtung",
        pfad if pfad.starts_with("/neuroschlopf/") => "/neuroschlopf",
        pfad => pfad,
    }
}

fn hauptlinks(hier: &str, profil: Option<Betriebsprofil>) -> String {
    let (depot, gespraeche) = bereichslinks(profil);
    // Auf den Bereichsseiten führt die Taste zurück zur gemeinsamen Übersicht.
    let uebersicht = match hier {
        "/papier/" | "/echt" | "/echt/" => "Zur Übersicht",
        _ => "Übersicht",
    };
    let hier = hauptabschnitt(hier);
    let link = |abschnitt, pfad, text| {
        let aktuell = if abschnitt == hier {
            " aria-current=\"page\""
        } else {
            ""
        };
        format!("<a href=\"{pfad}\"{aktuell}>{text}</a>")
    };
    format!(
        "{}{}{}{}{}",
        link("/", "/", uebersicht),
        link("/depot", depot, "Depot"),
        link("/gespraeche", gespraeche, "KI-Gespräche"),
        link("/neuroschlopf", "/neuroschlopf", "NeuroSchlopf"),
        link("/einrichtung", "/einrichtung", "Einrichtung")
    )
}

pub(crate) fn echt_unterseite(
    konto: Option<&str>,
    hier: &str,
    titel: &str,
    inhalt: &str,
    commit: Option<&str>,
) -> String {
    rahmen_mit_kopf(
        hier,
        None,
        None,
        (Some(titel), inhalt),
        commit,
        (
            Some((Profilkopf::neu(Betriebsprofil::Echtgeld, konto), "")),
            "",
        ),
        ("", ""),
    )
}

pub(crate) fn gemeinsamer_rahmen(
    hier: &str,
    meldung: Option<(&str, &str)>,
    inhalt: &str,
    commit: Option<&str>,
    update: &str,
    hilfe: (&str, &str),
) -> String {
    rahmen_mit_kopf(
        hier,
        None,
        meldung,
        (None, inhalt),
        commit,
        (None, update),
        hilfe,
    )
}

/// Der Seitenrahmen. `teil` ist der Pfad, mit dem `/app.js` den ganzen Inhalt regelmaessig neu
/// laedt; ohne `teil` erneuert es nur einen Bereich mit `data-teil` im Inhalt (falls vorhanden).
pub fn rahmen(
    hier: &str,
    teil: Option<&str>,
    meldung: Option<(&str, &str)>,
    inhalt: &str,
    commit: Option<&str>,
    kopf: (Profilkopf, &str, &str),
    hilfe: (&str, &str),
) -> String {
    let (profil, betrieb, update) = kopf;
    let gemeinsam =
        matches!(hier, "/aufgaben" | "/neuroschlopf") || hier.starts_with("/neuroschlopf/");
    let bereich = (!gemeinsam).then_some((profil, betrieb));
    rahmen_mit_kopf(
        hier,
        teil,
        meldung,
        (None, inhalt),
        commit,
        (bereich, update),
        hilfe,
    )
}

pub(super) fn live_rahmen(
    meldung: Option<(&str, &str)>,
    inhalt: &str,
    commit: Option<&str>,
    kopf: (Profilkopf, &str, &str),
    hilfe: (&str, &str),
) -> String {
    let (profil, betrieb, update) = kopf;
    rahmen_mit_kopf(
        "/papier/",
        None,
        meldung,
        (None, inhalt),
        commit,
        (Some((profil, betrieb)), update),
        hilfe,
    )
}

fn versionsanzeige(commit: Option<&str>) -> String {
    commit.map_or_else(
        || {
            format!(
                "<span class=\"version leise\">Version {} · <a href=\"/einrichtung#update\" title=\"Grund und nächste Schritte\">Commit unbekannt</a></span>",
                env!("CARGO_PKG_VERSION")
            )
        },
        |sha| {
            format!(
                "<span class=\"version leise\" title=\"{}\">Version {}</span>",
                maskiere(sha),
                maskiere(crate::rueckfall::kurz(sha))
            )
        },
    )
}

fn verlauf(profil: Option<Betriebsprofil>) -> String {
    let (name, art) = match profil {
        Some(Betriebsprofil::Papiergeld) => ("Papiergeld", "papier"),
        Some(Betriebsprofil::Echtgeld) => ("Echtgeld", "echt"),
        None => return String::new(),
    };
    format!(
        r#"<div class="nachlesen"><details id="chronik" data-lesefach><summary>Chronik · {name}</summary><div data-teil="/teil/chronik?profil={art}">Chronik beim Öffnen laden</div></details><details id="auswertung" data-lesefach><summary>Warum? und Rückblick · {name}</summary><div data-teil="/teil/auswertung?profil={art}">Rückblick beim Öffnen laden</div></details></div>"#
    )
}

fn messung(profil: Option<Betriebsprofil>) -> &'static str {
    match profil {
        Some(Betriebsprofil::Papiergeld) => {
            r#"<div class="instrumente" tabindex="0" aria-label="Instrumente" role="group" data-teil="/teil/instrumente?profil=papier"><!--MESSUNG-papier--></div>"#
        }
        Some(Betriebsprofil::Echtgeld) => {
            r#"<div class="instrumente" tabindex="0" aria-label="Instrumente" role="group" data-teil="/teil/instrumente?profil=echt"><!--MESSUNG-echt--></div>"#
        }
        None => "",
    }
}

fn rahmen_mit_kopf(
    hier: &str,
    teil: Option<&str>,
    meldung: Option<(&str, &str)>,
    (seitentitel, inhalt): (Option<&str>, &str),
    commit: Option<&str>,
    (bereich, update): (Option<(Profilkopf, &str)>, &str),
    hilfe: (&str, &str),
) -> String {
    let profil = bereich.as_ref().map(|(kopf, _)| kopf.profil);
    let (profildaten, profilwahl) = bereich.as_ref().map_or_else(
        || (String::new(), neutral(hier)),
        |(kopf, _)| {
            let (name, _) = kopf.profil.beschriftung();
            (format!(" data-betriebsprofil=\"{name}\""), kopf.html(hier))
        },
    );
    let links = hauptlinks(hier, profil);
    let ansicht = crate::lagezeile::ansicht(hier, profil);
    let statuspanel = crate::statuspanel::rahmen(profil);
    let messung = messung(profil);
    let mut s = String::with_capacity(inhalt.len().saturating_add(4096));
    let version = versionsanzeige(commit);
    let papier_live = hier == "/papier/";
    let skript = &SKRIPT.0;
    let stil = &STILPFAD.0;
    let titel = seitentitel.map(maskiere);
    let dokumenttitel = titel.as_ref().map_or_else(
        || "DepotSchlopf".into(),
        |titel| format!("{titel} · DepotSchlopf"),
    );
    let marken_tag = if titel.is_some() { "div" } else { "h1" };
    let (herz, figuren) = (crate::schmuck::HERZ, crate::schmuck::figuren());
    let _ = write!(
        s,
        "<!doctype html><html lang=\"de\"{profildaten}><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{dokumenttitel}</title><link rel=\"preload\" as=\"script\" href=\"{skript}\"><link rel=\"stylesheet\" href=\"{stil}\"></head><body data-takt>\
         <div id=\"getrennt\" class=\"banner\" hidden>Verbindung zu DepotSchlopf unterbrochen. \
         Die Seite verbindet sich automatisch neu. Prüfe bei Bedarf das Startprotokoll (daten/start.log) \
         über das Symbol neben der Uhr.</div>\
         <p id=\"neuverbinden\" hidden><a id=\"neuverbinden-link\" class=\"aktion\" href=\"/einrichtung\">Einrichtung neu laden</a> · Prüfe deine Eingaben vorher. Beim Verlassen fragt dein Browser wegen ungespeicherter Änderungen nach.</p><main>\
         <div id=\"update-hinweis\" data-teil=\"/teil/update-hinweis\" role=\"status\" aria-live=\"polite\">{update}</div>\
         <header class=\"seitenkopf\"><div class=\"kopfrahmen\">\
         <div class=\"nav-kopf\"><{marken_tag} class=\"nav-marke\">{herz}<a class=\"nav-logo\" href=\"/\" aria-label=\"DepotSchlopf – Startseite\">{logo}</a></{marken_tag}><div class=\"nav-status\">{version}</div></div>\
         {profilwahl}<div class=\"frontwerte\" data-teil=\"/teil/front\"><!--WERTE--></div><!--STOPP-->{messung}</div>\
         <details id=\"mehr\"><summary>Mehr</summary><div class=\"innen\">{figuren}<div data-teil=\"/teil/klappe\"><!--KLAPPE--></div></div>{statuspanel}{verlauf}</details>\
         <nav aria-label=\"Hauptnavigation\"><div class=\"nav-seiten\">{links}</div></nav></header><aside class=\"lagezeile\" aria-label=\"Auf einen Blick\" data-teil=\"/teil/lage?seite={ansicht}\"><!--LAGE-{ansicht}--></aside>",
        logo = crate::front::LOGO,
        verlauf = verlauf(profil),
    );
    if let Some((klasse, text)) = meldung {
        let _ = write!(
            s,
            "<section role=\"status\" class=\"meldung {klasse}\">{}</section>",
            maskiere(text)
        );
        if !hilfe.0.is_empty() {
            let ziel = if hier == "/einrichtung" {
                hilfe.0.strip_prefix("/einrichtung").unwrap_or(hilfe.0)
            } else {
                hilfe.0
            };
            let _ = write!(
                s,
                "<p class=\"meldungs-aktion\"><a class=\"aktion primaer\" href=\"{}\">{}</a></p>",
                maskiere(ziel),
                maskiere(hilfe.1)
            );
        }
    }
    let teil = teil
        .map(|t| format!(" data-teil=\"{}\"", maskiere(t)))
        .unwrap_or_default();
    if let Some((_, betrieb)) = bereich.filter(|(_, betrieb)| !betrieb.is_empty()) {
        let kopf_url = if papier_live {
            s.push_str("<div class=\"live-kopf\">");
            "/teil/kopf?ansicht=live"
        } else {
            "/teil/kopf"
        };
        let hash = depot_kern::abdruck::sha256_hex(betrieb.as_bytes());
        let _ = write!(
            s,
            "<div id=\"betriebsleiste\" data-teil=\"{kopf_url}\" data-abdruck=\"{hash}\" role=\"status\" aria-live=\"polite\">{betrieb}</div>"
        );
        if papier_live {
            s.push_str(otter::BILD);
            s.push_str("</div>");
        }
    }
    if let Some(titel) = titel {
        let _ = write!(s, "<h1>{titel}</h1>");
    }
    let _ = writeln!(
        s,
        "<div id=\"teil\"{teil}>{inhalt}</div></main>\
        <script src=\"{skript}\"></script></body></html>"
    );
    s
}

fn anlass_zeile(a: &Auftrag) -> String {
    let t = anlass_text(a.anlass);
    if a.frueher == Frueher::Nein {
        t.to_string()
    } else {
        format!("{t}, vor dem Neustart")
    }
}

fn anlass_text(a: Anlass) -> &'static str {
    match a {
        Anlass::Hand => "von Hand",
        Anlass::Zeitplan => "Zeitplan",
        Anlass::Dienststart => "Dienststart",
        Anlass::Hintergrund => "Hintergrund",
    }
}

fn wochentag_text(d: Datum) -> &'static str {
    match d.wochentag() {
        Some(1) => "Mo",
        Some(2) => "Di",
        Some(3) => "Mi",
        Some(4) => "Do",
        Some(5) => "Fr",
        Some(6) => "Sa",
        Some(7) => "So",
        _ => "",
    }
}

/// Wie es nach einem gescheiterten Lauf weitergeht, aus dem tatsaechlichen Zeitplan: von selbst
/// nur, wenn er an ist und kein Fehler ihn anhaelt. Der Lauf selbst kennt den Zeitplan nicht.
fn weiter_text(z: &Zustand, heute: Option<Datum>) -> String {
    if z.automatik_fehler().is_some() {
        return naechster_text(z, heute);
    }
    if z.verlauf_vermerkfehler.is_some() {
        return "Der Zeitplan wartet auf das letzte Ergebnis.".into();
    }
    if z.zeitplan.an && heute.is_some() {
        "Nach Zeitplan geht es von selbst weiter.".into()
    } else {
        let naechster = naechster_text(z, heute);
        format!(
            "DepotSchlopf startet nichts von selbst: {}. Kurse und Papiertag startest \
             du von Hand über die Knöpfe im Lagebild.",
            naechster.trim_end_matches('.')
        )
    }
}

fn morgenplan_hinweis(plan: &Zeitplan) -> Option<String> {
    (!crate::zeitplan::morgenplan(plan)).then(|| {
        format!(
            "Kursabruf {} liegt außerhalb 07:00–08:30. Kursabruf und Papiertag sind angehalten, bis eine Zeit im Fenster gespeichert ist.",
            uhrzeit_text(plan.kurse)
        )
    })
}

/// Der naechste Lauf des Zeitplans als Satz.
pub fn naechster_text(z: &Zustand, heute: Option<Datum>) -> String {
    if let Some(f) = z.automatik_fehler() {
        let grund = f.strip_prefix("Zeitplan angehalten: ").unwrap_or(f);
        let abhilfe = if z.verlauf_fehler.is_none() {
            " Datei prüfen, dann Dienst neu starten."
        } else {
            ""
        };
        return format!("Zeitplan angehalten: {grund}{abhilfe}");
    }
    if !z.zeitplan.an {
        return "Zeitplan aus. Einschalten unter Einrichtung.".into();
    }
    let Some(heute) = heute else {
        return "Uhrzeit unklar (Zeitumstellung); der Zeitplan wartet.".into();
    };
    let mut erledigt = z.erledigt;
    for auftrag in &z.warteschlange {
        if auftrag.anlass == Anlass::Zeitplan {
            erledigt.setze(auftrag.art, heute);
        }
    }
    let boersenlauf = match naechster_fuer(&z.zeitplan, &erledigt, heute, &z.boersen) {
        Some((art, d, u)) => {
            let mut t = format!(
                "{} am {} {} um {}",
                art.name(),
                wochentag_text(d),
                datum_text(d),
                uhrzeit_text(u)
            );
            if let Art::KurseVon(b) = art
                && z.zeitplan.papier_danach
                && crate::zeitplan::letzter_abruf_fuer(&z.zeitplan, d, b, &z.boersen)
            {
                t.push_str(
                    ", danach Papiertag bei erfolgreichen Abrufen für alle gehaltenen Werte",
                );
            }
            t
        }
        None => "Kein Lauf in den nächsten Tagen geplant.".into(),
    };
    let boersenlauf = match morgenplan_hinweis(&z.zeitplan) {
        Some(hinweis) => format!("{hinweis} {boersenlauf}"),
        None => boersenlauf,
    };
    if z.zeitplan.nachrichten_an {
        format!("{boersenlauf} · Schlagzeilen täglich {ZEITFENSTER}, frühestens alle 90 Minuten.")
    } else {
        boersenlauf
    }
}

type Uhrzeit = (u8, u8);

struct Zeitstrahlzeile<'a> {
    art: Art,
    uhr: Option<Uhrzeit>,
    status: (&'static str, &'static str),
    lauf: Option<&'a Auftrag>,
}

fn zeitstrahl_name(art: Art) -> &'static str {
    match art {
        Art::Termine => "Termine",
        Art::KurseVon(depot_kern::Boerse::Xetra) => "Xetra-Kurse",
        Art::KurseVon(depot_kern::Boerse::Nyse) => "US-Kurse",
        Art::Papier | Art::PapierAusgelassen => "Papiertag",
        Art::IbkrAbgleich => "Papierabgleich",
        _ => art.name(),
    }
}

pub(super) fn zeitstrahl(z: &Zustand, jetzt: Zeitpunkt, live: &LiveAngaben<'_>) -> String {
    const KOPF: &str = r#"<section id="zeitstrahl"><h2>Zeitstrahl</h2>"#;
    let mut s = String::from(KOPF);
    if z.automatik_status() == "angehalten" {
        let klasse = automatik_halt_klasse(z);
        let _ = write!(s, "<p{klasse}>{}</p>", maskiere(&naechster_text(z, None)));
    }
    let Some((tag, h, m, ..)) = ortszeit(jetzt) else {
        if z.automatik_status() == "an" {
            s.push_str("<p>Die aktuelle Frankfurter Ortszeit ist nicht verfügbar.</p>");
        }
        s.push_str("</section>");
        return s;
    };
    let uhr = (h, m);
    zeitstrahl_heute(&mut s, z, tag, uhr, live.protokolle);
    let naechste = crate::betriebskopf::naechste_laeufe(z, tag, Some(uhr), live.abgleich);
    zeitstrahl_naechste(&mut s, tag, uhr, &naechste);
    if z.automatik_status() == "an" {
        zeitstrahl_planung(&mut s, z, tag, live, &naechste);
    }
    let mut weitere = String::new();
    weitere_ki_auftraege(&mut weitere, z, tag, live.ki);
    if !weitere.is_empty() {
        let _ = write!(
            s,
            "<details id=\"weitere-ki-auftraege\"><summary>Weitere KI-Aufträge und Ergebnisse</summary><ol class=\"zeitstrahl\">{weitere}</ol></details>",
        );
    }
    if s == KOPF {
        s.push_str(r#"<p class="leise">Keine Einträge.</p>"#);
    }
    s.push_str("</section>");
    s
}

fn ki_auftraege(z: &Zustand, tag: Datum) -> impl Iterator<Item = &Auftrag> {
    let am_tag = move |zeit: Zeitpunkt| zeit.frankfurt_tag() == Some(tag);
    let archiv = z
        .zeitstrahl_verlauf
        .finde(tag, Art::Papier)
        .filter(|lauf| !z.verlauf.iter().any(|a| a.kennung == lauf.kennung));
    z.aktive_auftraege()
        .chain(
            z.verlauf
                .iter()
                .filter(move |a| am_tag(a.start) || a.ende.is_some_and(am_tag)),
        )
        .chain(archiv)
        .filter(|a| matches!(a.art, Art::Papier | Art::Vorbereiten | Art::Gemini))
}

fn hand_kennung<'a>(ki: &'a Aufrufe, a: &Auftrag) -> Option<&'a str> {
    if a.anlass != Anlass::Hand {
        return None;
    }
    ki.hand_kennung(&a.kennung, a.start, a.ende?)
}

fn weitere_ki_auftraege(s: &mut String, z: &Zustand, tag: Datum, ki: &Aufrufe) {
    for a in ki_auftraege(z, tag) {
        let _ = write!(s, "<li><b>{}</b> · {}", a.art.name(), zeit_text(a.start));
        if a.art != Art::Gemini || !ki.hat_eintrag(&a.kennung) {
            let (klasse, stand) = ergebnis(a, z);
            let _ = write!(s, " <span class=\"{klasse}\">{stand}</span>");
        }
        if a.art != Art::Gemini || ki.hat_eintrag(&a.kennung) {
            ki.gelaufen(s, Some(&a.kennung), hand_kennung(ki, a));
        }
        s.push_str("</li>");
    }
    let zugeordnet = ki_auftraege(z, tag)
        .filter_map(|a| hand_kennung(ki, a))
        .collect();
    ki.konsolenlaeufe(s, tag, &zugeordnet);
}

fn zeitstrahl_auftrag(z: &Zustand, tag: Datum, art: Art) -> Option<&Auftrag> {
    let passt = |a: &&Auftrag| {
        a.art == art && a.anlass == Anlass::Zeitplan && a.start.frankfurt_tag() == Some(tag)
    };
    z.laufend.iter().find(passt).or_else(|| {
        z.zeitstrahl_verlauf
            .finde(tag, art)
            .or_else(|| z.verlauf.iter().find(passt))
    })
}

fn zeitstrahl_beleg(z: &Zustand, tag: Datum, art: Art) -> Option<Zeitstrahlzeile<'_>> {
    let mut lauf = zeitstrahl_auftrag(z, tag, art);
    if art == Art::Papier
        && let Some(ausgelassen) = zeitstrahl_auftrag(z, tag, Art::PapierAusgelassen)
        && lauf.is_none_or(|a| a.ende.is_some() && a.start < ausgelassen.start)
    {
        lauf = Some(ausgelassen);
    }
    let lauf = lauf?;
    let status = if lauf.art == Art::PapierAusgelassen {
        ("halt", "ausgelassen: vor Börsenschluss nicht gestartet")
    } else {
        ergebnis(lauf, z)
    };
    Some(Zeitstrahlzeile {
        art,
        uhr: ortszeit(lauf.ende.unwrap_or(lauf.start)).map(|(_, h, m, ..)| (h, m)),
        status,
        lauf: Some(lauf),
    })
}

fn zeitstrahl_vermerke(
    z: &Zustand,
    tag: Datum,
    uhr: Uhrzeit,
    art: Art,
    geplant: &[(Uhrzeit, Art, bool)],
) -> Option<Zeitstrahlzeile<'static>> {
    let plan = geplant.iter().find(|(_, a, _)| *a == art);
    if let Art::KurseVon(boerse) = art
        && z.erledigt.kurse_von(boerse) == Some(tag)
        && let Some(abruf) = z.erledigt.abruf(boerse)
        && abruf.anker.frankfurt_tag() == Some(tag)
    {
        use crate::zeitplan::AbrufAusgang;
        let status = match abruf.ausgang {
            AbrufAusgang::Ok => Some(("gut", "erfolgreich · Abschlusszeit unbekannt")),
            AbrufAusgang::Fehler | AbrufAusgang::Voruebergehend => {
                Some(("halt", "fehlgeschlagen · Abschlusszeit unbekannt"))
            }
            AbrufAusgang::Abgebrochen => Some(("halt", "unterbrochen")),
            AbrufAusgang::Laeuft => None,
        };
        if let Some(status) = status {
            return Some(Zeitstrahlzeile {
                art,
                uhr: None,
                status,
                lauf: None,
            });
        }
    }
    let status = if z
        .warteschlange
        .iter()
        .any(|a| a.art == art && a.anlass == Anlass::Zeitplan)
    {
        ("offen", "wartet")
    } else if plan.is_some_and(|(soll, _, start)| *start && *soll <= uhr)
        || (art == Art::Papier && z.erledigt.papier == Some(tag) && z.zeitplan.kurse <= uhr)
    {
        ("leise", "Kein Ergebnis protokolliert")
    } else if z.automatik_status() == "an"
        && matches!(art, Art::KurseVon(_))
        && plan.is_some()
        && crate::zeitplan::morgen_abgelaufen(&z.zeitplan, tag, uhr, &z.boersen)
    {
        ("leise", "nicht gestartet")
    } else {
        return None;
    };
    Some(Zeitstrahlzeile {
        art,
        uhr: plan.map(|(soll, ..)| *soll),
        status,
        lauf: None,
    })
}

// Uhrbild und lesbare Zeit stammen immer aus demselben Eintrag.
fn laufzeit(s: &mut String, uhr: Uhrzeit, seit: bool) {
    let (h, m) = uhr;
    let praefix = if seit { "seit " } else { "" };
    let _ = write!(
        s,
        r#"<i class="laufuhr" aria-hidden="true" style="--stunde:{h};--minute:{m}"></i>{praefix}<b>{} Uhr</b> "#,
        uhrzeit_text(uhr)
    );
}

fn zeitstrahl_heute(
    s: &mut String,
    z: &Zustand,
    tag: Datum,
    uhr: Uhrzeit,
    protokolle: &BTreeSet<String>,
) {
    let geplant = geplante_abrufe(z.zeitplan, &z.erledigt, tag, &z.boersen);
    let arten = [
        Art::Termine,
        Art::KurseVon(depot_kern::Boerse::Xetra),
        Art::KurseVon(depot_kern::Boerse::Nyse),
        Art::Papier,
        Art::IbkrAbgleich,
    ];
    let mut zeilen: Vec<_> = arten
        .into_iter()
        .filter_map(|art| {
            zeitstrahl_beleg(z, tag, art)
                .or_else(|| zeitstrahl_vermerke(z, tag, uhr, art, &geplant))
        })
        .collect();
    if zeilen.is_empty() {
        return;
    }
    zeilen.sort_by_key(|zeile| (zeile.uhr.is_none(), zeile.uhr));
    let _ = write!(
        s,
        "<div class=\"zeitfolge\"><h3>Heute · {} {}</h3><ol class=\"zeitstrahl\">",
        wochentag_text(tag),
        datum_text(tag)
    );
    for zeile in zeilen {
        s.push_str("<li>");
        if let Some(uhr) = zeile.uhr {
            laufzeit(s, uhr, zeile.status.1 == "läuft");
        }
        let (klasse, status) = zeile.status;
        let _ = write!(
            s,
            "{} · <span class=\"{klasse}\">{status}</span>",
            zeitstrahl_name(zeile.art)
        );
        if klasse == "halt"
            && let Some(a) = zeile.lauf.filter(|a| protokolle.contains(&a.kennung))
        {
            let _ = write!(
                s,
                " <a href=\"/protokoll?lauf={}\">Protokoll</a>",
                maskiere(&a.kennung)
            );
        }
        s.push_str("</li>");
    }
    s.push_str("</ol></div>");
}

fn zeitstrahl_naechste(
    s: &mut String,
    heute: Datum,
    jetzt: Uhrzeit,
    naechste: &[(Art, Datum, Uhrzeit)],
) {
    if naechste.is_empty() {
        return;
    }
    s.push_str("<div class=\"zeitfolge\"><h3>Als Nächstes</h3><ol class=\"zeitstrahl\">");
    for (art, tag, uhr) in naechste {
        s.push_str("<li>");
        laufzeit(s, *uhr, false);
        s.push_str(zeitstrahl_name(*art));
        if *tag != heute {
            let _ = write!(s, " · {} {}", wochentag_text(*tag), datum_text(*tag));
        }
        let status = if *tag == heute && *uhr <= jetzt {
            "fällig"
        } else {
            "geplant"
        };
        let _ = write!(s, " · <span class=\"leise\">{status}</span></li>");
    }
    s.push_str("</ol></div>");
}

fn zeitstrahl_planung(
    s: &mut String,
    z: &Zustand,
    heute: Datum,
    live: &LiveAngaben<'_>,
    naechste: &[(Art, Datum, Uhrzeit)],
) {
    let papiertag = if z.zeitplan.papier_danach {
        naechste
            .iter()
            .find_map(|(a, tag, _)| matches!(a, Art::KurseVon(_)).then_some(*tag))
    } else {
        None
    };
    if papiertag.is_none() && !z.zeitplan.nachrichten_an {
        return;
    }
    s.push_str("<details id=\"zeitstrahl-planung\"><summary>Planungsdetails</summary>");
    s.push_str("<p class=\"leise\">Alle Zeiten gelten in Frankfurt.</p>");
    if let Some(tag) = papiertag {
        let _ = write!(
            s,
            "<p><b>Papiertag</b> · {} {} nach dem letzten Kursabruf, wenn Kurse für alle gehaltenen Werte vorliegen.",
            wochentag_text(tag),
            datum_text(tag)
        );
        zeitstrahl_ki::geplant(s, tag, live.ausblick.and_then(|a| a.einstellungen));
        s.push_str("</p>");
    }
    if z.zeitplan.nachrichten_an {
        s.push_str("<p><b>Schlagzeilen</b> · Abruf ohne KI");
        if live.ki.gemini_aktiv {
            s.push_str(", danach optional kostenlose Gemini-Zuarbeit");
        }
        let _ = write!(
            s,
            " · täglich {ZEITFENSTER}, frühestens alle 90 Minuten, wenn der Dienst frei ist.</p>"
        );
        if z.zeitplan.vorbereitung.aktiv()
            && !crate::zeitplan::handelstag(heute)
            && !ki_auftraege(z, heute).any(|a| a.art == Art::Vorbereiten)
        {
            s.push_str("<p><b>Vorbereitung</b> · nach einem erfolgreichen Schlagzeilenabruf.");
            if z.zeitplan.vorbereitung == crate::zeitplan::VorbereitungsPlan::Lokal {
                s.push_str(" Nur lokal, ohne kostenpflichtigen Ersatz.");
            } else {
                zeitstrahl_ki::geplant(s, heute, live.ausblick.and_then(|a| a.einstellungen));
            }
            s.push_str("</p>");
        }
    }
    s.push_str("</details>");
}

fn automatik_halt_klasse(z: &Zustand) -> &'static str {
    if z.automatik_fehler().is_some() {
        " class=\"halt\""
    } else {
        ""
    }
}

fn naechster_abschnitt(
    z: &Zustand,
    heute: Option<Datum>,
    aus_zeigen: bool,
    zeitstrahl_sichtbar: bool,
) -> String {
    let planung = match z.automatik_status() {
        "aus" if aus_zeigen => {
            "<p>Zeitplan aus. <a href=\"/papier/einrichtung#zeitplan\">Zeitplan ansehen</a></p>"
                .into()
        }
        "aus" => String::new(),
        "an" if zeitstrahl_sichtbar && heute.is_some() => String::new(),
        _ => {
            let klasse = automatik_halt_klasse(z);
            let planung = maskiere(&naechster_text(z, heute));
            let titel = if z.automatik_status() != "an" || (zeitstrahl_sichtbar && heute.is_none())
            {
                ""
            } else if z.warteschlange.is_empty() {
                "Nächster geplanter Lauf: "
            } else {
                "Danach laut Zeitplan: "
            };
            format!("<p{klasse}>{titel}{planung}</p>")
        }
    };
    if let Some(a) = z.warteschlange.front() {
        let naechster = if z.verlauf_fehler.is_some() {
            "Wartet"
        } else {
            "Als Nächstes"
        };
        format!(
            "<p>{naechster}: {} ({})</p>{planung}",
            maskiere(a.art.name()),
            anlass_text(a.anlass)
        )
    } else {
        planung
    }
}

/// Bei einem erkannten Echtgeldpfad bleibt auch die Fehlermeldung im Echtgeldbereich.
pub fn fehler_im_profil(profil: Betriebsprofil, status: u16, text: &str) -> Vec<u8> {
    match profil {
        Betriebsprofil::Papiergeld => fehler(status, text),
        Betriebsprofil::Echtgeld => {
            let inhalt = format!(
                "<p>{}</p><p><a href=\"/echt/\">Zurück zum Echtgeldbereich</a></p>",
                maskiere(text)
            );
            crate::http::antwort(
                status,
                super::HTML,
                echt_unterseite(None, "/echt/", "Aktion nicht ausgeführt", &inhalt, None)
                    .as_bytes(),
            )
        }
    }
}

/// Fehler mit festen Wegen zurück. Eingabewerte werden dabei nicht übernommen.
pub fn fehler(status: u16, text: &str) -> Vec<u8> {
    fehlerseite(
        status,
        text,
        "<a href=\"/papier/\">Zurück zu Papiergeld</a> · <a href=\"/papier/einrichtung\">Papiergeld-Einstellungen</a>",
        Some(Profilkopf::neu(Betriebsprofil::Papiergeld, None)),
    )
}

pub(crate) fn gemeinsamer_fehler(status: u16, text: &str) -> Vec<u8> {
    fehlerseite(
        status,
        text,
        "<a href=\"/\">Zurück zur Übersicht</a> · <a href=\"/einrichtung\">Zugangsdaten prüfen</a>",
        None,
    )
}

pub(super) fn haltfehler(status: u16, text: &str) -> Vec<u8> {
    fehlerseite(
        status,
        text,
        "<a href=\"/papier/#bereichshalt\">Prüfe den Halt</a>",
        Some(Profilkopf::neu(Betriebsprofil::Papiergeld, None)),
    )
}

fn fehlerseite(status: u16, text: &str, aktion: &str, profil: Option<Profilkopf>) -> Vec<u8> {
    let inhalt = format!(
        "<section><h2>Aktion nicht ausgeführt</h2><p>{}</p><p>{aktion}</p></section>",
        maskiere(text)
    );
    crate::http::antwort(
        status,
        "text/html; charset=utf-8",
        rahmen_mit_kopf(
            "",
            None,
            None,
            (None, &inhalt),
            None,
            (profil.map(|kopf| (kopf, "")), ""),
            ("", ""),
        )
        .as_bytes(),
    )
}

pub(crate) fn protokoll_seite(kennung: &str, text: &str) -> String {
    format!(
        "<section><h2>Protokoll {0}</h2><p><a href=\"/\">Zurück zur Übersicht</a></p>\
         <details open><summary>Vollständiges gespeichertes Protokoll</summary>\
         <div class=\"aktionszeile\"><button type=\"button\" data-protokoll-kopieren>Protokoll kopieren</button>\
         <a href=\"/protokoll.txt?lauf={0}\" download=\"DepotSchlopf-{0}.log\">Herunterladen</a>\
         <span class=\"leise\" role=\"status\"></span></div><pre class=\"konsole\" tabindex=\"0\">{1}</pre></details></section>",
        maskiere(kennung),
        maskiere(text)
    )
}

fn protokoll(a: &Auftrag, offen: bool) -> String {
    let mut text = String::new();
    for z in &a.protokoll {
        text.push_str(&maskiere(z));
        text.push('\n');
    }
    let kopieren = if text.is_empty() {
        text.push_str("(noch keine Ausgabe)");
        ""
    } else {
        "<button type=\"button\" data-protokoll-kopieren>Auszug kopieren</button> \
         <span class=\"leise\" role=\"status\"></span>"
    };
    format!(
        "<details id=\"protokoll-{}\"{}><summary>Protokoll ({} Zeilen)</summary>\
         <div class=\"aktionszeile\">{kopieren}<a href=\"/protokoll?lauf={0}\">Vollständiges Protokoll öffnen</a>\
         <a href=\"/protokoll.txt?lauf={0}\" download=\"DepotSchlopf-{0}.log\">Herunterladen</a></div>\
         <p class=\"leise\">Auszug mit den letzten 500 Zeilen. Es bleiben höchstens 20 Protokolle, \
         je bis zu 16 MiB. Überlange Zeilen und eine erreichte Größenbegrenzung werden im Protokoll vermerkt.</p>\
         <pre class=\"konsole\" tabindex=\"0\">{text}</pre></details>",
        maskiere(&a.kennung),
        if offen { " open" } else { "" },
        a.protokoll.len()
    )
}

fn ergebnis(a: &Auftrag, z: &Zustand) -> (&'static str, &'static str) {
    if a.art == Art::Update {
        if let Some(pause) = a.update_pause {
            return pause.ergebnis();
        }
        if let Some(e) = z
            .update_ergebnisse
            .iter()
            .rev()
            .find(|e| e.lauf == a.kennung)
        {
            return e.phase.ergebnis();
        }
        if a.erfolg == Some(true) {
            return ("offen", "Einspielen beendet; Abschluss unbekannt");
        }
    }
    if a.art == Art::UpdatePruefen && a.anlass == Anlass::Hintergrund && a.erfolg == Some(false) {
        return ("leise", "Suche nicht abgeschlossen");
    }
    if a.frueher == Frueher::Unterbrochen {
        return ("halt", "unterbrochen");
    }
    match a.erfolg {
        Some(true) if a.art == Art::Gemini => ("leise", "Lauf beendet"),
        Some(true) => ("gut", "erfolgreich"),
        Some(false) => ("halt", "fehlgeschlagen"),
        None => ("offen", "läuft"),
    }
}

fn auftragsergebnis_html(a: &Auftrag, z: &Zustand, ki: &Aufrufe) -> String {
    if a.art == Art::Gemini && ki.hat_eintrag(&a.kennung) {
        let mut s = String::new();
        ki.gelaufen(&mut s, Some(&a.kennung), None);
        return s;
    }
    let (klasse, text) = ergebnis(a, z);
    format!("<span class=\"{klasse}\">{text}</span>")
}

fn update_auftrag(a: &Auftrag) -> bool {
    matches!(a.art, Art::Update | Art::UpdatePruefen)
}

fn verlaufstabelle<'a>(
    s: &mut String,
    mut laeufe: std::iter::Peekable<impl Iterator<Item = &'a Auftrag>>,
    z: &Zustand,
    ki: &Aufrufe,
) {
    if laeufe.peek().is_none() {
        return;
    }
    s.push_str(
        "<div class=\"breit\"><table class=\"laeufe\"><thead><tr><th>Auftrag</th><th>Anlass</th><th>Start</th>\
         <th>Ende</th><th>Ergebnis</th></tr></thead><tbody>",
    );
    for a in laeufe {
        let ergebnis = auftragsergebnis_html(a, z, ki);
        let _ = write!(
            s,
            "<tr><td data-feld=\"Auftrag\">{}<br><span class=\"leise\">{}</span></td><td data-feld=\"Anlass\">{}</td>\
             <td data-feld=\"Start\">{}</td><td data-feld=\"Ende\">{}</td><td data-feld=\"Ergebnis\">{ergebnis}{}{}</td></tr>",
            maskiere(a.art.name()),
            maskiere(&a.kennung),
            maskiere(&anlass_zeile(a)),
            maskiere(&zeit_text(a.start)),
            a.ende.map(|e| maskiere(&zeit_text(e))).unwrap_or_default(),
            a.hinweis
                .as_ref()
                .map(|h| format!("<br>{}", maskiere(h)))
                .unwrap_or_default(),
            protokoll(a, false)
        );
    }
    s.push_str("</tbody></table></div>");
}

/// Die bereits eingereihten Auftraege und etwaige Hinweise zur Automatik.
fn wartende_auftraege(s: &mut String, z: &Zustand, heute: Option<Datum>) {
    if !z.warteschlange.is_empty() {
        let liste: Vec<String> = z
            .warteschlange
            .iter()
            .map(|a| format!("{} ({})", a.art.name(), anlass_text(a.anlass)))
            .collect();
        let _ = write!(s, "<p>Wartet: {}</p>", maskiere(&liste.join(", ")));
    }
    if z.automatik_fehler().is_some() || (z.zeitplan.an && heute.is_none()) {
        let klasse = automatik_halt_klasse(z);
        let _ = write!(s, "<p{klasse}>{}</p>", maskiere(&naechster_text(z, heute)));
    }
}

fn taetigkeit(
    z: &Zustand,
    heute: Option<Datum>,
    ki: &Aufrufe,
    update_sperre: Option<&UpdateSperre>,
) -> String {
    let klasse = z.laufend.as_ref().map_or("", |_| "aktiver-bereich");
    let mut s = format!("<section id=\"taetigkeit\" class=\"{klasse}\"><h2>Tätigkeit</h2>");
    if let Some(a) = z.aktive_auftraege().next() {
        let _ = write!(
            s,
            "<p class=\"kopf offen\">Läuft: {} ({}) seit {}</p><p class=\"leise\">Kennung {}</p>{}",
            maskiere(a.art.name()),
            anlass_text(a.anlass),
            maskiere(&zeit_text(a.start)),
            maskiere(&a.kennung),
            protokoll(a, true)
        );
        if a.protokoll.is_empty() {
            let _ = write!(
                s,
                r#"<p>Der Lauf wird vorbereitet oder arbeitet ohne Ausgabe. Start <span data-zeit="{}" data-zeitart="alter">–</span>. Bitte abwarten. Fehlende Ausgaben allein belegen keine Blockade.</p>"#,
                a.start.sekunden()
            );
        } else if let Some(t) = z.letzte_ausgabe(a.nr) {
            let _ = write!(
                s,
                r#"<p class="leise">Letzte Ausgabe <span data-zeit="{}" data-zeitart="alter">–</span> · {}. Auch längere Rechenschritte können ohne Meldung laufen.</p>"#,
                t.sekunden(),
                maskiere(&zeit_text(t))
            );
        }
        if let Some(h) = &a.hinweis {
            let _ = write!(
                s,
                "<p class=\"kopf offen\" id=\"hinweis\">{}</p>",
                maskiere(h)
            );
        }
    } else if update_sperre.is_some() {
        s.push_str("<p class=\"kopf\">Aufträge warten auf den Abschluss des Updates.</p>");
    } else {
        s.push_str("<p class=\"kopf\">Gerade läuft nichts.</p>");
        // Was der letzte Lauf heute zu sagen hatte, etwa warum der Papiertag ausfiel.
        if let Some(a) = z.verlauf.iter().find(|a| !update_auftrag(a))
            && let Some(h) = &a.hinweis
            && heute.is_some_and(|t| {
                a.ende
                    .is_some_and(|e| ortszeit(e).is_some_and(|o| o.0 == t))
            })
        {
            let (klasse, weiter) = if a.erfolg == Some(true) {
                ("gut", String::new())
            } else {
                ("halt", format!(" {}", weiter_text(z, heute)))
            };
            let _ = write!(
                s,
                "<p class=\"kopf {klasse}\" id=\"hinweis\">{}: {}{}</p>",
                maskiere(a.art.name()),
                maskiere(h),
                maskiere(&weiter)
            );
        }
    }
    // Nach einem Neustart: wo der Tag stehen blieb und ob DepotSchlopf selbst weitermacht.
    if let Some((halt, text)) = heute.and_then(|t| crate::werkbank::nach_neustart(z, t)) {
        let klasse = if halt { "halt" } else { "gut" };
        let _ = write!(
            s,
            "<p class=\"kopf {klasse}\" id=\"neustart\">{}</p>",
            maskiere(&text)
        );
    }
    if z.laufend.is_some() && z.aktive_auftraege().any(|a| a.art == Art::Gemini) {
        s.push_str("<p class=\"leise\">Gemini-Zuarbeit läuft im Hintergrund.</p>");
    }
    wartende_auftraege(&mut s, z, heute);
    if z.automatik_status() == "an"
        && let Some(hinweis) = morgenplan_hinweis(&z.zeitplan)
    {
        let _ = write!(
            s,
            "<p class=\"offen\">{} <a href=\"/papier/einrichtung#zeitplan\">Zeitplan prüfen</a></p>",
            maskiere(&hinweis)
        );
    }
    letzter_fehler_hinweis(&mut s, z);
    if let Some(f) = &z.verlauf_fehler {
        let _ = write!(s, "<p class=\"kopf halt\">{}</p>", maskiere(f));
    }
    for h in [&z.verlauf_vermerkfehler, &z.verlauf_hinweis]
        .into_iter()
        .flatten()
    {
        let _ = write!(s, "<p class=\"offen\">{}</p>", maskiere(h));
    }
    laufverlauf(&mut s, z, ki);
    s.push_str("</section>");
    s
}

fn laufverlauf(s: &mut String, z: &Zustand, ki: &Aufrufe) {
    let mut laeufe = z.verlauf.iter().filter(|a| !update_auftrag(a));
    verlaufstabelle(s, laeufe.by_ref().take(3).peekable(), z, ki);
    let mut weitere = laeufe.peekable();
    if weitere.peek().is_some() {
        s.push_str(r#"<details id="weitere-laeufe"><summary>Weitere Läufe</summary>"#);
        verlaufstabelle(s, weitere, z, ki);
        s.push_str("</details>");
    }
}

fn letzter_fehler_hinweis(s: &mut String, z: &Zustand) {
    let mut gemeldet = Vec::new();
    for (i, a) in z.verlauf.iter().enumerate() {
        if a.erfolg != Some(false)
            || a.art == Art::UpdatePruefen
            || a.update_pause.is_some()
            || gemeldet.contains(&a.art)
            || z.verlauf
                .iter()
                .take(i)
                .any(|neu| neu.art == a.art && neu.erfolg == Some(true))
            || (a.art == Art::Update
                && z.update_ergebnisse.iter().any(|e| {
                    e.phase == crate::aktualisierung::Phase::Bestaetigt
                        && e.zeit > a.ende.unwrap_or(a.start)
                }))
        {
            continue;
        }
        let fehler = crate::protokoll::letzter_fehler(&a.protokoll)
            .or(a.hinweis.as_deref())
            .unwrap_or("Keine Ursache im Laufprotokoll belegt.");
        gemeldet.push(a.art);
        let _ = write!(
            s,
            "<p class=\"halt\"><b>Letzter fehlgeschlagener Lauf</b> · {} · {}\
            <br>{}<br><a href=\"/protokoll?lauf={}\">Protokoll öffnen</a></p>",
            maskiere(a.art.name()),
            maskiere(&zeit_text(a.start)),
            maskiere(fehler),
            maskiere(&a.kennung)
        );
    }
}

/// Die Kennung des Starts im Inhalt; `/app.js` laedt die Seite neu, wenn sie wechselt (neue
/// Formulare nach einem Neustart).
pub fn marke(start: &str) -> String {
    format!("<span hidden data-start=\"{}\"></span>", maskiere(start))
}

pub(crate) enum UpdateSperre {
    Neustart,
    Probe,
    Unbestaetigt,
    NichtPruefbar,
    BestaetigungFehlgeschlagen((crate::rueckfall::Offen, bool)),
}

impl UpdateSperre {
    fn hinweis(&self, z: &Zustand, jetzt: Option<Zeitpunkt>) -> String {
        let (klasse, grund) = match self {
            Self::Neustart => (
                "offen",
                "Update eingespielt. Der Dienst startet neu. Neustart noch nicht bestätigt.",
            ),
            Self::Probe => (
                "offen",
                "Die neue Version läuft zur Probe. Bei belegtem Journal wiederholt DepotSchlopf die Datenprüfung.",
            ),
            Self::Unbestaetigt => ("offen", "Neustart noch nicht bestätigt."),
            Self::NichtPruefbar => ("halt", "Der offene Update-Stand lässt sich nicht prüfen."),
            Self::BestaetigungFehlgeschlagen(_) => (
                "halt",
                "Der Start der neuen Version konnte nicht bestätigt werden.",
            ),
        };
        let weiter = match self {
            Self::NichtPruefbar => {
                "Prüfe die Update-Markierung von Hand. Kontrolliere die Leserechte von daten/update_offen.txt, ohne die Datei zu ändern."
            }
            Self::BestaetigungFehlgeschlagen(_) => {
                "Öffne per Rechtsklick auf das Symbol neben der Uhr das Startprotokoll (daten/start.log). Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut."
            }
            _ => "Du musst nichts tun. Die Seite lädt sich nach dem Neustart von selbst neu.",
        };
        let mut html = format!("<p class=\"kopf {klasse}\">{grund} {weiter}</p>");
        if let Self::BestaetigungFehlgeschlagen((offen, frist)) = self {
            if *frist {
                html.push_str("<p>Die Update-Markierung ist mindestens 3 Minuten alt. Das allein belegt keinen Stillstand.</p>");
            }
            if let Some((true, grund)) = &z.update_meldung {
                let text = if grund.starts_with(crate::rueckfall::JOURNAL_BELEGT) {
                    "Journal bei allen Versuchen belegt. Prüfe laufende Aufträge."
                } else if grund.starts_with(crate::rueckfall::PAPIER_UNGUELTIG) {
                    "Papierdaten nicht verwendbar. Prüfe das Papierjournal und den letzten Abgleich."
                } else if grund.starts_with(crate::rueckfall::MARKIERUNG_GESPERRT) {
                    "Update-Markierung gesperrt oder nicht löschbar. Prüfe die Schreibrechte. Lösche die Markierung nicht selbst."
                } else if grund.starts_with(crate::rueckfall::STAND_ABWEICHEND) {
                    "Der Projektordner weicht vom Update-Ziel ab. Vergleiche git rev-parse HEAD mit dem Ziel des offenen Updates."
                } else {
                    "Die Abschlussprüfung meldet einen Fehler. Prüfe den Update-Verlauf, bevor du erneut aktualisierst."
                };
                let _ = write!(html, "<p>{text}</p>");
            }
            let _ = write!(
                html,
                "<p>Offenes Update: {:.7} → {:.7}.</p>",
                offen.vorher, offen.neu
            );
        }
        html.push_str(
            "<p>DepotSchlopf startet bis zum Abschluss des Updates keine neuen Aufträge.</p>",
        );
        if let Some((h, m)) = jetzt.and_then(|jetzt| morgenlauf_faellig(z, jetzt)) {
            let _ = write!(
                html,
                "<p>Morgenlauf fällig seit {h:02}:{m:02}, wartet auf die Update-Bestätigung.</p>"
            );
        }
        html
    }
}

fn morgenlauf_faellig(z: &Zustand, jetzt: Zeitpunkt) -> Option<(u8, u8)> {
    let (tag, h, m, ..) = ortszeit(jetzt)?;
    let plan = &z.zeitplan;
    if !plan.an
        || z.automatik_fehler().is_some()
        || !crate::zeitplan::morgenplan(plan)
        || (h, m) < plan.kurse
        || crate::zeitplan::morgen_abgelaufen(plan, tag, (h, m), &z.boersen)
    {
        return None;
    }
    let abrufe = crate::zeitplan::abrufe_fuer(plan, tag, &z.boersen);
    let kurse_fehlen = abrufe
        .iter()
        .any(|(b, _)| z.erledigt.kurse_von(*b) != Some(tag));
    let papiertag_faellig = plan.papier_danach
        && z.erledigt.papier != Some(tag)
        && abrufe.iter().any(|(b, _)| z.erledigt.erfolgreich(*b, tag));
    (kurse_fehlen || papiertag_faellig).then_some(plan.kurse)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct UpdateAnzeige<'a> {
    pub installation: Option<&'a crate::update_angebot::Installation>,
    pub sperre: Option<&'a UpdateSperre>,
    pub version: Option<&'a str>,
    pub jetzt: Option<Zeitpunkt>,
    pub freigabe: crate::update_angebot::Freigabe,
}

/// Hinweis zum Update, falls es einen gibt.
fn update_hinweis(z: &Zustand, sperre: Option<&UpdateSperre>, jetzt: Option<Zeitpunkt>) -> String {
    if let Some(sperre) = sperre {
        return sperre.hinweis(z, jetzt);
    }
    match &z.update_meldung {
        Some((fehler, text))
            if *fehler
                || z.neustart
                || z.update_ergebnisse
                    .last()
                    .is_some_and(|e| e.phase == crate::aktualisierung::Phase::Probe) =>
        {
            format!(
                "<p class=\"kopf {}\">{}</p>",
                if *fehler { "halt" } else { "offen" },
                maskiere(text)
            )
        }
        _ => String::new(),
    }
}

fn letzte_update_pause(z: &Zustand) -> Option<crate::werkbank::UpdatePause> {
    if z.auftrag_stand(Art::Update).is_some() || z.auftrag_stand(Art::UpdatePruefen).is_some() {
        return None;
    }
    z.letzter_update_lauf()?.update_pause
}

fn gesamtstatus_teil(z: &Zustand, einrichtung: bool) -> String {
    const EINSTELLUNGEN: &str = "<h2>Papiergeld-Einstellungen</h2>\
         <p><a href=\"/einrichtung\">Gemeinsame Einstellungen</a></p>";
    let kopf = if einrichtung { EINSTELLUNGEN } else { "" };
    let Some(b) = z.gesamtstatus() else {
        return if einrichtung {
            format!("<section id=\"betrieb\">{kopf}<p>Status wird geprüft.</p></section>")
        } else {
            String::new()
        };
    };
    let journal = z.lage.as_ref().and_then(|l| {
        let p = l
            .bild
            .punkte
            .iter()
            .find(|p| p.abhilfe == Some(Abhilfe::JournalEinrichten))?;
        let status = z.auftrag_stand(Art::Einrichten)?;
        Some((format!("{}: {}", p.name, p.text), status))
    });
    let (klasse, titel) = match (&journal, b.gruende()) {
        (Some((grund, _)), [einziger]) if grund == einziger => ("offen", "Journal in Arbeit"),
        _ if einrichtung && matches!(b, depot_lage::Betrieb::Bereit) => {
            (b.klasse(), "Papierbetrieb bereit")
        }
        _ => (b.klasse(), b.titel()),
    };
    let automatik = z.automatik_status();
    if !einrichtung && matches!(b, depot_lage::Betrieb::Bereit) {
        let stand = z
            .lage
            .as_ref()
            .map_or_else(|| "wird geprüft".to_owned(), |l| zeit_text(l.bild.jetzt));
        return format!(
            r#"<section id="betrieb"><div class="livestand"><b>Automatik: Zeitplan {automatik}</b><span class="leise">Stand {stand}</span></div></section>"#
        );
    }
    let mut s = format!(
        "<section id=\"betrieb\">{kopf}<div class=\"kopf {klasse}\">{}</div><p>Automatik: Zeitplan {automatik}</p>",
        maskiere(titel)
    );
    if einrichtung && let Some(lage) = &z.lage {
        for kontakt in &lage.bild.ki_kontakte {
            if !b.gruende().contains(kontakt) {
                if kontakt.ends_with(depot_lage::betrieb::KEIN_KI_AUFRUF) {
                    let _ = write!(s, r#"<p class="ki-details">{}</p>"#, maskiere(kontakt));
                } else {
                    let _ = write!(s, "<p>{}</p>", maskiere(kontakt));
                }
            }
        }
    }
    let mut gruende = String::new();
    for g in b.gruende() {
        if let Some((_, status)) = journal.as_ref().filter(|(grund, _)| grund == g) {
            let _ = write!(gruende, "<li>Journal einrichten {status}</li>");
        } else {
            let _ = write!(gruende, "<li>{}</li>", maskiere(g));
        }
    }
    if !gruende.is_empty() {
        let _ = write!(s, "<ul>{gruende}</ul>");
    }
    if !gruende.is_empty() || (!z.zeitplan.an && z.einschalten_erlaubt().is_ok()) {
        s.push_str("<p><a href=\"/aufgaben\">Deine Aufgaben</a></p>");
    }
    if let Some(l) = &z.lage {
        let _ = write!(
            s,
            "<div class=\"leise\">Stand {}</div>",
            maskiere(&zeit_text(l.bild.jetzt))
        );
    }
    s.push_str("</section>");
    s
}

type Betriebsaktion = (&'static str, &'static str);

fn heute_im_betrieb(
    z: &Zustand,
    heute: Option<Datum>,
    betrieb: Option<&depot_lage::Betrieb>,
    kurssperre: bool,
    kopf: &crate::betriebskopf::Kopf,
) -> (&'static str, String, Option<Betriebsaktion>) {
    use depot_lage::Betrieb;
    if kopf.papierabgleich.eingriff()
        && let Some((klasse, meldung, aktion)) = kopf.papierabgleich.meldung()
    {
        return (klasse, meldung, Some(aktion));
    }
    if kurssperre {
        return (
            "halt",
            "Papiertag gesperrt. Die Kurssperre ist aktiv.".into(),
            Some(("/einrichtung#kurssperre", "Kurssperre prüfen")),
        );
    }
    if z.automatik_fehler().is_some() {
        return (
            "halt",
            naechster_text(z, heute),
            Some(("/papier/einrichtung#zeitplan", "Zeitplan prüfen")),
        );
    }
    if let Some(betrieb @ Betrieb::EingriffNoetig(_)) = betrieb {
        let ziel = einrichtungsziel(z).unwrap_or(("/einrichtung", "Einrichtung prüfen"));
        let grund = betrieb.gruende().first();
        return (
            "halt",
            grund.cloned().unwrap_or_else(|| "Eingriff nötig.".into()),
            Some(ziel),
        );
    }
    if kopf.gateway_getrennt {
        return (
            "halt",
            "Das Papier-Gateway nimmt keine Verbindung an.".into(),
            Some(("/aufgaben#gateway", "Gateway-Anmeldung prüfen")),
        );
    }
    if let Some((klasse, meldung, aktion)) = kopf.papierabgleich.meldung() {
        return (klasse, meldung, Some(aktion));
    }
    if !z.zeitplan.an {
        return (
            "offen",
            "Der Zeitplan ist aus.".into(),
            Some(("/papier/einrichtung#zeitplan", "Zeitplan ansehen")),
        );
    }
    match betrieb {
        Some(Betrieb::Bereit) if !z.lage_veraltet && heute.is_some() => {
            ("gut", "Papierbetrieb bereit.".into(), None)
        }
        Some(b) => (
            "offen",
            b.gruende()
                .first()
                .cloned()
                .unwrap_or_else(|| "DepotSchlopf prüft den Betriebsstand.".into()),
            None,
        ),
        None => (
            "offen",
            "DepotSchlopf prüft den Betriebsstand.".into(),
            None,
        ),
    }
}

fn heute_zeile(
    html: &mut String,
    klasse: &str,
    beschriftung: &str,
    meldung: &str,
    aktion: Option<Betriebsaktion>,
) {
    let _ = write!(
        html,
        "<p class=\"{klasse}\" data-heute>{beschriftung} · {}",
        maskiere(meldung)
    );
    if let Some((ziel, text)) = aktion {
        let _ = write!(html, " <a href=\"{ziel}\">{text}</a>");
    }
    html.push_str("</p>");
}

/// Gemeinsame, unabhängig von Formularen aufgefrischte Betriebsleiste.
pub fn betriebsleiste(start: &str, z: &Zustand, heute: Option<Datum>) -> String {
    betriebsleiste_mit_kurssperre(
        start,
        z,
        heute,
        None,
        None,
        false,
        &crate::betriebskopf::Kopf::default(),
    )
}

pub(crate) fn betriebsleiste_mit_kurssperre(
    start: &str,
    z: &Zustand,
    heute: Option<Datum>,
    kurssperre: Option<&str>,
    update_sperre: Option<&UpdateSperre>,
    update_freigabe_offen: bool,
    kopf: &crate::betriebskopf::Kopf,
) -> String {
    use crate::ibkr_abgleich::Anzeigenstand;
    let mut s = marke(start);
    let betrieb = z.gesamtstatus();
    let (klasse, meldung, aktion) =
        heute_im_betrieb(z, heute, betrieb.as_ref(), kurssperre.is_some(), kopf);
    let ruht = z.aktive_auftraege().next().is_none() && !z.neustart && update_sperre.is_none();
    let eingriff = kopf.papierabgleich.eingriff();
    let heute_sichtbar = ruht || eingriff;
    let _ = write!(
        s,
        "<span hidden data-otter=\"{}\"></span>",
        otter::pose(z, kurssperre.is_some())
    );
    s.push_str(&crate::schmuck::aussagen(z, heute, update_freigabe_offen));
    if heute_sichtbar
        && !(matches!(kopf.papierabgleich, Anzeigenstand::Erfolgreich(_))
            && meldung.contains("Abgleich erfolgreich"))
    {
        let beschriftung = if matches!(kopf.papierabgleich, Anzeigenstand::Bereichshalt(_)) {
            "<strong>Halt</strong>"
        } else {
            "<b>Heute</b>"
        };
        heute_zeile(&mut s, klasse, beschriftung, &meldung, aktion);
    }
    if !ruht {
        let satz =
            crate::betriebskopf::taetigkeit(z, heute, kurssperre.is_some(), update_sperre, kopf);
        let _ = write!(
            s,
            "<p class=\"betrieb\" data-taetigkeit><strong>{}</strong></p>",
            maskiere(&satz)
        );
    }
    if let Some(hinweis) = kopf.postausgang {
        let _ = write!(s, "<p class=\"offen\">{hinweis}</p>");
    }
    s.push_str("<details id=\"betriebsdetails\"><summary>Einzelheiten zum Betrieb</summary>");
    let abgleichsicht = matches!(
        kopf.papierabgleich,
        Anzeigenstand::Noetig | Anzeigenstand::Erfolgreich(_)
    );
    if ruht
        && (abgleichsicht || !eingriff && z.zeitplan.an)
        && !kopf.gateway_getrennt
        && kurssperre.is_none()
    {
        let satz = crate::betriebskopf::taetigkeit(z, heute, false, None, kopf);
        if !satz.is_empty() && satz != meldung {
            let _ = write!(s, "<p>{}</p>", maskiere(&satz));
        }
    }

    auftragsdetails(
        &mut s,
        z,
        heute,
        update_sperre.is_some(),
        klasse == "halt",
        kopf.zeitstrahl_sichtbar,
    );
    if update_sperre.is_none() {
        s.push_str(&update_hinweis(z, None, None));
    }
    if let Some(text) = kurssperre {
        s.push_str(text);
    }
    s.push_str("</details>");
    s
}

fn auftragsdetails(
    s: &mut String,
    z: &Zustand,
    heute: Option<Datum>,
    update_gesperrt: bool,
    halt: bool,
    zeitstrahl_sichtbar: bool,
) {
    if let Some(a) = z.aktive_auftraege().next() {
        let _ = write!(
            s,
            "<div class=\"betrieb aktiv\"><strong><progress aria-label=\"Auftrag läuft\"></progress>Jetzt: {}</strong> \
             <a href=\"/papier/#taetigkeit\">Fortschritt ansehen</a><p>Seit {} · {}</p>",
            maskiere(a.art.name()),
            maskiere(&zeit_text(a.start)),
            anlass_text(a.anlass)
        );
        if let Some(h) = &a.hinweis {
            let _ = write!(s, "<p>{}</p>", maskiere(h));
        } else {
            s.push_str("<p>DepotSchlopf arbeitet. Du musst den Auftrag nicht erneut starten.</p>");
        }
    } else if z.neustart {
        s.push_str("<div class=\"betrieb aktiv\"><strong>Update: Neustart wird vorbereitet.</strong><p>Die Oberfläche verbindet sich von selbst neu.</p>");
    } else if update_gesperrt {
        s.push_str("<div class=\"betrieb\"><strong>Aufträge warten auf den Abschluss des Updates.</strong>");
        s.push_str(&naechster_abschnitt(z, heute, true, zeitstrahl_sichtbar));
    } else {
        s.push_str("<div class=\"betrieb\"><strong>Im Moment läuft kein Auftrag.</strong>");
        if !halt && (z.automatik_status() == "an" || !z.warteschlange.is_empty()) {
            s.push_str(&naechster_abschnitt(z, heute, false, zeitstrahl_sichtbar));
        }
        if let Some(a) = z
            .verlauf
            .iter()
            .find(|a| a.anlass != Anlass::Hintergrund && !update_auftrag(a))
        {
            let (_, ergebnis) = ergebnis(a, z);
            let _ = write!(
                s,
                "<p>Zuletzt: {} · {} · <a href=\"/papier/#taetigkeit\">Ergebnis ansehen</a></p>",
                maskiere(a.art.name()),
                ergebnis
            );
        }
    }
    let danach = if z.laufend.is_some() || z.neustart {
        z.warteschlange.len()
    } else {
        z.warteschlange.len().saturating_sub(1)
    };
    match danach {
        0 => {}
        1 => s.push_str("<p>Danach wartet 1 Auftrag.</p>"),
        n => {
            let _ = write!(s, "<p>Danach warten {n} Aufträge.</p>");
        }
    }
    s.push_str("</div>");
}

pub(crate) fn update_leiste(
    start: &str,
    z: &Zustand,
    version: Option<&str>,
    gesperrt: bool,
) -> String {
    let mut s = marke(start);
    if !gesperrt
        && z.auftrag_stand(Art::Update).is_none()
        && let Some(angebot) = z.update_angebot().filter(|a| a.passt(version))
    {
        let _ = write!(
            s,
            "<p class=\"update-angebot\" title=\"Version {}\">Neue Version verfügbar · \
             <a href=\"/einrichtung#update\">Ansehen</a></p>",
            maskiere(crate::rueckfall::kurz(&angebot.neu))
        );
    }
    s
}

/// Die Papiergeld-Details (auch `/teil/live`).
pub fn live(token: &str, start: &str, z: &Zustand, jetzt: Zeitpunkt) -> String {
    live_mit_ki(
        token,
        start,
        z,
        jetzt,
        &LiveAngaben {
            ki: &Aufrufe::default(),
            update_sperre: None,
            ausblick: None,
            abgleich: None,
            protokolle: &BTreeSet::new(),
        },
    )
}

fn vorbereitung_auf_live(token: &str, z: &Zustand, jetzt: Zeitpunkt) -> String {
    let stand = match z.automatik_status() {
        "angehalten" => "Automatische Vorbereitung pausiert: Zeitplan angehalten.",
        "aus" => "Automatische Vorbereitung pausiert.",
        _ if z.zeitplan.vorbereitung == crate::zeitplan::VorbereitungsPlan::Lokal => {
            "Automatische Vorbereitung nur lokal. Ergebnisse unter NeuroSchlopf → Lokale Analysen. Von Hand werden Dachs und Maus kostenpflichtig gefragt."
        }
        _ if z.zeitplan.vorbereitung.aktiv() && z.zeitplan.nachrichten_an => {
            "Automatische Vorbereitung an börsenfreien Tagen ist eingeschaltet."
        }
        _ => "Automatische Vorbereitung an börsenfreien Tagen ist ausgeschaltet.",
    };
    let mut s =
        format!("<p>{stand} <a href=\"/papier/einrichtung#zeitplan\">Zeitplan ansehen</a></p>");
    if let Some(grund) = z
        .vorbereitung_pruefen(jetzt)
        .err()
        .and_then(vorbereitung_meldung)
    {
        let _ = write!(s, "<p class=\"leise\">{}</p>", maskiere(grund));
    } else if let Some(knopf) = abhilfe_knopf(token, z, Abhilfe::Vorbereiten, false) {
        s.push_str(&knopf);
    }
    s
}

pub(crate) struct LiveAngaben<'a> {
    pub(crate) ki: &'a Aufrufe,
    pub(crate) update_sperre: Option<&'a UpdateSperre>,
    pub(crate) ausblick: Option<&'a crate::ki_ausblick::Ausblick>,
    pub(crate) abgleich: Option<(Datum, Uhrzeit)>,
    pub(crate) protokolle: &'a BTreeSet<String>,
}

pub(crate) fn live_mit_ki(
    token: &str,
    start: &str,
    z: &Zustand,
    jetzt: Zeitpunkt,
    live: &LiveAngaben<'_>,
) -> String {
    let heute = ortszeit(jetzt).map(|(d, ..)| d);
    let mut s = marke(start);
    s.push_str(&gesamtstatus_teil(z, false));
    s.push_str(&zeitstrahl(z, jetzt, live));
    s.push_str(&taetigkeit(z, heute, live.ki, live.update_sperre));
    if let Some(ausblick) = live.ausblick {
        s.push_str(&ausblick.html(z, jetzt, live.update_sperre.is_some()));
    }
    if z.laufend.is_none()
        && !z.lage_veraltet
        && let Some(diagnose) = z
            .lage
            .as_ref()
            .and_then(|lage| lage.bild.wiederanlauf.as_ref())
    {
        diagnose.html(&mut s);
    }
    s.push_str(&update_hinweis(z, live.update_sperre, Some(jetzt)));
    if z.laufend.is_some() && z.lage.is_some() {
        s.push_str("<p class=\"leise\">Das Lagebild zeigt den Stand vor dem laufenden Auftrag und wird danach aktualisiert.</p>");
    }
    match &z.lage {
        Some(l) => s.push_str(&depot_lage::html::inhalt_mit_zeit(
            &l.bild,
            &|a| {
                if a == Abhilfe::Vorbereiten {
                    return Some(vorbereitung_auf_live(token, z, jetzt));
                }
                None
            },
            false,
            jetzt,
        )),
        None => s.push_str("<section><p class=\"leise\">Lagebild wird berechnet …</p></section>"),
    }
    s
}

pub(crate) fn simulationswerkzeug(token: &str, z: &Zustand) -> String {
    let mut s = String::new();
    s.push_str("<details id=\"ki-simulation\"><summary>KI-Simulation</summary>");
    s.push_str(&auftrag_knopf(
        token,
        z,
        Art::Simulation,
        Art::Simulation.name(),
        false,
    ));
    s.push_str("<p class=\"leise\">Verbraucht echtes KI-Budget. Keine Orders. Die Erstmeinungen können Szenarien für drei und sechs Monate enthalten. Das kann mehr Token kosten.</p>");
    if let Some(lauf) = z
        .laufend
        .iter()
        .chain(z.verlauf.iter())
        .find(|a| a.art == Art::Simulation)
    {
        s.push_str(&protokoll(lauf, true));
    }
    s.push_str("</details>");
    s
}

/// Kurzer Stand fuer die Einrichtung (auch `/teil/status`).
pub fn status(_token: &str, start: &str, z: &Zustand, _heute: Option<Datum>) -> String {
    format!("{}{}", marke(start), gesamtstatus_teil(z, true))
}

fn regel(w: Wer) -> &'static str {
    match w {
        Wer::Kursquelle => "8 bis 64 Großbuchstaben und Ziffern",
        Wer::KursquelleUs => "20 bis 64 Kleinbuchstaben und Ziffern",
        Wer::Berater(_) => "20 bis 256 Zeichen aus A-Z, a-z, 0-9, _ und -",
        Wer::Gemini => {
            "Kopiere den vollständigen API-Schlüssel aus Google AI Studio. Schlüssel mit AQ. werden unterstützt."
        }
    }
}

/// Eingaben des Zeitplan-Formulars, die nach einer Ablehnung wieder im Formular stehen. Nur
/// gueltige Werte werden uebernommen; ein Schluessel ist nie dabei.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entwurf {
    pub termine: Option<(u8, u8)>,
    pub kurse: Option<(u8, u8)>,
    pub papier_danach: Option<bool>,
    pub nachrichten_an: Option<bool>,
    pub vorbereitung_an: Option<bool>,
    pub lokal: Option<bool>,
    pub hinweis_an: Option<bool>,
}

impl Entwurf {
    /// Aus einem Formular oder der Abfrage einer Seite. Ohne `entwurf=ja` ist nichts zu
    /// uebernehmen (sonst waeren fehlende Haken nicht von einem fehlenden Entwurf zu trennen).
    pub fn aus_formular(f: &[(String, String)]) -> Entwurf {
        let haken = |n: &str| match feld(f, n) {
            None => Some(false),
            Some("ja") => Some(true),
            Some(_) => None,
        };
        let zeit = |n: &str| feld(f, n).and_then(lies_uhrzeit);
        let ist_formular = feld(f, "t").is_some() || feld(f, "entwurf") == Some("ja");
        if !ist_formular {
            return Entwurf::default();
        }
        Entwurf {
            termine: zeit("termine"),
            kurse: zeit("kurse"),
            papier_danach: haken("papier_danach"),
            nachrichten_an: haken("nachrichten_an"),
            vorbereitung_an: haken("vorbereitung_an"),
            lokal: feld(f, "vorbereitung_art").map(|wert| wert != "extern"),
            hinweis_an: haken("hinweis_an"),
        }
    }

    /// Als Teil einer Abfrage (`&entwurf=ja&...`), nur mit gueltigen Werten.
    pub fn als_abfrage(&self) -> String {
        let mut q = String::from("&entwurf=ja");
        if self.vorbereitung_an == Some(true) {
            q.push_str("&vorbereitung_an=ja");
        }
        if let Some(lokal) = self.lokal {
            q.push_str(if lokal {
                "&vorbereitung_art=lokal"
            } else {
                "&vorbereitung_art=extern"
            });
        }
        if self.hinweis_an == Some(true) {
            q.push_str("&hinweis_an=ja");
        }
        if self.nachrichten_an == Some(true) {
            q.push_str("&nachrichten_an=ja");
        }
        if self.papier_danach == Some(true) {
            q.push_str("&papier_danach=ja");
        }
        for (n, w) in [("termine", self.termine), ("kurse", self.kurse)] {
            if let Some(u) = w {
                let _ = write!(q, "&{n}={}", uhrzeit_text(u).replace(':', "%3A"));
            }
        }
        q
    }

    fn leer(self) -> bool {
        self == Entwurf::default()
    }
}

/// Was die Einrichtung ueber Gespeichertes weiss.
#[derive(Clone, Debug)]
pub struct Einrichtung {
    pub quellenbelege: String,
    /// Stand je Schluessel aus Anmeldeverwaltung und Anbieterprotokoll.
    /// Versuche heute und in den letzten 24 Stunden.
    pub alpha_kontingent: Option<(usize, usize)>,
    pub schluessel: Vec<(Wer, SchluesselStand)>,
    /// Inhalt von `daten/ki.halt`, falls die Sperre des Kostenschutzes liegt.
    pub ki_halt: Result<Option<String>, String>,
    /// Inhalt von `daten/kurse.halt`, falls die Kurssperre liegt.
    pub kurse_halt: Result<Option<String>, String>,
    /// Journalabdruck und Bargeld fuer eine freigabefaehige Papier-Sperre.
    pub papier_freigabe: Option<depot_lage::PapierFreigabeAngebot>,
    /// `Some(true)`: Datei stimmt mit dem aktiven Zeitplan ueberein; `Some(false)`: weicht ab
    /// oder ist unlesbar; `None`: keine Datei (Voreinstellung).
    pub zeitplan_gespeichert: Option<bool>,
    pub ki_einstellungen: String,
    pub pflanzen: String,
    pub sec_kontakt: String,
    /// Abgelehnte Eingaben, die wieder im Formular stehen.
    pub entwurf: Entwurf,
    pub autostart: autostart::Stand,
    /// Eine gültige IBKR-Papierkontonummer ist lokal gespeichert.
    pub ibkr_einstiegslink: String,
    pub wurzel: String,
    pub grenzen: Vec<Grenzwert>,
    /// Staende, die nach einem Update zurueckgesetzt wurden (`daten/update_abgelehnt.txt`),
    /// oder warum die Datei nicht lesbar ist.
    pub abgelehnt: Result<Vec<String>, String>,
}

fn schluessel_teil(token: &str, e: &Einrichtung, s: &mut String) {
    s.push_str(
        "<section id=\"schluessel\"><h2>Zugangsdaten (API-Schlüssel)</h2>\
         <p>DepotSchlopf speichert deine Schlüssel nur in der Windows-Anmeldeinformationsverwaltung \
         und nutzt sie <strong>ab dem nächsten Lauf</strong>.</p>\
         <details><summary>Wie prüft DepotSchlopf die Schlüssel?</summary>\
         <p>Die Prüfung erfolgt beim regulären Abruf, ohne zusätzliche kostenpflichtige Testaufrufe. \
         Die Tabelle zeigt nur den Stand und die letzte Rückmeldung des Anbieters. \
         Die Schlüssel bleiben verborgen.</p></details>",
    );
    s.push_str(SCHLUESSEL_TABELLE);
    for (w, st) in &e.schluessel {
        let kontingent = if *w == Wer::Kursquelle {
            e.alpha_kontingent.map_or_else(
                || "<br>Alpha-Vantage-Kontingent derzeit unlesbar".into(),
                |(heute, gesamt)| {
                    format!(
                        "<br>Heute {heute} von {} Anfragen · letzte 24 Stunden: {gesamt}",
                        depot_lage::abrufkontingent::AV_TAG
                    )
                },
            )
        } else {
            String::new()
        };
        schluessel_zeile(s, token, *w, *st, &kontingent);
    }
    s.push_str("</table></section>");
}

pub(crate) const SCHLUESSEL_TABELLE: &str =
    "<table class=\"zugang-tabelle\"><tr><th>Wofür</th><th>Stand</th><th>Neu hinterlegen</th></tr>";

pub(crate) fn schluessel_zeile(
    s: &mut String,
    token: &str,
    wer: Wer,
    stand: SchluesselStand,
    zusatz: &str,
) {
    let klasse = stand.klasse();
    let text = maskiere(&stand.text());
    let name = maskiere(wer.name());
    let _ = write!(
        s,
        "<tr><td>{name}<br><span class=\"leise\">{}</span></td>\
         <td data-titel=\"Stand\"><span class=\"{klasse}\">{text}</span>{zusatz}</td><td data-titel=\"Neu hinterlegen\">",
        maskiere(wer.adresse())
    );
    schluessel_formular(s, token, wer, false);
    s.push_str("</td></tr>");
}

pub(crate) fn schluessel_formular(s: &mut String, token: &str, wer: Wer, aufgaben: bool) {
    let rueckweg = if aufgaben {
        "<input type=\"hidden\" name=\"ziel\" value=\"aufgaben\">"
    } else {
        ""
    };
    let name = maskiere(wer.name());
    let knopf = if wer == Wer::Gemini {
        "Gemini-Schlüssel speichern"
    } else {
        "Schlüssel speichern"
    };
    let _ = write!(
        s,
        "<form method=\"post\" action=\"/schluessel\" data-aenderungen>\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"wer\" value=\"{}\">{rueckweg}\
         <input aria-label=\"Schlüssel für {name}\" type=\"password\" name=\"wert\" autocomplete=\"new-password\" required>\
         <div class=\"speicher-aktionen\"><p data-speicherstand role=\"status\">Noch keinen neuen Schlüssel eingegeben.</p><button data-speichern-hervorheben type=\"submit\">{knopf}</button></div>\
         <div class=\"leise\">{}</div></form>",
        maskiere(token),
        wer.kurz(),
        regel(wer)
    );
}

/// Was bei einer abgebrochenen KI-Anfrage geschieht, in Alltagssprache (Maus, 05.11.2026).
pub const KI_VERBINDUNG: &str = "<details id=\"ki-verbindung\"><summary>Wenn die Verbindung bei \
     einer KI-Anfrage wegbricht</summary><ul>\
     <li><b>Die Anfrage ist gar nicht erst hinausgegangen</b> (kein Internet, Adresse nicht \
     gefunden, Verbindung abgewiesen): Sie hat nichts gekostet. DepotSchlopf versucht es nach 30 \
     und nach 60 Sekunden von selbst noch einmal. Klappt es dann nicht, läuft der Papiertag \
     heute ohne diese KI. Du musst nichts tun.</li>\
     <li><b>Die Anfrage war schon abgeschickt, dann brach die Verbindung ab</b>: Sie kann beim \
     Anbieter angekommen sein und Geld gekostet haben, ohne dass DepotSchlopf die Antwort kennt. \
     Ein zweiter Versuch könnte doppelt kosten. Deshalb fragt DepotSchlopf nicht noch einmal, \
     sondern hält Dachs und Maus an. Du siehst im Konto des Anbieters nach, was der Aufruf gekostet \
     hat, und hebst die Sperre hier auf.</li></ul></details>";

fn kostenschutz_teil(token: &str, e: &Einrichtung, s: &mut String) {
    let kopf = "<section id=\"kostenschutz\"><h2>Sperre des Kostenschutzes</h2>";
    let inhalt = match &e.ki_halt {
        Ok(None) => {
            s.push_str("<div id=\"kostenschutz\">");
            s.push_str(KI_VERBINDUNG);
            s.push_str("</div>");
            return;
        }
        Ok(Some(t)) => t,
        Err(f) => {
            let _ = write!(
                s,
                "{kopf}<p class=\"halt\">{}. Die KI wird nicht gefragt, bis die Datei lesbar ist.</p></section>",
                maskiere(f)
            );
            return;
        }
    };
    let _ = write!(
        s,
        "{kopf}<p class=\"halt\">Dachs und Maus pausieren bei Papiertag und Vorbereitung: Ein KI-Aufruf kostete mehr als reserviert oder seine Kosten sind offen. \
         Kostenlose Gemini-Zuarbeit kann weiterlaufen.</p>\
         <details><summary>Kostenbeleg und Reservierung ansehen</summary><pre>{}</pre>\
         <p>Die Reservierung bleibt gebucht. Bei neuen Kostenabweichungen sperrt DepotSchlopf die KI erneut.</p>\
         <p>Der Sperrgrund bleibt unter <code>daten/ki_halt_aufgehoben.txt</code> erhalten.</p></details>{}\
         <form method=\"post\" action=\"/kostenschutz\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <label><input type=\"checkbox\" name=\"geprueft\" value=\"ja\" required> \
         Ich habe die Kosten beim Anbieter geprüft.</label>\
         <p>Mit Ja im Windows-Dialog erlaubst du wieder kostenpflichtige KI-Anfragen. Bei Nein bleibt die Kostensperre bestehen.</p>\
         <button type=\"submit\">Freigabedialog öffnen</button></form></section>",
        maskiere(inhalt),
        KI_VERBINDUNG,
        maskiere(token),
        kostenschutz::abdruck(inhalt)
    );
}

pub(crate) fn kurssperre_status(daten: &std::path::Path, heute: Option<Datum>) -> Option<String> {
    use depot_lage::kurssperre;
    let text = match kurssperre::lies(daten) {
        Ok(None) => return None,
        Ok(Some(sperre)) => {
            let zeit = sperre.seit.map_or_else(|| "unbekannt".into(), zeit_text);
            let naechste = if sperre.art != kurssperre::Art::Unklar {
                ""
            } else if sperre.quelle.is_none() {
                " · Prüfung in der Einrichtung"
            } else if heute.is_some_and(|tag| kurssperre::pruefdatum(daten) == Some(tag)) {
                " · Nächste automatische Prüfung frühestens morgen"
            } else {
                " · Automatische Prüfung beim nächsten Termin- oder Kurslauf"
            };
            format!(
                "Kurssperre seit {zeit}: {} · {}{naechste}",
                sperre.grund,
                sperre.art.text()
            )
        }
        Err(_) => "Kurssperre: Datei unlesbar".into(),
    };
    Some(format!(
        "<div class=\"betrieb halt\">{} · <a href=\"/einrichtung#kurssperre\">Einrichtung</a></div>",
        maskiere(&text)
    ))
}

fn kurssperre_teil(token: &str, z: &Zustand, e: &Einrichtung, s: &mut String) {
    let inhalt = match &e.kurse_halt {
        // Ohne Kurssperre kein eigener Abschnitt: Sie kommt nur nach einem Sicherheitsabbruch vor.
        Ok(None) => return,
        Ok(Some(t)) => t,
        Err(f) => {
            let _ = write!(
                s,
                "<section id=\"kurssperre\"><h2>Kurssperre</h2><p class=\"halt\">{}. Kein \
                 Abruf und kein Papiertag, bis die Datei lesbar ist.</p></section>",
                maskiere(f)
            );
            return;
        }
    };
    let _ = write!(
        s,
        "<section id=\"kurssperre\"><h2>Kurssperre</h2>\
         <p class=\"halt\">Reguläre Kursabrufe und Papiertage pausieren. Unklare Altfälle prüft DepotSchlopf automatisch.</p>\
         <details><summary>Sperrgrund und Prüfabruf ansehen</summary><pre>{}</pre>\
         <p>Die Diagnose liest je Wert einmal im Abstand von 15 Sekunden. Das kann mehrere Minuten dauern.</p>\
         <p>Unter Papiergeld → Tätigkeit siehst du Quelle, erkannten Zugang und Antwortart. Antworten und Kurse werden bei der Diagnose nicht gespeichert.</p>\
         <p>Erneuere einen zweifelhaften Schlüssel beim Anbieter und hinterlege ihn unter Zugangsdaten.</p>\
         <p>Nach der Freigabe ruft DepotSchlopf alle Kurse neu ab und prüft sie. Der Sperrgrund bleibt unter <code>daten/kurse_halt_aufgehoben.txt</code> erhalten.</p></details>\
         <p>Der Prüfabruf verbraucht Quellenkontingent. Die Sperre bleibt bestehen.</p>{}\
         <form method=\"post\" action=\"/kurssperre\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <label><input type=\"checkbox\" name=\"geprueft\" value=\"ja\" required> \
         Ich habe den Schlüssel der Kursquelle geprüft und bei Bedarf erneuert.</label>\
         <p>Mit Ja im Windows-Dialog sind reguläre Kursabrufe wieder möglich. Bei Nein bleibt die Kurssperre bestehen.</p>\
         <button type=\"submit\">Freigabedialog öffnen</button></form></section>",
        maskiere(inhalt),
        auftrag_knopf(
            token,
            z,
            Art::Kursdiagnose,
            "Kurssperre sicher untersuchen",
            true
        ),
        maskiere(token),
        kostenschutz::abdruck(inhalt)
    );
}

fn abrufplan(z: &Zustand, art: Art, heute: Option<Datum>) -> String {
    if z.automatik_fehler().is_some() {
        return "Zeitplan angehalten".into();
    }
    if !z.zeitplan.an {
        return "Zeitplan aus".into();
    }
    if art == Art::Nachrichten {
        return if z.zeitplan.nachrichten_an {
            format!("Täglich {ZEITFENSTER} · mindestens 90 Minuten Abstand")
        } else {
            "Separater Zeitplan aus".into()
        };
    }
    let Some(mut tag) = heute else {
        return "Datum unklar".into();
    };
    for _ in 0..8 {
        if let Some((u, lauf, _)) = geplante_abrufe(z.zeitplan, &z.erledigt, tag, &z.boersen)
            .into_iter()
            .find(|(_, lauf, fertig)| !*fertig && passt_zum_auftrag(art, *lauf))
        {
            let ort = if let Art::KurseVon(b) = lauf {
                format!("{} · ", b.name())
            } else {
                String::new()
            };
            return format!("{ort}{} ab {}", datum_text(tag), uhrzeit_text(u));
        }
        let Some(morgen) = crate::zeitplan::tag_danach(tag) else {
            break;
        };
        tag = morgen;
    }
    "Kein Termin in den nächsten acht Tagen".into()
}

fn abrufstand(s: &mut String, z: &Zustand, art: Art) {
    let aktuell = aktueller_auftrag(z, art);
    let laeufe = || {
        z.verlauf
            .iter()
            .chain(&z.zeitstrahl_verlauf.quellen)
            .filter(|a| passt_zum_auftrag(art, a.art))
    };
    let letzter = laeufe().max_by_key(|a| a.start);
    let licht = match (aktuell, letzter.and_then(|a| a.erfolg)) {
        (Some((_, status)), _) if status.starts_with("läuft") => "lauf",
        (Some(_), _) => "blau",
        (_, Some(true)) => "gut",
        (_, Some(false)) => "bernstein",
        _ => "aus",
    };
    let _ = write!(
        s,
        "<span class=\"glas {licht}\" aria-hidden=\"true\"></span>"
    );
    if let Some((lauf, status)) = aktuell {
        let _ = write!(s, "<strong>{} · {status}</strong>", maskiere(lauf.name()));
    }
    if let Some(a) = letzter {
        if aktuell.is_some() {
            s.push_str("<br>Zuletzt ");
        }
        match a.art {
            Art::KurseVon(boerse) => {
                let _ = write!(s, "{} · ", maskiere(boerse.name()));
            }
            Art::Kurse => s.push_str("Alle Börsen · "),
            _ => {}
        }
        let (klasse, text) = ergebnis(a, z);
        let _ = write!(
            s,
            "<span class=\"{klasse}\">{text}</span> {}",
            maskiere(&zeit_text(a.ende.unwrap_or(a.start)))
        );
        if a.erfolg != Some(true)
            && let Some(ok) = laeufe()
                .filter(|b| b.erfolg == Some(true))
                .max_by_key(|b| b.start)
        {
            let _ = write!(
                s,
                "<br>Letzter Erfolg · {} · {}",
                maskiere(ok.art.name()),
                maskiere(&zeit_text(ok.ende.unwrap_or(ok.start)))
            );
        }
    } else if aktuell.is_none() {
        s.push_str("<span class=\"leise\">Kein abgeschlossener Auftrag belegt</span>");
    }
}

pub(crate) fn quellen_teil(
    token: &str,
    start: &str,
    z: &Zustand,
    alpha: Option<(usize, usize)>,
    heute: Option<Datum>,
) -> String {
    let mut s = marke(start);
    let _ = write!(
        s,
        "<section id=\"quellen\"><div class=\"einrichtungskopf\"><h2>Datenquellen</h2>\
         <a id=\"quellen-protokolle\" href=\"/papier/#taetigkeit\">Abrufprotokolle</a></div>\
         <p>Der <a id=\"quellen-zeitplan\" href=\"/papier/einrichtung#zeitplan\">Zeitplan</a> ist {}.</p>\
         <div class=\"breit\"><table class=\"quellen-tabelle\">\
         <thead><tr><th>Quelle</th><th>Auftragsstand</th><th>Nächster Plantermin</th></tr></thead><tbody>",
        z.automatik_status()
    );
    let mut knoepfe = String::new();
    for (art, name, anbieter) in [
        (
            Art::Kurse,
            "Schlusskurse",
            "Alpha Vantage (Xetra) · Tiingo (USA) · EZB (Wechselkurse)",
        ),
        (
            Art::Termine,
            "Termine",
            "EZB und Fed · US-Quartalstermine (Alpha Vantage) · SEC-Meldungen (optional) · EZB New CISS",
        ),
        (
            Art::Nachrichten,
            "Schlagzeilen und Ad-hoc-Meldungen",
            "tagesschau, BBC World und FinanzNachrichten.de · auch beim Kurslauf",
        ),
    ] {
        let _ = write!(
            s,
            "<tr><td><strong>{name}</strong><br><span class=\"leise\">{anbieter}</span></td><td>"
        );
        abrufstand(&mut s, z, art);
        if art == Art::Termine
            && let Some(t) = z.zeitstrahl_verlauf.sec_geprueft
        {
            let _ = write!(
                s,
                "<br>SEC-Antworten geprüft · Lauf beendet {}",
                zeit_text(t)
            );
        }
        let _ = write!(
            s,
            "</td><td>{}</td></tr>",
            maskiere(&abrufplan(z, art, heute))
        );
        knoepfe.push_str(&auftrag_knopf(token, z, art, art.name(), false));
        if art == Art::Kurse {
            let kontingent = alpha.map_or_else(
                || "Alpha-Vantage-Tageskontingent unbekannt.".into(),
                |(heute, _)| {
                    format!(
                        "Heute {heute} von {} Alpha-Vantage-Anfragen.",
                        depot_lage::abrufkontingent::AV_TAG
                    )
                },
            );
            let _ = write!(
                s,
                "<tr><td colspan=\"3\" class=\"leise\">{kontingent}</td></tr>"
            );
        }
    }
    let _ = write!(
        s,
        "</tbody></table></div><p class=\"leise\">Der Status gilt für den Auftrag. Einzelne Quellen können ausfallen oder übersprungen werden. €STR wird nur für den Export abgerufen. Den Dividendenabruf startest du per Befehl.</p><details id=\"quellen-manuell\">\
         <summary id=\"quellen-manuell-knopf\">Verbindungstest · Daten manuell abrufen</summary>\
         <p>Jeder Test ruft echte Daten ab und speichert das Ergebnis im Journal. \
         Die Kursquellen brauchen Schlüssel. Termine und Schlagzeilen sind ohne Schlüssel abrufbar. \
         Zwischen zwei Schlagzeilenabrufen liegen mindestens 90 Minuten.</p>\
         <p>An börsenfreien Tagen kann ein erfolgreicher Schlagzeilenabruf die automatische \
         Vorbereitung auslösen, wenn sie eingeschaltet ist. <strong>Die Vorbereitung verbraucht KI-Budget.</strong></p>\
         <div class=\"aktionszeile\">{knoepfe}</div></details></section>"
    );
    s
}

fn zeitplan_voraussetzungen(zustand: &Zustand) -> (String, &'static str) {
    let mut voraussetzung = String::new();
    let mut gesperrt = "";
    if !zustand.zeitplan.an {
        match zustand.einschalten_erlaubt() {
            Ok(()) => {}
            Err(ZeitplanAbgelehnt::Einrichtung(fehlt)) => {
                gesperrt = " disabled";
                voraussetzung
                    .push_str("<p>Einschalten geht erst, wenn diese Punkte erledigt sind.</p><ul>");
                for punkt in fehlt {
                    let _ = write!(voraussetzung, "<li>{}</li>", maskiere(&punkt));
                }
                voraussetzung.push_str("</ul>");
                if let Some((ziel, text)) = einrichtungsziel(zustand) {
                    let _ = write!(voraussetzung, "<p><a href=\"{ziel}\">{text}</a></p>");
                }
            }
            Err(_) => {
                gesperrt = " disabled";
                voraussetzung.push_str(
                    "<p>Der Dienst prüft die Einrichtung. Lade den Stand \
                    nach ein paar Sekunden neu.</p>",
                );
            }
        }
    }
    if !gesperrt.is_empty() {
        voraussetzung.push_str(
            "<form method=\"get\" action=\"/papier/einrichtung#zeitplan\">\
             <button type=\"submit\">Stand neu laden</button></form>",
        );
    }
    (voraussetzung, gesperrt)
}

fn einrichtungsziel(z: &Zustand) -> Option<(&'static str, &'static str)> {
    let l = z.lage.as_ref()?;
    l.bild.punkte.iter().find_map(|p| match p.abhilfe {
        Some(Abhilfe::JournalEinrichten) => {
            Some(("/papier/einrichtung#journal", "Journal einrichten"))
        }
        Some(Abhilfe::KostenschutzPruefen) => {
            Some(("/einrichtung#kostenschutz", "Kostenschutz prüfen"))
        }
        Some(Abhilfe::KurssperrePruefen) => Some(("/einrichtung#kurssperre", "Kurssperre prüfen")),
        Some(
            Abhilfe::SchluesselKursquelle
            | Abhilfe::SchluesselKursquelleUs
            | Abhilfe::SchluesselBerater(_),
        ) => Some(("/einrichtung#schluessel", "Zugangsdaten prüfen")),
        _ => None,
    })
}

fn zeitplan_felder(p: &Zeitplan, ent: &Entwurf, s: &mut String) {
    let lokal = ent
        .lokal
        .unwrap_or(p.vorbereitung != crate::zeitplan::VorbereitungsPlan::An);
    let haken = |b: bool| if b { " checked" } else { "" };
    let kurse_hinweis = if crate::zeitplan::morgenplan(p) {
        "Im Morgenlauf gilt der letzte abgeschlossene Handelstag je Börse."
    } else {
        "Kursabruf und Papiertag sind angehalten. Speichere eine Kursabrufzeit zwischen 07:00 und 08:30."
    };
    let _ = write!(
        s,
        "<div class=\"zeitplan-gruppen\">\
         <fieldset><legend>Daten für Übersicht und Papiergeld</legend>\
         <div class=\"formularfelder\">\
         <label>Termine abrufen um <input type=\"time\" name=\"termine\" value=\"{}\" aria-describedby=\"zeitplan-uhrzeit\" required></label>\
         <label>Schlusskurse um <input type=\"time\" name=\"kurse\" value=\"{}\" aria-describedby=\"zeitplan-uhrzeit zeitplan-kurse\" required></label></div>\
         <p id=\"zeitplan-uhrzeit\" class=\"leise\">Handelstage · Frankfurter Zeit (24 Stunden) · Kursabruf 07:00–08:30 Uhr.</p>\
         <p id=\"zeitplan-kurse\" class=\"leise\">{kurse_hinweis}</p>\
         <div class=\"zeitplan-wahl\">\
         <label><input type=\"checkbox\" name=\"nachrichten_an\" value=\"ja\"{} aria-describedby=\"zeitplan-schlagzeilen\"> \
         Zusätzliche Schlagzeilen kostenlos abrufen</label>\
         <p id=\"zeitplan-schlagzeilen\" class=\"leise\">Täglich {ZEITFENSTER}, frühestens alle 90 Minuten.</p>\
         </div></fieldset>\
         <fieldset><legend>Nur Papiergeld</legend>\
         <div class=\"zeitplan-wahl\">\
         <label><input type=\"checkbox\" name=\"papier_danach\" value=\"ja\"{} aria-describedby=\"zeitplan-papiertag\"> \
         Papiertag nach dem letzten Kursabruf starten</label>\
         <p id=\"zeitplan-papiertag\" class=\"leise\">Heute muss mindestens ein Kursabruf gelingen. Für jede Börse mit Depotbestand ist ein erfolgreicher Abruf nötig.</p></div>\
         <div class=\"zeitplan-wahl\">\
         <label><input type=\"checkbox\" name=\"vorbereitung_an\" value=\"ja\"{} aria-describedby=\"zeitplan-vorbereitung\"> \
         An börsenfreien Tagen den nächsten Handelstag vorbereiten</label>\
         <p id=\"zeitplan-vorbereitung\">Erst nach bestätigtem Update und erfolgreichem Schlagzeilenabruf.</p></div>\
         <div class=\"formularfelder\"><label>Auswertung <select name=\"vorbereitung_art\" aria-describedby=\"vorbereitung-art\"><option value=\"lokal\"{}>Nur lokal vorbereiten</option>\
         <option value=\"extern\"{}>Dachs und Maus fragen</option></select></label></div>\
         <p id=\"vorbereitung-art\">Für die lokale Tagesnotiz in NeuroSchlopf muss die lokale KI laufen. Ohne freies Zeitfenster entfällt die Notiz. Es gibt keinen kostenpflichtigen Ersatz. \
         <strong>Dachs und Maus · Diese Vorbereitung nutzt KI-Budget.</strong></p>\
         </fieldset></div>\
         <div class=\"zeitplan-wahl zeitplan-dienst\">\
         <label><input type=\"checkbox\" name=\"hinweis_an\" value=\"ja\"{} aria-describedby=\"zeitplan-windows\"> \
         Windows-Hinweise für den Dienst</label>\
         <p id=\"zeitplan-windows\" class=\"leise\">Bei „Eingriff nötig“, Kurssperre oder ausgefallenem Papiertag. Auch bei ausgeschaltetem Zeitplan.</p></div>",
        uhrzeit_text(ent.termine.unwrap_or(p.termine)),
        uhrzeit_text(ent.kurse.unwrap_or(p.kurse)),
        haken(ent.nachrichten_an.unwrap_or(p.nachrichten_an)),
        haken(ent.papier_danach.unwrap_or(p.papier_danach)),
        haken(ent.vorbereitung_an.unwrap_or(p.vorbereitung.aktiv())),
        if lokal { " selected" } else { "" },
        if lokal { "" } else { " selected" },
        haken(ent.hinweis_an.unwrap_or(p.hinweis.aktiv()))
    );
}

fn zeitplan_teil(token: &str, zustand: &Zustand, e: &Einrichtung, s: &mut String) {
    let p: &Zeitplan = &zustand.zeitplan;
    let fehler = zustand.automatik_fehler();
    let gespeichert = match (e.zeitplan_gespeichert, fehler) {
        (_, Some(f)) => format!("<p class=\"halt\">{}</p>", maskiere(f)),
        (Some(true), None) => {
            "<p class=\"zeitplan-gespeichert\">Einstellungen gespeichert.</p>".into()
        }
        (Some(false), None) => "<p class=\"offen\">Datei weicht vom laufenden Stand ab.</p>".into(),
        (None, None) => "<p>Es gelten die voreingestellten Uhrzeiten.</p>".into(),
    };
    let ent = &e.entwurf;
    let entwurf_hinweis = if ent.leer() {
        String::new()
    } else {
        format!(
            "<p class=\"offen\">Das Formular zeigt deine letzten, nicht gespeicherten Eingaben. \
             Gespeicherte Uhrzeiten: Termine {}, Kurse {}.</p>",
            uhrzeit_text(p.termine),
            uhrzeit_text(p.kurse)
        )
    };
    let (voraussetzung, gesperrt) = zeitplan_voraussetzungen(zustand);
    let stand = p.abdruck();
    let betrieb = zustand.automatik_status();
    let token = maskiere(token);
    let schalter = if p.an {
        format!(
            "<form method=\"post\" action=\"/zeitplan\"><input type=\"hidden\" name=\"t\" value=\"{token}\"><input type=\"hidden\" name=\"aktion\" value=\"aus\"><button type=\"submit\" aria-describedby=\"zeitplan-bereiche zeitplan-echt\">Zeitplan ausschalten</button></form>"
        )
    } else if gesperrt.is_empty() {
        "<p>Zum Starten wähle unten <b>Speichern und Zeitplan einschalten</b>.</p>".into()
    } else {
        "<p>Du kannst die Einstellungen schon speichern.</p>".into()
    };
    let einschalten = if p.an {
        String::new()
    } else {
        format!(
            "<button class=\"primaer\" type=\"submit\" aria-describedby=\"zeitplan-bereiche zeitplan-echt\" name=\"aktion\" value=\"speichern_an\"{gesperrt}>Speichern und Zeitplan einschalten</button>"
        )
    };
    let entwurf = if ent.leer() { "nein" } else { "ja" };
    let (speicher_text, speicher_hinweis) = if p.an {
        ("Zeitplan speichern", "Der Zeitplan bleibt eingeschaltet.")
    } else {
        (
            "Nur speichern · Zeitplan bleibt aus",
            "„Nur speichern“ lässt die Automatik aus.",
        )
    };
    let _ = write!(
        s,
        "<section id=\"zeitplan\"><div class=\"zeitplan-kopf\"><h2>Zeitplan</h2>\
         <p id=\"zeitplan-bereiche\">Hauptschalter für Papiergeld und Echtgeld · <b>{betrieb}</b></p>\
         {gespeichert}{schalter}</div>\
         <p id=\"zeitplan-echt\"><strong>Echtgeld</strong> · Der automatische IBKR-Abgleich hat eigene Zeiten und muss separat eingeschaltet sein. \
         Neue Aufträge erfordern deine Handelsfreigabe. Beim Ausschalten entfällt die automatische Prüfung offener Kaufreste. Prüfe offene Aufträge direkt bei IBKR.</p>\
         {voraussetzung}{entwurf_hinweis}\
         <form id=\"zeitplan-formular\" method=\"post\" action=\"/zeitplan\" data-aenderungen data-entwurf=\"{entwurf}\">\
         <input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <input type=\"hidden\" name=\"planstand\" value=\"{stand}\">"
    );
    zeitplan_felder(p, ent, s);
    let _ = write!(
        s,
        "<details id=\"zeitplan-erklaerung\"><summary>Details zu Zeitplan, Kursen und Hinweisen</summary>\
         <p>Beim Ausschalten entfallen wartende automatische Aufträge. Laufende Aufträge laufen zu Ende.</p>\
         <p>Die Uhrzeiten oben steuern keine IBKR-Abgleiche. Für den Kursabruf ist bei beiden Börsen 07:30 Uhr Frankfurter Zeit voreingestellt.</p>\
         <p>Schlagzeilen sind für das Weltmodell empfohlen. Wenn du auch die Vorbereitung einschaltest, \
         kann ein erfolgreicher Abruf sie an börsenfreien Tagen auslösen. Möglich {ZEITFENSTER}.</p>\
         <p>Die lokale Tagesnotiz bleibt von den Erstmeinungen getrennt. Sobald die lokale Anfrage begonnen hat, entfällt für diesen Tag die externe Automatik auch nach einem Wechsel.</p><p>Für Dachs und Maus gelten der Tagesrahmen und die Rücklage für Erstmeinungen. {VORBEREITUNG_HAEUFIGKEIT} \
         An Handelstagen werden die externen Hypothesen in den regulären Aufrufen neu geprüft.</p>\
         <p>Windows zeigt bei einem neuen Grund für „Eingriff nötig“ oder einem ausgefallenen Papiertag eine Sprechblase im Infobereich. Der Hinweis löst keine Aktion aus.</p></details>\
         <div class=\"speicher-aktionen\"><div class=\"zeitplan-tasten\">\
         <button type=\"submit\" name=\"aktion\" value=\"speichern\" data-speichern-hervorheben>{speicher_text}</button>{einschalten}</div>\
         <div><p data-speicherstand role=\"status\">Änderungen werden erst durch Speichern wirksam.</p>\
         <p class=\"leise\">{speicher_hinweis}</p></div></div></form></section>"
    );
}

fn autostart_teil(token: &str, e: &Einrichtung, s: &mut String) {
    const BESTAETIGUNG: &str = "<label><input type=\"checkbox\" name=\"geprueft\" value=\"ja\" required> \
         Ja, ich starte DepotSchlopf künftig von Hand.</label> <p>Ohne Bestätigung startet DepotSchlopf weiter mit Windows.</p>";
    s.push_str(
        "<section id=\"autostart\"><h2>Autostart mit Windows</h2>\
         <p>Mit Autostart läuft DepotSchlopf ab der Windows-Anmeldung im Hintergrund, ohne Browser- oder Konsolenfenster. \
         Ein Linksklick auf das Symbol neben der Uhr öffnet die Schaltwarte.</p>\
         <p>Per Rechtsklick findest du „Einstellungen → Mit Windows starten“, „Startprotokoll“ und „Kontrolliert beenden“.</p>",
    );
    match &e.autostart {
        autostart::Stand::An => {
            s.push_str("<p>Für diesen Projektordner eingeschaltet.</p>");
            autostart_knopf(s, token, "aus", "Autostart ausschalten", BESTAETIGUNG);
        }
        autostart::Stand::Aus => {
            s.push_str("<p>Aus.</p>");
            autostart_knopf(s, token, "an", "Autostart einschalten", "");
        }
        autostart::Stand::Veraltet { ziel } => {
            let _ = write!(
                s,
                "<p>Autostart zeigt auf einen anderen DepotSchlopf-Ordner (<code>{}</code>).</p>",
                maskiere(&ziel.to_string_lossy())
            );
            autostart_knopf(s, token, "an", "Auf diese Version umstellen", "");
            autostart_knopf(s, token, "aus", "Autostart entfernen", BESTAETIGUNG);
        }
        autostart::Stand::Fremd => {
            s.push_str(
                "<p>Ein fremder Autostart-Eintrag belegt den Dateinamen. \
                 Prüfe den Eintrag im Windows-Autostartordner (<code>shell:startup</code>).</p>",
            );
        }
        autostart::Stand::NichtVerfuegbar => {
            s.push_str(
                "<p>Hier nicht verfügbar. Der Windows-Autostartordner oder sein Eintrag \
                ist nicht zugänglich, oder der Projektpfad ist ungeeignet. Du kannst \
                DepotSchlopf weiterhin von Hand starten.</p>",
            );
        }
    }
    s.push_str("</section>");
}

fn autostart_knopf(s: &mut String, token: &str, wert: &str, knopf: &str, bestaetigung: &str) {
    let _ = write!(
        s,
        "<form method=\"post\" action=\"/autostart\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"an\" value=\"{wert}\">\
         {bestaetigung}<button type=\"submit\">{knopf}</button></form>",
        maskiere(token)
    );
}

fn update_staende(z: &Zustand, s: &mut String) {
    for nr in z.warteschlange.iter().filter_map(|w| w.update_nr) {
        let _ = write!(
            s,
            r#"<i hidden data-update-nr="{nr}" data-stand="wartet"></i>"#
        );
    }
    for a in z
        .aktive_auftraege()
        .chain(&z.verlauf)
        .filter(|a| a.art == Art::Update)
    {
        let stand = if a.erfolg.is_none() {
            "laeuft"
        } else if a.update_pause.is_some() {
            "pause"
        } else {
            // Dieselbe Bewertung wie im Protokoll. Exit 0 allein ist kein Erfolg.
            match ergebnis(a, z).0 {
                "gut" => "fertig",
                "halt" => "fehler",
                _ if z.update_ergebnisse.iter().any(|e| {
                    e.lauf == a.kennung && e.phase == crate::aktualisierung::Phase::Probe
                }) =>
                {
                    "pruefung"
                }
                _ => "unbekannt",
            }
        };
        let _ = write!(
            s,
            r#"<i hidden data-update-nr="{}" data-stand="{stand}"></i>"#,
            a.nr
        );
    }
}

pub(crate) fn update_aktionen(
    token: &str,
    start: &str,
    z: &Zustand,
    update: UpdateAnzeige<'_>,
) -> String {
    let mut s = marke(start);
    update_staende(z, &mut s);
    s.push_str("<div class=\"updatefelder\"><div>");
    if z.updateautomatik != crate::update_angebot::Automatik::Aus {
        s.push_str("<p class=\"leise\">Automatische Suche alle 10 Minuten im Leerlauf. ");
        if update.version.is_some() {
            s.push_str("Der Dienst installiert geprüfte Updates im Leerlauf und startet danach neu. Bei aktivem Zeitplan beginnt die Installation erst nach Handel und Nachlauf oder an einem freien Tag.");
        } else {
            s.push_str(
                "Der laufende Programmstand ist unbekannt. Die automatische Installation ist aus.",
            );
        }
        s.push_str("</p>");
    }
    // Oberhalb des Ergebnisses bleibt die Suche an derselben Stelle, auch
    // wenn erstmals ein Angebot mit eigener Freigabe erscheint.
    let angebot = z.update_angebot().filter(|a| a.passt(update.version));
    let bedienbar = update.sperre.is_none() && !z.neustart;
    let installation = z.auftrag_stand(Art::Update);
    if bedienbar && installation.is_none() {
        suchknopf(&mut s, token, z, angebot.is_some());
    }
    let hinweis = update_hinweis(z, update.sperre, update.jetzt);
    s.push_str(&hinweis);
    if let Some((true, text)) = &z.programm_meldung {
        let _ = write!(
            s,
            "<p class=\"halt\">Hinweis zum Neustart: {}</p>",
            maskiere(text)
        );
    }
    if bedienbar {
        if let Some(status) = installation {
            let _ = write!(
                s,
                "<p>Update {status} · <a href=\"/papier/#taetigkeit\">Fortschritt ansehen</a></p>"
            );
        } else if let Some(angebot) = angebot {
            installationsangebot(&mut s, token, z, angebot, update.freigabe);
        } else {
            s.push_str(r#"<div class="suchstand" role="status">"#);
            if hinweis.is_empty() || letzte_update_pause(z).is_some() {
                suchstand(&mut s, z);
            }
            s.push_str("</div>");
        }
    }
    s.push_str("</div>");
    if let Some(angebot) = angebot {
        neuerungen(&mut s, angebot);
    } else {
        installation_zeigen(&mut s, update);
    }
    s.push_str("</div>");
    let bestaetigt = z
        .update_ergebnisse
        .last()
        .filter(|e| e.phase == crate::aktualisierung::Phase::Bestaetigt);
    let mut verlauf = z.verlauf.iter().filter(|a| update_auftrag(a)).peekable();
    s.push_str("<details id=\"update-verlauf\"><summary>Update-Verlauf</summary>");
    if let Some(e) = bestaetigt {
        let _ = write!(
            s,
            "<p>Update auf {} bestätigt.</p>",
            maskiere(crate::rueckfall::kurz(&e.neu))
        );
    }
    if verlauf.peek().is_some() {
        verlaufstabelle(&mut s, verlauf, z, &Aufrufe::default());
    } else if bestaetigt.is_none() {
        s.push_str("<p>Noch kein Eintrag im Update-Verlauf.</p>");
    }
    s.push_str("</details><details><summary>Technische Details</summary>");
    let version = update.version.map_or("unbekannt", crate::rueckfall::kurz);
    let _ = write!(
        s,
        "<p>Laufender Programmstand: {} (Git-Commit)</p>",
        maskiere(version)
    );
    if let Some((false, text)) = &z.programm_meldung {
        let _ = write!(s, "<p id=\"programmstand\">{}</p>", maskiere(text));
    }
    s.push_str("<p>Der Dienst prüft die Version aus <code>main</code> in einem eigenen Ordner. Deine Sicherung liegt unter <code>daten/sicherung</code>. Falls der Dienst mit der neuen Version nicht startet, kehrt er zum alten Stand zurück.</p></details>");
    s
}

fn suchknopf(s: &mut String, token: &str, z: &Zustand, angebot: bool) {
    let erneut = angebot && letzte_update_pause(z).is_none();
    let text = if erneut {
        "Erneut suchen"
    } else {
        "Nach Update suchen"
    };
    let knopf = if let Some(status) = z.auftrag_stand(Art::UpdatePruefen) {
        format!(
            r#"<button type="button" disabled title="{text} · {status}">Suche {status}</button>"#
        )
    } else {
        auftrag_knopf(token, z, Art::UpdatePruefen, text, !erneut)
    };
    let _ = write!(
        s,
        r#"<div id="updatesuche" class="updatesuche" tabindex="-1" aria-live="polite">{knopf}</div>"#
    );
}

fn suchstand(s: &mut String, z: &Zustand) {
    if z.auftrag_stand(Art::UpdatePruefen).is_some() {
        s.push_str(r#"<p class="kopf">Prüfung angefordert.</p>"#);
    } else if let Some(pause) = letzte_update_pause(z) {
        let (klasse, titel) = pause.ergebnis();
        let _ = write!(
            s,
            "<p class=\"kopf {klasse}\"><strong>{titel}</strong>. Dein bisheriger Stand läuft weiter.</p>"
        );
        if pause == crate::werkbank::UpdatePause::Vertagt {
            if z.updateautomatik == crate::update_angebot::Automatik::Unklar {
                s.push_str("<p class=\"halt\">Automatik angehalten. Bitte den Vermerk zum Installationsversuch prüfen.</p>");
            } else {
                s.push_str("<p>Die Frist vor dem ersten Auftrag ist erreicht. Die Automatik prüft das Angebot bei der nächsten Suche erneut.</p>");
            }
        }
    } else if let Some(a) = z
        .letzter_update_lauf()
        .filter(|a| a.art == Art::UpdatePruefen)
    {
        if a.erfolg == Some(true)
            && a.frueher != Frueher::Unterbrochen
            && z.update_angebot().is_none()
        {
            s.push_str("<p class=\"kopf gut\">DepotSchlopf ist aktuell.</p>");
            if let Some(ende) = a.ende {
                let _ = write!(
                    s,
                    "<p class=\"leise\">Zuletzt geprüft am {}</p>",
                    maskiere(&zeit_text(ende))
                );
            }
        } else if z.update_angebot().is_some() {
            s.push_str("<p>Bitte suche erneut nach einer passenden Version.</p>");
        } else if a.anlass == Anlass::Hintergrund {
            s.push_str("<p class=\"leise\">Die automatische Suche konnte nicht abgeschlossen werden. DepotSchlopf prüft später erneut.</p>");
        } else {
            s.push_str("<p>Die Suche konnte nicht abgeschlossen werden. Details stehen im Update-Verlauf.</p>");
        }
    } else if let Some((false, text)) = &z.update_meldung {
        let _ = write!(s, "<p class=\"kopf offen\">{}</p>", maskiere(text));
    } else if z
        .letzter_update_lauf()
        .is_some_and(|a| a.art == Art::Update && a.erfolg == Some(false))
    {
        s.push_str("<p>Details zum fehlgeschlagenen Update stehen im Update-Verlauf.</p>");
    } else {
        s.push_str("<p>Prüfe, ob eine neue Version verfügbar ist.</p>");
    }
}

pub(crate) fn zeige_update_angebot(
    s: &mut String,
    token: &str,
    z: &Zustand,
    angebot: &crate::update_angebot::Angebot,
    freigabe: crate::update_angebot::Freigabe,
) {
    s.push_str(r#"<div class="updatefelder"><div>"#);
    suchknopf(s, token, z, true);
    installationsangebot(s, token, z, angebot, freigabe);
    s.push_str("</div>");
    neuerungen(s, angebot);
    s.push_str("</div>");
}

fn installation_zeigen(s: &mut String, update: UpdateAnzeige<'_>) {
    s.push_str(r#"<div class="neuerungen"><h3>Was ist neu?</h3><p>In dieser Installation</p>"#);
    if let Some(version) = update.version.filter(|v| crate::rueckfall::ist_commit(v)) {
        let _ = write!(
            s,
            "<p>Version <strong>{}</strong>",
            crate::rueckfall::kurz(version)
        );
        if let Some(i) = update.installation {
            if let Some(zeit) = i.bestaetigt {
                let _ = write!(s, " · bestätigt am {}", zeit_text(zeit));
            } else if let Some(datum) = i.datum {
                let _ = write!(s, " · Commit vom {}", datum_text(datum));
            }
        }
        s.push_str("</p>");
    }
    if let Some(i) = update.installation.filter(|i| !i.titel.is_empty()) {
        if i.bestaetigt.is_none() {
            s.push_str("<p>Ohne Updatebeleg ist nur der letzte Commit sichtbar.</p>");
        }
        s.push_str("<ul>");
        for (n, titel) in i.titel.iter().take(20).enumerate() {
            if n == 4 {
                s.push_str(r#"</ul><details id="weitere-neuerungen"><summary>Weitere Änderungen</summary><ul>"#);
            }
            let _ = write!(s, "<li>{}</li>", maskiere(titel));
        }
        s.push_str("</ul>");
        if i.titel.len() > 20 {
            s.push_str("<p>Die 20 jüngsten Änderungen sind aufgeführt.</p>");
        }
        if i.titel.len() > 4 {
            s.push_str("</details>");
        }
    } else {
        s.push_str("<p>Für diese Installation liegen keine bestätigten Änderungstitel vor.</p>");
    }
    s.push_str("</div>");
}

fn neuerungen(s: &mut String, angebot: &crate::update_angebot::Angebot) {
    let _ = write!(
        s,
        r#"<div class="neuerungen"><h3>Was ist neu?</h3><p>Im angebotenen Update {}</p>"#,
        maskiere(crate::rueckfall::kurz(&angebot.neu))
    );
    if angebot.titel.trim().is_empty() {
        s.push_str("<p>Für dieses Update liegen keine Änderungstitel vor.</p>");
    } else {
        s.push_str("<ul>");
        for titel in angebot.titel.lines() {
            let _ = write!(s, "<li>{}</li>", maskiere(titel));
        }
        s.push_str("</ul>");
    }
    s.push_str("</div>");
}

fn paketfreigabe_knopf(s: &mut String, token: &str, sha: &str, abdruck: &str, gesperrt: bool) {
    s.push_str("<p>Prüfe die geänderten Softwarepakete im Windows-Dialog. Nach deiner Freigabe kann der Dienst diese Version automatisch installieren und neu starten.</p>");
    if gesperrt {
        s.push_str("<button class=\"primaer\" type=\"button\" disabled>Softwarepakete prüfen und freigeben</button>");
        return;
    }
    let _ = write!(
        s,
        "<form method=\"post\" action=\"/update-freigabe\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"sha\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <button class=\"primaer\" type=\"submit\">Softwarepakete prüfen und freigeben</button></form>",
        maskiere(token),
        maskiere(sha),
        maskiere(abdruck)
    );
}

fn installationsangebot(
    s: &mut String,
    token: &str,
    z: &Zustand,
    angebot: &crate::update_angebot::Angebot,
    freigabe: crate::update_angebot::Freigabe,
) {
    use crate::update_angebot::{Automatik, Freigabe};
    let suchbetrieb = z.auftrag_stand(Art::UpdatePruefen).is_some();
    if letzte_update_pause(z).is_some() {
        suchstand(s, z);
        return;
    }
    let version = crate::rueckfall::kurz(&angebot.neu);
    let _ = write!(
        s,
        "<p class=\"leise\">Neue Version <strong>{}</strong>",
        maskiere(version)
    );
    if let Some(datum) = angebot.datum {
        let _ = write!(s, " vom {}", datum_text(datum));
    }
    let anzahl = angebot.titel.lines().count();
    match anzahl {
        0 => {}
        1 => s.push_str(" · 1 Änderung"),
        n => {
            let _ = write!(s, " · {n} Änderungen");
        }
    }
    s.push_str("</p>");
    match z.updateautomatik {
        Automatik::Versucht => s.push_str("<p class=\"offen\">Für diese Version gibt es keinen weiteren automatischen Installationsversuch. Prüfe den Update-Verlauf.</p>"),
        Automatik::Unklar => s.push_str("<p class=\"halt\">Automatische Installation angehalten. Prüfe die Dateien für Installationsversuche und Rückfälle.</p>"),
        _ => {}
    }
    if let Some(abdruck) = &angebot.abdruck
        && freigabe != Freigabe::Erteilt
    {
        match freigabe {
            Freigabe::Wartet => {
                s.push_str("<p class=\"kopf offen\">Entscheide im geöffneten Windows-Dialog.</p>");
            }
            Freigabe::Offen | Freigabe::Fehler => {
                if freigabe == Freigabe::Fehler {
                    s.push_str("<p class=\"kopf halt\" role=\"status\">Die Paketfreigabe ist fehlgeschlagen.</p>");
                } else {
                    s.push_str("<p class=\"kopf offen\">Eine neue Version ist verfügbar.</p>");
                }
                paketfreigabe_knopf(s, token, &angebot.neu, abdruck, suchbetrieb);
            }
            Freigabe::Erteilt => {}
        }
    } else {
        let bereit = z.updateautomatik == Automatik::Bereit;
        let angehalten = bereit && z.automatik_fehler().is_some();
        if bereit && !angehalten {
            s.push_str(if z.zeitplan.an {
                "<p class=\"kopf offen\">Die automatische Installation wartet auf Leerlauf. Bei aktivem Zeitplan beginnt sie erst nach Handel und Nachlauf oder an einem freien Tag.</p>\
                <p>Installierst du jetzt, startet der Dienst neu. Geplante Läufe können sich verschieben.</p>"
            } else {
                "<p class=\"kopf offen\">Die automatische Installation wartet auf Leerlauf.</p>"
            });
        }
        let installation = if angehalten {
            s.push_str("<p class=\"kopf offen\">Automatische Installation angehalten. Bitte den Zeitplan und die Laufvermerke prüfen.</p>");
            String::new()
        } else if z.updateautomatik == Automatik::HandelsauftragOffen {
            s.push_str("<p class=\"kopf offen\">Ein Echtgeldauftrag ist noch offen oder sein Stand ist unklar. Die automatische Installation wartet bis zur nächsten Prüfung.</p>");
            String::new()
        } else if z.update_wartet_auf_ruhe() && !suchbetrieb {
            s.push_str(
                "<p class=\"kopf offen\">Eine neue Version ist verfügbar.</p>\
                        <p>Du kannst sie installieren, sobald kein anderer Auftrag mehr läuft oder wartet.</p>",
            );
            "<button type=\"button\" disabled>Update installieren</button>".to_owned()
        } else {
            if suchbetrieb {
                s.push_str("<p class=\"kopf angebotsstand\">Erneute Prüfung angefordert.</p>");
            } else if !bereit {
                s.push_str("<p class=\"kopf gut angebotsstand\">Die neue Version ist bereit zur Installation.</p>");
            }
            s.push_str("<p>DepotSchlopf prüft, ob diese Version noch aktuell ist. Nur dann sichert es deine Papierdaten, installiert das Update und startet neu. Das dauert einige Minuten.</p>");
            if suchbetrieb {
                "<button type=\"button\" disabled>Update installieren</button>".to_owned()
            } else {
                bestaetigungslink(Art::Update, "Update installieren", Some(&angebot.neu), true)
            }
        };
        if !installation.is_empty() {
            let _ = write!(s, r#"<div class="aktionszeile">{installation}</div>"#);
        }
    }
    if angebot.abdruck.is_some() {
        let _ = write!(
            s,
            "<details><summary>Geänderte Softwarepakete ansehen</summary>\
            <button type=\"button\" data-protokoll-kopieren>Text kopieren</button>\
            <span role=\"status\"></span><pre class=\"konsole\" tabindex=\"0\">{}</pre></details>",
            maskiere(&angebot.pakete)
        );
    }
}

fn update_teil(
    token: &str,
    start: &str,
    z: &Zustand,
    e: &Einrichtung,
    s: &mut String,
    update: UpdateAnzeige<'_>,
) {
    let _ = write!(
        s,
        "<section id=\"update\"><h2>Update</h2>\
         <div data-teil=\"/teil/update\">{}</div>",
        update_aktionen(token, start, z, update)
    );
    match &e.abgelehnt {
        Ok(l) if l.is_empty() => {}
        Ok(l) => {
            let _ = write!(
                s,
                "<details><summary>Zurückgesetzte Versionen</summary><p>Zurückgesetzt und nicht mehr angeboten: {}</p></details>",
                maskiere(&l.join(", "))
            );
        }
        Err(f) => {
            let _ = write!(s, "<p class=\"halt\">{}</p>", maskiere(f));
        }
    }
    s.push_str("</section>");
}

fn papierfreigabe_teil(e: &Einrichtung, s: &mut String) {
    if e.papier_freigabe.is_some() {
        s.push_str("<p id=\"papierfreigabe\">Papierfreigabe ausstehend · <a href=\"/aufgaben#papierfreigabe\">Deine Aufgaben</a></p>");
    }
}

pub(crate) fn papierfreigabe_formular(
    token: &str,
    angebot: &depot_lage::PapierFreigabeAngebot,
) -> String {
    format!(
        "<dl><dt>Ausgangswert nach dem Kontenabgleich</dt><dd><strong>{}</strong></dd>\
         <dt>Gesamtverlust seit dem historischen Höchststand</dt><dd><strong>{}</strong></dd></dl>\
         <p>Der historische Höchststand bleibt erhalten.</p>\
         <form method=\"post\" action=\"/papierfreigabe\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <label><input type=\"checkbox\" name=\"geprueft\" value=\"ja\" required> Ich bestätige den neuen Ausgangswert.</label>\
         <p>Mit Ja im Windows-Dialog erlaubst du wieder Papierhandel. Bei Nein bleibt die Verlustsperre bestehen.</p>\
         <button type=\"submit\">Freigabedialog öffnen</button></form>",
        maskiere(&angebot.neuer_start_text()),
        maskiere(&angebot.gesamtverlust_text()),
        maskiere(token),
        maskiere(&angebot.abdruck)
    )
}

/// Das Journal bleibt in seinem eigenen Abschnitt automatisch aktuell.
pub(crate) fn journal_teil(_token: &str, start: &str, z: &Zustand) -> String {
    let mut s = marke(start);
    if z.auftrag_stand(Art::Einrichten).is_some() {
        s.push_str("<section><h2>Journal</h2><p>Journal wird eingerichtet.</p></section>");
        return s;
    }
    match journal_punkt(z) {
        Some(p) if p.ampel == Ampel::Gut => {
            let _ = write!(
                s,
                "<details id=\"journal-status\"><summary>Journal eingerichtet</summary><p>{}</p></details>",
                maskiere(&p.text)
            );
        }
        Some(p) if p.abhilfe == Some(Abhilfe::Warten) => {
            let _ = write!(s, "<p class=\"leise\">{}</p>", maskiere(&p.text));
        }
        Some(p) => {
            s.push_str("<section><h2>Journal</h2>");
            if p.abhilfe == Some(Abhilfe::JournalEinrichten) {
                let _ = write!(
                    s,
                    "<div class=\"aktionszeile\"><span class=\"offen\">{}</span><a href=\"/aufgaben#journal\">Deine Aufgaben</a></div>",
                    maskiere(&p.text)
                );
            } else if p.ampel == Ampel::Halt {
                let _ = write!(
                    s,
                    "<p class=\"halt\">{}</p><p>Suche im Sicherungsordner nach einer Kopie aus der Zeit vor dem Fehler. <a href=\"/einrichtung#sicherung\">Sicherungsziel ansehen</a></p>",
                    maskiere(&p.text)
                );
            } else {
                let _ = write!(s, "<p class=\"leise\">{}</p>", maskiere(&p.text));
            }
            s.push_str("</section>");
        }
        None => s.push_str("<p class=\"leise\">Journal wird geprüft.</p>"),
    }
    s
}

fn journal_punkt(z: &Zustand) -> Option<&depot_lage::Punkt> {
    z.lage
        .as_ref()?
        .bild
        .punkte
        .iter()
        .find(|p| p.name == "Journal")
}

pub(crate) fn papierdiagnose_teil(token: &str, z: &Zustand) -> String {
    let art = Art::Papierdiagnose;
    let knopf = auftrag_knopf(token, z, art, "Simulation testen", false);
    if let Some(lauf) = z
        .laufend
        .iter()
        .chain(z.verlauf.iter())
        .find(|a| a.art == art)
    {
        let (klasse, text) = ergebnis(lauf, z);
        return format!(
            "<div class=\"aktionszeile papier-abgleich-zeile\">\
             <span class=\"{klasse}\" role=\"status\">{text}</span>{knopf}</div>{}",
            protokoll(lauf, false)
        );
    }
    if z.auftrag_stand(art).is_some() {
        return knopf;
    }
    format!(
        "<div class=\"aktionszeile papier-abgleich-zeile\">\
         <span class=\"leise\">Noch keine Simulation belegt.</span>{knopf}</div>"
    )
}

pub fn einrichtung(
    token: &str,
    start: &str,
    z: &Zustand,
    heute: Option<Datum>,
    e: &Einrichtung,
    zusatz: &str,
) -> String {
    let mut s = format!(
        "<div id=\"stand\" data-teil=\"/teil/status\">{}</div>",
        status(token, start, z, heute)
    );
    let _ = write!(
        s,
        "<div id=\"journal\" data-teil=\"/teil/journal\">{}</div>",
        journal_teil(token, start, z)
    );
    papierfreigabe_teil(e, &mut s);
    let _ = write!(
        s,
        "<div data-teil=\"/teil/ibkr-einstiegslink\">{}</div>",
        e.ibkr_einstiegslink
    );
    zeitplan_teil(token, z, e, &mut s);
    s.push_str(&e.ki_einstellungen);
    s.push_str("<section id=\"werkzeuge\"><h2>Werkzeuge</h2>");
    if e.papier_freigabe.is_none() {
        s.push_str("<div id=\"papierfreigabe\"></div>");
    }
    let _ = write!(
        s,
        "<details id=\"papierdialog-test\"><summary>Technische Details · Windows-Dialog prüfen</summary>\
         <p>Ja und Nein testen die Rückmeldung. Der Test erteilt keine Freigabe und speichert nichts.</p>\
         <form method=\"post\" action=\"/papierdialog-test\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <button type=\"submit\">Freigabedialog testen</button></form></details>",
        maskiere(token)
    );
    depot_lage::html::grenzen(&mut s, &e.grenzen);
    s.push_str("</section>");
    s.push_str(zusatz);
    s
}

pub(crate) fn gemeinsame_einrichtung(
    token: &str,
    start: &str,
    z: &Zustand,
    e: &Einrichtung,
    zusatz: &str,
    update: UpdateAnzeige<'_>,
    aufgaben: &str,
) -> String {
    // Frühere Lesezeichen zeigen nur den jeweils angesprungenen Verweis.
    let mut s = String::from(
        r##"<section><div class="einrichtungskopf"><h2>Gemeinsame Einrichtung</h2>
        <a id="ibkr-papier" href="#bereichswahl">Kontobereich oben wählen</a></div>
        <p id="startseite">Startseite · <a class="aktion" href="/?startseite=klassisch">Klassisch (Standard)</a> <a class="aktion" href="/?startseite=kreislauf">Kreislauf</a></p>
        <div class="einstellungsziele">
        <a id="journal" href="/papier/einrichtung#journal">Journal</a>
        <a id="zeitplan" href="/papier/einrichtung#zeitplan">Zeitplan</a>
        <a id="ki-einstellungen" href="/papier/einrichtung#ki-einstellungen">KI-Profil Papiergeld</a>
        <a id="papierfreigabe" href="/papier/einrichtung#papierfreigabe">Papierfreigabe</a></div></section>"##,
    );
    // Eine neu hinzukommende Aufgabe darf die laufende Updatesuche nicht verschieben.
    let quellentag = update.jetzt.and_then(Zeitpunkt::frankfurt_tag);
    update_teil(token, start, z, e, &mut s, update);
    let _ = write!(
        s,
        r#"<section class="aufgabenliste" aria-live="polite" aria-atomic="true">
        <div data-teil="/teil/aufgabenliste">{aufgaben}</div>
        <p class="lesefehler">Aufgaben nicht lesbar · Verbindung wird geprüft.</p></section>"#
    );
    if !matches!(&e.ki_halt, Ok(None)) {
        kostenschutz_teil(token, e, &mut s);
    }
    kurssperre_teil(token, z, e, &mut s);
    let _ = write!(
        s,
        "<div data-teil=\"/teil/quellen\">{}</div>",
        quellen_teil(token, start, z, e.alpha_kontingent, quellentag)
    );
    s.push_str(&e.quellenbelege);
    s.push_str(&e.sec_kontakt);
    schluessel_teil(token, e, &mut s);
    s.push_str("<section id=\"selten\" class=\"einstellungsgruppe\" aria-labelledby=\"selten-titel\"><h2 id=\"selten-titel\">Windows-Start und Werkzeuge</h2>");
    s.push_str(&e.pflanzen);
    autostart_teil(token, e, &mut s);
    if matches!(&e.ki_halt, Ok(None)) {
        kostenschutz_teil(token, e, &mut s);
    } else if e.ki_halt.is_err() {
        s.push_str(KI_VERBINDUNG);
    }
    if matches!(&e.kurse_halt, Ok(None)) {
        s.push_str("<div id=\"kurssperre\"></div>");
    }
    s.push_str("</section>");
    s.push_str(zusatz);
    let _ = write!(
        s,
        "<section><h2>Dienst</h2><p>Erreichbar nur auf diesem Rechner: \
         http://127.0.0.1:{}/ · Projektordner {}</p></section>",
        crate::http::PORT,
        maskiere(&e.wurzel)
    );
    s
}

/// Der Taster zeichnet sein Zeichen ohne weitere Datei oder Schriftart.
pub const TASTZEICHEN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" aria-hidden="true" focusable="false" width="72" height="72" viewBox="0 0 96 96">
<defs>
<linearGradient id="nh-fase" x2="0" y2="1">
<stop stop-color="#fff5dc"/><stop offset=".18" stop-color="#888f8d"/><stop offset=".56" stop-color="#343936"/><stop offset=".86" stop-color="#121313"/><stop offset="1" stop-color="#d0c7ae"/>
</linearGradient>
<radialGradient id="nh-glas" cx=".49" cy=".59" r=".56">
<stop stop-color="#ff7351"/><stop offset=".32" stop-color="#ff3420"/><stop offset=".62" stop-color="#eb0614"/>
<stop offset=".84" stop-color="#af0010"/><stop offset=".96" stop-color="#66000b"/><stop offset="1" stop-color="#420009"/>
</radialGradient>
<linearGradient id="nh-licht" x2=".28" y2="1">
<stop stop-color="#ffd4b9"/><stop offset=".17" stop-color="#ff5547"/><stop offset=".5" stop-color="#ad0011"/>
<stop offset=".83" stop-color="#ff271c"/><stop offset="1" stop-color="#ff9461"/>
</linearGradient>
<radialGradient id="nh-saum" cx=".5" cy=".9" r=".48">
<stop stop-color="#ffe4a3"/><stop offset=".48" stop-color="#ff8b4e"/><stop offset="1" stop-color="#ff371d" stop-opacity="0"/>
</radialGradient>
<linearGradient id="nh-spiegel" x2=".15" y2="1">
<stop stop-color="#fff5ec" stop-opacity=".68"/><stop offset=".5" stop-color="#ffb5a4" stop-opacity=".24"/>
<stop offset="1" stop-color="#ff8877" stop-opacity=".04"/>
</linearGradient>
</defs>
<circle cx="48" cy="48" r="46.4" stroke="#181716" stroke-width=".7" fill="none"/>
<circle cx="48" cy="48" r="44" fill="#101313" stroke="url(#nh-fase)" stroke-width="2"/>
<g class="druck">
<circle cx="48" cy="47" r="39" fill="url(#nh-glas)" stroke="#ad1006" stroke-width="4"/>
<circle cx="48" cy="47" r="39" stroke="url(#nh-licht)" stroke-width="3.8" fill="none"/>
<path d="M15 39A34 34 0 0 1 76 27Q52 23 22 46Q13 51 15 39" fill="url(#nh-spiegel)"/>
<path d="M22 30Q31 16 47 15Q33 18 26 29Q23 33 22 30Z" fill="#fff5e8" opacity=".85"/>
<path d="M14 48A34 34 0 0 0 82 48Q76 77 48 78Q20 76 14 48" fill="url(#nh-saum)"/>
<g transform="translate(7.7 9) scale(.84)" stroke-linejoin="round" stroke-linecap="round" fill="none">
<path d="M35 39a12 12 0 1 1 18 0M30 43a18 18 0 1 1 28 0M40 56V31a4 4 0 0 1 8 0v15a4 4 0 0 1 8 0v2a4 4 0 0 1 8 0v3a3.5 3.5 0 0 1 7 0v8q0 6-7 14H44L27 55q-3-6 4-6l9 7" stroke="#76000b" stroke-width="6.4"/>
<path d="M35 39a12 12 0 1 1 18 0M30 43a18 18 0 1 1 28 0M40 56V31a4 4 0 0 1 8 0v15a4 4 0 0 1 8 0v2a4 4 0 0 1 8 0v3a3.5 3.5 0 0 1 7 0v8q0 6-7 14H44L27 55q-3-6 4-6l9 7" stroke="#fff5dc" stroke-width="3.2"/>
</g></g></svg>"##;

/// Das einzige Skript: laedt den Bereich mit `data-teil` alle zwei Sekunden neu, laesst
/// aufgeklappte Protokolle offen und zeigt, wenn der Dienst nicht antwortet. Antwortet ein neu
/// gestarteter Dienst (andere `data-start`), laedt es die ganze Seite neu: Ihre Formulare
/// tragen dann das Token des neuen Starts.
pub const APP_JS: &str = include_str!("assets/app.js");

mod hal_saetze;
pub use hal_saetze::HAL_SAETZE;

#[cfg(test)]
mod speicherleiste_tests {
    use super::{Betriebsprofil, Profilkopf, STIL_DIENST};

    #[test]
    fn auftragsfreigaben_erklaeren_ja_und_nein_ohne_entscheidungsfrist() {
        use crate::werkbank::Art;
        for (art, version, ja, nein, ziel) in [
            (
                Art::Papier,
                None,
                "Ja, Papiertag starten",
                "Nein, Handstart auslassen",
                "/papier/",
            ),
            (
                Art::Vorbereiten,
                None,
                "Ja, vorbereiten",
                "Nein, Vorbereitung auslassen",
                "/papier/",
            ),
            (
                Art::Simulation,
                None,
                "Ja, simulieren",
                "Nein, Budget behalten",
                "/neuroschlopf#ki-simulation",
            ),
            (
                Art::Update,
                Some("abcdef"),
                "Ja, Update installieren",
                "Nein, bisherige Version behalten",
                "/einrichtung#update",
            ),
        ] {
            let text = super::auftrag_bestaetigen("token", art, version, Ok(depot_kern::Cent(25)));
            assert!(
                text.contains(&format!("type=\"submit\">{ja}</button>")),
                "{art:?}"
            );
            assert!(
                text.contains(&format!("<a href=\"{ziel}\">{nein}</a>")),
                "{art:?}"
            );
            assert!(
                text.contains("name=\"geprueft\" value=\"ja\" required"),
                "{art:?}"
            );
            for frist in [
                "innerhalb",
                "verbleibende Zeit",
                "Countdown",
                "bestätigen bis",
            ] {
                assert!(!text.contains(frist), "{art:?}: {frist}");
            }
        }
    }

    #[test]
    fn profilwechsel_verlinkt_nur_zum_anderen_bereich() {
        for (profil, name, andere_seite, pfad, konto) in [
            (
                Betriebsprofil::Papiergeld,
                "Papiergeld",
                "Echtgeld",
                "/echt/depot",
                "IBKR-Papierkonto · ••••5678",
            ),
            (
                Betriebsprofil::Echtgeld,
                "Echtgeld",
                "Papiergeld",
                "/papier/depot",
                "IBKR-Echtkonto · U…5678",
            ),
        ] {
            let kopf = Profilkopf::neu(profil, Some("DU12345678"));
            let seite = super::rahmen("/depot", None, None, "", None, (kopf, "", ""), ("", ""));
            assert!(seite.contains(&format!("data-betriebsprofil=\"{}\"", name.to_lowercase())));
            assert!(seite.contains(&format!("<strong aria-current=\"true\">{name}</strong>")));
            assert!(seite.contains(&format!("<a href=\"{pfad}\">{andere_seite}</a>")));
            assert!(seite.contains(konto));
            assert!(!seite.contains("DU12345678"));
        }
        let kurz = Profilkopf::neu(Betriebsprofil::Echtgeld, Some("U1234")).html("/echt/");
        assert!(kurz.contains("IBKR-Echtkonto · U…</span>"));
        assert!(!kurz.contains("U1234"));
    }

    #[test]
    fn bereichsseiten_verweisen_auf_die_gemeinsame_uebersicht() {
        let start = super::hauptlinks("/", None);
        assert!(start.contains(r#"<a href="/" aria-current="page">Übersicht</a>"#));
        for (pfad, profil, depot) in [
            ("/papier/", Betriebsprofil::Papiergeld, "/papier/depot"),
            ("/echt/", Betriebsprofil::Echtgeld, "/echt/depot"),
            ("/echt", Betriebsprofil::Echtgeld, "/echt/depot"),
        ] {
            let links = super::hauptlinks(pfad, Some(profil));
            assert!(links.contains(r#"<a href="/">Zur Übersicht</a>"#));
            assert!(!links.contains("aria-current"));
            let unterseite = super::hauptlinks(depot, Some(profil));
            assert!(unterseite.contains(&format!(r#"href="{depot}" aria-current="page">Depot"#)));
        }
    }

    #[test]
    fn kopfzeile_bleibt_unabhaengig_vom_aktiven_menuepunkt() -> Result<(), &'static str> {
        let kopfzeile = |pfad| -> Result<String, &'static str> {
            let profil = Profilkopf::neu(Betriebsprofil::Papiergeld, None);
            let seite = super::rahmen(pfad, None, None, "", None, (profil, "", ""), ("", ""));
            let (_, rahmen) = seite
                .split_once("<header class=\"seitenkopf\"><div class=\"kopfrahmen\">")
                .ok_or("Kopfrahmen fehlt")?;
            let (kopf, rest) = rahmen
                .split_once("</div></div>")
                .ok_or("Zeile 1 ist offen")?;
            let (zeile2, nav) = rest
                .split_once("<details id=\"mehr\">")
                .ok_or("Klappe fehlt")?;
            assert!(zeile2.contains("<!--STOPP-->"));
            assert!(nav.contains("<section id=\"statuspanel\""));
            assert!(nav.contains("<nav aria-label=\"Hauptnavigation\"><div class=\"nav-seiten\">"));
            let bereich = usize::from(zeile2.starts_with("<div class=\"profilkopf\">"));
            for (teil, anzahl) in [
                ("class=\"kopfrahmen\"", 1),
                ("class=\"nav-logo\"", 1),
                ("id=\"kopffiguren\"", 1),
                ("<span class=\"version leise\">", 1),
                ("class=\"profilkopf\"", bereich),
                ("class=\"profilkonto\"", bereich),
                ("class=\"haltklappe\"", 0),
            ] {
                assert_eq!(seite.matches(teil).count(), anzahl, "{teil}");
            }
            assert!(kopf.contains("id=\"herz\""));
            assert!(nav.contains("id=\"kopffiguren\""));
            assert!(kopf.contains("class=\"nav-logo\" href=\"/\""));
            assert!(kopf.contains("<span class=\"version leise\">"));
            assert!(!kopf.contains("id=\"betriebsleiste\""));
            assert_eq!(seite.matches("id=\"herz\"").count(), 1);
            Ok(kopf.to_owned())
        };
        let kopf = kopfzeile("/papier/")?;
        for pfad in [
            "/depot",
            "/gespraeche",
            "/einrichtung",
            "/aufgaben",
            "/neuroschlopf",
            "/neuroschlopf/lernlauf",
        ] {
            assert_eq!(kopfzeile(pfad)?, kopf, "{pfad}");
        }
        Ok(())
    }

    #[test]
    fn betriebsleiste_liegt_ueber_speicherkaestchen_und_unter_halt() -> Result<(), &'static str> {
        let z_index = |selektor: &str| -> Option<u8> {
            let regel = STIL_DIENST.split_once(selektor)?.1.split_once('}')?.0;
            regel
                .split_once("z-index:")?
                .1
                .split(';')
                .next()?
                .parse()
                .ok()
        };
        let leiste = z_index("#betriebsleiste{").ok_or("Betriebsleiste")?;
        let speichern = z_index(".speicher-aktionen{").ok_or("Speicherkästchen")?;
        let halt = z_index(".banner{").ok_or("Halt-Banner")?;
        assert_eq!(leiste, 2);
        assert!(speichern < leiste && leiste < halt);
        Ok(())
    }
}

#[cfg(test)]
mod update_hinweis_tests {
    use super::{APP_JS, STIL_DIENST};

    #[test]
    fn update_hinweis_ist_neutral_bis_zur_frist_und_laedt_nach_bestaetigung() {
        assert!(
            STIL_DIENST.contains(
                ".banner[data-update-wartet]{background:var(--flaeche);color:var(--text)"
            )
        );
        assert!(APP_JS.contains("var updateFrist = 180000"));
        assert!(APP_JS.contains("jetzt - updateWartetSeit < updateFrist"));
        assert!(APP_JS.contains("Du musst nichts tun"));
        assert!(APP_JS.contains("Rechtsklick auf das Symbol neben der Uhr"));
        assert!(APP_JS.contains("Startprotokoll (daten/start.log)"));
        assert!(
            APP_JS.contains("Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut")
        );
        assert!(!APP_JS.contains("DepotSchlopf-Fenster"));
        assert!(
            APP_JS.contains("if (andererStart || updateBestaetigt || (start && neu !== start))")
        );
        assert!(APP_JS.contains("window.location.reload()"));
        assert!(APP_JS.contains("window.location.replace(ziel)"));
    }
}
