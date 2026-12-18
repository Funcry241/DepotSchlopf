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

/// Gemeinsame Beträge und Erklärungen für NeuroSchlopf und den Prüfbericht.
#[derive(Debug)]
pub struct Quellentabelle {
    pub stand: String,
    pub zeilen: Vec<[String; 7]>,
    pub modelle: Vec<[String; 4]>,
}

pub const KOPF: [&str; 7] = [
    "Quelle",
    "20 Handelstage",
    "120 Handelstage",
    "Seit Start",
    "Abgezogene KI-Kosten seit Start",
    "Offen / Lücken",
    "Ranggewicht",
];
pub const MODELL: [&str; 4] = [
    "Quelle",
    "+1 Handelstag",
    "+5 Handelstage",
    "+20 Handelstage",
];
pub const ERKLAERUNG: &str = "Die Ergebnisfelder zeigen der zugeordnete Nettogewinn, die Rendite auf den Einstand und die Zahl vollständig verkaufter Positionen. Der letzte Verkauf bestimmt das Zeitfenster. Handelskosten und anteilige Kosten der KI-Beratung sind abgezogen. Mehrere bestätigte Quellen teilen sich das Ergebnis. Die Zuordnung belegt keine Ursache. Aktive Lücken betreffen offene oder in den letzten 120 Handelstagen geschlossene Positionen.";
pub const RANG: &str = "Das Gewicht in Basispunkten ordnet vergleichbare Unternehmensmeldungen. Mindestens acht getrennte Zeiträume müssen vorliegen, davon zwei in den letzten 20 Handelstagen. Widersprechen sich die Ergebnisse oder fehlen Belege, bleibt die Reihenfolge neutral. Das Gewicht verändert weder Positionsgrößen noch Echtgeld.";
pub const MODELLTEXT: &str = "Gedachter Verkauf zum jeweiligen Schluss nach dem gebuchten Papierkauf, mit Handelsspanne, Gebühren und anteiligen KI-Kosten beim Kauf. Nur Fälle mit passendem Kurs zählen. Diese Beträge bleiben außerhalb der Gewinnbilanz und des Ranggewichts.";

fn ertrag(s: super::kandidatenschatten::quellengewinn::Summe) -> String {
    s.rendite_bp().map_or_else(
        || "–".to_owned(),
        |bp| {
            let vorzeichen = if bp < 0 { "−" } else { "" };
            let betrag = bp.unsigned_abs();
            format!(
                "{} · {vorzeichen}{},{:02} % · n = {}",
                s.netto,
                betrag / 100,
                betrag % 100,
                s.faelle
            )
        },
    )
}

pub fn quellentabelle(stand: &Stand, tag: Datum) -> Option<Quellentabelle> {
    let bericht = super::kandidatenschatten::quellengewinn::am(stand, tag)?;
    let mut tab = Quellentabelle {
        stand: format!(
            "Stand vor der Beratung am {}. {} Aktienpositionen ohne eindeutige Quellenzuordnung.",
            datum_text(tag),
            bericht.ohne_zuordnung
        ),
        zeilen: Vec::new(),
        modelle: Vec::new(),
    };
    let mut liste: Vec<_> = bericht.quellen.into_iter().collect();
    liste.sort_by_key(|(_, b)| std::cmp::Reverse(b.gewicht_bp));
    for (q, b) in liste {
        let gewicht = match b.gewicht_bp {
            0 if b.luecken_aktiv > 0 => "neutral · Beleg fehlt".into(),
            0 if b.bloecke < 8 => format!("neutral · {}/8 Zeiträume", b.bloecke),
            0 => "neutral · kein stabiler Vorsprung oder Nachteil".into(),
            bp => format!("{bp:+} bp · {} Zeiträume", b.bloecke),
        };
        let [eins, fuenf, zwanzig] = b.modell.map(ertrag);
        tab.modelle.push([q.clone(), eins, fuenf, zwanzig]);
        tab.zeilen.push([
            q,
            ertrag(b.kurz),
            ertrag(b.lang),
            ertrag(b.gesamt),
            if b.gesamt.faelle == 0 {
                "–".into()
            } else {
                b.ki.to_string()
            },
            format!("{} / {} ({} aktiv)", b.offen, b.luecken, b.luecken_aktiv),
            gewicht,
        ]);
    }
    Some(tab)
}

fn quellenbericht(stand: &Stand, von: Datum, bis: Datum) -> String {
    let Some(tab) = stand
        .tagesschluesse()
        .iter()
        .rev()
        .find(|(t, _)| (von..=bis).contains(t))
        .and_then(|(tag, _)| quellentabelle(stand, *tag))
    else {
        return String::new();
    };
    let mut aus = format!(
        "\n## Nettogewinn nach Nachrichtenquelle im Papierdepot\n\n{}\n\n{ERKLAERUNG}\n\n{RANG}\n\n| {} |\n|---|---:|---:|---:|---:|---:|---:|\n",
        tab.stand,
        KOPF.join(" | ")
    );
    for zeile in tab.zeilen {
        let _ = writeln!(aus, "| {} |", zeile.join(" | "));
    }
    let _ = writeln!(
        aus,
        "\n### Modellvergleich\n\n{MODELLTEXT}\n\n| {} |\n|---|---:|---:|---:|",
        MODELL.join(" | ")
    );
    for zeile in tab.modelle {
        let _ = writeln!(aus, "| {} |", zeile.join(" | "));
    }
    aus
}

pub fn bericht(stand: &Stand, von: Datum, bis: Datum) -> String {
    let mut aus = quellenbericht(stand, von, bis);
    let zeilen = zeilen(stand, von, bis);
    if !zeilen.is_empty() {
        let _ = writeln!(
            aus,
            "\n## Selbstlernen im Papierdepot\n\n{}\n",
            zeilen.join("\n\n")
        );
    }
    aus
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
