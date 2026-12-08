use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::{bereichshalt, ki_einstellungen};
use depot_kern::{
    abdruck::sha256_hex,
    json::{self, Json},
};
use ring::signature::EcdsaKeyPair;

use super::super::RP_ID;
use super::super::lies_hex;
use super::super::webauthn::tests::{
    KENNUNG, attestierung_mit_kennung, authentifikatordaten, clientdaten_fuer, schluessel, signiere,
};
use super::*;

struct Testordner(PathBuf);

impl Drop for Testordner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn testprogramm(d: &Dienst) -> Result<beleg::Programm, Fehler> {
    let commit =
        fs::read_to_string(d.wurzel.join("test-programm.txt")).map_err(|_| Fehler::Programm)?;
    Ok(beleg::Programm {
        commit,
        beleg: "b".repeat(64),
        festschreibung: "c".repeat(64),
    })
}

fn feld(name: &str, wert: &str) -> (String, String) {
    (name.into(), wert.into())
}

fn json_antwort(antwort: Vec<u8>) -> Result<Json, String> {
    let antwort = String::from_utf8(antwort).map_err(|e| e.to_string())?;
    let (_, rumpf) = antwort.split_once("\r\n\r\n").ok_or("HTTP-Rumpf fehlt")?;
    json::lies(rumpf)
}

fn challenge_aus(antwort: &Json) -> Result<[u8; 32], String> {
    let text = antwort
        .feld("challenge")
        .and_then(Json::text)
        .ok_or("Challenge fehlt")?;
    lies_hex(text, 32)
        .and_then(|bytes| bytes.try_into().ok())
        .ok_or_else(|| "Challenge ungültig".into())
}

fn anfrage(
    d: &Dienst,
    felder: &[(String, String)],
    art: &str,
    verfahren: Verfahren,
) -> Result<[u8; 32], String> {
    let antwort = verarbeite_json(d, ANFRAGE, felder)?;
    assert_eq!(antwort.feld("art").and_then(Json::text), Some(art));
    assert_eq!(
        antwort.feld("verfahren").and_then(Json::text),
        Some(verfahren.kennung())
    );
    challenge_aus(&antwort)
}

fn verarbeite_json(d: &Dienst, pfad: &str, felder: &[(String, String)]) -> Result<Json, String> {
    json_antwort(budget_post(d, pfad, felder, testprogramm).map_err(|e| format!("{e:?}"))?)
}

fn assertion_felder(
    schluessel: &EcdsaKeyPair,
    kennung: &[u8],
    challenge: &[u8; 32],
    zaehler: u32,
) -> Result<Vec<(String, String)>, String> {
    let client = clientdaten_fuer("webauthn.get", ORIGIN, challenge);
    let authentifikator = authentifikatordaten(RP_ID.as_bytes(), 0x05, zaehler);
    let signatur = signiere(schluessel, client.as_bytes(), &authentifikator)
        .map_err(|_| "Testsignatur fehlt")?;
    Ok(vec![
        feld("kennung", &hex_text(kennung)),
        feld("clientdaten", &hex_text(client.as_bytes())),
        feld("authentifikatordaten", &hex_text(&authentifikator)),
        feld("signatur", &hex_text(signatur.as_ref())),
    ])
}

fn bestaetigung(
    schluessel: &EcdsaKeyPair,
    kennung: &[u8],
    challenge: &[u8; 32],
    zaehler: u32,
) -> Result<Vec<(String, String)>, String> {
    let mut felder = vec![feld("t", "test-token")];
    felder.extend(assertion_felder(schluessel, kennung, challenge, zaehler)?);
    Ok(felder)
}

fn registrierung(
    schluessel: &EcdsaKeyPair,
    kennung: &[u8],
    challenge: &[u8; 32],
) -> Result<Vec<(String, String)>, String> {
    let client = clientdaten_fuer("webauthn.create", ORIGIN, challenge);
    let attest = attestierung_mit_kennung(schluessel, RP_ID.as_bytes(), 0x45, 0, kennung)?;
    Ok(vec![
        feld("t", "test-token"),
        feld("kennung", &hex_text(kennung)),
        feld("clientdaten", &hex_text(client.as_bytes())),
        feld("attestierung", &hex_text(&attest)),
    ])
}

