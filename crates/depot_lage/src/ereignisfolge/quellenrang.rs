//! S1: Reihenfolge innerhalb der bereits begrenzten Belegauswahl.
//! Gemeinsame Basis je Ereignisart und Horizont, unabhängig vom Kauf.
use super::{BTreeMap, Ereignisart, Quellenstand, Stand, Wert, Zeitpunkt, gewicht, tabelle};
use std::cmp::Reverse;
use std::collections::BTreeSet;

#[derive(Default)]
struct Mittel {
    masse: u128,
    summe: u128,
}
impl Mittel {
    fn addiere(&mut self, z: u64, gewicht: u128) -> Option<()> {
        let summe = self
            .summe
            .checked_add(u128::from(z).checked_mul(gewicht)?)?;
        self.masse = self.masse.checked_add(gewicht)?;
        self.summe = summe;
        Some(())
    }
    fn relativ(&self, art: &Self) -> Option<u128> {
        let prior = 30_000_000_u128;
        let mittel = art.summe.checked_div(art.masse)?;
        self.summe
            .checked_add(prior.checked_mul(mittel)?)?
            .checked_mul(1_000_000)?
            .checked_div(self.masse.checked_add(prior)?)?
            .checked_div(mittel)
    }
}

#[derive(Debug, Default)]
pub struct Rang(BTreeMap<(String, Ereignisart), u128>);

impl Rang {
    /// Nur aus dem zum Entscheidungszeitpunkt verfügbaren Stand aufrufen.
    pub fn am(stand: &Stand, werte: &[Wert], jetzt: Zeitpunkt) -> Option<Self> {
        Self::aus_bericht(&tabelle(stand, werte, jetzt), jetzt)
    }

    pub fn hundertstel(&self, quelle: &str, art: Ereignisart) -> Option<u64> {
        let summe = self.0.get(&(quelle.to_owned(), art))?;
        u64::try_from(summe.checked_add(15_000)?.checked_div(30_000)?).ok()
    }

    pub fn aus_bericht(bericht: &super::Bericht, jetzt: Zeitpunkt) -> Option<Self> {
        let bis = jetzt.frankfurt_tag()?;
        let von = bericht
            .zeilen
            .iter()
            .filter_map(|z| z.anker.frankfurt_tag())
            .min()
            .unwrap_or(bis);
        let kalender = gewicht::kalender(bis, von);
        let mut arten = BTreeMap::<_, Mittel>::new();
        let mut quellen = BTreeMap::<_, Mittel>::new();
        for z in &bericht.zeilen {
            if z.abruf > jetzt || z.anker > jetzt {
                continue;
            }
            let Some(anteil) = z.anker.frankfurt_tag().and_then(|d| kalender.get(&d)) else {
                continue;
            };
            for f in &z.folgen {
                let h = f.handelstage;
                if !matches!(h, 1 | 5 | 20) || f.wert.bis >= bis || f.eunl.bis >= bis {
                    continue;
                }
                let Some((_, Some(wert))) = Quellenstand::neu(z, h).zaehle(z, f) else {
                    continue;
                };
                arten
                    .entry((z.art, h))
                    .or_default()
                    .addiere(wert, *anteil)?;
                quellen
                    .entry((z.quelle.clone(), z.art, h))
                    .or_default()
                    .addiere(wert, *anteil)?;
            }
        }
        let mut punkte = BTreeMap::<_, u128>::new();
        for ((quelle, art, h), m) in quellen {
            let relativ = m.relativ(arten.get(&(art, h))?).unwrap_or(1_000_000);
            let summe = punkte.entry((quelle, art)).or_insert(3_000_000);
            *summe = summe.checked_sub(1_000_000)?.checked_add(relativ)?;
        }
        Some(Self(punkte))
    }

    /// Stabile Permutation, fehlende Horizonte bleiben neutral.
    pub fn ordne(&self, belege: &mut [(String, Ereignisart, usize)]) {
        belege.sort_by_cached_key(|(quelle, art, _)| {
            Reverse(
                self.0
                    .get(&(quelle.clone(), *art))
                    .copied()
                    .unwrap_or(3_000_000),
            )
        });
    }
}

/// Lineare Relevanz |z| in Millionsteln wie bei der Rangbildung, Abschläge 1/log2(i+1), Ergebnis in Millionsteln.
/// Keine Auswertung bei unterschiedlichen Belegmengen oder fehlender Relevanz.
pub fn ndcg3(rang: &[usize], relevanz: &BTreeMap<usize, u64>) -> Option<u32> {
    if rang.len() != relevanz.len() || rang.iter().collect::<BTreeSet<_>>().len() != rang.len() {
        return None;
    }
    let mut werte = rang
        .iter()
        .map(|nr| relevanz.get(nr).copied())
        .collect::<Option<Vec<_>>>()?;
    let dcg = |liste: &[u64]| {
        liste
            .iter()
            .zip([1_000_000_u128, 630_930, 500_000])
            .try_fold(0_u128, |summe, (wert, faktor)| {
                summe.checked_add(u128::from(*wert).checked_mul(faktor)?)
            })
    };
    let ist = dcg(&werte)?;
    werte.sort_unstable_by(|a, b| b.cmp(a));
    u32::try_from(ist.checked_mul(1_000_000)?.checked_div(dcg(&werte)?)?).ok()
}

/// Vor der Auflösung festgelegte Reihenfolgen derselben frei sortierbaren
/// Ereignisse. Weder der Nachrichteninhalt noch spätere Gewichte sind nötig.
#[derive(Debug)]
pub struct Rangpaar {
    stand: Zeitpunkt,
    alt: Vec<usize>,
    neu: Vec<usize>,
}

