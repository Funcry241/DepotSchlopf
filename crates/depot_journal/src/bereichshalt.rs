//! Ein gesetzter Halt bleibt über Dienstneustarts bestehen. Der gemeinsame Not-Halt
//! gilt auch für Bereiche, die erst nach dem Stopp eingerichtet werden.

mod aufheben;
mod identitaet;
mod speicher;

pub use aufheben::{Haltangebot, papier_angebot, papier_aufheben};
pub use identitaet::{Generation, probe_beginnen, probe_bestaetigen, probe_verwerfen};
pub(crate) use speicher::sperren;

use crate::datei::{datei_da, kein_link_im_pfad};
use std::path::Path;

const BEREICH: &str = "bereich.halt";
const BEIDE: &str = "not-halt";
const VERWECHSLUNG: &str = "not-halt-kontoverwechslung";
const GRUND: &str = "Not-Halt: Kontoverwechslung.";

fn ist_gesetzt(pfad: &Path) -> Result<bool, String> {
    kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|_| "Der Haltstatus ist nicht lesbar.".into())
}

// Alte unterbrochene Ersetzungen sind kein Freibeleg. Nie eine
// Zwischendatei als gültige Generation oder als Quittung verwenden.
fn gesperrt(daten: &Path, name: &str) -> Result<bool, String> {
    Ok(ist_gesetzt(&daten.join(name))? || ist_gesetzt(&daten.join(format!("{name}.tmp")))?)
}

/// Vor der Verlustberechnung unter Sperre einen dauerhaften Vorbehalt
/// anlegen. Nur eine vollständig erfolgreiche Prüfung ohne Halt entfernt ihn.
/// Ein Abbruch hinterlässt einen gewöhnlichen, gesperrten Bereich.
pub fn wertpruefung(
    daten: &Path,
    pruefen: impl FnOnce() -> Result<bool, &'static str>,
) -> Result<bool, String> {
    let _lock = sperren(daten)?;
    let ziel = daten.join(BEREICH);
    if ist_gesetzt(&ziel)? {
        return Ok(true);
    }
    speicher::beginnen(&ziel, speicher::BEGONNEN)?;
    if ist_gesetzt(&daten.join("bereich.halt.tmp"))? {
        return Ok(true);
    }
    if pruefen()? {
        speicher::neu(daten, BEREICH)?;
        return Ok(true);
    }
    std::fs::remove_file(&ziel).map_err(|_| "Wertprüfung blieb gesperrt.")?;
    crate::datei::verzeichnis_sync(&ziel)?;
    Ok(false)
}

/// Sperrt neue Aufträge ausschließlich für diesen Bereich.
pub fn setzen(bereichsdaten: &Path) -> Result<(), String> {
    speicher::markierung(bereichsdaten, BEREICH)
}

/// Setzt unter der bereits gehaltenen Haltverwaltungssperre einen Bereichshalt.
/// Ein schon gültiger Halt behält seine Generation.
pub(crate) fn setze_unter_sperre(bereichsdaten: &Path) -> Result<(), String> {
    if let Some(inhalt) = speicher::lesen(&bereichsdaten.join(BEREICH))?
        && inhalt != speicher::BEGONNEN
    {
        speicher::generation(BEREICH, &inhalt)?;
        return Ok(());
    }
    speicher::neu(bereichsdaten, BEREICH).map(|_| ())
}

/// Rückmeldung für den Taster. Eine Kontoverwechslung allein bestätigt den Not-Halt nicht.
pub fn nothalt_aktiv(daten: &Path) -> Result<bool, String> {
    ist_gesetzt(&daten.join(BEIDE))
}

/// Sperrt neue Aufträge für Papier und Echt mit einem gemeinsamen Verzeichniseintrag.
pub fn nothalt(daten: &Path) -> Result<(), String> {
    speicher::markierung(daten, BEIDE)
}

/// Eine falsche Kontoart am lokalen Gateway verriegelt beide Bereiche. Meldet
/// dieselbe Kennung an beiden Ports, passt die Kontoart an mindestens einem nicht.
/// Die Prüfung des genau eingerichteten Kontos erfolgt anschließend im jeweiligen Bereich.
pub fn pruefe_gatewaykonten(daten: &Path, port: u16, gemeldet: &[String]) -> Result<(), String> {
    if verwechselt(port, gemeldet) {
        speicher::markierung(daten, VERWECHSLUNG)?;
        return Err(GRUND.into());
    }
    Ok(())
}

