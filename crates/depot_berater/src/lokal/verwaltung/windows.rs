use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::time::Duration;

use super::{datei_hash, lesen, ordner, programm, speichern, version};

const ASSET: &str = "ollama-windows-amd64.zip";
const ASSET_MAX: u64 = 4 * 1024 * 1024 * 1024;
pub(super) const STARTVERSION: &str = "v0.40.21";
pub(super) const STARTHASH: &str =
    "fa72024c5efea1161a595d09838e045f2a100feb8ab0c01f4d5b3c9d92c64130";

fn schreibfehler(fehler: io::ErrorKind) -> &'static str {
    if fehler == io::ErrorKind::StorageFull {
        "platz"
    } else {
        "installation"
    }
}

fn herunterladen(pfad: &Path) -> Result<(), &'static str> {
    let mut url =
        format!("https://github.com/ollama/ollama/releases/download/{STARTVERSION}/{ASSET}");
    let agent = super::super::agent(Duration::from_secs(25 * 60));
    let offset = match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() && m.len() <= ASSET_MAX => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Ok(_) | Err(_) => return Err("installation"),
    };
    for _ in 0..3 {
        let c = agent.get(&url).header("User-Agent", "DepotSchlopf");
        let r = if offset > 0 {
            c.header("Range", format!("bytes={offset}-")).call()
        } else {
            c.call()
        }
        .map_err(|_| "laden")?;
        match r.status().as_u16() {
            200 | 206 => return speichere_download(r, pfad, offset),
            416 if offset > 0 => return Ok(()), // Ein vollständiger Teil wird anschließend gehasht.
            _ => {}
        }
        let weiter = r
            .headers()
            .get("Location")
            .and_then(|h| h.to_str().ok())
            .ok_or("laden")?;
        if !r.status().is_redirection() || !asset_host(weiter) {
            return Err("laden");
        }
        weiter.clone_into(&mut url);
    }
    Err("laden")
}

fn asset_host(url: &str) -> bool {
    url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn speichere_download(
    r: ureq::http::Response<ureq::Body>,
    pfad: &Path,
    offset: u64,
) -> Result<(), &'static str> {
    let laenge = r
        .headers()
        .get("Content-Length")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .ok_or("laden")?;
    let teil = r.status().as_u16() == 206;
    let erwartetes_ende = if teil {
        let bereich = r
            .headers()
            .get("Content-Range")
            .and_then(|h| h.to_str().ok())
            .ok_or("laden")?;
        download_ende(bereich, offset, laenge).ok_or("laden")?
    } else {
        laenge
    };
    if erwartetes_ende > ASSET_MAX {
        return Err("laden");
    }
    let mut reader = r.into_body().into_reader().take(laenge.saturating_add(1));
    let mut f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(teil)
        .truncate(!teil)
        .open(pfad)
        .map_err(|e| schreibfehler(e.kind()))?;
    let ergebnis = (|| {
        let mut stand = super::transfer::Stand::default();
        let anfang = erwartetes_ende.saturating_sub(laenge);
        stand.melden(anfang, erwartetes_ende);
        let mut geschrieben = 0u64;
        let mut block = vec![0; 128 * 1024];
        loop {
            let n = reader.read(&mut block).map_err(|_| "laden")?;
            if n == 0 {
                break;
            }
            geschrieben = geschrieben.saturating_add(u64::try_from(n).map_err(|_| "laden")?);
            if geschrieben > laenge {
                return Err("laden");
            }
            f.write_all(block.get(..n).ok_or("laden")?)
                .map_err(|e| schreibfehler(e.kind()))?;
            stand.melden(anfang.saturating_add(geschrieben), erwartetes_ende);
        }
        if geschrieben != laenge {
            return Err("laden");
        }
        f.sync_all().map_err(|e| schreibfehler(e.kind()))
    })();
    drop(f);
    if ergebnis == Err("platz") {
        let _ = fs::remove_file(pfad);
    }
    ergebnis
}

fn download_ende(bereich: &str, offset: u64, laenge: u64) -> Option<u64> {
    let (daten, gesamt) = bereich.strip_prefix("bytes ")?.split_once('/')?;
    let (beginn, ende) = daten.split_once('-')?;
    let gesamt = gesamt.parse::<u64>().ok()?;
    (beginn.parse::<u64>().ok()? == offset
        && ende.parse::<u64>().ok()?.checked_add(1)? == gesamt
        && offset.checked_add(laenge)? == gesamt)
        .then_some(gesamt)
}

fn archiv_pruefen(zip: &Path) -> Result<(), &'static str> {
    if datei_hash(zip)? == STARTHASH {
        Ok(())
    } else {
        Err("integritaet")
    }
}

fn ordner_sicher(pfad: &Path) -> Result<(), &'static str> {
    if fs::symlink_metadata(pfad).is_ok_and(|m| !m.is_dir() || m.file_type().is_symlink()) {
        return Err("installation");
    }
    fs::create_dir_all(pfad).map_err(|_| "platz")
}

