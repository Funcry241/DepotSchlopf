//! Die Primärnotierung bleibt unverändert. Nur eine gesonderte Auskunft
//! derselben Sitzung darf die Xetra-Zuordnung für EUNL mit AEB belegen.
use super::{Contract, ContractDetails, Isin, SecurityIdType, SecurityType, pruefe_handelskennung};
use depot_kern::messlatte::ibkr::LANGFRIST;

const OFFEN: &str = "EUNL · AEB · Xetra-Nachweis fehlt oder widerspricht dem SMART-Kontrakt.";
const MEHRDEUTIG: &str = "EUNL · AEB · Xetra-Abfrage ohne eindeutigen Treffer.";
const AUSFALL: &str = "EUNL · AEB · Xetra-Abfrage fehlgeschlagen.";

// Die lokale Zuordnung und beide Brokerantworten müssen unabhängig passen.
// Diese Kennung dient ausschließlich der Eingrenzung, nie als Ersatz für einen Beleg.
const EUNL_AEB: i32 = 100_292_038;

fn merkmale(d: &ContractDetails, isin: &Isin, platz: &str) -> bool {
    let k = &d.contract;
    k.contract_id == EUNL_AEB
        && k.primary_exchange.0 == "AEB"
        && k.security_type == SecurityType::Stock
        && k.combo_legs.is_empty()
        && k.delta_neutral_contract.is_none()
        && pruefe_handelskennung(d, isin).is_ok()
        && d.valid_exchanges.iter().any(|p| p == platz)
        && d.order_types.iter().any(|typ| typ == "LMT")
        && d.agg_group >= 0
}

pub(super) fn handelsplatz(
    smart: &ContractDetails,
    isin: &Isin,
) -> Result<&'static str, &'static str> {
    if isin.als_str() != LANGFRIST.etf_isin
        || smart.contract.exchange.0 != "SMART"
        || !merkmale(smart, isin, "SMART")
    {
        return Err("EUNL · AEB · SMART-Kennung oder Handelsmerkmale unvollständig.");
    }
    // Beide Codes gehören zu Xetra. Genau einen gemeldeten Platz abfragen,
    // bei Widerspruch keinen zweiten Versuch über eine andere Route machen.
    let platz = ["IBIS2", "IBIS"]
        .into_iter()
        .find(|p| smart.valid_exchanges.iter().any(|v| v == p))
        .ok_or("EUNL · AEB · Kein Xetra-Handelsplatz gemeldet.")?;
    Ok(platz)
}

pub(super) fn direktbeleg(
    direkt: &ContractDetails,
    smart: &ContractDetails,
    isin: &Isin,
    platz: &str,
) -> Result<(), &'static str> {
    if direkt.contract.exchange.0 != platz {
        return Err("EUNL · AEB · Xetra-Handelsplatz nicht eindeutig zurückgemeldet.");
    }
    if direkt.contract.contract_id != smart.contract.contract_id {
        return Err("EUNL · AEB · Xetra meldet eine andere conId.");
    }
    if !merkmale(direkt, isin, platz) || direkt.agg_group != smart.agg_group {
        return Err(OFFEN);
    }
    Ok(())
}

