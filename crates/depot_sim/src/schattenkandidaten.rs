//! Kaufkandidaten zum Beratungszeitpunkt, auch wenn die Beratung sie später verwirft.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Range,
    str::FromStr,
};

use depot_journal::{Journal, Stand};
use depot_kern::liste::boerse_von;
use depot_kern::{
    BP_GANZ, Boerse, Cent, Datum, Grenzen, Herkunft, Isin, Preis, Rundung, Topf, TopfId, Vorschlag,
    Zeitpunkt,
};

use crate::lauf::{LaufFehler, Zyklus, journal};
use crate::positionskauf::{Ausstiegsplan, Kursziel};

mod kaufthese;
pub use kaufthese::Kaufthese;

/// Eigener, versionierter Beleg für die simulierte Nachrechnung. Er ist keine Order.
pub const BELEG: &str = "Schattenkandidat";
const BESTAND: &str = "Vergleichsziel";
const BERATUNG: &str = "Schattenberatung";
const PHASE: &str = "Schattenphase";
const WAHLZEIT: &str = "Schattenwahlzeit";
const SIGNAL: &str = "Schattensignal";
const KAUFTHESE: &str = "Schattenkaufthese";
const KAUFTHESEN_GEFRAGT: &str = "Schattenkaufthesen gefragt";
const KAUFQUELLE: &str = "Schattenkaufquelle";

/// Ein Kandidat pro Topf, Beratung und Wert in der Erstmeinung.
pub type Kandidatenkennung = (Datum, usize, TopfId, Isin);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beratungslauf {
    pub tag: Datum,
    pub lauf: usize,
    pub buchungen: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phasenbeleg {
    pub tag: Datum,
    pub lauf: usize,
    pub topf: TopfId,
    pub phase: Phase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Erstmeinung,
    Zweitmeinung,
    Runde(u8),
    Gemeinsam,
}

impl fmt::Display for Phase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Erstmeinung => f.write_str("Erstmeinung"),
            Self::Zweitmeinung => f.write_str("Zweitmeinung"),
            Self::Runde(nr) => write!(f, "Runde-{nr}"),
            Self::Gemeinsam => f.write_str("Gemeinsam"),
        }
    }
}

impl Phase {
    fn lies(text: &str) -> Option<Self> {
        match text {
            "Erstmeinung" => Some(Self::Erstmeinung),
            "Zweitmeinung" => Some(Self::Zweitmeinung),
            "Gemeinsam" => Some(Self::Gemeinsam),
            _ => text.strip_prefix("Runde-")?.parse().ok().map(Self::Runde),
        }
    }
}

/// Ein Kaufziel mit seinen zum Beratungszeitpunkt belegbaren Modellparametern.
/// `None` heißt unbekannt oder unbrauchbar. `stueck = Some(0)` heißt belegbar nicht stückelbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kandidat {
    pub tag: Datum,
    pub lauf: Option<usize>,
    pub topf: TopfId,
    pub phase: Phase,
    pub isin: Isin,
    pub ziel_bp: i64,
    pub stueck: Option<u64>,
    pub limit: Option<Cent>,
    pub stopp_bp: Option<i64>,
    pub plan: Option<Ausstiegsplan>,
    pub bereit_ab: Option<Zeitpunkt>,
    pub kaufkalkulation: Option<Kaufkalkulation>,
}

/// Vor der Entscheidung belegte Annahmen. Unbrauchbare Werte bleiben offen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kaufkalkulation {
    pub erwartung_brutto_bp: Option<i64>,
    /// Gebühren und Modellspread für Kauf und Verkauf bei gleichem Volumen.
    pub modellkosten_bp: Option<i64>,
}

fn feld<T: fmt::Display>(wert: Option<T>) -> String {
    wert.map_or_else(|| "-".into(), |wert| wert.to_string())
}

fn lies_feld<T: FromStr>(text: &str) -> Result<Option<T>, T::Err> {
    if text == "-" {
        Ok(None)
    } else {
        text.parse().map(Some)
    }
}

pub(crate) fn plan_text(plan: Option<Ausstiegsplan>) -> String {
    let Some(plan) = plan else {
        return "- -".into();
    };
    let ziel = match plan.kursziel {
        Kursziel::Absolut(Cent(cent)) => cent.to_string(),
        Kursziel::GewinnBp(bp) => format!("+{bp}"),
    };
    format!("{ziel} {}", plan.handelstage)
}

pub(crate) fn lies_plan(ziel: &str, tage: &str) -> Result<Option<Ausstiegsplan>, ()> {
    if ziel == "-" && tage == "-" {
        return Ok(None);
    }
    let (kursziel, wert) = if let Some(bp) = ziel.strip_prefix('+') {
        let bp = bp.parse().map_err(|_| ())?;
        (Kursziel::GewinnBp(bp), bp)
    } else {
        let cent = ziel.parse().map_err(|_| ())?;
        (Kursziel::Absolut(Cent(cent)), cent)
    };
    let handelstage = tage.parse().map_err(|_| ())?;
    if wert <= 0 || handelstage == 0 {
        return Err(());
    }
    Ok(Some(Ausstiegsplan {
        kursziel,
        handelstage,
    }))
}

