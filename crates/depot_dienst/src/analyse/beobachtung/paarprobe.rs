use super::{
    schreiber::{Schreiber, lesen},
    *,
};
use depot_journal::{Journal, KiZweck};
use depot_kern::{BeraterId, Zeitpunkt, abdruck::sha256_hex};
use std::{collections::BTreeSet, fs, path::Path};

const BAR: &str = "0:0:0:0:0:0:0:0";

fn zeit(tag: Datum, h: u8) -> Result<Zeitpunkt, String> {
    Zeitpunkt::frankfurt(tag, h, 0, 0).ok_or_else(|| "Uhrzeit".into())
}
fn probe(test: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let nr = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let ort = std::env::temp_dir().join(format!("paare-{}-{nr}", std::process::id()));
    fs::create_dir(&ort).map_err(|e| e.to_string())?;
    let erg = test(&ort);
    fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
    erg
}

#[test]
fn beide_arme_verfall_und_alle_kosten_nur_einmal() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 6).ok_or("Tag")?;
    let id = sha256_hex(b"Fall");
    let daten = format!(
        "{} {id} - 10:100:2:3:4:5:0:0 10:0:0:0:0:1:1:95",
        sha256_hex(b"Paar")
    );
    let mut ids = BTreeSet::new();
    let mut aus = |text: &str| {
        rechnung::abschluss(
            tag,
            Verfahren::Ausfuehrung,
            (Cent(1000), Cent(1000)),
            Cent(7),
            text,
            &mut ids,
        )
    };
    let paar = aus(&daten).ok_or("Paar")?;
    assert_eq!(
        (paar.alt, paar.neu, paar.faelle),
        (Cent(1089), Cent(1002), 1)
    );
    assert!(aus(&daten).is_none());
    let ohne = |arm: &str| format!("{} - - {arm} {BAR}", sha256_hex(b"neu"));
    for falsch in [
        "0:0:0:0:0:0:0:1",
        "0:0:-1:0:0:0:0:0",
        "0:0:0:0:0:0:0",
        "0:0:0:0:0:0:0:?",
        "9223372036854775807:0:0:0:0:0:0:0",
    ] {
        assert!(aus(&ohne(falsch)).is_none());
    }
    Ok(())
}

#[test]
fn alle_verfahren_getrennt_und_rang_nur_fuer_quellen() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 6).ok_or("Tag")?;
    let id = sha256_hex(b"Fall");
    for (_, art, _) in WEGE {
        let probe = |rang: &str| {
            rechnung::abschluss(
                tag,
                art,
                (Cent(500), Cent(500)),
                Cent(0),
                &format!("{} {id} {rang} {BAR} {BAR}", sha256_hex(b"Quelle")),
                &mut BTreeSet::new(),
            )
        };
        assert_eq!(probe("1:2").is_some(), art == Verfahren::Quellen);
        assert_eq!(probe("-").is_some(), art != Verfahren::Quellen);
        assert!(probe("1:1000001").is_none());
    }
    Ok(())
}

#[test]
fn papierkosten_am_wochenende_und_unklare_reservierung() -> Result<(), String> {
    probe(|ort| {
        let fehler = |e| format!("{e:?}");
        let pfad = ort.join("journal.txt");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let frei = Datum::neu(2026, 1, 9).ok_or("Datum")?;
        let sa = frei.plus_tage(1).ok_or("Sa")?;
        let mo = frei.plus_tage(3).ok_or("Mo")?;
        let reserviert = j
            .reserviere_fuer(BeraterId::Maus, sa, 1, KiZweck::Erstmeinung)
            .map_err(|e| format!("{e:?}"))?;
        let vorher = rechnung::papierkosten(j.stand(), frei, mo).ok_or("Kosten")?;
        assert!(vorher > Cent::NULL);
        assert_eq!(rechnung::papierkosten(j.stand(), sa, mo), Some(Cent::NULL));
        let ist = reserviert.abrechnung(2000, 40).ok_or("Abrechnung")?;
        j.rechne_ki_ab(&ist).map_err(fehler)?;
        assert_eq!(
            rechnung::papierkosten(j.stand(), frei, mo),
            Some(ist.kosten())
        );
        Ok(())
    })
}

