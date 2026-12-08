use super::super::{Probe, hex_text, lies_hex};
use super::*;
use ring::{rand::SystemRandom, signature::KeyPair as _};

const CHALLENGE: [u8; 32] = [7; 32];
pub(in crate::hello) const KENNUNG: &[u8] = b"e3-test-kennung";

// Öffentlicher RSA-Testvektor mit Exponent 65537. Die Signatur betrifft nur
// die unten festgelegte WebAuthn-Anfrage mit CHALLENGE und Zähler 1.
const RSA_MODULUS: &str = concat!(
    "ebfbfc1a2548baf93a3a72bb09ee424e029233bb97447089ef5340e0ab40f1d7",
    "6b09ac082dd1fef23cd16c61b4fabd5c1ce6176c07d5e18d6908991cd57fa89e",
    "b8e2c585671a95ee1afbe27f016e18a120a298760a5a6a7245c5a3fde630b3d0",
    "e178529faa2dbc4633a74a29c546ad834550cba2d33708e4098715b3e55cff02",
    "0c36cbd0892078cb99d8e2e56192a2c29e02ff8536ab608b6e73a08787324bb3",
    "b7e2243199296efe5ab7f4c7dde3b4e4b011f5f9b73b60372dd66f5a33e64707",
    "16c9c6a47f71be2796b4fc65725d96a7f6f8ca152f888f543f2b868228d3e0b9",
    "16a98e7c5099839ba2a40d37320eea3b3eaf6960f5c603d68a4b1012cb8218cf",
);
const RSA_SIGNATUR: &str = concat!(
    "17c05f838e51bdecf2e5364f081ac7bfd3f7a80a19b998f39924110afb5e9238",
    "892728aa300a34fc50bcdb80d3f443eb12721764f6e0fd431e89ecc181de2914",
    "0d4536a866f1f1a1eedb5aa3677950e4725fed269ce52b2c17b0baf474e7b7b4",
    "fd21ec1cef5209cf1da50b33181ff29b24081846d3b482782c09c34e31f71f21",
    "a8dcdd5304dccfda7e813e8b770c7927fc80db347cfa1e1c47eaaf95f579b92c",
    "9a966bf0930107c7ea91dcf2770c0b476bb47bed3eb79885fa1ab4026dcf13a8",
    "e1df8d14c7764270802d82f41c6b1a6c9f4c1d4f1c72b2e70bb51ce425e808ae",
    "b7dfeb16fcd0018597df6419d6a2d29472282c68c85a29e8f17e1420b8799bcb",
);

pub(in crate::hello) fn clientdaten_fuer(art: &str, origin: &str, challenge: &[u8; 32]) -> String {
    let challenge = base64url(challenge).unwrap_or_default();
    format!(
        r#"{{"type":"{art}","origin":"{origin}","challenge":"{challenge}","crossOrigin":false}}"#
    )
}

fn clientdaten(art: &str, origin: &str) -> String {
    clientdaten_fuer(art, origin, &CHALLENGE)
}

pub(in crate::hello) fn schluessel() -> Result<signature::EcdsaKeyPair, ring::error::Unspecified> {
    let zufall = SystemRandom::new();
    let algorithmus = &signature::ECDSA_P256_SHA256_ASN1_SIGNING;
    let pkcs8 = signature::EcdsaKeyPair::generate_pkcs8(algorithmus, &zufall)?;
    Ok(signature::EcdsaKeyPair::from_pkcs8(
        algorithmus,
        pkcs8.as_ref(),
        &zufall,
    )?)
}

pub(in crate::hello) fn authentifikatordaten(rp: &[u8], flags: u8, zaehler: u32) -> Vec<u8> {
    let mut daten = digest::digest(&digest::SHA256, rp).as_ref().to_vec();
    daten.push(flags);
    daten.extend_from_slice(&zaehler.to_be_bytes());
    daten
}

pub(in crate::hello) fn attestierung(
    schluessel: &signature::EcdsaKeyPair,
    rp: &[u8],
    flags: u8,
    zaehler: u32,
) -> Result<Vec<u8>, &'static str> {
    attestierung_mit_kennung(schluessel, rp, flags, zaehler, KENNUNG)
}

