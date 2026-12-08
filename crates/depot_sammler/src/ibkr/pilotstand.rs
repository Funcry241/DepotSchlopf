//! Lesender Gateway-Status und Journalabgleich für den belegten Papier-Probeversuch.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{Brokerorder, Haltgrund, Papierpilot, Pilotabfrage, Pilotfehler};
use depot_journal::{AuftragsZustand, Journal, KontoStatus, Kontoauszug, Stand};
use depot_kern::{Isin, Zeitpunkt};
use depot_regelwerk::Richtung;
use ibapi::Client;
use ibapi::client::blocking::{NoticeStream, Subscription};
use ibapi::orders::{
    Action, ExecutionFilter, Executions, OrderStatusKind, OrderUpdate, Orders, TimeInForce,
};
use ibapi::subscriptions::SubscriptionItem;

use super::ausfuehrungen::{Fehler, gateway_uhr, verbindung_unterbrochen};
use super::{Auszug, OffeneOrder, pilotbelege};

const ZEITFENSTER: &str = "Der Versuch liegt außerhalb des belegbaren Gateway-Handelstags.";
const WIDERSPRUCH: &str = "Gateway und Journal melden widersprüchliche Daten zur Papierprobe.";
const SITZUNG: &str = "Die Gateway-Sitzung blieb beim Abruf nicht durchgehend bestätigt.";
const GEAENDERT: &str = "Die aktuelle Papierprobe hat sich während des Abrufs geändert.";
const ORDER_GEAENDERT: &str = "Die Order hat sich während des Abrufs geändert. Erneut abgleichen.";

fn probe(stand: &Stand, konto: &str) -> Result<(Pilotabfrage, Isin), &'static str> {
    let abfrage = stand
        .pilotabfrage(konto)?
        .ok_or("Im aktuellen Papierjournal ist keine versendete Probe belegt.")?;
    let isin = stand
        .auftrag(abfrage.nr)
        .ok_or("Pilotauftrag fehlt.")?
        .beleg
        .isin
        .clone();
    Ok((abfrage, isin))
}

fn suche(pfad: &Path, konto: &str) -> Result<(Pilotabfrage, Isin), &'static str> {
    Journal::pruefe_lesend(pfad, |stand| probe(stand, konto))
        .map_err(|_| "Das Papierjournal ist nicht lesbar.")?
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
            if !referenz_passt && abfrage.broker_id.is_none_or(|soll| id != Some(soll)) {
                continue;
            }
            if !referenz_passt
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
        |zeile| matches!(zeile, Orders::OrderStatus(s) if s.perm_id == id && s.status != *status),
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

fn orderlisten(client: &Client) -> Result<(Vec<Orders>, Vec<Orders>), &'static str> {
    let offen = client
        .all_open_orders()
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Offene Orders wurden nicht vollständig gelesen.")?;
    let erledigt = client
        .completed_orders(true)
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Abgeschlossene Orders wurden nicht vollständig gelesen.")?;
    Ok((offen, erledigt))
}

fn status_lesen(
    client: &Client,
    abfrage: &Pilotabfrage,
    konto: &str,
) -> Result<Statusbeleg, &'static str> {
    let (offen, erledigt) = orderlisten(client)?;
    status(abfrage, konto, &offen, &erledigt)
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
    Ok(status(abfrage, papier.konto(), &offen, &erledigt)?.zustand)
}

pub fn lesen(wurzel: &Path) -> ExitCode {
    let ergebnis = (|| {
        let papier = super::papierbereich(wurzel)?;
        let pfad = super::abgleich::ordner(wurzel, papier.konto()).join("journal.txt");
        let beleg = suche(&pfad, papier.konto())?;
        let status = gateway_status(&papier, &beleg.0)?;
        if super::papierbereich(wurzel)? != papier || suche(&pfad, papier.konto())? != beleg {
            return Err(GEAENDERT);
        }
        Ok((beleg.0.nr, status))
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
                if meldung.perm_id == status.broker_id && meldung.status != status.zustand =>
            {
                return Err(ORDER_GEAENDERT);
            }
            _ => {}
        }
    }
    Ok(())
}

fn gateway_beleg(
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
) -> Result<Brokerorder, &'static str> {
    abrufzeit(abfrage)?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", papier.port()))
        .client_id(super::CLIENT_ID)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|e| {
            if super::port_verweigert(&e) {
                super::PORT_VERWEIGERT
            } else {
                super::GATEWAY_NICHT_BEREIT
            }
        })?;
    lies_auftrag(&client, &hinweise, papier, abfrage, isin, None, false)
}

