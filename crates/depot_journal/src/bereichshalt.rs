//! Ein gesetzter Halt bleibt über Dienstneustarts bestehen. Der gemeinsame Not-Halt
//! gilt auch für Bereiche, die erst nach dem Stopp eingerichtet werden.

use crate::datei::{datei_da, kein_link_im_pfad, verzeichnis_sync};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::Path;

const BEREICH: &str = "bereich.halt";
const BEIDE: &str = "not-halt";
const VERWECHSLUNG: &str = "not-halt-kontoverwechslung";
const GRUND: &str = "Not-Halt: Kontoverwechslung. Prüfe die Konten an beiden Gateways.";

fn ist_gesetzt(pfad: &Path) -> Result<bool, String> {
    kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|e| format!("Haltstatus nicht sicher lesbar: {e:?}"))
}

fn markiere(daten: &Path, name: &str) -> Result<(), String> {
    let pfad = daten.join(name);
    kein_link_im_pfad(&pfad).map_err(|e| format!("Halt kann nicht gespeichert werden: {e:?}"))?;
    fs::create_dir_all(daten).map_err(|e| format!("Datenverzeichnis für Halt: {e}"))?;
    match File::create_new(&pfad) {
        Ok(marker) => marker
            .sync_all()
            .map_err(|e| format!("Halt nicht gesichert: {e}"))?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists && ist_gesetzt(&pfad)? => {}
        Err(e) => return Err(format!("Halt kann nicht gespeichert werden: {e}")),
    }
    verzeichnis_sync(&pfad)
}

/// Sperrt neue Aufträge ausschließlich für diesen Bereich.
pub fn setzen(bereichsdaten: &Path) -> Result<(), String> {
    markiere(bereichsdaten, BEREICH)
}

/// Sperrt neue Aufträge für Papier und Echt mit einem gemeinsamen Verzeichniseintrag.
pub fn nothalt(daten: &Path) -> Result<(), String> {
    markiere(daten, BEIDE)
}

/// Eine falsche Kontoart am lokalen Gateway verriegelt beide Bereiche. Meldet
/// dieselbe Kennung an beiden Ports, passt die Kontoart an mindestens einem nicht.
/// Die Prüfung des genau eingerichteten Kontos erfolgt anschließend im jeweiligen Bereich.
pub fn pruefe_gatewaykonten(daten: &Path, port: u16, gemeldet: &[String]) -> Result<(), String> {
    let verwechselt = gemeldet.iter().any(|konto| match port {
        4002 => super::bereich::echtkonto_gueltig(konto),
        4001 => depot_kern::ibkr_papier::kontonummer_gueltig(konto),
        _ => false,
    });
    if verwechselt {
        markiere(daten, VERWECHSLUNG)?;
        return Err(GRUND.into());
    }
    Ok(())
}

/// Liest beide Sperren frisch. Bereits begonnene Aufträge bleiben Gegenstand des Abgleichs.
pub fn pruefe(daten: &Path, bereichsdaten: &Path) -> Result<(), String> {
    if ist_gesetzt(&daten.join(VERWECHSLUNG))? {
        return Err(GRUND.into());
    }
    if ist_gesetzt(&daten.join(BEIDE))? {
        return Err("Not-Halt für Papier und Echtgeld ist gesetzt.".into());
    }
    if ist_gesetzt(&bereichsdaten.join(BEREICH))? {
        return Err("Der Handel in diesem Bereich ist angehalten.".into());
    }
    Ok(())
}
