//! Die optionale Antwort der Erstmeinung ist reine Messung. Der Berater
//! kennt das Original. Seine Einschätzung ist also kein Blindversuch.
use std::collections::BTreeMap;

use depot_journal::{Journal, Stand};
use depot_kern::{Datum, Isin, Topf, Vorschlag, abdruck::sha256_hex};

use crate::Tag;
use crate::lauf::{LaufFehler, journal};

const ENTSCHEIDUNG: &str = "Nachrichtenentscheidung";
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
    if topf.id().berater() != v.berater || super::am(j.stand(), tag.datum).is_none() {
        return Ok(());
    }
    if let Some(lauf) = crate::schattenkandidaten::laufkennung(j.stand(), tag.datum) {
        for (isin, bp) in &v.zielgewichte_bp {
            if *bp <= 0 || topf.stueck(isin) != 0 {
                continue;
            }
            if let Some(art) = einfluss(j.stand(), tag, v, isin, voten.get(isin)) {
                j.begruende(
                    tag.datum,
                    ENTSCHEIDUNG,
                    &format!("v1 {lauf} {:?} {isin} {art}", topf.id()),
                )
                .map_err(journal)?;
            }
        }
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

// Die Aussage gilt für die Erstidee. Spätere Änderungen und das tatsächliche
// Kaufvotum bleiben getrennt. Nur vollständige Gegenproben gelten als "gleich".
fn einfluss(
    stand: &Stand,
    tag: &Tag,
    v: &Vorschlag,
    isin: &Isin,
    stimmen: Option<&BTreeMap<usize, Wahl>>,
) -> Option<&'static str> {
    let zeit = stand.wissensstichtag(tag.datum)?;
    let meldungen = stand.nachrichten_bis_stichtag(tag.datum)?;
    let quellen = v
        .belege
        .get(isin)?
        .iter()
        .map(|&nr| crate::schattenkandidaten::belegquelle(stand, tag, nr, zeit, meldungen));
    let antworten = stimmen.and_then(|st| zuordnen(stand, tag, v, isin, st));
    bedeutung(quellen, antworten.as_ref())
}

fn bedeutung<'a>(
    quellen: impl Iterator<Item = Option<&'a str>>,
    antworten: Option<&BTreeMap<String, Wahl>>,
) -> Option<&'static str> {
    let mut zitiert = false;
    let mut gleich = true;
    for quelle in quellen {
        let Some(q) = quelle else {
            gleich = false;
            continue;
        };
        zitiert = true;
        match antworten.and_then(|a| a.get(q)) {
            Some(Wahl::Bar) => return Some("bar"),
            Some(Wahl::Gleich) => (),
            None => gleich = false,
        }
    }
    zitiert.then_some(if gleich { "gleich" } else { "zitiert" })
}

pub(crate) fn wirkung(
    stand: &Stand,
) -> BTreeMap<crate::schattenkandidaten::Kandidatenkennung, &'static str> {
    let mut aus = BTreeMap::new();
    for (tag, _, text) in stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == ENTSCHEIDUNG)
    {
        let Some((kennung, art)) = crate::schattenkandidaten::lies_kaufkennung(*tag, text) else {
            continue;
        };
        let eintrag = match art {
            "bar" => "ohne Quelle bar",
            "gleich" => "ohne Quelle gleich",
            "zitiert" => "nur zitiert",
            _ => continue,
        };
        aus.entry(kennung)
            .and_modify(|wert| *wert = "unbelegt")
            .or_insert(eintrag);
    }
    aus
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
    fn gleich_verlangt_alle_quellen_und_darf_keinen_ungeklaerten_beleg_uebergehen() {
        let antworten =
            BTreeMap::from([("a".to_owned(), Wahl::Gleich), ("b".to_owned(), Wahl::Bar)]);
        let art = |belege: [Option<&str>; 2]| bedeutung(belege.into_iter(), Some(&antworten));
        assert_eq!(art([Some("a"), Some("a")]), Some("gleich"));
        assert_eq!(art([Some("a"), None]), Some("zitiert"));
        assert_eq!(art([Some("a"), Some("c")]), Some("zitiert"));
        assert_eq!(art([Some("a"), Some("b")]), Some("bar"));
        assert_eq!(art([None, None]), None);
    }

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
