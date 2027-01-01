//! Lesender Einzelabruf beim lokalen IB Gateway für das ausdrücklich angegebene Papierkonto.

pub mod abgleich;
mod ausfuehrungen;
mod basiswaehrung;
mod diagnose;
pub mod echtabgleich;
pub mod historie;
pub mod identitaet;
pub mod kursprobe;
mod pilotbelege;
pub mod pilotstand;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use Brokerausfall::{KeineAntwort as AUSFALL, Unvollstaendig as KONFLIKT};
use depot_journal::{Kontoauszug, ibkr_auftrag::Brokerausfall};

// Bei endlichen IB-Streams verwirft collect_to_end_within im Fehlerfall
// alle Zeilen. Vorher jede Zeile prüfen, auch wenn der Endmarker ausbleibt.
// None allein ist kein Endbeleg. Nur ibapi darf den nativen Abschluss bestätigen.
fn schutzliste<T>(
    mut lesen: impl FnMut(Duration) -> Option<Result<SubscriptionItem<T>, ibapi::Error>>,
    ende: impl FnOnce(Duration) -> Result<Vec<T>, ibapi::Error>,
    mut pruefen: impl FnMut(&[T]) -> Result<(), Brokerausfall>,
) -> Result<Vec<T>, Brokerausfall> {
    let start = Instant::now();
    let mut liste = Vec::new();
    loop {
        let rest = FRIST.saturating_sub(start.elapsed());
        if rest.is_zero() {
            return Err(AUSFALL);
        }
        match lesen(rest) {
            Some(Ok(SubscriptionItem::Data(d))) => {
                liste.push(d);
                pruefen(&liste)?;
            }
            Some(Ok(SubscriptionItem::Notice(_))) => {}
            Some(Err(_)) => return Err(AUSFALL),
            None => {
                let rest = FRIST.saturating_sub(start.elapsed());
                if rest.is_zero() || !ende(rest).map_err(|_| AUSFALL)?.is_empty() {
                    return Err(AUSFALL);
                }
                return Ok(liste);
            }
        }
    }
}

use depot_journal::bereich::{Bereich, BereichFehler, Papier};
use depot_kern::{Cent, Datum};
use ibapi::Client;
use ibapi::accounts::types::AccountGroup;
use ibapi::accounts::{AccountSummary, AccountSummaryResult, AccountSummaryTags, PositionUpdate};
use ibapi::orders::{Action, Orders};
use ibapi::subscriptions::SubscriptionItem;

const CLIENT_ID: i32 = 356;
const FRIST: Duration = Duration::from_secs(15);
const GATEWAY_NICHT_BEREIT: &str =
    "Lokales IB Gateway auf Port 4002 nicht erreichbar oder nicht bereit.";
const PORT_VERWEIGERT: &str = "Der lokale Papierport 4002 hat den Verbindungsaufbau abgelehnt.";
const KONTO_NICHT_PASSEND: &str =
    "Im Gateway muss genau das konfigurierte IBKR-Papierkonto angemeldet sein.";
const KONTOLISTE_FEHLT: &str = "Verwaltete Konten konnten beim Gateway nicht abgerufen werden.";
const KONTOLISTE_TIMEOUT: &str = "Gateway antwortet nicht auf die Anfrage nach verwalteten Konten.";
const KONTOLISTE_VERBINDUNG: &str = "Verbindungsfehler beim Abruf der verwalteten Konten.";
const KONTOLISTE_FORMAT: &str = "Antwortformat der verwalteten Konten ist nicht lesbar.";
const EUR_FEHLT: &str = "Der einzelne EUR-Saldo im Währungsledger fehlt.";
const KONTO_DATEI_FEHLT: &str = "Lokale Datei daten/ibkr-papierkonto.txt fehlt oder ist unlesbar.";
const KONTO_FORMAT: &str = "In daten/ibkr-papierkonto.txt wird eine Papierkontonummer mit DU oder DUR und danach nur Ziffern erwartet.";

#[derive(Debug, PartialEq, Eq)]
struct Salden {
    gesamt: Cent,
    abgerechnet: Option<Cent>,
    verfuegbar: Option<Cent>,
}

