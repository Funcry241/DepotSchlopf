//! Ausschließlich lesende Abfragen in der gebundenen Sitzung der Auftragsstelle.
use super::{Auszug, DATEN, FRIST, Fuellung, SITZUNG, auszug, belege, gateway_uhr, vergleiche};
use crate::ibkr::{OffeneOrder, identitaet, kursprobe, pilotstand};
use depot_journal::{
    AuftragsBeleg, KontoStatus, Kontoauszug, Stand,
    bereich::{Bereich, Echt, Papier},
    echtversand::Versandabsicht,
    ibkr_auftrag::{Brokerausfall, Brokerorder},
};
use depot_kern::{Cent, Isin, Zeitpunkt, messlatte::ibkr::LANGFRIST};
use ibapi::{
    Client,
    orders::{ExecutionFilter, OrderData, OrderStatusKind, Orders},
};
use std::path::Path;

/// Nur eine echte Störung beim Lesen darf wiederholt werden. Jeder andere
/// Fehler an einem Abruf ist ein belegter Widerspruch und führt zum Halt.
pub fn ist_stoerung(fehler: &str) -> bool {
    [
        SITZUNG,
        crate::ibkr::LESEN_GATEWAY,
        crate::ibkr::LESEN_FRIST,
        crate::ibkr::SUMMEN_ANFRAGE,
        crate::ibkr::POSITIONEN_ANFRAGE,
        pilotstand::OFFENE_LESEN,
        pilotstand::ERLEDIGTE_LESEN,
        kursprobe::KONTRAKT_LESEN,
    ]
    .contains(&fehler)
}

fn ausfall(fehler: &str) -> Brokerausfall {
    if ist_stoerung(fehler) {
        Brokerausfall::KeineAntwort
    } else {
        Brokerausfall::Unvollstaendig
    }
}

fn isin() -> Result<Isin, &'static str> {
    Isin::neu(LANGFRIST.etf_isin).map_err(|_| DATEN)
}

/// Der bestätigte conId aus den Papierproben wird im Echt-Gateway neu aufgelöst.
pub fn eunl_kontrakt(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
) -> Result<kursprobe::Kontraktbeleg, &'static str> {
    identitaet::pruefe_cash_in_sitzung(client, daten, b).map_err(|_| SITZUNG)?;
    let papier = Bereich::<Papier>::laden(daten).map_err(|_| DATEN)?;
    let wert = isin()?;
    let details = kursprobe::pruefe_kontrakt(client, &papier, &wert)?;
    kursprobe::pruefe_handelskennung(details.paar().0, &wert)?;
    Ok(details)
}

fn lese(
    client: &Client,
    auftragsabgleich: bool,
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
    let fuellungen = if auftragsabgleich {
        super::ausfuehrungen(b.konto(), antwort, versatz, ende)?
    } else {
        belege(b.konto(), antwort, versatz, ende)?
    };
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
    nach_ablehnung: bool,
) -> Result<(Kontoauszug, Cent), &'static str> {
    let (ist, fuellungen, ende) = lese(client, false, daten, b)?;
    pruefe_handelsstand(stand, b.konto(), &ist, &fuellungen, ende)?;
    if nach_ablehnung {
        // Nur ein Versandfenster am Tag. Auch fremde oder nicht zuordenbare
        // Echos schließen die automatische Entwarnung aus.
        let (offen, erledigt) = pilotstand::orderlisten(client)?;
        if !fuellungen.is_empty() || !offen.is_empty() || !erledigt.is_empty() {
            return Err(DATEN);
        }
    }
    let reserve = stand.echte_reserve(b.konto())?.ok_or(DATEN)?;
    let frei = ist
        .salden
        .abgerechnet
        .zip(ist.salden.verfuegbar)
        .and_then(|(a, v)| a.min(v).checked_sub(reserve))
        .ok_or(DATEN)?;
    Ok((kontostand(&ist, id, reserve)?, frei.max(Cent::NULL)))
}

