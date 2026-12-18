use super::*;
use depot_journal::{Journal, NachrichtBeleg};
use depot_kern::{Cent, Herkunft, Kurs, Kurse};

fn tag() -> Result<Datum, String> {
    Datum::lies("2026-11-30").ok_or_else(|| "Papiertag".into())
}

fn zeit(h: u8) -> Result<Zeitpunkt, String> {
    Zeitpunkt::neu(tag()?, h, 0, 0).ok_or_else(|| "Zeit".into())
}

fn isin(wert: &str) -> Result<Isin, String> {
    Isin::neu(wert).map_err(|e| format!("{e:?}"))
}

fn kurs(platz: Boerse, datum: Datum, preis: i64) -> Result<Kurs, String> {
    Kurs::neu(
        Cent(preis),
        "EUR",
        datum,
        platz.schluss(datum).ok_or("Schluss")?,
        Herkunft::Quelle,
    )
    .map_err(|e| format!("{e:?}"))
}

fn csv(platz: Boerse, aktuell: u64) -> Result<String, String> {
    let mut datum = tag()?;
    let mut zeilen = Vec::new();
    for n in 0..22 {
        datum = platz.bezugstag(datum).ok_or("Vortag")?;
        let volumen = match n {
            0 => aktuell,
            1..=10 => 100,
            11..=20 => 101,
            _ => 999_999,
        };
        zeilen.push(match platz {
            Boerse::Xetra => format!("{datum},99,102,98,100,{volumen}"),
            Boerse::Nyse => format!("{datum},99,100,102,98,{volumen},0,1.0"),
        });
    }
    let kopf = match platz {
        Boerse::Xetra => "timestamp,open,high,low,close,volume",
        Boerse::Nyse => {
            zeilen.reverse();
            "date,open,close,high,low,volume,divCash,splitFactor"
        }
    };
    Ok(format!("{kopf}\r\n{}\r\n", zeilen.join("\r\n")))
}

fn beleg(platz: Boerse, wert: &str, text: &str) -> Result<KursBeleg, String> {
    let datum = platz.bezugstag(tag()?).ok_or("Vortag")?;
    KursBeleg::neu(
        quelle(platz),
        zeit(7)?,
        text.as_bytes(),
        isin(wert)?,
        kurs(platz, datum, 10_000)?,
    )
}

fn messen(platz: Boerse, text: &str, meldungen: &[NachrichtBeleg]) -> Result<Ergebnis, String> {
    let id = if platz == Boerse::Xetra {
        "DE0007164600"
    } else {
        "US0378331005"
    };
    let b = beleg(platz, id, text)?;
    Ok(messung(
        text,
        &b,
        platz,
        b.kurs().handelstag(),
        meldungen,
        zeit(8)?,
    ))
}

#[test]
fn median_mit_halbem_stueck_in_beiden_reihenfolgen_und_feiertagskalendern() -> Result<(), String> {
    for platz in Boerse::ALLE {
        let text = csv(platz, 201)?;
        assert_eq!(text.contains("2026-11-26"), platz == Boerse::Xetra);
        let m = messen(platz, &text, &[])?.map_err(|e| format!("{e:?}"))?;
        assert_eq!(m.anteil_bp, 20_000);
        assert!(m.darueber);
        assert_eq!(m.kurstag, Datum::lies("2026-11-27").ok_or("Tag")?);
        let knapp = messen(platz, &csv(platz, 100)?, &[])?.map_err(|e| format!("{e:?}"))?;
        assert_eq!(knapp.anteil_bp, 9950);
        assert!(!knapp.darueber);
    }
    Ok(())
}

#[test]
fn nur_abgeschlossene_sitzung_und_exakte_gruppe_auch_beim_runden() -> Result<(), String> {
    let x = Boerse::Xetra;
    let text = csv(x, 100_001)?
        .replace(",100\r", ",100000\r")
        .replace(",101\r", ",100000\r");
    let heute = text.replacen("\r\n", "\r\n2026-11-30,99,102,98,100,7\r\n", 1);
    let m = messen(x, &heute, &[])?.map_err(|e| format!("{e:?}"))?;
    assert_eq!(m.text(), "knapp über 100 %");
    assert!(m.darueber);
    let gleich =
        messen(x, &text.replace("100001", "100000"), &[])?.map_err(|e| format!("{e:?}"))?;
    assert!(!gleich.darueber);
    assert_eq!(gleich.text(), "100,00 %");
    Ok(())
}

#[test]
fn luecken_doppelte_spalte_und_null_sind_kein_niedriges_volumen() -> Result<(), String> {
    let x = Boerse::Xetra;
    let text = csv(x, 201)?;
    for kaputt in [
        text.replace("open", "volume"),
        text.replace("volume", "adjVolume"),
        text.replace(",201", ",0"),
        text.replace(",201", ",-1"),
        text.replace(",201", ",3.5"),
        text.replace(",201", ",18446744073709551616"),
        text.replace("2026-11-26", "2026-11-27"),
        text.lines()
            .filter(|l| !l.starts_with("2026-11-26"))
            .collect::<Vec<_>>()
            .join("\n"),
    ] {
        assert_eq!(messen(x, &kaputt, &[])?, Err(Luecke::Reihe));
    }
    assert_eq!(
        messen(x, &text.replacen(",100,201", ",101,201", 1), &[])?,
        Err(Luecke::Kurs)
    );
    Ok(())
}

