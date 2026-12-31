//! Baut die von Cargo ausgewählten Testprogramme und führt sie mit begrenzter Parallelität aus.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use depot_kern::json::{self, Json};

use crate::testumgebung::Testumgebung;

const TESTS: &[&str] = &["test", "--workspace", "--no-fail-fast"];

/// Ein Teil der Testfälle für einen von mehreren parallelen Prüfrechnern.
/// Jeder Teil listet alle Fälle selbst und führt genau seine Auswahl aus. Ein
/// Sammeljob zählt anhand der Teilberichte nach, dass jeder Fall genau einmal lief.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Teil {
    pub(super) nummer: usize,
    pub(super) von: usize,
}

pub(super) const TEIL: &str = "DEPOT_KODEX_TEIL";
const TEILBERICHT: &str = "DEPOT_KODEX_TEILBERICHT";

impl Teil {
    /// Ohne Variable läuft alles wie bisher in einem Durchgang.
    pub(super) fn aus_umgebung() -> Result<Option<Self>, String> {
        std::env::var(TEIL).ok().map(|t| Self::lies(&t)).transpose()
    }

    fn lies(text: &str) -> Result<Self, String> {
        let fehler = || format!("{TEIL} muss die Form i/n mit 1 ≤ i ≤ n ≤ 16 haben: {text:?}");
        let (nummer, von) = text.split_once('/').ok_or_else(fehler)?;
        let nummer: usize = nummer.parse().map_err(|_| fehler())?;
        let von: usize = von.parse().map_err(|_| fehler())?;
        if nummer == 0 || nummer > von || von > 16 {
            return Err(fehler());
        }
        Ok(Self { nummer, von })
    }

    pub(super) fn erster(self) -> bool {
        self.nummer == 1
    }

    /// Fester Versatz je Programm, damit einzelne lange Fälle nicht alle im ersten Teil landen.
    fn gehoert(self, programm: &str, index: usize) -> bool {
        let abdruck = depot_kern::abdruck::sha256_hex(programm.as_bytes());
        let versatz = abdruck
            .get(..8)
            .and_then(|h| usize::from_str_radix(h, 16).ok())
            .unwrap_or(0);
        // Teil::lies garantiert von ≥ 1, die Reste sind also kleiner als von.
        let platz = index
            .checked_rem(self.von)
            .zip(versatz.checked_rem(self.von))
            .and_then(|(a, b)| a.checked_add(b))
            .and_then(|summe| summe.checked_rem(self.von));
        platz.is_some() && platz == self.nummer.checked_sub(1)
    }
}

/// Die vollständige Testliste eines Programms und die Auswahl dieses Teils.
struct Teilliste {
    alle: Vec<String>,
    auswahl: Vec<String>,
}

fn teilliste(programm: &str, liste: &str, teil: Option<Teil>) -> Teilliste {
    let mut alle: Vec<String> = liste
        .lines()
        .filter_map(|z| {
            z.strip_suffix(": test")
                .or_else(|| z.strip_suffix(": benchmark"))
        })
        .map(str::to_owned)
        .collect();
    alle.sort();
    let auswahl = alle
        .iter()
        .enumerate()
        .filter(|(i, _)| teil.is_none_or(|t| t.gehoert(programm, *i)))
        .map(|(_, n)| n.clone())
        .collect();
    Teilliste { alle, auswahl }
}

fn listenabdruck(alle: &[String]) -> String {
    depot_kern::abdruck::sha256_hex(alle.join("\n").as_bytes())
}

/// Ein Block je Programm: Gesamtzahl, Abdruck der vollständigen Liste und die
/// in diesem Teil ausgeführten Fälle.
fn berichtsblock(programm: &str, liste: &Teilliste) -> String {
    let mut text = format!(
        "N\t{programm}\t{}\t{}\n",
        liste.alle.len(),
        listenabdruck(&liste.alle)
    );
    for fall in &liste.auswahl {
        let _ = writeln!(text, "A\t{programm}\t{fall}");
    }
    text
}

struct Testprogramm {
    binary: PathBuf,
    paket: PathBuf,
    name: String,
}

struct Testbau {
    programme: Vec<Testprogramm>,
    bibliotheken: BTreeSet<PathBuf>,
}

