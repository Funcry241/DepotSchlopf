//! Ein kostenloser lesender Snapshot am eingerichteten IBKR-Papierkonto.

mod rohdaten;
mod xetra;

use super::{AUSFALL, Brokerausfall, KONFLIKT, schutzliste};
use std::collections::BTreeMap;
use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use crate::ibkr_kursbeleg::{Aufnahme, Kontrakt, Meldung, Nachricht, Unbrauchbar, auswerten};
use depot_journal::bereich::{Bereich, BereichFehler, Papier};
use depot_kern::ibkr_papier::kursprobe_hinweis;
use depot_kern::{Boerse, Grenzen, Herkunft, Isin, Zeitpunkt, liste::boerse_von};
use ibapi::contracts::{
    Contract, ContractDetails, SecurityIdType, SecurityType, tick_types::TickType,
};
use ibapi::market_data::{MarketDataType, realtime::TickTypes};
use ibapi::subscriptions::SubscriptionItem;
use ibapi::{Client, Error, IncomingMessages};

const TAP: &str = "IBAPI_RAW_CAPTURE_DIR";
const TEMP_VORSILBE: &str = "depotschlopf-kursprobe-";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Befund {
    Ok,
    Konfiguration,
    PapierkontoUngueltig,
    KontraktdateiFehlt,
    KontraktdateiUnlesbar,
    KontraktdateiUngueltig,
    XetraZuordnungFehlt,
    XetraAuswahlNichtZugeordnet,
    Gateway,
    GatewayKontoliste,
    GatewayKonto,
    Kontrakt,
    SnapshotFrist,
    Berechtigung,
    Verbindung,
    Rohbeleg,
    Marktdatentyp,
    Preis,
    Handelszeit,
    ZuAlt,
    Antwort,
}

impl Befund {
    fn code(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Konfiguration => "konfiguration",
            Self::PapierkontoUngueltig => "papierkonto-ungueltig",
            Self::KontraktdateiFehlt => "kontraktdatei-fehlt",
            Self::KontraktdateiUnlesbar => "kontraktdatei-unlesbar",
            Self::KontraktdateiUngueltig => "kontraktdatei-ungueltig",
            Self::XetraZuordnungFehlt => "xetra-zuordnung-fehlt",
            Self::XetraAuswahlNichtZugeordnet => "xetra-auswahl-nicht-zugeordnet",
            Self::Gateway => "gateway",
            Self::GatewayKontoliste => "gateway-kontoliste",
            Self::GatewayKonto => "gateway-konto",
            Self::Kontrakt => "kontrakt",
            Self::SnapshotFrist => "snapshot-frist",
            Self::Berechtigung => "berechtigung",
            Self::Verbindung => "verbindung",
            Self::Rohbeleg => "rohbeleg",
            Self::Marktdatentyp => "marktdatentyp",
            Self::Preis => "preis",
            Self::Handelszeit => "handelszeit",
            Self::ZuAlt => "zu-alt",
            Self::Antwort => "antwort",
        }
    }

    fn brokerfehler(code: i32) -> Self {
        match code {
            354 | 10_186 | 10_189 => Self::Berechtigung,
            code if super::ausfuehrungen::verbindung_unterbrochen(code) => Self::Verbindung,
            _ => Self::Antwort,
        }
    }
}

impl From<Unbrauchbar> for Befund {
    fn from(fehler: Unbrauchbar) -> Self {
        match fehler {
            Unbrauchbar::Kontrakt => Self::Kontrakt,
            Unbrauchbar::Antworttyp => Self::Marktdatentyp,
            Unbrauchbar::Preis => Self::Preis,
            Unbrauchbar::Handelszeit => Self::Handelszeit,
            Unbrauchbar::ZuAlt => Self::ZuAlt,
            Unbrauchbar::Rohbeleg => Self::Rohbeleg,
            Unbrauchbar::EndeFehlt => Self::SnapshotFrist,
            Unbrauchbar::Brokerfehler(code) => Self::brokerfehler(code),
            Unbrauchbar::AndereAbfrage | Unbrauchbar::Format | Unbrauchbar::Widerspruch => {
                Self::Antwort
            }
        }
    }
}

struct Aufnahmeordner(PathBuf);

