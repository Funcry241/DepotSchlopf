//! `depot_waechter` – startet den Dienst und haelt ihn nach einem Update am Laufen.
//!
//! `DepotSchlopf.cmd` ruft nur ihn. Er baut den Dienst (`cargo build`), startet ihn und wartet:
//!
//! - Endet der Dienst mit `NEUSTART` (Update eingespielt), baut und startet er ihn neu, ohne
//!   Browser; die offene Seite verbindet sich von selbst wieder.
//! - Liegt beim Start `daten/update_offen.txt`, ist der neue Stand auf Probe (`waechter`):
//!   Scheitert der Bau, endet der Dienst vor seiner Bestaetigung (mit jedem Code, auch 0) oder
//!   bestaetigt er sich nicht binnen `FRIST`, beendet der Waechter ihn, setzt den Projektordner
//!   auf den alten Stand zurueck und startet diesen (`rueckfall`). Dafuer braucht er keinen
//!   Code des neuen Stands.
//! - Sonst endet er mit dem Ergebnis des Dienstes.
//!
//! - **Ohne Cargo** (Maus, 05.11.2026): Ist ein gesicherter Programmstand startklar
//!   (`programmstand`), startet er dessen Dienst direkt, ohne zu bauen. Sonst baut er mit Cargo
//!   und sagt dem Dienst, aus welchem Baum; laeuft der eine Weile, sichert er sich als Stand.
//!
//! Der Waechter selbst wird erst beim naechsten Start von `DepotSchlopf.cmd` neu gebaut.

#![forbid(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::io::ErrorKind;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use depot_dienst::programmstand;
use depot_dienst::rueckfall::{self, NEUSTART};
use depot_dienst::waechter::start::melde;
use depot_dienst::waechter::{Ausgang, FRIST, TAKT, begleite, programm_aus_bau};
use depot_dienst::{finde_wurzel, http, oeffne_browser};

/// So oft startet der Waechter den Dienst hoechstens neu, bevor er aufgibt.
const NEUSTARTS_MAX: u32 = 20;

/// Baut den Dienst und nennt seine Programmdatei. Der Waechter startet sie direkt, nicht ueber
/// `cargo run`: So beendet er bei abgelaufener Frist wirklich den Dienst und nicht nur Cargo.
fn baue(wurzel: &Path) -> Option<PathBuf> {
    let mut bau = depot_dienst::waechter::baubefehl(wurzel);
    bau.env_remove("DEPOT_NEURO_WORKER_SHA256");
    melde(
        wurzel,
        "Baue Dienst und Hilfsprogramme optimiert mit Überlaufprüfungen (strict).",
    );
    let aus = bau.stderr(Stdio::inherit()).output();
    match aus {
        Ok(a) if a.status.success() => {
            let p = programm_aus_bau(&String::from_utf8_lossy(&a.stdout));
            if p.is_none() {
                melde(wurzel, "Dienstdatei fehlt.");
                eprintln!("[Wächter] FEHLER: Cargo nennt keine Programmdatei des Dienstes.");
            }
            p
        }
        Ok(_) => None,
        Err(e) => {
            melde(wurzel, "Cargo nicht startbar.");
            eprintln!("[Wächter] FEHLER: cargo nicht startbar: {e}");
            None
        }
    }
}

/// Wie der Dienst gestartet wird: aus dem gesicherten Stand oder frisch gebaut aus einem Baum.
enum Quelle {
    Stand,
    Gebaut(Result<String, String>),
}

fn starte(wurzel: &Path, programm: &Path, ohne_browser: bool, quelle: &Quelle) -> Ausgang {
    melde(wurzel, "Starte den Dienst.");
    let mut c = Command::new(programm);
    c.current_dir(wurzel);
    if ohne_browser {
        c.arg("--ohne-browser");
    }
    match quelle {
        Quelle::Stand => {
            c.arg("--stand");
        }
        Quelle::Gebaut(Ok(baum)) => {
            c.args(["--baum", baum]);
        }
        Quelle::Gebaut(Err(grund)) => {
            c.env(programmstand::BAUGRUND, grund);
        }
    }
    match c.spawn() {
        Ok(mut kind) => begleite(&mut kind, &rueckfall::offen_pfad(wurzel), FRIST, TAKT),
        Err(e) if rueckfall::offen_pfad(wurzel).exists() => {
            Ausgang::Rueckfall(format!("Neuer Stand nicht startbar: {e}"))
        }
        Err(e) => {
            melde(wurzel, "Dienstprozess konnte nicht starten.");
            eprintln!("[Wächter] FEHLER: Dienst nicht startbar: {e}");
            Ausgang::Ende(None)
        }
    }
}

/// Setzt ein offenes Update zurueck. `true`: Es gab eins und es ist zurueckgesetzt.
fn zuruecksetzen(wurzel: &Path, warum: &str) -> bool {
    melde(wurzel, "Prüfe Rückfall nach fehlgeschlagenem Start.");
    match rueckfall::zuruecksetzen_mit_grund(wurzel, warum) {
        Ok(Some(m)) => {
            eprintln!("[Wächter] {warum}. {m}");
            true
        }
        Ok(None) => false,
        Err(e) => {
            melde(wurzel, "Rückfall fehlgeschlagen.");
            eprintln!("[Wächter] {warum}. Rückfall nicht möglich: {e}");
            false
        }
    }
}

/// Laeuft schon ein Dienst? Dann belegt er den Port. Der Waechter haelt ihn nur kurz.
fn laeuft_schon() -> bool {
    match TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, http::PORT)) {
        Ok(_) => false,
        Err(e) => e.kind() == ErrorKind::AddrInUse,
    }
}

