//! Der gesicherte Programmstand (Maus, 05.11.2026): Nach einem Neustart startet der zuletzt
//! gepruefte Stand ohne Cargo, aber nur, wenn er genau zum Projektordner passt.
//!
//! Abnahmefall 2, erster Teil: Windows neu starten. Der Autostart ruft `DepotSchlopf.cmd`, das
//! den gesicherten Stand prueft; der Waechter nimmt ihn nur, wenn `startklar`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_dienst::programmstand::{
    self, PROGRAMME, datei, geprueft_pfad, sauberer_baum, sichere, startklar,
};
use depot_dienst::rueckfall;
use depot_dienst::werkbank::Art;

static ZAEHLER: AtomicU32 = AtomicU32::new(0);

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let aus = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@depotschlopf.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .map_err(|e| format!("Vorbedingung git: {e}"))?;
    if !aus.status.success() {
        return Err(format!(
            "Vorbedingung git {args:?}: {}",
            String::from_utf8_lossy(&aus.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&aus.stdout).trim().to_string())
}

/// Ein Projektordner mit einem Commit, `daten/` ignoriert, und gebaute Programme in `bau/`.
fn projekt() -> Result<(PathBuf, PathBuf), String> {
    let n = ZAEHLER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("depot_programmstand_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let wurzel = dir.join("projekt");
    let bau = dir.join("bau");
    let v = |r: std::io::Result<()>| r.map_err(|e| format!("Vorbedingung: {e}"));
    v(fs::create_dir_all(wurzel.join("daten")))?;
    v(fs::create_dir_all(&bau))?;
    v(fs::write(wurzel.join(".gitignore"), "/daten/\n"))?;
    v(fs::write(wurzel.join("a.txt"), "eins\n"))?;
    git(&wurzel, &["init", "-q"])?;
    git(&wurzel, &["add", "-A"])?;
    git(&wurzel, &["commit", "-q", "-m", "eins"])?;
    for p in PROGRAMME {
        v(fs::write(bau.join(datei(p)), format!("programm {p}")))?;
    }
    Ok((wurzel, bau))
}

fn als_geprueft(wurzel: &Path, baum: &str) -> Result<(), String> {
    fs::write(geprueft_pfad(wurzel), format!("geprueft-v1;{baum}\n"))
        .map_err(|e| format!("Vorbedingung geprueft: {e}"))
}

#[test]
fn fehlender_commit_erklaert_zusaetze_ohne_dateinamen() -> Result<(), String> {
    let (wurzel, _) = projekt()?;
    fs::write(wurzel.join("vertraulich.txt"), "privat").map_err(|e| e.to_string())?;
    let grund = sauberer_baum(&wurzel).err().ok_or("Zusatz übersehen")?;
    let text = programmstand::fehlender_baunachweis(Some(&grund));
    assert!(text.contains("nicht versionierte") && text.contains("??"));
    assert!(!text.contains("vertraulich"));
    assert!(!programmstand::fehlender_baunachweis(Some("vertraulich")).contains("vertraulich"));
    fs::write(wurzel.join("a.txt"), "anders").map_err(|e| e.to_string())?;
    assert!(sauberer_baum(&wurzel).is_err_and(|e| e.contains("lokale Änderungen und zusätzliche")));
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}

/// Gesichert wird nur ein Baum, der das Gate bestanden hat, und nur aus einem sauberen
/// Projektordner auf genau diesem Baum.
#[test]
fn nur_ein_gepruefter_sauberer_stand_wird_gesichert() -> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    let baum = sauberer_baum(&wurzel)?;
    let e = sichere(&wurzel, &baum, &bau).err().unwrap_or_default();
    assert!(e.contains("Gate"), "{e}");
    assert!(programmstand::aktuell(&wurzel)?.is_none());
    als_geprueft(&wurzel, &baum)?;
    // Lokale Aenderung: nicht sicher, woraus gebaut wurde.
    fs::write(wurzel.join("a.txt"), "anders\n").map_err(|e| e.to_string())?;
    let e = sichere(&wurzel, &baum, &bau).err().unwrap_or_default();
    assert!(e.contains("lokale Änderungen"), "{e}");
    git(&wurzel, &["checkout", "-q", "--", "a.txt"])?;
    let s = sichere(&wurzel, &baum, &bau)?;
    assert_eq!(s.baum, baum);
    for p in PROGRAMME {
        assert_eq!(
            fs::read_to_string(s.programm(p)).map_err(|e| e.to_string())?,
            format!("programm {p}")
        );
    }
    assert_eq!(startklar(&wurzel)?, s);
    let commit = git(&wurzel, &["rev-parse", "HEAD"])?;
    assert_eq!(
        programmstand::commit_fuer_baum(&wurzel, &s.baum),
        Some(commit.clone())
    );
    let meldung = |baum: &str| programmstand::neustart_meldung(&wurzel, Some(&commit), baum);
    assert_eq!(
        meldung(&s.baum),
        (false, "Beim Neustart läuft dieselbe Version.".into())
    );
    assert!(programmstand::neustart_meldung(&wurzel, None, &s.baum).0);
    fs::write(wurzel.join("a.txt"), "zwei\n").map_err(|e| e.to_string())?;
    git(&wurzel, &["commit", "-q", "-am", "zwei"])?;
    assert!(programmstand::commit_fuer_baum(&wurzel, &s.baum).is_none());
    assert!(!meldung(&s.baum).0);
    let anderer = sauberer_baum(&wurzel)?;
    let (warnung, text) = meldung(&anderer);
    assert!(warnung && text.contains(rueckfall::kurz(&commit)));
    assert!(!text.contains(rueckfall::kurz(&anderer)));

    Ok(())
}

/// Nach dem Neustart: startklar nur, wenn alles passt. Sonst sagt der Grund, warum gebaut wird.
#[test]
fn startklar_nur_wenn_alles_passt() -> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    let baum = sauberer_baum(&wurzel)?;
    als_geprueft(&wurzel, &baum)?;
    let s = sichere(&wurzel, &baum, &bau)?;
    assert!(startklar(&wurzel).is_ok());
    fs::remove_file(geprueft_pfad(&wurzel)).map_err(|e| e.to_string())?;
    assert!(startklar(&wurzel).is_err(), "Ohne Gate-Nachweis kein Start");
    als_geprueft(&wurzel, &baum)?;

    // Ein Update auf Probe: immer mit Cargo, damit der Rueckfall greifen kann.
    let offen = rueckfall::offen_pfad(&wurzel);
    fs::write(&offen, "x").map_err(|e| e.to_string())?;
    let e = startklar(&wurzel).err().unwrap_or_default();
    assert!(e.contains("Update"), "{e}");
    fs::remove_file(&offen).map_err(|e| e.to_string())?;

    // Eine veraenderte Programmdatei.
    let dienst = s.programm("depot_dienst");
    fs::write(&dienst, "fremd").map_err(|e| e.to_string())?;
    let e = startklar(&wurzel).err().unwrap_or_default();
    assert!(e.contains("Abdruck"), "{e}");
    fs::write(&dienst, "programm depot_dienst").map_err(|e| e.to_string())?;
    assert!(startklar(&wurzel).is_ok());

    // Ein neuer Stand im Projektordner (etwa von Hand gezogen): bauen.
    fs::write(wurzel.join("a.txt"), "zwei\n").map_err(|e| e.to_string())?;
    git(&wurzel, &["commit", "-q", "-am", "zwei"])?;
    let e = startklar(&wurzel).err().unwrap_or_default();
    assert!(e.contains("anderen Stand"), "{e}");

    // Der neue Stand, geprueft und gesichert, ersetzt den alten; der alte bleibt als Vorgaenger.
    let neu = sauberer_baum(&wurzel)?;
    fs::write(
        geprueft_pfad(&wurzel),
        format!("geprueft-v1;{baum}\ngeprueft-v1;{neu}\n"),
    )
    .map_err(|e| e.to_string())?;
    let s2 = sichere(&wurzel, &neu, &bau)?;
    assert_eq!(startklar(&wurzel)?, s2);
    assert!(s.ordner.exists(), "Vorgaenger bleibt");
    Ok(())
}