fn lade_dienst(wurzel: &Path) -> Dienst {
    Dienst::neu(
        wurzel.to_owned(),
        "test-token".into(),
        crate::werkbank::cargo_starter(),
        crate::lagerechner(Arc::new(crate::System)),
    )
}

fn testumgebung() -> Result<(Testordner, Bereich<Echt>, Dienst), String> {
    let wurzel = Testordner(
        std::env::temp_dir().join(format!("depot-hello-ki-budget-{}", crate::neues_token())),
    );
    let daten = wurzel.0.join("daten");
    let bereich = Bereich::<Echt>::einrichten(&daten, "U1234567").map_err(|e| e.to_string())?;
    fs::write(wurzel.0.join("test-programm.txt"), "a".repeat(40)).map_err(|e| e.to_string())?;
    Journal::einrichten(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    let dienst = lade_dienst(&wurzel.0);
    Ok((wurzel, bereich, dienst))
}

fn alter_budgetbeleg(
    d: &Dienst,
    bereich: &Bereich<Echt>,
    schluessel: &EcdsaKeyPair,
    alter_schluessel: &str,
) -> Result<String, String> {
    let daten = d.wurzel.join("daten");
    let vorher = ki_einstellungen::budget_laden(&daten).map_err(|e| format!("{e:?}"))?;
    let alt = KiBudgetPaket {
        dachs: KiBudgetAufteilung::neu(Cent(1100), Cent(900)).ok_or("Altbudget Dachs")?,
        maus: KiBudgetAufteilung::neu(Cent(1300), Cent(700)).ok_or("Altbudget Maus")?,
    };
    let programm = testprogramm(d).map_err(|e| format!("{e:?}"))?;
    let aufgabe = format!(
        "aktion=ki-budget\nkonto={}\nkennung={}\ncommit={}\nprogramm={}\nfestschreibung={}\nbudget={}\nbisher={}\nprofile={}\nhalt={}\nschluessel={}\nneu={}\n",
        bereich.konto(),
        sha256_hex(KENNUNG),
        programm.commit,
        programm.beleg,
        programm.festschreibung,
        vorher.abdruck,
        beleg::betragsfolge(vorher.paket),
        "d".repeat(64),
        "e".repeat(64),
        sha256_hex(alter_schluessel.as_bytes()),
        beleg::betragsfolge(alt),
    );
    let zufall = [42; 32];
    let challenge = beleg::challenge(aufgabe.as_bytes(), &zufall);
    let client = clientdaten_fuer("webauthn.get", ORIGIN, &challenge);
    let authentifikator = authentifikatordaten(RP_ID.as_bytes(), 0x05, 1);
    let signatur = signiere(schluessel, client.as_bytes(), &authentifikator)
        .map_err(|_| "Testsignatur fehlt")?;
    let zeit = crate::jetzt().ok_or("Uhrzeit fehlt")?;
    let belegt = beleg::Browserbeleg {
        clientdaten: client.as_bytes(),
        authentifikatordaten: &authentifikator,
        signatur: signatur.as_ref(),
    }
    .als_beleg(zeit, aufgabe.as_bytes(), &zufall)
    .map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    journal
        .setze_ki_budget(
            &daten,
            KiBudgetAenderung {
                konto: bereich.konto(),
                tag: zeit.datum().ok_or("Datum fehlt")?,
                erwartet: &vorher.abdruck,
                paket: alt,
                beleg: &belegt,
            },
            || true,
        )
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);
    let budget_datei = bereich.daten().join("ki-budget-freigabe.txt");
    let original = fs::read_to_string(&budget_datei).map_err(|e| e.to_string())?;
    let veraendert = original.replace("dachs=1100;900", "dachs=1300;700");
    assert_ne!(veraendert, original);
    fs::write(&budget_datei, &veraendert).map_err(|e| e.to_string())?;
    assert!(matches!(budget_seite(d), Err(Fehler::Stand)));
    fs::write(budget_datei, original).map_err(|e| e.to_string())?;
    assert!(budget_seite(d).is_ok());
    Ok(veraendert)
}

