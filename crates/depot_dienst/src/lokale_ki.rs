//! Lokale Papieranalysen mit verifizierter, lokaler Ollama-Anbindung.

mod auftrag;
mod belege;
mod bilanz;
mod download;
mod fortschritt;
mod kuehlung;
mod lernprobe;
mod messung;
mod muster;
mod nacht;
mod ollama;
mod papierlernen;
pub(crate) use papierlernen::widerspruch;
mod qwen4;
pub(crate) use qwen4::{einrichtung, hinweis};
mod speicher;
mod takt;
mod tempo;
pub(crate) mod tentakel;
mod vergleichsgrafik;
mod vorbereitung;
mod wahl;
pub(crate) use vorbereitung::nicht_begonnen;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use depot_kern::{Datum, Zeitpunkt, json::Json};
use depot_lage::{html::maskiere, zeit_text};

use crate::http::{feld, umleitung};
use crate::werkbank::{Dienst, LokaleKiStart};
use belege::Beleg;
use ollama::befehl;
use speicher::Steuerung;

const JE_PAKET: usize = 10;
const PAKETE: usize = 20;
const STARTABSTAND: i64 = 30 * 60;
const ZIEL: &str = "/neuroschlopf#lokale-ki";
const FEHLER: &str = "Die lokale Analyse konnte nicht abgeschlossen werden.";

#[derive(Debug, Default)]
pub(crate) struct Anzeige {
    wahl: wahl::Wahl,
    zuletzt: Option<String>,
    qwen: qwen4::Stand,
    nacht: nacht::Plan,
    gpu: kuehlung::Anzeige,
    transfer: Option<download::Transfer>,
    vorrang: bool,
    schritt: &'static str,
    geprueft: Option<Zeitpunkt>,
    leer: Option<takt::Datenstand>,
    betrieb: Betrieb,
    abbruch: Arc<AtomicBool>,
}

impl Anzeige {
    pub(crate) fn laden(daten: &Path) -> Self {
        let nacht = nacht::Plan::laden(daten);
        Self {
            wahl: wahl::Wahl::laden(daten, nacht.status().0),
            nacht,
            qwen: qwen4::Stand::laden(daten),
            ..Self::default()
        }
    }

    pub(crate) fn stand(&self) -> impl std::hash::Hash + '_ {
        (
            self.wahl,
            self.zuletzt.as_deref(),
            self.qwen.status(),
            self.nacht.status(),
            self.betrieb,
            self.geprueft,
            self.schritt,
            self.vorrang,
            self.transfer.as_ref().map(|t| (t.bytes, t.gesamt, t.rate)),
            self.gpu.stand(),
        )
    }

    pub(crate) fn aktiv(&self) -> bool {
        self.betrieb != Betrieb::Ruhe || self.qwen.aktiv() || self.nacht.aktiv()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Betrieb {
    #[default]
    Ruhe,
    Analysiert,
    Abbruch,
}

#[derive(Debug)]
struct Vorschau {
    vorbereitung: Option<vorbereitung::Frage>,
    lernfrage: Option<papierlernen::Frage>,
    muster: Option<usize>,
    offen: Vec<Beleg>,
    stand: Option<takt::Datenstand>,
}

type Zustand = Arc<Mutex<Anzeige>>;

fn fehlertext(code: &str) -> &'static str {
    match code {
        "tentakel" => {
            "GPUSchlopf nicht verfügbar oder Auftrag ungeklärt. TENTAKEL in den Einstellungen prüfen."
        }
        "gpuwechsel" => "TENTAKEL umgeschaltet. Kein weiterer Rechenschritt in diesem Lauf.",
        "gpubelegt" => "GPU oder Modell belegt. Offene Belege folgen im nächsten Lauf.",
        "gpubudget" => {
            "GPUSchlopf meldet eine Budgetpause. Für den nächsten Schritt steht zu wenig Rechenzeit zur Verfügung."
        }
        "gpuvorrang" => "GPUSchlopf sperrt den Schritt wegen Vorrang, Kühlung oder Gerätezustand.",
        "gpufrist" => {
            "Das GPU-Zeitfenster endete vor der Antwort. Offene Belege bleiben vorgemerkt."
        }
        "gpureserve" => {
            "Temperaturreserve zu klein. Erst bei höchstens 60 °C und ausreichender Reserve startet der nächste Schritt."
        }
        "startfrist" => {
            "Zeitgrenze bei der Vorbereitung der lokalen KI erreicht. Die Belege bleiben vorgemerkt."
        }
        "vorrang" => "Dienstaufgabe hat Vorrang. Offene Belege folgen im nächsten Lauf.",
        "laufgrenze" => {
            "Zeitfenster der lokalen KI beendet. Offene Belege folgen im nächsten Lauf."
        }
        "frist" => {
            "Zeitgrenze beim Bearbeiten eines Pakets erreicht. Das offene Paket bleibt für den nächsten Lauf vorgemerkt."
        }
        "ollama" | "offline" => "Ollama antwortet auf diesem Rechner nicht.",
        "installation" => "Ollama ist nicht gestartet oder fehlt am Windows-Installationspfad.",
        "port" => "Port 11435 ist durch einen anderen Prozess belegt.",
        "platz" => "Für die lokale KI fehlt freier Speicherplatz auf dem Laufwerk.",
        "abbau" => "Der Ollama-Aufseher hat den Abschluss nicht bestätigt.",
        "laden" => "Die lokale KI konnte nicht vollständig heruntergeladen werden.",
        "portfrist" => {
            "Zeitgrenze bei der Prüfung des lokalen Ollama-Ports erreicht. Belege bleiben offen."
        }
        "listenfrist" => {
            "Zeitgrenze beim Lesen der lokalen Modellliste erreicht. Belege bleiben offen."
        }
        "kopierfrist" => {
            "Zeitgrenze beim Anlegen der lokalen Modellkopie erreicht. Belege bleiben offen."
        }
        "downloadfrist" => {
            "Zeitgrenze beim Herunterladen des Modells erreicht. Belege bleiben offen."
        }
        "probefrist" => "Zeitgrenze beim ersten Test des Modells erreicht. Belege bleiben offen.",
        "integritaet" => "Die Prüfsumme der lokalen KI stimmt nicht.",
        "speicher" => "Arbeitsspeicher oder VRAM reicht für dieses Modell gerade nicht aus.",
        "kontext" => "Kontext- oder Antwortgrenze des Modells erreicht.",
        "abbruch" => "Lokale Analyse abgebrochen. Gespeicherte Teilpakete bleiben erhalten.",
        "kuehlpause" => "Kühlpause. Die lokale KI prüft beim nächsten geplanten Lauf erneut.",
        "temperatur" => {
            "Temperatur nicht verlässlich lesbar. Lokale KI pausiert bis zur nächsten Prüfung."
        }
        "gpu" => "GPU belegt. DepotSchlopf versucht es später erneut.",
        "belegt" => "Das gewählte Modell ist bereits in Ollama geladen. DepotSchlopf wartet.",
        "entladung" => "Das Entladen eines vorigen Laufs ist noch nicht bestätigt.",
        "ablage" => {
            "Lokale Analyse konnte nicht gespeichert werden. Die offenen Belege bleiben vorgemerkt."
        }
        "fertig" => "Analyse beendet.",
        "vorbereitung" => "Lokale Tagesnotiz fehlt. Kein kostenpflichtiger Ersatz.",
        "zeitfenster" => "Zeitfenster beendet. Offene Belege folgen im nächsten Lauf.",
        "grenze" => "Teilpaketgrenze erreicht. Der Rückstand bleibt vorgemerkt.",
        "modell" => "Das gewählte Modell ist bei Ollama nicht als lokales Modell verfügbar.",
        "format" => {
            "Die Antwort enthält keine vollständig belegte Auswertung. Das Paket bleibt offen."
        }
        _ => FEHLER,
    }
}

