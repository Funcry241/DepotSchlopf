//! Aus den lokalen B6.4-Belegen nur die jüngste Fassung je Aktie bis zum Stichtag.
use super::{BTreeMap, Isin, Path, Zeitpunkt, fs, textdatei};
use depot_kern::dividenden::{Buch, Reihe, aktien};

pub(super) fn name(name: &str) -> Option<(Isin, Zeitpunkt)> {
    let (isin, zeit) = name
        .strip_prefix("b64-")?
        .strip_suffix(".json")?
        .split_once('-')?;
    let sekunden = zeit.parse::<i64>().ok()?;
    if zeit != sekunden.to_string() {
        return None;
    }
    Some((Isin::neu(isin).ok()?, Zeitpunkt::aus_sekunden(sekunden)?))
}

pub(super) fn laden(daten: &Path, jetzt: Zeitpunkt) -> Buch {
    let mut buch = Buch::default();
    let (Some(werte), Ok(dateien)) = (aktien(), fs::read_dir(daten)) else {
        return buch;
    };
    let mut letzte = BTreeMap::new();
    for datei in dateien {
        let Ok(d) = datei else {
            return buch;
        };
        let Some((id, t)) = d.file_name().to_str().and_then(name) else {
            continue;
        };
        if t <= jetzt && werte.iter().any(|w| w.isin == id) {
            let stand = letzte.entry(id).or_insert((t, d.path()));
            if t > stand.0 {
                *stand = (t, d.path());
            }
        }
    }
    for w in werte {
        let Some((t, pfad)) = letzte.get(&w.isin) else {
            continue;
        };
        if let Ok(Some(roh)) = textdatei(pfad)
            && let Some(reihe) = Reihe::lesen(&w, *t, &roh)
        {
            buch.0.insert(w.isin, reihe);
        }
    }
    buch
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dividenden_stichtag_und_beschaedigter_neuer_beleg() -> Result<(), String> {
        let daten = std::env::temp_dir().join(format!("depot-b64-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let ergebnis = pruefe(&daten);
        fs::remove_dir_all(daten).map_err(|e| e.to_string())?;
        ergebnis
    }
    fn pruefe(daten: &Path) -> Result<(), String> {
        let w = aktien().and_then(|v| v.into_iter().next()).ok_or("Liste")?;
        let roh = format!(
            r#"{{"symbol":"{}","data":[{{"ex_dividend_date":"2020-05-04","amount":"1.00","payment_date":"2020-05-08"}}]}}"#,
            w.kuerzel
        );
        for (t, s) in [(1_700_000_000, &*roh), (1_700_000_001, "{}")] {
            fs::write(daten.join(format!("b64-{}-{t}.json", w.isin.als_str())), s)
                .map_err(|e| e.to_string())?;
        }
        for (t, n) in [(1_699_999_999, 0), (1_700_000_000, 1), (1_700_000_001, 0)] {
            assert_eq!(
                laden(daten, Zeitpunkt::aus_sekunden(t).ok_or("Zeit")?)
                    .0
                    .len(),
                n
            );
        }
        Ok(())
    }
}
