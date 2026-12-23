//! Rein beschreibende Nachrechnung bis zum letzten belegten Tag der Hauptmessung.
//! Keine Rückwirkung auf Protokoll, Urteil oder die gemeinsam getroffenen Entscheidungen.
use std::collections::BTreeSet;

use depot_journal::Stand;
use depot_kern::{
    Cent, Datum, TopfId, Zeitpunkt,
    liste::{als_universum, beobachtungsliste, boersen},
};

use super::{Belege, Depot, RECHNUNG, Wert, belege};
use crate::schattenkandidaten::{Phase, beratungslaeufe, phasenbelege, vergleichsziele};

#[derive(Debug)]
pub struct Einzelstand {
    pub wert: Wert,
    pub luecken: Vec<Datum>,
}

pub fn nachrechnen(
    stand: &Stand,
    topf: TopfId,
    start: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
) -> Result<Einzelstand, String> {
    if bis < start || jetzt.frankfurt_tag().is_none_or(|tag| bis > tag) {
        return Err(RECHNUNG.into());
    }
    let mut markt = Belege::preisstand(stand, start, jetzt);
    markt.kosten_erfassen(stand, start, Some(topf));
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .filter(|l| (start..=bis).contains(&l.tag))
        .map(|l| (l.tag, l.lauf))
        .collect();
    // Eine belegte leere Erstmeinung ist eine Entscheidung für Bargeld.
    let phasen: BTreeSet<_> = phasenbelege(stand)
        .into_iter()
        .filter(|p| {
            p.topf == topf && p.phase == Phase::Erstmeinung && laeufe.contains(&(p.tag, p.lauf))
        })
        .map(|p| (p.tag, p.lauf))
        .collect();
    let werte = beobachtungsliste().map_err(|_| "Beobachtungsliste fehlt")?;
    let universum = als_universum(&werte);
    let mut ideen: Vec<_> = vergleichsziele(stand)
        .into_iter()
        .filter(|k| {
            k.topf == topf
                && k.phase == Phase::Erstmeinung
                && k.lauf.is_some_and(|l| phasen.contains(&(k.tag, l)))
        })
        .collect();
    super::bestaetigung::ordne(&mut ideen);
    for k in ideen {
        if let Ok((bereit, kauf)) = belege::forschung(&k, &universum)
            && bereit <= jetzt
        {
            markt.einplanen(bereit, kauf);
        }
    }
    let tage: BTreeSet<_> = phasen.into_iter().map(|(tag, _)| tag).collect();
    let mut depot = Depot::default();
    let mut luecken = Vec::new();
    let mut tag = start;
    let mut ki = Cent::NULL;
    let plaetze = boersen();
    loop {
        ki = ki.checked_add(markt.kosten(tag)?).ok_or(RECHNUNG)?;
        // Auch bei einer Lücke bleiben bereits ausgelöste Käufe, Stopps und Fristen gültig.
        for k in markt.kaeufe.get(&tag).into_iter().flatten() {
            depot.bestaetige(k);
        }
        depot.ausstiege(&markt, tag, "R2", &mut Vec::new())?;
        for kauf in markt.kaeufe.get(&tag).into_iter().flatten() {
            depot.vorschlag_v3(&markt, tag, kauf)?;
        }
        if plaetze.iter().any(|b| b.handelstag(tag)) && !tage.contains(&tag) {
            luecken.push(tag);
        }
        if super::XETRA.handelstag(tag) {
            let wert = depot.bewerten(&markt, tag, ki)?;
            if tag == bis {
                return Ok(Einzelstand { wert, luecken });
            }
        }
        tag = tag.plus_tage(1).filter(|t| *t <= bis).ok_or(RECHNUNG)?;
    }
}