/// Vollständige lesende Ordersicht aus der laufenden, nicht neu verbundenen Sitzung.
/// Die Stornokennung darf nur ein eigener, bereits in dieser Sitzung belegter Storno freigeben.
/// Ein späterer Abruf darf einen Storno weiterhin nicht als eigene Bestätigung deuten.
pub fn lies_auftrag(
    client: &Client,
    hinweise: &NoticeStream,
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
    isin: &Isin,
    api_order_id: Option<i32>,
    eigener_storno: bool,
) -> Result<Brokerorder, &'static str> {
    let jetzt = abrufzeit(abfrage)?;
    if api_order_id.is_some_and(|id| id <= 0)
        || (eigener_storno && (api_order_id.is_none() || abfrage.broker_id.is_none()))
    {
        return Err(WIDERSPRUCH);
    }
    exakt_papierkonto(client, papier)?;
    let verbunden = client.connection_time().ok_or(ZEITFENSTER)?;
    let versatz = i64::from(verbunden.offset().whole_seconds());
    let beginn = gateway_uhr(client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, beginn, jetzt, versatz)?;
    let konto = papier.konto();
    let vorher = status_lesen(client, abfrage, konto)?;
    let zustand = abgleichszustand(&vorher.zustand, eigener_storno)?;
    // Abgeschlossene Orderdaten enthalten keine API-Order-ID. Die echte
    // Sendesitzung belegt sie unabhängig über ihr auf die Order gebundenes Abo.
    if (zustand == KontoStatus::Offen
        && (vorher.client_id != client.client_id()
            || api_order_id.is_some_and(|id| id != vorher.api_order_id)))
        || (api_order_id.is_some()
            && vorher.client_id > 0
            && vorher.client_id != client.client_id())
    {
        return Err("Für die offene Order fehlt der zugehörige API-Client.");
    }
    let updates = client.order_update_stream().map_err(|_| SITZUNG)?;
    let mut antwort = client
        .executions(ExecutionFilter {
            account_code: konto.to_owned(),
            ..ExecutionFilter::default()
        })
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Ausführungen wurden nicht vollständig gelesen.")?;
    let (auszug, _) = super::auszug_nach_kontopruefung(client, papier, false, false)?;
    let nachher = status_lesen(client, abfrage, konto)?;
    exakt_papierkonto(client, papier)?;
    let ende = gateway_uhr(client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, ende, abrufzeit(abfrage)?, versatz)?;
    ergaenze_laufende_meldungen(&updates, &mut antwort, &nachher)?;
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
    let ausfuehrungen =
        pilotbelege::ausfuehrungen(antwort, abfrage, konto, vorher.broker_id, ende, versatz)?;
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
        Pilotfehler::Halt(_) => WIDERSPRUCH,
        Pilotfehler::Journal(_) | Pilotfehler::Bereichshalt(_) => {
            "Der Abgleich konnte im Papierjournal nicht gespeichert werden."
        }
    }
}

pub fn abgleichen(wurzel: &Path) -> ExitCode {
    let ergebnis = (|| {
        let papier = super::papierbereich(wurzel)?;
        let konto = papier.konto();
        let pfad = super::abgleich::ordner(wurzel, konto).join("journal.txt");
        let beleg = suche(&pfad, konto)?;
        let order = gateway_beleg(&papier, &beleg.0, &beleg.1)?;
        if super::papierbereich(wurzel)? != papier || suche(&pfad, konto)? != beleg {
            return Err(GEAENDERT);
        }
        let mut pilot = Papierpilot::oeffnen(wurzel, konto).map_err(|e| pilotfehler(&e))?;
        if probe(pilot.stand(), konto)? != beleg {
            return Err(GEAENDERT);
        }
        let zustand = pilot
            .bestaetige_wiederanlauf(&papier, order)
            .map_err(|e| pilotfehler(&e))?;
        Ok(zustand)
    })();
    match ergebnis {
        Ok(zustand) => {
            let text = match zustand {
                AuftragsZustand::Gefuellt => "vollständig ausgeführt",
                AuftragsZustand::Teilgefuellt => "teilweise ausgeführt und noch offen",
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
    use ibapi::orders::{Order, OrderData, OrderState, OrderStatus};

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
            status(&abfrage, KONTO, &offen, &[])?.zustand,
            OrderStatusKind::PendingCancel
        );
        abfrage.broker_id = None;
        let abgeschlossen = [meldung(OrderStatusKind::Cancelled)];
        assert_eq!(
            status(&abfrage, KONTO, &[], &abgeschlossen)?.zustand,
            OrderStatusKind::Cancelled
        );
        assert!(status(&abfrage, KONTO, &offen, &abgeschlossen).is_err());
        assert!(status(&abfrage, KONTO, &[], &[]).is_err());
        assert!(status(&abfrage, KONTO, &abgeschlossen, &[]).is_err());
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
            assert!(status(&abfrage, KONTO, &[Orders::OrderData(eintrag)], &[]).is_err());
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
        assert!(status(&abfrage, KONTO, &widerspruch, &[]).is_err());
        Ok(())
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
