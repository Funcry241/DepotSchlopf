//! Belegt Konto, Kontrakt und Kurse vor einem C2-Papierauftrag.

use std::time::{Duration, Instant};

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{Brokerausfall, Kontrakt, Vorpruefung};
use depot_journal::ibkr_kontobestaetigung;
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Boerse, Cent, Datum, Grenzen, Isin, Preis, Zeitpunkt};
use depot_sammler::ibkr::{kursprobe, leerstand, pilotstand};
use ibapi::Client;
use ibapi::contracts::{Contract, ContractDetails, tick_types::TickType};
use ibapi::market_data::{IgnoreSize, MarketDataType, realtime::TickTypes};
use ibapi::subscriptions::SubscriptionItem;

const FRIST: Duration = Duration::from_secs(15);
const DATEN: Brokerausfall = Brokerausfall::Unvollstaendig;
const GATEWAY: Brokerausfall = Brokerausfall::KeineAntwort;

fn gateway_uhr(client: &Client) -> Result<Zeitpunkt, Brokerausfall> {
    let zeit = client.server_time().map_err(|_| GATEWAY)?;
    Zeitpunkt::aus_sekunden(zeit.unix_timestamp()).ok_or(DATEN)
}

fn handelszeit(tag: Datum, text: &str) -> Option<Zeitpunkt> {
    if text.len() != 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (stunde, minute) = text.split_at(2);
    Zeitpunkt::frankfurt(tag, stunde.parse().ok()?, minute.parse().ok()?, 0)
}

fn in_broker_sitzung(kontrakt: &ContractDetails, zeit: Zeitpunkt) -> Option<()> {
    let tag = zeit.frankfurt_tag()?;
    let heute = format!("{:04}{:02}{:02}", tag.jahr(), tag.monat(), tag.tag());
    if !matches!(
        kontrakt.time_zone_id.as_str(),
        "MET" | "Europe/Berlin" | "CET"
    ) || !Boerse::Xetra.handelstag(tag)
        || zeit < Zeitpunkt::frankfurt(tag, 9, 0, 0)?
        || zeit >= Boerse::Xetra.schluss(tag)?
    {
        return None;
    }
    let mut heute_geoeffnet = false;
    let mut heutiger_plan = kontrakt
        .liquid_hours
        .iter()
        .filter_map(|eintrag| eintrag.strip_prefix(&heute)?.strip_prefix(':'));
    let heute_plan = heutiger_plan.next()?;
    if heutiger_plan.next().is_some() {
        return None;
    }
    for sitzung in heute_plan.split(',') {
        let (beginn, ende) = sitzung.split_once('-')?;
        let ende = ende
            .strip_prefix(&heute)
            .and_then(|text| text.strip_prefix(':'))
            .unwrap_or(ende);
        let beginn = handelszeit(tag, beginn)?;
        let ende = handelszeit(tag, ende)?;
        if beginn >= ende {
            return None;
        }
        heute_geoeffnet |= beginn <= zeit && zeit < ende;
    }
    heute_geoeffnet.then_some(())
}

fn kurs_in_cent(preis: f64) -> Result<Cent, Brokerausfall> {
    Preis::lies_euro(&preis.to_string())
        .and_then(Preis::als_cent)
        .filter(|wert| *wert > Cent::NULL)
        .ok_or(DATEN)
}

fn merke_eindeutig<T: Copy + Eq>(
    gespeichert: &mut Option<T>,
    wert: T,
) -> Result<(), Brokerausfall> {
    if gespeichert.is_some_and(|vorher| vorher != wert) {
        return Err(DATEN);
    }
    *gespeichert = Some(wert);
    Ok(())
}

#[derive(Default)]
struct Schnappschuss {
    typ: Option<MarketDataType>,
    letzter: Option<Cent>,
    schluss: Option<Cent>,
    handelszeit: Option<Zeitpunkt>,
}

impl Schnappschuss {
    fn preis(&mut self, tick: &TickType, preis: f64) -> Result<(), Brokerausfall> {
        match tick {
            TickType::Last => merke_eindeutig(&mut self.letzter, kurs_in_cent(preis)?),
            TickType::Close => merke_eindeutig(&mut self.schluss, kurs_in_cent(preis)?),
            TickType::DelayedLast | TickType::DelayedClose => Err(DATEN),
            _ => Ok(()),
        }
    }

    fn melde(&mut self, tick: TickTypes) -> Result<(), Brokerausfall> {
        match tick {
            TickTypes::MarketDataType(MarketDataType::Realtime) => {
                merke_eindeutig(&mut self.typ, MarketDataType::Realtime)
            }
            TickTypes::MarketDataType(_) => Err(DATEN),
            TickTypes::Price(preis) => self.preis(&preis.tick_type, preis.price),
            TickTypes::PriceSize(preis) => self.preis(&preis.price_tick_type, preis.price),
            TickTypes::String(text) if text.tick_type == TickType::LastTimestamp => {
                let sekunden = text.value.parse().map_err(|_| DATEN)?;
                let zeit = Zeitpunkt::aus_sekunden(sekunden).ok_or(DATEN)?;
                merke_eindeutig(&mut self.handelszeit, zeit)
            }
            TickTypes::String(text) if text.tick_type == TickType::DelayedLastTimestamp => {
                Err(DATEN)
            }
            TickTypes::Generic(tick)
                if tick.tick_type == TickType::DelayedHalted
                    || (tick.tick_type == TickType::Halted
                        && tick.value.partial_cmp(&0.0) != Some(std::cmp::Ordering::Equal)) =>
            {
                Err(DATEN)
            }
            _ => Ok(()),
        }
    }

