//! Ursprüngliche Szenarien von Dachs und Maus aus dem letzten bestätigten Papierstand.
use std::fmt::Write as _;

use depot_kern::Zeitpunkt;
use depot_lage::ereignisfolge::weltmodell::{Bilanz, These};
use depot_lage::{datum_text, html::maskiere, zeit_text};

const SICHTBAR: usize = 12;

pub(super) fn html(html: &mut String, stand: Option<(&Bilanz, Zeitpunkt)>) {
    html.push_str("<section aria-labelledby=\"weltmodell-titel\"><h3 id=\"weltmodell-titel\">Weltmodell · Thesen und Gegenpositionen</h3>");
    let Some((bilanz, jetzt)) = stand else {
        html.push_str("<p>Die Auswertung erscheint nach der nächsten bestätigten Prüfung des Papierjournals.</p></section>");
        return;
    };
    let _ = write!(
        html,
        "<p>Stand {} · {}</p>",
        zeit_text(jetzt),
        bilanz.zusammenfassung()
    );
    if bilanz.kursfehler > 0 {
        let _ = write!(
            html,
            "<p>Kein Quellenkurs zum Ausgangspreis · {}<br>Bezugsschluss des Morgenlaufs nicht bestätigt · {}</p>",
            bilanz.fehlender_quellenkurs,
            bilanz
                .kursfehler
                .saturating_sub(bilanz.fehlender_quellenkurs)
        );
        html.push_str("<p>Verworfene Prognosen ohne passenden Bezugskurs fehlen in der Trefferquote. Sie werden nicht nachträglich bewertet.</p>");
    }
    if bilanz.faelle.is_empty() {
        html.push_str("<p>Es liegt noch keine bewertbare Weltprognose vor.</p></section>");
        return;
    }
    html.push_str("<p>Verglichen werden die ursprünglichen Erwartungen für denselben Wert, Prognosetag und Horizont. Eine spätere Änderung bleibt in den Thesenprüfungen sichtbar. Ob ein Ereignis den Kurs verursacht hat, bleibt offen.</p>");
    html.push_str("<details><summary>Welche Quellen gaben rechtzeitig Hinweise?</summary><p>Beide Trefferzahlen stammen aus denselben messbaren Prognosen. Ein Gleichstand zählt als verfehlt. Die Zahlen beschreiben nur die von den Beratern ausgewählten Thesen. Sie erlauben keine Rangliste aller Meldungen einer Quelle.</p><table><thead><tr><th>Quelle</th><th>Berater</th><th>Handelstage</th><th>Prognosen</th><th>Messbar</th><th>Richtig ab Bezug</th><th>Richtig ab Eröffnung</th></tr></thead><tbody>");
    for ((quelle, wer, tage), z) in bilanz.quellen() {
        let _ = write!(
            html,
            "<tr><td>{}</td><td>{wer}</td><td>{tage}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            maskiere(quelle),
            z.insgesamt,
            z.messbar,
            z.ab_bezug,
            z.ab_eroeffnung
        );
    }
    html.push_str("</tbody></table></details>");
    if bilanz.faelle.len() > SICHTBAR {
        let _ = write!(
            html,
            "<p>Die {SICHTBAR} jüngsten Fälle. Weitere Fälle stehen im Analyse-Export.</p>"
        );
    }
    for (i, f) in bilanz.faelle.iter().take(SICHTBAR).enumerate() {
        let offen = if i == 0 { " open" } else { "" };
        let ziel = f.ziel.map_or_else(|| "offen".into(), datum_text);
        let _ = write!(
            html,
            "<details{offen}><summary>{} · {} · {} · Ziel {ziel}</summary>",
            datum_text(f.tag),
            f.isin,
            f.vergleich()
        );
        for t in &f.thesen {
            these(html, t);
        }
        html.push_str("</details>");
    }
    html.push_str("<details><summary>Wie wird gemessen?</summary><p>Vor der Eröffnung zählt die Bewegung vom Bezugsschluss bis zum ersten regulären Eröffnungskurs nach der protokollierten Prognose. Danach zählt der Weg bis zum festgelegten Zielschluss. Der Anteil danach teilt den Betrag der zweiten Bewegung durch die Summe beider Beträge. Bei zwei Nullwerten bleibt er offen.</p><p>Der Vergleich mit EUNL setzt gleiche Start- und Zieltage voraus. Die Börsenzeiten können abweichen. 100 Basispunkte (bp) entsprechen einem Prozentpunkt. Die Werte enthalten weder Gebühren noch Spread. Ein zutreffender Rückgang ist eine richtige Warnung und kein erzielter Gewinn.</p></details></section>");
}

