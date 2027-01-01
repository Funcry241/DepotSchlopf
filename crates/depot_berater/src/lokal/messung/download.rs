//! Einmaliger Abruf für die Testablage, ohne Aktivierung.
use super::super::{
    agent, lesen,
    verwaltung::{qwen4, transfer},
};
use super::{Duration, Ergebnis, ExitCode, Json, NEU, Path, fs, probe, prozess, schutz};
use std::sync::atomic::Ordering;

pub(super) mod eingang;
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

fn freigabe(args: &[String]) -> Ergebnis<&str> {
    let [option, sha] = args else {
        return Err("Aufruf mit --freigabe und unabhängig geprüftem SHA-256");
    };
    if option != "--freigabe"
        || sha.len() != 64
        || !sha.starts_with("2590105c1e3f")
        || !sha.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("Bestätigung oder Modellabdruck fehlt");
    }

    Ok(sha)
}

fn vorbereiten(daten: &Path, args: &[String]) -> Ergebnis<()> {
    let frei = prozess::platz(daten)?;
    println!(
        "{frei} Byte frei · 45 GB einschließlich vorhandener Daten erforderlich · {NEU} rund 37 GB"
    );
    let (vorgabe, wache) = if args == ["--schaltwarte"] {
        (None, schutz::Wache::direkt(daten)?)
    } else {
        (Some(freigabe(args)?), schutz::Wache::neu(daten)?)
    };
    let root = daten.canonicalize().map_err(|_| "Datenordner")?;
    let mut ziel = root;
    for teil in ["lokal", "qwen4-messung"] {
        ziel.push(teil);
        eingang::ordner(&ziel)?;
        if ziel.canonicalize().ok().as_ref() != Some(&ziel) {
            return Err("Verknüpfte Testablage");
        }
    }
    let fertig = ziel.join("modelle");
    let eingang = ziel.join("eingang");
    let _sperre = eingang::sperren(&ziel)?;
    eingang::frei(&ziel)?;
    let paket = qwen4::abrufen(true)?;
    let sha = paket.digest.as_str();
    if !sha.starts_with("2590105c1e3f") || vorgabe.is_some_and(|wert| wert != sha) {
        return Err("Manifest weicht vom bestätigten Abdruck ab");
    }
    eingang::binden(&ziel, sha)?;
    let (geladen, voll) = eingang::stand(&eingang, &paket)?;
    println!(
        "{geladen} Byte im Eingang · {} Byte Paketgröße",
        paket.bytes
    );
    eingang::platz(prozess::platz(daten)?, geladen, paket.bytes)?;
    wache.download(&eingang, |aktiv| {
        if !aktiv.load(Ordering::Acquire) {
            return Err("Abbruch");
        }
        let http = agent(Duration::from_secs(10800));
        if !voll {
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
        }
        if !aktiv.load(Ordering::Acquire) {
            return Err("Abbruch");
        }
        let tags: Json = lesen(http.get("http://127.0.0.1:11436/api/tags").call())?;
        probe::bestaetigt(&tags, (NEU, sha))
    })?;
    eingang::frei(&ziel)?;
    if !eingang::stand(&eingang, &paket)?.1 {
        return Err("Testablage unvollständig");
    }
    // Der Registry-Abdruck allein erteilt keine Freigabe für die Messung.
    if vorgabe.is_none() {
        println!("Download vollständig im Eingang · {sha} · keine Aktivierung");
        return Ok(());
    }
    fs::rename(eingang, fertig).map_err(|_| "Testablage")?;
    println!("Testmodell geprüft · {sha} · keine Aktivierung");
    Ok(())
}

#[test]
fn kein_abruf_ohne_freigabe_und_vollen_abdruck() {
    let sha = format!("2590105c1e3f{}", "a".repeat(52));
    let args = ["--freigabe".to_owned(), sha.clone()];
    assert_eq!(freigabe(&args), Ok(sha.as_str()));

    assert!(freigabe(&[sha]).is_err());
    assert!(freigabe(&["--freigabe".into(), "2590105c1e3f".into()]).is_err());
    assert!(freigabe(&[]).is_err());
}
