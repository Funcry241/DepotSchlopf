//! Gemeinsamer Abrechnungskern aller virtuellen Depots. Keine Wiederverwendung des Einsatzes.
use super::{
    BTreeSet, Boerse, Cent, Datum, Isin, Markt, Preis, Rundung, boerse_von, erloes, kaufpreis,
    modell_stueck, zieltag,
};

#[derive(Clone, Debug)]
pub(super) struct Ziel {
    pub isin: Isin,
    pub limit: Cent,
    pub anteil: i64,
}

pub(super) struct Fenster<'auswahl, 'beleg> {
    pub tag: Datum,
    pub markt: &'auswahl Markt<'beleg>,
    pub etf: &'auswahl Isin,
    pub start: Datum,
    pub ende: Datum,
    pub budget: Cent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ergebnis {
    pub netto: i64,
    pub einsatz: i64,
    pub gebuehr: i64,
    pub umsatz: i64,
    pub rueckgang: i64,
    pub erholung: Option<u8>,
    pub anzahl: usize,
    pub limit: usize,
    pub klein: usize,
    pub pfad: Vec<i64>,
}

struct Bestand<'auswahl> {
    isin: &'auswahl Isin,
    stueck: u64,
}

impl Fenster<'_, '_> {
    pub fn rechne(&self, ziele: &[Ziel], verzug: u8, kosten: Cent) -> Option<Ergebnis> {
        let mut bar = self.budget.checked_sub(kosten)?;
        if kosten.0 < 0 || bar.0 < 0 || verzug >= 20 {
            return None;
        }
        let anfang = bar;
        let mut titel = BTreeSet::new();
        let mut summe = 0i64;
        let mut bestand = Vec::new();
        let mut ergebnis = Ergebnis {
            netto: 0,
            einsatz: 0,
            gebuehr: 0,
            umsatz: 0,
            rueckgang: 0,
            erholung: Some(0),
            anzahl: 0,
            limit: 0,
            klein: 0,
            pfad: Vec::new(),
        };
        let ab = zieltag(self.etf, self.start, verzug)?;
        let marktstand = self.markt;
        let beleg = Boerse::Xetra;
        if beleg.schluss(self.ende)? > marktstand.jetzt
            || zieltag(self.etf, self.start, 20)? != self.ende
        {
            return None;
        }
        for ziel in ziele {
            summe = summe.checked_add(ziel.anteil)?;
            if ziel.anteil <= 0
                || summe > 10_000
                || ziel.limit.0 <= 0
                || !titel.insert(&ziel.isin)
                || boerse_von(&ziel.isin) != Some(beleg)
            {
                return None;
            }
            let platz = Cent(anfang.0.checked_mul(ziel.anteil)?.checked_div(10_000)?);
            if platz < marktstand.g.min_order() {
                ergebnis.klein = ergebnis.klein.checked_add(1)?;
                continue;
            }
            let anzahl = modell_stueck(&marktstand.g, Preis::aus_cent(platz)?, platz, ziel.limit)?;
            if anzahl == 0 {
                ergebnis.klein = ergebnis.klein.checked_add(1)?;
                continue;
            }
            if marktstand
                .kapitalwechsel(&ziel.isin, self.tag, ab)
                .is_some()
            {
                return None;
            }
            let kurs =
                marktstand
                    .g
                    .papierkurs(beleg, marktstand.kurs(&ziel.isin, ab)?, Rundung::Auf)?;
            if kurs > ziel.limit {
                ergebnis.limit = ergebnis.limit.checked_add(1)?;
                continue;
            }
            if marktstand
                .kapitalwechsel(&ziel.isin, ab, self.ende)
                .is_some()
            {
                return None;
            }
            let wert = kurs.mal_stueck(anzahl)?;
            if wert < marktstand.g.min_order() {
                ergebnis.klein = ergebnis.klein.checked_add(1)?;
                continue;
            }
            let preis = kaufpreis(&marktstand.g, kurs, anzahl)?;
            if preis > platz {
                return None;
            }
            bar = bar.checked_sub(preis)?;
            ergebnis.gebuehr = ergebnis.gebuehr.checked_add(preis.checked_sub(wert)?.0)?;
            ergebnis.umsatz = ergebnis.umsatz.checked_add(wert.0)?;
            bestand.push(Bestand {
                isin: &ziel.isin,
                stueck: anzahl,
            });
        }
        ergebnis.einsatz = anfang.checked_sub(bar)?.0;
        ergebnis.anzahl = bestand.len();
        self.bewerte(&bestand, verzug, anfang, bar, ergebnis)
    }
    fn bewerte(
        &self,
        bestand: &[Bestand<'_>],
        verzug: u8,
        anfang: Cent,
        bar: Cent,
        mut ergebnis: Ergebnis,
    ) -> Option<Ergebnis> {
        let marktstand = self.markt;
        let beleg = Boerse::Xetra;
        let mut tag = self.start;
        for abstand in 0..=20 {
            let mut konto = if abstand < verzug { anfang } else { bar };
            if abstand >= verzug {
                for p in bestand {
                    let kurs = marktstand.g.papierkurs(
                        beleg,
                        marktstand.kurs(p.isin, tag)?,
                        Rundung::Ab,
                    )?;
                    let betrag = erloes(&marktstand.g, kurs, p.stueck)?;
                    konto = konto.checked_add(betrag)?;
                    if abstand == 20 {
                        let volumen = kurs.mal_stueck(p.stueck)?;
                        ergebnis.umsatz = ergebnis.umsatz.checked_add(volumen.0)?;
                        ergebnis.gebuehr = ergebnis
                            .gebuehr
                            .checked_add(volumen.checked_sub(betrag)?.0)?;
                    }
                }
            }
            ergebnis.netto = konto.checked_sub(self.budget)?.0;
            ergebnis.pfad.push(ergebnis.netto);
            if abstand < 20 {
                tag = zieltag(self.etf, tag, 1)?;
            }
        }
        (ergebnis.rueckgang, ergebnis.erholung) = risiko(&ergebnis.pfad)?;
        Some(ergebnis)
    }
}

fn risiko(pfad: &[i64]) -> Option<(i64, Option<u8>)> {
    let (mut hoch, mut tag, mut tief, mut dauer) = (0, 0usize, 0, Some(0));
    for (abstand, &wert) in pfad.iter().enumerate() {
        if wert >= hoch {
            if dauer.is_none() {
                dauer = Some(u8::try_from(abstand.checked_sub(tag)?).ok()?);
            }
            hoch = wert;
            tag = abstand;
        } else if wert.checked_sub(hoch)? < tief {
            tief = wert.checked_sub(hoch)?;
            dauer = None;
        }
    }
    Some((tief, dauer))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verlust_und_erholung() {
        assert_eq!(risiko(&[5, -8, 2, 6, 0]), Some((-13, Some(3))));
        assert_eq!(risiko(&[-4, 2, -9]), Some((-11, None)));
    }
}
