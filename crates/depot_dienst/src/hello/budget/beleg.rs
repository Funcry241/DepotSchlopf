//! Lokaler Betriebsschlüssel und Beleg für genau eine bestätigte KI-Budgetaufteilung.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::Path;
use std::sync::OnceLock;

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::ki_einstellungen::{self, KiBudgetPaket, KiBudgetStand};
#[cfg(test)]
use depot_kern::Zeitpunkt;
use depot_kern::abdruck::sha256_hex;
use ring::digest::{self, SHA256};

use crate::programmstand;
use crate::werkbank::Dienst;

use super::super::{
    hex_text, lies_hex,
    schluesselregister::Schluesselregister,
    webauthn::{self, Schluessel, Zugang},
};
use super::{Fehler, Verfahren, registerbeleg};

const SCHLUESSEL_DATEI: &str = "ki-budget-hello.txt";
const SCHLUESSEL_KOPF_V1: &str = "ki-budget-hello-v1";
const SCHLUESSEL_KOPF_V2: &str = "ki-budget-hello-v2";
const BELEG_KOPF: &[u8] = b"ki-budget-freigabe-v1\0";
const MAX_BELEG: usize = 4_096;
const MAX_SCHLUESSEL_DATEI: usize = 2 * (webauthn::MAX_KENNUNG + webauthn::MAX_RSA_BYTES) + 256;

pub(super) struct Betriebsschluessel {
    pub verfahren: Verfahren,
    pub nachweis: Zugang<Schluessel>,
}

pub(super) fn lade_bereich(d: &Dienst) -> Result<Bereich<Echt>, Fehler> {
    Bereich::<Echt>::laden(&d.wurzel.join("daten"))
        .map_err(|_| Fehler::Stand)?
        .ok_or(Fehler::Konto)
}

fn datei(pfad: &Path, max: usize) -> Result<Option<Vec<u8>>, Fehler> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() => {}
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(Fehler::Stand),
    }
    let mut inhalt = Vec::new();
    File::open(pfad)
        .map_err(|_| Fehler::Stand)?
        .take(u64::try_from(max.saturating_add(1)).map_err(|_| Fehler::Stand)?)
        .read_to_end(&mut inhalt)
        .map_err(|_| Fehler::Stand)?;
    if inhalt.len() > max {
        return Err(Fehler::Stand);
    }
    Ok(Some(inhalt))
}

fn schluessel_text(konto: &str, zugang: &Betriebsschluessel) -> String {
    let zaehler = zugang.nachweis.zaehler;
    let id = hex_text(&zugang.nachweis.id);
    if let (Verfahren::WindowsHello, Schluessel::Es256(punkt)) =
        (zugang.verfahren, &zugang.nachweis.schluessel)
    {
        // Bestehende Windows-Hello-Schlüssel behalten ihr kanonisches Format.
        return format!(
            "{SCHLUESSEL_KOPF_V1}\n{konto}\n{zaehler}\n{id}\n{}\n",
            hex_text(punkt)
        );
    }
    let material = match &zugang.nachweis.schluessel {
        Schluessel::Es256(punkt) => format!("es256\n{}\n", hex_text(punkt)),
        Schluessel::Rs256 { modulus, exponent } => {
            format!("rs256\n{}\n{}\n", hex_text(modulus), hex_text(exponent))
        }
    };
    format!(
        "{SCHLUESSEL_KOPF_V2}\n{konto}\n{zaehler}\n{id}\n{}\n{material}",
        zugang.verfahren.kennung()
    )
}

fn parse_es256(text: &str) -> Option<Schluessel> {
    let punkt: [u8; 65] = lies_hex(text, 65)?.try_into().ok()?;
    (punkt.first() == Some(&4)).then_some(Schluessel::Es256(punkt))
}

fn parse_zugang(eingabe: &[u8], konto: &str) -> Option<Betriebsschluessel> {
    let text = std::str::from_utf8(eingabe).ok()?;
    let mut zeilen = text.lines();
    let kopf = zeilen.next()?;
    if zeilen.next()? != konto {
        return None;
    }
    let zaehler = zeilen.next()?.parse().ok()?;
    let id = lies_hex(zeilen.next()?, webauthn::MAX_KENNUNG)?;
    let (verfahren, schluessel) = match kopf {
        SCHLUESSEL_KOPF_V1 => (Verfahren::WindowsHello, parse_es256(zeilen.next()?)?),
        SCHLUESSEL_KOPF_V2 => {
            let verfahren = Verfahren::lies(zeilen.next()?)?;
            let schluessel = match zeilen.next()? {
                "es256" => parse_es256(zeilen.next()?)?,
                "rs256" => Schluessel::rs256(
                    &lies_hex(zeilen.next()?, webauthn::MAX_RSA_BYTES)?,
                    &lies_hex(zeilen.next()?, 5)?,
                )?,
                _ => return None,
            };
            (verfahren, schluessel)
        }
        _ => return None,
    };
    let zugang = Betriebsschluessel {
        verfahren,
        nachweis: Zugang {
            id,
            schluessel,
            zaehler,
        },
    };
    (schluessel_text(konto, &zugang) == text).then_some(zugang)
}