fn saldo_text(wert: Option<Cent>) -> String {
    wert.map_or_else(
        || "nicht geliefert".into(),
        |cent| format!("{} Cent", cent.0),
    )
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct OffeneOrder {
    dauerhafte_id: i64,
    referenz: String,
    kontrakt: i32,
    richtung: &'static str,
    stueck: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Auszug {
    salden: Salden,
    positionen: BTreeMap<i32, u64>,
    orders: Vec<OffeneOrder>,
}

fn eurocent(text: &str) -> Option<Cent> {
    let (negativ, text) = text.strip_prefix('-').map_or((false, text), |t| (true, t));
    let (euro, nachkomma) = text.split_once('.').unwrap_or((text, ""));
    if euro.is_empty()
        || !euro
            .bytes()
            .chain(nachkomma.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let (cent, rest) = nachkomma.split_at(nachkomma.len().min(2));
    if rest.bytes().any(|b| b != b'0') {
        return None;
    }
    let cent = match cent.len() {
        0 => 0,
        1 => cent.parse::<i64>().ok()?.checked_mul(10)?,
        _ => cent.parse().ok()?,
    };
    let gesamt = euro
        .parse::<i64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cent)?;
    if negativ {
        gesamt.checked_neg().map(Cent)
    } else {
        Some(Cent(gesamt))
    }
}

fn lese_bis<T>(
    mut naechster: impl FnMut(Duration) -> Option<Result<SubscriptionItem<T>, ibapi::Error>>,
    mut belege: impl FnMut(T) -> Result<bool, &'static str>,
    diagnose_aktiv: bool,
) -> Result<(), &'static str> {
    let beginn = Instant::now();
    loop {
        let rest = FRIST.saturating_sub(beginn.elapsed());
        match naechster(rest) {
            Some(Ok(SubscriptionItem::Data(datensatz))) => {
                if belege(datensatz)? {
                    return Ok(());
                }
            }
            Some(Ok(SubscriptionItem::Notice(meldung))) => {
                if diagnose_aktiv {
                    diagnose::zeile(&format!("Gateway-Code {}", meldung.code));
                }
            }
            Some(Err(e)) => {
                diagnose::fehler(diagnose_aktiv, &e);
                return Err("Gateway meldet einen Fehler beim Lesen.");
            }
            None => return Err("Gateway-Auszug unvollständig oder Frist abgelaufen."),
        }
    }
}

fn salden(zeilen: &[AccountSummary], konto: &str) -> Result<Salden, &'static str> {
    let (eur, saldo) = teilstand(zeilen, konto)?;
    if !eur {
        return Err(EUR_FEHLT);
    }
    saldo.ok_or("Gesamtbargeld (TotalCashValue) fehlt in der Gateway-Antwort.")
}
fn teilstand(
    zeilen: &[AccountSummary],
    konto: &str,
) -> Result<(bool, Option<Salden>), &'static str> {
    let mut summen = BTreeMap::new();
    let mut waehrungen = BTreeSet::new();
    for a in zeilen {
        let kontosumme = matches!(
            a.tag.as_str(),
            AccountSummaryTags::TOTAL_CASH_VALUE
                | AccountSummaryTags::SETTLED_CASH
                | AccountSummaryTags::AVAILABLE_FUNDS
        );
        // $LEDGER:ALL kann Währungszeilen für "All" liefern. Der Aufrufer hat
        // bereits geprüft, dass die Sitzung genau das konfigurierte Konto verwaltet.
        if a.account != konto && (a.account != "All" || kontosumme) {
            return Err("Gateway meldet Daten eines anderen Kontos.");
        }
        if matches!(a.tag.as_str(), "CashBalance" | "$LEDGER-CashBalance") {
            if a.currency == "BASE" {
                continue;
            }
            let cent =
                eurocent(&a.value).ok_or("Ungültiger oder nicht centgenauer Währungssaldo.")?;
            if !waehrungen.insert(a.currency.as_str()) || a.currency.is_empty() {
                return Err("Währungssaldo fehlt oder kommt mehrfach vor.");
            }
            if a.currency != "EUR" && cent != Cent::NULL {
                return Err("Gateway meldet einen Fremdwährungssaldo.");
            }
        } else if kontosumme {
            if a.currency != "EUR" {
                return Err("Kontosummen sind nicht in Euro gemeldet.");
            }
            let cent = eurocent(&a.value).ok_or("Kontosumme nicht centgenau lesbar.")?;
            if let Some(vorher) = summen.insert(a.tag.as_str(), cent) {
                if vorher != cent {
                    return Err("Gateway meldet widersprüchliche Werte für dieselbe Kontosumme.");
                }
                if a.tag == AccountSummaryTags::SETTLED_CASH {
                    return Err("Gateway meldet das abgerechnete Bargeld mehrfach.");
                }
            }
        }
    }
    Ok((
        waehrungen.contains("EUR"),
        summen
            .get(AccountSummaryTags::TOTAL_CASH_VALUE)
            .map(|&gesamt| Salden {
                gesamt,
                abgerechnet: summen.get(AccountSummaryTags::SETTLED_CASH).copied(),
                verfuegbar: summen.get(AccountSummaryTags::AVAILABLE_FUNDS).copied(),
            }),
    ))
}

fn stueck(menge: f64) -> Result<u64, &'static str> {
    menge
        .to_string()
        .parse()
        .map_err(|_| "Gateway meldet keine nichtnegative ganze Stückzahl.")
}

fn konten_lesen(client: &Client, diagnose_aktiv: bool) -> Result<Vec<String>, &'static str> {
    client.managed_accounts().map_err(|e| {
        diagnose::fehler(diagnose_aktiv, &e);
        match e {
            ibapi::Error::Timeout => KONTOLISTE_TIMEOUT,
            ibapi::Error::ConnectionReset
            | ibapi::Error::ConnectionFailed
            | ibapi::Error::Io(_) => KONTOLISTE_VERBINDUNG,
            ibapi::Error::UnexpectedWireFormat(_) | ibapi::Error::ProtobufDecode(_) => {
                KONTOLISTE_FORMAT
            }
            _ => KONTOLISTE_FEHLT,
        }
    })
}

fn konten_pruefen(
    client: &Client,
    bereich: &Bereich<Papier>,
    diagnose_aktiv: bool,
) -> Result<(), &'static str> {
    let konten = konten_lesen(client, diagnose_aktiv)?;
    papierkonten_pruefen(bereich, &konten, diagnose_aktiv)
}

fn papierkonten_pruefen(
    bereich: &Bereich<Papier>,
    konten: &[String],
    diagnose_aktiv: bool,
) -> Result<(), &'static str> {
    depot_journal::bereichshalt::pruefe_gatewaykonten(bereich.daten(), bereich.port(), konten)
        .map_err(|grund| {
            if diagnose_aktiv {
                diagnose::zeile(&grund);
            }
            "Not-Halt: Kontoverwechslung. Sperrstatus und Konten beider Bereiche prüfen."
        })?;
    let passend = matches!(konten, [gemeldet] if gemeldet == bereich.konto());
    if diagnose_aktiv {
        diagnose::zeile(&format!(
            "Verwaltete Konten: {} | genau das konfigurierte Konto: {}",
            konten.len(),
            diagnose::passt_zum_start(passend)
        ));
    }
    if !passend {
        return Err(KONTO_NICHT_PASSEND);
    }
    Ok(())
}

