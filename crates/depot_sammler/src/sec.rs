//! Pflichtmeldungen der beobachteten US-Unternehmen aus SEC EDGAR (#556).

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use depot_journal::{Journal, NachrichtBeleg};
use depot_kern::json::{self, Json};
use depot_kern::liste::{SEC_CIK, Wert, beobachtungsliste};
use depot_kern::quelle::{DATEI_SEC_KONTAKT, QUELLE_SEC, sec_kontakt_zeile};
use depot_kern::{Boerse, Datum, Zeitpunkt};

use crate::Zugang;

#[cfg(test)]
mod tests;
use crate::ergebnisse::merke_abruf;
use crate::netz::{Https, MAX_SEC_ANTWORT, SecNetzFehler};
use crate::sammeln::lege_ab;

const MAX_MELDUNGEN: usize = 5;
const MAX_ALTER_SEKUNDEN: i64 = 96 * 60 * 60;
const PAUSE: Duration = Duration::from_millis(500);
const LAUF_SEKUNDEN: i64 = 30;
const ABRUF_SEKUNDEN: u64 = 7;
const MAX_KONTAKT_BYTES: u64 = 802;

#[derive(Debug, Default)]
pub struct SecBericht {
    pub neu: usize,
    pub gelesen: usize,
    pub rohdateien: usize,
    pub rohbytes: usize,
    pub fehler: Vec<String>,
    pub hinweis: Option<&'static str>,
}

#[derive(Debug)]
struct Meldung {
    zeit: Zeitpunkt,
    link: String,
    titel: String,
}

struct Antwort {
    cik: &'static str,
    abruf: Zeitpunkt,
    roh: Vec<u8>,
}

struct Kandidat {
    meldung: Meldung,
    antwort: Rc<Antwort>,
}

fn fensterbeginn(abruf: Zeitpunkt) -> Option<Zeitpunkt> {
    let utc_tag = abruf.datum()?;
    let ny_tag = if abruf < Zeitpunkt::new_york(utc_tag, 0, 0, 0)? {
        utc_tag.plus_tage(-1)?
    } else {
        utc_tag
    };
    let vortag = Boerse::Nyse.bezugstag(ny_tag)?;
    let mitternacht = Zeitpunkt::new_york(vortag, 0, 0, 0)?;
    let untergrenze = Zeitpunkt::aus_sekunden(abruf.sekunden().checked_sub(MAX_ALTER_SEKUNDEN)?)?;
    Some(mitternacht.max(untergrenze))
}

fn annahmezeit(text: &str) -> Option<Zeitpunkt> {
    if let Some((sekunden, nachkomma)) = text.split_once('.') {
        let ziffern = nachkomma.strip_suffix('Z')?;
        if ziffern.is_empty() || !ziffern.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        return Zeitpunkt::lies(&format!("{sekunden}Z"));
    }
    Zeitpunkt::lies(text)
}

fn indexlink(cik: &str, accession: &str) -> Option<String> {
    let (a, rest) = accession.split_once('-')?;
    let (b, c) = rest.split_once('-')?;
    if a.len() != 10
        || b.len() != 2
        || c.len() != 6
        || ![a, b, c]
            .into_iter()
            .all(|teil| teil.bytes().all(|v| v.is_ascii_digit()))
    {
        return None;
    }
    let cik = cik.trim_start_matches('0');
    Some(format!(
        "https://www.sec.gov/Archives/edgar/data/{cik}/{a}{b}{c}/{accession}-index.htm"
    ))
}

fn punktnummer(punkt: &str) -> bool {
    punkt.split_once('.').is_some_and(|(a, b)| {
        a.len() == 1 && b.len() == 2 && a.bytes().chain(b.bytes()).all(|v| v.is_ascii_digit())
    })
}

fn punkte(items: &str) -> Option<String> {
    let aus = items
        .split(',')
        .map(str::trim)
        .filter(|p| !matches!(*p, "" | "9.01"));
    let mut texte = Vec::new();
    for punkt in aus {
        let text = match punkt {
            "1.01" => "Wesentlicher Vertrag".into(),
            "1.03" => "Insolvenz".into(),
            "2.01" => "Kauf oder Verkauf von Unternehmensteilen".into(),
            "2.02" => "Geschäftsergebnis".into(),
            "2.06" => "Wertminderung".into(),
            "5.02" => "Wechsel in Vorstand oder Aufsichtsrat".into(),
            "7.01" => "Mitteilung an Anleger".into(),
            "8.01" => "Sonstiges".into(),
            _ if punktnummer(punkt) => format!("Punkt {punkt}"),
            _ => return None,
        };
        if !texte.contains(&text) {
            texte.push(text);
        }
    }
    Some(texte.join(" und "))
}

