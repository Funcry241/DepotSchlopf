use super::*;
use depot_kern::json::lies;

fn stamm(name: &str) -> io::Result<PathBuf> {
    let ort = std::env::temp_dir().join(format!("postausgang-{}-{name}", std::process::id()));
    fs::create_dir(&ort)?;
    Ok(ort)
}

fn datum() -> io::Result<Datum> {
    Datum::neu(2026, 12, 7).ok_or_else(|| io::Error::other("Datum"))
}

#[test]
fn neustart_und_archiv_behalten_genau_einen_brief_je_tag_und_bereich() -> io::Result<()> {
    let daten = stamm("wiederanlauf")?;
    let tag = datum()?;
    let naechster = tag
        .plus_tage(1)
        .ok_or_else(|| io::Error::other("Folgetag"))?;
    let ok = Abendstand::Abgeglichen {
        kaeufe: 1,
        verkaeufe: 0,
    };
    assert!(!staut_sich(&daten)?);
    assert!(!daten.join("postausgang").exists());
    assert!(abendbericht(&daten, Meldebereich::Echt, tag, ok).is_err());
    assert!(!daten.join("echt").exists());
    fs::create_dir(daten.join("echt"))?;
    for bereich in [Meldebereich::Papier, Meldebereich::Echt] {
        let ausgang = bereich.daten(&daten).join("postausgang");
        let brief = format!("{tag}_abendbericht.json");
        abendbericht(&daten, bereich, tag, ok)?;
        abendbericht(&daten, bereich, tag, Abendstand::Halt)?;
        assert_eq!(offene_einzeldateien(&ausgang)?, 1);
        let text = fs::read_to_string(ausgang.join(&brief))?;
        let json = lies(&text).map_err(io::Error::other)?;
        assert_eq!(
            json.feld("datum").and_then(|f| f.text()),
            Some("2026-12-07")
        );
        assert_eq!(
            json.feld("bereich").and_then(|f| f.text()),
            Some(bereich.name().to_ascii_lowercase().as_str())
        );
        assert!(text.contains("1 Kauf, 0 Verkäufe"));
        // Der Sender blieb offline. Beide Tage überstehen Neustarts, dann archiviert WB.
        abendbericht(&daten, bereich, naechster, Abendstand::Halt)?;
        assert_eq!(offene_einzeldateien(&ausgang)?, 2);
        for d in [tag, naechster] {
            let name = format!("{d}_abendbericht.json");
            fs::rename(ausgang.join(&name), ausgang.join("gesendet").join(&name))?;
            abendbericht(&daten, bereich, d, ok)?;
        }
        assert_eq!(offene_einzeldateien(&ausgang)?, 0);
        assert_eq!(offene_einzeldateien(&ausgang.join("gesendet"))?, 2);
    }
    fs::remove_dir_all(daten)
}

#[test]
fn parallele_produzenten_verlieren_keinen_auftrag() -> io::Result<()> {
    let daten = stamm("parallel")?;
    let tag = datum()?;
    std::thread::scope(|s| -> io::Result<()> {
        let start = std::sync::Arc::new(std::sync::Barrier::new(4));
        let mut aufgaben = Vec::new();
        for n in 0..4 {
            let start = std::sync::Arc::clone(&start);
            let daten = &daten;
            aufgaben.push(s.spawn(move || {
                start.wait();
                if n % 2 == 0 {
                    gateway_anmeldung(daten, Meldebereich::Papier, tag)
                } else {
                    abendbericht(daten, Meldebereich::Papier, tag, Abendstand::Halt)
                }
            }));
        }
        for aufgabe in aufgaben {
            aufgabe
                .join()
                .map_err(|_| io::Error::other("Produzent abgebrochen"))??;
        }
        Ok(())
    })?;
    assert_eq!(offene_einzeldateien(&daten.join("postausgang"))?, 2);
    fs::remove_dir_all(daten)
}

#[test]
fn alle_nachrichten_sind_begrenzt_und_ohne_externe_adresse_oder_kontodaten() -> io::Result<()> {
    for stand in [
        Nachricht::Abend(Abendstand::Abgeglichen {
            kaeufe: usize::MAX,
            verkaeufe: usize::MAX,
        }),
        Nachricht::Abend(Abendstand::AnzahlUnklar),
        Nachricht::Abend(Abendstand::Halt),
        Nachricht::Abend(Abendstand::AusfuehrungsnachweisFehlt),
        Nachricht::GatewayAnmeldung,
        Nachricht::Stau,
    ] {
        let json = stand.json(Meldebereich::Papier, datum()?);
        assert!(
            !["http", "DU1234", "U98765", "€", "EUR", "ISIN", "Click"]
                .iter()
                .any(|wert| json.contains(wert))
        );
        let wert = lies(&json).map_err(io::Error::other)?;
        assert!(
            wert.feld("text")
                .and_then(|f| f.text())
                .is_some_and(|t| t.chars().count() <= 500)
        );
        assert!(matches!(wert, depot_kern::json::Json::Objekt(ref felder) if felder.len() == 6));
    }
    Ok(())
}

#[test]
fn bei_stau_bleiben_hoechstens_zweihundert_briefdateien_und_ein_hinweis() -> io::Result<()> {
    let daten = stamm("stau")?;
    let ordner = daten.join("postausgang");
    let tag = datum()?;
    fs::create_dir(&ordner)?;
    for n in 1..MAX_OFFEN {
        fs::write(ordner.join(format!("{n}.json")), "{}")?;
    }
    gateway_anmeldung(&daten, Meldebereich::Papier, tag)?;
    abendbericht(&daten, Meldebereich::Papier, tag, Abendstand::Halt)?;
    assert_eq!(offene_einzeldateien(&ordner)?, 199);
    assert!(staut_sich(&daten)?);
    assert!(
        fs::read_to_string(ordner.join(SAMMELDATEI))?.contains("Handy-Nachrichten stauen sich")
    );
    fs::rename(
        ordner.join(SAMMELDATEI),
        ordner.join("gesendet").join(SAMMELDATEI),
    )?;
    abendbericht(&daten, Meldebereich::Papier, tag, Abendstand::Halt)?;
    assert!(staut_sich(&daten)?);
    assert!(!ordner.join(SAMMELDATEI).exists());
    fs::remove_file(ordner.join("1.json"))?;
    assert!(!staut_sich(&daten)?);
    abendbericht(&daten, Meldebereich::Papier, tag, Abendstand::Halt)?;
    assert!(ordner.join("2026-12-07_abendbericht.json").is_file());
    fs::remove_dir_all(daten)
}

#[test]
fn schutzhalt_bei_abweichenden_grenzen_meldet_den_richtigen_grund() -> io::Result<()> {
    let mut beleg = depot_regelwerk::RegelBeleg {
        anlass: depot_regelwerk::Anlass::FristOhneBegruendung,
        grenzen_abdruck: "fremder Abdruck".into(),
    };
    for bereich in [Meldebereich::Papier, Meldebereich::Echt] {
        let text = Nachricht::SchutzUngewiss(Schutzgrund::fuer(&beleg)).json(bereich, datum()?);
        assert!(text.contains("Handelsgrenzen") && text.contains("offenen Aufträge"));
        assert!(text.contains("hoch") && text.contains(bereich.name()));
        assert!(!text.contains("Kurs") && !text.contains("fremder Abdruck"));
    }
    beleg.grenzen_abdruck = depot_kern::Grenzen::standard().fingerabdruck();
    assert!(Schutzgrund::fuer(&beleg).hinweis().contains("Kurs"));
    Ok(())
}
