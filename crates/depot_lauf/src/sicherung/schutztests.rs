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
/// kein stiller Verlust von Halt, Füllung oder Reserve. Der Echtstand ist ein
/// fester Abzug aus dem echten Schreibweg (beginne_echtversand, gleiche_echt_ab:
/// Kauf 10 Stück, ABC 4 zu 96,00 EUR mit 0,50 EUR gefüllt, Order offen), damit
/// depot_lauf keine weiteren Abhängigkeiten braucht (#2385).
const ECHT_JOURNAL: &str = r"10;277cd26269b17f0a01f2d37944a7b625b839c8e433f0a1c7b8de229fc619ca67;journal-v2
14;17a263c7e77167a3583e96010e224af4b34c2beb97e907ca9534282ef1151cfa;topf;A;100000;
103;140172cab38e285d2197d4d125840f4cc01b0798606ec7edefef75e4187ef5c7;beobachtung;2026-11-02;echt-start-v1;7b55b57bd7c636cf0f7cd102b98fb67a165ffdb7679ecd13c9b9717e3bde8dd1;0
144;dc7df53695915ff8043a796f6cf39ecec1dfef26ac7ba3c6886cf0ccc959a1d2;echt-versand;U61723;1;2026-11-02T10:00:00Z;2026-11-02T10:01:00Z;e1-96c6e9bbdfd126f776cd8e22;conid=123;1;A;IE00B4L5Y983;Kauf;10;9600;Umschichtung
88;65a7eab1823bad837fbef1785c3d3412648316f48d3ac5ad3a03480d4e9027df;beobachtung;2026-11-02;echt-fuellungen-v3;1;4711;ABC;IBIS;2026-11-02T10:00:00Z;4;9600;50
140;27fdee671246194a6d7d50c33bd070dfa5f02fbbb58959adcfef04395715b09b;echt-abgleich;e1-96c6e9bbdfd126f776cd8e22;123;ref=2026-11-02T10:00:00Z;abgleich;1;4711;offen;61550;4;ABC,IBIS,2026-11-02T10:00:00Z,4,9600,50
";
const ECHT_VERMERK: &str = r"vermerk-v1;916;27fdee671246194a6d7d50c33bd070dfa5f02fbbb58959adcfef04395715b09b;0
";
const ECHT_KONTOART: &str = r"echt-gateway-kontoart-v1;U61723;2026-11-02T10:00:00Z;CASH
";

#[test]
fn offene_echtorder_ueberlebt_sicherung_ruecksicherung_und_zwei_neustarts() -> Result<(), String> {
    let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
    let text = |e: &dyn std::fmt::Debug| format!("{e:?}");
    let ort = quelle()?;
    let d = ort.projekt().join("daten");
    let b = Bereich::<Echt>::laden(&d)
        .map_err(|e| text(&e))?
        .ok_or("Konto")?;
    let pfad = b.daten().join("journal.txt");
    fs::write(b.daten().join("gateway-kontoart.txt"), ECHT_KONTOART).map_err(|e| e.to_string())?;
    fs::write(&pfad, ECHT_JOURNAL).map_err(|e| e.to_string())?;
    fs::write(pfad.with_extension("vermerk"), ECHT_VERMERK).map_err(|e| e.to_string())?;
    // Verlusthalt vor der Sicherung, wie ihn #882 bei offenem Rest setzt.
    bereichshalt::setzen(b.daten())?;
    let lage = |pfad: &Path| {
        let j = Journal::oeffnen(pfad).map_err(|e| text(&e))?;
        let a = j.stand().auftrag(1).ok_or("Lage")?;
        let offen = j.stand().offene_auftraege().count();
        let reserve = j.stand().echte_reserve("U61723")?.ok_or("Reserve")?;
        Ok::<_, String>((
            a.gefuellt(),
            a.offen_stueck(),
            offen,
            format!("{reserve:?}"),
        ))
    };
    let vorher = lage(&pfad)?;
    assert_eq!(vorher, (4, 6, 1, "Cent(0)".to_owned()));
    let sicherung = archiv(&ort)?;
    mit_probekopie(&sicherung, |p| {
        for _ in 0..2 {
            gesperrt(p)?;
            let kopie = Bereich::<Echt>::laden(p)
                .map_err(|e| text(&e))?
                .ok_or("Konto")?;
            let kj = kopie.daten().join("journal.txt");
            let journal_vorher = fs::read(&kj).map_err(|e| e.to_string())?;
            assert!(bereichshalt::ist_bereichshalt(p, kopie.daten())?);
            // Kein Kauf: jede Echtübergabe prüft zuerst diese Sperre.
            assert!(bereichshalt::pruefe(p, kopie.daten()).is_err());
            assert_eq!(lage(&kj)?, vorher);
            assert_eq!(fs::read(&kj).map_err(|e| e.to_string())?, journal_vorher);
        }
        Ok(())
    })?;
    // Quelle unverändert: Halt und offener Rest bleiben.
    assert!(bereichshalt::ist_bereichshalt(&d, b.daten())?);
    assert_eq!(lage(&pfad)?, vorher);
    Ok(())
}