#[test]
fn split_und_erst_spaeter_bekannter_verdacht() -> Result<(), String> {
    let ny = Boerse::Nyse;
    let text = csv(ny, 201)?;
    assert_eq!(
        messen(ny, &text.replace(",100,0,1.0", ",100,0,2.0"), &[])?,
        Err(Luecke::Split)
    );
    assert_eq!(
        messen(ny, &text.replace("splitFactor", "unbekannt"), &[])?,
        Err(Luecke::Reihe)
    );
    let x = Boerse::Xetra;
    let text = csv(x, 201)?;
    let schluss = x
        .schluss(x.bezugstag(tag()?).ok_or("Vortag")?)
        .ok_or("Schluss")?;
    let split = |abruf| {
        NachrichtBeleg::neu(
            depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT,
            abruf,
            b"Split",
            schluss,
            "Möglicher Split 2:1 bei SAP (DE0007164600) am 2026-11-27.",
        )
    };
    assert_eq!(messen(x, &text, &[split(zeit(7)?)?])?, Err(Luecke::Split));
    assert_eq!(
        messen(x, &text, &[split(zeit(9)?)?])?,
        messen(x, &text, &[])?
    );
    Ok(())
}

fn mit_daten(probe: impl FnOnce(&Path, &mut Journal) -> Result<(), String>) -> Result<(), String> {
    let daten = std::env::temp_dir().join(format!("depot-volumen-{}", crate::neues_token()));
    fs::create_dir(&daten).map_err(|e| e.to_string())?;
    let ergebnis = (|| {
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        probe(&daten, &mut j)
    })();
    fs::remove_dir_all(daten).map_err(|e| e.to_string())?;
    ergebnis
}

