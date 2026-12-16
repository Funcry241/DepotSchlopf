//! Depotentwicklung und realisierte Ergebnisse im gewählten Exportzeitraum.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::{Cent, Datum};
use depot_lage::vergleich::{rendite_bp, vergleich_bis};

use super::{Zeitraum, geld, prozent};

pub(super) fn bericht(stand: &Stand, zeitraum: Zeitraum, werte: &BTreeMap<Datum, Cent>) -> String {
    let mut text = String::from("\n## Depot und Leistung\n\n");
    text.push_str("| Tag | Depotwert zum belegten Abschluss |\n|---|---:|\n");
    let mut luecken = 0_usize;
    for tag in zeitraum
        .tage()
        .filter(|tag| depot_kern::liste::handelstag(*tag) || werte.contains_key(tag))
    {
        let wert = werte.get(&tag).copied();
        if wert.is_none() {
            luecken = luecken.saturating_add(1);
        }
        let _ = writeln!(text, "| {tag} | {} |", geld(wert));
    }
    let rendite = werte
        .first_key_value()
        .zip(werte.last_key_value())
        .filter(|((anfang, _), (ende, _))| anfang < ende)
        .and_then(|((_, start), (_, schluss))| rendite_bp(*start, *schluss));
    let _ = writeln!(
        text,
        "\n- Veränderung zwischen erstem und letztem belegten Depotwert: {}.",
        prozent(rendite)
    );
    let betrag = rueckgang(werte.values().copied()).and_then(i64::checked_neg);
    let zusatz = if luecken > 0 && betrag.is_some() {
        "mindestens "
    } else {
        ""
    };
    let wort = if luecken == 1 { "Lücke" } else { "Lücken" };
    let _ = writeln!(
        text,
        "- Maximaler Rückgang vom bisherigen Höchstwert im gewählten Zeitraum · {zusatz}{} ({} Punkte, {luecken} {wort}).",
        prozent(betrag),
        werte.len()
    );
    if luecken > 0 {
        text.push_str("- Beleglücken können einen größeren Rückgang verdecken.\n");
    }

    if let Some(v) = depot_kern::liste::beobachtungsliste()
        .ok()
        .and_then(|liste| vergleich_bis(stand, &liste, Some(zeitraum.bis)))
        .filter(|v| v.bewertet >= zeitraum.von)
    {
        let _ = writeln!(
            text,
            "\n### Vergleich seit {} bis {}\n\n| Depot | Rendite | Nach KI-Kosten |\n|---|---:|---:|",
            v.start, v.bewertet
        );
        for zeile in v.zeilen {
            let _ = writeln!(
                text,
                "| {} | {} | {} |",
                zeile.name,
                prozent(zeile.rendite_bp),
                prozent(zeile.nach_ki_bp)
            );
        }
    } else {
        text.push_str("\nVergleichsdepot im Zeitraum nicht belegt.\n");
    }
    text.push_str("\nDie Messlatte steht in der Depotansicht.\n");
    verkaeufe(
        &mut text,
        &depot_lage::handelsergebnis::verkaeufe(stand),
        zeitraum,
    );
    text
}

fn rueckgang(werte: impl IntoIterator<Item = Cent>) -> Option<i64> {
    let mut werte = werte.into_iter();
    let mut hoch = werte.next()?;
    let erster_folgepunkt = werte.next()?;
    std::iter::once(erster_folgepunkt)
        .chain(werte)
        .try_fold(0, |tief, wert| {
            hoch = hoch.max(wert);
            // Den Betrag der Untergrenze nie aufrunden.
            if hoch.0 <= 0 {
                return None;
            }
            let delta = i128::from(wert.0).checked_sub(i128::from(hoch.0))?;
            let bp = delta.checked_mul(10_000)?.checked_div(i128::from(hoch.0))?;
            Some(tief.min(i64::try_from(bp).ok()?))
        })
}

