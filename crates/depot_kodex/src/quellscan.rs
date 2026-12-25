//! Quellscan: Code syntaktisch, Manifeste semantisch (R26), Lesefehler sind Fehler (R29), Links
//! sind verboten (R24).
//!
//! - Jedes Produktiv-Target (Bibliothek, Programm) verbietet die harten Lints im Crate-Kopf mit
//!   einem unbedingten `#![forbid(..)]`. Das gilt auch fuer den Kodex selbst.
//! - Keine Datei setzt einen harten Lint oder eine Gruppe, die ihn enthaelt, herab, auch nicht
//!   hinter `cfg_attr`. Jede Ausnahme (`allow`, `expect`) nennt einen Grund.
//! - Kern und Regelwerk sind rein: kein Datei-, Netz-, Umgebungs-, Prozess-, Thread- oder
//!   Zeitzugriff ueber `std`, aufgeloest ueber gruppierte, umbenannte und Glob-Importe sowie
//!   `extern crate`. Reine Crates haengen nur von reinen Crates und ruhigen Bibliotheken ab.
//! - Netzzugang nur in den Crates aus `NETZ_ERLAUBT`. Kein anderes Crate haengt von einem
//!   Netz-Crate oder von einem Crate aus `NETZ_ERLAUBT` ab; Netzzugang bleibt so in einem Blatt
//!   des Abhaengigkeitsbaums und erreicht nie Regelwerk, Journal oder Gate.
//!   Die Auftragsstelle hat nur den benannten IBKR-Papiertransport und die fest benannten
//!   Sammlerfunktionen. Der Quellscan prüft Pfade und Aufrufstellen; Port und Sitzungsidentität
//!   prüft die Auftragsstelle im Betrieb.
//! - Nur lokal lauschen duerfen die Crates aus `NETZ_LOKAL`: `TcpListener::bind` nur woertlich
//!   auf `Ipv4Addr::LOCALHOST`, dazu angenommene Verbindungen; kein Verbindungsaufbau, kein UDP,
//!   keine Namensauflösung, kein Netz-Crate. Auch von ihnen haengt kein anderes Crate ab.
//!
//! - Geprueft wird, was kompiliert werden kann: Im Crate liegen nur `Cargo.toml`, `src/` und
//!   `tests/`; darin wird jede Rust-Datei vollstaendig geprueft. Der Dienst hat daneben
//!   zwei feste Text-Assets unter `src/assets/`. `#[path]` und
//!   `include!` sind verboten, Target-Pfade enden auf `.rs`. Damit liegt jede kompilierte Datei
//!   im geprueften Quellbaum (K7-03).
//! - In reinen Crates zaehlt jede Bedeutung eines Alias; mehrdeutige Aliasse und das Einbinden
//!   von `std` als Ganzes (Weiterreichung) sind verboten, verbotene Module zaehlen an jeder
//!   Stelle eines Pfads (K7-01, K7-02).
//!
//! Grenze: Makros werden nicht expandiert und Reexporte fremder Crates nicht verfolgt. Dafuer
//! stehen die Crate-Grenzen (reine Crates haengen nur von reinen ab) und das Verbot von
//! `include!` und `#[path]`.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::lexer::{self, Token};
use crate::manifest::{self, HARTE_LINTS};
use crate::rust;
use crate::toml::Wert;

/// Reine Crates: keine Dateien, kein Netz, keine Uhr, keine Umgebung.
const REIN: [&str; 2] = ["depot_kern", "depot_regelwerk"];
/// Bibliotheken ohne Datei- und Netzzugriff, von denen reine Crates abhaengen duerfen.
const RUHIG: [&str; 1] = ["sha2"];
const UNREIN: [&[&str]; 6] = [
    &["std", "fs"],
    &["std", "net"],
    &["std", "env"],
    &["std", "time"],
    &["std", "process"],
    &["std", "thread"],
];
/// Netzzugang nur in diesen Crates. Erweitern nur ueber eine KodexAenderung.
/// `depot_sammler`: lesender Abruf freigegebener Quellen (Kap. 6), Wolfgang 04.11.2026.
/// `depot_berater`: Fragen an Dachs (Claude) und Maus (GPT) mit Websuche, fuer den Papierhandel,
/// nur mit vorher gebuchter Erlaubnis aus dem Kassenbuch (R8), Wolfgang 05.11.2026.
const NETZ_ERLAUBT: [&str; 2] = ["depot_sammler", "depot_berater"];
/// Nur auf dem eigenen Rechner lauschen (127.0.0.1), nie hinaus. Erweitern nur ueber eine
/// KodexAenderung. `depot_dienst`: Dienst mit lokaler Weboberflaeche, Wolfgang 05.11.2026
/// („Ja, nur 127.0.0.1“).
const NETZ_LOKAL: [&str; 1] = ["depot_dienst"];
/// In lokalen Crates verboten: jeder Weg hinaus und jede Namensaufloesung.
const LOKAL_VERBOTEN: [&str; 9] = [
    "connect",
    "connect_timeout",
    "UdpSocket",
    "ToSocketAddrs",
    "to_socket_addrs",
    "lookup_host",
    "UnixStream",
    "UnixListener",
    "UnixDatagram",
];
const NETZ_CRATES: [&str; 6] = ["reqwest", "ureq", "hyper", "tokio", "socket2", "ibapi"];
const NETZ_TYPEN: [&str; 3] = ["TcpStream", "UdpSocket", "TcpListener"];
const AUFTRAGS_CRATE: &str = "depot_auftrag";
const PAPIER_VERSAND: &str = "depot_auftrag/src/versand.rs";
const PAPIER_START: &str = "depot_lauf/src/auftragsstelle.rs";
/// Gruppen, die einen harten Lint enthalten.
const GRUPPEN: [&str; 3] = ["clippy::restriction", "clippy::pedantic", "warnings"];
const HERAB: [&str; 3] = ["allow", "expect", "warn"];

/// Ein Eintrag im Quellbaum, ohne Links zu folgen.
fn eintraege(dir: &Path, fehler: &mut Vec<String>) -> Vec<std::path::PathBuf> {
    let anzeige = dir.display();
    let liste = match fs::read_dir(dir) {
        Ok(l) => l,
        Err(e) => {
            fehler.push(format!("{anzeige}: nicht lesbar: {e}"));
            return Vec::new();
        }
    };
    let mut aus = Vec::new();
    for e in liste {
        match e {
            Ok(e) => aus.push(e.path()),
            Err(e) => fehler.push(format!("{anzeige}: Eintrag nicht lesbar: {e}")),
        }
    }
    aus.sort();
    aus
}

