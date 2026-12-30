//! Lesende Projektion. Ein Lauf enthält je Topf und ISIN eine Wahl mit mehreren Belegen.
use super::{
    Kandidat, Phase, Stand, markt,
    positionen::{self, Positionsthese},
    verkauf,
};
use crate::schattenkandidaten::{beratungslaeufe, lies_lauf};
use depot_journal::{Art, AuftragsLage};
use depot_kern::{Cent, Datum, Isin, TopfId, Zeitpunkt};
use depot_regelwerk::Richtung;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

mod fenster;
type Wahl = (Datum, usize, TopfId, Option<Isin>);
#[derive(Default)]
struct Fall {
    ideen: BTreeMap<Phase, Kandidat>,
    bestand: Option<Positionsthese>,
    konflikt: bool,
    zeit: Option<Zeitpunkt>,
    kosten: Option<Cent>,
    auftrag: Option<u64>,
}

impl Fall {
    fn art(&self) -> &'static str {
        match (&self.bestand, self.ideen.contains_key(&Phase::Gemeinsam)) {
            _ if self.konflikt => "Widerspruch",

            (Some(p), false) if p.richtung == positionen::Richtung::Halten => "Halten",
            (Some(_), false) => "Verkauf",
            (_, true) => "Kauf",
            (None, false) => "Verzicht",
        }
    }
    fn idee(&mut self, k: Kandidat) {
        if let Some(alt) = self.ideen.get(&k.phase) {
            self.konflikt |= alt != &k;
        } else {
            self.ideen.insert(k.phase, k);
        }
    }
}

fn anteil(summe: Cent, n: usize, i: usize) -> Option<Cent> {
    let zahl = i64::try_from(n).ok()?;
    let rest = summe.0.checked_rem(zahl)?;
    (i < n && summe.0 >= 0).then_some(Cent(
        summe
            .0
            .checked_div(zahl)?
            .checked_add(i64::from(i64::try_from(i).ok()? < rest))?,
    ))
}

// Ausschließlich innerhalb der Beratung lesen. Nachträge nach Ende ändern die Wahl nicht.
fn faelle(s: &Stand) -> BTreeMap<Wahl, Fall> {
    let mut buch = BTreeMap::new();
    let mut offen = None;
    let mut zeiten = BTreeMap::new();
    let mut gemeinsam = BTreeSet::new();
    let mut gesehen = BTreeSet::new();
    let mut unklar = BTreeSet::new();
    let mut laufdaten = BTreeMap::<Wahl, Fall>::new();
    for (tag, wer, text) in s.begruendungen() {
        if wer == "Schattenberatung" {
            match lies_lauf(text) {
                Some(("Beginn", nr, _)) => {
                    if !gesehen.insert((*tag, nr)) {
                        unklar.insert((*tag, nr));
                    }
                    offen = Some((*tag, nr));
                    laufdaten.clear();
                    gemeinsam.clear();
                    zeiten.clear();
                }
                Some(("Ende", nr, _)) if offen == Some((*tag, nr)) => {
                    for &t in &gemeinsam {
                        if zeiten.contains_key(&t) && !laufdaten.keys().any(|k| k.2 == t) {
                            laufdaten.entry((*tag, nr, t, None)).or_default();
                        }
                    }
                    for (key, mut f) in std::mem::take(&mut laufdaten) {
                        f.zeit = zeiten.get(&key.2).copied().flatten();
                        if gemeinsam.contains(&key.2)
                            || f.bestand.is_some()
                            || f.ideen.contains_key(&Phase::Gemeinsam)
                        {
                            buch.insert(key, f);
                        }
                    }
                    offen = None;
                }
                _ => offen = None,
            }
            continue;
        }
        let Some((datum, nr)) = offen.filter(|(d, _)| d == tag) else {
            continue;
        };
        let zeit = |map: &mut BTreeMap<TopfId, Option<Zeitpunkt>>, t, ab| {
            let wert = map.entry(t).or_insert(ab);
            if *wert != ab {
                *wert = None;
            }
        };
        match wer.as_str() {
            "Schattenwahlzeit" => {
                for t in [TopfId::A, TopfId::B] {
                    if let Some(ab) = text.strip_prefix(&format!("v1 {nr} {t:?} ")) {
                        zeit(
                            &mut zeiten,
                            t,
                            ab.parse().ok().and_then(Zeitpunkt::aus_sekunden),
                        );
                    }
                }
            }
            "Schattenphase" => {
                for t in [TopfId::A, TopfId::B] {
                    if text == &format!("v1 {nr} {t:?} Gemeinsam") {
                        gemeinsam.insert(t);
                    }
                }
            }
            "Schattenkandidat" => {
                if let Some(k) = Kandidat::lies(datum, text).filter(|k| k.lauf == Some(nr)) {
                    if k.phase == Phase::Gemeinsam {
                        zeit(&mut zeiten, k.topf, k.bereit_ab);
                    }
                    laufdaten
                        .entry((datum, nr, k.topf, Some(k.isin.clone())))
                        .or_default()
                        .idee(k);
                }
            }
            "Schattenpositionsvorschlag" => {
                if let Some(p) = positionen::lies(datum, text).filter(|p| p.lauf == nr) {
                    let f = laufdaten
                        .entry((datum, nr, p.topf, Some(p.isin.clone())))
                        .or_default();
                    f.konflikt |= f.bestand.as_ref().is_some_and(|alt| alt != &p);
                    f.bestand = Some(p);
                }
            }
            _ => {}
        }
    }
    verteile(s, &mut buch, &unklar);
    buch
}
fn verteile(s: &Stand, buch: &mut BTreeMap<Wahl, Fall>, unklar: &BTreeSet<(Datum, usize)>) {
    let mut gruppen = BTreeMap::<_, Vec<&mut Fall>>::new();
    for ((tag, nr, _, _), f) in buch {
        f.konflikt |= unklar.contains(&(*tag, *nr));
        gruppen.entry((*tag, *nr)).or_default().push(f);
    }
    let mut ende = 0;
    for l in beratungslaeufe(s) {
        let start = l.buchungen.start;
        let frei = start >= ende;
        ende = ende.max(l.buchungen.end);
        if let Some(zeilen) = gruppen.remove(&(l.tag, l.lauf)) {
            let n = zeilen.len();
            let kosten = super::profit::auswahl::kosten(s, &l, None)
                .filter(|_| frei && !unklar.contains(&(l.tag, l.lauf)));
            for (i, f) in zeilen.into_iter().enumerate() {
                f.kosten = kosten.and_then(|k| anteil(k, n, i));
            }
        }
    }
}

