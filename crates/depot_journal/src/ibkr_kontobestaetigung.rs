//! Lokale Bestätigung der drei Merkmale für das aktuell eingerichtete Papierkonto.

use std::fs;
use std::path::Path;

use depot_kern::Datum;
use depot_kern::ibkr_papier::kontonummer_gueltig;

use crate::bereich::{Bereich, Papier};
use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};

const DATEI: &str = "ibkr-papier-kontobestaetigung.txt";
const FORMAT: &str = "ibkr-papier-kontobestaetigung-v2";
const ALT_FORMAT: &str = "ibkr-papier-kontobestaetigung-v1";
const ENTWERTET: &str = "entwertet\n";
const MERKMALE: &str = "eur;tiered;aktien-etf";
const ALT_MERKMALE: &str = "cash;eur;tiered;aktien-etf";
const LESEFEHLER: &str = "Die Papierkontobestätigung ist nicht lesbar.";

/// Vom Bediener anhand des Papierkontoprofils bestätigte Angaben.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kontomerkmale {
    pub eur: bool,
    pub tiered: bool,
    pub aktien_etf_rechte: bool,
}

fn vorhanden(pfad: &Path) -> Result<bool, String> {
    kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|_| LESEFEHLER.into())
}

fn aktuelles_konto(papier: &Bereich<Papier>) -> bool {
    Bereich::<Papier>::laden(papier.daten()).as_ref() == Ok(papier)
}

/// Liest das Datum der gültigen lokalen Bestätigung für dieses Papierkonto.
pub fn lesen(papier: &Bereich<Papier>) -> Result<Option<Datum>, String> {
    let _sperre = crate::bereichshalt::sperren(papier.daten())?;
    datum_lesen(papier)
}

/// Ausschließlich Anzeige. Liefert keinen datierten Beleg für die Auftragsprüfung.
/// Die atomar ersetzte Datei ohne Schreibsperre lesen und das Konto erneut abgleichen.
pub fn anzeige(papier: &Bereich<Papier>, heute: Datum) -> Result<bool, String> {
    let datum = datum_lesen(papier)?;
    if !aktuelles_konto(papier) || datum.is_some_and(|tag| tag > heute) {
        return Err(LESEFEHLER.into());
    }
    Ok(datum.is_some())
}

fn datum_lesen(papier: &Bereich<Papier>) -> Result<Option<Datum>, String> {
    let pfad = papier.daten().join(DATEI);
    if !aktuelles_konto(papier) || !vorhanden(&pfad)? {
        return Ok(None);
    }
    let text = fs::read_to_string(pfad).map_err(|_| LESEFEHLER)?;
    if text == ENTWERTET {
        return Ok(None);
    }
    let (merkmale, rest) = text
        .strip_prefix(FORMAT)
        .map(|rest| (MERKMALE, rest))
        .or_else(|| {
            text.strip_prefix(ALT_FORMAT)
                .map(|rest| (ALT_MERKMALE, rest))
        })
        .ok_or(LESEFEHLER)?;
    let (konto, datum) = rest
        .strip_prefix(';')
        .and_then(|s| s.strip_suffix('\n'))
        .and_then(|s| s.split_once(';'))
        .filter(|(konto, _)| kontonummer_gueltig(konto))
        .and_then(|(konto, s)| {
            let (tag, belegt) = s.split_once(';')?;
            (belegt == merkmale).then_some((konto, Datum::lies(tag)?))
        })
        .ok_or(LESEFEHLER)?;
    Ok((konto == papier.konto()).then_some(datum))
}

/// Schreibt die ausdrückliche Bestätigung für das noch immer ausgewählte Papierkonto.
pub fn speichern(
    papier: &Bereich<Papier>,
    datum: Datum,
    merkmale: Kontomerkmale,
) -> Result<(), String> {
    if !(merkmale.eur && merkmale.tiered && merkmale.aktien_etf_rechte) {
        return Err("Bitte bestätige alle drei Kontoangaben.".into());
    }
    let _sperre = crate::bereichshalt::sperren(papier.daten())?;
    if !aktuelles_konto(papier) {
        return Err("Das eingerichtete Papierkonto hat sich geändert.".into());
    }
    let pfad = papier.daten().join(DATEI);
    vorhanden(&pfad)?;
    let beleg = format!("{FORMAT};{};{datum};{MERKMALE}\n", papier.konto());
    schreibe_atomar(&pfad, beleg.as_bytes())
        .map_err(|_| "Die Papierkontobestätigung konnte nicht gespeichert werden.".into())
}

/// Vor jeder Kontoumstellung aufgerufen, unter derselben Sperre wie die Einstellung selbst.
pub(crate) fn vor_kontowechsel(daten: &Path) -> Result<(), String> {
    let pfad = daten.join(DATEI);
    if vorhanden(&pfad)? {
        schreibe_atomar(&pfad, ENTWERTET.as_bytes())
            .map_err(|_| "Die vorige Papierkontobestätigung konnte nicht entwertet werden.")?;
    }
    Ok(())
}
