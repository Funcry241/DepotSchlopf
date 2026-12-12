use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

// Die Zeilen für 8-K und 10-Q stammen aus der Submissions-Antwort für JPMorgan.
const JPM: &str = r#"{"cik":"0000019617","filings":{"recent":{
    "form":["8-K","10-Q","8-K"],
    "accessionNumber":["0000019617-26-000407","0001628280-26-069523","0001193125-26-426704"],
    "acceptanceDateTime":["2026-11-17T13:00:28.000Z","2026-11-03T21:17:12.000Z","2026-10-20T20:15:28.000Z"],
    "filingDate":["2026-11-17","2026-11-03","2026-10-20"],
    "items":["5.02","","8.01,9.01"]
}}}"#;
const KONTAKT: &str = "Beispiel Name sec-kontakt@example.test";
const MONTAG: &str = "2026-12-07T08:00:00Z";

static ZAHL: AtomicUsize = AtomicUsize::new(0);

struct Probe {
    ordner: PathBuf,
    werte: Vec<Wert>,
    zugang: Zugang,
}

impl Probe {
    fn neu() -> Result<Self, String> {
        let werte = beobachtungsliste()?;
        let ordner = std::env::temp_dir().join(format!(
            "depotschlopf-sec-{}-{}",
            std::process::id(),
            ZAHL.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let probe = Self {
            ordner,
            werte,
            zugang: Zugang::leer(),
        };
        Journal::einrichten(&probe.pfad()).map_err(|e| format!("{e:?}"))?;
        Ok(probe)
    }

    fn pfad(&self) -> PathBuf {
        self.ordner.join("journal.txt")
    }

    fn journal(&self) -> Result<Journal, String> {
        Journal::oeffnen(&self.pfad()).map_err(|e| format!("{e:?}"))
    }

    fn lauf(&self) -> Lauf<'_> {
        Lauf {
            daten: &self.ordner,
            kontakt: KONTAKT,
            zugang: &self.zugang,
            werte: &self.werte,
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.ordner);
    }
}

fn antwort(cik: &str, anzahl: usize, code: &str) -> Vec<u8> {
    let liste = |wert: &dyn Fn(usize) -> String| {
        (0..anzahl)
            .map(wert)
            .map(|w| json::zitiere(&w))
            .collect::<Vec<_>>()
            .join(",")
    };
    let accession = liste(&|i| format!("{cik}-26-{i:06}"));
    let form = liste(&|_| "8-K/A".into());
    let annahme = liste(&|i| format!("2026-12-07T05:{i:02}:00.000Z"));
    let tag = liste(&|_| "2026-12-07".into());
    let items = liste(&|_| code.into());
    format!(r#"{{"cik":"{cik}","filings":{{"recent":{{"form":[{form}],"accessionNumber":[{accession}],"acceptanceDateTime":[{annahme}],"filingDate":[{tag}],"items":[{items}]}}}}}}"#).into_bytes()
}

#[test]
fn cik_je_us_wert_genau_einmal() -> Result<(), String> {
    let werte = beobachtungsliste()?;
    let ist: BTreeSet<_> = werte
        .iter()
        .filter(|w| w.boerse == Boerse::Nyse)
        .map(|w| w.kuerzel.as_str())
        .collect();
    assert_eq!(
        SEC_CIK
            .into_iter()
            .map(|(ticker, _)| ticker)
            .collect::<BTreeSet<_>>(),
        ist
    );
    let ciks: BTreeSet<_> = SEC_CIK.into_iter().map(|(_, cik)| cik).collect();
    assert_eq!(ciks.len(), SEC_CIK.len());
    assert!(
        ciks.iter()
            .all(|cik| cik.len() == 10 && cik.bytes().all(|b| b.is_ascii_digit()))
    );
    assert!(SEC_CIK.contains(&("XOM", "0002115436")));
    Ok(())
}

#[test]
fn originalformat_punkte_fenster_und_indexlink() -> Result<(), String> {
    let werte = beobachtungsliste()?;
    let jpm = werte
        .iter()
        .find(|w| w.kuerzel == "JPM")
        .ok_or("JPM fehlt")?;
    let abruf = Zeitpunkt::lies("2026-11-17T16:00:00Z").ok_or("Abrufzeit")?;
    let cik = "0000019617";
    let t = json::lies(JPM)?;
    let daten = lies_meldungen(&t, cik, jpm, abruf).ok_or("JPM-Daten")?;
    let [beleg] = daten.as_slice() else {
        return Err("Genau eine 8-K erwartet".into());
    };
    assert_eq!(beleg.zeit.to_string(), "2026-11-17T13:00:28Z");
    assert!(beleg.titel.contains("US46625H1005"));
    assert!(
        beleg
            .titel
            .contains("Wechsel in Vorstand oder Aufsichtsrat")
    );
    assert_eq!(
        beleg.link,
        "https://www.sec.gov/Archives/edgar/data/19617/000001961726000407/0000019617-26-000407-index.htm"
    );
    assert!(lies_meldungen(&t, "0002115436", jpm, abruf).is_none());
    assert!(
        lies_meldungen(
            &json::lies(&JPM.replace("\"5.02\",\"\",\"8.01,9.01\"", "\"5.02\""))?,
            cik,
            jpm,
            abruf
        )
        .is_none()
    );
    assert_eq!(punkte("2.02,9.01").as_deref(), Some("Geschäftsergebnis"));
    assert_eq!(
        punkte("5.02,7.01,3.03").as_deref(),
        Some("Wechsel in Vorstand oder Aufsichtsrat und Mitteilung an Anleger und Punkt 3.03")
    );
    assert!(annahmezeit("2026-12-07T13:00:00.aZ").is_none());
    assert_eq!(
        Zeitpunkt::lies(MONTAG).and_then(fensterbeginn),
        Zeitpunkt::lies("2026-12-04T05:00:00Z")
    );
    assert_eq!(
        Zeitpunkt::lies("2026-12-28T16:00:00Z").and_then(fensterbeginn),
        Zeitpunkt::lies("2026-12-24T16:00:00Z")
    );
    let freitag = JPM
        .replace("2026-11-17T13:00:28.000Z", "2026-12-04T22:00:00.000Z")
        .replace("2026-11-17", "2026-12-04");
    let montag = Zeitpunkt::lies(MONTAG).ok_or("Montag")?;
    assert_eq!(
        lies_meldungen(&json::lies(&freitag)?, cik, jpm, montag)
            .ok_or("Freitag")?
            .len(),
        1
    );
    Ok(())
}

#[test]
fn ohne_freigegebenen_kontakt_keine_abrufvermerke() -> Result<(), String> {
    let p = Probe::neu()?;
    let mut journal = p.journal()?;
    let datei = p.ordner.join(DATEI_SEC_KONTAKT);
    for inhalt in [
        None,
        Some("\r\n"),
        Some("Nur Name"),
        Some("Name a@b.test\r\nTest: Wert"),
    ] {
        if let Some(inhalt) = inhalt {
            fs::write(&datei, inhalt).map_err(|e| e.to_string())?;
        }
        let bericht = sammle_sec(&mut journal, &p.ordner, &p.zugang, &mut || {
            Zeitpunkt::lies(MONTAG)
        });
        assert!(bericht.hinweis.is_some());
        assert!(!p.ordner.join("roh").exists());
    }
    assert!(sec_kontakt_zeile(&"a".repeat(201)).is_none());
    Ok(())
}

#[test]
fn einzelfehler_deckel_pause_und_wiederanlauf() -> Result<(), String> {
    let p = Probe::neu()?;
    let mut journal = p.journal()?;
    let mut abrufe = Vec::new();
    let mut pausen = Vec::new();
    let b = sammeln(
        &mut journal,
        &p.lauf(),
        &mut || Zeitpunkt::lies(MONTAG),
        &mut |d| pausen.push(d),
        |cik, kontakt, _| {
            assert_eq!(kontakt, KONTAKT);
            abrufe.push(cik.to_owned());
            match cik {
                "0000019617" => Err(SecNetzFehler::Status(500)),
                "0000021344" => Ok(antwort(cik, 14, "2.02,9.01")),
                _ => Ok(antwort(cik, 0, "")),
            }
        },
    );
    assert_eq!(abrufe.len(), 10);
    assert_eq!(pausen, vec![PAUSE; 9]);
    assert_eq!(b.gelesen, 9);
    assert_eq!(b.neu, 5);
    assert_eq!(b.rohdateien, 1);
    assert_eq!(b.rohbytes, antwort("0000021344", 14, "2.02,9.01").len());
    assert_eq!(b.fehler, ["JPM: Abruf fehlgeschlagen (HTTP 500)"]);
    drop(journal);
    let mut journal = p.journal()?;
    for (n, minute) in journal.stand().nachrichten().iter().zip(9..14) {
        assert_eq!(n.quelle(), QUELLE_SEC);
        assert_eq!(
            n.zeit().to_string(),
            format!("2026-12-07T05:{minute:02}:00Z")
        );
        assert_eq!(n.abruf().to_string(), MONTAG);
        assert!(
            n.text()
                .contains("Pflichtmeldung 8-K/A (Geschäftsergebnis)")
        );
    }
    let mut extra = 0;
    let b = sammeln(
        &mut journal,
        &p.lauf(),
        &mut || Zeitpunkt::lies(MONTAG),
        &mut |_| (),
        |_, _, _| {
            extra += 1;
            Err(SecNetzFehler::Abruf)
        },
    );
    assert_eq!(extra, 0);
    assert_eq!(b.hinweis, Some("Tageslimit erreicht"));
    Ok(())
}

#[test]
fn zugriffsgrenze_stoppt_lauf_und_kontakt_wird_nie_abgelegt() -> Result<(), String> {
    let p = Probe::neu()?;
    let mut journal = p.journal()?;
    let mut nummer = 0;
    let b = sammeln(
        &mut journal,
        &p.lauf(),
        &mut || Zeitpunkt::lies(MONTAG),
        &mut |_| (),
        |cik, _, _| {
            nummer += 1;
            if nummer == 1 {
                let roh = antwort(cik, 1, "2.02");
                let text = String::from_utf8_lossy(&roh).replace(
                    "\"cik\":",
                    "\"kontakt\":\"sec-kontakt\\u0040example.test\",\"cik\":",
                );
                return Ok(text.into_bytes());
            }
            Err(SecNetzFehler::Status(429))
        },
    );
    assert_eq!(nummer, 2);
    assert_eq!(b.neu, 0);
    assert_eq!(b.gelesen, 0);
    assert_eq!(
        b.fehler,
        [
            "AAPL: Antwort verworfen",
            "AMZN: Abruf fehlgeschlagen (HTTP 429)"
        ]
    );
    assert!(!format!("{b:?}").contains(KONTAKT));
    let roh = p.ordner.join("roh").join(QUELLE_SEC);
    assert!(
        fs::read_dir(roh)
            .map_err(|e| e.to_string())?
            .filter_map(Result::ok)
            .all(|e| e.path().is_dir())
    );
    assert!(journal.stand().nachrichten().is_empty());
    Ok(())
}
