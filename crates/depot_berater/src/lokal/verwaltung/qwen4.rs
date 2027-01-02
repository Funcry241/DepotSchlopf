//! Manuelle Bestandsaufnahme. Die Auswahl des Hauptmodells erfolgt in der Einrichtung.
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use depot_kern::abdruck::sha256_hex;
use depot_kern::json::{self, Json};

use super::super::{agent, prozess};
use super::{AKTUELL, GROSS, KLEIN, Modellstand, bekannte_laufzeit, lesen, version};

pub(in crate::lokal) const BEFEHL: &str = "qwen4-vorpruefung";
const TAG: &str = "35b-a3b-q4_K_M";
// Nur zum Erkennen eines geänderten Katalogeintrags. Keine Freigabe per Kurz-ID.
const KATALOG: &str = "2590105c1e3f";
const MINDESTVERSION: (u32, u32, u32) = (0, 40, 21);

pub(in crate::lokal) fn lauf(daten: &Path, args: &[String]) -> ExitCode {
    let online = match args {
        [] => false,
        [option] if option == "--manifest" => true,
        _ => {
            eprintln!("Aufruf: lokale-ki {BEFEHL} [--manifest]");
            return ExitCode::FAILURE;
        }
    };
    println!("Qwen 4 · Vorprüfung · keine Aktivierung");
    println!("Kandidat  qwen4:{TAG} · rund 37 GB laut Ollama");
    println!("Vorgaben  {}, {} und {}", super::VIER.0, GROSS.0, KLEIN.0);
    let marker = lesen(daten, "aktives-modell");
    let quelle = marker
        .as_deref()
        .and_then(Modellstand::lies)
        .map_or("fehlt oder passt zu keiner Vorgabe", |m| m.quelle);
    println!("Stand der Standardablage  {quelle}");
    let tag = bekannte_laufzeit(daten, AKTUELL);
    let stand = tag.as_deref().unwrap_or("unbekannt");
    let hinweis = match version(stand) {
        Some(v) if v >= MINDESTVERSION => "Versionsnummer ab v0.40.21",
        Some(_) => "älter als v0.40.21",
        None => "Versionsprüfung offen",
    };
    println!("Hinterlegte Ollama-Laufzeit  {stand} · {hinweis}");
    println!("{}", speicher(&prozess::gpu()));
    println!("Offen bleiben Speicherbedarf und Laufzeit unter GPUSchlopf.");
    if online {
        match anfordern().and_then(auswerten) {
            Ok(Paket { digest, bytes, .. }) => {
                println!("Manifest-SHA-256  {digest}");
                println!("Summe der Paketbestandteile  {bytes} Byte");
                if !digest.starts_with(KATALOG) {
                    eprintln!("Abweichende Katalogkennung. Erwarteter Anfang {KATALOG}.");
                    return ExitCode::FAILURE;
                }
                println!("Kurzkennung stimmt überein. Vollständigen Abdruck unabhängig prüfen.");
            }
            Err(grund) => {
                eprintln!("Manifestprüfung offen · {grund}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        println!("Offline · mit --manifest nur die Paketbeschreibung bei Ollama abrufen.");
    }
    ExitCode::SUCCESS
}

fn speicher(messung: &str) -> String {
    let Ok(gpu) = json::lies(messung) else {
        return "Freier Grafikspeicher unbekannt".into();
    };
    let Some(mib) = gpu.feld("frei_mib").and_then(Json::anzahl) else {
        return "Freier Grafikspeicher unbekannt".into();
    };
    let name = if gpu.feld("p40").and_then(Json::text).is_some() {
        "Tesla P40"
    } else {
        "Karte mit dem meisten freien Speicher"
    };
    format!("{name} · {mib} MiB frei · Paketgröße ist kein gemessener VRAM-Bedarf")
}

#[derive(Debug, PartialEq, Eq)]
pub(in crate::lokal) struct Paket {
    pub(in crate::lokal) digest: String,
    pub(in crate::lokal) bytes: u64,
    pub(in crate::lokal) teile: Vec<(String, u64)>,
}

fn anfordern() -> Result<ureq::http::Response<ureq::Body>, &'static str> {
    let url = format!("https://registry.ollama.ai/v2/library/qwen4/manifests/{TAG}");
    agent(Duration::from_secs(12))
        .get(url)
        .header(
            "Accept",
            "application/vnd.docker.distribution.manifest.v2+json",
        )
        .call()
        .map_err(|_| "Ollama-Registry nicht erreichbar")
}

pub(in crate::lokal) fn abrufen(vorgabe: &str) -> Result<Paket, &'static str> {
    pruefen(anfordern()?, vorgabe)
}

fn pruefen(
    antwort: ureq::http::Response<ureq::Body>,
    vorgabe: &str,
) -> Result<Paket, &'static str> {
    let paket = auswerten(antwort)?;
    if paket.digest != vorgabe {
        return Err("Manifest weicht vom bestätigten Abdruck ab");
    }
    Ok(paket)
}

fn auswerten(mut antwort: ureq::http::Response<ureq::Body>) -> Result<Paket, &'static str> {
    if antwort.status().as_u16() != 200 {
        return Err("Ollama-Registry liefert kein Manifest");
    }
    let bytes = antwort
        .body_mut()
        .with_config()
        .limit(65_536)
        .read_to_vec()
        .map_err(|_| "Antwort zu groß oder nicht lesbar")?;
    let digest = sha256_hex(&bytes);
    let mut kopf = antwort.headers().get_all("Docker-Content-Digest").iter();
    if let Some(wert) = kopf.next()
        && (kopf.next().is_some()
            || wert.to_str().ok().and_then(|s| s.strip_prefix("sha256:")) != Some(digest.as_str()))
    {
        return Err("Abdruck und HTTP-Kopf widersprechen sich");
    }
    let teile = bestandteile(&bytes).ok_or("unerwartetes Manifestformat")?;
    let bytes = teile
        .iter()
        .try_fold(0_u64, |summe, (_, n)| summe.checked_add(*n))
        .ok_or("Paket zu groß")?;
    Ok(Paket {
        digest,
        bytes,
        teile,
    })
}

