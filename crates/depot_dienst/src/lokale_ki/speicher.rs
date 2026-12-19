use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use depot_kern::{
    Datum, Zeitpunkt,
    json::{self, Json, zitiere},
};

use super::belege::{Beleg, Ergebnis};

const DATEI_MAX: u64 = 48_000;

#[derive(Default, PartialEq, Eq)]
pub(super) struct Steuerung {
    pub an: bool,
    pub nur_abends: bool,
    pub sparsam: bool,
    pub sperre_bis: i64,
    pub abend: Option<Datum>,
}

impl Steuerung {
    pub fn laden(daten: &Path) -> Option<Self> {
        let Some(t) = datei(&ordner(daten).join("steuerung.json"), 800).ok()? else {
            return Some(Self {
                an: cfg!(all(windows, target_arch = "x86_64")),
                ..Self::default()
            });
        };
        let j = json::lies(&t).ok()?;
        if j.doppelte_felder() {
            return None;
        }
        Some(Self {
            an: j.feld("an")?.wahr()?,
            nur_abends: j.feld("nur_abends").map_or(Some(false), Json::wahr)?,
            sparsam: j.feld("sparsam")?.wahr()?,
            sperre_bis: j.feld("sperre_bis")?.ganz()?,
            abend: j.feld("abend")?.text().and_then(Datum::lies),
        })
    }

    pub fn speichern(&self, daten: &Path) -> Result<(), String> {
        let abend = self.abend.map_or_else(String::new, |tag| tag.to_string());
        let text = format!(
            "{{\"an\":{},\"nur_abends\":{},\"sparsam\":{},\"sperre_bis\":{},\"abend\":{}}}",
            self.an,
            self.nur_abends,
            self.sparsam,
            self.sperre_bis,
            zitiere(&abend)
        );
        crate::werkbank::schreibe_ganz(&ordner(daten).join("steuerung.json"), &text)
    }
}

pub(super) fn ordner(daten: &Path) -> PathBuf {
    daten.join("lokale-ki")
}

pub(super) fn datei(pfad: &Path, max: u64) -> io::Result<Option<String>> {
    let m = match fs::symlink_metadata(pfad) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !m.is_file() || m.len() > max {
        return Err(io::Error::other("Datei unlesbar"));
    }
    let mut text = String::new();
    fs::File::open(pfad)?
        .take(max.saturating_add(1))
        .read_to_string(&mut text)?;
    if u64::try_from(text.len()).map_or(true, |n| n > max) {
        return Err(io::Error::other("Datei zu groß"));
    }
    Ok(Some(text))
}

fn modell_pfad(daten: &Path) -> PathBuf {
    ordner(daten).join("aktives-modell.txt")
}

pub(super) fn modell_offen(daten: &Path) -> io::Result<Option<String>> {
    datei(&modell_pfad(daten), 200)
}

pub(super) fn modell_notieren(daten: &Path, modell: &str) -> Result<(), String> {
    crate::werkbank::schreibe_ganz(&modell_pfad(daten), modell)
}

pub(super) fn modell_frei(daten: &Path) -> io::Result<()> {
    match fs::remove_file(modell_pfad(daten)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        anderes => anderes,
    }
}

fn pakete(daten: &Path) -> io::Result<Vec<PathBuf>> {
    let eintraege = match fs::read_dir(ordner(daten)) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut aus = Vec::new();
    for e in eintraege {
        let e = e?;
        if e.file_name().to_str().is_some_and(|s| {
            s.starts_with("paket-") && Path::new(s).extension().is_some_and(|e| e == "json")
        }) {
            aus.push(e.path());
        }
    }
    aus.sort_unstable();
    Ok(aus)
}

fn lies_paket(pfad: &Path) -> io::Result<Json> {
    let text = datei(pfad, DATEI_MAX)?.ok_or_else(|| io::Error::other("Paket fehlt"))?;
    json::lies(&text).map_err(io::Error::other)
}

pub(super) fn ausgang(daten: &Path) -> Option<String> {
    datei(&ordner(daten).join("letzter-ausgang.txt"), 1800).ok()?
}

pub(super) fn ausgang_sichern(daten: &Path, text: &str) -> Result<(), String> {
    crate::werkbank::schreibe_ganz(&ordner(daten).join("letzter-ausgang.txt"), text)
}

pub(super) fn erledigt(daten: &Path) -> io::Result<BTreeSet<String>> {
    let mut ids = BTreeSet::new();
    for paket in pakete(daten)? {
        let j = lies_paket(&paket)?;
        let belege = j
            .feld("ids")
            .and_then(Json::liste)
            .ok_or_else(|| io::Error::other("Paket ohne Belege"))?;
        for id in belege {
            let id = id
                .text()
                .ok_or_else(|| io::Error::other("Ungültige Kennung"))?;
            ids.insert(id.to_owned());
        }
    }
    Ok(ids)
}

pub(super) fn sichern(
    daten: &Path,
    modell: &str,
    zeit: Zeitpunkt,
    index: usize,
    belege: &[Beleg],
    ergebnis: &Ergebnis,
) -> Result<(), String> {
    let id = crate::neues_token();
    let pfad = ordner(daten).join(format!("paket-{}-{index:02}-{id}.json", zeit.sekunden()));
    let ids = belege
        .iter()
        .map(|b| zitiere(&b.id))
        .collect::<Vec<_>>()
        .join(",");
    let eingabe = super::belege::eingabe(belege);
    let text = format!(
        "{{\"modell\":{},\"zeit\":{},\"ids\":[{ids}],\"eingabe\":{eingabe},\"bericht\":{},\"meldungsmerkmale\":[{}]}}",
        zitiere(modell),
        zeit.sekunden(),
        zitiere(&ergebnis.bericht),
        ergebnis.merkmale,
    );
    crate::werkbank::schreibe_ganz(&pfad, &text)
}

pub(super) fn ueberspringen(
    daten: &Path,
    modell: &str,
    zeit: Zeitpunkt,
    index: usize,
    beleg: &[Beleg],
    grund: &str,
) -> Result<(), String> {
    sichern(
        daten,
        modell,
        zeit,
        index,
        beleg,
        &Ergebnis {
            bericht: format!("Übersprungen. {grund}"),
            merkmale: String::new(),
        },
    )
}

pub(super) fn letzte(daten: &Path, anzahl: usize) -> Vec<(String, String, String)> {
    pakete(daten)
        .unwrap_or_default()
        .iter()
        .rev()
        .take(anzahl)
        .filter_map(|pfad| {
            let name = pfad.file_stem()?.to_str()?.to_owned();
            let (titel, bericht) = protokoll(&lies_paket(pfad).ok()?)?;
            Some((name, titel, bericht))
        })
        .collect()
}

fn protokoll(j: &Json) -> Option<(String, String)> {
    let modell = j.feld("modell")?.text()?;
    let bericht = j.feld("bericht")?.text()?;
    if bericht.starts_with("Übersprungen.") {
        return None;
    }
    let zeit = Zeitpunkt::aus_sekunden(j.feld("zeit")?.ganz()?)?;
    let belege = j.feld("eingabe")?.feld("belege")?.liste()?;
    let titel = format!("{zeit} · {modell} · {} Belege", belege.len());
    let mut text = format!("{bericht}\n\nBelege dieses Teilpakets:");
    for b in belege {
        let _ = write!(
            text,
            "\n{} · {} · {}",
            b.feld("nr")?.anzahl()?,
            b.feld("tag")?.text()?,
            b.feld("text")?.text()?
        );
    }
    Some((titel, text))
}