fn lade_zugang(bereich: &Bereich<Echt>) -> Result<Option<Betriebsschluessel>, Fehler> {
    let pfad = bereich.daten().join(SCHLUESSEL_DATEI);
    datei(&pfad, MAX_SCHLUESSEL_DATEI)?
        .map(|datei| parse_zugang(&datei, bereich.konto()).ok_or(Fehler::Stand))
        .transpose()
}

pub(super) fn lade_freigabestand(
    daten: &Path,
    bereich: &Bereich<Echt>,
) -> Result<(KiBudgetStand, Option<Schluesselregister>), Fehler> {
    let budget = ki_einstellungen::budget_laden(daten).map_err(|_| Fehler::Stand)?;
    let register = lade_register(&budget, bereich)?;
    Ok((budget, register))
}

pub(super) fn lade_register(
    budget: &KiBudgetStand,
    bereich: &Bereich<Echt>,
) -> Result<Option<Schluesselregister>, Fehler> {
    if let Some(beleg) = &budget.jahresregister {
        if beleg.register_konto != bereich.konto() {
            return Err(Fehler::Stand);
        }
        return registerbeleg::jahresrahmen_lesen(beleg)
            .map(Some)
            .ok_or(Fehler::Stand);
    }
    if let Some(register) = &budget.register {
        return registerbeleg::lesen(
            bereich.konto(),
            budget.paket,
            register,
            budget.beleg.as_deref().ok_or(Fehler::Stand)?,
        )
        .map(Some)
        .ok_or(Fehler::Stand);
    }
    let Some(mut zugang) = lade_zugang(bereich)? else {
        return if budget.beleg.is_none() {
            Ok(None)
        } else {
            Err(Fehler::Stand)
        };
    };
    let registrierungszaehler = zugang.nachweis.zaehler;
    if let Some(beleg) = &budget.beleg {
        let schluessel = &mut zugang.nachweis;
        let zaehler =
            alter_zaehler(beleg, bereich.konto(), schluessel, budget.paket).ok_or(Fehler::Stand)?;
        schluessel.zaehler = zaehler;
    }
    Schluesselregister::ersteinrichtung(
        bereich.konto(),
        zugang.verfahren.als_registerverfahren(),
        zugang.nachweis,
        registrierungszaehler,
    )
    .map(Some)
    .ok_or(Fehler::Stand)
}

pub(super) fn schreibe_ersten_zugang(
    bereich: &Bereich<Echt>,
    zugang: &Betriebsschluessel,
    zufall: &[u8; 32],
) -> Result<(), Fehler> {
    let ziel = bereich.daten().join(SCHLUESSEL_DATEI);
    let zwischen = ziel.with_extension(format!("{}.neu", hex_text(zufall)));
    let text = schluessel_text(bereich.konto(), zugang);
    let mut datei = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&zwischen)
        .map_err(|_| Fehler::Speichern)?;
    let geschrieben = datei
        .write_all(text.as_bytes())
        .and_then(|()| datei.sync_all());
    drop(datei);
    // Der fertige öffentliche Schlüssel bekommt genau einmal seinen endgültigen Namen.
    let ergebnis = geschrieben.and_then(|()| fs::hard_link(&zwischen, ziel));
    let _ = fs::remove_file(zwischen);
    ergebnis.map_err(|_| Fehler::Speichern)
}

pub(super) struct Programm {
    pub commit: String,
    pub beleg: String,
    pub festschreibung: String,
}

fn laufender_abdruck() -> Option<&'static str> {
    static ABDRUCK: OnceLock<Option<String>> = OnceLock::new();
    ABDRUCK
        .get_or_init(|| {
            #[cfg(target_os = "linux")]
            let exe = Path::new("/proc/self/exe");
            #[cfg(not(target_os = "linux"))]
            let exe = std::env::current_exe().ok()?;
            fs::read(exe).ok().map(|bytes| sha256_hex(&bytes))
        })
        .as_deref()
}

