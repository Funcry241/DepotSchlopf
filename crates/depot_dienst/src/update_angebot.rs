//! Das vom Updater gespeicherte Angebot. Der Updater prüft die Freigabe vor dem Bauen erneut.

use std::fs::{self, File, TryLockError};
use std::path::Path;

use crate::rueckfall::ist_commit;

#[derive(Debug)]
pub(crate) struct Angebot {
    pub alt: String,
    pub neu: String,
    pub abdruck: Option<String>,
    pub datum: Option<depot_kern::Datum>,
    pub titel: String,
    pub pakete: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Freigabe {
    #[default]
    Offen,
    Wartet,
    Erteilt,
    Fehler,
}

impl Angebot {
    pub fn laden(wurzel: &Path) -> Option<Self> {
        let text = fs::read_to_string(wurzel.join("daten/update_angebot.txt")).ok()?;
        let (kopf, text) = text.split_once('\n')?;
        let mut felder = kopf.split(';');
        let alt = felder
            .next()
            .filter(|f| *f == "update-angebot-v1")
            .and(felder.next())?;
        let neu = felder.next()?;
        let abdruck = felder.next()?;
        if felder.next().is_some() || !ist_commit(alt) || !ist_commit(neu) || alt == neu {
            return None;
        }
        let abdruck = match abdruck {
            "-" => None,
            a if a.len() == 64 && ist_commit(a) && !text.trim().is_empty() => Some(a.into()),
            _ => return None,
        };
        // Ältere Angebote enthalten entweder nur Titel oder den gesamten Dialogtext.
        let (datum, titel, pakete) = if let Some(rest) = text.strip_prefix("vorschau-v1;") {
            let (tag, inhalt) = rest.split_once('\n')?;
            let (titel, pakete) = inhalt.split_once("\n\n")?;
            if abdruck.is_some() && pakete.trim().is_empty() {
                return None;
            }
            (depot_kern::Datum::lies(tag), titel, pakete)
        } else if abdruck.is_some() {
            let titel = text
                .split_once("\nÄnderungen:\n")
                .and_then(|(_, t)| t.split_once("\n\nNeue oder geänderte Paketversionen"))
                .map_or("", |(titel, _)| titel);
            (None, titel, text)
        } else {
            (None, text, "")
        };
        Some(Self {
            alt: alt.into(),
            neu: neu.into(),
            abdruck,
            datum,
            titel: titel.into(),
            pakete: pakete.into(),
        })
    }

    pub fn passt(&self, version: Option<&str>) -> bool {
        version.is_none_or(|stand| stand == self.alt)
    }

    pub fn freigabe(&self, wurzel: &Path) -> Freigabe {
        let Some(abdruck) = &self.abdruck else {
            return Freigabe::Erteilt;
        };
        let zeile = format!("update-lock-v1;{};{abdruck}", self.neu);
        match fs::read_to_string(wurzel.join("daten/update_abhaengigkeiten.txt")) {
            Ok(text) if text.lines().any(|z| z == zeile) => return Freigabe::Erteilt,
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Freigabe::Fehler,
            _ => {}
        }
        let pfad = wurzel.join(format!("daten/update-dialog-{}.lock", self.neu));
        match File::options().read(true).write(true).open(pfad) {
            Ok(f) => match f.try_lock() {
                Ok(()) => Freigabe::Offen,
                Err(TryLockError::WouldBlock) => Freigabe::Wartet,
                Err(TryLockError::Error(_)) => Freigabe::Fehler,
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Freigabe::Offen,
            Err(_) => Freigabe::Fehler,
        }
    }
}

/// Änderungsumfang des laufenden Dienstes. Ohne Updatebeleg ist nur der
/// einzelne laufende Commit bekannt, nicht der Umfang einer Installation.
pub(crate) struct Installation {
    pub bestaetigt: Option<depot_kern::Zeitpunkt>,
    pub datum: Option<depot_kern::Datum>,
    pub titel: Vec<String>,
}

impl crate::werkbank::Dienst {
    pub(crate) fn installation(&self) -> Option<&Installation> {
        let version = self.version.as_deref().filter(|v| ist_commit(v))?;
        if self.update_offen() {
            return None;
        }
        let beleg = {
            let z = self.sperre();
            if z.update_angebot().is_some_and(|a| a.alt == version) {
                return None;
            }
            let e = z.update_ergebnisse.iter().rev().find(|e| e.neu == version);
            if e.is_some_and(|e| e.phase != crate::aktualisierung::Phase::Bestaetigt) {
                return None;
            }
            e.map(|e| (e.vorher.clone(), e.zeit))
        };
        // Erst nach Freigabe der Werkbank lesen, einmal je Dienststart.
        Some(self.installation.get_or_init(|| {
            let (datum, titel) =
                aenderungen(&self.wurzel, version, beleg.as_ref().map(|b| b.0.as_str()))
                    .unwrap_or_default();
            Installation {
                bestaetigt: beleg.map(|b| b.1),
                datum,
                titel,
            }
        }))
    }
}

fn aenderungen(
    wurzel: &Path,
    version: &str,
    vorher: Option<&str>,
) -> Option<(Option<depot_kern::Datum>, Vec<String>)> {
    let mut git = std::process::Command::new("git");
    git.current_dir(wurzel).env("GIT_NO_LAZY_FETCH", "1").args([
        "--no-replace-objects",
        "log",
        "--topo-order",
        "--no-show-signature",
        "--no-decorate",
        "--format=%cs%x09%s",
    ]);
    if let Some(alt) = vorher {
        if !ist_commit(alt) {
            return None;
        }
        git.args(["-21", &format!("{alt}..{version}")]);
    } else {
        git.args(["-1", version]);
    }
    let aus = git.arg("--").output().ok()?;
    if !aus.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&aus.stdout);
    let datum = text
        .split_whitespace()
        .next()
        .and_then(depot_kern::Datum::lies);
    let schutz = crate::protokoll::Schutz::laden();
    let titel = text
        .lines()
        .filter_map(|zeile| {
            let (_, titel) = zeile.split_once('\t')?;
            let titel = titel.trim();
            (!titel.is_empty()).then(|| schutz.bereinige(titel).chars().take(240).collect())
        })
        .collect();
    Some((datum, titel))
}