impl Aufnahmeordner {
    fn neu() -> Result<Self, Befund> {
        // Der zugelassene Startprozess reicht einen noch nicht belegten Temp-Pfad ein.
        // Keine zusätzliche unselektierte Aufzeichnung über den anderen ibapi-Tap.
        if std::env::var_os("IBAPI_RECORDING_DIR").is_some_and(|wert| !wert.is_empty()) {
            return Err(Befund::Rohbeleg);
        }
        let pfad = std::env::var_os(TAP)
            .map(PathBuf::from)
            .ok_or(Befund::Rohbeleg)?;
        let basis = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| Befund::Rohbeleg)?;
        let name = pfad
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| name.starts_with(TEMP_VORSILBE))
            .ok_or(Befund::Rohbeleg)?;
        if !pfad.is_absolute()
            || pfad
                .parent()
                .and_then(|eltern| eltern.canonicalize().ok())
                .as_ref()
                != Some(&basis)
        {
            return Err(Befund::Rohbeleg);
        }
        let pfad = basis.join(name);
        let builder = DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt as _;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        builder.create(&pfad).map_err(|_| Befund::Rohbeleg)?;
        Ok(Self(pfad))
    }
}

impl Drop for Aufnahmeordner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn lesen(wurzel: &Path, isin: Option<&str>, klartext: bool) -> ExitCode {
    let befund = aufnahme(wurzel, isin).err().unwrap_or(Befund::Ok);
    let code = befund.code();
    println!("[IBKR-Kursprobe] {code}");
    if klartext && let Some(hinweis) = kursprobe_hinweis(code) {
        eprintln!("{hinweis}");
    }
    if befund == Befund::Ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn waehle(kontrakte: BTreeMap<i32, Isin>, isin: Option<&str>) -> Result<(i32, Isin), Befund> {
    kontrakte
        .into_iter()
        .filter(|(_, wert)| boerse_von(wert) == Some(Boerse::Xetra))
        .filter(|(_, wert)| isin.is_none_or(|wahl| wahl == wert.als_str()))
        .min_by(|(_, links), (_, rechts)| links.cmp(rechts))
        .ok_or(if isin.is_some() {
            Befund::XetraAuswahlNichtZugeordnet
        } else {
            Befund::XetraZuordnungFehlt
        })
}

fn konfiguration(
    wurzel: &Path,
    isin: Option<&str>,
) -> Result<(Bereich<Papier>, i32, Isin), Befund> {
    let papier =
        Bereich::<Papier>::laden(&wurzel.join("daten")).map_err(|fehler| match fehler {
            BereichFehler::Kontonummer => Befund::PapierkontoUngueltig,
            _ => Befund::Konfiguration,
        })?;
    let kontrakte = konfigurierte_kontrakte(&papier)?;
    let (id, isin) = waehle(kontrakte, isin)?;
    Ok((papier, id, isin))
}

fn konfigurierte_kontrakte(papier: &Bereich<Papier>) -> Result<BTreeMap<i32, Isin>, Befund> {
    let pfad = papier
        .daten()
        .join("ibkr-papier")
        .join(papier.konto())
        .join("kontrakte.txt");
    let text = fs::read_to_string(pfad).map_err(|fehler| match fehler.kind() {
        ErrorKind::NotFound => Befund::KontraktdateiFehlt,
        _ => Befund::KontraktdateiUnlesbar,
    })?;
    super::abgleich::kontrakte(&text).map_err(|_| Befund::KontraktdateiUngueltig)
}

fn gemeldete_isins(antwort: &ContractDetails) -> impl Iterator<Item = &str> {
    let kontrakt = &antwort.contract;
    antwort
        .sec_id_list
        .iter()
        .filter(|eintrag| eintrag.tag == "ISIN")
        .map(|eintrag| eintrag.value.as_str())
        .chain(
            (kontrakt.security_id_type == Some(SecurityIdType::Isin))
                .then_some(kontrakt.security_id.as_str()),
        )
}

/// Für neue Handelsaufträge genügt die lokal konfigurierte ID allein nicht.
pub(super) fn pruefe_handelskennung(
    antwort: &ContractDetails,
    isin: &Isin,
) -> Result<(), &'static str> {
    if antwort.contract.currency.0 != "EUR" {
        return Err("Auftrag nicht gesendet. Kontraktwährung ist nicht EUR.");
    }
    let mut kennungen = gemeldete_isins(antwort).peekable();
    if kennungen.peek().is_none() || !kennungen.all(|kennung| kennung == isin.als_str()) {
        return Err(
            "Auftrag nicht gesendet. Die ISIN fehlt in der Kontraktantwort oder weicht ab.",
        );
    }
    Ok(())
}