pub(super) fn nachweis(
    smart: &ContractDetails,
    isin: &Isin,
    lesen: impl FnOnce(&Contract) -> Result<Vec<ContractDetails>, ()>,
) -> Result<ContractDetails, &'static str> {
    let platz = handelsplatz(smart, isin)?;
    let anfrage = Contract {
        exchange: platz.into(),
        currency: "EUR".into(),
        security_type: SecurityType::Stock,
        security_id_type: Some(SecurityIdType::Isin),
        security_id: isin.als_str().to_owned(),
        ..Contract::default()
    };
    let mut antworten = lesen(&anfrage).map_err(|()| AUSFALL)?.into_iter();
    let direkt = antworten.next().ok_or(MEHRDEUTIG)?;
    if antworten.next().is_some() {
        return Err(MEHRDEUTIG);
    }
    direktbeleg(&direkt, smart, isin, platz)?;
    Ok(direkt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::contracts::TagValue;

    fn antwort(platz: &str) -> ContractDetails {
        ContractDetails {
            contract: Contract {
                contract_id: EUNL_AEB,
                currency: "EUR".into(),
                exchange: platz.into(),
                primary_exchange: "AEB".into(),
                security_type: SecurityType::Stock,
                ..Contract::default()
            },
            sec_id_list: vec![TagValue {
                tag: "ISIN".into(),
                value: LANGFRIST.etf_isin.into(),
            }],
            valid_exchanges: vec!["SMART".into(), platz.into()],
            order_types: vec!["LMT".into()],
            agg_group: 2,
            ..ContractDetails::default()
        }
    }

    #[test]
    fn widerspruch_vor_xetra_streamende() -> Result<(), &'static str> {
        use super::super::{AUSFALL, KONFLIKT, handelsmerkmale, schutzliste};
        let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN")?;
        let mut smart = antwort("SMART");
        smart.valid_exchanges.push("IBIS2".into());
        for fall in 0..5 {
            let direkt = fall < 3;
            let mut d = if direkt {
                antwort("IBIS2")
            } else {
                smart.clone()
            };
            match fall {
                0 => d.agg_group = 5,
                1 => d.contract.primary_exchange = "LSE".into(),
                3 => d.order_types.clear(),
                _ => {}
            }
            let mut daten = [Ok(ibapi::subscriptions::SubscriptionItem::Data(d))].into_iter();
            let befund = schutzliste(
                |_| daten.next(),
                |_| Err(ibapi::Error::Timeout),
                |teil| handelsmerkmale(teil, &isin, direkt.then_some((&smart, "IBIS2"))),
            );
            assert_eq!(
                befund.err(),
                Some(if matches!(fall, 2 | 4) {
                    AUSFALL
                } else {
                    KONFLIKT
                })
            );
        }
        Ok(())
    }

    #[test]
    fn unabhaengige_suche_ohne_vorgegebene_id_oder_primaerboerse() -> Result<(), &'static str> {
        let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN")?;
        for platz in ["IBIS", "IBIS2"] {
            let mut smart = antwort("SMART");
            smart.valid_exchanges = vec!["SMART".into(), platz.into()];
            let direkt = nachweis(&smart, &isin, |q| {
                assert_eq!(q.exchange.0, platz);
                assert!(q.primary_exchange.0.is_empty());
                assert_eq!(q.contract_id, 0);
                assert_eq!(q.security_id_type, Some(SecurityIdType::Isin));
                assert_eq!(q.security_id, isin.als_str());
                assert_eq!(q.security_type, SecurityType::Stock);
                assert_eq!(q.currency.0, "EUR");
                Ok(vec![antwort(platz)])
            })?;
            assert_eq!(direkt.contract.exchange.0, platz);
            assert_eq!(smart.contract.exchange.0, "SMART");
            assert_eq!(smart.contract.primary_exchange.0, "AEB");
        }
        Ok(())
    }

    #[test]
    fn widerspruch_in_jeder_antwort_sperrt() -> Result<(), &'static str> {
        let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN")?;
        let mut smart = antwort("SMART");
        smart.valid_exchanges = vec!["SMART".into(), "IBIS2".into()];
        let gut = antwort("IBIS2");
        let fehler: &[fn(&mut ContractDetails)] = &[
            |d| d.contract.contract_id += 1,
            |d| d.contract.currency = "USD".into(),
            |d| d.contract.primary_exchange = "LSEETF".into(),
            |d| d.contract.security_type = SecurityType::Option,
            |d| d.contract.exchange = "AEB".into(),
            |d| d.sec_id_list.clear(),
            |d| {
                d.sec_id_list.push(TagValue {
                    tag: "ISIN".into(),
                    value: "DE0007164600".into(),
                });
            },
            |d| d.valid_exchanges.clear(),
            |d| d.order_types.clear(),
            |d| d.agg_group = -1,
            |d| d.agg_group = 5,
        ];
        for veraendere in fehler {
            let mut falsch = gut.clone();
            veraendere(&mut falsch);
            assert!(nachweis(&smart, &isin, |_| Ok(vec![falsch])).is_err());
            let mut falsch = smart.clone();
            veraendere(&mut falsch);
            assert!(nachweis(&falsch, &isin, |_| Ok(vec![gut.clone()])).is_err());
        }
        assert!(nachweis(&smart, &isin, |_| Err(())).is_err());
        assert!(nachweis(&smart, &isin, |_| Ok(vec![])).is_err());
        assert!(nachweis(&smart, &isin, |_| Ok(vec![gut.clone(), gut])).is_err());
        assert!(nachweis(&smart, &isin, |_| Ok(vec![antwort("SMART")])).is_err());
        smart.valid_exchanges = vec!["SMART".into()];
        assert!(nachweis(&smart, &isin, |_| Ok(vec![antwort("IBIS2")])).is_err());
        Ok(())
    }
}
