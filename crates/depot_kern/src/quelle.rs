//! Tageskurse aus einer lesenden Quelle (Kap. 6, R20). Gelesen wird Text, wie ihn eine
//! kostenlose Quelle fuer Schlusskurse liefert: eine Kopfzeile, dann eine Zeile je Handelstag
//! mit Datum und Schlusskurs. Netz und Datei kennt der Kern nicht; der Aufrufer reicht den Text
//! und den Zeitpunkt des Abrufs herein.
//!
//! **Was als Schlusskurs gilt:** Der Kurs eines Handelstags zum Schluss der Boerse des Werts
//! (`Boerse::schluss`): Xetra um 17:35 Uhr in Frankfurt, NYSE um 16:00 Uhr in New York, an
//! verkuerzten Tagen frueher. Eine Zeile fuer einen Tag, dessen Handel beim Abruf nicht beendet
//! ist, ist kein Schlusskurs und zaehlt nicht. Ein Abruf um 17:40 Uhr in Frankfurt sieht damit
//! fuer einen Wert der NYSE den Schluss des Vortags, nie einen laufenden Kurs.
//!
//! Geprueft wird alles, was die Zeile selbst sagt: Datum im Kalender, Tage streng steigend,
//! Preise positiv und exakt, Schluss zwischen Tief und Hoch. Ob ein Kurs frisch genug
//! und plausibel zum Vortag ist, prueft danach das Regelwerk wie bei jedem anderen Kurs.

use crate::boerse::Boerse;
pub use crate::boerse::XETRA_SCHLUSS;
use crate::devisen::Devisen;
use crate::instrument::Isin;
use crate::kurs::{Herkunft, Kurs, KursFehler, Kurse};
use crate::preis::Preis;
use crate::zeit::{Datum, Zeitpunkt};

/// Warum ein Text keine Tageskurse ergibt. Zeilen zaehlen ab 1, die Kopfzeile ist Zeile 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuellenFehler {
    /// Kein Text oder nur eine Kopfzeile.
    Leer,
    /// Die Kopfzeile nennt die Spalten `date` und `close` nicht genau einmal.
    Kopf,
    /// Die Zeile hat nicht so viele Felder wie der Kopf.
    Felder(usize),
    /// Kein Datum der Form `JJJJ-MM-TT` im Kalender.
    Datum(usize),
    /// Ein Preis ist kein positiver Betrag mit hoechstens sechs Nachkommastellen.
    Preis(usize),
    /// Der Schluss liegt nicht zwischen Tief und Hoch derselben Zeile.
    Spanne(usize),
    /// Der Tag ist nicht spaeter als der der Zeile davor.
    Reihenfolge(usize),
    /// Ein Wert kommt im Abruf zweimal vor.
    Doppelt(Isin),
    /// Der Kurs ergibt keinen gueltigen `Kurs`.
    Kurs(KursFehler),
    /// Eine Zeile fuer einen Tag, an dem die Boerse des Werts nicht handelte (Wochenende oder
    /// Feiertag nach `Boerse::handelstag`). Die Quelle widerspricht dem Kalender; der Wert ergibt
    /// keinen Kurs, statt dass die Zeile als Schlusskurs gilt.
    KeinHandelstag(Datum),
    /// Ein Schluss in Dollar fuer einen Tag, fuer den die EZB keinen Referenzkurs nennt
    /// (`Devisen::in_euro`). Der Wert ergibt keinen Kurs; ein aelterer Referenzkurs ersetzt den
    /// des Tages nie.
    KeinDevisenkurs(Datum),
}

/// Der Schlusskurs eines Handelstags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tageskurs {
    pub datum: Datum,
    pub schluss: Preis,
}

/// Ein positiver Betrag in Euro mit Punkt als Dezimalzeichen, etwa `49.925` oder `49.9250`,
/// exakt mit hoechstens sechs Nachkommastellen (`Preis::lies_euro`). Feiner wird nicht gerundet,
/// sondern abgelehnt (R4).
pub fn lies_preis(text: &str) -> Option<Preis> {
    Preis::lies_euro(text).filter(|p| p.fein() > 0)
}

