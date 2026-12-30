use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::Zeitpunkt;
use depot_lage::kandidatenschatten::quellen::{Quellengewicht, gewichte};
use depot_lage::kandidatenschatten::{Auswahl, Thesenstand, kaufthesen_im_fallbuch};

use super::{Zeitraum, prozent};

fn ergebnis(stand: Thesenstand) -> String {
    match stand {
        Thesenstand::PrognoseFehlt => "Prognose fehlt".into(),
        Thesenstand::Offen(bis) => format!("offen bis {bis}"),
        Thesenstand::NichtBewertbar => "Kurse oder Kaufdaten fehlen, oder Kapitalmaßnahme".into(),
        Thesenstand::LimitVerfehlt => "Limit am Einstiegsschluss verfehlt".into(),
        Thesenstand::Bewertet {
            bis,
            netto_gegen_nichtkauf_bp,
            netto_gegen_eunl_bp,
        } => format!(
            "{bis} · {} gegen Nichtkauf · {} gegen EUNL",
            prozent(Some(netto_gegen_nichtkauf_bp)),
            prozent(Some(netto_gegen_eunl_bp))
        ),
    }
}

pub(super) fn bericht(
    text: &mut String,
    stand: &Stand,
    zeitraum: Zeitraum,
    jetzt: Zeitpunkt,
    buch: &[super::OrderZeile],
    positionen: &[depot_lage::kandidatenschatten::positionen::Positionszeile],
) {
    let zeilen = kaufthesen_im_fallbuch(stand, zeitraum.von, zeitraum.bis, jetzt);
    super::chancen::bericht(text, stand, buch, jetzt, &zeilen, positionen);
    if zeilen.is_empty() {
        return;
    }
    let fehlt_5 = zeilen
        .iter()
        .filter(|z| z.kurz == Thesenstand::PrognoseFehlt)
        .count();
    let fehlt_60 = zeilen
        .iter()
        .filter(|z| z.lang == Thesenstand::PrognoseFehlt)
        .count();
    let _ = writeln!(
        text,
        "\n#### Kaufthesen für 5 und 60 Handelstage\n\n{} Xetra-Kaufideen. Fehlende Prognosen 5 Tage: {fehlt_5}, 60 Tage: {fehlt_60}. Wiederholte Ideen desselben Werts bilden keine unabhängigen Fälle.\n",
        zeilen.len()
    );
    text.push_str(concat!(
        "Die Auswertung verwendet Stückzahl und Limit der Erstmeinung. Der modellierte Kauf findet zum frühesten für die Idee erreichbaren Schluss statt, sofern das Limit erreicht wird. ",
        "Bewertet wird ein modellierter Verkauf am Ende des Fensters. Spread und Handelsgebühren gehen in das Kaufmodell ein. KI-Kosten werden im Beratungsaufwand separat ausgewiesen. EUNL geht mit seiner Kursrendite über dieselben Stichtage ein.\n\n",
        "| Tag | Lauf | Topf | ISIN | Auswahl | Erwartung 5 Tage gegen EUNL | Modell 5 Tage | Erwartung 60 Tage gegen EUNL | Modell 60 Tage |\n",
        "|---|---:|---|---|---|---:|---|---:|---|\n"
    ));
    for z in &zeilen {
        let auswahl = match z.auswahl {
            Auswahl::GemeinsamerKaufkandidat => "im gemeinsamen Stand",
            Auswahl::NichtUebernommen => "nicht übernommen",
            Auswahl::Unbelegt => "gemeinsamer Stand unbelegt",
        };
        let k = &z.kandidat;
        let lauf = k.lauf.map_or_else(|| "–".into(), |lauf| lauf.to_string());
        let _ = writeln!(
            text,
            "| {} | {lauf} | {:?} | {} | {auswahl} | {} | {} | {} | {} |",
            k.tag,
            k.topf,
            k.isin,
            prozent(z.these.as_ref().and_then(|t| t.netto_eunl_5_bp)),
            ergebnis(z.kurz),
            prozent(z.these.as_ref().and_then(|t| t.netto_eunl_60_bp)),
            ergebnis(z.lang)
        );
    }
    quellen(text, &gewichte(stand, &zeilen));
}

fn quellen(text: &mut String, zeilen: &[Quellengewicht]) {
    if zeilen.is_empty() {
        return;
    }
    text.push_str(concat!(
        "\n#### Lernende Quellengewichte im Schatten\n\n",
        "Gezählt werden auswertbare Kaufideen mit genau einer belegten Nachrichtenquelle. Pro Wert zählen nur zeitlich getrennte Fünf-Tage-Fenster. ",
        "Ein Treffer ist eine übernommene Idee mit positivem Modellnetto gegen den Nichtkauf oder eine ausgelassene Idee mit negativem Modellnetto. ",
        "Ab 30 Fällen erscheint ein zur neutralen Marke von 50 Prozent hin gewichteter Vorschlag. Für die Verwendung in der Belegauswahl fehlt der Vergleich an späteren, zurückgehaltenen Daten.\n\n",
        "| Quelle | Fälle | Treffer | Vorschlagsgewicht |\n|---|---:|---:|---:|\n"
    ));
    for z in zeilen {
        let gewicht = z.gewicht_bp.and_then(|bp| i64::try_from(bp).ok());
        let _ = writeln!(
            text,
            "| {} | {} | {} | {} |",
            z.quelle,
            z.faelle,
            z.treffer,
            prozent(gewicht)
        );
    }
}
