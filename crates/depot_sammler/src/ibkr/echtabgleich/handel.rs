//! Ausschließlich lesende Abfragen in der gebundenen Sitzung der Auftragsstelle.
use super::{Auszug, DATEN, FRIST, Fuellung, SITZUNG, auszug, belege, gateway_uhr, vergleiche};
use crate::ibkr::{identitaet, kursprobe, pilotstand};
use depot_journal::{
    AuftragsBeleg, KontoStatus, Kontoauszug, Stand,
    bereich::{Bereich, Echt, Papier},
    echtversand::Versandabsicht,
    ibkr_auftrag::Brokerorder,
};
use depot_kern::{Cent, Isin, Zeitpunkt, messlatte::ibkr::LANGFRIST};
use ibapi::{
    Client,
    contracts::ContractDetails,
    orders::{ExecutionFilter, OrderData, OrderStatusKind, Orders},
};
use std::path::Path;

fn isin() -> Result<Isin, &'static str> {
    Isin::neu(LANGFRIST.etf_isin).map_err(|_| DATEN)
}

/// Der bestätigte conId aus den Papierproben wird im Echt-Gateway neu aufgelöst.
pub fn eunl_kontrakt(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
) -> Result<ContractDetails, &'static str> {
    identitaet::pruefe_cash_in_sitzung(client, daten, b).map_err(|_| SITZUNG)?;
    let papier = Bereich::<Papier>::laden(daten).map_err(|_| DATEN)?;
    kursprobe::pruefe_kontrakt(client, &papier, &isin()?)
}

fn lese(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
) -> Result<(Auszug, Vec<Fuellung>, Zeitpunkt), &'static str> {
    identitaet::pruefe_cash_in_sitzung(client, daten, b).map_err(|_| SITZUNG)?;
    let zeit = gateway_uhr(client).map_err(|_| SITZUNG)?;
    let vorher = auszug(client, b.konto())?;
    let antwort = client
        .executions(ExecutionFilter {
            account_code: b.konto().into(),
            ..ExecutionFilter::default()
        })
        .and_then(|sub| sub.collect_to_end_within(FRIST))
        .map_err(|_| DATEN)?;
    let nachher = auszug(client, b.konto())?;
    let ende = gateway_uhr(client).map_err(|_| SITZUNG)?;
    if vorher != nachher
        || ende < zeit
        || zeit.frankfurt_tag() != ende.frankfurt_tag()
        || ende.frankfurt_tag() != crate::jetzt().and_then(Zeitpunkt::frankfurt_tag)
        || !client.is_connected()
    {
        return Err(SITZUNG);
    }
    let versatz = i64::from(
        client
            .connection_time()
            .ok_or(SITZUNG)?
            .offset()
            .whole_seconds(),
    );
    let fuellungen = belege(b.konto(), antwort, versatz, ende)?;
    Ok((nachher, fuellungen, ende))
}

fn kontostand(ist: &Auszug, id: i32, reserve: Cent) -> Result<Kontoauszug, &'static str> {
    if id <= 0 || reserve < Cent::NULL || ist.positionen.keys().any(|k| *k != id) {
        return Err(DATEN);
    }
    let mut bestand = std::collections::BTreeMap::new();
    if let Some(&n) = ist.positionen.get(&id) {
        bestand.insert(isin()?, n);
    }
    Ok(Kontoauszug {
        bargeld: ist
            .salden
            .gesamt
            .checked_sub(reserve)
            .filter(|c| *c >= Cent::NULL)
            .ok_or(DATEN)?,
        bestand,
        offene: std::collections::BTreeSet::new(),
        fremde_waehrungen: std::collections::BTreeSet::new(),
        abrechnungen: None,
    })
}

pub fn handelssaldo(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
    stand: &Stand,
    id: i32,
) -> Result<(Kontoauszug, Cent), &'static str> {
    let (ist, fuellungen, ende) = lese(client, daten, b)?;
    vergleiche(
        stand,
        b.konto(),
        &ist,
        &fuellungen,
        ende.frankfurt_tag().ok_or(DATEN)?,
    )
    .map_err(|_| DATEN)?;
    let reserve = stand.echte_reserve(b.konto())?.ok_or(DATEN)?;
    let frei = ist
        .salden
        .abgerechnet
        .zip(ist.salden.verfuegbar)
        .and_then(|(a, v)| a.min(v).checked_sub(reserve))
        .ok_or(DATEN)?;
    Ok((kontostand(&ist, id, reserve)?, frei.max(Cent::NULL)))
}

fn treffer(
    offen: &[Orders],
    erledigt: &[Orders],
    referenz: &str,
) -> Result<(OrderData, KontoStatus), &'static str> {
    let mut fund = None;
    for (liste, abgeschlossen) in [(offen, false), (erledigt, true)] {
        for meldung in liste {
            let Orders::OrderData(o) = meldung else {
                continue;
            };
            if o.order.order_ref != referenz {
                continue;
            }
            let status = match (&o.order_state.status, abgeschlossen) {
                (OrderStatusKind::PreSubmitted | OrderStatusKind::Submitted, false) => {
                    KontoStatus::Offen
                }
                (OrderStatusKind::Filled, true) => KontoStatus::Gefuellt,
                (OrderStatusKind::Cancelled | OrderStatusKind::ApiCancelled, true) => {
                    KontoStatus::Storniert
                }
                _ => return Err(DATEN),
            };
            if fund.replace((o.clone(), status)).is_some() {
                return Err(DATEN);
            }
        }
    }
    let (o, status) = fund.ok_or(DATEN)?;
    if o.order.perm_id <= 0
        || offen.iter().chain(erledigt).any(|meldung| match meldung {
            Orders::OrderData(d) => {
                d.order.perm_id == o.order.perm_id && d.order.order_ref != referenz
            }
            Orders::OrderStatus(s) => {
                s.perm_id == o.order.perm_id && s.status != o.order_state.status
            }
        })
    {
        return Err(DATEN);
    }
    Ok((o, status))
}

