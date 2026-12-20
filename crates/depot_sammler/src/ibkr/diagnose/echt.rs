//! Zusätzlicher EUR-Nachweis ausschließlich für den lesenden Echtabgleich.
use super::{ABRECHNUNG_NACH_DATUM, abrechnung_am_tag, mit_kontoabo};
use crate::ibkr::{eurocent, lese_bis};
use depot_kern::{Cent, Datum};
use ibapi::Client;
use ibapi::accounts::{AccountSummaryTags, AccountUpdate};
use ibapi::subscriptions::SubscriptionItem;
use std::time::Duration;

const FEHLT: &str = "Kein eindeutiger EUR-Abrechnungsbetrag für den aktuellen Tag.";

pub(in crate::ibkr) fn betrag(
    client: &Client,
    konto: &str,
    tag: Datum,
) -> Result<Cent, &'static str> {
    mit_kontoabo(client, konto, false, |abo| {
        lese(konto, tag, |rest| abo.next_timeout(rest))
    })
}

// Wie bei abrechnung_lesen endet der Auszug bei abgelaufener Frist,
// auch wenn das Abo noch Daten oder eine Endmeldung liefern könnte.
fn mit_restfrist<T>(
    mut naechster: impl FnMut(Duration) -> Option<T>,
) -> impl FnMut(Duration) -> Option<T> {
    move |rest| {
        if rest.is_zero() {
            None
        } else {
            naechster(rest)
        }
    }
}

fn lese(
    konto: &str,
    tag: Datum,
    naechster: impl FnMut(Duration) -> Option<Result<SubscriptionItem<AccountUpdate>, ibapi::Error>>,
) -> Result<Cent, &'static str> {
    let mut gesamt = None;
    let mut wertpapiere = None;
    let mut direkt = None;
    lese_bis(
        mit_restfrist(naechster),
        |update| {
            let a = match update {
                AccountUpdate::End => return Ok(true),
                AccountUpdate::AccountValue(a) => a,
                _ => return Ok(false),
            };
            if a.key.eq_ignore_ascii_case("AccountReady") && !a.value.eq_ignore_ascii_case("true") {
                return Err(FEHLT);
            }
            let key = a.key.strip_prefix("$LEDGER-").unwrap_or(&a.key);
            let ziel = match key {
                ABRECHNUNG_NACH_DATUM => &mut gesamt,
                "SettledCashByDate-S" => &mut wertpapiere,
                AccountSummaryTags::SETTLED_CASH => &mut direkt,
                _ => return Ok(false),
            };
            if a.account.as_deref() != Some(konto) {
                return Err(FEHLT);
            }
            if a.currency != "EUR" {
                return Ok(false);
            }
            let wert = if key == AccountSummaryTags::SETTLED_CASH {
                a.value.as_str()
            } else {
                abrechnung_am_tag(&a.value, tag).ok_or(FEHLT)?
            };
            let betrag = eurocent(wert.strip_prefix('+').unwrap_or(wert)).ok_or(FEHLT)?;
            if betrag < Cent::NULL || ziel.replace(betrag).is_some() {
                return Err(FEHLT);
            }
            Ok(false)
        },
        false,
    )?;
    let betrag = gesamt.ok_or(FEHLT)?;
    if [wertpapiere, direkt]
        .into_iter()
        .flatten()
        .any(|wert| wert != betrag)
    {
        return Err(FEHLT);
    }
    Ok(betrag)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::accounts::AccountValue;

    #[test]
    fn abgelaufene_frist_ruft_das_abo_nicht_mehr_auf() {
        let mut aufrufe = Vec::new();
        let knapp = Duration::from_nanos(1);
        {
            let mut abruf = mit_restfrist(|rest| {
                aufrufe.push(rest);
                Some(AccountUpdate::End)
            });
            assert!(matches!(abruf(knapp), Some(AccountUpdate::End)));
            assert!(abruf(Duration::ZERO).is_none());
        }
        assert_eq!(aufrufe, [knapp]);
    }

    fn zeile(key: &str, konto: &str, waehrung: &str, wert: &str) -> AccountUpdate {
        AccountUpdate::AccountValue(AccountValue {
            key: key.into(),
            account: Some(konto.into()),
            currency: waehrung.into(),
            value: wert.into(),
        })
    }

    fn probe(zeilen: Vec<AccountUpdate>) -> Result<Cent, &'static str> {
        let mut daten = zeilen.into_iter();
        lese("U12345", Datum::neu(2026, 12, 7).ok_or("Tag")?, |_| {
            daten.next().map(|u| Ok(SubscriptionItem::Data(u)))
        })
    }

    #[test]
    fn nur_ein_abgeschlossenes_kontogebundenes_eur_abo_zaehlt() {
        let key = ABRECHNUNG_NACH_DATUM;
        let wert = "20261207:1200;20261208:1300";
        let richtig = || zeile(key, "U12345", "EUR", wert);
        let basis = || zeile(key, "U12345", "BASE", wert);
        let segment = || zeile("SettledCashByDate-S", "U12345", "EUR", "20261207:1200.00");
        assert_eq!(
            probe(vec![basis(), richtig(), segment(), AccountUpdate::End]),
            Ok(Cent(120_000))
        );
        assert!(probe(vec![richtig()]).is_err());
        assert!(probe(vec![basis(), segment(), AccountUpdate::End]).is_err());
        for falsch in [
            richtig(),
            zeile(key, "U99999", "EUR", wert),
            zeile("SettledCashByDate-S", "U12345", "EUR", "20261207:1199"),
            zeile("SettledCash", "U12345", "EUR", "1201"),
            zeile("AccountReady", "U12345", "", "false"),
        ] {
            assert!(probe(vec![richtig(), falsch, AccountUpdate::End]).is_err());
        }
        for falsch in [
            "20261208:1200",
            "20261207:-1",
            "20261207:1.001",
            "20261207:1;20261207:2",
        ] {
            assert!(
                probe(vec![
                    zeile(key, "U12345", "EUR", falsch),
                    AccountUpdate::End
                ])
                .is_err()
            );
        }
    }
}