pub(super) fn kandidaten(s: &Stand) -> Vec<Kandidat> {
    let mut k: Vec<_> = faelle(s)
        .into_values()
        .filter(|f| f.art() != "Widerspruch")
        .flat_map(|f| f.ideen.into_values())
        .collect();
    k.extend(
        crate::schattenkandidaten::kandidaten(s)
            .into_iter()
            .filter(|k| k.lauf.is_none()),
    );
    k
}
pub(super) fn positionen(s: &Stand) -> impl Iterator<Item = Positionsthese> {
    faelle(s)
        .into_values()
        .filter(|f| f.art() != "Widerspruch")
        .filter_map(|f| f.bestand)
}

pub fn ausgefuehrt(a: &AuftragsLage, tag: Datum) -> Option<verkauf::Verkauf> {
    let (stueck, netto) = a
        .ausfuehrungen
        .iter()
        .try_fold((0_u64, Cent::NULL), |(n, bar), f| {
            let wert = f.kurs.mal_stueck(f.stueck)?;
            let betrag = match a.beleg.richtung {
                Richtung::Kauf => wert.checked_add(f.gebuehr)?,
                Richtung::Verkauf => wert.checked_sub(f.gebuehr)?,
            };
            Some((n.checked_add(f.stueck)?, bar.checked_add(betrag)?))
        })?;
    (stueck > 0).then(|| verkauf::Verkauf {
        tag,
        isin: a.beleg.isin.clone(),
        stueck,
        netto,
    })
}

pub fn datum(a: &AuftragsLage) -> Option<(Datum, bool)> {
    let mut tage = a.ausfuehrungen.iter().map(|f| f.kurszeit?.frankfurt_tag());
    let erster = tage.next()??;
    tage.try_fold((erster, true), |(letzter, gleich), tag| {
        let tag = tag?;
        Some((letzter.max(tag), gleich && erster == tag))
    })
}

fn lauf(text: &str) -> Option<(Datum, &str, usize)> {
    let mut felder = text.splitn(3, ';');
    let tag = Datum::lies(felder.next()?)?;
    if felder.next()? != "Schattenberatung" {
        return None;
    }
    let (art, nr, _) = lies_lauf(felder.next()?)?;
    Some((tag, art, nr))
}

