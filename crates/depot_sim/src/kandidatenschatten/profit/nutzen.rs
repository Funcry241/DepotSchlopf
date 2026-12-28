//! Nur Vergleiche innerhalb desselben Fensters und desselben Budgets.
use super::*;
use crate::schattenkandidaten::Beratungslauf;
use depot_journal::{KiZweck, ki_einstellungen::KiKontobereich};

const PAARE: [(&str, &str); 9] = [
    ("Dachs", "EUNL"),
    ("Maus", "EUNL"),
    ("Gemeinsam", "EUNL"),
    ("Mit Qwen", "Gemeinsam"),
    ("Neuro rückblickend", "Grundrang rückblickend"),
    ("Dachs mit Gemini", "EUNL"),
    ("Dachs ohne Gemini", "EUNL"),
    ("Maus mit Gemini", "EUNL"),
    ("Maus ohne Gemini", "EUNL"),
];

#[derive(Default)]
pub(super) struct Bilanz(BTreeMap<(i64, &'static str), Vec<i64>>);

fn genutzt(stand: &Stand, lauf: &Beratungslauf, id: TopfId, urteile: &Urteile) -> Option<bool> {
    let ki = stand.ki();
    let mut fragen = lauf.buchungen.clone().filter(|&nr| {
        ki.buchungen()
            .get(nr)
            .is_some_and(|b| b.berater == id.berater() && b.datum == lauf.tag)
            && ki.buchungsbereich(nr) == Some(KiKontobereich::Papier)
            && ki.buchungsbeleg(nr) == Some((KiZweck::Erstmeinung, true))
    });
    let nr = fragen.next()?;
    if fragen.next().is_some() {
        return None;
    }
    urteile.sortierung.get(&nr).copied()
}

impl Bilanz {
    pub(super) fn merke(
        &mut self,
        stand: &Stand,
        lauf: &Beratungslauf,
        urteile: &Urteile,
        euro: i64,
        werte: &Ergebnisse,
    ) {
        self.filtervergleich(euro, werte);
        let Some(etf) = werte.get("EUNL").filter(|v| v.anzahl > 0) else {
            return;
        };
        for (name, solo) in [
            ("Dachs", Some(TopfId::A)),
            ("Maus", Some(TopfId::B)),
            ("Gemeinsam", None),
        ] {
            let Some(delta) = werte.get(name).and_then(|v| v.netto.checked_sub(etf.netto)) else {
                continue;
            };
            self.0.entry((euro, name)).or_default().push(delta);
            if let Some(id) = solo
                && let Some(mit) = genutzt(stand, lauf, id, urteile)
            {
                let gruppe = match (id, mit) {
                    (TopfId::A, true) => "Dachs mit Gemini",
                    (TopfId::A, false) => "Dachs ohne Gemini",
                    (TopfId::B, true) => "Maus mit Gemini",
                    (TopfId::B, false) => "Maus ohne Gemini",
                };
                self.0.entry((euro, gruppe)).or_default().push(delta);
            }
        }
    }

    fn filtervergleich(&mut self, euro: i64, werte: &Ergebnisse) {
        for (name, basis) in PAARE.into_iter().filter(|(_, basis)| *basis != "EUNL") {
            if let Some(delta) = werte
                .get(name)
                .zip(werte.get(basis))
                .and_then(|(a, b)| a.netto.checked_sub(b.netto))
            {
                self.0.entry((euro, name)).or_default().push(delta);
            }
        }
    }

    pub(super) fn bericht(&self, text: &mut String) {
        text.push_str("\n### KI-Vergleich nach gebuchten Beratungskosten\n\nMittlerer Vorsprung pro 20-Tage-Fenster nach Handelskosten. Für Vergleiche mit EUNL muss der ETF im Modell gekauft worden sein. Die übrigen Paare werden direkt miteinander verglichen. Die Einzelprofile tragen die Kosten ihrer eigenen Erstmeinung, das gemeinsame Profil zusätzlich Zweitmeinungen und Abstimmung. Qwen zählt nur bei rechtzeitigem Urteil. Neuro ist eine Rückschau. Die Gemini-Gruppen verwenden nur eindeutig belegte Erstfragen mit Schlagzeilen. Die Zuordnung folgt dem gespeicherten Fragetext. Sie belegen keinen isolierten Effekt der Sortierung. Externe Gemini-Kosten und Strom bleiben offen. Überlappende Fenster nicht addieren.\n\n| EUR | Profil | Vergleich | Paare | Ø Differenz in Cent | Davon positiv |\n|---:|---|---|---:|---:|---:|\n");
        for euro in [1000, 10000] {
            for (name, basis) in PAARE {
                let reihe = self
                    .0
                    .get(&(euro, name))
                    .map_or(&[] as &[i64], Vec::as_slice);
                let _ = writeln!(
                    text,
                    "| {euro} | {name} | {basis} | {} | {} | {} |",
                    reihe.len(),
                    vorzeichen(super::super::entscheidungen::mittel(reihe)),
                    reihe.iter().filter(|v| **v > 0).count()
                );
            }
        }
    }
}
