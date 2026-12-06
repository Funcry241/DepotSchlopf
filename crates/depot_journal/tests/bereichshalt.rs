use depot_journal::bereichshalt::{nothalt, pruefe, pruefe_gatewaykonten, setzen};
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

static NUMMER: AtomicU32 = AtomicU32::new(0);

#[test]
fn nothalt_wirkt_auch_auf_spaeter_eingerichteten_bereich() -> Result<(), String> {
    let nr = NUMMER.fetch_add(1, Ordering::Relaxed);
    let daten = std::env::temp_dir().join(format!("bereichshalt-{}-{nr}", std::process::id()));
    let echt = daten.join("echt");
    pruefe(&daten, &daten)?;
    setzen(&daten)?;
    setzen(&daten)?;
    assert!(pruefe(&daten, &daten).is_err());
    pruefe(&daten, &echt)?;
    nothalt(&daten)?;
    nothalt(&daten)?;
    assert!(!echt.exists());
    fs::create_dir(&echt).map_err(|e| e.to_string())?;
    assert!(pruefe(&daten, &echt).is_err());
    fs::remove_dir_all(&daten).map_err(|e| e.to_string())
}

#[test]
fn falscher_dateityp_bleibt_gesperrt() -> Result<(), String> {
    let nr = NUMMER.fetch_add(1, Ordering::Relaxed);
    let daten = std::env::temp_dir().join(format!("bereichshalt-{}-{nr}", std::process::id()));
    fs::create_dir_all(daten.join("bereich.halt")).map_err(|e| e.to_string())?;
    assert!(pruefe(&daten, &daten).is_err());
    assert!(setzen(&daten).is_err());
    fs::remove_dir_all(&daten).map_err(|e| e.to_string())
}

#[test]
fn vertauschte_oder_doppelte_gatewaykonten_verriegeln_beide_bereiche() -> Result<(), String> {
    for (port, erwartet, fremd) in [(4002, "DU12345", "U12345"), (4001, "U12345", "DUR12345")] {
        let nr = NUMMER.fetch_add(1, Ordering::Relaxed);
        let daten = std::env::temp_dir().join(format!("bereichshalt-{}-{nr}", std::process::id()));
        let echt = daten.join("echt");
        pruefe_gatewaykonten(&daten, port, &[])?;
        pruefe_gatewaykonten(&daten, port, &[erwartet.into()])?;
        pruefe(&daten, &daten)?;
        let falsch = [erwartet.to_owned(), fremd.to_owned()];
        assert!(pruefe_gatewaykonten(&daten, port, &falsch).is_err());
        // Auch ein anschließender richtiger Leseabruf kann die Verriegelung nicht aufheben.
        pruefe_gatewaykonten(&daten, port, &[erwartet.into()])?;
        for bereich in [&daten, &echt] {
            let folge = pruefe(&daten, bereich);
            assert!(folge.is_err_and(|grund| grund.starts_with("Not-Halt: Kontoverwechslung")));
        }
        fs::remove_dir_all(&daten).map_err(|e| e.to_string())?;
    }
    Ok(())
}