fn these(html: &mut String, t: &These) {
    let p = &t.beleg.prognose;
    let quelle = t
        .quelle
        .as_deref()
        .map_or_else(|| "nicht eindeutig zugeordnet".into(), maskiere);
    let zeit = t.bekannt.map_or_else(|| "Uhrzeit offen".into(), zeit_text);
    let _ = write!(
        html,
        "<h4>{} · {} · Horizont +{}</h4><p>Bezugskurs {} € · {zeit}</p>\
        <dl><dt>Auslöser</dt><dd>{} · Quelle {quelle}</dd><dt>Erwartete Wirkung</dt><dd>{}</dd>\
        <dt>Was würde die These widerlegen?</dt><dd>{}</dd></dl>",
        t.wer(),
        t.richtung(),
        p.handelstage,
        t.beleg.ausgangskurs.euro_text(),
        maskiere(&t.beleg.ereignis),
        maskiere(&p.begruendung),
        maskiere(&p.widerlegung)
    );
    for isin in &t.weitere_werte {
        let _ = write!(
            html,
            "<p>Auch die These zu {isin} stützt sich am selben Tag auf diesen Beleg. Das ist keine unabhängige Bestätigung.</p>"
        );
    }
    match &t.messung {
        Err(grund) => {
            let _ = write!(html, "<p>Vergleich offen · {grund}</p>");
        }
        Ok(m) => {
            let _ = write!(
                html,
                "<p><strong>{}</strong></p><p>Bis zur Eröffnung am {} bewegte sich der Wert um {:+} bp, danach um {:+} bp. Anteil danach {}. Abstand zu EUNL ab Eröffnung {}.</p>",
                m.befund(),
                zeit_text(m.eroeffnung),
                m.vorher_bp,
                m.danach_bp,
                m.anteil_text(),
                m.vergleich_text()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{PrognoseBeleg, Prognoserichtung, Weltprognose};
    use depot_kern::{BeraterId, Datum, Isin, Preis};
    use depot_lage::ereignisfolge::weltmodell::Fall;

    #[test]
    fn ursprung_und_widerlegung_bleiben_text() -> Result<(), String> {
        let tag = Datum::neu(2026, 11, 9).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let t = These {
            beleg: PrognoseBeleg {
                datum: tag,
                berater: BeraterId::Maus,
                ausgangskurs: Preis::lies_euro("200").ok_or("Preis")?,
                ereignis: "<Meldung>".into(),
                prognose: Weltprognose {
                    isin: isin.clone(),
                    richtung: Prognoserichtung::Faellt,
                    handelstage: 1,
                    ereignis_nr: 1,
                    begruendung: "<Nachfrage>".into(),
                    widerlegung: "<Aufträge>".into(),
                },
            },
            bekannt: None,
            quelle: Some("<Quelle>".into()),
            weitere_werte: Vec::new(),
            messung: Err("Zeitpunkt der Prognose fehlt"),
        };
        let b = Bilanz {
            faelle: vec![Fall {
                tag,
                isin,
                ziel: tag.plus_tage(1),
                thesen: vec![t],
            }],
            verworfen: 2,
            kursfehler: 1,
            fehlender_quellenkurs: 1,
        };
        let mut text = String::new();
        html(
            &mut text,
            Some((&b, Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Zeit")?)),
        );
        for wort in ["Quelle", "Meldung", "Nachfrage", "Aufträge"] {
            assert!(text.contains(&format!("&lt;{wort}&gt;")));
            assert!(!text.contains(&format!("<{wort}>")));
        }
        assert!(text.contains("1 Fall · 1 Prognose · 0 ab Eröffnung messbar"));
        assert!(text.contains("Zeitpunkt der Prognose fehlt"));
        assert!(text.contains("Einzelthese"));
        Ok(())
    }
}
