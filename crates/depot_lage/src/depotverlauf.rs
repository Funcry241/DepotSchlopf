//! Historische Depotbewertung aus abgeschlossenen Papiertagen und belegten Kursen.

use std::collections::{BTreeMap, BTreeSet};

use depot_journal::{KursBeleg, Stand};
use depot_kern::liste::Wert;
use depot_kern::{Cent, Datum, Herkunft, Isin, Kurse, Rundung, Topf, TopfId, Zeitpunkt};
use depot_sim::{AUSWAHL, ERSATZKURS};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tagespunkt {
    pub tag: Datum,
    /// Bei alten Abschlüssen ohne Stichtag gilt zusätzlich zur Journalgrenze das Tagesende.
    pub wissen: Option<Zeitpunkt>,
    pub belege: BTreeMap<Isin, KursBeleg>,
    pub wertpapiere: Option<Cent>,
    pub bargeld: Option<Cent>,
    pub gesamt: Option<Cent>,
    pub grund: Option<String>,
    pub kurstage: Vec<Datum>,
    pub kursbezug: BTreeMap<Isin, Datum>,
    pub ersatz: Vec<Isin>,
    pub topfwerte: BTreeMap<TopfId, Cent>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zeitraum {
    Monat,
    DreiMonate,
    Jahr,
    Alles,
}

impl Zeitraum {
    pub fn aus_abfrage(text: &str) -> Self {
        match text {
            "1m" => Self::Monat,
            "3m" => Self::DreiMonate,
            "1j" => Self::Jahr,
            _ => Self::Alles,
        }
    }

    pub fn als_abfrage(self) -> &'static str {
        match self {
            Self::Monat => "1m",
            Self::DreiMonate => "3m",
            Self::Jahr => "1j",
            Self::Alles => "alles",
        }
    }

    /// Erster Tag, einschließlich. Fehlt der Kalendertag, gilt das Monatsende.
    pub fn ab(self, heute: Datum) -> Option<Datum> {
        let monate = match self {
            Self::Monat => 1,
            Self::DreiMonate => 3,
            Self::Jahr => 12,
            Self::Alles => return None,
        };
        let (jahr, monat) = match heute.monat().checked_sub(monate) {
            Some(m) if m >= 1 => (heute.jahr(), m),
            _ => (
                heute.jahr().checked_sub(1)?,
                heute.monat().checked_add(12)?.checked_sub(monate)?,
            ),
        };
        (1..=heute.tag())
            .rev()
            .find_map(|t| Datum::neu(jahr, monat, t))
    }
}

pub fn depotverlauf(stand: &Stand, werte: &[Wert]) -> Vec<Tagespunkt> {
    ausschnitt(stand, werte, |_| true)
}

pub(crate) fn ausschnitt(
    stand: &Stand,
    werte: &[Wert],
    enthaelt: impl Fn(Datum) -> bool,
) -> Vec<Tagespunkt> {
    let mut ersatz = BTreeMap::<Datum, BTreeSet<Isin>>::new();
    let mut abgelehnt = BTreeSet::new();
    for (tag, wer, grund) in stand.begruendungen() {
        if wer == "Daten"
            && grund.starts_with("Zyklus ")
            && grund.ends_with("niemand wird gefragt, kein Auftrag")
        {
            abgelehnt.insert(*tag);
        }
        if wer == AUSWAHL
            && let Some((isin, _)) = grund
                .strip_prefix(ERSATZKURS)
                .and_then(|text| text.split_once(" · "))
            && let Ok(isin) = Isin::neu(isin)
        {
            ersatz.entry(*tag).or_default().insert(isin);
        }
    }
    stand
        .tagesschluesse()
        .iter()
        .filter(|(tag, _)| enthaelt(*tag))
        .map(|(tag, toepfe)| {
            let mut punkt = punkt(
                stand,
                werte,
                *tag,
                toepfe,
                &ersatz.remove(tag).unwrap_or_default(),
            );
            if abgelehnt.contains(tag) && punkt.gesamt.is_some() {
                punkt.wertpapiere = None;
                punkt.gesamt = None;
                punkt.grund = Some("Kursprüfung am Tag fehlgeschlagen".into());
                punkt.kurstage.clear();
                punkt.kursbezug.clear();
                punkt.belege.clear();
                punkt.topfwerte.clear();
            }
            punkt
        })
        .collect()
}

