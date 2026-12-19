//! Die letzten fünf produktiven Papierläufe. Keine Meldungstexte und keine Kontodaten.
use std::fmt::Write as _;
use std::path::Path;

use super::speicher;
use depot_kern::Zeitpunkt;

const DATEI: &str = "durchsatz.txt";

fn lesen(daten: &Path) -> Vec<(Zeitpunkt, usize, usize)> {
    let pfad = speicher::ordner(daten).join(DATEI);
    let Ok(Some(text)) = speicher::datei(&pfad, 512) else {
        return Vec::new();
    };
    text.lines()
        .take(5)
        .filter_map(|zeile| {
            let mut teile = zeile.split_whitespace();
            let zeit = Zeitpunkt::aus_sekunden(teile.next()?.parse().ok()?)?;
            let anzahl = teile.next()?.parse().ok()?;
            let rest = teile.next()?.parse().ok()?;
            (teile.next().is_none()
                && (1..=super::JE_PAKET.saturating_mul(super::PAKETE)).contains(&anzahl))
            .then_some((zeit, anzahl, rest))
        })
        .collect()
}

pub(super) fn merke(daten: &Path, zeit: Zeitpunkt, anzahl: usize, rest: usize) {
    let mut text = format!("{} {anzahl} {rest}\n", zeit.sekunden());
    for (alt, n, offen) in lesen(daten).into_iter().take(4) {
        let _ = writeln!(text, "{} {n} {offen}", alt.sekunden());
    }
    let _ = crate::werkbank::schreibe_ganz(&speicher::ordner(daten).join(DATEI), &text);
}

pub(super) fn zeige(daten: &Path, html: &mut String) {
    let werte = lesen(daten);
    let Some(&(zeit, _, rest)) = werte.first() else {
        return;
    };
    let _ = write!(
        html,
        "<p>Letzter Lauf mit Auswertung · {}",
        depot_lage::zeit_text(zeit)
    );
    if werte.len() >= 3 {
        let summe = werte
            .iter()
            .fold(0_usize, |s, (_, n, _)| s.saturating_add(*n));
        let mittel = summe.div_ceil(werte.len());
        let _ = write!(html, " · rund {mittel} Belege je Lauf");
        if rest > 0 {
            let laeufe = rest.saturating_mul(werte.len()).div_ceil(summe);
            let _ = write!(
                html,
                " · damals {rest} offen, geschätzt noch {laeufe} Läufe ohne neue Belege"
            );
        }
    }
    html.push_str("</p>");
}

#[test]
fn schaetzung_erst_nach_drei_auswertungen() -> Result<(), String> {
    let daten = std::env::temp_dir().join(crate::neues_token());
    let zeit = Zeitpunkt::aus_sekunden(1_790_000_000).ok_or("Zeit")?;
    let mut html = String::new();
    for _ in 0..2 {
        merke(&daten, zeit, 5, 11);
    }
    zeige(&daten, &mut html);
    assert!(html.contains("Letzter Lauf mit Auswertung"));
    assert!(!html.contains("geschätzt"));
    merke(&daten, zeit, 5, 11);
    html.clear();
    zeige(&daten, &mut html);
    assert!(html.contains("5 Belege je Lauf"));
    assert!(html.contains("3 Läufe"));
    std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
}
