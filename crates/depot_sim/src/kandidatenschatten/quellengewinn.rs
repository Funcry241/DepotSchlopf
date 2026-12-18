//! Quellenwert aus abgeschlossenen Positionen des lokalen Papierdepots.
//! Vor jeder Beratung wird der damalige Stand festgehalten. Ein späterer
//! Verkauf, eine Rechnung oder eine Kurskorrektur ändert ihn nie.
mod bilanz;
pub mod vergleich;
pub mod votum;
use vergleich::Gegenprobe;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use super::{Schlusskurse, erloes, firmenbezug::zuordnung, kapitaltage, schlusskurse};
use crate::belegrang::{Kaufbeleg, eindeutige_frageliste, hat_fragebeleg, kaufbelege};
use crate::einstand::Einstand;
use crate::lauf::{LaufFehler, journal};
use crate::papiertag::{nachricht_ohne_markierung, nachricht_text};
pub use bilanz::{Bilanz, Summe};
use bilanz::{Fall, Reihe};
use depot_journal::{
    AuftragsBeleg, Ausfuehrung, Journal, KiZweck, NachrichtBeleg, Stand, aufloesung::zieltag,
    kapitalmassnahme::Bewertungsschritt, ki_einstellungen::KiKontobereich,
};
use depot_kern::liste::{ETF_ISIN, Wert, beobachtungsliste, boerse_von, handelstag};
use depot_kern::{Cent, Datum, Grenzen, Isin, Rundung, TopfId, Zeitpunkt};
use depot_regelwerk::{Anlass, Richtung};

const BELEG: &str = "Quellenbilanz";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bericht {
    pub quellen: BTreeMap<String, Bilanz>,
    pub ohne_zuordnung: usize,
}

impl Bericht {
    fn text(&self) -> String {
        let mut text = format!("v1 {}", self.ohne_zuordnung);
        for (quelle, bilanz) in &self.quellen {
            bilanz.schreibe(&mut text, quelle);
        }
        text
    }

    fn lies(text: &str) -> Option<Self> {
        let mut zeilen = text.split(" | ");
        let ohne_zuordnung = zeilen.next()?.strip_prefix("v1 ")?.parse().ok()?;
        let mut quellen = BTreeMap::new();
        for zeile in zeilen {
            let (quelle, b) = Bilanz::lies(zeile)?;
            if quellen.insert(quelle, b).is_some() {
                return None;
            }
        }
        Some(Self {
            quellen,
            ohne_zuordnung,
        })
    }
}

/// Nur genau ein vor der Frageliste belegter Stand des genannten Tages ist verwendbar.
pub fn am(stand: &Stand, tag: Datum) -> Option<Bericht> {
    let mut eintraege = stand
        .begruendungen()
        .iter()
        .filter(|(d, wer, _)| *d == tag && (wer == BELEG || wer == crate::belegrang::FRAGELISTE));
    let (_, wer, text) = eintraege.next()?;
    if wer != BELEG || eintraege.any(|(_, wer, _)| wer == BELEG) {
        return None;
    }
    Bericht::lies(text)
}

pub(crate) fn festhalten(j: &mut Journal, tag: Datum) -> Result<(), LaufFehler> {
    let stand = j.stand();
    if stand.nachrichten().is_empty() {
        return Ok(());
    }
    let Some((bericht, probe)) = berechne(stand, tag) else {
        return j.begruende(tag, BELEG, "offen").map_err(journal);
    };
    j.begruende(tag, BELEG, &bericht.text()).map_err(journal)?;
    if let Some(probe) = probe {
        j.begruende(tag, vergleich::BELEG, &probe.text())
            .map_err(journal)?;
    }
    Ok(())
}

