//! Belegte Bewegungen über die letzten 21 Handelstage eines Werts.

use std::collections::BTreeMap;

use depot_journal::{KursBeleg, Stand};
use depot_kern::{Datum, Herkunft, Isin, Zeitpunkt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verlauf {
    ZuWenig,
    Da {
        t1_bp: i64,
        t5_bp: i64,
        t20_bp: i64,
        unter_hoch_bp: i64,
        ueber_tief_bp: i64,
        /// Streuung und kleinste Tagesrendite in Basispunkten, nur als Hinweis.
        schwankung: Option<(i64, i64)>,
    },
}

pub fn kursverlauf(stand: &Stand, isin: &Isin, bis: Datum, wissen: Zeitpunkt) -> Verlauf {
    berechne(kurse_zum_wissensstand(stand, wissen), isin, bis, wissen).unwrap_or(Verlauf::ZuWenig)
}

fn kurse_zum_wissensstand(stand: &Stand, wissen: Zeitpunkt) -> &[KursBeleg] {
    wissen
        .in_frankfurt()
        .filter(|(tag, ..)| stand.wissensstichtag(*tag) == Some(wissen))
        .and_then(|(tag, ..)| stand.kurse_bis_stichtag(tag))
        .unwrap_or_else(|| stand.kurse())
}

fn berechne(
    kursbelege: &[KursBeleg],
    isin: &Isin,
    bis: Datum,
    wissen: Zeitpunkt,
) -> Option<Verlauf> {
    let boerse = depot_kern::liste::boerse_von(isin)?;
    let fremdwaehrung = boerse.waehrung() == "USD";
    let vergleichbar = |tag| !fremdwaehrung || !depot_kern::boerse::target_geschlossen(tag);
    let mut tag = bis;
    while !vergleichbar(tag) {
        tag = boerse.bezugstag(tag)?;
    }
    let mut tage = vec![tag];
    while tage.len() < 21 {
        tag = boerse.bezugstag(tag)?;
        if vergleichbar(tag) {
            tage.push(tag);
        }
    }
    let mut belege = BTreeMap::new();
    for beleg in kursbelege.iter().filter(|b| {
        b.isin() == isin
            && b.abruf() <= wissen
            && b.kurs().herkunft() == Herkunft::Quelle
            && b.kurs().handelstag() >= tag
            && b.kurs().handelstag() <= bis
    }) {
        let tag = beleg.kurs().handelstag();
        if boerse.handelstag(tag) {
            let eintrag = belege
                .entry(tag)
                .or_insert((beleg.abruf(), beleg.kurs().preis()));
            if beleg.abruf() >= eintrag.0 {
                *eintrag = (beleg.abruf(), beleg.kurs().preis());
            }
        }
    }
    let preise: Vec<_> = tage
        .iter()
        .map(|tag| belege.get(tag).map(|(_, preis)| *preis))
        .collect::<Option<_>>()?;
    let aktuell = *preise.first()?;
    let bewegung = |basis| rendite(aktuell, basis);
    let hoch = *preise.iter().max()?;
    let tief = *preise.iter().min()?;
    Some(Verlauf::Da {
        t1_bp: bewegung(*preise.get(1)?)?,
        t5_bp: bewegung(*preise.get(5)?)?,
        t20_bp: bewegung(*preise.get(20)?)?,
        unter_hoch_bp: bewegung(hoch)?.checked_neg()?,
        ueber_tief_bp: bewegung(tief)?,
        schwankung: schwankung(&preise),
    })
}

fn rendite(aktuell: depot_kern::Preis, basis: depot_kern::Preis) -> Option<i64> {
    if basis.fein() <= 0 {
        return None;
    }
    let differenz = i128::from(aktuell.fein()).checked_sub(i128::from(basis.fein()))?;
    i64::try_from(
        differenz
            .checked_mul(10_000)?
            .checked_div(i128::from(basis.fein()))?,
    )
    .ok()
}

// Neuester Kurs zuerst. Die vollständigen 20 Tagesrenditen bilden die Grundgesamtheit.
// σ = √(n Σr² − (Σr)²) / n. Erst das Ergebnis auf ganze Basispunkte runden.
fn schwankung(preise: &[depot_kern::Preis]) -> Option<(i64, i64)> {
    if preise.len() != 21 {
        return None;
    }
    let mut summe = 0_i128;
    let mut quadrate = 0_i128;
    let mut minimum = i64::MAX;
    for paar in preise.windows(2) {
        let r = rendite(*paar.first()?, *paar.last()?)?;
        minimum = minimum.min(r);
        let wert = i128::from(r);
        summe = summe.checked_add(wert)?;
        quadrate = quadrate.checked_add(wert.checked_mul(wert)?)?;
    }
    let zaehler = quadrate
        .checked_mul(20)?
        .checked_sub(summe.checked_mul(summe)?)?;
    let sigma = zaehler.checked_isqrt()?.checked_add(10)?.checked_div(20)?;
    Some((i64::try_from(sigma).ok()?, minimum))
}

/// Kurzfristige Veränderung, auch bei weniger als 21 belegten Börsentagen.
pub(crate) fn kurzbewegung(
    stand: &Stand,
    isin: &Isin,
    kurs: &depot_kern::Kurs,
    wissen: Zeitpunkt,
    tage: u8,
) -> Option<i64> {
    let boerse = depot_kern::liste::boerse_von(isin)?;
    let fremdwaehrung = boerse.waehrung() == "USD";
    let mut bis = kurs.handelstag();
    if fremdwaehrung && depot_kern::boerse::target_geschlossen(bis) {
        return None;
    }
    for _ in 0..tage {
        bis = boerse.bezugstag(bis)?;
        while fremdwaehrung && depot_kern::boerse::target_geschlossen(bis) {
            bis = boerse.bezugstag(bis)?;
        }
    }
    let basis = kurse_zum_wissensstand(stand, wissen)
        .iter()
        .filter(|b| {
            b.isin() == isin
                && b.abruf() <= wissen
                && b.kurs().handelstag() == bis
                && b.kurs().herkunft() == Herkunft::Quelle
        })
        .max_by_key(|b| b.abruf())?
        .kurs()
        .preis();
    kurs.preis().checked_sub(basis)?.in_bp_von(basis)
}

pub(crate) fn fuer_lage(
    stand: &Stand,
    kurse: &depot_kern::Kurse,
    universum: &depot_kern::Universum,
    lauf_tag: Datum,
) -> Vec<(Isin, Verlauf)> {
    let wissen = stand
        .wissensstichtag(lauf_tag)
        .unwrap_or_else(|| kurse.stand());
    let kursbelege = stand
        .kurse_bis_stichtag(lauf_tag)
        .unwrap_or_else(|| stand.kurse());
    universum
        .isins()
        .into_iter()
        .map(|isin| {
            let bis = kurse
                .eintrag(&isin)
                .map(depot_kern::Kurs::handelstag)
                .or_else(|| depot_kern::liste::boerse_von(&isin)?.bezugstag(lauf_tag));
            let verlauf = bis
                .and_then(|bis| berechne(kursbelege, &isin, bis, wissen))
                .unwrap_or(Verlauf::ZuWenig);
            (isin, verlauf)
        })
        .collect()
}

/// Börsentage nach dem Kaufdatum bis einschließlich des Kursstichtags.
pub fn haltedauer(isin: &Isin, kauf: Datum, bis: Datum) -> Option<u32> {
    let boerse = depot_kern::liste::boerse_von(isin)?;
    let mut tag = bis;
    let mut tage = 0u32;
    if tag < kauf {
        return None;
    }
    while tag > kauf {
        if boerse.handelstag(tag) {
            tage = tage.checked_add(1)?;
        }
        tag = tag.plus_tage(-1)?;
    }
    Some(tage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zwanzig_tagesrenditen_ohne_luecken() -> Result<(), String> {
        use depot_kern::{Cent, Preis};
        let tief = Preis::aus_cent(Cent(10_000)).ok_or("Tief")?;
        let hoch = Preis::aus_cent(Cent(12_500)).ok_or("Hoch")?;
        let mut preise: Vec<_> = [tief, hoch].into_iter().cycle().take(21).collect();
        // Je zehnmal +25 % und −20 %, also Mittel +2,5 % und σ 22,5 %.
        assert_eq!(schwankung(&preise), Some((2250, -2000)));
        assert_eq!(schwankung(&[tief; 21]), Some((0, 0)));
        preise.pop();
        assert_eq!(schwankung(&preise), None);
        Ok(())
    }

    #[test]
    fn haltedauer_zaehlt_boersentage() -> Result<(), String> {
        let sap = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let freitag = Datum::neu(2026, 11, 6).ok_or("Freitag")?;
        let dienstag = Datum::neu(2026, 11, 10).ok_or("Dienstag")?;
        assert_eq!(haltedauer(&sap, freitag, dienstag), Some(2));
        assert_eq!(haltedauer(&sap, dienstag, freitag), None);
        Ok(())
    }

    #[test]
    fn nachgeladene_historie_zaehlt_erst_ab_abruf() -> Result<(), String> {
        use depot_journal::Journal;
        use depot_kern::{Boerse, Cent, Kurs};

        let ordner = std::env::temp_dir().join(format!("depot-kursverlauf-{}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let probe = || -> Result<(), String> {
            let pfad = ordner.join("journal.txt");
            Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
            let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
            let bis = Datum::neu(2026, 11, 13).ok_or("Datum")?;
            let vorher = Zeitpunkt::frankfurt(bis, 18, 0, 0).ok_or("Wissen vorher")?;
            let abruf = Zeitpunkt::frankfurt(bis, 19, 0, 0).ok_or("Abruf")?;
            let mut tag = bis;
            for i in 0_i64..21 {
                let schluss = Boerse::Xetra.schluss(tag).ok_or("Schluss")?;
                let preis = 10_000_i64
                    .checked_sub(i.checked_mul(100).ok_or("Schritt")?)
                    .ok_or("Preis")?;
                let kurs = Kurs::neu(Cent(preis), "EUR", tag, schluss, Herkunft::Quelle)
                    .map_err(|e| format!("{e:?}"))?;
                let beleg = KursBeleg::neu("probe", abruf, b"Historie", isin.clone(), kurs)?;
                journal.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
                tag = Boerse::Xetra.bezugstag(tag).ok_or("Vortag")?;
            }
            assert_eq!(
                kursverlauf(journal.stand(), &isin, bis, vorher),
                Verlauf::ZuWenig
            );
            assert!(matches!(
                kursverlauf(journal.stand(), &isin, bis, abruf),
                Verlauf::Da { t20_bp: 2500, .. }
            ));

            journal
                .belege_wissensstichtag(bis, abruf)
                .map_err(|e| format!("{e:?}"))?;
            let vortag = Boerse::Xetra.bezugstag(bis).ok_or("Vortag")?;
            let schluss = Boerse::Xetra.schluss(vortag).ok_or("Vortagsschluss")?;
            let revision = Kurs::neu(Cent(7_500), "EUR", vortag, schluss, Herkunft::Quelle)
                .map_err(|e| format!("{e:?}"))?;
            let beleg = KursBeleg::neu("probe", abruf, b"Revision", isin.clone(), revision)?;
            journal.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
            let spaeter = Zeitpunkt::frankfurt(bis, 19, 0, 1).ok_or("Späterer Wissensstand")?;
            assert!(matches!(
                kursverlauf(journal.stand(), &isin, bis, abruf),
                Verlauf::Da { t1_bp: 101, .. }
            ));
            assert!(matches!(
                kursverlauf(journal.stand(), &isin, bis, spaeter),
                Verlauf::Da { t1_bp: 3333, .. }
            ));
            let aktuell = journal
                .stand()
                .kurse()
                .first()
                .ok_or("Aktueller Schlusskurs")?
                .kurs();
            assert_eq!(
                kurzbewegung(journal.stand(), &isin, aktuell, abruf, 1),
                Some(101)
            );
            assert_eq!(
                kurzbewegung(journal.stand(), &isin, aktuell, spaeter, 1),
                Some(3333)
            );
            Ok(())
        }();
        std::fs::remove_dir_all(&ordner).map_err(|e| e.to_string())?;
        probe
    }

    #[test]
    fn kursverlauf_ohne_belege() -> Result<(), String> {
        let sap = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let tag = Datum::neu(2026, 11, 13).ok_or("Datum")?;
        let abruf = Zeitpunkt::frankfurt(tag, 18, 0, 0).ok_or("Abruf")?;
        assert_eq!(
            kursverlauf(&Stand::default(), &sap, tag, abruf),
            Verlauf::ZuWenig
        );
        Ok(())
    }
}
