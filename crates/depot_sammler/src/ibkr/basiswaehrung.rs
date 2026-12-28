//! Nur für die bereits identifizierte Papier-Sitzung. $LEDGER:ALL allein
//! unterscheidet einen EUR-Bestand nicht von der Basiswährung.
use super::{
    AccountGroup, AccountSummary, AccountSummaryResult, AccountSummaryTags, Client, eurocent,
    lese_bis,
};

const FALSCH: &str = "Basiswährung des Papierkontos widerspricht EUR.";

fn auswerten(zeilen: &[AccountSummary], konto: &str) -> Result<bool, &'static str> {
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
    }

    let mut salden = zeilen
        .iter()
        .filter(|z| matches!(z.tag.as_str(), "CashBalance" | "$LEDGER-CashBalance"))
        .peekable();
    let Some(erste) = salden.next() else {
        return Ok(false);
    };
    let wert = eurocent(&erste.value).ok_or_else(|| lesefehler(&erste.value))?;
    if salden.peek().is_none() {
        return Ok(erste.currency == "EUR");
    }

    // Auch identische Mehrfachmeldungen bleiben ein Halt. Alle Zeilen
    // prüfen, damit zwei gleiche Werte keinen späteren Widerspruch verdecken.
    let mut fehlt = erste.currency.is_empty();
    let mut gemischt = false;
    let mut gleich = true;
    for z in salden {
        fehlt |= z.currency.is_empty();
        gemischt |= z.currency != erste.currency;
        gleich &= eurocent(&z.value).ok_or_else(|| lesefehler(&z.value))? == wert;
    }
    Err(match (fehlt, gemischt, erste.currency.as_str(), gleich) {
        (true, _, _, _) => "Basissaldo mehrfach gemeldet, Währungsangabe fehlt.",
        (_, true, _, true) => "Basissaldo als BASE und EUR mit gleichem Zahlenwert gemeldet.",
        (_, true, _, false) => {
            "Basissaldo als BASE und EUR mit abweichenden Zahlenwerten gemeldet."
        }
        (_, _, "EUR", true) => "Basissaldo in EUR mehrfach mit gleichem Betrag gemeldet.",
        (_, _, "EUR", false) => "Basissaldo in EUR mit widersprüchlichen Beträgen gemeldet.",
        (_, _, _, true) => "Basissaldo als BASE mehrfach mit gleichem Betrag gemeldet.",
        (_, _, _, false) => "Basissaldo als BASE mit widersprüchlichen Beträgen gemeldet.",
    })
}

// Nur für die Diagnose nach einer Ablehnung. Ausschließlich eurocent
// entscheidet, ob ein Betrag verwendbar ist. Keine Rohdaten im Protokoll.
fn lesefehler(wert: &str) -> &'static str {
    if wert.is_empty() {
        return "Basissaldo ohne Betrag gemeldet.";
    }
    let zahl = wert.strip_prefix('-').unwrap_or(wert);
    let (ganz, bruch) = zahl.split_once('.').unwrap_or((zahl, ""));
    if ganz.is_empty()
        || !ganz
            .bytes()
            .chain(bruch.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return "Basissaldo hat ein ungültiges Zahlenformat.";
    }
    if bruch.bytes().skip(2).any(|b| b != b'0') {
        return "Basissaldo enthält Bruchteile eines Cents.";
    }
    "Basissaldo liegt außerhalb des darstellbaren Centbereichs."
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

    fn zeile(waehrung: &str, wert: &str) -> AccountSummary {
        AccountSummary {
            account: "DU12345".into(),
            tag: "$LEDGER-CashBalance".into(),
            currency: waehrung.into(),
            value: wert.into(),
        }
    }

    #[test]
    fn mehrfachmeldung_prueft_alle_werte_unabhaengig_von_der_reihenfolge() {
        for (erste, zweite, wert, meldung) in [
            (
                "EUR",
                "EUR",
                "1267.8900",
                "Basissaldo in EUR mehrfach mit gleichem Betrag gemeldet.",
            ),
            (
                "EUR",
                "EUR",
                "1267.88",
                "Basissaldo in EUR mit widersprüchlichen Beträgen gemeldet.",
            ),
            (
                "BASE",
                "BASE",
                "1267.89",
                "Basissaldo als BASE mehrfach mit gleichem Betrag gemeldet.",
            ),
            (
                "BASE",
                "BASE",
                "-1267.89",
                "Basissaldo als BASE mit widersprüchlichen Beträgen gemeldet.",
            ),
            (
                "BASE",
                "EUR",
                "1267.890",
                "Basissaldo als BASE und EUR mit gleichem Zahlenwert gemeldet.",
            ),
            (
                "BASE",
                "EUR",
                "1267.90",
                "Basissaldo als BASE und EUR mit abweichenden Zahlenwerten gemeldet.",
            ),
            (
                "",
                "EUR",
                "1267.89",
                "Basissaldo mehrfach gemeldet, Währungsangabe fehlt.",
            ),
        ] {
            let mut start = zeile(erste, "1267.89");
            start.tag = "CashBalance".into();
            let mut daten = [start, zeile(zweite, wert)];
            assert_eq!(auswerten(&daten, "DU12345"), Err(meldung));
            daten.reverse();
            assert_eq!(auswerten(&daten, "DU12345"), Err(meldung));
        }
        let eur = || zeile("EUR", "1.0");
        assert_eq!(
            auswerten(&[eur(), eur(), zeile("EUR", "1.01")], "DU12345"),
            Err("Basissaldo in EUR mit widersprüchlichen Beträgen gemeldet.")
        );
        assert_eq!(
            auswerten(&[eur(), eur(), zeile("USD", "1")], "DU12345"),
            Err(FALSCH)
        );
    }

    #[test]
    fn unlesbare_werte_bleiben_auch_als_weitere_meldung_ein_halt() {
        for (wert, grund) in [
            ("", "Basissaldo ohne Betrag gemeldet."),
            ("NaN", "Basissaldo hat ein ungültiges Zahlenformat."),
            ("1,23", "Basissaldo hat ein ungültiges Zahlenformat."),
            ("-1.00x", "Basissaldo hat ein ungültiges Zahlenformat."),
            ("-1.001", "Basissaldo enthält Bruchteile eines Cents."),
            (
                "92233720368547758.08",
                "Basissaldo liegt außerhalb des darstellbaren Centbereichs.",
            ),
        ] {
            let unlesbar = || zeile("EUR", wert);
            assert_eq!(auswerten(&[unlesbar()], "DU12345"), Err(grund));
            assert_eq!(
                auswerten(&[zeile("EUR", "1"), unlesbar()], "DU12345"),
                Err(grund)
            );
        }
        assert_eq!(auswerten(&[zeile("EUR", "-1.23000")], "DU12345"), Ok(true));
        assert_eq!(auswerten(&[zeile("", "1")], "DU12345"), Ok(false));
    }
}
