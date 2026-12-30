use super::super::{Datum, Verfahren, lesen};
use super::{BAR, Journal, Probe, SAP, Test, fs, io, lies, naechste, quelle, s4, sha256_hex, zeit};
use depot_journal::lernstand;

fn abbruch(p: &Probe, tag: Datum) -> Test {
    let fest = sha256_hex(b"Synthetische Frage");
    lernstand::binde(
        &p.basis,
        &format!("lokale-ki/s4-{tag}.start"),
        tag,
        &fest,
        &[],
    )?;
    lernstand::ausfall::vormerken(&p.basis, tag, "zeit")
}

fn beginn() -> Test<Probe> {
    let p = Probe::neu(BAR, SAP)?;
    fs::remove_file(&p.quelle).map_err(io)?;
    fs::remove_file(p.quelle.with_extension("start")).map_err(io)?;
    Ok(p)
}

fn bericht(p: &Probe) -> Test<String> {
    lesen(
        &p.basis,
        p.j.stand(),
        p.j.eintraege(),
        p.mo,
        "S4",
        Verfahren::Lernteil,
    )
    .map_err(io)
}

#[test]
fn freitag_abgebrochen_montag_ausfall_dienstag_regulaer() -> Test {
    let mut p = beginn()?;
    abbruch(&p, p.fr)?;
    p.start()?;
    assert!(p.datei("fix").is_file());
    p.tick(p.mo, 18, 0)?;
    drop(p.j);
    p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
    let mo = p.datei("netto");
    naechste(&mut p, SAP)?;
    let montag = lies(&mo)?;
    assert!(montag.contains("|alt=100000|neu=100000|div_alt=0|div_neu=0"));
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    p.pruefe("100000 99805")?;
    let urteil = bericht(&p)?;
    assert!(
        urteil.contains("1 Tagespaar · 1 Fall")
            && urteil.contains("Vergleichstag ausgefallen 2026-01-12 · zeit")
    );
    drop(p.j);
    p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
    assert_eq!(bericht(&p)?, urteil);
    fs::remove_file(p.quelle.with_extension("ausfall")).map_err(io)?;
    assert!(!p.lesbar());
    assert_eq!(montag, lies(&mo)?);
    p.ende()
}

#[test]
fn ausfall_mit_bestand_braucht_kurs_und_dividende() -> Test {
    use depot_kern::Cent;
    let mut p = Probe::neu(BAR, SAP)?;
    let start = p.weg.join("start.in");
    let text = fs::read_to_string(&start).map_err(io)?;
    fs::write(
        &start,
        text.replace(
            &sha256_hex(s4::REGEL.as_bytes()),
            &sha256_hex(s4::FORT.as_bytes()),
        ),
    )
    .map_err(io)?;
    p.start()?;
    p.kurs(SAP, 10000, zeit(p.mo, 18, 0)?)?;
    p.tick(p.mo, 18, 0)?;
    abbruch(&p, p.mo)?;
    p.tick(p.di, 8, 0)?;
    p.j.schliesse_ab(p.di, Cent(100_000), &p.j.bestaetigt().1)
        .map_err(io)?;
    p.mo = p.di;
    p.di = p.mo.plus_tage(1).ok_or("Tag")?;
    p.tick(p.mo, 18, 0)?;
    p.offen();
    p.kurs(SAP, 9800, zeit(p.mo, 18, 1)?)?;
    p.tick(p.mo, 18, 5)?;
    p.offen();
    let beleg = quelle(&p, zeit(p.mo, 18, 6)?, "1.00")?;
    p.tick(p.mo, 18, 10)?;
    p.tick(p.di, 8, 45)?;
    // Neun Stück, je zwei Euro Kursverlust und ein Euro Dividende.
    assert!(lies(&p.datei("netto"))?.contains("|alt=100000|neu=98905|div_alt=0|div_neu=900"));
    assert!(bericht(&p)?.contains("1 Tagespaar · 1 Fall"));
    fs::remove_file(beleg).map_err(io)?;
    assert!(!p.lesbar());
    p.ende()
}

