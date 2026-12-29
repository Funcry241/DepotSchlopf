//! Teilt die Struktur der Broker-Antwort, ohne Beträge, Kontonummern oder Broker-Freitext auszugeben.

pub(super) mod echt;

use std::collections::BTreeMap;
use std::time::Duration;

use depot_kern::{Cent, Datum, Zeitpunkt};
use ibapi::Client;
use ibapi::accounts::types::AccountId;
use ibapi::accounts::{AccountSummary, AccountSummaryTags, AccountUpdate};
use ibapi::subscriptions::SubscriptionItem;

const ABRECHNUNG_NACH_DATUM: &str = "SettledCashByDate";

pub(super) fn zeile(text: &str) {
    println!("[IBKR-Diagnose] {text}");
}

pub(super) fn fehler(aktiv: bool, fehler: &ibapi::Error) {
    if aktiv && let ibapi::Error::Notice(meldung) = fehler {
        zeile(&format!("Gateway-Code {}", meldung.code));
    }
}

fn tag(tag: &str) -> &str {
    if matches!(
        tag.strip_prefix("$LEDGER-").unwrap_or(tag),
        AccountSummaryTags::ACCOUNT_TYPE
            | AccountSummaryTags::TOTAL_CASH_VALUE
            | AccountSummaryTags::SETTLED_CASH
            | AccountSummaryTags::AVAILABLE_FUNDS
            | AccountSummaryTags::BUYING_POWER
            | "CashBalance"
            | "TotalCashBalance"
            | ABRECHNUNG_NACH_DATUM
            | "Currency"
            | "RealCurrency"
    ) {
        tag
    } else {
        "sonstiger Tag"
    }
}

fn wertform(wert: &str) -> String {
    let (zeichen, zahl) = if let Some(zahl) = wert.strip_prefix('-') {
        ("minus", zahl)
    } else if let Some(zahl) = wert.strip_prefix('+') {
        ("plus", zahl)
    } else {
        ("ohne Vorzeichen", wert)
    };
    let (ganz, dezimal) = zahl.split_once('.').unwrap_or((zahl, ""));
    if wert.is_empty() {
        "leer".into()
    } else if !ganz.is_empty()
        && ganz
            .bytes()
            .chain(dezimal.bytes())
            .all(|b| b.is_ascii_digit())
    {
        format!("{zeichen}, {} Nachkommastellen", dezimal.len())
    } else {
        "Text oder anderes Format".into()
    }
}

fn form(a: &AccountSummary, konto: &str) -> String {
    let klasse = match a.account.as_str() {
        n if n == konto => "eigen",
        "All" => "All",
        "" => "leer",
        _ => "fremd",
    };
    let waehrung = match a.currency.as_str() {
        "" => "leer",
        "BASE" => "BASE",
        w if w.len() == 3 && w.bytes().all(|b| b.is_ascii_uppercase()) => w,
        _ => "unbekannt",
    };
    let name = tag(&a.tag);
    let wert = if name == AccountSummaryTags::ACCOUNT_TYPE && a.account == konto {
        super::kontostruktur_text(&a.value).to_owned()
    } else {
        wertform(&a.value)
    };
    format!("{name} | {waehrung} | {klasse} | {wert}")
}

fn eur_wert<'a>(
    zeilen: &'a [AccountSummary],
    konto: &str,
    tags: &[&str],
    waehrungszeile: bool,
) -> Option<&'a str> {
    let mut treffend = zeilen.iter().filter(|a| {
        a.currency == "EUR"
            && (a.account == konto || (waehrungszeile && a.account == "All"))
            && tags.contains(&a.tag.as_str())
    });
    let wert = treffend.next()?;
    if waehrungszeile || tags == [AccountSummaryTags::SETTLED_CASH] {
        return treffend.next().is_none().then_some(wert.value.as_str());
    }
    let normalisiert = dezimal_normalisiert(&wert.value)?;
    treffend
        .all(|zeile| dezimal_normalisiert(&zeile.value) == Some(normalisiert))
        .then_some(wert.value.as_str())
}