#[test]
fn neustart_adressiert_jeden_tag_einmal_bis_zum_rueckfall() -> Result<(), String> {
    probe(|daten| {
        let weg = daten.join("papier/bewaehrung/S2");
        let io = |e: std::io::Error| e.to_string();
        fs::create_dir_all(&weg).map_err(io)?;
        let stand = Stand::default();
        let mut tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
        let mut eintraege = Vec::new();
        let eingang = weg.join("start.in");
        fs::write(
            &eingang,
            format!("S2 {tag} Start 1 1 2 3 100 {}\n", "01".repeat(32)),
        )
        .map_err(io)?;
        let tick = |buch: &[(Art, String)], jetzt| {
            Schreiber::default().aktualisiere(daten, &stand, buch, jetzt);
        };
        tick(&eintraege, zeit(tag, 8)?);
        eintraege.push((Art::Abschluss, format!("{tag};100;{}", "0".repeat(64))));
        tick(&eintraege, zeit(tag, 19)?);
        let mut zuletzt = weg.join(format!("{tag}.netto"));
        let mut erste_quelle = String::new();
        for n in 0..=10 {
            let vorher = fs::read_to_string(&zuletzt).map_err(io)?;
            let abdruck = vorher.split_whitespace().rev().nth(2).ok_or("Abdruck")?;
            tag = (1..=10)
                .filter_map(|d| tag.plus_tage(d))
                .find(|t| Boerse::Xetra.handelstag(*t))
                .ok_or("Folgetag")?;
            let ids = if n == 0 {
                (0..30)
                    .map(|i| sha256_hex(format!("Fall {i}").as_bytes()))
                    .collect::<Vec<_>>()
                    .join(",")
            } else {
                "-".into()
            };
            let wert = if n == 1 { 100 } else { 3900 };
            let hash = |name: &str| sha256_hex(format!("{tag} {name}").as_bytes());
            let alt = hash("alt");
            let neu = hash("neu");
            fs::write(
                weg.join(format!("{tag}.plan")),
                format!("S2 {tag} {abdruck} 2 3 {alt} {neu} {ids}\n"),
            )
            .map_err(io)?;
            tick(&eintraege, zeit(tag, 8)?);
            assert!(weg.join(format!("{tag}.fix")).is_file());
            fs::write(
                weg.join(format!("{tag}.alt")),
                format!("{alt} {} 100 - 0:0:0:0:0:0 -\n", hash("a")),
            )
            .map_err(io)?;
            tick(&eintraege, zeit(tag, 18)?);
            assert!(!weg.join(format!("{tag}.in")).exists());
            fs::write(
                weg.join(format!("{tag}.neu")),
                format!("{neu} {} {wert} - 0:0:0:0:0:0 -\n", hash("b")),
            )
            .map_err(io)?;
            eintraege.push((Art::Abschluss, format!("{tag};100;{}", "0".repeat(64))));

            assert!(!weg.join(format!("{tag}.roh")).exists());
            tick(&eintraege, zeit(tag, 19)?);
            zuletzt = weg.join(format!("{tag}.netto"));
            assert!(!zuletzt.exists());
            let morgen = zeit(tag.plus_tage(1).ok_or("Morgen")?, 7)?;
            let quelle = hash("b");
            if n == 0 {
                erste_quelle.clone_from(&quelle);
            } else if n == 1 {
                let roh = weg.join(format!("{tag}.neu"));
                let original = fs::read_to_string(&roh).map_err(io)?;
                fs::write(&roh, original.replace(&quelle, &erste_quelle)).map_err(io)?;
                tick(&eintraege, morgen);
                assert!(!zuletzt.exists());
                assert_eq!(
                    lesen(daten, &stand, &eintraege, tag, "S2", Verfahren::Urteil),
                    Err("Doppelter Quellbeleg")
                );
                fs::write(&roh, original).map_err(io)?;
            }
            tick(&eintraege, morgen);
            let fest = fs::read(&zuletzt).map_err(io)?;
            tick(&eintraege, morgen);
            assert_eq!(fest, fs::read(&zuletzt).map_err(io)?);
            let text = lesen(daten, &stand, &eintraege, tag, "S2", Verfahren::Urteil)?;
            assert_eq!(text.contains("Rückfall am"), n == 10);
        }
        fs::write(&zuletzt, b"defekt\n").map_err(io)?;
        tick(&eintraege, zeit(tag.plus_tage(1).ok_or("Tag")?, 8)?);
        assert_eq!(fs::read(&zuletzt).map_err(io)?, b"defekt\n");
        assert!(lesen(daten, &stand, &eintraege, tag, "S2", Verfahren::Urteil).is_err());
        Ok(())
    })
}