fn ist_entladen(start: &LokaleKiStart, modell: &str) -> Result<bool, &'static str> {
    let j = befehl(start, "status", Some(modell), None)?;
    j.feld("entladen").and_then(Json::wahr).ok_or("format")
}

fn aufraeumen(start: &LokaleKiStart, daten: &Path) -> bool {
    let Ok(modell) = speicher::modell_offen(daten) else {
        return false;
    };
    let Some(modell) = modell else {
        return true;
    };
    match ist_entladen(start, &modell) {
        Ok(true) => speicher::modell_frei(daten).is_ok(),
        Ok(false) => {
            let _ = befehl(start, "entladen", Some(&modell), None);
            bestaetige_entladung(start, daten, &modell)
        }
        Err(_) => false,
    }
}

fn bestaetige_entladung(start: &LokaleKiStart, daten: &Path, modell: &str) -> bool {
    let ist_entladen = || {
        befehl(start, "status", Some(modell), None)
            .ok()
            .and_then(|j| j.feld("entladen").and_then(Json::wahr))
            == Some(true)
    };
    for _ in 0..4 {
        if ist_entladen() {
            return speicher::modell_frei(daten).is_ok();
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    false
}

fn beginnen(
    d: &Dienst,
    a: &mut Anzeige,
    mut plan: Steuerung,
    v: Vorschau,
    jetzt: Zeitpunkt,
    abend: Option<Datum>,
) {
    let daten = d.wurzel.join("daten");
    plan.sperre_bis = jetzt.sekunden().saturating_add(STARTABSTAND);
    if plan.speichern(&daten).is_err() {
        let _ = speicher::ausgang_sichern(&daten, fehlertext("ablage"));
        return;
    }
    a.gpu = kuehlung::Anzeige::default();
    a.vorrang = false;
    a.schritt = "Grafikspeicher prüfen";
    a.leer = None;
    a.abbruch = Arc::default();
    a.betrieb = Betrieb::Analysiert;
    let lauf = auftrag::Auftrag {
        a: Arc::clone(&d.lokale_ki),
        start: d.lokale_ki_starter(),
        daten,
        vorlage: v,
        steuerung: plan,
        alias: String::new(),
        gross: false,
        quelle: String::new(),
        abend,
        zeit: jetzt,
        abbruch: Arc::clone(&a.abbruch),
    };
    std::thread::spawn(move || lauf.laufen());
}

fn manuell(d: &Dienst, a: &mut Anzeige, jetzt: Zeitpunkt) {
    let daten = d.wurzel.join("daten");
    let Some(plan) = Steuerung::laden(&daten).filter(|p| p.an) else {
        return;
    };
    if jetzt.sekunden() < plan.sperre_bis || !takt::frei(d) {
        return;
    }
    if let Ok(v) = takt::vorschau(&daten, jetzt)
        && (!v.offen.is_empty() || v.muster.is_some())
        && takt::frei(d)
    {
        beginnen(d, a, plan, v, jetzt, None);
    }
}

pub(crate) fn arbeite(dienst: &Dienst) {
    let gpu = Arc::clone(&dienst.tentakel);
    std::thread::spawn(move || gpu.pruefen());
    let seit = Instant::now();
    let mut zuletzt = Duration::ZERO;
    loop {
        if seit.elapsed() >= Duration::from_secs(120)
            && seit.elapsed().saturating_sub(zuletzt) >= Duration::from_secs(30)
            && let Some(jetzt) = crate::jetzt()
        {
            zuletzt = seit.elapsed();
            nacht::takt(dienst, jetzt);
            takt::automatisch(dienst, jetzt);
        }
        takt::vorrang(dienst);
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub(crate) fn route(
    d: &Dienst,
    anfrage: &crate::Anfrage,
    jetzt: Zeitpunkt,
    aufgaben: bool,
) -> Vec<u8> {
    match crate::geprueftes_formular(d, anfrage) {
        Ok(f)
            if !aufgaben
                && matches!(
                    feld(&f, "aktion"),
                    Some("gpu-an" | "gpu-aus" | "gpu-status")
                ) =>
        {
            d.tentakel.schalten(feld(&f, "aktion").unwrap_or_default())
        }
        Ok(f) if !aufgaben && feld(&f, "aktion") == Some("hauptmodell") => {
            let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
            wahl::wechseln(d, &mut a, &f)
        }
        Ok(f) => post(d, &f, jetzt, aufgaben),
        Err((status, grund)) => crate::seiten::gemeinsamer_fehler(status, grund),
    }
}

fn post(dienst: &Dienst, felder: &[(String, String)], jetzt: Zeitpunkt, aufgaben: bool) -> Vec<u8> {
    let daten = dienst.wurzel.join("daten");
    let mut anzeige = dienst
        .lokale_ki
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match feld(felder, "aktion") {
        Some("strompreis") if aufgaben => {
            if felder.len() != 3
                || feld(felder, "strompreis")
                    .is_none_or(|wert| messung::speichern(&daten, wert).is_err())
            {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Strompreis nicht gespeichert. Bitte Cent je kWh mit höchstens zwei Nachkommastellen eingeben.",
                );
            }
        }
        Some(aktion @ ("s4-an" | "s4-aus")) if aufgaben => {
            if lernprobe::schalten(&daten, (aktion == "s4-an").then_some(jetzt)).is_err() {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Der Lerntextvergleich konnte nicht gespeichert werden.",
                );
            }
        }
        Some(aktion @ ("an" | "aus" | "abend" | "takt")) if aufgaben => {
            let Some(mut plan) = Steuerung::laden(&daten) else {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Einstellungen der lokalen KI nicht lesbar. Bitte Datei daten/lokale-ki/steuerung.json und Leserechte prüfen.",
                );
            };
            match aktion {
                "an" | "aus" => plan.an = aktion == "an",
                _ => plan.nur_abends = aktion == "abend",
            }
            if !plan.an && anzeige.betrieb == Betrieb::Analysiert {
                anzeige.abbruch.store(true, Ordering::Release);
                anzeige.betrieb = Betrieb::Abbruch;
            }
            if plan.speichern(&daten).is_err() {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Die Einstellung konnte nicht gespeichert werden.",
                );
            }
        }
        Some("qwen4-jetzt") if !aufgaben && felder.len() == 3 => {
            if feld(felder, "lauf").is_none_or(|id| qwen4::sofort_id(&anzeige) != Some(id))
                || !takt::frei(dienst)
            {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Dienst beschäftigt oder Vergleichsstatus geändert. Bitte öffne die Einrichtung erneut.",
                );
            }
            nacht::starten(dienst, &mut anzeige, jetzt, true);
        }
        Some("nacht-stopp") if !aufgaben && felder.len() == 3 => {
            anzeige.nacht.stoppen(&daten, feld(felder, "lauf"));
        }
        Some("nacht-plan") if !aufgaben && felder.len() == 3 => {
            if feld(felder, "lauf").is_none_or(|id| qwen4::sofort_id(&anzeige) != Some(id)) {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Vergleichsstatus geändert. Bitte öffne die Einrichtung erneut.",
                );
            }
            anzeige.nacht.planen(&daten);
        }
        Some("qwen4-start") if !aufgaben && felder.len() == 2 => {
            if anzeige.aktiv() || anzeige.nacht.geplant() || !takt::frei(dienst) {
                return crate::seiten::gemeinsamer_fehler(
                    409,
                    "Dienst beschäftigt. Bitte nach dem laufenden Auftrag erneut starten.",
                );
            }
            qwen4::start(dienst, &mut anzeige);
        }
        Some("qwen4-stopp") if !aufgaben && felder.len() == 3 => {
            anzeige.qwen.abbrechen(feld(felder, "lauf"));
        }
        Some("starten") if !anzeige.aktiv() && !dienst.update_offen() => {
            manuell(dienst, &mut anzeige, jetzt);
        }
        _ => {}
    }
    if aufgaben {
        umleitung("/einrichtung#ki-betrieb")
    } else if matches!(
        feld(felder, "aktion"),
        Some("qwen4-jetzt" | "qwen4-start" | "qwen4-stopp" | "nacht-plan" | "nacht-stopp")
    ) {
        umleitung("/einrichtung#qwen4")
    } else {
        umleitung(ZIEL)
    }
}

