use super::{PROBEN, baum, fs, mit_probekopie, sichern, tests::Ort};
use depot_journal::{
    Journal,
    bereich::{Bereich, Echt},
    bereichshalt,
};
use std::path::{Path, PathBuf};

fn quelle() -> Result<Ort, String> {
    let ort = Ort::neu()?;
    let d = ort.projekt().join("daten");
    fs::remove_file(d.join("journal.txt")).map_err(|e| e.to_string())?;
    Journal::einrichten(&d.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    let b = Bereich::<Echt>::einrichten(&d, "U61723").map_err(|e| e.to_string())?;
    b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
    Journal::einrichten(&b.daten().join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    Ok(ort)
}

fn archiv(ort: &Ort) -> Result<PathBuf, String> {
    sichern(&ort.projekt(), false)?;
    Ok(fs::read_dir(ort.0.join("ziel/DepotSchlopf"))
        .map_err(|e| e.to_string())?
        .next()
        .ok_or("Archiv fehlt")?
        .map_err(|e| e.to_string())?
        .path())
}

fn gesperrt(d: &Path) -> Result<(), String> {
    assert_eq!(Bereich::<Echt>::ruecksicherung_offen(d), Ok(true));
    let b = Bereich::<Echt>::laden(d)
        .map_err(|e| e.to_string())?
        .ok_or("Konto")?;
    assert_eq!(b.leseautomatik(), Ok(false));
    assert!(b.handelsgeneration().is_none());
    assert!(b.setze_leseautomatik(true).is_err());
    assert!(b.erster_leseplan().is_err());
    assert!(bereichshalt::pruefe(d, b.daten()).is_err());
    Ok(())
}

#[test]
fn gemeinsamer_halt_und_verwechslung_bleiben_in_der_kopie() -> Result<(), String> {
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = quelle()?;
    let d = ort.projekt().join("daten");
    bereichshalt::nothalt(&d)?;
    assert!(bereichshalt::pruefe_gatewaykonten(&d, 4002, &["U61723".into()]).is_err());
    for name in [
        "haltprobe-papier.txt",
        "haltprobe-echt.txt",
        "abgleich-nach-halt.txt",
        "not-halt.tmp",
    ] {
        fs::write(d.join(name), "Probe").map_err(|e| e.to_string())?;
    }
    let a = archiv(&ort)?;
    mit_probekopie(&a, |p| {
        assert!(bereichshalt::nothalt_aktiv(p)? && bereichshalt::ist_kontoverwechslung(p)?);
        for n in [
            "not-halt",
            "not-halt-kontoverwechslung",
            "halt-generation.txt",
            "haltprobe-papier.txt",
            "haltprobe-echt.txt",
            "abgleich-nach-halt.txt",
            "not-halt.tmp",
        ] {
            assert_eq!(
                fs::read(p.join(n)).map_err(|e| e.to_string())?,
                fs::read(d.join(n)).map_err(|e| e.to_string())?
            );
        }
        gesperrt(p)
    })?;
    fs::remove_file(a.join("not-halt")).map_err(|e| e.to_string())?;
    assert!(mit_probekopie(&a, |_| Ok(())).is_err_and(|e| e.contains("Gesamtprüfsumme")));
    Ok(())
}

#[test]
fn wiederanlauf_auch_ohne_journal_und_mit_altem_plan_gesperrt() -> Result<(), String> {
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = quelle()?;
    let d = ort.projekt().join("daten");
    let e = d.join("echt");
    fs::create_dir_all(e.join("postausgang/gesendet")).map_err(|e| e.to_string())?;
    for n in [
        "erstfreigabe-probe.txt",
        "echt-abnahme-v1.txt",
        "postausgang/offen.json",
        "postausgang/gesendet/alt.json",
    ] {
        fs::write(e.join(n), n).map_err(|e| e.to_string())?;
    }
    let a = archiv(&ort)?;
    assert_eq!(Bereich::<Echt>::ruecksicherung_offen(&d), Ok(false));
    assert!(
        Bereich::<Echt>::laden(&d)
            .map_err(|e| e.to_string())?
            .ok_or("Konto")?
            .handelsgeneration()
            .is_some()
    );
    mit_probekopie(&a, |p| {
        gesperrt(p)?;
        let b = p.join("echt");
        for n in [
            "leseabgleich.txt",
            "echt-schalter.txt",
            "erstfreigabe-probe.txt",
            "echt-abnahme-v1.txt",
            "postausgang/offen.json",
        ] {
            assert!(!b.join(n).exists());
            assert_eq!(
                fs::read(b.join("ruhend").join(n)).map_err(|e| e.to_string())?,
                fs::read(e.join(n)).map_err(|e| e.to_string())?
            );
        }
        assert!(b.join("postausgang/gesendet/alt.json").is_file());
        assert!(p.join(baum::E3).is_file());
        fs::remove_file(p.join(baum::E3)).map_err(|e| e.to_string())?;
        fs::remove_file(b.join("journal.txt")).map_err(|e| e.to_string())?;
        fs::copy(e.join("leseabgleich.txt"), b.join("leseabgleich.txt"))
            .map_err(|e| e.to_string())?;
        gesperrt(p)?;
        fs::remove_file(p.join(baum::SPERRE)).map_err(|e| e.to_string())?;
        gesperrt(p)
    })
}

#[test]
fn luecken_generation_und_offener_anhang_verhindern_vollmeldung() -> Result<(), String> {
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    for fall in [
        "umgebung.txt",
        "journal.txt",
        "journal.vermerk",
        "bereich.halt",
        "mischung",
        "abbruch",
    ] {
        let ort = quelle()?;
        let e = ort.projekt().join("daten/echt");
        bereichshalt::setzen(&e)?;
        match fall {
            "mischung" => fs::write(e.join("halt-generation.txt"), "1\n"),
            "abbruch" => fs::write(e.join("journal.txt"), "unvollständig"),
            name => fs::remove_file(e.join(name)),
        }
        .map_err(|e| e.to_string())?;
        let vorher = fs::read(e.join("journal.vermerk")).ok();
        assert!(sichern(&ort.projekt(), false).is_err(), "{fall}");
        assert_eq!(vorher, fs::read(e.join("journal.vermerk")).ok());
        assert!(
            fs::read_dir(ort.0.join("ziel/DepotSchlopf")).map_or(true, |mut r| r.next().is_none())
        );
    }
    Ok(())
}

#[test]
fn halt_nach_einlesen_des_echtordners_verwirft_neuen_stand() -> Result<(), String> {
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    let ort = quelle()?;
    let d = ort.projekt().join("daten");
    let a = archiv(&ort)?;
    fs::create_dir_all(d.join("lokale-ki")).map_err(|e| e.to_string())?;
    fs::write(d.join("lokale-ki/wechsel"), "x").map_err(|e| e.to_string())?;
    baum::VOR_LESEN.with(|h| {
        h.set(|p| {
            if p.ends_with("lokale-ki/wechsel")
                && let Some(d) = p.parent().and_then(Path::parent)
            {
                assert!(bereichshalt::setzen(&d.join("echt")).is_ok());
            }
        });
    });
    let r = sichern(&ort.projekt(), false);
    baum::VOR_LESEN.with(|h| h.set(|_| {}));
    assert!(d.join("echt/bereich.halt").exists());
    assert_eq!(r, Err(baum::AENDERUNG.to_string()));
    assert!(a.exists());
    assert_eq!(
        fs::read_dir(ort.0.join("ziel/DepotSchlopf"))
            .map_err(|e| e.to_string())?
            .count(),
        1
    );
    Ok(())
}

/// Dachs-Vorschlag (#882 + #883): offene Echtorder mit Teilfüllung und
/// Verlusthalt sichern, zurücksichern und zweimal neu öffnen. Kein Kauf,
/// kein stiller Verlust von Halt, Füllung oder Reserve.
#[test]
#[expect(clippy::too_many_lines, reason = "ein durchgehender Ablauf")]
fn offene_echtorder_ueberlebt_sicherung_ruecksicherung_und_zwei_neustarts() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::{Ausfuehrungsnachweis, Brokerorder};
    use depot_journal::konto::{Brokerdeckung, KontoStatus, Kontoauszug};
    use depot_kern::{Cent, Topf, TopfId, Zeitpunkt};
    use depot_regelwerk::langfrist::{Entscheidung, Lage, entscheide};
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    let text = |e: &dyn std::fmt::Debug| format!("{e:?}");
    let ort = quelle()?;
    let d = ort.projekt().join("daten");
    let b = Bereich::<Echt>::laden(&d)
        .map_err(|e| text(&e))?
        .ok_or("Konto")?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
    let frist = Zeitpunkt::lies("2026-11-02T10:01:00Z").ok_or("Frist")?;
    let tag = zeit.frankfurt_tag().ok_or("Tag")?;
    b.belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(|e| text(&e))?;
    let pfad = b.daten().join("journal.txt");
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| text(&e))?;
    journal
        .setze_topf(&Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| text(&e))?)
        .map_err(|e| text(&e))?;
    journal
        .beobachte(
            tag,
            &format!(
                "echt-start-v1;{};0",
                depot_kern::abdruck::sha256_hex(b"U61723")
            ),
        )
        .map_err(|e| text(&e))?;
    let Some(Entscheidung::Auftrag(kauf)) = entscheide(&Lage {
        geld: Cent(9_599),
        brief: Cent(9_600),
        bestand: 0,
        bargeld: Cent(100_000),
        frei: Cent(100_000),
        tagesstart: Cent(100_000),
        hochstand: Cent(100_000),
        letzte_kennung: 0,
    }) else {
        return Err("Kauf".into());
    };
    let deckung = Kontoauszug {
        bargeld: Cent(100_000),
        ..Kontoauszug::default()
    };
    let referenz = journal
        .beginne_echtversand(
            &b,
            &kauf,
            123,
            &Brokerdeckung {
                auszug: &deckung,
                abgerechnet: Some(Cent(100_000)),
                nicht_verwendbar: Cent::NULL,
            },
            zeit,
            frist,
        )
        .map_err(|e| text(&e))?
        .in_absicht()
        .referenz()
        .to_owned();
    let isin = kauf.auftrag().isin.clone();
    let order = Brokerorder {
        konto: "U61723".into(),
        kontrakt: 123,
        referenz,
        broker_id: 4711,
        angelegt: None,
        richtung: depot_regelwerk::Richtung::Kauf,
        stueck: 10,
        limit: Cent(9_600),
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Offen,
        korrektur: false,
        ausfuehrungen: vec![Ausfuehrungsnachweis {
            id: "ABC".into(),
            platz: "IBIS".into(),
            zeit,
            stueck: 4,
            kurs: Cent(9_600),
            gebuehr: Some(Cent(50)),
        }],
        auszug: Kontoauszug {
            bargeld: Cent(61_550),
            bestand: std::collections::BTreeMap::from([(isin, 4)]),
            offene: [1].into(),
            ..Kontoauszug::default()
        },
    };
    journal
        .gleiche_echt_ab(&b, 1, order)
        .map_err(|e| text(&e))?;
    drop(journal);
    // Verlusthalt vor der Sicherung, wie ihn #882 bei offenem Rest setzt.
    bereichshalt::setzen(b.daten())?;
    let lage = |pfad: &Path| -> Result<(u64, u64, Cent), String> {
        let j = Journal::oeffnen(pfad).map_err(|e| text(&e))?;
        let a = j.stand().auftrag(1).ok_or("Lage")?;
        Ok((
            a.gefuellt(),
            a.offen_stueck(),
            j.stand().echte_reserve("U61723")?.ok_or("Reserve")?,
        ))
    };
    let vorher = lage(&pfad)?;
    assert_eq!(vorher, (4, 6, Cent::NULL));
    let sicherung = archiv(&ort)?;
    mit_probekopie(&sicherung, |p| {
        for _ in 0..2 {
            gesperrt(p)?;
            let kopie = Bereich::<Echt>::laden(p)
                .map_err(|e| text(&e))?
                .ok_or("Konto")?;
            let kj = kopie.daten().join("journal.txt");
            assert!(bereichshalt::ist_bereichshalt(p, kopie.daten())?);
            assert_eq!(lage(&kj)?, vorher);
            let mut j = Journal::oeffnen(&kj).map_err(|e| text(&e))?;
            let journal_vorher = fs::read(&kj).map_err(|e| e.to_string())?;
            assert!(
                j.beginne_echtversand(
                    &kopie,
                    &kauf,
                    123,
                    &Brokerdeckung {
                        auszug: &deckung,
                        abgerechnet: Some(Cent(100_000)),
                        nicht_verwendbar: Cent::NULL,
                    },
                    zeit,
                    frist,
                )
                .is_err()
            );
            drop(j);
            assert_eq!(fs::read(&kj).map_err(|e| e.to_string())?, journal_vorher);
            gesperrt(p)?;
        }
        Ok(())
    })?;
    // Quelle unverändert: Halt und offener Rest bleiben.
    assert!(bereichshalt::ist_bereichshalt(&d, b.daten())?);
    assert_eq!(lage(&pfad)?, vorher);
    Ok(())
}