pub(in crate::hello) fn attestierung_mit_kennung(
    schluessel: &signature::EcdsaKeyPair,
    rp: &[u8],
    flags: u8,
    zaehler: u32,
    kennung: &[u8],
) -> Result<Vec<u8>, &'static str> {
    let mut daten = authentifikatordaten(rp, flags, zaehler);
    let punkt = schluessel.public_key().as_ref();
    daten.extend_from_slice(&[0; 16]);
    daten.extend_from_slice(
        &u16::try_from(kennung.len())
            .map_err(|_| "Kennung")?
            .to_be_bytes(),
    );
    daten.extend_from_slice(kennung);
    daten.extend_from_slice(b"\xa5\x01\x02\x03\x26\x20\x01\x21\x58\x20");
    daten.extend_from_slice(punkt.get(1..33).ok_or("X")?);
    daten.extend_from_slice(b"\x22\x58\x20");
    daten.extend_from_slice(punkt.get(33..).ok_or("Y")?);
    let mut objekt = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x58".to_vec();
    objekt.push(u8::try_from(daten.len()).map_err(|_| "Auth-Daten")?);
    objekt.extend_from_slice(&daten);
    Ok(objekt)
}

pub(in crate::hello) fn signiere(
    schluessel: &signature::EcdsaKeyPair,
    clientdaten: &[u8],
    authdaten: &[u8],
) -> Result<signature::Signature, ring::error::Unspecified> {
    let hash = digest::digest(&digest::SHA256, clientdaten);
    let mut nachricht = authdaten.to_vec();
    nachricht.extend_from_slice(hash.as_ref());
    schluessel.sign(&SystemRandom::new(), &nachricht)
}

#[test]
fn challenge_hat_websafe_kodierung_ohne_padding() {
    let bytes = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31,
    ];
    assert_eq!(
        base64url(&bytes).as_deref(),
        Some("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8"),
    );
}

#[test]
fn nimmt_nur_passende_registrierung_an() -> Result<(), &'static str> {
    let schluessel = schluessel().map_err(|_| "Testschlüssel")?;
    let daten = clientdaten("webauthn.create", ORIGIN);
    let objekt = attestierung(&schluessel, RP_ID, UP | UV | AT, 0)?;
    let pruefe =
        |client: &str, a: &[u8], id: &[u8]| registriere(&CHALLENGE, client.as_bytes(), a, id);
    let zugang = pruefe(&daten, &objekt, KENNUNG).ok_or("Registrierung")?;
    assert_eq!(zugang.id.as_slice(), KENNUNG);
    assert_eq!(
        zugang.schluessel.as_slice(),
        schluessel.public_key().as_ref()
    );
    assert_eq!(zugang.zaehler, 0);

    for client in [
        clientdaten("webauthn.get", ORIGIN),
        clientdaten("webauthn.create", "http://127.0.0.1:47410"),
        daten.replace("false", "true"),
        daten.replace('{', "{\"type\":\"webauthn.create\","),
    ] {
        assert!(pruefe(&client, &objekt, KENNUNG).is_none());
    }
    for flags in [UP | AT, UV | AT, UP | UV | AT | 0x08, UP | UV | AT | 0x10] {
        let objekt = attestierung(&schluessel, RP_ID, flags, 0)?;
        assert!(pruefe(&daten, &objekt, KENNUNG).is_none());
    }
    assert!(
        pruefe(
            &daten,
            &attestierung(&schluessel, b"anders", UP | UV | AT, 0)?,
            KENNUNG
        )
        .is_none()
    );
    assert!(pruefe(&daten, &objekt, b"andere Kennung").is_none());
    let mut zu_lang = objekt;
    zu_lang.push(0);
    assert!(pruefe(&daten, &zu_lang, KENNUNG).is_none());
    Ok(())
}