fn summen_lesen(
    client: &Client,
    konto: &str,
    diagnose_aktiv: bool,
    struktur_lesen: bool,
) -> Result<(Salden, &'static str), &'static str> {
    let mut tags = vec![
        AccountSummaryTags::TOTAL_CASH_VALUE,
        AccountSummaryTags::SETTLED_CASH,
        AccountSummaryTags::AVAILABLE_FUNDS,
        AccountSummaryTags::LEDGER_ALL,
    ];
    if diagnose_aktiv || struktur_lesen {
        tags.push(AccountSummaryTags::ACCOUNT_TYPE);
    }
    if diagnose_aktiv {
        tags.push(AccountSummaryTags::BUYING_POWER);
    }
    let zeilen = client
        .account_summary(&AccountGroup("All".into()), &tags)
        .map_err(|e| {
            diagnose::fehler(diagnose_aktiv, &e);
            "Kontosummen konnten nicht angefragt werden."
        })?;
    let mut summen = Vec::new();
    let gelesen = lese_bis(
        |rest| zeilen.next_timeout(rest),
        |zeile| match zeile {
            AccountSummaryResult::End => Ok(true),
            AccountSummaryResult::Summary(a) => {
                summen.push(a);
                Ok(false)
            }
        },
        diagnose_aktiv,
    );
    zeilen.cancel();
    if diagnose_aktiv {
        diagnose::summen(&summen, konto);
    }
    gelesen?;
    let struktur = if struktur_lesen {
        kontostruktur(&summen, konto)?
    } else {
        "unbekannt"
    };
    Ok((salden(&summen, konto)?, struktur))
}

fn kontostruktur_text(wert: &str) -> &'static str {
    if wert.eq_ignore_ascii_case("INDIVIDUAL") {
        "Einzelkonto"
    } else if wert.eq_ignore_ascii_case("JOINT") {
        "Gemeinschaftskonto"
    } else if wert.eq_ignore_ascii_case("TRUST") {
        "Treuhandkonto"
    } else if wert.eq_ignore_ascii_case("ORG") || wert.eq_ignore_ascii_case("ORGANIZATION") {
        "Organisationskonto"
    } else if wert.eq_ignore_ascii_case("PARTNERSHIP") {
        "Partnerschaftskonto"
    } else {
        "unbekannt"
    }
}

fn kontostruktur(zeilen: &[AccountSummary], konto: &str) -> Result<&'static str, &'static str> {
    let mut treffer = zeilen
        .iter()
        .filter(|a| a.tag == AccountSummaryTags::ACCOUNT_TYPE);
    let Some(struktur) = treffer.next() else {
        return Ok("unbekannt");
    };
    if struktur.account != konto
        || treffer.any(|a| {
            a.account != konto || a.currency != struktur.currency || a.value != struktur.value
        })
    {
        return Err("Kontostruktur des Papierkontos nicht eindeutig zugeordnet.");
    }
    Ok(kontostruktur_text(&struktur.value))
}

fn schutzsummen(
    zeilen: &[AccountSummary],
    konto: &str,
    reserve: Cent,
) -> Result<Option<Salden>, Brokerausfall> {
    let (eur, saldo) = teilstand(zeilen, konto).map_err(|_| KONFLIKT)?;
    if reserve < Cent::NULL || saldo.as_ref().is_some_and(|s| s.gesamt < reserve) {
        return Err(KONFLIKT);
    }
    Ok(if eur { saldo } else { None })
}

fn schutzposition(
    positionen: &mut BTreeMap<i32, u64>,
    id: i32,
    anzahl: u64,
    soll: i32,
    grenzen: &mut impl FnMut(u64) -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    if positionen.insert(id, anzahl).is_some() || (id != soll && anzahl != 0) {
        return Err(KONFLIKT);
    }
    if id == soll {
        grenzen(anzahl)?;
    }
    Ok(())
}

fn kassenabschluss(
    gelesen: Result<(), Brokerausfall>,
    saldo: Option<Salden>,
) -> Result<Salden, Brokerausfall> {
    gelesen?;
    saldo.ok_or(AUSFALL)
}

fn positionsabschluss(
    positionen: &BTreeMap<i32, u64>,
    id: i32,
    grenzen: impl FnOnce(u64) -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    grenzen(positionen.get(&id).copied().unwrap_or_default())
}

#[test]
fn kasse_braucht_gesamtwert_und_streamende() {
    let saldo = Salden {
        gesamt: Cent(5000),
        abgerechnet: None,
        verfuegbar: None,
    };
    assert_eq!(kassenabschluss(Ok(()), None), Err(AUSFALL));
    assert_eq!(kassenabschluss(Err(AUSFALL), Some(saldo)), Err(AUSFALL));
    assert_eq!(kassenabschluss(Err(KONFLIKT), None), Err(KONFLIKT));
}

#[test]
fn leere_position_nach_ende_prueft_null() {
    let leer = BTreeMap::new();
    assert_eq!(
        positionsabschluss(&leer, 123, |n| {
            assert_eq!(n, 0);
            Ok(())
        }),
        Ok(())
    );
    assert_eq!(
        positionsabschluss(&leer, 123, |n| if n < 1 { Err(KONFLIKT) } else { Ok(()) }),
        Err(KONFLIKT)
    );
}

fn schutzkonto(
    client: &Client,
    konto: &str,
    id: i32,
    reserve: Cent,
    grenzen: &mut impl FnMut(u64) -> Result<(), Brokerausfall>,
) -> Result<(Salden, BTreeMap<i32, u64>), Brokerausfall> {
    let tags = [
        AccountSummaryTags::TOTAL_CASH_VALUE,
        AccountSummaryTags::SETTLED_CASH,
        AccountSummaryTags::AVAILABLE_FUNDS,
        AccountSummaryTags::LEDGER_ALL,
    ];
    let abo = client
        .account_summary(&AccountGroup("All".into()), &tags)
        .map_err(|_| AUSFALL)?;
    let mut zeilen = Vec::new();
    let mut saldo = None;
    let mut fehler = AUSFALL;
    let gelesen = lese_bis(
        |rest| abo.next_timeout(rest),
        |meldung| match meldung {
            AccountSummaryResult::End => Ok(true),
            AccountSummaryResult::Summary(a) => {
                zeilen.push(a);
                saldo = schutzsummen(&zeilen, konto, reserve).map_err(|e| {
                    fehler = e;
                    "Kontosummen widersprüchlich"
                })?;
                Ok(false)
            }
        },
        false,
    );
    abo.cancel();
    let saldo = kassenabschluss(gelesen.map_err(|_| fehler), saldo)?;
    let abo = client.positions().map_err(|_| AUSFALL)?;
    let mut positionen = BTreeMap::new();
    let gelesen = lese_bis(
        |rest| abo.next_timeout(rest),
        |meldung| match meldung {
            PositionUpdate::PositionEnd => Ok(true),
            PositionUpdate::Position(p) => {
                fehler = KONFLIKT;
                if p.account != konto
                    || p.contract.currency.0 != "EUR"
                    || p.contract.contract_id <= 0
                {
                    return Err("Position nicht zugeordnet");
                }
                schutzposition(
                    &mut positionen,
                    p.contract.contract_id,
                    stueck(p.position)?,
                    id,
                    grenzen,
                )
                .map_err(|_| "Position widersprüchlich")?;
                fehler = AUSFALL;
                Ok(false)
            }
        },
        false,
    );
    abo.cancel();
    gelesen.map_err(|_| fehler)?;
    positionsabschluss(&positionen, id, grenzen)?;
    positionen.retain(|_, n| *n != 0);
    Ok((saldo, positionen))
}

