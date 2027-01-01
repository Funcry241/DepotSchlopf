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

pub(in crate::lokal::messung) fn stand(eingang: &Path, paket: &Paket) -> Ergebnis<(u64, bool)> {
    if !meta(eingang)?.is_some_and(|m| m.is_dir()) {
        return Err("Eingang fehlt");
    }
    let mut offen = vec![eingang.to_owned()];
    let mut geladen = 0_u64;
    let mut manifest = false;
    let mut ganz = 0_usize;
    while let Some(dir) = offen.pop() {
        for eintrag in fs::read_dir(&dir).map_err(|_| "Eingang nicht lesbar")? {
            let pfad = eintrag.map_err(|_| "Eingang nicht lesbar")?.path();
            let m = meta(&pfad)?.ok_or("Eingang geändert")?;
            let rel = pfad.strip_prefix(eingang).map_err(|_| "Fremdpfad")?;
            if m.is_dir() {
                if rel.components().count() > 5
                    || !(rel.starts_with("manifests") || rel == Path::new("blobs"))
                {
                    return Err("Fremdordner im Eingang");
                }
                offen.push(pfad);
            } else if rel.starts_with("manifests") {
                if manifest
                    || m.len() > 65536
                    || depot_kern::abdruck::sha256_hex(&fs::read(&pfad).map_err(|_| "Manifest")?)
                        != paket.digest
                {
                    return Err("Fremdes Manifest im Eingang");
                }
                manifest = true;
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
        fs::create_dir(p.join("manifests"))?;
        fs::write(p.join("manifests/tag"), b"Manifest")?;
        assert_eq!(stand(&p, &paket), Ok((8, true)));
        fs::write(p.join("manifests/tag"), b"fremd")?;
        assert!(stand(&p, &paket).is_err());
        fs::create_dir(ziel.join("modelle"))?;
        assert!(frei(&ziel).is_err());
        drop(lock);
        fs::remove_dir_all(ziel)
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
