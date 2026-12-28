//! Kaufthesen kommen erst über ausgeführte Aufträge in die Folgeberatung.

use depot_journal::{Ausfuehrung, Stand};
use depot_kern::{Cent, Datum, Isin, Preis, Topf, Zeitpunkt};
use depot_regelwerk::Richtung;

pub const KAUFTHESE: &str = "Kaufthese";
pub(crate) const ZAHLEN_UEBERRASCHUNG: &str = "Zahlen-Überraschung";

/// Kontrollierte Anlassmarke zu Beginn einer Kaufbegründung.
pub fn kaufanlass(text: &str) -> Option<&'static str> {
    let (marke, _) = text.trim_start().strip_prefix('[')?.split_once(']')?;
    [
        "Zahlen",
        ZAHLEN_UEBERRASCHUNG,
        "Notenbank",
        "Meldung",
        "Kursbewegung",
        "Sonstiges",
    ]
    .into_iter()
    .find(|anlass| anlass.to_lowercase() == marke.to_lowercase())
}

/// Letzte belegte Kaufausführung für eine gehaltene Position und die zugehörige These.
#[derive(Clone, Debug)]
pub struct Positionskauf {
    pub auftrag: u64,
    pub folge: Option<Folgeplan>,
    pub isin: Isin,
    pub ausfuehrung: Ausfuehrung,
    pub these: Option<String>,
    /// Frühester belegter Schluss am oder über dem ursprünglichen Ziel nach der Füllung.
    pub erster_treffer: Option<Datum>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kursziel {
    Absolut(Cent),
    GewinnBp(i64),
}

impl std::fmt::Display for Kursziel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Absolut(kurs) => write!(f, "{kurs}"),
            Self::GewinnBp(bp) => write!(f, "+{bp} Basispunkte ab Füllpreis"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ausstiegsplan {
    pub kursziel: Kursziel,
    pub handelstage: u16,
}

impl Ausstiegsplan {
    /// Versionsverträgliche Markierung direkt hinter dem Kaufanlass in der Kaufthese.
    pub fn lies(these: &str) -> Option<Self> {
        kaufanlass(these)?;
        let (_, rest) = these.split_once(']')?;
        let rest = rest.trim_start();
        let rest = rest.strip_prefix(':').unwrap_or(rest).trim_start();
        let (felder, _) = rest.strip_prefix("[Ausstieg ")?.split_once("] ")?;
        let (ziel, frist) = felder.split_once(' ')?;
        let kursziel = if let Some(bp) = ziel
            .strip_prefix('+')
            .and_then(|ziel| ziel.strip_suffix("bp"))
        {
            let bp: i64 = bp.parse().ok()?;
            (bp > 0).then_some(Kursziel::GewinnBp(bp))?
        } else {
            let cent: i64 = ziel.parse().ok()?;
            (cent > 0).then_some(Kursziel::Absolut(Cent(cent)))?
        };
        let handelstage = frist.parse::<u16>().ok()?;
        (handelstage != 0).then_some(Self {
            kursziel,
            handelstage,
        })
    }
}

pub(crate) const TREFFER: &str = "Kaufziel erreicht";
pub(crate) const PRUEFUNG: &str = "Folgeprüfung";
pub(crate) const FOLGE: &str = "Folgeplan";

/// Eigene Prüfung ab dem damaligen Bezugskurs. Ändert nie die ursprüngliche Frist.
#[derive(Clone, Debug)]
pub struct Folgeplan {
    pub tag: Datum,
    /// Ab dieser Antwortzeit kann ein späterer Schluss das Folgeziel treffen.
    pub bereit_ab: Option<Zeitpunkt>,
    pub bezug: Preis,
    pub ziel: Cent,
    pub erster_treffer: Option<Datum>,
    pub tage: u16,
    pub grund: String,
}

// Änderungen an Ziel, Frist, Satzzeichen oder Gegenzeichen allein sind kein neuer Anlass.
fn normalisiert(text: &str) -> String {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Folgeplan {
    pub(crate) fn neu(tag: Datum, bezug: Preis, grund: &str) -> Option<Self> {
        let (plan, text) = grund.trim().strip_prefix("[Neu +")?.split_once("] ")?;
        let (ziel, frist) = plan.split_once("bp ")?;
        let (anlass, gegen) = text.split_once('|')?;
        let bp = ziel.parse::<i64>().ok()?;
        let tage = frist.parse::<u16>().ok()?;
        let anlass = normalisiert(anlass);
        let gegenzeichen = normalisiert(gegen);
        if !ziel
            .bytes()
            .chain(frist.bytes())
            .all(|b| b.is_ascii_digit())
            || bp <= 0
            || tage == 0
            || bezug.fein() <= 0
            || anlass.is_empty()
            || gegen.contains('|')
            || gegenzeichen.is_empty()
            || anlass == gegenzeichen
        {
            return None;
        }
        let ziel = bezug.mal_bp(
            depot_kern::BP_GANZ.checked_add(bp)?,
            depot_kern::Rundung::Auf,
        )?;
        Preis::aus_cent(ziel)?;
        Some(Self {
            tag,
            bereit_ab: None,
            erster_treffer: None,
            bezug,
            ziel,
            tage,
            grund: grund.trim().to_owned(),
        })
    }

    pub(crate) fn neu_gegenueber(&self, alt: &Self) -> bool {
        let anlass = |p: &Self| {
            let (_, text) = p.grund.split_once("] ")?;
            Some(normalisiert(text.split_once('|')?.0))
        };
        anlass(self) != anlass(alt)
    }

    pub fn frist_abgelaufen(&self, isin: &Isin, heute: Datum) -> bool {
        crate::kursverlauf::haltedauer(isin, self.tag, heute)
            .is_some_and(|n| n >= u32::from(self.tage))
    }

    fn lies(tag: Datum, text: &str, nr: u64) -> Option<Self> {
        let (version, rest) = text.split_once(' ')?;
        let (id, rest) = rest.split_once(' ')?;
        if id.parse::<u64>().ok()? != nr {
            return None;
        }
        let (bereit_ab, rest) = match version {
            // Der frühere Beleg ohne Antwortzeit beweist keine zeitliche Reihenfolge.
            "v1" => (None, rest),
            "v2" => {
                let (zeit, rest) = rest.split_once(' ')?;
                let zeit = Zeitpunkt::aus_sekunden(zeit.parse().ok()?)?;
                (zeit.frankfurt_tag() == Some(tag)).then_some((Some(zeit), rest))?
            }
            _ => return None,
        };
        let (preis, grund) = rest.split_once(' ')?;
        let mut plan = Self::neu(tag, Preis::lies_cent_text(preis)?, grund)?;
        plan.bereit_ab = bereit_ab;
        Some(plan)
    }
}

impl Positionskauf {
    /// Der erste Ablauf der Kauf-Frist zählt auch bei einem laufenden Folgeplan.
    /// Derselbe Prüfstand allein löst keine tägliche weitere KI-Anfrage aus.
    pub(crate) fn pruefstand(&self, datum: Datum) -> Option<String> {
        let frist = self.frist_abgelaufen(datum);
        let ziel = self.erster_treffer.is_some_and(|d| d <= datum);
        let (ab, folgeziel, folgefrist) = if let Some(plan) = &self.folge {
            let folgefrist = plan.frist_abgelaufen(&self.isin, datum);
            let folgeziel = plan.erster_treffer.is_some_and(|d| d <= datum);
            let neue_frist = frist && !self.frist_abgelaufen(plan.tag);
            let neues_ziel = ziel
                && self
                    .erster_treffer
                    .and_then(|d| depot_kern::liste::boerse_von(&self.isin)?.schluss(d))
                    .zip(plan.bereit_ab)
                    .is_some_and(|(schluss, ab)| schluss > ab);
            if !(folgeziel || folgefrist || neue_frist || neues_ziel) {
                return None;
            }
            (plan.tag.to_string(), folgeziel, folgefrist)
        } else {
            if !frist && !ziel {
                return None;
            }
            ("-".to_owned(), false, false)
        };
        Some(format!(
            "v1 {} {ab} {ziel} {frist} {folgeziel} {folgefrist}",
            self.auftrag
        ))
    }

    pub fn ausstiegsplan(&self) -> Option<Ausstiegsplan> {
        Ausstiegsplan::lies(self.these.as_deref()?)
    }

    pub fn kursziel_erreicht(&self, kurs: Preis) -> bool {
        self.zielpreis().is_some_and(|ziel| kurs >= ziel)
    }

    fn zielpreis(&self) -> Option<Preis> {
        let ziel = self.ausstiegsplan().and_then(|plan| match plan.kursziel {
            Kursziel::Absolut(ziel) => Some(ziel),
            Kursziel::GewinnBp(bp) => self
                .ausfuehrung
                .kurs
                .checked_add(self.ausfuehrung.kurs.anteil_bp_auf(bp)?),
        });
        ziel.and_then(Preis::aus_cent)
    }

    pub fn frist_abgelaufen(&self, heute: Datum) -> bool {
        self.ausstiegsplan()
            .zip(self.handelstage_seit_kauf(heute))
            .is_some_and(|(plan, seit)| seit >= u32::from(plan.handelstage))
    }

    pub fn handelstage_seit_kauf(&self, bis: Datum) -> Option<u32> {
        let kauf = self
            .ausfuehrung
            .kurszeit
            .and_then(Zeitpunkt::frankfurt_tag)?;
        crate::kursverlauf::haltedauer(&self.isin, kauf, bis)
    }
}

pub fn lies(stand: &Stand, topf: &Topf) -> Vec<Positionskauf> {
    lies_bis(stand, topf, None)
}

pub(crate) fn lies_am(stand: &Stand, topf: &Topf, tag: Datum) -> Vec<Positionskauf> {
    lies_bis(stand, topf, stand.wissensstichtag(tag))
}

pub(crate) fn trefferkennung(nr: u64, plan: Option<Datum>) -> String {
    match plan {
        None => format!("v1 {nr}"),
        Some(tag) => format!("v2 {nr} {tag}"),
    }
}

pub(crate) fn trefferbeleg(
    gruende: &[(Datum, String, String)],
    kennung: &str,
    bis: Option<Datum>,
) -> Option<Datum> {
    gruende
        .iter()
        .filter(|(tag, wer, _)| wer == TREFFER && bis.is_none_or(|d| *tag <= d))
        .find_map(|(tag, _, text)| {
            let (id, datum) = text.rsplit_once(' ')?;
            let d = Datum::lies(datum)?;
            (id == kennung && d <= *tag).then_some(d)
        })
}

// Die Auswahl wird nach dem Wissensstichtag protokolliert. Nur der damals
// verworfene Schluss bleibt gesperrt, auch bei erneutem Abruf desselben Preises.
// Eine später belegte Korrektur des Schlusses kann dagegen ein Ziel treffen.
fn gesperrte_schluesse(
    stand: &Stand,
    isin: &Isin,
    bis: Zeitpunkt,
) -> std::collections::BTreeSet<(Datum, Preis)> {
    let prefix = format!("{}{isin} · ", crate::ERSATZKURS);
    stand
        .begruendungen()
        .iter()
        .filter(|(_, wer, text)| wer == crate::AUSWAHL && text.starts_with(&prefix))
        .filter_map(|(tag, _, _)| {
            let zeit = stand.wissensstichtag(*tag).filter(|t| *t <= bis)?;
            let boerse = depot_kern::liste::boerse_von(isin)?;
            let bezug = if depot_kern::liste::morgenlauf(zeit) {
                boerse.bezugstag(*tag)?
            } else {
                *tag
            };
            let schluss = boerse.schluss(bezug)?;
            let beleg = stand
                .kurse_bis_stichtag(*tag)?
                .iter()
                .filter(|b| {
                    b.isin() == isin
                        && b.abruf() <= zeit
                        && b.kurs().zeitpunkt() == schluss
                        && b.kurs().herkunft() == depot_kern::Herkunft::Quelle
                })
                .max_by_key(|b| b.abruf())?;
            Some((bezug, beleg.kurs().preis()))
        })
        .collect()
}

/// Nur abgeschlossene Börsentage nach dem Bezug. Je Schluss zählt die letzte
/// bis zum Stichtag verfügbare Fassung. Ein schon protokollierter Treffer bleibt.
fn erster_treffer(
    isin: &Isin,
    ab: Zeitpunkt,
    ziel: Preis,
    belege: &[depot_journal::KursBeleg],
    bis: Zeitpunkt,
    schnitt: Option<Datum>,
    gesperrt: &std::collections::BTreeSet<(Datum, Preis)>,
) -> Option<Datum> {
    let boerse = depot_kern::liste::boerse_von(isin)?;
    let mut tage = std::collections::BTreeMap::new();
    for b in belege
        .iter()
        .filter(|b| b.isin() == isin && b.abruf() <= bis)
    {
        let k = b.kurs();
        let tag = k.handelstag();
        if k.zeitpunkt() > ab
            && k.herkunft() == depot_kern::Herkunft::Quelle
            && schnitt.is_none_or(|d| tag < d)
            && boerse.handelstag(tag)
            && boerse.schluss(tag) == Some(k.zeitpunkt())
        {
            let eintrag = tage.entry(tag).or_insert(b);
            if b.abruf() >= eintrag.abruf() {
                *eintrag = b;
            }
        }
    }
    tage.into_iter().find_map(|(tag, b)| {
        (b.kurs().preis() >= ziel && !gesperrt.contains(&(tag, b.kurs().preis()))).then_some(tag)
    })
}

pub(crate) fn lies_bis(
    stand: &Stand,
    topf: &Topf,
    wissen: Option<Zeitpunkt>,
) -> Vec<Positionskauf> {
    let stichtag = wissen
        .and_then(Zeitpunkt::frankfurt_tag)
        .filter(|tag| stand.wissensstichtag(*tag) == wissen);
    let gruende = stichtag
        .and_then(|tag| stand.begruendungen_bis_stichtag(tag))
        .unwrap_or_else(|| stand.begruendungen());
    let kurse = stichtag
        .and_then(|tag| stand.kurse_bis_stichtag(tag))
        .unwrap_or_else(|| stand.kurse());
    let mut schnitte = None;
    let bis_tag = wissen.and_then(Zeitpunkt::frankfurt_tag);
    topf.positionen()
        .keys()
        .filter_map(|isin| {
            let (nr, ausfuehrung) = stand
                .auftraege()
                .iter()
                .filter(|a| {
                    a.beleg.topf == topf.id()
                        && a.beleg.isin == *isin
                        && a.beleg.richtung == Richtung::Kauf
                })
                .flat_map(|a| a.ausfuehrungen.iter().map(|f| (a.beleg.nr, *f)))
                .filter(|(_, f)| wissen.is_none_or(|bis| f.kurszeit.is_none_or(|t| t <= bis)))
                .max_by_key(|(nr, f)| (f.kurszeit, *nr))?;
            let these = gruende
                .iter()
                .filter(|(tag, wer, _)| wer == KAUFTHESE && bis_tag.is_none_or(|d| *tag <= d))
                .find_map(|(_, _, text)| {
                    let (kennung, these) = text.split_once(' ')?;
                    (kennung.parse().ok() == Some(nr)).then(|| these.to_owned())
                });
            let mut folge = gruende
                .iter()
                .rev()
                .filter(|(tag, wer, _)| wer == FOLGE && bis_tag.is_none_or(|d| *tag <= d))
                .filter_map(|(tag, _, text)| Folgeplan::lies(*tag, text, nr))
                .find(|plan| plan.bereit_ab.zip(wissen).is_none_or(|(ab, bis)| ab <= bis));
            let mut sperren = None;
            let mut treffer = |plan, ab: Option<Zeitpunkt>, ziel: Option<Preis>| {
                let id = trefferkennung(nr, plan);
                if let Some(tag) = trefferbeleg(gruende, &id, bis_tag) {
                    return Some(tag);
                }
                let (ab, ziel, bis) = (ab?, ziel?, wissen?);
                let ab_tag = ab.frankfurt_tag()?;
                let schnitt = schnitte
                    .get_or_insert_with(|| crate::kandidatenschatten::kapitaltage(stand, bis))
                    .get(isin)
                    .and_then(|tage| tage.iter().copied().find(|t| *t > ab_tag));
                erster_treffer(
                    isin,
                    ab,
                    ziel,
                    kurse,
                    bis,
                    schnitt,
                    sperren.get_or_insert_with(|| gesperrte_schluesse(stand, isin, bis)),
                )
            };
            if let Some(plan) = &mut folge {
                plan.erster_treffer =
                    treffer(Some(plan.tag), plan.bereit_ab, Preis::aus_cent(plan.ziel));
            }
            let mut kauf = Positionskauf {
                auftrag: nr,
                folge,
                isin: isin.clone(),
                ausfuehrung,
                these,
                erster_treffer: None,
            };
            kauf.erster_treffer = treffer(None, ausfuehrung.kurszeit, kauf.zielpreis());
            Some(kauf)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn kaufanlass_toleriert_schreibvarianten() {
        for text in [" [zahlen]: x", "[Zahlen]x", "[ZAHLEN] x"] {
            assert_eq!(super::kaufanlass(text), Some("Zahlen"));
        }
        assert_eq!(super::kaufanlass("[Quatsch] x"), None);
    }
}

#[cfg(test)]
mod ziel_tests {
    use super::*;

    #[test]
    fn altes_centziel_und_relatives_ziel_am_fuellpreis() -> Result<(), String> {
        let mut kauf = Positionskauf {
            auftrag: 1,
            folge: None,
            isin: Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?,
            ausfuehrung: Ausfuehrung {
                stueck: 1,
                kurs: Cent(10_000),
                gebuehr: Cent(150),
                kurszeit: None,
            },
            erster_treffer: None,
            these: Some("[Zahlen] [Ausstieg 10800 10] Alt".into()),
        };
        let unter = Preis::aus_cent(Cent(10_799)).ok_or("Kurs")?;
        let ziel = Preis::aus_cent(Cent(10_800)).ok_or("Kurs")?;
        assert!(!kauf.kursziel_erreicht(unter));
        assert!(kauf.kursziel_erreicht(ziel));
        kauf.these = Some("[Zahlen] [Ausstieg +800bp 10] Neu".into());
        assert!(!kauf.kursziel_erreicht(unter));
        assert!(kauf.kursziel_erreicht(ziel));
        Ok(())
    }
}

#[test]
fn rueckgang_loescht_treffer_nicht() -> Result<(), String> {
    use depot_kern::{Boerse, Herkunft, Kurs};
    let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
    let tag = Datum::lies("2026-12-01").ok_or("Tag")?;
    let schluss = |d| Boerse::Xetra.schluss(d).ok_or("Schluss");
    let kauf = Positionskauf {
        auftrag: 1,
        folge: None,
        isin: isin.clone(),
        ausfuehrung: Ausfuehrung {
            stueck: 4,
            kurs: Cent(39022),
            gebuehr: Cent(150),
            kurszeit: Some(schluss(tag)?),
        },
        these: Some("[Kursbewegung] [Ausstieg +220bp 5] Visa-Beispiel".into()),
        erster_treffer: None,
    };
    let beleg = |d, cent| -> Result<_, String> {
        let zeit = schluss(d)?;
        let kurs = Kurs::neu(Cent(cent), "EUR", d, zeit, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        depot_journal::KursBeleg::neu("test", zeit, b"Kurs", isin.clone(), kurs)
    };
    let ziel = tag.plus_tage(7).ok_or("Ziel")?;
    let spaeter = tag.plus_tage(14).ok_or("Ende")?;
    let kurse = [
        beleg(spaeter, 38858)?,
        beleg(ziel, 39904)?,
        beleg(tag, 40335)?,
    ];
    let ab = schluss(tag)?;
    let preis = kauf.zielpreis().ok_or("Zielpreis")?;
    let frei = std::collections::BTreeSet::new();
    let gesperrt = std::collections::BTreeSet::from([(
        ziel,
        Preis::aus_cent(Cent(39904)).ok_or("gesperrter Preis")?,
    )]);
    assert_eq!(
        erster_treffer(&isin, ab, preis, &kurse, schluss(spaeter)?, None, &gesperrt),
        None
    );
    let pruefe =
        |belege: &[_], bis, schnitt| erster_treffer(&isin, ab, preis, belege, bis, schnitt, &frei);
    assert_eq!(pruefe(&kurse, ab, None), None);
    assert_eq!(pruefe(&kurse, schluss(spaeter)?, None), Some(ziel));
    assert_eq!(pruefe(&kurse, schluss(spaeter)?, Some(ziel)), None);
    // Eine Korrektur vor der ersten Auswertung verdrängt den fehlerhaften Kurs.
    let korrektur = depot_journal::KursBeleg::neu(
        "test",
        schluss(spaeter)?,
        b"Korrektur",
        isin.clone(),
        beleg(ziel, 39800)?.kurs().clone(),
    )?;
    let korrigiert = [korrektur, beleg(ziel, 39904)?];
    assert_eq!(pruefe(&korrigiert, schluss(ziel)?, None), Some(ziel));
    assert_eq!(pruefe(&korrigiert, schluss(spaeter)?, None), None);
    let vormittag = Zeitpunkt::frankfurt(ziel, 9, 0, 0).ok_or("Vormittag")?;
    let abend = Zeitpunkt::frankfurt(ziel, 18, 0, 0).ok_or("Abend")?;
    let treffer_ab = |zeit| erster_treffer(&isin, zeit, preis, &kurse, abend, None, &frei);
    assert_eq!(treffer_ab(vormittag), Some(ziel));
    assert_eq!(treffer_ab(schluss(ziel)?), None);
    assert_eq!(treffer_ab(abend), None);
    assert!(kauf.frist_abgelaufen(ziel));
    Ok(())
}

#[test]
fn folgeentscheidung_bleibt_am_auftrag_und_verlangt_neuen_grund() -> Result<(), String> {
    let tag = Datum::lies("2026-12-08").ok_or("Tag")?;
    let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
    let preis = Preis::aus_cent(Cent(39904)).ok_or("Preis")?;
    let grund = "[Neu +150bp 3] Zahlen besser | Absatz sinkt";
    let text = format!("v1 23 {} {grund}", preis.cent_text());
    let p = Folgeplan::lies(tag, &text, 23).ok_or("Plan fehlt")?;
    assert_eq!(p.bereit_ab, None);
    let ab = Zeitpunkt::frankfurt(tag, 18, 0, 0).ok_or("Zeit")?;
    let neu = format!("v2 23 {} {} {grund}", ab.sekunden(), preis.cent_text());
    assert_eq!(
        Folgeplan::lies(tag, &neu, 23).and_then(|plan| plan.bereit_ab),
        Some(ab)
    );
    assert!(Folgeplan::lies(tag.plus_tage(1).ok_or("Folgetag")?, &neu, 23).is_none());
    assert_eq!(
        (p.tag, p.bezug, p.ziel, p.tage),
        (tag, preis, Cent(40503), 3)
    );
    assert!(Folgeplan::lies(tag, &text, 24).is_none());
    assert!(!p.frist_abgelaufen(&isin, tag));
    assert!(p.frist_abgelaufen(&isin, tag.plus_tage(3).ok_or("Frist")?));
    assert!(
        !Folgeplan::neu(
            tag,
            preis,
            "[Neu +190bp 4] ZAHLEN  besser! | Neues Gegenzeichen"
        )
        .ok_or("Plan")?
        .neu_gegenueber(&p)
    );
    for alt in [
        "Ziel noch offen",
        "[Neu +100bp 3] Umsatz | umsatz!",
        "[Neu +100bp 3] Zahlen | Absatz | weiterer Text",
        "[Neu +100bp 3] ... | Absatz",
        "[Neu +9223372036854775807bp 3] Zahlen | Absatz",
        "[Neu +100bp 0] Zahlen | Absatz",
        "[Neu +100bp 3] Zahlen | ",
    ] {
        assert!(Folgeplan::neu(tag, preis, alt).is_none());
    }
    let belege = [
        (tag, TREFFER.to_string(), "v1 23 2026-12-07".to_string()),
        (tag, TREFFER.to_string(), "v1 23 2026-12-06".to_string()),
    ];
    assert_eq!(
        trefferbeleg(&belege, "v1 23", None),
        Datum::lies("2026-12-07")
    );
    assert_eq!(trefferbeleg(&belege, "v1 24", None), None);
    assert_eq!(trefferbeleg(&belege, "v1 23", tag.plus_tage(-1)), None);
    Ok(())
}