#[test]
fn kein_spaetstart_und_keine_nachtraegliche_rohfassung() -> Result<(), String> {
    probe(|daten| {
        let weg = daten.join("papier/bewaehrung/S2");
        let io = |e: std::io::Error| e.to_string();
        fs::create_dir_all(&weg).map_err(io)?;
        let stand = Stand::default();
        let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
        let folge = tag.plus_tage(1).ok_or("Tag")?;
        let start = format!("S2 {tag} Start 1 1 2 3 100 {}\n", "01".repeat(32));
        fs::write(weg.join("start.in"), start).map_err(io)?;
        let buch = [
            (Art::Abschluss, format!("{tag};100;abc")),
            (Art::Abschluss, format!("{folge};100;def")),
        ];
        let tick = |jetzt| Schreiber::default().aktualisiere(daten, &stand, &buch, jetzt);
        tick(zeit(tag, 9)?);
        assert!(!weg.join("start.fix").exists());
        tick(zeit(tag, 8)?);
        tick(zeit(tag, 19)?);
        let fest = fs::read_to_string(weg.join(format!("{tag}.netto"))).map_err(io)?;
        let hash = fest.split_whitespace().rev().nth(2).ok_or("Abdruck")?;
        tick(zeit(folge, 19)?);
        fs::write(
            weg.join(format!("{folge}.in")),
            format!(
                "S2 {folge} {hash} {} - - {BAR} {BAR}\n",
                sha256_hex(b"Quelle")
            ),
        )
        .map_err(io)?;
        tick(zeit(folge.plus_tage(1).ok_or("Tag")?, 7)?);
        assert!(!weg.join(format!("{folge}.roh")).exists());
        assert!(!weg.join(format!("{folge}.netto")).exists());
        assert!(lesen(daten, &stand, &buch, folge, "S2", Verfahren::Urteil).is_err());
        Ok(())
    })
}

#[test]
fn nur_eindeutige_bis_zur_bindung_bekannte_marktwerte() -> Result<(), String> {
    use depot_kern::{Herkunft, Isin, Kurs, Preis, liste};
    use schreiber::lieferung::marktwert;
    probe(|ort| {
        let fehler = |e| format!("{e:?}");
        let pfad = ort.join("journal.txt");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let tag = Datum::neu(2026, 1, 6).ok_or("Tag")?;
        let pos = "DE0007164600=2";
        for (h, cent) in [(19, 100), (20, 105)] {
            let k = Kurs::exakt(
                Preis::aus_cent(Cent(cent)).ok_or("Preis")?,
                "EUR",
                tag,
                Boerse::Xetra.schluss(tag).ok_or("Zeit")?,
                Herkunft::Quelle,
            )
            .map_err(|e| format!("{e:?}"))?;
            let b = depot_journal::KursBeleg::neu(
                liste::QUELLE,
                zeit(tag, h)?,
                &[h],
                Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?,
                k,
            )?;
            j.belege_kurs(&b).map_err(fehler)?;
        }
        let stand = j.stand();
        assert!(marktwert(stand, zeit(tag, 18)?, pos).is_err());
        assert_eq!(marktwert(stand, zeit(tag, 19)?, pos)?, Cent(200));
        assert!(marktwert(stand, zeit(tag, 20)?, pos).is_err());
        assert!(marktwert(stand, zeit(tag, 19)?, &format!("{pos},{pos}")).is_err());
        Ok(())
    })
}