#[test]
fn betriebsschluessel_bestaetigt_nur_die_einmalige_aktuelle_budgetaufteilung() -> Result<(), String>
{
    pruefe_budgetaufteilung(Verfahren::WindowsHello)
}

#[test]
fn sicherheitsschluessel_bestaetigt_die_aktuelle_budgetaufteilung() -> Result<(), String> {
    pruefe_budgetaufteilung(Verfahren::Sicherheitsschluessel)
}

fn pruefe_budgetaufteilung(verfahren: Verfahren) -> Result<(), String> {
    let (wurzel, bereich, dienst) = testumgebung()?;
    let daten = wurzel.0.join("daten");
    let lese_stand = || ki_einstellungen::budget_laden(&daten).map_err(|e| format!("{e:?}"));
    let token = feld("t", "test-token");
    let schluessel = schluessel().map_err(|_| "Testschlüssel fehlt")?;
    let falsches_verfahren = [token.clone(), feld("verfahren", "anderes")];
    assert!(matches!(
        budget_post(&dienst, ANFRAGE, &falsches_verfahren, testprogramm),
        Err(Fehler::Anfrage)
    ));
    let mut felder = vec![token.clone()];
    if verfahren == Verfahren::Sicherheitsschluessel {
        felder.push(feld("verfahren", verfahren.kennung()));
    }
    let challenge = anfrage(&dienst, &felder, "registrieren", verfahren)?;
    let registrierung = registrierung(&schluessel, KENNUNG, &challenge)?;
    budget_post(&dienst, ANTWORT, &registrierung, testprogramm).map_err(|e| format!("{e:?}"))?;
    let schluesseldatei = bereich.daten().join("ki-budget-hello.txt");
    let gespeichert = fs::read_to_string(&schluesseldatei).map_err(|e| e.to_string())?;
    match verfahren {
        Verfahren::WindowsHello => assert!(gespeichert.starts_with("ki-budget-hello-v1\n")),
        Verfahren::Sicherheitsschluessel => {
            assert!(gespeichert.starts_with("ki-budget-hello-v2\n"));
            assert!(gespeichert.contains(&format!("\n{}\nes256\n", verfahren.kennung())));
        }
    }
    assert!(lese_stand()?.beleg.is_none());
    assert!(matches!(
        budget_post(&dienst, ANFRAGE, std::slice::from_ref(&token), testprogramm),
        Err(Fehler::Anfrage)
    ));
    let manipulierte_altdatei = alter_budgetbeleg(&dienst, &bereich, &schluessel, &gespeichert)?;

    let paket = [
        token.clone(),
        feld("dachs-papier", "1200"),
        feld("dachs-echt", "800"),
        feld("maus-papier", "1500"),
        feld("maus-echt", "500"),
    ];
    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let antwort = bestaetigung(&schluessel, KENNUNG, &challenge, 2)?;
    budget_post(&dienst, ANTWORT, &antwort, testprogramm).map_err(|e| format!("{e:?}"))?;
    let gebucht = lese_stand()?;
    assert_eq!(gebucht.paket.dachs.papier(), Cent(1200));
    assert_eq!(gebucht.paket.dachs.echt(), Cent(800));
    assert_eq!(gebucht.paket.maus.papier(), Cent(1500));
    assert_eq!(gebucht.paket.maus.echt(), Cent(500));
    assert!(gebucht.beleg.is_some());
    assert!(gebucht.register.is_some());
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &antwort, testprogramm),
        Err(Fehler::NeuAnfragen)
    ));

    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let gleicher_zaehler = bestaetigung(&schluessel, KENNUNG, &challenge, 2)?;
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &gleicher_zaehler, testprogramm),
        Err(Fehler::Signatur)
    ));
    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let antwort = bestaetigung(&schluessel, KENNUNG, &challenge, 3)?;
    bereichshalt::setzen(&daten)?;
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &antwort, testprogramm),
        Err(Fehler::NeuAnfragen)
    ));
    assert_eq!(lese_stand()?.abdruck, gebucht.abdruck);

    let budget_datei = bereich.daten().join("ki-budget-freigabe.txt");
    fs::write(&budget_datei, manipulierte_altdatei).map_err(|e| e.to_string())?;
    fs::remove_file(schluesseldatei).map_err(|e| e.to_string())?;
    assert!(budget_seite(&dienst).is_ok());
    anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    assert_eq!(lese_stand()?, gebucht);
    Ok(())
}