/// Alle `.rs`-Dateien unter `dir`. Links, Sonderdateien und Lesefehler sind Fehler.
fn rs_dateien(
    dir: &Path,
    dienst_assets: Option<&Path>,
    aus: &mut Vec<std::path::PathBuf>,
    fehler: &mut Vec<String>,
) {
    for p in eintraege(dir, fehler) {
        if dienst_assets == Some(p.as_path()) {
            pruefe_dienst_assets(&p, fehler);
            continue;
        }
        match fs::symlink_metadata(&p) {
            Err(e) => fehler.push(format!("{}: nicht lesbar: {e}", p.display())),
            Ok(m) if m.file_type().is_symlink() => {
                fehler.push(format!(
                    "{}: Link im Quellbaum ist verboten (R24)",
                    p.display()
                ));
            }
            Ok(m) if m.is_dir() => rs_dateien(&p, dienst_assets, aus, fehler),
            Ok(m) if m.is_file() => {
                if p.extension().is_some_and(|x| x == "rs") {
                    aus.push(p);
                } else {
                    // Cargo baut auch Dateien mit anderer Endung (Targetpfad, `#[path]`). Im
                    // übrigen Quellbaum liegt deshalb nur Rust-Code, den wir vollständig prüfen.
                    fehler.push(format!(
                        "{}: keine .rs-Datei im Quellbaum (geprüft wird, was kompiliert werden kann)",
                        p.display()
                    ));
                }
            }
            Ok(_) => fehler.push(format!("{}: weder Datei noch Ordner", p.display())),
        }
    }
}

/// Ein Ordner, der fehlen darf; gibt es ihn, muss er ein lesbarer Ordner sein.
fn optionaler_ordner(dir: &Path, fehler: &mut Vec<String>) -> bool {
    match fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(e) => {
            fehler.push(format!("{}: nicht lesbar: {e}", dir.display()));
            false
        }
        Ok(m) if m.file_type().is_symlink() => {
            fehler.push(format!(
                "{}: Link im Quellbaum ist verboten (R24)",
                dir.display()
            ));
            false
        }
        Ok(m) if m.is_dir() => true,
        Ok(_) => {
            fehler.push(format!("{}: nicht lesbar: kein Ordner", dir.display()));
            false
        }
    }
}

/// Die fuehrenden inneren Attribute einer Datei (Crate-Kopf).
fn kopf(t: &[Token]) -> &[Token] {
    let mut i = 0_usize;
    while t.get(i).is_some_and(|x| x.ist("#"))
        && t.get(i.saturating_add(1)).is_some_and(|x| x.ist("!"))
        && t.get(i.saturating_add(2)).is_some_and(|x| x.ist("["))
    {
        let mut tiefe = 0_usize;
        let mut j = i.saturating_add(2);
        loop {
            match t.get(j) {
                None => return t,
                Some(x) if x.ist("[") || x.ist("(") || x.ist("{") => {
                    tiefe = tiefe.saturating_add(1);
                }
                Some(x) if x.ist("]") || x.ist(")") || x.ist("}") => {
                    tiefe = tiefe.saturating_sub(1);
                    if tiefe == 0 {
                        break;
                    }
                }
                Some(_) => {}
            }
            j = j.saturating_add(1);
        }
        i = j.saturating_add(1);
    }
    t.get(..i).unwrap_or_default()
}

/// Der Crate-Kopf verbietet jeden harten Lint unbedingt.
pub fn pruefe_kopf(anzeige: &str, text: &str) -> Vec<String> {
    let t = match lexer::zerlege(text) {
        Ok(t) => t,
        Err(e) => return vec![format!("{anzeige}: nicht lesbar: {e}")],
    };
    let verboten: BTreeSet<String> = rust::lint_attribute(kopf(&t))
        .into_iter()
        .filter(|a| a.ebene == "forbid" && a.innen && !a.bedingt)
        .flat_map(|a| a.lints)
        .collect();
    HARTE_LINTS
        .iter()
        .filter(|l| !verboten.contains(**l))
        .map(|l| {
            format!(
                "{anzeige}: harter Lint {l} steht im Crate-Kopf nicht unbedingt auf forbid \
                 (#![forbid(..)] am Dateianfang, nicht hinter cfg_attr)"
            )
        })
        .collect()
}

/// Importe in reinen Crates: kein `std` als Ganzes, keine mehrdeutigen Aliasse, kein Glob aus
/// `std`.
fn rein_importe(krate: &str, anzeige: &str, importe: &[rust::Import]) -> Vec<String> {
    let mut fehler = Vec::new();
    for imp in importe.iter().filter(|i| !i.glob && i.pfad == ["std"]) {
        fehler.push(format!(
            "{anzeige}: std als Ganzes eingebunden als {} im reinen Crate {krate} \
             (Weiterreichung von std, K7-02)",
            imp.alias.as_deref().unwrap_or("_")
        ));
    }
    for a in rust::mehrdeutige_aliasse(importe) {
        fehler.push(format!(
            "{anzeige}: mehrdeutiger Alias {a} im reinen Crate {krate} (K7-01)"
        ));
    }
    for imp in importe.iter().filter(|i| i.glob) {
        if imp.pfad.first().is_some_and(|s| s == "std") && imp.pfad.len() == 1 {
            fehler.push(format!(
                "{anzeige}: Glob-Import aus std im reinen Crate {krate}"
            ));
        }
    }

    fehler
}

/// Lokales Lauschen. Die Adresse muss sich aus dem Quelltext allein als 127.0.0.1 belegen
/// lassen, ohne dass ein Name des Crates sie umlenken kann:
/// - Jedes Wort `bind` ist ein direkter Aufruf `bind(`: kein Typparameter (`bind::<…>`), kein
///   Funktionswert, kein Umweg.
/// - Sein einziges Argument ist genau `(::std::net::Ipv4Addr::LOCALHOST, PORT)` oder
///   `::std::net::SocketAddrV4::new(::std::net::Ipv4Addr::LOCALHOST, PORT)`. Der volle Pfad mit
///   `::` vorn meint immer die Standardbibliothek; ein Alias, ein eigener Typ, ein Glob-Import
///   oder ein Modul namens `std` kann ihn nicht ersetzen. Nach der Adresse folgt nur der Port,
///   danach schliesst der Aufruf: Kein Methodenaufruf veraendert die Adresse.
/// - Kein `extern crate`: So heisst nichts anderes `std`. Abhaengigkeiten sind festgeschrieben.
/// - Kein Wort aus `LOKAL_VERBOTEN`.
fn pruefe_lokal(anzeige: &str, t: &[Token]) -> Vec<String> {
    let mut fehler = Vec::new();
    let mut gemeldet = BTreeSet::new();
    for (i, tok) in t.iter().enumerate() {
        let Token::Wort(w) = tok else {
            continue;
        };
        if LOKAL_VERBOTEN.contains(&w.as_str()) && gemeldet.insert(w.clone()) {
            fehler.push(format!(
                "{anzeige}: {w} im nur lokalen Crate: kein Weg hinaus, keine Namensauflösung"
            ));
        }
        if w == "extern"
            && t.get(i.saturating_add(1))
                .is_some_and(|x| x.ist_wort("crate"))
        {
            fehler.push(format!(
                "{anzeige}: extern crate im nur lokalen Crate (könnte std umbenennen)"
            ));
        }
        if w == "bind" && !bind_lokal(t, i) {
            fehler.push(format!(
                "{anzeige}: bind nicht als direkter Aufruf mit \
                 (::std::net::Ipv4Addr::LOCALHOST, PORT) (nur 127.0.0.1)"
            ));
        }
    }
    fehler
}