fn topf_text(topf: TopfId) -> &'static str {
    match topf {
        TopfId::A => "A",
        TopfId::B => "B",
    }
}

fn lies_topf(text: &str) -> Option<TopfId> {
    match text {
        "A" => Some(TopfId::A),
        "B" => Some(TopfId::B),
        _ => None,
    }
}

impl Kandidat {
    fn text(&self) -> String {
        let version = match (self.lauf, self.kaufkalkulation) {
            (None, _) => "v1".into(),
            (Some(lauf), None) => format!("v2 {lauf}"),
            (Some(lauf), Some(_)) => format!("v3 {lauf}"),
        };
        let topf = topf_text(self.topf);
        let plan = plan_text(self.plan);
        let basis = format!(
            "{version} {topf} {} {} {} {} {} {} {plan} {}",
            self.phase,
            self.isin,
            self.ziel_bp,
            feld(self.stueck),
            feld(self.limit.map(|c| c.0)),
            feld(self.stopp_bp),
            feld(self.bereit_ab.map(Zeitpunkt::sekunden))
        );
        match (self.lauf, self.kaufkalkulation) {
            (Some(_), Some(kalkulation)) => format!(
                "{basis} {} {}",
                feld(kalkulation.erwartung_brutto_bp),
                feld(kalkulation.modellkosten_bp)
            ),
            _ => basis,
        }
    }

    pub(crate) fn lies(tag: Datum, text: &str) -> Option<Self> {
        let mut felder = text.split_ascii_whitespace();
        let version = felder.next()?;
        let lauf = match version {
            "v1" => None,
            "v2" | "v3" => Some(felder.next()?.parse().ok()?),
            _ => return None,
        };
        let topf = lies_topf(felder.next()?)?;
        let phase = Phase::lies(felder.next()?)?;
        let isin = Isin::neu(felder.next()?).ok()?;
        let ziel_bp = felder.next()?.parse().ok()?;
        let stueck = lies_feld(felder.next()?).ok()?;
        let limit = lies_feld(felder.next()?).ok()?.map(Cent);
        let stopp_bp = lies_feld(felder.next()?).ok()?;
        let plan = lies_plan(felder.next()?, felder.next()?).ok()?;
        let bereit_ab = match lies_feld(felder.next()?).ok()? {
            Some(sekunden) => Some(Zeitpunkt::aus_sekunden(sekunden)?),
            None => None,
        };
        let kaufkalkulation = if version == "v3" {
            let erwartung_brutto_bp = lies_feld(felder.next()?).ok()?;
            let modellkosten_bp = lies_feld(felder.next()?).ok()?;
            if erwartung_brutto_bp.is_some_and(|bp| !(0..=10_000).contains(&bp))
                || modellkosten_bp.is_some_and(|bp| bp < 0)
            {
                return None;
            }
            Some(Kaufkalkulation {
                erwartung_brutto_bp,
                modellkosten_bp,
            })
        } else {
            None
        };
        (ziel_bp > 0
            && limit.is_none_or(|c| c > Cent::NULL)
            && stopp_bp.is_none_or(|bp| bp > 0)
            && felder.next().is_none())
        .then_some(Self {
            tag,
            lauf,
            topf,
            phase,
            isin,
            ziel_bp,
            stueck,
            limit,
            stopp_bp,
            plan,
            bereit_ab,
            kaufkalkulation,
        })
    }
}

/// Belegte Kandidaten in Journalreihenfolge. Unbekannte Versionen sind keine lesbaren Belege.
pub fn kandidaten(stand: &Stand) -> Vec<Kandidat> {
    stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == BELEG)
        .filter_map(|(tag, _, text)| Kandidat::lies(*tag, text))
        .collect()
}

/// Positive Ziele ohne Zukauf sind nur für den neuen Vergleich bestimmt.
/// Die echten Kandidaten und das Lernen behalten ihre bisherige Bedeutung.
pub(crate) fn vergleichsziele(stand: &Stand) -> Vec<Kandidat> {
    let Some(ab) = crate::papiervergleich::auftragswechsel(stand) else {
        return kandidaten(stand);
    };
    stand
        .begruendungen()
        .iter()
        .filter(|(tag, wer, _)| wer == BELEG || (wer == BESTAND && *tag >= ab))
        .filter_map(|(tag, _, text)| Kandidat::lies(*tag, text))
        .map(|mut k| {
            if k.tag >= ab {
                let g = Grenzen::standard();
                k.stueck = k.limit.and_then(|limit| {
                    let kapital = crate::papiervergleich::START;
                    let ziel =
                        Preis::aus_cent(kapital.anteil_bp_ab(crate::papiervergleich::GEWICHT)?)?;
                    modell_stueck(&g, ziel, kapital, limit)
                });
                let erwartung = k.kaufkalkulation.and_then(|a| a.erwartung_brutto_bp);
                k.kaufkalkulation = Some(Kaufkalkulation {
                    erwartung_brutto_bp: erwartung,
                    modellkosten_bp: (|| {
                        let volumen = k.limit?.mal_stueck(k.stueck?)?;
                        crate::kostenhuerde::gesamt_bp(
                            volumen,
                            g.gebuehren().fuer(volumen)?,
                            Some(boerse_von(&k.isin)?),
                        )
                    })(),
                });
            }
            k
        })
        .collect()
}