fn dezimal_normalisiert(wert: &str) -> Option<(bool, &str, &str)> {
    let negativ = wert.starts_with('-');
    let zahl = wert.strip_prefix(['-', '+']).unwrap_or(wert);
    let (ganz, dezimal) = zahl.split_once('.').unwrap_or((zahl, ""));
    if ganz.is_empty()
        || !ganz
            .bytes()
            .chain(dezimal.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let ganz = ganz.trim_start_matches('0');
    let dezimal = dezimal.trim_end_matches('0');
    Some((
        negativ && !(ganz.is_empty() && dezimal.is_empty()),
        ganz,
        dezimal,
    ))
}

fn werte_gleich(links: Option<&str>, rechts: Option<&str>) -> &'static str {
    match (
        links.and_then(dezimal_normalisiert),
        rechts.and_then(dezimal_normalisiert),
    ) {
        (Some(a), Some(b)) => passt_zum_start(a == b),
        _ => "unbekannt",
    }
}

pub(super) fn summen(zeilen: &[AccountSummary], konto: &str) {
    let mut formen = BTreeMap::new();
    let mut anzahl = BTreeMap::new();
    for a in zeilen {
        let n = formen.entry(form(a, konto)).or_insert(0_usize);
        *n = n.saturating_add(1);
        let n = anzahl.entry(tag(&a.tag)).or_insert(0_usize);
        *n = n.saturating_add(1);
    }
    for (form, n) in formen {
        zeile(&format!("{form} | {n}×"));
    }
    for (tag, n) in anzahl {
        zeile(&format!("Zeilen für {tag}: {n}"));
    }
    for tag in [
        AccountSummaryTags::TOTAL_CASH_VALUE,
        AccountSummaryTags::SETTLED_CASH,
        AccountSummaryTags::AVAILABLE_FUNDS,
        AccountSummaryTags::ACCOUNT_TYPE,
        AccountSummaryTags::BUYING_POWER,
    ] {
        if zeilen.iter().all(|a| a.tag != tag) {
            zeile(&format!("Zeilen für {tag}: 0"));
        }
    }
    let kontowert = |tag| eur_wert(zeilen, konto, &[tag], false);
    let gesamt = kontowert(AccountSummaryTags::TOTAL_CASH_VALUE);
    let verfuegbar = kontowert(AccountSummaryTags::AVAILABLE_FUNDS);
    let ledger = eur_wert(zeilen, konto, &["CashBalance", "$LEDGER-CashBalance"], true);
    for (name, links, rechts) in [
        (
            "BuyingPower gleich AvailableFunds",
            kontowert(AccountSummaryTags::BUYING_POWER),
            verfuegbar,
        ),
        (
            "SettledCash gleich TotalCashValue",
            kontowert(AccountSummaryTags::SETTLED_CASH),
            gesamt,
        ),
        ("AvailableFunds gleich TotalCashValue", verfuegbar, gesamt),
        ("EUR-CashBalance gleich TotalCashValue", ledger, gesamt),
    ] {
        zeile(&format!("{name}: {}", werte_gleich(links, rechts)));
    }
    let passt = gesamt
        .and_then(super::eurocent)
        .map_or("unbekannt", |betrag| {
            passt_zum_start(betrag >= depot_kern::messlatte::ibkr::LANGFRIST.startkapital)
        });
    zeile(&format!("Gesamtbargeld erreicht das Startbudget: {passt}"));
}

pub(super) fn abrechnung(client: &Client, konto: &str) {
    let antwort = abrechnung_abrufen(client, konto, true);
    let meldung = match &antwort {
        Ok(befund) => {
            let heute = crate::jetzt().and_then(Zeitpunkt::frankfurt_tag);
            let tageswert = heute.and_then(|tag| befund.eur_am_tag(tag));
            format!(
                "{} | Heutiger EUR-Wert centgenau: {}",
                befund.nach_datum(),
                passt_zum_start(tageswert.is_some()),
            )
        }
        Err(grund) => (*grund).into(),
    };
    zeile(&format!(
        "Zusatzabruf {ABRECHNUNG_NACH_DATUM} (EUR): {meldung}"
    ));
    if let Ok(befund) = antwort {
        zeile(&format!(
            "Zusatzabruf SettledCash (Zeilen): EUR {} | BASE {}",
            passt_zum_start(befund.eur_zeile),
            passt_zum_start(befund.basis_zeile),
        ));
    }
}

struct Abrechnungsbefund {
    summen: Vec<AccountSummary>,
    datiert_eur: Option<String>,
    datiert_basis: bool,
    eur_zeile: bool,
    basis_zeile: bool,
}

impl Abrechnungsbefund {
    fn nach_datum(&self) -> String {
        abrechnung_nach_datum(self.datiert_eur.as_deref(), self.datiert_basis)
    }

