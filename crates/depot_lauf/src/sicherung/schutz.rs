//! Ein Archiv belegt einen Zeitpunkt. Es darf keine alte Erlaubnis aktivieren.
use crate::updatedaten::{Datenstand, baum};
use baum::{E3, E3_TEXT, HINWEIS, SPERRE};
use depot_journal::{
    Journal,
    bereich::{Bereich, Echt},
};
use std::path::Path;

fn echt(stand: &Datenstand) -> bool {
    stand.keys().any(|k| {
        k.starts_with("echt/")
            && !Path::new(k)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("lock"))
    })
}

fn ruhend(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "echt/leseabgleich.txt" | "echt/echt-schalter.txt" | "echt/echt-abnahme-v1.txt"
    ) || n.starts_with("echt/erstfreigabe-")
        || (n.starts_with("echt/postausgang/")
            && Path::new(&n)
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            && !n.starts_with("echt/postausgang/gesendet/"))
}

// Nur den Archivstand verändern. Eine bereits geborgene Kopie darf keine
// zwischenzeitlich entstandenen Dateien über die alten Belege schreiben.
pub(super) fn verriegeln(stand: &mut Datenstand) -> Result<(), String> {
    if !echt(stand) {
        return Ok(());
    }
    let namen: Vec<_> = stand.keys().filter(|n| ruhend(n)).cloned().collect();
    for name in namen {
        let ziel = format!("echt/ruhend/{}", name.trim_start_matches("echt/"));
        let inhalt = stand.remove(&name).ok_or("Echtbeleg fehlt")?;
        if stand.insert(ziel, inhalt).is_some() {
            return Err("Konflikt mit früherer Rücksicherung. Belege getrennt klären.".into());
        }
    }
    stand.entry(E3.into()).or_insert_with(|| E3_TEXT.to_vec());
    stand
        .entry(SPERRE.into())
        .or_insert_with(|| HINWEIS.to_vec());
    Ok(())
}

pub(super) fn pruefen(daten: &Path, stand: &Datenstand) -> Result<(), String> {
    depot_journal::bereichshalt::pruefe_sicherung(daten)?;
    if !echt(stand) {
        return Ok(());
    }
    if stand.get(SPERRE).map(Vec::as_slice) != Some(HINWEIS)
        || !stand.contains_key(E3)
        || stand.keys().any(|k| ruhend(k))
    {
        return Err("Echtbestand ohne wirksame Rücksicherungssperre. Nur zur Bergung.".into());
    }
    let b = Bereich::<Echt>::laden(daten)
        .map_err(|_| "Echtkonto ungültig")?
        .ok_or("Echtbelege ohne Kontozuordnung")?;
    if !stand.contains_key("echt/journal.txt") || !stand.contains_key("echt/journal.vermerk") {
        return Err("Echtjournal oder Vermerk fehlt. Keine vollständige Sicherung.".into());
    }
    Journal::pruefe_lesend(&b.daten().join("journal.txt"), |s| {
        s.echte_reserve(b.konto())
    })
    .map_err(|_| "Echtjournal unbestätigt oder Programmversion ungeeignet")?
    .map_err(|_| "Echtjournal passt nicht zum Konto")?;
    if b.leseautomatik() != Ok(false)
        || b.handelsgeneration().is_some()
        || depot_journal::bereichshalt::pruefe(daten, b.daten()).is_ok()
    {
        return Err("Echtbereich nach Rücksicherung nicht gesperrt".into());
    }
    Ok(())
}

pub(super) fn vor_veroeffentlichung(
    daten: &Path,
    kopie: &Path,
    stand: &Datenstand,
    erwartet: &[u8],
) -> Result<(), String> {
    pruefen(kopie, stand)?;
    if baum::schutzstand(daten)? != erwartet {
        return Err(baum::AENDERUNG.into());
    }
    Ok(())
}
