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
