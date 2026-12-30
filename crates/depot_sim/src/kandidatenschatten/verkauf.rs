//! B1. Gleiche verkaufte Stückzahl und gleicher Endschluss für beide Alternativen.
use depot_journal::{Stand, aufloesung::zieltag, konto::papier_valuta};
use depot_kern::{
    Boerse, Cent, Datum, Grenzen, Isin, Preis, Rundung, Zeitpunkt, liste::boerse_von,
};

use super::{Markt, erloes, kaufpreis, markt, modell_stueck};

#[derive(Debug)]
pub struct Verkauf {
    pub tag: Datum,
    pub isin: Isin,
    pub stueck: u64,
    pub netto: Cent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fenster {
    Offen,
    Luecke,
    Fertig {
        bis: Datum,
        bar: Cent,
        eunl: Option<Cent>,
        vermiedener_verlust: Option<Cent>,
    },
}

pub const TAGE: [u8; 3] = [5, 20, 60];

pub(super) fn wiederanlage(g: &Grenzen, bar: Cent, brief: Cent, geld: Cent) -> Option<Cent> {
    let n = modell_stueck(g, Preis::aus_cent(bar)?, bar, brief)?;
    if n == 0 {
        return None;
    }
    bar.checked_sub(kaufpreis(g, brief, n)?)?
        .checked_add(erloes(g, geld, n)?)
}

fn eunl(m: &Markt<'_>, v: &Verkauf, bis: Datum) -> Option<Cent> {
    let etf = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()?;
    let ab = papier_valuta(v.tag)?;
    let platz = Boerse::Xetra;
    if ab >= bis
        || !platz.handelstag(bis)
        || platz.schluss(bis)? > m.jetzt
        || m.kapitalwechsel(&etf, ab, bis).is_some()
    {
        return None;
    }
    let brief = m.g.papierkurs(platz, m.kurs(&etf, ab)?, Rundung::Auf)?;
    let geld = m.g.papierkurs(platz, m.kurs(&etf, bis)?, Rundung::Ab)?;
    wiederanlage(&m.g, v.netto, brief, geld)
}

fn haltewert(m: &Markt<'_>, v: &Verkauf, tag: Datum) -> Option<Cent> {
    let geld =
        m.g.papierkurs(boerse_von(&v.isin)?, m.kurs(&v.isin, tag)?, Rundung::Ab)?;
    erloes(&m.g, geld, v.stueck)
}

pub(super) fn fenster(m: &Markt<'_>, v: &Verkauf, tage: u8) -> Option<Fenster> {
    let platz = boerse_von(&v.isin)?;
    if !platz.handelstag(v.tag) || v.stueck == 0 || v.netto <= Cent::NULL {
        return None;
    }
    let bis = zieltag(&v.isin, v.tag, tage)?;
    if platz.schluss(bis)? > m.jetzt {
        return Some(Fenster::Offen);
    }
    if m.kapitalwechsel(&v.isin, v.tag, bis).is_some() {
        return None;
    }
    let halten = haltewert(m, v, bis)?;
    let mut tag = v.tag;
    let mut tief = Some(v.netto);
    while tag < bis {
        tag = tag.plus_tage(1)?;
        if platz.handelstag(tag) {
            tief = tief.and_then(|wert| Some(wert.min(haltewert(m, v, tag)?)));
        }
    }
    Some(Fenster::Fertig {
        bis,
        bar: v.netto.checked_sub(halten)?,
        eunl: eunl(m, v, bis).and_then(|wert| wert.checked_sub(halten)),
        vermiedener_verlust: tief.and_then(|wert| v.netto.checked_sub(wert)),
    })
}

pub fn auswertung(stand: &Stand, jetzt: Zeitpunkt, faelle: &[Verkauf]) -> Vec<[Fenster; 3]> {
    let Some(bis) = jetzt.frankfurt_tag().filter(|_| !faelle.is_empty()) else {
        return Vec::new();
    };
    let m = markt(stand, bis, jetzt);
    faelle
        .iter()
        .map(|v| TAGE.map(|h| fenster(&m, v, h).unwrap_or(Fenster::Luecke)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fristverkauf_vor_anstieg_ist_centgenau_nachteilig() -> Result<(), String> {
        let tag = Datum::neu(2030, 1, 11).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let etf = Isin::neu("IE00B4L5Y983").map_err(|e| format!("{e:?}"))?;
        let bis = zieltag(&isin, tag, 5).ok_or("Ziel")?;
        let ab = papier_valuta(tag).ok_or("Valuta")?;
        let jetzt = Boerse::Xetra.schluss(bis).ok_or("Zeit")?;
        let stand = Stand::default();
        let mut m = markt(&stand, bis, jetzt);
        let v = Verkauf {
            tag,
            isin: isin.clone(),
            stueck: 10,
            netto: Cent(99_800),
        };
        let preis = |c| Preis::aus_cent(Cent(c)).ok_or("Preis");
        assert_eq!(fenster(&m, &v, 20), Some(Fenster::Offen));
        assert_eq!(fenster(&m, &v, 5), None);
        m.kurse.insert((&isin, bis), (jetzt, preis(12_000)?));
        m.kurse.insert((&etf, bis), (jetzt, preis(10_000)?));
        assert!(matches!(
            fenster(&m, &v, 5),
            Some(Fenster::Fertig { eunl: None, .. })
        ));
        m.kurse.insert((&etf, ab), (jetzt, preis(10_000)?));
        // Halten 10 × 11994 − 150. EUNL 9 Stück, 2 × 150 Gebühren und 90 Spread.
        assert_eq!(
            fenster(&m, &v, 5),
            Some(Fenster::Fertig {
                bis,
                bar: Cent(-19_990),
                eunl: Some(Cent(-20_380)),
                vermiedener_verlust: None
            })
        );
        for h in 1..5 {
            let d = zieltag(&isin, tag, h).ok_or("Zwischentag")?;
            m.kurse.insert((&isin, d), (jetzt, preis(8_000)?));
        }
        assert!(matches!(
            fenster(&m, &v, 5),
            Some(Fenster::Fertig {
                vermiedener_verlust: Some(Cent(19_990)),
                ..
            })
        ));
        m.kapitaltage.entry(isin.clone()).or_default().insert(ab);
        assert_eq!(fenster(&m, &v, 5), None);
        Ok(())
    }

    #[test]
    fn keine_finanzierbare_etf_order_bleibt_ohne_vergleich() {
        assert_eq!(
            wiederanlage(
                &Grenzen::standard(),
                Cent(10_000),
                Cent(10_000),
                Cent(9_990)
            ),
            None
        );
    }
}
