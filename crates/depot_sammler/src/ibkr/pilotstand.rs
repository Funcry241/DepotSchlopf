//! Lesender Gateway-Status und Journalabgleich für den belegten Papier-Probeversuch.

mod weg_v;

use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{
    Ausfuehrungsnachweis, Brokerorder, Haltgrund, Papierpilot, Pilotabfrage, Pilotfehler,
    Praxisprobe, StornoKennung,
};
use depot_journal::{AuftragsZustand, Journal, KontoStatus, Kontoauszug, Stand};
use depot_kern::{Isin, Zeitpunkt};
use depot_regelwerk::Richtung;
use ibapi::Client;
use ibapi::client::blocking::{NoticeStream, Subscription};
use ibapi::orders::{
    Action, ExecutionFilter, Executions, OrderStatus, OrderStatusKind, OrderUpdate, Orders,
    TimeInForce,
};
use ibapi::subscriptions::SubscriptionItem;

use super::ausfuehrungen::{Fehler, gateway_uhr, verbindung_unterbrochen};
use super::{Auszug, OffeneOrder, pilotbelege};

const ZEITFENSTER: &str = "Der Versuch liegt außerhalb des belegbaren Gateway-Handelstags.";
const WIDERSPRUCH: &str = "Gateway und Journal melden widersprüchliche Daten zur Papierprobe.";
const SITZUNG: &str = "Die Gateway-Sitzung blieb beim Abruf nicht durchgehend bestätigt.";
const GEAENDERT: &str = "Die aktuelle Papierprobe hat sich während des Abrufs geändert.";
const ORDER_GEAENDERT: &str = "Die Order hat sich während des Abrufs geändert. Erneut abgleichen.";

#[derive(PartialEq, Eq)]
struct Abgleichsauftrag {
    abfrage: Pilotabfrage,
    isin: Isin,
    storno: Option<StornoKennung>,
}

impl Abgleichsauftrag {
    fn aus_stand(stand: &Stand, konto: &str) -> Result<Self, &'static str> {
        let abfrage = stand
            .pilotabfrage(konto)?
            .ok_or("Im aktuellen Papierjournal ist keine versendete Probe belegt.")?;
        let isin = stand
            .auftrag(abfrage.nr)
            .ok_or("Pilotauftrag fehlt.")?
            .beleg
            .isin
            .clone();
        Ok(Self {
            abfrage,
            isin,
            storno: stand.pilot_stornokennung(konto).cloned(),
        })
    }

    fn lesen(pfad: &Path, konto: &str) -> Result<Self, &'static str> {
        Journal::pruefe_lesend(pfad, |stand| Self::aus_stand(stand, konto))
            .map_err(|_| "Das Papierjournal ist nicht lesbar.")?
    }
}

fn zeit_pruefen(
    versuch: Zeitpunkt,
    gateway: Zeitpunkt,
    lokal: Zeitpunkt,
    versatz: i64,
) -> Result<(), &'static str> {
    let tag = versuch.frankfurt_tag().ok_or(ZEITFENSTER)?;
    let gateway_tag = |zeit: Zeitpunkt| {
        zeit.sekunden()
            .checked_add(versatz)
            .and_then(Zeitpunkt::aus_sekunden)
            .and_then(Zeitpunkt::datum)
    };
    if gateway < versuch
        || lokal < versuch
        || gateway.frankfurt_tag() != Some(tag)
        || lokal.frankfurt_tag() != Some(tag)
        || gateway_tag(versuch) != Some(tag)
        || gateway_tag(gateway) != Some(tag)
    {
        return Err(ZEITFENSTER);
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
struct Statusbeleg {
    broker_id: i64,
    client_id: i32,
    api_order_id: i32,
    zustand: OrderStatusKind,
}

fn status(
    abfrage: &Pilotabfrage,
    konto: &str,
    offen: &[Orders],
    erledigt: &[Orders],
    storno: Option<&StornoKennung>,
) -> Result<Statusbeleg, &'static str> {
    let mut treffer = None;
    for (sicht, abgeschlossen) in [(offen, false), (erledigt, true)] {
        for zeile in sicht {
            let Orders::OrderData(zeile) = zeile else {
                continue;
            };
            let order = &zeile.order;
            let id = u64::try_from(order.perm_id).ok().filter(|id| *id != 0);
            let referenz_passt = order.order_ref == abfrage.referenz;
            if !referenz_passt
                && abfrage.broker_id.is_none_or(|soll| id != Some(soll))
                && storno.is_none_or(|kennung| {
                    order.client_id != kennung.client_id
                        || (zeile.order_id != kennung.api_order_id
                            && order.order_id != kennung.api_order_id)
                })
            {
                continue;
            }
            if !referenz_passt
                || !super::versandmodus_passt(order)
                || order.account != konto
                || id.is_none()
                || abfrage.broker_id.is_some_and(|soll| id != Some(soll))
                || u64::try_from(zeile.contract.contract_id).ok() != Some(abfrage.kontrakt)
                || zeile.contract.currency.0 != "EUR"
                || order.action != Action::Buy
                || order.order_type != "LMT"
                || order.tif != TimeInForce::Day
                || super::stueck(order.total_quantity).ok() != Some(abfrage.stueck)
                || order
                    .limit_price
                    .and_then(|limit| super::eurocent(&limit.to_string()))
                    != Some(abfrage.limit)
                || storno.is_some_and(|kennung| {
                    !api_id_passt(zeile.order_id, kennung)
                        || !api_id_passt(order.order_id, kennung)
                        || (order.client_id != 0 && order.client_id != kennung.client_id)
                })
            {
                return Err(WIDERSPRUCH);
            }
            let status = &zeile.order_state.status;
            if matches!(status, OrderStatusKind::Unknown(_))
                || status.is_terminal() != abgeschlossen
                || treffer
                    .replace((order.perm_id, order.client_id, zeile.order_id, status))
                    .is_some()
            {
                return Err(WIDERSPRUCH);
            }
        }
    }
    let (id, client_id, api_order_id, status) =
        treffer.ok_or("Kein eindeutiger Gateway-Status zur Papierprobe erhalten.")?;
    if offen.iter().chain(erledigt).any(
        |zeile| matches!(zeile, Orders::OrderStatus(s) if statuswiderspruch(s, id, status, storno)),
    ) {
        return Err(WIDERSPRUCH);
    }
    Ok(Statusbeleg {
        broker_id: id,
        client_id,
        api_order_id,
        zustand: status.clone(),
    })
}

