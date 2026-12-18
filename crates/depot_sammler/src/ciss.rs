//! Tagesstand des New CISS. Die EZB liefert beide Märkte in einem Abruf.
//! Das eigene Journal trennt die Messung von Nachrichten, KI-Fragen und Handelsaufträgen.

use std::{collections::BTreeMap, path::Path};

use depot_journal::{Journal, NachrichtBeleg};
use depot_kern::{Datum, Zeitpunkt};

use crate::{Netz, Zugang, ergebnisse::merke_abruf, sammeln::lege_ab};

#[cfg(test)]
mod tests;

const ADRESSE: &str = "https://data-api.ecb.europa.eu/service/data/CISS/D.U2+US.Z0Z.4F.EC.SS_CIN.IDX?format=csvdata&detail=dataonly&lastNObservations=61";
const QUELLE: &str = "ezb-ciss";
const KOPF: &str = "KEY,FREQ,REF_AREA,CURRENCY,PROVIDER_FM,INSTRUMENT_FM,PROVIDER_FM_ID,DATA_TYPE_FM,TIME_PERIOD,OBS_VALUE";
const ABLAGE: &str = "Der Tagesstand konnte nicht gespeichert werden.";
const UHR: &str = "Die Abrufzeit ist nicht eindeutig.";

// Die API liefert mehr als vier Nachkommastellen. Für den Rang vor dem Vergleich
// weder runden noch in Gleitkommazahlen umwandeln.
fn index(text: &str) -> Option<u128> {
    let (ganz, bruch) = text.split_once('.').unwrap_or((text, ""));
    if !matches!(ganz, "0" | "1")
        || bruch.len() > 30
        || text.ends_with('.')
        || !bruch.bytes().all(|b| b.is_ascii_digit())
        || (ganz == "1" && bruch.bytes().any(|b| b != b'0'))
    {
        return None;
    }
    format!("{ganz}{bruch:0<30}").parse().ok()
}

fn rang(reihe: &BTreeMap<Datum, u128>, heute: Datum) -> Option<(Datum, usize)> {
    let (&tag, &wert) = reihe.last_key_value()?;
    if reihe.len() != 61
        || tag >= heute
        || tag < heute.plus_tage(-5)?
        || *reihe.first_key_value()?.0 < tag.plus_tage(-100)?
    {
        return None;
    }
    Some((tag, reihe.range(..tag).filter(|(_, v)| **v < wert).count()))
}

fn auswerten(roh: &[u8], heute: Datum) -> Option<(Datum, String)> {
    let mut zeilen = std::str::from_utf8(roh)
        .ok()?
        .trim_start_matches('\u{feff}')
        .lines();
    if zeilen.next()? != KOPF {
        return None;
    }
    let mut euro = BTreeMap::new();
    let mut usa = BTreeMap::new();
    for zeile in zeilen {
        let (reihe, rest) = if let Some(rest) =
            zeile.strip_prefix("CISS.D.U2.Z0Z.4F.EC.SS_CIN.IDX,D,U2,Z0Z,4F,EC,SS_CIN,IDX,")
        {
            (&mut euro, rest)
        } else {
            (
                &mut usa,
                zeile.strip_prefix("CISS.D.US.Z0Z.4F.EC.SS_CIN.IDX,D,US,Z0Z,4F,EC,SS_CIN,IDX,")?,
            )
        };
        let (datum, wert) = rest.split_once(',')?;
        if reihe.insert(Datum::lies(datum)?, index(wert)?).is_some() || reihe.len() > 61 {
            return None;
        }
    }
    let (tag, eu) = rang(&euro, heute)?;
    let (us_tag, us) = rang(&usa, heute)?;
    (tag == us_tag).then(|| (tag, format!("v1 {tag} {eu} {us}")))
}

/// Höchstens ein Versuch pro Frankfurter Tag, auch bei Zeitüberschreitung oder HTTP 429.
/// Gibt ausschließlich feste Fehlertexte aus. Die Rohdaten bleiben lokal.
pub fn sammle(
    daten: &Path,
    netz: &mut dyn Netz,
    zugang: &Zugang,
    uhr: &mut dyn FnMut() -> Option<Zeitpunkt>,
) -> Result<Option<Datum>, &'static str> {
    let start = uhr().ok_or(UHR)?;
    let heute = start.frankfurt_tag().ok_or(UHR)?;
    let ablage = daten.join("roh");
    if !merke_abruf(&ablage, QUELLE, heute).map_err(|_| ABLAGE)? {
        return Ok(None);
    }
    let roh = netz.hole(ADRESSE).map_err(|_| "Abruf fehlgeschlagen.")?;
    let abruf = uhr()
        .filter(|t| *t >= start && t.frankfurt_tag() == Some(heute))
        .ok_or(UHR)?;
    if zugang.steht_in(&roh) {
        return Err("Antwort vom Schlüsselschutz verworfen.");
    }
    let (tag, text) =
        auswerten(&roh, heute).ok_or("Kein vollständiger aktueller Stand für beide Regionen.")?;
    let ordner = daten.join("papier");
    std::fs::create_dir_all(&ordner).map_err(|_| ABLAGE)?;
    let pfad = ordner.join("ezb-ciss.txt");
    if !Journal::eingerichtet(&pfad).map_err(|_| ABLAGE)? {
        Journal::einrichten(&pfad).map_err(|_| ABLAGE)?;
    }
    let mut journal = Journal::oeffnen(&pfad).map_err(|_| ABLAGE)?;
    if journal
        .stand()
        .nachrichten()
        .last()
        .is_some_and(|b| b.abruf().frankfurt_tag() >= Some(heute))
    {
        return Ok(None);
    }
    // Der Beleg beschreibt unsere Auswertung beim Empfang. Den Beobachtungstag der
    // EZB führen wir separat, eine Veröffentlichungsuhrzeit wird nicht unterstellt.
    let beleg = NachrichtBeleg::neu(QUELLE, abruf, &roh, abruf, &text).map_err(|_| ABLAGE)?;
    lege_ab(&ablage, QUELLE, abruf, ".csv", &roh).map_err(|_| ABLAGE)?;
    journal.belege_nachricht(&beleg).map_err(|_| ABLAGE)?;
    Ok(Some(tag))
}
