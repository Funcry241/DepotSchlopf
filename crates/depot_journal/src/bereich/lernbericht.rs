//! Nur bestätigte Echtwerte. Keine Papierkurse, Kontodaten oder freien
//! Journaltexte in der Beratung. Wiederholbar aus dem dauerhaften Journal.
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use super::{Bereich, Echt};
use depot_kern::Datum;

type Reihe = BTreeMap<Datum, i64>;

impl Bereich<Echt> {
    /// Dieselbe verdichtete Sicht für die lokale Anzeige und beide Erstmeinungen.
    pub fn lernbericht(&self, tag: Datum) -> Option<String> {
        let aktuell = || Self::laden(self.basis()).ok().flatten().as_ref() == Some(self);
        if !aktuell() {
            return None;
        }
        let pfad = self.daten().join("journal.txt");
        let seit = Instant::now();
        let mut schritt = || {
            if seit.elapsed() > Duration::from_secs(3) {
                return Err("Lernbericht vertagt".into());
            }
            Ok(())
        };
        let (bericht, marke) = crate::Journal::pruefe_im_hintergrund(
            &pfad,
            48 * 1024 * 1024,
            &mut schritt,
            |stand, _, _, marke, _| {
                stand.echte_reserve(self.konto()).ok().flatten()?;
                let reihe = werte(stand.beobachtungen(), tag)?;
                Some((bericht(&reihe, tag)?, marke))
            },
        )
        .ok()??;
        (aktuell() && crate::Journal::hintergrund_abdruck(&pfad).ok()? == marke).then_some(bericht)
    }
}

fn werte(belege: &[(Datum, String)], tag: Datum) -> Option<Reihe> {
    let mut reihe = Reihe::new();
    for (datum, text) in belege {
        let Some(zahl) = text.strip_prefix("echt-wert-v1;") else {
            continue;
        };
        if *datum >= tag {
            continue;
        }
        let wert = zahl.parse::<i64>().ok()?;
        if wert <= 0 || reihe.last_key_value().is_some_and(|(alt, _)| alt > datum) {
            return None;
        }
        reihe.insert(*datum, wert);
    }
    Some(reihe)
}

fn ziel(tag: Datum, monate: u8) -> Option<Datum> {
    let index = tag.monat().checked_sub(1)?.checked_add(monate)?;
    let jahr = tag.jahr().checked_add(u16::from(index / 12))?;
    (1..=tag.tag())
        .rev()
        .find_map(|t| Datum::neu(jahr, (index % 12).checked_add(1)?, t))
}

// Letzte Beobachtung vor oder am Vergleichstag, höchstens eine Woche älter.
fn lage(reihe: &Reihe, tag: Datum, wert: i64) -> Option<Ordering> {
    let ab = tag.plus_tage(-30)?;
    let (_, alt) = reihe.range(ab.plus_tage(-7)?..=ab).next_back()?;
    Some(wert.cmp(alt))
}

#[derive(Default, Debug, PartialEq, Eq)]
struct Bilanz {
    hoeher: usize,
    gleich: usize,
    tiefer: usize,
}

impl Bilanz {
    fn anzahl(&self) -> usize {
        self.hoeher
            .saturating_add(self.gleich)
            .saturating_add(self.tiefer)
    }
    fn text(&self) -> String {
        let n = self.anzahl();
        if n < 3 {
            return format!("offen ({n} von mindestens 3 Zeiträumen)");
        }
        format!(
            "{} höher, {} gleich, {} tiefer",
            self.hoeher, self.gleich, self.tiefer
        )
    }
}

impl Bilanz {
    fn ergaenze(&mut self, ausgang: Ordering) {
        let zahl = match ausgang {
            Ordering::Greater => &mut self.hoeher,
            Ordering::Equal => &mut self.gleich,
            Ordering::Less => &mut self.tiefer,
        };
        *zahl = zahl.saturating_add(1);
    }

    fn fehler(&self, ausgang: Ordering) -> Option<u64> {
        if self.anzahl() < 3 {
            return None;
        }
        let n = u64::try_from(self.anzahl()).ok()?.checked_add(2)?;
        let ja = u64::try_from(self.hoeher).ok()?.checked_add(1)?;
        let chance = ja.checked_mul(100)?.checked_add(n / 2)?.checked_div(n)?;
        Some(
            chance
                .abs_diff(if ausgang == Ordering::Greater { 100 } else { 0 })
                .saturating_pow(2),
        )
    }
}