/// Aus dem Stand starten Kurse, Termine und Papiertag direkt die Programme des Stands; nur das
/// Update geht ueber Cargo.
#[test]
fn auftraege_starten_die_programme_des_stands() -> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    let baum = sauberer_baum(&wurzel)?;
    als_geprueft(&wurzel, &baum)?;
    let s = sichere(&wurzel, &baum, &bau)?;
    let starter = programmstand::starter(&s);
    let programm = |art: Art| starter(art, &wurzel).get_program().to_os_string();
    let args = |art: Art| -> Vec<String> {
        starter(art, &wurzel)
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(
        programm(Art::Kurse),
        s.programm("depot_sammler").into_os_string()
    );
    assert_eq!(args(Art::Kurse), vec!["kurse"]);
    assert_eq!(args(Art::Termine), vec!["termine"]);
    assert_eq!(
        programm(Art::IbkrKursprobe),
        s.programm("depot_sammler").into_os_string()
    );
    assert_eq!(
        programm(Art::IbkrHistorienprobe),
        s.programm("depot_sammler").into_os_string()
    );
    assert_eq!(
        args(Art::IbkrHistorienprobe),
        ["ibkr", "papier", "historienprobe"]
    );
    assert_eq!(args(Art::IbkrKursprobe), ["ibkr", "papier", "kursprobe"]);
    assert_eq!(
        programm(Art::Papier),
        s.programm("depot_berater").into_os_string()
    );
    assert_eq!(args(Art::Papier), vec!["papier"]);
    assert_eq!(programm(Art::Update), "cargo");
    Ok(())
}

