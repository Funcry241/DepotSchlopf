//! Der alte Vergleich bleibt unverändert. Der erste neue Papiertag im
//! Journal legt den Beginn fest, auch wenn der Dienst erst später läuft.
use super::{BRUCH, FEHLER, KOPF, anfang, lies, tagesstand, text};
use depot_journal::Stand;
use depot_kern::{Boerse, Datum, Zeitpunkt};
use depot_lage::papiervergleich::auftragswechsel;
use std::{fmt::Write as _, fs::File, path::Path};

const ALT: &str = "papier/vergleich-v1.tsv";
const V1: &str = "DepotSchlopf-Papiervergleich-v1";

pub(super) fn beginn(
    daten: &Path,
    stand: &Stand,
    jetzt: Zeitpunkt,
) -> Result<Option<Datum>, &'static str> {
    let Some(mut tag) = auftragswechsel(stand) else {
        return if daten.join(ALT).try_exists().map_err(|_| FEHLER)? {
            Err("Auftrag geändert · erster Papiertag mit EUNL als Maßstab steht aus")
        } else {
            Ok(None)
        };
    };
    if tag > jetzt.frankfurt_tag().ok_or(FEHLER)? {
        return Err(BRUCH);
    }
    while !Boerse::Xetra.handelstag(tag) {
        tag = tag.plus_tage(1).ok_or(FEHLER)?;
    }
    Ok(Some(tag))
}

pub(super) fn pruefe(wechsel: Option<Datum>, inhalt: &str) -> Result<Datum, &'static str> {
    let start = anfang(inhalt)?;
    if wechsel.is_some_and(|tag| tag != start) {
        return Err(BRUCH);
    }
    Ok(start)
}

fn vorher(daten: &Path, stand: &Stand, jetzt: Zeitpunkt) -> Result<String, &'static str> {
    let protokoll = match File::open(daten.join(ALT)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err(FEHLER),
    };
    let alt = lies(&protokoll)?;
    let rest = alt.strip_prefix(V1).ok_or(BRUCH)?;
    let start = anfang(&format!("{KOPF}{rest}"))?;
    let mut m = tagesstand(stand, start, jetzt)?.fest;
    if let Some(ab) = auftragswechsel(stand) {
        m.tage.retain(|t| t.tag < ab);
    }
    // Der letzte V1-Tag kann bei der Aktualisierung noch vorläufig gewesen sein.
    // Nur reproduzierbare ganze Zeilen gelten als Archiv.
    let voll = text(&m)?.replacen(KOPF, V1, 1);
    if !voll.starts_with(&alt) {
        return Err(BRUCH);
    }
    Ok(voll)
}

pub(super) fn archiv(
    daten: &Path,
    stand: &Stand,
    jetzt: Zeitpunkt,
    zeitraum: Option<(Datum, Datum)>,
) -> String {
    let Ok(alt) = vorher(daten, stand, jetzt) else {
        return if zeitraum.is_some() {
            "Früherer Papiervergleich nicht prüfbar.\n".into()
        } else {
            "<p>Früherer Papiervergleich nicht prüfbar.</p>".into()
        };
    };
    if alt.is_empty() {
        return String::new();
    }
    let titel = "Auftrag geändert · früherer Papiervergleich";
    let mut aus = String::new();
    for zeile in alt.lines().skip(2) {
        let Some(tag) = zeile.split('\t').next().and_then(Datum::lies) else {
            continue;
        };
        if zeitraum.is_some_and(|(von, bis)| tag < von || tag > bis) {
            continue;
        }
        let _ = writeln!(aus, "{zeile}");
    }
    if zeitraum.is_some() && aus.is_empty() {
        return String::new();
    }
    let kopf = alt.lines().nth(1).unwrap_or_default();
    if zeitraum.is_some() {
        format!("{titel}\n\n```tsv\n{kopf}\n{aus}```\n\n")
    } else {
        format!(
            "<details><summary>{titel}</summary><pre>{}</pre></details>",
            depot_lage::html::maskiere(&format!("{kopf}\n{aus}"))
        )
    }
}
