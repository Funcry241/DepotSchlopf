//! Messbare Kriterien für die Papierhandelsreife.

use std::collections::{BTreeMap, BTreeSet};

use depot_journal::Stand;
use depot_kern::liste::{VERGLEICH_ISIN, Wert, boerse_von, handelstag};
use depot_kern::{Boerse, Cent, Datum, Grenzen, Isin, Kurs, Kurse, Topf, TopfId, Zeitpunkt};

use crate::handelsergebnis::verkaeufe;
use crate::handelsvergleich::{Handelsvergleich, ist_quellen_schlusskurs};
use crate::kernanlage::ist_kernposition;
use crate::vergleich::{ki_kosten, rendite_bp};

#[derive(Clone, Debug, Default)]
pub struct Reife {
    pub handelstage: usize,
    pub trades: usize,
    pub offene_positionen: usize,
    pub kernanlage: bool,
    pub netto_bp: Option<(i64, i64)>,
    pub netto_tag: Option<Datum>,
    pub letzter_vergleichstag: Option<Datum>,
    pub rueckgang_bp: Option<(i64, i64)>,
    pub luecken: Vec<(Datum, String)>,
    pub ausgelassen: Vec<(Datum, String)>,
}

impl Reife {
    pub fn genug_tage(&self) -> bool {
        self.handelstage >= 40
    }
    pub fn genug_trades(&self) -> bool {
        self.trades >= 30
    }
    pub fn netto_erfuellt(&self) -> Option<bool> {
        self.netto_bp
            .filter(|_| self.netto_tag.is_some() && self.netto_tag == self.letzter_vergleichstag)
            .map(|(depot, korb)| depot > korb)
    }
    pub fn rueckgang_erfuellt(&self) -> Option<bool> {
        self.rueckgang_bp
            .filter(|_| self.luecken.is_empty())
            .map(|(depot, korb)| depot <= korb)
    }
}

type Schlusskurse<'a> = BTreeMap<Datum, BTreeMap<&'a Isin, &'a Kurs>>;

fn kostenpaar(dachs: Option<Cent>, maus: Option<Cent>, tag: Datum) -> Result<(Cent, Cent), String> {
    let fehlend = |name| format!("KI-Kosten {name} am {tag} nicht belegbar");
    Ok((
        dachs.ok_or_else(|| fehlend("Dachs"))?,
        maus.ok_or_else(|| fehlend("Maus"))?,
    ))
}

fn papier_rendite(
    stand: &Stand,
    toepfe: &BTreeMap<TopfId, Topf>,
    kurse: &Schlusskurse<'_>,
    tag: Datum,
) -> Result<i64, String> {
    let ende = Zeitpunkt::frankfurt(tag, 23, 59, 59)
        .ok_or_else(|| format!("Bewertungszeit am {tag} nicht verfügbar"))?;
    let eintraege = kurse
        .get(&tag)
        .into_iter()
        .flat_map(|tagesschluss| tagesschluss.iter())
        .map(|(isin, kurs)| ((*isin).clone(), (*kurs).clone()))
        .collect();
    let kurse = Kurse::neu(ende, eintraege).map_err(|e| format!("Schlusskurse am {tag}: {e:?}"))?;

    let wert = |topf: TopfId, name: &str| {
        let topf = toepfe
            .get(&topf)
            .ok_or_else(|| format!("Topf {name} fehlt am {tag}"))?;
        if let Some(isin) = topf.positionen().keys().find(|i| kurse.kurs(i).is_none()) {
            return Err(format!("Depotkurs {isin} fehlt am {tag}"));
        }
        topf.wert(&kurse)
            .ok_or_else(|| format!("Topf {name} am {tag} nicht bewertbar"))
    };
    let start = stand
        .startgeld_je_topf(TopfId::A)
        .zip(stand.startgeld_je_topf(TopfId::B))
        .and_then(|(a, b)| a.checked_add(b))
        .ok_or_else(|| "Startgeld der Töpfe nicht belegt".to_owned())?;
    let kosten = |topf: TopfId| ki_kosten(stand.ki().buchungen(), topf.berater(), tag);
    let (dachs, maus) = kostenpaar(kosten(TopfId::A), kosten(TopfId::B), tag)?;
    wert(TopfId::A, "Dachs")?
        .checked_add(wert(TopfId::B, "Maus")?)
        .and_then(|brutto| brutto.checked_sub(dachs))
        .and_then(|brutto| brutto.checked_sub(maus))
        .and_then(|netto| rendite_bp(start, netto))
        .ok_or_else(|| format!("Papierdepot am {tag} nicht bewertbar"))
}

fn rueckgang(mut reihe: impl Iterator<Item = i64>) -> Option<i64> {
    let (_, groesster) = reihe.try_fold((10_000_i64, 0_i64), |(hoch, groesster), bp| {
        let wert = 10_000_i64.checked_add(bp)?;
        let hoch = hoch.max(wert);
        let weg = Cent(hoch.checked_sub(wert)?).in_bp_von(Cent(hoch))?;
        Some((hoch, groesster.max(weg)))
    })?;
    Some(groesster)
}