/// Journalquelle für einen aus Xetra-Kursen abgeleiteten Splitverdacht.
pub const QUELLE_XETRA_SPLITVERDACHT: &str = "xetra-splitverdacht";

/// Journalquelle für primäre Unternehmensmeldungen aus SEC EDGAR.
pub const QUELLE_SEC: &str = "sec-edgar";

/// Lokale Kontaktangabe für den SEC-User-Agent.
pub const DATEI_SEC_KONTAKT: &str = "sec_kontakt.txt";

pub fn sec_kontakt_gueltig(text: &str) -> bool {
    if text.trim() != text
        || text.chars().take(201).count() > 200
        || text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        return false;
    }
    let teile = text.split_whitespace();
    let name = teile
        .clone()
        .any(|teil| !teil.contains('@') && teil.chars().any(char::is_alphabetic));
    let adresse = teile
        .filter_map(|teil| teil.trim_matches(['<', '>']).split_once('@'))
        .any(|(lokal, domain)| {
            !lokal.is_empty()
                && !domain.contains('@')
                && domain.contains('.')
                && domain.split('.').all(|label| {
                    !label.is_empty() && label.chars().all(|c| c.is_alphanumeric() || c == '-')
                })
        });
    name && adresse
}

/// Eine im Texteditor abgeschlossene Zeile oder der unveränderte Formularwert.
pub fn sec_kontakt_zeile(text: &str) -> Option<&str> {
    let text = text
        .strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
        .trim_matches(' ');
    sec_kontakt_gueltig(text).then_some(text)
}

/// Technische Quellmeldungen bleiben außerhalb der KI-Handelsfragen.
pub fn kapitalmeldung(quelle: &str) -> bool {
    matches!(
        quelle,
        crate::tiingo::QUELLE_KAPITAL | QUELLE_XETRA_SPLITVERDACHT
    )
}

/// Liest die Tageskurse eines Werts, alle Zeilen der Datei, aeltester Tag zuerst.
///
/// Erwartet wird eine Kopfzeile mit Komma als Trenner, mit genau einer Datumsspalte (`date`
/// oder `timestamp`) und der Spalte `close`, gross oder klein geschrieben. `low` und `high`
/// werden geprueft, wenn es sie gibt; andere Spalten werden nicht gelesen. Das ist die Form von
/// Stooq (`Date,Open,High,Low,Close,Volume`) und von Alpha Vantage mit `datatype=csv`
/// (`timestamp,open,high,low,close,volume`). Die Tage steigen oder fallen streng durch die
/// ganze Datei; Alpha Vantage liefert den neuesten zuerst. Schluss, Tief und Hoch werden exakt
/// gelesen, auch feiner als ein Cent (bis sechs Nachkommastellen; Xetra notiert etwa auf halbe
/// Cent), und exakt verglichen.
pub fn lies_tageskurse(text: &str) -> Result<Vec<Tageskurs>, QuellenFehler> {
    let mut zeilen = text.lines().map(|z| z.strip_suffix('\r').unwrap_or(z));
    let kopf: Vec<String> = zeilen
        .next()
        .ok_or(QuellenFehler::Leer)?
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let spalte = |name: &str| -> Result<Option<usize>, QuellenFehler> {
        let mut treffer = kopf.iter().enumerate().filter(|(_, k)| *k == name);
        let erste = treffer.next().map(|(i, _)| i);
        if treffer.next().is_some() {
            return Err(QuellenFehler::Kopf);
        }
        Ok(erste)
    };
    let ((Some(datum_s), None) | (None, Some(datum_s))) = (spalte("date")?, spalte("timestamp")?)
    else {
        return Err(QuellenFehler::Kopf);
    };
    let schluss_s = spalte("close")?.ok_or(QuellenFehler::Kopf)?;
    let tief_s = spalte("low")?;
    let hoch_s = spalte("high")?;

    let mut kurse: Vec<Tageskurs> = Vec::new();
    for (i, zeile) in zeilen.enumerate() {
        let nr = i.saturating_add(2);
        if zeile.trim().is_empty() {
            continue;
        }
        let felder: Vec<&str> = zeile.split(',').map(str::trim).collect();
        if felder.len() != kopf.len() {
            return Err(QuellenFehler::Felder(nr));
        }
        let feld = |s: usize| felder.get(s).copied().unwrap_or("");
        let datum = lies_datum(feld(datum_s)).ok_or(QuellenFehler::Datum(nr))?;
        let preis = |s: usize| lies_preis(feld(s)).ok_or(QuellenFehler::Preis(nr));
        let schluss = preis(schluss_s)?;
        if let Some(s) = tief_s
            && preis(s)? > schluss
        {
            return Err(QuellenFehler::Spanne(nr));
        }
        if let Some(s) = hoch_s
            && preis(s)? < schluss
        {
            return Err(QuellenFehler::Spanne(nr));
        }
        if let Some(vorher) = kurse.last() {
            let richtig = match kurse.first().zip(kurse.get(1)) {
                Some((a, b)) if a.datum > b.datum => vorher.datum > datum,
                Some(_) => vorher.datum < datum,
                None => vorher.datum != datum,
            };
            if !richtig {
                return Err(QuellenFehler::Reihenfolge(nr));
            }
        }
        kurse.push(Tageskurs { datum, schluss });
    }
    if kurse.is_empty() {
        return Err(QuellenFehler::Leer);
    }
    if kurse
        .first()
        .zip(kurse.last())
        .is_some_and(|(a, b)| a.datum > b.datum)
    {
        kurse.reverse();
    }
    Ok(kurse)
}

