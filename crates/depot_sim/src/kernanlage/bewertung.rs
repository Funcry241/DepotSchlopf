//! Gemeinsame Schlusskursauswahl für Analyse und Papierlauf.
use depot_journal::{KursBeleg, Stand};
use depot_kern::{Datum, Herkunft, Isin, Kurse, Zeitpunkt, liste::Wert};
use std::collections::{BTreeMap, BTreeSet};
pub fn stichtag(stand: &Stand, tag: Datum) -> Option<Zeitpunkt> {
    stand
        .wissensstichtag(tag)
        .or_else(|| Zeitpunkt::frankfurt(tag, 23, 59, 59))
}

/// Der ältere der beiden Journalabschnitte begrenzt die Auswahl auch bei rückdatierten Nachträgen.
/// Nur ein ausdrücklich protokollierter Ersatz darf vom regulären Bezugstag abweichen.
pub fn abschlusskurse<'a>(
    stand: &'a Stand,
    tag: Datum,
    werte: &[Wert],
    ersatz: &BTreeSet<Isin>,
) -> Result<BTreeMap<&'a Isin, &'a KursBeleg>, String> {
    let bis = stichtag(stand, tag).ok_or("Stichtag fehlt")?;
    let morgen = stand
        .wissensstichtag(tag)
        .is_some_and(depot_kern::liste::morgenlauf);
    let schluss = stand.schlussbeleg(tag).ok_or("Abschluss fehlt")?;
    let belege = stand.kurse_bis_stichtag(tag).map_or(schluss.kurse, |k| {
        if k.len() < schluss.kurse.len() {
            k
        } else {
            schluss.kurse
        }
    });
    let sperren = depot_journal::splitverdacht::aktiv(stand, Some(bis));
    let erwartet: BTreeMap<_, _> = werte
        .iter()
        .filter(|w| !sperren.contains_key(&w.isin))
        .filter_map(|w| {
            let datum = if morgen {
                w.boerse.bezugstag(tag)?
            } else {
                tag
            };
            Some((
                &w.isin,
                if ersatz.contains(&w.isin) {
                    w.boerse.bezugstag(datum)?
                } else {
                    datum
                },
            ))
        })
        .collect();
    let mut auswahl = BTreeMap::new();
    for b in belege {
        if b.abruf() <= bis
            && b.kurs().herkunft() == Herkunft::Quelle
            && erwartet.get(b.isin()) == Some(&b.kurs().handelstag())
        {
            auswahl.insert(b.isin(), b);
        }
    }
    Ok(auswahl)
}

pub fn kurse<'a>(
    bis: Zeitpunkt,
    belege: impl Iterator<Item = &'a KursBeleg>,
) -> Result<Kurse, String> {
    Kurse::mit_abrufen(
        bis,
        belege
            .map(|b| (b.isin().clone(), b.kurs().clone(), b.abruf()))
            .collect(),
    )
    .map_err(|_| "Kursbelege widersprüchlich".into())
}