fn positionen_lesen(
    client: &Client,
    konto: &str,
    diagnose_aktiv: bool,
) -> Result<BTreeMap<i32, u64>, &'static str> {
    let meldungen = client.positions().map_err(|e| {
        diagnose::fehler(diagnose_aktiv, &e);
        "Positionen konnten nicht angefragt werden."
    })?;
    let mut positionen = BTreeMap::new();
    lese_bis(
        |rest| meldungen.next_timeout(rest),
        |meldung| match meldung {
            PositionUpdate::PositionEnd => Ok(true),
            PositionUpdate::Position(p) => {
                if p.account != konto
                    || p.contract.currency.0 != "EUR"
                    || p.contract.contract_id <= 0
                {
                    return Err("Position ohne eindeutige Zuordnung zum EUR-Konto.");
                }
                let anzahl = stueck(p.position)?;
                if anzahl != 0 && positionen.insert(p.contract.contract_id, anzahl).is_some() {
                    return Err("Position für einen Kontrakt mehrfach gemeldet.");
                }
                Ok(false)
            }
        },
        diagnose_aktiv,
    )?;
    meldungen.cancel();
    Ok(positionen)
}

/// Entwürfe und reine Kostenabfragen sind keine Versandbelege.
/// Der Versandmodus allein bestätigt weder Identität noch Ausführung.
fn versandmodus_passt(order: &ibapi::orders::Order) -> bool {
    order.transmit && !order.what_if
}

fn orderrichtung(aktion: Action) -> Result<&'static str, &'static str> {
    match aktion {
        Action::Buy => Ok("Kauf"),
        Action::Sell => Ok("Verkauf"),
        _ => Err("Gateway meldet eine unzulässige Orderrichtung."),
    }
}

fn orders_lesen(
    client: &Client,
    konto: &str,
    diagnose_aktiv: bool,
) -> Result<Vec<OffeneOrder>, &'static str> {
    let meldungen = client
        .all_open_orders()
        .and_then(|sub| sub.collect_to_end_within(FRIST))
        .map_err(|e| {
            diagnose::fehler(diagnose_aktiv, &e);
            "Offene Orders wurden nicht vollständig gelesen."
        })?;
    orders_aus_meldungen(meldungen, konto)
}

fn orders_aus_meldungen(
    meldungen: Vec<Orders>,
    konto: &str,
) -> Result<Vec<OffeneOrder>, &'static str> {
    let mut orders = Vec::new();
    let mut ids = BTreeSet::new();
    for meldung in meldungen {
        let Orders::OrderData(o) = meldung else {
            continue;
        };
        if o.order.account != konto
            || o.contract.currency.0 != "EUR"
            || o.contract.contract_id <= 0
            || o.order.perm_id <= 0
            || !ids.insert(o.order.perm_id)
        {
            return Err("Offene Order ohne eindeutige Zuordnung zum EUR-Konto.");
        }
        if !versandmodus_passt(&o.order) {
            return Err("Offene Order ist ein Entwurf oder eine Simulation.");
        }
        let richtung = orderrichtung(o.order.action)?;
        orders.push(OffeneOrder {
            dauerhafte_id: o.order.perm_id,
            referenz: o.order.order_ref,
            kontrakt: o.contract.contract_id,
            richtung,
            stueck: stueck(o.order.total_quantity)?,
        });
    }
    orders.sort_unstable();
    Ok(orders)
}

fn auszug_nach_kontopruefung(
    client: &Client,
    bereich: &Bereich<Papier>,
    diagnose_aktiv: bool,
    struktur_lesen: bool,
) -> Result<(Auszug, &'static str), &'static str> {
    let konto = bereich.konto();
    let salden = summen_lesen(client, konto, diagnose_aktiv, struktur_lesen);
    if !diagnose_aktiv && let Err(e) = salden {
        return Err(e);
    }
    let positionen = positionen_lesen(client, konto, diagnose_aktiv);
    if !diagnose_aktiv && let Err(e) = &positionen {
        return Err(e);
    }
    let orders = orders_lesen(client, konto, diagnose_aktiv);
    if diagnose_aktiv {
        diagnose::zeile(&format!(
            "Positionen: {} | Offene Orders: {}",
            positionen
                .as_ref()
                .map_or_else(|_| "unbekannt".into(), |p| p.len().to_string()),
            orders
                .as_ref()
                .map_or_else(|_| "unbekannt".into(), |o| o.len().to_string()),
        ));
        diagnose::zeile(&format!(
            "Positionen passen zum Journalstart: {} | Offene Orders passen zum Journalstart: {}",
            positionen
                .as_ref()
                .map_or("unbekannt", |p| diagnose::passt_zum_start(p.is_empty())),
            orders
                .as_ref()
                .map_or("unbekannt", |o| diagnose::passt_zum_start(o.is_empty())),
        ));
    }
    let (salden, struktur) = salden?;
    Ok((
        Auszug {
            salden,
            positionen: positionen?,
            orders: orders?,
        },
        struktur,
    ))
}

type Geldnachweis = (Kontoauszug, Cent, Cent);

/// Ohne Stichtag nur den Leerstand für den Vorschlag prüfen. Ausschließlich
/// die vollständige Prüfung am Handelstag liefert einen Geldnachweis.
pub fn leerstand(
    client: &Client,
    papier: &Bereich<Papier>,
    stichtag: Option<Datum>,
) -> Result<Option<Geldnachweis>, &'static str> {
    pilotstand::exakt_papierkonto(client, papier)?;
    let konto = papier.konto();
    let nachweis = stichtag
        .map(|tag| geldnachweis(client, papier, tag))
        .transpose()?;
    let positionen = positionen_lesen(client, konto, false)?;
    let orders = orders_lesen(client, konto, false)?;
    pilotstand::exakt_papierkonto(client, papier)?;
    pruefe_leerstand(client.is_connected(), positionen.len(), orders.len())?;
    Ok(nachweis)
}