    fn vollstaendig(&self) -> Result<(Cent, Cent, Zeitpunkt), Brokerausfall> {
        if self.typ != Some(MarketDataType::Realtime) {
            return Err(DATEN);
        }
        Ok((
            self.letzter.ok_or(DATEN)?,
            self.schluss.ok_or(DATEN)?,
            self.handelszeit.ok_or(DATEN)?,
        ))
    }
}

fn echtzeit_kurse(
    client: &Client,
    kontrakt: &Contract,
) -> Result<(Cent, Cent, Zeitpunkt), Brokerausfall> {
    client
        .switch_market_data_type(MarketDataType::Realtime)
        .map_err(|_| GATEWAY)?;
    // Ein regulärer Snapshot nutzt die bereits verfügbare Marktdatenberechtigung.
    let abo = client
        .market_data(kontrakt)
        .snapshot()
        .subscribe()
        .map_err(|_| GATEWAY)?;
    let start = Instant::now();
    let mut erfasst = Schnappschuss::default();
    loop {
        let rest = FRIST.saturating_sub(start.elapsed());
        if rest.is_zero() {
            return Err(GATEWAY);
        }
        match abo.next_timeout(rest) {
            Some(Ok(SubscriptionItem::Data(TickTypes::SnapshotEnd))) => {
                return erfasst.vollstaendig();
            }
            Some(Ok(SubscriptionItem::Data(tick))) => erfasst.melde(tick)?,
            Some(Ok(SubscriptionItem::Notice(_))) => return Err(DATEN),
            Some(Err(_)) | None => return Err(GATEWAY),
        }
    }
}

fn geld_brief(
    client: &Client,
    kontrakt: &Contract,
) -> Result<(Cent, Cent, Zeitpunkt), Brokerausfall> {
    // Tick-by-Tick liefert eine gemeinsame Zeit für Geld- und Briefkurs.
    let abo = client
        .tick_by_tick(kontrakt, 0)
        .bid_ask(IgnoreSize::No)
        .map_err(|_| GATEWAY)?;
    let tick = match abo.next_timeout(FRIST) {
        Some(Ok(SubscriptionItem::Data(tick))) => tick,
        Some(Ok(SubscriptionItem::Notice(_))) => return Err(DATEN),
        Some(Err(_)) | None => return Err(GATEWAY),
    };
    if !tick.bid_size.is_finite()
        || !tick.ask_size.is_finite()
        || tick.bid_size <= 0.0
        || tick.ask_size <= 0.0
    {
        return Err(DATEN);
    }
    let zeit = Zeitpunkt::aus_sekunden(tick.time.unix_timestamp()).ok_or(DATEN)?;
    Ok((
        kurs_in_cent(tick.bid_price)?,
        kurs_in_cent(tick.ask_price)?,
        zeit,
    ))
}

fn frisch(zeit: Zeitpunkt, gateway: Zeitpunkt) -> bool {
    zeit.frankfurt_tag() == gateway.frankfurt_tag()
        && gateway
            .sekunden_seit(zeit)
            .is_some_and(|alter| (0..=Grenzen::standard().kurs_hoechstalter_s()).contains(&alter))
}