fn api_id_passt(order_id: i32, kennung: &StornoKennung) -> bool {
    // Bei CompletedOrder setzt ibapi die äußere ID auf -1. Im eingebetteten
    // Order-Objekt ergibt ein ausgelassenes Feld den Wert 0.
    matches!(order_id, -1 | 0) || order_id == kennung.api_order_id
}

fn statuswiderspruch(
    status: &OrderStatus,
    perm_id: i64,
    erwartet: &OrderStatusKind,
    storno: Option<&StornoKennung>,
) -> bool {
    if status.perm_id == perm_id {
        return status.status != *erwartet
            || storno.is_some_and(|kennung| {
                !api_id_passt(status.order_id, kennung)
                    || (status.client_id != 0 && status.client_id != kennung.client_id)
            });
    }
    storno.is_some_and(|kennung| {
        status.order_id == kennung.api_order_id
            && status.client_id == kennung.client_id
            && (status.perm_id != 0 || status.status != *erwartet)
    })
}

pub const OFFENE_LESEN: &str = "Offene Orders wurden nicht vollständig gelesen.";
pub const ERLEDIGTE_LESEN: &str = "Abgeschlossene Orders wurden nicht vollständig gelesen.";

pub(super) fn orderlisten(client: &Client) -> Result<(Vec<Orders>, Vec<Orders>), &'static str> {
    Ok((offene_orders(client)?, erledigte_orders(client)?))
}

pub(super) fn offene_orders(client: &Client) -> Result<Vec<Orders>, &'static str> {
    client
        .all_open_orders()
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| OFFENE_LESEN)
}

pub(super) fn erledigte_orders(client: &Client) -> Result<Vec<Orders>, &'static str> {
    client
        .completed_orders(true)
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| ERLEDIGTE_LESEN)
}

fn status_lesen(
    client: &Client,
    abfrage: &Pilotabfrage,
    konto: &str,
    storno: Option<&StornoKennung>,
) -> Result<Statusbeleg, &'static str> {
    let (offen, erledigt) = orderlisten(client)?;
    status(abfrage, konto, &offen, &erledigt, storno)
}

fn abrufzeit(abfrage: &Pilotabfrage) -> Result<Zeitpunkt, &'static str> {
    let jetzt = crate::jetzt().ok_or(ZEITFENSTER)?;
    if jetzt.frankfurt_tag() != abfrage.versuch.frankfurt_tag() || jetzt < abfrage.versuch {
        return Err(ZEITFENSTER);
    }
    Ok(jetzt)
}

fn gateway_status(
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
) -> Result<OrderStatusKind, &'static str> {
    let jetzt = abrufzeit(abfrage)?;
    let client = super::verbinde(papier, false)?;
    let hinweise = client
        .notice_stream()
        .map_err(|_| super::GATEWAY_NICHT_BEREIT)?;
    super::konten_pruefen(&client, papier, false)?;
    let verbunden = client.connection_time().ok_or(ZEITFENSTER)?;
    let versatz = i64::from(verbunden.offset().whole_seconds());
    let beginn = gateway_uhr(&client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, beginn, jetzt, versatz)?;
    let (offen, erledigt) = orderlisten(&client)?;
    super::konten_pruefen(&client, papier, false)?;
    let ende = gateway_uhr(&client).map_err(Fehler::text)?;
    zeit_pruefen(
        abfrage.versuch,
        ende,
        crate::jetzt().ok_or(ZEITFENSTER)?,
        versatz,
    )?;
    if ende < beginn
        || !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code))
    {
        return Err(SITZUNG);
    }
    Ok(status(abfrage, papier.konto(), &offen, &erledigt, None)?.zustand)
}