/// Stelle der Klammer, die die Klammer an Stelle `auf` schliesst.
fn schliessende(t: &[Token], auf: usize) -> Option<usize> {
    let mut tiefe = 0_usize;
    for (j, x) in t.iter().enumerate().skip(auf) {
        if x.ist("(") || x.ist("[") || x.ist("{") {
            tiefe = tiefe.checked_add(1)?;
        } else if x.ist(")") || x.ist("]") || x.ist("}") {
            tiefe = tiefe.checked_sub(1)?;
            if tiefe == 0 {
                return x.ist(")").then_some(j);
            }
        }
    }
    None
}

/// Folgt ab Stelle `i` genau die Wortfolge `muster` (`::` als Zeichen)? Gibt die Stelle danach.
fn folge(t: &[Token], i: usize, muster: &[&str]) -> Option<usize> {
    let mut j = i;
    for m in muster {
        let x = t.get(j)?;
        let passt = if *m == "::" || *m == "(" || *m == "," {
            x.ist(m)
        } else {
            x.ist_wort(m)
        };
        if !passt {
            return None;
        }
        j = j.checked_add(1)?;
    }
    Some(j)
}

const LOKALE_ADRESSE: [&str; 9] = [
    "::",
    "std",
    "::",
    "net",
    "::",
    "Ipv4Addr",
    "::",
    "LOCALHOST",
    ",",
];
const SOCKADDR_NEU: [&str; 9] = [
    "::",
    "std",
    "::",
    "net",
    "::",
    "SocketAddrV4",
    "::",
    "new",
    "(",
];

/// Ist das Wort `bind` an Stelle `i` ein direkter Aufruf, dessen einziges Argument die lokale
/// Adresse mit Port ist?
fn bind_lokal(t: &[Token], i: usize) -> bool {
    let Some(auf) = i.checked_add(1) else {
        return false;
    };
    if !t.get(auf).is_some_and(|x| x.ist("(")) {
        return false;
    }
    let Some(zu) = schliessende(t, auf) else {
        return false;
    };
    let Some(start) = auf.checked_add(1) else {
        return false;
    };
    // Die innere Klammer (Tupel oder `new(`) muss genau vor der Klammer des Aufrufs schliessen.
    let innen = if t.get(start).is_some_and(|x| x.ist("(")) {
        Some(start)
    } else {
        folge(t, start, &SOCKADDR_NEU).and_then(|j| j.checked_sub(1))
    };
    let Some(innen) = innen else {
        return false;
    };
    let Some(nach_innen) = innen.checked_add(1) else {
        return false;
    };
    folge(t, nach_innen, &LOKALE_ADRESSE).is_some()
        && schliessende(t, innen).and_then(|j| j.checked_add(1)) == Some(zu)
}

const OLLAMA_START: &str = "depot_berater/src/lokal/prozess.rs";
/// Einziger Ort, der GPUSchlopf startet und bei fehlender EXE einmal mit Cargo baut.
const GPU_START: &str = "depot_dienst/src/lokale_ki/gpustart.rs";

const START_MODULE: &[&str] = &[
    OLLAMA_START,
    GPU_START,
    "depot_kodex/src/git.rs",
    "depot_kodex/src/main.rs",
    "depot_kodex/src/testlauf.rs",
    "depot_kodex/src/testumgebung.rs",
    "depot_lauf/src/abbild.rs",
    "depot_lauf/src/export.rs",
    "depot_lauf/src/main.rs",
    PAPIER_START,
    "depot_lauf/src/update/update_dialog.rs",
    "depot_dienst/src/lib.rs",
    "depot_dienst/src/werkbank.rs",
    "depot_dienst/src/waechter.rs",
    "depot_dienst/src/rueckfall.rs",
    "depot_dienst/src/programmstand.rs",
    "depot_dienst/src/papierdialog.rs",
    "depot_dienst/src/hinweis.rs",
    "depot_dienst/src/bin/depot_waechter.rs",
];

const DYNAMISCHE_STARTS: [(&str, usize, &str); 9] = [
    (
        OLLAMA_START,
        1,
        "geprüftes Ollama oder fest benanntes Windows-Werkzeug",
    ),
    (
        GPU_START,
        1,
        "gpuschlopf.exe im eingestellten GPUSchlopf-Ordner",
    ),
    (
        "depot_kodex/src/testlauf.rs",
        1,
        "von Cargo gemeldetes Testprogramm unter dem Prüf-Bauordner",
    ),
    (
        "depot_lauf/src/update/update_dialog.rs",
        1,
        "PowerShell unter SystemRoot",
    ),
    (
        PAPIER_START,
        1,
        "geprüfte Auftragsstelle für die Papierprobe",
    ),
    (
        "depot_dienst/src/papierdialog.rs",
        1,
        "PowerShell unter SystemRoot",
    ),
    (
        "depot_dienst/src/hinweis.rs",
        1,
        "PowerShell unter SystemRoot",
    ),
    (
        "depot_dienst/src/programmstand.rs",
        1,
        "geprüfter Programmstand",
    ),
    (
        "depot_dienst/src/bin/depot_waechter.rs",
        1,
        "geprüfter Programmstand",
    ),
];

fn ohne_testmodule(t: &[Token]) -> Vec<Token> {
    let mut produktiv = Vec::new();
    let mut i = 0usize;
    while let Some(tok) = t.get(i) {
        if tok.ist("#")
            && t.get(i.saturating_add(1)).is_some_and(|x| x.ist("["))
            && let Some(ende) = folge(t, i.saturating_add(2), &["cfg", "(", "test"])
            && t.get(ende).is_some_and(|x| x.ist(")"))
            && t.get(ende.saturating_add(1)).is_some_and(|x| x.ist("]"))
            && let Some(anfang) = t.get(ende.saturating_add(2)..).and_then(|rest| {
                rest.iter()
                    .take_while(|x| !x.ist(";"))
                    .position(|x| x.ist("{"))
            })
        {
            let block = ende.saturating_add(2).saturating_add(anfang);
            let mut tiefe = 0usize;
            for (index, token) in t.iter().enumerate().skip(block) {
                if token.ist("{") {
                    tiefe = tiefe.saturating_add(1);
                } else if token.ist("}") {
                    tiefe = tiefe.saturating_sub(1);
                    if tiefe == 0 {
                        i = index.saturating_add(1);
                        break;
                    }
                }
            }
            if i > block {
                continue;
            }
        }
        produktiv.push(tok.clone());
        i = i.saturating_add(1);
    }
    produktiv
}

