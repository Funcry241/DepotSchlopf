//! Logische Isolation: der alte Baum wird weder bewegt noch bereinigt.
//! Beide Ziele bleiben direkte Geschwister der Prüfkopie, damit auch beim
//! Abbruch des Ersatzbaus ABBRUCH_OFFEN an derselben Stelle greift.
use super::{kennung, metadaten, pfad, schaden, vorhanden};
use crate::update::update_dialog::frei;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

const ERSATZ: &str = "bau-update-neu";
const BELEG: &str = "bau-update-neu.status";
const FERTIG: &[u8] = b"bau-update-neu-v1\n";
const GIB: u64 = 1 << 30;

#[derive(Debug)]
pub(in crate::update) struct Bau {
    pub(in crate::update) ziel: PathBuf,
    reservierung: Option<File>,
}

impl Bau {
    pub(in crate::update) fn waehlen(ablage: &Path) -> io::Result<Self> {
        Self::mit_platz(ablage, frei)
    }

    pub(super) fn mit_platz(
        ablage: &Path,
        platz: impl FnOnce(&Path) -> io::Result<u64>,
    ) -> io::Result<Self> {
        pfad(ablage)?;
        let alt = ablage.join("bau-update");
        let neu = ablage.join(ERSATZ);
        let status = ablage.join(BELEG);
        if vorhanden(&status, false)? || vorhanden(&neu, true)? {
            if !vorhanden(&status, false)? || !bestaetigt(&status)? {
                return Err(io::Error::other(format!(
                    "Ersatzbau unter {} unbestätigt oder unterbrochen. Bitte prüfen.",
                    ablage.display()
                )));
            }
            Self::kontrolle(&neu)?;
            println!(
                "[Update] Bauordner: {} bleibt isoliert. Ersatz {}.",
                alt.display(),
                neu.display()
            );
            return Ok(Self {
                ziel: neu,
                reservierung: None,
            });
        }
        let mut sperren = Vec::new();
        let Some(grund) = schaden(&alt, &mut sperren)? else {
            return Ok(Self {
                ziel: alt,
                reservierung: None,
            });
        };
        println!("[Update] Bauordner: {grund}");
        // Nur im Schadensfall den ganzen Altbaum ausmessen.
        let bedarf = groesse(&alt)?.max(6 * GIB).saturating_add(2 * GIB);
        let verfuegbar = platz(ablage)?;
        if verfuegbar < bedarf {
            return Err(io::Error::other(format!(
                "Zu wenig Platz für den Neubau (frei {verfuegbar}, benötigt {bedarf} Bytes)."
            )));
        }
        // Exklusive Reservierung unter der Updatesperre. Cargo muss das
        // eigentliche Ziel selbst erzeugen, sonst kann die TAG fehlen.
        pfad(ablage)?;
        let beleg = File::create_new(status)?;
        beleg.sync_all()?;
        let bau = Self {
            ziel: neu,
            reservierung: Some(beleg),
        };
        bau.vor_start()?;
        println!(
            "[Update] Bauordner: {} isoliert. Einmaliger Neubau in {}.",
            alt.display(),
            bau.ziel.display()
        );
        Ok(bau)
    }

    pub(in crate::update) fn vor_start(&self) -> io::Result<()> {
        pfad(&self.ziel)?;
        if self.reservierung.is_some() && metadaten(&self.ziel)?.is_some() {
            return Err(io::Error::other("Ersatzziel ist nicht mehr frei"));
        }
        Ok(())
    }

    pub(in crate::update) fn kontrolle(ziel: &Path) -> io::Result<()> {
        pfad(ziel)?;
        if !vorhanden(ziel, true)? || !kennung(ziel)? {
            return Err(io::Error::other(format!(
                "Cargo-Ziel ohne gültige Kennung: {}",
                ziel.display()
            )));
        }
        if let Some(grund) = schaden(ziel, &mut Vec::new())? {
            return Err(io::Error::other(grund));
        }
        Ok(())
    }

    pub(in crate::update) fn nach_gate(self) -> io::Result<PathBuf> {
        if let Some(mut f) = self.reservierung {
            Self::kontrolle(&self.ziel)?;
            f.write_all(FERTIG)?;
            f.sync_all()?;
            println!("[Update] Bauordner: Neubau und vollständiges Gate bestanden.");
        }
        Ok(self.ziel)
    }
}

fn bestaetigt(p: &Path) -> io::Result<bool> {
    let mut b = Vec::new();
    File::open(p)?.take(64).read_to_end(&mut b)?;
    Ok(b == FERTIG)
}

fn groesse(p: &Path) -> io::Result<u64> {
    let mut offen = vec![p.to_path_buf()];
    let mut summe = 0u64;
    while let Some(dir) = offen.pop() {
        for eintrag in fs::read_dir(dir)? {
            let name = eintrag?.path();
            let m = metadaten(&name)?.ok_or_else(|| io::Error::other("Bauordner verändert"))?;
            if m.is_dir() {
                offen.push(name);
            } else {
                summe = summe.saturating_add(m.len());
            }
        }
    }
    Ok(summe)
}
