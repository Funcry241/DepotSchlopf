//! Lesende Auswertung eines abgeschlossenen IBKR-Snapshots für einen verzögerten Xetra-Kurs.

use depot_journal::KursBeleg;
use depot_kern::{Boerse, Grenzen, Herkunft, Isin, Kurs, Preis, Zeitpunkt, liste::boerse_von};
use ibapi::{contracts::tick_types::TickType, market_data::MarketDataType};

const QUELLE: &str = "ibkr-verzoegert";

/// Identität des angefragten oder von IBKR bestätigten Kontrakts.
#[derive(Debug, PartialEq, Eq)]
pub struct Kontrakt<'a> {
    pub id: i32,
    pub isin: &'a Isin,
    pub waehrung: &'a str,
}

/// Der Inhalt einer IBKR-Nachricht, getrennt von ihrer Anfragekennung.
#[derive(Debug)]
pub enum Meldung<'a> {
    /// Für diese Anfrage tatsächlich zurückgemeldeter Marktdatentyp.
    Marktdatenart(MarketDataType),
    /// Der Preiswert aus der Originalnachricht als Dezimaltext, ohne Rundung auf Cent.
    Preis {
        tick: TickType,
        euro: &'a str,
    },
    Text {
        tick: TickType,
        wert: &'a str,
    },
    WeitererTick(TickType),
    Hinweis(i32),
    Fehler(i32),
    Ende,
}

#[derive(Debug)]
pub struct Nachricht<'a> {
    pub anfrage: i32,
    pub inhalt: Meldung<'a>,
}

/// Dekodierte Nachrichten und unveränderte Marktdaten-Frames derselben Anfrage.
#[derive(Debug)]
pub struct Aufnahme<'a> {
    pub anfrage: i32,
    pub abruf: Zeitpunkt,
    /// Aufzeichnungen und synthetische Proben behalten ihre eigene Herkunft.
    pub herkunft: Herkunft,
    /// Einschließlich der für die Auswertung relevanten Broker-Hinweis- und Fehlercodes.
    pub nachrichten: &'a [Nachricht<'a>],
    /// Ohne Broker-Hinweis- und Fehlerframes, die freien Text enthalten können.
    pub roh: &'a [u8],
}

#[derive(Debug, PartialEq, Eq)]
pub enum Unbrauchbar {
    Kontrakt,
    AndereAbfrage,
    Format,
    Antworttyp,
    Preis,
    Handelszeit,
    Widerspruch,
    Brokerfehler(i32),
    EndeFehlt,
    ZuAlt,
    Rohbeleg,
}

fn eindeutiger_wert<T: Eq>(ziel: &mut Option<T>, wert: T) -> Result<(), Unbrauchbar> {
    if ziel.as_ref().is_some_and(|bisher| *bisher != wert) {
        return Err(Unbrauchbar::Widerspruch);
    }
    *ziel = Some(wert);
    Ok(())
}

/// Wertet einen abgeschlossenen Snapshot lesend aus. Preis und Handelszeit müssen aus
/// derselben Anfrage stammen. Weitere reguläre Ticks verändern den Kurs nicht und bleiben
/// unverändert in den Rohdaten. Der gesamte übergebene Marktdatenanteil geht in den Beleg ein.
///
/// Der Aufrufer lässt Broker-Hinweis- und Fehlerframes aus `roh` weg. Deren dekodierte Codes
/// werden in `nachrichten` weiterhin ausgewertet. Die Auswertung schreibt weder ins Journal
/// noch zum Broker.
pub fn auswerten(
    angefragt: &Kontrakt<'_>,
    bestaetigt: &Kontrakt<'_>,
    aufnahme: &Aufnahme<'_>,
    grenzen: &Grenzen,
) -> Result<KursBeleg, Unbrauchbar> {
    if angefragt != bestaetigt
        || bestaetigt.id <= 0
        || bestaetigt.waehrung != "EUR"
        || boerse_von(bestaetigt.isin) != Some(Boerse::Xetra)
    {
        return Err(Unbrauchbar::Kontrakt);
    }
    if aufnahme.roh.is_empty() {
        return Err(Unbrauchbar::Rohbeleg);
    }

    let mut bestaetigter_typ = false;
    let mut preis = None;
    let mut handelszeit = None;
    let mut ende = false;
    for nachricht in aufnahme.nachrichten {
        if ende {
            return Err(Unbrauchbar::Format);
        }
        if nachricht.anfrage != aufnahme.anfrage {
            return Err(Unbrauchbar::AndereAbfrage);
        }
        match &nachricht.inhalt {
            Meldung::Marktdatenart(MarketDataType::Delayed) => bestaetigter_typ = true,
            Meldung::Marktdatenart(_) => return Err(Unbrauchbar::Antworttyp),
            Meldung::Preis {
                tick: TickType::DelayedLast,
                euro,
            } => {
                let last = Preis::lies_euro(euro)
                    .filter(|last| last.fein() > 0)
                    .ok_or(Unbrauchbar::Preis)?;
                eindeutiger_wert(&mut preis, last)?;
            }
            Meldung::Text {
                tick: TickType::DelayedLastTimestamp,
                wert,
            } => {
                let zeit = wert
                    .parse::<i64>()
                    .ok()
                    .and_then(Zeitpunkt::aus_sekunden)
                    .ok_or(Unbrauchbar::Handelszeit)?;
                eindeutiger_wert(&mut handelszeit, zeit)?;
            }
            Meldung::Preis {
                tick: TickType::DelayedLastTimestamp,
                ..
            }
            | Meldung::Text {
                tick: TickType::DelayedLast,
                ..
            }
            | Meldung::WeitererTick(TickType::DelayedLast | TickType::DelayedLastTimestamp) => {
                return Err(Unbrauchbar::Format);
            }
            Meldung::Preis { .. }
            | Meldung::Text { .. }
            | Meldung::WeitererTick(_)
            | Meldung::Hinweis(10167) => {}
            Meldung::Fehler(code) | Meldung::Hinweis(code) => {
                return Err(Unbrauchbar::Brokerfehler(*code));
            }
            Meldung::Ende => ende = true,
        }
    }
    if !ende {
        return Err(Unbrauchbar::EndeFehlt);
    }
    if !bestaetigter_typ {
        return Err(Unbrauchbar::Antworttyp);
    }
    let preis = preis.ok_or(Unbrauchbar::Preis)?;
    let zeit = handelszeit.ok_or(Unbrauchbar::Handelszeit)?;
    let alter = aufnahme
        .abruf
        .sekunden_seit(zeit)
        .ok_or(Unbrauchbar::Handelszeit)?;
    if alter > grenzen.kurs_hoechstalter_s() {
        return Err(Unbrauchbar::ZuAlt);
    }
    let tag = zeit.datum().ok_or(Unbrauchbar::Handelszeit)?;
    let kurs = Kurs::exakt(preis, bestaetigt.waehrung, tag, zeit, aufnahme.herkunft)
        .map_err(|_| Unbrauchbar::Preis)?;
    KursBeleg::neu(
        QUELLE,
        aufnahme.abruf,
        aufnahme.roh,
        bestaetigt.isin.clone(),
        kurs,
    )
    .map_err(|_| Unbrauchbar::Rohbeleg)
}
