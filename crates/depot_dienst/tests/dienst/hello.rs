use super::*;
use ring::{digest, rand::SystemRandom, signature, signature::KeyPair as _};
use std::fmt::Write as _;

const LOKALER_HOST: &str = "localhost:47410";
const LOKALE_HERKUNFT: &str = "http://localhost:47410";
const SEITE: &str = "/echt/windows-hello";
const SKRIPT: &str = "/app.js";
const ANFRAGE: &str = "/echt/windows-hello/anfrage";
const ANTWORT: &str = "/echt/windows-hello/antwort";
const FIDO2_ANFRAGE: &str = "/echt/sicherheitsschluessel/anfrage";
const FIDO2_ANTWORT: &str = "/echt/sicherheitsschluessel/antwort";
const TESTKENNUNG: [u8; 2] = [0xfa, 0xce];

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

fn test_hex(bytes: &[u8]) -> String {
    let mut text = String::new();
    for wert in bytes {
        let _ = write!(text, "{wert:02x}");
    }
    text
}

fn webauthn_challenge(antwort: &[u8]) -> Result<String, String> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let antwort = text(antwort);
    let (_, json) = some(antwort.split_once("\r\n\r\n"), "JSON-Antwort")?;
    let daten = depot_kern::json::lies(json).map_err(|e| format!("{e:?}"))?;
    let hex = some(
        daten
            .feld("challenge")
            .and_then(depot_kern::json::Json::text),
        "Challenge",
    )?;
    assert_eq!(hex.len(), 64);
    let mut base64url = String::new();
    for block in hex.as_bytes().chunks(6) {
        let lesbar = std::str::from_utf8(block).map_err(|e| e.to_string())?;
        let wert = u32::from_str_radix(lesbar, 16).map_err(|e| e.to_string())?;
        let (wert, zeichen) = if block.len() == 6 {
            (wert, 4)
        } else {
            (wert << 8, 3)
        };
        for verschiebung in [18, 12, 6, 0].into_iter().take(zeichen) {
            let index = usize::try_from((wert >> verschiebung) & 63).map_err(|e| e.to_string())?;
            base64url.push(char::from(*some(ALPHABET.get(index), "Base64url")?));
        }
    }
    Ok(base64url)
}

fn test_registrierung(anfrage: &[u8], flags: u8) -> Result<String, String> {
    let challenge = webauthn_challenge(anfrage)?;
    let client = format!(
        r#"{{"type":"webauthn.create","origin":"{LOKALE_HERKUNFT}","challenge":"{challenge}"}}"#
    );
    let zufall = SystemRandom::new();
    let algorithmus = &signature::ECDSA_P256_SHA256_ASN1_SIGNING;
    let pkcs8 =
        signature::EcdsaKeyPair::generate_pkcs8(algorithmus, &zufall).map_err(|e| e.to_string())?;
    let schluessel = signature::EcdsaKeyPair::from_pkcs8(algorithmus, pkcs8.as_ref(), &zufall)
        .map_err(|e| e.to_string())?;
    let (_, koordinaten) = some(
        schluessel.public_key().as_ref().split_first(),
        "P-256-Punkt",
    )?;
    let (x, y) = some(koordinaten.split_at_checked(32), "P-256-Koordinaten")?;

    let mut daten = digest::digest(&digest::SHA256, b"localhost")
        .as_ref()
        .to_vec();
    daten.push(flags);
    daten.extend_from_slice(&0_u32.to_be_bytes());
    daten.extend_from_slice(&[0; 16]); // AAGUID
    daten.extend_from_slice(&[0, 2]);
    daten.extend_from_slice(&TESTKENNUNG);
    // COSE: EC2, ES256, P-256 und die beiden 32-Byte-Koordinaten.
    daten.extend_from_slice(b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20");
    daten.extend_from_slice(x);
    daten.extend_from_slice(b"\x22\x58\x20");
    daten.extend_from_slice(y);
    let mut attestierung = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
    attestierung.push(u8::try_from(daten.len()).map_err(|e| e.to_string())?);
    attestierung.extend_from_slice(&daten);
    Ok(format!(
        "t={TOKEN}&clientdaten={}&kennung={}&attestierung={}",
        test_hex(client.as_bytes()),
        test_hex(&TESTKENNUNG),
        test_hex(&attestierung)
    ))
}

#[test]
fn sicherheitsschluessel_verlangt_uv_und_bleibt_eine_eigene_lokale_probe() -> Result<(), String> {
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
    for pfad in [FIDO2_ANFRAGE, FIDO2_ANTWORT] {
        assert_eq!(status(&post(pfad, HERKUNFT, &tokenfeld))?, 403);
        assert_eq!(status(&post(pfad, LOKALE_HERKUNFT, "t=falsch"))?, 403);
    }

    let anfrage = post(FIDO2_ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    assert_eq!(status(&anfrage)?, 200);
    let ohne_uv = test_registrierung(&anfrage, 0x41)?;
    assert_eq!(
        status(&post(FIDO2_ANTWORT, LOKALE_HERKUNFT, &ohne_uv))?,
        409
    );

    let fido2 = post(FIDO2_ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    let hello = post(ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    assert_eq!(status(&fido2)?, 200);
    assert_eq!(status(&hello)?, 200);
    let mit_uv = test_registrierung(&fido2, 0x45)?;
    assert_eq!(status(&post(ANTWORT, LOKALE_HERKUNFT, &mit_uv))?, 409);
    assert_eq!(status(&post(FIDO2_ANTWORT, LOKALE_HERKUNFT, &mit_uv))?, 200);
    assert_eq!(status(&post(FIDO2_ANTWORT, LOKALE_HERKUNFT, &mit_uv))?, 409);

    let fido2 = post(FIDO2_ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    let hello = post(ANFRAGE, LOKALE_HERKUNFT, &tokenfeld);
    assert!(text(&fido2).contains(r#""art":"bestaetigen","challenge":"#));
    assert!(text(&fido2).contains(r#""kennung":"face""#));
    assert!(text(&hello).contains(r#""art":"registrieren""#));
    assert!(!d.wurzel.join("daten/echt").exists());
    assert!(!d.wurzel.join("daten/journal.txt").exists());
    assert!(wartend(&d).is_empty());
    Ok(())
}
