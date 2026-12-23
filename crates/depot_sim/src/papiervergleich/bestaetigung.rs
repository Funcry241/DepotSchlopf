//! Nur für v3. Die Reihenfolge gilt innerhalb eines abgeschlossenen Laufs.
use super::{Belege, Datum, Depot, Kauf, Steuerbeleg};
use crate::schattenkandidaten::Kandidat;
use std::{cmp::Reverse, collections::BTreeSet};

fn netto(k: &Kandidat) -> Option<i64> {
    let a = k.kaufkalkulation?;
    a.erwartung_brutto_bp?.checked_sub(a.modellkosten_bp?)
}

pub(super) fn ordne(ideen: &mut Vec<Kandidat>) {
    // Die Laufnummer ist die Journalposition. Auch negative belegte Werte
    // stehen vor einer fehlenden Prognose. Bei völligem Gleichstand bleibt
    // der erste Beleg mit seinem eigenen Limit und Zeitpunkt erhalten.
    ideen.sort_by(|a, b| {
        let rang = |k: &Kandidat| (k.tag, k.lauf, Reverse(k.ziel_bp), Reverse(netto(k)));
        rang(a).cmp(&rang(b)).then_with(|| a.isin.cmp(&b.isin))
    });
    let mut gesehen = BTreeSet::new();
    ideen.retain(|k| gesehen.insert((k.tag, k.lauf, k.isin.clone())));
}

impl Depot {
    // Nur am ersten erreichbaren Schluss. Der anschließende Tageslauf
    // zählt den heutigen Tag ab, danach bleiben fünf weitere Handelstage.
    pub(super) fn bestaetige(&mut self, k: &Kauf) {
        if let Some(p) = self.positionen.get_mut(&k.isin)
            && !p.ausstieg
        {
            p.rest = k.dauer.saturating_add(1);
        }
    }