fn pruefe_starts(anzeige: &str, t: &[Token]) -> Vec<String> {
    let pfad = anzeige.strip_prefix("crates/").unwrap_or(anzeige);
    let t = ohne_testmodule(t);
    let importe = rust::importe(&t).unwrap_or_default();
    let prozess = |pfad: &[String]| rust::enthaelt(pfad, &["std", "process", "Command"]);
    let befehle: BTreeSet<_> = importe
        .iter()
        .filter(|i| prozess(&i.pfad))
        .filter_map(|i| i.alias.as_deref())
        .chain(std::iter::once("Command"))
        .collect();
    let mut fund = importe.iter().any(|i| prozess(&i.pfad))
        || rust::pfade(&t, &importe).iter().any(|p| prozess(p));
    let mut starts = 0usize;
    let mut dynamisch = 0usize;
    for (i, tok) in t.iter().enumerate() {
        let Token::Wort(name) = tok else { continue };
        if !befehle.contains(name.as_str()) {
            continue;
        }
        let Some(arg) = folge(&t, i, &[name, "::", "new", "("]) else {
            continue;
        };
        fund = true;
        starts = starts.saturating_add(1);
        let literal = t.get(arg) == Some(&Token::Textliteral)
            && t.get(arg.saturating_add(1))
                .is_some_and(|x| x.ist(")") || x.ist(","));
        if !literal {
            dynamisch = dynamisch.saturating_add(1);
        }
    }
    if fund && !START_MODULE.contains(&pfad) {
        return vec![format!(
            "{anzeige}: Programmstart außerhalb der erlaubten Module"
        )];
    }
    if pfad == PAPIER_START && starts != 1 {
        return vec![format!(
            "{anzeige}: {starts} Programmstarts, erlaubt ist genau der Start der Auftragsstelle"
        )];
    }
    if pfad == GPU_START && starts > 2 {
        return vec![format!(
            "{anzeige}: {starts} Programmstarts, erlaubt sind GPUSchlopf und der Bau mit Cargo"
        )];
    }
    let erlaubt = DYNAMISCHE_STARTS
        .iter()
        .find(|(name, _, _)| *name == pfad)
        .map_or(0, |(_, n, _)| *n);
    if dynamisch != erlaubt {
        return vec![format!(
            "{anzeige}: {dynamisch} dynamische Programmstarts, erlaubt: {erlaubt}"
        )];
    }
    Vec::new()
}

/// C2 erlaubt aus dem Sammler nur die benannten Blätter, auch nach Auflösen von Rust-Aliasen.
fn papier_sammler_pfad(pfad: &[String]) -> bool {
    let teile: Vec<_> = pfad.iter().map(String::as_str).collect();
    matches!(
        teile.as_slice(),
        ["depot_sammler", "jetzt"]
            | ["depot_sammler", "ibkr", "leerstand"]
            | ["depot_sammler", "ibkr", "kursprobe", "pruefe_kontrakt"]
            | [
                "depot_sammler",
                "ibkr",
                "pilotstand",
                "exakt_papierkonto" | "lies_auftrag" | "lies_auftrag_im_wiederanlauf"
            ]
    )
}

/// Der Scanner zählt den Client-Aufbau, während der Produktcode Adresse und Konto bindet.
fn papier_ibapi_pfad(pfad: &[String], versand: bool) -> bool {
    let teile: Vec<_> = pfad.iter().map(String::as_str).collect();
    match teile.as_slice() {
        ["ibapi", "Client", "builder"] => versand,
        [
            "ibapi",
            "Client" | "NOTICE_STREAM_LAG_CODE" | "TRANSPORT_RECONNECT_CODE",
        ]
        | ["ibapi", "client", "blocking"]
        | [
            "ibapi",
            "client",
            "blocking",
            "NoticeStream" | "Subscription",
        ]
        | [
            "ibapi",
            "contracts" | "market_data" | "orders" | "subscriptions",
            ..,
        ] => true,
        _ => false,
    }
}

/// Prueft eine Quelldatei. `produktiv` heisst: liegt unter `src/`.
pub fn pruefe_datei(krate: &str, produktiv: bool, anzeige: &str, text: &str) -> Vec<String> {
    let mut fehler = Vec::new();
    let t = match lexer::zerlege(text) {
        Ok(t) => t,
        Err(e) => return vec![format!("{anzeige}: nicht lesbar: {e}")],
    };
    for a in rust::lint_attribute(&t) {
        if matches!(a.ebene.as_str(), "allow" | "expect") && !a.grund {
            fehler.push(format!(
                "{anzeige}: Lint-Ausnahme ohne Grund: {}({})",
                a.ebene,
                a.lints.join(", ")
            ));
        }
        if produktiv && HERAB.contains(&a.ebene.as_str()) {
            for l in &a.lints {
                if HARTE_LINTS.contains(&l.as_str()) || GRUPPEN.contains(&l.as_str()) || l == "?" {
                    fehler.push(format!(
                        "{anzeige}: harter Lint {l} ausgesetzt ({}{})",
                        a.ebene,
                        if a.bedingt { " hinter cfg_attr" } else { "" }
                    ));
                }
            }
        }
    }
    // Beide Wege binden Code ein, der nicht im Quellbaum unter seinem eigenen Namen liegt.
    // Ohne sie kompiliert Cargo nur die Target-Wurzeln und Module in Standardlage, und die
    // liegen alle als .rs-Dateien im Quellbaum (K7-03).
    for (i, tok) in t.iter().enumerate() {
        if tok.ist_wort("include") && t.get(i.saturating_add(1)).is_some_and(|x| x.ist("!")) {
            fehler.push(format!(
                "{anzeige}: include! bindet Code ausserhalb des Quellscans ein"
            ));
        }
    }
    if rust::attributnamen(&t).iter().any(|n| n == "path") {
        fehler.push(format!(
            "{anzeige}: #[path] bindet Module ausserhalb der Standardlage ein und ist verboten"
        ));
    }
    if !produktiv {
        return fehler;
    }
    let importe = match rust::importe(&t) {
        Ok(i) => i,
        Err(e) => {
            fehler.push(format!("{anzeige}: nicht lesbar: {e}"));
            return fehler;
        }
    };
    fehler.extend(pruefe_starts(anzeige, &t));
    fehler.extend(pruefe_pfade(krate, anzeige, &t, &importe));
    fehler
}

