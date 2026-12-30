use super::{BAR, Journal, Probe, SAP, SIE, Test, fs, io, lies, sha256_hex, zeit};
use crate::analyse::beobachtung::schreiber::s4;
use depot_kern::{Cent, Zeitpunkt};
use std::path::PathBuf;

fn naechste(p: &mut Probe, wahl: &str) -> Test {
    let modell = sha256_hex(b"Modell");
    let fest = sha256_hex(p.mo.to_string().as_bytes());
    let txt = p.quelle.with_file_name(format!("s4-{}.txt", p.mo));
    fs::write(
        &txt,
        format!(
            "S4-v1|{}|{}|maus|17|{modell}|{fest}|kein-kauf|{wahl}|kein-kauf\n",
            p.mo,
            zeit(p.mo, 10, 0)?
        ),
    )
    .map_err(io)?;
    fs::write(txt.with_extension("start"), format!("{fest}\n")).map_err(io)?;
    p.tick(p.di, 8, 0)?;
    assert!(p.weg.join(format!("{}.fix", p.di)).is_file());
    p.j.schliesse_ab(p.di, Cent(100_000), &p.j.bestaetigt().1)
        .map_err(io)?;
    p.mo = p.di;
    p.di = p.di.plus_tage(1).ok_or("Tag")?;
    Ok(())
}

fn bereit(wahl: &str) -> Test<Probe> {
    mit_alt(BAR, wahl)
}
fn mit_alt(alt: &str, wahl: &str) -> Test<Probe> {
    let mut p = Probe::neu(alt, SAP)?;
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
    naechste(&mut p, wahl)?;
    p.kurs(SAP, 9900, zeit(p.mo, 18, 0)?)?;
    Ok(p)
}

fn quelle(p: &Probe, ab: Zeitpunkt, eur: &str) -> Test<PathBuf> {
    let datei = p.basis.join(format!("b64-{SAP}-{}.json", ab.sekunden()));
    let roh = format!(
        r#"{{"symbol":"SAP.DEX","currency":"EUR","data":[{{"ex_dividend_date":"2026-01-13","amount":"{eur}","payment_date":"2026-01-14"}},{{"ex_dividend_date":"2025-05-05","amount":"2.00"}}]}}"#
    );
    fs::write(&datei, roh).map_err(io)?;
    Ok(datei)
}

#[test]
fn halten_ohne_neukauf_und_ex_tag_nur_einmal() -> Test {
    for wahl in [SAP, BAR] {
        let mut p = bereit(wahl)?;
        p.tick(p.mo, 18, 0)?;
        p.offen();
        quelle(&p, zeit(p.mo, 18, 1)?, "1.00")?;
        p.tick(p.mo, 18, 5)?;
        // Kursverlust 9 EUR, Anspruch 9 EUR. Keine zweite Kaufgebühr.
        let roh = lies(&p.datei("roh"))?;
        assert!(roh.ends_with(" 0:0:0:0:0:0:0:0 0:0:0:0:0:0:0:0"));
        drop(p.j);
        p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
        let di = p.datei("netto");
        naechste(&mut p, SAP)?;
        assert!(lies(&di)?.contains("Netto 100000 99805 1 -"));
        p.kurs(SAP, 10100, zeit(p.mo, 18, 0)?)?;
        quelle(&p, zeit(p.mo, 18, 0)?, "1.00")?;
        p.tick(p.mo, 18, 0)?;
        // Neun Stück steigen um je 2 EUR, keine zweite Gutschrift am Zahltag.
        p.pruefe("100000 101605")?;
        p.ende()?;
    }
    Ok(())
}

#[test]
fn wechsel_mit_beiden_kosten_und_ohne_wiederanlage() -> Test {
    let mut p = bereit(SIE)?;
    quelle(&p, zeit(p.mo, 18, 0)?, "1.00")?;
    p.tick(p.mo, 18, 0)?;
    p.offen();
    // Verfügbar 9955 + 9 * 9895 - 150 = 98860. Mit dem Anspruch
    // wären 20 Stück zu 4973 Cent möglich, ohne ihn nur 19.
    p.kurs(SIE, 4970, zeit(p.di, 8, 0)?)?;
    p.tick(p.di, 8, 5)?;
    assert!(lies(&p.datei("roh"))?.ends_with(" 0:0:102:300:0:0:0:0"));
    p.pruefe("100000 99403")?;
    p.ende()
}