    pub(super) fn vorschlag_v3(
        &mut self,
        markt: &Belege,
        tag: Datum,
        k: &Kauf,
    ) -> Result<String, String> {
        if self
            .steuerbelege
            .iter()
            .rev()
            .take_while(|b| match b {
                Steuerbeleg::Kauf(t, ..) | Steuerbeleg::Verkauf(t, ..) => *t == tag,
                Steuerbeleg::Fondsschluss(..) => false,
            })
            .any(|b| matches!(b, Steuerbeleg::Verkauf(_, id, _) if id == &k.isin))
        {
            return Ok("Verkauf am selben Schluss".into());
        }
        self.vorschlag(markt, tag, k)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{P, Versuch, belege};
    use super::*;
    use crate::schattenkandidaten::{Kaufkalkulation, Phase};
    use depot_kern::{Cent, Isin, Preis, TopfId, Zeitpunkt};

    const DTE: &str = "DE0005557508";
    const MBG: &str = "DE0007100000";
    const SAP: &str = "DE0007164600";
    const SIE: &str = "DE0007236101";

    fn tag(t: u8) -> Result<Datum, String> {
        Datum::neu(2026, 12, t).ok_or_else(|| "Datum".into())
    }
    fn idee(id: &str, ziel_bp: i64) -> Result<Kandidat, String> {
        Ok(Kandidat {
            tag: tag(10)?,
            lauf: Some(1),
            topf: TopfId::A,
            phase: Phase::Gemeinsam,
            isin: Isin::neu(id).map_err(|e| format!("{e:?}"))?,
            ziel_bp,
            stueck: Some(1),
            limit: Some(Cent(10_100)),
            stopp_bp: None,
            plan: None,
            bereit_ab: Zeitpunkt::frankfurt(tag(10)?, 10, 0, 0),
            kaufkalkulation: None,
        })
    }

    #[test]
    fn netto_vor_isin_und_doppelte_ziele_nur_je_lauf() -> Result<(), String> {
        let mut a = idee(DTE, 500)?;
        let mut b = idee(SAP, 500)?;
        let prognose = |brutto, kosten| {
            Some(Kaufkalkulation {
                erwartung_brutto_bp: Some(brutto),
                modellkosten_bp: Some(kosten),
            })
        };
        a.kaufkalkulation = prognose(200, 120);
        b.kaufkalkulation = prognose(150, 30);
        let mut c = idee(DTE, 500)?;
        c.topf = TopfId::B;
        c.kaufkalkulation = prognose(150, 30);
        let mut spaeter = a.clone();
        spaeter.lauf = Some(2);
        spaeter.ziel_bp = 4000;
        let mut ziele = vec![a, spaeter.clone(), idee(MBG, 500)?, b.clone(), c.clone()];
        ordne(&mut ziele);
        assert_eq!(ziele, vec![c, b, idee(MBG, 500)?, spaeter]);
        Ok(())
    }

    fn kurse(m: &mut Belege, t: Datum, preis: i64) -> Result<(), String> {
        for id in [P.etf_isin, DTE, MBG, SAP, SIE] {
            m.preise.insert(
                (t, idee(id, 500)?.isin),
                Preis::aus_cent(Cent(preis)).ok_or("Kurs")?,
            );
        }
        Ok(())
    }

    #[test]
    fn acht_tage_siemens_vorn_ohne_umschlag() -> Result<(), String> {
        let mut m = Belege::default();
        let mut v = Versuch::default();
        let mut ideen = vec![
            idee(DTE, 500)?,
            idee(MBG, 500)?,
            idee(SAP, 500)?,
            idee(SIE, 4000)?,
        ];
        ordne(&mut ideen);
        for d in [10, 11, 14, 15, 16, 17, 18, 21] {
            let t = tag(d)?;
            kurse(&mut m, t, 10_000)?;
            for reihe in ["R2", "R3"] {
                for k in ideen.iter().take(if reihe == "R2" { 4 } else { 3 }) {
                    m.kaeufe.entry(t).or_default().push(belege::auswahl(
                        reihe,
                        k.isin.clone(),
                        k.limit.ok_or("Limit")?,
                    ));
                }
            }
            let z = v.tag(&m, t)?.ok_or("Tag")?;
            for w in [z.forschung, z.mechanisch] {
                assert_eq!(w.steuerbelege.len(), if d == 10 { 3 } else { 0 });
            }
            for depot in [&v.forschung, &v.mechanisch] {
                assert_eq!(depot.positionen.len(), 3);
                assert!(depot.positionen.contains_key(&idee(SIE, 4000)?.isin));
                assert!(!depot.positionen.contains_key(&idee(SAP, 500)?.isin));
            }
        }
        Ok(())
    }

    #[test]
    fn frist_ab_letzter_bestaetigung_archiv_bleibt_fest() -> Result<(), String> {
        let mut m = Belege::default();
        let (mut v, mut alt) = (Versuch::default(), Versuch::alt());
        let id = idee(SIE, 4000)?.isin;
        for d in [10, 11, 14, 15, 16, 17, 18] {
            let t = tag(d)?;
            kurse(&mut m, t, 10_000)?;
            for reihe in ["R2", "R3"] {
                if d <= 11 {
                    m.kaeufe.entry(t).or_default().push(belege::auswahl(
                        reihe,
                        id.clone(),
                        Cent(10_100),
                    ));
                }
            }
            v.tag(&m, t)?;
            alt.tag(&m, t)?;
            for depot in [&v.forschung, &v.mechanisch] {
                assert_eq!(depot.positionen.contains_key(&id), d < 18);
            }
            for depot in [&alt.forschung, &alt.mechanisch] {
                assert_eq!(depot.positionen.contains_key(&id), d < 17);
            }
        }
        Ok(())
    }

    #[test]
    fn bestaetigung_am_fristtag_nur_in_der_passenden_reihe() -> Result<(), String> {
        let mut m = Belege::default();
        let mut v = Versuch::default();
        let id = idee(SIE, 4000)?.isin;
        for d in [10, 11, 14, 15, 16, 17] {
            let t = tag(d)?;
            kurse(&mut m, t, 10_000)?;
            if d == 10 {
                for reihe in ["R2", "R3"] {
                    m.kaeufe.entry(t).or_default().push(belege::auswahl(
                        reihe,
                        id.clone(),
                        Cent(10_100),
                    ));
                }
            }
            if d == 17 {
                // Kein neuer Kauf. Auch ein inzwischen niedrigeres Limit ist ein Ziel.
                m.kaeufe
                    .entry(t)
                    .or_default()
                    .push(belege::auswahl("R2", id.clone(), Cent(9_000)));
            }
            v.tag(&m, t)?;
        }
        assert_eq!(v.forschung.positionen.get(&id).map(|p| p.rest), Some(5));
        assert!(v.mechanisch.positionen.is_empty());
        Ok(())
    }

    #[test]
    fn stopp_trotz_bestaetigung_kein_sofortiger_rueckkauf() -> Result<(), String> {
        let mut m = Belege::default();
        let mut v = Versuch::default();
        let id = idee(SIE, 4000)?.isin;
        for d in [10, 11, 14] {
            let t = tag(d)?;
            kurse(&mut m, t, if d == 10 { 10_000 } else { 9_000 })?;
            for reihe in ["R2", "R3"] {
                m.kaeufe.entry(t).or_default().push(belege::auswahl(
                    reihe,
                    id.clone(),
                    Cent(10_100),
                ));
            }
            v.tag(&m, t)?;
            for depot in [&v.forschung, &v.mechanisch] {
                assert_eq!(
                    depot.positionen.get(&id).map(|p| p.ausstieg),
                    match d {
                        10 => Some(false),
                        11 => Some(true),
                        _ => None,
                    }
                );
            }
        }
        Ok(())
    }
}
