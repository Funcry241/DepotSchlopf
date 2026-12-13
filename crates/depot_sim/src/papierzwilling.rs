//! Offline-Gegenprobe für den Einstieg im Langfristprofil. Bewertet eine
//! vorgegebene Stückliste, erteilt keine Order und liefert keinen Freigabebeleg.
//! Modellpreise mit Spread, je Seite die Gebührenobergrenze. Nur unveränderte
//! Bestände ohne Kapitalmaßnahmen oder externe Geldbewegungen vergleichen.
use depot_kern::{
    Boerse, Cent, Datum, Grenzen, Isin, Kurse, Rundung, Zeitpunkt,
    messlatte::ibkr::PAPIER_LANGFRIST as LANGFRIST,
};
use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Fehler {
    Stichtag,
    Kurs,
    Profil,
    Deckung,
    KiKosten,
    Rechnung,
}

#[derive(Debug)]
pub struct Einstieg {
    entscheidungstag: Datum,
    tag: Datum,
    bestand: BTreeMap<Isin, u64>,
    rest: Cent,
    etf: Isin,
    etf_stueck: u64,
    etf_rest: Cent,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Vergleich {
    pub tag: Datum,
    pub zwilling_netto: Cent,
    pub etf_netto: Cent,
    pub vorsprung: Cent,
    pub ki_kosten: Cent,
}

fn kurs(kurse: &Kurse, tag: Datum, isin: &Isin, rundung: Rundung) -> Result<Cent, Fehler> {
    let k = kurse.eintrag(isin).ok_or(Fehler::Kurs)?;
    if k.handelstag() != tag
        || !Boerse::Xetra.handelstag(tag)
        || Boerse::Xetra.schluss(tag) != Some(k.zeitpunkt())
        || k.zeitpunkt() > kurse.stand()
    {
        return Err(Fehler::Kurs);
    }
    Grenzen::standard()
        .papierkurs(Boerse::Xetra, k.preis(), rundung)
        .filter(|c| c.0 > 0)
        .ok_or(Fehler::Rechnung)
}

fn rest_nach_kauf(geld: Cent, volumen: Cent) -> Result<Cent, Fehler> {
    geld.checked_sub(volumen)
        .and_then(|c| c.checked_sub(LANGFRIST.ordergebuehr_max))
        .filter(|c| *c >= Cent::NULL)
        .ok_or(Fehler::Deckung)
}

fn folgetag(mut tag: Datum) -> Result<Datum, Fehler> {
    loop {
        tag = tag.plus_tage(1).ok_or(Fehler::Stichtag)?;
        if Boerse::Xetra.handelstag(tag) {
            return Ok(tag);
        }
    }
}

impl Einstieg {
    /// Vergleich zum nächsten Xetra-Schluss nach der Entscheidung. Die passive
    /// Referenz verwendet das gesamte Startkapital einschließlich Restgeld.
    pub fn neu(
        entscheidung: Zeitpunkt,
        bestand: BTreeMap<Isin, u64>,
        kurse: &Kurse,
    ) -> Result<Self, Fehler> {
        let entscheidungstag = entscheidung.frankfurt_tag().ok_or(Fehler::Stichtag)?;
        let tag = folgetag(entscheidungstag)?;
        if kurse.stand().frankfurt_tag() != Some(tag) {
            return Err(Fehler::Stichtag);
        }
        let profil = LANGFRIST;
        if bestand.len()
            > usize::from(
                profil
                    .positionen_max
                    .min(profil.erstkauforders_max)
                    .min(profil.orders_im_ersten_monat_max),
            )
        {
            return Err(Fehler::Profil);
        }
        let etf = Isin::neu(profil.etf_isin).map_err(|_| Fehler::Profil)?;
        let mut rest = profil.startkapital;
        let mut aktien = Cent::NULL;
        for (isin, &n) in &bestand {
            if isin != &etf && !profil.aktien_isins.contains(&isin.als_str()) {
                return Err(Fehler::Profil);
            }
            let preis = kurs(kurse, tag, isin, Rundung::Auf)?;
            let gepuffert = depot_regelwerk::papierprobe::kaufvolumen_passt(isin, preis, n)
                .ok_or(Fehler::Profil)?;
            let volumen = preis.mal_stueck(n).ok_or(Fehler::Rechnung)?;
            if isin != &etf {
                aktien = aktien.checked_add(gepuffert).ok_or(Fehler::Rechnung)?;
                if aktien
                    > profil
                        .startkapital
                        .anteil_bp_ab(i64::from(profil.aktienanteil_max_bp))
                        .ok_or(Fehler::Rechnung)?
                {
                    return Err(Fehler::Profil);
                }
            }
            // Der Kaufpuffer ist eine Reserve, keine gebuchte Gebühr.
            if rest_nach_kauf(rest, gepuffert)? < profil.gebuehrenpuffer {
                return Err(Fehler::Deckung);
            }
            rest = rest_nach_kauf(rest, volumen)?;
        }

        let preis = kurs(kurse, tag, &etf, Rundung::Auf)?;
        let verfuegbar = profil
            .startkapital
            .checked_sub(profil.ordergebuehr_max)
            .ok_or(Fehler::Rechnung)?;
        let etf_stueck = verfuegbar
            .0
            .checked_div(preis.0)
            .and_then(|n| u64::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or(Fehler::Deckung)?;
        let etf_rest = rest_nach_kauf(
            profil.startkapital,
            preis.mal_stueck(etf_stueck).ok_or(Fehler::Rechnung)?,
        )?;
        Ok(Self {
            entscheidungstag,
            tag,
            bestand,
            rest,
            etf,
            etf_stueck,
            etf_rest,
        })
    }

    /// Tageskosten einschließlich belegter Nulltage für jeden Kalendertag seit
    /// der Entscheidung. Keine Schätzung fehlender KI-Kosten. Nettowerte vor Steuern.
    pub fn vergleiche(
        &self,
        kurse: &Kurse,
        kosten: &BTreeMap<Datum, Cent>,
    ) -> Result<Vergleich, Fehler> {
        let tag = kurse
            .stand()
            .frankfurt_tag()
            .filter(|t| *t > self.tag)
            .ok_or(Fehler::Stichtag)?;
        let ki_kosten = kosten_summe(self.entscheidungstag, tag, kosten)?;
        let verkauf = |geld: Cent, isin: &Isin, n: u64| {
            let wert = kurs(kurse, tag, isin, Rundung::Ab)?
                .mal_stueck(n)
                .ok_or(Fehler::Rechnung)?;
            geld.checked_add(wert)
                .and_then(|c| c.checked_sub(LANGFRIST.ordergebuehr_max))
                .ok_or(Fehler::Rechnung)
        };
        let etf_netto = verkauf(self.etf_rest, &self.etf, self.etf_stueck)?;
        let wert = self
            .bestand
            .iter()
            .try_fold(self.rest, |geld, (isin, &n)| verkauf(geld, isin, n))?;
        let zwilling_netto = wert.checked_sub(ki_kosten).ok_or(Fehler::Rechnung)?;
        let vorsprung = zwilling_netto
            .checked_sub(etf_netto)
            .ok_or(Fehler::Rechnung)?;
        Ok(Vergleich {
            tag,
            zwilling_netto,
            etf_netto,
            vorsprung,
            ki_kosten,
        })
    }
}

fn kosten_summe(start: Datum, ende: Datum, kosten: &BTreeMap<Datum, Cent>) -> Result<Cent, Fehler> {
    let mut tag = start;
    let (mut monat, mut jahr, mut gesamt) = (Cent::NULL, Cent::NULL, Cent::NULL);
    loop {
        let betrag = kosten
            .get(&tag)
            .copied()
            .filter(|c| *c >= Cent::NULL)
            .ok_or(Fehler::KiKosten)?;
        monat = monat
            .checked_add(betrag)
            .filter(|c| *c <= LANGFRIST.ki_budget_monat_gemeinsam)
            .ok_or(Fehler::KiKosten)?;
        jahr = jahr
            .checked_add(betrag)
            .filter(|c| *c <= LANGFRIST.ki_budget_jahr_gemeinsam)
            .ok_or(Fehler::KiKosten)?;
        gesamt = gesamt.checked_add(betrag).ok_or(Fehler::Rechnung)?;
        if tag == ende {
            return Ok(gesamt);
        }
        let neu = tag.plus_tage(1).ok_or(Fehler::Stichtag)?;
        if tag.monat() != neu.monat() {
            monat = Cent::NULL;
        }
        if tag.jahr() != neu.jahr() {
            jahr = Cent::NULL;
        }
        tag = neu;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::{Herkunft, Kurs};
    fn datum(t: u8) -> Result<Datum, Fehler> {
        Datum::neu(2026, 12, t).ok_or(Fehler::Stichtag)
    }
    fn etf() -> Result<Isin, Fehler> {
        Isin::neu(LANGFRIST.etf_isin).map_err(|_| Fehler::Profil)
    }
    fn preise(t: u8) -> Result<Kurse, Fehler> {
        let tag = datum(t)?;
        let zeit = Boerse::Xetra.schluss(tag).ok_or(Fehler::Stichtag)?;
        let k = Kurs::neu(Cent(10_000), "EUR", tag, zeit, Herkunft::Simulation)
            .map_err(|_| Fehler::Kurs)?;
        Kurse::neu(zeit, vec![(etf()?, k)]).map_err(|_| Fehler::Kurs)
    }
    #[test]
    fn freitag_entscheidet_montag_startet_beide_seiten_zahlen() -> Result<(), Fehler> {
        let signal = preise(4)?.stand();
        let soll = BTreeMap::from([(etf()?, 5)]);
        assert!(matches!(
            Einstieg::neu(signal, soll.clone(), &preise(4)?),
            Err(Fehler::Stichtag)
        ));
        let ein = Einstieg::neu(signal, soll, &preise(7)?)?;
        let aus = preise(8)?;
        let mut ki = BTreeMap::from([
            (datum(4)?, Cent(15)),
            (datum(5)?, Cent::NULL),
            (datum(6)?, Cent::NULL),
            (datum(7)?, Cent::NULL),
        ]);
        assert_eq!(ein.vergleiche(&aus, &ki), Err(Fehler::KiKosten));
        ki.insert(datum(8)?, Cent(10));
        let v = ein.vergleiche(&aus, &ki)?;
        let spread = kurs(&aus, datum(8)?, &etf()?, Rundung::Auf)?
            .checked_sub(kurs(&aus, datum(8)?, &etf()?, Rundung::Ab)?)
            .ok_or(Fehler::Rechnung)?;
        let netto = |n| {
            LANGFRIST
                .startkapital
                .checked_sub(spread.mal_stueck(n)?)?
                .checked_sub(LANGFRIST.ordergebuehr_max.mal_stueck(2)?)
        };
        assert_eq!(
            netto(5).and_then(|c| c.checked_sub(Cent(25))),
            Some(v.zwilling_netto)
        );
        assert_eq!(netto(ein.etf_stueck), Some(v.etf_netto));
        assert_eq!(v.zwilling_netto.checked_sub(v.etf_netto), Some(v.vorsprung));
        Ok(())
    }
    #[test]
    fn keine_papiergrenzen_und_keine_fremden_werte() -> Result<(), Fehler> {
        let signal = preise(4)?.stand();
        for n in [0, 1, 2, 7, u64::MAX] {
            assert!(Einstieg::neu(signal, BTreeMap::from([(etf()?, n)]), &preise(7)?).is_err());
        }
        let fremd = Isin::neu("US0378331005").map_err(|_| Fehler::Profil)?;
        assert!(matches!(
            Einstieg::neu(signal, BTreeMap::from([(fremd, 3)]), &preise(7)?),
            Err(Fehler::Profil)
        ));
        let leer = Kurse::neu(preise(7)?.stand(), vec![]).map_err(|_| Fehler::Kurs)?;
        assert!(matches!(
            Einstieg::neu(signal, BTreeMap::new(), &leer),
            Err(Fehler::Kurs)
        ));
        Ok(())
    }
    #[test]
    fn ki_kosten_monatswechsel_und_centgrenze() -> Result<(), Fehler> {
        let tag = datum(31)?;
        let neu = tag.plus_tage(1).ok_or(Fehler::Stichtag)?;
        let limit = LANGFRIST.ki_budget_monat_gemeinsam;
        let kosten = BTreeMap::from([(tag, limit), (neu, limit)]);
        assert_eq!(
            kosten_summe(tag, neu, &kosten)?,
            limit.mal_stueck(2).ok_or(Fehler::Rechnung)?
        );
        let zu_viel = BTreeMap::from([(datum(30)?, limit), (tag, Cent(1))]);
        assert_eq!(
            kosten_summe(datum(30)?, tag, &zu_viel),
            Err(Fehler::KiKosten)
        );
        Ok(())
    }
}

#[cfg(test)]
mod grenztests {
    use super::*;
    use depot_kern::{Herkunft, Kurs};
    #[test]
    fn etf_nahe_sechzig_prozent_braucht_auch_den_kaufpuffer() -> Result<(), Fehler> {
        let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|_| Fehler::Profil)?;
        let tag = Datum::neu(2026, 12, 7).ok_or(Fehler::Stichtag)?;
        let schluss = Boerse::Xetra.schluss(tag).ok_or(Fehler::Stichtag)?;
        let signal = Boerse::Xetra
            .schluss(tag.plus_tage(-3).ok_or(Fehler::Stichtag)?)
            .ok_or(Fehler::Stichtag)?;
        let k = Kurs::neu(Cent(9950), "EUR", tag, schluss, Herkunft::Simulation)
            .map_err(|_| Fehler::Kurs)?;
        let kurse = Kurse::neu(schluss, vec![(etf.clone(), k)]).map_err(|_| Fehler::Kurs)?;
        let preis = kurs(&kurse, tag, &etf, Rundung::Auf)?;
        assert!(preis.mal_stueck(6).is_some_and(|v| v <= Cent(60_000)));
        assert!(depot_regelwerk::papierprobe::kaufvolumen_passt(&etf, preis, 6).is_none());
        assert!(matches!(
            Einstieg::neu(signal, BTreeMap::from([(etf, 6)]), &kurse),
            Err(Fehler::Profil)
        ));
        Ok(())
    }
}
