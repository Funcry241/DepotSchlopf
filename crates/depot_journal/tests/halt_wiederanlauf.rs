use depot_journal::bereich::{Bereich, Echt, Papier};
use depot_journal::bereichshalt::{
    Generation, nothalt, papier_angebot, papier_aufheben, probe_beginnen, probe_bestaetigen,
    probe_verwerfen, pruefe, pruefe_gatewaykonten, setzen,
};
use depot_kern::Zeitpunkt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

type Ergebnis = Result<(), Box<dyn std::error::Error>>;

struct Ordner(PathBuf);
impl Ordner {
    fn neu() -> std::io::Result<Self> {
        static NR: AtomicU64 = AtomicU64::new(0);
        let ort = std::env::temp_dir().join(format!(
            "halt-wiederanlauf-{}-{}",
            std::process::id(),
            NR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&ort)?;
        Ok(Self(ort))
    }
}
impl Drop for Ordner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn einrichten(daten: &Path) -> Ergebnis {
    Bereich::<Papier>::einrichten(daten, "DUR4711")?;
    Bereich::<Echt>::einrichten(daten, "U8512")?;
    Ok(())
}
fn beginn(daten: &Path, port: u16) -> Result<Generation, String> {
    probe_beginnen(daten, port)?.ok_or("Aktiver Vorfall erwartet".into())
}
fn gut(daten: &Path, port: u16, konto: &str, zeit: Zeitpunkt) -> Result<(), String> {
    let v = beginn(daten, port)?;
    probe_bestaetigen(daten, Some(&v), port, &[konto.into()], zeit)
}

#[test]
fn beide_ports_nach_selbem_vorfall_echt_bleibt_persistent_getrennt() -> Ergebnis {
    let d = Ordner::neu()?;
    let ort = &d.0;
    let t = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
    let spaeter = Zeitpunkt::lies("2027-01-01T10:00:00Z").ok_or("Zeit")?;
    einrichten(ort)?;
    assert!(probe_beginnen(ort, 4002)?.is_none());
    assert!(pruefe_gatewaykonten(ort, 4002, &["U8512".into()]).is_err());
    probe_bestaetigen(ort, None, 4002, &["DUR4711".into()], t)?;
    assert!(papier_angebot(ort, t)?.is_none());
    gut(ort, 4002, "DUR4711", t)?;
    assert!(papier_angebot(ort, t)?.is_none());
    gut(ort, 4001, "U8512", t)?;
    let alt = papier_angebot(ort, t)?.ok_or("Angebot")?;
    assert!(!format!("{alt:?}").contains("DUR4711"));
    assert!(pruefe_gatewaykonten(ort, 4001, &["DUR4711".into()]).is_err());
    assert!(papier_aufheben(ort, alt.abdruck(), t).is_err());
    gut(ort, 4001, "U8512", t)?;
    assert!(papier_angebot(ort, t)?.is_none());
    gut(ort, 4002, "DUR4711", t)?;
    let neu = papier_angebot(ort, t)?.ok_or("Angebot")?;
    assert_ne!(alt.abdruck(), neu.abdruck());
    papier_aufheben(ort, neu.abdruck(), spaeter)?;
    assert!(papier_aufheben(ort, neu.abdruck(), spaeter).is_err());
    pruefe(ort, ort)?;
    assert!(pruefe(ort, &ort.join("echt")).is_err());
    Ok(())
}

#[test]
fn fehlversuch_und_parallele_veraltete_antwort_geben_nichts_frei() -> Ergebnis {
    let d = Ordner::neu()?;
    let ort = &d.0;
    let t = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
    einrichten(ort)?;
    fs::write(ort.join("not-halt-kontoverwechslung"), "")?;
    assert!(papier_angebot(ort, t)?.is_none());
    let alt = beginn(ort, 4002)?;
    let neu = beginn(ort, 4002)?;
    assert!(probe_bestaetigen(ort, Some(&alt), 4002, &["DUR4711".into()], t).is_err());
    probe_verwerfen(ort, Some(&alt), 4002)?;
    probe_bestaetigen(ort, Some(&neu), 4002, &["DUR4711".into()], t)?;
    gut(ort, 4001, "U8512", t)?;
    let angebot = papier_angebot(ort, t)?.ok_or("Angebot")?;
    for konten in [
        Vec::new(),
        vec!["DU17".into()],
        vec!["DUR4711".into(), "DU17".into()],
    ] {
        let v = beginn(ort, 4002)?;
        assert!(probe_bestaetigen(ort, Some(&v), 4002, &konten, t).is_err());
        assert!(papier_angebot(ort, t)?.is_none());
    }
    let v = beginn(ort, 4002)?;
    probe_verwerfen(ort, Some(&v), 4002)?;
    assert!(probe_bestaetigen(ort, Some(&v), 4002, &["DUR4711".into()], t).is_err());
    assert!(papier_aufheben(ort, angebot.abdruck(), t).is_err());
    gut(ort, 4002, "DUR4711", t)?;
    assert!(papier_angebot(ort, t)?.is_some());
    Bereich::<Papier>::einrichten(ort, "DU17")?;
    Bereich::<Papier>::einrichten(ort, "DUR4711")?;
    assert!(papier_angebot(ort, t)?.is_none());
    assert!(pruefe(ort, ort).is_err());
    Ok(())
}

#[test]
fn gemeinsamer_halt_schuetzt_echt_vor_dem_aufheben_und_belaesst_lokalen_papierhalt() -> Ergebnis {
    let d = Ordner::neu()?;
    let ort = &d.0;
    let t = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
    einrichten(ort)?;
    setzen(ort)?;
    nothalt(ort)?;
    let alt = papier_angebot(ort, t)?.ok_or("Angebot")?;
    nothalt(ort)?;
    assert!(papier_aufheben(ort, alt.abdruck(), t).is_err());
    let neu = papier_angebot(ort, t)?.ok_or("Angebot")?;
    assert_ne!(alt.abdruck(), neu.abdruck());
    // Fehler zwischen positiver Bestätigung und der gesonderten Verriegelung.
    let e3 = ort.join("echt/wiederanlauf-e3.halt");
    fs::create_dir(&e3)?;
    assert!(papier_aufheben(ort, neu.abdruck(), t).is_err());
    assert!(ort.join("not-halt").exists());
    fs::remove_dir(&e3)?;
    papier_aufheben(ort, neu.abdruck(), t)?;
    assert!(e3.is_file() && pruefe(ort, ort).is_err());
    let papier = papier_angebot(ort, t)?.ok_or("Angebot")?;
    assert_eq!(papier.grund(), "Halt im Papierbereich");
    papier_aufheben(ort, papier.abdruck(), t)?;
    pruefe(ort, ort)?;
    assert!(pruefe(ort, &ort.join("echt")).is_err());
    Ok(())
}

#[test]
fn papierhalt_ohne_einrichtung_ist_racefest_und_unabhaengig_von_echt() -> Ergebnis {
    let d = Ordner::neu()?;
    let ort = &d.0;
    let t = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
    assert!(papier_angebot(ort, t)?.is_none());
    assert!(fs::read_dir(ort)?.next().is_none());
    setzen(ort)?;
    let angebot = papier_angebot(ort, t)?.ok_or("Angebot")?;
    let bereit = std::sync::Barrier::new(2);
    let bestaetigen = || {
        bereit.wait();
        papier_aufheben(ort, angebot.abdruck(), t).is_ok()
    };
    let (a, b) = std::thread::scope(|gruppe| {
        let a = gruppe.spawn(bestaetigen);
        let b = bestaetigen();
        (a.join().unwrap_or(false), b)
    });
    assert_ne!(a, b);
    pruefe(ort, ort)?;
    pruefe(ort, &ort.join("echt"))?;
    assert!(!ort.join("echt").exists());
    Ok(())
}

#[test]
fn ohne_echteinrichtung_reicht_papier_ein_eingerichtetes_konto_bleibt_pflicht() -> Ergebnis {
    let d = Ordner::neu()?;
    let ort = &d.0;
    let t = Zeitpunkt::lies("2026-12-01T10:00:00Z").ok_or("Zeit")?;
    Bereich::<Papier>::einrichten(ort, "DUR4711")?;
    assert!(pruefe_gatewaykonten(ort, 4002, &["U8512".into()]).is_err());
    gut(ort, 4002, "DUR4711", t)?;
    let angebot = papier_angebot(ort, t)?.ok_or("Papierangebot")?;
    let zaehler = ort.join("halt-generation.txt");
    let sicherung = ort.join("vorheriger-zaehler");
    fs::rename(&zaehler, &sicherung)?;
    assert!(papier_aufheben(ort, angebot.abdruck(), t).is_err());
    fs::rename(&sicherung, &zaehler)?;
    papier_aufheben(ort, angebot.abdruck(), t)?;
    assert!(!ort.join("echt").exists());
    assert!(pruefe_gatewaykonten(ort, 4002, &["U8512".into()]).is_err());
    gut(ort, 4002, "DUR4711", t)?;
    let vorher = papier_angebot(ort, t)?.ok_or("Papierangebot")?;
    Bereich::<Echt>::einrichten(ort, "U8512")?;
    assert!(papier_aufheben(ort, vorher.abdruck(), t).is_err());
    gut(ort, 4002, "DUR4711", t)?;
    assert!(papier_angebot(ort, t)?.is_none());
    gut(ort, 4001, "U8512", t)?;
    let beide = papier_angebot(ort, t)?.ok_or("Gemeinsames Angebot")?;
    fs::remove_file(ort.join("echt/umgebung.txt"))?;
    assert!(papier_aufheben(ort, beide.abdruck(), t).is_err());
    assert!(papier_angebot(ort, t).is_err());
    assert!(pruefe(ort, ort).is_err());
    Ok(())
}
