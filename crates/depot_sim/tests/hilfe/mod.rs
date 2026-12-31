//! Nur die unveränderlichen Ausgangsdaten teilen. Jeder Fall schreibt in eigene Dateien.
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::{Journal, Stand};

use super::vorbedingung;

pub(super) struct Ort {
    pub(super) dir: PathBuf,
    pub(super) journal: PathBuf,
    pub(super) konto: PathBuf,
}

impl Ort {
    fn leer() -> Result<Self, String> {
        static ZAEHLER: AtomicU32 = AtomicU32::new(0);
        let n = ZAEHLER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("depot_sim_{}_{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        vorbedingung(fs::create_dir(&dir), "Testverzeichnis")?;
        Ok(Self {
            journal: dir.join("journal.txt"),
            konto: dir.join("papierkonto.txt"),
            dir,
        })
    }

    pub(super) fn neu() -> Result<Self, String> {
        let ort = Self::leer()?;
        vorbedingung(Journal::einrichten(&ort.journal), "Einrichtung")?;
        Ok(ort)
    }

    pub(super) fn oeffnen(&self) -> Result<Journal, String> {
        vorbedingung(Journal::oeffnen(&self.journal), "Journal oeffnen")
    }
}

impl Drop for Ort {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub(super) struct Vorlage {
    stand: Stand,
    dateien: Vec<(&'static str, Vec<u8>)>,
}

impl Vorlage {
    pub(super) fn lesen(ort: &Ort, journal: Journal) -> Result<Self, String> {
        let stand = journal.stand().clone();
        drop(journal); // Unter Windows vor dem erneuten Lesen die Dateisperre lösen.
        let mut dateien = Vec::new();
        for name in ["journal.txt", "journal.vermerk", "papierkonto.txt"] {
            if name == "papierkonto.txt" && !vorbedingung(ort.konto.try_exists(), "Konto")? {
                continue;
            }
            dateien.push((name, vorbedingung(fs::read(ort.dir.join(name)), name)?));
        }
        Ok(Self { stand, dateien })
    }

    pub(super) fn kopie(&self) -> Result<(Ort, Journal), String> {
        let ort = Ort::leer()?;
        for (name, bytes) in &self.dateien {
            let mut datei = vorbedingung(fs::File::create_new(ort.dir.join(name)), name)?;
            vorbedingung(datei.write_all(bytes), name)?;
            vorbedingung(datei.sync_all(), name)?;
        }
        let j = ort.oeffnen()?;
        assert_eq!(j.stand(), &self.stand);
        Ok((ort, j))
    }
}