fn pruefe_pfade(krate: &str, anzeige: &str, t: &[Token], importe: &[rust::Import]) -> Vec<String> {
    let mut fehler = Vec::new();
    let mut pfade: Vec<Vec<String>> = importe.iter().map(|i| i.pfad.clone()).collect();
    pfade.extend(rust::pfade(t, importe));
    let rein = REIN.contains(&krate);
    let auftragsstelle = krate == AUFTRAGS_CRATE;
    let versand = anzeige.strip_prefix("crates/").unwrap_or(anzeige) == PAPIER_VERSAND;
    if rein {
        fehler.extend(rein_importe(krate, anzeige, importe));
    }
    if auftragsstelle
        && importe.iter().any(|i| {
            i.glob
                && (rust::beginnt_mit(&i.pfad, &["ibapi"])
                    || rust::beginnt_mit(&i.pfad, &["depot_sammler"]))
        })
    {
        fehler.push(format!("{anzeige}: Glob-Import öffnet den IBKR-Papierpfad"));
    }
    let mut gemeldet = BTreeSet::new();
    let mut papier_clients = 0usize;
    for p in &pfade {
        if rein {
            for u in UNREIN {
                if rust::enthaelt(p, u) && gemeldet.insert(u.join("::")) {
                    fehler.push(format!(
                        "{anzeige}: {} im reinen Crate {krate} ({})",
                        u.join("::"),
                        p.join("::")
                    ));
                }
            }
        }
        if !NETZ_ERLAUBT.contains(&krate) {
            let lokal = NETZ_LOKAL.contains(&krate);
            let ibapi = rust::beginnt_mit(p, &["ibapi"]);
            if auftragsstelle && ibapi && papier_ibapi_pfad(p, versand) {
                if rust::beginnt_mit(p, &["ibapi", "Client", "builder"]) {
                    papier_clients = papier_clients.saturating_add(1);
                }
                continue;
            }
            let sammler = auftragsstelle && rust::beginnt_mit(p, &["depot_sammler"]);
            let echtleser = anzeige.strip_prefix("crates/").unwrap_or(anzeige)
                == "depot_auftrag/src/echtbroker.rs"
                && matches!(
                    p.iter().map(String::as_str).collect::<Vec<_>>().as_slice(),
                    [
                        "depot_sammler",
                        "ibkr",
                        "echtabgleich",
                        "handelssaldo" | "orderstand" | "eunl_kontrakt"
                    ]
                );
            let netz = (!lokal && rust::enthaelt(p, &["std", "net"]))
                || p.first().is_some_and(|s| NETZ_CRATES.contains(&s.as_str()))
                || (auftragsstelle && rust::enthaelt(p, &["std", "os", "unix", "net"]))
                || (sammler && !papier_sammler_pfad(p) && !echtleser);
            if netz && gemeldet.insert(format!("netz {}", p.join("::"))) {
                fehler.push(format!(
                    "{anzeige}: Netzzugang {} ohne Erlaubnis",
                    p.join("::")
                ));
            }
        }
    }
    if papier_clients > 1 {
        fehler.push(format!(
            "{anzeige}: {papier_clients} IBKR-Client-Aufbauten, erlaubt ist höchstens einer"
        ));
    }
    if NETZ_LOKAL.contains(&krate) {
        fehler.extend(pruefe_lokal(anzeige, t));
    } else if !NETZ_ERLAUBT.contains(&krate) {
        for tok in t {
            if let Token::Wort(w) = tok
                && NETZ_TYPEN.contains(&w.as_str())
                && gemeldet.insert(format!("typ {w}"))
            {
                fehler.push(format!("{anzeige}: Netzzugang {w} ohne Erlaubnis"));
            }
        }
    }
    fehler
}

/// Der feste Asset-Ordner enthält nur JavaScript und CSS, die als Text eingebunden werden.
fn pruefe_dienst_assets(dir: &Path, fehler: &mut Vec<String>) {
    if !optionaler_ordner(dir, fehler) {
        return;
    }
    for p in eintraege(dir, fehler) {
        match fs::symlink_metadata(&p) {
            Ok(m)
                if m.is_file()
                    && p.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| matches!(name, "app.js" | "stil.css")) => {}
            Ok(_) => fehler.push(format!(
                "{}: erwartet wird eine reguläre Oberflächendatei (app.js oder stil.css)",
                p.display()
            )),
            Err(e) => fehler.push(format!("{}: nicht lesbar: {e}", p.display())),
        }
    }
}

fn papier_netz_abhaengigkeit(name: &str, eintrag: &Wert) -> bool {
    let Some(tabelle) = eintrag.tabelle() else {
        return false;
    };
    match name {
        "depot_sammler" => {
            tabelle.len() == 1
                && eintrag.feld("path").and_then(Wert::text) == Some("../depot_sammler")
        }
        "ibapi" => {
            tabelle.len() == 3
                && eintrag.feld("version").and_then(Wert::text) == Some("=5.3.0")
                && eintrag.feld("default-features") == Some(&Wert::Wahr(false))
                && matches!(
                    eintrag.feld("features"),
                    Some(Wert::Liste(liste)) if matches!(liste.as_slice(), [synch] if synch.text() == Some("sync"))
                )
        }
        _ => false,
    }
}

fn pruefe_netz_abhaengigkeiten(
    krate: &str,
    manifest: &Wert,
    workspace_deps: Option<&Wert>,
) -> Vec<String> {
    const ABSCHNITTE: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let mut fehler = Vec::new();
    let mut abschnitt = |abschnitt: Option<&Wert>, direkt: bool| {
        for (alias, eintrag) in abschnitt.and_then(Wert::tabelle).into_iter().flatten() {
            let aufgeloest = if eintrag.feld("workspace") == Some(&Wert::Wahr(true)) {
                workspace_deps
                    .and_then(|deps| deps.feld(alias))
                    .unwrap_or(eintrag)
            } else {
                eintrag
            };
            let name = aufgeloest
                .feld("package")
                .and_then(Wert::text)
                .unwrap_or(alias);
            if krate == AUFTRAGS_CRATE
                && direkt
                && alias == name
                && papier_netz_abhaengigkeit(name, eintrag)
            {
                continue;
            }
            let gesperrt = [alias.as_str(), name].iter().any(|name| {
                matches!(*name, "depot_sammler" | AUFTRAGS_CRATE)
                    || (!NETZ_ERLAUBT.contains(&krate)
                        && (NETZ_CRATES.contains(name)
                            || NETZ_ERLAUBT.contains(name)
                            || NETZ_LOKAL.contains(name)))
            });
            if gesperrt {
                fehler.push(format!(
                    "crates/{krate}: hängt von {name} ab: Netzzugang ohne Erlaubnis"
                ));
            }
        }
    };
    for name in ABSCHNITTE {
        abschnitt(manifest.feld(name), name == "dependencies");
    }
    if let Some(ziele) = manifest.feld("target").and_then(Wert::tabelle) {
        for ziel in ziele.values() {
            for name in ABSCHNITTE {
                abschnitt(ziel.feld(name), false);
            }
        }
    }
    fehler
}