pub fn lesen(wurzel: &Path) -> ExitCode {
    let ergebnis = (|| {
        let papier = super::papierbereich(wurzel)?;
        let pfad = super::abgleich::ordner(wurzel, papier.konto()).join("journal.txt");
        let beleg = Abgleichsauftrag::lesen(&pfad, papier.konto())?;
        let status = gateway_status(&papier, &beleg.abfrage)?;
        if super::papierbereich(wurzel)? != papier
            || Abgleichsauftrag::lesen(&pfad, papier.konto())? != beleg
        {
            return Err(GEAENDERT);
        }
        Ok((beleg.abfrage.nr, status))
    })();
    match ergebnis {
        Ok((nr, status)) => {
            println!(
                "[IBKR-Papier] Probe {nr} · Gateway-Orderstatus {} (lesender Abruf).",
                status.as_str()
            );
            ExitCode::SUCCESS
        }
        Err(grund) => {
            eprintln!("[IBKR-Papier] Probe-Stand: {grund}");
            super::fehlerausgang(grund)
        }
    }
}

fn abgleichszustand(
    status: &OrderStatusKind,
    eigener_storno: bool,
) -> Result<KontoStatus, &'static str> {
    match status {
        OrderStatusKind::Submitted | OrderStatusKind::PreSubmitted => Ok(KontoStatus::Offen),
        OrderStatusKind::Filled => Ok(KontoStatus::Gefuellt),
        OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled if eigener_storno => {
            Ok(KontoStatus::Storniert)
        }
        OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled => {
            Err("Storno der Papierprobe ist noch nicht belegt.")
        }
        _ => Err("Der Orderstatus ist für den Wiederanlauf noch nicht eindeutig."),
    }
}

fn storno_abschluss(status: &OrderStatusKind) -> Result<KontoStatus, &'static str> {
    match status {
        OrderStatusKind::Cancelled => Ok(KontoStatus::Storniert),
        OrderStatusKind::Filled => Ok(KontoStatus::Gefuellt),
        _ => Err("Das Gateway belegt keinen terminalen Abschluss der Papierprobe."),
    }
}

fn kontobeleg(
    auszug: Auszug,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    broker_id: i64,
    zustand: KontoStatus,
) -> Result<Kontoauszug, &'static str> {
    if auszug
        .positionen
        .keys()
        .any(|id| u64::try_from(*id).ok() != Some(abfrage.kontrakt))
    {
        return Err(WIDERSPRUCH);
    }
    let offene = match (zustand, auszug.orders.as_slice()) {
        (
            KontoStatus::Offen,
            [
                OffeneOrder {
                    dauerhafte_id,
                    referenz,
                    kontrakt,
                    richtung: "Kauf",
                    stueck,
                },
            ],
        ) if *dauerhafte_id == broker_id
            && referenz == &abfrage.referenz
            && u64::try_from(*kontrakt).ok() == Some(abfrage.kontrakt)
            && *stueck == abfrage.stueck =>
        {
            BTreeSet::from([abfrage.nr])
        }
        (KontoStatus::Gefuellt | KontoStatus::Storniert, []) => BTreeSet::new(),
        _ => return Err(WIDERSPRUCH),
    };
    Ok(Kontoauszug {
        bargeld: auszug.salden.gesamt,
        bestand: auszug
            .positionen
            .into_values()
            .map(|menge| (isin.clone(), menge))
            .collect(),
        offene,
        ..Kontoauszug::default()
    })
}

pub fn exakt_papierkonto(client: &Client, papier: &Bereich<Papier>) -> Result<(), &'static str> {
    // Ein fremder Gateway-Abruf darf beim Wiederanlauf keine Änderungen im Echtgeldbereich auslösen.
    if matches!(super::konten_lesen(client, false)?.as_slice(), [konto] if konto == papier.konto())
    {
        Ok(())
    } else {
        Err(super::KONTO_NICHT_PASSEND)
    }
}

fn ergaenze_laufende_meldungen(
    updates: &Subscription<OrderUpdate>,
    antwort: &mut Vec<Executions>,
    status: &Statusbeleg,
    storno: Option<&StornoKennung>,
) -> Result<(), &'static str> {
    // Nach dem Endsignal kann der Stream weitere Gebühren oder Ausführungen
    // liefern. Auch sie müssen zum Auftrag und zum gelesenen Kontostand passen.
    let beginn = Instant::now();
    while let Some(meldung) = updates.try_next() {
        if beginn.elapsed() >= super::FRIST {
            return Err(SITZUNG);
        }
        match meldung.map_err(|_| SITZUNG)? {
            SubscriptionItem::Data(OrderUpdate::CommissionReport(gebuehr)) => {
                antwort.push(Executions::CommissionReport(gebuehr));
            }
            SubscriptionItem::Data(OrderUpdate::ExecutionData(ausfuehrung)) => {
                antwort.push(Executions::ExecutionData(ausfuehrung));
            }
            SubscriptionItem::Data(OrderUpdate::OrderStatus(meldung))
                if statuswiderspruch(&meldung, status.broker_id, &status.zustand, storno) =>
            {
                return Err(ORDER_GEAENDERT);
            }
            _ => {}
        }
    }
    Ok(())
}

fn pruefe_storno(
    abfrage: &Pilotabfrage,
    konto: &str,
    kennung: &StornoKennung,
) -> Result<(), &'static str> {
    if !matches!(abfrage.nr, 1 | 2)
        || abfrage.broker_id != Some(kennung.broker_id)
        || abfrage.referenz != kennung.referenz
        || konto != kennung.konto
        || kennung.broker_id == 0
        || kennung.api_order_id <= 0
        || kennung.client_id <= 0
    {
        return Err(WIDERSPRUCH);
    }
    Ok(())
}

