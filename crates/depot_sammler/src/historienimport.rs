//! Ein isolierter Rohbeleg je Fassung. Keine Journalbuchung.
use depot_kern::{Isin, Zeitpunkt, historie};
use std::{
    fs,
    io::{Read as _, Write as _},
    path::Path,
    process::ExitCode,
};

pub(super) fn start(daten: &Path, isin: &str) -> ExitCode {
    match depot_sammler::jetzt()
        .ok_or("Zeit fehlt".to_owned())
        .and_then(|jetzt| import(daten, isin, jetzt))
    {
        Ok(n) => {
            println!("B6.6 · {n} Xetra-Tage lokal archiviert.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("B6.6 · {e}");
            ExitCode::FAILURE
        }
    }
}
fn import(daten: &Path, isin: &str, jetzt: Zeitpunkt) -> Result<usize, String> {
    let id = Isin::neu(isin).map_err(|_| "ISIN ungültig")?;
    let quelle = daten.join(format!("import-{}.csv", id.als_str()));
    if !quelle
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= historie::MAX_BYTES)
    {
        return Err("Eingabedatei fehlt, ist zu groß oder kein reguläres Dokument".into());
    }
    let mut roh = String::new();
    fs::File::open(quelle)
        .and_then(|f| {
            f.take(historie::MAX_BYTES.saturating_add(1))
                .read_to_string(&mut roh)
        })
        .map_err(|_| "CSV nicht lesbar")?;
    let tage =
        historie::lesen(&roh, &id, jetzt).map_err(|n| format!("CSV ungültig in Zeile {n}"))?;
    let ziel = daten.join(format!("b66-{}-{}.csv", id.als_str(), jetzt.sekunden()));
    let temp = ziel.with_extension("tmp");
    let mut f =
        fs::File::create_new(&temp).map_err(|_| "Zwischendatei belegt oder nicht beschreibbar")?;
    let fertig = f.write_all(roh.as_bytes()).and_then(|()| f.sync_all());
    drop(f);
    let status = fertig.and_then(|()| fs::hard_link(&temp, ziel));
    let _ = fs::remove_file(temp);
    status.map_err(|_| "Ablage fehlgeschlagen oder Fassung bereits vorhanden")?;
    Ok(tage.len())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keine_teilablage_kein_ueberschreiben() -> Result<(), Box<dyn std::error::Error>> {
        let d = std::env::temp_dir().join(format!("depot-b66-{}", std::process::id()));
        fs::create_dir(&d)?;
        let t = Zeitpunkt::neu(
            depot_kern::Datum::lies("2025-01-03").ok_or("Tag")?,
            20,
            0,
            0,
        )
        .ok_or("Zeit")?;
        let id = "DE000A1EWWW0";
        let csv = "ISIN;MIC;Waehrung;Tag;Schluss_unbereinigt;Brutto_ex;Zahltag;Bruch;Quelle\nDE000A1EWWW0;XETR;EUR;2025-01-02;100;;;nein;Test\n";
        let eingang = d.join(format!("import-{id}.csv"));
        let ziel = d.join(format!("b66-{id}-{}.csv", t.sekunden()));
        fs::write(&eingang, format!("{csv}fehler"))?;
        assert!(import(&d, id, t).is_err() && !ziel.exists());
        fs::write(&eingang, csv)?;
        assert_eq!(import(&d, id, t)?, 1);
        fs::write(&eingang, csv.replace(";100;", ";101;"))?;
        assert!(import(&d, id, t).is_err());
        assert_eq!(fs::read_to_string(ziel)?, csv);
        fs::remove_dir_all(d)?;
        Ok(())
    }
}