fn grundlage(daten: &Path, j: &mut Journal) -> Result<(), String> {
    let x = Boerse::Xetra;
    let ordner = daten.join("roh/alphavantage");
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let mut auswahl = Vec::new();
    for (wert, anzahl) in [("DE0007164600", 201), ("DE0007236101", 50)] {
        let text = csv(x, anzahl)?;
        let b = beleg(x, wert, &text)?;
        fs::write(ordner.join(format!("20261130T070000Z_{wert}.csv")), text)
            .map_err(|e| e.to_string())?;
        j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
        auswahl.push((b.isin().clone(), b.kurs().clone()));
    }
    let auswahl = Kurse::neu(zeit(7)?, auswahl).map_err(|e| format!("{e:?}"))?;
    j.belege_wissensstichtag(tag()?, zeit(8)?)
        .map_err(|e| format!("{e:?}"))?;
    j.belege_kursgrundlage(tag()?, &auswahl)
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn anzeige_zeigt_das_volumen_erst_ab_dem_wissensstichtag() -> Result<(), String> {
    mit_daten(|daten, j| {
        grundlage(daten, j)?;
        // Die Rohdateien liegen ab 7 Uhr vor. Ihre Auswahl steht erst um 8 Uhr fest.
        let davor = Zeitpunkt::neu(tag()?, 7, 59, 59).ok_or("Zeit vor dem Stichtag")?;
        let vorher = html(daten, j.stand(), davor);
        assert!(vorher.contains("noch kein Wissensstichtag"));
        assert!(!vorher.contains("200,00 %"));
        let ab_stichtag = html(daten, j.stand(), zeit(8)?);
        assert_eq!(ab_stichtag.matches("200,00 %").count(), 1);
        assert_eq!(ab_stichtag.matches("49,75 %").count(), 1);
        assert_eq!(vorher, html(daten, j.stand(), davor));
        Ok(())
    })
}

#[test]
fn nur_gewaehlter_abruf_mit_originalabdruck_zaehlt() -> Result<(), String> {
    mit_daten(|daten, j| {
        grundlage(daten, j)?;
        let tag = tag()?;
        let wert = "DE0007164600";
        let pfad = daten.join("roh/alphavantage/20261130T070000Z_DE0007164600.csv");
        let text = csv(Boerse::Xetra, 80)?;
        let alt = beleg(Boerse::Xetra, wert, &text)?;
        let neu = KursBeleg::neu(
            alt.quelle(),
            zeit(9)?,
            text.as_bytes(),
            isin(wert)?,
            alt.kurs().clone(),
        )?;
        fs::write(
            daten.join("roh/alphavantage/20261130T090000Z_DE0007164600.csv"),
            &text,
        )
        .map_err(|e| e.to_string())?;
        j.belege_kurs(&neu).map_err(|e| format!("{e:?}"))?;
        let werte = |jetzt| tabelle(daten, j.stand(), std::iter::once(tag), jetzt);
        assert!(werte(zeit(7)?).is_empty());
        let schluessel = (tag, isin(wert)?);
        assert_eq!(anzeige(werte(zeit(10)?).get(&schluessel)), "200,00 %");
        let seite = html(daten, j.stand(), zeit(10)?);
        assert!(seite.contains("2 von 23 Werten belegt"));
        assert!(seite.contains("200,00 %"));
        fs::write(&pfad, &text).map_err(|e| e.to_string())?;
        assert_eq!(
            werte(zeit(10)?).get(&schluessel),
            Some(&Err(Luecke::Abdruck))
        );
        fs::write(&pfad, vec![b'x'; 65_537]).map_err(|e| e.to_string())?;
        assert_eq!(werte(zeit(10)?).get(&schluessel), Some(&Err(Luecke::Datei)));
        fs::remove_file(pfad).map_err(|e| e.to_string())?;
        assert_eq!(werte(zeit(10)?).get(&schluessel), Some(&Err(Luecke::Datei)));
        Ok(())
    })
}

fn gegenprobe(siemens: i64) -> Result<String, String> {
    let mut bericht = String::new();
    mit_daten(|daten, j| {
        grundlage(daten, j)?;
        let tag = tag()?;
        let bereit = zeit(8)?.sekunden();
        let fehler = |e| format!("{e:?}");
        j.begruende(tag, "Schattenberatung", "v1 Beginn 0 0")
            .map_err(fehler)?;
        for (topf, wert, lauf, limit) in [
            ("A", "DE0007164600", 0, 10_100),
            ("B", "DE0007164600", 0, 10_100),
            ("A", "DE0007236101", 0, 10_100),
            ("A", "DE0007236101", 0, 9_000),
            ("A", "DE0007236101", 1, 10_100),
            ("A", "DE0008404005", 0, 10_100),
        ] {
            j.begruende(
                tag,
                "Schattenkandidat",
                &format!("v2 {lauf} {topf} Gemeinsam {wert} 3000 10 {limit} - - - {bereit}"),
            )
            .map_err(fehler)?;
        }
        for (topf, art) in [("A", "halten"), ("B", "verkaufen")] {
            j.begruende(
                tag,
                "Schattenpositionsvorschlag",
                &format!("v1 0 {topf} DE0007164600 {art} 10 {bereit}"),
            )
            .map_err(fehler)?;
        }
        j.begruende(tag, "Schattenberatung", "v1 Ende 0 0")
            .map_err(fehler)?;
        let x = Boerse::Xetra;
        let mut ende = tag;
        for n in 0..=7 {
            let datum = tag.plus_tage(n).ok_or("Tag")?;
            if !x.handelstag(datum) {
                continue;
            }
            ende = datum;
            for (wert, schluss) in [
                ("DE0007164600", 11_000),
                ("DE0007236101", siemens),
                ("DE0008404005", 12_000),
            ] {
                let preis = if n == 7 { schluss } else { 10_000 };
                let k = kurs(x, datum, preis)?;
                let b = KursBeleg::neu(quelle(x), k.zeitpunkt(), b"Modell", isin(wert)?, k)?;
                j.belege_kurs(&b).map_err(fehler)?;
            }
        }
        let jetzt = Zeitpunkt::neu(ende, 21, 0, 0).ok_or("Zeit")?;
        let werte = tabelle(daten, j.stand(), std::iter::once(tag), jetzt);
        let zeitraum = super::super::Zeitraum { von: tag, bis: tag };
        let text = super::super::leerlauf::bericht(j.stand(), &[], zeitraum, jetzt, &werte);
        bericht = text
            .split_once("#### Handelsvolumen vor der Entscheidung")
            .ok_or("Abschnitt")?
            .1
            .to_string();
        Ok(())
    })?;
    Ok(bericht)
}

#[test]
fn export_trennt_richtungen_und_zaehlt_nur_abgeschlossene_einzelfaelle() -> Result<(), String> {
    let text = gegenprobe(9_000)?;
    assert!(
        text.contains("| Kauf | über Median | 1 | 1 | 9,57 % |"),
        "{text}"
    );
    assert!(text.contains("| Kauf | bis Median | 1 | 0 |"));
    assert!(text.contains("| Halten | über Median | 1 | 1 | 10,01 % |"));
    assert!(text.contains("| Verkauf | über Median | 1 | 0 | -10,01 % |"));
    assert!(text.contains("| überlappt |"));
    assert!(text.contains("| Volumen offen |"));
    assert!(text.contains("| kein Modellabschluss |"));
    assert!(text.contains("dieselben 2 Kaufideen"));
    assert!(text.contains("ergäben sich 4,78 %"));
    assert!(!text.contains("Unterschied beträgt -"));
    assert!(!text.contains("timestamp,open"));
    Ok(())
}

#[test]
fn ein_ausgelassener_gewinn_verschlechtert_die_gegenprobe() -> Result<(), String> {
    let text = gegenprobe(11_000)?;
    assert!(text.contains("Alle Ideen ergaben im Mittel 9,57 %"));
    assert!(text.contains("ergäben sich 4,78 %"));
    assert!(text.contains("Unterschied beträgt -4,78 %"));
    Ok(())
}
