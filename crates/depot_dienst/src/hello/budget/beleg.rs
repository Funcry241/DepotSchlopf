//! Lokaler Betriebsschlüssel und Beleg für genau eine bestätigte KI-Budgetaufteilung.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::Path;
use std::sync::OnceLock;

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::ki_einstellungen::{self, KiBudgetPaket, KiBudgetStand};
use depot_kern::Zeitpunkt;
use depot_kern::abdruck::sha256_hex;
use ring::digest::{self, SHA256};

use crate::programmstand;
use crate::werkbank::Dienst;

use super::super::{
    hex_text, lies_hex,
    webauthn::{self, Zugang},
};
use super::Fehler;

const SCHLUESSEL_DATEI: &str = "ki-budget-hello.txt";
const SCHLUESSEL_KOPF: &str = "ki-budget-hello-v1";
const BELEG_KOPF: &[u8] = b"ki-budget-freigabe-v1\0";
const MAX_BELEG: usize = 4_096;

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

fn schluessel_text(konto: &str, zugang: &Zugang) -> String {
    format!(
        "{SCHLUESSEL_KOPF}\n{konto}\n{}\n{}\n{}\n",
        zugang.zaehler,
        hex_text(&zugang.id),
        hex_text(&zugang.schluessel)
    )
}

fn parse_zugang(eingabe: &[u8], konto: &str) -> Option<Zugang> {
    let text = std::str::from_utf8(eingabe).ok()?;
    let mut zeilen = text.lines();
    if zeilen.next()? != SCHLUESSEL_KOPF || zeilen.next()? != konto {
        return None;
    }
    let zugang: Zugang = Zugang {
        zaehler: zeilen.next()?.parse().ok()?,
        id: lies_hex(zeilen.next()?, 1_023)?,
        schluessel: lies_hex(zeilen.next()?, 65)?.try_into().ok()?,
    };
    (zugang.schluessel.first() == Some(&4) && schluessel_text(konto, &zugang) == text)
        .then_some(zugang)
}

fn lade_zugang(bereich: &Bereich<Echt>) -> Result<Option<Zugang>, Fehler> {
    let pfad = bereich.daten().join(SCHLUESSEL_DATEI);
    datei(&pfad, 4_096)?
        .map(|datei| parse_zugang(&datei, bereich.konto()).ok_or(Fehler::Stand))
        .transpose()
}

pub(super) fn lade_freigabestand(
    daten: &Path,
    bereich: &Bereich<Echt>,
) -> Result<(KiBudgetStand, Option<Zugang>), Fehler> {
    let budget = ki_einstellungen::budget_laden(daten).map_err(|_| Fehler::Stand)?;
    let mut zugang = lade_zugang(bereich)?;
    if let Some(beleg) = &budget.beleg {
        let schluessel = zugang.as_mut().ok_or(Fehler::Stand)?;
        let zaehler =
            alter_zaehler(beleg, bereich.konto(), schluessel, budget.paket).ok_or(Fehler::Stand)?;
        schluessel.zaehler = zaehler;
    }
    Ok((budget, zugang))
}

pub(super) fn schreibe_ersten_zugang(
    bereich: &Bereich<Echt>,
    zugang: &Zugang,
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
    pub zugang: Option<Zugang>,
    pub commit: String,
    pub grundlage: String,
}

impl Kontext {
    pub fn lesen(d: &Dienst, programm: ProgrammPruefer) -> Result<Self, Fehler> {
        let bereich = lade_bereich(d)?;
        let programm = programm(d)?;
        let daten = d.wurzel.join("daten");
        let (budget, zugang) = lade_freigabestand(&daten, &bereich)?;
        let profil_papier = ki_einstellungen::lesen(&daten).map_err(|_| Fehler::Stand)?;
        let profile = sha256_hex(
            format!(
                "{}\n{}",
                ki_einstellungen::als_text(profil_papier),
                ki_einstellungen::als_text(ki_einstellungen::echt_profil())
            )
            .as_bytes(),
        );
        let schluessel = zugang.as_ref().map_or_else(String::new, |zugang| {
            sha256_hex(schluessel_text(bereich.konto(), zugang).as_bytes())
        });
        let kennung = zugang
            .as_ref()
            .map(|z| sha256_hex(&z.id))
            .unwrap_or_default();
        let grundlage = format!(
            "konto={}\nkennung={kennung}\ncommit={}\nprogramm={}\nfestschreibung={}\nbudget={}\nbisher={}\nprofile={profile}\nhalt={}\nschluessel={schluessel}\n",
            bereich.konto(),
            programm.commit,
            programm.beleg,
            programm.festschreibung,
            budget.abdruck,
            betragsfolge(budget.paket),
            haltabdruck(&daten)?,
        );
        Ok(Self {
            bereich,
            budget,
            zugang,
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
    pub fn bestaetige(&self, challenge: &[u8; 32], id: &[u8], zugang: &Zugang) -> Option<u32> {
        webauthn::bestaetige(
            challenge,
            self.clientdaten,
            self.authentifikatordaten,
            self.signatur,
            id,
            zugang,
        )
    }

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

fn alter_zaehler(text: &str, konto: &str, zugang: &Zugang, paket: KiBudgetPaket) -> Option<u32> {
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