    fn eur_am_tag(&self, tag: Datum) -> Option<Cent> {
        // IBKR meldet für spätere Termine kumulative Beträge der künftigen Abrechnung.
        let betrag = abrechnung_am_tag(self.datiert_eur.as_deref()?, tag)?;
        super::eurocent(betrag.strip_prefix('+').unwrap_or(betrag))
    }
}

pub(super) fn abrechnung_mit_summen(
    client: &Client,
    konto: &str,
    tag: Datum,
) -> Result<(Cent, super::Salden), &'static str> {
    abrechnung_abrufen(client, konto, false)?.gegenprobe(konto, tag)
}

impl Abrechnungsbefund {
    fn gegenprobe(&self, konto: &str, tag: Datum) -> Result<(Cent, super::Salden), &'static str> {
        let betrag = self
            .eur_am_tag(tag)
            .ok_or("Kein datierter EUR-Abrechnungssaldo für heute.")?;
        Ok((betrag, super::salden(&self.summen, konto)?))
    }
}

fn abrechnung_abrufen(
    client: &Client,
    konto: &str,
    diagnose_aktiv: bool,
) -> Result<Abrechnungsbefund, &'static str> {
    mit_kontoabo(client, konto, diagnose_aktiv, |abo| {
        abrechnung_lesen(konto, diagnose_aktiv, |rest| abo.next_timeout(rest))
    })
}

/// Liest ein einzelnes Konto-Abo und verwirft den Befund bei Sitzungsfehlern.
pub(super) fn mit_kontoabo<T>(
    client: &Client,
    konto: &str,
    diagnose_aktiv: bool,
    lesen: impl FnOnce(&ibapi::client::blocking::Subscription<AccountUpdate>) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    let anfragefehler = |e| {
        fehler(diagnose_aktiv, &e);
        "Anfrage fehlgeschlagen"
    };
    let hinweise = client.notice_stream().map_err(anfragefehler)?;
    let abo = client
        .account_updates(&AccountId(konto.into()))
        .map_err(anfragefehler)?;
    let antwort = lesen(&abo);
    abo.cancel();
    let hinweis = std::iter::from_fn(|| hinweise.try_next())
        .map(|hinweis| hinweis.code)
        .find(|&code| {
            matches!(code, 2100 | 2101) || super::ausfuehrungen::verbindung_unterbrochen(code)
        });
    if let Some(code) = hinweis {
        if diagnose_aktiv {
            zeile(&format!("Gateway-Code {code}"));
        }
        if matches!(code, 2100 | 2101) {
            return Err("Gateway hat das Konto-Abo beendet oder abgelehnt");
        }
    }
    if hinweis.is_some() || !client.is_connected() {
        return Err("Gateway-Verbindung während des Zusatzabrufs unterbrochen");
    }
    antwort
}

fn abrechnung_lesen(
    konto: &str,
    diagnose_aktiv: bool,
    mut naechster: impl FnMut(Duration) -> Option<Result<SubscriptionItem<AccountUpdate>, ibapi::Error>>,
) -> Result<Abrechnungsbefund, &'static str> {
    let mut summen = Vec::new();
    let mut datiert_eur = None;
    let mut datiert_basis = false;
    let mut eur_zeile = false;
    let mut basis_zeile = false;
    super::lese_bis(
        |rest| {
            if rest.is_zero() {
                None
            } else {
                naechster(rest)
            }
        },
        |update| {
            let a = match update {
                AccountUpdate::End => return Ok(true),
                AccountUpdate::AccountValue(a) => a,
                _ => return Ok(false),
            };
            let tag = a.key.strip_prefix("$LEDGER-").unwrap_or(&a.key);
            let bereit = tag.eq_ignore_ascii_case("AccountReady");
            if !bereit
                && !matches!(
                    tag,
                    ABRECHNUNG_NACH_DATUM
                        | AccountSummaryTags::SETTLED_CASH
                        | "CashBalance"
                        | AccountSummaryTags::TOTAL_CASH_VALUE
                        | AccountSummaryTags::AVAILABLE_FUNDS
                )
            {
                return Ok(false);
            }
            if a.account.as_deref() != Some(konto) {
                return Err("Kontozuordnung der Antwort fehlt oder weicht ab");
            }
            if bereit {
                if !a.value.eq_ignore_ascii_case("true") {
                    return Err("Gateway meldet Konto noch nicht bereit");
                }
                return Ok(false);
            }
            if tag != ABRECHNUNG_NACH_DATUM {
                summen.push(AccountSummary {
                    account: konto.to_owned(),
                    tag: tag.to_owned(),
                    value: a.value.clone(),
                    currency: a.currency.clone(),
                });
            }
            match (tag, a.currency.as_str()) {
                (ABRECHNUNG_NACH_DATUM, "EUR") => {
                    if datiert_eur.replace(a.value).is_some() {
                        return Err("EUR-Zeile mehrfach geliefert");
                    }
                }
                (ABRECHNUNG_NACH_DATUM, "BASE") => datiert_basis = true,
                (AccountSummaryTags::SETTLED_CASH, "EUR") => eur_zeile = true,
                (AccountSummaryTags::SETTLED_CASH, "BASE") => basis_zeile = true,
                _ => {}
            }
            Ok(false)
        },
        diagnose_aktiv,
    )?;

    Ok(Abrechnungsbefund {
        summen,
        datiert_eur,
        datiert_basis,
        eur_zeile,
        basis_zeile,
    })
}