fn identischer_kontrakt(antwort: &ContractDetails, id: i32, isin: &Isin) -> bool {
    let kontrakt = &antwort.contract;
    kontrakt.contract_id == id
        && kontrakt.currency.0 == "EUR"
        && kontrakt.security_type == SecurityType::Stock
        // Die eindeutige Anfrage enthält den lokal verifizierten conId und die ISIN.
        // Das optionale ISIN-Feld in der Antwort kann für Xetra fehlen.
        && gemeldete_isins(antwort).all(|kennung| kennung == isin.als_str())
}

fn anfrage(id: i32, isin: &Isin) -> Contract {
    Contract {
        contract_id: id,
        security_type: SecurityType::Stock,
        currency: "EUR".into(),
        security_id_type: Some(SecurityIdType::Isin),
        security_id: isin.als_str().to_owned(),
        ..Contract::default()
    }
}

fn kontraktdetails_lesen(client: &Client, id: i32, isin: &Isin) -> Result<ContractDetails, Befund> {
    let suche = anfrage(id, isin);
    let antworten = client
        .contract_details_stream(&suche)
        .subscribe()
        .and_then(|abo| abo.collect_to_end_within(super::FRIST))
        .map_err(|_| Befund::Kontrakt)?;
    let mut antworten = antworten.into_iter();
    let antwort = antworten.next().ok_or(Befund::Kontrakt)?;
    if antworten.next().is_some() || !identischer_kontrakt(&antwort, id, isin) {
        return Err(Befund::Kontrakt);
    }
    Ok(antwort)
}

fn kontrakt_lesen(client: &Client, id: i32, isin: &Isin) -> Result<Contract, Befund> {
    kontraktdetails_lesen(client, id, isin).map(|antwort| antwort.contract)
}

/// Nur der Sammler kann das Paar aus SMART-Vertrag und Zusatzbeleg bilden.
#[derive(Debug)]
pub struct Kontraktbeleg {
    smart: ContractDetails,
    direkt: Option<ContractDetails>,
}

impl Kontraktbeleg {
    pub fn paar(&self) -> (&ContractDetails, Option<&ContractDetails>) {
        (&self.smart, self.direkt.as_ref())
    }
}

fn schutzkennung(teil: &[ContractDetails], id: i32, isin: &Isin) -> Result<(), Brokerausfall> {
    match teil {
        [d] if identischer_kontrakt(d, id, isin) => Ok(()),
        _ => Err(KONFLIKT),
    }
}

fn handelsmerkmale(
    teil: &[ContractDetails],
    isin: &Isin,
    direkt: Option<(&ContractDetails, &str)>,
) -> Result<(), Brokerausfall> {
    let [d] = teil else { return Err(KONFLIKT) };
    if let Some((smart, platz)) = direkt {
        return xetra::direktbeleg(d, smart, isin, platz).map_err(|_| KONFLIKT);
    }
    let k = &d.contract;
    if !k.combo_legs.is_empty()
        || k.delta_neutral_contract.is_some()
        || !d.valid_exchanges.iter().any(|v| v == "SMART")
        || !d.order_types.iter().any(|t| t == "LMT")
        || d.agg_group < 0
    {
        return Err(KONFLIKT);
    }
    match k.primary_exchange.0.as_str() {
        "AEB" => xetra::handelsplatz(d, isin)
            .map(|_| ())
            .map_err(|_| KONFLIKT),
        "IBIS" | "IBIS2" => Ok(()),
        _ => Err(KONFLIKT),
    }
}

fn erster_kontrakt(daten: Vec<ContractDetails>) -> Result<ContractDetails, Brokerausfall> {
    daten.into_iter().next().ok_or(AUSFALL)
}

#[test]
fn keine_kontraktantwort_ist_ausfall() {
    assert_eq!(erster_kontrakt(vec![]).err(), Some(AUSFALL));
}