pub(crate) fn stichtag(stand: &Stand, tag: Datum) -> Option<Zeitpunkt> {
    stand
        .wissensstichtag(tag)
        .or_else(|| Zeitpunkt::frankfurt(tag, 23, 59, 59))
}

/// Der ältere der beiden Journalabschnitte begrenzt die Auswahl auch bei rückdatierten Nachträgen.
/// Nur ein ausdrücklich protokollierter Ersatz darf vom regulären Bezugstag abweichen.
pub(crate) fn abschlusskurse<'a>(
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

pub(crate) fn kurse<'a>(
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

fn punkt(
    stand: &Stand,
    werte: &[Wert],
    tag: Datum,
    toepfe: &BTreeMap<TopfId, Topf>,
    ersatz: &BTreeSet<Isin>,
) -> Tagespunkt {
    let bargeld = toepfe
        .values()
        .try_fold(Cent::NULL, |summe, topf| summe.checked_add(topf.bargeld()));
    let mut punkt = Tagespunkt {
        tag,
        wissen: stand.wissensstichtag(tag),
        belege: BTreeMap::new(),
        wertpapiere: None,
        bargeld,
        gesamt: None,
        grund: None,
        kurstage: Vec::new(),
        kursbezug: BTreeMap::new(),
        ersatz: ersatz.iter().cloned().collect(),
        topfwerte: BTreeMap::new(),
    };
    let Some(bargeld) = bargeld else {
        punkt.grund = Some("Rechenfehler beim Bargeld".into());
        return punkt;
    };
    if toepfe.is_empty() {
        punkt.bargeld = None;
        punkt.grund = Some("Keine Topfbestände belegt".into());
        return punkt;
    }
    let gehalten: BTreeSet<_> = toepfe
        .values()
        .flat_map(|t| t.positionen().keys())
        .collect();
    let ausserhalb: Vec<_> = gehalten
        .iter()
        .filter(|i| !werte.iter().any(|w| w.isin == ***i))
        .map(ToString::to_string)
        .collect();
    if !ausserhalb.is_empty() {
        punkt.grund = Some(format!(
            "{}, nicht mehr in der Beobachtungsliste",
            ausserhalb.join(", ")
        ));
        return punkt;
    }
    let auswahl = abschlusskurse(stand, tag, werte, ersatz).and_then(|belege| {
        let mut fehlt = Vec::new();
        for isin in &gehalten {
            if let Some(&b) = belege.get(*isin) {
                punkt.belege.insert((*isin).clone(), b.clone());
            } else {
                fehlt.push(crate::depot::name(werte, isin.als_str()));
            }
        }
        if !fehlt.is_empty() {
            return Err(format!(
                "Kurs fehlte oder war gesperrt für {}",
                fehlt.join(", ")
            ));
        }
        kurse(
            stichtag(stand, tag).ok_or("Stichtag fehlt")?,
            punkt.belege.values(),
        )
    });
    let kurse = match auswahl {
        Ok(kurse) => kurse,
        Err(grund) => {
            punkt.grund = Some(grund);
            return punkt;
        }
    };
    punkt.kursbezug = gehalten
        .into_iter()
        .filter_map(|isin| Some((isin.clone(), kurse.eintrag(isin)?.handelstag())))
        .collect();
    punkt.kurstage = punkt.kursbezug.values().copied().collect();
    punkt.kurstage.sort_unstable();
    punkt.kurstage.dedup();

    punkt.topfwerte = toepfe
        .iter()
        .filter_map(|(&id, topf)| {
            topf.wert_gerundet(&kurse, Rundung::Ab)
                .map(|wert| (id, wert))
        })
        .collect();
    punkt.gesamt = (punkt.topfwerte.len() == toepfe.len())
        .then(|| {
            punkt
                .topfwerte
                .values()
                .try_fold(Cent::NULL, |summe, &wert| summe.checked_add(wert))
        })
        .flatten();
    punkt.wertpapiere = punkt.gesamt.and_then(|wert| wert.checked_sub(bargeld));
    if punkt.wertpapiere.is_none() {
        punkt.gesamt = None;
        punkt.grund = Some("Rechenfehler bei der Bewertung".into());
    }
    punkt
}

/// Die Punkte ab `ab` (einschließlich), in der Reihenfolge aus `depotverlauf`.
pub fn im_zeitraum(punkte: &[Tagespunkt], ab: Option<Datum>) -> &[Tagespunkt] {
    let i = ab.map_or(0, |ab| punkte.partition_point(|p| p.tag < ab));
    punkte.get(i..).unwrap_or_default()
}