fn geldnachweis(
    client: &Client,
    papier: &Bereich<Papier>,
    tag: Datum,
) -> Result<Geldnachweis, &'static str> {
    let konto = papier.konto();
    let (salden, _) = summen_lesen(client, konto, false, false)?;
    basiswaehrung::abrufen(client, konto)?.papierprobe(|| {
        depot_journal::ibkr_kontobestaetigung::automatische_basis(papier)
            .map_err(|_| "Papierprofil unlesbar.")
    })?;
    let verfuegbar = salden.verfuegbar.ok_or("Verfügbare EUR-Mittel fehlen.")?;
    let abgerechnet = match salden.abgerechnet {
        None => {
            // Das Konto-Abo liefert zugleich den Gegenbeleg. Kein drittes Summenabo.
            let (betrag, danach) = diagnose::abrechnung_mit_summen(client, konto, tag)?;
            pilotstand::exakt_papierkonto(client, papier)?;
            pruefe_datierten_saldo(&salden, &danach, betrag)?;
            betrag
        }
        Some(wert) => wert,
    };
    Ok((
        Kontoauszug {
            bargeld: salden.gesamt,
            ..Kontoauszug::default()
        },
        abgerechnet,
        verfuegbar,
    ))
}

fn pruefe_leerstand(verbunden: bool, positionen: usize, orders: usize) -> Result<(), &'static str> {
    match (verbunden, positionen, orders) {
        (false, _, _) => Err("Papierverbindung vor Abschluss der Leerstandsprüfung beendet."),
        (true, 0, 0) => Ok(()),
        (true, _, 0) => Err("Papierkonto enthält Positionen."),
        (true, 0, _) => Err("Papierkonto enthält offene Orders."),
        (true, _, _) => Err("Papierkonto enthält Positionen und offene Orders."),
    }
}

fn pruefe_datierten_saldo(
    vorher: &Salden,
    danach: &Salden,
    betrag: Cent,
) -> Result<(), &'static str> {
    if danach.gesamt != vorher.gesamt
        || danach.verfuegbar != vorher.verfuegbar
        || danach.abgerechnet.is_some_and(|wert| wert != betrag)
    {
        return Err("Kontosummen haben sich während des EUR-Abrechnungstests geändert.");
    }
    if betrag > danach.gesamt {
        return Err("Der datierte EUR-Abrechnungssaldo übersteigt das Gesamtbargeld.");
    }
    Ok(())
}

fn papierbereich(wurzel: &Path) -> Result<Bereich<Papier>, &'static str> {
    Bereich::<Papier>::laden(&wurzel.join("daten")).map_err(|e| match e {
        BereichFehler::Kontonummer => KONTO_FORMAT,
        _ => KONTO_DATEI_FEHLT,
    })
}

fn hole(bereich: &Bereich<Papier>) -> Result<Auszug, &'static str> {
    let client = verbinde(bereich, false).map_err(|_| GATEWAY_NICHT_BEREIT)?;
    konten_pruefen(&client, bereich, false)?;
    auszug_nach_kontopruefung(&client, bereich, false, false).map(|(a, _)| a)
}

fn port_verweigert(fehler: &ibapi::Error) -> bool {
    matches!(fehler, ibapi::Error::Io(e) if e.kind() == std::io::ErrorKind::ConnectionRefused)
}

fn verbinde(bereich: &Bereich<Papier>, diagnose_aktiv: bool) -> Result<Client, &'static str> {
    Client::connect(&format!("127.0.0.1:{}", bereich.port()), CLIENT_ID).map_err(|e| {
        diagnose::fehler(diagnose_aktiv, &e);
        if port_verweigert(&e) {
            PORT_VERWEIGERT
        } else {
            GATEWAY_NICHT_BEREIT
        }
    })
}

fn vermerke_abruf(
    wurzel: &Path,
    konto: &str,
    auszug: Result<&Auszug, &str>,
) -> Result<(), &'static str> {
    if matches!(auszug, Err(PORT_VERWEIGERT)) {
        let jetzt = crate::jetzt().ok_or("Die Uhrzeit des Papierabrufs fehlt.")?;
        return depot_journal::ibkr_abruf::port_verweigert(wurzel, konto, jetzt)
            .map_err(|_| "Der Gateway-Status konnte nicht gespeichert werden.");
    }
    let abruf = auszug
        .ok()
        .map(|a| {
            crate::jetzt()
                .map(|zeit| (zeit, a.salden.gesamt))
                .ok_or("Die Uhrzeit des Papierabrufs ist nicht verfügbar.")
        })
        .transpose()?;
    depot_journal::ibkr_abruf::vermerken(wurzel, konto, abruf)
        .map_err(|_| "Der Papierabrufstand konnte lokal nicht gespeichert werden.")
}

