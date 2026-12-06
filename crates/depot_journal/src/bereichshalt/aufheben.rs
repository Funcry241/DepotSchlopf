//! Ein einmalig bestätigtes Angebot hebt ausschließlich den darin bezeichneten Halt auf.
use super::{BEIDE, BEREICH, VERWECHSLUNG, identitaet, speicher};
use crate::bereich::{Bereich, Echt};
use crate::datei::verzeichnis_sync;
use depot_kern::Zeitpunkt;
use std::fmt::Write as _;
use std::path::Path;

pub(super) const E3_HALT: &str = "wiederanlauf-e3.halt";

#[derive(Debug)]
pub struct Haltangebot {
    marker: &'static str,
    abdruck: String,
}

impl Haltangebot {
    pub fn abdruck(&self) -> &str {
        &self.abdruck
    }

    pub fn grund(&self) -> &'static str {
        match self.marker {
            VERWECHSLUNG => "Kontoverwechslung",
            BEIDE => "Gemeinsamer Not-Halt",
            _ => "Halt im Papierbereich",
        }
    }
}

fn echt(daten: &Path) -> Result<Option<Bereich<Echt>>, String> {
    Bereich::<Echt>::laden(daten).map_err(|e| e.to_string())
}

/// Liest ein Angebot ohne Dateischreibvorgang. Eine Kontoverwechslung benötigt die
/// neuesten erfolgreichen Prüfungen beider Ports vom selben Vorfall.
pub fn papier_angebot(daten: &Path, jetzt: Zeitpunkt) -> Result<Option<Haltangebot>, String> {
    let mut sperren = Vec::new();
    for name in [VERWECHSLUNG, BEIDE, BEREICH] {
        if let Some(text) = speicher::lesen(&daten.join(name))? {
            sperren.push((name, text));
        }
    }
    let Some((marker, inhalt)) = sperren.first() else {
        return Ok(None);
    };
    if inhalt == speicher::BEGONNEN && *marker != VERWECHSLUNG {
        return Err("Setze den unterbrochenen Halt erneut.".into());
    }
    let generation = speicher::generation(marker, inhalt)?;
    let zuletzt = speicher::hoechste(daten)?;
    if generation.is_some_and(|nr| zuletzt.is_none_or(|stand| stand < nr)) {
        return Err("Der Haltbeleg ist unvollständig.".into());
    }
    let mut beleg = format!("papier-aufheben-v1;{marker}\n");
    for (name, text) in &sperren {
        // Ein neuer lokaler oder gemeinsamer Halt entwertet auch einen bereits offenen Dialog.
        let _ = writeln!(beleg, "{name};{}", identitaet::abdruck(text));
    }
    let mut echt_eingerichtet = false;
    if *marker != BEREICH {
        let bereich = echt(daten)?;
        echt_eingerichtet = bereich.is_some();
        if speicher::echtpflicht(inhalt) && !echt_eingerichtet {
            return Err("Die Einrichtung des bisherigen Echtgeldkontos fehlt.".into());
        }
        let konto = bereich
            .map(|e| identitaet::abdruck(e.konto()))
            .unwrap_or_default();
        let _ = writeln!(beleg, "echt;{konto}");
    }
    if *marker == VERWECHSLUNG {
        let Some(generation) = generation else {
            return Ok(None);
        };
        for port in std::iter::once(4002).chain(echt_eingerichtet.then_some(4001)) {
            let Some(probe) =
                identitaet::beleg(daten, generation, zuletzt.unwrap_or(0), port, jetzt)?
            else {
                return Ok(None);
            };
            beleg.push_str(&probe);
        }
    }
    Ok(Some(Haltangebot {
        marker,
        abdruck: identitaet::abdruck(&beleg),
    }))
}

/// Unmittelbar nach einer positiven Desktopbestätigung aufrufen. Vor einem gemeinsamen
/// Wiederanlauf wird der eingerichtete Echtgeldbereich dauerhaft und gesondert verriegelt.
pub fn papier_aufheben(
    daten: &Path,
    gesehen: &str,
    bestaetigt_am: Zeitpunkt,
) -> Result<(), String> {
    // Wie beim Versand: zuerst die Abgleichgeneration, danach die Haltverwaltung sperren.
    let _generation = crate::papierabgleich::generation_sperren(daten)?;
    let _sperre = speicher::sperren(daten)?;
    let angebot = papier_angebot(daten, bestaetigt_am)?
        .filter(|a| a.abdruck() == gesehen)
        .ok_or("Das Angebot hat sich geändert. Prüfe den Halt erneut.")?;
    if angebot.marker != BEREICH
        && let Some(echt) = echt(daten)?
    {
        speicher::schreiben(&echt.daten().join(E3_HALT), "E3-Freigabe erforderlich\n")?;
    }
    let pfad = daten.join(angebot.marker);
    let bisher = speicher::lesen(&pfad)?.ok_or("Dieser Halt ist bereits aufgehoben.")?;
    crate::papierabgleich::nach_halt_entwerten(daten, gesehen)?;
    std::fs::remove_file(&pfad).map_err(|_| "Der Halt konnte nicht aufgehoben werden.")?;
    if verzeichnis_sync(&pfad).is_err() {
        speicher::schreiben(&pfad, &bisher)?;
        return Err("Der Wiederanlauf konnte nicht dauerhaft gesichert werden.".into());
    }
    Ok(())
}