fn text<'a>(wert: &'a Json, feld: &str) -> Result<&'a str, String> {
    wert.feld(feld)
        .and_then(Json::text)
        .ok_or_else(|| format!("Cargo-Meldung ohne {feld}"))
}

fn testbau(ausgabe: &str, wurzel: &Path, ziel: &Path) -> Result<Testbau, String> {
    let mut programme = BTreeMap::new();
    let mut bibliotheken = BTreeSet::new();
    let mut fertig = false;
    for zeile in ausgabe.lines().filter(|z| z.starts_with('{')) {
        let wert = json::lies(zeile)?;
        match text(&wert, "reason")? {
            "compiler-artifact"
                if wert
                    .feld("profile")
                    .and_then(|p| p.feld("test"))
                    .and_then(Json::wahr)
                    == Some(true) =>
            {
                let binary = PathBuf::from(text(&wert, "executable")?);
                let manifest = Path::new(text(&wert, "manifest_path")?);
                let paket = manifest.parent().ok_or("Paketpfad fehlt")?;
                let testziel = wert.feld("target").ok_or("Testziel fehlt")?;
                let quellpfad = Path::new(text(testziel, "src_path")?);
                let name = quellpfad
                    .strip_prefix(wurzel)
                    .map_err(|_| "Testziel liegt außerhalb des Prüfstands")?
                    .to_str()
                    .ok_or("Testziel ist kein UTF-8")?
                    .replace('\\', "/");
                if !binary.is_absolute() || !paket.is_absolute() {
                    return Err("Cargo lieferte einen relativen Testpfad".into());
                }
                let echt = binary.canonicalize().map_err(|e| e.to_string())?;
                if !echt.starts_with(ziel) || !echt.is_file() {
                    return Err("Testprogramm liegt außerhalb des Prüf-Bauordners".into());
                }
                if !paket.starts_with(wurzel) {
                    return Err("Testpaket liegt außerhalb des Prüfstands".into());
                }
                programme.insert(
                    echt.clone(),
                    Testprogramm {
                        binary: echt,
                        paket: paket.to_owned(),
                        name,
                    },
                );
            }
            "build-script-executed" => {
                if let Some(pfade) = wert.feld("linked_paths").and_then(Json::liste) {
                    for pfad in pfade.iter().filter_map(Json::text) {
                        let pfad = pfad.split_once('=').map_or(pfad, |(_, pfad)| pfad);
                        bibliotheken.insert(PathBuf::from(pfad));
                    }
                }
            }
            "build-finished" => fertig = wert.feld("success").and_then(Json::wahr) == Some(true),
            _ => {}
        }
    }
    if !fertig || programme.is_empty() {
        return Err("Kein vollständiger Cargo-Testbau".into());
    }
    Ok(Testbau {
        programme: programme.into_values().collect(),
        bibliotheken,
    })
}

fn anzahl_ausgefuehrt(ausgabe: &str, gefiltert_erwartet: usize) -> Option<usize> {
    let mut zeilen = ausgabe
        .lines()
        .filter_map(|z| z.strip_prefix("test result: "));
    let zeile = zeilen.next()?;
    if zeilen.next().is_some() {
        return None;
    }
    let (_, zahlen) = zeile.split_once(". ")?;
    let mut teile = zahlen.split("; ");
    let bestanden: usize = teile.next()?.strip_suffix(" passed")?.parse().ok()?;
    let fehler: usize = teile.next()?.strip_suffix(" failed")?.parse().ok()?;
    let ignoriert: usize = teile.next()?.strip_suffix(" ignored")?.parse().ok()?;
    let gemessen: usize = teile.next()?.strip_suffix(" measured")?.parse().ok()?;
    let gefiltert: usize = teile.next()?.strip_suffix(" filtered out")?.parse().ok()?;
    (gefiltert == gefiltert_erwartet)
        .then_some(bestanden)?
        .checked_add(fehler)?
        .checked_add(ignoriert)?
        .checked_add(gemessen)
}

fn code(ausgabe: &Output) -> i32 {
    ausgabe.status.code().unwrap_or(-1)
}

fn bericht(name: &str, start: Instant, ausgabe: &str, code: i32) {
    println!(
        "[Kodex] Testprogramm {name} · Beginn\n{ausgabe}\n[Kodex] Testprogramm {name} · Exit {code} · {} ms",
        start.elapsed().as_millis()
    );
}

