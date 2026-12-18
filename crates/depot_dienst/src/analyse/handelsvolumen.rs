//! Handelsaktivität aus genau der zum Papiertag gewählten Kursantwort.
//! Ein fehlender Volumenbeleg ist kein ruhiger Handelstag.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::Path;

use depot_journal::{KursBeleg, Stand};
use depot_kern::liste::{beobachtungsliste, boerse_von, quelle};
use depot_kern::{Boerse, Datum, Isin, Zeitpunkt, abdruck::sha256_hex};
use depot_lage::{datum_text, html::maskiere};

use super::prozent;

#[cfg(test)]
mod tests;

const MAX_BYTES: u64 = 64 * 1024;
const TAGE: usize = 20;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Messung {
    kurstag: Datum,
    anteil_bp: i64,
    pub(super) darueber: bool,
}

impl Messung {
    fn text(self) -> String {
        if self.anteil_bp == 10_000 && self.darueber {
            "knapp über 100 %".into()
        } else {
            prozent(Some(self.anteil_bp))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Luecke {
    Kurs,
    Datei,
    Abdruck,
    Reihe,
    Split,
}

impl Luecke {
    fn text(self) -> &'static str {
        match self {
            Self::Kurs => "Kursgrundlage fehlt oder passt nicht",
            Self::Datei => "Originaldatei fehlt oder ist nicht lesbar",
            Self::Abdruck => "Dateiabdruck weicht ab",
            Self::Reihe => "keine vollständige Volumenreihe",
            Self::Split => "Split oder Splitverdacht",
        }
    }
}

type Ergebnis = Result<Messung, Luecke>;
pub(super) type Tabelle = BTreeMap<(Datum, Isin), Ergebnis>;

pub(super) fn anzeige(wert: Option<&Ergebnis>) -> String {
    wert.copied()
        .unwrap_or(Err(Luecke::Kurs))
        .map_or_else(|grund| format!("offen · {}", grund.text()), Messung::text)
}

// Entspricht depot_sammler::sammeln::lege_ab. Nur feste Quellen und geprüfte ISINs.
fn original(daten: &Path, beleg: &KursBeleg, platz: Boerse) -> Result<String, Luecke> {
    let roh = daten.join("roh");
    let ordner = roh.join(quelle(platz));
    if ![daten, &roh, &ordner]
        .into_iter()
        .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
    {
        return Err(Luecke::Datei);
    }
    let zeit = beleg.abruf().to_string().replace(['-', ':'], "");
    let pfad = ordner.join(format!("{zeit}_{}.csv", beleg.isin()));
    if !fs::symlink_metadata(&pfad).is_ok_and(|m| m.is_file() && m.len() <= MAX_BYTES) {
        return Err(Luecke::Datei);
    }
    let mut bytes = Vec::new();
    let n = File::open(pfad)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| Luecke::Datei)?;
    if u64::try_from(n).map_err(|_| Luecke::Datei)? > MAX_BYTES {
        return Err(Luecke::Datei);
    }
    if sha256_hex(&bytes) != beleg.roh() {
        return Err(Luecke::Abdruck);
    }
    String::from_utf8(bytes).map_err(|_| Luecke::Reihe)
}

fn messung(
    text: &str,
    beleg: &KursBeleg,
    platz: Boerse,
    kurstag: Datum,
    meldungen: &[depot_journal::NachrichtBeleg],
    stichtag: Zeitpunkt,
) -> Ergebnis {
    let kopf = text.lines().next().ok_or(Luecke::Reihe)?;
    let eindeutig = |name| {
        kopf.split(',')
            .filter(|s| s.trim().eq_ignore_ascii_case(name))
            .count()
            == 1
    };
    if !eindeutig("volume") || (platz == Boerse::Nyse && !eindeutig("splitFactor")) {
        return Err(Luecke::Reihe);
    }
    // Der vorhandene CSV-Leser prüft die Datumsfolge und liest auch bei
    // absteigender Reihenfolge das rohe volume des jeweiligen Datums.
    let reihe = depot_kern::tiingo::lies_tageskurse(text).map_err(|_| Luecke::Reihe)?;
    if platz == Boerse::Xetra
        && !reihe
            .kurse
            .iter()
            .any(|k| k.datum == kurstag && k.schluss == beleg.kurs().preis())
    {
        return Err(Luecke::Kurs);
    }
    let mut tag = kurstag;
    let mut vorher = Vec::with_capacity(TAGE);
    let stueck = |tag| {
        let zeile = reihe
            .marktdaten
            .iter()
            .find(|z| z.datum == tag)
            .ok_or(Luecke::Reihe)?;
        if platz == Boerse::Nyse {
            match zeile.split_faktor.as_deref() {
                Some("1") => {}
                None => return Err(Luecke::Reihe),
                Some(_) => return Err(Luecke::Split),
            }
        }
        zeile
            .volumen
            .filter(|v| *v > 0)
            .map(i128::from)
            .ok_or(Luecke::Reihe)
    };
    let aktuell = stueck(tag)?;
    for _ in 0..TAGE {
        tag = platz.bezugstag(tag).ok_or(Luecke::Reihe)?;
        vorher.push(stueck(tag)?);
    }
    let kennung = format!("({}) am ", beleg.isin());
    if meldungen.iter().filter(|b| b.abruf() <= stichtag).any(|b| {
        (b.quelle() == depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT
            && b.text().contains(&kennung)
            && b.zeit()
                .frankfurt_tag()
                .is_some_and(|t| (tag..=kurstag).contains(&t)))
            || depot_journal::kapitalmassnahme::tiingo_split(b)
                .is_some_and(|(i, t)| &i == beleg.isin() && (tag..=kurstag).contains(&t))
    }) {
        return Err(Luecke::Split);
    }
    vorher.sort_unstable();
    // Bei 20 Tagen sind das zehnte und elfte Element die beiden mittleren.
    // Halbe Stücke im Median bleiben für den Gruppenvergleich exakt erhalten.
    let doppelt = vorher
        .get(9)
        .zip(vorher.get(10))
        .and_then(|(a, b)| a.checked_add(*b))
        .ok_or(Luecke::Reihe)?;
    let zaehler = aktuell.checked_mul(2).ok_or(Luecke::Reihe)?;
    let anteil_bp = zaehler
        .checked_mul(10_000)
        .and_then(|n| n.checked_div(doppelt))
        .and_then(|n| i64::try_from(n).ok())
        .ok_or(Luecke::Reihe)?;
    Ok(Messung {
        kurstag,
        anteil_bp,
        darueber: zaehler > doppelt,
    })
}

fn pruefe(daten: &Path, stand: &Stand, tag: Datum, beleg: &KursBeleg) -> Ergebnis {
    let platz = boerse_von(beleg.isin()).ok_or(Luecke::Kurs)?;
    let kurstag = platz.bezugstag(tag).ok_or(Luecke::Kurs)?;
    if beleg.quelle() != quelle(platz)
        || beleg.kurs().handelstag() != kurstag
        || platz.schluss(kurstag) != Some(beleg.kurs().zeitpunkt())
    {
        return Err(Luecke::Kurs);
    }
    let text = original(daten, beleg, platz)?;
    let meldungen = stand.nachrichten_bis_stichtag(tag).ok_or(Luecke::Kurs)?;
    messung(
        &text,
        beleg,
        platz,
        kurstag,
        meldungen,
        stand.wissensstichtag(tag).ok_or(Luecke::Kurs)?,
    )
}

pub(super) fn tabelle(
    daten: &Path,
    stand: &Stand,
    tage: impl Iterator<Item = Datum>,
    jetzt: Zeitpunkt,
) -> Tabelle {
    let mut werte = Tabelle::new();
    for tag in tage {
        if stand.wissensstichtag(tag).is_none_or(|zeit| zeit > jetzt) {
            continue;
        }
        for beleg in stand.kursgrundlage(tag).into_iter().flatten() {
            werte.insert(
                (tag, beleg.isin().clone()),
                pruefe(daten, stand, tag, beleg),
            );
        }
    }
    werte
}

pub(crate) fn html(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> String {
    let Some(tag) = stand
        .tage_mit_wissensstichtag()
        .filter(|&t| stand.wissensstichtag(t).is_some_and(|z| z <= jetzt))
        .max()
    else {
        return "<p>Handelsvolumen · noch kein Wissensstichtag im Papierdepot.</p>".into();
    };
    let werte = tabelle(daten, stand, std::iter::once(tag), jetzt);
    let liste = beobachtungsliste().unwrap_or_default();
    let belegt = werte.values().filter(|w| w.is_ok()).count();
    let mut html = format!(
        "<details><summary>Handelsvolumen am Papiertag {} · {belegt} von {} Werten belegt</summary>\
        <p>100 % entsprechen dem Median der 20 Handelstage vor dem jeweiligen Kurstag. \
        Die Angabe zeigt die Handelsaktivität und gibt keine Kursrichtung vor. \
        Der Prüfbericht im Analyse-Export vergleicht Kauf, Halten und Verkauf nach Handelskosten.</p><ul>",
        datum_text(tag),
        liste.len()
    );
    for wert in liste {
        let eintrag = werte.get(&(tag, wert.isin));
        let zeit = eintrag
            .and_then(|e| e.as_ref().ok())
            .map_or_else(String::new, |m| format!(" · {}", datum_text(m.kurstag)));
        let _ = write!(
            html,
            "<li>{}{} · {} · {}</li>",
            maskiere(&wert.name),
            zeit,
            quelle(wert.boerse),
            maskiere(&anzeige(eintrag))
        );
    }
    html.push_str("</ul></details>");
    html
}
