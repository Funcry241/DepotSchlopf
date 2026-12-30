//! Vorschlagsgewichte im Schatten aus auswertbaren Papierentscheidungen.
use crate::kandidatenschatten::fallbuch::kandidaten;

use std::collections::BTreeMap;

use depot_journal::Stand;
use depot_kern::{Datum, Isin};

use crate::schattenkandidaten::{Phase, kaufquellen};

use super::{Auswahl, KaufthesenZeile, Thesenstand};

const MIN_FAELLE: u64 = 30;
const NEUTRALE_FAELLE: u64 = 30;

#[derive(Debug, PartialEq, Eq)]
pub struct Quellengewicht {
    pub quelle: String,
    pub faelle: u64,
    pub treffer: u64,
    pub gewicht_bp: Option<u64>,
}

fn gewicht(treffer: u64, faelle: u64) -> Option<u64> {
    if faelle < MIN_FAELLE || treffer > faelle {
        return None;
    }
    let vorher = NEUTRALE_FAELLE.checked_div(2)?;
    treffer
        .checked_add(vorher)?
        .checked_mul(10_000)?
        .checked_div(faelle.checked_add(NEUTRALE_FAELLE)?)
}

/// Ein nicht überlappendes Fünf-Tage-Fenster je Wert. Der Vergleich bleibt im Analysebericht.
pub fn gewichte(stand: &Stand, zeilen: &[KaufthesenZeile]) -> Vec<Quellengewicht> {
    let quellen = kaufquellen(stand);
    if quellen.is_empty() {
        return Vec::new();
    }
    let mut auswertung: Vec<_> = zeilen.iter().collect();
    auswertung.sort_by_key(|z| (z.kandidat.tag, z.kandidat.lauf, z.kandidat.topf));
    let auswahl: BTreeMap<_, _> = kandidaten(stand)
        .into_iter()
        .filter(|k| k.phase == Phase::Gemeinsam)
        .filter_map(|k| Some(((k.tag, k.lauf?, k.topf, k.isin.clone()), k)))
        .collect();
    let mut je_quelle = BTreeMap::<String, (u64, u64)>::new();
    let mut letzter_zieltag = BTreeMap::<&Isin, Datum>::new();
    for z in auswertung {
        let k = &z.kandidat;
        let Some(lauf) = k.lauf else { continue };
        let kennung = (k.tag, lauf, k.topf, k.isin.clone());
        let Some(quelle) = quellen.get(&kennung) else {
            continue;
        };
        let Thesenstand::Bewertet {
            bis,
            netto_gegen_nichtkauf_bp,
            ..
        } = z.kurz
        else {
            continue;
        };
        if auswahl.get(&kennung).is_some_and(|gemeinsam| {
            k.limit != gemeinsam.limit
                || k.stueck != gemeinsam.stueck
                || k.bereit_ab
                    .and_then(|zeit| depot_kern::liste::papierorder_schluss(&k.isin, zeit))
                    != gemeinsam
                        .bereit_ab
                        .and_then(|zeit| depot_kern::liste::papierorder_schluss(&k.isin, zeit))
        }) {
            continue;
        }
        let treffer = match (z.auswahl, netto_gegen_nichtkauf_bp.cmp(&0)) {
            (Auswahl::Unbelegt, _) | (_, std::cmp::Ordering::Equal) => continue,
            (Auswahl::GemeinsamerKaufkandidat, std::cmp::Ordering::Greater)
            | (Auswahl::NichtUebernommen, std::cmp::Ordering::Less) => true,
            _ => false,
        };
        if letzter_zieltag
            .get(&k.isin)
            .is_some_and(|tag| *tag >= k.tag)
        {
            continue;
        }
        letzter_zieltag.insert(&k.isin, bis);
        let (faelle, trefferzahl) = je_quelle.entry(quelle.clone()).or_default();
        *faelle = faelle.saturating_add(1);
        *trefferzahl = trefferzahl.saturating_add(u64::from(treffer));
    }
    je_quelle
        .into_iter()
        .map(|(quelle, (faelle, treffer))| Quellengewicht {
            quelle,
            faelle,
            treffer,
            gewicht_bp: gewicht(treffer, faelle),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kleine_stichproben_bleiben_offen_und_gewichte_schrumpfen_zur_mitte() {
        assert_eq!(gewicht(29, 29), None);
        assert_eq!(gewicht(15, 30), Some(5_000));
        assert_eq!(gewicht(30, 30), Some(7_500));
        assert_eq!(gewicht(0, 30), Some(2_500));
    }
}