/// Liefert das ungekürzte Echo zur separaten Feldprüfung und den Kontobeleg.
pub fn orderstand(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
    a: &Versandabsicht,
    auftrag: &AuftragsBeleg,
    stand: &Stand,
) -> Result<(OrderData, Brokerorder), &'static str> {
    if auftrag.isin != isin()? || auftrag.nr != a.nr() {
        return Err(DATEN);
    }
    let (offen, erledigt) = pilotstand::orderlisten(client)?;
    let (echo, zustand) = treffer(&offen, &erledigt, a.referenz())?;
    let id = echo.contract.contract_id;
    let kontrakt = u64::try_from(id).map_err(|_| DATEN)?;
    let broker_id = u64::try_from(echo.order.perm_id).map_err(|_| DATEN)?;
    if echo.order.account != b.konto() || Some(kontrakt) != a.kontrakt() {
        return Err(DATEN);
    }
    let (ist, alle, _) = lese(client, daten, b)?;
    let mut auszug = kontostand(&ist, id, stand.echte_reserve(b.konto())?.ok_or(DATEN)?)?;
    match ist.orders.as_slice() {
        [o] if zustand == KontoStatus::Offen
            && o.dauerhafte_id == echo.order.perm_id
            && o.referenz == a.referenz()
            && o.kontrakt == id
            && o.stueck == auftrag.stueck =>
        {
            auszug.offene.insert(a.nr());
        }
        [] if zustand != KontoStatus::Offen => {}
        _ => return Err(DATEN),
    }
    let mut ausfuehrungen = Vec::new();
    for f in alle {
        if f.broker_id == broker_id || f.referenz == a.referenz() {
            if f.broker_id != broker_id
                || f.referenz != a.referenz()
                || f.kontrakt != kontrakt
                || f.richtung != auftrag.richtung
            {
                return Err(DATEN);
            }
            ausfuehrungen.push(f.beleg);
        } else if !stand.echtfuellung_passt(
            b.konto(),
            &f.referenz,
            f.broker_id,
            f.kontrakt,
            f.richtung,
            &f.beleg,
        ) {
            return Err(DATEN);
        }
    }
    let order = Brokerorder {
        konto: echo.order.account.clone(),
        kontrakt,
        referenz: echo.order.order_ref.clone(),
        broker_id,
        // IBKR gibt die an die lokale Anlagezeit gebundene Referenz zurück.
        // Keine erfundene Brokerzeit aus Abruf, Füllung oder Abschluss.
        angelegt: None,
        richtung: auftrag.richtung,
        stueck: auftrag.stueck,
        limit: auftrag.limit,
        orderart: echo.order.order_type.clone(),
        gueltigkeit: "DAY".into(),
        waehrung: echo.contract.currency.0.clone(),
        zustand,
        korrektur: false,
        ausfuehrungen,
        auszug,
    };
    Ok((echo, order))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::orders::{Order, OrderState};
    fn echo(referenz: &str, status: OrderStatusKind) -> Orders {
        Orders::OrderData(OrderData {
            order: Order {
                order_ref: referenz.into(),
                perm_id: 72,
                ..Order::default()
            },
            order_state: OrderState {
                status,
                ..OrderState::default()
            },
            ..OrderData::default()
        })
    }
    #[test]
    fn nur_ein_eindeutiges_echo_aus_der_passenden_liste() {
        let offen = [echo("a", OrderStatusKind::Submitted)];
        let voll = [echo("a", OrderStatusKind::Filled)];
        assert!(matches!(
            treffer(&offen, &[], "a"),
            Ok((_, KontoStatus::Offen))
        ));
        assert!(matches!(
            treffer(&[], &voll, "a"),
            Ok((_, KontoStatus::Gefuellt))
        ));
        assert!(treffer(&voll, &[], "a").is_err());
        assert!(treffer(&offen, &voll, "a").is_err());
        assert!(treffer(&[], &voll, "b").is_err());
        assert!(treffer(&[echo("b", OrderStatusKind::Submitted)], &voll, "a").is_err());
    }
    #[test]
    fn fremde_position_und_angetastete_reserve_sperren() {
        let mut ist = Auszug {
            salden: crate::ibkr::Salden {
                gesamt: Cent(5000),
                abgerechnet: None,
                verfuegbar: None,
            },
            positionen: std::collections::BTreeMap::from([(123, 2)]),
            orders: vec![],
        };
        assert!(kontostand(&ist, 124, Cent(400)).is_err());
        assert!(kontostand(&ist, 123, Cent(5001)).is_err());
        assert_eq!(
            kontostand(&ist, 123, Cent(400)).ok().map(|a| a.bargeld),
            Some(Cent(4600))
        );
        ist.positionen.insert(124, 1);
        assert!(kontostand(&ist, 123, Cent(400)).is_err());
    }
}
