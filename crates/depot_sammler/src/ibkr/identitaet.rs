//! Lesende Gateway-Identitätsproben für den geführten Wiederanlauf.

use std::{path::Path, process::ExitCode, time::Duration};

use depot_journal::bereich::{Bereich, Echt, Papier};
use depot_kern::Zeitpunkt;
use ibapi::{Client, accounts::AccountUpdate, subscriptions::SubscriptionItem};

const HALTSTAND: &str = "Der aktuelle Haltstand für die Gateway-Probe ist nicht belegbar.";

fn mit_haltprobe<T>(
    daten: &Path,
    port: u16,
    lesen: impl FnOnce() -> Result<(T, Vec<String>, Zeitpunkt), &'static str>,
) -> Result<T, &'static str> {
    use depot_journal::bereichshalt::{probe_beginnen, probe_bestaetigen, probe_verwerfen};
    // Vor der Verbindung: Ein späterer Halt oder der nächste Versuch am selben Port
    // darf den Erfolg dieser Sitzung nicht als eigenen Beleg übernehmen.
    let lauf = probe_beginnen(daten, port).map_err(|_| HALTSTAND)?;
    let ergebnis = lesen().and_then(|(wert, konten, zeit)| {
        probe_bestaetigen(daten, lauf.as_ref(), port, &konten, zeit).map_err(|_| HALTSTAND)?;
        Ok(wert)
    });
    if ergebnis.is_err() {
        probe_verwerfen(daten, lauf.as_ref(), port).map_err(|_| HALTSTAND)?;
    }
    ergebnis
}

/// Der Papierabruf liest nach der Identitätsprobe die Salden und Positionen auf derselben Sitzung.
pub(super) fn papier<T>(
    bereich: &Bereich<Papier>,
    diagnose: bool,
    verbinden_und_lesen: impl FnOnce() -> Result<(T, Vec<String>), &'static str>,
    jetzt: impl FnOnce() -> Option<Zeitpunkt>,
) -> Result<T, &'static str> {
    mit_haltprobe(bereich.daten(), bereich.port(), || {
        let (sitzung, konten) = verbinden_und_lesen()?;
        super::papierkonten_pruefen(bereich, &konten, diagnose)?;
        let zeit = jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
        Ok((sitzung, konten, zeit))
    })
}

fn pruefen(
    daten: &Path,
    konten_lesen: impl FnOnce(u16) -> Result<Vec<String>, &'static str>,
    jetzt: impl FnOnce() -> Option<Zeitpunkt>,
) -> Result<(), String> {
    let bereich = Bereich::<Echt>::laden(daten)
        .map_err(|_| "Echt-Einrichtungsbeleg ungültig.")?
        .ok_or("Echt ist nicht eingerichtet.")?;
    let port = bereich.port();
    mit_haltprobe(daten, port, || {
        let konten = konten_lesen(port)?;
        depot_journal::bereichshalt::pruefe_gatewaykonten(daten, port, &konten)
            .map_err(|_| "Not-Halt: Kontoverwechslung. Sperrstatus beider Bereiche prüfen.")?;
        let zeit = jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
        bereich
            .belege_gatewayidentitaet(port, &konten, zeit)
            .map_err(|e| match e {
                depot_journal::bereich::BereichFehler::Gateway => {
                    "Das Gateway muss genau das eingerichtete Echt-Konto melden."
                }
                _ => "Lokaler Echt-Identitätsbeleg nicht speicherbar.",
            })?;
        Ok(((), konten, zeit))
    })
    .map_err(str::to_owned)
}

const KONTOART: &str = "TradingType-S";
const KONTOART_FEHLER: &str = "Kontoart am zugeordneten Echtgeldkonto nicht eindeutig belegt.";

