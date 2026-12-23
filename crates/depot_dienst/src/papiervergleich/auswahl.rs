//! Kosten und Auswahl als zusätzliche Einzelproben im Analysebericht.
use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::{Cent, Datum, Zeitpunkt};
use depot_lage::papiervergleich::auswahl::{Ausgang, Idee, Probe, vergleichen};

fn abstand(a: &Probe, b: &Probe) -> String {
    let betrag = |p: &Probe| match &p.ausgang {
        Ausgang::Bar(_) => Some(Cent::NULL),
        Ausgang::Verkauft { netto, .. } => Some(*netto),
        Ausgang::Offen(_) => None,
    };
    match (betrag(a), betrag(b)) {
        (Some(a), Some(b)) => super::differenz(a, b),
        _ => "offen".into(),
    }
}

// Gleiche Beratung, kein Ersatzkauf und kein zweiter Abzug der KI-Kosten.
// Eine Einzelprobe bildet keine späteren Wechselwirkungen im Depot ab.
fn auslassen(erwartung: Option<i64>, p: &Probe) -> Option<String> {
    if erwartung? > p.kosten_bp? {
        return None;
    }
    let text = match &p.ausgang {
        Ausgang::Offen(_) => "Ausgang offen".into(),
        Ausgang::Bar(_) => "ohnehin keine Ausführung".into(),
        Ausgang::Verkauft { netto, .. } if *netto < Cent::NULL => {
            format!("{} Verlust vermieden", netto.abs()?)
        }
        Ausgang::Verkauft { netto, .. } if *netto > Cent::NULL => {
            format!("{netto} Gewinn verpasst")
        }
        Ausgang::Verkauft { .. } => "kein Unterschied".into(),
    };
    Some(format!(
        "Ohne den Kauf bei gleicher Beratung und ohne Ersatzanlage · {text}."
    ))
}

fn zeile(s: &mut String, rolle: &str, p: &Probe) {
    let kosten = p
        .kosten_bp
        .map_or_else(|| "–".to_owned(), |bp| format!("{bp} bp"));
    let ergebnis = match &p.ausgang {
        Ausgang::Bar(grund) => format!("0,00 € · bar · {grund}"),
        Ausgang::Verkauft { tag, netto } => format!("{netto} am {tag}"),
        Ausgang::Offen(grund) => format!("offen · {grund}"),
    };
    let _ = writeln!(
        s,
        "| {rolle} | {} | {} | {} | {} | {kosten} | {ergebnis} |",
        p.isin, p.einstieg, p.limit, p.stueck
    );
}

pub(super) fn anhaengen(s: &mut String, stand: &Stand, von: Datum, bis: Datum, jetzt: Zeitpunkt) {
    if von > bis {
        return;
    }
    let ideen = match vergleichen(stand, von, bis, jetzt) {
        Ok(v) if v.is_empty() => return,
        Ok(v) => v,
        Err(e) => {
            let _ = writeln!(s, "\nAuswahlvergleich offen · {e}");
            return;
        }
    };
    schreibe(s, ideen);
}

