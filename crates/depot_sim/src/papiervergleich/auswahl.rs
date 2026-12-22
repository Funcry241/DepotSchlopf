//! Einzelproben nur für den Export. Die vier fortlaufenden Depots und das
//! festgelegte Urteil sehen weder diese Ergebnisse noch eine andere Order.
use std::collections::BTreeMap;

use depot_journal::{Stand, aufloesung::zieltag};
use depot_kern::{
    Cent, Datum, Grenzen, Isin, Preis, Zeitpunkt,
    liste::{als_universum, beobachtungsliste, boerse_von, papierorder_schluss},
};

use super::{Belege, Depot, Kauf, RECHNUNG, START, belege};

#[derive(Debug, PartialEq, Eq)]
pub enum Ausgang {
    Bar(String),
    Verkauft { tag: Datum, netto: Cent },
    Offen(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Probe {
    pub isin: Isin,
    pub einstieg: Datum,
    pub limit: Cent,
    pub stueck: u64,
    pub kosten_bp: Option<i64>,
    pub ausgang: Ausgang,
}

#[derive(Debug)]
pub struct Vergleich {
    pub ki: Probe,
    pub gleiches_limit: Probe,
    /// R3 je einmal zum eigenen und zum gemeinsamen Zeitpunkt.
    pub alternativen: Option<Vec<(Probe, Probe)>>,
}

#[derive(Debug)]
pub struct Idee {
    pub lauf: usize,
    pub topf: &'static str,
    pub tag: Datum,
    pub isin: Isin,
    pub erwartung_bp: Option<i64>,
    pub ergebnis: Result<Vergleich, String>,
}

struct Fenster {
    markt: Belege,
    bis: Datum,
}

pub(super) fn einstieg(k: &Kauf, bereit: Zeitpunkt) -> Result<Datum, &'static str> {
    papierorder_schluss(&k.isin, bereit)
        .and_then(Zeitpunkt::frankfurt_tag)
        .ok_or(RECHNUNG)
}

impl Fenster {
    fn ausgang(&self, k: &Kauf, mut tag: Datum) -> Result<Ausgang, String> {
        if tag > self.bis {
            return Err(format!("Einstieg am {tag} steht aus"));
        }
        let mut depot = Depot::default();
        let grund = depot.vorschlag(&self.markt, tag, k)?;
        if depot.positionen.is_empty() {
            return Ok(Ausgang::Bar(grund));
        }
        // Der Stopp wird wie im Hauptversuch frühestens am Folgeschluss wirksam.
        for _ in 0..k.dauer {
            tag = zieltag(&k.isin, tag, 1).ok_or(RECHNUNG)?;
            if tag > self.bis {
                return Err(format!("Haltezeit ab {tag} offen"));
            }
            depot.ausstiege(&self.markt, tag, k.reihe, &mut Vec::new())?;
            if depot.positionen.is_empty() {
                let netto = depot.bar.checked_sub(START).ok_or(RECHNUNG)?;
                return Ok(Ausgang::Verkauft { tag, netto });
            }
        }
        Err(RECHNUNG.into())
    }

