//! Zusätzliche Kontraktauskunft in der bereits geprüften Cash-Sitzung.
//! Kein Freigabebeleg. Der Versand prüft weiterhin selbst in seiner Sitzung.
use crate::ibkr::kursprobe;
use depot_journal::bereich::{Bereich, Papier};
use depot_kern::{Isin, messlatte::ibkr::LANGFRIST};
use ibapi::{
    Client,
    contracts::{Contract, ContractDetails, SecurityType},
};
use std::path::Path;

fn bestaetige(details: &ContractDetails, wert: &Isin) -> Result<String, String> {
    kursprobe::pruefe_handelskennung(details, wert)
        .map_err(|_| "ISIN fehlt, weicht ab oder Währung ist nicht EUR.")?;
    let id = details.contract.contract_id;
    let platz = details.contract.primary_exchange.0.as_str();
    if id <= 0 || details.contract.security_type != SecurityType::Stock {
        return Err("conId oder Wertpapierart ungültig.".into());
    }
    if !matches!(platz, "IBIS" | "IBIS2") {
        let name = match platz {
            "" => "fehlt",
            p if p.len() <= 16
                && p.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'.') =>
            {
                p
            }
            _ => "ungültige Angabe",
        };
        let xetra = if details
            .valid_exchanges
            .iter()
            .any(|p| matches!(p.as_str(), "IBIS" | "IBIS2"))
        {
            "ja"
        } else {
            "nein"
        };
        return Err(format!(
            "conId {id} · Primärbörse {name} · Xetra als Handelsplatz gemeldet {xetra} · Primärbörse IBIS oder IBIS2 erforderlich."
        ));
    }
    Ok(format!(
        "bestätigt · {} · EUR · {platz} · conId {id}",
        wert.als_str()
    ))
}

// Keine Primärbörse vorgeben. Ein möglicher Handelsplatz ist kein Beleg dafür.
fn auskunft(
    details: &ContractDetails,
    wert: &Isin,
    nachfragen: impl FnOnce(&Contract) -> Result<Vec<ContractDetails>, String>,
) -> Result<String, String> {
    let erster = bestaetige(details, wert);
    let id = details.contract.contract_id;
    if !details.contract.primary_exchange.0.is_empty()
        || id <= 0
        || details.contract.security_type != SecurityType::Stock
        || kursprobe::pruefe_handelskennung(details, wert).is_err()
    {
        return erster;
    }
    let suche = Contract {
        contract_id: id,
        exchange: "SMART".into(),
        currency: "EUR".into(),
        security_type: SecurityType::Stock,
        ..Contract::default()
    };
    let offen = format!("conId {id} · Primärbörse fehlt");
    let antworten =
        nachfragen(&suche).map_err(|_| format!("{offen} · Rückfrage fehlgeschlagen."))?;
    let [antwort] = antworten.as_slice() else {
        return Err(format!(
            "{offen} · Rückfrage ergab {} Treffer.",
            antworten.len()
        ));
    };
    if antwort.contract.contract_id != id {
        return Err(format!("{offen} · Rückfrage meldet andere conId."));
    }
    bestaetige(antwort, wert)
        .map(|s| format!("{s} · nach Rückfrage"))
        .map_err(|e| format!("Rückfrage · {e}"))
}

pub(super) fn lese(client: &Client, daten: &Path) -> Result<String, String> {
    let papier = Bereich::<Papier>::laden(daten).map_err(|_| "Papierzuordnung nicht lesbar.")?;
    let wert = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN nicht eingerichtet.")?;
    // Wie bei eunl_kontrakt nur genau eine Antwort zur hinterlegten Xetra-conId.
    let details = kursprobe::pruefe_kontrakt(client, &papier, &wert)?;
    auskunft(&details, &wert, |suche| {
        client
            .contract_details_stream(suche)
            .subscribe()
            .and_then(|abo| abo.collect_to_end_within(crate::ibkr::FRIST))
            .map_err(|_| "Rückfrage fehlgeschlagen".into())
    })
}

