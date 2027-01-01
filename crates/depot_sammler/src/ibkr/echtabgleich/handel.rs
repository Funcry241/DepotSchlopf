//! Ausschließlich lesende Abfragen in der gebundenen Sitzung der Auftragsstelle.
use super::{Auszug, DATEN, FRIST, Fuellung, SITZUNG, auszug, belege, gateway_uhr, vergleiche};
use crate::ibkr::schutzliste;
use crate::ibkr::{OffeneOrder, identitaet, kursprobe, pilotstand};
use Brokerausfall::{KeineAntwort as AUSFALL, Unvollstaendig as KONFLIKT};
use depot_journal::{
    AuftragsBeleg, KontoStatus, Kontoauszug, Stand,
    bereich::{Bereich, Echt, Papier},
    echtversand::Versandabsicht,
    ibkr_auftrag::{Brokerausfall, Brokerorder, Uhrprobe},
};
use depot_kern::{Cent, Isin, Zeitpunkt, messlatte::ibkr::LANGFRIST};
use ibapi::{
    Client,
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
    let fuellungen = belege(b.konto(), &antwort, versatz, ende)?;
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
    let (ist, fuellungen, ende) = lese(client, daten, b)?;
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

fn statuskonflikt(s: &ibapi::orders::OrderStatus, o: &OrderData, status: KontoStatus) -> bool {
    let gleiche_api =
        o.order_id > 0 && s.order_id == o.order_id && s.client_id == o.order.client_id;
    (gleiche_api && s.perm_id != o.order.perm_id)
        || (s.perm_id == o.order.perm_id
            && (s.status != o.order_state.status || (status == KontoStatus::Offen && !gleiche_api)))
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
            Orders::OrderStatus(s) => statuskonflikt(s, &o, status),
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

fn pruefe_liste(
    liste: &[Orders],
    offen: bool,
    referenz: &str,
    bekannt: Option<u64>,
    pruefen: &impl Fn(&OrderData) -> Result<(), Brokerausfall>,
) -> Result<bool, Brokerausfall> {
    let aktiv = pruefe_referenz(liste, referenz, bekannt)?;
    if aktiv {
        let (echo, _) = if offen {
            treffer(liste, &[], referenz)
        } else {
            treffer(&[], liste, referenz)
        }
        .map_err(|_| KONFLIKT)?;
        pruefen(&echo)?;
    }
    Ok(aktiv)
}

fn orderfund(
    offen: Result<Vec<Orders>, Brokerausfall>,
    erledigt: impl FnOnce(&[Orders]) -> Result<Vec<Orders>, Brokerausfall>,
    referenz: &str,
    bekannt: Option<u64>,
    pruefen: impl Fn(&OrderData) -> Result<(), Brokerausfall>,
) -> Result<(OrderData, KontoStatus), Brokerausfall> {
    let offen = offen?;
    let aktiv = pruefe_liste(&offen, true, referenz, bekannt, &pruefen)?;
    let erledigt = erledigt(&offen)?;
    let beendet = pruefe_liste(&erledigt, false, referenz, bekannt, &pruefen)?;
    if !aktiv && !beendet {
        return Err(AUSFALL);
    }
    treffer(&offen, &erledigt, referenz).map_err(|_| KONFLIKT)
}

fn bindung(o: &OrderData, konto: &str, kontrakt: Option<u64>) -> Result<(), Brokerausfall> {
    if o.order.account != konto
        || o.contract.contract_id <= 0
        || u64::try_from(o.contract.contract_id).ok() != kontrakt
    {
        return Err(KONFLIKT);
    }
    Ok(())
}

// Die Identität bleibt über Abrufe bestehen. Der Zustand darf wechseln.
fn folgekennung(
    teil: &[Orders],
    id: Option<u64>,
    api: Option<(i32, i32)>,
) -> Result<(), Brokerausfall> {
    let (Some(id), Some((client, order))) = (id, api) else {
        return Ok(());
    };
    if order <= 0 {
        return Ok(());
    }
    let (cid, oid, perm) = match teil.last() {
        Some(Orders::OrderStatus(s)) => (s.client_id, s.order_id, s.perm_id),
        Some(Orders::OrderData(o)) => (o.order.client_id, o.order_id, o.order.perm_id),
        None => return Ok(()),
    };
    let gleich = u64::try_from(perm) == Ok(id);
    if (cid == client && oid == order && !gleich)
        || (gleich && oid > 0 && (oid != order || cid != client))
    {
        return Err(KONFLIKT);
    }
    Ok(())
}

pub fn orderstand<'a>(
    client: &'a Client,
    daten: &'a Path,
    b: &'a Bereich<Echt>,
    a: &'a Versandabsicht,
    auftrag: &'a AuftragsBeleg,
    stand: &'a Stand,
    (gesendet, api, identisch): (
        Option<u64>,
        Option<(i32, i32)>,
        impl Fn(&OrderData) -> Result<(), Brokerausfall>,
    ),
) -> Result<Orderblick<'a>, Brokerausfall> {
    if auftrag.isin != isin().map_err(|_| Brokerausfall::Unvollstaendig)? || auftrag.nr != a.nr() {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let bekannt = stand.schutzkennung(a)?;
    if bekannt.is_some() && gesendet.is_some() && bekannt != gesendet {
        return Err(Brokerausfall::Unvollstaendig);
    }
    let id = bekannt.or(gesendet);
    if id == Some(0)
        || a.kontrakt()
            .is_none_or(|k| k == 0 || i32::try_from(k).is_err())
    {
        return Err(KONFLIKT);
    }
    let pruefen = |o: &OrderData| {
        bindung(o, b.konto(), a.kontrakt())?;
        identisch(o)
    };
    let offen = client.all_open_orders().map_err(|_| AUSFALL)?;
    let liste = schutzliste(
        |rest| offen.next_timeout(rest),
        |rest| offen.collect_to_end_within(rest),
        |teil| {
            folgekennung(teil, id, api)?;
            pruefe_liste(teil, true, a.referenz(), id, &pruefen).map(|_| ())
        },
    )?;
    drop(offen);
    let (echo, zustand) = orderfund(
        Ok(liste),
        |erste| {
            let abo = client.completed_orders(true).map_err(|_| AUSFALL)?;
            schutzliste(
                |rest| abo.next_timeout(rest),
                |rest| abo.collect_to_end_within(rest),
                |teil| {
                    folgekennung(teil, id, api)?;
                    let fertig = pruefe_liste(teil, false, a.referenz(), id, &pruefen)?;
                    if fertig || pruefe_referenz(erste, a.referenz(), id)? {
                        treffer(erste, teil, a.referenz()).map_err(|_| KONFLIKT)?;
                    }
                    Ok(())
                },
            )
        },
        a.referenz(),
        id,
        pruefen,
    )?;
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

fn pruefe_status(
    teil: &[Orders],
    echo: &OrderData,
    zustand: KontoStatus,
) -> Result<(), Brokerausfall> {
    if let Some(Orders::OrderStatus(s)) = teil.last()
        && statuskonflikt(s, echo, zustand)
    {
        return Err(KONFLIKT);
    }
    Ok(())
}

fn wachsender_bestand(
    mut grenzen: impl FnMut(u64) -> Result<(), Brokerausfall>,
) -> impl FnMut(u64) -> Result<(), Brokerausfall> {
    let mut hoch = 0;
    move |n| {
        if n < hoch {
            return Err(KONFLIKT);
        }
        grenzen(n)?;
        hoch = n;
        Ok(())
    }
}

fn schutzauszug(
    client: &Client,
    konto: &str,
    echo: &OrderData,
    zustand: KontoStatus,
    reserve: Cent,
    grenzen: &mut impl FnMut(u64) -> Result<(), Brokerausfall>,
    pruefen: &impl Fn(&OrderData) -> Result<(), Brokerausfall>,
) -> Result<Auszug, Brokerausfall> {
    let (salden, positionen) =
        crate::ibkr::schutzkonto(client, konto, echo.contract.contract_id, reserve, grenzen)?;
    let abo = client.all_open_orders().map_err(|_| AUSFALL)?;
    let roh = schutzliste(
        |rest| abo.next_timeout(rest),
        |rest| abo.collect_to_end_within(rest),
        |teil| {
            pruefe_status(teil, echo, zustand)?;
            if let Some(Orders::OrderData(o)) = teil.last() {
                if zustand != KontoStatus::Offen {
                    return Err(KONFLIKT);
                }
                if o.order.perm_id != echo.order.perm_id
                    || o.order.order_ref != echo.order.order_ref
                    || o.contract.contract_id != echo.contract.contract_id
                    || o.order_id != echo.order_id
                    || o.order.client_id != echo.order.client_id
                {
                    return Err(KONFLIKT);
                }
                pruefen(o)?;
            }
            if pruefe_referenz(
                teil,
                &echo.order.order_ref,
                Some(u64::try_from(echo.order.perm_id).map_err(|_| KONFLIKT)?),
            )? {
                treffer(teil, &[], &echo.order.order_ref).map_err(|_| KONFLIKT)?;
            }
            Ok(())
        },
    )?;
    Ok(Auszug {
        salden,
        positionen,
        orders: schutzorders(Ok(roh), konto)?,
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
        if !ist.orders.is_empty() {
            pruefe_orders(&ist.orders, zustand, echo, stueck).map_err(|_| KONFLIKT)?;
        }
        kontostand(&ist, echo.contract.contract_id, reserve).map_err(|_| KONFLIKT)?;
        Ok(ist)
    };
    let vorher = abruf()?;
    let ist = abruf()?;
    if ist
        .positionen
        .get(&echo.contract.contract_id)
        .copied()
        .unwrap_or_default()
        < vorher
            .positionen
            .get(&echo.contract.contract_id)
            .copied()
            .unwrap_or_default()
    {
        return Err(KONFLIKT);
    }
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
    pub fn schutzkontrakt(&self) -> Result<kursprobe::Kontraktbeleg, Brokerausfall> {
        let papier = Bereich::<Papier>::laden(self.daten).map_err(|_| KONFLIKT)?;
        self.konto_pruefen()?;
        kursprobe::schutzkontrakt(self.client, &papier, &self.auftrag.isin, self.a.kontrakt())
    }
    pub fn konto_pruefen(&self) -> Result<(), Brokerausfall> {
        identitaet::schutzcash(self.client, self.daten, self.b)
    }
    pub fn schutzsaldo(
        &self,
        grenzen: impl FnMut(u64) -> Result<(), Brokerausfall>,
        pruefen: impl Fn(&OrderData) -> Result<(), Brokerausfall>,
    ) -> Result<Kontoauszug, Brokerausfall> {
        let konto = self.b.konto();
        let reserve = self
            .stand
            .echte_reserve(konto)
            .ok()
            .flatten()
            .ok_or(Brokerausfall::Unvollstaendig)?;
        let mut grenzen = wachsender_bestand(grenzen);
        schutzpaar(
            || {
                schutzauszug(
                    self.client,
                    konto,
                    &self.echo,
                    self.zustand,
                    reserve,
                    &mut grenzen,
                    &pruefen,
                )
            },
            self.zustand,
            &self.echo,
            self.auftrag.stueck,
            reserve,
        )
    }

    fn zuordnen(
        &self,
        alle: Vec<Fuellung>,
        vollstaendig: bool,
    ) -> Result<Vec<depot_journal::ibkr_auftrag::Ausfuehrungsnachweis>, Brokerausfall> {
        let mut eigene = Vec::new();
        let mut fehlt = false;
        for f in alle {
            if eigene_fuellung(&f, &self.echo, self.auftrag.richtung)? {
                eigene.push(f.beleg);
            } else if !self.stand.echtteil_passt(
                self.b.konto(),
                &f.referenz,
                f.broker_id,
                f.kontrakt,
                f.richtung,
                &f.beleg,
            ) {
                return Err(KONFLIKT);
            } else {
                fehlt |= f.beleg.gebuehr.is_none();
            }
        }
        if vollstaendig && fehlt {
            return Err(AUSFALL);
        }
        Ok(eigene)
    }

    fn ausfuehrungsbelege(
        &self,
        versatz: i64,
        mut sichern: impl FnMut(
            &[depot_journal::ibkr_auftrag::Ausfuehrungsnachweis],
            bool,
            Option<(&str, Cent)>,
        ) -> Result<(), Brokerausfall>,
    ) -> Result<Vec<Fuellung>, Brokerausfall> {
        let client = self.client;
        let konto = self.b.konto();
        let abo = client
            .executions(ExecutionFilter {
                account_code: konto.into(),
                ..ExecutionFilter::default()
            })
            .map_err(|_| AUSFALL)?;
        let antwort = schutzliste(
            |rest| abo.next_timeout(rest),
            |rest| abo.collect_to_end_within(rest),
            |teil| {
                let daten = teilfuellungen(konto, teil, versatz, crate::jetzt())?;
                let provision = match teil.last() {
                    Some(ibapi::orders::Executions::CommissionReport(g)) => Some((
                        g.execution_id.as_str(),
                        crate::ibkr::eurocent(&g.commission.to_string()).ok_or(KONFLIKT)?,
                    )),
                    _ => None,
                };
                sichern(&self.zuordnen(daten, false)?, false, provision)
            },
        )?;
        let alle = super::fuellstand(konto, &antwort, versatz, None, true).map_err(|_| KONFLIKT)?;
        sichern(&self.zuordnen(alle, false)?, true, None)?;
        super::fuellstand(konto, &antwort, versatz, None, true).map_err(|_| KONFLIKT)
    }

    pub fn beleg(
        self,
        grenzen: std::ops::RangeInclusive<u64>,
        sichern: impl FnMut(
            &[depot_journal::ibkr_auftrag::Ausfuehrungsnachweis],
            bool,
            Option<(&str, Cent)>,
        ) -> Result<(), Brokerausfall>,
        pruefen: impl Fn(&OrderData) -> Result<(), Brokerausfall>,
    ) -> Result<Brokerorder, Brokerausfall> {
        let client = self.client;
        let konto = self.b.konto();
        let reserve = self
            .stand
            .echte_reserve(konto)
            .map_err(|_| KONFLIKT)?
            .ok_or(KONFLIKT)?;
        self.konto_pruefen()?;
        let uhr = || Uhrprobe::messen(crate::jetzt, || gateway_uhr(client).map_err(|_| AUSFALL));
        let start = uhr()?;
        let versatz = super::gateway_versatz(client).map_err(|_| AUSFALL)?;
        let mut bestand = wachsender_bestand(|n| {
            if grenzen.contains(&n) {
                Ok(())
            } else {
                Err(KONFLIKT)
            }
        });
        let mut lesen = || {
            schutzauszug(
                client,
                konto,
                &self.echo,
                self.zustand,
                reserve,
                &mut bestand,
                &pruefen,
            )
        };
        let vorher = lesen()?;
        let alle = self.ausfuehrungsbelege(versatz, sichern)?;
        let letzte = alle.iter().map(|f| f.beleg.zeit).max();
        let ausfuehrungen = self.zuordnen(alle, true)?;
        let ist = lesen()?;
        let ende = uhr()?;
        schutzzeit(start, ende, letzte, client.is_connected())?;
        if vorher != ist {
            return Err(AUSFALL);
        }
        let Self {
            echo,
            zustand,
            a,
            auftrag,
            ..
        } = self;
        let id = echo.contract.contract_id;
        let kontrakt = u64::try_from(id).map_err(|_| KONFLIKT)?;
        let broker_id = u64::try_from(echo.order.perm_id).map_err(|_| KONFLIKT)?;
        let mut auszug = kontostand(&ist, id, reserve).map_err(|_| KONFLIKT)?;
        if zustand == KontoStatus::Offen && ist.orders.is_empty() {
            return Err(AUSFALL);
        }
        pruefe_orders(&ist.orders, zustand, &echo, auftrag.stueck).map_err(|_| KONFLIKT)?;
        if zustand == KontoStatus::Offen {
            auszug.offene.insert(a.nr());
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

fn teilfuellungen(
    konto: &str,
    teil: &[ibapi::orders::Executions],
    versatz: i64,
    empfang: Option<Zeitpunkt>,
) -> Result<Vec<Fuellung>, Brokerausfall> {
    super::fuellstand(konto, teil, versatz, empfang, false).map_err(|_| KONFLIKT)
}

fn schutzzeit(
    start: Uhrprobe,
    ende: Uhrprobe,
    letzte: Option<Zeitpunkt>,
    verbunden: bool,
) -> Result<(), Brokerausfall> {
    ende.abschluss(start.gateway, letzte, verbunden)?;
    start.bestaetigt()?;
    Ok(())
}

fn eigene_fuellung(
    f: &Fuellung,
    echo: &OrderData,
    richtung: depot_regelwerk::Richtung,
) -> Result<bool, Brokerausfall> {
    let gleich = u64::try_from(echo.order.perm_id) == Ok(f.broker_id);
    if gleich != (f.referenz == echo.order.order_ref)
        || (gleich
            && (u64::try_from(echo.contract.contract_id) != Ok(f.kontrakt)
                || f.richtung != richtung))
    {
        return Err(KONFLIKT);
    }
    Ok(gleich)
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
                orderfund(Ok(offen), |_| Ok(erledigt), "A", Some(4711), |_| Ok(())),
                Err(Brokerausfall::Unvollstaendig)
            ));
        }
        for offen in [Err(AUSFALL), Ok(vec![])] {
            assert!(matches!(
                orderfund(offen, |_| Ok(vec![]), "A", Some(4711), |_| Ok(())),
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
    fn zeit_und_verbindung_ohne_und_mit_widerspruch() -> Result<(), &'static str> {
        let a = Zeitpunkt::aus_sekunden(1_793_613_600).ok_or("Tag")?;
        let b = Zeitpunkt::aus_sekunden(1_793_700_000).ok_or("Folgetag")?;
        let probe = |gateway, lokal| Uhrprobe {
            gateway,
            vorher: lokal,
            nachher: lokal,
        };
        let pruefe = |start, ende, letzte, lokal, verbunden| {
            schutzzeit(
                probe(start, Some(start)),
                probe(ende, lokal),
                letzte,
                verbunden,
            )
        };
        assert_eq!(pruefe(a, a, None, Some(a), true), Ok(()));
        assert_eq!(pruefe(a, a, None, Some(a), false), Err(AUSFALL));
        assert_eq!(pruefe(a, b, None, Some(b), true), Err(AUSFALL));
        assert_eq!(pruefe(a, a, None, Some(b), true), Err(AUSFALL));
        assert_eq!(pruefe(a, a, None, None, true), Err(AUSFALL));
        assert_eq!(pruefe(b, a, None, None, false), Err(KONFLIKT));
        assert_eq!(pruefe(a, a, Some(b), None, false), Err(KONFLIKT));
        let spaeter = Zeitpunkt::aus_sekunden(1_793_614_200).ok_or("Später")?;
        assert_eq!(pruefe(a, spaeter, None, Some(a), true), Err(AUSFALL));
        assert_eq!(
            pruefe(a, a, Some(spaeter), Some(spaeter), true),
            Err(KONFLIKT)
        );
        assert_eq!(pruefe(a, a, Some(spaeter), Some(a), false), Err(KONFLIKT));
        assert_eq!(
            schutzzeit(
                probe(a, Some(spaeter)),
                probe(spaeter, Some(spaeter)),
                None,
                true
            ),
            Err(AUSFALL)
        );
        Ok(())
    }

    #[test]
    fn orderdaten_auch_ohne_status() {
        assert!(matches!(
            orderfund(
                Ok(vec![roh("A")]),
                |_| Ok(vec![]),
                "A",
                Some(4711),
                |_| Ok(())
            ),
            Ok((_, KontoStatus::Offen))
        ));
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
                |_| {
                    abgerufen = true;
                    Err(AUSFALL)
                },
                "A",
                Some(4711),
                |_| Ok(()),
            );
            assert_eq!(befund.err(), Some(erwartet));
            assert_eq!(abgerufen, referenz == "A");
        }
    }

    #[test]
    fn kontrakt_oder_konto_vor_timeout_der_zweiten_liste() {
        for (konto, id) in [("U1", 124), ("U2", 123)] {
            let mut gelesen = false;
            let r = orderfund(
                Ok(vec![roh("A")]),
                |_| {
                    gelesen = true;
                    Err(AUSFALL)
                },
                "A",
                Some(4711),
                |o| bindung(o, konto, Some(id)),
            );
            assert_eq!(r.err(), Some(KONFLIKT));
            assert!(!gelesen);
        }
    }
    #[test]
    fn widerspruch_im_teilabruf() {
        let mut zeilen = [Ok(ibapi::subscriptions::SubscriptionItem::Data(roh("A")))].into_iter();
        let r = schutzliste(
            |_| zeilen.next(),
            |_| Err(ibapi::Error::Timeout),
            |teil| {
                pruefe_liste(teil, true, "A", Some(4711), &|o| {
                    bindung(o, "U1", Some(124))
                })
                .map(|_| ())
            },
        );
        assert_eq!(r.err(), Some(KONFLIKT));
    }
    #[test]
    fn folgeabruf_bindet_auch_status_vor_orderdaten() {
        for perm_id in [4711, 4712] {
            for status in [OrderStatusKind::Submitted, OrderStatusKind::Filled] {
                let mut daten = [Ok(ibapi::subscriptions::SubscriptionItem::Data(
                    Orders::OrderStatus(ibapi::orders::OrderStatus {
                        order_id: 17,
                        client_id: 357,
                        perm_id,
                        status,
                        ..ibapi::orders::OrderStatus::default()
                    }),
                ))]
                .into_iter();
                let r = schutzliste(
                    |_| daten.next(),
                    |_| Err(ibapi::Error::Timeout),
                    |teil| folgekennung(teil, Some(4711), Some((357, 17))),
                );
                assert_eq!(
                    r.err(),
                    Some(if perm_id == 4711 { AUSFALL } else { KONFLIKT })
                );
            }
        }
    }
    #[test]
    fn wechsel_gefuellt_bleibt_an_erste_kennung_gebunden() {
        for perm_id in [4711, 4712] {
            let mut o = echo("A", OrderStatusKind::Filled);
            if let Orders::OrderData(d) = &mut o {
                d.order.perm_id = perm_id;
            }
            let r = orderfund(Ok(vec![]), |_| Ok(vec![o]), "A", Some(4711), |_| Ok(()));
            assert_eq!(r.err(), (perm_id != 4711).then_some(KONFLIKT));
        }
    }
    #[test]
    fn status_ohne_orderdaten_vor_timeout() -> Result<(), &'static str> {
        let Orders::OrderData(mut o) = roh("A") else {
            return Err("Echo");
        };
        o.order_id = 17;
        o.order.client_id = 357;
        for perm_id in [4711, 4712] {
            let mut daten = [Ok(ibapi::subscriptions::SubscriptionItem::Data(
                Orders::OrderStatus(ibapi::orders::OrderStatus {
                    order_id: 17,
                    client_id: 357,
                    perm_id,
                    status: OrderStatusKind::Submitted,
                    ..ibapi::orders::OrderStatus::default()
                }),
            ))]
            .into_iter();
            let r = schutzliste(
                |_| daten.next(),
                |_| Err(ibapi::Error::Timeout),
                |teil| pruefe_status(teil, &o, KontoStatus::Offen),
            );
            assert_eq!(
                r.err(),
                Some(if perm_id == 4711 { AUSFALL } else { KONFLIKT })
            );
        }
        Ok(())
    }
    #[test]
    fn bestand_vor_zweitem_orderabruf() {
        for n in [4, 6, 7] {
            let mut pruefe = wachsender_bestand(|n| if n <= 10 { Ok(()) } else { Err(KONFLIKT) });
            let r = pruefe(6)
                .and_then(|()| pruefe(n))
                .and(Err::<(), _>(AUSFALL));
            assert_eq!(r, Err(if n < 6 { KONFLIKT } else { AUSFALL }));
        }
    }
    #[test]
    fn ausfuehrung_vor_abriss() -> Result<(), &'static str> {
        use ibapi::orders::{ExecutionData, ExecutionSide, Executions};
        let Orders::OrderData(o) = roh("A") else {
            return Err("Echo");
        };
        let jetzt = Zeitpunkt::lies("2026-12-07T12:01:00Z").ok_or("Zeit")?;
        for (referenz, zeit, erwartet) in [
            ("A", "20261207-12:01:00", AUSFALL),
            ("B", "20261207-12:01:00", KONFLIKT),
            ("A", "20261207-12:01:01", KONFLIKT),
        ] {
            let mut d = ExecutionData::default();
            d.contract.currency = "EUR".into();
            d.contract.contract_id = 123;
            let e = &mut d.execution;
            e.account_number = "U1".into();
            e.execution_id = "test.1.01".into();
            e.order_reference = referenz.into();
            e.perm_id = 4711;
            e.time = zeit.into();
            e.exchange = "IBIS".into();
            e.side = ExecutionSide::Bought;
            e.shares = 2.0;
            e.price = 110.25;
            let mut daten = [Ok(ibapi::subscriptions::SubscriptionItem::Data(
                Executions::ExecutionData(d),
            ))]
            .into_iter();
            let r = schutzliste(
                |_| daten.next(),
                |_| Err(ibapi::Error::Timeout),
                |teil| {
                    for f in teilfuellungen("U1", teil, 0, Some(jetzt))? {
                        eigene_fuellung(&f, &o, depot_regelwerk::Richtung::Kauf)?;
                    }
                    Ok(())
                },
            );
            assert_eq!(r.err(), Some(erwartet));
        }
        Ok(())
    }
    #[test]
    fn schutzsaldo_stabil_falsche_referenz_ist_kein_abrufausfall() -> Result<(), &'static str> {
        let (mut o, zustand) = treffer(&[echo("A", OrderStatusKind::Submitted)], &[], "A")?;
        o.order.perm_id = 4711;
        o.contract.contract_id = 123;
        o.order.action = ibapi::orders::Action::Buy;
        let auszug = |referenz: &str| -> Result<Auszug, Brokerausfall> {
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
        for fall in 0..6 {
            let mut a = auszug("A").map_err(|_| "Auszug")?;
            let o1 = a.orders.first_mut().ok_or("Order")?;
            match fall {
                0 => o1.kontrakt = 124,
                1 => o1.richtung = "Verkauf",
                2 => o1.stueck = 9,
                3 => {
                    a.positionen.insert(124, 1);
                }
                4 => a.salden.gesamt = Cent(-1),
                _ => o1.referenz = "B".into(),
            }
            let mut einmal = Some(a);
            assert_eq!(
                schutzpaar(|| einmal.take().ok_or(AUSFALL), zustand, &o, 10, Cent(0)).err(),
                Some(KONFLIKT)
            );
        }
        assert_eq!(
            schutzpaar(
                || {
                    let mut a = auszug("A")?;
                    a.orders.clear();
                    Ok(a)
                },
                zustand,
                &o,
                10,
                Cent(0)
            )
            .err(),
            Some(AUSFALL)
        );
        for (mut n, danach, fehler) in [(4, 6, AUSFALL), (6, 4, KONFLIKT)] {
            assert_eq!(
                schutzpaar(
                    || {
                        let mut a = auszug("A")?;
                        a.positionen.insert(123, n);
                        n = danach;
                        Ok(a)
                    },
                    zustand,
                    &o,
                    10,
                    Cent(0)
                )
                .err(),
                Some(fehler)
            );
        }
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
