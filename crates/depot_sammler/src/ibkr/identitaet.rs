//! Ausdrücklich gestartete Identitätsprüfung am lokalen Echtgeld-Gateway.

use std::{path::Path, process::ExitCode};

use depot_journal::bereich::{Bereich, Echt};
use depot_kern::Zeitpunkt;
use ibapi::Client;

fn pruefen(
    daten: &Path,
    konten_lesen: impl FnOnce(u16) -> Result<Vec<String>, &'static str>,
    jetzt: impl FnOnce() -> Option<Zeitpunkt>,
) -> Result<(), String> {
    let bereich = Bereich::<Echt>::laden(daten)
        .map_err(|_| "Echt-Einrichtungsbeleg ungültig.")?
        .ok_or("Echt ist nicht eingerichtet.")?;
    let port = bereich.port();
    let konten = konten_lesen(port)?;
    depot_journal::bereichshalt::pruefe_gatewaykonten(daten, port, &konten)?;
    let zeit = jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
    bereich
        .belege_gatewayidentitaet(port, &konten, zeit)
        .map_err(|e| {
            match e {
                depot_journal::bereich::BereichFehler::Gateway => {
                    "Das Gateway muss genau das eingerichtete Echt-Konto melden."
                }
                _ => "Lokaler Echt-Identitätsbeleg nicht speicherbar.",
            }
            .to_owned()
        })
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
