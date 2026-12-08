//! Einzelne IBKR-Papiersitzung für genau einen zuvor belegten Kauf und seinen Einzelstorno.

use std::cell::Cell;
use std::time::{Duration, Instant};

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{
    Brokerausfall, EigenerStornoversuch, EuroTageslimit, StornoKennung,
};
use depot_kern::Cent;
use depot_regelwerk::Richtung;
use ibapi::Client;
use ibapi::client::blocking::{NoticeStream, Subscription};
use ibapi::contracts::{Contract, SecurityType};
use ibapi::orders::{
    Action, CancelOrder, Order, OrderData, OrderStatus, OrderStatusKind, PlaceOrder, TimeInForce,
};
use ibapi::subscriptions::SubscriptionItem;

#[cfg(test)]
mod loopback;

const PAPIER_PORT: u16 = 4002;
const CLIENT_ID: i32 = 357;
const FRIST: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub(crate) struct WireOrder {
    pub(crate) kennung: StornoKennung,
    pub(crate) zustand: OrderStatusKind,
    pub(crate) ausgefuehrt: u64,
}

pub(crate) struct Versand {
    papier: Bereich<Papier>,
    client: Client,
    gesundheitshinweise: NoticeStream,
    lesehinweise: NoticeStream,
    verloren: Cell<bool>,
    platziert: bool,
    stornierbar: Option<(StornoKennung, u64)>,
}