pub fn kaufthesen(stand: &Stand) -> BTreeMap<Kandidatenkennung, Kaufthese> {
    let mut thesen = BTreeMap::new();
    for (tag, _, text) in stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == KAUFTHESE)
    {
        if let Some((kennung, these)) = lies_kaufthese(*tag, text) {
            thesen.entry(kennung).or_insert(these);
        }
    }
    thesen
}

pub(crate) fn kaufquellen(stand: &Stand) -> BTreeMap<Kandidatenkennung, String> {
    let mut quellen = BTreeMap::new();
    for (tag, _, text) in stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == KAUFQUELLE)
    {
        if let Some((kennung, quelle)) = lies_kaufkennung(*tag, text)
            && quelle
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !quelle.is_empty()
        {
            quellen.entry(kennung).or_insert_with(|| quelle.to_owned());
        }
    }
    quellen
}

pub fn kaufthesen_gefragt(stand: &Stand) -> BTreeSet<(Datum, usize, TopfId)> {
    stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == KAUFTHESEN_GEFRAGT)
        .filter_map(|(tag, _, text)| {
            let mut felder = text.split(' ');
            let ("v1", lauf, topf, None) = (
                felder.next()?,
                felder.next()?,
                felder.next()?,
                felder.next(),
            ) else {
                return None;
            };
            Some((*tag, lauf.parse().ok()?, lies_topf(topf)?))
        })
        .collect()
}

fn lies_kaufthese(tag: Datum, text: &str) -> Option<(Kandidatenkennung, Kaufthese)> {
    let (kennung, json) = lies_kaufkennung(tag, text)?;
    let these = Kaufthese::lies(&depot_kern::json::lies(json).ok()?)?;
    Some((kennung, these))
}

pub(crate) fn lies_kaufkennung(tag: Datum, text: &str) -> Option<(Kandidatenkennung, &str)> {
    let mut felder = text.splitn(5, ' ');
    if felder.next()? != "v1" {
        return None;
    }
    let lauf = felder.next()?.parse().ok()?;
    let topf = lies_topf(felder.next()?)?;
    let isin = Isin::neu(felder.next()?).ok()?;
    Some(((tag, lauf, topf, isin), felder.next()?))
}

fn kaufquelle(
    stand: &Stand,
    z: &Zyklus<'_>,
    vorschlag: &Vorschlag,
    k: &Kandidat,
) -> Option<String> {
    let [nummer] = vorschlag.belege.get(&k.isin)?.as_slice() else {
        return None;
    };
    belegquelle(stand, z.tag, *nummer, k.bereit_ab?, stand.nachrichten()).map(str::to_owned)
}

pub(crate) fn belegquelle<'a>(
    stand: &Stand,
    tag: &crate::Tag,
    nummer: usize,
    zeit: Zeitpunkt,
    nachrichten: &'a [depot_journal::NachrichtBeleg],
) -> Option<&'a str> {
    let index = nummer.checked_sub(1)?;
    let frage = tag.ereignisse.get(index)?;
    crate::belegrang::journalnummer(stand, tag.datum, index, frage)?;
    let mut quellen = nachrichten
        .iter()
        .rev()
        .filter(|n| n.abruf() <= zeit)
        .filter(|n| {
            crate::papiertag::nachricht_ohne_markierung(n.zeit(), n.quelle(), n.text())
                .is_some_and(|wortlaut| frage.starts_with(&wortlaut))
        })
        .filter(|n| crate::papiertag::nachricht_text(n).as_ref() == Some(frage))
        .map(depot_journal::NachrichtBeleg::quelle);
    let quelle = quellen.next()?;
    quellen.all(|weitere| weitere == quelle).then_some(quelle)
}

pub(crate) fn belege_erstmeinung(
    j: &mut Journal,
    z: &Zyklus<'_>,
    topf: &Topf,
    vorschlag: Option<&Vorschlag>,
    thesen: Option<BTreeMap<Isin, Kaufthese>>,
) -> Result<(), LaufFehler> {
    belege(j, z, Phase::Erstmeinung, topf, vorschlag)?;
    if z.uhr.is_none() {
        return Ok(());
    }
    let datum = z.tag.datum;
    let topf = topf.id();
    let (Some(lauf), Some(thesen)) = (laufkennung(j.stand(), datum), thesen) else {
        return Ok(());
    };
    let mut zuletzt = j.stand().begruendungen().iter().rev();
    let phase = format!("v1 {lauf} {} {}", topf_text(topf), Phase::Erstmeinung);
    if zuletzt
        .next()
        .is_none_or(|(tag, wer, text)| *tag != datum || wer != PHASE || text != &phase)
    {
        return Ok(());
    }
    let belege: Vec<_> = zuletzt
        .take_while(|(tag, wer, _)| *tag == datum && (wer == BELEG || wer == BESTAND))
        .filter(|(_, wer, _)| wer == BELEG)
        .filter_map(|(_, _, text)| Kandidat::lies(datum, text))
        .filter(|k| k.lauf == Some(lauf) && k.topf == topf && k.phase == Phase::Erstmeinung)
        .filter_map(|k| {
            let these = thesen.get(&k.isin)?;
            let kopf = format!("v1 {lauf} {} {}", topf_text(topf), k.isin);
            let quelle = vorschlag.and_then(|v| kaufquelle(j.stand(), z, v, &k));
            Some((
                format!("{kopf} {}", these.als_json()),
                quelle.map(|q| format!("{kopf} {q}")),
            ))
        })
        .collect();
    for (beleg, quelle) in belege {
        j.begruende(datum, KAUFTHESE, &beleg).map_err(journal)?;
        if let Some(quelle) = quelle {
            j.begruende(datum, KAUFQUELLE, &quelle).map_err(journal)?;
        }
    }
    j.begruende(
        datum,
        KAUFTHESEN_GEFRAGT,
        &format!("v1 {lauf} {}", topf_text(topf)),
    )
    .map_err(journal)
}
pub(crate) fn lies_lauf(text: &str) -> Option<(&str, usize, usize)> {
    let mut felder = text.split_ascii_whitespace();
    let ("v1", art, lauf, buchung, None) = (
        felder.next()?,
        felder.next()?,
        felder.next()?.parse().ok()?,
        felder.next()?.parse().ok()?,
        felder.next(),
    ) else {
        return None;
    };
    Some((art, lauf, buchung))
}