/// Papierabruf und Tagesabgleich halten denselben Konto- und Verbindungsstand fest.
fn abruf_mit_beleg(
    wurzel: &Path,
    bereich: &Bereich<Papier>,
    diagnose: bool,
    struktur_lesen: bool,
    wiederanlauf: bool,
) -> Result<(Client, Auszug, &'static str), &'static str> {
    let sitzung = identitaet::papier(
        bereich,
        diagnose,
        || {
            let client = verbinde(bereich, diagnose)?;
            let konten = konten_lesen(&client, diagnose)?;
            Ok((client, konten))
        },
        crate::jetzt,
    );
    let ergebnis = sitzung.and_then(|client| {
        let abruf = auszug_nach_kontopruefung(&client, bereich, diagnose, struktur_lesen);
        if wiederanlauf && !client.is_connected() {
            return Err(GATEWAY_NICHT_BEREIT);
        }
        let (auszug, struktur) = abruf?;
        Ok((client, auszug, struktur))
    });
    let stand = ergebnis
        .as_ref()
        .map(|(_, auszug, _)| auszug)
        .map_err(|&grund| grund);
    if let Err(grund) = vermerke_abruf(wurzel, bereich.konto(), stand) {
        diagnose::zeile(grund);
        if ergebnis.is_ok() || matches!(ergebnis, Err(PORT_VERWEIGERT)) {
            return Err(grund);
        }
    }
    ergebnis
}

fn gateway_anmeldung_noetig(grund: &str) -> bool {
    matches!(
        grund,
        GATEWAY_NICHT_BEREIT | PORT_VERWEIGERT | KONTOLISTE_TIMEOUT | KONTOLISTE_VERBINDUNG
    )
}

fn fehlerausgang(grund: &str) -> ExitCode {
    if grund == PORT_VERWEIGERT {
        ExitCode::from(depot_journal::ibkr_abruf::EXIT_PORT_VERWEIGERT)
    } else {
        ExitCode::FAILURE
    }
}

/// Meldet das Ergebnis des lesenden Tests an die Oberfläche, ohne Kontostand oder Kontonummer auszugeben.
pub fn pruefe_papier(wurzel: &Path) -> ExitCode {
    let ergebnis = papierbereich(wurzel).and_then(|bereich| {
        let (client, auszug, _) = abruf_mit_beleg(wurzel, &bereich, true, false, false)?;
        if auszug.salden.abgerechnet.is_none() {
            diagnose::abrechnung(&client, bereich.konto());
        }
        Ok(auszug)
    });
    let text = match &ergebnis {
        Ok(a) => {
            let vorhanden = |wert: Option<Cent>| {
                if wert.is_some() {
                    "geliefert"
                } else {
                    "nicht geliefert"
                }
            };
            diagnose::zeile(&format!(
                "Abgerechnetes Bargeld: {} | Verfügbare Mittel: {}",
                vorhanden(a.salden.abgerechnet),
                vorhanden(a.salden.verfuegbar),
            ));
            match abgleich::startbestand(a) {
                Ok(_) => "Papierkonto lesbar. Der Bestand erlaubt die Ersteinrichtung mit 1.000 € Handelsbudget.".into(),
                Err(grund) => format!("Papierkonto lesbar. {grund}"),
            }
        }
        Err(grund) => {
            let weiter = match *grund {
                KONTO_DATEI_FEHLT | KONTO_FORMAT | KONTO_NICHT_PASSEND => {
                    "Vergleiche die Nummer unter „Paper Trading Account“ im Client Portal und speichere sie hier erneut."
                }
                GATEWAY_NICHT_BEREIT | PORT_VERWEIGERT => {
                    "Prüfe, ob das IB Gateway auf Port 4002 erreichbar ist, und melde dich bei Bedarf im Paper-Trading an. Teste danach den Papierabruf erneut."
                }
                KONTOLISTE_FEHLT
                | KONTOLISTE_TIMEOUT
                | KONTOLISTE_VERBINDUNG
                | KONTOLISTE_FORMAT => {
                    "Prüfe die Verbindung und die Gateway-Diagnose. Sobald der API-Server „verbunden“ meldet, starte den Test erneut."
                }
                EUR_FEHLT => {
                    "Prüfe im Client Portal im Paper-Modus, ob das Papierkonto Bargeld in EUR führt."
                }
                _ => {
                    "Öffne die Gateway-Diagnose unter dem Ergebnis. Die Zeilen zeigen, welche Angaben IBKR geliefert hat."
                }
            };
            format!("{grund} {weiter}")
        }
    };
    println!("{}", depot_kern::hinweis::zeile(&text));
    match ergebnis {
        Ok(_) => ExitCode::SUCCESS,
        Err(grund) => fehlerausgang(grund),
    }
}

pub fn zeige_papier(wurzel: &Path) -> ExitCode {
    let a = match papierbereich(wurzel).and_then(|bereich| hole(&bereich)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("[IBKR-Papier] {e}");
            return ExitCode::FAILURE;
        }
    };
    println!(
        "[IBKR-Papier] Bargeld {} Cent, abgerechnet {}, verfügbar {}.",
        a.salden.gesamt.0,
        saldo_text(a.salden.abgerechnet),
        saldo_text(a.salden.verfuegbar)
    );
    for (kontrakt, menge) in a.positionen {
        println!("Position {kontrakt}: {menge} Stück");
    }
    for o in a.orders {
        println!(
            "Offene Order {}: {}, ursprüngliche Menge {} Stück, Kontrakt {}",
            o.dauerhafte_id, o.richtung, o.stueck, o.kontrakt
        );
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leerstand_nur_verbunden_und_ohne_positionen_oder_orders() {
        for (positionen, orders, erwartet) in [
            (0, 0, Ok(())),
            (2, 0, Err("Papierkonto enthält Positionen.")),
            (0, 1, Err("Papierkonto enthält offene Orders.")),
            (
                1,
                2,
                Err("Papierkonto enthält Positionen und offene Orders."),
            ),
        ] {
            assert_eq!(pruefe_leerstand(true, positionen, orders), erwartet);
            assert_eq!(
                pruefe_leerstand(false, positionen, orders),
                Err("Papierverbindung vor Abschluss der Leerstandsprüfung beendet.")
            );
        }
    }

    #[test]
    fn gateway_portbeleg_nur_fuer_die_initial_verweigerte_verbindung() {
        use std::io::{Error, ErrorKind};
        let verweigert = ibapi::Error::Io(Error::from(ErrorKind::ConnectionRefused));
        assert!(super::port_verweigert(&verweigert));
        for sonst in [
            ibapi::Error::Io(Error::from(ErrorKind::TimedOut)),
            ibapi::Error::ConnectionReset,
            ibapi::Error::ConnectionRejected("Handshake".into()),
        ] {
            assert!(!super::port_verweigert(&sonst));
        }
    }

    #[test]
    fn kontostruktur_ist_eindeutig_und_enthaelt_keine_rohwerte() {
        let zeile = |konto: &str, text: &str| AccountSummary {
            account: konto.into(),
            currency: String::new(),
            tag: AccountSummaryTags::ACCOUNT_TYPE.into(),
            value: text.into(),
        };
        assert_eq!(kontostruktur(&[], "DU1234"), Ok("unbekannt"));
        assert_eq!(
            kontostruktur(&[zeile("DU1234", "INDIVIDUAL")], "DU1234"),
            Ok("Einzelkonto")
        );
        for rohwert in ["CASH", "MARGIN", "DIESES_PASSWORT_NICHT_AUSGEBEN"] {
            assert_eq!(
                kontostruktur(&[zeile("DU1234", rohwert)], "DU1234"),
                Ok("unbekannt")
            );
        }
        assert!(kontostruktur(&[zeile("All", "INDIVIDUAL")], "DU1234").is_err());
        assert_eq!(
            kontostruktur(
                &[zeile("DU1234", "JOINT"), zeile("DU1234", "JOINT")],
                "DU1234"
            ),
            Ok("Gemeinschaftskonto"),
        );
        for zweite in [
            zeile("DU1234", "INDIVIDUAL"),
            zeile("DU5678", "JOINT"),
            AccountSummary {
                currency: "EUR".into(),
                ..zeile("DU1234", "JOINT")
            },
        ] {
            assert!(kontostruktur(&[zeile("DU1234", "JOINT"), zweite], "DU1234").is_err());
        }
    }

    #[test]
    fn geld_und_stueck_sind_exakt() {
        assert_eq!(eurocent("123.4500"), Some(Cent(12_345)));
        assert_eq!(eurocent("-1.2"), Some(Cent(-120)));
        assert_eq!(eurocent("0.001"), None);
        assert_eq!(eurocent("1e3"), None);
        assert_eq!(stueck(12.0), Ok(12));
        assert!(stueck(1.25).is_err());
    }

    #[test]
    fn datierter_saldo_darf_gesamtbargeld_erreichen_aber_nicht_uebersteigen() {
        let salden = Salden {
            gesamt: Cent(10_000),
            abgerechnet: None,
            verfuegbar: Some(Cent(10_000)),
        };
        assert_eq!(
            pruefe_datierten_saldo(&salden, &salden, Cent(9_999)),
            Ok(())
        );
        assert_eq!(
            pruefe_datierten_saldo(&salden, &salden, Cent(10_000)),
            Ok(())
        );
        assert_eq!(
            pruefe_datierten_saldo(&salden, &salden, Cent(10_001)),
            Err("Der datierte EUR-Abrechnungssaldo übersteigt das Gesamtbargeld."),
        );
    }

    #[test]
    fn unvollstaendiger_auszug_wird_verworfen() {
        let mut daten = [Ok(SubscriptionItem::Data(17_u8))].into_iter();
        assert!(lese_bis(|_| daten.next(), |_| Ok(false), false).is_err());
    }

    #[test]
    fn gleiche_eur_kontosummen_zaehlen_einmal_und_konflikte_sperren() {
        let konto = "DU1234";
        let zeile = |tag: &str, value: &str| AccountSummary {
            account: konto.into(),
            currency: "EUR".into(),
            tag: tag.into(),
            value: value.into(),
        };
        let gesamt = AccountSummaryTags::TOTAL_CASH_VALUE;
        let verfuegbar = AccountSummaryTags::AVAILABLE_FUNDS;
        let abgerechnet = AccountSummaryTags::SETTLED_CASH;
        let saldo_eur = AccountSummary {
            account: "All".into(),
            ..zeile("CashBalance", "1000.00")
        };
        let saldo_basis = AccountSummary {
            currency: "BASE".into(),
            ..saldo_eur.clone()
        };
        let basis = vec![
            zeile(gesamt, "1000.00"),
            zeile(gesamt, "1000.0000"),
            zeile(verfuegbar, "950.00"),
            zeile(verfuegbar, "950.00"),
            saldo_eur.clone(),
            saldo_basis,
        ];
        assert_eq!(
            salden(&basis, konto),
            Ok(Salden {
                gesamt: Cent(100_000),
                abgerechnet: None,
                verfuegbar: Some(Cent(95_000))
            }),
        );
        for aenderung in [
            zeile(gesamt, "1000.01"),
            zeile(verfuegbar, "949.99"),
            zeile(gesamt, "1000.001"),
            AccountSummary {
                account: "DU5678".into(),
                ..zeile(gesamt, "1000.00")
            },
            AccountSummary {
                currency: "USD".into(),
                ..zeile(verfuegbar, "950.00")
            },
            saldo_eur,
        ] {
            let mut zeilen = basis.clone();
            zeilen.push(aenderung);
            assert!(salden(&zeilen, konto).is_err());
        }
        let mut zeilen = basis;
        zeilen.extend([zeile(abgerechnet, "1000.00"), zeile(abgerechnet, "1000.00")]);
        assert!(salden(&zeilen, konto).is_err());
    }

    #[test]
    fn fremde_waehrungen_und_falsches_konto_werden_abgelehnt() {
        let mut zeilen = vec![AccountSummary {
            account: "DU1234".into(),
            currency: "EUR".into(),
            tag: "CashBalance".into(),
            value: "1000".into(),
        }];
        zeilen.extend(
            [
                AccountSummaryTags::TOTAL_CASH_VALUE,
                AccountSummaryTags::SETTLED_CASH,
                AccountSummaryTags::AVAILABLE_FUNDS,
            ]
            .map(|tag| AccountSummary {
                account: "DU1234".into(),
                currency: "EUR".into(),
                tag: tag.into(),
                value: "1000".into(),
            }),
        );
        assert!(salden(&zeilen, "DU1234").is_ok());
        assert!(salden(&zeilen, "DU1235").is_err());
        let ohne_abgerechnetes_bargeld = zeilen
            .iter()
            .filter(|zeile| zeile.tag != AccountSummaryTags::SETTLED_CASH)
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            salden(&ohne_abgerechnetes_bargeld, "DU1234"),
            Ok(Salden {
                gesamt: Cent(100_000),
                abgerechnet: None,
                verfuegbar: Some(Cent(100_000)),
            }),
        );
        let nur_gesamt = zeilen
            .iter()
            .filter(|zeile| {
                matches!(
                    zeile.tag.as_str(),
                    AccountSummaryTags::TOTAL_CASH_VALUE | "CashBalance"
                )
            })
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            salden(&nur_gesamt, "DU1234"),
            Ok(Salden {
                gesamt: Cent(100_000),
                abgerechnet: None,
                verfuegbar: None,
            })
        );
        let ohne_gesamt = zeilen
            .iter()
            .filter(|zeile| zeile.tag != AccountSummaryTags::TOTAL_CASH_VALUE)
            .cloned()
            .collect::<Vec<_>>();
        assert!(salden(&ohne_gesamt, "DU1234").is_err());
        zeilen.push(AccountSummary {
            account: "DU1234".into(),
            currency: "USD".into(),
            tag: "CashBalance".into(),
            value: "0.01".into(),
        });
        assert!(salden(&zeilen, "DU1234").is_err());
    }

    #[test]
    fn all_ist_nur_fuer_waehrungszeilen_zulaessig() {
        let mut zeilen = [
            AccountSummaryTags::TOTAL_CASH_VALUE,
            AccountSummaryTags::SETTLED_CASH,
            AccountSummaryTags::AVAILABLE_FUNDS,
        ]
        .map(|tag| AccountSummary {
            account: "DUR1234".into(),
            currency: "EUR".into(),
            tag: tag.into(),
            value: "1000".into(),
        })
        .to_vec();
        zeilen.push(AccountSummary {
            account: "All".into(),
            currency: "EUR".into(),
            tag: "$LEDGER-CashBalance".into(),
            value: "1000".into(),
        });
        assert_eq!(
            salden(&zeilen, "DUR1234"),
            Ok(Salden {
                gesamt: Cent(100_000),
                abgerechnet: Some(Cent(100_000)),
                verfuegbar: Some(Cent(100_000)),
            }),
        );

        zeilen.push(AccountSummary {
            account: "All".into(),
            currency: "USD".into(),
            tag: "$LEDGER-CashBalance".into(),
            value: "0.01".into(),
        });
        assert_eq!(
            salden(&zeilen, "DUR1234"),
            Err("Gateway meldet einen Fremdwährungssaldo."),
        );
        let _ = zeilen.pop();

        for (account, tag) in [
            ("All", AccountSummaryTags::SETTLED_CASH),
            ("DUR1235", "CashBalance"),
        ] {
            zeilen.push(AccountSummary {
                account: account.into(),
                currency: "EUR".into(),
                tag: tag.into(),
                value: "1000".into(),
            });
            assert_eq!(
                salden(&zeilen, "DUR1234"),
                Err("Gateway meldet Daten eines anderen Kontos."),
            );
            let _ = zeilen.pop();
        }
    }

    #[test]
    fn nur_exakt_konfigurierte_papierkontonummern() {
        use depot_kern::ibkr_papier::kontonummer_gueltig;
        assert!(kontonummer_gueltig("DU1234"));
        assert!(kontonummer_gueltig("DUR1234"));
        assert!(!kontonummer_gueltig("U1234"));
        assert!(!kontonummer_gueltig("DU"));
        assert!(!kontonummer_gueltig("DUR"));
        assert!(!kontonummer_gueltig("DURR1234"));
        assert!(!kontonummer_gueltig("DUR123456789012345678901"));
        assert!(!kontonummer_gueltig("DU123\nU456"));
    }
}