#[test]
fn akzeptiert_nur_gebundene_signaturen_und_passende_zaehler() -> Result<(), &'static str> {
    let schluessel = schluessel().map_err(|_| "Testschlüssel")?;
    let mut zugang = registriere(
        &CHALLENGE,
        clientdaten("webauthn.create", ORIGIN).as_bytes(),
        &attestierung(&schluessel, RP_ID, UP | UV | AT, 0)?,
        KENNUNG,
    )
    .ok_or("Registrierung")?;
    let client = clientdaten("webauthn.get", ORIGIN);
    let pruefe = |daten: &[u8], z: &Zugang| -> Result<Option<u32>, &'static str> {
        let signatur = signiere(&schluessel, client.as_bytes(), daten).map_err(|_| "Signatur")?;
        Ok(bestaetige(
            &CHALLENGE,
            client.as_bytes(),
            daten,
            signatur.as_ref(),
            KENNUNG,
            z,
        ))
    };
    let daten = authentifikatordaten(RP_ID, UP | UV, 1);
    assert_eq!(pruefe(&daten, &zugang)?, Some(1));
    let ohne_zaehler = authentifikatordaten(RP_ID, UP | UV, 0);
    assert_eq!(pruefe(&ohne_zaehler, &zugang)?, Some(0));
    zugang.zaehler = 1;
    assert_eq!(pruefe(&daten, &zugang)?, None);
    assert_eq!(pruefe(&ohne_zaehler, &zugang)?, None);
    for flags in [UP, UV, UP | UV | 0x08, UP | UV | AT] {
        assert_eq!(
            pruefe(&authentifikatordaten(RP_ID, flags, 2), &zugang)?,
            None
        );
    }
    assert_eq!(
        pruefe(&authentifikatordaten(b"anders", UP | UV, 2), &zugang)?,
        None
    );

    let hoeher = authentifikatordaten(RP_ID, UP | UV, 2);
    let signatur = signiere(&schluessel, client.as_bytes(), &hoeher).map_err(|_| "Signatur")?;
    assert_eq!(pruefe(&hoeher, &zugang)?, Some(2));
    for (challenge, client, id) in [
        (&[0; 32], client.clone(), KENNUNG),
        (&CHALLENGE, format!("{client} "), KENNUNG),
        (&CHALLENGE, client, b"fremde Kennung".as_slice()),
    ] {
        assert!(
            bestaetige(
                challenge,
                client.as_bytes(),
                &hoeher,
                signatur.as_ref(),
                id,
                &zugang
            )
            .is_none()
        );
    }
    Ok(())
}

#[test]
fn probe_registriert_und_verbraucht_signierte_anfrage_genau_einmal() -> Result<(), &'static str> {
    let mut probe = Probe::default();
    let schluessel = schluessel().map_err(|_| "Testschlüssel")?;
    let registrieren = probe.anfrage().ok_or("Registrierungsanfrage")?;
    assert!(registrieren.contains("registrieren"));
    let client = clientdaten_fuer(
        "webauthn.create",
        ORIGIN,
        &probe.challenge.ok_or("Challenge")?,
    );
    let attestierung = attestierung(&schluessel, RP_ID, UP | UV | AT, 0)?;
    let registrierung = [
        ("t".into(), "test".into()),
        ("clientdaten".into(), hex_text(client.as_bytes())),
        ("attestierung".into(), hex_text(&attestierung)),
        ("kennung".into(), hex_text(KENNUNG)),
    ];
    assert_eq!(probe.antwort(&registrierung), Some(()));
    assert_eq!(probe.antwort(&registrierung), None);

    let bestaetigen = probe.anfrage().ok_or("Bestätigungsanfrage")?;
    assert!(bestaetigen.contains("bestaetigen"));
    let client = clientdaten_fuer("webauthn.get", ORIGIN, &probe.challenge.ok_or("Challenge")?);
    let daten = authentifikatordaten(RP_ID, UP | UV, 1);
    let signatur = signiere(&schluessel, client.as_bytes(), &daten).map_err(|_| "Signatur")?;
    let bestaetigung = [
        ("t".into(), "test".into()),
        ("clientdaten".into(), hex_text(client.as_bytes())),
        ("authentifikatordaten".into(), hex_text(&daten)),
        ("signatur".into(), hex_text(signatur.as_ref())),
        ("kennung".into(), hex_text(KENNUNG)),
    ];
    assert_eq!(probe.antwort(&bestaetigung), Some(()));
    assert_eq!(probe.antwort(&bestaetigung), None);
    assert_eq!(probe.zugang.as_ref().map(|zugang| zugang.zaehler), Some(1));
    assert!(Probe::default().zugang.is_none());
    Ok(())
}

fn rsa_attestierung(modulus: &[u8], algorithmus: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut daten = authentifikatordaten(RP_ID, UP | UV | AT, 0);
    daten.extend_from_slice(&[0; 16]);
    daten.extend_from_slice(
        &u16::try_from(KENNUNG.len())
            .map_err(|_| "Kennung")?
            .to_be_bytes(),
    );
    daten.extend_from_slice(KENNUNG);
    daten.extend_from_slice(b"\xa4\x01\x03\x03"); // COSE-Map mit kty RSA und alg
    daten.extend_from_slice(algorithmus);
    daten.extend_from_slice(b"\x20\x59\x01\x00"); // RSA-Modulus (256 Byte)
    daten.extend_from_slice(modulus);
    daten.extend_from_slice(b"\x21\x43\x01\x00\x01"); // Exponent 65537
    let mut objekt = b"\xa3\x63fmt\x64none\x67attStmt\xa0\x68authData\x59".to_vec();
    objekt.extend_from_slice(
        &u16::try_from(daten.len())
            .map_err(|_| "Auth-Daten")?
            .to_be_bytes(),
    );
    objekt.extend_from_slice(&daten);
    Ok(objekt)
}

