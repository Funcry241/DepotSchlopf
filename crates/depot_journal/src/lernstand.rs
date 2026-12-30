//! Erwartete Originale außerhalb beider optionaler Sicherungsgruppen.
//! Nur beim Binden fortschreiben. Eine Sicherung darf ihr Soll nie selbst erfinden.
pub mod ausfall;
pub mod b64;
mod schreiben;
use depot_kern::{Datum, abdruck::sha256_hex};
pub use schreiben::{binde, pruefe, sicherungsanzeige};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const DATEI: &str = "lernstand-soll.txt";
const KOPF: &str = "lernstand-v1\n";
const FEHLER: &str = "Sollbestand ungültig";
const MAX: usize = 8 * 1024 * 1024;
const WEGE: [&str; 4] = ["S1", "S2", "S3", "S4"];
type Liste = BTreeMap<String, (Datum, String)>;

// Keine Dateinamen oder Inhalte aus einem fremden Soll ungeprüft anzeigen oder öffnen.
fn zuordnung(pfad: &str) -> Option<(&str, &str, &str)> {
    if b64::name(pfad).is_some() {
        return Some(("S4", "abruf", "json"));
    }
    if let Some(rest) = pfad.strip_prefix("lokale-ki/s4-") {
        let (tag, ende) = rest.split_once('.')?;
        if matches!(ende, "start" | "txt" | "ausfall") && Datum::lies(tag)?.to_string() == tag {
            return Some(("S4", tag, ende));
        }
        return None;
    }
    let (weg, name) = pfad.strip_prefix("papier/bewaehrung/")?.split_once('/')?;
    let (tag, ende) = name.split_once('.')?;
    if !WEGE.contains(&weg)
        || !matches!(
            ende,
            "fix" | "in" | "plan" | "roh" | "netto" | "alt" | "neu"
        )
    {
        return None;
    }
    if tag == "start" && matches!(ende, "fix" | "in") || Datum::lies(tag)?.to_string() == tag {
        Some((weg, tag, ende))
    } else {
        None
    }
}

fn text(liste: &Liste) -> String {
    let mut aus = KOPF.to_owned();
    for weg in WEGE {
        let gruppe: Vec<_> = liste
            .iter()
            .filter(|(p, _)| zuordnung(p).is_some_and(|x| x.0 == weg))
            .collect();
        let Some(bis) = gruppe.iter().map(|(_, (d, _))| d).max() else {
            continue;
        };
        let mut zeilen = String::new();
        for (pfad, (tag, hash)) in &gruppe {
            let _ = writeln!(zeilen, "{pfad} {hash} {tag}");
        }
        let _ = writeln!(
            aus,
            "{weg} {bis} {} {}",
            gruppe.len(),
            sha256_hex(zeilen.as_bytes())
        );
        aus.push_str(&zeilen);
    }
    aus
}

fn stichtag(pfad: &str, datum: &str, tag: Datum) -> bool {
    match datum {
        "start" => true,
        "abruf" => b64::passt(pfad, tag),
        _ => Datum::lies(datum) == Some(tag),
    }
}

fn laden(bytes: &[u8]) -> Result<Liste, &'static str> {
    if bytes.len() > MAX {
        return Err(FEHLER);
    }
    let quelle = std::str::from_utf8(bytes).map_err(|_| FEHLER)?;
    let mut liste = Liste::new();
    for s in quelle.lines().skip(1) {
        let (pfad, rest) = s.split_once(' ').ok_or(FEHLER)?;
        if WEGE.contains(&pfad) {
            continue;
        }
        let (_, datum, _) = zuordnung(pfad).ok_or(FEHLER)?;
        let (hash, tag) = rest.split_once(' ').ok_or(FEHLER)?;
        if hash.len() != 64
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || !stichtag(pfad, datum, Datum::lies(tag).ok_or(FEHLER)?)
        {
            return Err(FEHLER);
        }
        liste.insert(pfad.into(), (Datum::lies(tag).ok_or(FEHLER)?, hash.into()));
    }
    if liste.is_empty() || text(&liste) != quelle {
        return Err(FEHLER);
    }
    Ok(liste)
}