fn abrechnungsdatum(wert: &str) -> Option<Datum> {
    if wert.len() != 8 || !wert.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Datum::neu(
        wert.get(..4)?.parse().ok()?,
        wert.get(4..6)?.parse().ok()?,
        wert.get(6..)?.parse().ok()?,
    )
}

fn abrechnung_am_tag(wert: &str, tag: Datum) -> Option<&str> {
    let mut voriges = None;
    let mut aktuell = None;
    for eintrag in wert.split(';') {
        let (datum, betrag) = eintrag.split_once(':')?;
        let datum = abrechnungsdatum(datum)?;
        if voriges.is_some_and(|vor| vor >= datum) || dezimal_normalisiert(betrag).is_none() {
            return None;
        }
        voriges = Some(datum);
        if datum == tag {
            aktuell = Some(betrag);
        }
    }
    aktuell
}

fn abrechnung_nach_datum(wert: Option<&str>, basis: bool) -> String {
    let Some(wert) = wert else {
        return if basis {
            "fehlt (BASE vorhanden)".into()
        } else {
            "nicht geliefert".into()
        };
    };
    if !wert.split(';').all(|eintrag| {
        eintrag.split_once(':').is_some_and(|(datum, betrag)| {
            abrechnungsdatum(datum).is_some() && dezimal_normalisiert(betrag).is_some()
        })
    }) {
        return "geliefert, aber das Format ist unbekannt".into();
    }
    format!("geliefert, Datumseinträge: {}", wert.split(';').count())
}