fn pruefe_storno_ausfuehrungen(
    antwort: &[Executions],
    kennung: &StornoKennung,
) -> Result<(), &'static str> {
    for zeile in antwort {
        let Executions::ExecutionData(daten) = zeile else {
            continue;
        };
        let ausfuehrung = &daten.execution;
        let referenz_passt = ausfuehrung.order_reference == kennung.referenz;
        let perm_id_passt = u64::try_from(ausfuehrung.perm_id) == Ok(kennung.broker_id);
        let api_id_passt = ausfuehrung.order_id == kennung.api_order_id;
        let client_passt = ausfuehrung.client_id == kennung.client_id;
        if (referenz_passt || perm_id_passt || api_id_passt && client_passt)
            && !(referenz_passt
                && perm_id_passt
                && api_id_passt
                && client_passt
                && ausfuehrung.account_number == kennung.konto)
        {
            return Err(WIDERSPRUCH);
        }
    }
    Ok(())
}

fn pruefe_storno_bestand(
    ausfuehrungen: &[Ausfuehrungsnachweis],
    zustand: KontoStatus,
    sollmenge: u64,
    bestand: u64,
) -> Result<(), &'static str> {
    let ausgefuehrt = ausfuehrungen
        .iter()
        .try_fold(0_u64, |summe, beleg| summe.checked_add(beleg.stueck))
        .ok_or(WIDERSPRUCH)?;
    if (zustand == KontoStatus::Gefuellt && ausgefuehrt != sollmenge)
        || (zustand == KontoStatus::Storniert && ausgefuehrt >= sollmenge)
        || bestand != ausgefuehrt
    {
        return Err(WIDERSPRUCH);
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Lesebeleg<'a> {
    Sitzung {
        api_order_id: Option<i32>,
        eigener_storno: bool,
    },
    Wiederanlauf(&'a StornoKennung),
}

fn gateway_beleg(
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    storno: Option<&StornoKennung>,
    client_id: i32,
) -> Result<Brokerorder, &'static str> {
    abrufzeit(abfrage)?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", papier.port()))
        .client_id(client_id)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|e| {
            if super::port_verweigert(&e) {
                super::PORT_VERWEIGERT
            } else {
                super::GATEWAY_NICHT_BEREIT
            }
        })?;
    lies_auftrag_im_wiederanlauf(&client, &hinweise, papier, abfrage, isin, storno)
}

/// Vollständige lesende Ordersicht aus der laufenden, nicht neu verbundenen Sitzung.
/// Die Stornokennung darf nur ein eigener, bereits in dieser Sitzung belegter Storno freigeben.
/// Der Wiederanlauf für einen belegten Stornoversuch verwendet den getrennten Lesepfad.
pub fn lies_auftrag(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    api_order_id: Option<i32>,
    eigener_storno: bool,
) -> Result<Brokerorder, &'static str> {
    lies_auftragsbeleg(
        client,
        hinweise,
        papier,
        abfrage,
        isin,
        Lesebeleg::Sitzung {
            api_order_id,
            eigener_storno,
        },
    )
}

/// Liest die vollständige Ordersicht des belegten Papier-Versandversuchs.
/// Für einen im Journal belegten eigenen Stornoversuch verlangt der Wiederanlauf
/// die passende terminale Order und prüft jede Ausführung gegen die fünf Kennungen.
/// Der Abruf liefert ausschließlich Brokerbelege für den späteren Journalabgleich.
pub fn lies_auftrag_im_wiederanlauf(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    storno: Option<&StornoKennung>,
) -> Result<Brokerorder, &'static str> {
    if let Some(kennung) = storno {
        lies_auftragsbeleg(
            client,
            hinweise,
            papier,
            abfrage,
            isin,
            Lesebeleg::Wiederanlauf(kennung),
        )
    } else {
        lies_auftrag(client, hinweise, papier, abfrage, isin, None, false)
    }
}