pub(super) fn pruefe_handelsstand(
    stand: &Stand,
    konto: &str,
    ist: &Auszug,
    fuellungen: &[Fuellung],
    ende: Zeitpunkt,
) -> Result<(), &'static str> {
    vergleiche(
        stand,
        konto,
        ist,
        fuellungen,
        ende.frankfurt_tag().ok_or(DATEN)?,
    )
    .map_err(|_| DATEN)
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
    if !crate::ibkr::versandmodus_passt(&o.order)
        || o.order.perm_id <= 0
        || offen.iter().chain(erledigt).any(|meldung| match meldung {
            Orders::OrderData(d) => {
                (d.order.perm_id == o.order.perm_id
                    || (o.order_id > 0
                        && d.order_id == o.order_id
                        && d.order.client_id == o.order.client_id))
                    && d.order.order_ref != referenz
            }
            Orders::OrderStatus(s) => {
                let gleiche_api =
                    o.order_id > 0 && s.order_id == o.order_id && s.client_id == o.order.client_id;
                (gleiche_api && s.perm_id != o.order.perm_id)
                    || (s.perm_id == o.order.perm_id
                        && (s.status != o.order_state.status
                            || (status == KontoStatus::Offen && !gleiche_api)))
            }
        })
    {
        return Err(DATEN);
    }
    Ok((o, status))
}

fn pruefe_orders(
    orders: &[OffeneOrder],
    zustand: KontoStatus,
    echo: &OrderData,
    stueck: u64,
) -> Result<(), &'static str> {
    match orders {
        [o] if zustand == KontoStatus::Offen
            && o.dauerhafte_id == echo.order.perm_id
            && o.referenz == echo.order.order_ref
            && o.kontrakt == echo.contract.contract_id
            && o.richtung == crate::ibkr::orderrichtung(echo.order.action)?
            && o.stueck == stueck =>
        {
            Ok(())
        }
        [] if zustand != KontoStatus::Offen => Ok(()),
        _ => Err(DATEN),
    }
}

/// Stabile Kontosicht vor dem Abruf der Gebühren. Ein fehlender
/// Provisionsbericht darf den Schutz eines offenen Kaufrests nicht verhindern.
pub struct Orderblick<'a> {
    client: &'a Client,
    daten: &'a Path,
    b: &'a Bereich<Echt>,
    a: &'a Versandabsicht,
    auftrag: &'a AuftragsBeleg,
    stand: &'a Stand,
    pub echo: OrderData,
    pub zustand: KontoStatus,
}

fn pruefe_referenz(
    liste: &[Orders],
    referenz: &str,
    bekannt: Option<u64>,
) -> Result<bool, Brokerausfall> {
    let mut gefunden = false;
    for meldung in liste {
        let Orders::OrderData(o) = meldung else {
            continue;
        };
        let passt = o.order.order_ref == referenz;
        if let Some(id) = bekannt
            && (id == 0 || (u64::try_from(o.order.perm_id) == Ok(id)) != passt)
        {
            return Err(Brokerausfall::Unvollstaendig);
        }
        if passt && gefunden {
            return Err(Brokerausfall::Unvollstaendig);
        }
        gefunden |= passt;
    }
    Ok(gefunden)
}

fn orderfund(
    offen: Result<Vec<Orders>, &'static str>,
    erledigt: impl FnOnce() -> Result<Vec<Orders>, &'static str>,
    referenz: &str,
    bekannt: Option<u64>,
    soll: (&str, Option<u64>),
) -> Result<(OrderData, KontoStatus), Brokerausfall> {
    let offen = offen.map_err(|_| Brokerausfall::KeineAntwort)?;
    // Erst die vollständige erste Liste prüfen. Ein späterer Timeout
    // darf einen bereits belegten Widerspruch nicht verdecken.
    let aktiv = pruefe_referenz(&offen, referenz, bekannt)?;
    if aktiv {
        let (echo, _) =
            treffer(&offen, &[], referenz).map_err(|_| Brokerausfall::Unvollstaendig)?;
        let kontrakt = u64::try_from(echo.contract.contract_id).ok();
        if echo.order.account != soll.0 || kontrakt.is_none() || kontrakt != soll.1 {
            return Err(Brokerausfall::Unvollstaendig);
        }
    }
    let erledigt = erledigt().map_err(|_| Brokerausfall::KeineAntwort)?;
    let beendet = pruefe_referenz(&erledigt, referenz, bekannt)?;
    if !aktiv && !beendet {
        return Err(Brokerausfall::KeineAntwort);
    }
    treffer(&offen, &erledigt, referenz).map_err(|_| Brokerausfall::Unvollstaendig)
}