// Nur innerhalb der bereits ausgewählten Unternehmensmeldungen sortieren.
// Allgemeine Nachrichten, Warnungen und unklare Firmennamen behalten ihren Platz.
pub(crate) fn ordne(
    liste: &mut [&NachrichtBeleg],
    bestand: &BTreeSet<Isin>,
    werte: &[Wert],
    bericht: &Bericht,
) {
    if !bericht.quellen.values().any(|b| b.gewicht_bp != 0) {
        return;
    }
    let mut gruppen = BTreeMap::<usize, Vec<usize>>::new();
    for (i, n) in liste.iter().enumerate() {
        let bezug = crate::nachrichtenbezug::bezug(n.text(), werte);
        let [wert] = bezug.werte.as_slice() else {
            continue;
        };
        if n.quelle() != depot_kern::quelle::QUELLE_SEC
            && !bezug.makro
            && zuordnung(n.quelle(), n.text(), werte)
                .bestaetigt
                .contains_key(&wert.isin)
        {
            gruppen.entry(bezug.rang(bestand)).or_default().push(i);
        }
    }
    for plaetze in gruppen.values() {
        let mut belege: Vec<_> = plaetze
            .iter()
            .filter_map(|&i| liste.get(i).copied())
            .collect();
        belege.sort_by_key(|n| {
            std::cmp::Reverse(bericht.quellen.get(n.quelle()).map_or(0, |b| b.gewicht_bp))
        });
        for (&i, n) in plaetze.iter().zip(belege) {
            if let Some(platz) = liste.get_mut(i) {
                *platz = n;
            }
        }
    }
}

// Cent genau einmal verteilen, auch bei Verlusten und nicht durch n teilbaren Summen.
fn anteil(betrag: Cent, i: usize, n: usize) -> Option<Cent> {
    if i >= n {
        return None;
    }
    let anzahl = i64::try_from(n).ok()?;
    let rest = betrag.0.checked_rem(anzahl)?;
    let extra = if u64::try_from(i).ok()? < rest.unsigned_abs() {
        rest.signum()
    } else {
        0
    };
    Some(Cent(betrag.0.checked_div(anzahl)?.checked_add(extra)?))
}

// Die Kosten der Papierberatung werden pro Versandtag auf die freiwilligen Aufträge
// beider Töpfe verteilt. Auch ein nicht erfüllter Auftrag behält seinen Anteil.
fn beratungskosten(stand: &Stand, bis: Zeitpunkt) -> Option<BTreeMap<u64, Option<Cent>>> {
    let mut auftraege = BTreeMap::<Datum, Vec<u64>>::new();
    for a in stand
        .auftraege()
        .iter()
        .filter(|a| a.beleg.anlass == Anlass::Umschichtung)
    {
        if let Some(zeit) = a.versand.filter(|t| *t <= bis) {
            auftraege
                .entry(zeit.frankfurt_tag()?)
                .or_default()
                .push(a.beleg.nr);
        }
    }
    let ki = stand.ki();
    let mut kosten = BTreeMap::new();
    for (nr, b) in ki.buchungen().iter().enumerate() {
        if !auftraege.contains_key(&b.datum) || ki.buchungsbereich(nr)? != KiKontobereich::Papier {
            continue;
        }
        let (zweck, bezahlt) = ki.buchungsbeleg(nr)?;
        if matches!(
            zweck,
            KiZweck::Erstmeinung | KiZweck::Zweitmeinung | KiZweck::Abstimmung
        ) {
            let k = kosten.entry(b.datum).or_insert(Some(Cent::NULL));
            *k = if bezahlt {
                k.and_then(|c| c.checked_add(b.reserviert))
            } else {
                None
            };
        }
    }
    let mut aus = BTreeMap::new();
    for (tag, nummern) in auftraege {
        let summe = kosten.get(&tag).copied().unwrap_or(Some(Cent::NULL));
        for (i, &nr) in nummern.iter().enumerate() {
            aus.insert(nr, summe.and_then(|s| anteil(s, i, nummern.len())));
        }
    }
    Some(aus)
}

