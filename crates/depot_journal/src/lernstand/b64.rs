//! Die Uhrzeit im Dateinamen gehört zum Beleg. Kein Ersatz durch den jüngsten Abruf.
use super::{Datum, Liste};
use depot_kern::{
    Boerse, Isin, Zeitpunkt,
    dividenden::{Reihe, aktien},
};
use depot_kern::{
    json::{self, Json},
    liste::Wert,
};
use std::{collections::BTreeMap, sync::OnceLock};

fn bekannt(roh: &str) -> bool {
    let Ok(Json::Objekt(felder)) = json::lies(roh) else {
        return false;
    };
    felder.iter().all(|(k, v)| match (k.as_str(), v) {
        ("symbol", Json::Text(_)) => true,
        ("currency", Json::Text(w)) => w == "EUR",
        ("data", Json::Liste(zeilen)) => zeilen.iter().all(|z| {
            let Json::Objekt(posten) = z else {
                return false;
            };
            posten.iter().all(|(k, v)| match k.as_str() {
                "currency" => v.text() == Some("EUR"),
                "amount" => v
                    .text()
                    .is_some_and(|s| depot_kern::Preis::lies_euro(s).is_some()),
                "ex_dividend_date" | "payment_date" | "record_date" | "declaration_date" => {
                    matches!(v, Json::Null)
                        || v.text().is_some_and(|s| {
                            matches!(s, "None" | "" | "null") || Datum::lies(s).is_some()
                        })
                }
                _ => false,
            })
        }),
        _ => false,
    })
}

pub const MAX_BYTES: usize = 262_144;

pub fn name(pfad: &str) -> Option<(Isin, Zeitpunkt)> {
    let (isin, zeit) = pfad
        .strip_prefix("b64-")?
        .strip_suffix(".json")?
        .split_once('-')?;
    let id = Isin::neu(isin).ok()?;
    let ab = Zeitpunkt::aus_sekunden(zeit.parse().ok()?)?;
    (id.als_str() == isin && ab.sekunden().to_string() == zeit).then_some((id, ab))
}

pub fn gueltig(pfad: &str, bytes: &[u8]) -> bool {
    static WERTE: OnceLock<Option<Vec<Wert>>> = OnceLock::new();
    let Some((id, ab)) = name(pfad) else {
        return false;
    };
    let Some(wert) = WERTE
        .get_or_init(aktien)
        .as_ref()
        .and_then(|v| v.iter().find(|w| w.isin == id))
    else {
        return false;
    };
    std::str::from_utf8(bytes)
        .is_ok_and(|text| bekannt(text) && Reihe::lesen(wert, ab, text).is_some())
}

pub(super) fn grenze(pfad: &str) -> usize {
    if pfad.starts_with("b64-") {
        MAX_BYTES
    } else {
        131_072
    }
}

// Ein Abruf am Folgemorgen gehört noch zum vorherigen Bewertungstag.
pub(super) fn tag(ab: Zeitpunkt) -> Option<Datum> {
    let d = ab.frankfurt_tag()?;
    if !Boerse::Xetra.handelstag(d) {
        return Boerse::Xetra.bezugstag(d);
    }
    if ab >= Boerse::Xetra.schluss(d)? {
        return Some(d);
    }
    if ab < Zeitpunkt::frankfurt(d, 9, 0, 0)? {
        return Boerse::Xetra.bezugstag(d);
    }
    None
}

pub(super) fn passt(pfad: &str, datum: Datum) -> bool {
    name(pfad).is_some_and(|(_, ab)| tag(ab) == Some(datum))
}

