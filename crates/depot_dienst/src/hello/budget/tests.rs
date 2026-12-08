use std::{fs, path::PathBuf, sync::Arc};

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::{bereichshalt, ki_einstellungen};
use ring::signature::EcdsaKeyPair;

use super::super::RP_ID;
use super::super::webauthn::tests::{
    KENNUNG, attestierung, authentifikatordaten, clientdaten_fuer, schluessel, signiere,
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

fn anfrage(
    d: &Dienst,
    felder: &[(String, String)],
    art: &str,
    verfahren: Verfahren,
) -> Result<[u8; 32], String> {
    let antwort = budget_post(d, ANFRAGE, felder, testprogramm).map_err(|e| format!("{e:?}"))?;
    let antwort = String::from_utf8_lossy(&antwort);
    assert!(antwort.contains(&format!(r#""art":"{art}""#)));
    assert!(antwort.contains(&format!(r#""verfahren":"{}""#, verfahren.kennung())));
    let budget = d.hello_budget.lock().map_err(|_| "Budget gesperrt")?;
    let offen = budget.offen.as_ref().ok_or("Challenge fehlt")?;
    Ok(beleg::challenge(offen.aufgabe.as_bytes(), &offen.zufall))
}

fn bestaetigung(
    schluessel: &EcdsaKeyPair,
    challenge: &[u8; 32],
    zaehler: u32,
) -> Result<Vec<(String, String)>, String> {
    let client = clientdaten_fuer("webauthn.get", ORIGIN, challenge);
    let authentifikator = authentifikatordaten(RP_ID.as_bytes(), 0x05, zaehler);
    let signatur = signiere(schluessel, client.as_bytes(), &authentifikator)
        .map_err(|_| "Testsignatur fehlt")?;
    Ok(vec![
        feld("t", "test-token"),
        feld("kennung", &hex_text(KENNUNG)),
        feld("clientdaten", &hex_text(client.as_bytes())),
        feld("authentifikatordaten", &hex_text(&authentifikator)),
        feld("signatur", &hex_text(signatur.as_ref())),
    ])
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
    let wurzel = Testordner(
        std::env::temp_dir().join(format!("depot-hello-ki-budget-{}", crate::neues_token())),
    );
    let daten = wurzel.0.join("daten");
    let bereich = Bereich::<Echt>::einrichten(&daten, "U1234567").map_err(|e| e.to_string())?;
    fs::write(wurzel.0.join("test-programm.txt"), "a".repeat(40)).map_err(|e| e.to_string())?;
    Journal::einrichten(&daten.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
    let dienst = Dienst::neu(
        wurzel.0.clone(),
        "test-token".into(),
        crate::werkbank::cargo_starter(),
        crate::lagerechner(Arc::new(crate::System)),
    );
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
    let client = clientdaten_fuer("webauthn.create", ORIGIN, &challenge);
    let attest = attestierung(&schluessel, RP_ID.as_bytes(), 0x45, 0)?;
    let registrierung = [
        token.clone(),
        feld("kennung", &hex_text(KENNUNG)),
        feld("clientdaten", &hex_text(client.as_bytes())),
        feld("attestierung", &hex_text(&attest)),
    ];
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

    let paket = [
        token.clone(),
        feld("dachs-papier", "1200"),
        feld("dachs-echt", "800"),
        feld("maus-papier", "1500"),
        feld("maus-echt", "500"),
    ];
    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let antwort = bestaetigung(&schluessel, &challenge, 1)?;
    budget_post(&dienst, ANTWORT, &antwort, testprogramm).map_err(|e| format!("{e:?}"))?;
    let gebucht = lese_stand()?;
    assert_eq!(gebucht.paket.dachs.papier(), Cent(1200));
    assert_eq!(gebucht.paket.dachs.echt(), Cent(800));
    assert_eq!(gebucht.paket.maus.papier(), Cent(1500));
    assert_eq!(gebucht.paket.maus.echt(), Cent(500));
    assert!(gebucht.beleg.is_some());
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &antwort, testprogramm),
        Err(Fehler::NeuAnfragen)
    ));

    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let gleicher_zaehler = bestaetigung(&schluessel, &challenge, 1)?;
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &gleicher_zaehler, testprogramm),
        Err(Fehler::Signatur)
    ));
    let challenge = anfrage(&dienst, &paket, "bestaetigen", verfahren)?;
    let antwort = bestaetigung(&schluessel, &challenge, 2)?;
    bereichshalt::setzen(&daten)?;
    assert!(matches!(
        budget_post(&dienst, ANTWORT, &antwort, testprogramm),
        Err(Fehler::NeuAnfragen)
    ));
    assert_eq!(lese_stand()?.abdruck, gebucht.abdruck);

    let budget_datei = bereich.daten().join("ki-budget-freigabe.txt");
    let original = fs::read_to_string(&budget_datei).map_err(|e| e.to_string())?;
    let veraendert = original.replace("dachs=1200;800", "dachs=1300;700");
    assert_ne!(veraendert, original);
    fs::write(&budget_datei, veraendert).map_err(|e| e.to_string())?;
    assert!(matches!(budget_seite(&dienst), Err(Fehler::Stand)));
    fs::write(budget_datei, original).map_err(|e| e.to_string())?;

    fs::remove_file(schluesseldatei).map_err(|e| e.to_string())?;
    assert!(matches!(
        budget_post(&dienst, ANFRAGE, &[token], testprogramm),
        Err(Fehler::Stand)
    ));
    assert_eq!(lese_stand()?.abdruck, gebucht.abdruck);
    Ok(())
}