/// Abgeschlossene Beratungen. Die Buchungsindizes bleiben über spätere Abrechnungen stabil.
pub fn beratungslaeufe(stand: &Stand) -> Vec<Beratungslauf> {
    let mut beginn = BTreeMap::new();
    let mut ergebnis = Vec::new();
    for (tag, _, text) in stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == BERATUNG)
    {
        match lies_lauf(text) {
            Some(("Beginn", lauf, buchung)) => {
                beginn.insert((*tag, lauf), buchung);
            }
            Some(("Ende", lauf, ende)) => {
                if let Some(anfang) = beginn
                    .remove(&(*tag, lauf))
                    .filter(|&anfang| anfang <= ende)
                    && ende <= stand.ki().buchungen().len()
                {
                    ergebnis.push(Beratungslauf {
                        tag: *tag,
                        lauf,
                        buchungen: anfang..ende,
                    });
                }
            }
            _ => {}
        }
    }
    ergebnis
}

/// Ein Zeitpunkt je gemeinsamer Entscheidung. Bei Altjournalen dienen dazu die
/// zeitgleichen Kaufkandidaten des Topfes. Ein Widerspruch lässt die Zeit offen.
pub(crate) fn wahlzeiten(
    stand: &Stand,
    alle: &[Kandidat],
) -> BTreeMap<(Datum, usize, TopfId), Option<Zeitpunkt>> {
    let eintraege = stand.begruendungen().iter().filter_map(|(tag, wer, text)| {
        if wer != WAHLZEIT {
            return None;
        }
        let (nr, rest) = text.strip_prefix("v1 ")?.split_once(' ')?;
        let (topf, zeit) = rest.split_once(' ')?;
        Some((
            (*tag, nr.parse().ok()?, lies_topf(topf)?),
            Zeitpunkt::aus_sekunden(zeit.parse().ok()?),
        ))
    });
    let ideen = alle
        .iter()
        .filter(|k| k.phase == Phase::Gemeinsam)
        .filter_map(|k| Some(((k.tag, k.lauf?, k.topf), k.bereit_ab)));
    let mut zeiten = BTreeMap::new();
    for (kennung, zeit) in eintraege.chain(ideen) {
        let vor = zeiten.entry(kennung).or_insert(zeit);
        if *vor != zeit {
            *vor = None;
        }
    }
    zeiten
}

pub fn phasenbelege(stand: &Stand) -> Vec<Phasenbeleg> {
    stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == PHASE)
        .filter_map(|(tag, _, text)| {
            let mut felder = text.split_ascii_whitespace();
            let ("v1", lauf, topf, phase, None) = (
                felder.next()?,
                felder.next()?.parse().ok()?,
                lies_topf(felder.next()?)?,
                Phase::lies(felder.next()?)?,
                felder.next(),
            ) else {
                return None;
            };
            Some(Phasenbeleg {
                tag: *tag,
                lauf,
                topf,
                phase,
            })
        })
        .collect()
}

/// Rangführer aus den Kursen, die für dieselbe Beratung vorlagen.
pub(crate) fn signale(stand: &Stand) -> BTreeMap<(Datum, usize, Boerse), Isin> {
    stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == SIGNAL)
        .filter_map(|(tag, _, text)| {
            let mut felder = text.split_ascii_whitespace();
            let ("v1", lauf, isin, None) = (
                felder.next()?,
                felder.next()?.parse().ok()?,
                Isin::neu(felder.next()?).ok()?,
                felder.next(),
            ) else {
                return None;
            };
            Some(((*tag, lauf, boerse_von(&isin)?), isin))
        })
        .collect()
}

pub(crate) fn beginne(j: &mut Journal, z: &Zyklus<'_>) -> Result<Option<usize>, LaufFehler> {
    if z.uhr.is_none() {
        return Ok(None);
    }
    let lauf = j.stand().begruendungen().len();
    laufbeleg(j, z.tag.datum, lauf, "Beginn")?;
    let rang = crate::relative_staerke::kurzrang(j.stand(), &z.tag.kurse, z.universum, z.tag.datum);
    for boerse in [Boerse::Xetra, Boerse::Nyse] {
        if let Some((isin, _)) = rang.iter().find(|(isin, _)| {
            boerse_von(isin) == Some(boerse)
                && z.universum.handelbar(isin, z.grenzen)
                && schlusskurs(z, isin).is_some()
        }) {
            j.begruende(z.tag.datum, SIGNAL, &format!("v1 {lauf} {isin}"))
                .map_err(journal)?;
        }
    }
    Ok(Some(lauf))
}