fn schreibe(s: &mut String, ideen: Vec<Idee>) {
    s.push_str("\n### Was bewirken Limit, Zeitpunkt und Titelauswahl?\n\n\
        Jede Zeile beginnt einzeln mit 10.000 € und 33,33 % Kaufziel. Stückzahl und Kostenhürde gelten am Limit. \
        Die Hürde in Basispunkten (bp) enthält beide Ordergebühren und den Modellspread bei gleichem Volumen. Die Erwartung vor Kosten stammt aus dem ursprünglichen Plan. Erreicht sie höchstens die Kostenhürde, zeigt die Einzelprobe auch das Ergebnis beim Auslassen des Kaufs. \
        Ergebnis nach Handelskosten bis zum fünften folgenden Börsenschluss mit demselben Schutzstopp. \
        Die KI-Kosten gehören einmalig ins laufende Depot. Die Einzelproben dürfen nicht addiert werden und ändern das Urteil nicht.\n\n\
        Die ersten zwei Zeilen zeigen die Limitwirkung. Für die Titelauswahl gilt das Standardlimit zum Zeitpunkt der fertigen KI-Idee. \
        Dazu stehen alle damaligen R3-Titel derselben Börse. Liegt der ursprüngliche R3-Einstieg früher, wird er gesondert gezeigt.\n");
    for idee in ideen {
        let _ = writeln!(
            s,
            "\n#### {} · Lauf {} · {} · {}\n",
            idee.tag, idee.lauf, idee.topf, idee.isin
        );
        let v = match idee.ergebnis {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(s, "Vergleich offen · {e}");
                continue;
            }
        };
        let prognose = match (idee.erwartung_bp, v.ki.kosten_bp) {
            (Some(brutto), Some(kosten)) => {
                let lage = if brutto > kosten {
                    "über"
                } else {
                    "auf oder unter"
                };
                format!(
                    "Erwartung {brutto} bp brutto · {lage} der Kostenhürde von {kosten} bp am KI-Limit"
                )
            }
            (None, _) => "Erwartung vor Kosten fehlt".into(),
            (_, None) => "Keine Kostenhürde ohne passende Stückzahl".into(),
        };
        let _ = writeln!(
            s,
            "{prognose}.\n\n| Variante | ISIN | Einstiegstag | Limit | Stück | Hürde | Ergebnis |\n|---|---|---|---:|---:|---:|---|"
        );
        zeile(s, "KI-Limit", &v.ki);
        zeile(s, "KI-Titel · Standard", &v.gleiches_limit);
        let mut details = format!(
            "\nKI-Limit gegenüber Standardlimit beim selben Titel · {}.\n",
            abstand(&v.ki, &v.gleiches_limit)
        );
        if let Some(text) = auslassen(idee.erwartung_bp, &v.ki) {
            let _ = writeln!(details, "\n{text}");
        }
        match v.alternativen {
            None => details.push_str("\nTitelauswahl offen · 20-Tage-Rang unvollständig.\n"),
            Some(rang) if rang.is_empty() => {
                details.push_str("\nKein R3-Titel an derselben Börse.\n");
            }
            Some(rang) => {
                for (alt, gleich) in rang {
                    zeile(s, "R3 · Standard", &gleich);
                    let _ = writeln!(
                        details,
                        "\nKI-Titel gegenüber {} bei gleicher Limitregel und gleichem Zeitpunkt · {}.",
                        gleich.isin,
                        abstand(&v.gleiches_limit, &gleich)
                    );
                    if alt.einstieg != gleich.einstieg {
                        zeile(s, "R3 · früher", &alt);
                        let _ = writeln!(
                            details,
                            "Späterer gegenüber früherem Einstieg bei {} · {}.",
                            gleich.isin,
                            abstand(&gleich, &alt)
                        );
                    }
                }
            }
        }
        s.push_str(&details);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Isin;
    use depot_lage::papiervergleich::auswahl::Vergleich;

    #[test]
    fn kostenprobe_zeigt_auch_verpasste_gewinne_und_achtet_auf_luecken() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 10).ok_or("Tag")?;
        let mut p = Probe {
            isin: Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?,
            einstieg: tag,
            limit: Cent(2_750),
            stueck: 12,
            kosten_bp: Some(101),
            ausgang: Ausgang::Verkauft {
                tag: tag.plus_tage(7).ok_or("Ende")?,
                netto: Cent(270),
            },
        };
        assert!(auslassen(None, &p).is_none());
        assert!(auslassen(Some(102), &p).is_none());
        assert!(auslassen(Some(80), &p).is_some_and(|s| s.contains("2,70 € Gewinn verpasst")));
        p.ausgang = Ausgang::Offen("Kurs fehlt".into());
        assert!(auslassen(Some(101), &p).is_some_and(|s| s.contains("Ausgang offen")));
        p.ausgang = Ausgang::Bar("Limit verfehlt".into());
        assert!(auslassen(Some(80), &p).is_some_and(|s| s.contains("ohnehin keine Ausführung")));
        p.kosten_bp = None;
        assert!(auslassen(Some(80), &p).is_none());
        Ok(())
    }

    #[test]
    fn bericht_trennt_limit_von_titel_und_offen_von_bar() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 10).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let probe = |limit, ausgang| Probe {
            isin: isin.clone(),
            einstieg: tag,
            limit: Cent(limit),
            stueck: 3,
            kosten_bp: Some(109),
            ausgang,
        };
        let ki = probe(
            10_150,
            Ausgang::Verkauft {
                tag: tag.plus_tage(7).ok_or("Ende")?,
                netto: Cent(-336),
            },
        );
        let standard = probe(10_100, Ausgang::Bar("Limit verfehlt".into()));
        let offen = probe(10_100, Ausgang::Offen("Kurs fehlt".into()));
        assert_eq!(abstand(&ki, &offen), "offen");
        let idee = Idee {
            tag,
            lauf: 2,
            topf: "Topf A",
            isin,
            erwartung_bp: Some(109),
            ergebnis: Ok(Vergleich {
                ki,
                gleiches_limit: standard,
                alternativen: None,
            }),
        };
        let mut text = String::new();
        schreibe(&mut text, vec![idee]);
        for teil in [
            "Lauf 2 · Topf A",
            "auf oder unter der Kostenhürde",
            "bar · Limit verfehlt",
            "selben Titel · -3,36 €",
            "3,36 € Verlust vermieden",
            "Titelauswahl offen",
        ] {
            assert!(text.contains(teil), "{text}");
        }
        Ok(())
    }
}
