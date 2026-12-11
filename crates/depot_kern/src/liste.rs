//! Die Beobachtungsliste: welche Werte der Sammler unter welchem Kuerzel bei der Quelle abruft.
//!
//! Die Liste steht im Code und aendert sich nur mit einer geprueften Aenderung. Der Papiertag
//! handelt nur Werte dieser Liste (`als_universum`): Was keinen geprueften Schlusskurs hat, kann
//! nicht gehandelt werden. Reine Daten ohne Netz; den Abruf macht `depot_sammler`.
//! Xetra-Werte kommen von Alpha Vantage mit der Endung `.DEX`, Werte der NYSE von Tiingo, im
//! Kuerzel ohne Endung (`quelle`). Ein Lauf braucht einen Abruf je Wert; je Quelle passt die
//! Liste in das Kontingent der kostenlosen Stufe (`hoechstens_werte`).
//!
//! Jeder Wert gehoert zu einer Boerse; ihr Schluss bestimmt, ab wann sein Schlusskurs gilt, und
//! ihr Kalender, an welchen Tagen er gehandelt wird (`handelstag`).

use crate::boerse::Boerse;
use crate::grenzen::Universum;
use crate::instrument::{Instrument, InstrumentArt, Isin};
use crate::zeit::{Datum, Zeitpunkt};

/// Name der Quelle fuer Xetra-Werte im Journal (`kurs;quelle;…`).
pub const QUELLE: &str = "alphavantage";

/// Name der Quelle für US-Werte im Journal: Tiingo (freigegeben am 05.11.2026). Die
/// kostenlose Stufe von Tiingo hat ein eigenes Kontingent, unabhaengig von Alpha Vantage.
pub const QUELLE_US: &str = "tiingo";

/// Die Quelle, bei der die Werte einer Boerse abgerufen werden.
pub fn quelle(boerse: Boerse) -> &'static str {
    match boerse {
        Boerse::Xetra => QUELLE,
        Boerse::Nyse => QUELLE_US,
    }
}

/// Abrufe am Tag, die Alpha Vantage in der kostenlosen Stufe erlaubt.
pub const ABRUFE_ALPHA_VANTAGE: usize = 25;

/// Abrufe am Tag bei Alpha Vantage, die nicht fuer Kurse sind: der Ergebniskalender, den
/// `run.cmd termine` hoechstens einmal am Tag mit demselben Schluessel holt
/// (`depot_sammler::ergebnisse`, #120). Die Nachrichten kommen seit #81 per RSS.
pub const WEITERE_ABRUFE_ALPHA_VANTAGE: usize = 1;

/// Wie viele Werte eine Quelle je Lauf hoechstens bekommt: ein Abruf je Wert, und ein Lauf muss
/// mit allen weiteren Abrufen derselben Quelle in das Tageskontingent der kostenlosen Stufe
/// passen. Alpha Vantage: 25 Abrufe am Tag, einer davon fuer die Nachrichten. Tiingo: 1000 am
/// Tag, aber nur 500 verschiedene Kuerzel im Monat, das ist die engere Grenze.
pub fn hoechstens_werte(quelle_name: &str) -> usize {
    match quelle_name {
        QUELLE => ABRUFE_ALPHA_VANTAGE.saturating_sub(WEITERE_ABRUFE_ALPHA_VANTAGE),
        QUELLE_US => 500,
        _ => 0,
    }
}

/// Ein Eintrag der Liste: ISIN, Boerse, Kuerzel bei der Quelle, Name.
pub type Eintrag<'a> = (&'a str, Boerse, &'a str, &'a str);

/// Die physisch replizierenden UCITS-ETFs der Beobachtungsliste.
pub const ETF_ISIN: [&str; 3] = ["IE00B4L5Y983", "IE00B5BMR087", "IE0008471009"];