// Nach der Bindung hinzugemischte Abrufe im selben Fenster verändern den
// fachlichen Gruppenabdruck. Jüngere Belege außerhalb bleiben eigenständig.
type Fenster = BTreeMap<(Isin, Datum), Zeitpunkt>;
fn grenzen(stand: &BTreeMap<String, Vec<u8>>, liste: &Liste) -> Result<Fenster, String> {
    let mut bis = BTreeMap::new();
    for (pfad, (datum, _)) in liste {
        let Some((id, ab)) = name(pfad) else { continue };
        let roh = format!("papier/bewaehrung/S4/{datum}.roh");
        let zeit = stand
            .get(&roh)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|s| s.split_once(' '))
            .and_then(|(z, _)| Zeitpunkt::lies(z))
            .ok_or_else(|| format!("fehlt oder unlesbar {roh}"))?;
        if ab > zeit
            || !zeit
                .frankfurt_tag()
                .is_some_and(|d| Boerse::Xetra.handelstag(d))
            || tag(zeit) != Some(*datum)
        {
            return Err(format!("falscher Stichtag {pfad}"));
        }
        bis.insert((id, *datum), zeit);
    }
    Ok(bis)
}

pub(super) fn fenster(stand: &BTreeMap<String, Vec<u8>>, liste: &Liste) -> Result<(), String> {
    let bis = grenzen(stand, liste)?;
    for pfad in stand.keys() {
        if !liste.contains_key(pfad)
            && let Some((id, ab)) = name(pfad)
            && let Some(d) = tag(ab)
            && bis.get(&(id, d)).is_some_and(|z| ab <= *z)
        {
            return Err(format!("zusätzlicher Beleg {pfad}"));
        }
    }
    Ok(())
}

/// Nur bei der Erstellung filtern. Die Rückprobe liest die komplette damalige Auswahl.
pub fn auswahl(
    stand: &BTreeMap<String, Vec<u8>>,
    sekunden: i64,
) -> Result<impl Fn(&str) -> Result<bool, &'static str> + 'static, &'static str> {
    let jetzt = Zeitpunkt::aus_sekunden(sekunden).ok_or("Uhrzeit ungültig")?;
    let liste = stand
        .get(super::DATEI)
        .map(|b| super::laden(b))
        .transpose()?
        .unwrap_or_default();
    let bis = grenzen(stand, &liste).unwrap_or_default();
    let offen =
        tag(jetzt).filter(|d| !liste.contains_key(&format!("papier/bewaehrung/S4/{d}.roh")));
    Ok(move |pfad: &str| {
        if liste.contains_key(pfad) {
            return Ok(true);
        }
        let Some((id, ab)) = name(pfad) else {
            return Ok(false);
        };
        let Some(d) = tag(ab) else { return Ok(false) };
        if bis.get(&(id, d)).is_some_and(|z| ab <= *z) {
            return Err("zusätzlicher Abruf im gebundenen Fenster");
        }
        Ok(Some(d) == offen && ab <= jetzt)
    })
}

#[test]
fn offenes_fenster_und_gebundener_stichtag() -> Result<(), String> {
    use super::{DATEI, anzeige, sha256_hex, text};
    let mut stand = BTreeMap::new();
    let abruf = "b64-DE0007164600-1768323600.json";
    let zusatz = "b64-DE0007164600-1768323660.json";
    let spaeter = "b64-DE0007164600-1768323960.json";
    let roh = "papier/bewaehrung/S4/2026-01-13.roh";
    let d = Datum::neu(2026, 1, 13).ok_or("Tag")?;
    let filter = auswahl(&stand, 1_768_323_900)?;
    assert!(filter(abruf)? && filter(zusatz)? && !filter(spaeter)?);
    assert!(!auswahl(&stand, 1_768_377_600)?(abruf)?);
    let mut liste = Liste::new();
    for (p, b) in [(abruf, "Original"), (roh, "2026-01-13T17:05:00Z Rohbeleg")] {
        liste.insert(p.into(), (d, sha256_hex(b.as_bytes())));
        stand.insert(p.into(), b.as_bytes().to_vec());
    }
    stand.insert(DATEI.into(), text(&liste).into_bytes());
    let filter = auswahl(&stand, 1_768_400_000)?;
    assert!(filter(abruf)? && !filter(spaeter)? && filter(zusatz).is_err());
    stand.insert(spaeter.into(), vec![]);
    assert!(anzeige(&stand).starts_with("vollständig"));
    stand.insert(zusatz.into(), vec![]);
    assert!(anzeige(&stand).contains("zusätzlicher Beleg"));
    stand.remove(abruf);
    assert!(anzeige(&stand).contains("fehlt b64-"));
    Ok(())
}
