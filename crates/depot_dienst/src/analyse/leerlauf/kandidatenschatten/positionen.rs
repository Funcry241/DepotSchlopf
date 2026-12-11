use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::Zeitpunkt;
use depot_lage::kandidatenschatten::positionen::{Positionsstand, Richtung, auswertung};

use super::{Zeitraum, prozent};

fn ergebnis(stand: Positionsstand) -> String {
    match stand {
        Positionsstand::Offen(bis) => format!("offen bis {bis}"),
        Positionsstand::NichtBewertbar => "offen wegen Datenlücke oder Kapitalmaßnahme".into(),
        Positionsstand::Bewertet { bis, vorteil_bp } => {
            format!("{} · {bis}", prozent(Some(vorteil_bp)))
        }
    }
}

pub(super) fn bericht(text: &mut String, stand: &Stand, zeitraum: Zeitraum, jetzt: Zeitpunkt) {
    let zeilen = auswertung(stand, zeitraum.von, zeitraum.bis, jetzt);
    if zeilen.is_empty() {
        return;
    }
    text.push_str(concat!(
        "\n#### Halten und Verkaufen\n\n",
        "Ausdrücklich begründete Haltevorschläge und ausdrücklich vorgeschlagene Komplettverkäufe aus der Erstmeinung. ",
        "Das Modell vergleicht den Verkauf derselben Stückzahl zum ersten erreichbaren Schluss mit dem Verkauf nach weiteren 5 oder 60 Handelstagen. Beide Erlöse sind um Spread und Gebühren bereinigt. ",
        "Ein positiver Wert spricht für die vorgeschlagene Variante. Der Bericht weist Modellwerte aus.\n\n",
        "| Tag | Topf | ISIN | Erstmeinung | Vorteil nach 5 Tagen | Vorteil nach 60 Tagen |\n",
        "|---|---|---|---|---:|---:|\n"
    ));
    for zeile in zeilen {
        let these = zeile.these;
        let richtung = match these.richtung {
            Richtung::Halten => "Halten",
            Richtung::Verkaufen => "Verkaufen",
        };
        let _ = writeln!(
            text,
            "| {} | {:?} | {} | {richtung} | {} | {} |",
            these.tag,
            these.topf,
            these.isin,
            ergebnis(zeile.kurz),
            ergebnis(zeile.lang)
        );
    }
}
