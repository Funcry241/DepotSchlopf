use super::super::{AccountGroup, AccountSummaryResult, lese_bis, orders_lesen, positionen_lesen};
use super::{
    Bereich, Client, Fehler, Papier, Papierpilot, Pilotabfrage, SITZUNG, ZEITFENSTER,
    exakt_papierkonto, gateway_uhr, pilotfehler, verbindung_unterbrochen,
};
// Nur die Saldenprüfung für einen alten Papier-Erstversuch ohne Bestand.
// Das Ergebnis belegt weder den Auftragsverlauf noch einen Storno.
use super::super::{AccountSummary, AccountSummaryTags, Cent, eurocent, salden};

pub(super) fn pruefe_summen(
    zeilen: &[AccountSummary],
    konto: &str,
    soll_mit_ueberschuss: Cent,
) -> Result<(), &'static str> {
    let stand = salden(zeilen, konto)?;
    if soll_mit_ueberschuss <= Cent::NULL || stand.gesamt != soll_mit_ueberschuss {
        return Err("Gesamtbargeld weicht vom Papierjournal ab.");
    }
    if !zeilen.iter().any(|a| {
        matches!(a.tag.as_str(), "CashBalance" | "$LEDGER-CashBalance")
            && a.currency == "EUR"
            && eurocent(&a.value) == Some(soll_mit_ueberschuss)
    }) {
        return Err("EUR-Währungsbestand weicht vom Papierjournal ab.");
    }
    for tag in [
        AccountSummaryTags::TOTAL_CASH_VALUE,
        AccountSummaryTags::NET_LIQUIDATION,
    ] {
        let mut werte = zeilen.iter().filter(|a| a.tag == tag);
        let wert = werte.next().ok_or("Erforderliche Kontosumme fehlt.")?;
        if werte.next().is_some()
            || wert.account != konto
            || wert.currency != "EUR"
            || eurocent(&wert.value) != Some(soll_mit_ueberschuss)
        {
            return Err("Kontosumme ist mehrdeutig oder weicht vom Papierjournal ab.");
        }
    }
    Ok(())
}

pub(super) fn abgleichen(
    pilot: &mut Papierpilot,
    papier: &Bereich<Papier>,
    a: &Pilotabfrage,
) -> Result<(), &'static str> {
    let konto = papier.konto();
    let jetzt = crate::jetzt().ok_or(ZEITFENSTER)?;
    let soll = pilot.stand().vortag_soll(konto, jetzt)?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", papier.port()))
        .client_id(depot_kern::ibkr_papier::AUFTRAGS_CLIENT_ID)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|_| SITZUNG)?;
    exakt_papierkonto(&client, papier)?;
    let start = gateway_uhr(&client).map_err(Fehler::text)?;
    let leer = || {
        if !orders_lesen(&client, konto, false)?.is_empty()
            || !positionen_lesen(&client, konto, false)?.is_empty()
        {
            return Err("Bestand oder offene Order im Papierkonto. Tagesauszug prüfen.");
        }
        Ok(())
    };
    leer()?;
    let tags = [
        AccountSummaryTags::TOTAL_CASH_VALUE,
        AccountSummaryTags::NET_LIQUIDATION,
        AccountSummaryTags::LEDGER_ALL,
    ];
    let stream = client
        .account_summary(&AccountGroup("All".into()), &tags)
        .map_err(|_| SITZUNG)?;
    let mut werte = Vec::new();
    let ergebnis = lese_bis(
        |rest| stream.next_timeout(rest),
        |z| match z {
            AccountSummaryResult::End => Ok(true),
            AccountSummaryResult::Summary(a) => {
                werte.push(a);
                Ok(false)
            }
        },
        false,
    );
    stream.cancel();
    ergebnis?;
    pruefe_summen(&werte, konto, soll)?;
    leer()?;
    exakt_papierkonto(&client, papier)?;
    let ende = gateway_uhr(&client).map_err(Fehler::text)?;
    let tag = jetzt.frankfurt_tag().ok_or(ZEITFENSTER)?;
    if ende < start
        || [start, ende, crate::jetzt().ok_or(ZEITFENSTER)?]
            .iter()
            .any(|z| z.frankfurt_tag() != Some(tag))
        || !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code))
    {
        return Err(SITZUNG);
    }
    pilot
        .belege_vortag(papier, a, ende, soll)
        .map_err(|e| pilotfehler(&e))?;
    println!(
        "[IBKR-Papier] Versuch abgeschlossen, heutiger Stand passt, Verlauf unbelegt. Neuer Vollabgleich erforderlich."
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    fn zeilen() -> Vec<AccountSummary> {
        ["CashBalance", "TotalCashValue", "NetLiquidation"]
            .into_iter()
            .map(|tag| AccountSummary {
                account: "DU1234".into(),
                currency: "EUR".into(),
                tag: tag.into(),
                value: "1200.0000".into(),
            })
            .collect()
    }

    #[test]
    fn weg_v_vergleicht_mit_dem_gesamten_papierkonto() {
        let z = zeilen();
        assert_eq!(pruefe_summen(&z, "DU1234", Cent(120_000)), Ok(()));
        assert!(pruefe_summen(&z, "DU1234", Cent(100_000)).is_err());
        assert!(pruefe_summen(&z, "DU9876", Cent(120_000)).is_err());
    }

    #[test]
    fn weg_v_sperrt_bei_abweichendem_waehrungsbestand() -> Result<(), String> {
        let mut z = zeilen();
        z.first_mut().ok_or("Saldo")?.value = "1199.99".into();
        assert!(pruefe_summen(&z, "DU1234", Cent(120_000)).is_err());
        Ok(())
    }

    #[test]
    fn weg_v_verlangt_eindeutige_centgenaue_eurowerte() -> Result<(), String> {
        for i in [1, 2] {
            let gesperrt = |z: &[AccountSummary]| {
                assert!(pruefe_summen(z, "DU1234", Cent(120_000)).is_err());
            };
            let mut z = zeilen();
            z.remove(i);
            gesperrt(&z);
            let mut z = zeilen();
            z.push(z.get(i).ok_or("Saldo")?.clone());
            gesperrt(&z);
            let mut z = zeilen();
            z.get_mut(i).ok_or("Saldo")?.account = "All".into();
            gesperrt(&z);
            let mut z = zeilen();
            z.get_mut(i).ok_or("Saldo")?.currency = "USD".into();
            gesperrt(&z);
            for wert in ["1199.99", "1200.01", "1200.001", ""] {
                let mut z = zeilen();
                z.get_mut(i).ok_or("Saldo")?.value = wert.into();
                gesperrt(&z);
            }
        }
        Ok(())
    }
}