pub(super) fn pruefe_programm(d: &Dienst) -> Result<Programm, Fehler> {
    let commit = d.version.as_ref().ok_or(Fehler::Programm)?;
    let stand = programmstand::startklar(&d.wurzel).map_err(|_| Fehler::Programm)?;
    let eigener = laufender_abdruck().ok_or(Fehler::Programm)?;
    if programmstand::commit_fuer_baum(&d.wurzel, &stand.baum).as_ref() != Some(commit)
        || !stand
            .abdruecke
            .iter()
            .any(|(name, hash)| name == "depot_dienst" && hash == eigener)
    {
        return Err(Fehler::Programm);
    }
    let festschreibung =
        datei(&d.wurzel.join("kodex/festschreibung.txt"), 128 * 1_024)?.ok_or(Fehler::Programm)?;
    Ok(Programm {
        commit: commit.clone(),
        beleg: sha256_hex(stand.als_text().as_bytes()),
        festschreibung: sha256_hex(&festschreibung),
    })
}

fn haltabdruck(daten: &Path) -> Result<String, Fehler> {
    let mut merkmal = Vec::new();
    for name in [
        "halt-generation.txt",
        "dienstgeneration.txt",
        "bereich.halt",
        "not-halt",
        "not-halt-kontoverwechslung",
        "echt/bereich.halt",
        "echt/wiederanlauf-e3.halt",
    ] {
        merkmal.extend_from_slice(name.as_bytes());
        if let Some(inhalt) = datei(&daten.join(name), 4_096)? {
            merkmal.extend_from_slice(digest::digest(&SHA256, &inhalt).as_ref());
        }
        merkmal.push(0);
    }
    Ok(sha256_hex(&merkmal))
}

pub(super) type ProgrammPruefer = fn(&Dienst) -> Result<Programm, Fehler>;

pub(super) struct Kontext {
    pub bereich: Bereich<Echt>,
    pub budget: KiBudgetStand,
    pub register: Option<Schluesselregister>,
    pub commit: String,
    pub grundlage: String,
}

impl Kontext {
    pub fn lesen(d: &Dienst, programm: ProgrammPruefer) -> Result<Self, Fehler> {
        let bereich = lade_bereich(d)?;
        let (budget, register) = lade_freigabestand(&d.wurzel.join("daten"), &bereich)?;
        Self::mit_register(d, programm, bereich, budget, register)
    }

    pub fn unter_journalsperre(
        d: &Dienst,
        programm: ProgrammPruefer,
        budget: &KiBudgetStand,
    ) -> Result<Self, Fehler> {
        let bereich = lade_bereich(d)?;
        let register = lade_register(budget, &bereich)?;
        Self::mit_register(d, programm, bereich, budget.clone(), register)
    }

    fn mit_register(
        d: &Dienst,
        programm: ProgrammPruefer,
        bereich: Bereich<Echt>,
        budget: KiBudgetStand,
        register: Option<Schluesselregister>,
    ) -> Result<Self, Fehler> {
        let programm = programm(d)?;
        let daten = d.wurzel.join("daten");
        let profil_papier = ki_einstellungen::lesen(&daten).map_err(|_| Fehler::Stand)?;
        let profile = sha256_hex(
            format!(
                "{}\n{}",
                ki_einstellungen::als_text(profil_papier),
                ki_einstellungen::als_text(ki_einstellungen::echt_profil())
            )
            .as_bytes(),
        );
        let registerabdruck = register
            .as_ref()
            .map(Schluesselregister::abdruck)
            .unwrap_or_default();
        let zaehler = register
            .as_ref()
            .map(registerbeleg::zaehlerliste)
            .unwrap_or_default();
        let grundlage = format!(
            "konto={}\ncommit={}\nprogramm={}\nfestschreibung={}\nbudget={}\nbisher={}\nprofile={profile}\nhalt={}\nregister={registerabdruck}\nregisterbuchung={}\nzaehler={zaehler}\n",
            bereich.konto(),
            programm.commit,
            programm.beleg,
            programm.festschreibung,
            budget.abdruck,
            betragsfolge(budget.paket),
            haltabdruck(&daten)?,
            budget.register_abdruck(),
        );
        Ok(Self {
            bereich,
            budget,
            register,
            commit: programm.commit,
            grundlage,
        })
    }
}

pub(super) fn challenge(aufgabe: &[u8], zufall: &[u8; 32]) -> [u8; 32] {
    let mut d = digest::Context::new(&SHA256);
    d.update(b"depotschlopf-hello-ki-budget-v1\0");
    d.update(zufall);
    d.update(aufgabe);
    let mut hash = [0; 32];
    hash.copy_from_slice(d.finish().as_ref());
    hash
}

