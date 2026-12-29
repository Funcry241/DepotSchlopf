//! Nur manuell am geprüften Papier-Gateway. Keine Kursübernahme.
use super::{FRIST, konten_pruefen, kursprobe, papierbereich, verbinde};
use depot_kern::Isin;
use ibapi::contracts::{Contract, ContractDetails, SecurityIdType, SecurityType};
use ibapi::market_data::{
    TradingHours,
    historical::{BarSize, BarTimestamp, ToDuration, WhatToShow},
};
use std::{path::Path, process::ExitCode, sync::mpsc, time::Duration};

fn kontrakt(details: &[ContractDetails], id: &Isin) -> Option<Contract> {
    let [einzig] = details else { return None };
    kursprobe::pruefe_handelskennung(einzig, id).ok()?;
    let c = &einzig.contract;
    if c.contract_id <= 0
        || c.security_type != SecurityType::Stock
        || !einzig.valid_exchanges.iter().any(|e| e == "IBIS")
    {
        return None;
    }
    Some(Contract {
        exchange: "IBIS".into(),
        ..c.clone()
    })
}

pub mod schaltwarte;

fn kontrakt_suchen(client: &ibapi::Client, id: &Isin) -> Result<Contract, &'static str> {
    let suche = Contract {
        security_type: SecurityType::Stock,
        exchange: "IBIS".into(),
        currency: "EUR".into(),
        security_id_type: Some(SecurityIdType::Isin),
        security_id: id.als_str().to_owned(),
        ..Contract::default()
    };
    let details = client
        .contract_details_stream(&suche)
        .subscribe()
        .and_then(|abo| abo.collect_to_end_within(FRIST))
        .map_err(|_| "Kontraktsuche offen")?;
    kontrakt(&details, id).ok_or("Kein eindeutiger Xetra-Kontrakt mit bestätigter ISIN und EUR")
}

fn probe(wurzel: &Path, id: &Isin) -> Result<String, &'static str> {
    let papier = papierbereich(wurzel)?;
    if papier.port() != 4002 {
        return Err("Papier-Port stimmt nicht");
    }
    let client = verbinde(&papier, false)?;
    konten_pruefen(&client, &papier, false)?;
    let c = kontrakt_suchen(&client, id)?;
    let anfang = client
        .head_timestamp(&c, WhatToShow::Trades, TradingHours::Regular)
        .map_err(|_| "Historienbeginn offen. Marktdatenrechte oder Datenbestand prüfen")?;
    let daten = client
        .historical_data(&c, BarSize::Day)
        .duration(7.days())
        .what_to_show(WhatToShow::Trades)
        .trading_hours(TradingHours::Regular)
        .fetch()
        .map_err(|_| "Tagesprobe offen. Marktdatenrechte oder Datenbestand prüfen")?;
    if daten.bars.is_empty()
        || daten.bars.iter().any(|b| {
            !matches!(b.date, BarTimestamp::Date(_)) || !b.close.is_finite() || b.close <= 0.0
        })
    {
        return Err("Keine brauchbare Tagesprobe");
    }
    Ok(format!(
        "{} · IBIS · frühester gemeldeter Zeitpunkt {anfang} · {} Tageskurse in der Wochenprobe. Vollständigkeit und Bereinigungen offen.",
        id.als_str(),
        daten.bars.len()
    ))
}

pub fn start(wurzel: &Path, isin: &str) -> ExitCode {
    let Ok(id) = Isin::neu(isin) else {
        eprintln!("ISIN ungültig");
        return ExitCode::FAILURE;
    };
    let (tx, rx) = mpsc::sync_channel(1);
    let ort = wurzel.to_owned();
    if std::thread::Builder::new()
        .spawn(move || {
            let _ = tx.send(probe(&ort, &id));
        })
        .is_err()
    {
        return ExitCode::FAILURE;
    }
    match rx
        .recv_timeout(Duration::from_secs(60))
        .unwrap_or(Err("Zeitgrenze oder Abbruch"))
    {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(grund) => {
            eprintln!("Historienprobe offen · {grund}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fremde_und_mehrdeutige_kontrakte_ablehnen() -> Result<(), String> {
        let id = Isin::neu("DE000A1EWWW0").map_err(|_| "ISIN")?;
        let mut d = ContractDetails {
            contract: Contract {
                contract_id: 12,
                currency: "EUR".into(),
                security_type: SecurityType::Stock,
                security_id_type: Some(SecurityIdType::Isin),
                security_id: id.als_str().to_owned(),
                ..Contract::default()
            },
            valid_exchanges: vec!["IBIS".into()],
            ..ContractDetails::default()
        };
        assert!(kontrakt(std::slice::from_ref(&d), &id).is_some());
        assert!(kontrakt(&[d.clone(), d.clone()], &id).is_none());
        d.contract.security_id = "DE000BAY0017".into();
        assert!(kontrakt(std::slice::from_ref(&d), &id).is_none());
        d.contract.security_id = id.als_str().to_owned();
        d.valid_exchanges.clear();
        assert!(kontrakt(&[d], &id).is_none());
        Ok(())
    }
}