pub(crate) fn beende(j: &mut Journal, tag: Datum, lauf: Option<usize>) -> Result<(), LaufFehler> {
    if let Some(lauf) = lauf {
        laufbeleg(j, tag, lauf, "Ende")?;
    }
    Ok(())
}

fn laufbeleg(j: &mut Journal, tag: Datum, lauf: usize, art: &str) -> Result<(), LaufFehler> {
    let index = j.stand().ki().buchungen().len();
    j.begruende(tag, BERATUNG, &format!("v1 {art} {lauf} {index}"))
        .map_err(journal)
}

pub(crate) fn laufkennung(stand: &Stand, datum: Datum) -> Option<usize> {
    let (_, _, text) = stand
        .begruendungen()
        .iter()
        .rev()
        .find(|(tag, wer, _)| *tag == datum && wer == BERATUNG)?;
    let ("Beginn", lauf, _) = lies_lauf(text)? else {
        return None;
    };
    Some(lauf)
}

fn schlusskurs(z: &Zyklus<'_>, isin: &Isin) -> Option<Preis> {
    let kurs = z.tag.kurse.eintrag(isin)?;
    let boerse = boerse_von(isin)?;
    let tag = kurs.handelstag();
    (kurs.herkunft() == Herkunft::Quelle
        && boerse.handelstag(tag)
        && boerse.schluss(tag) == Some(kurs.zeitpunkt())
        && !z.gesperrt.contains(isin))
    .then_some(kurs.preis())
}

pub(crate) fn modell_stueck(
    grenzen: &Grenzen,
    ziel: Preis,
    frei: Cent,
    limit: Cent,
) -> Option<u64> {
    let je_stueck = Preis::aus_cent(limit)?;
    let budget = Preis::aus_cent(frei)?;
    // Anlageziel begrenzt den Gegenwert. Die Gebühr muss zusätzlich in das freie Bargeld passen.
    let maximal = je_stueck.stueck_fuer(ziel.min(budget))?;
    let passt = |stueck| {
        let volumen = limit.mal_stueck(stueck)?;
        Some(volumen.checked_add(grenzen.gebuehren().fuer(volumen)?)? <= frei)
    };
    let (mut unten, mut oben) = (0_u64, maximal);
    if passt(oben)? {
        unten = oben;
    }
    while oben.checked_sub(unten)? > 1 {
        let mitte = unten.checked_add(oben.checked_sub(unten)?.checked_div(2)?)?;
        if passt(mitte)? {
            unten = mitte;
        } else {
            oben = mitte;
        }
    }
    if limit.mal_stueck(unten)? < grenzen.min_order() {
        return Some(0);
    }
    Some(unten)
}

/// Schreibt ausschließlich Belege. Das Größenmodell prüft jeden Kauf einzeln gegen das zur
/// Beratungszeit freie Bargeld, ohne dieses zwischen Modellkäufen aufzuteilen oder zu reservieren.
pub(crate) fn belege(
    j: &mut Journal,
    z: &Zyklus<'_>,
    phase: Phase,
    topf: &Topf,
    vorschlag: Option<&Vorschlag>,
) -> Result<(), LaufFehler> {
    let Some(uhr) = z.uhr else {
        return Ok(());
    };
    let lauf = laufkennung(j.stand(), z.tag.datum);
    let bereit_ab = if vorschlag.is_some() || phase == Phase::Gemeinsam {
        uhr().filter(|zeit| *zeit >= z.tag.kurse.stand())
    } else {
        None
    };
    // Auch eine leere Zielliste hat eine Entscheidungszeit, aber keinen Kandidatenbeleg.
    if phase == Phase::Gemeinsam
        && let (Some(nr), Some(zeit)) = (lauf, bereit_ab)
    {
        j.begruende(
            z.tag.datum,
            WAHLZEIT,
            &format!("v1 {nr} {} {}", topf_text(topf.id()), zeit.sekunden()),
        )
        .map_err(journal)?;
    }
    if let Some(vorschlag) = vorschlag {
        belege_kaeufe(j, z, phase, topf, vorschlag, bereit_ab, lauf)?;
    }
    if let Some(lauf) = lauf {
        j.begruende(
            z.tag.datum,
            PHASE,
            &format!("v1 {lauf} {} {phase}", topf_text(topf.id())),
        )
        .map_err(journal)?;
    }
    Ok(())
}

