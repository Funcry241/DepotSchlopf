use super::*;
use std::fs;

fn aktion(d: &Dienst, name: &str) -> [(String, String); 3] {
    let a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
    [
        ("t".into(), "lokal".into()),
        ("aktion".into(), name.into()),
        ("lauf".into(), a.nacht.status().1.into()),
    ]
}

#[test]
fn sofortfehler_erhaelt_frist_und_nachttakt() -> Result<(), String> {
    let zeit = Zeitpunkt::neu(Datum::neu(2027, 1, 1).ok_or("Tag")?, 1, 0, 0).ok_or("Zeit")?;
    for grund in [
        "Papierjournal geändert",
        "Dienst aktiv",
        "GPU belegt",
        "30 Minuten Kühlpause",
        "stopp",
        "startfehler",
    ] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let plan = ort.join("daten/lokale-ki/nachtvergleich-v1");
        let frist = zeit.sekunden();
        crate::werkbank::schreibe_ganz(&plan, &format!("{frist}\nEin weiterer Versuch"))
            .map_err(|_| "Plan")?;
        let modus = if grund == "startfehler" {
            "startfehler"
        } else {
            "jetzt"
        };
        let d = probedienst(&ort, modus);
        let datei = ort.join(if grund == "stopp" { "stopp" } else { "grund" });
        fs::write(&datei, grund).map_err(|e| e.to_string())?;
        let klick = aktion(&d, "qwen4-jetzt");
        post(&d, &klick, zeit, false);
        if grund == "stopp" {
            assert!(nacht::Plan::laden(&ort.join("daten")).geplant());
            post(&d, &aktion(&d, "nacht-stopp"), zeit, false);
        }
        warte_auf_ruhe(&d)?;
        let stand = fs::read_to_string(&plan).map_err(|e| e.to_string())?;
        assert!(
            stand.starts_with(&format!("{frist}\n")),
            "{grund} · {stand}"
        );
        assert!(
            stand.contains(match grund {
                "stopp" => "abgebrochen",
                "startfehler" => "nicht starten",
                _ => grund,
            }),
            "{stand}"
        );
        assert!(post(&d, &klick, zeit, false).starts_with(b"HTTP/1.1 409"));
        drop(d);
        fs::remove_file(datei).map_err(|e| e.to_string())?;
        let neu = probedienst(&ort, "nacht");
        nacht::takt(
            &neu,
            Zeitpunkt::aus_sekunden(frist.saturating_sub(1)).ok_or("Frist")?,
        );
        assert!(nacht::Plan::laden(&ort.join("daten")).geplant());
        nacht::takt(&neu, zeit);
        warte_auf_ruhe(&neu)?;
        assert!(inhalt(&neu, zeit).contains("20 % schneller"));
        assert!(!nacht::Plan::laden(&ort.join("daten")).geplant());
        fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[test]
fn ohne_plan_und_nach_abwahl_kein_neuer_auftrag() -> Result<(), String> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let daten = ort.join("daten");
    fs::create_dir_all(daten.join("lokal/qwen4-messung/modelle")).map_err(|e| e.to_string())?;
    let d = probedienst(&ort, "jetzt");
    let zeit = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Zeit")?;
    fs::write(ort.join("grund"), "GPU belegt").map_err(|e| e.to_string())?;
    let html = einrichtung(&d);
    assert!(html.contains("bis zu 25 Minuten") && html.contains("Papierjournal"));
    let klick = aktion(&d, "qwen4-jetzt");
    d.sperre().neustart = true;
    assert!(post(&d, &klick, zeit, false).starts_with(b"HTTP/1.1 409"));
    d.sperre().neustart = false;
    post(&d, &klick, zeit, false);
    warte_auf_ruhe(&d)?;
    assert!(!nacht::Plan::laden(&daten).geplant());
    let plan = aktion(&d, "nacht-plan");
    post(&d, &plan, zeit, false);
    assert!(nacht::Plan::laden(&daten).geplant());
    post(&d, &aktion(&d, "nacht-stopp"), zeit, false);
    assert!(post(&d, &plan, zeit, false).starts_with(b"HTTP/1.1 409"));
    post(&d, &aktion(&d, "qwen4-jetzt"), zeit, false);
    warte_auf_ruhe(&d)?;
    assert!(!nacht::Plan::laden(&daten).geplant());
    assert_eq!(
        fs::read_to_string(ort.join("starts")).map_err(|e| e.to_string())?,
        "jetzt\njetzt\n"
    );
    fs::remove_dir_all(ort).map_err(|e| e.to_string())
}

#[test]
fn sofortversuch_verbraucht_keinen_nachtversuch() -> Result<(), String> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let daten = ort.join("daten");
    let planpfad = daten.join("lokale-ki/nachtvergleich-v1");
    crate::werkbank::schreibe_ganz(&planpfad, "0\nWartet")?;
    fs::write(ort.join("grund"), "Papierjournal geändert").map_err(|e| e.to_string())?;
    let zeit = Zeitpunkt::neu(Datum::neu(2027, 1, 1).ok_or("Tag")?, 1, 0, 0).ok_or("Zeit")?;
    let d = probedienst(&ort, "jetzt");
    post(&d, &aktion(&d, "qwen4-jetzt"), zeit, false);
    warte_auf_ruhe(&d)?;
    assert!(
        fs::read_to_string(&planpfad)
            .map_err(|e| e.to_string())?
            .starts_with("0\n")
    );
    drop(d);
    let nacht = probedienst(&ort, "nacht");
    nacht::takt(&nacht, zeit);
    warte_auf_ruhe(&nacht)?;
    let status = fs::read_to_string(&planpfad).map_err(|e| e.to_string())?;
    assert!(status.contains("Ein weiterer Versuch"));
    let spaeter = Zeitpunkt::neu(
        crate::jetzt()
            .and_then(Zeitpunkt::datum)
            .and_then(|tag| tag.plus_tage(2))
            .ok_or("Tag")?,
        1,
        0,
        0,
    )
    .ok_or("Zeit")?;
    nacht::takt(&nacht, spaeter);
    warte_auf_ruhe(&nacht)?;
    assert!(!nacht::Plan::laden(&daten).geplant());
    fs::remove_dir_all(ort).map_err(|e| e.to_string())
}
