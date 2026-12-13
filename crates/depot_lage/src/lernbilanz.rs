//! Gemeinsame Lesefassung für die Papieransicht und den Analyseexport.
use crate::datum_text;
use crate::kandidatenschatten::selbstlernen::{BELEG, Vergleichsbilanz, lernbilanz};
use depot_journal::Stand;
use depot_kern::Datum;
use std::fmt::Write as _;

fn teil(name: &str, b: &Vergleichsbilanz) -> String {
    let mut text = format!(
        "{name} · {} bewertet, {} offen, {} ohne Einstieg.",
        b.bewertet, b.offen, b.ohne_einstieg
    );
    if b.luecken > 0 {
        let _ = write!(
            text,
            " Bei {} Vergleichen fehlen Belege. Die Summe bleibt offen.",
            b.luecken
        );
    } else if let Some(netto) = b.netto() {
        let _ = write!(
            text,
            " Vermiedene Verluste {} abzüglich entgangener Gewinne {} ergeben netto {netto}.",
            b.vermieden, b.entgangen
        );
        if let Some(rest) = b.ohne_bestes_fenster() {
            let _ = write!(
                text,
                " Ohne den besten von {} Zeiträumen bleiben {rest}.",
                b.zeitfenster
            );
        } else {
            text.push_str(" Bisher nur ein zusammenhängender Zeitraum.");
        }
    } else {
        text.push_str(" Noch kein Ergebnis.");
    }
    text
}

pub fn zeilen(stand: &Stand, von: Datum, bis: Datum) -> Vec<String> {
    if !stand.begruendungen().iter().any(|(t, wer, _)| {
        wer == BELEG && (von..=bis).contains(t) && stand.schlussbeleg(*t).is_some()
    }) {
        return Vec::new();
    }
    let Some(b) = lernbilanz(stand, von, bis) else {
        return vec!["Die Lernbilanz ist mit den vorliegenden Belegen und Regeln nicht eindeutig berechenbar.".into()];
    };
    vec![
        format!("Wissensstand vom {}. Das Modell vergleicht Auslassen und Kaufen nach Gebühren und Handelsspanne. Positive Beträge sprechen für das Auslassen.", datum_text(b.stichtag)),
        teil("Tatsächlich ausgelassene Papierkäufe", &b.ausgelassen),
        teil("Nur zur Gegenprobe vorhergesagt, im Papierdepot gekauft", &b.gegenprobe),
        "Die Beträge schätzen den Unterschied für einzelne Käufe. Sie sind keine gebuchten Depotgewinne. Überlappende Zeiträume zählen bei der Belastungsprobe zusammen.".into(),
    ]
}

pub fn bericht(stand: &Stand, von: Datum, bis: Datum) -> String {
    let zeilen = zeilen(stand, von, bis);
    if zeilen.is_empty() {
        return String::new();
    }
    format!(
        "\n## Selbstlernen im Papierdepot\n\n{}\n\n",
        zeilen.join("\n\n")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Cent;

    #[test]
    fn papierlernen_kein_nullergebnis_bei_luecken_oder_offenen_faellen() {
        let mut b = Vergleichsbilanz::default();
        assert!(teil("Test", &b).contains("Noch kein Ergebnis"));
        b.bewertet = 2;
        b.vermieden = Cent(100);
        b.entgangen = Cent(375);
        assert!(teil("Test", &b).contains("netto -2,75 €"));
        b.luecken = 1;
        assert!(!teil("Test", &b).contains('€'));
    }
}
