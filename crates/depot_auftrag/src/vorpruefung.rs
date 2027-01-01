//! Belegt Konto, Kontrakt und Kurse vor einem C2-Papierauftrag.

use std::time::{Duration, Instant};

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{Brokerausfall, Kontrakt, Uhrprobe, Vorpruefung};
use depot_journal::ibkr_kontobestaetigung;
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Boerse, Datum, Grenzen, Isin, Preis, Zeitpunkt};
use depot_sammler::ibkr::kursprobe::pruefe_kontrakt;
use depot_sammler::ibkr::leerstand;
use depot_sammler::ibkr::pilotstand::exakt_papierkonto;
use ibapi::Client;
use ibapi::contracts::{Contract, ContractDetails, tick_types::TickType};
use ibapi::market_data::{MarketDataType, realtime::TickTypes};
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

fn exakter_kurs(preis: f64) -> Result<Preis, Brokerausfall> {
    Preis::lies_euro(&preis.to_string())
        .filter(|wert| *wert > Preis::NULL)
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
    geld: Option<Preis>,
    brief: Option<Preis>,
    letzter: Option<Preis>,
    schluss: Option<Preis>,
    handelszeit: Option<Zeitpunkt>,
}

#[derive(Debug, PartialEq, Eq)]
struct Kurse {
    geld: Preis,
    brief: Preis,
    letzter: Preis,
    schluss: Preis,
    handelszeit: Zeitpunkt,
}

impl Schnappschuss {
    fn verarbeite(&mut self, tick: TickTypes) -> Result<Option<Kurse>, Brokerausfall> {
        match tick {
            TickTypes::SnapshotEnd => self.vollstaendig().map(Some),
            tick => self.melde(tick).map(|()| None),
        }
    }

    fn preis(&mut self, tick: &TickType, preis: f64) -> Result<(), Brokerausfall> {
        match tick {
            TickType::DelayedBid => merke_eindeutig(&mut self.geld, exakter_kurs(preis)?),
            TickType::DelayedAsk => merke_eindeutig(&mut self.brief, exakter_kurs(preis)?),
            TickType::DelayedLast => merke_eindeutig(&mut self.letzter, exakter_kurs(preis)?),
            TickType::DelayedClose => merke_eindeutig(&mut self.schluss, exakter_kurs(preis)?),
            TickType::Bid | TickType::Ask | TickType::Last | TickType::Close => Err(DATEN),
            _ => Ok(()),
        }?;
        if matches!((self.geld,self.brief),(Some(g),Some(b)) if g>b) {
            return Err(DATEN);
        }
        Ok(())
    }

    fn melde(&mut self, tick: TickTypes) -> Result<(), Brokerausfall> {
        match tick {
            TickTypes::MarketDataType(MarketDataType::Delayed) => {
                merke_eindeutig(&mut self.typ, MarketDataType::Delayed)
            }
            TickTypes::MarketDataType(_) => Err(DATEN),
            TickTypes::Price(preis) => self.preis(&preis.tick_type, preis.price),
            TickTypes::PriceSize(preis) => self.preis(&preis.price_tick_type, preis.price),
            TickTypes::String(text) if text.tick_type == TickType::DelayedLastTimestamp => {
                let sekunden = text.value.parse().map_err(|_| DATEN)?;
                let zeit = Zeitpunkt::aus_sekunden(sekunden).ok_or(DATEN)?;
                merke_eindeutig(&mut self.handelszeit, zeit)
            }
            TickTypes::String(text) if text.tick_type == TickType::LastTimestamp => Err(DATEN),
            TickTypes::Generic(tick)
                if tick.tick_type == TickType::Halted
                    || (tick.tick_type == TickType::DelayedHalted
                        && tick.value.partial_cmp(&0.0) != Some(std::cmp::Ordering::Equal)) =>
            {
                Err(DATEN)
            }
            _ => Ok(()),
        }
    }

    fn schutzteil(
        &self,
        lokal: Option<Zeitpunkt>,
        paar: Kontraktpaar<'_>,
    ) -> Result<(), Brokerausfall> {
        if self.handelszeit.zip(lokal).is_some_and(|(zeit, jetzt)| {
            zeit > jetzt || (frisch(zeit, jetzt) && sitzungszeit(paar, zeit).is_none())
        }) || !Kontrakt::teilkurse_passen(self.geld, self.brief, self.letzter, self.schluss)
        {
            return Err(DATEN);
        }
        Ok(())
    }