pub(crate) fn abschnitt(dienst: &Dienst, jetzt: Zeitpunkt) -> String {
    format!(
        "<section id=\"lokale-ki\"><h3>Lokale Analysen</h3><div data-teil=\"/teil/neuroschlopf-lokal\">{}</div></section>",
        inhalt(dienst, jetzt)
    )
}

pub(crate) fn inhalt(dienst: &Dienst, jetzt: Zeitpunkt) -> String {
    let daten = dienst.wurzel.join("daten");
    let mut html = dienst.tentakel.lampe();
    {
        let a = dienst
            .lokale_ki
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        html.push_str(&wahl::status(&a));
        html.push_str(&qwen4::zustand(&a).link());
    }
    if let Some(plan) = Steuerung::laden(&daten) {
        html.push_str(&lokalstatus(&plan));
        if let Some(tag) = jetzt.frankfurt_tag() {
            let _ = write!(
                html,
                r#"<p>{} · <a href="/einrichtung#ki-betrieb">Einstellungen</a></p>"#,
                lernprobe::status(&daten, tag)
            );
        }
        let a = dienst
            .lokale_ki
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let messung = a.gpu.text();
        for zeile in messung.lines() {
            let _ = write!(html, "<p>{}</p>", maskiere(zeile));
        }
        match a.betrieb {
            Betrieb::Analysiert => {
                let _ = write!(html, "<p>Lokale Analyse läuft · {}</p>", a.schritt);
                if let Some(t) = &a.transfer {
                    let _ = write!(html, "<p>{}</p>", t.text());
                }
            }
            Betrieb::Abbruch => html.push_str("<p>Lokale Analyse wird beendet.</p>"),
            Betrieb::Ruhe if plan.an => {
                if let Some(zeit) = a.geprueft {
                    let _ = write!(html, "<p>Letzte Prüfung · {}</p>", zeit_text(zeit));
                }
                if let Some(ab) = Zeitpunkt::aus_sekunden(plan.sperre_bis).filter(|t| *t > jetzt) {
                    let _ = write!(
                        html,
                        "<p>Nächste Prüfung frühestens am {}</p>",
                        zeit_text(ab)
                    );
                }
            }
            Betrieb::Ruhe => {}
        }
    } else {
        html.push_str("<p>Einstellungen der lokalen KI nicht lesbar. Bitte Datei daten/lokale-ki/steuerung.json und Leserechte prüfen.</p>");
    }
    let abschluss = speicher::ausgang(&daten);
    let _ = write!(
        html,
        "<p>Letzter Lauf · {}</p>",
        maskiere(&rueckstand(abschluss.as_deref()))
    );
    if let Some(text) = abschluss {
        let _ = write!(
            html,
            "<details id=\"technischer-laufabschluss\"><summary>Technischer Laufabschluss</summary><p>{}</p></details>",
            maskiere(&depot_kern::geheimnis::maskiere(&text))
        );
    }
    html.push_str("<h4>Entscheidungen und Lernerfolg</h4>");
    papierlernen::anzeigen(&daten, &mut html);
    muster::anzeigen(&daten, &mut html);
    vorbereitung::anzeigen(&daten, jetzt, &mut html);
    html.push_str(r#"<details id="laufzahlen"><summary>Laufzeiten und Stromverbrauch</summary>"#);
    if let Some(text) = messung::bericht(&daten, jetzt) {
        let _ = write!(html, "<p>{}</p>", maskiere(&text));
    }
    if let Some(text) = bilanz::text(&daten, jetzt) {
        let _ = write!(html, "<p>{}</p>", maskiere(&text));
        let mut produktiv = String::new();
        fortschritt::anzeigen(&daten, &mut produktiv);
        if !produktiv.is_empty() {
            html.push_str("<details id=\"produktive-laeufe\"><summary>Reine Arbeitszeit der produktiven Läufe</summary>");
            html.push_str(&produktiv);
            html.push_str("</details>");
        }
    } else {
        fortschritt::anzeigen(&daten, &mut html);
    }
    html.push_str("</details>");
    let berichte = speicher::letzte(&daten, PAKETE);
    if berichte.is_empty() {
        html.push_str("<p>Noch keine lokale Analyse verfügbar.</p>");
    }
    for (name, titel, bericht) in berichte {
        let _ = write!(
            html,
            "<details id=\"{}\"><summary>{}</summary><pre>{}</pre></details>",
            maskiere(&name),
            maskiere(&titel),
            maskiere(&bericht)
        );
    }
    html
}

fn lokalstatus(p: &Steuerung) -> String {
    let status = if p.an {
        "eingeschaltet"
    } else {
        "ausgeschaltet"
    };
    let takt = if p.nur_abends {
        "Einmal nach Börsenschluss"
    } else {
        "Bei offenen Belegen alle 30 Minuten, mit TENTAKEL je nach Kühlung frühestens nach 10 Minuten"
    };
    format!(
        "<p><strong>Lokale KI ist {status}.</strong> {takt} · bis zu ca. 4 Min. 30 Sek. je Lauf zuzüglich Installation und Downloads · nur Papiergeld</p>"
    )
}

pub(crate) fn aufgabenstatus(dienst: &Dienst) -> String {
    let daten = dienst.wurzel.join("daten");
    let status = Steuerung::laden(&daten).as_ref().map_or_else(
        || "<p>Einstellungen der lokalen KI nicht lesbar. Bitte Datei daten/lokale-ki/steuerung.json und Leserechte prüfen.</p>".to_owned(),
        lokalstatus,
    );
    let lerntext = if lernprobe::aktiv(&daten).is_some() {
        "eingeschaltet"
    } else {
        "ausgeschaltet"
    };
    format!(
        r#"{status}<p>Lerntextvergleich · {lerntext} · <a href="/einrichtung#ki-betrieb">Lokale KI einstellen</a></p>"#
    )
}

pub(crate) fn betriebseinstellungen(dienst: &Dienst) -> String {
    let Some(plan) = Steuerung::laden(&dienst.wurzel.join("daten")) else {
        return "<p>Einstellungen der lokalen KI nicht lesbar. Bitte Datei daten/lokale-ki/steuerung.json und Leserechte prüfen.</p>".into();
    };
    let token = maskiere(&dienst.token);
    let kosten = messung::formular(&dienst.wurzel.join("daten"), &token);
    let (aktion, titel) = if plan.an {
        ("aus", "Lokale KI ausschalten")
    } else {
        ("an", "Lokale KI einschalten")
    };
    let (s4, titel_s4) = if lernprobe::aktiv(&dienst.wurzel.join("daten")).is_some() {
        ("s4-aus", "Lerntextvergleich ausschalten")
    } else {
        ("s4-an", "Lerntextvergleich einschalten")
    };
    let (modus, wechsel) = if plan.nur_abends {
        ("takt", "Bei offenen Belegen regelmäßig prüfen")
    } else {
        ("abend", "Nur abends prüfen")
    };
    format!(
        "{}<form method=\"post\" action=\"/aufgaben/lokale-ki\"><input type=\"hidden\" name=\"t\" value=\"{token}\"><button name=\"aktion\" value=\"{aktion}\">{titel}</button> <button name=\"aktion\" value=\"{modus}\">{wechsel}</button> <button name=\"aktion\" value=\"{s4}\">{titel_s4}</button></form><p>Der Lerntextvergleich stellt ab der nächsten Papier-Erstfrage dieselbe Frage ohne Zusatz, mit Terminhinweis und mit Hinweis zu Gewinnwarnungen. Er läuft abends mit einem großen lokalen Modell. Bei Zeitmangel bleibt der Tag offen. Keine Orders.</p>{kosten}",
        lokalstatus(&plan)
    )
}

/// Ausschließlich feste Meldungen und Durchsatzzahlen, keine Eingaben oder Antworten.
pub(crate) fn betriebsstand(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let daten = d.wurzel.join("daten");
    let plan = match Steuerung::laden(&daten) {
        None => "Einstellung unlesbar",
        Some(p) if !p.an => "aus",
        Some(p) if p.nur_abends => "ein, nach Börsenschluss",
        Some(_) => {
            "ein, alle 30 Minuten bei Bedarf, mit TENTAKEL frühestens nach 10 Minuten · bis zu ca. 4 Min. 30 Sek. je Lauf zuzüglich Installation und Downloads"
        }
    };
    let (betrieb, zeit, messung) = {
        let a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
        (a.betrieb, a.geprueft, a.gpu.text())
    };
    let phase = match betrieb {
        Betrieb::Analysiert => "Analyse läuft",
        Betrieb::Abbruch => "wird beendet",
        Betrieb::Ruhe => "ruht",
    };
    let mut s = format!("Ollama · nur Papiergeld · {plan} · {phase}\n");
    if !messung.is_empty() {
        let _ = writeln!(s, "{messung}");
    }
    if let Some(t) = zeit {
        let _ = writeln!(s, "Zuletzt geprüft · {t}");
    }
    if let Some(text) = bilanz::text(&daten, jetzt) {
        let _ = writeln!(s, "{text}");
    }
    if let Some(text) = messung::bericht(&daten, jetzt) {
        let _ = writeln!(s, "{text}");
    }
    if let Some(text) = vorbereitung::status(&daten, jetzt) {
        let _ = writeln!(s, "{text}");
    }
    let werte = fortschritt::lesen(&daten);
    if let Some((t, n, rest, ms)) = werte.first()
        && *t <= jetzt
    {
        let _ = writeln!(
            s,
            "Letzte Belegauswertung · {t} · {n} Belege ausgewertet · {} Belege je Laufminute · damals {rest} offen · {ms} ms",
            fortschritt::rate(*n, *ms)
        );
        if werte.len() > 1 && werte.iter().all(|w| w.0 <= jetzt) {
            let _ = writeln!(s, "{}", fortschritt::trend(&werte));
        }
    } else {
        s.push_str("Produktiver Lauf nicht belegt.\n");
    }
    let ausgang = speicher::ausgang(&daten).unwrap_or_default();
    laufabschluss(&mut s, &ausgang);
    s
}

fn abschlussgrund(ausgang: &str) -> Option<&'static str> {
    [
        "tentakel",
        "gpuwechsel",
        "gpubelegt",
        "gpubudget",
        "gpuvorrang",
        "gpufrist",
        "gpureserve",
        "vorbereitung",
        "fertig",
        "zeitfenster",
        "grenze",
        "installation",
        "offline",
        "speicher",
        "kuehlpause",
        "temperatur",
        "gpu",
        "laden",
        "modell",
        "port",
        "format",
        "frist",
        "vorrang",
        "abbruch",
        "belegt",
        "ablage",
        "integritaet",
        "kontext",
        "platz",
        "entladung",
        "laufgrenze",
        "startfrist",
        "downloadfrist",
        "portfrist",
        "listenfrist",
        "kopierfrist",
        "probefrist",
    ]
    .into_iter()
    .map(fehlertext)
    .find(|t| ausgang.contains(t))
}