fn kaufquellen(stand: &Stand, beleg: &Kaufbeleg, werte: &[Wert]) -> Option<BTreeSet<String>> {
    let tag = beleg.datum;
    let a = stand.auftrag(beleg.auftrag)?;
    let bis = stand.wissensstichtag(tag)?;
    let versand = a.versand?;
    if a.beleg.richtung != Richtung::Kauf
        || a.beleg.topf.berater() != beleg.berater
        || a.beleg.anlass != Anlass::Umschichtung
        || ETF_ISIN.contains(&a.beleg.isin.als_str())
        || versand < bis
        || versand.frankfurt_tag()? != tag
        || stand.schlussbeleg(tag).is_none()
    {
        return None;
    }
    let fragen = eindeutige_frageliste(stand, tag).ok()?;
    let nachrichten = stand.nachrichten_bis_stichtag(tag)?;
    let mut quellen = BTreeSet::new();
    for &nummer in &beleg.nummern {
        if !hat_fragebeleg(stand, tag, &[nummer]) {
            return None;
        }
        let (_, frage) = stand
            .beobachtungen()
            .iter()
            .filter(|(t, _)| *t == tag)
            .nth(nummer.checked_sub(1)?)?;
        if !fragen.contains(frage) {
            return None;
        }
        let mut treffer = nachrichten
            .iter()
            .rev()
            .filter(|n| n.abruf() <= bis && n.zeit() <= bis && frage.contains(n.text()))
            .filter(|n| {
                nachricht_ohne_markierung(n.zeit(), n.quelle(), n.text())
                    .is_some_and(|text| frage.starts_with(&text))
            })
            .filter(|n| nachricht_text(n).as_ref() == Some(frage));
        let n = treffer.next()?;
        if treffer.next().is_some()
            || !zuordnung(n.quelle(), n.text(), werte)
                .bestaetigt
                .contains_key(&a.beleg.isin)
        {
            return None;
        }
        quellen.insert(n.quelle().to_owned());
    }
    (!quellen.is_empty()).then_some(quellen)
}

/// Eine Position vom ersten Kauf bis zum letzten Teilverkauf.
/// Mehrere Füllungen derselben Order sind zulässig, Zukäufe bleiben unbewertet.
struct Position {
    kauf: u64,
    von: Zeitpunkt,
    letzte: Zeitpunkt,
    stueck: u64,
    einstand: Cent,
    bestand: Einstand,
    ergebnis: Cent,
    ki: Cent,
    kauf_ki: Cent,
    auftraege: BTreeSet<u64>,
    unklar: bool,
}

impl Position {
    fn neu(kauf: u64, von: Zeitpunkt) -> Self {
        Self {
            kauf,
            von,
            letzte: von,
            stueck: 0,
            einstand: Cent::NULL,
            bestand: Einstand::default(),
            ergebnis: Cent::NULL,
            ki: Cent::NULL,
            kauf_ki: Cent::NULL,
            auftraege: BTreeSet::new(),
            unklar: false,
        }
    }

    fn buche(
        &mut self,
        a: &AuftragsBeleg,
        f: &Ausfuehrung,
        kosten: &BTreeMap<u64, Option<Cent>>,
    ) -> Option<()> {
        let zeit = f.kurszeit.unwrap_or(self.letzte);
        self.unklar |= f.kurszeit.is_none() || zeit < self.letzte;
        self.letzte = zeit;
        if self.auftraege.insert(a.nr) && a.anlass == Anlass::Umschichtung {
            if let Some(betrag) = kosten.get(&a.nr).copied().flatten() {
                self.ki = self.ki.checked_add(betrag)?;
            } else {
                self.unklar = true;
            }
        }
        let netto = self.bestand.buche(a.richtung, f)?;
        if a.richtung == Richtung::Kauf {
            self.unklar |= a.nr != self.kauf || zeit != self.von;
            self.einstand = self.bestand.kosten;
            self.stueck = self.bestand.stueck;
            self.kauf_ki = self.ki;
        }
        self.ergebnis = self.ergebnis.checked_add(netto)?;
        Some(())
    }
}