pub fn orderstand<'a>(
    client: &'a Client,
    daten: &'a Path,
    b: &'a Bereich<Echt>,
    a: &'a Versandabsicht,
    auftrag: &'a AuftragsBeleg,
    stand: &'a Stand,
    gesendet: Option<u64>,
) -> Result<Orderblick<'a>, Brokerausfall> {
    if auftrag.isin != isin().map_err(|_| Brokerausfall::Unvollstaendig)? || auftrag.nr != a.nr() {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let bekannt = stand.echt_broker_id(a.nr());
    if bekannt.is_some() && gesendet.is_some() && bekannt != gesendet {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let (echo, zustand) = orderfund(
        pilotstand::offene_orders(client),
        || pilotstand::erledigte_orders(client),
        a.referenz(),
        bekannt.or(gesendet),
        (b.konto(), a.kontrakt()),
    )?;
    let id = echo.contract.contract_id;
    let kontrakt = u64::try_from(id).map_err(|_| Brokerausfall::Unvollstaendig)?;
    if echo.order.account != b.konto() || Some(kontrakt) != a.kontrakt() {
        return Err(Brokerausfall::Unvollstaendig);
    }
    Ok(Orderblick {
        client,
        daten,
        b,
        a,
        auftrag,
        stand,
        echo,
        zustand,
    })
}

fn schutzorders(
    meldungen: Result<Vec<Orders>, &'static str>,
    konto: &str,
) -> Result<Vec<OffeneOrder>, Brokerausfall> {
    let roh = meldungen.map_err(|_| Brokerausfall::KeineAntwort)?;
    crate::ibkr::orders_aus_meldungen(roh, konto).map_err(|_| Brokerausfall::Unvollstaendig)
}

fn schutzauszug(client: &Client, konto: &str) -> Result<Auszug, Brokerausfall> {
    use crate::ibkr::{positionen_lesen, summen_lesen};
    Ok(Auszug {
        salden: summen_lesen(client, konto, false, false)
            .map_err(ausfall)?
            .0,
        positionen: positionen_lesen(client, konto, false).map_err(ausfall)?,
        orders: schutzorders(pilotstand::offene_orders(client), konto)?,
    })
}

fn schutzpaar(
    mut lesen: impl FnMut() -> Result<Auszug, Brokerausfall>,
    zustand: KontoStatus,
    echo: &OrderData,
    stueck: u64,
    reserve: Cent,
) -> Result<Kontoauszug, Brokerausfall> {
    let mut abruf = || {
        let ist = lesen()?;
        // Ein positiver Identitätskonflikt bleibt auch bei einem späteren
        // Timeout oder einer zwischenzeitlichen Ausführung ein Widerspruch.
        if ist.orders.iter().any(|o| {
            (o.dauerhafte_id == echo.order.perm_id) != (o.referenz == echo.order.order_ref)
        }) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        // Dasselbe gilt für Kontrakt, Richtung und Menge der eigenen Order.
        let richtung = crate::ibkr::orderrichtung(echo.order.action)
            .map_err(|_| Brokerausfall::Unvollstaendig)?;
        if ist.orders.iter().any(|o| {
            (o.dauerhafte_id == echo.order.perm_id || o.referenz == echo.order.order_ref)
                && (o.kontrakt != echo.contract.contract_id
                    || o.richtung != richtung
                    || o.stueck != stueck)
        }) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        Ok(ist)
    };
    let vorher = abruf()?;
    let ist = abruf()?;
    if vorher != ist || (ist.orders.is_empty() && zustand == KontoStatus::Offen) {
        return Err(Brokerausfall::KeineAntwort);
    }
    pruefe_orders(&ist.orders, zustand, echo, stueck).map_err(|_| Brokerausfall::Unvollstaendig)?;
    kontostand(&ist, echo.contract.contract_id, reserve).map_err(|_| Brokerausfall::Unvollstaendig)
}

impl std::fmt::Debug for Orderblick<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Orderblick").finish_non_exhaustive()
    }
}
impl Orderblick<'_> {
    pub fn konto_pruefen(&self) -> Result<(), &'static str> {
        identitaet::pruefe_cash_in_sitzung(self.client, self.daten, self.b).map_err(|_| SITZUNG)
    }
    pub fn schutzsaldo(&self) -> Result<Kontoauszug, Brokerausfall> {
        let konto = self.b.konto();
        let reserve = self
            .stand
            .echte_reserve(konto)
            .ok()
            .flatten()
            .ok_or(Brokerausfall::Unvollstaendig)?;
        schutzpaar(
            || schutzauszug(self.client, konto),
            self.zustand,
            &self.echo,
            self.auftrag.stueck,
            reserve,
        )
    }

    pub fn beleg(self) -> Result<Brokerorder, &'static str> {
        let Self {
            client,
            daten,
            b,
            a,
            auftrag,
            stand,
            echo,
            zustand,
        } = self;
        let id = echo.contract.contract_id;
        let kontrakt = u64::try_from(id).map_err(|_| DATEN)?;
        let broker_id = u64::try_from(echo.order.perm_id).map_err(|_| DATEN)?;
        let (ist, alle, _) = lese(client, true, daten, b)?;
        let mut auszug = kontostand(&ist, id, stand.echte_reserve(b.konto())?.ok_or(DATEN)?)?;
        pruefe_orders(&ist.orders, zustand, &echo, auftrag.stueck)?;
        if zustand == KontoStatus::Offen {
            auszug.offene.insert(a.nr());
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
        Ok(order)
    }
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
    fn bekannte_perm_id_mit_fremder_referenz_sperrt() {
        let fremd = |status| {
            let mut order = echo("B", status);
            if let Orders::OrderData(o) = &mut order {
                o.order.perm_id = 4711;
            }
            order
        };
        for (offen, erledigt) in [
            (vec![fremd(OrderStatusKind::Submitted)], vec![]),
            (vec![], vec![fremd(OrderStatusKind::Filled)]),
        ] {
            assert!(matches!(
                orderfund(
                    Ok(offen),
                    || Ok(erledigt),
                    "A",
                    Some(4711),
                    ("U1", Some(123))
                ),
                Err(Brokerausfall::Unvollstaendig)
            ));
        }
        for offen in [Err("Timeout"), Ok(vec![])] {
            assert!(matches!(
                orderfund(offen, || Ok(vec![]), "A", Some(4711), ("U1", Some(123))),
                Err(Brokerausfall::KeineAntwort)
            ));
        }
    }

    fn roh(referenz: &str) -> Orders {
        let mut order = echo(referenz, OrderStatusKind::Submitted);
        if let Orders::OrderData(o) = &mut order {
            o.order.perm_id = 4711;
            o.order.account = "U1".into();
            o.order.total_quantity = 10.0;
            o.order.action = ibapi::orders::Action::Buy;
            o.contract.contract_id = 123;
            o.contract.currency = "EUR".into();
        }
        order
    }

    #[test]
    fn schutzabruf_doppelte_id_mit_zwei_referenzen_sperrt() {
        for r in ["A", "B"] {
            assert!(schutzorders(Ok(vec![roh(r)]), "U1").is_ok());
        }
        for (a, b) in [("A", "B"), ("B", "A")] {
            assert!(matches!(
                schutzorders(Ok(vec![roh(a), roh(b)]), "U1"),
                Err(Brokerausfall::Unvollstaendig)
            ));
        }
        assert!(matches!(
            schutzorders(Err("Timeout"), "U1"),
            Err(Brokerausfall::KeineAntwort)
        ));
    }

    #[test]
    fn offene_fremdreferenz_bleibt_trotz_timeout_der_erledigten_gesperrt() {
        for (referenz, erwartet) in [
            ("A", Brokerausfall::KeineAntwort),
            ("B", Brokerausfall::Unvollstaendig),
        ] {
            let mut abgerufen = false;
            let befund = orderfund(
                Ok(vec![roh(referenz)]),
                || {
                    abgerufen = true;
                    Err("Timeout")
                },
                "A",
                Some(4711),
                ("U1", Some(123)),
            );
            assert_eq!(befund.err(), Some(erwartet));
            assert_eq!(abgerufen, referenz == "A");
        }
    }

    #[test]
    fn offener_treffer_mit_falschem_konto_oder_kontrakt_sperrt_trotz_timeout() {
        for (konto, kontrakt, erwartet) in [
            ("U1", Some(123), Brokerausfall::KeineAntwort),
            ("U2", Some(123), Brokerausfall::Unvollstaendig),
            ("U1", Some(124), Brokerausfall::Unvollstaendig),
            ("U1", None, Brokerausfall::Unvollstaendig),
        ] {
            let befund = orderfund(
                Ok(vec![roh("A")]),
                || Err("Timeout"),
                "A",
                Some(4711),
                (konto, kontrakt),
            );
            assert_eq!(befund.err(), Some(erwartet));
        }
    }

    #[test]
    fn nur_eine_lesestoerung_wird_wiederholt() {
        use crate::ibkr::{AccountSummary, AccountSummaryTags, salden};
        for fehler in [
            crate::ibkr::LESEN_GATEWAY,
            crate::ibkr::LESEN_FRIST,
            crate::ibkr::SUMMEN_ANFRAGE,
            crate::ibkr::POSITIONEN_ANFRAGE,
            pilotstand::OFFENE_LESEN,
            pilotstand::ERLEDIGTE_LESEN,
            kursprobe::KONTRAKT_LESEN,
            SITZUNG,
        ] {
            assert_eq!(ausfall(fehler), Brokerausfall::KeineAntwort);
        }
        let zeile = |konto: &str, tag: &str, wert: &str| AccountSummary {
            account: konto.into(),
            currency: "EUR".into(),
            tag: tag.into(),
            value: wert.into(),
        };
        let cash = |konto: &str| zeile(konto, "CashBalance", "10.00");
        let gesamt = AccountSummaryTags::TOTAL_CASH_VALUE;
        for zeilen in [
            vec![cash("U1"), zeile("U2", gesamt, "10.00")],
            vec![
                cash("U1"),
                zeile("U1", gesamt, "10.00"),
                zeile("U1", gesamt, "11.00"),
            ],
        ] {
            let befund = salden(&zeilen, "U1");
            assert!(befund.is_err());
            assert_eq!(
                ausfall(befund.err().unwrap_or("")),
                Brokerausfall::Unvollstaendig
            );
        }
        assert_eq!(
            ausfall("Position für einen Kontrakt mehrfach gemeldet."),
            Brokerausfall::Unvollstaendig
        );
        assert_eq!(
            ausfall("Gateway-Kontrakt nicht eindeutig belegt."),
            Brokerausfall::Unvollstaendig
        );
    }

    #[test]
    fn schutzpaar_haelt_bei_falschem_kontrakt_richtung_oder_menge_schon_vor_dem_zweiten_abruf()
    -> Result<(), &'static str> {
        let (mut o, zustand) = treffer(&[echo("A", OrderStatusKind::Submitted)], &[], "A")?;
        o.order.perm_id = 4711;
        o.contract.contract_id = 123;
        o.order.action = ibapi::orders::Action::Buy;
        for (kontrakt, richtung, stueck) in
            [(124, "Kauf", 10), (123, "Verkauf", 10), (123, "Kauf", 9)]
        {
            let mut abrufe = 0;
            let befund = schutzpaar(
                || {
                    abrufe += 1;
                    if abrufe > 1 {
                        return Err(Brokerausfall::KeineAntwort);
                    }
                    Ok(Auszug {
                        salden: crate::ibkr::Salden {
                            gesamt: Cent(5000),
                            abgerechnet: None,
                            verfuegbar: None,
                        },
                        positionen: std::collections::BTreeMap::from([(123, 4)]),
                        orders: vec![OffeneOrder {
                            dauerhafte_id: 4711,
                            referenz: "A".into(),
                            kontrakt,
                            richtung,
                            stueck,
                        }],
                    })
                },
                zustand,
                &o,
                10,
                Cent(0),
            );
            assert!(matches!(befund, Err(Brokerausfall::Unvollstaendig)));
        }
        Ok(())
    }

    #[test]
    fn schutzsaldo_stabil_falsche_referenz_ist_kein_abrufausfall() -> Result<(), &'static str> {
        let (mut o, zustand) = treffer(&[echo("A", OrderStatusKind::Submitted)], &[], "A")?;
        o.order.perm_id = 4711;
        o.contract.contract_id = 123;
        o.order.action = ibapi::orders::Action::Buy;
        let auszug = |referenz: &str| {
            Ok(Auszug {
                salden: crate::ibkr::Salden {
                    gesamt: Cent(5000),
                    abgerechnet: None,
                    verfuegbar: None,
                },
                positionen: std::collections::BTreeMap::from([(123, 4)]),
                orders: vec![OffeneOrder {
                    dauerhafte_id: 4711,
                    referenz: referenz.into(),
                    kontrakt: 123,
                    richtung: "Kauf",
                    stueck: 10,
                }],
            })
        };
        assert!(matches!(
            schutzpaar(|| auszug("B"), zustand, &o, 10, Cent(0)),
            Err(Brokerausfall::Unvollstaendig)
        ));
        assert!(schutzpaar(|| auszug("A"), zustand, &o, 10, Cent(0)).is_ok());
        assert!(matches!(
            schutzpaar(
                || Err(Brokerausfall::KeineAntwort),
                zustand,
                &o,
                10,
                Cent(0)
            ),
            Err(Brokerausfall::KeineAntwort)
        ));
        Ok(())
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
    fn kein_echttreffer_bei_simulation_oder_entwurf() {
        for (transmit, what_if) in [(false, false), (true, true)] {
            let mut meldung = echo("a", OrderStatusKind::Filled);
            if let Orders::OrderData(o) = &mut meldung {
                o.order.transmit = transmit;
                o.order.what_if = what_if;
            }
            assert!(treffer(&[], &[meldung], "a").is_err());
        }
    }

    #[test]
    fn offene_order_muss_die_richtung_des_echos_bestaetigen() -> Result<(), &'static str> {
        use ibapi::orders::Action;
        let (mut o, zustand) = treffer(&[echo("a", OrderStatusKind::Submitted)], &[], "a")?;
        o.contract.contract_id = 123;
        o.order.total_quantity = 2.0;
        let auszug = |richtung| OffeneOrder {
            dauerhafte_id: 72,
            referenz: "a".into(),
            kontrakt: 123,
            richtung,
            stueck: 2,
        };
        for (aktion, passend, falsch) in [
            (Action::Buy, "Kauf", "Verkauf"),
            (Action::Sell, "Verkauf", "Kauf"),
        ] {
            o.order.action = aktion;
            pruefe_orders(&[auszug(passend)], zustand, &o, 2)?;
            assert!(pruefe_orders(&[auszug(falsch)], zustand, &o, 2).is_err());
            assert!(pruefe_orders(&[], zustand, &o, 2).is_err());
            assert!(pruefe_orders(&[auszug(passend)], KontoStatus::Gefuellt, &o, 2).is_err());
        }
        pruefe_orders(&[], KontoStatus::Storniert, &o, 2)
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
