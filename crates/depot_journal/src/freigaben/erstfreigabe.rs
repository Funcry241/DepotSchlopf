//! An den aktiven Eigentümerschlüssel gebundener Nachweis für Langfrist-Echtgeld.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use crate::bereich::{Bereich, Echt};
use depot_kern::{Cent, Zeitpunkt, abdruck::sha256_hex};
use ring::digest::{self, SHA256};
use ring::rand::{SecureRandom, SystemRandom};

use super::beleg;
use super::{hex_text, lies_hex, schluesselregister::Schluesselregister, webauthn};

const DATEIKOPF: &str = "echtgeld-erstfreigabe-v1";
const DATEIKOPF_GELD: &str = "echtgeld-erstfreigabe-v2";
const MAX_DATEI: usize = 12_288;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stand<'a> {
    pub commit: &'a str,
    pub build: &'a str,
    pub abnahme: &'a str,
    pub festschreibung: &'a str,
    pub betrag: Cent,
    /// Alte Belege kennen nur den exakten technischen Stand.
    pub geld: Option<Geld<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geld<'a> {
    pub abdruck: &'a str,
    pub voraussetzungen: &'a str,
}

impl Stand<'_> {
    fn kopf(self) -> &'static str {
        if self.geld.is_some() {
            DATEIKOPF_GELD
        } else {
            DATEIKOPF
        }
    }
}

#[derive(Clone, Copy)]
pub struct Nachweis<'a> {
    pub bestaetigt_am: Zeitpunkt,
    pub zufall: &'a [u8; 32],
    pub kennung: &'a [u8],
    pub clientdaten: &'a [u8],
    pub authentifikatordaten: &'a [u8],
    pub signatur: &'a [u8],
}

impl std::fmt::Debug for Nachweis<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Nachweis")
            .field("bestaetigt_am", &self.bestaetigt_am)
            .finish_non_exhaustive()
    }
}

impl Nachweis<'_> {
    fn text(&self, kopf: &str) -> String {
        format!(
            "{kopf}\n{}\n{}\n{}\n{}\n{}\n{}\n",
            self.bestaetigt_am,
            hex_text(self.zufall),
            hex_text(self.kennung),
            hex_text(self.clientdaten),
            hex_text(self.authentifikatordaten),
            hex_text(self.signatur),
        )
    }
}