pub(super) fn melde(probe: Result<String, String>, verbunden: bool) {
    let befund = match (verbunden, probe) {
        (false, _) => "offen · Gateway-Verbindung unklar.".to_owned(),
        (true, Err(grund)) => format!("offen · {grund}"),
        (true, Ok(text)) => text,
    };
    println!("[IBKR-Echt] EUNL-Kontrakt · {befund} · Keine Handelsfreigabe.");
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::contracts::{SecurityIdType, TagValue};

    #[test]
    fn nur_eindeutige_handelskennung_auf_xetra() -> Result<(), String> {
        let wert = Isin::neu("IE00B4L5Y983").map_err(|_| "Testwert")?;
        let mut details = ContractDetails {
            contract: Contract {
                contract_id: 456,
                currency: "EUR".into(),
                primary_exchange: "IBIS".into(),
                security_type: SecurityType::Stock,
                ..Contract::default()
            },
            ..ContractDetails::default()
        };
        assert!(bestaetige(&details, &wert).is_err());
        details.sec_id_list.push(TagValue {
            tag: "ISIN".into(),
            value: wert.als_str().into(),
        });
        assert_eq!(
            bestaetige(&details, &wert)?,
            "bestätigt · IE00B4L5Y983 · EUR · IBIS · conId 456"
        );
        details.contract.primary_exchange = "IBIS2".into();
        assert!(bestaetige(&details, &wert)?.contains("IBIS2"));
        details.contract.security_id_type = Some(SecurityIdType::Isin);
        details.contract.security_id = "DE0007164600".into();
        assert!(bestaetige(&details, &wert).is_err());
        details.contract.security_id = wert.als_str().into();
        details.sec_id_list.clear();
        assert!(bestaetige(&details, &wert).is_ok());
        details.contract.currency = "USD".into();
        assert!(bestaetige(&details, &wert).is_err());
        details.contract.currency = "EUR".into();
        details.contract.primary_exchange = "SMART".into();
        assert!(bestaetige(&details, &wert).is_err());
        details.contract.primary_exchange = "IBIS".into();
        details.contract.contract_id = 0;
        assert!(bestaetige(&details, &wert).is_err());
        Ok(())
    }

    #[test]
    fn rueckfrage_nur_bei_fehlender_boerse() -> Result<(), String> {
        let wert = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "Testwert")?;
        let mut d = ContractDetails {
            contract: Contract {
                contract_id: 456,
                security_type: SecurityType::Stock,
                currency: "EUR".into(),
                ..Contract::default()
            },
            valid_exchanges: vec!["IBIS2".into()],
            ..ContractDetails::default()
        };
        let unerwartet =
            |_: &Contract| -> Result<Vec<ContractDetails>, String> { Err("unerwartet".into()) };
        assert!(auskunft(&d, &wert, unerwartet).is_err_and(|e| e.contains("ISIN")));
        d.sec_id_list.push(TagValue {
            tag: "ISIN".into(),
            value: wert.als_str().into(),
        });
        let mut gut = d.clone();
        gut.contract.primary_exchange = "IBIS2".into();
        let ok = auskunft(&d, &wert, |q| {
            assert_eq!(q.contract_id, 456);
            assert_eq!(q.exchange.0, "SMART");
            assert_eq!(q.currency.0, "EUR");
            assert!(q.primary_exchange.0.is_empty() && q.security_id.is_empty());
            Ok(vec![gut.clone()])
        })?;
        assert!(ok.contains("nach Rückfrage"));
        assert!(auskunft(&d, &wert, |_| Ok(vec![gut.clone(), gut.clone()])).is_err());
        assert!(auskunft(&d, &wert, |_| Ok(vec![d.clone()])).is_err());
        assert!(auskunft(&d, &wert, |_| Ok(vec![])).is_err());
        let mut falsch = gut.clone();
        falsch.contract.contract_id = 789;
        assert!(auskunft(&d, &wert, |_| Ok(vec![falsch])).is_err());
        let mut ohne = gut.clone();
        ohne.sec_id_list.clear();
        assert!(auskunft(&d, &wert, |_| Ok(vec![ohne])).is_err());
        d.contract.primary_exchange = "LSEETF".into();
        assert!(
            auskunft(&d, &wert, |_| Ok(vec![gut])).is_err_and(|e| e.contains("Primärbörse LSEETF"))
        );
        d.contract.primary_exchange = "ABC\nDEF".into();
        assert!(auskunft(&d, &wert, unerwartet).is_err_and(|e| !e.contains("ABC")));
        Ok(())
    }
}
