//! Reine Zusatzrechnung zum bereits erreichten R0-Stichtag. Kein Schreiben
//! ins Messprotokoll und kein Eingang in die gemeinsame Prüfung.
use std::collections::BTreeSet;

use depot_journal::Stand;
use depot_kern::{
    Cent, Datum, TopfId, Zeitpunkt,
    liste::{als_universum, beobachtungsliste},
};

use super::{Belege, Depot, RECHNUNG, XETRA, belege::forschung};
use crate::schattenkandidaten::{Phase, beratungslaeufe, kandidaten, phasenbelege};

#[derive(Debug, PartialEq, Eq)]
pub struct Einzelstand {
    pub netto: Cent,
    pub kosten: Cent,
    pub ohne_erstmeinung: usize,
    pub letzte_luecke: Option<Datum>,
}

pub fn messen(
    stand: &Stand,
    start: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
    topf: TopfId,
) -> Result<Einzelstand, String> {
    if start > bis || bis > jetzt.frankfurt_tag().ok_or(RECHNUNG)? || !XETRA.handelstag(bis) {
        return Err(RECHNUNG.into());
    }
    let mut markt = Belege::preisstand(stand, start, jetzt);
    markt.kosten_erfassen(stand, start, Some(topf.berater()));
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .filter(|l| (start..=bis).contains(&l.tag))
        .map(|l| (l.tag, l.lauf))
        .collect();
    let phasen: BTreeSet<_> = phasenbelege(stand)
        .into_iter()
        .filter(|p| {
            p.topf == topf && p.phase == Phase::Erstmeinung && laeufe.contains(&(p.tag, p.lauf))
        })
        .map(|p| (p.tag, p.lauf))
        .collect();
    let tage = phasen.iter().map(|p| p.0).collect();
    let werte = beobachtungsliste().map_err(|_| "Beobachtungsliste fehlt")?;
    let universum = als_universum(&werte);
    for k in kandidaten(stand).into_iter().filter(|k| {
        k.topf == topf
            && k.phase == Phase::Erstmeinung
            && k.lauf.is_some_and(|l| phasen.contains(&(k.tag, l)))
    }) {
        if let Ok((bereit, kauf)) = forschung(&k, &universum)
            && bereit <= jetzt
        {
            markt.einplanen(bereit, kauf);
        }
    }
    nachrechnen(&markt, start, bis, &tage)
}

fn nachrechnen(
    markt: &Belege,
    mut tag: Datum,
    bis: Datum,
    tage: &BTreeSet<Datum>,
) -> Result<Einzelstand, String> {
    let mut depot = Depot::default();
    let mut kosten = Cent::NULL;
    let mut ohne_erstmeinung = 0_usize;
    let mut letzte_luecke = None;
    loop {
        kosten = kosten.checked_add(markt.kosten(tag)?).ok_or(RECHNUNG)?;
        depot.ausstiege(markt, tag, "R2", &mut Vec::new())?;
        // Kein neuer Vorschlag bei einer Lücke. Bereits vorgemerkte Limits,
        // Haltefristen und Schutzstopps bleiben wie in R2 wirksam.
        for kauf in markt.kaeufe.get(&tag).into_iter().flatten() {
            depot.vorschlag(markt, tag, kauf)?;
        }
        if depot_kern::liste::handelstag(tag) && !tage.contains(&tag) {
            ohne_erstmeinung = ohne_erstmeinung.saturating_add(1);
            letzte_luecke = Some(tag);
        }
        if XETRA.handelstag(tag) {
            let wert = depot.bewerten(markt, tag, kosten)?;
            if tag == bis {
                return Ok(Einzelstand {
                    netto: wert.netto,
                    kosten,
                    ohne_erstmeinung,
                    letzte_luecke,
                });
            }
        }
        tag = tag.plus_tage(1).filter(|t| *t <= bis).ok_or(RECHNUNG)?;
    }
}

