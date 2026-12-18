//! Rein beschreibende Gegenprobe auf den vorhandenen Papiermodellen.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::{Datum, Grenzen, Isin, TopfId};
use depot_lage::kandidatenschatten::positionen::{Positionsstand, Positionszeile, Richtung};
use depot_lage::kandidatenschatten::{StandImSchatten, Zeile};
use depot_lage::schattenkandidaten::{Phase, beratungslaeufe};

use crate::analyse::handelsvolumen::{Tabelle, anzeige};

use super::{prozent, rollen};

struct Fall<'a> {
    tag: Datum,
    topf: TopfId,
    isin: &'a Isin,
    art: &'static str,
    ergebnis: Option<(Datum, i64)>,
}

#[derive(Default)]
struct Gruppe {
    faelle: usize,
    positiv: usize,
    summe: i128,
}

impl Gruppe {
    fn zaehle(&mut self, bp: i64) {
        self.faelle = self.faelle.saturating_add(1);
        self.positiv = self.positiv.saturating_add(usize::from(bp > 0));
        self.summe = self.summe.saturating_add(i128::from(bp));
    }

    fn mittel(&self) -> Option<i64> {
        mittel(self.summe, self.faelle)
    }
}

fn mittel(summe: i128, n: usize) -> Option<i64> {
    i64::try_from(summe.checked_div(i128::try_from(n).ok()?)?).ok()
}

pub(super) fn bericht(
    text: &mut String,
    stand: &Stand,
    kaeufe: &[Zeile],
    positionen: &[Positionszeile],
    volumen: &Tabelle,
) {
    let fertig: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .map(|l| (l.tag, l.lauf))
        .collect();
    let grenzen = Grenzen::standard();
    let kauf = kaeufe.iter().filter_map(|z| {
        let k = &z.kandidat;
        if k.phase != Phase::Gemeinsam || !fertig.contains(&(k.tag, k.lauf?)) {
            return None;
        }
        let ergebnis = match &z.stand {
            StandImSchatten::Abgeschlossen { frist, .. } => {
                rollen::netto_bp(z, &grenzen).map(|bp| (*frist, bp))
            }
            _ => None,
        };
        Some(Fall {
            tag: k.tag,
            topf: k.topf,
            isin: &k.isin,
            art: "Kauf",
            ergebnis,
        })
    });
    let bestand = positionen.iter().map(|z| {
        let t = &z.these;
        let art = match t.richtung {
            Richtung::Halten => "Halten",
            Richtung::Verkaufen => "Verkauf",
        };
        let ergebnis = match z.kurz {
            Positionsstand::Bewertet { bis, vorteil_bp } => Some((bis, vorteil_bp)),
            _ => None,
        };
        Fall {
            tag: t.tag,
            topf: t.topf,
            isin: &t.isin,
            art,
            ergebnis,
        }
    });
    vergleich(text, kauf.chain(bestand).collect(), volumen);
}