const WERTE: [Eintrag<'static>; 23] = [
    ("DE0007164600", Boerse::Xetra, "SAP.DEX", "SAP"),
    ("DE0007236101", Boerse::Xetra, "SIE.DEX", "Siemens"),
    ("DE0008404005", Boerse::Xetra, "ALV.DEX", "Allianz"),
    ("DE0005557508", Boerse::Xetra, "DTE.DEX", "Deutsche Telekom"),
    ("DE000BASF111", Boerse::Xetra, "BAS.DEX", "BASF"),
    (
        "DE0007100000",
        Boerse::Xetra,
        "MBG.DEX",
        "Mercedes-Benz Group",
    ),
    ("DE0008430026", Boerse::Xetra, "MUV2.DEX", "Münchener Rück"),
    ("DE0005810055", Boerse::Xetra, "DB1.DEX", "Deutsche Börse"),
    ("DE0006231004", Boerse::Xetra, "IFX.DEX", "Infineon"),
    ("DE0005190003", Boerse::Xetra, "BMW.DEX", "BMW"),
    ("US46625H1005", Boerse::Nyse, "JPM", "JPMorgan Chase"),
    ("US1912161007", Boerse::Nyse, "KO", "Coca-Cola"),
    ("US4781601046", Boerse::Nyse, "JNJ", "Johnson & Johnson"),
    ("US30231G1022", Boerse::Nyse, "XOM", "Exxon Mobil"),
    ("US92826C8394", Boerse::Nyse, "V", "Visa"),
    ("US67066G1040", Boerse::Nyse, "NVDA", "NVIDIA"),
    (
        "IE00B4L5Y983",
        Boerse::Xetra,
        "EUNL.DEX",
        "iShares Core MSCI World (ETF)",
    ),
    (
        "IE00B5BMR087",
        Boerse::Xetra,
        "SXR8.DEX",
        "iShares Core S&P 500 (ETF)",
    ),
    (
        "IE0008471009",
        Boerse::Xetra,
        "EUN2.DEX",
        "iShares Core EURO STOXX 50 (ETF)",
    ),
    ("US5949181045", Boerse::Nyse, "MSFT", "Microsoft"),
    ("US0378331005", Boerse::Nyse, "AAPL", "Apple"),
    ("US0231351067", Boerse::Nyse, "AMZN", "Amazon"),
    ("US02079K3059", Boerse::Nyse, "GOOGL", "Alphabet A"),
];

/// US-Kürzel und zehnstellige EDGAR-Kennung laut SEC-Tickerliste.
pub const SEC_CIK: [(&str, &str); 10] = [
    ("AAPL", "0000320193"),
    ("AMZN", "0001018724"),
    ("GOOGL", "0001652044"),
    ("JNJ", "0000200406"),
    ("JPM", "0000019617"),
    ("KO", "0000021344"),
    ("MSFT", "0000789019"),
    ("NVDA", "0001045810"),
    ("V", "0001403161"),
    ("XOM", "0002115436"),
];

/// Ein beobachteter Wert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wert {
    pub isin: Isin,
    pub boerse: Boerse,
    /// Kuerzel bei der Quelle: fuer Xetra Grossbuchstaben und Ziffern, dann `.DEX`; fuer die
    /// US-Werte ein bis fünf Großbuchstaben, hoechstens mit einer Klasse wie `.B`.
    pub kuerzel: String,
    pub name: String,
}

fn kuerzel_gueltig(boerse: Boerse, k: &str) -> bool {
    let gross = |t: &str, ziffern: bool| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_uppercase() || (ziffern && b.is_ascii_digit()))
    };
    match boerse {
        Boerse::Xetra => k
            .strip_suffix(".DEX")
            .is_some_and(|stamm| gross(stamm, true)),
        Boerse::Nyse => {
            let (stamm, klasse) = k.split_once('.').unwrap_or((k, "A"));
            stamm.len() <= 5 && gross(stamm, false) && klasse.len() == 1 && gross(klasse, false)
        }
    }
}

