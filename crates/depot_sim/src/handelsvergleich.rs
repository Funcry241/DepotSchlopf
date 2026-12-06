//! Gebührenbereinigter Vergleich für belegte Haltedauern.

use std::collections::BTreeMap;
use std::fmt;

use crate::papierlauf::START_JE_TOPF;
use depot_journal::kapitalmassnahme::Splitfaktor;
use depot_journal::{KursBeleg, Stand};
use depot_kern::liste::{VERGLEICH_ISIN, boerse_von};
use depot_kern::{Cent, Datum, Grenzen, Herkunft, Isin, Preis, Rundung};

use crate::vergleichsrechnung::{kaufe_gleich, rendite_bp};

#[derive(Debug)]
pub struct Handelsvergleich {
    kurse: BTreeMap<(Datum, Isin), Preis>,
    werte: Vec<Isin>,
    splits: BTreeMap<Isin, BTreeMap<Datum, Option<Splitfaktor>>>,
    splitverdachte: BTreeMap<Isin, Option<Datum>>,
}

#[derive(Clone, Debug)]
pub enum Vergleichsfehler {
    KursFehlt { tag: Datum, isin: Isin },
    NichtBewertbar,
}

impl fmt::Display for Vergleichsfehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KursFehlt { tag, isin } => write!(f, "Korbkurs {isin} fehlt am {tag}"),
            Self::NichtBewertbar => f.write_str("Vergleichskorb nicht bewertbar"),
        }
    }
}

/// Ein Quellenkurs zum tatsächlichen Börsenschluss seiner Sitzung.
pub fn ist_quellen_schlusskurs(beleg: &KursBeleg) -> bool {
    let kurs = beleg.kurs();
    let tag = kurs.handelstag();
    kurs.herkunft() == Herkunft::Quelle
        && boerse_von(beleg.isin()).is_some_and(|boerse| {
            boerse.handelstag(tag) && boerse.schluss(tag) == Some(kurs.zeitpunkt())
        })
}

impl Handelsvergleich {
    pub fn neu(stand: &Stand) -> Self {
        Self::mit_filter(stand, |b| b.kurs().herkunft() == Herkunft::Quelle)
    }

    pub fn mit_schlusskursen(stand: &Stand) -> Self {
        Self::mit_filter(stand, ist_quellen_schlusskurs)
    }

    fn mit_filter(stand: &Stand, passt: impl Fn(&KursBeleg) -> bool) -> Self {
        let werte: Vec<_> = VERGLEICH_ISIN
            .iter()
            .filter_map(|i| Isin::neu(i).ok())
            .collect();
        let kurse = stand
            .kurse()
            .iter()
            .filter(|b| werte.contains(b.isin()) && passt(b))
            .map(|b| ((b.kurs().handelstag(), b.isin().clone()), b.kurs().preis()))
            .collect();
        let mut splits = BTreeMap::<_, BTreeMap<_, _>>::new();
        for beleg in stand.kapitalmassnahmen() {
            let m = &beleg.massnahme;
            let faktor = splits
                .entry(m.isin.clone())
                .or_default()
                .entry(m.wirksam)
                .or_insert(Some(m.faktor));
            if *faktor != Some(m.faktor) {
                *faktor = None;
            }
        }
        let splitverdachte = depot_journal::splitverdacht::aktiv(stand, None)
            .into_iter()
            .map(|(isin, beleg)| (isin, beleg.zeit().frankfurt_tag()))
            .collect();
        Self {
            kurse,
            werte,
            splits,
            splitverdachte,
        }
    }

    fn stueck_am_ausstieg(
        &self,
        isin: &Isin,
        stueck: u64,
        einstieg: Datum,
        ausstieg: Datum,
    ) -> Option<u64> {
        if self
            .splitverdachte
            .get(isin)
            .is_some_and(|tag| tag.is_none_or(|tag| tag <= ausstieg))
        {
            return None;
        }
        self.splits.get(isin).map_or(Some(stueck), |splits| {
            splits
                .range((
                    std::ops::Bound::Excluded(einstieg),
                    std::ops::Bound::Included(ausstieg),
                ))
                .try_fold(stueck, |bestand, (_, faktor)| (*faktor)?.stueck(bestand))
        })
    }

    pub fn rendite(&self, einstieg: Datum, ausstieg: Datum, grenzen: &Grenzen) -> Option<i64> {
        let gebuehren = grenzen.gebuehren();
        self.rendite_mit(einstieg, ausstieg, grenzen, false, |v| gebuehren.fuer(v))
            .ok()
    }

    pub fn rendite_mit_spread(
        &self,
        einstieg: Datum,
        ausstieg: Datum,
        grenzen: &Grenzen,
    ) -> Option<i64> {
        self.rendite_mit_grund(einstieg, ausstieg, grenzen).ok()
    }

    pub fn rendite_mit_grund(
        &self,
        einstieg: Datum,
        ausstieg: Datum,
        grenzen: &Grenzen,
    ) -> Result<i64, Vergleichsfehler> {
        let gebuehren = grenzen.gebuehren();
        self.rendite_mit(einstieg, ausstieg, grenzen, true, |v| gebuehren.fuer(v))
    }

    fn kurs(&self, tag: Datum, isin: &Isin) -> Result<Preis, Vergleichsfehler> {
        self.kurse
            .get(&(tag, isin.clone()))
            .copied()
            .ok_or_else(|| Vergleichsfehler::KursFehlt {
                tag,
                isin: isin.clone(),
            })
    }

