//! Nur für die bereits identifizierte Papier-Sitzung. $LEDGER:ALL allein
//! unterscheidet einen EUR-Bestand nicht von der Basiswährung.
use super::{
    AccountGroup, AccountSummary, AccountSummaryResult, AccountSummaryTags, Client, eurocent,
    lese_bis,
};

const FALSCH: &str = "Basiswährung des Papierkontos widerspricht EUR.";

fn auswerten(zeilen: &[AccountSummary], konto: &str) -> Result<bool, &'static str> {
    let mut saldo = None;
    for z in zeilen {
        if z.account != konto && z.account != "All" {
            return Err("Basiswährung gehört zu einem anderen Konto.");
        }
        if z.tag.eq_ignore_ascii_case("AccountReady") && !z.value.eq_ignore_ascii_case("true") {
            return Err("Papierkonto ist nicht bereit.");
        }
        if matches!(z.tag.as_str(), "Currency" | "$LEDGER-Currency")
            && !matches!(z.value.as_str(), "BASE" | "EUR")
        {
            return Err(FALSCH);
        }
        if !matches!(z.currency.as_str(), "" | "BASE" | "EUR") {
            return Err(FALSCH);
        }
        if matches!(z.tag.as_str(), "CashBalance" | "$LEDGER-CashBalance") {
            if saldo.is_some() || eurocent(&z.value).is_none() {
                return Err("Basissaldo ist nicht eindeutig lesbar.");
            }
            saldo = Some(z.currency == "EUR");
        }
    }
    Ok(saldo == Some(true))
}

pub(super) fn euro(client: &Client, konto: &str) -> Result<bool, &'static str> {
    // Getrennte, rein lesende Anfrage nach Ende des normalen Summenabrufs.
    let antwort = client
        .account_summary(&AccountGroup("All".into()), &[AccountSummaryTags::LEDGER])
        .map_err(|_| "Basiswährung nicht abrufbar.")?;
    let mut daten = Vec::new();
    let ende = lese_bis(
        |rest| antwort.next_timeout(rest),
        |zeile| match zeile {
            AccountSummaryResult::End => Ok(true),
            AccountSummaryResult::Summary(a) => {
                daten.push(a);
                Ok(false)
            }
        },
        false,
    );
    antwort.cancel();
    ende?;
    if !client.is_connected() {
        return Err("Papierverbindung während der Währungsprüfung beendet.");
    }
    auswerten(&daten, konto)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_ein_eindeutiger_basissaldo_belegt_euro() {
        let konto = "DU12345";
        let zeile = |id: &str, waehrung: &str, wert: &str| AccountSummary {
            account: id.into(),
            tag: "CashBalance".into(),
            currency: waehrung.into(),
            value: wert.into(),
        };
        let eur = || zeile(konto, "EUR", "1250.00");
        let mut fremd = zeile(konto, "BASE", "USD");
        fremd.tag = "Currency".into();
        assert_eq!(auswerten(&[eur(), fremd], konto), Err(FALSCH));
        let mut offen = zeile(konto, "", "false");
        offen.tag = "AccountReady".into();
        assert!(auswerten(&[eur(), offen], konto).is_err());
        assert_eq!(auswerten(&[eur()], konto), Ok(true));
        assert_eq!(auswerten(&[], konto), Ok(false));
        assert_eq!(auswerten(&[zeile(konto, "BASE", "1")], konto), Ok(false));
        assert_eq!(
            auswerten(&[eur(), zeile(konto, "USD", "0")], konto),
            Err(FALSCH)
        );
        assert!(auswerten(&[eur(), eur()], konto).is_err());
        assert!(auswerten(&[zeile("DU12346", "EUR", "1")], konto).is_err());
        assert!(auswerten(&[zeile(konto, "EUR", "NaN")], konto).is_err());
    }
}