fn lies_auftragsbeleg(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    beleg: Lesebeleg<'_>,
) -> Result<Brokerorder, &'static str> {
    let jetzt = abrufzeit(abfrage)?;
    let konto = papier.konto();
    let storno = match beleg {
        Lesebeleg::Sitzung {
            api_order_id,
            eigener_storno,
        } => {
            if api_order_id.is_some_and(|id| id <= 0)
                || (eigener_storno && (api_order_id.is_none() || abfrage.broker_id.is_none()))
            {
                return Err(WIDERSPRUCH);
            }
            None
        }
        Lesebeleg::Wiederanlauf(kennung) => {
            pruefe_storno(abfrage, konto, kennung)?;
            Some(kennung)
        }
    };
    exakt_papierkonto(client, papier)?;
    let verbunden = client.connection_time().ok_or(ZEITFENSTER)?;
    let versatz = i64::from(verbunden.offset().whole_seconds());
    let beginn = gateway_uhr(client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, beginn, jetzt, versatz)?;
    let vorher = status_lesen(client, abfrage, konto, storno)?;
    let zustand = match beleg {
        Lesebeleg::Sitzung {
            api_order_id,
            eigener_storno,
        } => {
            let zustand = abgleichszustand(&vorher.zustand, eigener_storno)?;
            // Abgeschlossene Orderdaten enthalten keine verlässliche API-Order-ID.
            // Die Sendesitzung belegt sie über ihr auf die Order gebundenes Abo.
            if (zustand == KontoStatus::Offen
                && (vorher.client_id != client.client_id()
                    || api_order_id.is_some_and(|id| id != vorher.api_order_id)))
                || (api_order_id.is_some()
                    && vorher.client_id > 0
                    && vorher.client_id != client.client_id())
            {
                return Err("Für die offene Order fehlt der zugehörige API-Client.");
            }
            zustand
        }
        Lesebeleg::Wiederanlauf(_) => storno_abschluss(&vorher.zustand)?,
    };
    let updates = client.order_update_stream().map_err(|_| SITZUNG)?;
    let mut antwort = client
        .executions(ExecutionFilter {
            account_code: konto.to_owned(),
            ..ExecutionFilter::default()
        })
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Ausführungen wurden nicht vollständig gelesen.")?;
    let (auszug, _) = super::auszug_nach_kontopruefung(client, papier, false, false)?;
    let nachher = status_lesen(client, abfrage, konto, storno)?;
    exakt_papierkonto(client, papier)?;
    let ende = gateway_uhr(client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, ende, abrufzeit(abfrage)?, versatz)?;
    ergaenze_laufende_meldungen(&updates, &mut antwort, &nachher, storno)?;
    if ende < beginn
        || !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code))
    {
        return Err(SITZUNG);
    }
    if vorher != nachher {
        return Err(ORDER_GEAENDERT);
    }
    let auszug = kontobeleg(auszug, abfrage, isin, vorher.broker_id, zustand)?;
    if let Some(kennung) = storno {
        pruefe_storno_ausfuehrungen(&antwort, kennung)?;
    }
    let ausfuehrungen =
        pilotbelege::ausfuehrungen(antwort, abfrage, konto, vorher.broker_id, ende, versatz)?;
    if storno.is_some() {
        pruefe_storno_bestand(
            &ausfuehrungen,
            zustand,
            abfrage.stueck,
            auszug.bestand.get(isin).copied().unwrap_or_default(),
        )?;
    }
    Ok(Brokerorder {
        konto: konto.to_owned(),
        kontrakt: abfrage.kontrakt,
        referenz: abfrage.referenz.clone(),
        broker_id: u64::try_from(vorher.broker_id).map_err(|_| WIDERSPRUCH)?,
        angelegt: None,
        richtung: Richtung::Kauf,
        stueck: abfrage.stueck,
        limit: abfrage.limit,
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand,
        korrektur: false,
        ausfuehrungen,
        auszug,
    })
}

fn pilotfehler(fehler: &Pilotfehler) -> &'static str {
    match fehler {
        Pilotfehler::Vorpruefung(grund) => grund,
        Pilotfehler::Bereich(_) => GEAENDERT,
        Pilotfehler::Halt(Haltgrund::GebuehrAusstehend) => "Gebühr ausstehend",
        Pilotfehler::Halt(Haltgrund::Korrektur) => "Eine Ausführung wurde korrigiert.",
        Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt) => {
            "Die Stornoprobe wurde ausgeführt. Die Füllprobe bleibt gesperrt."
        }
        Pilotfehler::Halt(Haltgrund::FuellprobeTeilfuellung) => {
            "Die Füllprobe wurde teilweise ausgeführt. Der Halt ist zur Klärung aktiv."
        }
        Pilotfehler::Halt(Haltgrund::FuellprobeStornoUnbestaetigt) => {
            "Der Storno der Füllprobe wurde nicht bestätigt. Prüfe die möglicherweise offene Order im Client Portal."
        }
        Pilotfehler::Halt(_) => WIDERSPRUCH,
        Pilotfehler::Journal(_) | Pilotfehler::Bereichshalt(_) => {
            "Der Abgleich konnte im Papierjournal nicht gespeichert werden."
        }
    }
}

/// Nur nach einem bereits fehlgeschlagenen vollständigen Papierabgleich aufrufen.
/// Der eigene Kontolock verhindert eine konkurrierende Sendesitzung.
pub(super) fn fehlende_kennung_abgleichen(
    wurzel: &Path,
    papier: &Bereich<Papier>,
) -> Result<(), &'static str> {
    if super::papierbereich(wurzel)? != *papier {
        return Err(GEAENDERT);
    }
    {
        let mut pilot =
            Papierpilot::oeffnen(wurzel, papier.konto()).map_err(|e| pilotfehler(&e))?;
        let a = Abgleichsauftrag::aus_stand(pilot.stand(), papier.konto())?.abfrage;
        if a.versuch.frankfurt_tag().ok_or(ZEITFENSTER)?
            < crate::jetzt()
                .and_then(Zeitpunkt::frankfurt_tag)
                .ok_or(ZEITFENSTER)?
        {
            return weg_v::abgleichen(&mut pilot, papier, &a);
        }
    }
    fehlende_kennung_mit_abruf(wurzel, papier, |papier, abfrage, isin, storno| {
        gateway_beleg(
            papier,
            abfrage,
            isin,
            storno,
            depot_kern::ibkr_papier::AUFTRAGS_CLIENT_ID,
        )
    })
}

