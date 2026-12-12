use ring::signature::{EcdsaKeyPair, KeyPair as _, Signature};

use super::*;
use crate::freigaben::{
    ORIGIN, RP_ID,
    webauthn::tests::{authentifikatordaten, clientdaten_fuer, schluessel, signiere},
};

const KONTO: &str = "U123";
const ZUFALL: [u8; 32] = [2; 32];

fn zugang(id: &[u8], zaehler: u32) -> Result<(Zugang<Schluessel>, EcdsaKeyPair), &'static str> {
    let privat = schluessel().map_err(|_| "Schlüsselpaar")?;
    let punkt = privat
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| "Öffentlicher Schlüssel")?;
    Ok((
        Zugang {
            id: id.into(),
            schluessel: Schluessel::Es256(punkt),
            zaehler,
        },
        privat,
    ))
}

struct Signiert {
    clientdaten: String,
    authentifikatordaten: Vec<u8>,
    signatur: Signature,
}

impl Signiert {
    fn neu(
        privat: &EcdsaKeyPair,
        challenge: &[u8; 32],
        zaehler: u32,
    ) -> Result<Self, &'static str> {
        let clientdaten = clientdaten_fuer("webauthn.get", ORIGIN, challenge);
        let authentifikatordaten = authentifikatordaten(RP_ID.as_bytes(), 0x05, zaehler);
        let signatur = signiere(privat, clientdaten.as_bytes(), &authentifikatordaten)
            .map_err(|_| "Signatur")?;
        Ok(Self {
            clientdaten,
            authentifikatordaten,
            signatur,
        })
    }

    fn nachweis<'a>(&'a self, id: &'a [u8]) -> Nachweis<'a> {
        Nachweis {
            id,
            clientdaten: self.clientdaten.as_bytes(),
            authentifikatordaten: &self.authentifikatordaten,
            signatur: self.signatur.as_ref(),
        }
    }
}

#[test]
fn importierter_zaehler_und_rsa_schluessel_ueberstehen_den_kanonischen_rundlauf()
-> Result<(), &'static str> {
    let rs256 = Schluessel::rs256(&[0xa5; 256], &[1, 0, 1]).ok_or("Öffentlicher RSA-Schlüssel")?;
    let register = Schluesselregister::ersteinrichtung(
        KONTO,
        Verfahren::Sicherheitsschluessel,
        Zugang {
            id: b"a".to_vec(),
            schluessel: rs256,
            zaehler: 11,
        },
        3,
    )
    .ok_or("Register")?;
    let text = register.als_text();
    let gelesen = Schluesselregister::lesen(&text, KONTO).ok_or("Lesen des Registers")?;
    assert_eq!(gelesen.als_text(), text);
    assert_eq!(gelesen.abdruck(), register.abdruck());
    let (eingetragen, erster) = gelesen.historisch(b"a").ok_or("Historischer Eintrag")?;
    assert_eq!(erster, 3);
    assert_eq!(eingetragen.zaehler, 11);
    assert!(matches!(eingetragen.schluessel, Schluessel::Rs256 { .. }));
    assert!(Schluesselregister::lesen(&text, "U124").is_none());
    for ungueltig in [
        text.replace("generation=1", "generation=01"),
        text.replace(
            "aktiv;sicherheitsschluessel;3;11",
            "aktiv;sicherheitsschluessel;12;11",
        ),
        text.replace("aktiv;", "widerrufen;"),
        text.trim_end().to_owned(),
    ] {
        assert!(Schluesselregister::lesen(&ungueltig, KONTO).is_none());
    }
    Ok(())
}