fn ohne_kontakt(json: &Json, kontakt: &str) -> bool {
    let frei = |wert: &str| {
        !wert.contains(kontakt)
            && !kontakt
                .split_whitespace()
                .filter(|teil| teil.contains('@'))
                .any(|teil| wert.contains(teil))
    };
    match json {
        Json::Text(wert) => frei(wert),
        Json::Liste(werte) => werte.iter().all(|wert| ohne_kontakt(wert, kontakt)),
        Json::Objekt(felder) => felder
            .iter()
            .all(|(name, wert)| frei(name) && ohne_kontakt(wert, kontakt)),
        _ => true,
    }
}

fn spalten<'a>(json: &'a Json, cik: &str) -> Option<[&'a [Json]; 5]> {
    let kennung = json.feld("cik")?;
    let wert = kennung.anzahl().or_else(|| kennung.text()?.parse().ok())?;
    let filings = json.feld("filings")?;
    let recent = filings.feld("recent")?;
    if Some(wert) != cik.parse().ok()
        || [json, filings, recent]
            .iter()
            .any(|objekt| objekt.doppelte_felder())
    {
        return None;
    }
    let spalten = [
        recent.feld("form")?.liste()?,
        recent.feld("accessionNumber")?.liste()?,
        recent.feld("acceptanceDateTime")?.liste()?,
        recent.feld("filingDate")?.liste()?,
        recent.feld("items")?.liste()?,
    ];
    let [form, ..] = spalten;
    spalten
        .iter()
        .all(|s| s.len() == form.len())
        .then_some(spalten)
}

fn lies_meldungen(json: &Json, cik: &str, wert: &Wert, abruf: Zeitpunkt) -> Option<Vec<Meldung>> {
    let von = fensterbeginn(abruf)?;
    let [formen, accession, annahme, daten, items] = spalten(json, cik)?;
    let mut meldungen = Vec::new();
    for (i, form) in formen.iter().enumerate() {
        let form = form.text()?;
        if !matches!(form, "8-K" | "8-K/A") {
            continue;
        }
        let zeit = annahmezeit(annahme.get(i)?.text()?)?;
        if zeit < von || zeit > abruf {
            continue;
        }
        let link = indexlink(cik, accession.get(i)?.text()?)?;
        let tag = Datum::lies(daten.get(i)?.text()?)?;
        let punkte = punkte(items.get(i)?.text()?)?;
        let kategorie = if punkte.is_empty() {
            String::new()
        } else {
            format!(" ({punkte})")
        };
        let titel = format!(
            "{} ({}): Pflichtmeldung {form}{kategorie}, eingereicht {:02}.{:02}.{}",
            wert.name,
            wert.isin,
            tag.tag(),
            tag.monat(),
            tag.jahr(),
        );
        meldungen.push(Meldung { zeit, link, titel });
    }
    Some(meldungen)
}

fn kontakt_laden(daten: &Path) -> Result<Option<String>, &'static str> {
    let pfad = daten.join(DATEI_SEC_KONTAKT);
    match pfad.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Ok(daten) if daten.is_file() => (),
        _ => return Err("Kontaktdatei nicht lesbar"),
    }
    let mut text = String::new();
    File::open(pfad)
        .and_then(|datei| {
            datei
                .take(MAX_KONTAKT_BYTES.saturating_add(1))
                .read_to_string(&mut text)
        })
        .map_err(|_| "Kontaktdatei nicht lesbar")?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    if u64::try_from(text.len()).map_or(true, |n| n > MAX_KONTAKT_BYTES) {
        return Err("Kontakt ungültig");
    }
    sec_kontakt_zeile(&text)
        .map(|zeile| Some(zeile.to_owned()))
        .ok_or("Kontakt ungültig")
}

struct Lauf<'a> {
    daten: &'a Path,
    kontakt: &'a str,
    zugang: &'a Zugang,
    werte: &'a [Wert],
}

