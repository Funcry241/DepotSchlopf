//! Ein Vergleich je Wert und Horizont. Nur vor dem Stichtag aufgelöste
//! Papierfälle dürfen die Chance für einen anderen Wert verändern.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_kern::{Datum, Isin};
use depot_lage::ereignisfolge::langfrist::Bilanz;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Regel {
    pub risiko: &'static str,
    pub plan: &'static str,
    pub dann: &'static str,
}

#[derive(Debug)]
pub(super) struct Fall<'a> {
    pub isin: &'a Isin,
    pub start: Datum,
    pub ziel: Datum,
    pub monate: u8,
    pub nr: usize,
    pub regel: Option<Regel>,
    pub besser: Option<bool>,
}

pub(super) fn faelle(b: &Bilanz) -> Vec<Fall<'_>> {
    let mut alle = BTreeMap::new();
    for t in b.laeufe.iter().flat_map(|l| &l.thesen) {
        let s = &t.szenario;
        let regel = Regel {
            risiko: s.risiko,
            plan: s.plan,
            dann: s.dann,
        };
        for f in &t.fristen {
            let besser = f.ergebnis.as_ref().ok().map(|m| m.besser);
            let eintrag = alle.entry((t.start, &s.isin, f.monate)).or_insert(Fall {
                isin: &s.isin,
                start: t.start,
                ziel: f.ziel,
                monate: f.monate,
                nr: t.nr,
                regel: Some(regel),
                besser,
            });
            eintrag.nr = eintrag.nr.min(t.nr);
            if eintrag.regel != Some(regel) || eintrag.ziel != f.ziel {
                eintrag.regel = None;
            }
            if eintrag.besser != besser {
                eintrag.besser = None;
            }
        }
    }
    alle.into_values().rev().collect()
}

#[derive(Debug, Default)]
struct Gruppe<'a> {
    // Die jüngste passende Beobachtung je Wert zählt einmal.
    werte: BTreeMap<&'a Isin, (Datum, usize, bool)>,
}

impl Gruppe<'_> {
    fn chance(&self) -> u64 {
        // Je ein gedachter Erfolg und Misserfolg dämpfen kleine Stichproben.
        let ja = self.werte.values().filter(|v| v.2).count();
        let n = u64::try_from(self.werte.len()).unwrap_or(u64::MAX);
        u64::try_from(ja)
            .unwrap_or_default()
            .saturating_add(1)
            .saturating_mul(100)
            .saturating_add(n / 2)
            .saturating_add(1)
            .checked_div(n.saturating_add(2))
            .unwrap_or(50)
    }

    fn ausreichend(&self) -> bool {
        self.werte.len() >= 3
            && self
                .werte
                .values()
                .map(|v| v.0)
                .collect::<BTreeSet<_>>()
                .len()
                >= 2
    }

    fn belege(&self) -> String {
        let mut text = String::new();
        for (isin, (tag, nr, ja)) in &self.werte {
            let ausgang = if *ja { "besser" } else { "nicht besser" };
            let _ = writeln!(text, "{isin} · {tag} · Buchung {nr} · {ausgang}");
        }
        text
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Tipp {
    pub chance: u64,
    pub basis: u64,
    pub grund: String,
}

pub(super) fn lernen(neu: &Fall<'_>, alle: &[Fall<'_>], tag: Datum) -> Option<Tipp> {
    let regel = neu.regel?;
    if neu.start <= tag || neu.besser.is_some() || regel.risiko == "Sonstiges" {
        return None;
    }
    let mut basis = Gruppe::default();
    let mut risiko = Gruppe::default();
    let mut genau = Gruppe::default();
    for alt in alle {
        if alt.isin == neu.isin || alt.monate != neu.monate || alt.ziel >= tag {
            continue;
        }
        let (Some(art), Some(ja)) = (alt.regel, alt.besser) else {
            continue;
        };
        let fall = (alt.start, alt.nr, ja);
        basis.werte.entry(alt.isin).or_insert(fall);
        if art.risiko == regel.risiko {
            risiko.werte.entry(alt.isin).or_insert(fall);
            if art == regel {
                genau.werte.entry(alt.isin).or_insert(fall);
            }
        }
    }
    let (gruppe, name) = if genau.ausreichend() {
        (
            &genau,
            format!(
                "{} · {} · bei Widerlegung {}",
                regel.risiko, regel.plan, regel.dann
            ),
        )
    } else if risiko.ausreichend() {
        (
            &risiko,
            format!("{} · Pläne nicht eingegrenzt", regel.risiko),
        )
    } else {
        return None;
    };
    let chance = gruppe.chance();
    let basiswert = basis.chance();
    let grund = format!(
        "Zwei Muster geprüft · {} mit gleichem Risiko · davon {} mit gleichem Plan und Gegenplan.\nGewählte Regel · {name}\n{}Vergleich über alle Risiken\n{}",
        risiko.werte.len(),
        genau.werte.len(),
        gruppe.belege(),
        basis.belege()
    );
    Some(Tipp {
        chance,
        basis: basiswert,
        grund,
    })
}

pub(super) fn fehler(chance: u64, besser: bool) -> u64 {
    chance
        .abs_diff(if besser { 100 } else { 0 })
        .saturating_pow(2)
}

pub(super) fn stand(alle: &[Fall<'_>], tag: Datum) -> String {
    let mut gruppen = BTreeMap::new();
    let mut unklar = 0_usize;
    for f in alle {
        let Some(regel) = f.regel else {
            unklar = unklar.saturating_add(1);
            continue;
        };
        let (gruppe, offen) = gruppen
            .entry((regel.risiko, f.monate))
            .or_insert_with(|| (Gruppe::default(), 0_usize));
        if let Some(ja) = f.besser.filter(|_| f.ziel < tag) {
            gruppe.werte.entry(f.isin).or_insert((f.start, f.nr, ja));
        } else {
            *offen = offen.saturating_add(1);
        }
    }
    let mut text = format!("Lernbestand · {unklar} uneindeutige Fälle ausgeschlossen\n");
    for ((risiko, monate), (gruppe, offen)) in gruppen {
        let ja = gruppe.werte.values().filter(|v| v.2).count();
        let _ = writeln!(
            text,
            "{risiko} · {monate} Monate · {ja} von {} Werten über EUNL · {offen} Fälle noch nicht nutzbar",
            gruppe.werte.len()
        );
    }
    text
}
