//! Nur das abgegebene JSON einer abgeschlossenen ersten Simulationsantwort lesen.
//! Die Kennung stammt aus der Systemvorlage, nie aus Meldungen oder Modelltext.
use std::collections::BTreeSet;

use depot_journal::KiAufruf;
use depot_kern::json::{Json, lies};
use depot_kern::{BeraterId, Isin, abdruck::sha256_hex, liste};

#[derive(Debug, PartialEq, Eq)]
pub struct Szenario {
    pub isin: Isin,
    pub anlass: String,
    pub risiko: &'static str,
    pub eingepreist: String,
    pub basis: String,
    pub gegenfall: String,
    pub signal: String,
    pub widerlegung: String,
    pub plan: &'static str,
    pub dann: &'static str,
    pub chance3: u8,
    pub chance6: u8,
}

const RISIKEN: [&str; 8] = [
    "Nachfrage",
    "Zins",
    "Kosten",
    "Währung",
    "Lieferkette",
    "Regulierung",
    "Wettbewerb",
    "Sonstiges",
];
const PLAENE: [&str; 3] = ["prüfen", "beobachten", "meiden"];

fn eindeutig(j: &Json) -> bool {
    matches!(j, Json::Objekt(o) if o.len() <= 128) && !j.doppelte_felder()
}

fn bloecke(j: &Json, art: &str) -> Option<String> {
    let mut text = String::new();
    for block in j.liste()? {
        if !eindeutig(block) {
            return None;
        }
        if block.feld("type")?.text()? == art {
            text.push_str(block.feld("text")?.text()?);
        }
    }
    (!text.is_empty()).then_some(text)
}

fn eingabe(wert: &Json, art: &str) -> Option<String> {
    let [beitrag] = wert.liste()? else {
        return None;
    };
    if !eindeutig(beitrag) || beitrag.feld("role")?.text()? != "user" {
        return None;
    }
    let inhalt = beitrag.feld("content")?;
    inhalt
        .text()
        .map(str::to_owned)
        .or_else(|| bloecke(inhalt, art))
}

pub(super) fn frage(wer: BeraterId, a: &KiAufruf, roh: &str) -> Option<(String, String)> {
    let j = lies(roh).ok()?;
    if !eindeutig(&j) {
        return None;
    }
    let (system, frage) = match (wer, a.anbieter.as_str()) {
        (BeraterId::Maus, "openai") => {
            let input = j.feld("input")?;
            (
                j.feld("instructions")?.text()?,
                input
                    .text()
                    .map(str::to_owned)
                    .or_else(|| eingabe(input, "input_text"))?,
            )
        }
        (BeraterId::Dachs, "anthropic") => (
            j.feld("system")?.text()?,
            eingabe(j.feld("messages")?, "text")?,
        ),
        _ => return None,
    };
    let id = system
        .lines()
        .next_back()?
        .strip_prefix(depot_sim::vorschau::LANGFRIST_V1)?;
    (id.len() == 64
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && sha256_hex(system.as_bytes()) == a.vorlage)
        .then(|| (id.to_owned(), frage))
}

fn ausgabe(wer: BeraterId, j: &Json) -> Option<String> {
    if !eindeutig(j) {
        return None;
    }
    match wer {
        BeraterId::Dachs if j.feld("stop_reason")?.text()? == "end_turn" => {
            bloecke(j.feld("content")?, "text")
        }
        BeraterId::Maus if j.feld("status")?.text()? == "completed" => {
            let mut text = String::new();
            for block in j.feld("output")?.liste()? {
                if !eindeutig(block) {
                    return None;
                }
                if block.feld("type")?.text()? == "message" {
                    text.push_str(&bloecke(block.feld("content")?, "output_text")?);
                }
            }
            Some(text)
        }
        _ => None,
    }
}

fn szenario(w: &Json, frage: &str) -> Option<Szenario> {
    if !eindeutig(w) {
        return None;
    }
    let isin = Isin::neu(w.feld("isin")?.text()?).ok()?;
    let nummer = w.feld("ereignis_nr")?.anzahl()?;
    let (markt, _) = frage.split_once("\nTopflage:\n")?;
    let (kurse, ereignisse) = markt.split_once("\nBelegte Termine und Nachrichten")?;
    let aktie = format!("({isin}, Aktie): ");
    if nummer == 0
        || liste::boerse_von(&isin).is_none()
        || liste::ETF_ISIN.contains(&isin.als_str())
        || !kurse.lines().filter(|z| z.starts_with("- ")).any(|z| {
            z.split_once(&aktie)
                .and_then(|(_, rest)| rest.split_once(" EUR"))
                .is_some_and(|(preis, _)| preis.starts_with(|c: char| c.is_ascii_digit()))
        })
    {
        return None;
    }
    let kennung = format!("- Ereignis {nummer}: ");
    let mut zeilen = ereignisse.lines().filter_map(|z| z.strip_prefix(&kennung));
    let anlass = zeilen.next()?.trim();
    if anlass.is_empty() || zeilen.next().is_some() {
        return None;
    }
    let text = |feld| {
        let t = w.feld(feld)?.text()?.trim();
        (!t.is_empty() && t.chars().count() <= 180 && !t.chars().any(char::is_control))
            .then(|| t.to_owned())
    };
    let chance = |feld| {
        u8::try_from(w.feld(feld)?.anzahl()?)
            .ok()
            .filter(|n| *n <= 100)
    };
    let wahl = |feld, aus: &[&'static str]| {
        let t = w.feld(feld)?.text()?;
        aus.iter().copied().find(|x| *x == t)
    };
    let s = Szenario {
        isin,
        anlass: anlass.chars().take(360).collect(),
        risiko: wahl("risiko", &RISIKEN)?,
        eingepreist: text("eingepreist")?,
        basis: text("basis")?,
        gegenfall: text("gegenfall")?,
        signal: text("signal")?,
        widerlegung: text("widerlegung")?,
        plan: wahl("plan", &PLAENE)?,
        dann: wahl("dann", &PLAENE)?,
        chance3: chance("chance3")?,
        chance6: chance("chance6")?,
    };
    (s.plan != s.dann && s.basis != s.gegenfall).then_some(s)
}

pub(super) fn antwort(wer: BeraterId, roh: &str, frage: &str) -> Option<Vec<Szenario>> {
    let antwort = lies(&ausgabe(wer, &lies(roh).ok()?)?).ok()?;
    if !eindeutig(&antwort) {
        return None;
    }
    let Some(wert) = antwort.feld("langfrist") else {
        return Some(Vec::new());
    };
    let liste = wert.liste()?;
    if liste.len() > 3 {
        return None;
    }
    let mut gesehen = BTreeSet::new();
    liste
        .iter()
        .map(|w| {
            let s = szenario(w, frage)?;
            gesehen.insert(s.isin.clone()).then_some(s)
        })
        .collect()
}
