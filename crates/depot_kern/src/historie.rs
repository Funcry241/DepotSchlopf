//! B6.6 · Lokale, unbereinigte Xetra-Belege. Keine Handelskurse.
use crate::{Boerse, Datum, Isin, Preis, Zeitpunkt};
use std::collections::BTreeMap;

pub const MAX_BYTES: u64 = 1_048_576;
const KOPF: &str = "ISIN;MIC;Waehrung;Tag;Schluss_unbereinigt;Brutto_ex;Zahltag;Bruch;Quelle";

#[derive(Debug, PartialEq, Eq)]
pub struct Tag {
    pub schluss: Preis,
    // None ist unbekannt. Nur eine ausdrücklich belegte Null bedeutet keine Zahlung.
    pub brutto: Option<Preis>,
    pub zahlung: Option<Datum>,
    pub bruch: bool,
}

fn zeile(s: &str, id: &Isin, jetzt: Zeitpunkt) -> Option<(Datum, Tag)> {
    let mut felder = s.split(';');
    let [isin, mic, waehrung, datum, kurs, ex, zahlung, bruch, quelle] =
        std::array::from_fn(|_| felder.next().unwrap_or_default());
    if felder.next().is_some()
        || isin != id.als_str()
        || mic != "XETR"
        || waehrung != "EUR"
        || quelle.is_empty()
        || quelle.len() > 80
        || !quelle
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        || !quelle.starts_with(|c: char| c.is_ascii_alphanumeric())
    {
        return None;
    }
    let tag = Datum::lies(datum)?;
    if tag.to_string() != datum
        || !Boerse::Xetra.handelstag(tag)
        || Boerse::Xetra.schluss(tag)? > jetzt
    {
        return None;
    }
    let schluss = Preis::lies_euro(kurs)?;
    let brutto = if ex.is_empty() {
        None
    } else {
        Some(Preis::lies_euro(ex)?)
    };
    let zahlung = if zahlung.is_empty() {
        None
    } else {
        Some(Datum::lies(zahlung)?)
    };
    let bruch = match bruch {
        "ja" => true,
        "nein" => false,
        _ => return None,
    };
    if schluss <= Preis::NULL
        || zahlung.is_some_and(|d| d < tag || brutto.is_none_or(|b| b <= Preis::NULL))
    {
        return None;
    }
    Some((
        tag,
        Tag {
            schluss,
            brutto,
            zahlung,
            bruch,
        },
    ))
}

/// Erst nach vollständiger Prüfung verfügbar. Fehler nennt nur die Zeilennummer.
pub fn lesen(csv: &str, id: &Isin, jetzt: Zeitpunkt) -> Result<BTreeMap<Datum, Tag>, usize> {
    let mut zeilen = csv.trim_start_matches('\u{feff}').lines().enumerate();
    if csv.len() > 1_048_576 || zeilen.next() != Some((0, KOPF)) {
        return Err(1);
    }
    let mut tage = BTreeMap::new();
    for (i, s) in zeilen {
        let n = i.saturating_add(1);
        let (tag, wert) = zeile(s, id, jetzt).ok_or(n)?;
        if tage.insert(tag, wert).is_some() {
            return Err(n);
        }
    }
    if tage.is_empty() {
        return Err(2);
    }
    Ok(tage)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ZEILE: &str = "DE000A1EWWW0;XETR;EUR;2025-01-02;100.23;1.25;2025-01-07;nein;Archiv1";
    fn probe(s: &str) -> Result<BTreeMap<Datum, Tag>, usize> {
        let id = Isin::neu("DE000A1EWWW0").map_err(|_| 0usize)?;
        let jetzt =
            Zeitpunkt::neu(Datum::lies("2025-01-03").ok_or(0usize)?, 9, 0, 0).ok_or(0usize)?;
        lesen(&format!("\u{feff}{KOPF}\r\n{s}\r\n"), &id, jetzt)
    }
    #[test]
    fn beleg_und_luecke_bleiben_unterscheidbar() -> Result<(), usize> {
        for (eingabe, wert) in [
            ("", None),
            ("0", Some(Preis::NULL)),
            ("1.25", Preis::lies_euro("1.25")),
        ] {
            let zeile = ZEILE.replace("1.25;2025-01-07", &format!("{eingabe};"));
            let tage = probe(&zeile)?;
            assert_eq!(tage.values().next().ok_or(0usize)?.brutto, wert);
        }
        let tage = probe(&ZEILE.replace("nein", "ja"))?;
        let t = tage.values().next().ok_or(0usize)?;
        assert!(t.bruch);
        assert_eq!(t.zahlung, Datum::lies("2025-01-07"));
        Ok(())
    }
    #[test]
    fn keine_teilannahme() {
        assert_eq!(probe(&format!("{ZEILE}\n{ZEILE}")), Err(3));
        for (von, nach) in [
            ("XETR", "XFRA"),
            ("EUR", "USD"),
            ("DE000A1EWWW0", "DE000BAY0017"),
            ("01-02", "01-03"),
            ("01-02", "01-01"),
            ("100.23", "0"),
            ("100.23", "1e5"),
            ("01-07", "01-01"),
            ("1.25", "0"),
            ("nein", ""),
            ("Archiv1", "=A1"),
            ("Archiv1", ""),
        ] {
            assert_eq!(probe(&ZEILE.replace(von, nach)), Err(2), "{nach}");
        }
    }
}