fn verkaeufe(
    text: &mut String,
    verkaeufe: &[depot_lage::handelsergebnis::Verkauf],
    zeitraum: Zeitraum,
) {
    text.push_str("\n### Abgeschlossene Verkäufe nach Gebühren\n\nEine Order zählt einmal zum Datum ihrer letzten belegten Ausführung. Das Netto verrechnet anteiligen Einstand und Kauf- und Verkaufsgebühren. KI-Kosten stehen im Depotvergleich.\n\n");
    if verkaeufe.iter().any(|v| v.tag.is_none()) {
        text.push_str(
            "Verkäufe ohne belegtes Ausführungsdatum fehlen in der Zeitraum-Auswertung.\n\n",
        );
    }
    let mut tabelle = String::new();
    let im_zeitraum = || {
        verkaeufe.iter().filter(|v| {
            v.tag
                .is_some_and(|tag| (zeitraum.von..=zeitraum.bis).contains(&tag))
        })
    };
    for v in im_zeitraum() {
        let Some(tag) = v.tag else { continue };
        let _ = writeln!(
            tabelle,
            "| {tag} | {} | {:?} | {} | {} |",
            v.nr,
            v.topf,
            v.isin,
            v.netto.map_or_else(|| "–".into(), |wert| wert.to_string())
        );
    }
    if tabelle.is_empty() {
        text.push_str(
            "Im Zeitraum ist kein abgeschlossener Verkauf mit Ausführungsdatum belegt.\n",
        );
    } else {
        text.push_str(
            "| Letzte Ausführung | Order | Topf | ISIN | Netto |\n|---|---:|---|---|---:|\n",
        );
        text.push_str(&tabelle);
    }
    if let Some(bilanz) = depot_lage::handelsergebnis::bilanz(im_zeitraum()) {
        let _ = writeln!(
            text,
            "\nTrefferquote unter Verkäufen mit belegtem Einstand: {} ({} von {} mit Gewinn).",
            prozent(bilanz.trefferquote()),
            bilanz.gewinne,
            bilanz.abgeschlossen
        );
    } else {
        text.push_str("\nTrefferquote unter Verkäufen mit belegtem Einstand: nicht belegt.\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bericht_zeigt_fehlenden_tageswert_und_fehlenden_vergleich() -> Result<(), String> {
        let von = Datum::neu(2030, 1, 7).ok_or("Montag")?;
        let bis = Datum::neu(2030, 1, 8).ok_or("Dienstag")?;
        let text = bericht(
            &Stand::default(),
            Zeitraum { von, bis },
            &[(von, Cent(100))].into(),
        );
        assert!(text.contains("| 2030-01-08 | nicht belegt |"));
        assert!(text.contains("Beleglücken können einen größeren Rückgang verdecken"));
        assert!(text.contains("Vergleichsdepot im Zeitraum nicht belegt"));
        Ok(())
    }

    #[test]
    fn trefferquote_zaehlt_nur_verkaeufe_im_zeitraum_mit_einstand() -> Result<(), String> {
        use depot_kern::{Isin, TopfId};
        use depot_lage::handelsergebnis::Verkauf;

        let tag = Datum::neu(2030, 1, 8).ok_or("Tag")?;
        let davor = tag.plus_tage(-1).ok_or("Vortag")?;
        let danach = tag.plus_tage(1).ok_or("Folgetag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let verkauf = |nr, tag, netto| Verkauf {
            nr,
            topf: TopfId::A,
            isin: isin.clone(),
            tag: Some(tag),
            netto,
            einstand: None,
            einstieg: None,
            ausstieg: None,
            anlass: None,
            staerkerang: None,
            staerkerang20: None,
            erwartung_bp: None,
        };
        let mut text = String::new();
        verkaeufe(
            &mut text,
            &[
                verkauf(1, davor, Some(Cent(-10))),
                verkauf(2, tag, Some(Cent(208))),
                verkauf(3, tag, None),
                verkauf(4, danach, Some(Cent(-30))),
            ],
            Zeitraum { von: tag, bis: tag },
        );
        assert!(!text.contains("| 1 | A |"));
        assert!(text.contains("| 2 | A | DE0007164600 | 2,08 € |"));
        assert!(text.contains("| 3 | A | DE0007164600 | – |"));
        assert!(!text.contains("| 4 | A |"));
        assert!(text.contains("100,00 % (1 von 1 mit Gewinn)"));
        Ok(())
    }

    #[test]
    fn luecke_auch_nach_dem_tief_bleibt_eine_untergrenze() -> Result<(), String> {
        let von = Datum::neu(2026, 11, 9).ok_or("Datum")?;
        let bis = von.plus_tage(3).ok_or("Ende")?;
        for luecke in [1, 2] {
            let werte = [
                (von, Cent(100)),
                (von.plus_tage(luecke).ok_or("Tag")?, Cent(90)),
                (bis, Cent(95)),
            ]
            .into();
            let text = bericht(&Stand::default(), Zeitraum { von, bis }, &werte);
            assert!(
                text.contains("mindestens 10,00 % (3 Punkte, 1 Lücke)"),
                "{text}"
            );
        }
        assert_eq!(rueckgang([Cent(6), Cent(5)]), Some(-1666));
        Ok(())
    }

    #[test]
    fn rueckgang_verwendet_nur_fruehere_hoechstwerte() {
        assert_eq!(
            rueckgang([Cent(100), Cent(80), Cent(120), Cent(108)]),
            Some(-2000)
        );
        assert_eq!(rueckgang([Cent(100)]), None);
    }
}
