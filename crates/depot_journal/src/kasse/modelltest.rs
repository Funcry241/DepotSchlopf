//! Kostenpflichtige Verbindungsproben im Papierbereich. Dieselben Belege entscheiden
//! über die Auswahl, die Anzeige und die Prüfung vor dem Versand.
use super::{KiBudgetPaket, KiDeckel, KiGrenzen, KiKontobereich, KiStand, KiZweck};
use depot_kern::modelle::{KiEinstellungen, Modell, Modellwahl};
use depot_kern::{BeraterId, Cent, Datum};
use depot_ki::Sperre;
use std::fmt::Write;

pub const GUENSTIG: Cent = Cent(2);
pub const SYSTEM: &str = "Technischer Modelltest. Antworte nur mit OK.";
pub fn bisher(modell: Modell) -> bool {
    matches!(
        modell,
        Modell::Sonnet55 | Modell::Opus55 | Modell::Terra61 | Modell::Sol62
    )
}

// Keine neue Auswahl auf Basis von Listenpreis, Reservierung oder abgelehnter Anfrage.
pub fn nachweise(stand: &KiStand) -> Vec<Modellwahl> {
    let mut belegt = Vec::new();
    for (nr, b) in stand.buchungen().iter().enumerate() {
        let Some(w) = stand.modellwahl(nr) else {
            continue;
        };
        let m = w.modell();
        let anbieter = match b.berater {
            BeraterId::Maus => "openai",
            BeraterId::Dachs => "anthropic",
        };
        if !bisher(m)
            && !belegt.contains(&w)
            && m.berater() == b.berater
            && stand.buchungsbereich(nr) == Some(KiKontobereich::Papier)
            && matches!(stand.buchungsbeleg(nr), Some((_, true)))
            && stand.aufruf(nr).is_some_and(|a| {
                a.ergebnis == crate::KiAufrufErgebnis::Beantwortet
                    && a.antwort.is_some()
                    && a.anbieter == anbieter
                    && m.passt_meldung(&a.modell)
                    && a.token_ein.is_some_and(|n| n > 0)
                    && a.token_aus.is_some_and(|n| n > 0)
            })
        {
            belegt.push(w);
        }
    }
    belegt
}

pub fn freigegeben(w: Modellwahl, belegt: &[Modellwahl]) -> bool {
    bisher(w.modell()) || belegt.contains(&w)
}

/// Die Bestätigung bindet die genaue Liste, Tageskennung, Buchungszahl und Kosten.
/// Auch nach einem abgelehnten Aufruf ist ein altes Formular damit verbraucht.
#[derive(Debug)]
pub struct Angebot {
    pub wahlen: Vec<Modellwahl>,
    pub maximum: Cent,
    /// Öffentlich berechenbar. Erkennt veraltete Angebote. Herkunft und Formular-Token prüft der Dienst separat.
    pub kennung: String,
}

pub fn offen(belegt: &[Modellwahl]) -> impl Iterator<Item = Modellwahl> + '_ {
    [BeraterId::Dachs, BeraterId::Maus]
        .into_iter()
        .flat_map(|wer| Modell::fuer_berater(wer).iter().copied())
        .flat_map(|m| {
            m.stufen()
                .iter()
                .filter_map(move |&t| Modellwahl::neu(m.berater(), m, t))
        })
        .filter(|&w| !freigegeben(w, belegt))
}

pub fn angebot(
    belegt: &[Modellwahl],
    nr: usize,
    tag: Datum,
    einzel: Option<Modellwahl>,
) -> Option<Angebot> {
    let mut wahlen = Vec::new();
    let mut maximum = Cent::NULL;
    let mut text = format!("{tag}:{nr}:{}", einzel.is_some());
    for w in offen(belegt) {
        let preis = KiDeckel::fuer_modell(w.modell()).hoechstkosten()?;
        if einzel.map_or(preis <= GUENSTIG, |ziel| w == ziel) {
            wahlen.push(w);
            maximum = maximum.checked_add(preis)?;
            write!(
                text,
                "|{}:{}:{}",
                w.modell().kennung(),
                w.denktiefe().kennung(),
                preis.0
            )
            .ok()?;
        }
    }
    if wahlen.is_empty() {
        return None;
    }
    Some(Angebot {
        wahlen,
        maximum,
        kennung: depot_kern::abdruck::sha256_hex(text.as_bytes()),
    })
}

