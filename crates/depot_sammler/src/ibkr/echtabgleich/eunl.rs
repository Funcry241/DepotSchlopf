//! Zusätzliche Kontraktauskunft in der bereits geprüften Cash-Sitzung.
//! Kein Freigabebeleg. Der Versand prüft weiterhin selbst in seiner Sitzung.
use crate::ibkr::kursprobe;
use depot_journal::bereich::{Bereich, Papier};
use depot_kern::{Isin, messlatte::ibkr::LANGFRIST};
use ibapi::{Client, contracts::ContractDetails};
use std::path::Path;

fn bestaetige(details: &ContractDetails, wert: &Isin) -> Result<String, &'static str> {
    kursprobe::pruefe_handelskennung(details, wert)
        .map_err(|_| "ISIN fehlt, weicht ab oder Währung ist nicht EUR.")?;
    let id = details.contract.contract_id;
    let platz = details.contract.primary_exchange.0.as_str();
    if id <= 0 || !matches!(platz, "IBIS" | "IBIS2") {
        return Err("conId oder Xetra-Primärbörse nicht bestätigt.");
    }
    Ok(format!(
        "bestätigt · {} · EUR · {platz} · conId {id}",
        wert.als_str()
    ))
}

pub(super) fn lese(client: &Client, daten: &Path) -> Result<String, &'static str> {
    let papier = Bereich::<Papier>::laden(daten).map_err(|_| "Papierzuordnung nicht lesbar.")?;
    let wert = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN nicht eingerichtet.")?;
    // Wie bei eunl_kontrakt nur genau eine Antwort zur hinterlegten Xetra-conId.
    let details = kursprobe::pruefe_kontrakt(client, &papier, &wert)?;
    bestaetige(&details, &wert)
}

pub(super) fn melde(probe: Result<String, &'static str>, verbunden: bool) {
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
    use ibapi::contracts::{Contract, SecurityIdType, SecurityType, TagValue};

    #[test]
    fn nur_eindeutige_handelskennung_auf_xetra() -> Result<(), &'static str> {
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
}
