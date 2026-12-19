//! Rein beschreibend. Nur die vor der Entscheidung verfügbaren Xetra-Schlüsse.
use super::{BTreeMap, Boerse, Datum, Herkunft, Isin, Preis, Stand, Zeitpunkt, kapitaltage};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Marktphase {
    Fallend,
    Seitwaerts,
    Steigend,
    Unbekannt,
}

fn einordnung(alt: Preis, neu: Preis) -> Option<Marktphase> {
    let a = i128::from(alt.fein());
    let b = i128::from(neu.fein());
    if a <= 0 || b <= 0 {
        return None;
    }
    let wert = b.checked_mul(100)?;
    Some(if wert > a.checked_mul(101)? {
        Marktphase::Steigend
    } else if wert < a.checked_mul(99)? {
        Marktphase::Fallend
    } else {
        Marktphase::Seitwaerts
    })
}

fn vorlauf(tag: Datum, mut kurs: impl FnMut(Datum) -> Option<Preis>) -> Option<Marktphase> {
    let mut tag = Boerse::Xetra.bezugstag(tag)?;
    let neu = kurs(tag)?;
    let mut alt = neu;
    for _ in 0..20 {
        tag = Boerse::Xetra.bezugstag(tag)?;
        alt = kurs(tag)?;
    }
    einordnung(alt, neu)
}

/// Ein Index je Export. Später eingegangene Kurse werden auch dann
/// ausgeschlossen, wenn ihr Abrufzeitpunkt rückdatiert ist.
#[derive(Debug)]
pub struct Verlauf<'a> {
    stand: &'a Stand,
    kurse: BTreeMap<Datum, Vec<(usize, Zeitpunkt, Preis)>>,
    wechsel: std::collections::BTreeSet<Datum>,
    jetzt: Zeitpunkt,
}

impl<'a> Verlauf<'a> {
    pub fn neu(stand: &'a Stand, jetzt: Zeitpunkt) -> Option<Self> {
        let isin = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()?;
        let mut kurse = BTreeMap::<_, Vec<_>>::new();
        for (nr, beleg) in stand
            .kurse()
            .iter()
            .enumerate()
            .filter(|(_, b)| b.isin() == &isin)
        {
            let k = beleg.kurs();
            let t = k.handelstag();
            if k.herkunft() == Herkunft::Quelle
                && Boerse::Xetra.handelstag(t)
                && Boerse::Xetra.schluss(t) == Some(k.zeitpunkt())
                && k.zeitpunkt() <= beleg.abruf()
            {
                kurse
                    .entry(t)
                    .or_default()
                    .push((nr, beleg.abruf(), k.preis()));
            }
        }
        // Auch später erkannte Kapitalmaßnahmen dürfen einen Vergleich
        // nur ausschließen, nie seine Richtung ändern.
        let wechsel = kapitaltage(stand, jetzt).remove(&isin).unwrap_or_default();
        Some(Self {
            stand,
            kurse,
            wechsel,
            jetzt,
        })
    }

    pub fn am(&self, tag: Datum) -> Option<Marktphase> {
        let zeit = self
            .stand
            .wissensstichtag(tag)
            .filter(|z| *z <= self.jetzt)?;
        let anzahl = self.stand.kurse_bis_stichtag(tag)?.len();
        vorlauf(tag, |t| {
            if self.wechsel.contains(&t) {
                return None;
            }
            vorher(self.kurse.get(&t)?, anzahl, zeit)
        })
    }
}

fn vorher(werte: &[(usize, Zeitpunkt, Preis)], anzahl: usize, zeit: Zeitpunkt) -> Option<Preis> {
    werte
        .iter()
        .filter(|(nr, abruf, _)| *nr < anzahl && *abruf <= zeit)
        .min_by_key(|(_, abruf, _)| *abruf)
        .map(|(_, _, preis)| *preis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Cent;

    #[test]
    fn spaet_erfasste_kurse_bleiben_aussen_vor() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 1, 7).ok_or("Tag")?;
        let zeit = |h| Zeitpunkt::frankfurt(tag, h, 0, 0).ok_or("Zeit");
        let p = Preis::aus_fein(100);
        let werte = [
            (1, zeit(8)?, p),
            (2, zeit(10)?, Preis::aus_fein(200)),
            (3, zeit(7)?, Preis::aus_fein(300)),
        ];
        assert_eq!(vorher(&werte, 3, zeit(9)?), Some(p));
        assert_eq!(vorher(&werte, 1, zeit(9)?), None);
        assert_eq!(vorher(&werte, 3, zeit(7)?), None);
        Ok(())
    }

    #[test]
    fn seitwaerts_einschliesslich_grenzen() -> Result<(), &'static str> {
        let alt = Preis::aus_cent(Cent(10_000)).ok_or("Preis")?;
        for (wert, phase) in [
            (9899, Marktphase::Fallend),
            (9900, Marktphase::Seitwaerts),
            (10_100, Marktphase::Seitwaerts),
            (10_101, Marktphase::Steigend),
        ] {
            assert_eq!(
                einordnung(alt, Preis::aus_cent(Cent(wert)).ok_or("Preis")?),
                Some(phase)
            );
        }
        Ok(())
    }

    #[test]
    fn nur_vortage_und_keine_luecken() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 3, 2).ok_or("Datum")?;
        let mut tage = Vec::new();
        let kurs = Preis::aus_cent(Cent(100));
        assert_eq!(
            vorlauf(tag, |t| {
                tage.push(t);
                kurs
            }),
            Some(Marktphase::Seitwaerts)
        );
        assert_eq!(tage.len(), 21);
        assert!(
            tage.iter()
                .all(|t| *t < tag && Boerse::Xetra.handelstag(*t))
        );
        assert_eq!(
            vorlauf(tag, |t| if Some(&t) == tage.get(10) { None } else { kurs }),
            None
        );
        Ok(())
    }
}