fn zeitgrenze(beginn: Zeitpunkt, jetzt: Zeitpunkt, tag: Datum) -> Option<Duration> {
    if jetzt.frankfurt_tag() != Some(tag) || jetzt < beginn {
        return None;
    }
    let dauer = jetzt.sekunden().checked_sub(beginn.sekunden())?;
    let rest = u64::try_from(LAUF_SEKUNDEN.checked_sub(dauer)?).ok()?;
    (rest > 0).then(|| Duration::from_secs(rest.min(ABRUF_SEKUNDEN)))
}

fn auswahl(
    kandidaten: &mut Vec<Kandidat>,
    bekannte: &mut BTreeSet<String>,
    frei: usize,
    meldungen: Vec<Meldung>,
    antwort: Antwort,
) {
    let antwort = Rc::new(antwort);
    kandidaten.extend(meldungen.into_iter().filter_map(|meldung| {
        bekannte.insert(meldung.link.clone()).then(|| Kandidat {
            meldung,
            antwort: Rc::clone(&antwort),
        })
    }));
    kandidaten.sort_by(|a, b| {
        b.meldung
            .zeit
            .cmp(&a.meldung.zeit)
            .then_with(|| a.meldung.link.cmp(&b.meldung.link))
    });
    kandidaten.truncate(frei);
}

fn melde_netzfehler(bericht: &mut SecBericht, kuerzel: &str, fehler: SecNetzFehler) -> bool {
    let (text, halt) = match fehler {
        SecNetzFehler::Status(status) => (
            format!("Abruf fehlgeschlagen (HTTP {status})"),
            matches!(status, 403 | 429),
        ),
        SecNetzFehler::Abruf => ("Abruf fehlgeschlagen".into(), false),
    };
    bericht.fehler.push(format!("{kuerzel}: {text}"));
    halt
}

fn sec_link(beleg: &NachrichtBeleg) -> Option<&str> {
    if beleg.quelle() != QUELLE_SEC {
        return None;
    }
    beleg.text().rsplit_once(" | ").map(|(_, link)| link)
}

fn belegen(
    journal: &mut Journal,
    kandidaten: &mut [Kandidat],
    ablage: &Path,
    bericht: &mut SecBericht,
) {
    kandidaten.sort_by_key(|k| (k.antwort.abruf, k.meldung.zeit));
    let mut rohe_antworten = BTreeSet::new();
    for k in kandidaten {
        let Antwort { cik, abruf, roh } = k.antwort.as_ref();
        let text = format!("{} | {}", k.meldung.titel, k.meldung.link);
        let Ok(beleg) = NachrichtBeleg::neu(QUELLE_SEC, *abruf, roh, k.meldung.zeit, &text) else {
            bericht.fehler.push(format!("CIK {cik}: Beleg ungültig"));
            continue;
        };
        if !rohe_antworten.contains(cik) {
            if lege_ab(ablage, QUELLE_SEC, *abruf, &format!("_{cik}.json"), roh).is_err() {
                bericht.fehler.push(format!(
                    "CIK {cik}: Rohbeleg konnte nicht gespeichert werden"
                ));
                continue;
            }
            rohe_antworten.insert(*cik);
            bericht.rohdateien = bericht.rohdateien.saturating_add(1);
            bericht.rohbytes = bericht.rohbytes.saturating_add(roh.len());
        }
        match journal.belege_nachricht(&beleg) {
            Ok(true) => bericht.neu = bericht.neu.saturating_add(1),
            Ok(false) => (),
            Err(_) => {
                bericht
                    .fehler
                    .push("Journal konnte die SEC-Belege nicht schreiben".into());
                return;
            }
        }
    }
}

fn antwort_lesen(
    roh: &[u8],
    lauf: &Lauf<'_>,
    cik: &str,
    wert: &Wert,
    abruf: Zeitpunkt,
) -> Option<Vec<Meldung>> {
    if u64::try_from(roh.len()).ok()? > MAX_SEC_ANTWORT || lauf.zugang.steht_in(roh) {
        return None;
    }
    let text = std::str::from_utf8(roh).ok()?;
    let json = json::lies(text).ok()?;
    if text.contains(lauf.kontakt) || !ohne_kontakt(&json, lauf.kontakt) {
        return None;
    }
    lies_meldungen(&json, cik, wert, abruf)
}