fn mit_dateinachweis<T>(
    bytes: &[u8],
    kopf: &str,
    nutze: impl FnOnce(&Nachweis<'_>) -> T,
) -> Option<T> {
    let text = std::str::from_utf8(bytes).ok()?;
    let mut felder = text.strip_suffix('\n')?.split('\n');
    if felder.next()? != kopf {
        return None;
    }
    let bestaetigt_am = Zeitpunkt::lies(felder.next()?)?;
    let zufall = lies_hex(felder.next()?, 32)?.try_into().ok()?;
    let kennung = lies_hex(felder.next()?, webauthn::MAX_KENNUNG)?;
    let clientdaten = lies_hex(felder.next()?, 2_048)?;
    let authentifikatordaten = lies_hex(felder.next()?, 256)?;
    let signatur = lies_hex(felder.next()?, webauthn::MAX_RSA_BYTES)?;
    let nachweis = Nachweis {
        bestaetigt_am,
        zufall: &zufall,
        kennung: &kennung,
        clientdaten: &clientdaten,
        authentifikatordaten: &authentifikatordaten,
        signatur: &signatur,
    };
    (felder.next().is_none() && nachweis.text(kopf) == text).then(|| nutze(&nachweis))
}

fn dateipfad(bereich: &Bereich<Echt>, stand: Stand<'_>) -> Option<PathBuf> {
    let bindung = bindungsdaten(bereich, stand)?;
    let version = if stand.geld.is_some() { "v2" } else { "v1" };
    let bezug =
        sha256_hex(format!("depotschlopf-erstfreigabedatei-{version}\0{bindung}").as_bytes());
    Some(bereich.daten().join(format!("erstfreigabe-{bezug}.txt")))
}

fn hex(wert: &str, laenge: usize) -> bool {
    wert.len() == laenge
        && wert
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn bindungsdaten(bereich: &Bereich<Echt>, stand: Stand<'_>) -> Option<String> {
    if !matches!(stand.commit.len(), 40 | 64)
        || !hex(stand.commit, stand.commit.len())
        || ![stand.build, stand.abnahme, stand.festschreibung]
            .iter()
            .all(|wert| hex(wert, 64))
        || depot_kern::messlatte::ibkr::echtprofil(stand.betrag).is_none()
    {
        return None;
    }
    if let Some(geld) = stand.geld {
        if !hex(geld.abdruck, 64) || !hex(geld.voraussetzungen, 64) {
            return None;
        }
        return Some(format!(
            "aktion=echtgeld-erstfreigabe-v2\nbereich=echt\nprofil=langfrist\nkonto={}\ngeld={}\nabnahme={}\nfestschreibung={}\nbetrag-cent={}\n",
            bereich.konto(),
            geld.abdruck,
            geld.voraussetzungen,
            stand.festschreibung,
            stand.betrag.0
        ));
    }
    Some(format!(
        "aktion=echtgeld-erstfreigabe-v1\nbereich=echt\nprofil=langfrist\nkonto={}\ncommit={}\nbuild={}\nabnahme={}\nfestschreibung={}\nbetrag-cent={}\n",
        bereich.konto(),
        stand.commit,
        stand.build,
        stand.abnahme,
        stand.festschreibung,
        stand.betrag.0,
    ))
}

/// Die WebAuthn-Aufgabe für genau diesen Langfrist-Stand und dieses Konto.
pub fn challenge(
    bereich: &Bereich<Echt>,
    stand: Stand<'_>,
    zeit: Zeitpunkt,
    zufall: &[u8; 32],
) -> Option<[u8; 32]> {
    let bindung = bindungsdaten(bereich, stand)?;
    let mut digest = digest::Context::new(&SHA256);
    digest.update(format!("depotschlopf-{}\0", stand.kopf()).as_bytes());
    digest.update(zufall);
    digest.update(bindung.as_bytes());
    digest.update(format!("zeit={zeit}\n").as_bytes());
    digest.finish().as_ref().try_into().ok()
}

/// Prüft die Signatur gegen das aktuelle Eigentümerregister und den vom
/// Aufrufer ermittelten Programm- und Abnahmestand.
pub fn pruefe(daten: &Path, stand: Stand<'_>, jetzt: Zeitpunkt, nachweis: &Nachweis<'_>) -> bool {
    let Ok(Some(bereich)) = Bereich::<Echt>::laden(daten) else {
        return false;
    };
    let Ok((_, Some(register))) = beleg::lade_freigabestand(daten, &bereich) else {
        return false;
    };
    pruefe_mit_register(&bereich, &register, stand, jetzt, nachweis).is_some()
}

/// Liest den Beleg für genau diesen Stand und prüft erneut das aktive Register.
pub fn pruefe_gespeichert(daten: &Path, stand: Stand<'_>, jetzt: Zeitpunkt) -> bool {
    signaturstand(daten, stand, jetzt).is_some()
}

/// Nur nach erneuter Prüfung von Signatur, Benutzerverifikation und Register.
pub fn signaturstand(daten: &Path, stand: Stand<'_>, jetzt: Zeitpunkt) -> Option<(Zeitpunkt, u32)> {
    let bereich = Bereich::<Echt>::laden(daten).ok()??;
    let pfad = dateipfad(&bereich, stand)?;
    // Nur ein fehlender v2-Beleg erlaubt die Suche nach dem exakten Altbeleg.
    // Bei einer beschädigten Datei gibt es keinen Rückfall auf eine andere Fassung.
    let (stand, bytes) = match beleg::datei(&pfad, MAX_DATEI).ok()? {
        Some(bytes) => (stand, bytes),
        None if stand.geld.is_some() => {
            let alt = Stand {
                geld: None,
                ..stand
            };
            (
                alt,
                beleg::datei(&dateipfad(&bereich, alt)?, MAX_DATEI).ok()??,
            )
        }
        None => return None,
    };
    let (_, register) = beleg::lade_freigabestand(daten, &bereich).ok()?;
    let register = register?;
    mit_dateinachweis(&bytes, stand.kopf(), |nachweis| {
        let zaehler = pruefe_mit_register(&bereich, &register, stand, jetzt, nachweis)?;
        Some((nachweis.bestaetigt_am, zaehler))
    })?
}

/// Speichert einen bereits geprüften signierten Nachweis im Echtgeldbereich.
pub fn speichern(
    daten: &Path,
    stand: Stand<'_>,
    jetzt: Zeitpunkt,
    nachweis: &Nachweis<'_>,
) -> Result<(), &'static str> {
    let bereich = Bereich::<Echt>::laden(daten)
        .map_err(|_| "Echtkonto nicht lesbar.")?
        .ok_or("Echtkonto fehlt.")?;
    let ziel = dateipfad(&bereich, stand).ok_or("Freigabestand ungültig.")?;
    if !pruefe(daten, stand, jetzt, nachweis) {
        return Err("Signierter Erstfreigabebeleg ungültig.");
    }
    let text = nachweis.text(stand.kopf());
    if text.len() > MAX_DATEI || mit_dateinachweis(text.as_bytes(), stand.kopf(), |_| ()).is_none()
    {
        return Err("Signierter Erstfreigabebeleg ungültig.");
    }
    let mut temp_id = [0; 16];
    SystemRandom::new()
        .fill(&mut temp_id)
        .map_err(|_| "Zufall nicht verfügbar.")?;
    let temp = ziel.with_extension(format!("{}.neu", hex_text(&temp_id)));
    let mut ausgabe = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| "Erstfreigabebeleg nicht speicherbar.")?;
    let geschrieben = ausgabe
        .write_all(text.as_bytes())
        .and_then(|()| ausgabe.sync_all());
    drop(ausgabe);
    let ergebnis = geschrieben.and_then(|()| crate::dateiersatz::ersetze(&temp, &ziel));
    if ergebnis.is_err() {
        let _ = fs::remove_file(temp);
    }
    ergebnis.map_err(|_| "Erstfreigabebeleg nicht speicherbar.")
}

