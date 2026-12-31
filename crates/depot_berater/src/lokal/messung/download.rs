//! Einmaliger Abruf für die Testablage, ohne Aktivierung.
use super::super::{
    agent, lesen,
    verwaltung::{qwen4, transfer},
};
use super::{Duration, Ergebnis, ExitCode, Json, NEU, Path, fs, probe, prozess, schutz};
use std::sync::atomic::Ordering;

const MINIMUM: u64 = 45_000_000_000;

pub(in crate::lokal) fn lauf(daten: &Path, args: &[String]) -> ExitCode {
    match vorbereiten(daten, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Qwen-4-Download beendet · {e}");
            ExitCode::FAILURE
        }
    }
}

fn freigabe(args: &[String], frei: u64) -> Ergebnis<&str> {
    let [option, sha] = args else {
        return Err("Aufruf mit --bestaetigt und unabhängig geprüftem SHA-256");
    };
    if option != "--bestaetigt"
        || sha.len() != 64
        || !sha.starts_with("2590105c1e3f")
        || !sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Bestätigung oder Modellabdruck fehlt");
    }
    if frei < MINIMUM {
        return Err("Mindestens 45 GB frei erforderlich");
    }
    Ok(sha)
}

fn vorbereiten(daten: &Path, args: &[String]) -> Ergebnis<()> {
    let frei = prozess::platz(daten)?;
    println!("{frei} Byte frei · mindestens 45 GB erforderlich · {NEU} rund 37 GB");
    let sha = freigabe(args, frei)?;
    let wache = schutz::Wache::neu(daten)?;
    let root = daten.canonicalize().map_err(|_| "Datenordner")?;
    let mut ziel = root;
    for teil in ["lokal", "qwen4-messung"] {
        ziel.push(teil);
        if !ziel.try_exists().map_err(|_| "Testordner")? {
            fs::create_dir(&ziel).map_err(|_| "Testordner")?;
        }
        if ziel.canonicalize().ok().as_ref() != Some(&ziel) {
            return Err("Verknüpfte Testablage");
        }
    }
    let fertig = ziel.join("modelle");
    let eingang = ziel.join("eingang");
    if fertig.try_exists().unwrap_or(true) || eingang.try_exists().unwrap_or(true) {
        return Err("Testablage oder früherer Eingang vorhanden. Kein erneuter Download.");
    }
    let (digest, bytes) = qwen4::abrufen(true)?;
    if digest != sha || bytes > frei || prozess::platz(daten)? < MINIMUM.max(bytes) {
        return Err("Manifest oder Plattenplatz abweichend");
    }
    fs::create_dir(&eingang).map_err(|_| "Eingang")?;
    wache.download(&eingang, |aktiv| {
        if !aktiv.load(Ordering::Acquire) {
            return Err("Abbruch");
        }
        let http = agent(Duration::from_secs(10800));
        let r = http
            .post("http://127.0.0.1:11436/api/pull")
            .header("Content-Type", "application/json")
            .send(format!(
                r#"{{"model":"{NEU}","stream":true,"insecure":false}}"#
            ))
            .map_err(|_| "Abruf fehlgeschlagen")?;
        if r.status().as_u16() != 200 {
            return Err("Abruf abgelehnt");
        }
        transfer::modell(r.into_body().into_reader())?;
        if !aktiv.load(Ordering::Acquire) {
            return Err("Abbruch");
        }
        let tags: Json = lesen(http.get("http://127.0.0.1:11436/api/tags").call())?;
        probe::bestaetigt(&tags, (NEU, sha))
    })?;
    if fertig.try_exists().unwrap_or(true) {
        return Err("Ziel bereits vorhanden");
    }
    fs::rename(eingang, fertig).map_err(|_| "Testablage")?;
    println!("Testmodell geprüft · {sha} · keine Aktivierung");
    Ok(())
}

#[test]
fn kein_abruf_ohne_freigabe_platz_und_vollen_abdruck() {
    let sha = format!("2590105c1e3f{}", "a".repeat(52));
    let args = ["--bestaetigt".to_owned(), sha.clone()];
    assert_eq!(freigabe(&args, MINIMUM), Ok(sha.as_str()));
    assert!(freigabe(&args, 44_999_999_999).is_err());
    assert!(freigabe(&[sha], MINIMUM).is_err());
    assert!(freigabe(&["--bestaetigt".into(), "2590105c1e3f".into()], MINIMUM).is_err());
    assert!(freigabe(&[], MINIMUM).is_err());
}