#[test]
fn journalwachstum_loest_keinen_zweiten_lauf_im_selben_fenster_aus() -> Result<(), String> {
    probe(|daten| {
        let tag = Datum::neu(2026, 1, 6).ok_or("Tag")?;
        let stand = Stand::default();
        let mut schreiber = Schreiber::default();
        schreiber.aktualisiere(daten, &stand, &[], zeit(tag, 8)?);
        let weg = daten.join("papier/bewaehrung/S2");
        fs::create_dir_all(&weg).map_err(|e| e.to_string())?;
        fs::write(
            weg.join("start.in"),
            format!("S2 {tag} Start 1 1 2 3 100 {}\n", "01".repeat(32)),
        )
        .map_err(|e| e.to_string())?;
        let buch = [(Art::Begruendung, "anderer Vorgang".to_owned())];
        for minute in [1, 2, 3, 4, 5] {
            schreiber.aktualisiere(
                daten,
                &stand,
                &buch,
                Zeitpunkt::frankfurt(tag, 8, minute, 0).ok_or("Zeit")?,
            );
            assert_eq!(weg.join("start.fix").exists(), minute == 5);
        }
        Ok(())
    })
}

#[test]
fn s1_bis_s4_neustart_und_rueckfall_bleiben_rein_lesend() -> Result<(), String> {
    for (name, verfahren, _) in WEGE {
        probe(|daten| pruefe_wiederanlauf(daten, name, verfahren))?;
    }
    Ok(())
}

fn pruefe_wiederanlauf(daten: &Path, name: &str, verfahren: Verfahren) -> Result<(), String> {
    let mut tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    let varianten = if verfahren == Verfahren::Ausfuehrung {
        40
    } else {
        1
    };
    let start = Start {
        tag,
        verfahren,
        versionen: (2, 3),
        kapital: Cent(100),
        lauf: 1,
        varianten,
        regeln: [1; 32],
    };
    let mut lauf = Folge::neu(start).ok_or("Start")?;
    let mut paare = Vec::new();
    let zeilen = |tag: Datum, text: String| {
        [
            (Art::Begruendung, format!("{tag};Bewaehrung-{name};{text}")),
            (Art::Abschluss, format!("{tag};100;{}", "0".repeat(64))),
        ]
    };
    let mut buch = zeilen(
        tag,
        format!(
            "Start 1 {varianten} 2 3 100 {} {}",
            "01".repeat(32),
            lauf.abdruck()
        ),
    )
    .to_vec();
    let folgetag = |tag: Datum| {
        (1..=10)
            .filter_map(|n| tag.plus_tage(n))
            .find(|t| Boerse::Xetra.handelstag(*t))
            .ok_or("Folgetag")
    };
    // Künstlicher Sprung genau bis e = 20*K, danach flach bis zur Fallgrenze.
    let spitze = if varianten == 40 { 159_900 } else { 3_900 };
    let (tage, n, rang, feld) = match verfahren {
        Verfahren::Quellen => (60_i32, 4, Some((1, 2)), "1:2"),
        Verfahren::Urteil => (30, 1, None, "-"),
        Verfahren::Ausfuehrung => (40, 1, None, "-"),
        Verfahren::Lernteil => (60, 1, None, "-"),
    };
    for i in 1_i32..=tage.checked_add(10).ok_or("Tage")? {
        let abstand = i.checked_sub(tage).ok_or("Abstand")?;
        tag = folgetag(tag)?;
        let neu = if i <= tage { spitze } else { 100 };
        let paar = Abschluss {
            tag,
            alt: Cent(100),
            neu: Cent(neu),
            faelle: n,
            rang,
        };
        let wechsel = lauf.buche(paar)?;
        let erwartet = if i == tage {
            Some((Phase::Uebernommen, 2, 3))
        } else if abstand == 10 {
            Some((Phase::Zurueck, 3, 2))
        } else {
            None
        };
        assert_eq!(
            wechsel.map(|w| (w.phase, w.vorher, w.nachher)),
            erwartet,
            "{name} Tag {i}"
        );
        paare.push(paar);
        buch.extend(zeilen(
            tag,
            format!("Netto 100 {neu} {n} {feld} {}", lauf.abdruck()),
        ));
        if matches!(abstand, -1..=1 | 9 | 10) {
            lauf = Folge::fortsetzen(start, &paare, lauf.abdruck())?;
            pruefe_export(daten, name, &buch, tag, i, abstand)?;
        }
    }
    let ende = lauf.abdruck().to_owned();
    let mut erneut = *paare.last().ok_or("Paar")?;
    erneut.tag = folgetag(tag)?;
    erneut.neu = Cent(spitze);
    assert!(lauf.buche(erneut).is_err());
    assert_eq!(lauf.abdruck(), ende);
    Ok(())
}