fn lese_kontoart(
    konto: &str,
    naechster: impl FnMut(Duration) -> Option<Result<SubscriptionItem<AccountUpdate>, ibapi::Error>>,
) -> Result<Option<String>, &'static str> {
    kontoart_lesen(konto, naechster, None)
}
fn kontoart_lesen(
    konto: &str,
    naechster: impl FnMut(Duration) -> Option<Result<SubscriptionItem<AccountUpdate>, ibapi::Error>>,
    mut konflikt: Option<&mut bool>,
) -> Result<Option<String>, &'static str> {
    let mut rohwert = None;
    super::lese_bis(
        naechster,
        |update| match update {
            // ibapi liefert das Endsignal ohne Kontonummer. Die Sitzung muss
            // daher vor und nach dem ausdrücklich kontogebundenen Abo passen.
            AccountUpdate::End => Ok(true),
            AccountUpdate::AccountValue(wert) if wert.key == KONTOART => {
                if wert.account.as_deref() != Some(konto)
                    || rohwert.is_some()
                    || (konflikt.is_some()
                        && wert.value != "STKCASH"
                        && !wert.value.trim().eq_ignore_ascii_case("CASH"))
                {
                    if let Some(k) = konflikt.as_deref_mut() {
                        *k = true;
                    }
                    return Err(KONTOART_FEHLER);
                }
                rohwert = Some(wert.value);
                Ok(false)
            }
            AccountUpdate::AccountValue(wert)
                if wert.key.eq_ignore_ascii_case("AccountReady")
                    && !wert.value.eq_ignore_ascii_case("true") =>
            {
                Err(KONTOART_FEHLER)
            }
            _ => Ok(false),
        },
        false,
    )?;
    Ok(rohwert)
}

/// Liest die Handelsart des zugeordneten Kontos in dieser Brokersitzung frisch.
/// Eine geänderte Kontenliste wird ohne Handelsart zurückgegeben, damit der
/// Aufrufer eine Kontoverwechslung auch dann verriegeln kann.
pub fn kontoart_in_sitzung(
    client: &Client,
    bereich: &Bereich<Echt>,
) -> Result<(Vec<String>, Option<String>), &'static str> {
    let konten = super::konten_lesen(client, false)?;
    if !matches!(konten.as_slice(), [konto] if konto == bereich.konto()) {
        return Ok((konten, None));
    }
    let befund = super::diagnose::mit_kontoabo(client, bereich.konto(), false, |abo| {
        lese_kontoart(bereich.konto(), |rest| abo.next_timeout(rest))
    });
    let danach = super::konten_lesen(client, false)?;
    let rohwert = if danach == konten {
        befund.unwrap_or(None)
    } else {
        None
    };
    Ok((danach, rohwert))
}

/// Fordert den Cash-Nachweis auf dem bereits verbundenen Client an und
/// speichert auch einen fehlgeschlagenen oder nicht passenden Abruf.
pub fn pruefe_cash_in_sitzung(
    client: &Client,
    daten: &Path,
    bereich: &Bereich<Echt>,
) -> Result<(), String> {
    let beginn = crate::jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
    pruefe_frische_kontoart(daten, bereich, beginn, || {
        kontoart_in_sitzung(client, bereich)
    })
}

pub(super) fn schutzcash(
    client: &Client,
    daten: &Path,
    b: &Bereich<Echt>,
) -> Result<(), super::Brokerausfall> {
    schutzcash_mit(
        daten,
        b,
        crate::jetzt().ok_or(super::AUSFALL)?,
        || super::konten_lesen(client, false),
        |konflikt| {
            super::diagnose::mit_kontoabo(client, b.konto(), false, |abo| {
                kontoart_lesen(b.konto(), |rest| abo.next_timeout(rest), Some(konflikt))
            })
        },
    )
}

