//! Lesende Gateway-Identitätsproben für den geführten Wiederanlauf.

use std::{path::Path, process::ExitCode};

use depot_journal::bereich::{Bereich, Echt, Papier};
use depot_kern::Zeitpunkt;
use ibapi::Client;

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

pub(crate) fn ausfuehren(wurzel: &Path) -> ExitCode {
    let ergebnis = pruefen(
        &wurzel.join("daten"),
        |port| {
            let client = Client::connect(&format!("127.0.0.1:{port}"), super::CLIENT_ID)
                .map_err(|_| "Lokales Echtgeld-Gateway auf Port 4001 nicht erreichbar.")?;
            super::konten_lesen(&client, false)
        },
        crate::jetzt,
    );
    match ergebnis {
        Ok(()) => {
            println!("[IBKR-Echt] Identität am Gateway auf Port 4001 lesend bestätigt.");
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
        assert!(depot_journal::bereichshalt::pruefe(&daten, bereich.daten()).is_ok());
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