fn lies_datum(text: &str) -> Option<Datum> {
    Datum::lies(text)
}

/// Zeitpunkt des Xetra-Schlusses an einem Tag.
pub fn xetra_schluss(datum: Datum) -> Option<Zeitpunkt> {
    Boerse::Xetra.schluss(datum)
}

/// Die Schlusskurse eines Abrufs: je Wert der letzte Tag, dessen Handel an der Boerse des Werts
/// beim Abruf beendet war (`heute`), und der Tag davor (`vortag`), beide mit Stand `abruf`.
/// Fehlt der Vortag eines Werts, fehlt er in `vortag`; das Regelwerk fuehrt das als eigenen
/// Fall. Notiert die Boerse nicht in Euro, ergibt der Wert keinen Kurs (`KursFehler::Waehrung`);
/// umgerechnet wird nur mit `schlusskurse_in_euro`.
///
/// # Errors
/// Ein Wert kommt doppelt vor, seine Tage steigen nicht streng (`Reihenfolge` mit der Stelle in
/// der Liste, ab 1), eine Zeile faellt auf einen Tag ohne Handel seiner Boerse
/// (`KeinHandelstag`), oder ein Kurs ist ungueltig. Ein Wert ohne beendeten Tag fehlt in beiden
/// Kursen.
pub fn schlusskurse(
    abruf: Zeitpunkt,
    werte: Vec<(Isin, Boerse, Vec<Tageskurs>)>,
) -> Result<(Kurse, Kurse), QuellenFehler> {
    schlusskurse_mit(abruf, werte, None)
}

/// Wie `schlusskurse`, aber ein Schluss in Dollar wird mit dem Referenzkurs der EZB desselben
/// Tages in Euro umgerechnet (`Devisen::in_euro`, abgerundet auf sechs Nachkommastellen).
/// Als Vergleich gilt der jüngste frühere Schluss mit Referenzkurs desselben Tages.
///
/// # Errors
/// Wie `schlusskurse`; dazu `KeinDevisenkurs`, wenn die EZB für den Bezugstag keinen
/// Dollarkurs nennt. Ohne einen früheren Schluss mit eigenem Referenzkurs fehlt der Vergleich.
pub fn schlusskurse_in_euro(
    abruf: Zeitpunkt,
    werte: Vec<(Isin, Boerse, Vec<Tageskurs>)>,
    devisen: &Devisen,
) -> Result<(Kurse, Kurse), QuellenFehler> {
    schlusskurse_mit(abruf, werte, Some(devisen))
}