#[derive(Default)]
struct Lernen {
    alle: Bilanz,
    je_lage: BTreeMap<Ordering, Bilanz>,
    proben: u64,
    fehler: u64,
    vergleich: u64,
}

impl Lernen {
    fn fall(&mut self, richtung: Ordering, ausgang: Ordering) {
        let gruppe = self.je_lage.entry(richtung).or_default();
        // Zuerst gegen die bis dahin bekannten Fälle prüfen, erst danach lernen.
        if let Some((muster, basis)) = gruppe.fehler(ausgang).zip(self.alle.fehler(ausgang)) {
            self.proben = self.proben.saturating_add(1);
            self.fehler = self.fehler.saturating_add(muster);
            self.vergleich = self.vergleich.saturating_add(basis);
        }
        gruppe.ergaenze(ausgang);
        self.alle.ergaenze(ausgang);
    }

    fn zeile(&self, muster: Option<Ordering>) -> String {
        let passend = muster.map_or_else(
            || "offen".into(),
            |m| {
                self.je_lage
                    .get(&m)
                    .map_or_else(|| Bilanz::default().text(), Bilanz::text)
            },
        );
        let mut text = format!(
            "bei gleicher Ausgangslage {passend} · über alle Ausgangslagen {}",
            self.alle.text()
        );
        if let Some((m, b)) = self
            .fehler
            .checked_div(self.proben)
            .zip(self.vergleich.checked_div(self.proben))
        {
            let _ = write!(
                text,
                " · {} spätere Fälle mit quadratischem Fehler für einen Anstieg (kleiner ist besser) · Muster {m}, Vergleich {b}",
                self.proben
            );
        } else {
            text.push_str(" · spätere Gegenprobe offen");
        }
        text
    }
}

// Von vorne, damit spätere Beobachtungen keine früheren Fenster verschieben.
// Derselbe Zielwert darf nicht gleichzeitig Startwert des nächsten Falls sein.
fn lerne(reihe: &Reihe, monate: u8) -> Lernen {
    let mut bilanz = Lernen::default();
    let mut bis = None;
    for (&tag, &wert) in reihe {
        if bis.is_some_and(|grenze| tag <= grenze) {
            continue;
        }
        let Some(richtung) = lage(reihe, tag, wert) else {
            continue;
        };
        let Some(ab) = ziel(tag, monate) else {
            continue;
        };
        let Some((&ende, preis)) = reihe.range(ab..).next() else {
            break;
        };
        if ab.plus_tage(7).is_none_or(|frist| ende > frist) {
            continue;
        }
        bilanz.fall(richtung, preis.cmp(&wert));
        bis = Some(ende);
    }
    bilanz
}

fn bericht(reihe: &Reihe, tag: Datum) -> Option<String> {
    let (&letzter, &wert) = reihe.last_key_value()?;
    if letzter >= tag || letzter < tag.plus_tage(-7)? {
        return None;
    }
    let muster = lage(reihe, letzter, wert);
    let status = match muster {
        Some(Ordering::Greater) => "höher",
        Some(Ordering::Equal) => "gleich",
        Some(Ordering::Less) => "tiefer",
        None => "offen, Vergleichswert fehlt",
    };
    let mut text = format!(
        "Echtgeld · Stand {letzter} · {} Beobachtungstage. Depotwert gegenüber rund 30 Tagen zuvor · {status}.",
        reihe.len()
    );
    for monate in [3, 6] {
        let _ = write!(
            text,
            "\nNach {monate} Monaten · {}",
            lerne(reihe, monate).zeile(muster)
        );
    }
    text.push_str("\nHistorische Gegenprobe je Horizont mit getrennten Zeiträumen. Nominale Depotwerte einschließlich Bargeld. Ein- und Auszahlungen können das Bild verändern. Keine Renditeprognose. Prüfe Gegenargumente und Datenlücken. Daraus folgt keine Handelsfreigabe.");
    Some(text)
}

#[cfg(test)]
mod tests;