pub(super) fn fehlende_kennung_mit_abruf(
    wurzel: &Path,
    papier: &Bereich<Papier>,
    abruf: impl FnOnce(
        &Bereich<Papier>,
        &Pilotabfrage,
        &Isin,
        Option<&StornoKennung>,
    ) -> Result<Brokerorder, &'static str>,
) -> Result<(), &'static str> {
    if super::papierbereich(wurzel)? != *papier {
        return Err(GEAENDERT);
    }
    let konto = papier.konto();
    let mut pilot = Papierpilot::oeffnen(wurzel, konto).map_err(|e| pilotfehler(&e))?;
    let beleg = Abgleichsauftrag::aus_stand(pilot.stand(), konto)?;
    if beleg.abfrage.broker_id.is_some() {
        return Err(GEAENDERT);
    }
    let order = abruf(papier, &beleg.abfrage, &beleg.isin, beleg.storno.as_ref())?;
    if super::papierbereich(wurzel)? != *papier {
        return Err(GEAENDERT);
    }
    // Nur vollständige, frisch gelesene Brokerbelege übernehmen; keine Order senden
    // und keinen Halt aufheben. Der reguläre Kontoabgleich muss erneut gelingen.
    match &beleg.storno {
        Some(kennung) => pilot.bestaetige_storno_wiederanlauf(papier, order, kennung),
        None => pilot.bestaetige_wiederanlauf(papier, order),
    }
    .map_err(|e| pilotfehler(&e))?;
    Ok(())
}

