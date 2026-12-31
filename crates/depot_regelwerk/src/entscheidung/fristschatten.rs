//! Reine Gegenprobe zum Vorrang der Fristverkäufe. Ohne Auftragskennung und ohne Genehmigung.
use super::{
    Befund, Cent, Eingabe, Isin, Kaufbudget, Richtung, freiwillig_aus, frischer_kurs,
    frist_kandidaten, pruefe_vorschlag, sammle_kandidaten,
};
use std::collections::BTreeSet;

#[derive(Debug)]
pub struct Kaufidee {
    pub isin: Isin,
    pub stueck: u64,
    pub limit: Cent,
    pub gebuehr: Cent,
}

#[derive(Debug, Default)]
pub struct Vergleich {
    pub ideen: Vec<Kaufidee>,
    pub befunde: Vec<Befund>,
}

/// Prüft nur die ausdrücklich vorgeschlagenen Zukäufe. Die tatsächlichen Fristverkäufe
/// gehen mit ihrer ganzen Belastung in die gemeinsame Rechnung ein. Ein fehlender
/// Pflichtkurs oder eine unvollständige Fristliste lässt die gesamte Gegenprobe offen.
pub fn vergleiche(e: &Eingabe<'_>, frei: Cent, faellig: &BTreeSet<Isin>) -> Option<Vergleich> {
    let g = e.grenzen;
    if faellig.is_empty()
        || e.halt
        || e.topf
            .positionen()
            .keys()
            .any(|i| frischer_kurs(g, e.kurse, i).is_none())
    {
        return None;
    }
    let topfwert = e.topf.wert_exakt(e.kurse)?;
    if topfwert.fein() <= 0 {
        return None;
    }
    let mut verkaeufe = frist_kandidaten(g, e.topf, e.kurse, faellig);
    if verkaeufe.len() != faellig.len() {
        return None;
    }
    let mut vergleich = Vergleich::default();
    let mut v = e.vorschlag?.clone();
    v.park = None;
    v.zielgewichte_bp.retain(|i, _| !faellig.contains(i));
    let ziele = match pruefe_vorschlag(e, &v, Kaufbudget::Bargeld, &mut vergleich.befunde) {
        Ok(z) => z,
        Err(grund) => {
            vergleich.befunde.push(Befund::VorschlagVerworfen(grund));
            return Some(vergleich);
        }
    };
    let mut kandidaten = sammle_kandidaten(e, &ziele, topfwert, faellig, &mut vergleich.befunde)?;
    kandidaten.retain(|k| k.richtung == Richtung::Kauf);
    let mut kaeufe = Vec::new();
    freiwillig_aus(
        e,
        Kaufbudget::Fristschatten(frei.min(e.topf.bargeld())),
        topfwert,
        kandidaten,
        &mut verkaeufe,
        &mut kaeufe,
        &mut vergleich.befunde,
    )?;
    for k in kaeufe {
        vergleich.ideen.push(Kaufidee {
            gebuehr: g.gebuehren().fuer(k.volumen(g)?)?,
            limit: k.limit(g)?,
            stueck: k.stueck,
            isin: k.isin,
        });
    }
    Some(vergleich)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::{
        BeraterId, Datum, Grenzen, Herkunft, Instrument, InstrumentArt, Kurs, Kurse, Topf, TopfId,
        Universum, Vorschlag, Zeitpunkt,
    };
    use std::collections::BTreeMap;

    const A: &str = "DE0007164600";
    const B: &str = "DE0008404005";
    const C: &str = "DE000BASF111";
    const D: &str = "DE000BAY0017";
    const E: &str = "DE0007236101";

    fn isin(s: &str) -> Result<Isin, String> {
        Isin::neu(s).map_err(|e| format!("{e:?}"))
    }

    fn probe(
        bestand: &[&str],
        frist: &[&str],
        ziele: &[(&str, i64)],
        frei: i64,
    ) -> Result<Vergleich, String> {
        let tag = Datum::neu(2026, 11, 17).ok_or("Tag")?;
        let zeit = Zeitpunkt::neu(tag, 12, 0, 0).ok_or("Zeit")?;
        let kurs = Kurs::neu(Cent(10_000), "EUR", tag, zeit, Herkunft::Simulation)
            .map_err(|e| format!("{e:?}"))?;
        let mut kurse = Vec::new();
        let mut instrumente = Vec::new();
        for s in [A, B, C, D, E] {
            kurse.push((isin(s)?, kurs.clone()));
            instrumente.push(Instrument {
                isin: isin(s)?,
                name: s.into(),
                art: InstrumentArt::Aktie,
            });
        }
        let kurse = Kurse::neu(zeit, kurse).map_err(|e| format!("{e:?}"))?;
        let mut topf = Topf::neu(TopfId::A, Cent(500_000)).map_err(|e| format!("{e:?}"))?;
        for s in bestand {
            topf.setze_bestand(isin(s)?, 10);
        }
        let mut v = Vorschlag {
            erwartung_bp: BTreeMap::new(),
            limit_bp: BTreeMap::new(),
            stopp_bp: BTreeMap::new(),
            berater: BeraterId::Dachs,
            zielgewichte_bp: BTreeMap::new(),
            begruendung: BTreeMap::new(),
            belege: BTreeMap::new(),
            park: None,
        };
        for (s, bp) in ziele {
            v.zielgewichte_bp.insert(isin(s)?, *bp);
        }
        let faellig = frist.iter().map(|s| isin(s)).collect::<Result<_, _>>()?;
        let eingabe = Eingabe {
            grenzen: &Grenzen::standard(),
            universum: &Universum::neu(instrumente),
            topf: &topf,
            kurse: &kurse,
            vorschlag: Some(&v),
            halt: false,
            vor_valuta: &[],
        };
        vergleiche(&eingabe, Cent(frei), &faellig).ok_or_else(|| "Gegenprobe fehlt".into())
    }

    #[test]
    fn erst_der_bestand_im_folgelauf_gibt_einen_platz_frei() -> Result<(), String> {
        let blockiert = probe(&[A, B, C, D], &[A], &[(E, 1_000)], 500_000)?;
        assert!(blockiert.ideen.is_empty());
        assert!(
            blockiert
                .befunde
                .contains(&Befund::PositionsgrenzeErreicht(isin(E)?))
        );
        // A ist inzwischen tatsächlich verkauft. Die nächste fällige Position B zählt weiter.
        let spaeter = probe(&[B, C, D], &[B], &[(E, 1_000)], 500_000)?;
        assert_eq!(spaeter.ideen.len(), 1);
        Ok(())
    }

    #[test]
    fn kaufeinfall_auf_faelligen_wert_und_erwarteter_erloes_sind_gesperrt() -> Result<(), String> {
        assert!(probe(&[A], &[A], &[(A, 4_000)], 500_000)?.ideen.is_empty());
        assert!(probe(&[A], &[A], &[(B, 1_500)], 0)?.ideen.is_empty());
        Ok(())
    }

    #[test]
    fn zwei_kaeufe_teilen_bargeld_gebuehren_und_reserven() -> Result<(), String> {
        let einzeln = probe(&[A], &[A], &[(B, 2_000)], 130_000)?;
        assert_eq!(einzeln.ideen.first().map(|k| k.stueck), Some(12));
        let zusammen = probe(&[A], &[A], &[(B, 2_000), (C, 2_000)], 130_000)?;
        assert_eq!(zusammen.ideen.len(), 1);
        let idee = zusammen.ideen.first().ok_or("Idee")?;
        let genau = idee
            .limit
            .mal_stueck(idee.stueck)
            .and_then(|v| v.checked_add(idee.gebuehr))
            .and_then(|v| v.checked_add(idee.gebuehr))
            .ok_or("Bedarf")?;
        let knapp = probe(&[A], &[A], &[(B, 2_000)], genau.0.saturating_sub(1))?;
        assert_eq!(knapp.ideen.first().map(|k| k.stueck), Some(11));
        Ok(())
    }

    #[test]
    fn verkaufsverlust_mindert_kaufgrenze_und_verkaeufe_belegen_orderzahl() -> Result<(), String> {
        let grenze = probe(&[A], &[A], &[(B, 4_000)], 500_000)?;
        assert!(grenze.ideen.first().is_some_and(|k| k.stueck < 24));
        assert!(
            grenze
                .befunde
                .contains(&Befund::KaufgrenzeGekuerzt(isin(B)?))
        );
        let vier = probe(&[A, B, C, D], &[A, B, C, D], &[(E, 1_000)], 500_000)?;
        assert!(vier.ideen.is_empty());
        assert!(vier.befunde.contains(&Befund::OrderLimitErreicht(isin(E)?)));
        let umschlag = probe(&[A, B, C], &[A, B, C], &[(D, 4_000), (E, 4_000)], 500_000)?;
        assert!(
            umschlag
                .befunde
                .iter()
                .any(|b| matches!(b, Befund::UmschlagGekuerzt { .. }))
        );
        Ok(())
    }
}
