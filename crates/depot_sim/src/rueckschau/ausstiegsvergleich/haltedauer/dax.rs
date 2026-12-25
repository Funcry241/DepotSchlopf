//! B6.5 mit historischem Auswahlraum. Nur im Analyseexport, nach Abschluss
//! aller bisherigen Rechnungen. Keine Erweiterung der handelbaren Liste.
mod bestand;
mod luecken;
#[cfg(test)]
mod tests;

use super::{
    Datum, Grenzen, Historie, Isin, PLAN_PAPIER, Verlauf, X, Zeitpunkt, auswahl::Bericht,
    handelstage_ab, weg,
};
use bestand::Abschnitt;
use depot_journal::Stand;
use depot_kern::dividenden::Buch;
use std::collections::BTreeSet;
use std::fmt::Write as _;

const START: &str = "2015-01-01";
const GEPRUEFT: &str = "2026-12-25";

fn mitglieder(liste: &[Abschnitt], tag: Datum) -> Option<Vec<Isin>> {
    if tag < Datum::lies(START)? || tag > Datum::lies(GEPRUEFT)? {
        return None;
    }
    let soll = if tag < Datum::lies("2021-09-20")? {
        30
    } else {
        40
    };
    let mut ids = liste
        .iter()
        .filter(|a| a.aktiv(tag))
        .map(|a| a.id.clone())
        .collect::<Vec<_>>();
    ids.sort_unstable();
    (ids.len() == soll && ids.windows(2).all(|paar| paar.first() != paar.last())).then_some(ids)
}

struct Kalender {
    tage: Vec<Datum>,
    liste: Vec<Abschnitt>,
    alle: Vec<Isin>,
    etf: Isin,
    jetzt: Zeitpunkt,
}

impl Kalender {
    fn neu(jetzt: Zeitpunkt) -> Option<Self> {
        let liste = bestand::laden()?;
        let alle = liste
            .iter()
            .map(|a| a.id.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let etf = Isin::neu(PLAN_PAPIER.etf_isin).ok()?;
        let bis = Datum::lies(GEPRUEFT)?.min(jetzt.frankfurt_tag()?);
        // 251 Vorabendschlüsse für 12−1. Auch der letzte noch nicht
        // abgeschlossene Handelstag bleibt vollständig außerhalb der Messung.
        let mut tage = Vec::new();
        for tag in handelstage_ab(X, Datum::lies("2013-12-31")?).take_while(|d| *d <= bis) {
            if X.schluss(tag)? <= jetzt {
                tage.push(tag);
            }
        }
        Some(Self {
            tage,
            liste,
            alle,
            etf,
            jetzt,
        })
    }

    fn rechnung(&self, h: &Historie, buch: Option<&Buch>, text: &mut String) -> Option<()> {
        // Unter 30 grundsätzlich belegten Titeln kann kein einziger
        // vollständiger Rang entstehen. Keine Berechnung aus einem Teilkorb.
        if self
            .alle
            .iter()
            .filter(|id| h.kurse.contains_key(*id) && buch.is_none_or(|b| b.0.contains_key(*id)))
            .count()
            < 30
            || !h.kurse.contains_key(&self.etf)
        {
            text.push_str("Offen · zu wenige belegte Gattungen oder EUNL fehlt. Siehe B6.6.\n");
            return Some(());
        }
        let mut spuren = Bericht::default();
        let mut klein = Bericht::default();
        let mut gross = Bericht::default();
        let mut n30 = 0usize;
        let mut n40 = 0usize;
        let g = Grenzen::standard();
        let start = Datum::lies(START)?;
        for (i, &tag) in self.tage.iter().enumerate().skip(1) {
            let tage = self.tage.get(i.checked_sub(1)?..)?;
            let signale = spuren.signale(h, *tage.first()?, &self.alle, &self.etf, buch);
            if tag < start {
                continue;
            }
            let aktiv = mitglieder(&self.liste, tag)?;
            let (bericht, n) = if aktiv.len() == 30 {
                (&mut klein, &mut n30)
            } else {
                (&mut gross, &mut n40)
            };
            *n = n.checked_add(1)?;
            let Some(fenster) = tage.get(..62) else {
                bericht.offen();
                continue;
            };
            let rang = signale.teilmenge(&self.alle, &aktiv)?;
            if !rang.hat_rang() {
                bericht.tag(tag, &rang, &[], Verlauf::Luecke)?;
                continue;
            }
            // Indexaustritt löst keinen Verkauf aus. Dieselbe ISIN muss
            // über die Frist belegt bleiben, auch über den Austritt hinaus.
            let pfad = |id: &Isin| {
                let r = match buch {
                    Some(b) if id != &self.etf => Some(b.0.get(id)?),
                    _ => None,
                };
                weg(h, id, fenster, self.jetzt, &g, r)
            };
            let wege = aktiv
                .iter()
                .map(|id| pfad(id).unwrap_or(Verlauf::Luecke))
                .collect::<Vec<_>>();
            bericht.tag(
                tag,
                &rang,
                &wege,
                pfad(&self.etf).unwrap_or(Verlauf::Luecke),
            )?;
        }
        for (anzahl, n, bericht) in [(30, n30, klein), (40, n40, gross)] {
            if n == 0 {
                continue;
            }
            let _ = writeln!(text, "\n### {anzahl} Mitglieder · {n} Einstiegstage");
            if bericht.hat_ergebnis() {
                bericht.tabellen(text, anzahl);
            } else {
                text.push_str("Offen · kein vollständiger Vergleich. Siehe B6.6.\n");
            }
        }
        Some(())
    }
}

pub(in crate::rueckschau) fn bericht(
    text: &mut String,
    stand: &Stand,
    mut h: Historie,
    jetzt: Zeitpunkt,
    buch: &Buch,
) {
    text.push_str("\n## B6.5 · Auswahl im historischen DAX ab 2015\n\n");
    let Some(k) = Kalender::neu(jetzt) else {
        text.push_str("DAX-Kalender offen.\n");
        return;
    };
    let Some(&ende) = k
        .tage
        .last()
        .filter(|t| Datum::lies(START).is_some_and(|s| **t >= s))
    else {
        text.push_str("Noch kein Einstiegstag.\n");
        return;
    };
    let _ = writeln!(
        text,
        "Bis {ende} · Wechselkalender geprüft bis {GEPRUEFT}. Reguläre Mitglieder am Kauftag, Signale bis zum Vorabend. Keine technischen Eintagesaufnahmen. Gleiche Fristen, Kosten und Filter wie beim festen Korb. Ohne vollständigen Rang keine Auswahl. Kein Nachrücken und kein Verkauf allein wegen eines Indexaustritts. Alle Abstände in Basispunkten, keine Indexrendite."
    );
    // Zusätzliche historische ISIN ausschließlich in dieser verbrauchten
    // Historie zulassen. Frühere Abschnitte und die Kursliste bleiben gleich.
    for beleg in stand.kurse() {
        if k.alle.binary_search(beleg.isin()).is_ok() {
            h.schluss_an(beleg, jetzt, X);
        }
    }
    for (titel, daten) in [("Nur Kurse", None), ("Mit Bruttodividenden", Some(buch))] {
        let _ = writeln!(text, "\n### {titel}");
        let mut block = String::new();
        if k.rechnung(&h, daten, &mut block).is_some() {
            text.push_str(&block);
        } else {
            text.push_str("Historischer Vergleich offen.\n");
        }
    }
    luecken::schreiben(text, &k, &h, buch, ende);
}