    fn probe(&self, k: &Kauf, bereit: Zeitpunkt) -> Result<Probe, String> {
        let einstieg = einstieg(k, bereit)?;
        let g = Grenzen::standard();
        let ziel = START
            .anteil_bp_ab(k.gewicht)
            .and_then(Preis::aus_cent)
            .ok_or(RECHNUNG)?;
        let stueck =
            crate::schattenkandidaten::modell_stueck(&g, ziel, START, k.limit).ok_or(RECHNUNG)?;
        let kosten_bp = if stueck == 0 {
            None
        } else {
            let volumen = k.limit.mal_stueck(stueck).ok_or(RECHNUNG)?;
            let gebuehr = g.gebuehren().fuer(volumen).ok_or(RECHNUNG)?;
            Some(
                crate::kostenhuerde::gesamt_bp(
                    volumen,
                    gebuehr,
                    Some(boerse_von(&k.isin).ok_or(RECHNUNG)?),
                )
                .ok_or(RECHNUNG)?,
            )
        };
        Ok(Probe {
            isin: k.isin.clone(),
            einstieg,
            limit: k.limit,
            stueck,
            kosten_bp,
            ausgang: self.ausgang(k, einstieg).unwrap_or_else(Ausgang::Offen),
        })
    }
}

/// Nur abgeschlossene Beratungen und die damalige Rangfolge. Offene
/// Kalendertage hinter der letzten vollständigen Zeile bleiben ausgeklammert.
pub fn vergleichen(
    stand: &Stand,
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
) -> Result<Vec<Idee>, &'static str> {
    let werte = beobachtungsliste().map_err(|_| "Beobachtungsliste fehlt")?;
    let universum = als_universum(&werte);
    let fenster = Fenster {
        markt: Belege::preisstand(stand, von, jetzt),
        bis,
    };
    let (_, kandidaten) = belege::gemeinsame_ideen(stand, von);
    let mut tage = BTreeMap::new();
    let mut zeilen = Vec::new();
    for k in kandidaten.into_iter().filter(|k| k.tag <= bis) {
        let rang = tage
            .entry(k.tag)
            .or_insert_with(|| belege::rangdaten(stand, &universum, k.tag));
        let ergebnis = (|| -> Result<Vergleich, String> {
            let (bereit, original) = belege::forschung(&k, &universum)?;
            let (wissen, kurse, spitze) = rang.as_ref().map_err(|e| *e)?;
            if bereit < *wissen || bereit > jetzt || wissen.frankfurt_tag() != Some(k.tag) {
                return Err("Zeitfolge der Beratung offen".into());
            }
            let standard = |isin: &Isin| -> Result<Kauf, &'static str> {
                let limit = belege::standardlimit(kurse, isin)?;
                Ok(belege::auswahl("Kontrolle", isin.clone(), limit))
            };
            let ki = fenster.probe(&original, bereit)?;
            let gleiches_limit = fenster.probe(&standard(&k.isin)?, bereit)?;
            let platz = boerse_von(&k.isin).ok_or(RECHNUNG)?;
            let mut alternativen = Vec::new();
            for isin in spitze
                .iter()
                .flatten()
                .filter(|i| boerse_von(i) == Some(platz))
            {
                let kauf = standard(isin)?;
                alternativen.push((
                    fenster.probe(&kauf, *wissen)?,
                    fenster.probe(&kauf, bereit)?,
                ));
            }
            Ok(Vergleich {
                ki,
                gleiches_limit,
                alternativen: spitze.as_ref().map(|_| alternativen),
            })
        })();
        zeilen.push(Idee {
            tag: k.tag,
            lauf: k.lauf.ok_or("Beratungslauf fehlt")?,
            topf: crate::lauf::topf_name(k.topf),
            isin: k.isin,
            erwartung_bp: k.kaufkalkulation.and_then(|k| k.erwartung_brutto_bp),
            ergebnis,
        });
    }
    Ok(zeilen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Boerse;

    fn tag(t: u8) -> Result<Datum, String> {
        Datum::neu(2026, 12, t).ok_or_else(|| "Datum".into())
    }

    fn zeit(t: u8, h: u8) -> Result<Zeitpunkt, String> {
        Zeitpunkt::frankfurt(tag(t)?, h, 0, 0).ok_or_else(|| "Zeit".into())
    }

    fn fenster(isin: &Isin, preis: i64) -> Result<Fenster, String> {
        let mut markt = Belege::default();
        for t in [10, 11, 14, 15, 16, 17, 18] {
            markt.preise.insert(
                (tag(t)?, isin.clone()),
                Preis::aus_cent(Cent(preis)).ok_or(RECHNUNG)?,
            );
        }
        Ok(Fenster {
            markt,
            bis: tag(18)?,
        })
    }

    #[test]
    fn dasselbe_papier_nur_das_limit_aendert_die_fuellung() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let f = fenster(&isin, 10_115)?;
        let jetzt = zeit(10, 12)?;
        let option = |wer, limit| f.probe(&belege::auswahl(wer, isin.clone(), Cent(limit)), jetzt);
        let idee = option("R2", 10_150)?;
        assert_eq!(idee.stueck, 3);
        // Brief 101,21 €, Geld 101,09 €, drei Stück und zweimal 1,50 € Gebühr.
        assert_eq!(
            idee.ausgang,
            Ausgang::Verkauft {
                tag: tag(17)?,
                netto: Cent(-336)
            }
        );
        let standard = option("R2", 10_100)?;
        assert_eq!(standard.ausgang, Ausgang::Bar("Limit verfehlt".into()));
        assert_eq!(standard, option("R3", 10_100)?);
        assert_eq!(idee, option("R3", 10_150)?);
        Ok(())
    }

    #[test]
    fn gleicher_schluss_nach_entscheidung_und_kosten_fuer_ganze_stuecke() -> Result<(), String> {
        let isin = Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?;
        let f = fenster(&isin, 2_718)?;
        let k = belege::auswahl("R2", isin, Cent(2_750));
        let frueh = f.probe(&k, zeit(10, 10)?)?;
        let spaet = f.probe(&k, Boerse::Xetra.schluss(tag(10)?).ok_or(RECHNUNG)?)?;
        assert_eq!(frueh.einstieg, tag(10)?);
        assert_eq!(spaet.einstieg, tag(11)?);
        assert_eq!(spaet.stueck, 12);
        assert_eq!(spaet.kosten_bp, Some(101));
        let mut teuer = k;
        teuer.limit = Cent(40_000);
        let ausgelassen = f.probe(&teuer, zeit(10, 10)?)?;
        assert_eq!((ausgelassen.stueck, ausgelassen.kosten_bp), (0, None));
        assert!(matches!(ausgelassen.ausgang, Ausgang::Bar(_)));
        Ok(())
    }

    #[test]
    fn ohne_beleg_kein_nullertrag_und_stopp_erst_am_folgeschluss() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let mut f = fenster(&isin, 10_000)?;
        let k = belege::auswahl("R2", isin.clone(), Cent(10_100));
        let jetzt = zeit(10, 10)?;
        f.bis = tag(11)?;
        assert!(matches!(f.probe(&k, jetzt)?.ausgang, Ausgang::Offen(_)));
        f.bis = tag(18)?;
        f.markt.preise.remove(&(tag(11)?, isin.clone()));
        assert!(matches!(f.probe(&k, jetzt)?.ausgang, Ausgang::Offen(_)));
        f.markt.preise.insert(
            (tag(11)?, isin),
            Preis::aus_cent(Cent(9_000)).ok_or(RECHNUNG)?,
        );
        assert_eq!(
            f.probe(&k, jetzt)?.ausgang,
            Ausgang::Verkauft {
                tag: tag(14)?,
                netto: Cent(-330)
            }
        );
        Ok(())
    }
}
