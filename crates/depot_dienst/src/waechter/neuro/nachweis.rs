//! Ein lokaler Eintrag pro Windows-Benutzer. Eine Datei neben der EXE kann
//! weder einen bestandenen Gruppentest noch eine CPU-Abnahme bescheinigen.
use super::{SHA, belegt, gruppentest, lesen, sha256_hex, ziel};
use std::io;
use std::path::Path;

const GESPERRT: &str = "cpu-gesperrt";
const OFFEN: &str = "cpu-offen";
pub(super) const BERICHT: &str = "cpu-pruefung.json";

#[cfg(windows)]
const ZIEL: &str = "DepotSchlopf/Neuro2026/P7-Pruefung-v1";

#[cfg(windows)]
fn eintrag(adresse: &str) -> io::Result<keyring_core::Entry> {
    use keyring_core::api::CredentialStoreApi;
    use std::collections::HashMap;
    use windows_native_keyring_store::Store;
    let ziel = HashMap::from([("target", adresse), ("persistence", "Local")]);
    let store = Store::new().map_err(|_| io::Error::other("P7-Nachweisspeicher fehlt"))?;
    store
        .build("DepotSchlopf-P7", "depotschlopf", Some(&ziel))
        .map_err(|_| io::Error::other("P7-Nachweisspeicher nicht verfügbar"))
}

#[cfg(windows)]
fn laden() -> io::Result<Option<String>> {
    match eintrag(ZIEL)?.get_password() {
        Ok(text) => Ok(Some(text)),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(_) => Err(io::Error::other("P7-Nachweis nicht lesbar")),
    }
}

#[cfg(not(windows))]
fn laden() -> io::Result<Option<String>> {
    Err(io::Error::other("P7 nur unter Windows"))
}

fn kennung(sha: &str, cpu: &str) -> String {
    let test = gruppentest::NACHHER;
    let arch = std::env::consts::ARCH;
    let kerne = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
    format!("p7-v1|{SHA}|{test}|{arch}|{kerne}|{sha}|{cpu}")
}

pub(super) fn speichern(sha: &str, bericht: Option<&[u8]>) -> io::Result<()> {
    let hash = bericht.map(sha256_hex);
    schreibe(&kennung(sha, hash.as_deref().unwrap_or(OFFEN)))
}

// Vor dem Start dauerhaft sperren. Nur ein geprüfter Bericht löst die Sperre.
// Auch nach einem Absturz wird die Probe so nicht automatisch wiederholt.
pub(super) fn probe_beginnen(sha: &str) -> io::Result<()> {
    schreibe(&kennung(sha, GESPERRT))
}

#[cfg(windows)]
fn schreibe(text: &str) -> io::Result<()> {
    eintrag(ZIEL)?
        .set_password(text)
        .map_err(|_| io::Error::other("P7-Nachweis nicht gespeichert"))?;
    if laden()?.as_deref() != Some(text) {
        return Err(io::Error::other("P7-Nachweis nicht bestätigt"));
    }
    Ok(())
}

