//! Einmalige Leseprobe am Papier-Gateway. Nur feste Kennungen und Zahlen ausgeben.
use super::{kontrakt_suchen, papierbereich, verbinde};
use crate::ibkr::konten_lesen;
use depot_kern::{
    Datum, Isin, Zeitpunkt, ibkr_papier::historienruhe, messlatte::ibkr::PLAN_PAPIER,
};
use ibapi::{
    Client, Error,
    contracts::Contract,
    market_data::{
        TradingHours,
        historical::{BarSize, BarTimestamp, ToDuration, WhatToShow},
    },
};
use std::{
    path::Path,
    process::ExitCode,
    sync::mpsc,
    time::{Duration, UNIX_EPOCH},
};

fn frei() -> bool {
    crate::jetzt().is_some_and(historienruhe)
}

fn fehler(e: &Error) -> String {
    match e {
        Error::Notice(n) => format!("ibkr-{}", n.code),
        Error::Timeout => "zeit".into(),
        Error::ConnectionReset | Error::ConnectionFailed | Error::Io(_) => "verbindung".into(),
        _ => "offen".into(),
    }
}

fn januar() -> Option<std::time::SystemTime> {
    let ende = Zeitpunkt::neu(Datum::neu(2014, 1, 13)?, 0, 0, 0)?;
    UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(ende.sekunden()).ok()?))
}

fn woche(client: &Client, c: &Contract, alt: bool) -> Result<String, String> {
    if !frei() {
        return Err("zeit".into());
    }
    let mut anfrage = client
        .historical_data(c, BarSize::Day)
        .duration(7.days())
        .what_to_show(WhatToShow::Trades)
        .trading_hours(TradingHours::Regular);
    if alt {
        anfrage = anfrage.ending(januar().ok_or("zeit")?.into());
    }
    let daten = anfrage.fetch().map_err(|e| fehler(&e))?;
    if daten.bars.is_empty()
        || daten.bars.len() > 7
        || daten.bars.iter().any(|b| {
            let BarTimestamp::Date(tag) = b.date else {
                return true;
            };
            !b.close.is_finite()
                || b.close <= 0.0
                || (alt && !(tag.year() == 2014 && (6..=12).contains(&tag.ordinal())))
        })
    {
        return Err("leer".into());
    }
    Ok(daten.bars.len().to_string())
}

fn wert(client: &Client, name: &str, isin: &str) -> bool {
    if !frei() {
        return false;
    }
    let Ok(id) = Isin::neu(isin) else {
        return false;
    };
    let Ok(c) = kontrakt_suchen(client, &id) else {
        println!("[Historie] {name} Kontrakt offen");
        return false;
    };
    // Die Wochen sind unabhängig. Auch ein blockierender Historienbeginn darf
    // keinen abgeschlossenen Wochenbefund verschlucken.
    std::thread::scope(|s| {
        let alt = s.spawn(|| {
            let antwort = woche(client, &c, true);
            let ok = antwort.is_ok();
            println!(
                "[Historie] {name} 2014 {}",
                antwort.unwrap_or_else(std::convert::identity)
            );
            ok
        });
        s.spawn(|| {
            let aktuell = woche(client, &c, false).unwrap_or_else(std::convert::identity);
            println!("[Historie] {name} Woche {aktuell}");
        });
        if frei() {
            let beginn = client
                .head_timestamp(&c, WhatToShow::Trades, TradingHours::Regular)
                .map_or_else(|e| fehler(&e), |t| t.date().to_string());
            println!("[Historie] {name} Beginn {beginn}");
        }
        alt.join().unwrap_or(false)
    })
}

fn lesen(wurzel: &Path) -> bool {
    if !frei() {
        return false;
    }
    let Ok(papier) = papierbereich(wurzel) else {
        return false;
    };
    if papier.port() != 4002 {
        return false;
    }
    let Ok(client) = verbinde(&papier, false) else {
        return false;
    };
    // Keine Markierung schreiben. Ausschließlich genau das eingerichtete Papierkonto.
    let Ok(konten) = konten_lesen(&client, false) else {
        return false;
    };
    if !matches!(konten.as_slice(), [konto] if konto == papier.konto()) {
        return false;
    }
    std::thread::scope(|s| {
        let etf = s.spawn(|| wert(&client, "EUNL", PLAN_PAPIER.etf_isin));
        let aktie = wert(&client, "Adidas", "DE000A1EWWW0");
        etf.join().unwrap_or(false) && aktie
    })
}

pub fn start(wurzel: &Path) -> ExitCode {
    let (tx, rx) = mpsc::sync_channel(1);
    let ort = wurzel.to_owned();
    if std::thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(lesen(&ort));
        })
        .is_ok()
        && rx.recv_timeout(Duration::from_secs(60)) == Ok(true)
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
