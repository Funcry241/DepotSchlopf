//! Lesender Gateway-Status für den aktuellen, im Papierjournal belegten Probeversuch.

use std::path::Path;
use std::process::ExitCode;

use depot_journal::Journal;
use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::Pilotabfrage;
use depot_kern::Zeitpunkt;
use ibapi::orders::{Action, OrderStatusKind, Orders, TimeInForce};

use super::ausfuehrungen::{Fehler, gateway_uhr, verbindung_unterbrochen};

const ZEITFENSTER: &str = "Der Versuch liegt außerhalb des belegbaren Gateway-Handelstags.";
const WIDERSPRUCH: &str = "Gateway und Journal melden widersprüchliche Daten zur Papierprobe.";

fn suche(pfad: &Path, konto: &str) -> Result<Pilotabfrage, &'static str> {
    Journal::pruefe_lesend(pfad, |stand| stand.pilotabfrage(konto))
        .map_err(|_| "Das Papierjournal ist nicht lesbar.")??
        .ok_or("Im aktuellen Papierjournal ist keine versendete Probe belegt.")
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

fn status(
    abfrage: &Pilotabfrage,
    konto: &str,
    offen: &[Orders],
    erledigt: &[Orders],
) -> Result<OrderStatusKind, &'static str> {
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
                || treffer.replace((order.perm_id, status)).is_some()
            {
                return Err(WIDERSPRUCH);
            }
        }
    }
    let (id, status) =
        treffer.ok_or("Kein eindeutiger Gateway-Status zur Papierprobe erhalten.")?;
    if offen.iter().chain(erledigt).any(
        |zeile| matches!(zeile, Orders::OrderStatus(s) if s.perm_id == id && s.status != *status),
    ) {
        return Err(WIDERSPRUCH);
    }
    Ok(status.clone())
}

fn gateway_status(
    papier: &Bereich<Papier>,
    abfrage: &Pilotabfrage,
) -> Result<OrderStatusKind, &'static str> {
    let jetzt = crate::jetzt().ok_or(ZEITFENSTER)?;
    if jetzt.frankfurt_tag() != abfrage.versuch.frankfurt_tag() || jetzt < abfrage.versuch {
        return Err(ZEITFENSTER);
    }
    let client = super::verbinde(papier, false)?;
    let hinweise = client
        .notice_stream()
        .map_err(|_| super::GATEWAY_NICHT_BEREIT)?;
    super::konten_pruefen(&client, papier, false)?;
    let verbunden = client.connection_time().ok_or(ZEITFENSTER)?;
    let versatz = i64::from(verbunden.offset().whole_seconds());
    let beginn = gateway_uhr(&client).map_err(Fehler::text)?;
    zeit_pruefen(abfrage.versuch, beginn, jetzt, versatz)?;
    let offen = client
        .all_open_orders()
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Offene Orders wurden nicht vollständig gelesen.")?;
    let erledigt = client
        .completed_orders(true)
        .and_then(|sub| sub.collect_to_end_within(super::FRIST))
        .map_err(|_| "Abgeschlossene Orders wurden nicht vollständig gelesen.")?;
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
        return Err("Die Gateway-Sitzung blieb beim Abruf nicht durchgehend bestätigt.");
    }
    status(abfrage, papier.konto(), &offen, &erledigt)
}

pub(crate) fn lesen(wurzel: &Path) -> ExitCode {
    let ergebnis = (|| {
        let papier = super::papierbereich(wurzel)?;
        let pfad = super::abgleich::ordner(wurzel, papier.konto()).join("journal.txt");
        let abfrage = suche(&pfad, papier.konto())?;
        let status = gateway_status(&papier, &abfrage)?;
        if super::papierbereich(wurzel)? != papier || suche(&pfad, papier.konto())? != abfrage {
            return Err("Die aktuelle Papierprobe hat sich während des Abrufs geändert.");
        }
        Ok((abfrage.nr, status))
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
            status(&abfrage, KONTO, &offen, &[])?,
            OrderStatusKind::PendingCancel
        );
        abfrage.broker_id = None;
        let abgeschlossen = [meldung(OrderStatusKind::Cancelled)];
        assert_eq!(
            status(&abfrage, KONTO, &[], &abgeschlossen)?,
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
}