#[test]
fn rsa_registrierung_bindet_verfahren_und_verlangt_2048_bit() -> Result<(), &'static str> {
    let mut modulus = lies_hex(RSA_MODULUS, 256).ok_or("RSA-Modulus")?;
    let rs256 = b"\x39\x01\x00";
    let client = clientdaten("webauthn.create", ORIGIN);
    let pruefe = |objekt: &[u8]| registriere_probe(&CHALLENGE, client.as_bytes(), objekt, KENNUNG);
    let objekt = rsa_attestierung(&modulus, rs256)?;
    let zugang = pruefe(&objekt).ok_or("RS256-Registrierung")?;
    assert!(matches!(
        zugang.schluessel,
        Schluessel::Rs256 {
            modulus: ref gespeichert,
            ref exponent,
        } if gespeichert == &modulus && exponent == &[1, 0, 1]
    ));
    assert!(registriere(&CHALLENGE, client.as_bytes(), &objekt, KENNUNG).is_none());
    assert!(pruefe(&rsa_attestierung(&modulus, b"\x26")?).is_none()); // ES256 mit RSA-Schlüssel
    *modulus.first_mut().ok_or("RSA-Modulus")? &= 0x7f;
    assert!(pruefe(&rsa_attestierung(&modulus, rs256)?).is_none());
    Ok(())
}

#[test]
fn probe_bestaetigt_rs256_genau_einmal_und_lehnt_es256_dafuer_ab() -> Result<(), &'static str> {
    let mut probe = Probe {
        challenge: Some(CHALLENGE),
        ..Probe::default()
    };
    let modulus = lies_hex(RSA_MODULUS, 256).ok_or("RSA-Modulus")?;
    let rs_attestierung = rsa_attestierung(&modulus, b"\x39\x01\x00")?;
    let registrierung = [
        ("t".into(), "test".into()),
        (
            "clientdaten".into(),
            hex_text(clientdaten("webauthn.create", ORIGIN).as_bytes()),
        ),
        ("attestierung".into(), hex_text(&rs_attestierung)),
        ("kennung".into(), hex_text(KENNUNG)),
    ];
    assert_eq!(probe.antwort(&registrierung), Some(()));

    let client = clientdaten("webauthn.get", ORIGIN);
    let daten = authentifikatordaten(RP_ID, UP | UV, 1);
    let form = |signatur: &str| {
        [
            ("t".into(), "test".into()),
            ("clientdaten".into(), hex_text(client.as_bytes())),
            ("authentifikatordaten".into(), hex_text(&daten)),
            ("signatur".into(), signatur.into()),
            ("kennung".into(), hex_text(KENNUNG)),
        ]
    };
    let elliptisch = schluessel().map_err(|_| "ES256-Schlüssel")?;
    let es_attestierung = attestierung(&elliptisch, RP_ID, UP | UV | AT, 0)?;
    let es_zugang = registriere(
        &CHALLENGE,
        clientdaten("webauthn.create", ORIGIN).as_bytes(),
        &es_attestierung,
        KENNUNG,
    )
    .ok_or("ES256-Registrierung")?;
    let es_signatur =
        signiere(&elliptisch, client.as_bytes(), &daten).map_err(|_| "ES256-Signatur")?;
    let rsa_signatur = lies_hex(RSA_SIGNATUR, 256).ok_or("RS256-Signatur")?;

    assert!(
        bestaetige(
            &CHALLENGE,
            client.as_bytes(),
            &daten,
            &rsa_signatur,
            KENNUNG,
            &es_zugang,
        )
        .is_none()
    );
    probe.challenge = Some(CHALLENGE);
    assert_eq!(probe.antwort(&form(&hex_text(es_signatur.as_ref()))), None);
    assert!(probe.challenge.is_none());
    probe.challenge = Some(CHALLENGE);
    assert_eq!(probe.antwort(&form(RSA_SIGNATUR)), Some(()));
    assert_eq!(probe.antwort(&form(RSA_SIGNATUR)), None);
    assert_eq!(probe.zugang.as_ref().map(|zugang| zugang.zaehler), Some(1));
    Ok(())
}
