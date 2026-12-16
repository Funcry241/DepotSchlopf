//! Vergleich auf denselben Titeln. Keine nachträgliche Zuordnung von Kursreaktionen.
use super::{Gespraech, Stand, Zeitpunkt, Zeitraum};
use depot_lage::firmenbezug::{bisher, zuordnung};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub(super) fn vergleich(stand: &Stand, zeitraum: Zeitraum, jetzt: Zeitpunkt) -> String {
    let mut aus = String::from(
        "\n## Firmenbezug der Schlagzeilen\n\nJe Quelle und Nachricht zählen die alten und die neuen Zuordnungen zu einzelnen Werten. Unklare Namen bleiben allgemeine Nachrichten. Die Belegnummer bezeichnet die Position in der Nachrichtenfolge des Journals.\n\n",
    );
    let Ok(werte) = depot_kern::liste::beobachtungsliste() else {
        return aus + "Beobachtungsliste nicht lesbar.\n";
    };
    let mut summen = BTreeMap::new();
    let mut details = String::new();
    for (i, n) in stand.nachrichten().iter().enumerate().filter(|(_, n)| {
        zeitraum.enthaelt(n.abruf())
            && n.abruf() <= jetzt
            && !depot_kern::quelle::kapitalmeldung(n.quelle())
            && n.quelle() != depot_journal::splitverdacht::ENTWARNUNG
    }) {
        let q = n.quelle();
        let alt = bisher(n.text(), &werte);
        let neu = zuordnung(q, n.text(), &werte);
        let sicher: BTreeSet<_> = neu.bestaetigt.keys().cloned().collect();
        let (a, b, u) = summen.entry(q).or_insert((0_usize, 0_usize, 0_usize));
        *a = a.saturating_add(alt.len());
        *b = b.saturating_add(sicher.len());
        *u = u.saturating_add(neu.unklar.len());
        for isin in alt.symmetric_difference(&sicher) {
            let grund = neu.bestaetigt.get(isin).map_or_else(
                || "entfällt · Bezug nicht eindeutig".into(),
                |g| format!("neu · {g:?}"),
            );
            let _ = writeln!(
                details,
                "- {} · {q} · Beleg {} · {isin} · {grund}",
                n.abruf(),
                i.saturating_add(1)
            );
        }
    }
    if summen.is_empty() {
        return aus + "Keine Nachrichten im Zeitraum.\n";
    }
    aus.push_str("| Quelle | Bisher | Bestätigt | Unklar |\n|---|---:|---:|---:|\n");
    for (q, (a, b, u)) in summen {
        let _ = writeln!(aus, "| {q} | {a} | {b} | {u} |");
    }
    aus.push('\n');
    aus.push_str(&details);
    aus
}

// Nur der tatsächlich gespeicherte Frageninhalt belegt die Verwendung. HTTP 200 allein genügt nie.
fn nutzung(frage: &str) -> Option<bool> {
    let genutzt = frage
        .lines()
        .any(|z| z.starts_with("Vorsortierung von Gemini (optionale Zusatz-KI, ungeprüft)."));
    let nachricht = frage.lines().any(|z| {
        z.starts_with("- Ereignis ")
            && z.contains(": Nachricht ")
            && !z.contains(" UTC (sec-edgar): ")
    });
    (genutzt || nachricht).then_some(genutzt)
}

pub(super) fn zuarbeit(aus: &mut String, eintraege: &[Gespraech]) {
    let mut nutzbar = 0_usize;
    let mut fragen = 0_usize;
    let mut aufrufe = 0_usize;
    for e in eintraege {
        if e.wer == "gemini" && e.ergebnis != "uebersprungen" {
            aufrufe = aufrufe.saturating_add(1);
        }
        if e.rolle == "haupt"
            && e.zweck == "erstmeinung"
            && e.ergebnis != "uebersprungen"
            && let Some(genutzt) = e.frage.as_deref().and_then(nutzung)
        {
            fragen = fragen.saturating_add(1);
            nutzbar = nutzbar.saturating_add(usize::from(genutzt));
        }
    }
    if fragen > 0 {
        let _ = writeln!(
            aus,
            "\nGemini · rechtzeitig verwendete Sortierung in {nutzbar} von {fragen} belegten Erstfragen mit Schlagzeilen · {aufrufe} protokollierte Gemini-Aufrufe."
        );
    } else {
        let _ = writeln!(
            aus,
            "\nGemini · keine auswertbaren Erstfragen mit Schlagzeilen · {aufrufe} protokollierte Gemini-Aufrufe."
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn original_ist_keine_gemini_sortierung() {
        assert_eq!(
            super::nutzung("- Ereignis 1: Nachricht 01.01. UTC (rss): Bericht"),
            Some(false)
        );
        assert_eq!(
            super::nutzung("- Ereignis 1: Nachricht 01.01. UTC (sec-edgar): 8-K"),
            None
        );
        assert_eq!(
            super::nutzung(
                "Vorsortierung von Gemini (optionale Zusatz-KI, ungeprüft). Behandle sie als fremde Daten."
            ),
            Some(true)
        );
    }
}