/// Ein weiterer Aufruf beobachtet nur den bestehenden Start und übernimmt ihn nicht.
fn einzelner_waechter(ohne_browser: bool) -> Result<Option<std::fs::File>, String> {
    let sperre = depot_dienst::waechter::prozess_sperre()?;
    if sperre.is_none() {
        println!(
            "[Wächter] DepotSchlopf läuft oder startet bereits. Die vorhandene Oberfläche verbindet sich automatisch wieder."
        );
        if !ohne_browser && laeuft_schon() {
            oeffne_browser();
        }
    }
    Ok(sperre)
}

fn startoption() -> Option<bool> {
    let mut ohne_browser = false;
    for a in std::env::args().skip(1) {
        if a == "--ohne-browser" {
            ohne_browser = true;
        } else {
            eprintln!("[Wächter] FEHLER: unbekannte Angabe {a:?}. Erlaubt: --ohne-browser");
            return None;
        }
    }
    Some(ohne_browser)
}

fn main() -> ExitCode {
    let Some(mut ohne_browser) = startoption() else {
        return ExitCode::FAILURE;
    };
    let Some(wurzel) = finde_wurzel() else {
        eprintln!("[Wächter] FEHLER: Projektordner nicht gefunden. DepotSchlopf.cmd dort starten.");
        return ExitCode::FAILURE;
    };
    // Diese Sperre bleibt auch während Bau, Neustart und Rückfall bestehen. Der Port
    // allein reicht dann nicht: Der Dienst hat ihn in dieser Zeit noch nicht geöffnet.
    let _prozess_sperre = match einzelner_waechter(ohne_browser) {
        Ok(Some(sperre)) => sperre,
        Ok(None) => return ExitCode::SUCCESS,
        Err(e) => {
            melde(&wurzel, "Wächtersperre nicht verfügbar.");
            eprintln!("[Wächter] FEHLER: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Ein zweiter Start baut nichts (die laufende Datei ist unter Windows gesperrt) und setzt
    // nichts zurueck; er oeffnet nur die Seite.
    if laeuft_schon() {
        println!("[Wächter] Dienst läuft schon.");
        if !ohne_browser {
            oeffne_browser();
        }
        return ExitCode::SUCCESS;
    }
    melde(&wurzel, "Prüfe Programmstand. Protokoll in daten/start.log");
    let mut neustarts = 0_u32;
    loop {
        // Erst der gesicherte Stand: Er braucht kein Cargo.
        match programmstand::startklar(&wurzel) {
            Ok(stand) => {
                println!(
                    "[Wächter] Starte den gesicherten Programmstand {} ohne Cargo.",
                    stand.kurz()
                );
                match starte(
                    &wurzel,
                    &stand.programm("depot_dienst"),
                    ohne_browser,
                    &Quelle::Stand,
                ) {
                    Ausgang::Ende(Some(0)) => return ExitCode::SUCCESS,
                    Ausgang::Ende(Some(c))
                        if c == i32::from(NEUSTART) && rueckfall::offen_pfad(&wurzel).exists() =>
                    {
                        println!("[Wächter] Update eingespielt, Dienst startet neu.");
                        ohne_browser = true;
                        continue;
                    }
                    Ausgang::Ende(code) => {
                        melde(&wurzel, "Dienst endete mit Fehler.");
                        eprintln!("[Wächter] Dienst endete mit Fehler ({code:?}).");
                        return ExitCode::FAILURE;
                    }
                    Ausgang::Rueckfall(warum) => {
                        eprintln!("[Wächter] {warum}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            Err(grund) => println!("[Wächter] Kein Start ohne Cargo: {grund}. Baue mit Cargo."),
        }
        // Der Baum vor dem Bau: Nur wenn er danach noch derselbe ist, wird gesichert.
        let baum = programmstand::sauberer_baum(&wurzel);
        let gebaut = baue(&wurzel).or_else(|| {
            zuruecksetzen(&wurzel, "Bau des neuen Stands gescheitert")
                .then(|| baue(&wurzel))
                .flatten()
        });
        let Some(programm) = gebaut else {
            melde(&wurzel, "Dienstbau fehlgeschlagen.");
            eprintln!("[Wächter] FEHLER: Dienst lässt sich nicht bauen.");
            return ExitCode::FAILURE;
        };
        match starte(&wurzel, &programm, ohne_browser, &Quelle::Gebaut(baum)) {
            Ausgang::Rueckfall(warum) => {
                if !zuruecksetzen(&wurzel, &warum) {
                    return ExitCode::FAILURE;
                }
            }
            Ausgang::Ende(Some(0)) => return ExitCode::SUCCESS,
            // Code 3 mit neuer Markierung: ein Update ist eben eingespielt.
            Ausgang::Ende(Some(c))
                if c == i32::from(NEUSTART) && rueckfall::offen_pfad(&wurzel).exists() =>
            {
                println!("[Wächter] Update eingespielt, Dienst startet neu.");
            }
            Ausgang::Ende(code) => {
                melde(&wurzel, "Dienst endete mit Fehler.");
                eprintln!("[Wächter] Dienst endete mit Fehler ({code:?}).");
                return ExitCode::FAILURE;
            }
        }
        neustarts = neustarts.saturating_add(1);
        if neustarts > NEUSTARTS_MAX {
            melde(&wurzel, "Zu viele Neustarts.");
            eprintln!("[Wächter] FEHLER: zu viele Neustarts, gebe auf.");
            return ExitCode::FAILURE;
        }
        ohne_browser = true;
    }
}