fn pfadvariable() -> &'static str {
    if cfg!(windows) {
        "PATH"
    } else if cfg!(target_os = "macos") {
        "DYLD_FALLBACK_LIBRARY_PATH"
    } else {
        "LD_LIBRARY_PATH"
    }
}

fn bibliothekspfad(bau: &Testbau, bauordner: &Path) -> Result<OsString, String> {
    let sysroot = Command::new("rustc")
        .args(["--print", "target-libdir"])
        .output()
        .map_err(|e| e.to_string())?;
    if !sysroot.status.success() {
        return Err("Rust-Bibliothekspfad fehlt".into());
    }
    let sysroot = String::from_utf8(sysroot.stdout).map_err(|e| e.to_string())?;
    let mut pfade = BTreeSet::new();
    pfade.extend(
        bau.bibliotheken
            .iter()
            .filter(|p| p.starts_with(bauordner))
            .cloned(),
    );
    for programm in &bau.programme {
        if let Some(deps) = programm.binary.parent() {
            pfade.insert(deps.to_owned());
            if let Some(profil) = deps.parent() {
                pfade.insert(profil.to_owned());
            }
        }
    }
    pfade.insert(PathBuf::from(sysroot.trim()));
    let vorhanden = std::env::var_os(pfadvariable()).unwrap_or_default();
    std::env::join_paths(pfade.into_iter().chain(std::env::split_paths(&vorhanden)))
        .map_err(|e| e.to_string())
}

fn test_befehl(
    programm: &Testprogramm,
    umgebung: &Testumgebung,
    bibliotheken: &OsStr,
    threads: usize,
) -> Command {
    let mut befehl = Command::new(&programm.binary);
    befehl
        .current_dir(&programm.paket)
        .env("CARGO_MANIFEST_DIR", &programm.paket)
        .env(pfadvariable(), bibliotheken)
        .env("RUST_TEST_THREADS", threads.to_string());
    umgebung.anwenden(&mut befehl);
    befehl
}

fn fuehre_aus(
    programm: &Testprogramm,
    bibliotheken: &OsStr,
    threads: usize,
    teil: Option<Teil>,
) -> (bool, u128, String) {
    let start = Instant::now();
    let mut block = String::new();
    let ergebnis = (|| {
        let umgebung = Testumgebung::neu()?;
        let mut befehl = test_befehl(programm, &umgebung, bibliotheken, threads);
        let liste = befehl
            .args(["--list", "--format", "terse"])
            .output()
            .map_err(|e| e.to_string())?;
        if !liste.status.success() {
            return Err(format!(
                "Testliste fehlgeschlagen:\n{}",
                String::from_utf8_lossy(&liste.stderr)
            ));
        }
        let liste = teilliste(
            &programm.name,
            &String::from_utf8_lossy(&liste.stdout),
            teil,
        );
        block = berichtsblock(&programm.name, &liste);
        let erwartet = liste.auswahl.len();
        if teil.is_some() && erwartet == 0 {
            return Ok((
                format!(
                    "[Kodex] Kein Fall in diesem Teil, {} in anderen.",
                    liste.alle.len()
                ),
                0,
            ));
        }
        let mut lauf = test_befehl(programm, &umgebung, bibliotheken, threads);
        if teil.is_some() {
            lauf.arg("--exact").args(&liste.auswahl);
        }
        let ausgabe = lauf.output().map_err(|e| e.to_string())?;
        let stdout = String::from_utf8_lossy(&ausgabe.stdout);
        let stderr = String::from_utf8_lossy(&ausgabe.stderr);
        let gezählt = anzahl_ausgefuehrt(&stdout, liste.alle.len().saturating_sub(erwartet));
        let exit = code(&ausgabe);
        let mut inhalt = format!("{stdout}{stderr}");
        if gezählt != Some(erwartet) {
            let _ = writeln!(
                inhalt,
                "\n[Kodex] Testanzahl stimmt nicht: Testliste {erwartet}, Ergebnis {gezählt:?}."
            );
        }
        Ok((
            inhalt,
            if exit == 0 && gezählt != Some(erwartet) {
                1
            } else {
                exit
            },
        ))
    })();
    let (ausgabe, exit) = ergebnis.unwrap_or_else(|e: String| (e, -1));
    bericht(&programm.name, start, &ausgabe, exit);
    (exit == 0, start.elapsed().as_millis(), block)
}

