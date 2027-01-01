//! Der Vermerk und die Sperre liegen außerhalb des von Ollama verwalteten Eingangs.
use super::{Ergebnis, MINIMUM, Path, fs, qwen4::Paket};
use std::io::{ErrorKind, Write as _};

pub(in crate::lokal::messung) fn meta(p: &Path) -> Ergebnis<Option<fs::Metadata>> {
    let m = match fs::symlink_metadata(p) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Pfad nicht prüfbar"),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if m.file_attributes() & 0x400 != 0 {
            return Err("Verknüpfung in der Testablage");
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if m.is_file() && m.nlink() != 1 {
            return Err("Mehrfach verknüpfte Datei");
        }
    }
    if !m.is_file() && !m.is_dir() {
        return Err("Sonderpfad in der Testablage");
    }
    Ok(Some(m))
}

pub(in crate::lokal::messung) fn ordner(p: &Path) -> Ergebnis<()> {
    match meta(p)? {
        Some(m) if m.is_dir() => Ok(()),
        Some(_) => Err("Testordner belegt"),
        None => fs::create_dir(p).map_err(|_| "Testordner nicht angelegt"),
    }
}

pub(super) fn frei(ziel: &Path) -> Ergebnis<()> {
    if meta(&ziel.join("modelle"))?.is_some() {
        return Err("Testablage bereits vorhanden");
    }
    Ok(())
}

pub(in crate::lokal::messung) fn sperren(ziel: &Path) -> Ergebnis<fs::File> {
    let pfad = ziel.join("download.lock");
    if meta(&pfad)?.is_some_and(|m| !m.is_file()) {
        return Err("Sperrdatei");
    }
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(pfad)
        .map_err(|_| "Sperrdatei")?;
    lock.try_lock().map_err(|_| "Download bereits aktiv")?;
    Ok(lock)
}

pub(super) fn binden(ziel: &Path, sha: &str) -> Ergebnis<()> {
    let pfad = ziel.join("eingang.sha256");
    let eingang = ziel.join("eingang");
    if let Some(m) = meta(&pfad)? {
        if !m.is_file() || m.len() != 64 || fs::read(&pfad).ok().as_deref() != Some(sha.as_bytes())
        {
            return Err("Früherer Eingang gehört zu einem anderen Modellabdruck");
        }
    } else {
        if meta(&eingang)?.is_some() {
            return Err("Eingang ohne bestätigten Abdruck. Keine Änderung.");
        }
        let mut f = fs::File::create_new(pfad).map_err(|_| "Abdruckvermerk")?;
        f.write_all(sha.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(|_| "Abdruckvermerk")?;
    }
    ordner(&eingang)
}

pub(super) fn platz(frei: u64, geladen: u64, bytes: u64) -> Ergebnis<()> {
    let rest = bytes
        .checked_sub(geladen)
        .ok_or("Eingang größer als Paket")?;
    if frei.saturating_add(geladen) < MINIMUM
        || frei.checked_sub(rest).is_none_or(|n| n < 5_000_000_000)
    {
        return Err(
            "45 GB einschließlich vorhandener Daten und 5 GB Reserve nach Abschluss erforderlich",
        );
    }
    Ok(())
}

pub(in crate::lokal::messung) const ALT_PFAD: &str = "manifests/registry.ollama.ai/library";
pub(in crate::lokal::messung) const V2_PFAD: &str = "manifests-v2/ollama.com/library";

// Ollama 0.40.21 schreibt unter Windows das Original als V2-Datei und als Blob.
// Der alte Name darf zusätzlich genau auf dieses Manifest als letzte Schicht verweisen.
fn anker(original: &[u8], alt: &[u8], digest: &str) -> bool {
    use depot_kern::json::{self, Json};
    let lesen = |b: &[u8]| std::str::from_utf8(b).ok().and_then(|s| json::lies(s).ok());
    let (Some(mut erwartet), Some(gefunden)) = (lesen(original), lesen(alt)) else {
        return false;
    };
    let Json::Objekt(felder) = &mut erwartet else {
        return false;
    };
    let Some((_, Json::Liste(teile))) = felder.iter_mut().find(|(k, _)| k == "layers") else {
        return false;
    };
    let schicht = format!(
        r#"{{"mediaType":"application/vnd.docker.distribution.manifest.v2+json","digest":"sha256:{digest}","size":{}}}"#,
        original.len()
    );
    let Ok(eintrag) = json::lies(&schicht) else {
        return false;
    };
    teile.push(eintrag);
    erwartet == gefunden
}

// Go os.CreateTemp ersetzt den Stern durch eine dezimale uint32 ohne Füllzeichen.
fn temporaer(pfad: &Path) -> bool {
    pfad.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix(".gguf-metadata-"))
        .and_then(|n| n.strip_suffix(".tmp"))
        .is_some_and(|n| n.parse::<u32>().is_ok_and(|zahl| zahl.to_string() == n))
}

