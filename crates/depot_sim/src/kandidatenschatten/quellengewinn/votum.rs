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

/// Nur Entscheidungen in der Reihenfolge Votum, Bindung, Kaufbeleg gelten.
/// Ein einziger Durchlauf über den vor dem Stichtag bekannten Journalabschnitt.
/// Spätere Antworten können einen Kauf nicht nachträglich in die Probe bringen.
pub(super) fn lesen(
    zeilen: &[(Datum, String, String)],
) -> BTreeMap<(Datum, u64), BTreeMap<String, Wahl>> {
    type Antworten = Option<BTreeMap<String, Wahl>>;
    let mut vorab = BTreeMap::<(Datum, &str), Antworten>::new();
    let mut gebunden = BTreeMap::<(Datum, u64), Antworten>::new();
    let mut aus = BTreeMap::new();
    for (tag, wer, text) in zeilen {
        match wer.as_str() {
            VORAB => {
                let mut f = text.split_whitespace();
                let (Some("v1"), Some(key), Some(q), Some(w), None) =
                    (f.next(), f.next(), f.next(), f.next(), f.next())
                else {
                    continue;
                };
                let eintrag = vorab
                    .entry((*tag, key))
                    .or_insert_with(|| Some(BTreeMap::new()));
                let Some(wahl) = Wahl::lies(w) else {
                    *eintrag = None;
                    continue;
                };
                if let Some(antworten) = eintrag
                    && antworten.insert(q.to_owned(), wahl).is_some()
                {
                    *eintrag = None;
                }
            }
            BINDUNG => {
                let Some((nr, key)) = text.strip_prefix("v1 ").and_then(|s| s.split_once(' '))
                else {
                    continue;
                };
                let Ok(nr) = nr.parse::<u64>() else { continue };
                if key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
                    let voten = vorab.remove(&(*tag, key)).flatten();
                    gebunden
                        .entry((*tag, nr))
                        .and_modify(|b| *b = None)
                        .or_insert(voten);
                }
            }
            crate::belegrang::KAUFBELEG => {
                if let Some(nr) = text
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse::<u64>().ok())
                    && let Some(Some(voten)) = gebunden.remove(&(*tag, nr))
                {
                    aus.insert((*tag, nr), voten);
                }
            }
            _ => {}
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quellengewinn_verlangt_eindeutiges_votum_vor_bindung_und_kauf() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 6, 1).ok_or("Tag")?;
        let key = "a".repeat(64);
        let antwort = (tag, VORAB.to_owned(), format!("v1 {key} probe bar"));
        let bindung = (tag, BINDUNG.to_owned(), format!("v1 1 {key}"));
        let kauf = (
            tag,
            crate::belegrang::KAUFBELEG.to_owned(),
            "1 Dachs 1".to_owned(),
        );
        let probe = |zeilen: &[&(Datum, String, String)]| {
            let zeilen: Vec<_> = zeilen.iter().map(|z| (*z).clone()).collect();
            lesen(&zeilen).remove(&(tag, 1))
        };
        let vorab = probe(&[&antwort, &bindung, &kauf]).ok_or("Vergleich fehlt")?;
        assert_eq!(vorab.get("probe"), Some(&Wahl::Bar));
        assert!(probe(&[&bindung, &antwort, &kauf]).is_none());
        assert!(probe(&[&antwort, &kauf, &bindung]).is_none());
        assert!(probe(&[&antwort, &antwort, &bindung, &kauf]).is_none());
        assert!(probe(&[&antwort, &bindung, &bindung, &kauf]).is_none());
        let fremd = (tag, BINDUNG.to_owned(), format!("v1 1 {}", "b".repeat(64)));
        assert!(probe(&[&antwort, &fremd, &kauf]).is_none());
        assert_eq!(probe(&[&antwort, &bindung, &kauf, &antwort]), Some(vorab));
        Ok(())
    }
}
