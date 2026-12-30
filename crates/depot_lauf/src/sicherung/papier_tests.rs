use super::{PROBEN, baum, fs, lies_sicherung, mit_probekopie, sichern, tests::Ort};
use std::path::{Path, PathBuf};

const V3: &str = "papier/vergleich-v3.tsv";
const FOLGE: &str = "papier/bewaehrung";
const ROH: &str = "papier/bewaehrung/S1/2026-12-29.roh";

fn schreibe(daten: &Path, name: &str, text: &str) -> Result<(), String> {
    let pfad = daten.join(name);
    fs::create_dir_all(pfad.parent().ok_or("Pfad")?)
        .and_then(|()| fs::write(pfad, text))
        .map_err(|e| e.to_string())
}

fn aufbau() -> Result<Ort, String> {
    let ort = Ort::neu()?;
    let daten = ort.projekt().join("daten");
    schreibe(&daten, "journal.vermerk", "Vermerk")?;
    for v in 1..=3 {
        schreibe(
            &daten,
            &format!("papier/vergleich-v{v}.tsv"),
            &format!(
                "DepotSchlopf-Papiervergleich-v{v}\t2026-12-28\t100000\tCent\tModell Tiered und Spread\nTag\tR0\tBar0\tGeb0\tR1\tBar1\tGeb1\tR2\tBar2\tGeb2\tR3\tBar3\tGeb3\tKI\tR2-Start\tR2-R0\tR2-R3\tBelege\n"
            ),
        )?;
    }
    depot_journal::Journal::einrichten(&daten.join("papier/ezb-ciss.txt"))
        .map_err(|e| format!("{e:?}"))?;
    for name in [
        "start.in",
        "start.fix",
        "2026-12-29.plan",
        "2026-12-29.fix",
        "2026-12-29.alt",
        "2026-12-29.neu",
        "2026-12-29.in",
        "2026-12-29.roh",
        "2026-12-29.netto",
    ] {
        schreibe(&daten, &format!("{FOLGE}/S1/{name}"), &format!("{name}\n"))?;
    }
    fs::create_dir(daten.join("papier/bewaehrung/S2")).map_err(|e| e.to_string())?;
    schreibe(&daten, "papier/privat", "Privat")?;
    Ok(ort)
}

fn kopie(ort: &Ort, name: &str) -> Result<PathBuf, String> {
    Ok(fs::read_dir(ort.0.join("ziel").join(name))
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("Kopie fehlt")?
        .map_err(|e| e.to_string())?
        .path())
}

#[test]
fn ruecksicherung_erhaelt_archiv_und_leere_arme_ohne_nachtrag() -> Result<(), String> {
    let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = aufbau()?;
    let daten = ort.projekt().join("daten");
    let original = lies_sicherung(&daten)?;
    assert_eq!(
        original.keys().filter(|k| k.starts_with("papier/")).count(),
        15
    );
    assert!(
        !crate::updatedaten::lesen(&daten)?
            .keys()
            .any(|k| k.starts_with("papier/"))
    );
    sichern(&ort.projekt(), false)?;
    let voll = kopie(&ort, "DepotSchlopf")?;
    mit_probekopie(&voll, |probe| {
        assert_eq!(lies_sicherung(probe)?, original);
        assert!(probe.join("papier/bewaehrung/S2").is_dir());
        for fehlt in [
            "papier/privat",
            "papier/bewaehrung/S3",
            "papier/bewaehrung/S1/2026-12-30.netto",
        ] {
            assert!(!probe.join(fehlt).exists());
        }
        Ok(())
    })?;
    schreibe(&voll, ROH, "Anderer Beleg\n")?;
    assert!(mit_probekopie(&voll, |_| Ok(())).is_err_and(|e| e.contains("Gesamtprüfsumme")));
    schreibe(&voll, ROH, "2026-12-29.roh\n")?;
    fs::remove_file(voll.join(V3)).map_err(|e| e.to_string())?;
    assert!(mit_probekopie(&voll, |_| Ok(())).is_err_and(|e| e.contains("Gesamtprüfsumme")));
    assert_eq!(lies_sicherung(&daten)?, original);
    Ok(())
}

#[test]
fn v3_gesperrt_und_folge_in_arbeit_lassen_kern_und_archiv_stehen() -> Result<(), String> {
    let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = aufbau()?;
    let daten = ort.projekt().join("daten");
    sichern(&ort.projekt(), false)?;
    let voll = kopie(&ort, "DepotSchlopf")?;
    let vorher = lies_sicherung(&voll)?;
    let sperre = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(daten.join(V3))
        .map_err(|e| e.to_string())?;
    sperre.lock().map_err(|e| e.to_string())?;
    baum::VOR_LESEN.with(|aktion| {
        aktion.set(|p| {
            if p.ends_with(ROH) {
                assert!(fs::write(p, b"Parallel geaendert\n").is_ok());
            }
        });
    });
    let ergebnis = sichern(&ort.projekt(), false);
    baum::VOR_LESEN.with(|aktion| aktion.set(|_| {}));
    drop(sperre);
    assert!(ergebnis.is_err_and(|e| e.contains(V3) && e.contains(FOLGE)));
    let teil = kopie(&ort, "DepotSchlopf-Teil")?;
    let pruefung = mit_probekopie(&teil, |probe| {
        assert!(
            probe.join("journal.txt").is_file() && probe.join("papier/vergleich-v2.tsv").is_file()
        );
        assert!(!probe.join(V3).exists() && !probe.join(FOLGE).exists());
        Ok(())
    });
    assert!(pruefung.is_err_and(|e| e.contains("Teilsicherung in Kopie geprüft")));
    assert_eq!(lies_sicherung(&voll)?, vorher);
    sichern(&ort.projekt(), false)
}

#[test]
fn abgerissene_dateien_und_fehlender_vermerk_bleiben_offen() -> Result<(), String> {
    let ort = aufbau()?;
    let daten = ort.projekt().join("daten");
    schreibe(&daten, ROH, "halbe Zeile")?;
    schreibe(&daten, V3, "kaputt\n")?;
    fs::remove_file(daten.join("papier/ezb-ciss.vermerk")).map_err(|e| e.to_string())?;
    assert!(lies_sicherung(&daten).is_err());
    assert!(
        sichern(&ort.projekt(), false)
            .is_err_and(|e| e.contains(V3) && e.contains(FOLGE) && e.contains("ezb-ciss"))
    );
    let teil = kopie(&ort, "DepotSchlopf-Teil")?;
    assert!(!teil.join("papier/ezb-ciss.txt").exists());
    assert!(!teil.join(FOLGE).exists() && !teil.join(V3).exists());
    Ok(())
}
