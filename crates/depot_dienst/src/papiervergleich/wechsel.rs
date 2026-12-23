//! Der alte Vergleich bleibt unverändert. Der erste neue Papiertag im
//! Journal legt den Beginn fest, auch wenn der Dienst erst später läuft.
use super::{BRUCH, FEHLER, anfang, lies, text_fuer};
use depot_journal::Stand;
use depot_kern::{Boerse, Datum, Zeitpunkt};
use depot_lage::papiervergleich::{ARCHIV_START, archiv_messen, auftragswechsel};
use std::{fmt::Write as _, fs::File, path::Path};

const ALT: &str = "papier/vergleich-v1.tsv";
const ZWEI: &str = "papier/vergleich-v2.tsv";
const V1: &str = "DepotSchlopf-Papiervergleich-v1";

pub(super) fn beginn(stand: &Stand, jetzt: Zeitpunkt) -> Result<Datum, &'static str> {
    let mut tag =
        auftragswechsel(stand).ok_or("Auftrag geändert · erster Papiertag für v3 steht aus")?;
    if tag > jetzt.frankfurt_tag().ok_or(FEHLER)? {
        return Err(BRUCH);
    }
    while !Boerse::Xetra.handelstag(tag) {
        tag = tag.plus_tage(1).ok_or(FEHLER)?;
    }
    Ok(tag)
}

pub(super) fn pruefe(wechsel: Datum, inhalt: &str) -> Result<Datum, &'static str> {
    let start = anfang(inhalt)?;
    if wechsel != start {
        return Err(BRUCH);
    }
    Ok(start)
}

fn vorher(
    daten: &Path,
    stand: &Stand,
    jetzt: Zeitpunkt,
    pfad: &str,
    kennung: &str,
) -> Result<String, &'static str> {
    let protokoll = match File::open(daten.join(pfad)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(String::new()),
        Err(_) => return Err(FEHLER),
    };
    let alt = lies(&protokoll)?;
    let start = alt
        .lines()
        .next()
        .and_then(|zeile| zeile.split('\t').nth(1))
        .and_then(Datum::lies)
        .filter(|tag| Boerse::Xetra.handelstag(*tag))
        .ok_or(BRUCH)?;
    if !alt.ends_with('\n')
        || alt.lines().count() < 2
        || !alt.starts_with(&super::kopf_fuer(start, kennung, ARCHIV_START))
    {
        return Err(BRUCH);
    }
    let mut ende = jetzt.frankfurt_tag().ok_or(FEHLER)?;
    if let Some(ab) = auftragswechsel(stand) {
        ende = ende.min(ab);
    }
    if kennung == V1
        && let Some(ab) = stand.begruendungen().iter().find_map(|(tag, wer, text)| {
            (wer == "Papiertag"
                && text.ends_with("Auftrag geändert · EUNL nach allen Kosten (V2)."))
            .then_some(*tag)
        })
    {
        ende = ende.min(ab);
    }
    let stichtag = Zeitpunkt::frankfurt(ende, 0, 0, 0).ok_or(FEHLER)?;
    let mut m = archiv_messen(stand, start, stichtag);
    m.tage.retain(|t| t.tag < ende);
    let voll = text_fuer(&m, kennung, ARCHIV_START)?;
    if !voll.starts_with(&alt) {
        return Err(BRUCH);
    }
    Ok(alt)
}

pub(super) fn archiv(
    daten: &Path,
    stand: &Stand,
    zeilen: &[(depot_journal::Art, String)],
    jetzt: Zeitpunkt,
    zeitraum: Option<(Datum, Datum)>,
) -> String {
    let zwei = vorher(daten, stand, jetzt, ZWEI, "DepotSchlopf-Papiervergleich-v2");
    let zeile = crate::analyse::papierdepot::zeile(
        stand,
        zeilen,
        zwei.as_deref().map_err(|_| BRUCH),
        jetzt,
        zeitraum.map(|(_, bis)| bis),
    );
    let mut aus = if zeitraum.is_some() {
        format!("{zeile}\n\n")
    } else {
        format!("<p>{}</p>", depot_lage::html::maskiere(&zeile))
    };
    aus.push_str(&abschnitt(
        vorher(daten, stand, jetzt, ALT, V1),
        "V1",
        zeitraum,
    ));
    aus.push_str(&abschnitt(zwei, "V2", zeitraum));
    aus
}
fn abschnitt(
    alt: Result<String, &'static str>,
    version: &str,
    zeitraum: Option<(Datum, Datum)>,
) -> String {
    let Ok(alt) = alt else {
        return if zeitraum.is_some() {
            "Früherer Papiervergleich nicht prüfbar.\n".into()
        } else {
            "<p>Früherer Papiervergleich nicht prüfbar.</p>".into()
        };
    };
    if alt.is_empty() {
        return String::new();
    }
    let titel = format!("Auftrag geändert · früherer Papiervergleich {version} · 1.000 €");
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