/// Im Paket pro Frankfurter Tag nur ein Versuch je Kombination. Eine Wiederholung
/// braucht einen eigenen Einzelklick. Der Nachweis für die Modellwahl bleibt getrennt.
pub fn sammelangebot(ki: &KiStand, tag: Datum, belegt: &[Modellwahl]) -> Option<Angebot> {
    let vorlage = depot_kern::abdruck::sha256_hex(SYSTEM.as_bytes());
    let mut auslassen = belegt.to_vec();
    for (nr, b) in ki.buchungen().iter().enumerate() {
        if b.datum == tag
            && ki.buchungsbereich(nr) == Some(KiKontobereich::Papier)
            && matches!(ki.buchungsbeleg(nr), Some((KiZweck::Simulation, _)))
            // Nach einem Abbruch zwischen Reservierung und Beleg ist der Versand unklar.
            && ki.aufruf(nr).is_none_or(|a| a.vorlage == vorlage)
            && let Some(w) = ki.modellwahl(nr)
        {
            auslassen.push(w);
        }
    }
    angebot(&auslassen, ki.buchungen().len(), tag, None)
}

pub fn bestaetigt(ki: &KiStand, tag: Datum, kennung: &str) -> Option<Angebot> {
    let belegt = nachweise(ki);
    let nr = ki.buchungen().len();
    sammelangebot(ki, tag, &belegt)
        .filter(|a| a.kennung == kennung)
        .or_else(|| {
            offen(&belegt).find_map(|ziel| {
                angebot(&belegt, nr, tag, Some(ziel)).filter(|a| a.kennung == kennung)
            })
        })
}

