//! Ein Ergebnis und ein Ausfall schließen einander unter derselben Schreibsperre aus.
use super::{Datum, FEHLER, Liste, binde, schreiben::lesen, sha256_hex};
use std::path::Path;

pub(super) fn eindeutig(daten: &Path, liste: &Liste, ende: &str, tag: Datum) -> Result<(), String> {
    let andere = if ende == "txt" { "ausfall" } else { "txt" };
    let name = format!("lokale-ki/s4-{tag}.{andere}");
    if liste.contains_key(&name)
        || !matches!(std::fs::symlink_metadata(daten.join(&name)),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        return Err(format!("Ergebnis und Ausfall {tag}"));
    }
    Ok(())
}

pub fn grund<'a>(text: &'a str, tag: Datum, hash: &str) -> Option<&'a str> {
    let g = text.strip_prefix(&format!("S4-ausfall|v1|tag={tag}|start={hash}|grund="))?;
    matches!(
        g,
        "zeit" | "abbruch" | "modell" | "auswahl_leer" | "sperre" | "unvollendet"
    )
    .then_some(g)
}

pub fn vormerken(daten: &Path, tag: Datum, grund: &str) -> Result<(), String> {
    let start = lesen(&daten.join(format!("lokale-ki/s4-{tag}.start")), 65)?;
    let fest = std::str::from_utf8(&start)
        .map_err(|_| FEHLER)?
        .strip_suffix('\n')
        .ok_or(FEHLER)?;
    if fest.len() != 64 || !fest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(FEHLER.into());
    }
    let hash = sha256_hex(&start);
    let text = format!("S4-ausfall|v1|tag={tag}|start={hash}|grund={grund}");
    binde(
        daten,
        &format!("lokale-ki/s4-{tag}.ausfall"),
        tag,
        &text,
        &[],
    )
}

/// Der Schreiber darf vor oder am letzten gebundenen Abschluss nur prüfen.
pub fn letzter_abschluss(daten: &Path) -> Result<Option<Datum>, String> {
    Ok(super::schreiben::bestand(daten)?
        .iter()
        .filter_map(|(name, (tag, _))| {
            matches!(super::zuordnung(name), Some(("S4", _, "netto"))).then_some(*tag)
        })
        .max())
}

#[test]
fn ausfall_statt_ergebnis_in_der_kopie() -> Result<(), String> {
    use super::{DATEI, anzeige, text};
    let tag = Datum::neu(2026, 1, 9).ok_or("Tag")?;
    let start = "lokale-ki/s4-2026-01-09.start";
    let aus = "lokale-ki/s4-2026-01-09.ausfall";
    let bytes = format!("{}\n", sha256_hex(b"Frage"));
    let hash = sha256_hex(bytes.as_bytes());
    let ende = format!("S4-ausfall|v1|tag={tag}|start={hash}|grund=zeit\n");
    let liste = Liste::from([
        (start.into(), (tag, hash)),
        (aus.into(), (tag, sha256_hex(ende.as_bytes()))),
    ]);
    let mut stand = std::collections::BTreeMap::from([
        (DATEI.into(), text(&liste).into_bytes()),
        (start.into(), bytes.into_bytes()),
        (aus.into(), ende.into_bytes()),
    ]);
    assert!(anzeige(&stand).starts_with("vollständig"));
    stand.insert("lokale-ki/s4-2026-01-09.txt".into(), vec![]);
    assert!(anzeige(&stand).contains("Ergebnis und Ausfall"));
    stand.remove(aus);
    assert!(anzeige(&stand).contains(&format!("fehlt {aus}")));
    Ok(())
}