struct Testschluessel {
    kennung: &'static [u8],
    verfahren: Verfahren,
    privat: EcdsaKeyPair,
}

impl Testschluessel {
    fn neu(kennung: &'static [u8], verfahren: Verfahren) -> Result<Self, String> {
        Ok(Self {
            kennung,
            verfahren,
            privat: schluessel().map_err(|_| "Testschlüssel fehlt")?,
        })
    }

    fn registriere_ersten(&self, d: &Dienst) -> Result<(), String> {
        let felder = [
            feld("t", "test-token"),
            feld("verfahren", self.verfahren.kennung()),
        ];
        let challenge = anfrage(d, &felder, "registrieren", self.verfahren)?;
        let antwort = registrierung(&self.privat, self.kennung, &challenge)?;
        budget_post(d, ANTWORT, &antwort, testprogramm).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
}

fn wechselfelder(
    d: &Dienst,
    freigebender: &Testschluessel,
    neuer: &Testschluessel,
    bisher: &[u8],
    zaehler: u32,
) -> Result<Vec<(String, String)>, String> {
    let wahl = [
        feld("t", "test-token"),
        feld("verfahren", neuer.verfahren.kennung()),
        feld("freigabe", &hex_text(freigebender.kennung)),
        feld("bisher", &hex_text(bisher)),
    ];
    let anfrage = verarbeite_json(d, wechsel::ANFRAGE, &wahl)?;
    let challenge = challenge_aus(&anfrage)?;
    let registriert = registrierung(&neuer.privat, neuer.kennung, &challenge)?;
    let nachweise = verarbeite_json(d, wechsel::REGISTRIERUNG, &registriert)?;
    let mut felder = vec![feld("t", "test-token")];
    for (name, schluessel, zaehler) in [("freigabe", freigebender, zaehler), ("besitz", neuer, 1)] {
        let nachweis = nachweise.feld(name).ok_or("Wechselchallenge fehlt")?;
        assert_eq!(
            nachweis.feld("kennung").and_then(Json::text),
            Some(hex_text(schluessel.kennung).as_str())
        );
        assert_eq!(
            nachweis.feld("verfahren").and_then(Json::text),
            Some(schluessel.verfahren.kennung())
        );
        for (feldname, wert) in assertion_felder(
            &schluessel.privat,
            schluessel.kennung,
            &challenge_aus(nachweis)?,
            zaehler,
        )? {
            felder.push((format!("{name}-{feldname}"), wert));
        }
    }
    Ok(felder)
}

fn budgetfelder(schluessel: &Testschluessel, papier: &str, echt: &str) -> Vec<(String, String)> {
    vec![
        feld("t", "test-token"),
        feld("freigabe", &hex_text(schluessel.kennung)),
        feld("dachs-papier", papier),
        feld("dachs-echt", echt),
        feld("maus-papier", "1500"),
        feld("maus-echt", "500"),
    ]
}

fn budgetantwort(
    d: &Dienst,
    schluessel: &Testschluessel,
    felder: &[(String, String)],
    zaehler: u32,
) -> Result<Vec<(String, String)>, String> {
    let antwort = verarbeite_json(d, ANFRAGE, felder)?;
    assert_eq!(
        antwort.feld("kennung").and_then(Json::text),
        Some(hex_text(schluessel.kennung).as_str())
    );
    bestaetigung(
        &schluessel.privat,
        schluessel.kennung,
        &challenge_aus(&antwort)?,
        zaehler,
    )
}

fn registerzaehler(d: &Dienst) -> Result<Vec<(Vec<u8>, u32)>, String> {
    let k = Kontext::lesen(d, testprogramm).map_err(|e| format!("{e:?}"))?;
    let register = k.register.ok_or("Register fehlt")?;
    Ok(register
        .aktive()
        .map(|(_, z)| (z.id.clone(), z.zaehler))
        .collect())
}

#[test]
fn zwei_schluessel_bestaetigen_budget_abwechselnd_und_erlauben_selbstersatz() -> Result<(), String>
{
    let (wurzel, _, dienst) = testumgebung()?;
    let a = Testschluessel::neu(b"a-hello", Verfahren::WindowsHello)?;
    let b = Testschluessel::neu(b"b-fido", Verfahren::Sicherheitsschluessel)?;
    let c = Testschluessel::neu(b"c-hello", Verfahren::WindowsHello)?;
    a.registriere_ersten(&dienst)?;
    let daten = wurzel.0.join("daten");
    let stand = || ki_einstellungen::budget_laden(&daten).map_err(|e| format!("{e:?}"));
    let vorher = stand()?;
    let mut falsche_besitzsignatur = wechselfelder(&dienst, &a, &b, b"", 1)?;
    falsche_besitzsignatur
        .iter_mut()
        .find(|(name, _)| name == "besitz-signatur")
        .ok_or("Besitzsignatur fehlt")?
        .1 = "3000".into();
    assert!(matches!(
        budget_post(
            &dienst,
            wechsel::ANTWORT,
            &falsche_besitzsignatur,
            testprogramm
        ),
        Err(Fehler::Signatur)
    ));
    assert_eq!(stand()?, vorher);
    let antwort = wechselfelder(&dienst, &a, &b, b"", 1)?;
    budget_post(&dienst, wechsel::ANTWORT, &antwort, testprogramm).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        registerzaehler(&dienst)?,
        vec![(a.kennung.to_vec(), 1), (b.kennung.to_vec(), 1)]
    );
    drop(dienst);