fn belege_kaeufe(
    j: &mut Journal,
    z: &Zyklus<'_>,
    phase: Phase,
    topf: &Topf,
    vorschlag: &Vorschlag,
    bereit_ab: Option<Zeitpunkt>,
    lauf: Option<usize>,
) -> Result<(), LaufFehler> {
    let topfwert = topf.wert_exakt(&z.tag.kurse);
    let grenzen = z.grenzen;
    let frei = depot_journal::konto::verfuegbar(grenzen, j.stand(), topf.id());
    for (isin, &ziel_bp) in vorschlag.zielgewichte_bp.iter().filter(|(_, bp)| **bp > 0) {
        let kurs = schlusskurs(z, isin);
        let ziel = (|| {
            let kurs = kurs?;
            let gesamt = Preis::aus_cent(topfwert?.mal_bp(ziel_bp, Rundung::Ab)?)?;
            gesamt.checked_sub(kurs.mal_stueck_exakt(topf.stueck(isin))?)
        })();
        let gehalten = ziel.is_some_and(|ziel| ziel <= Preis::NULL);
        if gehalten && (phase != Phase::Gemeinsam && phase != Phase::Erstmeinung || lauf.is_none())
        {
            continue;
        }
        let abstand = vorschlag
            .limit_bp
            .get(isin)
            .copied()
            .filter(|bp| {
                (grenzen.limit_abstand_min_bp()..=grenzen.limit_abstand_max_bp()).contains(bp)
            })
            .unwrap_or(grenzen.limit_abstand_bp());
        let limit = kurs
            .and_then(|kurs| kurs.mal_bp(BP_GANZ.checked_add(abstand)?, Rundung::Ab))
            .filter(|limit| *limit > Cent::NULL);
        let stueck = if gehalten {
            None
        } else if z.universum.handelbar(isin, grenzen) {
            ziel.zip(frei)
                .zip(limit)
                .and_then(|((ziel, frei), limit)| modell_stueck(grenzen, ziel, frei, limit))
        } else {
            Some(0)
        };
        let stopp_bp = vorschlag
            .stopp_bp
            .get(isin)
            .copied()
            .filter(|bp| (grenzen.stopp_min_bp()..=grenzen.notbremse_bp()).contains(bp));
        let plan = vorschlag
            .begruendung
            .get(isin)
            .and_then(|text| Ausstiegsplan::lies(text));
        let kaufkalkulation =
            lauf.and(vorschlag.erwartung_bp.get(isin))
                .map(|erwartung| Kaufkalkulation {
                    erwartung_brutto_bp: erwartung.filter(|bp| (0..=10_000).contains(bp)),
                    modellkosten_bp: (|| {
                        let volumen = limit?.mal_stueck(stueck?)?;
                        let boerse = boerse_von(isin)?;
                        crate::kostenhuerde::gesamt_bp(
                            volumen,
                            grenzen.gebuehren().fuer(volumen)?,
                            Some(boerse),
                        )
                    })(),
                });
        let kandidat = Kandidat {
            tag: z.tag.datum,
            lauf,
            topf: topf.id(),
            phase,
            isin: isin.clone(),
            ziel_bp,
            stueck,
            limit,
            stopp_bp,
            plan,
            bereit_ab,
            kaufkalkulation,
        };
        j.begruende(
            z.tag.datum,
            if gehalten { BESTAND } else { BELEG },
            &kandidat.text(),
        )
        .map_err(journal)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;

    use depot_kern::{Boerse, Kurs, Kurse, liste};

    use super::*;
    use crate::{Tag, lauf::Modellreserve};

    #[test]
    fn veto_loescht_den_kaufkandidaten_und_seine_daten_nicht() -> Result<(), String> {
        let tag = Datum::neu(2026, 11, 24).ok_or("Tag")?;
        let vortag = tag.plus_tage(-1).ok_or("Vortag")?;
        let schluss = Boerse::Xetra.schluss(vortag).ok_or("Schluss")?;
        let stand = Zeitpunkt::frankfurt(tag, 7, 35, 0).ok_or("Kursstand")?;
        let bereit = Zeitpunkt::frankfurt(tag, 7, 36, 0).ok_or("Kandidat bereit")?;
        let telekom = Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?;
        let ohne_kurs = Isin::neu("DE0005190003").map_err(|e| format!("{e:?}"))?;
        let kurs = Kurs::neu(Cent(2_634), "EUR", vortag, schluss, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let kurse =
            Kurse::neu(stand, vec![(telekom.clone(), kurs)]).map_err(|e| format!("{e:?}"))?;
        let melde = testmeldung(stand)?;
        let tag = Tag {
            datum: tag,
            kurse,
            ereignisse: vec![crate::papiertag::nachricht_text(&melde).ok_or("Meldung")?],
        };
        let topf = Topf::neu(TopfId::B, Cent(500_000)).map_err(|e| format!("{e:?}"))?;
        let vorschlag = Vorschlag {
            berater: topf.id().berater(),
            zielgewichte_bp: BTreeMap::from([(telekom.clone(), 3500), (ohne_kurs.clone(), 3000)]),
            erwartung_bp: BTreeMap::from([
                (telekom.clone(), Some(420)),
                (ohne_kurs.clone(), Some(10_001)),
            ]),
            limit_bp: BTreeMap::new(),
            park: None,
            stopp_bp: BTreeMap::from([(telekom.clone(), 300)]),
            begruendung: BTreeMap::from([(
                telekom.clone(),
                "[Kursbewegung][Ausstieg +150bp 5 HANDELSTAGE] These".into(),
            )]),
            belege: BTreeMap::from([(telekom.clone(), vec![1])]),
        };
        let uhr = || Some(bereit);
        let grenzen = Grenzen::standard();
        let universum = liste::als_universum(&liste::beobachtungsliste()?);
        let zyklus = Zyklus {
            ausstiegsreserve: Modellreserve::Aus,
            anlass_pruefen: false,
            grenzen: &grenzen,
            universum: &universum,
            tag: &tag,
            vortag: &tag.kurse,
            nr: 1,
            abdruck: "Test",
            uhr: Some(&uhr),
            pruefe_versandfrische: false,
            vollstaendige_kurse: false,
            gesperrt: &BTreeSet::new(),
            bewertung: &tag.kurse,
        };
        let ordner =
            std::env::temp_dir().join(format!("depot-schattenkandidaten-{}", std::process::id()));
        fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let test = || -> Result<(), String> {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
            j.setze_topf(&topf).map_err(fehler)?;
            belege_testmeldung(&mut j, &tag, &melde)?;
            let lauf = beginne(&mut j, &zyklus).map_err(|e| format!("{e:?}"))?;
            belege_erstmeinung(
                &mut j,
                &zyklus,
                &topf,
                Some(&vorschlag),
                Some(test_these(&telekom)),
            )
            .map_err(|e| format!("{e:?}"))?;
            belege(&mut j, &zyklus, Phase::Zweitmeinung, &topf, None)
                .map_err(|e| format!("{e:?}"))?;
            belege(&mut j, &zyklus, Phase::Gemeinsam, &topf, None).map_err(|e| format!("{e:?}"))?;
            beende(&mut j, tag.datum, lauf).map_err(|e| format!("{e:?}"))?;
            let wiederholung = beginne(&mut j, &zyklus).map_err(|e| format!("{e:?}"))?;
            assert_ne!(lauf, wiederholung);
            let mut gehalten = topf.clone();
            gehalten.setze_bestand(telekom.clone(), 150);
            let mut ziel = vorschlag.clone();
            ziel.zielgewichte_bp = BTreeMap::from([(telekom.clone(), 3500)]);
            j.begruende(tag.datum, "Papiertag", crate::papiervergleich::WECHSEL)
                .map_err(fehler)?;
            belege(&mut j, &zyklus, Phase::Gemeinsam, &gehalten, Some(&ziel))
                .map_err(|e| format!("{e:?}"))?;
            beende(&mut j, tag.datum, wiederholung).map_err(|e| format!("{e:?}"))?;
            drop(j);
            let j = Journal::oeffnen(&pfad).map_err(fehler)?;
            pruefe_kaufkalkulation(j.stand(), &telekom, &ohne_kurs, lauf, bereit)?;
            pruefe_bestand(j.stand(), &telekom, lauf, wiederholung);
            pruefe_blind(j.stand(), bereit)?;
            Ok(())
        };
        let ergebnis = test();
        fs::remove_dir_all(ordner).map_err(|e| e.to_string())?;
        ergebnis
    }

    fn pruefe_blind(stand: &Stand, bereit: Zeitpunkt) -> Result<(), String> {
        let faelle = crate::kandidatenschatten::qwen::faelle(stand, bereit);
        let fall = faelle
            .iter()
            .find(|f| f.art == "Kaufidee" && f.vergleich.contains("Veto"))
            .ok_or("Veto fehlt")?;
        assert!(!fall.blind.contains("Veto"));
        assert!(!fall.blind.contains("Maus"));
        assert!(!fall.blind.contains("Dachs"));
        assert!(faelle.iter().all(|f| f.art != "Ohne Kaufziel"));
        Ok(())
    }

    fn pruefe_bestand(
        stand: &Stand,
        telekom: &Isin,
        lauf: Option<usize>,
        wiederholung: Option<usize>,
    ) {
        let phasen = phasenbelege(stand);
        assert_eq!(phasen.len(), 4);
        assert!(!kandidaten(stand).iter().any(|k| k.lauf == wiederholung));
        let ideen = vergleichsziele(stand)
            .into_iter()
            .filter(|k| k.phase == Phase::Gemeinsam)
            .collect::<Vec<_>>();
        assert_eq!(ideen.len(), 1);
        assert!(ideen.iter().any(|k| &k.isin == telekom
            && k.stueck.is_some_and(|n| n > 0)
            && k.kaufkalkulation.and_then(|a| a.modellkosten_bp).is_some()));
        assert!(
            phasen
                .iter()
                .any(|p| p.phase == Phase::Gemeinsam && Some(p.lauf) == lauf)
        );
        let abgeschlossen = beratungslaeufe(stand);
        assert_eq!(abgeschlossen.len(), 2);
        assert_eq!(abgeschlossen.first().map(|l| l.lauf), lauf);
        assert!(stand.auftraege().is_empty());
        assert!(stand.ki().buchungen().is_empty());
    }
    fn pruefe_kaufkalkulation(
        stand: &Stand,
        telekom: &Isin,
        ohne_kurs: &Isin,
        lauf: Option<usize>,
        bereit: Zeitpunkt,
    ) -> Result<(), String> {
        let belege = kandidaten(stand);
        assert_eq!(belege.len(), 2);
        let erster = belege
            .iter()
            .find(|k| &k.isin == telekom)
            .ok_or("Telekom")?;
        assert_eq!(erster.phase, Phase::Erstmeinung);
        assert_eq!(erster.lauf, lauf);
        assert_eq!(erster.limit, Some(Cent(2_660)));
        assert_eq!(erster.stueck, Some(65));
        assert_eq!(erster.stopp_bp, Some(300));
        assert_eq!(erster.plan, None);
        assert_eq!(erster.bereit_ab, Some(bereit));
        pruefe_thesenbeleg(stand, erster, bereit)?;
        let ohne = belege
            .iter()
            .find(|k| &k.isin == ohne_kurs)
            .ok_or("Kandidat ohne Kurs")?;
        assert_eq!((ohne.stueck, ohne.limit), (None, None));
        assert_eq!(
            erster.kaufkalkulation,
            Some(Kaufkalkulation {
                erwartung_brutto_bp: Some(420),
                modellkosten_bp: Some(28),
            })
        );
        assert_eq!(
            ohne.kaufkalkulation,
            Some(Kaufkalkulation {
                erwartung_brutto_bp: None,
                modellkosten_bp: None,
            })
        );
        Ok(())
    }

    fn test_these(isin: &Isin) -> BTreeMap<Isin, Kaufthese> {
        BTreeMap::from([(
            isin.clone(),
            Kaufthese {
                netto_eunl_5_bp: Some(-20),
                chance_5_bp: Some(4100),
                chance_60_bp: None,
                netto_eunl_60_bp: None,
                ausloeser: "Bericht; bestätigt".into(),
                widerlegung: "Ausblick sinkt".into(),
            },
        )])
    }

    fn testmeldung(zeit: Zeitpunkt) -> Result<depot_journal::NachrichtBeleg, String> {
        depot_journal::NachrichtBeleg::neu(
            "test-quelle",
            zeit,
            b"quelle",
            zeit,
            "Telekom hebt Ausblick",
        )
    }

    fn belege_testmeldung(
        j: &mut Journal,
        tag: &Tag,
        melde: &depot_journal::NachrichtBeleg,
    ) -> Result<(), String> {
        j.belege_nachricht(melde).map_err(|e| format!("{e:?}"))?;
        for ereignis in &tag.ereignisse {
            j.beobachte(tag.datum, ereignis)
                .map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    fn pruefe_thesenbeleg(
        stand: &Stand,
        erster: &Kandidat,
        bereit: Zeitpunkt,
    ) -> Result<(), String> {
        use crate::kandidatenschatten::{Auswahl, Thesenstand, kaufthesen_auswertung};
        let lauf = erster.lauf.ok_or("Beratung fehlt")?;
        assert_eq!(
            wahlzeiten(stand, &kandidaten(stand)).get(&(erster.tag, lauf, erster.topf)),
            Some(&Some(bereit)),
            "Ablehnung ohne gemeinsames Kaufziel behält die Entscheidungszeit"
        );
        assert!(kaufthesen_gefragt(stand).contains(&(erster.tag, lauf, erster.topf)));
        let erwartet = test_these(&erster.isin).remove(&erster.isin);
        let belegt =
            kaufthesen(stand).remove(&(erster.tag, lauf, erster.topf, erster.isin.clone()));
        assert_eq!(belegt, erwartet);
        assert_eq!(
            kaufquellen(stand)
                .get(&(erster.tag, lauf, erster.topf, erster.isin.clone()))
                .map(String::as_str),
            Some("test-quelle")
        );
        let zeilen = kaufthesen_auswertung(stand, erster.tag, erster.tag, bereit);
        let z = zeilen
            .iter()
            .find(|z| z.kandidat.isin == erster.isin)
            .ok_or("Kaufthese fehlt im Bericht")?;
        assert_eq!(z.auswahl, Auswahl::NichtUebernommen);
        assert!(matches!(z.kurz, Thesenstand::Offen(_)));
        assert_eq!(z.lang, Thesenstand::PrognoseFehlt);
        Ok(())
    }

    #[test]
    fn format_erhaelt_rundennummer_und_lesbaren_ausstieg() -> Result<(), String> {
        let tag = Datum::neu(2026, 11, 24).ok_or("Tag")?;
        let text = "v1 A Runde-2 DE0005557508 3000 0 2660 - +150 5 -";
        let kandidat = Kandidat::lies(tag, text).ok_or("Rundenbeleg")?;
        assert_eq!(kandidat.text(), text);
        assert_eq!(kandidat.kaufkalkulation, None);
        assert_eq!(
            kandidat.plan,
            Some(Ausstiegsplan {
                kursziel: Kursziel::GewinnBp(150),
                handelstage: 5
            })
        );
        assert!(Kandidat::lies(tag, &text.replace("v1", "v2")).is_none());
        let v2 = text.replace("v1", "v2 10");
        let alt = Kandidat::lies(tag, &v2).ok_or("Beratung im alten Format")?;
        assert_eq!(alt.text(), v2);
        assert_eq!(alt.kaufkalkulation, None);
        let v3 = text.replace("v1", "v3 10");
        assert!(Kandidat::lies(tag, &v3).is_none());
        assert!(Kandidat::lies(tag, &format!("{v3} 10001 12")).is_none());
        assert!(Kandidat::lies(tag, &format!("{v3} 100 -1")).is_none());
        assert!(Kandidat::lies(tag, &format!("{v3} 100 12 1")).is_none());
        Ok(())
    }
}
