//! Logische Isolation: der alte Baum wird weder bewegt noch bereinigt.
//! Beide Ziele teilen sich einen Abbruchvermerk im Elternordner.
use super::{kennung, metadaten, pfad, schaden, stopp, vorhanden};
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
    vorbau_101: bool,
}

impl Bau {
    pub(in crate::update) fn waehlen(ablage: &Path) -> io::Result<Self> {
        Self::mit_platz(ablage, frei)
    }

    pub(super) fn mit_platz(
        ablage: &Path,
        platz: impl FnOnce(&Path) -> io::Result<u64>,
    ) -> io::Result<Self> {
        Self::auswahl(ablage, platz, false)
    }

    fn auswahl(
        ablage: &Path,
        platz: impl FnOnce(&Path) -> io::Result<u64>,
        baufehler: bool,
    ) -> io::Result<Self> {
        pfad(ablage)?;
        let alt = ablage.join("bau-update");
        let neu = ablage.join(ERSATZ);
        let status = ablage.join(BELEG);
        if vorhanden(&status, false)? || vorhanden(&neu, true)? {
            if baufehler {
                return Err(stopp("Ersatz bereits vorhanden. Kein weiterer Neubau."));
            }
            if !vorhanden(&status, false)? || !bestaetigt(&status)? {
                return Err(stopp(
                    "Neubau unterbrochen oder unbestätigt. Prüfe den Ersatzordner.",
                ));
            }
            Self::kontrolle(&neu)?;
            println!("[Update] Bauordner: bau-update bleibt isoliert. Ersatz bau-update-neu.");
            return Ok(Self {
                ziel: neu,
                reservierung: None,
                vorbau_101: false,
            });
        }
        let mut sperren = Vec::new();
        let Some(grund) =
            schaden(&alt, &mut sperren)?.or(baufehler.then_some("Cargo-Bau fehlgeschlagen"))
        else {
            return Ok(Self {
                ziel: alt,
                reservierung: None,
                vorbau_101: false,
            });
        };
        println!("[Update] Bauordner: {grund}");
        // Nur im Schadensfall den ganzen Altbaum ausmessen.
        let bedarf = groesse(&alt)?.max(6 * GIB).saturating_add(2 * GIB);
        let verfuegbar =
            platz(ablage).map_err(|_| stopp("Freier Platz unbekannt. Prüfe das Baulaufwerk."))?;
        if verfuegbar < bedarf {
            println!("[Update] Bauordner: frei {verfuegbar}, benötigt {bedarf} Bytes.");
            return Err(stopp(
                "Zu wenig Platz für den Neubau. Schaffe Platz auf dem Baulaufwerk.",
            ));
        }
        // Exklusive Reservierung unter der Updatesperre. Cargo muss das
        // eigentliche Ziel selbst erzeugen, sonst kann die TAG fehlen.
        pfad(ablage)?;
        let beleg = File::create_new(status)?;
        beleg.sync_all()?;
        let bau = Self {
            ziel: neu,
            reservierung: Some(beleg),
            vorbau_101: baufehler,
        };
        bau.vor_start()?;
        println!("[Update] Bauordner: bau-update isoliert. Einmaliger Neubau in bau-update-neu.");
        Ok(bau)
    }

    // Nur ein bereits vorhandenes Primärziel kann Altlasten enthalten.
    // Bei Fehlern im Gate selbst wird diese Funktion nie aufgerufen.
    pub(in crate::update) fn vorbau(
        self,
        ablage: &Path,
        bauen: impl FnOnce(&Path) -> Result<bool, super::super::EinspielFehler>,
        platz: impl FnOnce(&Path) -> io::Result<u64>,
    ) -> Result<Self, super::super::EinspielFehler> {
        if self.ziel != ablage.join("bau-update")
            || !vorhanden(&self.ziel, true).map_err(super::meldung)?
            || bauen(&self.ziel)?
        {
            return Ok(self);
        }
        Self::auswahl(ablage, platz, true).map_err(|e| super::meldung(e).into())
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
        if !vorhanden(ziel, true)? || (ziel.ends_with(ERSATZ) && kennung(ziel)? != Some(true)) {
            return Err(stopp(
                "Bauziel fehlt oder Kennung ungültig. Prüfe den Ersatzordner.",
            ));
        }
        if schaden(ziel, &mut Vec::new())?.is_some() {
            return Err(stopp("Bauziel unvollständig. Prüfe die Cargo-Ausgaben."));
        }
        Ok(())
    }

    pub(in crate::update) fn nach_ablehnung(
        self,
        code: Option<i32>,
        unveraendert: impl FnOnce() -> bool,
    ) -> io::Result<()> {
        // Ein Quellfehler kann auch den frischen Bau scheitern lassen.
        // Nur den intakten Ordner bestätigen, niemals den Kandidaten.
        let wieder_101 = self.vorbau_101 && code == Some(101);
        if self.reservierung.is_some() && (code == Some(1) || wieder_101) && unveraendert() {
            self.nach_gate(false)?;
        }
        Ok(())
    }

    pub(in crate::update) fn nach_gate(self, bestanden: bool) -> io::Result<PathBuf> {
        if let Some(mut f) = self.reservierung {
            Self::kontrolle(&self.ziel)?;
            f.write_all(FERTIG)?;
            f.sync_all()?;
            if bestanden {
                println!("[Update] Bauordner: Neubau und vollständiges Gate bestanden.");
            } else {
                println!("[Update] Bauordner: Ersatz technisch verwendbar. Gate abgelehnt.");
            }
            println!(
                "[Update] Bauordner: bau-update bleibt erhalten und belegt weiter Speicherplatz."
            );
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