fn schutzcash_mit(
    daten: &Path,
    b: &Bereich<Echt>,
    beginn: Zeitpunkt,
    mut liste: impl FnMut() -> Result<Vec<String>, &'static str>,
    abo: impl FnOnce(&mut bool) -> Result<Option<String>, &'static str>,
) -> Result<(), super::Brokerausfall> {
    use super::{AUSFALL, KONFLIKT};
    let mut ausfall = false;
    let mut konflikt = false;
    let ergebnis = pruefe_frische_kontoart(daten, b, beginn, || {
        let mut konten = || {
            liste()
                .and_then(|konten| {
                    if konten.is_empty() {
                        Err("Keine Konten gemeldet.")
                    } else {
                        Ok(konten)
                    }
                })
                .inspect_err(|_| ausfall = true)
        };
        let vorher = konten()?;
        if !matches!(vorher.as_slice(),[k] if k==b.konto()) {
            return Ok((vorher, None));
        }
        let befund = abo(&mut konflikt);
        if konflikt {
            return Err(KONTOART_FEHLER);
        }
        let nachher = konten()?;
        if nachher != vorher {
            return Ok((nachher, None));
        }
        let wert = befund.ok().flatten();
        ausfall = wert.is_none();
        Ok((nachher, wert))
    });
    ergebnis.map_err(|_| {
        if ausfall && !konflikt {
            AUSFALL
        } else {
            KONFLIKT
        }
    })
}

fn cash_bestaetigt(
    rohwert: Option<&str>,
    beleg: &depot_journal::bereich::GatewayKontoart,
    beginn: Zeitpunkt,
) -> bool {
    // Der frisch gelesene Wert muss zum kontogebundenen Beleg passen.
    rohwert.is_some_and(|wert| {
        let aktuell = wert.trim();
        (wert == "STKCASH" || aktuell.eq_ignore_ascii_case("CASH"))
            && beleg.rohwert.as_deref() == Some(aktuell)
    }) && beleg.zeit == beginn
        && beleg.ist_cash()
}

fn pruefe_frische_kontoart(
    daten: &Path,
    bereich: &Bereich<Echt>,
    beginn: Zeitpunkt,
    lesen: impl FnOnce() -> Result<(Vec<String>, Option<String>), &'static str>,
) -> Result<(), String> {
    if Bereich::<Echt>::laden(daten)
        .map_err(|e| e.to_string())?
        .as_ref()
        != Some(bereich)
    {
        return Err(KONTOART_FEHLER.into());
    }
    let befund = lesen().and_then(|(konten, rohwert)| {
        depot_journal::bereichshalt::pruefe_gatewaykonten(daten, bereich.port(), &konten)
            .map_err(|_| "Not-Halt: Kontoverwechslung. Sperrstatus beider Bereiche prüfen.")?;
        if !matches!(konten.as_slice(), [konto] if konto == bereich.konto()) {
            return Err(KONTOART_FEHLER);
        }
        Ok(rohwert)
    });
    let beleg = bereich
        .belege_gatewaykontoart(
            beginn,
            befund.as_ref().ok().and_then(|wert| wert.as_deref()),
        )
        .map_err(|_| "Kontoartbeleg nicht speicherbar.")?;
    if !cash_bestaetigt(befund?.as_deref(), &beleg, beginn) {
        return Err(KONTOART_FEHLER.into());
    }
    Ok(())
}

fn echt_pruefen(wurzel: &Path) -> Result<(), String> {
    let daten = wurzel.join("daten");
    let bereich = Bereich::<Echt>::laden(&daten)
        .map_err(|_| "Echt-Einrichtungsbeleg ungültig.")?
        .ok_or("Echt ist nicht eingerichtet.")?;
    let beginn = crate::jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
    let mut rohwert = None;
    let identitaet = pruefen(
        &daten,
        |port| {
            let client = Client::builder()
                .address(format!("127.0.0.1:{port}"))
                .client_id(super::CLIENT_ID)
                .max_reconnect_attempts(0)
                .connect()
                .map_err(|_| "Lokales Echtgeld-Gateway auf Port 4001 nicht erreichbar.")?;
            let (konten, wert) = kontoart_in_sitzung(&client, &bereich)?;
            rohwert = wert;
            Ok(konten)
        },
        crate::jetzt,
    );
    let rohwert = identitaet.is_ok().then_some(rohwert).flatten();
    let beleg = bereich
        .belege_gatewaykontoart(beginn, rohwert.as_deref())
        .map_err(|_| "Kontoartbeleg nicht speicherbar.")?;
    identitaet?;
    if !cash_bestaetigt(rohwert.as_deref(), &beleg, beginn) {
        let roh = beleg.rohwert.as_deref().unwrap_or("nicht belegt");
        return Err(format!("{KONTOART_FEHLER} Handelsart: {roh}."));
    }
    Ok(())
}