/// Die alte gemeinsame Datei kann beliebige Teilzeiten enthalten. Auch der
/// Volllauf beginnt deshalb mit einem neuen Namen.
fn dauerdatei(bauordner: &Path, teil: Option<Teil>) -> PathBuf {
    match teil {
        None => bauordner.join("kodex-testdauern-voll.txt"),
        Some(t) => bauordner.join(format!("kodex-testdauern-{}-von-{}.txt", t.nummer, t.von)),
    }
}

fn lies_dauern(text: &str) -> BTreeMap<String, u128> {
    text.lines()
        .filter_map(|z| z.split_once('\t'))
        .filter_map(|(ms, name)| Some((name.to_owned(), ms.parse().ok()?)))
        .collect()
}

fn schreibe_dauern(dauern: &BTreeMap<String, u128>) -> String {
    dauern.iter().fold(String::new(), |mut text, (name, ms)| {
        let _ = writeln!(text, "{ms}\t{name}");
        text
    })
}

/// Längste zuerst, damit kein langes Programm allein am Ende läuft. Unbekannte
/// Programme können lang sein und starten vorn, Integrationstests vor Unit-Tests.
/// Nur ohne eigenen Messwert bekommt die lange Compiler-Gegenprobe Vorrang.
/// Die Reihenfolge ändert nur den Zeitpunkt, jedes Programm läuft weiterhin.
fn ordne(programme: &mut [Testprogramm], dauern: &BTreeMap<String, u128>) {
    programme.sort_by_key(|p| {
        (
            dauern.contains_key(&p.name)
                || p.name != "crates/depot_kodex/tests/befunde_compiler.rs",
            std::cmp::Reverse(dauern.get(&p.name).copied().unwrap_or(u128::MAX)),
            !p.name.contains("/tests/"),
            p.name.clone(),
        )
    });
}

fn dokumentationstests() -> Result<bool, String> {
    let start = Instant::now();
    let mut cargo = Command::new("cargo");
    let umgebung = Testumgebung::neu()?;
    cargo.args(TESTS).arg("--doc");
    umgebung.anwenden(&mut cargo);
    let ausgabe = cargo.output().map_err(|e| e.to_string())?;
    let exit = code(&ausgabe);
    bericht(
        "Doc-tests",
        start,
        &format!(
            "{}{}",
            String::from_utf8_lossy(&ausgabe.stderr),
            String::from_utf8_lossy(&ausgabe.stdout)
        ),
        exit,
    );
    Ok(exit == 0)
}