fn vergleich(text: &mut String, mut faelle: Vec<Fall<'_>>, volumen: &Tabelle) {
    let belegt = volumen.values().filter(|w| w.is_ok()).count();
    let _ = writeln!(
        text,
        "\n#### Handelsvolumen vor der Entscheidung\n\n{belegt} von {} Kursbelegen der Papiertage mit prüfbarer Volumenreihe. 100 % entsprechen dem Median der 20 Handelstage vor dem Kurstag des Titels. Quelle ist die im Journal ausgewählte Originalantwort von Alpha Vantage oder Tiingo.\n",
        volumen.len()
    );
    if faelle.is_empty() {
        text.push_str("Keine gemeinsamen Kaufideen oder ausdrücklichen Halte- und Verkaufsvorschläge aus abgeschlossenen Beratungen.\n");
        return;
    }
    text.push_str(concat!(
        "Kauf misst die gemeinsame Idee mit Limit, Stopp und Frist gegen Nichtkauf. Halten und Verkauf vergleichen die Erstmeinung mit der jeweils anderen Wahl über fünf Handelstage. ",
        "Die Modellwerte berücksichtigen Spread und Handelsgebühren. KI-Kosten stehen separat. Positiv bedeutet einen Vorteil gegenüber der jeweiligen Alternative.\n\n",
        "| Tag | Topf | ISIN | Vorschlag | Volumen zum Median | Vorteil | Auswertung |\n|---|---|---|---|---:|---:|---|\n"
    ));
    faelle.sort_by_key(|f| (f.tag, f.topf));
    let mut sperre = BTreeMap::new();
    let mut gruppen = BTreeMap::<_, Gruppe>::new();
    for f in faelle {
        let wert = volumen.get(&(f.tag, f.isin.clone()));
        let schluessel = (f.art, f.isin);
        let status = match (wert, f.ergebnis) {
            (None | Some(Err(_)), _) => "Volumen offen",
            (_, None) => "kein Modellabschluss",
            (Some(Ok(_)), Some(_)) if sperre.get(&schluessel).is_some_and(|bis| *bis >= f.tag) => {
                "überlappt"
            }
            (Some(Ok(m)), Some((bis, bp))) => {
                sperre.insert(schluessel, bis);
                gruppen.entry((f.art, m.darueber)).or_default().zaehle(bp);
                if m.darueber {
                    "über Median"
                } else {
                    "bis Median"
                }
            }
        };
        let _ = writeln!(
            text,
            "| {} | {:?} | {} | {} | {} | {} | {status} |",
            f.tag,
            f.topf,
            f.isin,
            f.art,
            anzeige(wert),
            prozent(f.ergebnis.map(|(_, bp)| bp))
        );
    }
    if gruppen.is_empty() {
        text.push_str("\nNoch keine vollständigen Paare aus Volumen und Modellergebnis.\n");
        return;
    }
    text.push_str(concat!(
        "\nJe Vorschlagsart und ISIN zählt das erste vollständige Fenster im Zeitraum. Weitere zählen erst nach dessen Ende. Die Einzelfälle können voneinander abhängen. ",
        "Die Mittelwerte sind weder eine Depotrendite noch ein Nachweis für künftige Gewinne.\n\n",
        "| Vorschlag | Volumen | Fälle | Davon positiv | Ø Vorteil |\n|---|---|---:|---:|---:|\n"
    ));
    for (&(art, hoch), gruppe) in &gruppen {
        let lage = if hoch { "über Median" } else { "bis Median" };
        let _ = writeln!(
            text,
            "| {art} | {lage} | {} | {} | {} |",
            gruppe.faelle,
            gruppe.positiv,
            prozent(gruppe.mittel())
        );
    }
    if let (Some(tief), Some(hoch)) = (gruppen.get(&("Kauf", false)), gruppen.get(&("Kauf", true)))
    {
        let n = tief.faelle.saturating_add(hoch.faelle);
        let alle = tief
            .summe
            .checked_add(hoch.summe)
            .and_then(|s| mittel(s, n));
        let nur_hoch = mittel(hoch.summe, n);
        let differenz = tief.summe.checked_neg().and_then(|s| mittel(s, n));
        let _ = writeln!(
            text,
            "\nGegenprobe über dieselben {n} Kaufideen, gleich gewichtet. Alle Ideen ergaben im Mittel {}. Bei Verzicht bis einschließlich Median ergäben sich {}. Der Unterschied beträgt {} je Idee, direkt aus den Einzelfällen berechnet. Ausgelassene Ideen bleiben mit 0 % im Mittel. Diese Rechnung ändert keine Order.\n",
            prozent(alle),
            prozent(nur_hoch),
            prozent(differenz)
        );
    } else {
        text.push_str("\nFür die Gegenprobe der Käufe fehlen abgeschlossene Fälle auf einer oder beiden Seiten des Medians.\n");
    }
}