fn partner(pfad: &str) -> Option<String> {
    let (_, _, ende) = zuordnung(pfad)?;
    let gegen = match ende {
        "alt" => "neu",
        "neu" => "alt",
        "start" => "txt",
        "txt" | "ausfall" => "start",
        _ => return None,
    };
    Some(format!("{}.{gegen}", pfad.rsplit_once('.')?.0))
}

fn vergleich(stand: &BTreeMap<String, Vec<u8>>) -> Result<String, String> {
    let soll = stand.get(DATEI).map(|b| laden(b)).transpose()?;
    if let Some(liste) = &soll {
        for pfad in liste.keys() {
            if matches!(zuordnung(pfad), Some(("S4", _, "ausfall"))) && !stand.contains_key(pfad) {
                return Err(format!("fehlt {pfad}"));
            }
        }
    }
    for pfad in stand.keys() {
        if let Some(("S4", tag, "start")) = zuordnung(pfad)
            && stand.contains_key(&format!("lokale-ki/s4-{tag}.ausfall"))
        {
            if stand.contains_key(&format!("lokale-ki/s4-{tag}.txt")) {
                return Err(format!("Ergebnis und Ausfall {tag}"));
            }
            continue;
        }
        if let Some(paar) = partner(pfad)
            && !stand.contains_key(&paar)
        {
            return Err(format!("fehlt {paar}"));
        }
    }
    let Some(liste) = soll else {
        return Ok("unbekannt (kein Soll)".into());
    };
    for pfad in stand.keys() {
        if let Some(("S4", tag, "plan")) = zuordnung(pfad)
            && !liste.contains_key(pfad)
        {
            return Err(format!("Plan ohne Sollbindung {tag}"));
        }
    }
    if let Some(start) = stand.get("papier/bewaehrung/S4/start.fix") {
        abendquellen(&liste, start)?;
    }
    for (pfad, (_, hash)) in &liste {
        let datei = stand.get(pfad).ok_or_else(|| format!("fehlt {pfad}"))?;
        if sha256_hex(datei) != *hash {
            return Err(format!("abweichend {pfad}"));
        }
    }
    for pfad in stand.keys() {
        if b64::name(pfad).is_none() && zuordnung(pfad).is_some() && !liste.contains_key(pfad) {
            return Err(format!("noch nicht gebunden {pfad}"));
        }
    }
    b64::fenster(stand, &liste)?;
    let mut tage = Vec::new();
    for weg in WEGE {
        if let Some(tag) = liste
            .iter()
            .filter(|(p, _)| zuordnung(p).is_some_and(|x| x.0 == weg))
            .map(|(_, (d, _))| d)
            .max()
        {
            tage.push(format!("{weg} bis {tag}"));
        }
    }
    if stand
        .keys()
        .any(|p| b64::name(p).is_some() && !liste.contains_key(p))
    {
        tage.push("B6.4 noch ungebunden".into());
    }
    Ok(format!("vollständig · {}", tage.join(", ")))
}

/// Nur die tatsächlich kopierten Bytes vergleichen, auch bei einer Teilkopie.
pub fn anzeige(stand: &BTreeMap<String, Vec<u8>>) -> String {
    vergleich(stand).unwrap_or_else(|grund| format!("unvollständig · {grund}"))
}

// Eine vorhandene Plandatei belegt weder ihre eigene Bindung noch die
// Originale des letzten Handelstags. Auch ältere Sollstände darauf prüfen.
fn abendquellen(liste: &Liste, start: &[u8]) -> Result<(), String> {
    if !std::str::from_utf8(start)
        .map_err(|_| FEHLER)?
        .contains(" S4-v1:")
    {
        return Ok(());
    }
    for (name, (tag, _)) in liste {
        if matches!(zuordnung(name), Some(("S4", _, "plan"))) {
            let vor = depot_kern::Boerse::Xetra.bezugstag(*tag).ok_or(FEHLER)?;
            let ende = if liste.contains_key(&format!("lokale-ki/s4-{vor}.ausfall")) {
                "ausfall"
            } else {
                "txt"
            };
            for ende in [ende, "start"] {
                let pfad = format!("lokale-ki/s4-{vor}.{ende}");
                if !liste.contains_key(&pfad) {
                    return Err(format!("kein Soll für {pfad}"));
                }
            }
        }
    }
    Ok(())
}
