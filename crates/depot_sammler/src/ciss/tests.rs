use super::*;
use crate::{Schluessel, netz::NetzFehler};
use std::{fmt::Write as _, fs, path::PathBuf};

fn muster(tag: Datum) -> Option<String> {
    let mut csv = format!("{KOPF}\r\n");
    for region in ["US", "U2"] {
        // Absteigende Daten, gleiche Werte zählen nicht als kleinerer Vergleichswert.
        for n in 0_i64..=60 {
            let datum = tag.plus_tage(n.checked_neg()?)?;
            let wert = if n == 0 || region == "US" {
                "0.0254619029843210001"
            } else {
                "0.0254619029843210000"
            };
            write!(csv, "CISS.D.{region}.Z0Z.4F.EC.SS_CIN.IDX,D,{region},Z0Z,4F,EC,SS_CIN,IDX,{datum},{wert}\r\n").ok()?;
        }
    }
    Some(csv)
}

#[test]
fn beide_regionen_einzeln_und_mit_voller_genauigkeit() -> Result<(), String> {
    let tag = Datum::lies("2026-12-17").ok_or("Tag")?;
    let heute = tag.plus_tage(1).ok_or("Heute")?;
    let csv = muster(tag).ok_or("CSV")?;
    assert_eq!(
        auswerten(csv.as_bytes(), heute),
        Some((tag, "v1 2026-12-17 60 0".into()))
    );
    assert_eq!(auswerten(csv.as_bytes(), tag), None);
    assert_eq!(
        auswerten(csv.as_bytes(), tag.plus_tage(6).ok_or("Alter")?),
        None
    );
    for falsch in [
        csv.replacen("CISS.D.US", "CISS.D.GB", 1),
        csv.replacen("2026-12-17", "2026-12-16", 1),
        csv.replacen("2026-12-17", "2026-12-18", 1),
        csv.replacen("0.025", "1.025", 1),
        csv.replacen("0.025", "NaN", 1),
        csv.replacen("0.025", "-0.025", 1),
        csv.lines().take(122).collect::<Vec<_>>().join("\n"),
    ] {
        assert_eq!(auswerten(falsch.as_bytes(), heute), None);
    }
    Ok(())
}

struct Probe {
    daten: PathBuf,
    antwort: Option<Vec<u8>>,
    aufrufe: usize,
}

impl Probe {
    fn neu(name: &str, antwort: Option<Vec<u8>>) -> Result<Self, String> {
        let daten = std::env::temp_dir().join(format!("ciss-{name}-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        Ok(Self {
            daten,
            antwort,
            aufrufe: 0,
        })
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.daten);
    }
}

impl Netz for Probe {
    fn hole(&mut self, adresse: &str) -> Result<Vec<u8>, NetzFehler> {
        assert_eq!(adresse, ADRESSE);
        self.aufrufe = self.aufrufe.saturating_add(1);
        self.antwort
            .clone()
            .ok_or_else(|| NetzFehler::endgueltig("HTTP 429"))
    }
}

#[test]
fn einmaliger_abruf_nach_empfang_im_eigenen_journal() -> Result<(), String> {
    let zeit = Zeitpunkt::lies("2026-12-18T06:21:02Z").ok_or("Uhr")?;
    let tag = Datum::lies("2026-12-17").ok_or("Tag")?;
    let roh = muster(tag).ok_or("CSV")?.into_bytes();
    let mut probe = Probe::neu("gueltig", Some(roh.clone()))?;
    let daten = probe.daten.clone();
    let mut uhr = [Zeitpunkt::lies("2026-12-18T06:21:00Z"), Some(zeit)]
        .into_iter()
        .flatten();
    let zugang = Zugang::leer();
    assert_eq!(
        sammle(&daten, &mut probe, &zugang, &mut || uhr.next()),
        Ok(Some(tag))
    );
    assert_eq!(
        sammle(&daten, &mut probe, &zugang, &mut || Some(zeit)),
        Ok(None)
    );
    assert_eq!(probe.aufrufe, 1);
    assert!(!daten.join("journal.txt").exists());
    let j = Journal::oeffnen(&daten.join("papier/ezb-ciss.txt")).map_err(|e| format!("{e:?}"))?;
    let [beleg] = j.stand().nachrichten() else {
        return Err("Beleg fehlt oder doppelt".into());
    };
    assert_eq!(beleg.abruf(), zeit);
    assert_eq!(beleg.text(), "v1 2026-12-17 60 0");
    assert_eq!(beleg.roh(), depot_kern::abdruck::sha256_hex(&roh));
    assert_eq!(
        fs::read(daten.join("roh/ezb-ciss/20261218T062102Z.csv")).map_err(|e| e.to_string())?,
        roh
    );
    Ok(())
}

#[test]
fn fehlversuch_und_schluesseltreffer_ohne_rohdaten_oder_neuversuch() -> Result<(), String> {
    let zeit = Zeitpunkt::lies("2026-12-18T06:21:02Z").ok_or("Uhr")?;
    let testwert = "ABCD1234EFGH5678";
    let zugang = Zugang::alpha_vantage(Schluessel::neu(testwert)?);
    for (name, antwort) in [
        ("limit", None),
        ("geschuetzt", Some(testwert.as_bytes().to_vec())),
    ] {
        let mut probe = Probe::neu(name, antwort)?;
        let daten = probe.daten.clone();
        let ergebnis = sammle(&daten, &mut probe, &zugang, &mut || Some(zeit));
        assert!(ergebnis.is_err_and(|text| !text.contains(testwert)));
        assert_eq!(
            sammle(&daten, &mut probe, &zugang, &mut || Some(zeit)),
            Ok(None)
        );
        assert_eq!(probe.aufrufe, 1);
        assert!(!daten.join("papier").exists());
        assert_eq!(
            fs::read_dir(daten.join("roh/ezb-ciss"))
                .map_err(|e| e.to_string())?
                .count(),
            1
        );
    }
    Ok(())
}
