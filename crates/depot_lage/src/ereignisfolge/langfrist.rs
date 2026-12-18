//! Getrennte Beobachtung der Erstmeinungen aus bestätigten KI-Simulationen.
//! Die Kurzfristprognosen und ihre Auflösung werden hier nie verwendet.
mod belege;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;

use depot_journal::{Art, KiAufrufErgebnis, KiZweck, Stand, ki_einstellungen::KiKontobereich};
use depot_kern::{BeraterId, Boerse, Datum, Isin, Zeitpunkt, liste::boerse_von};

use super::{Kurse, Zeitraum, abstand_bp};
pub use belege::Szenario;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bilanz {
    pub laeufe: Vec<Lauf>,
    pub ohne_rohbeleg: usize,
    pub ohne_szenario: usize,
    pub verworfen: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Lauf {
    pub tag: Datum,
    pub thesen: Vec<These>,
}

impl Lauf {
    /// Dieselbe Aktie beider Berater zählt pro Risikogruppe genau einmal.
    pub fn risiken(&self) -> BTreeMap<&'static str, BTreeSet<&Isin>> {
        let mut gruppen = BTreeMap::new();
        for t in &self.thesen {
            gruppen
                .entry(t.szenario.risiko)
                .or_insert_with(BTreeSet::new)
                .insert(&t.szenario.isin);
        }
        gruppen
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct These {
    pub nr: usize,
    pub wer: BeraterId,
    pub szenario: Szenario,
    pub start: Datum,
    pub fristen: [Frist; 2],
}

#[derive(Debug, PartialEq, Eq)]
pub struct Frist {
    pub monate: u8,
    pub ziel: Datum,
    pub chance: u8,
    pub ergebnis: Result<Messung, &'static str>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Messung {
    pub abstand_bp: i64,
    pub besser: bool,
    /// Quadratischer Prognosefehler mal 10 000. Pauschal 50 % ergibt immer 2 500.
    pub brier: u16,
}

impl Bilanz {
    pub fn mittel(&self, wer: BeraterId, monate: u8) -> (usize, Option<u64>) {
        let (mut n, mut summe) = (0_usize, 0_u64);
        for f in self
            .laeufe
            .iter()
            .flat_map(|l| &l.thesen)
            .filter(|t| t.wer == wer)
            .flat_map(|t| &t.fristen)
            .filter(|f| f.monate == monate)
        {
            if let Ok(m) = &f.ergebnis {
                n = n.saturating_add(1);
                summe = summe.saturating_add(u64::from(m.brier));
            }
        }
        (n, summe.checked_div(u64::try_from(n).unwrap_or(0)))
    }
}

fn nach_monaten(tag: Datum, monate: u8) -> Option<Datum> {
    let index = tag.monat().checked_sub(1)?.checked_add(monate)?;
    let jahr = tag.jahr().checked_add(u16::from(index.checked_div(12)?))?;
    let monat = index.checked_rem(12)?.checked_add(1)?;
    (1..=tag.tag())
        .rev()
        .find_map(|t| Datum::neu(jahr, monat, t))
}

fn gemeinsam(ab: Datum, platz: Boerse) -> Option<Datum> {
    (0..=31)
        .filter_map(|tage| ab.plus_tage(tage))
        .find(|&t| platz.handelstag(t) && Boerse::Xetra.handelstag(t))
}

#[derive(Default)]
struct Reihenfolge {
    antwort: BTreeMap<usize, usize>,
    wissen: BTreeMap<Datum, usize>,
}

impl Reihenfolge {
    fn belegt(&self, nr: usize, datum: Datum) -> bool {
        self.antwort
            .get(&nr)
            .zip(self.wissen.get(&datum))
            .is_some_and(|(a, w)| a < w)
    }
}

struct Pruefung<'a> {
    stand: &'a Stand,
    kurse: Kurse<'a>,
    ordnung: Reihenfolge,
}

impl Pruefung<'_> {
    fn messen(
        &self,
        nr: usize,
        isin: &Isin,
        z: Zeitraum,
        chance: u8,
    ) -> Result<Messung, &'static str> {
        if self
            .kurse
            .jetzt
            .frankfurt_tag()
            .is_none_or(|tag| tag < z.von)
        {
            return Err("Start steht aus");
        }
        let wissen = self
            .stand
            .wissensstichtag(z.von)
            .filter(|&w| w <= self.kurse.jetzt && self.ordnung.belegt(nr, z.von))
            .filter(|&w| Zeitpunkt::frankfurt(z.von, 9, 0, 0).is_some_and(|o| w < o))
            .ok_or("Zeitbeleg vor der Eröffnung fehlt")?;
        let etf =
            Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).map_err(|_| "EUNL fehlt")?;
        let eroeffnung = |id: &Isin| {
            let (platz, zeit, preis) = self.kurse.kurs(id, z.von)?.eroeffnung()?;
            (platz == boerse_von(id)? && zeit > wissen).then_some(preis)
        };
        let aktie_start = eroeffnung(isin).ok_or("Eröffnung der Aktie fehlt")?;
        let markt_start = eroeffnung(&etf).ok_or("Eröffnung von EUNL fehlt")?;
        if self.kurse.stoerung(isin, z) || self.kurse.stoerung(&etf, z) {
            return Err("Kapitalmaßnahme oder Splitverdacht");
        }
        let schluss = |id: &Isin| {
            let platz = boerse_von(id).ok_or("Börse fehlt")?;
            if platz.schluss(z.bis).is_none_or(|t| t > self.kurse.jetzt) {
                return Err("Ziel noch nicht erreicht");
            }
            self.kurse
                .kurs(id, z.bis)
                .filter(|b| b.quelle() == depot_kern::liste::quelle(platz))
                .map(|b| b.kurs().preis())
                .ok_or("Zielschluss fehlt")
        };
        let aktie_ziel = schluss(isin)?;
        let markt_ziel = schluss(&etf)?;
        let fehler = "Preisvergleich offen";
        let [w0, w1, e0, e1] =
            [aktie_start, aktie_ziel, markt_start, markt_ziel].map(|p| i128::from(p.fein()));
        let besser = w1.checked_mul(e0).ok_or(fehler)? > e1.checked_mul(w0).ok_or(fehler)?;
        let abweichung = u16::from(chance).abs_diff(if besser { 100 } else { 0 });
        Ok(Messung {
            abstand_bp: abstand_bp(aktie_start, aktie_ziel, markt_start, markt_ziel)
                .ok_or(fehler)?,
            besser,
            brier: abweichung.checked_mul(abweichung).ok_or(fehler)?,
        })
    }

    fn these(&self, tag: Datum, nr: usize, wer: BeraterId, szenario: Szenario) -> Option<These> {
        let platz = boerse_von(&szenario.isin)?;
        let start = gemeinsam(tag.plus_tage(1)?, platz)?;
        let frist = |monate, chance| {
            let ziel = gemeinsam(nach_monaten(start, monate)?, platz)?;
            let z = Zeitraum {
                von: start,
                bis: ziel,
            };
            Some(Frist {
                monate,
                ziel,
                chance,
                ergebnis: self.messen(nr, &szenario.isin, z, chance),
            })
        };
        let fristen = [frist(3, szenario.chance3)?, frist(6, szenario.chance6)?];
        Some(These {
            nr,
            wer,
            szenario,
            start,
            fristen,
        })
    }
}

