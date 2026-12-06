//! Der am lokalen Windows-Desktop gewählte Startpfad des IB Gateways.
use std::io;
use std::path::Path;

use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};

const DATEI: &str = "ib-gateway-programm.txt";

fn gueltig(pfad: &str) -> bool {
    let Some((laufwerk, rest)) = pfad.split_once(":\\") else {
        return false;
    };
    let mut teile = rest.split('\\');
    laufwerk.len() == 1
        && laufwerk.bytes().all(|b| b.is_ascii_alphabetic())
        && teile
            .clone()
            .next_back()
            .is_some_and(|datei| datei.eq_ignore_ascii_case("ibgateway.exe"))
        && teile.all(|teil| {
            !teil.is_empty()
                && !teil.ends_with([' ', '.'])
                && !teil
                    .chars()
                    .any(|c| c.is_control() || r#"<>:"/|?*"#.contains(c))
        })
}

/// Liest einen absoluten Windows-Dateipfad. Verknüpfungen und andere Dateitypen scheiden aus.
///
/// # Errors
/// Gespeicherter Pfad ungültig oder unlesbar.
pub fn lesen(daten: &Path) -> io::Result<Option<String>> {
    let pfad = daten.join(DATEI);
    kein_link_im_pfad(&pfad).map_err(|_| io::ErrorKind::InvalidData)?;
    if !datei_da(&pfad).map_err(|_| io::ErrorKind::InvalidData)? {
        return Ok(None);
    }
    let text = std::fs::read_to_string(pfad)?;
    let wert = text
        .strip_suffix('\n')
        .filter(|wert| gueltig(wert))
        .ok_or(io::ErrorKind::InvalidData)?;
    Ok(Some(wert.to_owned()))
}

/// Speichert die Auswahl des nativen Dialogs.
///
/// # Errors
/// Unzulässiger Pfad oder Schreibfehler.
pub fn speichern(daten: &Path, wert: &str) -> io::Result<()> {
    if !gueltig(wert) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let ziel = daten.join(DATEI);
    kein_link_im_pfad(&ziel).map_err(|_| io::ErrorKind::InvalidData)?;
    datei_da(&ziel).map_err(|_| io::ErrorKind::InvalidData)?;
    std::fs::create_dir_all(daten)?;
    schreibe_atomar(&ziel, format!("{wert}\n").as_bytes()).map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nur_ein_absoluter_lokaler_gateway_programmpfad() {
        assert!(gueltig(r"C:\Programme\IB Gateway\ibgateway.exe"));
        for pfad in [
            r"ibgateway.exe",
            r"\\server\share\ibgateway.exe",
            r"C:\IB\..\ibgateway.exe",
            r"C:\IB\ibgateway.exe --login",
            r"C:\IB\java.exe",
            "https://beispiel/ibgateway.exe",
            r"C:\IB\x:stream\ibgateway.exe",
            "C:\\IB\nname\\ibgateway.exe",
            r"\\?\C:\ibgateway.exe",
        ] {
            assert!(!gueltig(pfad), "{pfad:?}");
        }
    }
}