fn pruefe_mit_register(
    bereich: &Bereich<Echt>,
    register: &Schluesselregister,
    stand: Stand<'_>,
    jetzt: Zeitpunkt,
    nachweis: &Nachweis<'_>,
) -> Option<u32> {
    if nachweis.bestaetigt_am > jetzt {
        return None;
    }
    if !register.aktive().any(|(art, z)| {
        art == super::schluesselregister::Verfahren::Sicherheitsschluessel
            && z.id == nachweis.kennung
    }) {
        return None;
    }
    let zugang = register.aktiver_schluessel_fuer_beleg(bereich.konto(), nachweis.kennung)?;
    let challenge = challenge(bereich, stand, nachweis.bestaetigt_am, nachweis.zufall)?;
    webauthn::bestaetige(
        &challenge,
        nachweis.clientdaten,
        nachweis.authentifikatordaten,
        nachweis.signatur,
        nachweis.kennung,
        &zugang,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freigaben::{ORIGIN, RP_ID, schluesselregister::Verfahren, webauthn::tests};
    use ring::signature::KeyPair as _;
    use std::fs;

    fn pruefe_speicherung(
        daten: &Path,
        bereich: &Bereich<Echt>,
        stand: Stand<'_>,
        zeit: Zeitpunkt,
        beleg: Nachweis<'_>,
    ) -> Result<(), String> {
        let falsch = Nachweis {
            signatur: &[0; 50],
            ..beleg
        };
        assert!(speichern(daten, stand, zeit, &falsch).is_err());
        assert!(pruefe_gespeichert(daten, stand, zeit));
        let pfad = dateipfad(bereich, stand).ok_or("Belegpfad fehlt")?;
        fs::write(
            &pfad,
            format!("{}fremder Anhang\n", beleg.text(stand.kopf())),
        )
        .map_err(|e| e.to_string())?;
        assert!(!pruefe_gespeichert(daten, stand, zeit));
        speichern(daten, stand, zeit, &beleg)?;
        assert!(pruefe_gespeichert(daten, stand, zeit));
        fs::remove_file(bereich.daten().join("ki-budget-hello.txt")).map_err(|e| e.to_string())?;
        assert!(!pruefe_gespeichert(daten, stand, zeit));
        Ok(())
    }

    #[test]
    fn erstfreigabe_bindet_eigenen_schluessel_konto_build_abnahme_und_betrag() -> Result<(), String>
    {
        let daten = std::env::temp_dir().join(format!("depot-erstfreigabe-{}", std::process::id()));
        fs::create_dir(&daten).map_err(|e| e.to_string())?;
        let bereich = Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let privat = tests::schluessel().map_err(|_| "Testschlüssel")?;
        let punkt = privat
            .public_key()
            .as_ref()
            .try_into()
            .map_err(|_| "ES256-Punkt")?;
        let id = b"test-fido";
        let zufall = [23; 32];
        let zeit = Zeitpunkt::lies("2026-12-10T09:00:00Z").ok_or("Zeit fehlt")?;
        let stand = Stand {
            geld: None,
            commit: "0123456789abcdef0123456789abcdef01234567",
            build: &"1".repeat(64),
            abnahme: &"2".repeat(64),
            festschreibung: &"3".repeat(64),
            betrag: Cent(100_000),
        };
        let aufgabe = challenge(&bereich, stand, zeit, &zufall).ok_or("Aufgabe fehlt")?;
        let clientdaten = tests::clientdaten_fuer("webauthn.get", ORIGIN, &aufgabe);
        let authentifikatordaten = tests::authentifikatordaten(RP_ID.as_bytes(), 0x05, 2);
        let signatur = tests::signiere(&privat, clientdaten.as_bytes(), &authentifikatordaten)
            .map_err(|_| "Testsignatur")?;
        let beleg = Nachweis {
            bestaetigt_am: zeit,
            zufall: &zufall,
            kennung: id,
            clientdaten: clientdaten.as_bytes(),
            authentifikatordaten: &authentifikatordaten,
            signatur: signatur.as_ref(),
        };
        assert!(!pruefe(&daten, stand, zeit, &beleg));
        let zugang = super::beleg::Betriebsschluessel {
            verfahren: Verfahren::Sicherheitsschluessel,
            nachweis: webauthn::Zugang {
                id: id.into(),
                schluessel: webauthn::Schluessel::Es256(punkt),
                zaehler: 1,
            },
        };
        super::beleg::schreibe_ersten_zugang(&bereich, &zugang, &zufall)
            .map_err(|e| format!("Testregistrierung: {e:?}"))?;
        assert!(pruefe(&daten, stand, zeit, &beleg));
        assert!(!pruefe_gespeichert(&daten, stand, zeit));
        speichern(&daten, stand, zeit, &beleg)?;
        assert!(pruefe_gespeichert(&daten, stand, zeit));
        assert_eq!(signaturstand(&daten, stand, zeit), Some((zeit, 2)));
        let anders = "9".repeat(64);
        for veraendert in [
            Stand {
                commit: &anders,
                ..stand
            },
            Stand {
                build: &anders,
                ..stand
            },
            Stand {
                abnahme: &anders,
                ..stand
            },
            Stand {
                festschreibung: &anders,
                ..stand
            },
            Stand {
                betrag: Cent(1_000_000),
                ..stand
            },
            Stand {
                betrag: Cent(100_001),
                ..stand
            },
        ] {
            assert!(!pruefe(&daten, veraendert, zeit, &beleg));
            assert!(!pruefe_gespeichert(&daten, veraendert, zeit));
        }
        let zu_frueh = Zeitpunkt::lies("2026-12-10T08:59:59Z").ok_or("Zeit fehlt")?;
        assert!(!pruefe(&daten, stand, zu_frueh, &beleg));
        let fremd = daten.join("fremd");
        let fremd_bereich =
            Bereich::<Echt>::einrichten(&fremd, "U44333").map_err(|e| e.to_string())?;
        super::beleg::schreibe_ersten_zugang(&fremd_bereich, &zugang, &zufall)
            .map_err(|e| format!("Fremder Testschlüssel: {e:?}"))?;
        assert!(!pruefe(&fremd, stand, zeit, &beleg));
        pruefe_update(&daten, &bereich, stand, zeit, beleg, &privat)?;
        fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    fn pruefe_update(
        daten: &Path,
        bereich: &Bereich<Echt>,
        stand: Stand<'_>,
        zeit: Zeitpunkt,
        beleg: Nachweis<'_>,
        privat: &ring::signature::EcdsaKeyPair,
    ) -> Result<(), String> {
        let anders = "9".repeat(64);
        let geld = Geld {
            abdruck: &"4".repeat(64),
            voraussetzungen: &"5".repeat(64),
        };
        let neu = Stand {
            geld: Some(geld),
            ..stand
        };
        let update = Stand {
            commit: &anders,
            build: &anders,
            abnahme: &anders,
            ..neu
        };
        // Altbeleg nur beim identischen Stand, niemals als Unterschrift für v2.
        assert!(pruefe_gespeichert(daten, neu, zeit));
        assert!(!pruefe_gespeichert(daten, update, zeit));
        assert!(!pruefe(daten, neu, zeit, &beleg));
        let aufgabe = challenge(bereich, neu, zeit, beleg.zufall).ok_or("Aufgabe v2")?;
        let clientdaten = tests::clientdaten_fuer("webauthn.get", ORIGIN, &aufgabe);
        let signatur = tests::signiere(privat, clientdaten.as_bytes(), beleg.authentifikatordaten)
            .map_err(|_| "Testsignatur v2")?;
        let neu_beleg = Nachweis {
            clientdaten: clientdaten.as_bytes(),
            signatur: signatur.as_ref(),
            ..beleg
        };
        speichern(daten, neu, zeit, &neu_beleg)?;
        fs::remove_file(dateipfad(bereich, stand).ok_or("v1")?).map_err(|e| e.to_string())?;
        assert!(!pruefe_gespeichert(daten, stand, zeit));
        assert!(pruefe_gespeichert(daten, update, zeit));
        assert!(!pruefe(&daten.join("fremd"), update, zeit, &neu_beleg));
        for anderer in [
            Stand {
                geld: Some(Geld {
                    abdruck: &anders,
                    ..geld
                }),
                ..update
            },
            Stand {
                geld: Some(Geld {
                    voraussetzungen: &anders,
                    ..geld
                }),
                ..update
            },
            Stand {
                festschreibung: &anders,
                ..update
            },
            Stand {
                betrag: Cent(100_001),
                ..update
            },
            Stand {
                commit: "",
                ..update
            },
        ] {
            assert!(!pruefe(daten, anderer, zeit, &neu_beleg));
            assert!(!pruefe_gespeichert(daten, anderer, zeit));
        }
        pruefe_speicherung(daten, bereich, update, zeit, neu_beleg)
    }
}
