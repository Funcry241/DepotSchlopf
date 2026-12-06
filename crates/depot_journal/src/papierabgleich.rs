//! Ein vollständiger Kontoabgleich gilt nur für sein Papierjournal und dieselbe
//! Generation seit Dienststart und letzter Haltaufhebung.

use std::fs;
use std::path::{Path, PathBuf};

use crate::bereich::{Bereich, Papier};
use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};
use crate::{Art, Journal};
use depot_kern::ibkr_papier::ABGLEICH_OK;
use sha2::{Digest, Sha256};

const GENERATION: &str = "dienstgeneration.txt";
const NACH_HALT: &str = "dienst-nach-halt-v1;";
const WIEDERANLAUF: &str = "abgleich-nach-halt.txt";
const BELEG: &str = "abgleich-dienststart.txt";
pub const FEHLT: &str = "Vollständiger Papierabgleich nötig.";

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

/// Serialisiert Dienststart und Haltaufhebung mit Abgleichbelegen und Versand.
pub(crate) fn generation_sperren(daten: &Path) -> Result<fs::File, String> {
    let sperre = sperrdatei(daten, true)?;
    sperre.lock().map_err(|e| e.to_string())?;
    Ok(sperre)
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
    let _sperre = generation_sperren(daten)?;
    let format = if halt_vermerkt(daten)? {
        NACH_HALT
    } else {
        "dienst-v1;"
    };
    schreiben(&pfad, &format!("{format}{kennung}\n"))
}

fn halt_vermerkt(daten: &Path) -> Result<bool, String> {
    Ok(vorhanden(&daten.join(WIEDERANLAUF))?
        || lesen(&daten.join(GENERATION))?.is_some_and(|text| text.starts_with(NACH_HALT)))
}

fn generation(daten: &Path) -> Result<Option<String>, String> {
    let Some(text) = lesen(&daten.join(GENERATION))? else {
        return Ok(None);
    };
    text.strip_prefix("dienst-v1;")
        .or_else(|| text.strip_prefix(NACH_HALT))
        .and_then(|s| s.strip_suffix('\n'))
        .filter(|s| hex64(s))
        .map(|s| Some(s.to_owned()))
        .ok_or_else(|| "Ungültige Generation des Papierabgleichs.".into())
}

/// Der Aufrufer hält den exklusiven Generationslock bis der Halt dauerhaft aufgehoben ist.
/// Auch Belege derzeit abgemeldeter Papierkonten und bereits laufende Abgleiche verfallen.
pub(crate) fn nach_halt_entwerten(daten: &Path, angebot: &str) -> Result<(), String> {
    let vorher = generation(daten)?;
    // Der Hinweis gilt auch bei einer Haltaufhebung vor dem allerersten Dienststart.
    schreiben(&daten.join(WIEDERANLAUF), "Papierabgleich erforderlich.\n")?;
    if let Some(alt) = vorher {
        // Ein Verlust des zusätzlichen Hinweises darf einen alten Versandbeleg nie reaktivieren.
        let neu = Sha256::digest(format!("{alt};{angebot}"));
        schreiben(&daten.join(GENERATION), &format!("{NACH_HALT}{neu:x}\n"))?;
    }
    Ok(())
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
        let sperre = sperrdatei(papier.daten(), true)?;
        sperre.lock_shared().map_err(|e| e.to_string())?;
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
        let _sperre = fuer_versand_sperren(self.papier.daten())?;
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

fn belegstand<'a>(zeile: &'a str, lauf: &str) -> Option<(u64, &'a str)> {
    let mut felder = zeile.split(';');
    if felder.next()? != "papierabgleich-v1" || felder.next()? != lauf {
        return None;
    }
    let ende = felder.next()?.parse().ok()?;
    let hash = felder.next().filter(|h| hex64(h))?;
    felder.next().is_none().then_some((ende, hash))
}

/// Günstige, rein lesende Anzeige aus dem kontogebundenen Abschlussbeleg.
/// Der Versand prüft zusätzlich die vollständige Bindung an das gesperrte Journal.
pub fn nach_halt_noetig(daten: &Path) -> bool {
    if halt_vermerkt(daten) == Ok(false) {
        return false;
    }
    let Ok(Some(lauf)) = generation(daten) else {
        return true;
    };
    let Ok(papier) = Bereich::<Papier>::laden(daten) else {
        return true;
    };
    let ort = ordner(&papier);
    let Ok(Some(text)) = lesen(&ort.join(BELEG)) else {
        return true;
    };
    let Some((ende, _)) = text.strip_suffix('\n').and_then(|z| belegstand(z, &lauf)) else {
        return true;
    };
    let journal = ort.join("journal.txt");
    let Ok((laenge, _)) = Journal::hintergrund_abdruck(&journal) else {
        return true;
    };
    ende >= laenge || !fs::metadata(journal).is_ok_and(|m| m.is_file() && m.len() == laenge)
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
    let Some((ende, hash)) = belegstand(zeile, &lauf) else {
        return false;
    };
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
    journal.hat_abschnitt(ende, hash)
}