/// Ein beendeter Tag als Kurs in Euro: unveraendert, wenn die Boerse in Euro notiert, mit
/// `devisen` umgerechnet, wenn sie in Dollar notiert. Ohne `devisen` bleibt die Waehrung der
/// Boerse und `Kurs::exakt` lehnt sie ab.
fn kurs_in_euro(
    boerse: Boerse,
    tag: Tageskurs,
    zeit: Zeitpunkt,
    devisen: Option<&Devisen>,
) -> Result<Kurs, QuellenFehler> {
    let (preis, waehrung) = match (boerse.waehrung(), devisen) {
        ("USD", Some(d)) => (
            d.in_euro(tag.schluss, tag.datum)
                .ok_or(QuellenFehler::KeinDevisenkurs(tag.datum))?,
            "EUR",
        ),
        (w, _) => (tag.schluss, w),
    };
    Kurs::exakt(preis, waehrung, tag.datum, zeit, Herkunft::Quelle).map_err(QuellenFehler::Kurs)
}

/// Für bereits auf Reihenfolge und Handelstage geprüfte Rohdaten: ältere Schlusskurse
/// mit passendem EZB-Tageskurs, ausschließlich vor dem aktuellen Vergleichsschluss.
pub fn aeltere_schlusskurse(
    boerse: Boerse,
    tage: &[Tageskurs],
    vor: Datum,
    devisen: &Devisen,
) -> Result<Vec<Kurs>, QuellenFehler> {
    tage.iter()
        .take_while(|tag| tag.datum < vor)
        .filter_map(|tag| {
            let zeit = boerse.schluss(tag.datum)?;
            match kurs_in_euro(boerse, *tag, zeit, Some(devisen)) {
                Err(QuellenFehler::KeinDevisenkurs(_)) => None,
                ergebnis => Some(ergebnis),
            }
        })
        .collect()
}

fn schlusskurse_mit(
    abruf: Zeitpunkt,
    werte: Vec<(Isin, Boerse, Vec<Tageskurs>)>,
    devisen: Option<&Devisen>,
) -> Result<(Kurse, Kurse), QuellenFehler> {
    let mut heute = Vec::new();
    let mut vortag = Vec::new();
    let mut gesehen = std::collections::BTreeSet::new();
    for (isin, boerse, tage) in werte {
        if !gesehen.insert(isin.clone()) {
            return Err(QuellenFehler::Doppelt(isin));
        }
        if let Some(i) = tage.windows(2).position(|p| {
            p.first()
                .zip(p.get(1))
                .is_none_or(|(a, b)| a.datum >= b.datum)
        }) {
            return Err(QuellenFehler::Reihenfolge(i.saturating_add(2)));
        }
        if let Some(t) = tage.iter().find(|t| !boerse.handelstag(t.datum)) {
            return Err(QuellenFehler::KeinHandelstag(t.datum));
        }
        let mut beendet = Vec::new();
        for t in tage {
            let zeit = boerse
                .schluss(t.datum)
                .ok_or(QuellenFehler::Kurs(KursFehler::Handelstag))?;
            if zeit <= abruf {
                beendet.push((t, zeit));
            }
        }
        let mut letzte = beendet.into_iter().rev();
        if let Some((t, zeit)) = letzte.next() {
            heute.push((isin.clone(), kurs_in_euro(boerse, t, zeit, devisen)?));
        }
        for (t, zeit) in letzte {
            match kurs_in_euro(boerse, t, zeit, devisen) {
                Ok(kurs) => {
                    vortag.push((isin, kurs));
                    break;
                }
                Err(QuellenFehler::KeinDevisenkurs(_)) => {}
                Err(e) => return Err(e),
            }
        }
    }
    Ok((
        Kurse::neu(abruf, heute).map_err(QuellenFehler::Kurs)?,
        Kurse::neu(abruf, vortag).map_err(QuellenFehler::Kurs)?,
    ))
}