pub(super) fn parallel(wurzel: &Path, teil: Option<Teil>) -> Result<bool, String> {
    let start = Instant::now();
    let mut cargo = Command::new("cargo");
    let umgebung = Testumgebung::neu()?;
    println!("[Kodex] cargo {}", TESTS.join(" "));
    println!("[Kodex] Tests laufen mit eigenen temporären Dateien und eigener Git-Konfiguration.");
    cargo
        .args(TESTS)
        .args(["--no-run", "--message-format=json"]);
    umgebung.anwenden(&mut cargo);
    let ausgabe = cargo.output().map_err(|e| e.to_string())?;
    let bau_ms = start.elapsed().as_millis();
    eprint!("{}", String::from_utf8_lossy(&ausgabe.stderr));
    let meldungen = String::from_utf8(ausgabe.stdout).map_err(|e| e.to_string())?;
    if !ausgabe.status.success() {
        eprintln!("{meldungen}");
        return Ok(false);
    }
    let bauordner =
        std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| wurzel.join("target"), PathBuf::from);
    let ziel = bauordner.canonicalize().map_err(|e| e.to_string())?;
    let mut bau = testbau(&meldungen, wurzel, &ziel)?;
    let dauerdatei = dauerdatei(&bauordner, teil);
    let alt = lies_dauern(&std::fs::read_to_string(&dauerdatei).unwrap_or_default());
    ordne(&mut bau.programme, &alt);
    let bibliotheken = bibliothekspfad(&bau, &bauordner)?;
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    let arbeiter = cpus.min(4).min(bau.programme.len());
    let threads = cpus.checked_div(arbeiter).unwrap_or(1).max(1);
    println!(
        "[Kodex] {} Testprogramme, {arbeiter} parallel, je {threads} Testthreads.",
        bau.programme.len()
    );
    let naechstes = AtomicUsize::new(0);
    let gemessen = Mutex::new(BTreeMap::new());
    let bloecke = Mutex::new(BTreeMap::new());
    let laufstart = Instant::now();
    let binaries_ok = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..arbeiter)
            .map(|_| {
                scope.spawn(|| {
                    let mut ok = true;
                    while let Some(programm) =
                        bau.programme.get(naechstes.fetch_add(1, Ordering::Relaxed))
                    {
                        let (erfolg, ms, block) =
                            fuehre_aus(programm, &bibliotheken, threads, teil);
                        if let Ok(mut g) = gemessen.lock() {
                            g.insert(programm.name.clone(), ms);
                        }
                        if let Ok(mut b) = bloecke.lock() {
                            b.insert(programm.name.clone(), block);
                        }
                        ok = erfolg && ok;
                    }
                    ok
                })
            })
            .collect();
        let mut alle_ok = true;
        for handle in handles {
            alle_ok = handle.join().unwrap_or(false) && alle_ok;
        }
        alle_ok
    });
    let lauf_ms = laufstart.elapsed().as_millis();
    // Nur eine Planungshilfe für den nächsten Lauf; ein Schreibfehler ändert kein Ergebnis.
    if let Ok(g) = gemessen.into_inner() {
        let gespeichert = std::fs::write(&dauerdatei, schreibe_dauern(&g)).is_ok();
        if teil.is_none() {
            let bekannt = bau
                .programme
                .iter()
                .filter(|p| alt.contains_key(&p.name))
                .count();
            println!(
                "[Kodex] Vollmessung Bau {bau_ms} ms Programme {lauf_ms} ms Vorzeiten {bekannt}/{} gespeichert {gespeichert}",
                bau.programme.len()
            );
        }
    }
    let bericht_ok = match teil {
        Some(t) => schreibe_teilbericht(t, &bau.programme, bloecke.into_inner().ok())?,
        None => true,
    };
    // Die Dokumentationstests laufen nur einmal, im ersten Teil.
    let docs_ok = if teil.is_none_or(Teil::erster) {
        dokumentationstests()?
    } else {
        true
    };
    println!(
        "[Kodex] cargo {} · Dauer: {} ms",
        TESTS.join(" "),
        start.elapsed().as_millis()
    );
    Ok(binaries_ok && docs_ok && bericht_ok)
}