pub(crate) fn vorpruefen(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
    jetzt: Zeitpunkt,
) -> Result<(Vorpruefung, Contract), Brokerausfall> {
    let tag = jetzt.frankfurt_tag().ok_or(DATEN)?;
    let profil = ibkr_kontobestaetigung::lesen(papier).map_err(|_| DATEN)?;
    profil.filter(|beleg| *beleg <= tag).ok_or(DATEN)?;
    pilotstand::exakt_papierkonto(client, papier).map_err(|_| DATEN)?;
    let gateway_beginn = gateway_uhr(client)?;
    let details = kursprobe::pruefe_kontrakt(client, papier, isin).map_err(|_| DATEN)?;
    let kon = &details.contract;
    if !matches!(kon.primary_exchange.0.as_str(), "IBIS" | "IBIS2")
        || !details.valid_exchanges.iter().any(|wert| wert == "SMART")
        || !details.order_types.iter().any(|wert| wert == "LMT")
        || details.agg_group < 0
    {
        return Err(DATEN);
    }
    in_broker_sitzung(&details, gateway_beginn).ok_or(DATEN)?;
    let mut kontrakt = kon.clone();
    kontrakt.exchange = "SMART".into();
    let (letzter_kurs, vortagesschluss, handelszeit) = echtzeit_kurse(client, &kontrakt)?;
    let (geld, brief, quotenzeit) = geld_brief(client, &kontrakt)?;
    let (auszug, abgerechnet, verfuegbar) = leerstand(client, papier).map_err(|_| DATEN)?;
    let gateway_ende = gateway_uhr(client)?;
    if !client.is_connected()
        || gateway_beginn > gateway_ende
        || gateway_beginn.frankfurt_tag() != Some(tag)
        || gateway_ende.frankfurt_tag() != Some(tag)
        || !frisch(handelszeit, gateway_ende)
        || !frisch(quotenzeit, gateway_ende)
        || quotenzeit < gateway_beginn
        || geld > brief
        || abgerechnet.is_none()
        || verfuegbar.is_none()
    {
        return Err(DATEN);
    }
    in_broker_sitzung(&details, gateway_ende).ok_or(DATEN)?;
    in_broker_sitzung(&details, handelszeit).ok_or(DATEN)?;
    in_broker_sitzung(&details, quotenzeit).ok_or(DATEN)?;
    Ok((
        Vorpruefung {
            konto: papier.konto().into(),
            papier: true,
            // Für das geprüfte Konto aus der lokalen Bedienerbestätigung.
            kontoart: LANGFRIST.kontoart.into(),
            waehrung: LANGFRIST.waehrung.into(),
            tarif: LANGFRIST.tarif.into(),
            aktien_etf_rechte: true,
            auszug,
            abgerechnet,
            verfuegbar,
            kontrakt: Kontrakt {
                id: u64::try_from(kontrakt.contract_id).map_err(|_| DATEN)?,
                isin: isin.clone(),
                waehrung: kontrakt.currency.0.clone(),
                routing: LANGFRIST.routing.into(),
                fortlaufender_handel: true,
                letzter_kurs,
                vortagesschluss,
                geld,
                brief,
                // Das schwächste Glied bleibt für die Altersgrenze maßgeblich.
                abruf: handelszeit.min(quotenzeit),
            },
        },
        kontrakt,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::market_data::realtime::{TickPrice, TickString};

    #[test]
    fn snapshot_erfordert_echtzeit_und_eindeutigen_letzten_kurs() -> Result<(), Brokerausfall> {
        let mut stand = Schnappschuss::default();
        let letzter = |preis| {
            TickTypes::Price(TickPrice {
                tick_type: TickType::Last,
                price: preis,
                ..TickPrice::default()
            })
        };
        stand.melde(letzter(50.0))?;
        stand.melde(letzter(50.0))?;
        stand.melde(TickTypes::Price(TickPrice {
            tick_type: TickType::Close,
            price: 49.0,
            ..TickPrice::default()
        }))?;
        let sekunden = "1796721000";
        assert_eq!(stand.vollstaendig(), Err(DATEN));
        stand.melde(TickTypes::String(TickString {
            tick_type: TickType::LastTimestamp,
            value: sekunden.into(),
        }))?;
        assert_eq!(stand.vollstaendig(), Err(DATEN));
        stand.melde(TickTypes::MarketDataType(MarketDataType::Realtime))?;
        let erwartet = Zeitpunkt::aus_sekunden(1_796_721_000).ok_or(DATEN)?;
        assert_eq!(
            stand.vollstaendig(),
            Ok((Cent(5_000), Cent(4_900), erwartet))
        );
        assert_eq!(stand.melde(letzter(50.1)), Err(DATEN));
        assert_eq!(
            stand.melde(TickTypes::MarketDataType(MarketDataType::Delayed)),
            Err(DATEN)
        );
        Ok(())
    }

    #[test]
    fn broker_und_xetra_kalender_muessen_die_sitzung_bestaetigen() -> Result<(), Brokerausfall> {
        let tag = Datum::neu(2026, 12, 8).ok_or(DATEN)?;
        let vormittag = Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or(DATEN)?;
        let feierabend = Zeitpunkt::frankfurt(tag, 17, 35, 0).ok_or(DATEN)?;
        let mut details = ContractDetails {
            time_zone_id: "MET".into(),
            liquid_hours: vec!["20261208:0900-20261208:2000".into()],
            ..ContractDetails::default()
        };
        assert_eq!(in_broker_sitzung(&details, vormittag), Some(()));
        assert_eq!(in_broker_sitzung(&details, feierabend), None);
        details.liquid_hours = vec!["20261208:CLOSED".into()];
        assert_eq!(in_broker_sitzung(&details, vormittag), None);
        Ok(())
    }

    #[test]
    fn kurs_und_quote_verfallen_nach_der_festgeschriebenen_frischegrenze()
    -> Result<(), Brokerausfall> {
        let tag = Datum::neu(2026, 12, 8).ok_or(DATEN)?;
        let markt = Zeitpunkt::frankfurt(tag, 10, 20, 0).ok_or(DATEN)?;
        let grenze = Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or(DATEN)?;
        let alt = Zeitpunkt::frankfurt(tag, 9, 59, 59).ok_or(DATEN)?;
        assert!(frisch(grenze, markt));
        assert!(!frisch(alt, markt));
        assert!(!frisch(markt, grenze));
        assert_eq!(kurs_in_cent(49.925), Err(DATEN));
        Ok(())
    }
}