#[cfg(test)]
mod schutztests {
    use super::*;
    fn summe(konto: &str, wert: &str) -> AccountSummary {
        AccountSummary {
            account: konto.into(),
            currency: "EUR".into(),
            tag: AccountSummaryTags::TOTAL_CASH_VALUE.into(),
            value: wert.into(),
        }
    }
    #[test]
    fn fremdkonto_vor_abriss() {
        assert_eq!(
            schutzsummen(&[summe("U2", "100")], "U1", Cent(0)),
            Err(KONFLIKT)
        );
    }
    #[test]
    fn widerspruch_vor_ledger_und_timeout() {
        assert_eq!(
            schutzsummen(&[summe("U1", "100"), summe("U1", "101")], "U1", Cent(0)),
            Err(KONFLIKT)
        );
    }
    #[test]
    fn reserve_vor_positionstimeout() {
        assert_eq!(
            schutzsummen(&[summe("U1", "1")], "U1", Cent(101)),
            Err(KONFLIKT)
        );
    }
    #[test]
    fn doppelte_position_vor_abriss() {
        let mut p = BTreeMap::from([(123, 4)]);
        assert_eq!(
            schutzposition(&mut p, 123, 4, 123, &mut |_| Ok(())),
            Err(KONFLIKT)
        );
    }
    #[test]
    fn fremde_oder_unmoegliche_position_vor_orderabruf() {
        for (id, n) in [(124, 1), (123, 2), (123, 11)] {
            assert_eq!(
                schutzposition(
                    &mut BTreeMap::new(),
                    id,
                    n,
                    123,
                    &mut |n| if (3..=10).contains(&n) {
                        Ok(())
                    } else {
                        Err(KONFLIKT)
                    }
                ),
                Err(KONFLIKT)
            );
        }
    }
    #[test]
    fn teilantwort_braucht_ende() {
        let mut zeilen = [Ok(SubscriptionItem::Data(1))].into_iter();
        assert_eq!(
            schutzliste(
                |_| zeilen.next(),
                |_| Err(ibapi::Error::Timeout),
                |_| Ok(())
            ),
            Err(AUSFALL)
        );
        assert_eq!(schutzsummen(&[summe("U1", "100")], "U1", Cent(0)), Ok(None));
    }
}