fn positionen(stand: &Stand, bis: Zeitpunkt) -> Option<Vec<(Isin, Position)>> {
    let kosten = beratungskosten(stand, bis)?;
    let mut bestand = BTreeMap::<(TopfId, Isin), Position>::new();
    let mut positionen = Vec::new();
    for schritt in stand.bewertungsfolge() {
        let (a, f) = match schritt {
            Bewertungsschritt::Ausfuehrung(a, f) => (a, f),
            Bewertungsschritt::Split(m) => {
                if let Some(p) = bestand.get_mut(&(m.topf, m.isin.clone())) {
                    p.unklar = true;
                    p.bestand.stueck = m.faktor.stueck(p.bestand.stueck)?;
                }
                continue;
            }
        };
        // Undatierte Altfüllungen sperren nur die betroffene Position. Der
        // Hilfswert für die Bestandsführung erzeugt nie einen bewerteten Fall.
        let zeit = f.kurszeit.unwrap_or(bis);
        if zeit > bis {
            continue;
        }
        let key = (a.topf, a.isin.clone());
        let p = bestand
            .entry(key.clone())
            .or_insert_with(|| Position::neu(a.nr, zeit));
        p.buche(a, f, &kosten)?;
        if p.bestand.stueck == 0 {
            positionen.push((a.isin.clone(), bestand.remove(&key)?));
        }
    }
    positionen.extend(bestand.into_iter().map(|((_, isin), p)| (isin, p)));
    Some(positionen)
}

struct Markt<'a> {
    kurse: Schlusskurse<'a>,
    wechsel: BTreeMap<Isin, BTreeSet<Datum>>,
    grenzen: Grenzen,
}

enum Buchung {
    Ausstehend,
    Geschlossen(Fall),
}

impl Markt<'_> {
    fn wechsel(&self, isin: &Isin, von: Datum, bis: Datum) -> bool {
        self.wechsel
            .get(isin)
            .is_some_and(|tage| tage.range(von..=bis).next().is_some())
    }

    // Immer ab dem tatsächlich erreichten Papierkaufkurs. Kein Ersatzkurs.
    fn modell(&self, isin: &Isin, p: &Position, tage: u8) -> Option<Cent> {
        let von = p.von.frankfurt_tag()?;
        let ziel = zieltag(isin, von, tage)?;
        if self.wechsel(isin, von, ziel) {
            return None;
        }
        let (_, kurs) = self.kurse.get(&(isin, ziel))?;
        let geld = self
            .grenzen
            .papierkurs(boerse_von(isin)?, *kurs, Rundung::Ab)?;
        erloes(&self.grenzen, geld, p.stueck)?
            .checked_sub(p.einstand)?
            .checked_sub(p.kauf_ki)
    }

    fn zuweisen(
        &self,
        reihen: &mut BTreeMap<String, Reihe>,
        isin: &Isin,
        p: &Position,
        quellen: &BTreeSet<String>,
    ) -> Option<Buchung> {
        let (von, bis) = (p.von.frankfurt_tag()?, p.letzte.frankfurt_tag()?);
        let unklar = p.unklar || bis < von || self.wechsel(isin, von, bis);
        let n = quellen.len();
        let unklar = unklar || p.einstand.0 < i64::try_from(n).ok()?;
        for (i, quelle) in quellen.iter().enumerate() {
            let r = reihen.entry(quelle.clone()).or_default();
            let b = &mut r.bilanz;
            let einstand = anteil(p.einstand, i, n)?;
            if unklar || einstand <= Cent::NULL {
                r.luecken_ende.push((p.bestand.stueck == 0).then_some(bis));
                continue;
            }
            for (s, tage) in b.modell.iter_mut().zip([1, 5, 20]) {
                if let Some(netto) = self.modell(isin, p, tage) {
                    s.buche(einstand, anteil(netto, i, n)?)?;
                }
            }
            if p.bestand.stueck > 0 {
                b.offen = b.offen.checked_add(1)?;
                continue;
            }
            r.faelle.push(Fall {
                von,
                bis,
                einstand,
                ki: anteil(p.ki, i, n)?,
                netto: anteil(p.ergebnis.checked_sub(p.ki)?, i, n)?,
            });
        }
        if unklar || p.bestand.stueck > 0 {
            return Some(Buchung::Ausstehend);
        }
        Some(Buchung::Geschlossen(Fall {
            von,
            bis,
            einstand: p.einstand,
            ki: p.ki,
            netto: p.ergebnis.checked_sub(p.ki)?,
        }))
    }
}