fn pruefe_crate(
    wurzel: &Path,
    krate: &str,
    workspace_deps: Option<&Wert>,
    fehler: &mut Vec<String>,
) {
    let dir = manifest::crate_ordner(wurzel, krate);
    let m = match manifest::lies(&dir.join("Cargo.toml")) {
        Ok(m) => m,
        Err(e) => {
            fehler.push(e);
            return;
        }
    };
    fehler.extend(manifest::pruefe_crate(krate, &dir, &m));
    for p in eintraege(&dir, fehler) {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !matches!(name.as_str(), "Cargo.toml" | "src" | "tests") {
            fehler.push(format!(
                "crates/{krate}/{name}: unbekannter Eintrag im Crate (nur Cargo.toml, src/, tests/; \
                 Cargo baut sonst z. B. examples/ und benches/ ungeprüft)"
            ));
        }
    }
    fehler.extend(pruefe_netz_abhaengigkeiten(krate, &m, workspace_deps));
    if REIN.contains(&krate) {
        for name in manifest::abhaengigkeits_namen(&m) {
            if !REIN.contains(&name.as_str()) && !RUHIG.contains(&name.as_str()) {
                fehler.push(format!(
                    "crates/{krate}: reines Crate hängt von {name} ab (nur reine Crates und {})",
                    RUHIG.join(", ")
                ));
            }
        }
    }
    match manifest::produktiv_wurzeln(&dir, &m) {
        Ok(wurzeln) => {
            if wurzeln.is_empty() {
                fehler.push(format!("crates/{krate}: kein Produktiv-Target"));
            }
            for w in wurzeln {
                let anzeige = format!("crates/{krate}/{w}");
                match fs::read_to_string(dir.join(&w)) {
                    Ok(t) => fehler.extend(pruefe_kopf(&anzeige, &t)),
                    Err(e) => fehler.push(format!("{anzeige}: nicht lesbar: {e}")),
                }
            }
        }
        Err(e) => fehler.push(format!("crates/{krate}: {e}")),
    }
    for (unter, produktiv) in [("src", true), ("tests", false)] {
        let ordner = dir.join(unter);
        if !optionaler_ordner(&ordner, fehler) {
            if produktiv {
                fehler.push(format!("crates/{krate}/src fehlt"));
            }
            continue;
        }
        let mut dateien = Vec::new();
        let dienst_assets = (krate == "depot_dienst" && produktiv).then(|| ordner.join("assets"));
        rs_dateien(&ordner, dienst_assets.as_deref(), &mut dateien, fehler);
        for d in dateien {
            let anzeige = d
                .strip_prefix(wurzel)
                .unwrap_or(&d)
                .to_string_lossy()
                .replace('\\', "/");
            match fs::read_to_string(&d) {
                Ok(t) => fehler.extend(pruefe_datei(krate, produktiv, &anzeige, &t)),
                Err(e) => fehler.push(format!("{anzeige}: nicht lesbar: {e}")),
            }
        }
    }
}