pub(super) fn schutzkontrakt(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
    soll: Option<u64>,
) -> Result<Kontraktbeleg, Brokerausfall> {
    let mut ids = konfigurierte_kontrakte(papier)
        .map_err(|_| KONFLIKT)?
        .into_iter()
        .filter_map(|(id, wert)| (&wert == isin).then_some(id));
    let id = ids.next().ok_or(KONFLIKT)?;
    if id <= 0
        || u64::try_from(id).ok() != soll
        || ids.next().is_some()
        || boerse_von(isin) != Some(Boerse::Xetra)
    {
        return Err(KONFLIKT);
    }
    let lesen = |suche: &Contract, smart: Option<&ContractDetails>| {
        let abo = client
            .contract_details_stream(suche)
            .subscribe()
            .map_err(|_| AUSFALL)?;
        schutzliste(
            |rest| abo.next_timeout(rest),
            |rest| abo.collect_to_end_within(rest),
            |teil| {
                schutzkennung(teil, id, isin)?;
                handelsmerkmale(teil, isin, smart.map(|s| (s, suche.exchange.0.as_str())))
            },
        )
    };
    let smart = erster_kontrakt(lesen(&anfrage(id, isin), None)?)?;
    pruefe_handelskennung(&smart, isin).map_err(|_| AUSFALL)?;
    let direkt = if smart.contract.primary_exchange.0 == "AEB" {
        let mut fehler = KONFLIKT;
        Some(
            xetra::nachweis(&smart, isin, |suche| {
                let daten = lesen(suche, Some(&smart)).map_err(|e| {
                    fehler = e;
                })?;
                if daten.is_empty() {
                    fehler = AUSFALL;
                }
                Ok(daten)
            })
            .map_err(|_| fehler)?,
        )
    } else {
        None
    };
    Ok(Kontraktbeleg { smart, direkt })
}

#[test]
fn abweichende_isin_vor_streamende() -> Result<(), &'static str> {
    let isin = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).map_err(|_| "ISIN")?;
    let mut d = ContractDetails {
        contract: anfrage(123, &isin),
        ..ContractDetails::default()
    };
    d.contract.security_id = "US0378331005".into();
    let mut antwort = [Ok(SubscriptionItem::Data(d))].into_iter();
    let r = schutzliste(
        |_| antwort.next(),
        |_| Err(ibapi::Error::Timeout),
        |teil| schutzkennung(teil, 123, &isin),
    );
    assert_eq!(r.err(), Some(KONFLIKT));
    Ok(())
}

/// Liest die Handelsmerkmale in der aktuellen Sitzung. Keine Order, kein Cache.
pub fn pruefe_kontrakt(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
) -> Result<Kontraktbeleg, &'static str> {
    let kontrakte = konfigurierte_kontrakte(papier)
        .map_err(|_| "Kontraktzuordnung fehlt oder ist ungültig.")?;
    let mut treffer = kontrakte
        .into_iter()
        .filter_map(|(id, wert)| (&wert == isin).then_some(id));
    let id = treffer.next().ok_or("Kontraktzuordnung fehlt.")?;
    if treffer.next().is_some() || boerse_von(isin) != Some(Boerse::Xetra) {
        return Err("Kontraktzuordnung ist ungültig.");
    }
    let smart = kontraktdetails_lesen(client, id, isin)
        .map_err(|_| "Gateway-Kontrakt nicht eindeutig belegt.")?;
    let direkt = if smart.contract.primary_exchange.0 == "AEB" {
        Some(xetra::nachweis(&smart, isin, |suche| {
            client
                .contract_details_stream(suche)
                .subscribe()
                .and_then(|abo| abo.collect_to_end_within(super::FRIST))
                .map_err(|_| ())
        })?)
    } else {
        None
    };
    Ok(Kontraktbeleg { smart, direkt })
}

#[derive(Debug)]
enum Inhalt {
    Typ(MarketDataType),
    Preis(TickType, String),
    Text(TickType, String),
    Weiterer(TickType),
    Hinweis(i32),
    Ende,
}

fn kurs_tick(tick: &TickType) -> TickType {
    match tick {
        TickType::DelayedBid => TickType::DelayedBid,
        TickType::DelayedAsk => TickType::DelayedAsk,
        TickType::DelayedLast => TickType::DelayedLast,
        TickType::DelayedClose => TickType::DelayedClose,
        TickType::DelayedLastTimestamp => TickType::DelayedLastTimestamp,
        _ => TickType::Unknown,
    }
}

impl Inhalt {
    fn meldung(&self) -> Meldung<'_> {
        match self {
            Self::Typ(typ) => Meldung::Marktdatenart(*typ),
            Self::Preis(tick, euro) => Meldung::Preis {
                tick: kurs_tick(tick),
                euro,
            },
            Self::Text(tick, wert) => Meldung::Text {
                tick: kurs_tick(tick),
                wert,
            },
            Self::Weiterer(tick) => Meldung::WeitererTick(kurs_tick(tick)),
            Self::Hinweis(code) => Meldung::Hinweis(*code),
            Self::Ende => Meldung::Ende,
        }
    }
}

