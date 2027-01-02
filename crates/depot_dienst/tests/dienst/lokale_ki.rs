use super::*;
#[cfg(not(windows))]
use depot_journal::{Journal, NachrichtBeleg};

const AKTION: &str = "/neuroschlopf/lokal";
#[cfg(not(windows))]
const AUFGABEN_AKTION: &str = "/aufgaben/lokale-ki";
const TEIL: &str = "/teil/neuroschlopf-lokal";

#[test]
fn lokale_ki_startet_beim_lesen_und_mit_fremdem_token_nichts() -> Result<(), String> {
    let aufrufe = Arc::new(AtomicU32::new(0));
    let beobachter = Arc::clone(&aufrufe);
    let starter: Starter = Box::new(move |_, _| {
        beobachter.fetch_add(1, Ordering::SeqCst);
        Command::new("unbenutzt")
    });
    let d = Dienst::neu(ordner()?, TOKEN.into(), starter, leeres_lagebild());
    let zeit = donnerstag(10, 0)?;
    assert!(!get(&d, "/neuroschlopf", zeit).contains("Lokale KI einschalten"));
    let aufgaben = get(&d, "/aufgaben", zeit);
    assert!(aufgaben.contains("/einrichtung#ki-betrieb"));
    assert!(!aufgaben.contains(r#"action="/aufgaben/lokale-ki""#));
    let einrichtung = get(&d, "/einrichtung", zeit);
    assert_eq!(
        einrichtung
            .matches(r#"action="/aufgaben/lokale-ki""#)
            .count(),
        2
    );
    assert!(!einrichtung.contains("Lerntextvergleich (S4)"));
    // Vertrag der bisherigen Aufgabenformulare, einschließlich Reihenfolge und Token.
    let mut namen = Vec::new();
    for formular in einrichtung
        .split(r#"<form method="post" action="/aufgaben/lokale-ki">"#)
        .skip(1)
    {
        let (felder, _) = formular.split_once("</form>").ok_or("Formularende fehlt")?;
        namen.push(
            felder
                .split(r#" name=""#)
                .skip(1)
                .filter_map(|s| s.split_once('"').map(|(name, _)| name))
                .collect::<Vec<_>>(),
        );
        assert!(felder.contains(&format!(r#"name="t" value="{TOKEN}""#)));
        if felder.contains(r#"name="strompreis""#) {
            assert!(felder.contains(r#"name="aktion" value="strompreis""#));
        } else {
            assert!(felder.contains(r#"name="aktion" value="s4-an""#));
            assert!(felder.contains(r#"name="aktion" value="abend""#));
            assert!(felder.contains(if cfg!(windows) {
                r#"name="aktion" value="aus""#
            } else {
                r#"name="aktion" value="an""#
            }));
        }
    }
    assert_eq!(
        namen,
        [
            vec!["t", "aktion", "aktion", "aktion"],
            vec!["t", "strompreis", "aktion"]
        ]
    );
    assert!(einrichtung.contains(if cfg!(windows) {
        "Lokale KI ausschalten"
    } else {
        "Lokale KI einschalten"
    }));
    assert!(!aufgaben.contains("Lokales KI-Modell einrichten"));
    let status = get(&d, TEIL, zeit);
    assert!(status.contains("Noch keine lokale Analyse verfügbar."));
    assert!(status.contains("Lerntextvergleich · ausgeschaltet"));
    assert!(!status.contains("(S4)"));
    let falsch = formular_post(AKTION, "t=fremd&aktion=analyse");
    assert!(text(&behandle(&d, &Attrappe::default(), &falsch, zeit)).starts_with("HTTP/1.1 403"));
    assert_eq!(aufrufe.load(Ordering::SeqCst), 0);
    Ok(())
}

#[cfg(not(windows))]
fn warten(wurzel: &Path) -> Result<String, String> {
    let pfad = wurzel.join("daten/lokale-ki/letzter-ausgang.txt");
    let start = std::time::Instant::now();
    loop {
        if let Ok(s) = std::fs::read_to_string(&pfad) {
            return Ok(s);
        }
        if start.elapsed() >= std::time::Duration::from_secs(8) {
            return Err("Kein interner Laufabschluss".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[cfg(not(windows))]
fn post(d: &Dienst, zeit: Zeitpunkt, f: &str) {
    let pfad = if matches!(f, "aktion=starten" | "aktion=gpu-aus") {
        AKTION
    } else {
        AUFGABEN_AKTION
    };
    let a = formular_post(pfad, &format!("t={TOKEN}&{f}"));
    assert!(text(&behandle(d, &Attrappe::default(), &a, zeit)).starts_with("HTTP/1.1 303"));
}

#[cfg(not(windows))]
fn testmeldungen(wurzel: &Path, zeit: Zeitpunkt, titel: &[&str]) -> Result<(), String> {
    let pfad = wurzel.join("daten/journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    for (index, titel) in titel.iter().enumerate() {
        let meldung = format!("{titel} | https://example.org/titel{index}");
        j.belege_nachricht(&NachrichtBeleg::neu(
            "tagesschau",
            zeit,
            meldung.as_bytes(),
            zeit,
            &meldung,
        )?)
        .map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn angenommener_lauf(
    modus: &'static str,
    titel: &[&str],
) -> Result<(Dienst, Zeitpunkt, PathBuf), String> {
    let wurzel = ordner()?;
    let zeit = donnerstag(10, 0)?;
    testmeldungen(&wurzel, zeit, titel)?;
    let ort = wurzel.clone();
    let starter: Starter = Box::new(move |art, _| {
        let mut c = Command::new("sh");
        if art == Art::LokaleKi {
            c.env("PROBE_ORT", &ort).env("PROBE_MODUS", modus).args(["-c", r#"
                antwort() {
                    printf '%s' '{"lade_ns":123000000,"antwort":"{\"analyse\":[],\"meldungen\":[{\"nr\":1,\"art\":\"unternehmen\",\"isin\":\"DE0005557508\",\"richtung\":\"positiv\"}]}"}'
                }
                case "$1" in
                    laufzeit) printf '%s' '{"laufzeit":"v1.2.3","rueckfall":"v1.2.2"}' ;;
                    versionsprobe)
                        if [ "$PROBE_MODUS:$2" = "rueckfall:v1.2.3" ] || [ "$PROBE_MODUS:$2" = "restprozess:v1.2.3" ]; then
                            printf '%s' '{"fehler":"installation"}'
                        elif [ -f "$PROBE_ORT/server-bereit" ]; then
                            printf '%s' '{}'
                        else
                            printf '%s' '{"fehler":"offline"}'
                        fi ;;
                    aktivieren) printf '%s' "$2" > "$PROBE_ORT/version-aktiv"; printf '%s' '{}' ;;
                    modellholen) case "$PROBE_MODUS" in
                        downloadfrist|integritaet|port) printf '{"fehler":"%s"}' "$PROBE_MODUS" ;;
                        ladehitze) : > "$PROBE_ORT/rechnet"; exec sleep 45 ;;
                        ladeabbruch) : > "$PROBE_ORT/laufend"; exec sleep 45 ;;
                        *) printf '%s' '{}' ;; esac ;;
                    modellpruefen) case "$PROBE_MODUS" in
                        portfrist|listenfrist|kopierfrist|probefrist)
                            printf '{"fehler":"%s"}' "$PROBE_MODUS" ;;
                        *) printf '%s' '{"modell":"depotschlopf-analyse:a","quelle":"qwen3:8b-q4_K_M"}' ;;
                        esac ;;
                    server)
                        [ "$DEPOTSCHLOPF_P40" = GPU-12345678-1234-1234-1234-123456789abc ] || exit 2
                        [ "$DEPOTSCHLOPF_OLLAMA_PORT" = 11435 ] || exit 2
                        : > "$PROBE_ORT/server-gestartet"
                        : > "$PROBE_ORT/server-bereit"
                        cat >/dev/null
                        rm "$PROBE_ORT/server-bereit"
                        case "$PROBE_MODUS" in restprozess|stopp|beides|teilabschluss) exit 1 ;; esac ;;
                    temperatur)
                        test ! -f "$PROBE_ORT/kalt" || PROBE_MODUS=normal
                        case "$PROBE_MODUS" in
                            sensor) printf '%s' '{"karten":[]}' ;;
                            heiss) printf '%s' '{"karten":[{"grad":61,"stopp":70}]}' ;;
                            *)
                                grad=53
                                if [ -f "$PROBE_ORT/rechnet" ] && [ ! -f "$PROBE_ORT/kalt" ]; then grad=70; fi
                                printf '{"karten":[{"grad":%s,"stopp":70,"watt":147,"luefter":39}]}' "$grad" ;;
                        esac ;;
                    gpu) if [ "$PROBE_MODUS" = gpu ]; then printf '%s' '{"frei_mib":1024}'; else printf '%s' '{"frei_mib":19000,"p40":"GPU-12345678-1234-1234-1234-123456789abc"}'; fi ;;
                    analyse|weiter|sparsam|sparfolge)
                        echo "$1" >> "$PROBE_ORT/paketmodi"
                        cat >/dev/null
                        case "$PROBE_MODUS:$1" in
                            teilabschluss:*)
                                printf '%s' '{"antwort":"{\"analyse\":[],\"meldungen\":['
                                komma=''
                                for nr in 1 2 3 4 5 6 7 8 9 10; do
                                    printf '%s' "$komma" '{\"nr\":' "$nr" ',\"art\":\"markt\",\"isin\":null,\"richtung\":\"offen\"}'
                                    komma=','
                                done
                                printf '%s' ']}"}' ;;
                            hitze:analyse)
                                if [ -f "$PROBE_ORT/kalt" ]; then antwort; else
                                    : > "$PROBE_ORT/rechnet"; exec sleep 45
                                fi ;;
                            ram:analyse|ramkaputt:analyse|ramkaputt:sparsam) printf '%s' '{"fehler":"speicher"}' ;;
                            meldungsformat:analyse)
                                if [ -f "$PROBE_ORT/klein" ]; then antwort; else
                                    : > "$PROBE_ORT/klein"; printf '%s' '{"fehler":"meldungsformat"}'
                                fi ;;
                            kontext:analyse)
                                if [ -f "$PROBE_ORT/klein" ]; then antwort; else
                                    : > "$PROBE_ORT/klein"; printf '%s' '{"fehler":"kontext"}'
                                fi ;;
                            abbruch:analyse)
                                if [ -f "$PROBE_ORT/klein" ]; then
                                    : > "$PROBE_ORT/laufend"; exec sleep 45
                                else
                                    : > "$PROBE_ORT/klein"; printf '%s' '{"fehler":"kontext"}'
                                fi ;;
                            einzel:analyse) printf '%s' '{"fehler":"kontext"}' ;;
                            stopp:analyse|beides:analyse|timeout:analyse) printf '%s' '{"fehler":"frist"}' ;;
                            *) antwort ;;
                        esac ;;
                    status) [ "$PROBE_MODUS" != beides ] || exit 1; printf '%s' '{"entladen":true}' ;;
                    *) exit 2 ;;
                esac
            "#, "lokale-ki"]);
        }
        c
    });
    let d = Dienst::neu(wurzel.clone(), TOKEN.into(), starter, leeres_lagebild());
    lokal_ohne_gpu_dienst(&d, zeit);
    assert!(!get(&d, "/aufgaben", zeit).contains("Lokales KI-Modell einrichten"));
    assert!(!get(&d, TEIL, zeit).contains("Modell speichern"));
    post(&d, zeit, "aktion=starten");
    Ok((d, zeit, wurzel))
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_analysiert_eine_meldung_bewahrt_beleg_und_entlaedt() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("normal", &["Telekom hebt Ausblick"])?;
    let text = warten(&wurzel)?;
    assert!(text.contains("1 Belege ausgewertet"));
    for pfad in [TEIL, "/aufgaben/betriebsstand.txt"] {
        let s = get(&d, pfad, zeit);
        assert!(s.contains("Ollama-Ladezeit · 123 ms"));
        assert!(!s.contains("GPU-12345678"));
    }
    let html = get(&d, TEIL, zeit);
    assert!(html.contains("DE0005557508"));
    assert!(html.contains("Telekom hebt Ausblick"));
    assert!(html.contains("qwen3:8b-q4_K_M"));
    assert!(!html.contains("ollama pull"));
    assert!(!wurzel.join("daten/lokale-ki/aktives-modell.txt").exists());
    assert!(wurzel.join("server-gestartet").exists());
    assert!(!wurzel.join("server-bereit").exists());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn sparpakete_nutzen_dasselbe_modell_bis_zum_abschluss() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("ram", &["Erste Meldung", "Zweite Meldung"])?;
    let ausgang = warten(&wurzel)?;
    assert!(ausgang.contains("2 Belege ausgewertet"), "{ausgang}");
    let modi = fs::read_to_string(wurzel.join("paketmodi")).map_err(|e| e.to_string())?;
    assert_eq!(
        modi.lines().collect::<Vec<_>>(),
        ["analyse", "sparfolge", "sparsam"]
    );
    assert!(!wurzel.join("daten/lokale-ki/aktives-modell.txt").exists());
    let spaeter = Zeitpunkt::aus_sekunden(zeit.sekunden().saturating_add(600)).ok_or("Zeit")?;
    for pfad in [TEIL, "/aufgaben/betriebsstand.txt"] {
        assert!(get(&d, pfad, spaeter).contains("Erster Lauf · 2 ausgewertet · 0 offen"));
    }
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_wechselt_bei_speicherfehler_den_kontext() -> Result<(), String> {
    let (_, _, wurzel) = angenommener_lauf("ram", &["Meldung"])?;
    assert!(warten(&wurzel)?.contains("1 Belege ausgewertet"));
    let p = std::fs::read_to_string(wurzel.join("daten/lokale-ki/steuerung.json"))
        .map_err(|e| e.to_string())?;
    assert!(p.contains("\"sparsam\":true"));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_haelt_bei_wiederholtem_speicherfehler_alle_belege_offen() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("ramkaputt", &["Meldung"])?;
    assert!(warten(&wurzel)?.contains("Arbeitsspeicher oder VRAM reicht"));
    assert!(get(&d, TEIL, zeit).contains("Noch keine lokale Analyse verfügbar."));
    assert!(!wurzel.join("daten/lokale-ki/aktives-modell.txt").exists());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_teilt_bei_kontextgrenze_und_markiert_einzelgrenzen() -> Result<(), String> {
    for grund in ["kontext", "meldungsformat"] {
        let (_, _, wurzel) = angenommener_lauf(grund, &["Erste Meldung", "Zweite Meldung"])?;
        assert!(warten(&wurzel)?.contains("2 Belege ausgewertet"));
        let modi = std::fs::read_to_string(wurzel.join("paketmodi")).map_err(|e| e.to_string())?;
        assert_eq!(
            modi.lines().collect::<Vec<_>>(),
            ["analyse", "weiter", "analyse"]
        );
    }
    let (d, zeit, wurzel) = angenommener_lauf("einzel", &["Meldung"])?;
    assert!(warten(&wurzel)?.contains("0 Belege ausgewertet, 1 übersprungen"));
    assert!(!wurzel.join("daten/lokale-ki/durchsatz.txt").exists());
    assert!(get(&d, TEIL, zeit).contains("Noch keine lokale Analyse verfügbar."));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_aus_beendet_lauf_und_bewahrt_fertiges_paket() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("abbruch", &["Erste Meldung", "Zweite Meldung"])?;
    let start = std::time::Instant::now();
    while !wurzel.join("laufend").exists() {
        if start.elapsed() >= std::time::Duration::from_secs(8) {
            return Err(get(&d, TEIL, zeit));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    post(&d, zeit, "aktion=aus");
    assert!(warten(&wurzel)?.contains("1 Belege ausgewertet"));
    assert!(!wurzel.join("server-bereit").exists());
    let neu = Dienst::neu(
        wurzel,
        TOKEN.into(),
        Box::new(|_, _| Command::new("unbenutzt")),
        leeres_lagebild(),
    );
    assert!(get(&neu, "/aufgaben", zeit).contains("Lokale KI ist ausgeschaltet."));
    assert!(get(&neu, TEIL, zeit).contains("Letzte Belegauswertung"));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_verschiebt_bei_belegter_gpu() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("gpu", &["Meldung"])?;
    assert!(warten(&wurzel)?.contains("GPU belegt"));
    assert!(get(&d, TEIL, zeit).contains("Noch keine lokale Analyse verfügbar."));
    assert!(!wurzel.join("server-gestartet").exists());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_nutzt_rueckfall_und_haelt_timeout_offen() -> Result<(), String> {
    let (_, _, wurzel) = angenommener_lauf("rueckfall", &["Meldung"])?;
    assert!(warten(&wurzel)?.contains("1 Belege ausgewertet"));
    let version =
        std::fs::read_to_string(wurzel.join("version-aktiv")).map_err(|e| e.to_string())?;
    assert_eq!(version, "v1.2.2");
    let (d, zeit, wurzel) = angenommener_lauf("timeout", &["Meldung"])?;
    let meldung = warten(&wurzel)?;
    assert!(meldung.contains("Zeitgrenze beim Bearbeiten eines Pakets erreicht."));
    assert!(meldung.contains("Das offene Paket bleibt für den nächsten Lauf vorgemerkt."));
    assert!(get(&d, TEIL, zeit).contains("Noch keine lokale Analyse verfügbar."));
    Ok(())
}

#[test]
fn lokale_ki_takt_uebernimmt_aus_und_bewahrt_den_post_vertrag() -> Result<(), String> {
    let wurzel = ordner()?;
    let ordner = wurzel.join("daten/lokale-ki");
    std::fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let pfad = ordner.join("steuerung.json");
    let alt = r#"{"an":false,"sparsam":true,"sperre_bis":123,"abend":"2026-12-10"}"#;
    std::fs::write(&pfad, alt).map_err(|e| e.to_string())?;
    let d = Dienst::neu(
        wurzel,
        TOKEN.into(),
        Box::new(|_, _| Command::new("unbenutzt")),
        leeres_lagebild(),
    );
    let zeit = donnerstag(10, 0)?;
    let senden = |ziel, token, aktion| {
        let post = formular_post(ziel, &format!("t={token}&aktion={aktion}"));
        text(&behandle(&d, &Attrappe::default(), &post, zeit))
    };
    let lesen = || std::fs::read_to_string(&pfad).map_err(|e| e.to_string());
    let seite = get(&d, "/aufgaben", zeit);
    assert!(seite.contains("Lokale KI ist ausgeschaltet."));
    assert!(seite.contains("Bei offenen Belegen alle 30 Minuten"));
    assert!(senden("/aufgaben/lokale-ki", "falsch", "abend").contains("403"));
    assert!(senden(AKTION, TOKEN, "abend").contains("303"));
    assert_eq!(lesen()?, alt);
    let antwort = senden("/aufgaben/lokale-ki", TOKEN, "abend");
    assert!(antwort.contains("303") && antwort.contains("/einrichtung#ki-betrieb"));
    assert!(get(&d, "/einrichtung", zeit).contains(r#"name="aktion" value="takt""#));
    assert!(get(&d, TEIL, zeit).contains("Einmal nach Börsenschluss"));
    assert!(senden("/aufgaben/lokale-ki", TOKEN, "takt").contains("303"));
    let neu = lesen()?;
    for feld in [
        r#""nur_abends":false"#,
        r#""an":false"#,
        r#""sparsam":true"#,
        r#""sperre_bis":123"#,
        "2026-12-10",
    ] {
        assert!(neu.contains(feld), "{neu}");
    }
    std::fs::write(&pfad, "defekt").map_err(|e| e.to_string())?;
    let fehler = get(&d, "/einrichtung", zeit);
    assert!(fehler.contains("steuerung.json und Leserechte prüfen"));
    assert!(!fehler.contains(r#"action="/aufgaben/lokale-ki""#));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_meldet_vorbereitungsschritt_und_bewahrt_belege() -> Result<(), String> {
    for (code, schritt) in [
        ("portfrist", "Ollama-Ports"),
        ("listenfrist", "Modellliste"),
        ("kopierfrist", "Modellkopie"),
        ("downloadfrist", "Herunterladen des Modells"),
        ("probefrist", "Test des Modells"),
        ("integritaet", "Die Prüfsumme der lokalen KI stimmt nicht."),
        ("port", "Port 11435 ist durch einen anderen Prozess belegt."),
    ] {
        let (_, _, wurzel) = angenommener_lauf(code, &["Meldung"])?;
        let text = warten(&wurzel)?;
        assert!(text.contains(schritt), "{code}: {text}");
        assert!(text.contains("0 Belege ausgewertet, 0 übersprungen. 1 offen."));
        assert!(!wurzel.join("version-aktiv").exists());
    }
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_startet_ohne_temperaturreserve_kein_modell() -> Result<(), String> {
    for (modus, hinweis) in [
        ("sensor", "Temperatur nicht verlässlich"),
        ("heiss", "Kühlpause"),
    ] {
        let (d, zeit, wurzel) = angenommener_lauf(modus, &["Meldung"])?;
        assert!(warten(&wurzel)?.contains(hinweis));
        assert!(!wurzel.join("server-gestartet").exists());
        assert!(get(&d, TEIL, zeit).contains(hinweis));
    }
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn lokale_ki_stoppt_beim_rechnen_und_holt_nach_abkuehlung_nach() -> Result<(), String> {
    let (d, zeit, wurzel) = angenommener_lauf("hitze", &["Meldung"])?;
    let ausgang = warten(&wurzel)?;
    assert!(ausgang.contains("Kühlpause") && ausgang.contains("1 offen"));
    let bilanz = std::fs::read_to_string(wurzel.join("daten/lokale-ki/laufbilanz.txt"))
        .map_err(|e| e.to_string())?;
    // Die Kühlpause beim Einzelbeleg ist kein Messwert für die Paketgröße.
    assert_eq!(bilanz.split_whitespace().nth(3), Some("10"));
    assert!(wurzel.join("rechnet").exists());
    assert!(!wurzel.join("server-bereit").exists());
    for pfad in [TEIL, "/aufgaben/betriebsstand.txt"] {
        let s = get(&d, pfad, zeit);
        assert!(
            s.contains("Spitzen im Lauf · 70 °C")
                && s.contains("147 W")
                && s.contains("Lüfter-Soll 39 %"),
            "{pfad}"
        );
    }
    std::fs::write(wurzel.join("kalt"), "").map_err(|e| e.to_string())?;
    std::fs::remove_file(wurzel.join("daten/lokale-ki/letzter-ausgang.txt"))
        .map_err(|e| e.to_string())?;
    post(&d, donnerstag(10, 30)?, "aktion=starten");
    assert!(warten(&wurzel)?.contains("1 Belege ausgewertet"));
    assert!(!get(&d, TEIL, donnerstag(10, 31)?).contains("Kühlpause"));
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn abbruch_und_hitze_stoppen_auch_den_modelltransfer() -> Result<(), String> {
    let (_, _, wurzel) = angenommener_lauf("ladehitze", &["Meldung"])?;
    let ausgang = warten(&wurzel)?;
    assert!(
        ausgang.contains("Kühlpause") && ausgang.contains("1 offen"),
        "{ausgang}"
    );
    assert!(!wurzel.join("server-bereit").exists());

    let (d, zeit, wurzel) = angenommener_lauf("ladeabbruch", &["Meldung"])?;
    let start = std::time::Instant::now();
    while !wurzel.join("laufend").exists() {
        if start.elapsed() >= std::time::Duration::from_secs(8) {
            return Err(get(&d, TEIL, zeit));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    post(&d, zeit, "aktion=aus");
    let ausgang = warten(&wurzel)?;
    assert!(
        ausgang.contains("abgebrochen") && ausgang.contains("1 offen"),
        "{ausgang}"
    );
    assert!(!wurzel.join("server-bereit").exists());
    assert!(!wurzel.join("version-aktiv").exists());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn zwanzig_gespeicherte_belege_trotz_abbaufehler() -> Result<(), String> {
    let titel = (1..=20)
        .map(|nr| format!("Unternehmen {nr} veröffentlicht Quartalsbericht"))
        .collect::<Vec<_>>();
    let titel = titel.iter().map(String::as_str).collect::<Vec<_>>();
    let (d, zeit, wurzel) = angenommener_lauf("teilabschluss", &titel)?;
    let text = warten(&wurzel)?;
    assert!(
        text.contains("20 Belege ausgewertet, 0 übersprungen. 0 offen."),
        "{text}"
    );
    let statistik = wurzel.join("daten/lokale-ki/durchsatz.txt");
    let eintrag = std::fs::read_to_string(&statistik).map_err(|e| e.to_string())?;
    assert_eq!(eintrag.lines().count(), 1);
    assert!(eintrag.starts_with(&format!("{} 20 0 ", zeit.sekunden())));
    for pfad in [TEIL, "/aufgaben/betriebsstand.txt"] {
        let s = get(&d, pfad, zeit);
        assert!(
            s.contains("Technischer Laufabschluss")
                && s.contains("Aufseher hat den Abschluss nicht bestätigt"),
            "{pfad}"
        );
        assert!(
            s.contains("Letzte Belegauswertung") && s.contains("20 Belege ausgewertet · "),
            "{pfad}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(statistik).map_err(|e| e.to_string())?,
        eintrag
    );
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn analysefehler_bleibt_bei_fehlendem_prozessende_sichtbar() -> Result<(), String> {
    for modus in ["stopp", "beides"] {
        let (dienst, zeit, wurzel) = angenommener_lauf(modus, &["Meldung"])?;
        let text = warten(&wurzel)?;
        assert!(
            text.contains("Zeitgrenze beim Bearbeiten eines Pakets erreicht."),
            "{text}"
        );
        assert!(text.contains("Ollama-Prozessbaums"), "{text}");
        assert_eq!(text.contains("Entladen und Ende"), modus == "beides");
        assert!(!text.contains("vorigen Laufs") && !text.contains("Kein eigenes Modell"));
        assert!(text.contains("0 Belege ausgewertet") && text.contains("1 offen"));
        assert!(!wurzel.join("daten/lokale-ki/durchsatz.txt").exists());
        let export = get(&dienst, "/aufgaben/betriebsstand.txt", zeit);
        assert!(export.contains("Zeitgrenze beim Bearbeiten eines Pakets erreicht."));
        assert!(export.contains("Aufseher hat den Abschluss nicht bestätigt"));
    }
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn keine_ersatzversion_bei_unbestaetigtem_prozessende() -> Result<(), String> {
    let (_, _, wurzel) = angenommener_lauf("restprozess", &["Meldung"])?;
    let ausgang = warten(&wurzel)?;
    assert!(
        ausgang.contains("Aufseher hat den Abschluss nicht bestätigt")
            && ausgang.contains("1 offen")
    );
    assert!(ausgang.contains("Das Ende des Ollama-Prozessbaums ist nicht bestätigt."));
    assert!(!ausgang.contains("Kein eigenes Modell"), "{ausgang}");
    assert!(!wurzel.join("version-aktiv").exists());
    Ok(())
}

#[cfg(not(windows))]
fn lokal_ohne_gpu_dienst(d: &Dienst, zeit: Zeitpunkt) {
    post(d, zeit, "aktion=gpu-aus");
    post(d, zeit, "aktion=an");
}

#[test]
fn tentakel_nur_mit_token_und_aus_bleibt_gespeichert() -> Result<(), String> {
    let pfad = ordner()?;
    let neu = || {
        Dienst::neu(
            pfad.clone(),
            TOKEN.into(),
            Box::new(|_, _| Command::new("unbenutzt")),
            leeres_lagebild(),
        )
    };
    let d = neu();
    let zeit = donnerstag(10, 0)?;
    let aus = |token: &str| {
        let a = formular_post(AKTION, &format!("t={token}&aktion=gpu-aus"));
        text(&behandle(&d, &Attrappe::default(), &a, zeit))
    };
    assert!(get(&d, "/einrichtung", zeit).contains("TENTAKEL Ausschalten"));
    assert!(!aus("fremd").starts_with("HTTP/1.1 303"));
    assert!(get(&d, "/einrichtung", zeit).contains("TENTAKEL Ausschalten"));
    assert!(aus(TOKEN).contains("/einrichtung#tentakel"));
    let neu = neu();
    assert!(get(&neu, "/einrichtung", zeit).contains("TENTAKEL Einschalten"));
    assert!(get(&neu, TEIL, zeit).contains("glas grau"));
    Ok(())
}

#[test]
fn strompreis_ist_nur_eine_lokale_rechengroesse() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = Dienst::neu(
        wurzel.clone(),
        TOKEN.into(),
        Box::new(|_, _| Command::new("unbenutzt")),
        leeres_lagebild(),
    );
    let zeit = donnerstag(10, 0)?;
    let anfrage = |preis: &str| {
        let a = formular_post(
            "/aufgaben/lokale-ki",
            &format!("t={TOKEN}&aktion=strompreis&strompreis={preis}"),
        );
        text(&behandle(&d, &Attrappe::default(), &a, zeit))
    };
    assert!(anfrage("33%2C75").starts_with("HTTP/1.1 303"));
    assert!(get(&d, "/einrichtung", zeit).contains(r#"value="33,75""#));
    assert!(anfrage("12.345").starts_with("HTTP/1.1 409"));
    assert!(get(&d, "/einrichtung", zeit).contains(r#"value="33,75""#));
    assert!(anfrage("").starts_with("HTTP/1.1 303"));
    assert!(!wurzel.join("daten/lokale-ki/steuerung.json").exists());
    Ok(())
}