pub fn pruefe(wurzel: &Path) -> Vec<String> {
    let mut fehler = Vec::new();
    let workspace = match manifest::lies(&wurzel.join("Cargo.toml")) {
        Ok(m) => {
            fehler.extend(manifest::pruefe_workspace(&m));
            Some(m)
        }
        Err(e) => {
            fehler.push(e);
            None
        }
    };
    let workspace_deps = workspace
        .as_ref()
        .and_then(|m| m.pfad(&["workspace", "dependencies"]));
    let crates_dir = wurzel.join("crates");
    for p in eintraege(&crates_dir, &mut fehler) {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        match fs::symlink_metadata(&p) {
            Err(e) => fehler.push(format!("crates/{name}: nicht lesbar: {e}")),
            Ok(m) if m.file_type().is_symlink() => {
                fehler.push(format!("crates/{name}: Link ist verboten (R24)"));
            }
            Ok(m) if m.is_dir() => pruefe_crate(wurzel, &name, workspace_deps, &mut fehler),
            Ok(_) => fehler.push(format!("crates/{name}: kein Crate-Ordner")),
        }
    }
    fehler
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regelwerk_bleibt_rein() {
        let p = "x.rs";
        assert!(!pruefe_datei("depot_regelwerk", true, p, "use std::time::SystemTime;").is_empty());
        assert!(!pruefe_datei("depot_kern", true, p, "use std::{env, fs as d};").is_empty());
        assert!(pruefe_datei("depot_ki", true, p, "use std::fs;").is_empty());
        assert!(
            pruefe_datei(
                "depot_kern",
                true,
                p,
                "// std::fs\nconst X: &str = \"std::env\";"
            )
            .is_empty()
        );
    }

    #[test]
    fn kein_netz_ohne_erlaubnis() {
        let p = "x.rs";
        assert!(!pruefe_datei("depot_ki", true, p, "use reqwest::Client;").is_empty());
        assert!(!pruefe_datei("depot_ki", true, p, "use std::{net::TcpStream as T};").is_empty());
    }

    #[test]
    fn netz_nur_im_sammler_und_berater() {
        let p = "x.rs";
        assert!(pruefe_datei("depot_sammler", true, p, "use ureq::Agent;").is_empty());
        assert!(pruefe_datei("depot_berater", true, p, "use ureq::Agent;").is_empty());
        assert!(!pruefe_datei("depot_sim", true, p, "use ureq::Agent;").is_empty());
        assert!(
            pruefe_datei("depot_sammler", true, p, "fn f(s: std::net::TcpStream) {}").is_empty()
        );
        assert!(!pruefe_datei("depot_journal", true, p, "use ureq::Agent;").is_empty());
        assert!(!pruefe_datei("depot_lauf", true, p, "fn f(s: TcpStream) {}").is_empty());
    }

    #[test]
    fn dienst_lauscht_nur_lokal() {
        let p = "x.rs";
        let gut = [
            "use std::net::TcpListener;\nfn f() { let l = TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 47410)); }",
            "fn f() { let l = std::net::TcpListener::bind(::std::net::SocketAddrV4::new(::std::net::Ipv4Addr::LOCALHOST, http::PORT)); }",
            "fn f() { let l = TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, port(1, 2))); }",
            "fn f(s: std::net::TcpStream) {}",
        ];
        for q in gut {
            assert!(pruefe_datei("depot_dienst", true, p, q).is_empty(), "{q}");
        }
        let schlecht = [
            // Maus' Gegenprobe zu #27: Typparameter vor der Klammer.
            "fn f() { std::net::TcpListener::bind::<&str>(\"0.0.0.0:47410\"); }",
            "fn f() { TcpListener::bind((::std::net::Ipv4Addr::UNSPECIFIED, 1)); }",
            "fn f() { TcpListener::bind(\"127.0.0.1:1\"); }",
            "fn f(a: SocketAddr) { TcpListener::bind(a); }",
            // Funktionswert statt Aufruf.
            "fn f() { let b = TcpListener::bind; b(\"0.0.0.0:1\"); }",
            "fn f() { [\"0.0.0.0:1\"].map(TcpListener::bind); }",
            // Namen, die das Crate umlenken koennte: ohne vollen Pfad, Alias, eigener Typ.
            "use std::net::Ipv4Addr;\nfn f() { TcpListener::bind((Ipv4Addr::LOCALHOST, 1)); }",
            "fn f() { TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 1)); }",
            "use std::net::Ipv6Addr as V;\nfn f() { TcpListener::bind((V::LOCALHOST, 1)); }",
            "struct Ipv4Addr; impl Ipv4Addr { const LOCALHOST: &str = \"0.0.0.0\"; }\nfn f() { TcpListener::bind((Ipv4Addr::LOCALHOST, 1)); }",
            "extern crate fremd as std;\nfn f() {}",
            // Etwas nach der Adresse oder nach dem Tupel.
            "fn f() { TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped(), 1)); }",
            "fn f() { TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 1).umlenken()); }",
            "fn f() { TcpListener::bind(::std::net::SocketAddrV4::new(::std::net::Ipv4Addr::LOCALHOST, 1).anders()); }",
            "fn f() { TcpListener::bind(((::std::net::Ipv4Addr::LOCALHOST, 1)).0); }",
            "fn f() { TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 1), x); }",
            "fn f() { TcpListener::bind(",
            "fn f() { TcpStream::connect((::std::net::Ipv4Addr::LOCALHOST, 1)); }",
            "fn f() { std::net::UdpSocket::bind((::std::net::Ipv4Addr::LOCALHOST, 1)); }",
            "fn f() { \"x:1\".to_socket_addrs(); }",
            "use ureq::Agent;",
        ];
        for q in schlecht {
            let f = pruefe_datei("depot_dienst", true, p, q);
            assert!(
                f.iter().any(|e| e.contains("bind")
                    || e.contains("extern crate")
                    || e.contains("nur lokalen")
                    || e.contains("Netz")),
                "{q}: {f:?}"
            );
        }
        // Andere Crates duerfen nicht einmal lokal lauschen.
        assert!(
            !pruefe_datei(
                "depot_lage",
                true,
                p,
                "fn f() { TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 1)); }"
            )
            .is_empty()
        );
    }

    #[test]
    fn lint_ausnahmen() {
        let p = "x.rs";
        assert!(!pruefe_datei("depot_ki", false, p, "#[allow(dead_code)] fn f() {}").is_empty());
        assert!(
            pruefe_datei(
                "depot_ki",
                false,
                p,
                "#[allow(dead_code, reason = \"x\")] fn f() {}"
            )
            .is_empty()
        );
        assert!(
            !pruefe_datei(
                "depot_ki",
                true,
                p,
                "#[allow(clippy::unwrap_used, reason = \"bequem\")] fn f() {}"
            )
            .is_empty()
        );
        assert!(
            !pruefe_datei(
                "depot_ki",
                true,
                p,
                "#[cfg_attr(test, expect(clippy::pedantic, reason = \"x\"))] fn f() {}"
            )
            .is_empty()
        );
        assert!(
            pruefe_datei(
                "depot_ki",
                false,
                p,
                "#[allow(clippy::panic, reason = \"Test\")] fn f() {}"
            )
            .is_empty()
        );
    }

    #[test]
    fn reexport_und_mehrdeutigkeit() {
        let p = "x.rs";
        assert!(
            !pruefe_datei(
                "depot_kern",
                true,
                p,
                "pub mod b { pub use std as platform; }"
            )
            .is_empty()
        );
        assert!(
            !pruefe_datei("depot_kern", true, p, "fn f() { crate::m::std::fs::x(); }").is_empty()
        );
        assert!(
            !pruefe_datei(
                "depot_kern",
                true,
                p,
                "fn a() { use core as b; } fn c() { use alloc as b; }"
            )
            .is_empty()
        );
        assert!(!pruefe_datei("depot_ki", false, p, "#[path = \"x.md\"] mod m;").is_empty());
        assert!(
            pruefe_datei(
                "depot_kern",
                true,
                p,
                "use core::mem; fn f() { mem::size_of::<u8>(); }"
            )
            .is_empty()
        );
    }

    #[test]
    fn kopf_verlangt_forbid() {
        let voll = format!(
            "//! Doku\n#![forbid({})]\nfn main() {{}}\n",
            HARTE_LINTS.join(", ")
        );
        assert!(pruefe_kopf("m.rs", &voll).is_empty());
        assert_eq!(pruefe_kopf("m.rs", "fn main() {}").len(), HARTE_LINTS.len());
        let bedingt = format!(
            "#![cfg_attr(not(test), forbid({}))]",
            HARTE_LINTS.join(", ")
        );
        assert!(!pruefe_kopf("m.rs", &bedingt).is_empty());
        let spaet = format!(
            "fn f() {{}}\nmod m {{ #![forbid({})] }}",
            HARTE_LINTS.join(", ")
        );
        assert!(!pruefe_kopf("m.rs", &spaet).is_empty());
    }
}

#[cfg(test)]
mod start_tests {
    fn pruefe_starts(pfad: &str, text: &str) -> Vec<String> {
        super::pruefe_starts(pfad, &crate::lexer::zerlege(text).unwrap_or_default())
    }

    #[test]
    fn alias_import() {
        assert!(
            !pruefe_starts(
                "depot_sim/src/lauf.rs",
                "use std::process::{Command as Befehl};"
            )
            .is_empty()
        );
    }

    #[test]
    fn hilfsfunktion() {
        assert!(
            !pruefe_starts(
                "depot_lage/src/lib.rs",
                "fn starte(p: &str) { Command::new(p); }"
            )
            .is_empty()
        );
    }

    #[test]
    fn dynamisch_aus_liste() {
        assert!(
            pruefe_starts(
                "depot_dienst/src/hinweis.rs",
                "Command::new(pfad); Command::new(\"git\");"
            )
            .is_empty()
        );
    }

