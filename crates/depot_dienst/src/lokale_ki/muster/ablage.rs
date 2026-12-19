//! Daten ausschließlich im Papierordner. Jeder Fall hat einen festen Namen.
//! Fehlende oder beschädigte Nachweise niemals durch spätere Tipps ersetzen.
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;

use depot_kern::{Zeitpunkt, abdruck::sha256_hex};

use super::super::speicher::datei;
use super::lernen::{Fall, Tipp};

pub(super) struct Stand<'a> {
    pub zeit: Zeitpunkt,
    pub journal: &'a [u8],
}

// Das Journal ist bereits vollständig geprüft. Die letzte Zeile enthält
// den Kettenabdruck. Dadurch kostet ein alter Tipp keinen weiteren Journalscan.
fn marke(bytes: &[u8]) -> Option<String> {
    let zeile = bytes.strip_suffix(b"\n")?.rsplit(|b| *b == b'\n').next()?;
    (!zeile.is_empty()).then(|| sha256_hex(zeile))
}

fn schluessel(f: &Fall<'_>) -> String {
    format!("v1-{}-{}-{}", f.isin, f.start, f.monate)
}

fn kopf(f: &Fall<'_>) -> String {
    format!("{} {} {}", schluessel(f), f.ziel, f.nr)
}

pub(super) fn festhalten(
    ordner: &Path,
    f: &Fall<'_>,
    stand: &Stand<'_>,
    t: &Tipp,
) -> Result<(), String> {
    if stand.zeit.frankfurt_tag().is_none_or(|tag| tag >= f.start) || f.besser.is_some() {
        return Err("Frist für die Vorhersage verstrichen".into());
    }
    let text = format!(
        "{}\n{} {} {} {} {}\n{}",
        kopf(f),
        stand.zeit.sekunden(),
        stand.journal.len(),
        marke(stand.journal).ok_or("Journalende fehlt")?,
        t.chance,
        t.basis,
        t.grund
    );
    let inhalt = format!("{}\n{text}", sha256_hex(text.as_bytes()));
    let pfad = ordner.join(format!("{}.txt", schluessel(f)));
    if inhalt.len() > 64_000 {
        return Err("Belegliste zu lang".into());
    }
    let mut datei = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pfad)
        .map_err(|e| e.to_string())?;
    datei
        .write_all(inhalt.as_bytes())
        .and_then(|()| datei.sync_all())
        .map_err(|e| e.to_string())
}

pub(super) fn lesen(
    ordner: &Path,
    f: &Fall<'_>,
    stand: &Stand<'_>,
) -> Result<Option<(Zeitpunkt, Tipp)>, String> {
    let pfad = ordner.join(format!("{}.txt", schluessel(f)));
    let Some(text) = datei(&pfad, 64_000).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    pruefen(&text, f, stand)
        .map(Some)
        .ok_or_else(|| "Vorhersage passt nicht zum Papierjournal".into())
}

fn pruefen(text: &str, f: &Fall<'_>, stand: &Stand<'_>) -> Option<(Zeitpunkt, Tipp)> {
    let (hash, inhalt) = text.split_once('\n')?;
    let (id, rest) = inhalt.split_once('\n')?;
    if hash != sha256_hex(inhalt.as_bytes()) || id != kopf(f) {
        return None;
    }
    let (zeile, grund) = rest.split_once('\n')?;
    let mut felder = zeile.split_whitespace();
    let zeit = Zeitpunkt::aus_sekunden(felder.next()?.parse().ok()?)?;
    let n: usize = felder.next()?.parse().ok()?;
    let abdruck = felder.next()?;
    let chance = felder.next()?.parse().ok()?;
    let basis = felder.next()?.parse().ok()?;
    if zeit > stand.zeit
        || zeit.frankfurt_tag()? >= f.start
        || chance > 100
        || basis > 100
        || felder.next().is_some()
        || n == 0
        || marke(stand.journal.get(..n)?)? != abdruck
    {
        return None;
    }
    Some((
        zeit,
        Tipp {
            chance,
            basis,
            grund: grund.into(),
        },
    ))
}