    for (schluessel, zaehler, papier, echt, cent) in [
        (&a, 2, "1200", "800", 800),
        (&b, 2, "1300", "700", 700),
        (&a, 3, "1400", "600", 600),
    ] {
        let dienst = lade_dienst(&wurzel.0);
        let antwort = budgetantwort(
            &dienst,
            schluessel,
            &budgetfelder(schluessel, papier, echt),
            zaehler,
        )?;
        budget_post(&dienst, ANTWORT, &antwort, testprogramm).map_err(|e| format!("{e:?}"))?;
        assert_eq!(stand()?.paket.dachs.echt(), Cent(cent));
    }
    let dienst = lade_dienst(&wurzel.0);
    assert_eq!(
        registerzaehler(&dienst)?,
        vec![(a.kennung.to_vec(), 3), (b.kennung.to_vec(), 2)]
    );
    let vor_ersatz = stand()?;
    for zaehler in [3, 2] {
        let antwort = budgetantwort(&dienst, &a, &budgetfelder(&a, "1600", "400"), zaehler)?;
        assert!(matches!(
            budget_post(&dienst, ANTWORT, &antwort, testprogramm),
            Err(Fehler::Signatur)
        ));
        assert_eq!(stand()?, vor_ersatz);
    }

    let ersatz = wechselfelder(&dienst, &a, &c, a.kennung, 4)?;
    budget_post(&dienst, wechsel::ANTWORT, &ersatz, testprogramm).map_err(|e| format!("{e:?}"))?;
    drop(dienst);
    let dienst = lade_dienst(&wurzel.0);
    assert_eq!(stand()?.paket, vor_ersatz.paket);
    assert_eq!(
        registerzaehler(&dienst)?,
        vec![(b.kennung.to_vec(), 2), (c.kennung.to_vec(), 1)]
    );
    let kontext = Kontext::lesen(&dienst, testprogramm).map_err(|e| format!("{e:?}"))?;
    let register = kontext.register.ok_or("Register fehlt")?;
    let (historisch, _) = register
        .historisch(a.kennung)
        .ok_or("Historischer Schlüssel fehlt")?;
    assert_eq!(historisch.zaehler, 4);
    assert!(matches!(
        budget_post(
            &dienst,
            ANFRAGE,
            &budgetfelder(&a, "1600", "400"),
            testprogramm
        ),
        Err(Fehler::Anfrage)
    ));
    Ok(())
}