pub fn abgleichen(wurzel: &Path) -> ExitCode {
    let ergebnis = (|| {
        let papier = super::papierbereich(wurzel)?;
        let konto = papier.konto();
        let pfad = super::abgleich::ordner(wurzel, konto).join("journal.txt");
        let beleg = Abgleichsauftrag::lesen(&pfad, konto)?;
        let order = gateway_beleg(
            &papier,
            &beleg.abfrage,
            &beleg.isin,
            beleg.storno.as_ref(),
            super::CLIENT_ID,
        )?;
        if super::papierbereich(wurzel)? != papier
            || Abgleichsauftrag::lesen(&pfad, konto)? != beleg
        {
            return Err(GEAENDERT);
        }
        let mut pilot = Papierpilot::oeffnen(wurzel, konto).map_err(|e| pilotfehler(&e))?;
        if Abgleichsauftrag::aus_stand(pilot.stand(), konto)? != beleg {
            return Err(GEAENDERT);
        }
        let zustand = match &beleg.storno {
            Some(kennung) => pilot.bestaetige_storno_wiederanlauf(&papier, order, kennung),
            None => pilot.bestaetige_wiederanlauf(&papier, order),
        }
        .map_err(|e| pilotfehler(&e))?;
        Ok((zustand, pilot.stand().ibkr_praxisproben(konto).1))
    })();
    match ergebnis {
        Ok((zustand, praxis)) => {
            let text = match (zustand, praxis) {
                (_, Praxisprobe::FuellungStornoLesendBelegt) => {
                    "Storno ohne Sitzungsbestätigung, später lesend als storniert belegt. Der Halt ist aktiv"
                }
                (_, Praxisprobe::FuellungVollstaendigLesendBelegt) => {
                    "Vollfüllung später lesend belegt. Der Halt ist aktiv"
                }
                (AuftragsZustand::Gefuellt, _) => "vollständig ausgeführt",
                (AuftragsZustand::Teilgefuellt, _) => "teilweise ausgeführt und noch offen",
                (AuftragsZustand::Storniert, _) => "Restorder lesend als storniert belegt",
                _ => "angenommen und noch offen",
            };
            println!("[IBKR-Papier] Probe abgeglichen · {text}.");
            ExitCode::SUCCESS
        }
        Err(grund) => {
            eprintln!("[IBKR-Papier] Probe-Abgleich: {grund}");
            super::fehlerausgang(grund)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Cent;
    use ibapi::contracts::{Contract, Currency};
    use ibapi::orders::{Execution, ExecutionData, Order, OrderData, OrderState};

    const KONTO: &str = "DU12345";
    const REFERENZ: &str = "c1-c5f9fe0c6b8c5a5a483b3bde";

    fn abfrage() -> Result<Pilotabfrage, &'static str> {
        Ok(Pilotabfrage {
            nr: 1,
            referenz: REFERENZ.into(),
            versuch: Zeitpunkt::lies("2026-12-07T10:00:00Z").ok_or("Versandzeit fehlt.")?,
            broker_id: Some(12_345),
            kontrakt: 5_678,
            stueck: 2,
            limit: Cent(12_500),
        })
    }

    fn order(konto: &str, referenz: &str, status: OrderStatusKind) -> OrderData {
        OrderData {
            contract: Contract {
                contract_id: 5_678,
                currency: Currency("EUR".into()),
                ..Contract::default()
            },
            order: Order {
                account: konto.into(),
                order_ref: referenz.into(),
                perm_id: 12_345,
                total_quantity: 2.0,
                order_type: "LMT".into(),
                limit_price: Some(125.0),
                ..Order::default()
            },
            order_state: OrderState {
                status,
                ..OrderState::default()
            },
            ..OrderData::default()
        }
    }

    #[test]
    fn belegter_status_kann_offen_oder_abgeschlossen_sein() -> Result<(), &'static str> {
        let mut abfrage = abfrage()?;
        let meldung = |status| Orders::OrderData(order(KONTO, REFERENZ, status));
        let offen = [meldung(OrderStatusKind::PendingCancel)];
        assert_eq!(
            status(&abfrage, KONTO, &offen, &[], None)?.zustand,
            OrderStatusKind::PendingCancel
        );
        abfrage.broker_id = None;
        let abgeschlossen = [meldung(OrderStatusKind::Cancelled)];
        assert_eq!(
            status(&abfrage, KONTO, &[], &abgeschlossen, None)?.zustand,
            OrderStatusKind::Cancelled
        );
        assert!(status(&abfrage, KONTO, &offen, &abgeschlossen, None).is_err());
        assert!(status(&abfrage, KONTO, &[], &[], None).is_err());
        assert!(status(&abfrage, KONTO, &abgeschlossen, &[], None).is_err());
        Ok(())
    }

    #[test]
    fn keine_papierprobe_aus_simulation_oder_entwurf() -> Result<(), &'static str> {
        let a = abfrage()?;
        for (transmit, what_if) in [(true, true), (false, false)] {
            let mut o = order(KONTO, REFERENZ, OrderStatusKind::Cancelled);
            o.order.transmit = transmit;
            o.order.what_if = what_if;
            assert!(status(&a, KONTO, &[], &[Orders::OrderData(o)], None).is_err());
        }
        Ok(())
    }

    #[test]
    fn fremde_identitaet_orderdaten_und_statuswiderspruch_werden_abgelehnt()
    -> Result<(), &'static str> {
        let abfrage = abfrage()?;
        let passend = || order(KONTO, REFERENZ, OrderStatusKind::Submitted);
        let mut anderer_kontrakt = passend();
        anderer_kontrakt.contract.contract_id = 1;
        let mut andere_id = passend();
        andere_id.order.perm_id = 1;
        let mut anderes_limit = passend();
        anderes_limit.order.limit_price = Some(125.01);
        let abgelehnt = |eintrag| {
            assert!(status(&abfrage, KONTO, &[Orders::OrderData(eintrag)], &[], None).is_err());
        };
        abgelehnt(order("DU54321", REFERENZ, OrderStatusKind::Submitted));
        abgelehnt(order(KONTO, "c1-fremd", OrderStatusKind::Submitted));
        abgelehnt(order(
            KONTO,
            REFERENZ,
            OrderStatusKind::Unknown("VielText".into()),
        ));
        abgelehnt(anderer_kontrakt);
        abgelehnt(andere_id);
        abgelehnt(anderes_limit);
        let widerspruch = [
            Orders::OrderData(passend()),
            Orders::OrderStatus(OrderStatus {
                perm_id: 12_345,
                status: OrderStatusKind::Filled,
                ..OrderStatus::default()
            }),
        ];
        assert!(status(&abfrage, KONTO, &widerspruch, &[], None).is_err());
        Ok(())
    }

    fn fuellstorno() -> StornoKennung {
        StornoKennung {
            konto: KONTO.into(),
            referenz: REFERENZ.into(),
            broker_id: 12_345,
            api_order_id: 17,
            client_id: 357,
        }
    }

    #[test]
    fn spaeter_storno_braucht_persistierte_und_terminal_passende_orderidentitaet()
    -> Result<(), &'static str> {
        let kennung = fuellstorno();
        let mut abfrage = abfrage()?;
        abfrage.nr = 3;
        assert_eq!(pruefe_storno(&abfrage, KONTO, &kennung), Err(WIDERSPRUCH));
        for nr in [1, 2] {
            abfrage.nr = nr;
            pruefe_storno(&abfrage, KONTO, &kennung)?;
        }
        abfrage.nr = 1;
        let pruefe = |order| {
            status(
                &abfrage,
                KONTO,
                &[],
                &[Orders::OrderData(order)],
                Some(&kennung),
            )
        };
        let mut erledigt = order(KONTO, REFERENZ, OrderStatusKind::Cancelled);
        // Die äußere API-ID fehlt bei CompletedOrder; eine gelieferte innere ID
        // und ein gelieferter Client müssen zur Journal-Kennung passen.
        erledigt.order_id = -1;
        assert_eq!(
            storno_abschluss(&pruefe(erledigt.clone())?.zustand),
            Ok(KontoStatus::Storniert)
        );
        erledigt.order.client_id = kennung.client_id;
        erledigt.order.order_id = kennung.api_order_id;
        assert!(pruefe(erledigt.clone()).is_ok());
        erledigt.order.order_id += 1;
        assert_eq!(pruefe(erledigt.clone()), Err(WIDERSPRUCH));
        erledigt.order.order_id = kennung.api_order_id;
        erledigt.order.client_id += 1;
        assert_eq!(pruefe(erledigt), Err(WIDERSPRUCH));
        assert!(storno_abschluss(&OrderStatusKind::ApiCancelled).is_err());
        assert!(storno_abschluss(&OrderStatusKind::Submitted).is_err());
        assert_eq!(
            storno_abschluss(&OrderStatusKind::Filled),
            Ok(KontoStatus::Gefuellt)
        );
        assert_eq!(
            pruefe_storno_bestand(&[], KontoStatus::Storniert, 2, 0),
            Ok(())
        );
        assert_eq!(
            pruefe_storno_bestand(&[], KontoStatus::Storniert, 2, 1),
            Err(WIDERSPRUCH)
        );
        assert_eq!(
            pruefe_storno_bestand(&[], KontoStatus::Gefuellt, 2, 0),
            Err(WIDERSPRUCH)
        );
        Ok(())
    }

    #[test]
    fn spaeter_fuellstorno_prueft_alle_fuenf_orderkennungen_jeder_ausfuehrung() {
        let kennung = fuellstorno();
        let ausfuehrung = Execution {
            account_number: KONTO.into(),
            order_reference: REFERENZ.into(),
            perm_id: 12_345,
            order_id: kennung.api_order_id,
            client_id: kennung.client_id,
            ..Execution::default()
        };
        let pruefe = |execution| {
            pruefe_storno_ausfuehrungen(
                &[Executions::ExecutionData(ExecutionData {
                    execution,
                    ..ExecutionData::default()
                })],
                &kennung,
            )
        };
        assert!(pruefe(ausfuehrung.clone()).is_ok());
        for falsch in [
            Execution {
                account_number: "DU54321".into(),
                ..ausfuehrung.clone()
            },
            Execution {
                order_reference: "fremd".into(),
                ..ausfuehrung.clone()
            },
            Execution {
                perm_id: 12_346,
                ..ausfuehrung.clone()
            },
            Execution {
                order_id: 0,
                ..ausfuehrung.clone()
            },
            Execution {
                client_id: 0,
                ..ausfuehrung.clone()
            },
        ] {
            assert_eq!(pruefe(falsch), Err(WIDERSPRUCH));
        }
        let gleiche_api_id_fremde_order = Execution {
            order_reference: "fremd".into(),
            perm_id: 12_346,
            ..ausfuehrung
        };
        assert_eq!(
            pruefe(gleiche_api_id_fremde_order.clone()),
            Err(WIDERSPRUCH)
        );
        assert!(
            pruefe(Execution {
                client_id: 11,
                ..gleiche_api_id_fremde_order
            })
            .is_ok()
        );
    }

    #[test]
    fn versand_muss_in_aktuellem_tag_beider_uhren_liegen() -> Result<(), &'static str> {
        let versuch = abfrage()?.versuch;
        let endzeit = Zeitpunkt::lies("2026-12-07T23:00:00Z").ok_or("Abruftag fehlt.")?;
        assert!(zeit_pruefen(versuch, versuch, versuch, 3_600).is_ok());
        assert!(zeit_pruefen(versuch, endzeit, endzeit, 3_600).is_err());
        let frueh = Zeitpunkt::lies("2026-12-06T23:00:00Z").ok_or("Abruftag fehlt.")?;
        assert!(zeit_pruefen(frueh, frueh, frueh, 0).is_err());
        assert!(zeit_pruefen(versuch, versuch, frueh, 3_600).is_err());
        let andere_zone = Zeitpunkt::lies("2026-12-07T04:30:00Z").ok_or("Abruftag fehlt.")?;
        assert!(zeit_pruefen(andere_zone, versuch, versuch, -18_000).is_err());
        Ok(())
    }

    #[test]
    fn unbelegter_storno_bleibt_eine_diagnose() {
        assert_eq!(
            abgleichszustand(&OrderStatusKind::Cancelled, false),
            Err("Storno der Papierprobe ist noch nicht belegt.")
        );
        assert!(abgleichszustand(&OrderStatusKind::ApiCancelled, false).is_err());
        assert!(abgleichszustand(&OrderStatusKind::Inactive, false).is_err());
        assert!(abgleichszustand(&OrderStatusKind::PendingCancel, true).is_err());
        assert_eq!(
            abgleichszustand(&OrderStatusKind::Submitted, false),
            Ok(KontoStatus::Offen)
        );
        assert_eq!(
            abgleichszustand(&OrderStatusKind::Filled, false),
            Ok(KontoStatus::Gefuellt)
        );
        assert_eq!(
            abgleichszustand(&OrderStatusKind::Cancelled, true),
            Ok(KontoStatus::Storniert)
        );
    }

    #[test]
    fn kontobeleg_darf_nur_bestand_und_order_der_probe_enthalten() -> Result<(), &'static str> {
        let abfrage = abfrage()?;
        let isin = Isin::neu("DE0007164600").map_err(|_| "ISIN ungültig.")?;
        let auszug = |kontrakt, zweite_order| Auszug {
            salden: super::super::Salden {
                gesamt: Cent(75_000),
                abgerechnet: None,
                verfuegbar: None,
            },
            positionen: [(kontrakt, 1)].into(),
            orders: (0..zweite_order)
                .map(|_| OffeneOrder {
                    dauerhafte_id: 12_345,
                    referenz: REFERENZ.into(),
                    kontrakt: 5_678,
                    richtung: "Kauf",
                    stueck: 2,
                })
                .collect(),
        };
        let beleg = |auszug, zustand| kontobeleg(auszug, &abfrage, &isin, 12_345, zustand);
        let offen = beleg(auszug(5_678, 1), KontoStatus::Offen)?;
        assert_eq!(offen.bargeld, Cent(75_000));
        assert_eq!(offen.bestand.get(&isin), Some(&1));
        assert_eq!(offen.offene, [abfrage.nr].into());
        assert!(beleg(auszug(1, 1), KontoStatus::Offen).is_err());
        assert!(beleg(auszug(5_678, 2), KontoStatus::Offen).is_err());
        assert!(beleg(auszug(5_678, 0), KontoStatus::Offen).is_err());
        assert!(beleg(auszug(5_678, 1), KontoStatus::Gefuellt).is_err());
        Ok(())
    }
}
