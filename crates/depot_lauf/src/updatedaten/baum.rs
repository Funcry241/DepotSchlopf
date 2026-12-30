//! Nur die externe Sicherung darf die zusätzlichen Laufzeitordner betreten.
use super::{Datenstand, journal_sperren_fuer, privat_anlegen, verzeichnis};
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

const ORDNER: [&str; 4] = ["echt", "gespraeche", "lokale-ki", "ibkr-papier"];
const DATEI: u64 = 128 * 1024 * 1024;
const GESAMT: u64 = 512 * 1024 * 1024;
const MAX_EINTRAEGE: usize = 50_000;
pub(crate) const PRUEFSUMME: &str = "sicherung.sha256";

pub(crate) fn link(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // Auch Junctions und sonstige Umleitungen abweisen.
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if m.is_file() && m.nlink() != 1 {
            return true;
        }
    }
    m.is_symlink()
}

fn bereich(name: &str) -> bool {
    name == "echt"
        || name
            .strip_prefix("ibkr-papier/")
            .is_some_and(|konto| !konto.contains('/') && !konto.ends_with("-altjournal"))
}

pub(crate) fn bereiche_pruefen(kopie: &Path, stand: &Datenstand) -> Result<(), String> {
    for name in stand.keys() {
        let Some((ordner, datei)) = name.rsplit_once('/') else {
            continue;
        };
        if !bereich(ordner) || !matches!(datei, "journal.txt" | "journal.vermerk") {
            continue;
        }
        if !stand.contains_key(&format!("{ordner}/journal.txt"))
            || !stand.contains_key(&format!("{ordner}/journal.vermerk"))
        {
            return Err("Bereichsjournal oder Vermerk fehlt".into());
        }
        if datei == "journal.txt" {
            depot_journal::Journal::pruefe_lesend(&kopie.join(name), |_| ())
                .map_err(|e| format!("Bereichsjournal in Kopie ungültig: {e:?}"))?;
        }
    }
    Ok(())
}

fn teil(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("Ungültiger Teilpfad in Sicherung".into());
    }
    Ok(())
}

pub(super) fn zielpfad(ziel: &Path, name: &str) -> Result<PathBuf, String> {
    let mut pfad = ziel.to_owned();
    let mut teile = name.split('/').peekable();
    while let Some(t) = teile.next() {
        teil(t)?;
        pfad.push(t);
        if teile.peek().is_some() && !verzeichnis(&pfad)? {
            privat_anlegen(&pfad).map_err(|e| format!("Sicherungsunterordner: {e}"))?;
        }
    }
    Ok(pfad)
}

fn datei(pfad: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(pfad).map_err(|e| e.to_string())?;
    if !meta.is_file() || link(&meta) {
        return Err("Keine reguläre Sicherungsdatei".into());
    }
    if meta.len() > limit {
        return Err("Größengrenze der Sicherung überschritten".into());
    }
    let f = File::open(pfad).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    f.take(meta.len().saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != meta.len() {
        return Err("Datei während der Sicherung verändert".into());
    }
    Ok(bytes)
}

#[derive(Default)]
pub(super) struct Auswahl {
    pub stand: Datenstand,
    bytes: u64,
    eintraege: usize,
}

impl Auswahl {
    pub fn aufnehmen(&mut self, pfad: &Path, name: String, tiefe: usize) -> Result<(), String> {
        self.eintraege = self.eintraege.saturating_add(1);
        if tiefe > 16 || self.eintraege > MAX_EINTRAEGE {
            return Err("Zu viele oder zu tief verschachtelte Sicherungseinträge".into());
        }
        let m = fs::symlink_metadata(pfad).map_err(|e| e.to_string())?;
        if link(&m) {
            return Err("Verknüpfung in Sicherungsdaten".into());
        }
        if m.is_dir() {
            if tiefe == 0 {
                return Err("Verzeichnis statt Sicherungsdatei".into());
            }
            // Erst sperren, dann Journal und Vermerk gemeinsam einlesen. Nicht auf den Broker warten.
            let _journal = if bereich(&name) {
                journal_sperren_fuer(pfad, "Sicherung", || false)?
            } else {
                None
            };
            for e in fs::read_dir(pfad).map_err(|e| e.to_string())? {
                let e = e.map_err(|e| e.to_string())?;
                let t = e
                    .file_name()
                    .into_string()
                    .map_err(|_| "Dateiname nicht darstellbar")?;
                teil(&t)?;
                self.aufnehmen(&e.path(), format!("{name}/{t}"), tiefe.saturating_add(1))?;
            }
        } else {
            let bytes = datei(pfad, DATEI.min(GESAMT.saturating_sub(self.bytes)))?;
            self.bytes = self.bytes.saturating_add(bytes.len() as u64);
            self.stand.insert(name, bytes);
        }
        Ok(())
    }

    pub fn ergaenze(&mut self, daten: &Path) -> Result<(), String> {
        for name in ORDNER {
            let pfad = daten.join(name);
            if verzeichnis(&pfad)? {
                self.aufnehmen(&pfad, name.into(), 1)?;
            }
        }
        let roh = daten.join("roh");
        if verzeichnis(&roh)? && verzeichnis(&roh.join("ki"))? {
            self.aufnehmen(&roh.join("ki"), "roh/ki".into(), 2)?;
        }
        Ok(())
    }
}

// Längen vor den Feldern machen Pfade und Inhalte eindeutig. BTreeMap ordnet stabil.
pub(crate) fn abdruck(stand: &Datenstand) -> Vec<u8> {
    let mut hash = Sha256::new();
    for (name, bytes) in stand {
        for feld in [name.as_bytes(), bytes] {
            hash.update((feld.len() as u64).to_le_bytes());
            hash.update(feld);
        }
    }
    format!("{:x}\n", hash.finalize()).into_bytes()
}

pub(crate) fn pruefen(quelle: &Path, stand: &Datenstand) -> Result<(), String> {
    let pfad = quelle.join(PRUEFSUMME);
    match fs::symlink_metadata(&pfad) {
        Err(e) if e.kind() == ErrorKind::NotFound && !stand.keys().any(|k| k.contains('/')) => {
            println!(
                "[Sicherungsprobe] Flacher Altbestand ohne Gesamtprüfsumme. Vollständigkeit nicht belegt."
            );
            Ok(())
        }
        Ok(_) if datei(&pfad, 65)? == abdruck(stand) => Ok(()),
        _ => Err(
            "Sicherung unvollständig oder verändert. Gesamtprüfsumme fehlt oder stimmt nicht."
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfadteile_bleiben_im_ziel() {
        for t in ["", ".", "..", "C:", "datei:strom", "a/b", "a\\b", "datei."] {
            assert!(teil(t).is_err());
        }
    }

    #[test]
    fn tiefe_und_gesamtgrenze_gelten_auch_fuer_kleine_dateien() {
        let mut auswahl = Auswahl {
            bytes: GESAMT,
            ..Auswahl::default()
        };
        let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(
            auswahl
                .aufnehmen(&pfad, "a".into(), 1)
                .is_err_and(|e| e.contains("Größengrenze"))
        );
        assert!(
            auswahl
                .aufnehmen(&pfad, "a".into(), 17)
                .is_err_and(|e| e.contains("tief"))
        );
        assert!(auswahl.stand.is_empty());
    }
}
