use super::*;

const LOKALER_HOST: &str = "localhost:47410";
const LOKALE_HERKUNFT: &str = "http://localhost:47410";
const SEITE: &str = "/echt/windows-hello";
const SKRIPT: &str = "/app.js";
const ANFRAGE: &str = "/echt/windows-hello/anfrage";
const ANTWORT: &str = "/echt/windows-hello/antwort";

fn hello_post(ort: &str, herkunft: &str, rumpf: &str) -> Anfrage {
    anfrage(
        "POST",
        ort,
        &[
            ("Host", LOKALER_HOST),
            ("Origin", herkunft),
            ("Content-Type", "application/x-www-form-urlencoded"),
        ],
        rumpf,
    )
}

#[test]
fn hello_probe_wechselt_von_ip_zu_localhost() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let get = |ort, host| {
        behandle(
            &d,
            &Attrappe::default(),
            &anfrage("GET", ort, &[("Host", host)], ""),
            zeit,
        )
    };
    let umleitung = get(SEITE, HOST);
    assert_eq!(status(&umleitung)?, 303);
    assert!(text(&umleitung).contains("Location: http://localhost:47410/echt/windows-hello\r\n"));
    assert_eq!(status(&get(SEITE, "fremd.invalid:47410"))?, 403);
    let seite = get(SEITE, LOKALER_HOST);
    assert_eq!(status(&seite)?, 200);
    assert!(text(&seite).contains("Mit Windows Hello bestätigen"));
    assert!(text(&seite).contains("src=\"/app.js\""));
    let skript = get(SKRIPT, LOKALER_HOST);
    assert_eq!(status(&skript)?, 200);
    assert!(text(&skript).contains("userVerification: \"required\""));
    assert!(!d.wurzel.join("daten/echt").exists());
    Ok(())
}

#[test]
fn hello_probe_verlangt_lokales_formular_und_bucht_nichts() -> Result<(), String> {
    let d = dienst(ordner()?, true);
    let zeit = donnerstag(12, 0)?;
    let post = |ort, herkunft, rumpf: &str| {
        behandle(
            &d,
            &Attrappe::default(),
            &hello_post(ort, herkunft, rumpf),
            zeit,
        )
    };
    let tokenfeld = format!("t={TOKEN}");
    assert_eq!(status(&post(ANFRAGE, HERKUNFT, &tokenfeld))?, 403);
    assert_eq!(status(&post(ANFRAGE, LOKALE_HERKUNFT, "t=falsch"))?, 403);
    let erste = post(ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    let zweite = post(ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    assert_eq!(status(&erste)?, 200);
    assert_eq!(status(&zweite)?, 200);
    assert!(text(&erste).contains("\"art\":\"registrieren\""));
    let zweite_text = text(&zweite);
    let (_, challenge_json) = some(zweite_text.split_once("\"challenge\":\""), "Challenge")?;
    let challenge = some(challenge_json.split('"').next(), "Challenge-Wert")?;
    assert_eq!(challenge.len(), 64);
    assert!(challenge.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(!text(&erste).contains(challenge));
    let erdacht = format!("{tokenfeld}&clientdaten=00&kennung=01&attestierung=02");
    assert_eq!(status(&post(ANTWORT, LOKALE_HERKUNFT, &erdacht))?, 409);
    assert_eq!(status(&post(ANTWORT, LOKALE_HERKUNFT, &erdacht))?, 409);
    for pfad in ["/echt/halt-aufheben", "/echt/ki-einstellungen"] {
        assert_eq!(status(&post(pfad, LOKALE_HERKUNFT, &tokenfeld))?, 409);
    }
    assert!(!d.wurzel.join("daten/echt").exists());
    assert!(wartend(&d).is_empty());
    Ok(())
}