fn sammeln(
    journal: &mut Journal,
    lauf: &Lauf<'_>,
    uhr: &mut dyn FnMut() -> Option<Zeitpunkt>,
    schlafe: &mut dyn FnMut(Duration),
    mut hole: impl FnMut(&str, &str, Duration) -> Result<Vec<u8>, SecNetzFehler>,
) -> SecBericht {
    let mut bericht = SecBericht::default();
    let Some(beginn) = uhr() else {
        bericht.hinweis = Some("Uhr nicht lesbar");
        return bericht;
    };
    let Some(tag) = beginn.frankfurt_tag() else {
        bericht.hinweis = Some("Abruftag nicht lesbar");
        return bericht;
    };
    let bereits = journal
        .stand()
        .nachrichten()
        .iter()
        .filter(|b| b.quelle() == QUELLE_SEC && b.abruf().frankfurt_tag() == Some(tag))
        .count();
    let frei = MAX_MELDUNGEN.saturating_sub(bereits);
    if frei == 0 {
        bericht.hinweis = Some("Tageslimit erreicht");
        return bericht;
    }
    let mut bekannte: BTreeSet<_> = journal
        .stand()
        .nachrichten()
        .iter()
        .filter_map(sec_link)
        .map(str::to_owned)
        .collect();
    let ablage = lauf.daten.join("roh");
    let mut kandidaten = Vec::new();
    let mut versucht = false;
    for (kuerzel, cik) in SEC_CIK {
        let Some(wert) = lauf
            .werte
            .iter()
            .find(|w| w.boerse == Boerse::Nyse && w.kuerzel == kuerzel)
        else {
            continue;
        };
        if versucht {
            schlafe(PAUSE);
            versucht = false;
        }
        let Some(frist) = uhr().and_then(|jetzt| zeitgrenze(beginn, jetzt, tag)) else {
            bericht.hinweis = Some("Zeitgrenze des SEC-Abrufs erreicht oder Uhr nicht lesbar");
            break;
        };
        match merke_abruf(&ablage, &format!("{QUELLE_SEC}/{cik}"), tag) {
            Ok(false) => continue,
            Ok(true) => (),
            Err(_) => {
                bericht
                    .fehler
                    .push(format!("{kuerzel}: Abruf konnte nicht vermerkt werden"));
                continue;
            }
        }
        versucht = true;
        let roh = match hole(cik, lauf.kontakt, frist) {
            Ok(roh) => roh,
            Err(fehler) => {
                if melde_netzfehler(&mut bericht, kuerzel, fehler) {
                    break;
                }
                continue;
            }
        };
        let Some(abruf) = uhr().filter(|zeit| *zeit >= beginn && zeit.frankfurt_tag() == Some(tag))
        else {
            bericht
                .fehler
                .push(format!("{kuerzel}: Abrufzeit nicht belegbar"));
            break;
        };
        let Some(meldungen) = antwort_lesen(&roh, lauf, cik, wert, abruf) else {
            bericht.fehler.push(format!("{kuerzel}: Antwort verworfen"));
            continue;
        };
        bericht.gelesen = bericht.gelesen.saturating_add(1);
        auswahl(
            &mut kandidaten,
            &mut bekannte,
            frei,
            meldungen,
            Antwort { cik, abruf, roh },
        );
    }
    if !versucht && bericht.gelesen == 0 && bericht.fehler.is_empty() && bericht.hinweis.is_none() {
        bericht.hinweis = Some("Heute bereits abgerufen");
    }
    belegen(journal, &mut kandidaten, &ablage, &mut bericht);
    bericht
}

pub fn sammle_sec(
    journal: &mut Journal,
    daten: &Path,
    zugang: &Zugang,
    uhr: &mut dyn FnMut() -> Option<Zeitpunkt>,
) -> SecBericht {
    let kontakt = match kontakt_laden(daten) {
        Ok(Some(kontakt)) => kontakt,
        Ok(None) => {
            return SecBericht {
                hinweis: Some("Kontakt eintragen"),
                ..SecBericht::default()
            };
        }
        Err(grund) => {
            return SecBericht {
                hinweis: Some(grund),
                ..SecBericht::default()
            };
        }
    };
    let Ok(werte) = beobachtungsliste() else {
        return SecBericht {
            hinweis: Some("Werteliste nicht lesbar"),
            ..SecBericht::default()
        };
    };
    let lauf = Lauf {
        daten,
        kontakt: &kontakt,
        zugang,
        werte: &werte,
    };
    sammeln(
        journal,
        &lauf,
        uhr,
        &mut std::thread::sleep,
        |cik, kontakt, zeitgrenze| Https::mit_zeitgrenze(zeitgrenze).hole_sec(cik, kontakt),
    )
}
