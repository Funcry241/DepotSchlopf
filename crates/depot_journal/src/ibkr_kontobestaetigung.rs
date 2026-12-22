//! Lokale Bestätigung der drei Merkmale für das aktuell eingerichtete Papierkonto.

use std::fs;
use std::path::Path;

use depot_kern::Datum;
use depot_kern::ibkr_papier::kontonummer_gueltig;

use crate::bereich::{Bereich, Papier};
use crate::datei::{datei_da, kein_link_im_pfad, schreibe_atomar};

const DATEI: &str = "ibkr-papier-kontobestaetigung.txt";
pub const BASIS_EUR: &str = " Basiswährung EUR durch Papier-Gateway bestätigt.";
const AUTO_FORMAT: &str = "ibkr-papier-kontobestaetigung-v3";
const FORMAT: &str = "ibkr-papier-kontobestaetigung-v2";
const ALT_FORMAT: &str = "ibkr-papier-kontobestaetigung-v1";
const ENTWERTET: &str = "entwertet\n";
const STANDARD: &str = "eur;tiered-annahme;aktien-etf";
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
    Ok(profil(papier)?.map(|(tag, _)| tag))
}

/// Bei automatisch belegter Währung ist vor der Probe ein frischer Abruf nötig.
pub fn automatische_basis(papier: &Bereich<Papier>) -> Result<bool, String> {
    let _sperre = crate::bereichshalt::sperren(papier.daten())?;
    profil(papier)?
        .map(|(_, automatisch)| automatisch)
        .ok_or_else(|| LESEFEHLER.into())
}

fn profil(papier: &Bereich<Papier>) -> Result<Option<(Datum, bool)>, String> {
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
        .or_else(|| text.strip_prefix(AUTO_FORMAT))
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
            (belegt == merkmale || (merkmale == MERKMALE && belegt == STANDARD))
                .then_some((konto, Datum::lies(tag)?))
        })
        .ok_or(LESEFEHLER)?;
    Ok((konto == papier.konto()).then_some((datum, text.starts_with(AUTO_FORMAT))))
}

/// Nur das zusammengehörige Beobachtungspaar des heutigen, abgeschlossenen
/// Abgleichs der laufenden Dienstgeneration zählt. Keine alten Anzeigeersatzwerte.
pub fn euro_belegt(papier: &Bereich<Papier>, heute: Datum, cache: &mut crate::Lesecache) -> bool {
    let pfad = papier
        .daten()
        .join("ibkr-papier")
        .join(papier.konto())
        .join("journal.txt");
    let Ok((stand, _)) = cache.lesen(&pfad, u64::MAX) else {
        return false;
    };
    if crate::papierabgleich::aktueller_abschluss(papier, stand).map(|a| a.0) != Some(heute) {
        return false;
    }
    let mut rueckwaerts = stand.beobachtungen().iter().rev();
    if !rueckwaerts.any(|(_, text)| text.starts_with("papierabgleich-v1;")) {
        return false;
    }
    rueckwaerts.next().is_some_and(|(tag, text)| {
        *tag == heute
            && crate::papierabgleich::ergebnis(text) == Some(true)
            && text
                .split(depot_kern::ibkr_papier::ABGLEICH_FELDTRENNER)
                .next()
                .is_some_and(|kopf| kopf.ends_with(BASIS_EUR))
    })
}

/// Schreibt die ausdrückliche Bestätigung für das noch immer ausgewählte Papierkonto.
pub fn speichern(
    papier: &Bereich<Papier>,
    datum: Datum,
    merkmale: Kontomerkmale,
) -> Result<(), String> {
    if !(merkmale.tiered && merkmale.aktien_etf_rechte) {
        return Err("Tarif und Handelsrechte müssen bestätigt sein.".into());
    }
    schreiben(papier, datum, merkmale.eur, MERKMALE)
}

/// Nur für das Papierprofil. Die Tarifannahme bleibt vom manuellen Beleg unterscheidbar.
pub fn mit_standardtarif(
    papier: &Bereich<Papier>,
    datum: Datum,
    eur_manuell: bool,
    aktien_etf_rechte: bool,
) -> Result<(), String> {
    if !aktien_etf_rechte || depot_kern::messlatte::ibkr::LANGFRIST.tarif != "Tiered" {
        return Err("Handelsrechte fehlen oder der Papiertarif passt nicht.".into());
    }
    schreiben(papier, datum, eur_manuell, STANDARD)
}

fn schreiben(
    papier: &Bereich<Papier>,
    datum: Datum,
    eur_manuell: bool,
    quelle: &str,
) -> Result<(), String> {
    let _generation = if eur_manuell {
        None
    } else {
        Some(crate::papierabgleich::generation_sperren(papier.daten())?)
    };
    if !eur_manuell && !euro_belegt(papier, datum, &mut crate::Lesecache::default()) {
        return Err("Aktueller EUR-Nachweis fehlt.".into());
    }
    let format = if eur_manuell { FORMAT } else { AUTO_FORMAT };
    let _sperre = crate::bereichshalt::sperren(papier.daten())?;
    if !aktuelles_konto(papier) {
        return Err("Das eingerichtete Papierkonto hat sich geändert.".into());
    }
    let pfad = papier.daten().join(DATEI);
    vorhanden(&pfad)?;
    let beleg = format!("{format};{};{datum};{quelle}\n", papier.konto());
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