fn verwechselt(port: u16, gemeldet: &[String]) -> bool {
    gemeldet.iter().any(|konto| match port {
        4002 => super::bereich::echtkonto_gueltig(konto),
        4001 => depot_kern::ibkr_papier::kontonummer_gueltig(konto),
        _ => false,
    })
}

/// Ist gerade eine Kontoverwechslung an den Gateways verriegelt?
pub fn ist_kontoverwechslung(daten: &Path) -> Result<bool, String> {
    gesperrt(daten, VERWECHSLUNG)
}

// Aufrufer hält den Haltverwaltungs-Lock während der gesamten Kontoumstellung.
pub(crate) fn vor_kontowechsel(daten: &Path, echt_wird_eingerichtet: bool) -> Result<(), String> {
    if ist_kontoverwechslung(daten)? {
        speicher::neu_mit_einrichtung(daten, VERWECHSLUNG, echt_wird_eingerichtet)?;
    }
    Ok(())
}

/// Liest die gemeinsamen Sperren für Papier und Echtgeld.
pub fn pruefe_gemeinsam(daten: &Path) -> Result<(), String> {
    if gesperrt(daten, VERWECHSLUNG)? {
        return Err(GRUND.into());
    }
    if gesperrt(daten, BEIDE)? {
        return Err("Not-Halt für Papier und Echtgeld ist gesetzt.".into());
    }
    Ok(())
}

/// Ob der Bereich ausdrücklich angehalten wurde, unabhängig von fehlenden Nachweisen.
pub fn ist_bereichshalt(daten: &Path, bereichsdaten: &Path) -> Result<bool, String> {
    Ok(gesperrt(bereichsdaten, BEREICH)?
        || (bereichsdaten == daten.join("echt")
            && ist_gesetzt(&bereichsdaten.join(aufheben::E3_HALT))?))
}

/// Liest beide Sperren frisch. Bereits begonnene Aufträge bleiben Gegenstand des Abgleichs.
pub fn pruefe(daten: &Path, bereichsdaten: &Path) -> Result<(), String> {
    pruefe_gemeinsam(daten)?;
    if gesperrt(bereichsdaten, BEREICH)? {
        return Err("Der Handel in diesem Bereich ist angehalten.".into());
    }
    if bereichsdaten == daten.join("echt") {
        if crate::bereich::Bereich::<crate::bereich::Echt>::ruecksicherung_offen(daten)
            .map_err(|_| "Rücksicherungsstatus nicht lesbar.")?
        {
            return Err("Echtgeld nach Rücksicherung gesperrt. Aktuellen Stand abgleichen.".into());
        }
        if ist_gesetzt(&bereichsdaten.join(aufheben::E3_HALT))? {
            return Err("Echtgeld bleibt gesperrt.".into());
        }
        if let Some(bereich) = crate::bereich::Bereich::<crate::bereich::Echt>::laden(daten)
            .map_err(|_| "Echtkonto nicht lesbar.")?
        {
            let beleg = bereich
                .letzte_gatewaykontoart()
                .map_err(|_| crate::bereich::KONTOART_UNLESBAR)?
                .ok_or(crate::bereich::KONTOART_FEHLT)?;
            if let Some(grund) = beleg.haltgrund() {
                return Err(grund);
            }
        }
    }
    Ok(())
}

/// Reine Archivprüfung. Eine begonnene Sperre ist kein Freibeleg.
/// Gemeinsame Zähler können nach weiteren Ereignissen höher als der Marker sein.
pub fn pruefe_sicherung(daten: &Path) -> Result<(), String> {
    let stand = speicher::hoechste(daten)?;
    for name in [BEIDE, VERWECHSLUNG, BEREICH] {
        if let Some(text) = speicher::lesen(&daten.join(name))?
            && let Some(nr) = speicher::generation(name, &text)?
            && stand.is_none_or(|s| nr > s)
        {
            return Err("Gemeinsamer Halt und Generation widersprechen sich.".into());
        }
    }
    let echt = daten.join("echt");
    let zaehler = speicher::hoechste(&echt)?;
    let marker = speicher::lesen(&echt.join(BEREICH))?;
    if let Some(text) = marker {
        if let Some(nr) = speicher::generation(BEREICH, &text)?
            && zaehler != Some(nr)
        {
            return Err("Echthalt und Generation widersprechen sich.".into());
        }
    } else if zaehler.is_some() {
        return Err("Echthalt fehlt trotz vorhandener Generation.".into());
    }
    Ok(())
}
