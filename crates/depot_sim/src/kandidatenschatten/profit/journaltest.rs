use super::*;
use depot_journal::{Journal, KiZweck, KursBeleg};
use depot_kern::{BeraterId, Kurs};
use std::fs;

fn versuch(pfad: &std::path::Path) -> Result<(), String> {
    let (isin, tag, _, _, jetzt) = super::tests::basis()?;
    let zeit = Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Zeit")?;
    let fehler = |e| format!("{e:?}");
    Journal::einrichten(pfad).map_err(fehler)?;
    let mut j = Journal::oeffnen(pfad).map_err(fehler)?;
    j.belege_wissensstichtag(tag, zeit).map_err(fehler)?;
    j.begruende(tag, "Schattenberatung", "v1 Beginn 1 0")
        .map_err(fehler)?;
    for wer in [BeraterId::Dachs, BeraterId::Maus] {
        let k = j
            .reserviere_fuer(wer, tag, 1, KiZweck::Erstmeinung)
            .map_err(|e| format!("{e:?}"))?
            .abrechnung(2000, 40)
            .ok_or("Kosten")?;
        j.rechne_ki_ab(&k).map_err(fehler)?;
    }
    for phase in [
        "A Erstmeinung",
        "B Erstmeinung",
        "A Runde-1",
        "A Gemeinsam",
        "B Gemeinsam",
    ] {
        j.begruende(tag, "Schattenphase", &format!("v1 1 {phase}"))
            .map_err(fehler)?;
    }
    for phase in ["Erstmeinung", "Gemeinsam"] {
        j.begruende(
            tag,
            "Schattenkandidat",
            &format!(
                "v2 1 A {phase} {isin} 3500 6 10100 - - - {}",
                zeit.sekunden()
            ),
        )
        .map_err(fehler)?;
    }
    j.begruende(
        tag,
        "Nachrichtenentscheidung",
        &format!("v1 1 A {isin} bar"),
    )
    .map_err(fehler)?;
    j.begruende(tag, "Schattenberatung", "v1 Ende 1 2")
        .map_err(fehler)?;
    for d in 0..=21 {
        let datum = zieltag(&isin, tag, d).ok_or("Tag")?;
        let ab = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
        let kurs = Kurs::neu(Cent(10_000), "EUR", datum, ab, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let beleg = KursBeleg::neu("test", ab, b"Kurs", isin.clone(), kurs)?;
        j.belege_kurs(&beleg).map_err(fehler)?;
    }
    let fallbuch =
        |j: &Journal| super::super::fallbuch::bericht(j.stand(), j.eintraege(), tag, tag, jetzt);
    let buch = fallbuch(&j);
    assert_eq!(buch.matches("| Kauf |").count(), 1, "{buch}");
    assert!(buch.contains("5T | 20T | 60T"));
    j.begruende(
        tag,
        "Schattenkandidat",
        &format!(
            "v2 1 A Gemeinsam {isin} 3500 7 10100 - - - {}",
            zeit.sekunden()
        ),
    )
    .map_err(fehler)?;
    assert_eq!(buch, fallbuch(&j));
    // Windows sperrt auch lesende Zweitzugriffe während der Journalbesitzzeit.
    drop(j);
    let vorher = fs::read(pfad).map_err(|e| e.to_string())?;
    let j = Journal::oeffnen(pfad).map_err(fehler)?;
    assert_eq!(buch, fallbuch(&j));
    let rang = Rangprobe::from([((tag, isin), (true, false))]);
    let probe = |t| {
        bericht(j.stand(), tag, tag, jetzt, rang.clone(), |_| {
            Some((t, true))
        })
    };
    let text = probe(zeit);
    assert!(
        text.contains("| A | angenommen | Alle Ideen | 1 | 0 |"),
        "{text}"
    );
    assert!(text.contains("| A | angenommen | Meldung ohne Quelle bar | 1 | 0 |"));
    assert!(text.contains("| 1000 | Mit Qwen | Gemeinsam | 1 | +330 |"));
    assert!(text.contains("| 1000 | Dachs mit Gemini | EUNL | 0 | offen |"));
    assert!(
        text.contains("Mit Qwen gegen Gemeinsam · +330 Cent"),
        "{text}"
    );
    assert!(text.contains("Neuro rückblickend gegen Grundrang rückblickend · +330 Cent"));
    assert!(text.contains("Gemeinsam +5 gegen Gemeinsam · +0 Cent"));
    assert!(!probe(jetzt).contains("Mit Qwen gegen"));
    assert_eq!(text, probe(zeit));
    assert!(j.stand().auftraege().is_empty());
    assert_eq!(j.stand().ki().buchungen().len(), 2);
    drop(j);
    assert_eq!(vorher, fs::read(pfad).map_err(|e| e.to_string())?);
    Ok(())
}

#[test]
fn export_bucht_nie_und_trennt_rueckblick_von_rechtzeitigem_widerspruch() -> Result<(), String> {
    let ort = std::env::temp_dir().join(format!("depot-profit-{}", std::process::id()));
    fs::create_dir(&ort).map_err(|e| e.to_string())?;
    let probe = versuch(&ort.join("journal.txt"));
    fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
    probe
}

#[test]
fn fallbuch_trennt_vier_wahlen_und_fasst_doppelte_belege_zusammen() -> Result<(), String> {
    let ort = std::env::temp_dir().join(format!("depot-fallbuch-{}", std::process::id()));
    fs::create_dir(&ort).map_err(|e| e.to_string())?;
    let probe = (|| {
        let pfad = ort.join("journal.txt");
        let (isin, tag, _, _, jetzt) = super::tests::basis()?;
        let zeit = Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Zeit")?.sekunden();
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        j.begruende(tag, "Schattenberatung", "v1 Beginn 1 0")
            .map_err(fehler)?;
        for (topf, phase, wahl) in [
            ("A", "Gemeinsam", "halten"),
            ("B", "Erstmeinung", "verkaufen"),
        ] {
            j.begruende(tag, "Schattenphase", &format!("v1 1 {topf} Gemeinsam"))
                .map_err(fehler)?;
            j.begruende(tag, "Schattenwahlzeit", &format!("v1 1 {topf} {zeit}"))
                .map_err(fehler)?;
            for _ in 0..2 {
                j.begruende(
                    tag,
                    "Schattenkandidat",
                    &format!("v2 1 {topf} {phase} {isin} 3500 6 10100 - - - {zeit}"),
                )
                .map_err(fehler)?;
                j.begruende(
                    tag,
                    "Schattenpositionsvorschlag",
                    &format!("v1 1 {topf} DE0007236101 {wahl} 5 {zeit}"),
                )
                .map_err(fehler)?;
            }
        }
        j.begruende(tag, "Schattenberatung", "v1 Ende 1 0")
            .map_err(fehler)?;
        let buch = super::super::fallbuch::bericht(j.stand(), j.eintraege(), tag, tag, jetzt);
        for art in ["Kauf", "Verkauf", "Halten", "Verzicht"] {
            assert_eq!(buch.matches(&format!("| {art} |")).count(), 1, "{buch}");
        }
        assert_eq!(buch.matches("| – | offen |").count(), 4);
        Ok(())
    })();
    fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
    probe
}