pub fn ermittle(stand: &Stand, werte: &[Wert], grenzen: &Grenzen) -> Reife {
    let mut reife = Reife {
        trades: verkaeufe(stand)
            .iter()
            .filter(|v| v.netto.is_some())
            .count(),
        ..Reife::default()
    };
    for topf in stand.toepfe().values() {
        for isin in topf.positionen().keys() {
            if ist_kernposition(stand, topf, isin) {
                reife.kernanlage = true;
            } else {
                reife.offene_positionen = reife.offene_positionen.saturating_add(1);
            }
        }
    }

    let korbboersen: BTreeSet<_> = VERGLEICH_ISIN
        .iter()
        .filter_map(|i| Isin::neu(i).ok())
        .filter_map(|i| boerse_von(&i))
        .collect();
    let mut tage = Vec::new();
    for (tag, toepfe) in stand
        .tagesschluesse()
        .iter()
        .filter(|(tag, _)| handelstag(*tag))
    {
        reife.handelstage = reife.handelstage.saturating_add(1);
        let depotboersen = toepfe.values().flat_map(|topf| {
            topf.positionen().keys().filter_map(|isin| {
                werte
                    .iter()
                    .find(|wert| &wert.isin == isin)
                    .map(|wert| wert.boerse)
            })
        });
        let geschlossen: BTreeSet<Boerse> = korbboersen
            .iter()
            .copied()
            .chain(depotboersen)
            .filter(|boerse| !boerse.handelstag(*tag))
            .collect();
        if geschlossen.is_empty() {
            tage.push((*tag, toepfe));
        } else {
            let namen: Vec<_> = geschlossen.into_iter().map(Boerse::name).collect();
            reife
                .ausgelassen
                .push((*tag, format!("{} geschlossen", namen.join(", "))));
        }
    }

    let Some(&(start, _)) = tage.first() else {
        return reife;
    };
    reife.letzter_vergleichstag = tage.last().map(|(tag, _)| *tag);
    let korb = Handelsvergleich::mit_schlusskursen(stand);
    let mut kurse = Schlusskurse::new();
    for beleg in stand.kurse().iter().filter(|b| ist_quellen_schlusskurs(b)) {
        kurse
            .entry(beleg.kurs().handelstag())
            .or_default()
            .insert(beleg.isin(), beleg.kurs());
    }
    let mut paare = Vec::new();
    let mut startgrund = None;
    for (tag, toepfe) in tage {
        let paar = startgrund.as_ref().map_or_else(
            || {
                let depot = papier_rendite(stand, toepfe, &kurse, tag)?;
                let korb = korb
                    .rendite_mit_grund(start, tag, grenzen)
                    .map_err(|e| e.to_string())?;
                Ok((depot, korb))
            },
            |grund| Err(format!("Vergleichsstart am {start} fehlt: {grund}")),
        );
        match paar {
            Ok(paar) => {
                paare.push(paar);
                reife.netto_bp = Some(paar);
                reife.netto_tag = Some(tag);
            }
            Err(grund) => {
                if tag == start {
                    startgrund = Some(grund.clone());
                }
                reife.luecken.push((tag, grund));
            }
        }
    }
    if !paare.is_empty() {
        reife.rueckgang_bp =
            rueckgang(paare.iter().map(|(p, _)| *p)).zip(rueckgang(paare.iter().map(|(_, k)| *k)));
    }
    reife
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reifegrenzen_und_fehlende_belege() {
        let tag = Datum::neu(2026, 11, 20);
        let reife = Reife {
            handelstage: 39,
            trades: 29,
            netto_bp: Some((50, 50)),
            netto_tag: tag,
            letzter_vergleichstag: tag,
            rueckgang_bp: None,
            ..Reife::default()
        };
        assert!(!reife.genug_tage() && !reife.genug_trades());
        assert_eq!(reife.netto_erfuellt(), Some(false));
        assert_eq!(reife.rueckgang_erfuellt(), None);
        let reife = Reife {
            handelstage: 40,
            trades: 30,
            netto_bp: Some((51, 50)),
            netto_tag: tag,
            letzter_vergleichstag: tag,
            rueckgang_bp: Some((100, 100)),
            ..Reife::default()
        };
        assert!(reife.genug_tage() && reife.genug_trades());
        assert_eq!(reife.netto_erfuellt(), Some(true));
        assert_eq!(reife.rueckgang_erfuellt(), Some(true));
        assert_eq!(rueckgang([100, -1, 100, -1_000].into_iter()), Some(1_089));
    }

    #[test]
    fn fehlender_ki_kostenbeleg_hat_einen_grund() -> Result<(), String> {
        let tag = Datum::neu(2026, 11, 20).ok_or("Datum")?;
        assert_eq!(
            kostenpaar(Some(Cent(50)), None, tag),
            Err(format!("KI-Kosten Maus am {tag} nicht belegbar"))
        );
        assert_eq!(
            kostenpaar(Some(Cent::NULL), Some(Cent::NULL), tag),
            Ok((Cent::NULL, Cent::NULL))
        );
        Ok(())
    }
}