pub fn ausfuehren(wurzel: &Path) -> ExitCode {
    match echt_pruefen(wurzel) {
        Ok(()) => {
            println!(
                "[IBKR-Echt] Identität und Cash-Prüfung für Wertpapiere auf Port 4001 erfolgreich."
            );
            ExitCode::SUCCESS
        }
        Err(grund) => {
            eprintln!("[IBKR-Echt] {grund}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};

    #[test]
    fn schutzcash_unterscheidet_luecke_und_widerspruch() -> Result<(), String> {
        use super::super::{AUSFALL, KONFLIKT};
        use ibapi::accounts::AccountValue;
        let daten = std::env::temp_dir().join(format!("schutzcash-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let bereich = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let soll = vec!["U61723".to_string()];
        let fremd = vec!["U98233".to_string()];
        let beide = vec!["U61723".to_string(), "U98233".to_string()];
        let leer = Vec::new();
        for (sek, vor, nach, art, erwartet) in [
            (0, &soll, &soll, Some("STKCASH"), Ok(())),
            (1, &leer, &soll, Some("CASH"), Err(AUSFALL)),
            (2, &soll, &leer, Some("STKCASH"), Err(AUSFALL)),
            (3, &soll, &soll, None, Err(AUSFALL)),
            (4, &fremd, &leer, None, Err(KONFLIKT)),
            (5, &soll, &fremd, None, Err(KONFLIKT)),
            (6, &beide, &leer, None, Err(KONFLIKT)),
            (7, &soll, &beide, Some("CASH"), Err(KONFLIKT)),
            (8, &soll, &leer, Some("STKMRGN"), Err(KONFLIKT)),
            (9, &soll, &soll, Some("CASH"), Ok(())),
        ] {
            let zeit =
                Zeitpunkt::aus_sekunden(1_793_613_600_i64.saturating_add(sek)).ok_or("Zeit")?;
            let mut listen = [vor.clone(), nach.clone()].into_iter();
            let aufgerufen = Cell::new(false);
            let befund = schutzcash_mit(
                &daten,
                &bereich,
                zeit,
                || listen.next().ok_or("Abriss"),
                |konflikt| {
                    aufgerufen.set(true);
                    let mut zeilen = art
                        .into_iter()
                        .map(|wert| {
                            AccountUpdate::AccountValue(AccountValue {
                                key: KONTOART.into(),
                                account: Some("U61723".into()),
                                value: wert.into(),
                                ..AccountValue::default()
                            })
                        })
                        .chain([AccountUpdate::End]);
                    kontoart_lesen(
                        bereich.konto(),
                        |_| zeilen.next().map(|z| Ok(SubscriptionItem::Data(z))),
                        Some(konflikt),
                    )
                },
            );
            assert_eq!(aufgerufen.get(), vor == &soll);
            assert_eq!(befund, erwartet, "Fall {sek}");
            let beleg = bereich
                .letzte_gatewaykontoart()
                .map_err(|e| e.to_string())?
                .ok_or("Beleg")?;
            assert_eq!(beleg.ist_cash(), erwartet.is_ok());
        }
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn frischer_cash_abruf_entwertet_alten_beleg_bei_fremdem_konto() -> Result<(), String> {
        let daten =
            std::env::temp_dir().join(format!("depot-echt-cash-test-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let bereich = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let pruefe = |zeit, konten: Vec<String>, wert| {
            let beginn = Zeitpunkt::lies(zeit).ok_or("Testzeit fehlt")?;
            pruefe_frische_kontoart(&daten, &bereich, beginn, || Ok((konten, wert)))
        };
        pruefe(
            "2026-11-02T10:00:00Z",
            vec!["U61723".into()],
            Some("CASH".into()),
        )?;
        for (zeit, konten, wert) in [
            (
                "2026-11-02T10:00:01Z",
                vec!["U61723".into()],
                Some("MARGIN".into()),
            ),
            (
                "2026-11-02T10:00:02Z",
                vec!["U98233".into()],
                Some("CASH".into()),
            ),
            (
                "2026-11-02T10:00:03Z",
                vec!["U61723".into()],
                Some("STKMRGN".into()),
            ),
        ] {
            assert!(pruefe(zeit, konten, wert).is_err());
            let beleg = bereich
                .letzte_gatewaykontoart()
                .map_err(|e| e.to_string())?
                .ok_or("Beleg fehlt")?;
            assert_eq!(beleg.zeit, Zeitpunkt::lies(zeit).ok_or("Testzeit fehlt")?);
            assert!(!beleg.ist_cash());
        }
        pruefe(
            "2026-11-02T10:00:04Z",
            vec!["U61723".into()],
            Some("STKCASH".into()),
        )?;
        for (zeit, konto, wert) in [
            ("2026-11-02T10:00:05Z", "U61723", "STKCASH "),
            ("2026-11-02T10:00:06Z", "U98233", "STKCASH"),
            ("2026-11-02T10:00:07Z", "U61723", "stkcash"),
            ("2026-11-02T10:00:04Z", "U61723", "STKCASH"),
        ] {
            assert!(pruefe(zeit, vec![konto.into()], Some(wert.into())).is_err());
        }
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn kontoart_braucht_kontobindung_und_abgeschlossenes_abo() {
        use ibapi::accounts::AccountValue;

        let zeile = |konto: &str, wert: &str| {
            AccountUpdate::AccountValue(AccountValue {
                key: KONTOART.into(),
                value: wert.into(),
                account: Some(konto.into()),
                ..AccountValue::default()
            })
        };
        for (k, w, erwartet) in [
            ("U12345", "STKMRGN", true),
            ("U54321", "CASH", true),
            ("U12345", "CASH", false),
        ] {
            let mut antwort = [Ok(SubscriptionItem::Data(zeile(k, w)))].into_iter();
            let mut konflikt = false;
            assert!(kontoart_lesen("U12345", |_| antwort.next(), Some(&mut konflikt)).is_err());
            assert_eq!(konflikt, erwartet);
        }
        let lesen = |antwort: Vec<AccountUpdate>| {
            let mut antwort = antwort.into_iter();
            lese_kontoart("U12345", |_| {
                antwort.next().map(|wert| Ok(SubscriptionItem::Data(wert)))
            })
        };
        assert_eq!(
            lesen(vec![zeile("U12345", "Cash"), AccountUpdate::End]),
            Ok(Some("Cash".into()))
        );
        assert_eq!(
            lesen(vec![zeile("U12345", "STKCASH"), AccountUpdate::End]),
            Ok(Some("STKCASH".into()))
        );
        for zweiter in ["STKCASH", "STKMRGN"] {
            assert!(
                lesen(vec![
                    zeile("U12345", "STKCASH"),
                    zeile("U12345", zweiter),
                    AccountUpdate::End
                ])
                .is_err()
            );
        }
        for bereit in ["false", "unbekannt"] {
            let status = AccountUpdate::AccountValue(AccountValue {
                key: "AccountReady".into(),
                value: bereit.into(),
                account: Some("U12345".into()),
                ..AccountValue::default()
            });
            assert!(lesen(vec![zeile("U12345", "STKCASH"), status, AccountUpdate::End]).is_err());
        }
        assert_eq!(lesen(vec![AccountUpdate::End]), Ok(None));
        assert!(lesen(vec![zeile("U12345", "Cash")]).is_err());
        assert!(lesen(vec![zeile("U54321", "Cash"), AccountUpdate::End]).is_err());
        assert!(
            lesen(vec![
                zeile("U12345", "Cash"),
                zeile("U12345", "Margin"),
                AccountUpdate::End
            ])
            .is_err()
        );
    }

    fn papier_einrichten(
        fall: &str,
    ) -> Result<(std::path::PathBuf, Bereich<Papier>, Zeitpunkt), String> {
        use std::time::{SystemTime, UNIX_EPOCH};
        let nr = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos();
        let daten = std::env::temp_dir().join(format!(
            "depot-entsperrproben-{fall}-{}-{nr}",
            std::process::id()
        ));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        fs::write(daten.join(depot_kern::ibkr_papier::KONTO_DATEI), "DU55555")
            .map_err(|e| e.to_string())?;
        let bereich = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
        let zeit = Zeitpunkt::lies("2026-12-07T17:00:00Z").ok_or("Zeit")?;
        Ok((daten, bereich, zeit))
    }

    fn passende_papierprobe(
        bereich: &Bereich<Papier>,
        zeit: Zeitpunkt,
    ) -> Result<(), &'static str> {
        papier(
            bereich,
            false,
            || Ok(((), vec!["DU55555".into()])),
            || Some(zeit),
        )
    }

    #[test]
    fn haltangebot_braucht_zwei_passende_sitzungen_derselben_generation() -> Result<(), String> {
        use depot_journal::bereichshalt::{papier_angebot, pruefe_gatewaykonten};

        let (daten, bereich, zeit) = papier_einrichten("beide")?;
        Bereich::<Echt>::einrichten(&daten, "U77777").map_err(|e| e.to_string())?;
        let angebot = || papier_angebot(&daten, zeit).map(|a| a.is_some());
        let papier_probe = || passende_papierprobe(&bereich, zeit);
        let echt_probe = || {
            pruefen(
                &daten,
                |port| {
                    assert_eq!(port, 4001);
                    Ok(vec!["U77777".into()])
                },
                || Some(zeit),
            )
        };
        let neue_verwechslung = || pruefe_gatewaykonten(&daten, 4002, &["U77777".into()]);
        echt_probe()?;
        papier_probe()?;
        assert!(neue_verwechslung().is_err());
        assert!(!angebot()?);
        papier_probe()?;
        assert!(!angebot()?);
        echt_probe()?;
        assert!(angebot()?);

        // Ein neuer Versuch mit Verbindungsfehler entwertet den Erfolg am selben Port.
        assert_eq!(
            papier::<()>(&bereich, false, || Err("Zeitüberschreitung"), || Some(zeit)),
            Err("Zeitüberschreitung")
        );
        assert!(!angebot()?);
        papier_probe()?;
        assert!(angebot()?);
        assert!(
            pruefen(
                &daten,
                |_| Ok(vec!["U77777".into(), "U88888".into()]),
                || Some(zeit)
            )
            .is_err()
        );
        assert!(!angebot()?);

        // Der Halt ändert sich während der Anfrage. Eine danach eintreffende Antwort
        // aus der alten Sitzung darf die jüngere Generation nicht belegen.
        let alt = papier(
            &bereich,
            false,
            || {
                assert!(neue_verwechslung().is_err());
                Ok(((), vec!["DU55555".into()]))
            },
            || Some(zeit),
        );
        assert!(alt.is_err());
        echt_probe()?;
        assert!(!angebot()?);
        papier_probe()?;
        assert!(angebot()?);
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn ohne_echtbereich_reicht_die_frische_papierprobe_nach_dem_vorfall() -> Result<(), String> {
        use depot_journal::bereichshalt::{papier_angebot, pruefe_gatewaykonten};

        let (daten, bereich, zeit) = papier_einrichten("nur-papier")?;
        let papier_probe = || passende_papierprobe(&bereich, zeit);
        papier_probe()?;
        assert!(pruefe_gatewaykonten(&daten, 4002, &["U77777".into()]).is_err());
        assert!(papier_angebot(&daten, zeit)?.is_none());
        papier_probe()?;
        assert!(papier_angebot(&daten, zeit)?.is_some());
        assert!(!daten.join("echt").exists());
        // Richtet Otter den Echtbereich während desselben Halts ein, wird die zweite
        // passende Probe für ein neues Angebot erforderlich.
        Bereich::<Echt>::einrichten(&daten, "U77777").map_err(|e| e.to_string())?;
        assert!(papier_angebot(&daten, zeit)?.is_none());
        pruefen(&daten, |_| Ok(vec!["U77777".into()]), || Some(zeit))?;
        papier_probe()?;
        assert!(papier_angebot(&daten, zeit)?.is_some());
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn echtes_konto_am_papierport_setzt_den_gemeinsamen_nothalt() -> Result<(), String> {
        use depot_journal::bereich::Papier;
        use depot_kern::ibkr_papier::KONTO_DATEI;
        let daten =
            std::env::temp_dir().join(format!("depot-papierportal-test-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        fs::write(daten.join(KONTO_DATEI), "DU55555").map_err(|e| e.to_string())?;
        let papier = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
        let echt = Bereich::<Echt>::einrichten(&daten, "U77777").map_err(|e| e.to_string())?;
        assert!(super::super::papierkonten_pruefen(&papier, &["DU99999".into()], false).is_err());
        depot_journal::bereichshalt::pruefe(&daten, &daten)?;
        assert!(super::super::papierkonten_pruefen(&papier, &["U77777".into()], false).is_err());
        for ordner in [papier.daten(), echt.daten()] {
            assert!(
                depot_journal::bereichshalt::pruefe(&daten, ordner)
                    .is_err_and(|e| e.contains("Not-Halt: Kontoverwechslung"))
            );
        }
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn nur_ein_eingerichtetes_passendes_echtkonto_erhaelt_einen_beleg() -> Result<(), String> {
        let daten =
            std::env::temp_dir().join(format!("depot-identitaet-test-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let tag = Zeitpunkt::lies("2026-12-06T19:00:00Z").ok_or("Zeit")?;
        let port = Cell::new(None);
        let antwort = |konten: &[&str]| {
            pruefen(
                &daten,
                |p| {
                    port.set(Some(p));
                    Ok(konten.iter().map(|konto| (*konto).to_owned()).collect())
                },
                || Some(tag),
            )
        };
        assert!(antwort(&["U12345"]).is_err());
        assert_eq!(port.get(), None);
        let bereich = Bereich::<Echt>::einrichten(&daten, "U12345").map_err(|e| e.to_string())?;
        for konten in [&[][..], &["U54321"], &["U12345", "U54321"]] {
            assert!(antwort(konten).is_err());
            assert_eq!(port.get(), Some(4001));
            assert_eq!(
                bereich
                    .letzte_gatewayidentitaet()
                    .map_err(|e| e.to_string())?,
                None
            );
        }
        assert!(
            bereich
                .belege_gatewayidentitaet(4002, &["U12345".into()], tag)
                .is_err()
        );
        antwort(&["U12345"])?;
        assert_eq!(
            bereich
                .letzte_gatewayidentitaet()
                .map_err(|e| e.to_string())?,
            Some(tag)
        );
        assert!(
            depot_journal::bereichshalt::pruefe(&daten, bereich.daten())
                .is_err_and(|grund| grund == depot_journal::bereich::KONTOART_FEHLT)
        );
        let grund = antwort(&["DU12345"]).err().ok_or("Not-Halt fehlt")?;
        assert!(grund.contains("Not-Halt: Kontoverwechslung"));
        for ordner in [daten.as_path(), bereich.daten()] {
            assert!(
                depot_journal::bereichshalt::pruefe(&daten, ordner)
                    .is_err_and(|e| e.contains("Not-Halt: Kontoverwechslung"))
            );
        }
        // Eine spätere korrekte Antwort belegt die Identität, entsperrt den Handel aber nicht.
        antwort(&["U12345"])?;
        assert!(depot_journal::bereichshalt::pruefe(&daten, bereich.daten()).is_err());

        assert_eq!(
            bereich
                .letzte_gatewayidentitaet()
                .map_err(|e| e.to_string())?,
            Some(tag)
        );
        fs::write(bereich.daten().join("umgebung.txt"), "echt\nU54321\n")
            .map_err(|e| e.to_string())?;
        let neu = Bereich::<Echt>::laden(&daten)
            .map_err(|e| e.to_string())?
            .ok_or("Bereich")?;
        assert!(bereich.letzte_gatewayidentitaet().is_err());
        assert!(neu.letzte_gatewayidentitaet().is_err());
        assert!(!bereich.daten().join("journal.txt").exists());
        fs::remove_dir_all(&daten).map_err(|e| e.to_string())
    }
}