#[test]
fn auftragsstelle_ist_nur_im_neuen_geprueften_stand_startbar() -> Result<(), String> {
    use depot_journal::programmbeleg::{AUFTRAGSPROGRAMM, aktives_auftragsprogramm};

    let (wurzel, bau) = projekt()?;
    let baum = sauberer_baum(&wurzel)?;
    als_geprueft(&wurzel, &baum)?;
    let s = sichere(&wurzel, &baum, &bau)?;
    let daten = wurzel.join("daten");
    let programm = s.programm(AUFTRAGSPROGRAMM);
    assert_eq!(aktives_auftragsprogramm(&daten)?, programm);

    fs::write(&programm, "fremd").map_err(|e| e.to_string())?;
    assert!(aktives_auftragsprogramm(&daten).is_err());
    fs::copy(bau.join(datei(AUFTRAGSPROGRAMM)), &programm).map_err(|e| e.to_string())?;

    let mut alt = s;
    alt.abdruecke.retain(|(name, _)| name != AUFTRAGSPROGRAMM);
    fs::write(alt.ordner.join("stand.txt"), alt.als_text()).map_err(|e| e.to_string())?;
    assert_eq!(programmstand::aktuell(&wurzel)?, Some(alt));
    assert!(aktives_auftragsprogramm(&daten).is_err());

    sichere(&wurzel, &baum, &bau)?;
    assert_eq!(aktives_auftragsprogramm(&daten)?, programm);
    let update = rueckfall::offen_pfad(&wurzel);
    fs::write(&update, "offen").map_err(|e| e.to_string())?;
    assert!(aktives_auftragsprogramm(&daten).is_err());
    fs::remove_file(update).map_err(|e| e.to_string())?;
    fs::remove_file(geprueft_pfad(&wurzel)).map_err(|e| e.to_string())?;
    assert!(aktives_auftragsprogramm(&daten).is_err());
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_starter_startet_keinen_beschaedigten_waechter() -> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    fs::write(
        wurzel.join("DepotSchlopf.cmd"),
        include_bytes!("../../../DepotSchlopf.cmd"),
    )
    .map_err(|e| e.to_string())?;
    fs::write(
        wurzel.join("cargo.cmd"),
        b"@echo off\r\necho rueckfall-%DEPOTSCHLOPF_TRAY%-%* > daten\\cargo-aufgerufen.txt\r\nexit /b 0\r\n",
    )
    .map_err(|e| e.to_string())?;
    git(&wurzel, &["add", "-A"])?;
    git(&wurzel, &["commit", "-q", "-m", "Starter"])?;
    let baum = sauberer_baum(&wurzel)?;
    als_geprueft(&wurzel, &baum)?;
    let s = sichere(&wurzel, &baum, &bau)?;
    fs::write(s.programm("depot_waechter"), "beschaedigt").map_err(|e| e.to_string())?;
    let aus = Command::new("cmd.exe")
        .args(["/D", "/C", "DepotSchlopf.cmd", "--ohne-browser"])
        .current_dir(&wurzel)
        .env_remove("DEPOTSCHLOPF_TRAY")
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    assert!(aus.status.success(), "{aus:?}");
    // Der Doppelklick übergibt an den unsichtbaren Prozess und kehrt zurück.
    // Auf dessen Ergebnis warten, damit der erste Exitcode allein nie genügt.
    let meldung = wurzel.join("daten/cargo-aufgerufen.txt");
    let start = std::time::Instant::now();
    loop {
        if let Ok(text) = fs::read_to_string(&meldung)
            && !text.trim().is_empty()
        {
            assert_eq!(
                text.trim(),
                "rueckfall-1-run --quiet -p depot_dienst --bin depot_waechter -- --ohne-browser"
            );
            break;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "{aus:?}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    Ok(())
}

#[test]
fn abnahmeziel_ist_an_commit_manifest_und_festschreibung_gebunden() -> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    let pruefe = || programmstand::abnahmeziel(&wurzel);
    assert!(pruefe().is_err());
    fs::create_dir(wurzel.join("kodex")).map_err(|e| e.to_string())?;
    fs::write(wurzel.join("kodex/festschreibung.txt"), "Test\n").map_err(|e| e.to_string())?;
    git(&wurzel, &["add", "kodex/festschreibung.txt"])?;
    git(&wurzel, &["commit", "-qm", "Teststand"])?;
    let baum = sauberer_baum(&wurzel)?;
    als_geprueft(&wurzel, &baum)?;
    let stand = sichere(&wurzel, &baum, &bau)?;
    let ziel = pruefe()?;
    assert_eq!(ziel.commit, git(&wurzel, &["rev-parse", "HEAD"])?);
    assert_eq!(
        ziel.build,
        depot_kern::abdruck::sha256_hex(stand.als_text().as_bytes())
    );
    assert_eq!(
        ziel.festschreibung,
        depot_kern::abdruck::sha256_hex(b"Test\n")
    );
    git(
        &wurzel,
        &["commit", "--allow-empty", "-qm", "Gleicher Baum"],
    )?;
    assert_ne!(pruefe()?.commit, ziel.commit);
    fs::write(stand.programm("depot_auftrag"), "anderer Sender").map_err(|e| e.to_string())?;
    assert!(pruefe().is_err());
    Ok(())
}

#[test]
fn geldstand_bindet_genau_die_festgelegten_pfade() -> Result<(), String> {
    use depot_journal::programmbeleg::geldstand;
    let (wurzel, bau) = projekt()?;
    let aendere = |pfad: &str, inhalt: &str| -> Result<_, String> {
        let ziel = wurzel.join(pfad);
        fs::create_dir_all(ziel.parent().ok_or("Ordner")?).map_err(|e| e.to_string())?;
        fs::write(ziel, inhalt).map_err(|e| e.to_string())?;
        git(&wurzel, &["add", "--", pfad])?;
        sichere_aenderung(&wurzel, &bau)
    };
    let (alt, erster, basis) = aendere("Cargo.lock", "version = 4\n")?;
    let altbeleg = fs::read(alt.ordner.join(geldstand::DATEI)).map_err(|e| e.to_string())?;
    for pfad in [
        "docs/Anleitung.md",
        "README.md",
        "kodex/aenderungen/farbe.txt",
        "crates/depot_dienst/src/assets/stil.css",
        "crates/depot_dienst/src/hello/budget/erst.rs",
        "crates/depot_dienst/src/assets/app.js",
        "crates/depot_ki/src/lib.rs",
        "crates/depot_kern_neu/src/lib.rs",
        "crates/depot_sammler/src/ibkr_alt.rs",
        "crates/depot_sammler/src/ibkr_alt/mod.rs",
        "docs/eingebunden.json",
        "docs/Cargo.lock",
        "keinCargo.toml",
        "unbekannt",
    ] {
        let (stand, _, neu) = aendere(pfad, "Anzeige\n")?;
        assert_ne!(stand.baum, alt.baum);
        assert!(stand.geldabdruck(&erster).is_none());
        assert_eq!(neu, basis, "{pfad}");
    }
    let mut vorher = basis;
    for pfad in [
        "crates/depot_auftrag/src/echtbroker.rs",
        "crates/depot_journal/src/bereich.rs",
        "crates/depot_regelwerk/src/langfrist.rs",
        "crates/depot_kern/src/messlatte.rs",
        "crates/depot_sammler/src/ibkr/echtabgleich/handel.rs",
        "crates/depot_sammler/src/ibkr.rs",
        "crates/depot_dienst/src/werkbank.rs",
        "crates/depot_dienst/src/werkbank/restschutz.rs",
        "crates/depot_dienst/Cargo.toml",
        "extern/tief/Cargo.toml",
        "Cargo.toml",
        "Cargo.lock",
        "kodex/festschreibung.txt",
    ] {
        let (stand, commit, neu) = aendere(pfad, "Änderung\n")?;
        assert_ne!(neu, vorher, "{pfad}");
        vorher = neu;
        let ort = stand.ordner.join(geldstand::DATEI);
        let mut bytes = fs::read(&ort).map_err(|e| e.to_string())?;
        *bytes.first_mut().ok_or("Abdruck fehlt")? ^= 1;
        fs::write(&ort, &bytes).map_err(|e| e.to_string())?;
        assert!(stand.geldabdruck(&commit).is_none());
        *bytes.first_mut().ok_or("Abdruck fehlt")? ^= 1;
        *bytes.iter_mut().rev().nth(1).ok_or("Baum fehlt")? ^= 1;
        fs::write(&ort, bytes).map_err(|e| e.to_string())?;
        assert!(stand.geldabdruck(&commit).is_none());
        fs::write(&ort, &altbeleg).map_err(|e| e.to_string())?;
        assert!(stand.geldabdruck(&commit).is_none());
        fs::remove_file(&ort).map_err(|e| e.to_string())?;
        assert!(stand.geldabdruck(&commit).is_none());
    }
    fs::remove_dir_all(wurzel.parent().ok_or("Projekt")?).map_err(|e| e.to_string())
}

fn sichere_aenderung(
    wurzel: &Path,
    bau: &Path,
) -> Result<(programmstand::Stand, String, String), String> {
    git(wurzel, &["commit", "-q", "-m", "Prüfstand"])?;
    let baum = sauberer_baum(wurzel)?;
    als_geprueft(wurzel, &baum)?;
    let commit = git(wurzel, &["rev-parse", "HEAD"])?;
    let stand = sichere(wurzel, &baum, bau)?;
    let abdruck = stand.geldabdruck(&commit).ok_or("Abdruck fehlt")?;
    Ok((stand, commit, abdruck))
}

#[test]
fn geldstand_beruecksichtigt_modus_umbenennung_und_loeschung_nur_im_schutzbereich()
-> Result<(), String> {
    let (wurzel, bau) = projekt()?;
    // Den Modus im Git-Index setzen, auch auf Windows.
    git(&wurzel, &["config", "core.filemode", "false"])?;
    for (pfad, neu, gebunden) in [
        ("sonst.rs", "frei.rs", false),
        (
            "crates/depot_sammler/src/ibkr.rs",
            "crates/depot_kern/neu.rs",
            true,
        ),
    ] {
        for name in [pfad, neu] {
            fs::create_dir_all(wurzel.join(name).parent().ok_or("Ordner")?)
                .map_err(|e| e.to_string())?;
        }
        let speichere = || sichere_aenderung(&wurzel, &bau).map(|(_, _, a)| a);
        fs::write(wurzel.join(pfad), "eins").map_err(|e| e.to_string())?;
        git(&wurzel, &["add", "--", pfad])?;
        let normal = speichere()?;
        git(&wurzel, &["update-index", "--chmod=+x", "--", pfad])?;
        let ausfuehrbar = speichere()?;
        assert!(git(&wurzel, &["ls-tree", "HEAD", "--", pfad])?.starts_with("100755 "));
        assert_eq!(normal != ausfuehrbar, gebunden, "Modus {pfad}");
        fs::write(wurzel.join(pfad), "zwei").map_err(|e| e.to_string())?;
        git(&wurzel, &["add", "--", pfad])?;
        let inhalt = speichere()?;
        assert_eq!(ausfuehrbar != inhalt, gebunden, "Inhalt {pfad}");
        git(&wurzel, &["mv", pfad, neu])?;
        let name = speichere()?;
        assert_eq!(inhalt != name, gebunden, "Name {pfad}");
        git(&wurzel, &["rm", "-q", neu])?;
        assert_eq!(name != speichere()?, gebunden, "Löschung {neu}");
    }
    fs::remove_dir_all(wurzel.parent().ok_or("Projekt")?).map_err(|e| e.to_string())
}
