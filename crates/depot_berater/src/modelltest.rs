//! Ein einmalig bestätigtes Angebot, ohne Handelslauf und ohne Folgefragen.
use depot_berater::{Https, KiBerater, SPERRDATEI};
use depot_journal::{Journal, KiZweck, kasse::modelltest, ki_einstellungen};
use depot_kern::{BeraterId, Datum, Universum, modelle::Modellwahl};
use depot_sim::Berater;
use std::path::Path;

const STAND: &str = "Stand geändert. Öffne die KI-Einstellungen erneut.";

pub(super) fn lauf(daten: &Path, id: &str) -> Result<(), String> {
    let tag = super::heute().ok_or("Datum fehlt.")?;
    let (nr, plan) = Journal::pruefe_lesend(&daten.join("journal.txt"), |s| {
        (
            s.ki().buchungen().len(),
            modelltest::bestaetigt(s.ki(), tag, id),
        )
    })
    .map_err(|_| "Journal nicht verfügbar.")?;
    let plan = plan.ok_or(STAND)?;
    println!(
        "Modelltest · {} Kombinationen · höchstens {}",
        plan.wahlen.len(),
        plan.maximum
    );
    for wer in [BeraterId::Dachs, BeraterId::Maus] {
        if plan.wahlen.iter().any(|w| w.modell().berater() == wer)
            && super::schluessel(wer).is_none()
        {
            return Err("Ein benötigter API-Schlüssel fehlt.".into());
        }
    }
    for (i, w) in plan.wahlen.iter().enumerate() {
        println!("{} · {}", w.modell().name(), w.denktiefe().name());
        einzel(
            daten,
            tag,
            nr.checked_add(i).ok_or(STAND)?,
            plan.wahlen.get(i..).ok_or(STAND)?,
        )?;
    }
    Ok(())
}

fn einzel(daten: &Path, tag: Datum, nr: usize, rest: &[Modellwahl]) -> Result<(), String> {
    let w = *rest.first().ok_or(STAND)?;
    let wer = w.modell().berater();
    let mut j =
        Journal::oeffnen(&daten.join("journal.txt")).map_err(|_| "Journal nicht verfügbar.")?;
    let stand = j.stand();
    if stand.seit_abschluss() != 0
        || stand.papier_halt().is_some()
        || stand.ki().buchungen().len() != nr
        || modelltest::nachweise(stand.ki()).contains(&w)
    {
        return Err(STAND.into());
    }
    let e = ki_einstellungen::lesen(daten)?;
    let paket = ki_einstellungen::budget_laden_mit_stand(daten, stand)
        .map_err(|_| "Papierbudget nicht prüfbar.")?
        .paket;
    let zyklus = depot_sim::tagnummer(tag).ok_or(STAND)?;
    modelltest::pruefe(stand.ki(), tag, zyklus, e, paket, rest)
        .map_err(|g| format!("Aufruf- oder Kostengrenze: {g:?}"))?;
    let mut profil = match wer {
        BeraterId::Dachs => e.dachs,
        BeraterId::Maus => e.maus,
    };
    profil.auswahl = w;
    let mut berater = KiBerater::neu(
        wer,
        super::schluessel(wer),
        Https::neu(),
        Universum::neu(Vec::new()),
        daten.join(SPERRDATEI),
    )
    .mit_einstellung(profil)?
    .mit_protokoll(daten.join(depot_journal::anbieter::DATEI), super::jetzt)
    .fuer_simulation();
    super::update_bestaetigt(daten)?;
    depot_journal::bereichshalt::pruefe(daten, daten)?;
    if super::heute() != Some(tag)
        || !berater.angebunden()
        || daten.join(SPERRDATEI).try_exists().unwrap_or(true)
    {
        return Err("Datum, Anbieter oder Kostenschutz blockiert den Test.".into());
    }
    let erlaubnis = j
        .reserviere_mit_einstellung(wer, tag, zyklus, KiZweck::Simulation, Some(profil))
        .map_err(|_| "Reservierung abgelehnt.")?;
    berater.modelltest(erlaubnis);
    let beleg = berater
        .aufruf()
        .ok_or("Aufrufbeleg fehlt. Reservierung bleibt bestehen.")?;
    j.belege_ki_aufruf(&beleg)
        .map_err(|_| "Aufruf nicht verbucht.")?;
    let abrechnung = berater
        .abrechnung()
        .ok_or("Abrechnung offen. Reservierung bleibt bestehen.")?;
    j.rechne_ki_ab(&abrechnung)
        .map_err(|_| "Abrechnung nicht verbucht.")?;
    let ki = j.stand().ki();
    let kosten = ki.buchungen().get(nr).ok_or(STAND)?.reserviert;
    println!("Abgerechnet · {kosten}");
    if !modelltest::nachweise(ki).contains(&w) {
        return Err("Kein passender Antwortbeleg. Auswahl bleibt gesperrt.".into());
    }
    println!("Kombination wählbar.");
    Ok(())
}