#[test]
fn wechsel_bindet_alt_und_neu_und_erhaelt_je_schluessel_den_zaehler() -> Result<(), &'static str> {
    let (a, privat_a) = zugang(b"a", 0)?;
    let (b, privat_b) = zugang(b"b", 0)?;
    let mut register = Schluesselregister::ersteinrichtung(KONTO, Verfahren::Plattform, a, 0)
        .ok_or("Erste Einrichtung")?;
    let wechsel = Wechsel::Hinzufuegen(Verfahren::Sicherheitsschluessel, &b);
    let challenges = register
        .wechsel_challenges(wechsel, b"a", &ZUFALL)
        .ok_or("Wechselanfrage")?;
    let challenge_b = challenges
        .neuer_schluessel
        .ok_or("Anfrage für neuen Schlüssel")?;
    let freigabe = Signiert::neu(&privat_a, &challenges.bestaetigen, 1)?;
    let besitz = Signiert::neu(&privat_b, &challenge_b, 2)?;
    let vor = register.als_text();
    let falscher_besitz = Signiert::neu(&privat_b, &challenges.bestaetigen, 2)?;
    for ungueltig in [None, Some(falscher_besitz.nachweis(b"b"))] {
        assert!(
            register
                .wechsle(
                    wechsel,
                    &ZUFALL,
                    &freigabe.nachweis(b"a"),
                    ungueltig.as_ref()
                )
                .is_none()
        );
        assert_eq!(register.als_text(), vor);
    }
    register
        .wechsle(
            wechsel,
            &ZUFALL,
            &freigabe.nachweis(b"a"),
            Some(&besitz.nachweis(b"b")),
        )
        .ok_or("Wechsel")?;
    assert!(
        register
            .wechsle(
                wechsel,
                &ZUFALL,
                &freigabe.nachweis(b"a"),
                Some(&besitz.nachweis(b"b"))
            )
            .is_none()
    );

    let aktion_b = [4; 32];
    let aktion_a = [5; 32];
    let beleg_b = Signiert::neu(&privat_b, &aktion_b, 3)?;
    let beleg_a = Signiert::neu(&privat_a, &aktion_a, 2)?;
    register
        .bestaetige(&aktion_b, &beleg_b.nachweis(b"b"))
        .ok_or("Bestätigung B")?;
    register
        .bestaetige(&aktion_a, &beleg_a.nachweis(b"a"))
        .ok_or("Bestätigung A")?;
    let folgeaktion_b = [6; 32];
    let alter_zaehler_b = Signiert::neu(&privat_b, &folgeaktion_b, 2)?;
    assert!(
        register
            .bestaetige(&folgeaktion_b, &alter_zaehler_b.nachweis(b"b"))
            .is_none()
    );
    let gelesen =
        Schluesselregister::lesen(&register.als_text(), KONTO).ok_or("Gespeicherte Zähler")?;
    let (a_gelesen, _) = gelesen.historisch(b"a").ok_or("Schlüssel A")?;
    let (b_gelesen, _) = gelesen.historisch(b"b").ok_or("Schlüssel B")?;
    assert_eq!(a_gelesen.zaehler, 2);
    assert_eq!(b_gelesen.zaehler, 3);

    let widerruf = Wechsel::Widerrufen(b"a");
    let auftrag = register
        .wechsel_challenges(widerruf, b"b", &ZUFALL)
        .ok_or("Widerrufsanfrage")?;
    let freigabe_b = Signiert::neu(&privat_b, &auftrag.bestaetigen, 4)?;
    register
        .wechsle(widerruf, &ZUFALL, &freigabe_b.nachweis(b"b"), None)
        .ok_or("Widerruf")?;
    assert_eq!(register.aktive().count(), 1);
    assert!(
        register
            .wechsel_challenges(Wechsel::Widerrufen(b"b"), b"b", &ZUFALL)
            .is_none()
    );
    let folgeaktion_a = [7; 32];
    let neue_aktion_a = Signiert::neu(&privat_a, &folgeaktion_a, 5)?;
    assert!(
        register
            .bestaetige(&folgeaktion_a, &neue_aktion_a.nachweis(b"a"))
            .is_none()
    );
    let (historisch, erster) = register.historisch(b"a").ok_or("Archivschlüssel")?;
    let mut zum_beleg = historisch.clone();
    zum_beleg.zaehler = erster;
    assert_eq!(
        beleg_a.nachweis(b"a").pruefe(&aktion_a, &zum_beleg),
        Some(2)
    );
    Ok(())
}

#[test]
fn ersatz_ist_an_die_alte_kennung_und_genau_den_neuen_schluessel_gebunden()
-> Result<(), &'static str> {
    let (a, privat_a) = zugang(b"a", 0)?;
    let (b, privat_b) = zugang(b"b", 0)?;
    let (c, _) = zugang(b"c", 0)?;
    let neben = Zugang {
        id: b"neben".to_vec(),
        ..a.clone()
    };
    let mut register = Schluesselregister::ersteinrichtung(KONTO, Verfahren::Plattform, a, 0)
        .ok_or("Erste Einrichtung")?;
    let doppelt = Wechsel::Hinzufuegen(Verfahren::Sicherheitsschluessel, &neben);
    assert!(
        register
            .wechsel_challenges(doppelt, b"a", &ZUFALL)
            .is_none()
    );
    let wechsel_b = Wechsel::Ersetzen {
        bisher: b"a",
        verfahren: Verfahren::Sicherheitsschluessel,
        neu: &b,
    };
    let wechsel_c = Wechsel::Ersetzen {
        bisher: b"a",
        verfahren: Verfahren::Sicherheitsschluessel,
        neu: &c,
    };
    let challenges = register
        .wechsel_challenges(wechsel_b, b"a", &ZUFALL)
        .ok_or("Wechselanfrage")?;
    let challenge_b = challenges.neuer_schluessel.ok_or("Anfrage für Ersatz")?;
    let freigabe = Signiert::neu(&privat_a, &challenges.bestaetigen, 1)?;
    let besitz = Signiert::neu(&privat_b, &challenge_b, 1)?;
    assert!(
        register
            .wechsle(
                wechsel_c,
                &ZUFALL,
                &freigabe.nachweis(b"a"),
                Some(&besitz.nachweis(b"c"))
            )
            .is_none()
    );
    register
        .wechsle(
            wechsel_b,
            &ZUFALL,
            &freigabe.nachweis(b"a"),
            Some(&besitz.nachweis(b"b")),
        )
        .ok_or("Ersatz")?;
    assert_eq!(
        register
            .aktive()
            .map(|(_, z)| z.id.as_slice())
            .collect::<Vec<_>>(),
        vec![b"b".as_slice()]
    );
    assert!(register.historisch(b"a").is_some());
    Ok(())
}