    fn vollstaendig(&self) -> Result<Kurse, Brokerausfall> {
        if self.typ != Some(MarketDataType::Delayed) {
            return Err(DATEN);
        }
        if matches!((self.geld, self.brief), (Some(geld), Some(brief)) if geld > brief) {
            return Err(DATEN);
        }
        // Nur ein ansonsten vollständiger Snapshot kann einen Reststorno begründen.
        let letzter = self.letzter.ok_or(DATEN)?;
        let handelszeit = self.handelszeit.ok_or(DATEN)?;
        let schluss = self.schluss.ok_or(Brokerausfall::VortagesschlussFehlt)?;
        let geld = self.geld.ok_or(Brokerausfall::GeldOderBriefkursFehlt)?;
        let brief = self.brief.ok_or(Brokerausfall::GeldOderBriefkursFehlt)?;
        Ok(Kurse {
            geld,
            brief,
            letzter,
            schluss,
            handelszeit,
        })
    }
}

fn verzoegerte_kurse(
    client: &Client,
    kontrakt: &Contract,
    mut teil: impl FnMut(&Schnappschuss) -> Result<(), Brokerausfall>,
) -> Result<Kurse, Brokerausfall> {
    client
        .switch_market_data_type(MarketDataType::Delayed)
        .map_err(|_| GATEWAY)?;
    // Ein regulärer Snapshot wie bei der lesenden Kursprobe. Alle Kurse stammen aus dieser Anfrage.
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
            Some(Ok(SubscriptionItem::Data(tick))) => {
                if let Some(kurse) = erfasst.verarbeite(tick)? {
                    return Ok(kurse);
                }
                teil(&erfasst)?;
            }
            Some(Ok(SubscriptionItem::Notice(hinweis))) if hinweis.code == 10_167 => {}
            Some(Ok(SubscriptionItem::Notice(_))) => return Err(DATEN),
            Some(Err(_)) | None => return Err(GATEWAY),
        }
    }
}

fn frisch(zeit: Zeitpunkt, gateway: Zeitpunkt) -> bool {
    zeit.frankfurt_tag() == gateway.frankfurt_tag()
        && gateway
            .sekunden_seit(zeit)
            .is_some_and(|alter| (0..=Grenzen::standard().kurs_hoechstalter_s()).contains(&alter))
}

// Bei AEB gilt zusätzlich der in dieser Sitzung vom Sammler geprüfte
// Xetra-Beleg. Kursabruf und Versand verwenden immer den SMART-Vertrag.
pub(crate) type Kontraktpaar<'a> = (&'a ContractDetails, Option<&'a ContractDetails>);

fn platz_passt((smart, direkt): Kontraktpaar<'_>) -> bool {
    match (smart.contract.primary_exchange.0.as_str(), direkt) {
        ("IBIS" | "IBIS2", None) => true,
        ("AEB", Some(d)) => {
            let platz = d.contract.exchange.0.as_str();
            matches!(platz, "IBIS" | "IBIS2")
                && smart.contract.exchange.0 == "SMART"
                && smart.valid_exchanges.iter().any(|p| p == platz)
                && d.contract.primary_exchange.0 == "AEB"
                && d.contract.contract_id == smart.contract.contract_id
                && d.contract.contract_id > 0
        }
        _ => false,
    }
}

fn sitzungszeit((smart, direkt): Kontraktpaar<'_>, zeit: Zeitpunkt) -> Option<()> {
    in_broker_sitzung(smart, zeit)?;
    if let Some(d) = direkt {
        in_broker_sitzung(d, zeit)?;
    }
    Some(())
}

fn kursbeginn(paar: Kontraktpaar<'_>, probe: Uhrprobe) -> Result<Zeitpunkt, Brokerausfall> {
    probe.bestaetigt()?;
    sitzungszeit(paar, probe.gateway).ok_or(DATEN)?;
    Ok(probe.gateway)
}

