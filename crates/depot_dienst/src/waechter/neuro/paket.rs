//! Einmalige Übernahme aus Downloads. Der private Prüfstand bleibt auch nach
//! dem Aufräumen des Downloadordners verfügbar. Kein Suchen im Projektbaum.
use super::{PAKET, SHA, lesen, melde, sha256_hex};
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

const MAX: u64 = 1024 * 1024;

pub(super) fn laden(wurzel: &Path, root: &Path) -> io::Result<Option<Vec<u8>>> {
    let downloads = std::env::var_os("USERPROFILE")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("Downloads"));
    let ergebnis = holen(root, downloads.as_deref(), SHA);
    match &ergebnis {
        Ok(Some(_)) => {}
        Ok(None) => melde(
            wurzel,
            "P7 fehlt. DepotSchlopf-Neuro2026-P7.zip unverändert in Downloads ablegen und DepotSchlopf neu starten.",
        ),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            melde(wurzel, "P7: Paketabdruck weicht ab. Modellbau gesperrt.");
        }
        Err(_) => melde(
            wurzel,
            "P7: Privates Paket nicht lesbar oder nicht sicher übernehmbar.",
        ),
    }
    ergebnis
}

fn holen(root: &Path, downloads: Option<&Path>, soll: &str) -> io::Result<Option<Vec<u8>>> {
    let ziel = root.join(PAKET);
    // Ein abweichendes privates Archiv niemals durch eine andere Kopie ersetzen.
    if let Some(bytes) = datei(&ziel)? {
        return geprueft(bytes, soll).map(Some);
    }
    let Some(ort) = downloads else {
        return Ok(None);
    };
    // Nur die geläufigen Browser-Vervielfältigungen, keine Verzeichnisauflistung.
    let stamm = PAKET.trim_end_matches(".zip");
    let namen = std::iter::once(PAKET.to_owned())
        .chain((1..=9).flat_map(|n| [format!("{stamm}({n}).zip"), format!("{stamm} ({n}).zip")]));
    let mut fehler = None;
    for name in namen {
        // Ein unvollständiger oder gesperrter Download kann neben einer
        // vollständigen Browserkopie liegen. Nur geprüfte Bytes übernehmen.
        let bytes = match datei(&ort.join(name))
            .and_then(|teil| teil.map(|inhalt| geprueft(inhalt, soll)).transpose())
        {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(e) => {
                fehler.get_or_insert(e);
                continue;
            }
        };
        fs::create_dir_all(root)?;
        let neu = root.join(crate::neues_token());
        let mut f = fs::File::create_new(&neu)?;
        let kopie = (|| {
            f.write_all(&bytes)?;
            f.sync_all()?;
            drop(f);
            // Vollständige lokale Kopie veröffentlichen, niemals ein
            // zwischenzeitlich entstandenes Ziel überschreiben.
            fs::hard_link(&neu, &ziel)
        })();
        let _ = fs::remove_file(neu);
        kopie?;
        return geprueft(lesen(&ziel, MAX)?, soll).map(Some);
    }
    fehler.map_or(Ok(None), Err)
}

fn datei(pfad: &Path) -> io::Result<Option<Vec<u8>>> {
    match lesen(pfad, MAX) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn fremd() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "P7-Paket weicht vom geprüften Stand ab",
    )
}

fn geprueft(bytes: Vec<u8>, soll: &str) -> io::Result<Vec<u8>> {
    if sha256_hex(&bytes) == soll {
        Ok(bytes)
    } else {
        Err(fremd())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn download_einmal_pruefen_und_privates_exemplar_immer_wieder_pruefen() -> io::Result<()> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let root = ort.join("privat");
        let dl = ort.join("Downloads");
        fs::create_dir_all(&dl)?;
        let bytes = b"Beispielpaket";
        let soll = sha256_hex(bytes);
        assert!(holen(&root, Some(&dl), &soll)?.is_none());
        fs::write(dl.join(PAKET), "abweichend")?;
        assert!(holen(&root, Some(&dl), &soll).is_err());
        assert!(!root.exists());
        fs::write(dl.join("DepotSchlopf-Neuro2026-P7 (1).zip"), bytes)?;
        assert_eq!(
            holen(&root, Some(&dl), &soll)?.as_deref(),
            Some(bytes.as_slice())
        );
        fs::remove_dir_all(&dl)?;
        assert_eq!(
            holen(&root, None, &soll)?.as_deref(),
            Some(bytes.as_slice())
        );
        fs::write(root.join(PAKET), "verändert")?;
        fs::create_dir(&dl)?;
        fs::write(dl.join(PAKET), bytes)?;
        assert!(holen(&root, Some(&dl), &soll).is_err());
        assert_eq!(fs::read(root.join(PAKET))?, "verändert".as_bytes());
        fs::remove_dir_all(ort)
    }

    #[test]
    fn unbrauchbarer_download_verdeckt_keine_gueltige_browserkopie() -> io::Result<()> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&ort)?;
        let original = ort.join(PAKET);
        let bytes = b"Beispielpaket";
        let soll = sha256_hex(bytes);
        fs::write(ort.join("DepotSchlopf-Neuro2026-P7(1).zip"), bytes)?;
        fs::File::create_new(&original)?.set_len(MAX.saturating_add(1))?;
        let root = ort.join("privat");
        assert_eq!(
            holen(&root, Some(&ort), &soll)?.as_deref(),
            Some(bytes.as_slice())
        );
        fs::remove_file(&original)?;
        fs::create_dir(&original)?;
        let zweiter = ort.join("zweiter");
        assert_eq!(
            holen(&zweiter, Some(&ort), &soll)?.as_deref(),
            Some(bytes.as_slice())
        );
        // Ein unbrauchbares Archiv im privaten Ziel bleibt dagegen verbindlich.
        let ziel = root.join(PAKET);
        fs::File::create(&ziel)?.set_len(MAX.saturating_add(1))?;
        assert!(holen(&root, Some(&ort), &soll).is_err());
        assert_eq!(fs::metadata(ziel)?.len(), MAX.saturating_add(1));
        fs::remove_dir_all(ort)
    }

    #[test]
    fn keine_grosse_oder_unbekannte_datei() -> io::Result<()> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&ort)?;
        let root = ort.join("privat");
        let gross = ort.join("DepotSchlopf-Neuro2026-P7(1).zip");
        fs::File::create_new(&gross)?.set_len(MAX.saturating_add(1))?;
        assert!(holen(&root, Some(&ort), SHA).is_err());
        assert!(!root.exists());
        fs::remove_file(gross)?;
        fs::write(ort.join("Fremd.zip"), "Test")?;
        assert!(holen(&root, Some(&ort), &sha256_hex(b"Test"))?.is_none());
        fs::remove_dir_all(ort)
    }
}
