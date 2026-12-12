//! Bindet die Freigabe an den laufenden Dienst und dessen aktuellen Stand.
use super::super::schluesselregister::Schluesselregister;
use super::{Fehler, registerbeleg};
use crate::{programmstand, werkbank::Dienst};
use depot_journal::bereich::{Bereich, Echt};
use depot_journal::ki_einstellungen::{self, KiBudgetStand};
use depot_kern::abdruck::sha256_hex;
use ring::digest::{self, SHA256};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use depot_journal::freigaben::beleg::datei;
pub(super) use depot_journal::freigaben::beleg::{
    Betriebsschluessel, betragsfolge, challenge, lade_register, schreibe_ersten_zugang,
};

pub(super) fn lade_freigabestand(
    daten: &Path,
    bereich: &Bereich<Echt>,
) -> Result<(KiBudgetStand, Option<Schluesselregister>), Fehler> {
    Ok(depot_journal::freigaben::beleg::lade_freigabestand(
        daten, bereich,
    )?)
}

pub(super) fn lade_bereich(d: &Dienst) -> Result<Bereich<Echt>, Fehler> {
    Bereich::<Echt>::laden(&d.wurzel.join("daten"))
        .map_err(|_| Fehler::Stand)?
        .ok_or(Fehler::Konto)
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