pub(super) fn passt_zum_start(passt: bool) -> &'static str {
    if passt { "ja" } else { "nein" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::accounts::AccountValue;

    fn kontowert(key: &str, waehrung: &str, konto: &str, wert: &str) -> AccountUpdate {
        AccountUpdate::AccountValue(AccountValue {
            key: key.into(),
            value: wert.into(),
            currency: waehrung.into(),
            account: Some(konto.into()),
        })
    }

    fn abrechnungsbefund(
        updates: impl IntoIterator<Item = AccountUpdate>,
    ) -> Result<Abrechnungsbefund, &'static str> {
        let mut updates = updates.into_iter();
        abrechnung_lesen("DUR1234", false, |_| {
            updates.next().map(|u| Ok(SubscriptionItem::Data(u)))
        })
    }

    #[test]
    fn zusatzabruf_meldet_nur_die_form_vollstaendiger_euro_sicht() {
        let basis = || kontowert(ABRECHNUNG_NACH_DATUM, "BASE", "DUR1234", "20261210:999.90");
        let euro = kontowert(
            ABRECHNUNG_NACH_DATUM,
            "EUR",
            "DUR1234",
            "20261210:999.90;20261211:999.1234",
        );
        assert_eq!(
            abrechnungsbefund([basis(), euro, AccountUpdate::End]).map(|b| b.nach_datum()),
            Ok("geliefert, Datumseinträge: 2".into()),
        );
        assert_eq!(
            abrechnungsbefund([basis(), AccountUpdate::End]).map(|b| b.nach_datum()),
            Ok("fehlt (BASE vorhanden)".into()),
        );
        let mit_praefix = kontowert(
            "$LEDGER-SettledCashByDate",
            "EUR",
            "DUR1234",
            "20261210:999.90",
        );
        assert_eq!(
            abrechnungsbefund([mit_praefix, AccountUpdate::End]).map(|b| b.nach_datum()),
            Ok("geliefert, Datumseinträge: 1".into()),
        );
        assert_eq!(
            abrechnungsbefund([AccountUpdate::End]).map(|b| b.nach_datum()),
            Ok("nicht geliefert".into()),
        );
        let unlesbar = kontowert(ABRECHNUNG_NACH_DATUM, "EUR", "DUR1234", "20261210:");
        assert_eq!(
            abrechnungsbefund([unlesbar, AccountUpdate::End]).map(|b| b.nach_datum()),
            Ok("geliefert, aber das Format ist unbekannt".into()),
        );
    }

    #[test]
    fn zusatzabruf_meldet_undatierte_zeilen_getrennt_nach_waehrung() -> Result<(), &'static str> {
        let basis = || {
            kontowert(
                AccountSummaryTags::SETTLED_CASH,
                "BASE",
                "DUR1234",
                "999.90",
            )
        };
        let eur = kontowert("$LEDGER-SettledCash", "EUR", "DUR1234", "1234.56");
        let datiert = kontowert(ABRECHNUNG_NACH_DATUM, "EUR", "DUR1234", "20261210:999.90");
        let befund = abrechnungsbefund([basis(), eur, datiert, AccountUpdate::End])?;
        assert_eq!(befund.nach_datum(), "geliefert, Datumseinträge: 1");
        assert!(befund.eur_zeile && befund.basis_zeile);

        let befund = abrechnungsbefund([basis(), AccountUpdate::End])?;
        assert_eq!(befund.nach_datum(), "nicht geliefert");
        assert!(!befund.eur_zeile && befund.basis_zeile);
        assert!(abrechnungsbefund([basis()]).is_err());
        let fremd = kontowert(
            AccountSummaryTags::SETTLED_CASH,
            "EUR",
            "DUR5678",
            "1234.56",
        );
        assert!(abrechnungsbefund([fremd, AccountUpdate::End]).is_err());
        Ok(())
    }

    #[test]
    fn eur_tageswert_kommt_nur_aus_einem_centgenauen_eintrag_am_angefragten_tag()
    -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 12, 10).ok_or("Testdatum ungültig")?;
        let befund = |wert| {
            abrechnungsbefund([
                kontowert(ABRECHNUNG_NACH_DATUM, "EUR", "DUR1234", wert),
                AccountUpdate::End,
            ])
        };
        assert_eq!(
            befund("20261210:999.90")?.eur_am_tag(tag),
            Some(Cent(99_990))
        );
        assert_eq!(
            befund("20261209:800.23;20261210:+999.9000;20261211:1500.1234")?.eur_am_tag(tag),
            Some(Cent(99_990)),
        );
        for wert in [
            "20261209:999.90;20261211:1500.00",
            "20261210:999.901",
            "20261210:999.90;20261210:999.90",
            "20261211:1500.00;20261210:999.90",
            "20261210:999.90;20261232:1500.00",
            "20261210:999.90;20261211:900e8",
        ] {
            assert_eq!(befund(wert)?.eur_am_tag(tag), None, "{wert}");
        }
        let basis = kontowert(ABRECHNUNG_NACH_DATUM, "BASE", "DUR1234", "20261210:999.90");
        assert_eq!(
            abrechnungsbefund([basis, AccountUpdate::End])?.eur_am_tag(tag),
            None
        );
        Ok(())
    }

    #[test]
    fn zusatzabruf_verwirft_teilantwort_fremdkonto_und_unbereites_konto() {
        let euro = || kontowert(ABRECHNUNG_NACH_DATUM, "EUR", "DUR1234", "20261210:0");
        assert!(abrechnungsbefund([euro()]).is_err());
        assert!(abrechnungsbefund([euro(), euro(), AccountUpdate::End]).is_err());
        let fremd = kontowert(ABRECHNUNG_NACH_DATUM, "EUR", "DUR5678", "20261210:0");
        assert!(abrechnungsbefund([fremd, AccountUpdate::End]).is_err());
        let nicht_bereit = kontowert("AccountReady", "", "DUR1234", "false");
        assert!(abrechnungsbefund([euro(), nicht_bereit, AccountUpdate::End]).is_err());
    }

    #[test]
    fn gegenprobe_aus_demselben_kontoabo() -> Result<(), &'static str> {
        let tag = Datum::neu(2026, 12, 10).ok_or("Testdatum ungültig")?;
        let konto = "DUR1234";
        let vorher = super::super::Salden {
            gesamt: Cent(100_000),
            abgerechnet: None,
            verfuegbar: Some(Cent(95_000)),
        };
        let pruefe = |zusatz: Vec<AccountUpdate>| {
            let zeilen = [
                kontowert("CashBalance", "BASE", konto, "1000"),
                kontowert("$LEDGER-CashBalance", "EUR", konto, "1000"),
                kontowert(ABRECHNUNG_NACH_DATUM, "EUR", konto, "20261210:999.90"),
                kontowert("TotalCashValue", "EUR", konto, "1000"),
            ]
            .into_iter()
            .chain(zusatz)
            .chain([AccountUpdate::End]);
            let (betrag, danach) = abrechnungsbefund(zeilen)?.gegenprobe(konto, tag)?;
            super::super::pruefe_datierten_saldo(&vorher, &danach, betrag)?;
            Ok::<_, &'static str>(betrag)
        };
        let mittel = || kontowert("AvailableFunds", "EUR", konto, "950");
        assert_eq!(pruefe(vec![mittel()])?, Cent(99_990));
        assert!(pruefe(vec![]).is_err());
        assert!(pruefe(vec![kontowert("AvailableFunds", "EUR", konto, "949.99")]).is_err());
        for falsch in [
            kontowert("AvailableFunds", "EUR", "All", "950"),
            kontowert("CashBalance", "USD", konto, "1"),
            kontowert("CashBalance", "EUR", konto, "1000"),
            kontowert("SettledCash", "EUR", konto, "999.91"),
            kontowert("TotalCashValue", "EUR", konto, "1001"),
            kontowert("$LEDGER-AccountReady", "", konto, "false"),
        ] {
            assert!(pruefe(vec![mittel(), falsch]).is_err());
        }
        Ok(())
    }

    #[test]
    fn zeigt_nur_die_form_einer_broker_antwort() {
        let mut zeile = AccountSummary {
            account: "DUR8675309".into(),
            currency: "EUR".into(),
            tag: AccountSummaryTags::SETTLED_CASH.into(),
            value: "-191785.1234".into(),
        };
        assert_eq!(
            form(&zeile, "DUR1234"),
            "SettledCash | EUR | fremd | minus, 4 Nachkommastellen"
        );
        zeile.tag = "DUR8675309".into();
        zeile.currency = "191785".into();
        zeile.value = "DUR8675309 191785".into();
        assert_eq!(
            form(&zeile, "DUR1234"),
            "sonstiger Tag | unbekannt | fremd | Text oder anderes Format"
        );
        zeile.account = "DUR1234".into();
        zeile.tag = AccountSummaryTags::ACCOUNT_TYPE.into();
        zeile.currency.clear();
        zeile.value = "PARTNERSHIP".into();
        assert_eq!(
            form(&zeile, "DUR1234"),
            "AccountType | leer | eigen | Partnerschaftskonto"
        );
        zeile.value = "DUR8675309".into();
        assert_eq!(
            form(&zeile, "DUR1234"),
            "AccountType | leer | eigen | unbekannt"
        );
    }

    #[test]
    fn vergleicht_dezimalwerte_exakt_und_doppelte_werden_nicht_gewaehlt() {
        assert_eq!(werte_gleich(Some("+001.23400"), Some("1.234")), "ja");
        assert_eq!(werte_gleich(Some("-0.00"), Some("0")), "ja");
        assert_eq!(werte_gleich(Some("1.234"), Some("1.235")), "nein");
        assert_eq!(werte_gleich(Some("1E3"), Some("1000")), "unbekannt");
        assert_eq!(werte_gleich(None, Some("1000")), "unbekannt");
        let a = AccountSummary {
            account: "All".into(),
            currency: "EUR".into(),
            tag: "$LEDGER-CashBalance".into(),
            value: "1.234".into(),
        };
        let tags = ["CashBalance", "$LEDGER-CashBalance"];
        assert_eq!(
            eur_wert(std::slice::from_ref(&a), "DUR1234", &tags, true),
            Some("1.234")
        );
        assert_eq!(eur_wert(&[a.clone(), a], "DUR1234", &tags, true), None);
    }

    #[test]
    fn kontosummen_vergleich_verwendet_nur_gleiche_wiederholungen() {
        let konto = "DU1234";
        let tag = AccountSummaryTags::TOTAL_CASH_VALUE;
        let zeile = |value: &str| AccountSummary {
            account: konto.into(),
            currency: "EUR".into(),
            tag: tag.into(),
            value: value.into(),
        };
        assert_eq!(
            eur_wert(&[zeile("1000.00"), zeile("1000.0")], konto, &[tag], false),
            Some("1000.00"),
        );
        assert_eq!(
            eur_wert(&[zeile("1000.00"), zeile("1000.01")], konto, &[tag], false),
            None,
        );
    }
}