fn echtkursabruf(
    empfangen: Option<Zeitpunkt>,
    abruf: Result<Kurse, Brokerausfall>,
    beginn: Zeitpunkt,
    uhr: impl FnOnce() -> Result<(Uhrprobe, bool), Brokerausfall>,
) -> Result<(Kurse, Zeitpunkt), Brokerausfall> {
    // Nur eine abgeschlossene Kurslücke darf bis zur Stornoentscheidung gelangen.
    match abruf {
        Err(GATEWAY) if empfangen.is_some() => {}
        Ok(_)
        | Err(Brokerausfall::GeldOderBriefkursFehlt | Brokerausfall::VortagesschlussFehlt) => {}
        Err(e) => return Err(e),
    }
    let (probe, verbunden) = uhr()?;
    let ende = probe.gateway;
    let lokal = probe.abschluss(
        beginn,
        empfangen.max(abruf.as_ref().ok().map(|k| k.handelszeit)),
        verbunden,
    )?;
    let k = abruf?;
    let aktuell = frisch(k.handelszeit, ende);
    if aktuell != frisch(k.handelszeit, lokal) {
        return Err(GATEWAY);
    }
    // Nach Ablauf der bestehenden Frist liegt kein aktueller Kurs vor.
    if !aktuell {
        return Err(Brokerausfall::GeldOderBriefkursFehlt);
    }
    Ok((k, ende))
}

#[cfg(test)]
fn gleich(t: Zeitpunkt) -> Uhrprobe {
    Uhrprobe {
        vorher: Some(t),
        nachher: Some(t),
        gateway: t,
    }
}

#[cfg(test)]
pub(crate) fn kursprobe(
    geld: f64,
    brief: Option<f64>,
    alter: i64,
    verbunden: bool,
) -> Result<(), Brokerausfall> {
    let zeit = Zeitpunkt::aus_sekunden(1_796_721_000).ok_or(DATEN)?;
    let stand = Schnappschuss {
        typ: Some(MarketDataType::Delayed),
        geld: Some(exakter_kurs(geld)?),
        brief: brief.map(exakter_kurs).transpose()?,
        schluss: Some(exakter_kurs(100.0)?),
        letzter: Some(exakter_kurs(100.0)?),
        handelszeit: Some(zeit),
    };
    let ende = zeit
        .sekunden()
        .checked_add(alter)
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or(DATEN)?;
    echtkursabruf(stand.handelszeit, stand.vollstaendig(), ende, || {
        Ok((gleich(ende), verbunden))
    })
    .map(|_| ())
}

pub(crate) fn echtkurse(
    client: &Client,
    paar: Kontraktpaar<'_>,
) -> Result<(Kontrakt, Contract), Brokerausfall> {
    let details = paar.0;
    let mut kon = details.contract.clone();
    if !platz_passt(paar)
        || !details.valid_exchanges.iter().any(|wert| wert == "SMART")
        || !details.order_types.iter().any(|wert| wert == "LMT")
        || details.agg_group < 0
    {
        return Err(DATEN);
    }
    kon.exchange = "SMART".into();
    if !super::versand::handelskontrakt(&kon) {
        return Err(DATEN);
    }
    let uhr = || {
        Uhrprobe::messen(depot_sammler::jetzt, || {
            gateway_uhr(client).map_err(|_| GATEWAY)
        })
    };
    let beginn = kursbeginn(paar, uhr()?)?;
    // Der Zeitbeleg gehört zum Strom, auch ohne vollständiges Kurspaket.
    let mut empfangen = None;
    let abruf = verzoegerte_kurse(client, &kon, |teil| {
        empfangen = teil.handelszeit;
        teil.schutzteil(depot_sammler::jetzt(), paar)
    });
    let (k, ende) = echtkursabruf(empfangen, abruf, beginn, || {
        Ok((uhr()?, client.is_connected()))
    })?;
    sitzungszeit(paar, ende).ok_or(DATEN)?;
    sitzungszeit(paar, k.handelszeit).ok_or(DATEN)?;
    let beleg = Kontrakt {
        id: u64::try_from(kon.contract_id).map_err(|_| DATEN)?,
        isin: Isin::neu(LANGFRIST.etf_isin).map_err(|_| DATEN)?,
        waehrung: kon.currency.0.clone(),
        routing: LANGFRIST.routing.into(),
        fortlaufender_handel: true,
        letzter_kurs: k.letzter,
        vortagesschluss: k.schluss,
        geld: k.geld,
        brief: k.brief,
        abruf: k.handelszeit,
    };
    if !beleg.markt_passt(ende) {
        return Err(DATEN);
    }
    Ok((beleg, kon))
}