// /api/tags legt für GGUF-Modell und Projektor einen Cache an. Er ist
// weder Nutzlast noch Nachweis für die Vollständigkeit des Downloads.
fn metadaten(pfad: &Path, manifest: &[u8]) -> Ergebnis<()> {
    use depot_kern::json::{self, Json};
    let fehler = "Fremde Metadaten im Eingang";
    let name = pfad
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_prefix("sha256-"))
        .and_then(|n| n.strip_suffix(".json"))
        .ok_or(fehler)?;
    let digest = format!("sha256:{name}");
    let m = json::lies(std::str::from_utf8(manifest).map_err(|_| fehler)?).map_err(|_| fehler)?;
    let schichten = m.feld("layers").and_then(Json::liste).ok_or(fehler)?;
    if !schichten.iter().any(|teil| {
        matches!(
            teil.feld("mediaType").and_then(Json::text),
            Some("application/vnd.ollama.image.model" | "application/vnd.ollama.image.projector")
        ) && teil.feld("digest").and_then(Json::text) == Some(digest.as_str())
    }) {
        return Err(fehler);
    }
    let text = fs::read_to_string(pfad).map_err(|_| fehler)?;
    let cache = json::lies(&text).map_err(|_| fehler)?;
    let Json::Objekt(felder) = &cache else {
        return Err(fehler);
    };
    if felder.len() > 3 || cache.feld("kv").is_none() || cache.doppelte_felder() {
        return Err(fehler);
    }
    for (k, v) in felder {
        match (k.as_str(), v) {
            ("kv", Json::Objekt(_))
            | ("ollama_version", Json::Text(_))
            | ("omitted", Json::Liste(_)) => {}
            _ => return Err(fehler),
        }
    }
    Ok(())
}

fn manifeststand(
    original: Option<&[u8]>,
    legacy: Option<&[u8]>,
    manifest_blob: bool,
    digest: &str,
    cache: &[std::path::PathBuf],
) -> Ergebnis<bool> {
    let manifest = match (original, legacy) {
        (Some(bytes), alt) => {
            if let Some(a) = alt
                && a != bytes
                && !anker(bytes, a, digest)
            {
                return Err("Fremder Kompatibilitätsvermerk");
            }
            manifest_blob
        }
        (None, Some(a)) => {
            if depot_kern::abdruck::sha256_hex(a) != digest {
                return Err("Fremdes Manifest im Eingang");
            }
            true
        }
        (None, None) => false,
    };
    for pfad in cache {
        let bytes = original.or(legacy).ok_or("Metadaten ohne Manifest")?;
        metadaten(pfad, bytes)?;
    }
    Ok(manifest)
}