fn bestandteil(teil: &Json) -> Option<(String, u64)> {
    let hash = teil.feld("digest")?.text()?.strip_prefix("sha256:")?;
    let bytes = teil.feld("size")?.anzahl()?;
    (!teil.doppelte_felder()
        && bytes > 0
        && hash.len() == 64
        && hash.bytes().all(|b| b.is_ascii_hexdigit()))
    .then(|| (format!("sha256-{hash}"), bytes))
}

pub(in crate::lokal) fn bestandteile(bytes: &[u8]) -> Option<Vec<(String, u64)>> {
    let j = json::lies(std::str::from_utf8(bytes).ok()?).ok()?;
    if j.doppelte_felder()
        || j.feld("schemaVersion")?.anzahl()? != 2
        || j.feld("manifests").is_some()
    {
        return None;
    }
    let mut teile = vec![bestandteil(j.feld("config")?)?];
    let mut modell = false;
    for schicht in j.feld("layers")?.liste()? {
        modell |= schicht.feld("mediaType")?.text()? == "application/vnd.ollama.image.model";
        teile.push(bestandteil(schicht)?);
    }
    modell.then_some(teile)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ureq::{Body, http::Response};

    fn muster() -> String {
        let hash = "a".repeat(64);
        format!(
            r#"{{"schemaVersion":2,"config":{{"digest":"sha256:{hash}","size":20}},"layers":[{{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:{hash}","size":37000000000}}]}}"#
        )
    }

    #[test]
    fn download_ohne_kopf_nur_mit_vollstaendiger_freigabe() {
        let text = muster();
        let digest = sha256_hex(text.as_bytes());
        let ohne = |s: &str| Response::new(Body::builder().data(s.to_owned()));
        assert!(pruefen(ohne(&text), &digest).is_ok());
        assert!(pruefen(ohne(&text), &digest[..12]).is_err());
        assert!(pruefen(ohne(&format!("{text}\n")), &digest).is_err());
    }

    #[test]
    fn download_prueft_kopf_und_freigabe_getrennt() -> Result<(), ureq::http::Error> {
        let text = muster();
        let digest = sha256_hex(text.as_bytes());
        let kopf = format!("sha256:{digest}");
        let mit = |wert: &str| {
            Response::builder()
                .header("Docker-Content-Digest", wert)
                .body(Body::builder().data(text.clone()))
        };
        let doppelt = Response::builder()
            .header("Docker-Content-Digest", &kopf)
            .header("Docker-Content-Digest", &kopf)
            .body(Body::builder().data(text.clone()))?;
        assert!(pruefen(doppelt, &digest).is_err());
        let falsch = "0".repeat(64);
        assert!(pruefen(mit(&format!("sha256:{falsch}"))?, &digest).is_err());
        assert!(pruefen(mit(&kopf)?, &falsch).is_err());
        assert!(pruefen(mit(&kopf)?, &digest).is_ok());
        Ok(())
    }

    #[test]
    fn originalbytes_und_alle_bestandteile_zaehlen() -> Result<(), ureq::http::Error> {
        let text = muster();
        let digest = sha256_hex(text.as_bytes());
        let antwort = |inhalt: String| {
            Response::builder()
                .header("Docker-Content-Digest", format!("sha256:{digest}"))
                .body(Body::builder().data(inhalt))
        };
        assert!(auswerten(antwort(format!("{text}\n"))?).is_err());
        let paket = auswerten(antwort(text)?).map(|p| (p.digest, p.bytes));
        assert_eq!(paket, Ok((digest, 37_000_000_020)));
        Ok(())
    }

    #[test]
    fn unbrauchbare_antworten_abweisen() -> Result<(), ureq::http::Error> {
        let text = muster();
        for falsch in [
            text.replace("image.model", "image.license"),
            text.replace("sha256:", "sha256:x"),
            text.replace("37000000000", &u64::MAX.to_string()),
            text.replace(r#""size":20"#, r#""size":20,"size":21"#),
            text.replace("37000000000", "0"),
            text.replace("layers", "manifests"),
            format!("{text}{}", " ".repeat(65_536)),
        ] {
            assert!(auswerten(Response::new(Body::builder().data(falsch))).is_err());
        }
        let umleitung = Response::builder()
            .status(302)
            .body(Body::builder().data(text))?;
        assert!(auswerten(umleitung).is_err());
        Ok(())
    }

    #[test]
    fn eine_karte_ohne_geraetekennung_ausgeben() {
        let text = speicher(r#"{"p40":"GPU-vertraulich","frei_mib":24576}"#);
        assert!(text.contains("Tesla P40") && text.contains("24576 MiB"));
        assert!(!text.contains("GPU-vertraulich"));
        assert!(speicher(r#"{"frei_mib":null}"#).contains("unbekannt"));
    }

    #[test]
    fn freie_modellnamen_sind_keine_modellklasse() {
        let tag = format!("qwen4:{TAG}");
        assert_ne!(GROSS.0, tag);
        assert_ne!(KLEIN.0, tag);
        assert!(super::super::vorgabe(&tag).is_err());
        assert!(super::super::vorgabe("qwen4").is_err());
    }
}