#[cfg(not(windows))]
fn schreibe(_: &str) -> io::Result<()> {
    Err(io::Error::other("P7 nur unter Windows"))
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Stand {
    Neu,
    CpuOffen(String),
    CpuGesperrt,
    Geprueft(String),
}

fn offen(text: &str) -> bool {
    text.rsplit_once('|').is_some_and(|(_, cpu)| cpu == OFFEN)
}

pub(super) fn ausstehend() -> io::Result<bool> {
    Ok(laden()?.as_deref().is_some_and(offen))
}

pub(super) fn stand(root: &Path) -> io::Result<Stand> {
    Ok(laden()?.map_or(Stand::Neu, |text| pruefen(root, &text)))
}

fn pruefen(root: &Path, text: &str) -> Stand {
    let Some((anfang, cpu)) = text.rsplit_once('|') else {
        return Stand::Neu;
    };
    let Some((_, sha)) = anfang.rsplit_once('|') else {
        return Stand::Neu;
    };
    if text != kennung(sha, cpu) || !programm_passt(root, sha) {
        return Stand::Neu;
    }
    if cpu == GESPERRT {
        return Stand::CpuGesperrt;
    }
    if cpu == OFFEN {
        return Stand::CpuOffen(sha.to_owned());
    }
    if lesen(&root.join(sha).join(BERICHT), 1024 * 1024)
        .is_ok_and(|bytes| belegt(&bytes) && sha256_hex(&bytes) == cpu)
    {
        Stand::Geprueft(sha.to_owned())
    } else {
        Stand::Neu
    }
}

pub(super) fn programm_passt(root: &Path, sha: &str) -> bool {
    ziel(root, sha).is_some_and(|p| {
        root.join(sha).symlink_metadata().is_ok_and(|m| m.is_dir())
            && lesen(&p, 64 * 1024 * 1024).is_ok_and(|b| !b.is_empty() && sha256_hex(&b) == sha)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const OK: &[u8] = br#"{"format":"depot-neuro-windows-abnahme-v1","bestanden":true}"#;

    #[cfg(windows)]
    #[test]
    fn windows_nachweis_bleibt_lokal() -> io::Result<()> {
        let adresse = format!("DepotSchlopf/Test/P7/{}", crate::neues_token());
        let probe = kennung(&sha256_hex(b"Test"), &sha256_hex(OK));
        let ziel = eintrag(&adresse)?;
        ziel.set_password(&probe)
            .map_err(|_| io::Error::other("Testeintrag fehlt"))?;
        let ergebnis = (|| {
            let leser = eintrag(&adresse)?;
            if leser.get_password().is_ok_and(|s| s == probe)
                && leser
                    .get_attributes()
                    .is_ok_and(|m| m.get("persistence").map(String::as_str) == Some("Local"))
            {
                Ok(())
            } else {
                Err(io::Error::other("Lokaler Nachweis nicht bestätigt"))
            }
        })();
        let geloescht = ziel
            .delete_credential()
            .map_err(|_| io::Error::other("Testeintrag nicht gelöscht"));
        ergebnis.and(geloescht)
    }

    #[test]
    fn abgebrochene_probe_bleibt_auch_mit_altem_bericht_gesperrt() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::neues_token());
        let sha = super::super::bereitstellen(&root, b"Testprogramm")?;
        fs::write(root.join(&sha).join(BERICHT), OK)?;
        let sperre = kennung(&sha, GESPERRT);
        assert_eq!(pruefen(&root, &sperre), Stand::CpuGesperrt);
        assert!(!offen(&sperre));
        assert!(offen(&kennung(&sha, OFFEN)));
        fs::remove_dir_all(root)
    }

    #[test]
    fn nur_ein_vollstaendiger_nachweis_erlaubt_den_erneuten_einsatz() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::neues_token());
        let sha = super::super::bereitstellen(&root, b"Programm")?;
        let bericht = root.join(&sha).join(BERICHT);
        let offen = kennung(&sha, OFFEN);
        let text = kennung(&sha, &sha256_hex(OK));
        assert_eq!(pruefen(&root, &text), Stand::Neu);
        fs::write(&bericht, OK)?;
        assert_eq!(pruefen(&root, &offen), Stand::CpuOffen(sha.clone()));
        assert_eq!(pruefen(&root, &text), Stand::Geprueft(sha.clone()));
        for falsch in [
            text.replace(SHA, "fremdes Paket"),
            text.replace(gruppentest::NACHHER, "anderer Test"),
            text.replace("p7-v1", "p7-v0"),
            kennung("../fremd", OFFEN),
            format!("{text}|zusatz"),
            String::new(),
        ] {
            assert_eq!(pruefen(&root, &falsch), Stand::Neu);
        }
        fs::write(&bericht, [OK, b" "].concat())?;
        assert_eq!(pruefen(&root, &text), Stand::Neu);
        let nein = br#"{"format":"depot-neuro-windows-abnahme-v1","bestanden":false}"#;
        fs::write(&bericht, nein)?;
        assert_eq!(
            pruefen(&root, &kennung(&sha, &sha256_hex(nein))),
            Stand::Neu
        );
        fs::write(bericht, OK)?;
        let exe = root.join(&sha).join(super::super::EXE);
        fs::write(&exe, b"anderes Programm")?;
        assert_eq!(pruefen(&root, &text), Stand::Neu);
        assert_eq!(pruefen(&root, &offen), Stand::Neu);
        fs::remove_file(exe)?;
        assert_eq!(pruefen(&root, &text), Stand::Neu);
        fs::remove_dir_all(root)
    }
}
