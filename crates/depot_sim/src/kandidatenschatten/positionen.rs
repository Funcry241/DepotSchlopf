//! Ausdrückliche Halte- und Verkaufsvorschläge im Papierdepot.

use std::collections::BTreeSet;

use depot_journal::{Journal, Stand, aufloesung::zieltag};
use depot_kern::liste::{boerse_von, papierorder_schluss};
use depot_kern::{Datum, Isin, Rundung, TopfId, Zeitpunkt};

use crate::lauf::{LaufFehler, Zyklus, journal};
use crate::schattenkandidaten::{beratungslaeufe, laufkennung};
use crate::{Antwort, Lage};

use super::{Markt, erloes, markt};

const BELEG: &str = "Schattenpositionsvorschlag";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Richtung {
    Halten,
    Verkaufen,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Positionsthese {
    pub tag: Datum,
    pub topf: TopfId,
    pub isin: Isin,
    pub richtung: Richtung,
    pub(super) lauf: usize,
    pub(super) stueck: u64,
    bereit: Zeitpunkt,
}

impl Positionsthese {
    /// Erster in der Gegenrechnung tatsächlich erreichbarer Handelsschluss.
    pub fn vergleichstag(&self) -> Option<Datum> {
        papierorder_schluss(&self.isin, self.bereit)?.frankfurt_tag()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Positionsstand {
    Offen(Datum),
    NichtBewertbar,
    Bewertet { bis: Datum, vorteil_bp: i64 },
}

#[derive(Debug)]
pub struct Positionszeile {
    pub these: Positionsthese,
    pub kurz: Positionsstand,
    pub mittel: Positionsstand,
    pub lang: Positionsstand,
}

pub(crate) fn belege(
    j: &mut Journal,
    z: &Zyklus<'_>,
    lage: &Lage<'_>,
    antwort: &Antwort,
) -> Result<(), LaufFehler> {
    let Some(bereit) = z
        .uhr
        .and_then(|uhr| uhr())
        .filter(|zeit| *zeit >= lage.kurse.stand())
    else {
        return Ok(());
    };
    let Some(lauf) = laufkennung(j.stand(), lage.datum) else {
        return Ok(());
    };
    let topf = match lage.topf.id() {
        TopfId::A => "A",
        TopfId::B => "B",
    };
    for (isin, stueck) in lage.topf.positionen() {
        let ziel = antwort
            .vorschlag
            .as_ref()
            .and_then(|v| v.zielgewichte_bp.get(isin));
        let halten = antwort
            .halten
            .get(isin)
            .is_some_and(|grund| !grund.trim().is_empty());
        let richtung = match (ziel, halten) {
            (Some(0), false) => "verkaufen",
            (None, true) => "halten",
            (Some(ziel), true)
                if *ziel > 0
                    && crate::ist_gewicht_bp(lage.topf, lage.kurse, isin) == Some(*ziel) =>
            {
                "halten"
            }
            _ => continue,
        };
        j.begruende(
            lage.datum,
            BELEG,
            &format!(
                "v1 {lauf} {topf} {isin} {richtung} {stueck} {}",
                bereit.sekunden()
            ),
        )
        .map_err(journal)?;
    }
    Ok(())
}

pub(super) fn lies(tag: Datum, text: &str) -> Option<Positionsthese> {
    let mut felder = text.split_whitespace();
    if felder.next()? != "v1" {
        return None;
    }
    let lauf = felder.next()?.parse().ok()?;
    let topf = match felder.next()? {
        "A" => TopfId::A,
        "B" => TopfId::B,
        _ => return None,
    };
    let isin = Isin::neu(felder.next()?).ok()?;
    let richtung = match felder.next()? {
        "halten" => Richtung::Halten,
        "verkaufen" => Richtung::Verkaufen,
        _ => return None,
    };
    let stueck = felder.next()?.parse().ok()?;
    let bereit = Zeitpunkt::aus_sekunden(felder.next()?.parse().ok()?)?;
    (stueck > 0 && felder.next().is_none()).then_some(Positionsthese {
        tag,
        topf,
        isin,
        richtung,
        lauf,
        stueck,
        bereit,
    })
}

/// Verkauf heute gegen Bargeld und gegen unverändertes Halten zum Schlusskurs.
pub(super) fn abbau(markt: &Markt<'_>, these: &Positionsthese, tage: u8) -> Option<(i64, i64)> {
    let isin = &these.isin;
    let boerse = boerse_von(isin)?;
    let von = these.vergleichstag()?;
    let bis = zieltag(isin, von, tage)?;
    if these.richtung != Richtung::Verkaufen
        || boerse.schluss(bis)? > markt.jetzt
        || markt.kapitalwechsel(isin, these.tag, bis).is_some()
    {
        return None;
    }
    let kurs = markt.kurs(isin, von)?;
    let basis = kurs.mal_stueck(these.stueck, Rundung::Ab)?;
    let halten = markt
        .kurs(isin, bis)?
        .mal_stueck(these.stueck, Rundung::Ab)?;
    let verkauf = markt.g.papierkurs(boerse, kurs, Rundung::Ab)?;
    let bar = erloes(&markt.g, verkauf, these.stueck).filter(|e| e.0 > 0)?;
    Some((
        bar.checked_sub(basis)?.in_bp_von(basis)?,
        bar.checked_sub(halten)?.in_bp_von(basis)?,
    ))
}

fn positionsstand(markt: &Markt<'_>, these: &Positionsthese, tage: u8) -> Option<Positionsstand> {
    let isin = &these.isin;
    let boerse = boerse_von(isin)?;
    let von = these.vergleichstag()?;
    let bis = zieltag(isin, von, tage)?;
    if boerse.schluss(bis)? > markt.jetzt {
        return Some(Positionsstand::Offen(bis));
    }
    if markt.kapitalwechsel(isin, these.tag, bis).is_some() {
        return None;
    }
    let verkaufserloes = |datum| {
        let kurs = markt
            .g
            .papierkurs(boerse, markt.kurs(isin, datum)?, Rundung::Ab)?;
        erloes(&markt.g, kurs, these.stueck).filter(|e| e.0 > 0)
    };
    let sofort = verkaufserloes(von)?;
    let spaeter = verkaufserloes(bis)?;
    let vorteil_halten = spaeter.checked_sub(sofort)?.in_bp_von(sofort)?;
    let vorteil_bp = match these.richtung {
        Richtung::Halten => vorteil_halten,
        Richtung::Verkaufen => vorteil_halten.checked_neg()?,
    };
    Some(Positionsstand::Bewertet { bis, vorteil_bp })
}

/// Ein Modellvergleich derselben Stückzahl mit Verkauf am ersten bzw. späteren Schluss.
pub fn auswertung(stand: &Stand, von: Datum, bis: Datum, jetzt: Zeitpunkt) -> Vec<Positionszeile> {
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .map(|l| (l.tag, l.lauf))
        .collect();
    let thesen = stand
        .begruendungen()
        .iter()
        .filter(|(tag, wer, _)| wer == BELEG && (von..=bis).contains(tag))
        .filter_map(|(tag, _, text)| lies(*tag, text))
        .filter(|t| t.bereit <= jetzt && laeufe.contains(&(t.tag, t.lauf)));
    zeilen(stand, bis, jetzt, thesen)
}

pub fn im_fallbuch(stand: &Stand, von: Datum, bis: Datum, jetzt: Zeitpunkt) -> Vec<Positionszeile> {
    let thesen = super::fallbuch::positionen(stand)
        .filter(|t| t.bereit <= jetzt && (von..=bis).contains(&t.tag));
    zeilen(stand, bis, jetzt, thesen)
}

fn zeilen(
    stand: &Stand,
    bis: Datum,
    jetzt: Zeitpunkt,
    thesen: impl Iterator<Item = Positionsthese>,
) -> Vec<Positionszeile> {
    let markt = markt(stand, bis, jetzt);
    thesen
        .map(|these| Positionszeile {
            kurz: positionsstand(&markt, &these, 5).unwrap_or(Positionsstand::NichtBewertbar),
            mittel: positionsstand(&markt, &these, 20).unwrap_or(Positionsstand::NichtBewertbar),
            lang: positionsstand(&markt, &these, 60).unwrap_or(Positionsstand::NichtBewertbar),
            these,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use depot_kern::{Cent, Grenzen, Preis};

    use super::*;

    #[test]
    fn variante_hat_entgegengesetzten_vorteil_im_selben_fenster() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let tag = Datum::neu(2026, 11, 24).ok_or("Tag")?;
        let bis = Datum::neu(2026, 12, 1).ok_or("Stichtag")?;
        let bereit = Zeitpunkt::frankfurt(tag, 7, 0, 0).ok_or("Zeit")?;
        let jetzt = Zeitpunkt::frankfurt(bis, 20, 0, 0).ok_or("Zeit")?;
        let preis = |cent| Preis::aus_cent(Cent(cent)).ok_or("Preis");
        let markt = Markt {
            g: Grenzen::standard(),
            kurse: BTreeMap::from([
                ((&isin, tag), (jetzt, preis(10_000)?)),
                ((&isin, bis), (jetzt, preis(11_000)?)),
            ]),
            kapitaltage: BTreeMap::new(),
            korb: Vec::new(),
            signale: BTreeMap::new(),
            bis,
            jetzt,
        };
        let mut these = Positionsthese {
            tag,
            topf: TopfId::A,
            isin: isin.clone(),
            richtung: Richtung::Halten,
            lauf: 1,
            stueck: 10,
            bereit,
        };
        assert_eq!(
            positionsstand(&markt, &these, 5),
            Some(Positionsstand::Bewertet {
                bis,
                vorteil_bp: 1001
            })
        );
        these.richtung = Richtung::Verkaufen;
        let (kosten, vergleich) = abbau(&markt, &these, 5).ok_or("Abbau")?;
        assert!(kosten < 0);
        assert_eq!(vergleich.checked_add(1000), Some(kosten));
        assert_eq!(abbau(&markt, &these, 60), None);
        assert_eq!(
            positionsstand(&markt, &these, 5),
            Some(Positionsstand::Bewertet {
                bis,
                vorteil_bp: -1001
            })
        );
        assert!(matches!(
            positionsstand(&markt, &these, 60),
            Some(Positionsstand::Offen(_))
        ));
        Ok(())
    }
}