#[test]
fn fehlend_zu_spaet_oder_widerspruechlich() -> Test {
    for fall in ["fehlt", "spaet", "widerspruch", "defekt", "split"] {
        let mut p = bereit(SAP)?;
        let ab = zeit(p.mo, 18, 0)?;
        match fall {
            "spaet" => {
                quelle(&p, zeit(p.di, 9, 0)?, "1.00")?;
            }
            "widerspruch" => {
                quelle(&p, ab, "1.00")?;
                quelle(&p, zeit(p.mo, 18, 1)?, "1.01")?;
            }
            "defekt" => {
                fs::write(quelle(&p, ab, "1.00")?, "{}").map_err(io)?;
            }
            "split" => {
                quelle(&p, ab, "1.00")?;
                let text = format!("Splitverdacht SAP ({SAP}) am {}", p.mo);
                let b = depot_journal::NachrichtBeleg::neu(
                    depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT,
                    ab,
                    text.as_bytes(),
                    ab,
                    &text,
                )?;
                assert!(p.j.belege_nachricht(&b).map_err(io)?);
            }
            _ => {}
        }
        p.tick(p.di, 8, 45)?;
        p.tick(p.di, 9, 1)?;
        p.offen();
        p.ende()?;
    }
    Ok(())
}

#[test]
fn wiederanlauf_braucht_unveraenderten_dividendenbeleg() -> Test {
    let p = bereit(SAP)?;
    let datei = quelle(&p, zeit(p.mo, 18, 0)?, "1.00")?;
    p.tick(p.mo, 18, 5)?;
    p.pruefe("100000 99805")?;
    let netto = lies(&p.datei("netto"))?;
    fs::remove_file(datei).map_err(io)?;
    quelle(&p, zeit(p.mo, 18, 10)?, "1.00")?;
    assert!(!p.lesbar());
    quelle(&p, zeit(p.mo, 18, 0)?, "1.01")?;
    assert!(!p.lesbar());
    assert_eq!(lies(&p.datei("netto"))?, netto);
    p.ende()
}

#[test]
fn beide_arme_mit_demselben_anspruch_und_neustart() -> Test {
    let mut p = mit_alt(SAP, SAP)?;
    quelle(&p, zeit(p.mo, 18, 0)?, "1.00")?;
    quelle(&p, zeit(p.mo, 18, 1)?, "1.00")?;
    p.tick(p.mo, 18, 2)?;
    drop(p.j);
    p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
    p.pruefe("99805 99805")?;
    p.ende()
}

#[test]
fn beide_abrufe_einmal_binden_und_keinen_ersetzen() -> Test {
    use depot_journal::lernstand::{self, DATEI};
    let mut p = mit_alt(SAP, SAP)?;
    let a = quelle(&p, zeit(p.mo, 18, 0)?, "1.00")?;
    let b = quelle(&p, zeit(p.mo, 18, 1)?, "1.00")?;
    drop(p.j);
    p.j = Journal::oeffnen(&p.basis.join("journal.txt")).map_err(io)?;
    p.tick(p.mo, 18, 5)?;
    p.pruefe("99805 99805")?;
    let soll = fs::read_to_string(p.basis.join(DATEI)).map_err(io)?;
    assert_eq!(soll.matches("b64-").count(), 2);
    for pfad in [&a, &b] {
        assert!(soll.contains(pfad.file_name().and_then(|s| s.to_str()).ok_or("Datei")?));
    }
    quelle(&p, zeit(p.mo, 18, 6)?, "1.00")?;
    lernstand::pruefe(&p.basis, "S4")?;
    fs::remove_file(&a).map_err(io)?;
    assert!(lernstand::pruefe(&p.basis, "S4").is_err());
    assert!(!p.lesbar());
    fs::copy(&b, &a).map_err(io)?;
    assert!(p.lesbar());
    quelle(&p, zeit(p.mo, 18, 1)?, "2.00")?;
    assert!(lernstand::pruefe(&p.basis, "S4").is_err());
    assert!(!p.lesbar());
    p.ende()
}

#[test]
fn morgenabruf_gehoert_zum_ex_tag() -> Test {
    let p = bereit(SAP)?;
    let a = quelle(&p, zeit(p.di, 8, 0)?, "1.00")?;
    let text = fs::read_to_string(&a).map_err(io)?;
    fs::write(&a, format!("{text}{}", " ".repeat(140_000))).map_err(io)?;
    p.tick(p.di, 8, 5)?;
    p.pruefe("100000 99805")?;
    let soll = fs::read_to_string(p.basis.join(depot_journal::lernstand::DATEI)).map_err(io)?;
    assert!(
        soll.lines()
            .any(|s| s.starts_with("b64-") && s.ends_with(&p.mo.to_string()))
    );
    p.ende()
}

mod abbruch;