/// Die Rohtexte müssen zu den übergebenen SHA-256-Abdrücken des geprüften Journals passen.
/// Das Lesemodul prüft den Abdruck vor der Rückgabe. Der Zeitraum grenzt die Simulationstage ein.
///
/// # Errors
/// Gibt einen Abbruch der Hintergrundprüfung unverändert weiter.
pub fn auswerten<E>(
    stand: &Stand,
    eintraege: &[(Art, String)],
    jetzt: Zeitpunkt,
    zeitraum: Option<RangeInclusive<Datum>>,
    mut rohtext: impl FnMut(&str) -> Option<String>,
    schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<Bilanz, E> {
    let mut bilanz = Bilanz::default();
    let ki = stand.ki();
    let zeitraum = zeitraum.map(RangeInclusive::into_inner);
    let mut laeufe = BTreeMap::new();
    let mut gesehen = BTreeSet::new();
    let mut auftraege = Vec::new();
    for (nr, b) in ki.buchungen().iter().enumerate() {
        schritt()?;
        if zeitraum.is_some_and(|(von, bis)| b.datum < von || b.datum > bis)
            || jetzt.frankfurt_tag().is_none_or(|t| b.datum > t)
            || ki.buchungsbeleg(nr) != Some((KiZweck::Simulation, true))
            || ki.buchungsbereich(nr) != Some(KiKontobereich::Papier)
        {
            continue;
        }
        let Some(a) = ki
            .aufruf(nr)
            .filter(|a| a.ergebnis == KiAufrufErgebnis::Beantwortet)
        else {
            continue;
        };
        let Some(f) = a.frage.as_deref().and_then(&mut rohtext) else {
            bilanz.ohne_rohbeleg = bilanz.ohne_rohbeleg.saturating_add(1);
            continue;
        };
        let Some((id, frage)) = belege::frage(b.berater, a, &f) else {
            continue;
        };
        let lauf = (b.datum, id);
        // Dieselbe erste Meinung darf nie durch eine spätere ersetzt werden.
        if !gesehen.insert((lauf.clone(), b.berater)) {
            bilanz.verworfen = bilanz.verworfen.saturating_add(1);
            continue;
        }
        let Some(antwort) = a.antwort.as_deref().and_then(&mut rohtext) else {
            bilanz.ohne_rohbeleg = bilanz.ohne_rohbeleg.saturating_add(1);
            continue;
        };
        match belege::antwort(b.berater, &antwort, &frage) {
            None => bilanz.verworfen = bilanz.verworfen.saturating_add(1),
            Some(s) if s.is_empty() => {
                bilanz.ohne_szenario = bilanz.ohne_szenario.saturating_add(1);
            }
            Some(s) => auftraege.push((lauf, nr, b.berater, s)),
        }
    }
    if auftraege.is_empty() {
        return Ok(bilanz);
    }
    let mut ordnung = Reihenfolge::default();
    for (i, (art, text)) in eintraege.iter().enumerate() {
        schritt()?;
        match art {
            Art::KiAufruf => {
                if let Some(nr) = text.split_once(';').and_then(|(n, _)| n.parse().ok()) {
                    ordnung.antwort.insert(nr, i);
                }
            }
            Art::Wissensstichtag => {
                if let Some(tag) = text.split_once(';').and_then(|(d, _)| Datum::lies(d)) {
                    ordnung.wissen.insert(tag, i);
                }
            }
            _ => {}
        }
    }
    let pruefung = Pruefung {
        stand,
        kurse: Kurse::neu(stand, jetzt, schritt)?,
        ordnung,
    };
    for (lauf, nr, wer, gruppe) in auftraege {
        schritt()?;
        let tag = lauf.0;
        for s in gruppe {
            if let Some(these) = pruefung.these(tag, nr, wer, s) {
                laeufe
                    .entry(lauf.clone())
                    .or_insert_with(|| Lauf {
                        tag,
                        thesen: Vec::new(),
                    })
                    .thesen
                    .push(these);
            } else {
                bilanz.verworfen = bilanz.verworfen.saturating_add(1);
            }
        }
    }
    bilanz.laeufe = laeufe.into_values().collect();
    bilanz
        .laeufe
        .sort_by_key(|l| std::cmp::Reverse((l.tag, l.thesen.first().map(|t| t.nr))));
    Ok(bilanz)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monatsende_schaltjahr_und_beidseitiger_handelskalender() -> Result<(), String> {
        let d = |s| Datum::lies(s).ok_or("Tag");
        assert_eq!(nach_monaten(d("2027-11-30")?, 3), Some(d("2028-02-29")?));
        let start = d("2026-08-31")?;
        assert_eq!(nach_monaten(start, 3), Some(d("2026-11-30")?));
        let februar = nach_monaten(start, 6).ok_or("Monat")?;
        assert_eq!(februar, d("2027-02-28")?);
        assert_eq!(gemeinsam(februar, Boerse::Xetra), Some(d("2027-03-01")?));
        // US-Feiertag am Montag, Xetra geöffnet.
        let montag = d("2026-09-07")?;
        assert_eq!(gemeinsam(montag, Boerse::Xetra), Some(montag));
        assert_eq!(gemeinsam(montag, Boerse::Nyse), Some(d("2026-09-08")?));
        Ok(())
    }

    #[test]
    fn aufruf_muss_vor_dem_stichtag_im_journal_stehen() -> Result<(), String> {
        let tag = Datum::lies("2026-12-18").ok_or("Tag")?;
        let r = Reihenfolge {
            antwort: BTreeMap::from([(1, 25), (2, 27)]),
            wissen: BTreeMap::from([(tag, 26)]),
        };
        assert!(r.belegt(1, tag));
        assert!(!r.belegt(2, tag));
        assert!(!r.belegt(3, tag));
        Ok(())
    }
}