// Nur den letzten Abschluss auswerten. Der Durchsatz enthält keine Leerläufe
// und kann deshalb einen älteren Rückstand zeigen.
fn rueckstand(ausgang: Option<&str>) -> String {
    let stand = ausgang.and_then(|text| {
        let (kopf, zahlen) = text.split_once(" Schritt · ")?;
        let (vorher, rest) = zahlen.split_once(" übersprungen. ")?;
        let (schritt, anzahl) = vorher.split_once(" Belege ausgewertet, ")?;
        schritt.rsplit_once(". ")?.1.parse::<usize>().ok()?;
        let aus = anzahl.parse::<usize>().ok()?;
        let (n, dauer) = rest.split_once(" offen. Laufzeit ")?;
        dauer.split_once(" ms.")?.0.parse::<u64>().ok()?;
        let grund = abschlussgrund(kopf).or_else(|| {
            kopf.contains(fehlertext("abbau"))
                .then(|| fehlertext("abbau"))
        });
        Some((n.parse::<usize>().ok()?, aus, grund))
    });
    let Some((n, aus, grund)) = stand else {
        return "Noch offen: unbekannt · Grund: Kein lesbarer Laufabschluss.".into();
    };
    let grund = if n == 0 {
        "Kein Rückstand beim letzten Abschluss."
    } else {
        grund
            .filter(|g| *g != fehlertext("fertig"))
            .unwrap_or("Wartegrund nicht belegt.")
    };
    let einheit = if n == 1 { "Beleg" } else { "Belege" };
    let zusatz = if aus > 0 {
        format!(" · {aus} übersprungen.")
    } else {
        String::new()
    };
    format!("Noch offen: {n} {einheit} · Grund: {grund}{zusatz}")
}