pub fn bericht(
    stand: &Stand,
    eintraege: &[(Art, String)],
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
) -> String {
    let mut text = String::from(
        "\n## R08 · Fallbuch Papier\n\nJe Lauf, Topf und ISIN eine Wahl. J ist die Originalzeile des Beratungsbeginns bzw. des Einzelauftrags. Auftrag nur bei passender freiwilliger Order nach Beratungsende am selben Tag. Ohne Auftrag sind Käufe und Verkäufe Vorschläge. Fenster in Cent gegen EUNL / Nichtstun, vor KI. KI je Lauf gleich verteilt, Restcent in Schlüsselreihenfolge. Keine Summierung mit Nebenanalysen.\n\n| J | Tag | Topf | ISIN | Wahl | Auftrag | KI ct | 5T | 20T | 60T |\n|---|---|---|---|---|---|---|---|---|---|\n",
    );
    let mut buch = faelle(stand);
    let mut zeilen = BTreeMap::new();
    let mut zuletzt = None;
    let preise = markt(stand, bis, jetzt);

    let mut abrechnung = None;
    let mut ohne_lauf = 0_usize;
    for (i, (art, wert)) in eintraege.iter().enumerate() {
        let zeilennummer = i.saturating_add(2);
        if *art == Art::Begruendung
            && let Some((tag, phase, nr)) = lauf(wert)
        {
            if phase == "Beginn" {
                zeilen.entry((tag, nr)).or_insert(zeilennummer);
                zuletzt = None;
            } else if phase == "Ende" {
                zuletzt = Some((tag, nr));
            }
        }
        if *art == Art::Abrechnungstag {
            abrechnung = Datum::lies(wert);
        }
        if *art != Art::Auftrag {
            continue;
        }
        let Some(a) = wert
            .split(';')
            .next()
            .and_then(|n| n.parse().ok())
            .and_then(|nr| stand.auftrag(nr))
        else {
            continue;
        };
        let b = &a.beleg;
        let tag = a
            .versand
            .and_then(Zeitpunkt::frankfurt_tag)
            .or(abrechnung)
            .or_else(|| datum(a).map(|d| d.0));
        if !b.anlass.zwingend()
            && let Some((d, nr)) = zuletzt.filter(|(d, _)| Some(*d) == tag)
            && let Some(f) = buch.get_mut(&(d, nr, b.topf, Some(b.isin.clone())))
            && f.auftrag.is_none()
            && matches!(
                (f.art(), b.richtung),
                ("Kauf", Richtung::Kauf) | ("Verkauf", Richtung::Verkauf)
            )
        {
            f.auftrag = Some(b.nr);
            continue;
        }
        if tag.is_some_and(|d| !(von..=bis).contains(&d)) {
            continue;
        }
        if !b.anlass.zwingend() {
            ohne_lauf = ohne_lauf.saturating_add(1);
        }
        let werte = fenster::werte(&preise, Some(a), None, None);
        let tag = tag.map_or_else(|| "offen".into(), |d| d.to_string());
        let _ = writeln!(
            text,
            "| {zeilennummer} | {tag} | {:?} | {} | {:?} | #{} | offen | {werte} |",
            b.topf, b.isin, b.richtung, b.nr
        );
    }
    for ((tag, nr, t, id), f) in buch {
        if !(von..=bis).contains(&tag) {
            continue;
        }
        let zeilennummer = zeilen
            .get(&(tag, nr))
            .map_or_else(|| "offen".into(), usize::to_string);
        let ki = f.kosten.map_or_else(|| "offen".into(), |k| k.0.to_string());
        let auftrag = f.auftrag.map_or_else(|| "–".into(), |n| format!("#{n}"));
        let zeit = f.zeit;
        let id = id.map_or_else(|| "–".into(), |id| id.to_string());
        let werte = fenster::werte(
            &preise,
            f.auftrag.and_then(|n| stand.auftrag(n)),
            Some(&f),
            zeit,
        );
        let _ = writeln!(
            text,
            "| {zeilennummer} | {tag} | {t:?} | {id} | {} | {auftrag} | {ki} | {werte} |",
            f.art()
        );
    }
    let _ = writeln!(
        text,
        "\nFreiwillige Einzelaufträge ohne Zuordnung zu einem Beratungslauf (einschließlich undatierter Belege) · {ohne_lauf}"
    );
    text
}

#[test]
fn restcent_nur_einmal() {
    assert_eq!(
        (0..3).map(|i| anteil(Cent(5), 3, i)).collect::<Vec<_>>(),
        [Some(Cent(2)), Some(Cent(2)), Some(Cent(1))]
    );
    assert_eq!(anteil(Cent(1), 0, 0), None);
}

/// Ausgangsmenge fürs Bewährungstor. Auflösungen und Paarzahlen bleiben getrennt.
pub fn beratungswahlen(stand: &Stand, bis: Datum) -> usize {
    faelle(stand)
        .into_iter()
        .filter(|((tag, ..), fall)| *tag <= bis && fall.art() != "Widerspruch")
        .count()
}