fn staging_leeren(pfad: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {
            fs::remove_dir_all(pfad).map_err(|_| "installation")
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) | Err(_) => Err("installation"),
    }
}

pub(super) fn bereitstellen(
    daten: &Path,
    bisher: Option<&str>,
) -> Result<Option<String>, &'static str> {
    if !cfg!(target_arch = "x86_64") {
        return Err("plattform");
    }
    if bisher
        .and_then(version)
        .is_some_and(|alt| version(STARTVERSION).is_none_or(|v| v <= alt))
    {
        return Ok(None);
    }
    if programm(daten, STARTVERSION).is_some() {
        return Ok(Some(STARTVERSION.into()));
    }
    if lesen(daten, "archiv-abgelehnt").as_deref() == Some(STARTHASH) {
        return Err("integritaet");
    }
    let root = ordner(daten);
    let stage = root.join("staging");
    staging_leeren(&stage)?;
    ordner_sicher(&stage)?;
    let zip = root.join(format!("{STARTVERSION}.part"));
    let entpackt = stage.join("inhalt");
    let ergebnis = (|| {
        herunterladen(&zip)?;
        if let Err(fehler) = archiv_pruefen(&zip) {
            if fehler == "integritaet" {
                let _ = speichern(daten, "archiv-abgelehnt", STARTHASH);
                let _ = fs::remove_file(&zip);
            }
            return Err(fehler);
        }
        ordner_sicher(&entpackt)?;
        #[cfg(windows)]
        super::super::prozess::entpacken(&zip, &entpackt)?;
        let exe = entpackt.join("ollama.exe");
        if !fs::symlink_metadata(&exe).is_ok_and(|m| m.is_file()) {
            return Err("installation");
        }
        let exe_hash = datei_hash(&exe)?;
        fs::write(entpackt.join("fertig"), format!("{STARTHASH};{exe_hash}"))
            .map_err(|e| schreibfehler(e.kind()))?;
        fs::rename(&entpackt, root.join(STARTVERSION)).map_err(|_| "installation")?;
        let _ = fs::remove_file(&zip);
        Ok(Some(STARTVERSION.into()))
    })();
    let _ = staging_leeren(&stage);
    if ergebnis.as_ref().is_err_and(|e| *e == "platz") {
        let _ = fs::remove_file(&zip);
    }
    ergebnis
}

pub(super) fn alte_laufzeiten(daten: &Path, aktiv: &str, fallback: Option<&str>) {
    if let Ok(eintraege) = fs::read_dir(ordner(daten)) {
        for e in eintraege.flatten() {
            let name = e.file_name();
            if let Some(tag) = name.to_str()
                && tag != aktiv
                && Some(tag) != fallback
                && programm(daten, tag).is_some()
            {
                let _ = staging_leeren(&e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_erlaubt_nur_offizielle_asset_hosts() {
        assert!(asset_host(
            "https://release-assets.githubusercontent.com/file"
        ));
        assert!(asset_host("https://objects.githubusercontent.com/file"));
        for fremd in [
            "http://objects.githubusercontent.com/file",
            "https://objects.githubusercontent.com.example.org/file",
            "https://objects.githubusercontent.com@example.org/file",
            "https://127.0.0.1/file",
        ] {
            assert!(!asset_host(fremd));
        }
    }

    #[test]
    fn vollen_datentraeger_eindeutig_melden() {
        assert_eq!(schreibfehler(io::ErrorKind::StorageFull), "platz");
        assert_eq!(
            schreibfehler(io::ErrorKind::PermissionDenied),
            "installation"
        );
    }

    #[test]
    fn falscher_archiv_hash_wird_abgelehnt() -> Result<(), String> {
        let pfad =
            std::env::temp_dir().join(format!("depot-ollama-hash-{}.zip", std::process::id()));
        fs::write(&pfad, b"fremdes Archiv").map_err(|e| e.to_string())?;
        let ergebnis = archiv_pruefen(&pfad);
        fs::remove_file(pfad).map_err(|e| e.to_string())?;
        assert_eq!(ergebnis, Err("integritaet"));
        Ok(())
    }

    #[test]
    fn fortsetzung_erfordert_den_exakten_rest_des_archivs() {
        assert_eq!(download_ende("bytes 5-9/10", 5, 5), Some(10));
        assert_eq!(download_ende("bytes 4-9/10", 5, 5), None);
        assert_eq!(download_ende("bytes 5-8/10", 5, 4), None);
        assert_eq!(download_ende("bytes 5-9/10", 5, 6), None);
        // Hält die plattformneutrale Installationslogik auch in Linux-Prüfläufen typgeprüft.
        assert!(!std::hint::black_box(STARTVERSION).is_empty());
        std::hint::black_box(bereitstellen);
        std::hint::black_box(alte_laufzeiten);
    }
}