#[test]
fn rueckstand_nur_aus_lesbarem_abschluss() {
    for s in [None, Some(""), Some("Schaden <script> 0 offen.")] {
        assert_eq!(
            rueckstand(s),
            "Noch offen: unbekannt · Grund: Kein lesbarer Laufabschluss."
        );
    }
    let text = |code: &str, n: usize, aus: usize| {
        format!(
            "12:32 · {} Schritt · Modell entladen. 8 Belege ausgewertet, {aus} übersprungen. {n} offen. Laufzeit 45284 ms.",
            fehlertext(code)
        )
    };
    assert!(
        rueckstand(Some(&text("fertig", 0, 0)))
            .starts_with("Noch offen: 0 Belege · Grund: Kein Rückstand")
    );
    let voll = rueckstand(Some(&text("gpubudget", 17, 2)));
    assert!(voll.starts_with("Noch offen: 17 Belege · Grund: GPUSchlopf meldet eine Budgetpause."));
    assert!(voll.ends_with("2 übersprungen."));
    assert!(rueckstand(Some(&text("zeitfenster", 1, 0))).starts_with("Noch offen: 1 Beleg ·"));
}

fn laufabschluss(s: &mut String, ausgang: &str) {
    // Nur bekannte Meldungen exportieren. Ein Abbaufehler kann zusätzlich
    // zum ursprünglichen Analysefehler vorliegen.
    let grund = abschlussgrund(ausgang);
    let abbau = fehlertext("abbau");
    let abbau = ausgang.contains(abbau).then_some(abbau);
    let _ = writeln!(
        s,
        "Technischer Laufabschluss · {}",
        grund.or(abbau).unwrap_or("Nicht belegt")
    );
    if grund.is_some()
        && let Some(text) = abbau
    {
        let _ = writeln!(s, "{text}");
    }
    if abbau.is_none() && ausgang.contains(auftrag::NACHWEIS) {
        let _ = writeln!(s, "{}", auftrag::NACHWEIS.trim());
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    mod sofort;
    #[cfg(unix)]
    use super::*;
    #[cfg(unix)]
    use std::process::Command;

    #[cfg(unix)]
    fn probedienst(wurzel: &Path, modus: &'static str) -> Dienst {
        let start: crate::werkbank::Starter = Box::new(move |_, ort| {
            if modus == "startfehler" {
                return Command::new(ort.join("fehlt"));
            }
            let mut c = Command::new("sh");
            c.env("ORT", ort).env("MODUS", modus).args([
                "-c",
                r#"
                case "$1" in
                    qwen4-download)
                        test "$2" = "--schaltwarte" || exit 3
                        test "$(head -c5)" = START || exit 4
                        if [ "$MODUS" = nacht ]; then exit 0; fi
                        echo "Transfer 2000000000 5000000000 10000000" >&2
                        cat >/dev/null
                        exit 1 ;;
                    qwen4-messung)
                        test "$2" = "--$MODUS" || exit 3
                        test "$(head -c5)" = START || exit 4
                        echo "$MODUS" >> "$ORT/starts"
                        if [ -f "$ORT/stopp" ]; then
                            cat >/dev/null
                            exit 1
                        fi
                        if [ -f "$ORT/grund" ]; then
                            echo "Qwen-Messung gestoppt · $(cat "$ORT/grund")" >&2
                            exit 1
                        fi
                        for modell in qwen4:35b-a3b-q4_K_M qwen3.6:27b-q4_K_M; do
                            for s in "GPU 77 P40 $modell" GPU-Fertig GPU-Ende; do
                                echo "$s" >&2
                                test "$(head -c8 | wc -c)" -eq 8 || exit 6
                            done
                        done
                        echo "Ergebnis Technische Kriterien erfüllt · Rückfall bestätigt · Qwen 4 kalt 20/20 gültig, Ø 900 ms/Beleg, warm 20/20 gültig, Ø 700 ms/Beleg · Qwen 3.6 kalt 20/20 gültig, Ø 1200 ms/Beleg, warm 20/20 gültig, Ø 800 ms/Beleg" >&2 ;;
                    temperatur)
                        grad=51
                        if [ -f "$ORT/heiss" ]; then grad=70; fi
                        printf '{"karten":[{"grad":%s,"stopp":70}]}' "$grad" ;;
                    gpu) echo gpu >> "$ORT/starts"; printf '%s' '{"frei_mib":19000}' ;;
                    laufzeit) printf '%s' '{"laufzeit":"v1.2.3","rueckfall":""}' ;;
                    versionsprobe|aktivieren) printf '%s' '{}' ;;
                    modellholen) printf '%s' '{}' ;;
                    modellp*) printf '%s' '{"modell":"depotschlopf-analyse:a","quelle":"qwen3:8b-q4_K_M"}' ;;
                    server) cat >/dev/null ;;
                    status) printf '%s' '{"entladen":true}' ;;
                    weiter|analyse|sparsam|sparfolge)
                        cat >> "$ORT/eingaben"
                        if [ "$MODUS" = speicher ]; then
                            printf '%s' '{"fehler":"speicher"}'
                        else
                            printf '%s' '{"antwort":"{\"analyse\":[],\"meldungen\":[{\"nr\":1,\"art\":\"markt\",\"isin\":null,\"richtung\":\"offen\"}]}"}'
                        fi ;;
                    *) exit 2 ;;
                esac
                "#,
                "probe",
            ]);
            c
        });
        assert!(
            crate::werkbank::schreibe_ganz(&wurzel.join("daten/lokale-ki/tentakel-v1"), "aus")
                .is_ok()
        );
        Dienst::neu(
            wurzel.into(),
            "lokal".into(),
            start,
            crate::lagerechner(Arc::new(crate::System)),
        )
    }

    #[cfg(unix)]
    fn warte_auf_ruhe(d: &Dienst) -> Result<(), String> {
        let start = Instant::now();
        while d
            .lokale_ki
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .aktiv()
        {
            if start.elapsed() >= Duration::from_secs(8) {
                return Err("Lokale Analyse läuft noch".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn qwen4_jetzt_zieht_nacht_einmalig_vor() -> Result<(), String> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir_all(ort.join("daten/lokal/qwen4-messung/modelle"))
            .map_err(|e| e.to_string())?;
        let d = probedienst(&ort, "jetzt");
        let uhr = |h| Zeitpunkt::neu(Datum::neu(2027, 1, 1).ok_or("Tag")?, h, 0, 0).ok_or("Zeit");
        let zeit = uhr(13)?;
        let klick = || {
            [
                ("t".into(), "lokal".into()),
                ("aktion".into(), "qwen4-jetzt".into()),
                (
                    "lauf".into(),
                    d.lokale_ki
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .nacht
                        .status()
                        .1
                        .to_owned(),
                ),
            ]
        };
        let alt = klick();
        post(
            &d,
            &[
                ("t".into(), "lokal".into()),
                ("aktion".into(), "nacht-plan".into()),
                alt[2].clone(),
            ],
            zeit,
            false,
        );
        assert!(einrichtung(&d).contains("Jetzt testen</button>"));
        assert!(!inhalt(&d, zeit).contains("qwen4-jetzt"));
        assert!(post(&d, &alt, zeit, false).starts_with(b"HTTP/1.1 409"));
        let start = klick();
        post(&d, &start, zeit, false);
        assert!(post(&d, &start, zeit, false).starts_with(b"HTTP/1.1 409"));
        warte_auf_ruhe(&d)?;
        assert!(einrichtung(&d).contains("20 % schneller"));
        assert!(!inhalt(&d, zeit).contains("20 % schneller"));
        nacht::takt(&d, uhr(1)?);
        warte_auf_ruhe(&d)?;
        assert_eq!(
            std::fs::read_to_string(ort.join("starts")).map_err(|e| e.to_string())?,
            "jetzt\n"
        );
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    #[test]
    fn qwen4_download_neustart_nacht_und_morgenergebnis() -> Result<(), String> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let d = probedienst(&ort, "nacht");
        let uhr = |h| Zeitpunkt::neu(Datum::neu(2027, 1, 1).ok_or("Tag")?, h, 0, 0).ok_or("Zeit");
        post(
            &d,
            &[
                ("t".into(), "lokal".into()),
                ("aktion".into(), "qwen4-start".into()),
            ],
            uhr(13)?,
            false,
        );
        warte_auf_ruhe(&d)?;
        drop(d);
        let d = probedienst(&ort, "nacht");
        assert!(inhalt(&d, uhr(13)?).contains("Vergleich heute Nacht"));
        assert!(hinweis(&d).is_none());
        nacht::takt(&d, uhr(13)?);
        assert!(!ort.join("starts").exists());
        nacht::takt(&d, uhr(1)?);
        nacht::takt(&d, uhr(1)?);
        warte_auf_ruhe(&d)?;
        drop(d);
        let d = probedienst(&ort, "nacht");
        nacht::takt(&d, uhr(2)?);
        assert!(hinweis(&d).is_none());
        assert!(einrichtung(&d).contains("20 % schneller"));
        assert!(inhalt(&d, uhr(9)?).contains("Vergleich abgeschlossen"));
        assert!(einrichtung(&d).contains("20/20 gültig"));
        assert!(einrichtung(&d).contains("Hauptmodell · <strong>Qwen 4"));
        for modell in ["gross", "klein", "vier"] {
            let felder = [
                ("t".into(), "lokal".into()),
                ("aktion".into(), "hauptmodell".into()),
                ("modell".into(), modell.into()),
            ];
            let antwort = wahl::wechseln(
                &d,
                &mut d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner),
                &felder,
            );
            assert!(antwort.starts_with(b"HTTP/1.1 30"));
            let neu = probedienst(&ort, "nacht");
            assert!(
                einrichtung(&neu).contains(&format!(r#"value="{modell}" aria-pressed="true""#))
            );
        }
        assert_eq!(
            std::fs::read_to_string(ort.join("starts")).map_err(|e| e.to_string())?,
            "nacht\n"
        );
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    #[test]
    fn qwen4_klick_fortschritt_und_abbruch_nur_fuer_diesen_lauf() -> Result<(), String> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let d = probedienst(&ort, "ok");
        let zeit = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Zeit")?;
        let start = vec![
            ("t".into(), "lokal".into()),
            ("aktion".into(), "qwen4-start".into()),
        ];
        assert!(einrichtung(&d).contains("qwen4-start"));
        assert!(!einrichtung(&d).contains("qwen4-jetzt"));
        assert!(!inhalt(&d, zeit).contains("qwen4-start"));
        assert!(hinweis(&d).is_none());
        post(&d, &start, zeit, false);
        let seit = Instant::now();
        while !einrichtung(&d).contains("noch etwa 5 Min.") {
            if seit.elapsed() > Duration::from_secs(5) {
                return Err("Fortschritt fehlt".into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let id = d
            .lokale_ki
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .qwen
            .status()
            .0
            .ok_or("Lauf")?
            .to_owned();
        assert!(post(&d, &start, zeit, false).starts_with(b"HTTP/1.1 409"));
        assert!(!einrichtung(&d).contains("qwen4-jetzt"));
        let stopp = |lauf: &str| {
            post(
                &d,
                &[
                    ("t".into(), "lokal".into()),
                    ("aktion".into(), "qwen4-stopp".into()),
                    ("lauf".into(), lauf.into()),
                ],
                zeit,
                false,
            )
        };
        stopp("alt");
        assert!(d.bei_tray_leerlauf(|| ()).is_none());
        assert!(einrichtung(&d).contains("data-qwen-stopp"));
        assert!(einrichtung(&d).contains("2,0 von 5,0 GB"));
        assert!(!inhalt(&d, zeit).contains("data-qwen-stopp"));
        assert!(hinweis(&d).is_none());
        stopp(&id);
        warte_auf_ruhe(&d)?;
        assert!(inhalt(&d, zeit).contains("Download abgebrochen"));
        assert!(hinweis(&d).is_some_and(|h| h.contains("/einrichtung#qwen4")));
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
    }

    #[cfg(unix)]
    #[test]
    fn dienstaufgabe_unterbricht_aktive_analyse() {
        let d = probedienst(&std::env::temp_dir().join(crate::neues_token()), "ok");
        d.lokale_ki
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .betrieb = Betrieb::Analysiert;
        takt::vorrang(&d);
        assert!(
            !d.lokale_ki
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .abbruch
                .load(Ordering::Acquire)
        );
        d.sperre().neustart = true;
        takt::vorrang(&d);
        let a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
        assert!(a.vorrang && a.abbruch.load(Ordering::Acquire));
        assert_eq!(a.betrieb, Betrieb::Abbruch);
    }

    #[cfg(unix)]
    #[test]
    fn abendplan_holt_nach_kuehlpause_automatisch_nach() -> Result<(), String> {
        use depot_journal::{Journal, NachrichtBeleg};
        use std::fs;
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let zeit = |h, m| Zeitpunkt::frankfurt(tag, h, m, 0).ok_or("Uhrzeit");
        let t = zeit(9, 0)?;
        Journal::oeffnen(&pfad)
            .map_err(|e| format!("{e:?}"))?
            .belege_nachricht(&NachrichtBeleg::neu(
                "tagesschau",
                t,
                b"quelle",
                t,
                "Meldung",
            )?)
            .map_err(|e| format!("{e:?}"))?;
        Steuerung {
            an: true,
            nur_abends: true,
            ..Steuerung::default()
        }
        .speichern(&daten)?;
        let d = probedienst(&wurzel, "ok");
        let heiss = wurzel.join("heiss");
        fs::write(&heiss, "").map_err(|e| e.to_string())?;
        takt::automatisch(&d, t);
        warte_auf_ruhe(&d)?;
        assert!(betriebsstand(&d, t).contains("Kühlpause"));
        assert_eq!(Steuerung::laden(&daten).ok_or("Plan")?.abend, None);
        fs::remove_file(heiss).map_err(|e| e.to_string())?;
        takt::automatisch(&d, zeit(9, 29)?);
        warte_auf_ruhe(&d)?;
        assert!(!wurzel.join("starts").exists());
        takt::automatisch(&d, zeit(9, 30)?);
        warte_auf_ruhe(&d)?;
        assert!(takt::vorschau(&daten, zeit(9, 31)?)?.offen.is_empty());
        assert_eq!(
            Steuerung::laden(&daten).ok_or("Plan")?.abend,
            tag.plus_tage(-1)
        );
        fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn halbstundenabstand_gilt_auch_nach_neustart() -> Result<(), String> {
        use depot_journal::{Journal, NachrichtBeleg};
        use std::fs;

        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        // Sonntag nach Mitternacht, der Freitagabend wurde bereits verarbeitet.
        let tag = Datum::neu(2026, 12, 13).ok_or("Tag")?;
        let zeit = |min: u8, sek| Zeitpunkt::frankfurt(tag, 0, min, sek).ok_or("Zeit");
        let melde = |min, titel: &str| -> Result<(), String> {
            let z = zeit(min, 0)?;
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            j.belege_nachricht(&NachrichtBeleg::neu(
                "tagesschau",
                z,
                titel.as_bytes(),
                z,
                &format!("{titel} | https://example.org/a"),
            )?)
            .map_err(|e| format!("{e:?}"))?;
            Ok(())
        };
        // Auch mit bereits vermerktem Freitagabend muss der Wochenendbetrieb laufen.
        Steuerung {
            an: true,
            abend: tag.plus_tage(-2),
            ..Steuerung::default()
        }
        .speichern(&daten)?;
        let mut d = probedienst(&wurzel, "ok");
        for min in (0..=40).step_by(5) {
            match min {
                5 => melde(1, "Erstfassung")?,
                10 => {
                    d = probedienst(&wurzel, "ok");
                    melde(8, "Korrektur")?;
                    takt::automatisch(&d, zeit(9, 59)?);
                    assert!(
                        d.lokale_ki
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .geprueft
                            .is_none()
                    );
                }
                15 => melde(14, "Korrektur")?,
                _ => {}
            }
            if min == 35 {
                takt::automatisch(&d, zeit(34, 59)?);
                assert!(
                    !d.lokale_ki
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .aktiv()
                );
            }
            let jetzt = zeit(min, 0)?;
            let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
            takt::automatisch(&d, jetzt);
            warte_auf_ruhe(&d)?;
            let a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
            if min == 40 {
                assert_eq!(a.geprueft, Some(zeit(35, 0)?));
            } else if (10..35).contains(&min) {
                assert!(a.geprueft.is_none());
            } else {
                assert_eq!(a.geprueft, Some(jetzt));
                assert!(a.leer.is_some());
            }
            assert_eq!(vorher, fs::read(&pfad).map_err(|e| e.to_string())?);
            let soll = match min {
                0 => 0,
                5..=30 => 1,
                _ => 2,
            };
            assert_eq!(
                speicher::erledigt(&daten).map_err(|e| e.to_string())?.len(),
                soll
            );
        }
        let starts = fs::read_to_string(wurzel.join("starts")).map_err(|e| e.to_string())?;
        assert_eq!(starts.lines().count(), 2);
        let eingaben = fs::read_to_string(wurzel.join("eingaben")).map_err(|e| e.to_string())?;
        assert_eq!(eingaben.matches("Erstfassung").count(), 1);
        assert_eq!(eingaben.matches("Korrektur").count(), 1);
        let html = inhalt(&d, zeit(40, 0)?);
        assert!(betriebsstand(&d, zeit(40, 0)?).contains("alle 30 Minuten bei Bedarf"));
        assert!(html.contains("bis zu ca. 4 Min. 30 Sek. je Lauf"));
        assert!(html.contains("0 offen. Laufzeit"));
        assert!(html.contains("Letzte Prüfung"));
        assert!(html.contains("Letzte Belegauswertung"));
        fs::remove_dir_all(&wurzel).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn verpasster_abend_wird_auch_nach_dienstneustart_nur_einmal_nachgeholt() -> Result<(), String>
    {
        use depot_journal::{Journal, NachrichtBeleg};
        use std::fs;

        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let morgen = tag.plus_tage(1).ok_or("Morgen")?;
        let zeit = Zeitpunkt::frankfurt(morgen, 9, 0, 0).ok_or("Uhrzeit")?;

        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        for (name, quelltext) in [("Meldung 1", b"quelle1"), ("Meldung 2", b"quelle2")] {
            j.belege_nachricht(&NachrichtBeleg::neu(
                "tagesschau",
                zeit,
                quelltext,
                zeit,
                name,
            )?)
            .map_err(|e| format!("{e:?}"))?;
        }
        drop(j);
        Steuerung {
            an: true,
            nur_abends: true,
            ..Steuerung::default()
        }
        .speichern(&daten)?;
        let d = probedienst(&wurzel, "speicher");
        takt::automatisch(&d, zeit);
        warte_auf_ruhe(&d)?;
        assert!(
            speicher::ausgang(&daten)
                .is_some_and(|s| s.contains("Arbeitsspeicher oder VRAM reicht"))
        );
        assert_eq!(takt::vorschau(&daten, zeit)?.offen.len(), 2);
        let plan = Steuerung::laden(&daten).ok_or("Steuerung fehlt")?;
        assert_eq!(plan.abend, Some(tag));
        let spaeter = Zeitpunkt::frankfurt(morgen, 12, 0, 0).ok_or("Später")?;
        let neu = probedienst(&wurzel, "speicher");
        takt::automatisch(&neu, spaeter);
        assert_eq!(
            neu.lokale_ki
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .betrieb,
            Betrieb::Ruhe
        );
        fs::remove_dir_all(&wurzel).map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(unix)]
    fn simulation_ohne_antwort(daten: &Path) -> Result<(std::path::PathBuf, String), String> {
        use depot_journal::{Journal, KiAufruf, KiAufrufErgebnis, KiZweck};
        use depot_kern::{BeraterId, abdruck::sha256_hex, json::zitiere};
        use std::fs;
        let ordner = daten.join("roh/ki");
        fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
        let mut j = Journal::oeffnen(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
        let tag = Datum::lies("2026-11-06").ok_or("Tag")?;

        let e = j
            .reserviere_fuer(BeraterId::Maus, tag, 1, KiZweck::Simulation)
            .map_err(|e| format!("{e:?}"))?;
        let system = format!("DepotSchlopf Langfrist v1 {}", sha256_hex(b"42"));
        let text = "- SAP (DE0007164600, Aktie): 100,00 EUR\nBelegte Termine und Nachrichten:\n- Ereignis 1: <Testmeldung>\n\nTopflage:\nPlan";
        let frage = format!(
            r#"{{"instructions":{},"input":{}}}"#,
            zitiere(&system),
            zitiere(text)
        );
        let ausgabe = r#"{"langfrist":[{"isin":"DE0007164600","ereignis_nr":1,"risiko":"Zins","eingepreist":"stabil","basis":"<Testthese>","gegenfall":"Kosten steigen","signal":"Zinsaufwand","widerlegung":"steigende Zinsquote","plan":"prüfen","dann":"meiden","chance3":60,"chance6":40}]}"#;
        let antwort = format!(
            r#"{{"status":"completed","output":[{{"type":"message","content":[{{"type":"output_text","text":{}}}]}}]}}"#,
            zitiere(ausgabe)
        );
        let ablegen = |roh: &str| -> Result<String, String> {
            let hash = sha256_hex(roh.as_bytes());
            fs::write(ordner.join(format!("{hash}.txt")), roh).map_err(|e| e.to_string())?;
            Ok(hash)
        };
        let hash = ablegen(&antwort)?;
        j.belege_ki_aufruf(&KiAufruf {
            nr: e.buchungsnummer(),
            anbieter: "openai".into(),
            modell: "Test".into(),
            vorlage: sha256_hex(system.as_bytes()),
            frage: Some(ablegen(&frage)?),
            antwort: Some(hash.clone()),
            token_ein: Some(100),
            token_aus: Some(100),
            ergebnis: KiAufrufErgebnis::Beantwortet,
        })
        .map_err(|e| format!("{e:?}"))?;
        j.rechne_ki_ab(&e.abrechnung(100, 100).ok_or("Abrechnung")?)
            .map_err(|e| format!("{e:?}"))?;

        let pfad = ordner.join(format!("{hash}.txt"));
        fs::remove_file(&pfad).map_err(|e| e.to_string())?;
        Ok((pfad, antwort))
    }

    #[cfg(unix)]
    #[test]
    fn rohbeleg_im_naechsten_fenster() -> Result<(), String> {
        use std::fs;
        for alt in [None, Some(""), Some("1 -"), Some("1 2027-01-01")] {
            let wurzel = std::env::temp_dir().join(crate::neues_token());
            let daten = wurzel.join("daten");
            fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
            let journal = daten.join("journal.txt");
            depot_journal::Journal::einrichten(&journal).map_err(|e| format!("{e:?}"))?;
            let (pfad, antwort) = simulation_ohne_antwort(&daten)?;
            let vorher = fs::read(&journal).map_err(|e| e.to_string())?;
            Steuerung {
                an: true,
                ..Steuerung::default()
            }
            .speichern(&daten)?;
            let stand = daten.join("lokale-ki/musterstand.txt");
            let lesen = || fs::read_to_string(&stand).map_err(|e| e.to_string());
            let zeit = |h, m| {
                Zeitpunkt::frankfurt(Datum::lies("2026-11-07").ok_or("Tag")?, h, m, 0).ok_or("Zeit")
            };
            let mut d = probedienst(&wurzel, "ok");
            takt::automatisch(&d, zeit(12, 0)?);
            warte_auf_ruhe(&d)?;
            assert!(lesen()?.contains("Fehlende Rohbelege · 1"));
            if let Some(kopf) = alt {
                if !kopf.is_empty() {
                    fs::write(&stand, format!("{kopf}\nFehlende Rohbelege · 1"))
                        .map_err(|e| e.to_string())?;
                }
                d = probedienst(&wurzel, "ok");
            }
            fs::write(pfad, antwort).map_err(|e| e.to_string())?;
            takt::automatisch(&d, zeit(12, 29)?);
            warte_auf_ruhe(&d)?;
            assert!(lesen()?.contains("Fehlende Rohbelege · 1"));
            takt::automatisch(&d, zeit(12, 30)?);
            warte_auf_ruhe(&d)?;
            let fertig = lesen()?;
            assert!(
                fertig.contains("2 Fälle mit Horizont")
                    && fertig.contains("Fehlende Rohbelege · 0"),
                "Altstand {alt:?}: {fertig}"
            );
            takt::automatisch(&d, zeit(14, 10)?);
            warte_auf_ruhe(&d)?;
            assert_eq!(lesen()?, fertig);
            assert_eq!(fs::read(&journal).map_err(|e| e.to_string())?, vorher);
            assert!(!wurzel.join("starts").exists() && !daten.join("starts").exists());
            fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[test]
fn fehlende_tagesnotiz_im_laufabschluss() {
    let mut text = String::new();
    laufabschluss(&mut text, fehlertext("vorbereitung"));
    assert!(text.contains("Lokale Tagesnotiz fehlt."));
    assert!(!text.contains("Analyse beendet."));
}