/// Vor dem ersten Versand alle Höchstbeträge durchspielen. Jede echte Reservierung
/// prüft danach erneut, auch wenn zwischenzeitlich das Budget geändert wurde.
pub fn pruefe(
    ki: &KiStand,
    tag: Datum,
    zyklus: u32,
    e: KiEinstellungen,
    paket: KiBudgetPaket,
    wahlen: &[Modellwahl],
) -> Result<(), Sperre> {
    let mut k = ki.clone();
    for &w in wahlen {
        let wer = w.modell().berater();
        let limit = match wer {
            BeraterId::Dachs => e.dachs,
            BeraterId::Maus => e.maus,
        }
        .max_aufrufe;
        let papier = KiKontobereich::Papier;
        let heute = k
            .buchungen()
            .iter()
            .enumerate()
            .filter(|(i, b)| {
                b.datum == tag && b.berater == wer && k.buchungsbereich(*i) == Some(papier)
            })
            .count();
        if heute >= limit {
            return Err(Sperre::TagVoll);
        }
        let zweck = KiZweck::Simulation;
        let (buchung, deckel) = super::naechste_fuer(&k, tag, zyklus, zweck, w)?;
        // Zusätzlich zum Simulationsbudget gilt der normale Tagesrahmen.
        depot_ki::pruefe(
            &KiGrenzen::standard(),
            &deckel,
            k.buchungen(),
            wer,
            tag,
            zyklus,
        )?;
        k.pruefe_bereichsbudget(papier, &buchung, paket)?;
        k.speichere_buchung(buchung, zweck, Some(w), papier);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KiAufruf, KiAufrufErgebnis};

    #[test]
    fn sammeltest_bindet_auswahl_kosten_und_tag() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 22).ok_or("Tag")?;
        let plan = angebot(&[], 0, tag, None).ok_or("Angebot")?;
        assert_eq!((plan.wahlen.len(), plan.maximum), (11, Cent(22)));
        assert!(
            plan.wahlen
                .iter()
                .all(|w| matches!(w.modell(), Modell::Luna6 | Modell::Haiku55))
        );
        let teuer = offen(&[])
            .find(|w| w.modell() == Modell::Astra63)
            .ok_or("Astra")?;
        let einzel = angebot(&[], 0, tag, Some(teuer)).ok_or("Einzeltest")?;
        assert_eq!(einzel.maximum, Cent(104));
        let ki = KiStand::default();
        assert_eq!(
            bestaetigt(&ki, tag, &einzel.kennung)
                .ok_or("Kennung")?
                .wahlen,
            [teuer]
        );
        assert!(bestaetigt(&ki, tag, "falsch").is_none());
        assert!(bestaetigt(&ki, tag.plus_tage(1).ok_or("Folgetag")?, &plan.kennung).is_none());
        let mut e = KiEinstellungen::default();
        let mut p = KiBudgetPaket::default();
        assert!(pruefe(&ki, tag, 1, e, p, &plan.wahlen).is_ok());
        e.maus.max_aufrufe = 0;
        assert_eq!(
            pruefe(&ki, tag, 1, e, p, &plan.wahlen),
            Err(Sperre::TagVoll)
        );
        p.maus = crate::ki_einstellungen::KiBudgetAufteilung::neu(Cent(11), Cent::NULL)
            .ok_or("Budget")?;
        assert_eq!(
            pruefe(&ki, tag, 1, KiEinstellungen::default(), p, &plan.wahlen),
            Err(Sperre::MonatsbudgetErschoepft)
        );
        assert!(ki.buchungen().is_empty());
        Ok(())
    }

    #[test]
    fn nur_abgerechnete_papierantwort_entsperrt_genau_eine_stufe() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 22).ok_or("Tag")?;
        let mut ki = KiStand::default();
        let plan = angebot(&[], 0, tag, None).ok_or("Angebot")?;
        let w = *plan.wahlen.first().ok_or("Wahl")?;
        let zweck = KiZweck::Simulation;
        let (b, _) =
            super::super::naechste_fuer(&ki, tag, 1, zweck, w).map_err(|g| format!("{g:?}"))?;
        ki.speichere_buchung(b, zweck, Some(w), KiKontobereich::Papier);
        assert!(bestaetigt(&ki, tag, &plan.kennung).is_none());
        assert!(
            !sammelangebot(&ki, tag, &[])
                .ok_or("Offene Reservierung")?
                .wahlen
                .contains(&w)
        );
        ki.aufrufe.insert(
            0,
            KiAufruf {
                nr: 0,
                anbieter: "anthropic".into(),
                modell: w.modell().kennung().into(),
                vorlage: "a".repeat(64),
                frage: Some("b".repeat(64)),
                antwort: Some("c".repeat(64)),
                token_ein: Some(1),
                token_aus: Some(1),
                ergebnis: KiAufrufErgebnis::Beantwortet,
            },
        );
        assert!(nachweise(&ki).is_empty());
        ki.abgerechnet.insert(0);
        let belegt = nachweise(&ki);
        assert_eq!(belegt, [w]);
        assert!(angebot(&belegt, 1, tag, Some(w)).is_none());
        let rest = angebot(&belegt, 1, tag, None).ok_or("Rest")?;
        assert_eq!((rest.wahlen.len(), rest.maximum), (10, Cent(20)));
        ki.bereiche.fill(KiKontobereich::Echt);
        assert!(nachweise(&ki).is_empty());
        ki.bereiche.fill(KiKontobereich::Papier);
        ki.aufrufe.get_mut(&0).ok_or("Aufruf")?.ergebnis = KiAufrufErgebnis::Abgelehnt;
        assert!(nachweise(&ki).is_empty());
        // Eine normale Simulation mit anderer Vorlage bleibt ohne Einfluss.
        assert_eq!(
            sammelangebot(&ki, tag, &[]).ok_or("Alle")?.wahlen,
            plan.wahlen
        );
        ki.aufrufe.get_mut(&0).ok_or("Aufruf")?.vorlage =
            depot_kern::abdruck::sha256_hex(SYSTEM.as_bytes());
        let paket = sammelangebot(&ki, tag, &[]).ok_or("Paket")?;
        assert_eq!(paket.wahlen, rest.wahlen);
        assert_eq!(paket.maximum, Cent(20));
        assert!(bestaetigt(&ki, tag, &paket.kennung).is_some());
        assert!(
            bestaetigt(
                &ki,
                tag,
                &angebot(&[], 1, tag, None).ok_or("Veraltet")?.kennung
            )
            .is_none()
        );
        let einzel = angebot(&[], 1, tag, Some(w)).ok_or("Einzeltest")?;
        assert_eq!(
            bestaetigt(&ki, tag, &einzel.kennung)
                .ok_or("Wiederholung")?
                .wahlen,
            [w]
        );
        assert_eq!(
            sammelangebot(&ki, tag.plus_tage(1).ok_or("Tag")?, &[])
                .ok_or("Folgetag")?
                .wahlen,
            plan.wahlen
        );
        Ok(())
    }
}
