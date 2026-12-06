//! Ein vollständiger Kontoabgleich gilt nur für das gesperrte Papierjournal und den Dienststart,
//! in dem er begonnen und erfolgreich beendet wurde.

use std::fs;
use std::path::{Path, PathBuf};

use crate::bereich::{Bereich, Papier};
use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};
use crate::{Art, Journal};
use depot_kern::ibkr_papier::ABGLEICH_OK;

const GENERATION: &str = "dienstgeneration.txt";
const BELEG: &str = "abgleich-dienststart.txt";
pub const FEHLT: &str =
    "Frischer vollständiger Abgleich des eigenen Papierkontos seit Dienststart fehlt.";

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn vorhanden(pfad: &Path) -> Result<bool, String> {
    kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|e| format!("{e:?}"))
}

fn lesen(pfad: &Path) -> Result<Option<String>, String> {
    if vorhanden(pfad)? {
        fs::read_to_string(pfad)
            .map(Some)
            .map_err(|e| e.to_string())
    } else {
        Ok(None)
    }
}

fn schreiben(pfad: &Path, text: &str) -> Result<(), String> {
    vorhanden(pfad)?;
    schreibe_atomar(pfad, text.as_bytes())
}

fn sperrdatei(daten: &Path, anlegen: bool) -> Result<fs::File, String> {
    let pfad = daten.join("dienstgeneration.lock");
    vorhanden(&pfad)?;
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(anlegen)
        .truncate(false)
        .open(&pfad)
        .map_err(|e| e.to_string())
}

/// Hält die geprüfte Generation über den letzten Nachweis und den eigentlichen Transportaufruf.
pub(crate) fn fuer_versand_sperren(daten: &Path) -> Result<fs::File, String> {
    let sperre = sperrdatei(daten, false)?;
    sperre.lock_shared().map_err(|e| e.to_string())?;
    Ok(sperre)
}

/// Ausschließlich der neu gestartete Dienst, nachdem er seinen exklusiven Port gebunden hat.
pub fn dienststart(daten: &Path, kennung: &str) -> Result<(), String> {
    if !hex64(kennung) {
        return Err("Ungültige Dienstgeneration.".into());
    }
    let pfad = daten.join(GENERATION);
    kein_link_im_pfad(&pfad).map_err(|e| format!("{e:?}"))?;
    fs::create_dir_all(daten).map_err(|e| e.to_string())?;
    let sperre = sperrdatei(daten, true)?;
    sperre.lock().map_err(|e| e.to_string())?;
    schreiben(&pfad, &format!("dienst-v1;{kennung}\n"))
}

fn generation(daten: &Path) -> Result<Option<String>, String> {
    let Some(text) = lesen(&daten.join(GENERATION))? else {
        return Ok(None);
    };
    text.strip_prefix("dienst-v1;")
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| hex64(s))
        .map(|s| Some(s.to_owned()))
        .ok_or_else(|| "Ungültige Dienstgeneration.".into())
}

fn ordner(p: &Bereich<Papier>) -> PathBuf {
    p.daten().join("ibkr-papier").join(p.konto())
}

/// Der exklusiv gesperrte Journalzugriff bleibt über Abruf, Vergleich und Beleg hinweg erhalten.
#[derive(Debug)]
pub struct Papierabgleich<'a> {
    papier: &'a Bereich<Papier>,
    journal: &'a mut Journal,
    generation: Option<String>,
    vorher: usize,
}

impl<'a> Papierabgleich<'a> {
    pub fn beginne(
        papier: &'a Bereich<Papier>,
        journal: &'a mut Journal,
        tag: depot_kern::Datum,
    ) -> Result<Self, String> {
        let ort = ordner(papier);
        if !journal.liegt_an(&ort.join("journal.txt")) {
            return Err("Abgleich gehört zu einem anderen Journal.".into());
        }
        // Auch bei Abbruch, Gatewayfehler oder unvollständiger Sicht ist der alte Erfolg entwertet.
        schreiben(&ort.join(BELEG), "begonnen\n")?;
        let generation = generation(papier.daten())?;
        if let Some(lauf) = &generation {
            journal
                .beobachte(tag, &format!("papierabgleich-v1;begonnen;{lauf}"))
                .map_err(|e| format!("Beginn des Kontoabgleichs nicht belegt: {e:?}"))?;
        }
        Ok(Self {
            papier,
            vorher: journal.eintraege().len(),
            journal,
            generation,
        })
    }

    pub fn journal(&mut self) -> &mut Journal {
        self.journal
    }

    /// Erst nach erfolgreichem vollständigem Vergleich und dessen dauerhafter Journalbeobachtung.
    pub fn abschliessen(self) -> Result<(), String> {
        let Some(generation_alt) = self.generation else {
            // Der reine CLI-Abgleich funktioniert auch vor dem allerersten Dienststart.
            return Ok(());
        };
        if generation(self.papier.daten())?.as_deref() != Some(&generation_alt)
            || Bereich::<Papier>::laden(self.papier.daten()).as_ref() != Ok(self.papier)
        {
            return Err(FEHLT.into());
        }
        let [(Art::Beobachtung, _)] = self
            .journal
            .eintraege()
            .get(self.vorher..)
            .unwrap_or_default()
        else {
            return Err(FEHLT.into());
        };
        let (tag, text) = self.journal.stand().beobachtungen().last().ok_or(FEHLT)?;
        if text != ABGLEICH_OK
            && !text
                .strip_prefix(ABGLEICH_OK)
                .is_some_and(|s| s.starts_with(". "))
        {
            return Err(FEHLT.into());
        }
        let (ende, hash) = self.journal.bestaetigt();
        let beleg = format!("papierabgleich-v1;{generation_alt};{ende};{hash}");
        self.journal
            .beobachte(*tag, &beleg)
            .map_err(|e| format!("Abgleichbeleg: {e:?}"))?;
        schreiben(&ordner(self.papier).join(BELEG), &format!("{beleg}\n"))
    }
}

pub(crate) fn frisch(papier: &Bereich<Papier>, journal: &mut Journal) -> bool {
    let Some(lauf) = generation(papier.daten()).ok().flatten() else {
        return false;
    };
    let Some(text) = lesen(&ordner(papier).join(BELEG)).ok().flatten() else {
        return false;
    };
    let Some(zeile) = text.strip_suffix('\n') else {
        return false;
    };
    let mut felder = zeile.split(';');
    if felder.next() != Some("papierabgleich-v1") || felder.next() != Some(&lauf) {
        return false;
    }
    if journal
        .stand()
        .beobachtungen()
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with("papierabgleich-v1;"))
        .is_none_or(|(_, text)| text != zeile)
    {
        return false;
    }
    let ende = felder.next().and_then(|n| n.parse::<u64>().ok());
    let hash = felder.next().filter(|h| hex64(h));
    matches!((ende, hash, felder.next()), (Some(ende), Some(hash), None) if journal.hat_abschnitt(ende, hash))
}