fn nachricht(item: SubscriptionItem<TickTypes>) -> (IncomingMessages, Inhalt) {
    use IncomingMessages as M;
    use TickTypes as T;
    match item {
        SubscriptionItem::Notice(hinweis) => (M::Error, Inhalt::Hinweis(hinweis.code)),
        SubscriptionItem::Data(tick) => match tick {
            T::MarketDataType(typ) => (M::MarketDataType, Inhalt::Typ(typ)),
            T::Price(preis) => (
                M::TickPrice,
                Inhalt::Preis(preis.tick_type, preis.price.to_string()),
            ),
            T::PriceSize(preis) => (
                M::TickPrice,
                Inhalt::Preis(preis.price_tick_type, preis.price.to_string()),
            ),
            T::String(text) => (M::TickString, Inhalt::Text(text.tick_type, text.value)),
            T::Size(tick) => (M::TickSize, Inhalt::Weiterer(tick.tick_type)),
            T::Generic(tick) => (M::TickGeneric, Inhalt::Weiterer(tick.tick_type)),
            T::OptionComputation(tick) => (M::TickOptionComputation, Inhalt::Weiterer(tick.field)),
            T::RequestParameters(_) => (M::TickReqParams, Inhalt::Weiterer(TickType::Unknown)),
            T::SnapshotEnd => (M::TickSnapshotEnd, Inhalt::Ende),
        },
    }
}

struct AbgeschlosseneAufnahme {
    anfrage: i32,
    abruf: Zeitpunkt,
    meldungen: Vec<(IncomingMessages, Inhalt)>,
}

impl AbgeschlosseneAufnahme {
    fn kursrahmen(&self) -> impl Iterator<Item = IncomingMessages> + '_ {
        self.meldungen
            .iter()
            .map(|(art, _)| *art)
            .filter(|art| *art != IncomingMessages::Error)
    }
}

fn snapshot(client: &Client, kontrakt: &Contract) -> Result<AbgeschlosseneAufnahme, Befund> {
    client
        .switch_market_data_type(MarketDataType::Delayed)
        .map_err(|_| Befund::Verbindung)?;
    // Die reguläre Snapshot-Anfrage hat im gepinnten ibapi regulatory_snapshot=false.
    let abo = client
        .market_data(kontrakt)
        .snapshot()
        .subscribe()
        .map_err(|_| Befund::Verbindung)?;
    let anfrage = abo.request_id().ok_or(Befund::Antwort)?;
    let mut meldungen = Vec::new();
    let beginn = Instant::now();
    loop {
        let rest = super::FRIST.saturating_sub(beginn.elapsed());
        let item = match abo.next_timeout(rest) {
            Some(Ok(item)) => item,
            Some(Err(Error::Notice(hinweis))) => return Err(Befund::brokerfehler(hinweis.code)),
            Some(Err(_)) => return Err(Befund::Verbindung),
            None => return Err(Befund::SnapshotFrist),
        };
        let meldung = nachricht(item);
        let ende = meldung.0 == IncomingMessages::TickSnapshotEnd;
        meldungen.push(meldung);
        if ende {
            return Ok(AbgeschlosseneAufnahme {
                anfrage,
                abruf: crate::jetzt().ok_or(Befund::Handelszeit)?,
                meldungen,
            });
        }
    }
}

fn gatewaykonto_pruefen(client: &Client, papier: &Bereich<Papier>) -> Result<(), Befund> {
    super::pilotstand::exakt_papierkonto(client, papier).map_err(|grund| match grund {
        super::KONTOLISTE_VERBINDUNG => Befund::Verbindung,
        _ if !client.is_connected() => Befund::Verbindung,
        super::KONTO_NICHT_PASSEND => Befund::GatewayKonto,
        _ => Befund::GatewayKontoliste,
    })
}

/// Nur der lesende Sammler greift auf das Papier-Gateway zu. Der aufrufende
/// Papiertag hält die Journalsperre und belegt die Antwort vor der Verwendung.
pub fn schutzkurs(wurzel: &Path, isin: &str) -> ExitCode {
    let Ok(beleg) = aufnahme(wurzel, Some(isin)) else {
        return ExitCode::FAILURE;
    };
    println!("{}", depot_journal::schutzkurs::antwort(&beleg));
    ExitCode::SUCCESS
}

