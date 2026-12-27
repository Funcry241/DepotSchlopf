//! Verwendung eines einzelnen Verkaufserlöses bis zum 20. Börsentag.
//! Beide Seiten sehen dieselben Folgeausführungen. Keine Kreditaufnahme oder Nachkäufe.
use super::{
    BTreeMap, BTreeSet, Cent, Datum, Isin, Markt, Rundung, Stand, boerse_von, erloes, kaufpreis,
};
use depot_journal::{AuftragsBeleg, konto::papier_valuta};
use depot_regelwerk::Richtung;

struct Kasse {
    frei: Datum,
    bar: Cent,
    positionen: BTreeMap<Isin, (Datum, u64)>,
    spaeter: Vec<(Datum, Cent)>,
    gekauft: BTreeSet<u64>,
}
impl Kasse {
    fn neu(frei: Datum, bar: Cent) -> Self {
        Self {
            frei,
            bar,
            positionen: BTreeMap::new(),
            spaeter: Vec::new(),
            gekauft: BTreeSet::new(),
        }
    }
    fn kauf(
        &mut self,
        tag: Datum,
        nr: u64,
        isin: &Isin,
        n: u64,
        preis: Cent,
        deckung: Cent,
    ) -> Option<()> {
        if tag < self.frei {
            return Some(());
        }
        for (valuta, betrag) in &mut self.spaeter {
            if *valuta <= tag {
                self.bar = self.bar.checked_add(*betrag)?;
                *betrag = Cent::NULL;
            }
        }
        if preis > self.bar || deckung > self.bar {
            return Some(());
        }
        if self.positionen.insert(isin.clone(), (tag, n)).is_some() {
            return None;
        }
        self.bar = self.bar.checked_sub(preis)?;
        self.gekauft.insert(nr);
        Some(())
    }
    fn verkauf(
        &mut self,
        m: &Markt<'_>,
        tag: Datum,
        isin: &Isin,
        n: u64,
        wert: Cent,
    ) -> Option<()> {
        if let Some((von, stueck)) = self.positionen.remove(isin) {
            if n != stueck || m.kapitalwechsel(isin, von, tag).is_some() {
                return None;
            }
            self.spaeter.push((papier_valuta(tag)?, wert));
        }
        Some(())
    }
    fn wert(&self, m: &Markt<'_>, bis: Datum) -> Option<Cent> {
        let mut summe = self
            .spaeter
            .iter()
            .try_fold(self.bar, |bar, (_, wert)| bar.checked_add(*wert))?;
        for (isin, (tag, n)) in &self.positionen {
            let b = boerse_von(isin)?;
            if b.schluss(bis)? > m.jetzt || m.kapitalwechsel(isin, *tag, bis).is_some() {
                return None;
            }
            let kurs = m.g.papierkurs(b, m.kurs(isin, bis)?, Rundung::Ab)?;
            summe = summe.checked_add(erloes(&m.g, kurs, *n)?)?;
        }
        Some(summe)
    }
}

pub(super) fn probe(
    stand: &Stand,
    m: &Markt<'_>,
    beleg: &AuftragsBeleg,
    alt: (Datum, Cent),
    neu: (Datum, Cent),
    bis: Datum,
) -> Option<String> {
    if boerse_von(&beleg.isin)?.schluss(bis)? > m.jetzt {
        return None;
    }
    let mut basis = Kasse::neu(papier_valuta(alt.0)?, alt.1);
    let mut probe = Kasse::neu(papier_valuta(neu.0)?, neu.1);
    let mut ausfuehrungen = Vec::new();
    for (auftrag, f) in stand
        .ausfuehrungsfolge()
        .filter(|(a, _)| a.topf == beleg.topf && a.nr > beleg.nr)
    {
        let t = f.kurszeit?;
        let tag = t.frankfurt_tag()?;
        if tag < alt.0 || tag > bis {
            continue;
        }
        if t > m.jetzt || !auftrag.nach.is_empty() || f.stueck != auftrag.stueck {
            return None;
        }
        ausfuehrungen.push((t, auftrag.nr, tag, auftrag, f));
    }
    ausfuehrungen.sort_by_key(|x| (x.0, x.1));
    for (_, nr, tag, order, fuellung) in ausfuehrungen {
        let wert = fuellung.kurs.mal_stueck(fuellung.stueck)?;
        for kasse in [&mut basis, &mut probe] {
            match order.richtung {
                Richtung::Kauf => kasse.kauf(
                    stand.auftrag(nr)?.versand?.frankfurt_tag()?,
                    nr,
                    &order.isin,
                    fuellung.stueck,
                    wert.checked_add(fuellung.gebuehr)?,
                    kaufpreis(&m.g, order.limit, fuellung.stueck)?,
                )?,
                Richtung::Verkauf => kasse.verkauf(
                    m,
                    tag,
                    &order.isin,
                    fuellung.stueck,
                    wert.checked_sub(fuellung.gebuehr)?,
                )?,
            }
        }
    }
    let delta = probe.wert(m, bis)?.checked_sub(basis.wert(m, bis)?)?;
    let verdraengt: Vec<_> = basis.gekauft.difference(&probe.gekauft).collect();
    Some(format!(
        "isolierter Erlös mit Folgekäufen {:+} Cent · verdrängte Käufe {verdraengt:?}",
        delta.0
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kein_doppelter_einsatz_und_valuta() -> Result<(), String> {
        let (isin, tag, start, _, _) = super::super::tests::basis()?;
        let mut k = Kasse::neu(start, Cent(20_000));
        for (datum, nr) in [(tag, 1), (start, 2), (start, 3)] {
            k.kauf(datum, nr, &isin, 1, Cent(15_000), Cent(16_000))
                .ok_or("Kauf")?;
        }
        assert_eq!(k.gekauft, BTreeSet::from([2]));
        assert_eq!(k.bar, Cent(5000));
        Ok(())
    }
}
