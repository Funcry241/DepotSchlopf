//! Lesende Auswertung aus dem bestätigten Journal und den zugehörigen KI-Belegen.
use std::collections::BTreeSet;
use std::convert::Infallible;
use std::fmt::Write as _;
use std::ops::RangeInclusive;
use std::path::Path;

use depot_journal::{Art, Stand};
use depot_kern::{BeraterId, Datum, Zeitpunkt};
use depot_lage::ereignisfolge::langfrist::{self, Bilanz, Frist, Lauf, These};
use depot_lage::{datum_text, html::maskiere};

pub(super) fn auswerten<E>(
    daten: &Path,
    stand: &Stand,
    eintraege: &[(Art, String)],
    jetzt: Zeitpunkt,
    zeitraum: Option<RangeInclusive<Datum>>,
    schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<Bilanz, E> {
    langfrist::auswerten(
        stand,
        eintraege,
        jetzt,
        zeitraum,
        |hash| {
            let bytes = crate::gespraeche::rohtext_zum_abdruck(daten, hash)?;
            String::from_utf8(bytes).ok()
        },
        schritt,
    )
}

fn ergebnis(f: &Frist) -> String {
    match &f.ergebnis {
        Err(grund) => format!("offen · {grund}"),
        Ok(m) => {
            let urteil = if m.besser {
                "besser"
            } else {
                "gleich oder schlechter"
            };
            let abstand = if m.besser && m.abstand_bp == 0 {
                "Vorsprung unter 1 bp".to_owned()
            } else {
                format!("{:+} bp", m.abstand_bp)
            };
            format!("{urteil} · {abstand} · Fehler {}", m.brier)
        }
    }
}

fn ueberblick(b: &Bilanz) -> String {
    let mut text = format!(
        "Läufe mit Szenarien · {}. Erstmeinungen ohne Szenario · {}. Verworfen · {}. Simulationsaufrufe ohne vollständigen Rohbeleg · {}.",
        b.laeufe.len(),
        b.ohne_szenario,
        b.verworfen,
        b.ohne_rohbeleg
    );
    if !b.laeufe.is_empty() {
        for wer in [BeraterId::Maus, BeraterId::Dachs] {
            for monate in [3, 6] {
                let (n, mittel) = b.mittel(wer, monate);
                let fehler = mittel.map_or_else(|| "offen".into(), |m| m.to_string());
                let _ = write!(
                    text,
                    " {wer:?}, {monate} Monate · {n} messbar · mittlerer Fehler {fehler}."
                );
            }
        }
    }
    text
}

const MASSSTAB: &str = "Die Chance gilt für eine höhere Kursrendite als EUNL in Euro. Die Messung reicht von der ersten gemeinsamen Eröffnung nach dem Simulationstag bis zum ersten gemeinsamen Schluss ab dem Monatsziel. Ein Gleichstand zählt als nicht übertroffen. Der Brier-Fehler ist mit 10 000 multipliziert. Kleinere Werte sind besser, 50 % ergeben immer 2 500. Offene Fälle zählen im Mittel nicht mit. Die Auswahl der Aktien kann sich unterscheiden. Der Vergleich prüft weder die Ursache noch den Gewinn nach Kosten.";

fn risiken(lauf: &Lauf) -> String {
    lauf.risiken()
        .into_iter()
        .map(|(risiko, werte)| {
            let liste = werte
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{risiko} · {} ({liste})", werte.len())
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

fn gegenueberstellung(html: &mut String, lauf: &Lauf) {
    let aktien: BTreeSet<_> = lauf.thesen.iter().map(|t| &t.szenario.isin).collect();
    html.push_str("<table><caption>Chance auf bessere Kursrendite als EUNL nach drei / sechs Monaten</caption><thead><tr><th>Aktie</th><th>Maus</th><th>Dachs</th></tr></thead><tbody>");
    for isin in aktien {
        let _ = write!(html, "<tr><th scope=\"row\">{isin}</th>");
        for wer in [BeraterId::Maus, BeraterId::Dachs] {
            if let Some(t) = lauf
                .thesen
                .iter()
                .find(|t| t.wer == wer && &t.szenario.isin == isin)
            {
                let _ = write!(
                    html,
                    "<td>{} % / {} %</td>",
                    t.szenario.chance3, t.szenario.chance6
                );
            } else {
                html.push_str("<td>kein Votum</td>");
            }
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
}

pub(super) fn html(html: &mut String, stand: Option<&Bilanz>) {
    html.push_str("<section aria-labelledby=\"langfrist-titel\"><h3 id=\"langfrist-titel\">Weltmodell · drei und sechs Monate</h3>");
    if let Some(b) = stand {
        let _ = write!(html, "<p>{}</p>", ueberblick(b));
        if !b.laeufe.is_empty() {
            let _ = write!(
                html,
                "<details><summary>Wie wird gemessen?</summary><p>{MASSSTAB}</p><p>Jede ISIN zählt je Risikogruppe und Lauf einmal. Gemeinsame Nennungen sind keine unabhängigen Belege. 100 Basispunkte (bp) entsprechen einem Prozentpunkt.</p></details>"
            );
            if b.laeufe.len() > 12 {
                html.push_str("<p>Die zwölf jüngsten Läufe. Der Analyse-Export enthält alle Ergebnisse im gewählten Zeitraum.</p>");
            }
            for (i, lauf) in b.laeufe.iter().take(12).enumerate() {
                let offen = if i == 0 { " open" } else { "" };
                let _ = write!(
                    html,
                    "<details{offen}><summary>{} · Szenarien im Lauf · {}</summary><p>Risiken nach Aktien · {}</p>",
                    datum_text(lauf.tag),
                    lauf.thesen.len(),
                    risiken(lauf)
                );
                gegenueberstellung(html, lauf);
                for t in &lauf.thesen {
                    these(html, t);
                }
                html.push_str("</details>");
            }
        }
    }
    html.push_str("<p>Nur unabhängige Erstmeinungen einer bestätigten KI-Simulation mit nummeriertem Beleg. Die Pläne sind hypothetisch und lösen keine Order aus. Kurze Prognosen bleiben getrennt.</p></section>");
}

fn these(html: &mut String, t: &These) {
    let s = &t.szenario;
    let _ = write!(
        html,
        "<h4>{:?} · {} · Buchung {}</h4><p>Beleg · {}</p><dl>",
        t.wer,
        s.isin,
        t.nr,
        maskiere(&s.anlass)
    );
    for (titel, wert) in [
        ("Vermutlich eingepreist", &s.eingepreist),
        ("Grundannahme", &s.basis),
        ("Gegenfall", &s.gegenfall),
        ("Was die beiden Fälle trennt", &s.signal),
        ("Was die These widerlegt", &s.widerlegung),
    ] {
        let _ = write!(html, "<dt>{titel}</dt><dd>{}</dd>", maskiere(wert));
    }
    let _ = write!(
        html,
        "</dl><p>Risiko · {}. Plan · {}. Bei Widerlegung · {}.</p><table><caption>Ab {} gegen EUNL</caption><thead><tr><th>Horizont</th><th>Ziel</th><th>Chance</th><th>Ergebnis</th></tr></thead><tbody>",
        s.risiko,
        s.plan,
        s.dann,
        datum_text(t.start)
    );
    for f in &t.fristen {
        let _ = write!(
            html,
            "<tr><td>{} Monate</td><td>{}</td><td>{} %</td><td>{}</td></tr>",
            f.monate,
            datum_text(f.ziel),
            f.chance,
            ergebnis(f)
        );
    }
    html.push_str("</tbody></table>");
}

pub(crate) fn bericht(
    daten: &Path,
    stand: &Stand,
    eintraege: &[(Art, String)],
    zeitraum: RangeInclusive<Datum>,
    jetzt: Zeitpunkt,
) -> String {
    let Ok(b) = auswerten(daten, stand, eintraege, jetzt, Some(zeitraum), &mut || {
        Ok::<_, Infallible>(())
    });
    let mut text = format!(
        "\n### Langfristszenarien der KI-Simulation\n\n{}\n\n{MASSSTAB}\n",
        ueberblick(&b)
    );
    for lauf in &b.laeufe {
        let _ = writeln!(
            text,
            "\nSimulation am {} · Risiken nach Aktien · {}\n",
            lauf.tag,
            risiken(lauf)
        );
        for t in &lauf.thesen {
            for f in &t.fristen {
                let _ = writeln!(
                    text,
                    "- {:?} · Buchung {} · {} · {} · {} bis {} · {} Monate · {} % · {}",
                    t.wer,
                    t.nr,
                    t.szenario.isin,
                    t.szenario.risiko,
                    t.start,
                    f.ziel,
                    f.monate,
                    f.chance,
                    ergebnis(f)
                );
            }
        }
    }
    text
}