    #[test]
    fn dynamisch_frei() {
        assert!(!pruefe_starts("depot_dienst/src/lib.rs", "Command::new(eingabe);").is_empty());
    }

    #[test]
    fn s4_zweiter_dynamischer_start() {
        assert!(
            !pruefe_starts(
                "depot_dienst/src/hinweis.rs",
                "Command::new(pfad); Command::new(pfad);"
            )
            .is_empty()
        );
    }

    #[test]
    fn gpuschlopf_start_und_bau() {
        let start = "Command::new(exe); Command::new(\"cargo\");";
        assert!(pruefe_starts(super::GPU_START, start).is_empty());
        assert!(pruefe_starts(super::GPU_START, "Command::new(exe);").is_empty());
        assert!(!pruefe_starts("depot_dienst/src/lokale_ki/gpuplatz.rs", start).is_empty());
        assert!(!pruefe_starts(super::GPU_START, "Command::new(exe); Command::new(exe);").is_empty());
        assert!(
            !pruefe_starts(
                super::GPU_START,
                &format!("{start}Command::new(\"git\");")
            )
            .is_empty()
        );
    }

    #[test]
    fn auftragsstelle_hat_genau_einen_eigenen_start() {
        let start = "Command::new(gepruefter_pfad);";
        assert!(pruefe_starts(super::PAPIER_START, start).is_empty());
        assert!(!pruefe_starts("depot_lauf/src/main.rs", start).is_empty());
        assert!(!pruefe_starts(super::PAPIER_START, &format!("{start}{start}")).is_empty());
        assert!(
            !pruefe_starts(
                super::PAPIER_START,
                &format!("{start}Command::new(\"anderes-programm\");")
            )
            .is_empty()
        );
    }
}

#[cfg(test)]
mod papier_netz_tests {
    use super::*;
    use crate::toml;

    #[test]
    fn sammler_abhaengigkeit_nur_fuer_die_auftragsstelle_und_ohne_alias() -> Result<(), String> {
        let sammler =
            toml::lies("[dependencies]\ndepot_sammler = { path = \"../depot_sammler\" }")?;
        assert!(pruefe_netz_abhaengigkeiten(AUFTRAGS_CRATE, &sammler, None).is_empty());
        for anderes_crate in ["depot_lauf", "depot_berater"] {
            assert!(!pruefe_netz_abhaengigkeiten(anderes_crate, &sammler, None).is_empty());
        }
        let umbenannt = toml::lies(
            "[dependencies]\nabruf = { package = \"depot_sammler\", path = \"../depot_sammler\" }",
        )?;
        assert!(!pruefe_netz_abhaengigkeiten(AUFTRAGS_CRATE, &umbenannt, None).is_empty());
        let geerbt =
            toml::lies("[target.'cfg(windows)'.dependencies]\nabruf = { workspace = true }")?;
        let workspace =
            toml::lies("abruf = { package = \"depot_sammler\", path = \"../depot_sammler\" }")?;
        assert!(!pruefe_netz_abhaengigkeiten(AUFTRAGS_CRATE, &geerbt, Some(&workspace)).is_empty());
        Ok(())
    }

    #[test]
    fn fremde_netz_abhaengigkeiten_sind_weiterhin_gesperrt() -> Result<(), String> {
        let passend = toml::lies(
            "[dependencies]\nibapi = { version = \"=5.3.0\", default-features = false, features = [\"sync\"] }",
        )?;
        assert!(pruefe_netz_abhaengigkeiten(AUFTRAGS_CRATE, &passend, None).is_empty());
        for manifest in [
            "[dependencies]\nibapi = \"5.3.0\"",
            "[dependencies]\nabruf = { package = \"ibapi\", version = \"=5.3.0\", default-features = false, features = [\"sync\"] }",
            "[dependencies]\nureq = { workspace = true }",
            "[dependencies]\nabruf = { package = \"reqwest\", version = \"0.12\" }",
        ] {
            let manifest = toml::lies(manifest)?;
            assert!(!pruefe_netz_abhaengigkeiten(AUFTRAGS_CRATE, &manifest, None).is_empty());
        }
        Ok(())
    }

    #[test]
    fn echtbroker_nur_drei_lesewege_und_kein_client_aufbau() {
        let adapter = "depot_auftrag/src/echtbroker.rs";
        for name in ["handelssaldo", "orderstand", "eunl_kontrakt"] {
            let code = format!("use depot_sammler::ibkr::echtabgleich::{name};");
            assert!(pruefe_datei(AUFTRAGS_CRATE, true, adapter, &code).is_empty());
            assert!(!pruefe_datei(AUFTRAGS_CRATE, true, PAPIER_VERSAND, &code).is_empty());
        }
        for code in [
            "use depot_sammler::ibkr::echtabgleich::*;",
            "use depot_sammler::ibkr::echtabgleich::senden as lesen;",
            "use ibapi::Client; fn f(){ Client::builder(); }",
        ] {
            assert!(!pruefe_datei(AUFTRAGS_CRATE, true, adapter, code).is_empty());
        }
    }

    #[test]
    fn direkte_und_alternative_netzwege_in_der_auftragsstelle_sind_gesperrt() {
        let leseweg = "depot_auftrag/src/abruf.rs";
        assert!(
            pruefe_datei(
                AUFTRAGS_CRATE,
                true,
                leseweg,
                "use depot_sammler::ibkr::pilotstand::lies_auftrag;"
            )
            .is_empty()
        );
        for code in [
            "use std::net::TcpStream as Draht;",
            "use std::os::unix::net::UnixStream as Draht;",
            "use depot_sammler::netz as Quelle;",
            "use depot_sammler::ibkr::pilotstand::*;",
            "use ibapi::Client as Broker; fn f() { Broker::builder(); }",
            "use ibapi::client::blocking::Client;",
        ] {
            assert!(
                !pruefe_datei(AUFTRAGS_CRATE, true, leseweg, code).is_empty(),
                "{code}"
            );
        }
        let client = "use ibapi::Client; fn f() { Client::builder(); }";
        assert!(pruefe_datei(AUFTRAGS_CRATE, true, PAPIER_VERSAND, client).is_empty());
        let doppelt = "use ibapi::Client; fn f() { Client::builder(); Client::builder(); }";
        assert!(!pruefe_datei(AUFTRAGS_CRATE, true, PAPIER_VERSAND, doppelt).is_empty());
        let direkt = "use ibapi::Client; fn f() { Client::connect(Adresse, Kennung); }";
        assert!(!pruefe_datei(AUFTRAGS_CRATE, true, PAPIER_VERSAND, direkt).is_empty());
    }
}