fn boersenbefund(platz: &str) -> &'static str {
    match platz {
        "" => "EUNL-Primärbörse fehlt.",
        "IBIS" | "IBIS2" | "AEB" => "SMART, Limitorder oder Handelsgruppe nicht bestätigt.",
        _ => "EUNL-Primärbörse weicht von IBIS und IBIS2 ab.",
    }
}

// Für den Vorschlag reichen Kurse und Bestand. Nur die Auftragsstelle erhält
// einen vollständigen Nachweis, mit frischen Kursen in derselben Sitzung.
pub(crate) fn vorschlagskurse(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
    jetzt: Zeitpunkt,
    schritt: &mut &'static str,
) -> Result<Kontrakt, Brokerausfall> {
    let (kurse, _, ()) = markt_mit_pruefung(client, papier, isin, jetzt, schritt, |_| {
        leerstand(client, papier, None).map(|_| ())
    })?;
    Ok(kurse)
}

pub(crate) fn vorpruefen(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
    jetzt: Zeitpunkt,
    befund: &mut Option<&'static str>,
) -> Result<(Vorpruefung, Contract), Brokerausfall> {
    let (kontrakt, vertrag, nachweis) =
        markt_mit_pruefung(client, papier, isin, jetzt, &mut "", |tag| {
            leerstand(client, papier, Some(tag)).inspect_err(|grund| *befund = Some(*grund))
        })?;
    let (auszug, abgerechnet, verfuegbar) = nachweis.ok_or(DATEN)?;
    Ok((
        Vorpruefung {
            konto: papier.konto().into(),
            papier: true,
            waehrung: LANGFRIST.waehrung.into(),
            tarif: LANGFRIST.tarif.into(),
            aktien_etf_rechte: true,
            auszug,
            abgerechnet: Some(abgerechnet),
            verfuegbar: Some(verfuegbar),
            kontrakt,
        },
        vertrag,
    ))
}

fn markt_mit_pruefung<T>(
    client: &Client,
    papier: &Bereich<Papier>,
    isin: &Isin,
    jetzt: Zeitpunkt,
    schritt: &mut &'static str,
    pruefen: impl FnOnce(Datum) -> Result<T, &'static str>,
) -> Result<(Kontrakt, Contract, T), Brokerausfall> {
    *schritt = "Kontobestätigung, Papierkonto oder Gateway-Zeit nicht belegt.";
    let tag = jetzt.frankfurt_tag().ok_or(DATEN)?;
    let profil = ibkr_kontobestaetigung::lesen(papier).map_err(|_| DATEN)?;
    profil.filter(|beleg| *beleg <= tag).ok_or(DATEN)?;
    exakt_papierkonto(client, papier).map_err(|_| DATEN)?;
    let gateway_beginn = gateway_uhr(client)?;
    *schritt = "EUNL-Kontrakt nicht eindeutig belegt.";
    let beleg = pruefe_kontrakt(client, papier, isin).map_err(|grund| {
        if grund.starts_with("EUNL · AEB · ") {
            *schritt = grund;
        }
        DATEN
    })?;
    let paar = beleg.paar();
    let details = paar.0;
    let kon = &details.contract;
    *schritt = boersenbefund(&kon.primary_exchange.0);
    if !platz_passt(paar)
        || !details.valid_exchanges.iter().any(|wert| wert == "SMART")
        || !details.order_types.iter().any(|wert| wert == "LMT")
        || details.agg_group < 0
    {
        return Err(DATEN);
    }
    *schritt = "Handelszeit laut Broker nicht bestätigt.";
    sitzungszeit(paar, gateway_beginn).ok_or(DATEN)?;
    let mut kontrakt = kon.clone();
    kontrakt.exchange = "SMART".into();
    *schritt = "Verzögerte Kurse nicht vollständig belegt.";
    let kurse = verzoegerte_kurse(client, &kontrakt, |_| Ok(()))?;
    // Der Sammler liefert feste Diagnosemeldungen ohne Kontodaten oder Broker-Freitext.
    let befund = pruefen(tag).map_err(|grund| {
        *schritt = grund;
        DATEN
    })?;
    *schritt = "Zeit, Kursalter oder verfügbares Guthaben nicht bestätigt.";
    let gateway_ende = gateway_uhr(client)?;
    if !client.is_connected()
        || gateway_beginn > gateway_ende
        || gateway_beginn.frankfurt_tag() != Some(tag)
        || gateway_ende.frankfurt_tag() != Some(tag)
        || !frisch(kurse.handelszeit, gateway_ende)
    {
        return Err(DATEN);
    }
    *schritt = "Handelszeit oder Kurszeit außerhalb der bestätigten Sitzung.";
    sitzungszeit(paar, gateway_ende).ok_or(DATEN)?;
    sitzungszeit(paar, kurse.handelszeit).ok_or(DATEN)?;
    Ok((
        Kontrakt {
            id: u64::try_from(kontrakt.contract_id).map_err(|_| DATEN)?,
            isin: isin.clone(),
            waehrung: kontrakt.currency.0.clone(),
            routing: LANGFRIST.routing.into(),
            fortlaufender_handel: true,
            letzter_kurs: kurse.letzter,
            vortagesschluss: kurse.schluss,
            geld: kurse.geld,
            brief: kurse.brief,
            // Tick 88 nennt die Handelszeit des letzten Kurses, keine eigene Zeit je Quote.
            abruf: kurse.handelszeit,
        },
        kontrakt,
        befund,
    ))
}