#[cfg(test)]
mod prozessprobe {
    use super::{
        Bereich, ECHT_JOURNAL, ECHT_KONTOART, ECHT_VERMERK, Echt, Journal, PROBEN, Path, archiv,
        baum, bereichshalt, fs, gesperrt, mit_probekopie, quelle,
    };
    const RUHEND: [&str; 5] = [
        "erstfreigabe-probe.txt",
        "echt-abnahme-v1.txt",
        "leseabgleich.txt",
        "echt-schalter.txt",
        "postausgang/offen.json",
    ];

    fn pruefe_prozessstand(p: &Path) -> Result<(), String> {
        gesperrt(p)?;
        assert!(bereichshalt::nothalt_aktiv(p)?);
        assert!(p.join(baum::E3).is_file() && p.join(baum::SPERRE).is_file());
        for name in RUHEND {
            assert!(
                !p.join("echt")
                    .join(name)
                    .try_exists()
                    .map_err(|e| e.to_string())?
            );
            assert!(p.join("echt/ruhend").join(name).is_file());
        }
        let b = Bereich::<Echt>::laden(p)
            .map_err(|e| format!("{e:?}"))?
            .ok_or("Konto")?;
        assert!(bereichshalt::ist_bereichshalt(p, b.daten())?);
        let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(|e| format!("{e:?}"))?;
        let a = j.stand().auftrag(1).ok_or("Auftrag")?;
        assert_eq!(
            (
                a.gefuellt(),
                a.offen_stueck(),
                j.stand().offene_auftraege().count()
            ),
            (4, 6, 1)
        );
        Ok(())
    }

    // Beide Kinder öffnen dieselbe temporäre Rücksicherung. Kein Dienst, kein Gateway.
    #[test]
    fn r05_zwei_prozesse() -> Result<(), String> {
        const KIND: &str = "DEPOTSCHLOPF_R05_TESTKIND";
        const BELEG: &str = "R05 Sperre und Rest geprüft";
        let fehler = |e: std::io::Error| e.to_string();
        if let Some(kennung) = std::env::var_os(KIND) {
            let p = std::env::current_dir().map_err(fehler)?;
            assert_eq!(p.file_name(), Some(kennung.as_os_str()));
            assert!(p.join(baum::SPERRE).is_file());
            pruefe_prozessstand(&p)?;
            println!("{BELEG}");
            return Ok(());
        }

        let _probe = PROBEN.lock().map_err(|e| e.to_string())?;
        let ort = quelle()?;
        let d = ort.projekt().join("daten");
        let b = Bereich::<Echt>::laden(&d)
            .map_err(|e| format!("{e:?}"))?
            .ok_or("Konto")?;
        for (name, wert) in [
            ("journal.txt", ECHT_JOURNAL),
            ("journal.vermerk", ECHT_VERMERK),
            ("gateway-kontoart.txt", ECHT_KONTOART),
        ] {
            fs::write(b.daten().join(name), wert).map_err(fehler)?;
        }
        bereichshalt::setzen(b.daten())?;
        bereichshalt::nothalt(&d)?;
        fs::create_dir_all(d.join("echt/postausgang")).map_err(fehler)?;
        for name in [
            "erstfreigabe-probe.txt",
            "echt-abnahme-v1.txt",
            "postausgang/offen.json",
        ] {
            fs::write(d.join("echt").join(name), name).map_err(fehler)?;
        }
        let sicherung = archiv(&ort)?;
        mit_probekopie(&sicherung, |p| {
            for lauf in 1..=2 {
                let aus = std::process::Command::new(std::env::current_exe().map_err(fehler)?)
                    .args([
                        "--exact",
                        "sicherung::schutztests::prozessprobe::r05_zwei_prozesse",
                        "--nocapture",
                    ])
                    .current_dir(p)
                    .env(KIND, p.file_name().ok_or("Probe ohne Ordnernamen")?)
                    .output()
                    .map_err(fehler)?;
                // Ein falscher Testfilter liefert auch bei null Tests Exitcode 0.
                let text = String::from_utf8_lossy(&aus.stdout);
                assert!(
                    aus.status.success() && text.contains(BELEG),
                    "Prozess {lauf}: {text} {}",
                    String::from_utf8_lossy(&aus.stderr)
                );
                for name in [
                    "journal.txt",
                    "journal.vermerk",
                    "not-halt",
                    "halt-generation.txt",
                    "echt/journal.txt",
                    "echt/journal.vermerk",
                ] {
                    assert_eq!(
                        fs::read(p.join(name)).map_err(fehler)?,
                        fs::read(d.join(name)).map_err(fehler)?,
                        "{name}"
                    );
                }
                for name in RUHEND {
                    assert_eq!(
                        fs::read(p.join("echt/ruhend").join(name)).map_err(fehler)?,
                        fs::read(d.join("echt").join(name)).map_err(fehler)?,
                        "{name}"
                    );
                }
            }
            Ok(())
        })?;
        assert_eq!(Bereich::<Echt>::ruecksicherung_offen(&d), Ok(false));
        Ok(())
    }
}