impl Rangpaar {
    /// Nur die bereits begrenzte Auswahl verwenden. Pflichtbelege bleiben außen vor.
    pub fn festhalten(
        rang: &Rang,
        stand: Zeitpunkt,
        mut auswahl: Vec<(String, Ereignisart, usize)>,
    ) -> Option<Self> {
        let alt: Vec<_> = auswahl.iter().map(|b| b.2).collect();
        if alt.is_empty() || alt.iter().collect::<BTreeSet<_>>().len() != alt.len() {
            return None;
        }
        rang.ordne(&mut auswahl);
        Some(Self {
            stand,
            alt,
            neu: auswahl.into_iter().map(|b| b.2).collect(),
        })
    }

    /// Der normierte Überschuss z (vorzeichenbehaftet, Millionstel) jeder Kennung muss später und spätestens zum
    /// Auswertungszeitpunkt bekannt geworden sein. Keine Teilauswertung.
    pub fn auswerten(
        &self,
        jetzt: Zeitpunkt,
        belege: &BTreeMap<usize, (Zeitpunkt, i64)>,
    ) -> Option<(u32, u32, u32)> {
        let mut relevanz = BTreeMap::new();
        for (&nr, &(bekannt, wert)) in belege {
            if bekannt <= self.stand || bekannt > jetzt {
                return None;
            }
            // Die Ausschlagstärke |z| misst keine Handelsrendite. Der Nettovergleich bleibt separat.
            relevanz.insert(nr, wert.unsigned_abs());
        }
        Some((
            u32::try_from(relevanz.len()).ok()?,
            ndcg3(&self.alt, &relevanz)?,
            ndcg3(&self.neu, &relevanz)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prior_und_stabile_reihenfolge() -> Result<(), String> {
        let mut art = Mittel::default();
        art.addiere(100, 1_000_000).ok_or("Art")?;
        let mut quelle = Mittel::default();
        quelle.addiere(200, 30_000_000).ok_or("Quelle")?;
        assert_eq!(quelle.relativ(&art), Some(1_500_000));
        let a = Ereignisart::Meldung;
        let rang = Rang(BTreeMap::from([(("B".into(), a), 3_500_000)]));
        let mut liste = [("A".into(), a, 1), ("B".into(), a, 2), ("C".into(), a, 3)];
        assert_eq!(rang.hundertstel("B", a), Some(117));
        assert_eq!(rang.hundertstel("A", a), None);
        rang.ordne(&mut liste);
        assert_eq!(liste.map(|x| x.2), [2, 1, 3]);
        Ok(())
    }
    #[test]
    fn gleicher_belegbestand() {
        let r = BTreeMap::from([(1, 4), (2, 0), (3, 0), (4, 0)]);
        assert_eq!(ndcg3(&[1, 2, 3, 4], &r), Some(1_000_000));
        assert_eq!(ndcg3(&[2, 1, 3, 4], &r), Some(630_930));
        assert_eq!(ndcg3(&[2, 3, 4, 1], &r), Some(0));
        assert_eq!(ndcg3(&[1, 1, 3, 4], &r), None);
    }

    #[test]
    fn ndcg3_vergleicht_drei_plaetze_mit_dem_ideal_aller_vier_belege() {
        let r = BTreeMap::from([(1, 1), (2, 2), (3, 3), (4, 4)]);
        // Rang vier zählt nur im Ideal mit, wenn er dort unter die ersten drei rückt.
        // 3_761_860 / 6_892_790 in Millionsteln, abgerundet.
        assert_eq!(ndcg3(&[1, 2, 3, 4], &r), Some(545_767));
        assert_eq!(ndcg3(&[4, 3, 2, 1], &r), Some(1_000_000));
    }

    #[test]
    fn nur_vollstaendige_spaetere_aufloesungen() -> Result<(), String> {
        let art = Ereignisart::Meldung;
        let mut rang = Rang(BTreeMap::from([(("B".into(), art), 3_500_000)]));
        let stand = Zeitpunkt::lies("2026-03-02T10:00:00Z").ok_or("Start")?;
        let bis = Zeitpunkt::lies("2026-03-03T19:00:00Z").ok_or("Ziel")?;
        let liste = vec![
            ("A".into(), art, 1),
            ("B".into(), art, 2),
            ("C".into(), art, 3),
            ("D".into(), art, 4),
        ];
        let paar = Rangpaar::festhalten(&rang, stand, liste).ok_or("Rang")?;
        rang.0.clear();
        let mut werte =
            BTreeMap::from([(1, (bis, 0)), (2, (bis, -9)), (3, (bis, 0)), (4, (bis, 0))]);
        assert_eq!(paar.auswerten(stand, &werte), None);
        assert_eq!(paar.auswerten(bis, &werte), Some((4, 630_930, 1_000_000)));
        werte.insert(2, (bis, 9));
        assert_eq!(paar.auswerten(bis, &werte), Some((4, 630_930, 1_000_000)));
        werte.insert(2, (bis, 0));
        assert_eq!(paar.auswerten(bis, &werte), None);
        werte.insert(2, (bis, i64::MIN));
        assert_eq!(paar.auswerten(bis, &werte), Some((4, 630_930, 1_000_000)));
        werte.insert(1, (stand, 0));
        assert_eq!(paar.auswerten(bis, &werte), None);
        werte.remove(&1);
        assert_eq!(paar.auswerten(bis, &werte), None);
        assert!(
            Rangpaar::festhalten(
                &rang,
                stand,
                vec![("A".into(), art, 1), ("B".into(), art, 1)]
            )
            .is_none()
        );
        Ok(())
    }
}