#[test]
fn kurswiderspruch_vor_abriss() -> Result<(), Brokerausfall> {
    let mut s = Schnappschuss::default();
    s.preis(&TickType::DelayedAsk, 100.0)?;
    assert_eq!(s.preis(&TickType::DelayedBid, 101.0), Err(DATEN));
    assert_eq!(kursprobe(100.0, Some(100.0), -1, false), Err(DATEN));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::market_data::realtime::{TickPrice, TickString};

    #[test]
    fn primaerboerse_allein_oder_liste_reicht_bei_aeb_nicht() {
        let mut smart = ContractDetails::default();
        smart.contract.contract_id = 100_292_038;
        smart.contract.primary_exchange = "AEB".into();
        smart.contract.exchange = "SMART".into();
        smart.valid_exchanges = vec!["SMART".into(), "IBIS2".into()];
        let mut direkt = smart.clone();
        assert!(!platz_passt((&smart, None)));
        assert!(!platz_passt((&smart, Some(&direkt))));
        direkt.contract.exchange = "IBIS2".into();
        assert!(platz_passt((&smart, Some(&direkt))));
        direkt.contract.contract_id += 1;
        assert!(!platz_passt((&smart, Some(&direkt))));
        smart.contract.primary_exchange = "LSEETF".into();
        assert!(!platz_passt((&smart, None)));
        smart.contract.primary_exchange = "IBIS".into();
        assert!(platz_passt((&smart, None)));
    }

    #[test]
    fn primaerboerse_nicht_mit_limit_verwechseln() {
        assert!(boersenbefund("").contains("fehlt"));
        assert!(boersenbefund("LSEETF").contains("weicht"));
        for platz in ["IBIS", "IBIS2"] {
            assert!(boersenbefund(platz).contains("SMART"));
        }
    }

    #[test]
    fn widerspruch_hat_vorrang_vor_fehlendem_schluss() -> Result<(), Brokerausfall> {
        let stand = Schnappschuss {
            typ: Some(MarketDataType::Delayed),
            geld: Some(exakter_kurs(101.0)?),
            brief: Some(exakter_kurs(100.0)?),
            ..Schnappschuss::default()
        };
        assert_eq!(stand.vollstaendig(), Err(DATEN));
        Ok(())
    }

    #[test]
    fn snapshot_bewahrt_halbe_cent_und_verlangt_eindeutige_verzoegerte_kurse()
    -> Result<(), Brokerausfall> {
        let mut stand = Schnappschuss::default();
        let tick = |tick_type, preis| {
            TickTypes::Price(TickPrice {
                tick_type,
                price: preis,
                ..TickPrice::default()
            })
        };
        for ungueltig in [0.0, -0.005, f64::NAN, f64::INFINITY] {
            assert_eq!(
                stand.melde(tick(TickType::DelayedLast, ungueltig)),
                Err(DATEN)
            );
        }
        stand.melde(tick(TickType::DelayedLast, 49.925))?;
        stand.melde(tick(TickType::DelayedLast, 49.925))?;
        stand.melde(tick(TickType::DelayedBid, 49.915))?;
        assert_eq!(stand.vollstaendig(), Err(DATEN));
        stand.melde(TickTypes::String(TickString {
            tick_type: TickType::DelayedLastTimestamp,
            value: "1796721000".into(),
        }))?;
        stand.melde(TickTypes::MarketDataType(MarketDataType::Delayed))?;
        assert_eq!(
            stand.vollstaendig(),
            Err(Brokerausfall::VortagesschlussFehlt)
        );
        stand.melde(tick(TickType::DelayedClose, 49.005))?;
        assert_eq!(
            stand.vollstaendig(),
            Err(Brokerausfall::GeldOderBriefkursFehlt)
        );
        stand.melde(tick(TickType::DelayedAsk, 49.935))?;
        let erwartet = Zeitpunkt::aus_sekunden(1_796_721_000).ok_or(DATEN)?;
        assert_eq!(
            stand.vollstaendig(),
            Ok(Kurse {
                geld: Preis::aus_fein(49_915_000),
                brief: Preis::aus_fein(49_935_000),
                letzter: Preis::aus_fein(49_925_000),
                schluss: Preis::aus_fein(49_005_000),
                handelszeit: erwartet,
            })
        );
        assert_eq!(stand.melde(tick(TickType::DelayedLast, 49.93)), Err(DATEN));
        assert_eq!(stand.melde(tick(TickType::Bid, 49.915)), Err(DATEN));
        for typ in [MarketDataType::Realtime, MarketDataType::DelayedFrozen] {
            assert_eq!(stand.melde(TickTypes::MarketDataType(typ)), Err(DATEN));
        }
        Ok(())
    }

    #[test]
    fn snapshot_erhaelt_alle_preise_aus_der_eunl_kursprobe() -> Result<(), Brokerausfall> {
        let mut stand = Schnappschuss::default();
        assert_eq!(
            stand.verarbeite(TickTypes::MarketDataType(MarketDataType::Delayed)),
            Ok(None)
        );
        for (tick_type, price) in [
            (TickType::DelayedBid, 128.94),
            (TickType::DelayedAsk, 128.95),
            (TickType::DelayedLast, 128.955),
            (TickType::DelayedClose, 128.325),
        ] {
            assert_eq!(
                stand.verarbeite(TickTypes::Price(TickPrice {
                    tick_type,
                    price,
                    ..TickPrice::default()
                })),
                Ok(None)
            );
        }
        assert_eq!(stand.vollstaendig(), Err(DATEN));
        assert_eq!(
            stand.verarbeite(TickTypes::String(TickString {
                tick_type: TickType::DelayedLastTimestamp,
                value: "1796913632".into(),
            })),
            Ok(None)
        );
        assert_eq!(
            stand.verarbeite(TickTypes::SnapshotEnd),
            Ok(Some(Kurse {
                geld: Preis::aus_fein(128_940_000),
                brief: Preis::aus_fein(128_950_000),
                letzter: Preis::aus_fein(128_955_000),
                schluss: Preis::aus_fein(128_325_000),
                handelszeit: Zeitpunkt::aus_sekunden(1_796_913_632).ok_or(DATEN)?,
            }))
        );
        Ok(())
    }

    fn dez(tag: u8, h: u8, m: u8) -> Result<Zeitpunkt, Brokerausfall> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 12, tag).ok_or(DATEN)?, h, m, 0).ok_or(DATEN)
    }

    fn kurs(t: Zeitpunkt) -> Kurse {
        let preis = Preis::aus_fein(100_000_000);
        Kurse {
            geld: preis,
            brief: preis,
            letzter: preis,
            schluss: preis,
            handelszeit: t,
        }
    }

    #[test]
    fn pflichtfelder_vor_stornofaehiger_kursluecke() -> Result<(), Brokerausfall> {
        let preis = exakter_kurs(100.0)?;
        let zeit = dez(7, 10, 50)?;
        for (letzter, handelszeit) in [(None, Some(zeit)), (Some(preis), None), (None, None)] {
            for (geld, brief, schluss) in [
                (None, Some(preis), Some(preis)),
                (Some(preis), None, Some(preis)),
                (Some(preis), Some(preis), None),
            ] {
                let mut s = Schnappschuss {
                    typ: Some(MarketDataType::Delayed),
                    geld,
                    brief,
                    schluss,
                    letzter,
                    handelszeit,
                };
                assert_eq!(s.verarbeite(TickTypes::SnapshotEnd), Err(DATEN));
            }
        }
        Ok(())
    }

    #[test]
    fn zeit_bleibt_bei_fehlendem_geld_brief_oder_schluss() -> Result<(), Brokerausfall> {
        let ende = dez(7, 11, 0)?;
        let beginn = dez(7, 10, 59)?;
        for (geld, brief, schluss, luecke) in [
            (true, false, true, Brokerausfall::GeldOderBriefkursFehlt),
            (false, true, true, Brokerausfall::GeldOderBriefkursFehlt),
            (true, true, false, Brokerausfall::VortagesschlussFehlt),
        ] {
            for zeit in [dez(7, 10, 50)?, dez(7, 11, 1)?] {
                let preis = exakter_kurs(100.0)?;
                let mut s = Schnappschuss {
                    typ: Some(MarketDataType::Delayed),
                    geld: geld.then_some(preis),
                    brief: brief.then_some(preis),
                    schluss: schluss.then_some(preis),
                    letzter: Some(preis),
                    handelszeit: None,
                };
                s.melde(TickTypes::String(TickString {
                    tick_type: TickType::DelayedLastTimestamp,
                    value: zeit.sekunden().to_string(),
                }))?;
                let pruefe = |abruf, uhr| echtkursabruf(s.handelszeit, abruf, beginn, || uhr);
                let uhr = Ok((gleich(ende), true));
                assert_eq!(
                    pruefe(s.vollstaendig(), uhr),
                    Err(if zeit > ende { DATEN } else { luecke })
                );
                assert_eq!(
                    pruefe(Err(GATEWAY), uhr),
                    Err(if zeit > ende { DATEN } else { GATEWAY })
                );
                if zeit <= ende {
                    assert_eq!(pruefe(s.vollstaendig(), Err(GATEWAY)), Err(GATEWAY));
                }
            }
        }
        Ok(())
    }

    #[test]
    fn zukunft_vor_kursabriss() -> Result<(), Brokerausfall> {
        let lokal = dez(7, 11, 0)?;
        let details = ContractDetails {
            time_zone_id: "MET".into(),
            liquid_hours: vec!["20261207:0900-20261207:1730".into()],
            ..ContractDetails::default()
        };
        for t in [lokal, dez(7, 11, 1)?] {
            let s = Schnappschuss {
                handelszeit: Some(t),
                ..Schnappschuss::default()
            };
            assert_eq!(
                s.schutzteil(Some(lokal), (&details, None))
                    .and(Err::<(), _>(GATEWAY)),
                Err(if t > lokal { DATEN } else { GATEWAY })
            );
        }
        Ok(())
    }

    #[test]
    fn frischer_zeitstempel_ausserhalb_der_sitzung_vor_abriss() -> Result<(), Brokerausfall> {
        let details = ContractDetails {
            time_zone_id: "MET".into(),
            liquid_hours: vec!["20261207:0900-20261207:1730".into()],
            ..ContractDetails::default()
        };
        let lokal = dez(7, 9, 1)?;
        for (h, m, erwartet) in [(8, 59, Err(DATEN)), (9, 0, Ok(())), (8, 30, Ok(()))] {
            let s = Schnappschuss {
                handelszeit: Some(dez(7, h, m)?),
                ..Schnappschuss::default()
            };
            assert_eq!(s.schutzteil(Some(lokal), (&details, None)), erwartet);
        }
        Ok(())
    }

    #[test]
    fn preisgrenzen_vor_luecke_oder_abriss() -> Result<(), Brokerausfall> {
        use TickType::{DelayedAsk, DelayedBid, DelayedClose, DelayedLast};
        let details = ContractDetails::default();
        for (a, b, wert) in [
            (DelayedBid, DelayedAsk, 101.0),
            (DelayedLast, DelayedAsk, 102.0),
            (DelayedLast, DelayedClose, 80.0),
        ] {
            for (links, x, rechts, y) in [(&a, 100.0, &b, wert), (&b, wert, &a, 100.0)] {
                let mut s = Schnappschuss::default();
                s.preis(links, x)?;
                s.schutzteil(None, (&details, None))?;
                s.preis(rechts, y)?;
                assert_eq!(s.schutzteil(None, (&details, None)), Err(DATEN));
            }
        }
        Ok(())
    }

    #[test]
    fn sonntag_statt_montag_vor_sitzungspruefung() -> Result<(), Brokerausfall> {
        let montag = dez(7, 11, 0)?;
        let details = ContractDetails {
            time_zone_id: "MET".into(),
            liquid_hours: vec![
                "20261207:0900-20261207:1730".into(),
                "20261208:0900-20261208:1730".into(),
            ],
            ..ContractDetails::default()
        };
        let start = |gateway| {
            kursbeginn(
                (&details, None),
                Uhrprobe {
                    gateway,
                    ..gleich(montag)
                },
            )
        };
        assert_eq!(start(montag), Ok(montag));
        assert_eq!(start(dez(6, 11, 0)?), Err(GATEWAY));
        assert_eq!(start(dez(8, 11, 0)?), Err(GATEWAY));
        assert_eq!(start(dez(7, 18, 0)?), Err(GATEWAY));
        Ok(())
    }

    #[test]
    fn dienstag_statt_montag_macht_frischen_kurs_nicht_alt() -> Result<(), Brokerausfall> {
        let lokal = dez(7, 11, 0)?;
        let falsch = dez(8, 11, 0)?;
        let probe = Uhrprobe {
            gateway: falsch,
            ..gleich(lokal)
        };
        assert_eq!(
            echtkursabruf(None, Ok(kurs(dez(7, 10, 50)?)), falsch, || Ok((
                probe, true
            ))),
            Err(GATEWAY)
        );
        Ok(())
    }

    #[test]
    fn uhr_am_selben_tag_macht_frischen_kurs_nicht_alt() -> Result<(), Brokerausfall> {
        let lokal = dez(7, 11, 0)?;
        let probe = Uhrprobe {
            gateway: dez(7, 11, 30)?,
            ..gleich(lokal)
        };
        assert_eq!(
            echtkursabruf(None, Ok(kurs(dez(7, 10, 50)?)), lokal, || Ok((probe, true))),
            Err(GATEWAY)
        );
        Ok(())
    }

    #[test]
    fn grenze_waehrend_der_endabfrage_ist_kein_stornogrund() -> Result<(), Brokerausfall> {
        let t = dez(7, 11, 0)?;
        let probe = Uhrprobe {
            nachher: Some(dez(7, 11, 1)?),
            ..gleich(t)
        };
        let pruefe = |zeit| echtkursabruf(None, Ok(kurs(zeit)), t, || Ok((probe, true)));
        assert!(pruefe(dez(7, 10, 50)?).is_ok());
        assert_eq!(pruefe(dez(7, 10, 40)?), Err(GATEWAY));
        assert_eq!(
            pruefe(dez(7, 10, 39)?),
            Err(Brokerausfall::GeldOderBriefkursFehlt)
        );
        assert_eq!(pruefe(dez(7, 11, 1)?), Err(DATEN));
        Ok(())
    }

    #[test]
    fn kursluecke_braucht_bestaetigte_enduhr() -> Result<(), Brokerausfall> {
        let t = dez(7, 11, 0)?;
        for e in [
            Brokerausfall::GeldOderBriefkursFehlt,
            Brokerausfall::VortagesschlussFehlt,
        ] {
            let pruefe = |ende| echtkursabruf(None, Err(e), t, || ende);
            assert_eq!(pruefe(Ok((gleich(t), true))), Err(e));
            assert_eq!(pruefe(Err(GATEWAY)), Err(GATEWAY));
            assert_eq!(pruefe(Ok((gleich(dez(8, 11, 0)?), true))), Err(GATEWAY));
            assert_eq!(pruefe(Ok((gleich(t), false))), Err(GATEWAY));
            assert_eq!(
                pruefe(Ok((
                    Uhrprobe {
                        gateway: dez(7, 10, 59)?,
                        ..gleich(t)
                    },
                    false
                ))),
                Err(DATEN)
            );
        }
        assert_eq!(
            echtkursabruf(None, Err(DATEN), t, || Err(GATEWAY)),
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
        let smart = details.clone();
        assert_eq!(sitzungszeit((&smart, Some(&details)), vormittag), Some(()));
        details.liquid_hours = vec!["20261208:CLOSED".into()];
        assert_eq!(sitzungszeit((&smart, Some(&details)), vormittag), None);
        assert_eq!(sitzungszeit((&details, Some(&smart)), vormittag), None);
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
        Ok(())
    }
}
