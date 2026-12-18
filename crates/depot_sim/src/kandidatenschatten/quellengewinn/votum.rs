//! Die optionale Antwort der Erstmeinung ist reine Messung. Der Berater
//! kennt das Original. Seine Einschätzung ist also kein Blindversuch.
use std::collections::BTreeMap;

use depot_journal::{Journal, Stand};
use depot_kern::{Datum, Isin, Topf, Vorschlag, abdruck::sha256_hex};

use crate::Tag;
use crate::lauf::{LaufFehler, journal};

const VORAB: &str = "Quellenvotum";
const BINDUNG: &str = "Quellenbindung";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wahl {
    Bar,
    Gleich,
}

/// Eine zitierte Ereignisnummer steht für den Wegfall ihrer gesamten Quelle.
pub type Voten = BTreeMap<Isin, BTreeMap<usize, Wahl>>;

impl Wahl {
    pub fn lies(wort: &str) -> Option<Self> {
        match wort {
            "bar" => Some(Self::Bar),
            "gleich" => Some(Self::Gleich),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Bar => "bar",
            Self::Gleich => "gleich",
        }
    }
}

// Nur innerhalb derselben Beratung verwendet. Geänderte Ziele, Limit, Stopp,
// Begründung oder Zitate verlieren das Vorabvotum. Keine Freitexte übernehmen.
fn schluessel(v: &Vorschlag, isin: &Isin) -> String {
    sha256_hex(
        format!(
            "v1 {:?} {isin} {:?} {:?} {:?} {:?} {:?} {:?}",
            v.berater,
            v.zielgewichte_bp.get(isin),
            v.limit_bp.get(isin),
            v.stopp_bp.get(isin),
            v.erwartung_bp.get(isin),
            v.belege.get(isin),
            v.begruendung.get(isin)
        )
        .as_bytes(),
    )
}

pub(crate) fn vorab(
    j: &mut Journal,
    tag: &Tag,
    topf: &Topf,
    v: &Vorschlag,
    voten: Voten,
) -> Result<(), LaufFehler> {
    if voten.is_empty()
        || topf.id().berater() != v.berater
        || super::am(j.stand(), tag.datum).is_none()
    {
        return Ok(());
    }
    for (isin, stimmen) in voten {
        if topf.stueck(&isin) != 0 || v.zielgewichte_bp.get(&isin).is_none_or(|bp| *bp <= 0) {
            continue;
        }
        let Some(antworten) = zuordnen(j.stand(), tag, v, &isin, &stimmen) else {
            continue;
        };
        let key = schluessel(v, &isin);
        for (quelle, wahl) in antworten {
            j.begruende(
                tag.datum,
                VORAB,
                &format!("v1 {key} {quelle} {}", wahl.text()),
            )
            .map_err(journal)?;
        }
    }
    Ok(())
}

fn zuordnen(
    stand: &Stand,
    tag: &Tag,
    v: &Vorschlag,
    isin: &Isin,
    stimmen: &BTreeMap<usize, Wahl>,
) -> Option<BTreeMap<String, Wahl>> {
    let bis = stand.wissensstichtag(tag.datum)?;
    let meldungen = stand.nachrichten_bis_stichtag(tag.datum)?;
    let belege = v.belege.get(isin)?;
    let mut aus = BTreeMap::new();
    for (&nr, &wahl) in stimmen {
        if !belege.contains(&nr) {
            return None;
        }
        let quelle = crate::schattenkandidaten::belegquelle(stand, tag, nr, bis, meldungen)?;
        if aus.insert(quelle.to_owned(), wahl).is_some() {
            return None;
        }
    }
    Some(aus)
}

/// Erst vor Versand an genau diesen Kauf binden. Die Nummer ist erst jetzt bekannt.
pub(crate) fn binde(
    j: &mut Journal,
    tag: Datum,
    nr: u64,
    v: &Vorschlag,
    isin: &Isin,
) -> Result<(), LaufFehler> {
    let key = schluessel(v, isin);
    let prefix = format!("v1 {key} ");
    if j.stand()
        .begruendungen()
        .iter()
        .rev()
        .any(|(t, wer, text)| *t == tag && wer == VORAB && text.starts_with(&prefix))
    {
        j.begruende(tag, BINDUNG, &format!("v1 {nr} {key}"))
            .map_err(journal)?;
    }
    Ok(())
}

/// Votum vor Bindung vor Kaufbeleg. Spätere Einträge und Mehrdeutigkeiten
/// können keine Antwort nachliefern.
pub(super) fn lesen(stand: &Stand, tag: Datum, nr: u64) -> Option<BTreeMap<String, Wahl>> {
    let kauf = format!("{nr} ");
    let bindung = format!("v1 {nr} ");
    let zeilen = stand.begruendungen();
    let vorgang = zeilen.iter().enumerate().filter(|(_, (t, _, _))| *t == tag);
    let ende = vorgang
        .clone()
        .find(|(_, (_, wer, text))| wer == crate::belegrang::KAUFBELEG && text.starts_with(&kauf))?
        .0;
    let mut treffer = vorgang
        .clone()
        .take_while(|(i, _)| *i < ende)
        .filter(|(_, (_, wer, text))| wer == BINDUNG && text.starts_with(&bindung));
    let (index, (_, _, text)) = treffer.next()?;
    let key = text.strip_prefix(&bindung)?;
    if treffer.next().is_some() || key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let prefix = format!("v1 {key} ");
    let mut aus = BTreeMap::new();
    for (_, (_, wer, text)) in vorgang.take_while(|(i, _)| *i < index) {
        if wer == VORAB
            && let Some(s) = text.strip_prefix(&prefix)
        {
            let (q, w) = s.split_once(' ')?;
            if aus.insert(q.to_owned(), Wahl::lies(w)?).is_some() {
                return None;
            }
        }
    }
    Some(aus)
}