fn pruefe_export(
    daten: &Path,
    name: &str,
    buch: &[(Art, String)],
    tag: Datum,
    i: i32,
    abstand: i32,
) -> Result<(), String> {
    let export = || bericht(daten, &Stand::default(), buch, tag);
    let text = export();
    assert_eq!(text, export());
    let zeile = text
        .lines()
        .find(|z| z.starts_with(&format!("- {name} ")))
        .ok_or("Verfahren")?;
    assert!(
        zeile.contains(&format!("Lauf 1 · 2 → 3 · {i} Tagespaare")),
        "{zeile}"
    );
    assert_eq!(
        zeile.matches("Schwelle erreicht am").count(),
        usize::from(abstand >= 0)
    );
    assert_eq!(
        zeile.matches("Rückfall am").count(),
        usize::from(abstand == 10)
    );
    assert!(text.contains("Keine Freigabe, keine Umschaltung"));
    assert!(
        fs::read_dir(daten)
            .map_err(|e| e.to_string())?
            .next()
            .is_none()
    );
    Ok(())
}

#[test]
fn lernstand_liest_alle_vier_verfahren_ohne_umschaltung() -> Result<(), String> {
    probe(|daten| {
        let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
        let stand = Stand::default();
        let buch = [(Art::Abschluss, format!("{tag};100;{}", "0".repeat(64)))];
        for (name, _, _) in WEGE {
            let pfad = daten.join("papier/bewaehrung").join(name);
            fs::create_dir_all(&pfad).map_err(|e| e.to_string())?;
            fs::write(
                pfad.join("start.in"),
                format!("{name} {tag} Start 1 40 2 3 100 {}\n", "01".repeat(32)),
            )
            .map_err(|e| e.to_string())?;
        }
        let mut schreiber = Schreiber::default();
        schreiber.aktualisiere(daten, &stand, &[], zeit(tag, 8)?);
        schreiber.aktualisiere(daten, &stand, &buch, zeit(tag, 19)?);
        for (name, verfahren, _) in WEGE {
            assert_eq!(
                schreiber::mit_phase(daten, &stand, &buch, tag, name, verfahren)?.1,
                Phase::Schatten
            );
        }
        let beginn = std::time::Instant::now();
        for _ in 0..100 {
            assert!(lernstand(daten, &stand, &buch, tag).is_empty());
        }
        println!(
            "Lernstand S1 bis S4, 100 Auswertungen mit je einem abgeschlossenen Tag in {:?}",
            beginn.elapsed()
        );
        Ok(())
    })
}