#[cfg(test)]
mod tests {
    use super::super::START;
    use super::*;
    use depot_journal::{Journal, KiZweck, KursBeleg};
    use depot_kern::{BeraterId, Herkunft, Isin, Kurs};

    fn probe(
        name: &str,
        test: impl FnOnce(&mut Journal, Datum, Zeitpunkt) -> Result<(), String>,
    ) -> Result<(), String> {
        let ort = std::env::temp_dir().join(format!("depot-einzel-{name}-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let tag = Datum::neu(2026, 12, 17).ok_or("Tag")?;
        let jetzt = Zeitpunkt::frankfurt(tag, 23, 0, 0).ok_or("Zeit")?;
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let ergebnis = test(&mut j, tag, jetzt);
        drop(j);
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
        ergebnis
    }

    #[test]
    fn erstideen_bleiben_auch_ohne_gemeinsamen_kauf_getrennt() -> Result<(), String> {
        probe("ideen", |j, tag, jetzt| {
            let zeit = Zeitpunkt::frankfurt(tag, 12, 0, 0).ok_or("Zeit")?;
            let schluss = XETRA.schluss(tag).ok_or("Schluss")?;
            j.begruende(tag, "Schattenberatung", "v1 Beginn 1 0")
                .map_err(|e| format!("{e:?}"))?;
            for (topf, code, limit) in [("A", "DE0007164600", 10100), ("B", "DE0005557508", 9900)] {
                let isin = Isin::neu(code).map_err(|e| format!("{e:?}"))?;
                let kurs = Kurs::neu(Cent(10_000), "EUR", tag, schluss, Herkunft::Quelle)
                    .map_err(|e| format!("{e:?}"))?;
                let beleg = KursBeleg::neu("test", schluss, b"Kurs", isin, kurs)?;
                j.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
                let text = format!(
                    "v2 1 {topf} Erstmeinung {code} 3500 6 {limit} - - - {}",
                    zeit.sekunden()
                );
                j.begruende(tag, "Schattenkandidat", &text)
                    .map_err(|e| format!("{e:?}"))?;
                j.begruende(tag, "Schattenphase", &format!("v1 1 {topf} Erstmeinung"))
                    .map_err(|e| format!("{e:?}"))?;
            }
            j.begruende(tag, "Schattenberatung", "v1 Ende 1 0")
                .map_err(|e| format!("{e:?}"))?;
            let d = messen(j.stand(), tag, tag, jetzt, TopfId::A)?;
            let m = messen(j.stand(), tag, tag, jetzt, TopfId::B)?;
            assert!(d.netto < START);
            assert_eq!(m.netto, START);
            assert_eq!((d.letzte_luecke, m.letzte_luecke), (None, None));
            Ok(())
        })
    }

    #[test]
    fn eigene_kosten_auch_bei_fehlender_erstmeinung() -> Result<(), String> {
        probe("kosten", |j, tag, jetzt| {
            let mut gesamt = Cent::NULL;
            for (wer, topf, token) in [
                (BeraterId::Maus, TopfId::B, 110),
                (BeraterId::Dachs, TopfId::A, 410),
            ] {
                let rechnung = j
                    .reserviere_fuer(wer, tag, 1, KiZweck::Erstmeinung)
                    .map_err(|e| format!("{e:?}"))?
                    .abrechnung(token, 40)
                    .ok_or("Kosten")?;
                j.rechne_ki_ab(&rechnung).map_err(|e| format!("{e:?}"))?;
                let w = messen(j.stand(), tag, tag, jetzt, topf)?;
                assert_eq!(w.kosten, rechnung.kosten());
                assert_eq!(w.netto, START.checked_sub(w.kosten).ok_or(RECHNUNG)?);
                assert_eq!(w.letzte_luecke, Some(tag));
                gesamt = gesamt.checked_add(w.kosten).ok_or(RECHNUNG)?;
            }
            let mut markt = Belege::default();
            markt.kosten_erfassen(j.stand(), tag, None);
            assert_eq!(markt.kosten(tag)?, gesamt);
            Ok(())
        })
    }
}