    fn rendite_mit(
        &self,
        einstieg: Datum,
        ausstieg: Datum,
        grenzen: &Grenzen,
        spread_beim_ausstieg: bool,
        gebuehren: impl Fn(Cent) -> Option<Cent>,
    ) -> Result<i64, Vergleichsfehler> {
        use Vergleichsfehler::NichtBewertbar;
        if einstieg > ausstieg || self.werte.len() != VERGLEICH_ISIN.len() {
            return Err(NichtBewertbar);
        }
        let kurs_mit_spread = |isin, preis: Preis, rundung| {
            let boerse = boerse_von(isin)?;
            Preis::aus_cent(grenzen.papierkurs(boerse, preis, rundung)?)
        };
        let kaufkurse: Vec<_> = self
            .werte
            .iter()
            .map(|isin| {
                let schluss = self.kurs(einstieg, isin)?;
                let kurs = kurs_mit_spread(isin, schluss, Rundung::Auf).ok_or(NichtBewertbar)?;
                Ok((isin.clone(), Some(kurs)))
            })
            .collect::<Result<_, Vergleichsfehler>>()?;
        let korb = kaufe_gleich(START_JE_TOPF, &kaufkurse, &gebuehren).ok_or(NichtBewertbar)?;
        if korb.stueck.is_empty() {
            return Err(NichtBewertbar);
        }
        let erloes = korb
            .stueck
            .iter()
            .try_fold(korb.bargeld, |summe, (isin, stueck)| {
                let schluss = self.kurs(ausstieg, isin)?;
                let kurs = if spread_beim_ausstieg {
                    kurs_mit_spread(isin, schluss, Rundung::Ab).ok_or(NichtBewertbar)?
                } else {
                    schluss
                };
                let bestand = self
                    .stueck_am_ausstieg(isin, *stueck, einstieg, ausstieg)
                    .ok_or(NichtBewertbar)?;
                let volumen = kurs
                    .mal_stueck(bestand, Rundung::Ab)
                    .ok_or(NichtBewertbar)?;
                let netto = volumen
                    .checked_sub(gebuehren(volumen).ok_or(NichtBewertbar)?)
                    .ok_or(NichtBewertbar)?;
                summe.checked_add(netto).ok_or(NichtBewertbar)
            })?;
        rendite_bp(START_JE_TOPF, erloes).ok_or(NichtBewertbar)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vergleich_mit_abschlag_gebuehren_und_split() -> Result<(), &'static str> {
        let von = Datum::neu(2026, 11, 12).ok_or("Einstieg")?;
        let bis = von.plus_tage(1).ok_or("Ausstieg")?;
        let preis = Preis::aus_cent(Cent(10_000)).ok_or("Kurs")?;
        let werte: Vec<_> = VERGLEICH_ISIN
            .iter()
            .filter_map(|i| Isin::neu(i).ok())
            .collect();
        let kurse = werte
            .iter()
            .flat_map(|isin| [(von, isin.clone()), (bis, isin.clone())])
            .map(|schluessel| (schluessel, preis))
            .collect();
        let mut vergleich = Handelsvergleich {
            kurse,
            werte,
            splits: BTreeMap::new(),
            splitverdachte: BTreeMap::new(),
        };
        let gebuehr = Cent(300)
            .mal_stueck(u64::try_from(VERGLEICH_ISIN.len()).map_err(|_| "Anzahl")?)
            .ok_or("Gebühr")?;
        // Drei Stück je Wert: zehn Xetra-Werte zu 5 Cent und fünf NYSE-Werte zu 15 Cent Aufschlag.
        let erloes = START_JE_TOPF
            .checked_sub(Cent(375))
            .and_then(|wert| wert.checked_sub(gebuehr))
            .ok_or("Erlös")?;
        assert_eq!(
            vergleich.rendite(von, bis, &Grenzen::standard()),
            rendite_bp(START_JE_TOPF, erloes)
        );
        let doppelte_gebuehren = erloes
            .checked_sub(gebuehr)
            .ok_or("Erlös mit höherer Gebühr")?;
        assert_eq!(
            vergleich
                .rendite_mit(von, bis, &Grenzen::standard(), false, |_| Some(Cent(300)))
                .ok(),
            rendite_bp(START_JE_TOPF, doppelte_gebuehren),
        );
        let isin = vergleich.werte.first().ok_or("Vergleichswert")?.clone();
        let halbiert = Preis::aus_cent(Cent(5_000)).ok_or("Kurs nach Split")?;
        vergleich.kurse.insert((bis, isin.clone()), halbiert);
        let faktor = Splitfaktor::neu(2, 1).ok_or("Splitfaktor")?;
        vergleich
            .splits
            .insert(isin.clone(), BTreeMap::from([(bis, Some(faktor))]));
        assert_eq!(
            vergleich.rendite(von, bis, &Grenzen::standard()),
            rendite_bp(START_JE_TOPF, erloes)
        );
        vergleich.splitverdachte.insert(isin, Some(bis));
        assert_eq!(vergleich.rendite(von, bis, &Grenzen::standard()), None);
        vergleich.splitverdachte.clear();
        vergleich.kurse.retain(|(tag, _), _| *tag != bis);
        assert_eq!(vergleich.rendite(von, bis, &Grenzen::standard()), None);
        Ok(())
    }
}
