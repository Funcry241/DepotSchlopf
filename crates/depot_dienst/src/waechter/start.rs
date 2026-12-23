//! Nur feste Phasen und Fehlerklassen. Keine Kindprozessausgaben oder Nutzerdaten.
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const GRENZE: u64 = 128 * 1024;

pub fn melde(wurzel: &Path, phase: &'static str) {
    println!("[Start] {phase}");
    if let Err(e) = schreibe(&wurzel.join("daten"), phase) {
        eprintln!("[Start] Startprotokoll nicht verfügbar ({:?}).", e.kind());
    }
}

fn schreibe(daten: &Path, phase: &str) -> io::Result<()> {
    fs::create_dir_all(daten)?;
    let pfad = daten.join("start.log");
    match fs::symlink_metadata(&pfad) {
        Ok(m) if !m.is_file() => return Err(io::Error::other("Keine Protokolldatei")),
        Ok(m) if m.len() >= GRENZE => fs::rename(&pfad, daten.join("start-vorher.log"))?,
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let zeit = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let mut f = OpenOptions::new().create(true).append(true).open(pfad)?;
    f.write_all(format!("{zeit} · {phase}\n").as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn erhaelt_fehler_und_begrenzt_groesse() -> io::Result<()> {
        let d = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&d)?;
        schreibe(&d, "Fehler")?;
        schreibe(&d, "Neustart")?;
        let p = d.join("start.log");
        let s = fs::read_to_string(&p)?;
        assert!(s.contains("Fehler") && s.contains("Neustart"));
        OpenOptions::new().write(true).open(&p)?.set_len(GRENZE)?;
        schreibe(&d, "Bereit")?;
        assert_eq!(fs::metadata(d.join("start-vorher.log"))?.len(), GRENZE);
        assert!(fs::read_to_string(&p)?.ends_with("Bereit\n"));
        fs::remove_dir_all(d)
    }
}