/// Prueft eine Liste: gueltige ISIN, Kuerzel in der Form der Quelle fuer die Boerse, keine ISIN
/// und kein Kuerzel doppelt, und je Quelle nicht mehr Werte, als ein Lauf abrufen darf
/// (`hoechstens_werte`).
///
/// # Errors
/// Nennt den ersten fehlerhaften Eintrag.
pub fn pruefe_liste(eintraege: &[Eintrag<'_>]) -> Result<Vec<Wert>, String> {
    let mut werte: Vec<Wert> = Vec::new();
    for (isin, boerse, kuerzel, name) in eintraege {
        let isin = Isin::neu(isin).map_err(|e| format!("Liste: ISIN {isin}: {e:?}"))?;
        if !kuerzel_gueltig(*boerse, kuerzel) {
            return Err(format!("Liste: Kürzel {kuerzel:?} ungültig"));
        }
        if werte
            .iter()
            .any(|w| w.isin == isin || w.kuerzel == *kuerzel)
        {
            return Err(format!("Liste: {isin} oder {kuerzel} doppelt"));
        }
        werte.push(Wert {
            isin,
            boerse: *boerse,
            kuerzel: (*kuerzel).to_string(),
            name: (*name).to_string(),
        });
    }
    if werte.is_empty() {
        return Err("Liste: leer".into());
    }
    for q in [QUELLE, QUELLE_US] {
        let n = werte.iter().filter(|w| quelle(w.boerse) == q).count();
        if n > hoechstens_werte(q) {
            return Err(format!(
                "Liste: {n} Werte für {q}, höchstens {} je Lauf",
                hoechstens_werte(q)
            ));
        }
    }
    Ok(werte)
}

/// Die Werte des Vergleichsdepots (#118): genau die Liste vom 10.11.2026. Sie bleibt fest, auch
/// wenn die Beobachtungsliste waechst; sonst aenderte sich die Vergangenheit des Vergleichs.
pub const VERGLEICH_ISIN: [&str; 15] = [
    "DE0007164600",
    "DE0007236101",
    "DE0008404005",
    "DE0005557508",
    "DE000BASF111",
    "DE0007100000",
    "DE0008430026",
    "DE0005810055",
    "DE0006231004",
    "DE0005190003",
    "US46625H1005",
    "US1912161007",
    "US4781601046",
    "US30231G1022",
    "US92826C8394",
];

/// Die festgelegte Beobachtungsliste.
///
/// # Errors
/// Wie `pruefe_liste`.
pub fn beobachtungsliste() -> Result<Vec<Wert>, String> {
    pruefe_liste(&WERTE)
}

/// Erster tatsächlicher Handelsschluss der heute geöffneten Börsen.
pub fn erster_schluss(tag: Datum, boersen: &[Boerse]) -> Option<Zeitpunkt> {
    boersen
        .iter()
        .filter(|b| b.handelstag(tag))
        .filter_map(|b| b.schluss(tag))
        .min()
}

/// Die Bezugskurse vom Vortag gelten bis zum ersten Handelsschluss am Starttag.
pub fn morgenlauf(zeit: Zeitpunkt) -> bool {
    zeit.in_frankfurt()
        .and_then(|(tag, ..)| erster_schluss(tag, &boersen()))
        .is_some_and(|schluss| zeit < schluss)
}

/// Der erste Schluss der Boerse des Werts nach dem Versand. Nur dieser Schluss ist fuer
/// eine zeitbelegte Papierorder erreichbar. Ohne bekannte Boerse gibt es keine Frist.
pub fn papierorder_schluss(isin: &Isin, versand: Zeitpunkt) -> Option<Zeitpunkt> {
    let (_, boerse, _, _) = WERTE.iter().find(|(id, ..)| *id == isin.als_str())?;
    let mut tag = versand.datum()?;
    loop {
        if boerse.handelstag(tag) {
            let schluss = boerse.schluss(tag)?;
            if schluss > versand {
                return Some(schluss);
            }
        }
        tag = tag.plus_tage(1)?;
    }
}

/// Die Boerse eines Werts der festgelegten Liste.
pub fn boerse_von(isin: &Isin) -> Option<Boerse> {
    WERTE
        .iter()
        .find(|(id, ..)| *id == isin.als_str())
        .map(|(_, boerse, _, _)| *boerse)
}

/// Die Boersen der festgelegten Liste.
pub fn boersen() -> Vec<Boerse> {
    let mut b: Vec<Boerse> = WERTE.iter().map(|(_, boerse, _, _)| *boerse).collect();
    b.sort();
    b.dedup();
    b
}

/// Ist an diesem Tag wenigstens eine Boerse der festgelegten Liste offen? Sonst ist der Tag
/// geschlossen: kein Abruf, kein Papiertag, nichts verpasst.
pub fn handelstag(datum: crate::zeit::Datum) -> bool {
    boersen().into_iter().any(|b| b.handelstag(datum))
}

/// Warum die Boersen der festgelegten Liste an einem Werktag geschlossen sind, etwa
/// `Xetra: Heiligabend`. `None`, wenn eine offen ist oder der Tag ein Wochenende ist.
pub fn feiertag(datum: crate::zeit::Datum) -> Option<String> {
    if handelstag(datum) || !datum.wochentag().is_some_and(|w| (1..=5).contains(&w)) {
        return None;
    }
    let namen: Vec<String> = boersen()
        .into_iter()
        .filter_map(|b| b.feiertag(datum).map(|f| format!("{b}: {f}")))
        .collect();
    Some(namen.join(", "))
}

/// Die Werte als Universum, damit `pruefe_kurse` jeden Wert der Liste prueft.
pub fn als_universum(werte: &[Wert]) -> Universum {
    Universum::neu(
        werte
            .iter()
            .map(|w| Instrument {
                isin: w.isin.clone(),
                name: w.name.clone(),
                art: if ETF_ISIN.contains(&w.isin.als_str()) {
                    InstrumentArt::EtfPhysischUcits
                } else {
                    InstrumentArt::Aktie
                },
            })
            .collect(),
    )
}

#[cfg(test)]
mod papierorder_tests {
    use super::*;

    #[test]
    fn erweiterte_liste_ist_gueltig_und_haelt_den_vergleich_fest() -> Result<(), String> {
        let werte = beobachtungsliste()?;
        assert_eq!(werte.len(), 23);
        let xetra = werte.iter().filter(|w| w.boerse == Boerse::Xetra).count();
        assert_eq!(xetra, 13);
        assert!(xetra <= hoechstens_werte(QUELLE));
        assert_eq!(VERGLEICH_ISIN.len(), 15);
        let universum = als_universum(&werte);
        for (isin, kuerzel) in ETF_ISIN
            .into_iter()
            .zip(["EUNL.DEX", "SXR8.DEX", "EUN2.DEX"])
        {
            let wert = werte
                .iter()
                .find(|w| w.isin.als_str() == isin)
                .ok_or("ETF fehlt")?;
            assert_eq!(
                (wert.boerse, wert.kuerzel.as_str()),
                (Boerse::Xetra, kuerzel)
            );
            assert!(wert.name.ends_with("(ETF)"));
            assert!(
                universum
                    .instrumente()
                    .iter()
                    .any(|i| i.isin == wert.isin && i.art == InstrumentArt::EtfPhysischUcits)
            );
            assert!(!VERGLEICH_ISIN.contains(&isin));
        }
        let thanksgiving = Datum::neu(2026, 11, 26).ok_or("Thanksgiving")?;
        let freitag = thanksgiving.plus_tage(1).ok_or("Freitag")?;
        let versand = Zeitpunkt::new_york(thanksgiving, 10, 0, 0).ok_or("Versand")?;
        let frist = Zeitpunkt::new_york(freitag, 13, 0, 0).ok_or("Frist")?;
        for kuerzel in ["MSFT", "AAPL", "AMZN", "GOOGL"] {
            let wert = werte
                .iter()
                .find(|w| w.kuerzel == kuerzel)
                .ok_or("US-Wert fehlt")?;
            assert_eq!(quelle(wert.boerse), QUELLE_US);
            assert!(
                universum
                    .instrumente()
                    .iter()
                    .any(|i| i.isin == wert.isin && i.art == InstrumentArt::Aktie)
            );
            assert!(!VERGLEICH_ISIN.contains(&wert.isin.als_str()));
            assert_eq!(papierorder_schluss(&wert.isin, versand), Some(frist));
        }
        Ok(())
    }

    #[test]
    fn nvidia_laeuft_ueber_tiingo_mit_us_boersenfrist() -> Result<(), String> {
        let isin = Isin::neu("US67066G1040").map_err(|e| format!("{e:?}"))?;
        let nvidia = beobachtungsliste()?
            .into_iter()
            .find(|wert| wert.isin == isin)
            .ok_or("NVIDIA fehlt")?;
        assert_eq!(nvidia.kuerzel, "NVDA");
        assert_eq!(quelle(nvidia.boerse), QUELLE_US);
        assert!(!VERGLEICH_ISIN.contains(&isin.als_str()));
        let thanksgiving = Datum::neu(2026, 11, 26).ok_or("Thanksgiving")?;
        let folgetag = Datum::neu(2026, 11, 27).ok_or("Freitag")?;
        let versand = Zeitpunkt::new_york(thanksgiving, 10, 0, 0).ok_or("Versandzeit")?;
        let schluss = Zeitpunkt::new_york(folgetag, 13, 0, 0).ok_or("Börsenschluss")?;
        assert_eq!(papierorder_schluss(&isin, versand), Some(schluss));
        Ok(())
    }

    #[test]
    fn papierorder_wartet_auf_ihre_boerse() -> Result<(), String> {
        let mittwoch = crate::Datum::neu(2026, 11, 25).ok_or("Mittwoch")?;
        let donnerstag = mittwoch.plus_tage(1).ok_or("Donnerstag")?;
        let freitag = donnerstag.plus_tage(1).ok_or("Freitag")?;
        let versand = Zeitpunkt::frankfurt(mittwoch, 22, 15, 0).ok_or("Versand")?;
        let sap = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let coca_cola = Isin::neu("US1912161007").map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            papierorder_schluss(&sap, versand),
            Boerse::Xetra.schluss(donnerstag)
        );
        assert_eq!(
            papierorder_schluss(&coca_cola, versand),
            Boerse::Nyse.schluss(freitag)
        );
        Ok(())
    }

    #[test]
    fn vergleichswerte_sind_gueltig_und_in_der_liste() -> Result<(), String> {
        for isin in VERGLEICH_ISIN {
            Isin::neu(isin).map_err(|e| format!("{isin}: {e:?}"))?;
            if !WERTE.iter().any(|(id, ..)| *id == isin) {
                return Err(format!("{isin} fehlt in der Beobachtungsliste"));
            }
        }
        Ok(())
    }
}