pub(super) fn betragsfolge(paket: KiBudgetPaket) -> String {
    format!(
        "{};{};{};{}",
        paket.dachs.papier().0,
        paket.dachs.echt().0,
        paket.maus.papier().0,
        paket.maus.echt().0
    )
}

pub(super) struct Browserbeleg<'a> {
    pub clientdaten: &'a [u8],
    pub authentifikatordaten: &'a [u8],
    pub signatur: &'a [u8],
}

impl Browserbeleg<'_> {
    pub fn bestaetige(
        &self,
        challenge: &[u8; 32],
        id: &[u8],
        zugang: &Zugang<Schluessel>,
    ) -> Option<u32> {
        webauthn::bestaetige(
            challenge,
            self.clientdaten,
            self.authentifikatordaten,
            self.signatur,
            id,
            zugang,
        )
    }

    #[cfg(test)]
    pub fn als_beleg(
        &self,
        zeit: Zeitpunkt,
        aufgabe: &[u8],
        zufall: &[u8; 32],
    ) -> Result<String, Fehler> {
        let mut beleg = BELEG_KOPF.to_vec();
        beleg.extend_from_slice(&zeit.sekunden().to_be_bytes());
        beleg.extend_from_slice(zufall);
        for feld in [
            aufgabe,
            self.clientdaten,
            self.authentifikatordaten,
            self.signatur,
        ] {
            let laenge = u16::try_from(feld.len()).map_err(|_| Fehler::Stand)?;
            beleg.extend_from_slice(&laenge.to_be_bytes());
            beleg.extend_from_slice(feld);
        }
        if beleg.len() > MAX_BELEG {
            return Err(Fehler::Stand);
        }
        Ok(hex_text(&beleg))
    }
}

fn belegteil(text: &[u8]) -> Option<(&[u8], &[u8])> {
    let (laenge, rest) = text.split_first_chunk::<2>()?;
    rest.split_at_checked(usize::from(u16::from_be_bytes(*laenge)))
}

fn alter_zaehler(
    text: &str,
    konto: &str,
    zugang: &Zugang<Schluessel>,
    paket: KiBudgetPaket,
) -> Option<u32> {
    let bytes = lies_hex(text, MAX_BELEG)?;
    let beleg = bytes.strip_prefix(BELEG_KOPF)?.get(8..)?;
    let (zufall, rest) = beleg.split_first_chunk::<32>()?;
    let (aufgabe, rest) = belegteil(rest)?;
    let kopf = format!(
        "aktion=ki-budget\nkonto={konto}\nkennung={}\n",
        sha256_hex(&zugang.id)
    );
    let betraege = format!("neu={}\n", betragsfolge(paket));
    if !aufgabe.starts_with(kopf.as_bytes()) || !aufgabe.ends_with(betraege.as_bytes()) {
        return None;
    }
    let (clientdaten, rest) = belegteil(rest)?;
    let (authentifikatordaten, rest) = belegteil(rest)?;
    let (signatur, rest) = belegteil(rest)?;
    if !rest.is_empty() {
        return None;
    }
    Browserbeleg {
        clientdaten,
        authentifikatordaten,
        signatur,
    }
    .bestaetige(&challenge(aufgabe, zufall), &zugang.id, zugang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rsa_zugang_passt_mit_maximaler_kennung_in_das_dateiformat() -> Result<(), &'static str> {
        let modulus = vec![0xff; webauthn::MAX_RSA_BYTES];
        let exponent = [1, 0, 1];
        let zugang = Betriebsschluessel {
            verfahren: Verfahren::WindowsHello,
            nachweis: Zugang {
                id: vec![0x5a; webauthn::MAX_KENNUNG],
                schluessel: Schluessel::rs256(&modulus, &exponent).ok_or("RSA-Testmaterial")?,
                zaehler: 27,
            },
        };
        let konto = "U1234567";
        let text = schluessel_text(konto, &zugang);
        assert!(text.starts_with("ki-budget-hello-v2\n"));
        assert!(text.contains("\nwindows-hello\nrs256\n"));
        assert!(text.len() <= MAX_SCHLUESSEL_DATEI);

        let gelesen = parse_zugang(text.as_bytes(), konto).ok_or("RSA-Datei")?;
        assert_eq!(gelesen.nachweis.zaehler, 27);
        assert_eq!(gelesen.nachweis.id, zugang.nachweis.id);
        assert_eq!(gelesen.nachweis.schluessel, zugang.nachweis.schluessel);
        assert_eq!(gelesen.verfahren, Verfahren::WindowsHello);
        assert!(parse_zugang(text.as_bytes(), "U7654321").is_none());
        assert!(parse_zugang(text.replace("010001", "000101").as_bytes(), konto).is_none());
        Ok(())
    }
}