#[test]
fn keine_fortsetzung_aus_luecke_oder_fremdem_abbruch() -> Test {
    for fall in ["start", "verloren", "fremd", "abweichend", "beide"] {
        let mut p = beginn()?;
        let soll = p.basis.join(lernstand::DATEI);
        abbruch(&p, p.fr)?;
        match fall {
            "beide" => fs::write(&p.quelle, "Ergebnis\n").map_err(io)?,
            "verloren" => fs::remove_file(p.quelle.with_extension("ausfall")).map_err(io)?,
            "abweichend" => {
                fs::write(p.quelle.with_extension("ausfall"), "falsch\n").map_err(io)?;
            }
            _ => {
                fs::remove_file(&soll).map_err(io)?;
                fs::remove_file(p.quelle.with_extension("start")).map_err(io)?;
                lernstand::binde(
                    &p.basis,
                    &format!("lokale-ki/s4-{}.start", p.fr),
                    p.fr,
                    &sha256_hex(b"Synthetische Frage"),
                    &[],
                )?;
                if fall == "start" {
                    fs::remove_file(p.quelle.with_extension("ausfall")).map_err(io)?;
                }
            }
        }
        p.start()?;
        p.tick(p.mo, 18, 0)?;
        p.tick(p.di, 8, 45)?;
        assert!(
            !p.datei("fix").exists() && !p.datei("plan").exists(),
            "{fall}"
        );
        p.offen();
        p.ende()?;
    }
    Ok(())
}

#[test]
fn absturz_nur_ohne_teilergebnis_um_neun_abschliessen() -> Test {
    for fall in ["leer", "teil", "verlust", "fremd", "plan"] {
        let mut p = beginn()?;
        let tag = p.fr;
        let fest = sha256_hex(b"Synthetische Frage");
        let name = format!("lokale-ki/s4-{tag}");
        if fall == "fremd" {
            fs::write(p.quelle.with_extension("start"), format!("{fest}\n")).map_err(io)?;
        } else {
            lernstand::binde(&p.basis, &format!("{name}.start"), tag, &fest, &[])?;
        }
        p.start()?;
        drop(p.j);
        p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
        let aus = p.quelle.with_extension("ausfall");
        match fall {
            "teil" => fs::write(&p.quelle, "S4-v1|").map_err(io)?,
            "verlust" => {
                lernstand::binde(&p.basis, &format!("{name}.txt"), tag, "Ergebnis", &[])?;
                fs::remove_file(&p.quelle).map_err(io)?;
            }
            "plan" => fs::write(p.datei("plan"), "angefangen").map_err(io)?,
            _ => {}
        }
        p.tick(p.mo, 8, 59)?;
        assert!(!aus.exists());
        p.tick(p.mo, 9, 0)?;
        if fall == "leer" {
            let zeile = lies(&aus)?;
            assert!(zeile.ends_with("grund=unvollendet"));
            assert!(p.datei("fix").is_file());
            p.tick(p.mo, 9, 5)?;
            assert_eq!(zeile, lies(&aus)?);
            p.tick(p.mo, 18, 0)?;
            p.tick(p.di, 8, 30)?;
            assert!(bericht(&p)?.contains("Vergleichstag ausgefallen 2026-01-12 · unvollendet"));
        } else {
            assert!(!aus.exists() && !p.datei("fix").exists(), "{fall}");
        }
        p.ende()?;
    }
    Ok(())
}

#[test]
fn dritter_ausfall_bleibt_sichtbare_stoerung() -> Test {
    let mut p = beginn()?;
    abbruch(&p, p.fr)?;
    p.start()?;
    for _ in 0..2 {
        p.tick(p.mo, 18, 0)?;
        abbruch(&p, p.mo)?;
        p.tick(p.di, 8, 0)?;
        p.j.schliesse_ab(p.di, depot_kern::Cent(100_000), &p.j.bestaetigt().1)
            .map_err(io)?;
        p.mo = p.di;
        p.di = p.mo.plus_tage(1).ok_or("Tag")?;
    }
    assert!(bericht(&p).is_err_and(|e| e.contains("S4-Störung")));
    assert!(!p.datei("fix").exists() && !p.datei("netto").exists());
    p.ende()
}