pub(in crate::lokal::messung) fn stand(eingang: &Path, paket: &Paket) -> Ergebnis<(u64, bool)> {
    if !meta(eingang)?.is_some_and(|m| m.is_dir()) {
        return Err("Eingang fehlt");
    }
    let mut offen = vec![eingang.to_owned()];
    let mut geladen = 0_u64;
    let name = super::super::NEU.replace(':', "/");
    let alt = Path::new(ALT_PFAD).join(&name);
    let neu = Path::new(V2_PFAD).join(name);
    let blob = Path::new("blobs").join(format!("sha256-{}", paket.digest));
    let mut original = None;
    let mut legacy = None;
    let mut manifest_blob = false;
    let mut cache = Vec::new();
    let mut ganz = 0_usize;
    while let Some(dir) = offen.pop() {
        for eintrag in fs::read_dir(&dir).map_err(|_| "Eingang nicht lesbar")? {
            let pfad = eintrag.map_err(|_| "Eingang nicht lesbar")?.path();
            let m = meta(&pfad)?.ok_or("Eingang geändert")?;
            let rel = pfad.strip_prefix(eingang).map_err(|_| "Fremdpfad")?;
            if m.is_dir() {
                if !(alt.starts_with(rel) && alt != rel
                    || neu.starts_with(rel) && neu != rel
                    || rel == Path::new("metadata")
                    || rel == Path::new("blobs"))
                {
                    return Err("Fremdordner im Eingang");
                }
                offen.push(pfad);
            } else if rel.parent() == Some(Path::new("metadata")) {
                if m.len() > 4 * 1024 * 1024 {
                    return Err("Unerwartete Metadaten im Eingang");
                }
                if temporaer(&pfad) {
                    continue;
                }
                if cache.len() >= paket.teile.len() {
                    return Err("Unerwartete Metadaten im Eingang");
                }
                cache.push(pfad);
            } else if rel == alt || rel == neu || rel == blob {
                if m.len() > 65536 {
                    return Err("Manifest zu groß");
                }
                let bytes = fs::read(&pfad).map_err(|_| "Manifest")?;
                if rel == alt {
                    legacy = Some(bytes);
                } else if depot_kern::abdruck::sha256_hex(&bytes) != paket.digest {
                    return Err("Fremdes Manifest im Eingang");
                } else if rel == neu {
                    original = Some(bytes);
                } else {
                    manifest_blob = true;
                }
            } else if rel.parent() == Some(Path::new("blobs")) {
                let name = rel
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or("Dateiname")?;
                let (blob, teil) = name
                    .split_once("-partial")
                    .map_or((name, None), |(a, b)| (a, Some(b)));
                let (_, max) = paket
                    .teile
                    .iter()
                    .find(|(hash, _)| hash == blob)
                    .ok_or("Fremder Blob im Eingang")?;
                match teil {
                    None if m.len() == *max => ganz = ganz.saturating_add(1),
                    Some("") if m.len() <= *max => {}
                    // Ollamas kleine Teilvermerke sind keine Nutzdaten.
                    Some(n)
                        if n.strip_prefix('-')
                            .is_some_and(|s| s.parse::<u32>().is_ok())
                            && m.len() <= 65536 =>
                    {
                        continue;
                    }
                    _ => return Err("Unpassender Paketbestandteil"),
                }
                geladen = geladen.checked_add(m.len()).ok_or("Eingang zu groß")?;
            } else {
                return Err("Fremddatei im Eingang");
            }
        }
    }
    let manifest = manifeststand(
        original.as_deref(),
        legacy.as_deref(),
        manifest_blob,
        &paket.digest,
        &cache,
    )?;
    if geladen > paket.bytes {
        return Err("Eingang größer als Paket");
    }
    Ok((
        geladen,
        manifest && ganz == paket.teile.len() && geladen == paket.bytes,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Error};
    #[test]
    fn platz_mit_rest_und_reserve() {
        const PAKET: u64 = 37_000_000_000;
        assert!(platz(36_000_000_000, 10_000_000_000, PAKET).is_ok());
        assert!(platz(30_000_000_000, 5_000_000_000, PAKET).is_err());
        assert!(platz(44_999_999_999, 0, PAKET).is_err());
        assert!(platz(MINIMUM, 0, PAKET).is_ok());
        assert!(platz(MINIMUM, PAKET + 1, PAKET).is_err());
        assert!(platz(MINIMUM, 0, 40_000_000_001).is_err());
        assert!(platz(MINIMUM, 0, 40_000_000_000).is_ok());
    }
    #[test]
    fn gleiche_ablage_fortsetzen_und_vollstaendigkeit_erkennen() -> io::Result<()> {
        let ziel = std::env::temp_dir().join(format!("qwen4-ablage-{}", std::process::id()));
        fs::create_dir(&ziel)?;
        let lock = sperren(&ziel).map_err(Error::other)?;
        assert!(sperren(&ziel).is_err());
        let p = ziel.join("eingang");
        let digest = depot_kern::abdruck::sha256_hex(b"Manifest");
        let paket = Paket {
            digest: digest.clone(),
            bytes: 8,
            teile: vec![("sha256-abc".to_owned(), 8)],
        };
        binden(&ziel, &digest).map_err(Error::other)?;
        let blobs = p.join("blobs");
        fs::create_dir(&blobs)?;
        let teil = blobs.join("sha256-abc-partial");
        fs::write(&teil, b"halb")?;
        fs::write(blobs.join("sha256-abc-partial-0"), b"Vermerk")?;
        assert!(binden(&ziel, &"f".repeat(64)).is_err());
        assert_eq!(fs::read(&teil)?, b"halb");
        binden(&ziel, &digest).map_err(Error::other)?;
        assert_eq!(stand(&p, &paket), Ok((4, false)));
        fs::write(&teil, b"komplett")?;
        fs::rename(&teil, blobs.join("sha256-abc"))?;
        assert_eq!(stand(&p, &paket), Ok((8, false)));
        let alt = p
            .join(ALT_PFAD)
            .join(super::super::super::NEU.replace(':', "/"));
        fs::create_dir_all(alt.parent().ok_or_else(|| Error::other("Pfad"))?)?;
        fs::write(&alt, b"Manifest")?;
        assert_eq!(stand(&p, &paket), Ok((8, true)));
        fs::write(&alt, b"fremd")?;
        assert!(stand(&p, &paket).is_err());
        fs::create_dir(ziel.join("modelle"))?;
        assert!(frei(&ziel).is_err());
        drop(lock);
        fs::remove_dir_all(ziel)
    }
    #[test]
    fn windows_v2_original_blob_und_kompatibilitaet() -> io::Result<()> {
        let p = std::env::temp_dir().join(format!("qwen4-v2-{}", std::process::id()));
        fs::create_dir(&p)?;
        let name = super::super::super::NEU.replace(':', "/");
        let alt = p.join(ALT_PFAD).join(&name);
        let neu = p.join(V2_PFAD).join(&name);
        for basis in [ALT_PFAD, V2_PFAD] {
            fs::create_dir_all(p.join(basis).join("qwen4"))?;
        }
        let text = r#"{"schemaVersion":2,"layers":[{"size":4}],"format":"gguf"}"#;
        let digest = depot_kern::abdruck::sha256_hex(text.as_bytes());
        let vermerk = format!(
            r#"{{"schemaVersion":2,"layers":[{{"size":4}},{{"mediaType":"application/vnd.docker.distribution.manifest.v2+json","digest":"sha256:{digest}","size":{}}}],"format":"gguf"}}"#,
            text.len()
        );
        let blob = p.join(format!("blobs/sha256-{digest}"));
        let paket = Paket {
            digest,
            bytes: 4,
            teile: vec![("sha256-abc".to_owned(), 4)],
        };
        fs::create_dir(p.join("blobs"))?;
        fs::write(p.join("blobs/sha256-abc"), "gguf")?;
        fs::write(&neu, text)?;
        fs::write(&alt, &vermerk)?;
        assert_eq!(stand(&p, &paket), Ok((4, false)));
        fs::write(&blob, text)?;
        assert_eq!(stand(&p, &paket), Ok((4, true)));
        fs::write(&alt, vermerk.replace("gguf", "fremd"))?;
        assert!(stand(&p, &paket).is_err());
        fs::write(&alt, text)?;
        fs::write(&neu, "falsch")?;
        assert!(stand(&p, &paket).is_err());
        fs::write(&neu, text)?;
        fs::write(&blob, "falsch")?;
        assert!(stand(&p, &paket).is_err());
        fs::remove_dir_all(p)
    }
    #[test]
    fn ollama_cache_nur_fuer_modell_und_projektor_ohne_nutzbytes() -> io::Result<()> {
        let p = std::env::temp_dir().join(format!("qwen4-metadata-{}", std::process::id()));
        fs::create_dir(&p)?;
        let dir = p.join("metadata");
        fs::create_dir(&dir)?;
        let basis = p.join(V2_PFAD).join("qwen4");
        fs::create_dir_all(&basis)?;
        let blobs = p.join("blobs");
        fs::create_dir(&blobs)?;
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let text = format!(
            r#"{{"layers":[{{"mediaType":"application/vnd.ollama.image.model","digest":"sha256:{a}"}},{{"mediaType":"application/vnd.ollama.image.projector","digest":"sha256:{b}"}}]}}"#
        );
        let digest = depot_kern::abdruck::sha256_hex(text.as_bytes());
        fs::write(basis.join("35b-a3b-q4_K_M"), &text)?;
        fs::write(blobs.join(format!("sha256-{digest}")), &text)?;
        let paket = Paket {
            digest,
            bytes: 8,
            teile: vec![(format!("sha256-{a}"), 4), (format!("sha256-{b}"), 4)],
        };
        let rest = dir.join(".gguf-metadata-4294967295.tmp");
        fs::write(&rest, b"{")?;
        assert_eq!(stand(&p, &paket), Ok((0, false)));
        let json = r#"{"ollama_version":"0.40.21","kv":{"general.architecture":"llama"}}"#;
        for (name, _) in &paket.teile {
            fs::write(dir.join(format!("{name}.json")), json)?;
        }
        assert_eq!(stand(&p, &paket), Ok((0, false)));
        for (name, _) in &paket.teile {
            fs::write(blobs.join(name), "GGUF")?;
        }
        assert_eq!(stand(&p, &paket), Ok((8, true)));
        assert_eq!(fs::read(&rest)?, b"{");
        let manifest = basis.join("35b-a3b-q4_K_M");
        fs::write(&manifest, "falsch")?;
        assert_eq!(stand(&p, &paket), Err("Fremdes Manifest im Eingang"));
        fs::write(&manifest, &text)?;
        fs::File::create(&rest)?.set_len(4 * 1024 * 1024 + 1)?;
        assert!(stand(&p, &paket).is_err());
        fs::remove_file(&rest)?;
        for n in ["", "+1", "01", "4294967296", "a", "1.tmp"] {
            let fremd = dir.join(format!(".gguf-metadata-{n}.tmp"));
            fs::write(&fremd, "{}")?;
            assert!(stand(&p, &paket).is_err());
            assert_eq!(fs::read(&fremd)?, b"{}");
            fs::remove_file(fremd)?;
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&manifest, &rest)?;
            assert!(stand(&p, &paket).is_err());
            fs::remove_file(&rest)?;
            fs::hard_link(&manifest, &rest)?;
            assert!(stand(&p, &paket).is_err());
            fs::remove_file(&rest)?;
        }
        let datei = dir.join(format!("sha256-{a}.json"));
        fs::write(&datei, "{}")?;
        assert!(stand(&p, &paket).is_err());
        fs::remove_file(datei)?;
        let fremd = dir.join(format!("sha256-{}.json", "c".repeat(64)));
        fs::write(&fremd, json)?;
        assert!(stand(&p, &paket).is_err());
        fs::remove_file(fremd)?;
        fs::create_dir(dir.join("fremd"))?;
        assert_eq!(stand(&p, &paket), Err("Fremdordner im Eingang"));
        fs::remove_dir_all(p)
    }
    #[cfg(unix)]
    #[test]
    fn link_im_eingang_sperrt_auch_ohne_ziel() -> io::Result<()> {
        let p = std::env::temp_dir().join(format!("qwen4-link-{}", std::process::id()));
        fs::create_dir(&p)?;
        std::os::unix::fs::symlink(p.join("fehlt"), p.join("blobs"))?;
        let paket = Paket {
            digest: String::new(),
            bytes: 100,
            teile: vec![],
        };
        assert!(stand(&p, &paket).is_err());
        fs::remove_dir_all(p)
    }
}