/// Fehlt ein Programmblock oder lässt sich der Bericht nicht schreiben, ist der Teil rot.
fn schreibe_teilbericht(
    teil: Teil,
    programme: &[Testprogramm],
    bloecke: Option<BTreeMap<String, String>>,
) -> Result<bool, String> {
    let ziel = std::env::var_os(TEILBERICHT)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| format!("{TEILBERICHT} fehlt oder ist kein absoluter Pfad"))?;
    let bloecke = bloecke.ok_or("Teilbericht nicht lesbar")?;
    let mut text = format!("T\t{}/{}\n", teil.nummer, teil.von);
    for programm in programme {
        let Some(block) = bloecke.get(&programm.name).filter(|b| !b.is_empty()) else {
            eprintln!("[Kodex] Teilbericht ohne Testliste für {}", programm.name);
            return Ok(false);
        };
        text.push_str(block);
    }
    std::fs::write(&ziel, text).map_err(|e| format!("Teilbericht {}: {e}", ziel.display()))?;
    println!(
        "[Kodex] Teil {}/{}: Teilbericht {} geschrieben. Die Nachzählung über alle Teile macht der Sammeljob.",
        teil.nummer,
        teil.von,
        ziel.display()
    );
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn artefakt(wurzel: &Path, binary: &Path) -> String {
        let zitiere = |p: &Path| json::zitiere(&p.to_string_lossy());
        format!(
            r#"{{"reason":"compiler-artifact","profile":{{"test":true}},"executable":{},"manifest_path":{},"target":{{"src_path":{}}}}}"#,
            zitiere(binary),
            zitiere(&wurzel.join("Cargo.toml")),
            zitiere(&wurzel.join("src/main.rs"))
        )
    }

    #[test]
    fn testbau_lehnt_relative_und_fremde_programmpfade_ab() -> Result<(), String> {
        let wurzel = Path::new(env!("CARGO_MANIFEST_DIR"));
        let binary = std::env::current_exe().map_err(|e| e.to_string())?;
        let ziel = binary.with_extension("fremder-bauordner");
        assert_eq!(
            testbau(&artefakt(wurzel, Path::new("relativ")), wurzel, &ziel)
                .err()
                .as_deref(),
            Some("Cargo lieferte einen relativen Testpfad")
        );
        assert_eq!(
            testbau(&artefakt(wurzel, &binary), wurzel, &ziel)
                .err()
                .as_deref(),
            Some("Testprogramm liegt außerhalb des Prüf-Bauordners")
        );
        Ok(())
    }

    #[test]
    fn testbau_verlangt_erfolgreichen_abschluss() -> Result<(), String> {
        let wurzel = Path::new(env!("CARGO_MANIFEST_DIR"));
        let binary = std::env::current_exe()
            .and_then(|pfad| pfad.canonicalize())
            .map_err(|e| e.to_string())?;
        let ziel = binary.parent().ok_or("Bauordner fehlt")?;
        let artefakt = artefakt(wurzel, &binary);
        for ende in ["", r#"{"reason":"build-finished","success":false}"#] {
            assert_eq!(
                testbau(&format!("{artefakt}\n{ende}"), wurzel, ziel)
                    .err()
                    .as_deref(),
                Some("Kein vollständiger Cargo-Testbau")
            );
        }
        let erfolgreich = r#"{"reason":"build-finished","success":true}"#;
        let bau = testbau(&format!("{artefakt}\n{erfolgreich}"), wurzel, ziel)?;
        assert_eq!(bau.programme.len(), 1);
        assert_eq!(bau.programme.first().map(|p| &p.binary), Some(&binary));
        Ok(())
    }

    fn programm(name: &str) -> Testprogramm {
        Testprogramm {
            binary: PathBuf::from(name),
            paket: PathBuf::new(),
            name: name.into(),
        }
    }

    #[test]
    fn laengste_und_unbekannte_testprogramme_starten_zuerst() {
        let mut programme: Vec<_> = [
            "a/src/lib.rs",
            "a/tests/kurz.rs",
            "b/src/lib.rs",
            "a/tests/lang.rs",
            "c/tests/neu.rs",
            "c/src/neu.rs",
        ]
        .into_iter()
        .map(programm)
        .collect();
        let dauern = lies_dauern(&schreibe_dauern(&BTreeMap::from([
            ("a/src/lib.rs".to_owned(), 5),
            ("a/tests/kurz.rs".to_owned(), 1),
            ("b/src/lib.rs".to_owned(), 900),
            ("a/tests/lang.rs".to_owned(), 40),
        ])));
        assert_eq!(dauern.len(), 4);
        ordne(&mut programme, &dauern);
        let namen: Vec<_> = programme.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            namen,
            [
                "c/tests/neu.rs",
                "c/src/neu.rs",
                "b/src/lib.rs",
                "a/tests/lang.rs",
                "a/src/lib.rs",
                "a/tests/kurz.rs"
            ]
        );
        assert!(lies_dauern("kaputt\nx\ty\n").is_empty());
    }

    #[test]
    fn volllauf_und_jede_teilung_haben_eigene_zeiten() -> Result<(), String> {
        let bau = Path::new("bau");
        let mut pfade = BTreeSet::from([bau.join("kodex-testdauern.txt"), dauerdatei(bau, None)]);
        assert_eq!(pfade.len(), 2);
        for von in 1..=16 {
            for nummer in 1..=von {
                let t = Teil::lies(&format!("{nummer}/{von}"))?;
                let pfad = dauerdatei(bau, Some(t));
                assert_eq!(
                    pfad,
                    bau.join(format!("kodex-testdauern-{nummer}-von-{von}.txt"))
                );
                assert!(pfade.insert(pfad));
            }
        }
        Ok(())
    }

    #[test]
    fn compilerprobe_nur_ohne_eigene_messung_bevorzugen() {
        let sonde = "crates/depot_kodex/tests/befunde_compiler.rs";
        let lang = "a/tests/lang.rs";
        let mut programme = [programm(lang), programm(sonde)];
        ordne(&mut programme, &BTreeMap::new());
        assert_eq!(programme.first().map(|p| p.name.as_str()), Some(sonde));
        ordne(
            &mut programme,
            &BTreeMap::from([(sonde.to_owned(), 16), (lang.to_owned(), 900)]),
        );
        assert_eq!(programme.first().map(|p| p.name.as_str()), Some(lang));
    }

    #[test]
    fn volllauf_waehlt_alle_faelle_ohne_teilfilter() {
        let liste = teilliste("a/tests/x.rs", "b: test\na: test\nc: benchmark\n", None);
        assert_eq!(liste.alle, ["a", "b", "c"]);
        assert_eq!(liste.auswahl, liste.alle);
    }

    #[test]
    fn testanzahl_zaehlt_ignorierte_und_fehler() {
        assert_eq!(teilliste("p", "a: test\nb: test\n", None).auswahl.len(), 2);
        assert_eq!(
            anzahl_ausgefuehrt(
                "test result: FAILED. 2 passed; 3 failed; 4 ignored; 0 measured; 0 filtered out; finished in 0.40s",
                0
            ),
            Some(9)
        );
    }

    #[test]
    fn abbruch_oder_gefiltertes_programm_lehnt_ab() {
        assert_eq!(anzahl_ausgefuehrt("Absturz\n", 0), None);
        let gefiltert = "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.01s";
        assert_eq!(anzahl_ausgefuehrt(gefiltert, 0), None);
        assert_eq!(anzahl_ausgefuehrt(gefiltert, 2), None);
        assert_eq!(anzahl_ausgefuehrt(gefiltert, 1), Some(1));
    }

    #[test]
    fn teile_decken_jeden_fall_genau_einmal_ab() -> Result<(), String> {
        let liste = (0..37).fold(String::new(), |mut text, i| {
            let _ = writeln!(text, "modul::fall_{i:02}: test");
            text
        });
        let liste = format!("{liste}modul::messung: benchmark\nkein eintrag\n");
        let alle = teilliste("crates/a/tests/x.rs", &liste, None).alle;
        assert_eq!(alle.len(), 38);
        for von in 1..=5 {
            let mut gesehen = Vec::new();
            for nummer in 1..=von {
                let teil = Teil::lies(&format!("{nummer}/{von}"))?;
                let t = teilliste("crates/a/tests/x.rs", &liste, Some(teil));
                assert_eq!(t.alle, alle);
                assert!(t.auswahl.len().abs_diff(alle.len() / von) <= 1);
                gesehen.extend(t.auswahl);
            }
            gesehen.sort();
            assert_eq!(gesehen, alle, "Teilung in {von}");
        }
        Ok(())
    }

    #[test]
    fn einzelne_faelle_verteilen_sich_auf_die_teile() -> Result<(), String> {
        let mut je_teil = [0_usize; 4];
        for p in 0..40 {
            let name = format!("crates/p{p}/tests/lang.rs");
            for nummer in 1..=4 {
                let t = teilliste(
                    &name,
                    "ein::fall: test\n",
                    Some(Teil::lies(&format!("{nummer}/4"))?),
                );
                if let (Some(zaehler), 1) = (je_teil.get_mut(nummer - 1), t.auswahl.len()) {
                    *zaehler += 1;
                }
            }
        }
        assert_eq!(je_teil.iter().sum::<usize>(), 40);
        assert!(je_teil.iter().all(|n| *n >= 4), "{je_teil:?}");
        Ok(())
    }

    #[test]
    fn teilangabe_wird_streng_gelesen() {
        for falsch in ["", "1", "0/4", "5/4", "1/17", "a/4", "1/4/2", " 1/4"] {
            assert!(Teil::lies(falsch).is_err(), "{falsch:?}");
        }
        assert_eq!(Teil::lies("4/4"), Ok(Teil { nummer: 4, von: 4 }));
    }

    #[test]
    fn berichtsblock_nennt_liste_und_auswahl() -> Result<(), String> {
        let t = teilliste("p", "b: test\na: test\n", Some(Teil::lies("1/1")?));
        let block = berichtsblock("p", &t);
        let abdruck = depot_kern::abdruck::sha256_hex(b"a\nb");
        assert_eq!(block, format!("N\tp\t2\t{abdruck}\nA\tp\ta\nA\tp\tb\n"));
        Ok(())
    }
}
