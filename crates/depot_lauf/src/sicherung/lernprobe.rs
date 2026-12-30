//! Die technischen Prüfwerte sind auch bei einer fachlichen Lücke gültig.
use super::{PROBEN, Stand, baum, fs, lies_sicherung, mit_probekopie, sichern, tests::Ort};
use depot_journal::lernstand::{self, DATEI};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::path::PathBuf;

const START: &str = "lokale-ki/s4-2026-01-09.start";
const ENDE: &str = "lokale-ki/s4-2026-01-09.txt";
fn io(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn aufbau() -> Result<Ort, String> {
    let ort = Ort::neu()?;
    let d = ort.projekt().join("daten");
    fs::write(d.join("journal.vermerk"), "Vermerk").map_err(io)?;
    fs::create_dir(d.join("lokale-ki")).map_err(io)?;
    let mut liste = String::new();
    for (name, inhalt) in [(START, "Frage\n"), (ENDE, "Antwort\n")] {
        fs::write(d.join(name), inhalt).map_err(io)?;
        writeln!(liste, "{name} {:x} 2026-01-09", Sha256::digest(inhalt))
            .map_err(|e| e.to_string())?;
    }
    fs::write(
        d.join(DATEI),
        format!(
            "lernstand-v1\nS4 2026-01-09 2 {:x}\n{liste}",
            Sha256::digest(&liste)
        ),
    )
    .map_err(io)?;
    Ok(ort)
}
fn archiv(ort: &Ort, name: &str) -> Result<PathBuf, String> {
    Ok(fs::read_dir(ort.0.join("ziel").join(name))
        .map_err(io)?
        .next()
        .ok_or("Archiv fehlt")?
        .map_err(io)?
        .path())
}

#[test]
fn freitagsoriginale_und_technischer_erfolg() -> Result<(), String> {
    let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
    for fehlt in [0, 1, 2] {
        let ort = aufbau()?;
        let d = ort.projekt().join("daten");
        for name in [ENDE, START].into_iter().take(fehlt) {
            fs::remove_file(d.join(name)).map_err(io)?;
        }
        sichern(&ort.projekt(), false)?;
        let stand = Stand::lies(&d);
        assert!(!stand.erfolg.is_empty());
        let kopie = archiv(&ort, "DepotSchlopf")?;
        let r = mit_probekopie(&kopie, |pfad| {
            assert!(pfad.join(DATEI).is_file());
            assert_eq!(lernstand::pruefe(pfad, "S4").is_ok(), fehlt == 0);
            Ok(())
        });
        if fehlt == 0 {
            assert_eq!(stand.lernstand, "vollständig · S4 bis 2026-01-09");
            r?;
        } else {
            assert!(
                stand
                    .lernstand
                    .contains("unvollständig · fehlt lokale-ki/s4-")
            );
            assert!(r.is_err_and(|e| e.contains("Lernstand unvollständig")));
        }
    }
    Ok(())
}

#[test]
fn teilsicherung_behaelt_soll_und_meldet_ausgelassene_originale() -> Result<(), String> {
    let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = aufbau()?;
    let d = ort.projekt().join("daten");
    fs::File::create(d.join("lokale-ki/gross"))
        .and_then(|f| f.set_len(128 * 1024 * 1024 + 1))
        .map_err(io)?;
    assert!(sichern(&ort.projekt(), false).is_err());
    let kopie = archiv(&ort, "DepotSchlopf-Teil")?;
    assert!(kopie.join(DATEI).is_file());
    assert!(!kopie.join("lokale-ki").exists());
    let beleg = fs::read_to_string(kopie.join(baum::TEIL)).map_err(io)?;
    assert!(beleg.contains("lernstand=unvollständig") && beleg.contains(START));
    assert!(mit_probekopie(&kopie, |_| Ok(())).is_err_and(|e| e.contains("Teilsicherung")));
    Ok(())
}

#[test]
fn wechsel_einzelarm_und_falscher_stichtag() -> Result<(), String> {
    let ort = aufbau()?;
    let d = ort.projekt().join("daten");
    let mut kopie = lies_sicherung(&d)?;
    fs::write(d.join(ENDE), "Geändert\n").map_err(io)?;
    assert!(lernstand::sicherungsanzeige(&d, &kopie).contains("während der Sicherung geändert"));
    let neu = lies_sicherung(&d)?;
    assert!(lernstand::anzeige(&neu).contains("abweichend"));
    let soll = fs::read_to_string(d.join(DATEI)).map_err(io)?;
    kopie.insert(
        DATEI.into(),
        soll.replace("S4 2026-01-09", "S4 2026-01-12").into_bytes(),
    );
    assert!(lernstand::anzeige(&kopie).contains("ungültig"));
    kopie.clear();
    assert!(lernstand::anzeige(&kopie).starts_with("unbekannt"));
    kopie.insert("papier/bewaehrung/S2/2026-01-12.alt".into(), vec![]);
    assert!(lernstand::anzeige(&kopie).contains("fehlt papier/bewaehrung/S2/2026-01-12.neu"));
    Ok(())
}