fn beginn(tag: Datum, tage: usize) -> Option<Datum> {
    (1_i64..=400)
        .filter_map(|n| tag.plus_tage(n.checked_neg()?))
        .filter(|&t| handelstag(t))
        .nth(tage.checked_sub(1)?)
}

fn berechne(stand: &Stand, tag: Datum) -> Option<(Bericht, Option<Gegenprobe>)> {
    let bis = stand.wissensstichtag(tag)?;
    let quellen: BTreeSet<_> = stand
        .nachrichten_bis_stichtag(tag)?
        .iter()
        .filter(|n| {
            n.abruf() <= bis
                && !depot_kern::quelle::kapitalmeldung(n.quelle())
                && n.quelle() != depot_journal::splitverdacht::ENTWARNUNG
        })
        .map(NachrichtBeleg::quelle)
        .collect();
    let mut reihen = quellen
        .into_iter()
        .map(|q| (q.to_owned(), Reihe::default()))
        .collect();
    let mut belege = BTreeMap::new();
    for k in kaufbelege(stand).into_iter().filter(|k| k.datum < tag) {
        belege
            .entry(k.auftrag)
            .and_modify(|b| *b = None)
            .or_insert(Some(k));
    }
    let werte = beobachtungsliste().ok()?;
    let mut ohne_zuordnung = 0_usize;
    let markt = Markt {
        kurse: schlusskurse(stand.kurse_bis_stichtag(tag)?, tag, bis),
        wechsel: kapitaltage(stand, bis),
        grenzen: Grenzen::standard(),
    };
    let (kurz, lang) = (beginn(tag, 20)?, beginn(tag, 120)?);
    let mut antworten = votum::lesen(stand.begruendungen_bis_stichtag(tag).unwrap_or_default());
    let mut probe = Some(Gegenprobe::default());
    for (isin, p) in positionen(stand, bis)? {
        let zugeordnet = belege
            .get(&p.kauf)
            .and_then(Option::as_ref)
            .filter(|k| {
                stand
                    .auftrag(k.auftrag)
                    .and_then(|a| a.versand)
                    .is_some_and(|t| t < p.von)
            })
            .and_then(|k| Some((k, kaufquellen(stand, k, &werte)?)));
        if let Some((k, q)) = zugeordnet {
            if let Buchung::Geschlossen(fall) = markt.zuweisen(&mut reihen, &isin, &p, &q)? {
                let voten = antworten.remove(&(k.datum, k.auftrag)).unwrap_or_default();
                if let Some(v) = &mut probe
                    && v.buche(fall, &q, &voten, kurz, lang).is_none()
                {
                    probe = None;
                }
            }
        } else if !ETF_ISIN.contains(&isin.als_str()) {
            ohne_zuordnung = ohne_zuordnung.checked_add(1)?;
        }
    }
    let quellen = reihen
        .into_iter()
        .map(|(q, r)| Some((q, r.abschliessen(kurz, lang)?)))
        .collect::<Option<_>>()?;
    Some((
        Bericht {
            quellen,
            ohne_zuordnung,
        },
        probe,
    ))
}