impl Versand {
    pub(crate) fn verbinde(papier: &Bereich<Papier>) -> Result<Self, Brokerausfall> {
        let aktuell =
            Bereich::<Papier>::laden(papier.daten()).map_err(|_| Brokerausfall::Unvollstaendig)?;
        if &aktuell != papier || papier.port() != PAPIER_PORT {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let client = Client::builder()
            .address(format!("127.0.0.1:{PAPIER_PORT}"))
            .client_id(CLIENT_ID)
            .max_reconnect_attempts(0)
            .connect()
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        Self::aus_client(aktuell, client)
    }

    fn aus_client(papier: Bereich<Papier>, client: Client) -> Result<Self, Brokerausfall> {
        let gesundheitshinweise = client
            .notice_stream()
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        let lesehinweise = client
            .notice_stream()
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        Ok(Self {
            papier,
            client,
            gesundheitshinweise,
            lesehinweise,
            verloren: Cell::new(false),
            platziert: false,
            stornierbar: None,
        })
    }

    pub(crate) fn client(&self) -> &Client {
        &self.client
    }

    pub(crate) fn client_id(&self) -> i32 {
        self.client.client_id()
    }

    pub(crate) fn hinweise(&self) -> &NoticeStream {
        &self.lesehinweise
    }

    pub(crate) fn gesund(&self) -> Result<(), Brokerausfall> {
        if self.verloren.get()
            || !self.client.is_connected()
            || std::iter::from_fn(|| self.gesundheitshinweise.try_next())
                .any(|n| verbindungsbruch(n.code))
        {
            self.verloren.set(true);
            return Err(Brokerausfall::KeineAntwort);
        }
        Ok(())
    }

    pub(crate) fn identitaet(&self) -> Result<(u16, Vec<String>), Brokerausfall> {
        self.gesund()?;
        let konten = self
            .client
            .managed_accounts()
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        self.gesund()?;
        Ok((PAPIER_PORT, konten))
    }

    fn pruefe_konto(&self) -> Result<(), Brokerausfall> {
        let daten = self.papier.daten();
        let (port, konten) = self.identitaet()?;
        depot_journal::bereichshalt::pruefe_gatewaykonten(daten, port, &konten)
            .and_then(|()| depot_journal::bereichshalt::pruefe(daten, daten))
            .map_err(|_| Brokerausfall::Unvollstaendig)?;
        let aktuell = Bereich::<Papier>::laden(daten).map_err(|_| Brokerausfall::Unvollstaendig)?;
        if aktuell != self.papier
            || !matches!(konten.as_slice(), [konto] if konto == aktuell.konto())
        {
            return Err(Brokerausfall::Unvollstaendig);
        }
        self.gesund()
    }

    pub(crate) fn platziere(
        &mut self,
        siegel: &EuroTageslimit<'_>,
        kontrakt: &Contract,
    ) -> Result<WireOrder, Brokerausfall> {
        if self.platziert || siegel.konto() != self.papier.konto() {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let auftrag = siegel.genehmigung().auftrag();
        if auftrag.richtung != Richtung::Kauf
            || siegel.referenz().is_empty()
            || u64::try_from(kontrakt.contract_id).ok() != Some(siegel.kontrakt())
            || !handelskontrakt(kontrakt)
        {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let api_id = self.client.next_order_id();
        if api_id <= 0 {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let order = kauflimit(
            siegel.konto(),
            siegel.referenz(),
            auftrag.limit,
            auftrag.stueck,
        )?;
        self.pruefe_konto()?;
        if !depot_sammler::jetzt().is_some_and(|jetzt| siegel.versandzeit_passt(jetzt)) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        // Der Versuch ist im Papierjournal bereits synchronisiert. Die Sitzung
        // darf ab jetzt auch bei einem mehrdeutigen Schreibfehler nicht erneut senden.
        self.platziert = true;
        let abo = self
            .client
            .place_order(api_id, kontrakt, &order)
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        let bestaetigung =
            self.platzierung_lesen(&abo, api_id, kontrakt, &order, auftrag.stueck)?;
        if offen(&bestaetigung.zustand) {
            self.stornierbar = Some((bestaetigung.kennung.clone(), auftrag.stueck));
        }
        Ok(bestaetigung)
    }

    fn platzierung_lesen(
        &self,
        abo: &Subscription<PlaceOrder>,
        api_id: i32,
        kontrakt: &Contract,
        erwartet: &Order,
        stueck: u64,
    ) -> Result<WireOrder, Brokerausfall> {
        let beginn = Instant::now();
        let mut kennung = None;
        let mut status = None;
        loop {
            self.gesund()?;
            match abo.next_timeout(rest(beginn)?) {
                Some(Ok(SubscriptionItem::Data(PlaceOrder::OpenOrder(antwort)))) => {
                    if let Some(neu) =
                        bestaetige_echo(&antwort, api_id, self.client_id(), kontrakt, erwartet)?
                    {
                        if kennung.as_ref().is_some_and(|alt| *alt != neu) {
                            return Err(Brokerausfall::Unvollstaendig);
                        }
                        kennung = Some(neu);
                    }
                }
                Some(Ok(SubscriptionItem::Data(PlaceOrder::OrderStatus(antwort)))) => {
                    if matches!(
                        antwort.status,
                        OrderStatusKind::Cancelled
                            | OrderStatusKind::ApiCancelled
                            | OrderStatusKind::Inactive
                            | OrderStatusKind::Unknown(_)
                    ) {
                        return Err(Brokerausfall::Unvollstaendig);
                    }
                    if antwort.perm_id > 0
                        && (offen(&antwort.status) || antwort.status == OrderStatusKind::Filled)
                    {
                        status = Some(antwort);
                    }
                }
                Some(Ok(SubscriptionItem::Data(_))) => {}
                Some(Ok(SubscriptionItem::Notice(n)))
                    if !n.is_cancellation() && !verbindungsbruch(n.code) => {}
                Some(Ok(SubscriptionItem::Notice(n))) if verbindungsbruch(n.code) => {
                    self.verloren.set(true);
                    return Err(Brokerausfall::KeineAntwort);
                }
                Some(Ok(SubscriptionItem::Notice(_))) => return Err(Brokerausfall::Unvollstaendig),
                Some(Err(_)) | None => return Err(Brokerausfall::KeineAntwort),
            }
            if let (Some(kennung), Some(status)) = (&kennung, &status) {
                let ergebnis = bindet_status(kennung, status, stueck)?;
                self.gesund()?;
                return Ok(ergebnis);
            }
        }
    }

    pub(crate) fn storniere(
        &mut self,
        versuch: &EigenerStornoversuch<'_>,
    ) -> Result<WireOrder, Brokerausfall> {
        let (kennung, stueck) = self
            .stornierbar
            .take()
            .ok_or(Brokerausfall::Unvollstaendig)?;
        if &kennung != versuch.kennung() || kennung.client_id != self.client_id() {
            return Err(Brokerausfall::Unvollstaendig);
        }
        self.pruefe_konto()?;
        let abo = self
            .client
            .cancel_order(kennung.api_order_id, "")
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        self.storno_lesen(&abo, &kennung, stueck)
    }

    fn storno_lesen(
        &self,
        abo: &Subscription<CancelOrder>,
        kennung: &StornoKennung,
        stueck: u64,
    ) -> Result<WireOrder, Brokerausfall> {
        let beginn = Instant::now();
        let mut abschluss = Stornoabschluss::default();
        loop {
            self.gesund()?;
            let wartezeit = rest(beginn).map_err(|_| abschluss.fristfehler())?;
            let ergebnis = match abo.next_timeout(wartezeit) {
                Some(Ok(SubscriptionItem::Data(CancelOrder::OrderStatus(status)))) => {
                    abschluss.status(kennung, &status, stueck)?
                }
                Some(Ok(SubscriptionItem::Notice(n))) if verbindungsbruch(n.code) => {
                    self.verloren.set(true);
                    return Err(Brokerausfall::KeineAntwort);
                }
                Some(Ok(SubscriptionItem::Notice(n))) if n.is_cancellation() => {
                    abschluss.bestaetigung(kennung, n.request_id)?
                }
                Some(Ok(SubscriptionItem::Notice(_))) => None,
                Some(Err(_)) => return Err(Brokerausfall::KeineAntwort),
                None => {
                    self.gesund()?;
                    return Err(abschluss.fristfehler());
                }
            };
            if let Some(ergebnis) = ergebnis {
                self.gesund()?;
                return Ok(ergebnis);
            }
        }
    }
}

fn handelskontrakt(kontrakt: &Contract) -> bool {
    kontrakt.contract_id > 0
        && kontrakt.security_type == SecurityType::Stock
        && kontrakt.currency.0 == "EUR"
        && kontrakt.exchange.0 == "SMART"
        && kontrakt.combo_legs.is_empty()
        && kontrakt.delta_neutral_contract.is_none()
}

fn kauflimit(
    konto: &str,
    referenz: &str,
    limit: Cent,
    stueck: u64,
) -> Result<Order, Brokerausfall> {
    if limit <= Cent::NULL || stueck == 0 {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let betrag = u32::try_from(limit.0).map_err(|_| Brokerausfall::Unvollstaendig)?;
    let stueck = u32::try_from(stueck).map_err(|_| Brokerausfall::Unvollstaendig)?;
    let kurs = format!("{}.{:02}", betrag.div_euclid(100), betrag.rem_euclid(100))
        .parse::<f64>()
        .map_err(|_| Brokerausfall::Unvollstaendig)?;
    Ok(Order {
        action: Action::Buy,
        account: konto.into(),
        order_ref: referenz.into(),
        order_type: "LMT".into(),
        tif: TimeInForce::Day,
        total_quantity: f64::from(stueck),
        limit_price: Some(kurs),
        transmit: true,
        outside_rth: false,
        ..Order::default()
    })
}

fn bestaetige_echo(
    antwort: &OrderData,
    api_order_id: i32,
    client_id: i32,
    kontrakt: &Contract,
    erwartet: &Order,
) -> Result<Option<StornoKennung>, Brokerausfall> {
    let order = &antwort.order;
    let perm_id = u64::try_from(order.perm_id).ok().filter(|id| *id > 0);
    if antwort.order_id != api_order_id
        || order.client_id != client_id
        || order.account != erwartet.account
        || order.order_ref != erwartet.order_ref
        || antwort.contract.contract_id != kontrakt.contract_id
        || antwort.contract.security_type != kontrakt.security_type
        || antwort.contract.currency != kontrakt.currency
        || order.action != Action::Buy
        || order.order_type != "LMT"
        || order.tif != TimeInForce::Day
        || order.parent_id != 0
        || order.outside_rth
        || !order.oca_group.is_empty()
        || !order.conditions.is_empty()
        || !order.algo_strategy.is_empty()
        || order.cash_qty.is_some()
        || order.total_quantity.to_bits() != erwartet.total_quantity.to_bits()
        || order.limit_price.map(f64::to_bits) != erwartet.limit_price.map(f64::to_bits)
    {
        return Err(Brokerausfall::Unvollstaendig);
    }
    Ok(perm_id.map(|broker_id| StornoKennung {
        konto: order.account.clone(),
        referenz: order.order_ref.clone(),
        broker_id,
        api_order_id,
        client_id,
    }))
}

fn bindet_status(
    kennung: &StornoKennung,
    status: &OrderStatus,
    stueck: u64,
) -> Result<WireOrder, Brokerausfall> {
    if status.order_id != kennung.api_order_id
        || status.client_id != kennung.client_id
        || u64::try_from(status.perm_id).ok() != Some(kennung.broker_id)
        || status.parent_id != 0
    {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let ausgefuehrt = status
        .filled
        .to_string()
        .parse::<u64>()
        .map_err(|_| Brokerausfall::Unvollstaendig)?;
    let uebrig = status
        .remaining
        .to_string()
        .parse::<u64>()
        .map_err(|_| Brokerausfall::Unvollstaendig)?;
    let dokumentiert = ausgefuehrt
        .checked_add(uebrig)
        .ok_or(Brokerausfall::Unvollstaendig)?;
    let mengen_passen = match status.status {
        OrderStatusKind::Filled => ausgefuehrt == stueck && uebrig == 0,
        OrderStatusKind::Cancelled => ausgefuehrt < stueck && dokumentiert <= stueck,
        _ => ausgefuehrt < stueck && dokumentiert == stueck,
    };
    if !mengen_passen {
        return Err(Brokerausfall::Unvollstaendig);
    }
    Ok(WireOrder {
        kennung: kennung.clone(),
        zustand: status.status.clone(),
        ausgefuehrt,
    })
}

#[derive(Default)]
struct Stornoabschluss {
    hinweis: bool,
    storniert: Option<WireOrder>,
}

impl Stornoabschluss {
    fn status(
        &mut self,
        kennung: &StornoKennung,
        status: &OrderStatus,
        stueck: u64,
    ) -> Result<Option<WireOrder>, Brokerausfall> {
        match status.status {
            OrderStatusKind::Filled => {
                if self.storniert.is_some() {
                    return Err(Brokerausfall::Unvollstaendig);
                }
                Ok(Some(bindet_status(kennung, status, stueck)?))
            }
            OrderStatusKind::Cancelled => {
                let storniert = bindet_status(kennung, status, stueck)?;
                if self
                    .storniert
                    .as_ref()
                    .is_some_and(|alt| alt.ausgefuehrt != storniert.ausgefuehrt)
                {
                    return Err(Brokerausfall::Unvollstaendig);
                }
                self.storniert = Some(storniert);
                Ok(self.beleg())
            }
            OrderStatusKind::Inactive | OrderStatusKind::Unknown(_) => {
                Err(Brokerausfall::Unvollstaendig)
            }
            _ => Ok(None),
        }
    }

    fn bestaetigung(
        &mut self,
        kennung: &StornoKennung,
        api_order_id: Option<i32>,
    ) -> Result<Option<WireOrder>, Brokerausfall> {
        if api_order_id != Some(kennung.api_order_id) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        // 202 benennt auf dieser Abo-Route nur die API-Order-ID. Erst der terminale
        // Status bindet dieselbe Antwort zusätzlich an dauerhafte ID und Client.
        self.hinweis = true;
        Ok(self.beleg())
    }

    fn beleg(&mut self) -> Option<WireOrder> {
        if self.hinweis {
            self.storniert.take()
        } else {
            None
        }
    }

    fn fristfehler(&self) -> Brokerausfall {
        if self.hinweis || self.storniert.is_some() {
            Brokerausfall::Unvollstaendig
        } else {
            Brokerausfall::KeineAntwort
        }
    }
}

fn rest(beginn: Instant) -> Result<Duration, Brokerausfall> {
    FRIST
        .checked_sub(beginn.elapsed())
        .filter(|zeit| !zeit.is_zero())
        .ok_or(Brokerausfall::KeineAntwort)
}

fn offen(status: &OrderStatusKind) -> bool {
    matches!(
        status,
        OrderStatusKind::Submitted | OrderStatusKind::PreSubmitted
    )
}

fn verbindungsbruch(code: i32) -> bool {
    matches!(
        code,
        1100..=1102 | 1300 | ibapi::TRANSPORT_RECONNECT_CODE | ibapi::NOTICE_STREAM_LAG_CODE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kennung() -> StornoKennung {
        StornoKennung {
            konto: "DU12345".into(),
            referenz: "c1-0123456789abcdef01234567".into(),
            broker_id: 4_711,
            api_order_id: 42,
            client_id: CLIENT_ID,
        }
    }

    fn storniert() -> OrderStatus {
        let kennung = kennung();
        OrderStatus {
            order_id: kennung.api_order_id,
            client_id: kennung.client_id,
            perm_id: 4_711,
            status: OrderStatusKind::Cancelled,
            ..OrderStatus::default()
        }
    }

    #[test]
    fn stornobestaetigung_braucht_hinweis_und_passenden_status() -> Result<(), Brokerausfall> {
        let kennung = kennung();
        for hinweis_zuerst in [false, true] {
            let mut pruefung = Stornoabschluss::default();
            let erstes = if hinweis_zuerst {
                pruefung.bestaetigung(&kennung, Some(kennung.api_order_id))?
            } else {
                pruefung.status(&kennung, &storniert(), 5)?
            };
            assert!(erstes.is_none());
            assert_eq!(pruefung.fristfehler(), Brokerausfall::Unvollstaendig);
            let zweites = if hinweis_zuerst {
                pruefung.status(&kennung, &storniert(), 5)?
            } else {
                pruefung.bestaetigung(&kennung, Some(kennung.api_order_id))?
            }
            .ok_or(Brokerausfall::Unvollstaendig)?;
            assert_eq!(zweites.kennung, kennung);
            assert_eq!(zweites.zustand, OrderStatusKind::Cancelled);
            assert_eq!(zweites.ausgefuehrt, 0);
        }
        Ok(())
    }

    #[test]
    fn fremde_identitaet_ersetzt_keinen_stornobeleg() {
        let kennung = kennung();
        let mut pruefung = Stornoabschluss::default();
        let falsch = OrderStatus {
            perm_id: 42,
            ..storniert()
        };
        assert!(matches!(
            pruefung.status(&kennung, &falsch, 5),
            Err(Brokerausfall::Unvollstaendig)
        ));
        assert!(matches!(
            pruefung.bestaetigung(&kennung, Some(43)),
            Err(Brokerausfall::Unvollstaendig)
        ));
        assert_eq!(pruefung.fristfehler(), Brokerausfall::KeineAntwort);
    }

    #[test]
    fn volle_ausfuehrung_kommt_dem_storno_zuvor() -> Result<(), Brokerausfall> {
        let kennung = kennung();
        let voll = OrderStatus {
            filled: 5.0,
            status: OrderStatusKind::Filled,
            ..storniert()
        };
        let ergebnis = Stornoabschluss::default()
            .status(&kennung, &voll, 5)?
            .ok_or(Brokerausfall::Unvollstaendig)?;
        assert_eq!(ergebnis.kennung, kennung);
        assert_eq!(ergebnis.zustand, OrderStatusKind::Filled);
        assert_eq!(ergebnis.ausgefuehrt, 5);
        Ok(())
    }
}
