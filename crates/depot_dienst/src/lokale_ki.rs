//! Manuell gestartete Papieranalysen mit verifizierter, lokaler Ollama-Anbindung.

mod auftrag;
mod belege;
mod ollama;
mod speicher;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use depot_kern::{Boerse, Datum, Zeitpunkt, json::Json};
use depot_lage::{Zugang, html::maskiere};

use crate::http::{feld, umleitung};
use crate::werkbank::{Dienst, LokaleKiStart};
use belege::Beleg;
use ollama::befehl;
use speicher::Steuerung;

const JE_PAKET: usize = 10;
const PAKETE: usize = 20;
const PAUSE: i64 = 30 * 60;
const RESERVIERUNG: i64 = 10 * 60;
const ZIEL: &str = "/neuroschlopf#lokale-ki";
const FEHLER: &str = "Die lokale Analyse konnte nicht abgeschlossen werden.";

#[derive(Debug, Default)]
pub(crate) struct Anzeige {
    vorschau: Option<Vorschau>,
    betrieb: Betrieb,
    abbruch: Arc<AtomicBool>,
}

impl Anzeige {
    pub(crate) fn aktiv(&self) -> bool {
        self.betrieb != Betrieb::Ruhe
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Betrieb {
    #[default]
    Ruhe,
    Analysiert,
    Abbruch,
}

#[derive(Debug)]
struct Vorschau {
    offen: Vec<Beleg>,
}

type Zustand = Arc<Mutex<Anzeige>>;

fn fehlertext(code: &str) -> &'static str {
    match code {
        "frist" => "Zeitgrenze erreicht. Das offene Paket bleibt für den nächsten Lauf vorgemerkt.",
        "ollama" | "offline" => "Ollama antwortet auf diesem Rechner nicht.",
        "installation" => "Ollama ist nicht gestartet oder fehlt am Windows-Installationspfad.",
        "port" => "Port 11435 ist durch einen anderen Prozess belegt.",
        "platz" => "Für die lokale KI fehlt freier Speicherplatz auf dem Laufwerk.",
        "abbau" => "Die lokale KI konnte nicht innerhalb der Frist beendet werden.",
        "laden" => "Die lokale KI konnte nicht vollständig heruntergeladen werden.",
        "integritaet" => "Die Prüfsumme der lokalen KI stimmt nicht.",
        "speicher" => "Arbeitsspeicher oder VRAM reicht für dieses Modell gerade nicht aus.",
        "kontext" => "Kontext- oder Antwortgrenze des Modells erreicht.",
        "abbruch" => "Lokale Analyse abgebrochen. Gespeicherte Teilpakete bleiben erhalten.",
        "gpu" => "GPU belegt. DepotSchlopf versucht es später erneut.",
        "belegt" => "Das gewählte Modell ist bereits in Ollama geladen. DepotSchlopf wartet.",
        "entladung" => "Das Entladen eines vorigen Laufs ist noch nicht bestätigt.",
        "ablage" => {
            "Lokale Analyse konnte nicht gespeichert werden. Die offenen Belege bleiben vorgemerkt."
        }
        "fertig" => "Analyse beendet.",
        "grenze" => "Teilpaketgrenze erreicht. Der Rückstand bleibt vorgemerkt.",
        "modell" => "Das gewählte Modell ist bei Ollama nicht als lokales Modell verfügbar.",
        "format" => {
            "Die Antwort enthält keine vollständig belegte Auswertung. Das Paket bleibt offen."
        }
        _ => FEHLER,
    }
}

fn vorschau(daten: &Path, jetzt: Zeitpunkt) -> Result<Vorschau, &'static str> {
    let erledigt = speicher::erledigt(daten).map_err(|_| "Die lokale Ablage ist nicht lesbar.")?;
    let offen = depot_lage::mit_journal(daten, |z| match z {
        Zugang::Offen(stand) => Ok(belege::offen(stand, jetzt, &erledigt)),
        _ => Err("Das Papierjournal ist gerade nicht lesbar."),
    })?;
    Ok(Vorschau { offen })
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
    plan.sperre_bis = jetzt
        .sekunden()
        .saturating_add(PAUSE)
        .saturating_add(RESERVIERUNG);
    if plan.speichern(&daten).is_err() {
        let _ = speicher::ausgang_sichern(&daten, fehlertext("ablage"));
        return;
    }
    a.abbruch = Arc::default();
    a.betrieb = Betrieb::Analysiert;
    let lauf = auftrag::Auftrag {
        a: Arc::clone(&d.lokale_ki),
        start: d.lokale_ki_starter(),
        daten,
        vorlage: v,
        steuerung: plan,
        alias: String::new(),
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
    if jetzt.sekunden() < plan.sperre_bis {
        return;
    }
    if let Some(v) = a
        .vorschau
        .take()
        .filter(|v| !v.offen.is_empty())
        .or_else(|| vorschau(&daten, jetzt).ok().filter(|v| !v.offen.is_empty()))
    {
        beginnen(d, a, plan, v, jetzt, None);
    }
}

fn abendtermin(jetzt: Zeitpunkt) -> Option<Datum> {
    let heute = jetzt.frankfurt_tag()?;
    (0_i64..=7)
        .filter_map(|n| heute.plus_tage(n.checked_neg()?))
        .find(|tag| {
            Boerse::ALLE
                .into_iter()
                .filter(|b| b.handelstag(*tag))
                .filter_map(|b| b.schluss(*tag))
                .max()
                .and_then(|schluss| jetzt.sekunden_seit(schluss))
                .is_some_and(|sekunden| sekunden >= 15 * 60)
        })
}

fn automatisch(d: &Dienst, jetzt: Zeitpunkt, abend: Datum) {
    if d.update_offen() {
        return;
    }
    let daten = d.wurzel.join("daten");
    let Some(plan) =
        Steuerung::laden(&daten).filter(|p| p.an && p.abend.is_none_or(|tag| tag < abend))
    else {
        return;
    };
    if jetzt.sekunden() < plan.sperre_bis {
        return;
    }
    let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
    if a.betrieb != Betrieb::Ruhe {
        return;
    }
    if let Some(v) = vorschau(&daten, jetzt).ok().filter(|v| !v.offen.is_empty())
        && let Some(plan) = Steuerung::laden(&daten).filter(|p| {
            p.an && p.abend.is_none_or(|tag| tag < abend) && jetzt.sekunden() >= p.sperre_bis
        })
    {
        beginnen(d, &mut a, plan, v, jetzt, Some(abend));
    }
}

pub(crate) fn arbeite(dienst: &Dienst) {
    let seit = Instant::now();
    loop {
        if seit.elapsed() >= Duration::from_secs(120)
            && let Some(jetzt) = crate::jetzt()
            && let Some(abend) = abendtermin(jetzt)
        {
            automatisch(dienst, jetzt, abend);
        }
        std::thread::sleep(Duration::from_secs(30));
    }
}

pub(crate) fn route(
    d: &Dienst,
    anfrage: &crate::Anfrage,
    jetzt: Zeitpunkt,
    aufgaben: bool,
) -> Vec<u8> {
    match crate::geprueftes_formular(d, anfrage) {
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
        Some(aktion @ ("an" | "aus")) if aufgaben => {
            if let Some(mut plan) = Steuerung::laden(&daten) {
                plan.an = aktion == "an";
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
        }
        Some("starten") if anzeige.betrieb == Betrieb::Ruhe && !dienst.update_offen() => {
            manuell(dienst, &mut anzeige, jetzt);
        }
        _ => {}
    }
    if aufgaben {
        umleitung("/aufgaben#lokale-ki-schalter")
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

pub(crate) fn inhalt(dienst: &Dienst, _jetzt: Zeitpunkt) -> String {
    let daten = dienst.wurzel.join("daten");
    let berichte = speicher::letzte(&daten, PAKETE);
    if berichte.is_empty() {
        return "<p>Noch keine lokale Analyse verfügbar.</p>".into();
    }
    let mut html = String::new();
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

fn lokalstatus(p: &Steuerung) -> &'static str {
    if p.an {
        "<p><strong>Lokale KI ist eingeschaltet.</strong></p>"
    } else {
        "<p><strong>Lokale KI ist ausgeschaltet.</strong></p>"
    }
}

pub(crate) fn aufgabenschalter(dienst: &Dienst) -> String {
    let Some(plan) = Steuerung::laden(&dienst.wurzel.join("daten")) else {
        return "<p>Einstellungen nicht lesbar.</p>".into();
    };
    let token = maskiere(&dienst.token);
    let (aktion, titel) = if plan.an {
        ("aus", "Lokale KI ausschalten")
    } else {
        ("an", "Lokale KI einschalten")
    };
    format!(
        "{}<form method=\"post\" action=\"/aufgaben/lokale-ki\"><input type=\"hidden\" name=\"t\" value=\"{token}\"><button name=\"aktion\" value=\"{aktion}\">{titel}</button></form>",
        lokalstatus(&plan)
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::*;
    #[cfg(unix)]
    use std::process::Command;

    #[cfg(unix)]
    #[test]
    fn verpasster_abend_wird_auch_nach_dienstneustart_nur_einmal_nachgeholt() -> Result<(), String>
    {
        use depot_journal::{Journal, NachrichtBeleg};
        use std::fs;

        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let morgen = tag.plus_tage(1).ok_or("Morgen")?;
        let zeit = Zeitpunkt::frankfurt(morgen, 9, 0, 0).ok_or("Uhrzeit")?;
        assert_eq!(abendtermin(zeit), Some(tag));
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
        let anlegen = || {
            let start: crate::werkbank::Starter = Box::new(|_, _| {
                let mut c = Command::new("sh");
                c.args([
                "-c",
                r#"
                case "$1" in
                    gpu) printf '%s' '{"frei_mib":19000}' ;;
                    laufzeit) printf '%s' '{"laufzeit":"v1.2.3","rueckfall":""}' ;;
                    versionsprobe|aktivieren) printf '%s' '{}' ;;
                    modellpflege) printf '%s' '{"modell":"depotschlopf-analyse:a","quelle":"qwen3:8b-q4_K_M"}' ;;
                    server) cat >/dev/null ;;
                    status) printf '%s' '{"entladen":true}' ;;
                    weiter|analyse) cat >/dev/null; printf '%s' '{"fehler":"speicher"}' ;;
                    sparsam) cat >/dev/null; printf '%s' '{"fehler":"speicher"}' ;;
                    *) exit 2 ;;
                esac
            "#,
                "probe",
            ]);
                c
            });
            Dienst::neu(
                wurzel.clone(),
                "lokal".into(),
                start,
                crate::lagerechner(Arc::new(crate::System)),
            )
        };
        Steuerung {
            an: true,
            ..Steuerung::default()
        }
        .speichern(&daten)?;
        let d = anlegen();
        automatisch(&d, zeit, tag);
        let gestartet = Instant::now();
        loop {
            if speicher::ausgang(&daten)
                .is_some_and(|s| s.contains("Arbeitsspeicher oder VRAM reicht"))
            {
                break;
            }
            if gestartet.elapsed() >= Duration::from_secs(8) {
                return Err(inhalt(&d, zeit));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(
            d.lokale_ki
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .vorschau
                .as_ref()
                .is_some_and(|v| v.offen.len() == 2)
        );
        let plan = Steuerung::laden(&daten).ok_or("Steuerung fehlt")?;
        assert_eq!(plan.abend, Some(tag));
        let spaeter = Zeitpunkt::frankfurt(morgen, 12, 0, 0).ok_or("Später")?;
        let neu = anlegen();
        automatisch(&neu, spaeter, tag);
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
}