fn aufnahme(wurzel: &Path, isin: Option<&str>) -> Result<depot_journal::KursBeleg, Befund> {
    let (papier, id, isin) = konfiguration(wurzel, isin)?;
    let tap = Aufnahmeordner::neu()?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", papier.port()))
        .client_id(super::CLIENT_ID)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|_| Befund::Gateway)?;
    gatewaykonto_pruefen(&client, &papier)?;
    let kontrakt = kontrakt_lesen(&client, id, &isin)?;
    let daten = snapshot(&client, &kontrakt)?;
    gatewaykonto_pruefen(&client, &papier)?;
    if !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next())
            .any(|hinweis| super::ausfuehrungen::verbindung_unterbrochen(hinweis.code))
    {
        return Err(Befund::Verbindung);
    }
    client.disconnect();

    let erwartet: Vec<_> = daten.kursrahmen().collect();
    let roh = rohdaten::lese(&tap.0, daten.anfrage, &erwartet, papier.konto())
        .map_err(|_| Befund::Rohbeleg)?;
    crate::sammeln::lege_ab(
        &wurzel.join("daten/roh"),
        "ibkr-kursprobe",
        daten.abruf,
        &format!("_{}_{}_{}.bin", isin.als_str(), id, daten.anfrage),
        &roh,
    )
    .map_err(|_| Befund::Rohbeleg)?;

    let nachrichten: Vec<_> = daten
        .meldungen
        .iter()
        .map(|(_, inhalt)| Nachricht {
            anfrage: daten.anfrage,
            inhalt: inhalt.meldung(),
        })
        .collect();
    let angefragt = Kontrakt {
        id,
        isin: &isin,
        waehrung: "EUR",
    };
    let bestaetigt = Kontrakt {
        id: kontrakt.contract_id,
        isin: &isin,
        waehrung: &kontrakt.currency.0,
    };
    auswerten(
        &angefragt,
        &bestaetigt,
        &Aufnahme {
            anfrage: daten.anfrage,
            abruf: daten.abruf,
            herkunft: Herkunft::Broker,
            nachrichten: &nachrichten,
            roh: &roh,
        },
        &Grenzen::standard(),
    )
    .map_err(Befund::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::io::{self, Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    use ibapi::OutgoingMessages;

    fn paket_lesen(strom: &mut TcpStream) -> io::Result<Vec<u8>> {
        let mut kopf = [0; 4];
        strom.read_exact(&mut kopf)?;
        let laenge = usize::try_from(u32::from_be_bytes(kopf)).map_err(io::Error::other)?;
        if !(1..=4_096).contains(&laenge) {
            return Err(io::Error::other("Testpaketlänge ungültig"));
        }
        let mut daten = vec![0; laenge];
        strom.read_exact(&mut daten)?;
        Ok(daten)
    }

    fn paket_schreiben(strom: &mut TcpStream, daten: &[u8]) -> io::Result<()> {
        let laenge = u32::try_from(daten.len()).map_err(io::Error::other)?;
        strom.write_all(&laenge.to_be_bytes())?;
        strom.write_all(daten)
    }

    fn protobuf(strom: &mut TcpStream, art: IncomingMessages, daten: &[u8]) -> io::Result<Vec<u8>> {
        let id = (art as i32).saturating_add(200).to_be_bytes();
        let body = [&id[..], daten].concat();
        paket_schreiben(strom, &body)?;
        let laenge = u32::try_from(body.len()).map_err(io::Error::other)?;
        Ok([&laenge.to_be_bytes()[..], &body].concat())
    }

    fn testbroker(strom: &mut TcpStream) -> io::Result<(Vec<u8>, Vec<u8>)> {
        use IncomingMessages as M;
        strom.set_read_timeout(Some(Duration::from_secs(3)))?;
        strom.set_write_timeout(Some(Duration::from_secs(3)))?;
        let mut magic = [0; 4];
        strom.read_exact(&mut magic)?;
        assert_eq!(&magic, b"API\0");
        assert!(paket_lesen(strom)?.starts_with(b"v"));
        paket_schreiben(strom, b"213\x0020261116 09:30:00 UTC\x00")?;
        assert!(
            paket_lesen(strom)?.starts_with(
                &(OutgoingMessages::StartApi as i32)
                    .saturating_add(200)
                    .to_be_bytes()
            )
        );
        protobuf(strom, M::NextValidId, &[0x08, 41])?;
        let konto = protobuf(strom, M::ManagedAccounts, b"\x0a\x07DU12345")?;

        let typ = paket_lesen(strom)?;
        let kopf = (OutgoingMessages::RequestMarketDataType as i32)
            .saturating_add(200)
            .to_be_bytes();
        assert_eq!(typ, [&kopf[..], &[0x08, 3]].concat());
        let anfrage = paket_lesen(strom)?;
        let (kopf, felder) = anfrage
            .split_first_chunk::<4>()
            .ok_or_else(|| io::Error::other("Anfrage fehlt"))?;
        assert_eq!(
            i32::from_be_bytes(*kopf),
            (OutgoingMessages::RequestMarketData as i32).saturating_add(200)
        );
        // ibapi lässt false-Felder weg. Nach Snapshot (Feld 4) darf kein Feld 5 folgen.
        assert!(felder.ends_with(&[0x20, 1]), "Snapshot ohne regulatory");
        let mut id = Vec::new();
        let mut rest = felder
            .strip_prefix(&[0x08])
            .ok_or_else(|| io::Error::other("Anfrage-ID fehlt"))?;
        loop {
            let (&byte, danach) = rest
                .split_first()
                .ok_or_else(|| io::Error::other("Anfrage-ID fehlt"))?;
            id.push(byte);
            if byte & 0x80 == 0 {
                break;
            }
            rest = danach;
        }
        id.insert(0, 0x08);
        let typ = protobuf(strom, M::MarketDataType, &[&id[..], &[0x10, 3]].concat())?;
        let text = "Fiktiver Hinweis für DU54321".as_bytes();
        let textlaenge = u8::try_from(text.len()).map_err(io::Error::other)?;
        // Requestgebundener Error-Code 10167 mit Freitext, ein nichtterminaler Notice.
        let hinweis = protobuf(
            strom,
            M::Error,
            &[&id[..], &[0x18, 0xb7, 0x4f, 0x22, textlaenge], text].concat(),
        )?;
        let mut preise = Vec::new();
        for (tick, preis) in [(66, 127.4_f64), (67, 127.6), (68, 127.5), (75, 126.0)] {
            preise.extend(protobuf(
                strom,
                M::TickPrice,
                &[&id[..], &[0x10, tick, 0x19], &preis.to_le_bytes()].concat(),
            )?);
        }
        let zeit = crate::jetzt()
            .and_then(|zeit| zeit.sekunden().checked_sub(60))
            .ok_or_else(|| io::Error::other("Synthetische Testzeit fehlt"))?
            .to_string();
        let laenge = u8::try_from(zeit.len()).map_err(io::Error::other)?;
        let zeit = protobuf(
            strom,
            M::TickString,
            &[&id[..], &[0x10, 88, 0x1a, laenge], zeit.as_bytes()].concat(),
        )?;
        let ende = protobuf(strom, M::TickSnapshotEnd, &id)?;
        let tap = [&konto[..], &typ, &hinweis, &preise, &zeit, &ende].concat();
        let kursroh = [typ, preise, zeit, ende].concat();
        Ok((tap, kursroh))
    }

    #[test]
    fn waehlt_konfigurierten_xetra_wert_stabil_oder_explizit() -> Result<(), &'static str> {
        let sap = Isin::neu("DE0007164600").map_err(|_| "Test-ISIN")?;
        let allianz = Isin::neu("DE0008404005").map_err(|_| "Test-ISIN")?;
        let karte = BTreeMap::from([(1, allianz.clone()), (2, sap.clone())]);
        assert!(matches!(waehle(karte.clone(), None), Ok((2, wert)) if wert == sap));
        assert!(
            matches!(waehle(karte.clone(), Some(allianz.als_str())), Ok((1, wert)) if wert == allianz)
        );
        assert!(matches!(
            waehle(karte, Some("US0378331005")),
            Err(Befund::XetraAuswahlNichtZugeordnet)
        ));
        assert!(matches!(
            waehle(BTreeMap::new(), None),
            Err(Befund::XetraZuordnungFehlt)
        ));
        Ok(())
    }

    #[test]
    fn gepinnter_client_fragt_einen_normalen_delayed_snapshot_an() -> io::Result<()> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let adresse = listener.local_addr()?;
        let fake = std::thread::spawn(move || {
            let (mut strom, _) = listener.accept()?;
            testbroker(&mut strom)
        });
        let client = Client::builder()
            .address(adresse.to_string())
            .client_id(super::super::CLIENT_ID)
            .max_reconnect_attempts(0)
            .connect()
            .map_err(io::Error::other)?;
        let vertrag = Contract {
            contract_id: 123,
            currency: "EUR".into(),
            ..Contract::default()
        };
        let daten =
            snapshot(&client, &vertrag).map_err(|fehler| io::Error::other(fehler.code()))?;
        client.disconnect();
        let (tap, erwartet_roh) = fake
            .join()
            .map_err(|_| io::Error::other("Testbroker abgebrochen"))??;
        assert!(matches!(daten.meldungen.as_slice(), [
            (IncomingMessages::MarketDataType, Inhalt::Typ(MarketDataType::Delayed)),
            (IncomingMessages::Error, Inhalt::Hinweis(10167)),
            ..,
            (IncomingMessages::TickString, Inhalt::Text(TickType::DelayedLastTimestamp, zeit)),
            (IncomingMessages::TickSnapshotEnd, Inhalt::Ende),
        ] if zeit.parse::<i64>().is_ok_and(|handel| handel < daten.abruf.sekunden())));
        let erwartet: Vec<_> = daten.kursrahmen().collect();
        let roh = rohdaten::auswahl(&tap, daten.anfrage, &erwartet).map_err(io::Error::other)?;
        assert!(tap.windows(7).any(|fenster| fenster == b"DU54321"));
        assert_eq!(roh, erwartet_roh);
        let sap = Isin::neu("DE0007164600").map_err(|_| io::Error::other("Test-ISIN"))?;
        let kontrakt = Kontrakt {
            id: 123,
            isin: &sap,
            waehrung: "EUR",
        };
        let nachrichten: Vec<_> = daten
            .meldungen
            .iter()
            .map(|(_, inhalt)| Nachricht {
                anfrage: daten.anfrage,
                inhalt: inhalt.meldung(),
            })
            .collect();
        let preise: Vec<_> = nachrichten
            .iter()
            .filter_map(|nachricht| match &nachricht.inhalt {
                Meldung::Preis { tick, euro } => Some((tick, *euro)),
                _ => None,
            })
            .collect();
        assert_eq!(
            preise,
            [
                (&TickType::DelayedBid, "127.4"),
                (&TickType::DelayedAsk, "127.6"),
                (&TickType::DelayedLast, "127.5"),
                (&TickType::DelayedClose, "126"),
            ]
        );
        let beleg = auswerten(
            &kontrakt,
            &kontrakt,
            &Aufnahme {
                anfrage: daten.anfrage,
                abruf: daten.abruf,
                herkunft: Herkunft::Simulation,
                nachrichten: &nachrichten,
                roh: &roh,
            },
            &Grenzen::standard(),
        )
        .map_err(|befund| io::Error::other(Befund::from(befund).code()))?;
        assert_eq!(beleg.roh(), depot_kern::abdruck::sha256_hex(&erwartet_roh));
        Ok(())
    }

    #[test]
    fn gleicher_kontrakt_allein_genuegt_nicht_fuer_den_handel() -> Result<(), &'static str> {
        use ibapi::contracts::TagValue;
        let wert = Isin::neu("IE00B4L5Y983").map_err(|_| "Testwert")?;
        let mut antwort = ContractDetails {
            contract: Contract {
                contract_id: 456,
                currency: "EUR".into(),
                security_type: SecurityType::Stock,
                ..Contract::default()
            },
            ..ContractDetails::default()
        };
        assert!(identischer_kontrakt(&antwort, 456, &wert));
        assert!(pruefe_handelskennung(&antwort, &wert).is_err_and(|grund| grund.contains("ISIN")));
        antwort.sec_id_list.push(TagValue {
            tag: "ISIN".into(),
            value: wert.als_str().into(),
        });
        pruefe_handelskennung(&antwort, &wert)?;
        antwort.contract.currency = "USD".into();
        assert!(!identischer_kontrakt(&antwort, 456, &wert));
        assert!(pruefe_handelskennung(&antwort, &wert).is_err_and(|grund| grund.contains("EUR")));
        antwort.contract.currency = "EUR".into();
        antwort.sec_id_list.push(TagValue {
            tag: "ISIN".into(),
            value: "DE0007164600".into(),
        });
        assert!(pruefe_handelskennung(&antwort, &wert).is_err());
        Ok(())
    }

    #[test]
    fn konfigurierter_kontrakt_duldet_keinen_widerspruch_des_gateways() -> Result<(), &'static str>
    {
        use ibapi::contracts::TagValue;
        let sap = Isin::neu("DE0007164600").map_err(|_| "Test-ISIN")?;
        let mut antwort = ContractDetails {
            contract: Contract {
                contract_id: 123,
                currency: "EUR".into(),
                security_type: SecurityType::Stock,
                ..Contract::default()
            },
            ..ContractDetails::default()
        };
        assert!(identischer_kontrakt(&antwort, 123, &sap));
        assert!(!identischer_kontrakt(&antwort, 124, &sap));
        antwort.sec_id_list.push(TagValue {
            tag: "ISIN".into(),
            value: "DE0008404005".into(),
        });
        assert!(!identischer_kontrakt(&antwort, 123, &sap));
        antwort.sec_id_list.clear();
        antwort.contract.currency = "USD".into();
        assert!(!identischer_kontrakt(&antwort, 123, &sap));
        Ok(())
    }
}
