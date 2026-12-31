//! Der gesicherte Programmstand: Start ohne Cargo nach einem Neustart (Maus, 05.11.2026).
//!
//! **Sichern:** Hat der Waechter den Dienst mit Cargo gebaut und laeuft dieser
//! `rueckfall::BESTAETIGEN_NACH` lang, kopiert der Dienst die gebauten Programme (`PROGRAMME`)
//! nach `daten/programm/<baum>/`, mit einem Abdruck (SHA-256) je Datei in `stand.txt`. Nur unter
//! drei Bedingungen: Der Projektordner ist sauber (`git status` ohne Eintrag), sein Baum ist
//! der, aus dem gebaut wurde, und genau dieser Baum hat das Gate bestanden
//! (`daten/geprueft.txt`, geschrieben von `run.cmd` und `run.cmd update`). Danach zeigt
//! `daten/programm/aktuell.txt` auf den neuen Stand.
//!
//! **Starten:** `DepotSchlopf.cmd` (und damit der Autostart) prueft den Stand vor dem Start.
//! Der Waechter nimmt den gesicherten Stand nur, wenn er `startklar` ist: Der Projektordner ist
//! sauber und steht auf genau diesem Baum, kein Update ist auf Probe, und jede Programmdatei hat
//! ihren Abdruck. Sonst baut er wie bisher mit Cargo. Die Auftraege des Dienstes (Kurse,
//! Termine, Papiertag) starten dann die gesicherten Programme direkt, ebenfalls ohne Cargo; nur
//! das Update braucht Cargo, denn es prueft mit dem ganzen Gate.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use depot_kern::abdruck::sha256_hex;

use crate::werkbank::{Art, Starter, cargo_starter, lies_falls_da, schreibe_ganz};

use depot_journal::programmbeleg::{AUFTRAGSPROGRAMM, geldstand, ist_baum};
pub use depot_journal::programmbeleg::{PROGRAMME, Stand, datei, lies};

/// Eine Zeile in `daten/geprueft.txt` (wie in `depot_lauf`): `geprueft-v1;<baum>`.
const GEPRUEFT_KOPF: &str = "geprueft-v1;";

pub fn ordner(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("programm")
}

fn aktuell_pfad(wurzel: &Path) -> PathBuf {
    ordner(wurzel).join("aktuell.txt")
}

pub fn geprueft_pfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("geprueft.txt")
}

fn git_roh(wurzel: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let aus = Command::new("git")
        .arg("-C")
        .arg(wurzel)
        .args(args)
        .output()
        .map_err(|e| format!("git nicht startbar: {e}"))?;
    if !aus.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&aus.stderr).trim()
        ));
    }
    Ok(aus.stdout)
}

fn git(wurzel: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&git_roh(wurzel, args)?)
        .trim()
        .to_string())
}

/// Nur lokale Titel zum laufenden Commit lesen, unabhängig vom aktuellen HEAD.
pub(crate) fn aenderungstitel(
    wurzel: &Path,
    version: &str,
    vorher: Option<&str>,
) -> Option<String> {
    use crate::rueckfall::ist_commit;
    if !ist_commit(version) || vorher.is_some_and(|alt| !ist_commit(alt)) {
        return None;
    }
    let (anzahl, bereich) = match vorher {
        Some(alt) => ("-21", format!("{alt}..{version}")),
        None => ("-1", version.to_owned()),
    };
    git(
        wurzel,
        &[
            "--no-lazy-fetch",
            "--no-replace-objects",
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-decorate",
            "--format=%cs%x09%s",
            anzahl,
            &bereich,
            "--",
        ],
    )
    .ok()
}

fn geldbeleg(wurzel: &Path, baum: &str) -> Result<Vec<u8>, String> {
    let commit = commit_fuer_baum(wurzel, baum).ok_or("Aktiver Commit fehlt.")?;
    let objekt = git_roh(
        wurzel,
        &["--no-replace-objects", "cat-file", "commit", &commit],
    )?;
    let liste = git_roh(
        wurzel,
        &[
            "--no-replace-objects",
            "ls-tree",
            "-r",
            "-t",
            "-z",
            "--full-tree",
            baum,
        ],
    )?;
    geldstand::beleg(&commit, baum, &objekt, &liste)
        .ok_or_else(|| "Geldrelevante Programmteile nicht nachweisbar.".into())
}

/// Nur feste Texte vom Wächter übernehmen, niemals Pfade oder Git-Ausgaben.
pub const BAUGRUND: &str = "DEPOT_BAUGRUND";
const ZUSAETZE: &str = "Bei der Prüfung gab es zusätzliche, nicht versionierte Dateien oder Ordner im Projektordner. Prüfe mit git status --short die Einträge mit ?? und verschiebe eigene Zusatzdateien bei Bedarf aus dem Projekt.";
const LOKAL: &str = "Bei der Prüfung gab es lokale Änderungen an versionierten Dateien. Prüfe sie mit git status --short und sichere eigene Änderungen.";
const GEMISCHT: &str = "Bei der Prüfung gab es lokale Änderungen und zusätzliche, nicht versionierte Dateien oder Ordner. Prüfe beides mit git status --short und sichere eigene Änderungen.";
const GIT: &str = "Git konnte den Projektstand nicht belegen. Prüfe im Projektordner git status und git rev-parse HEAD.";

pub fn fehlender_baunachweis(grund: Option<&str>) -> String {
    let grund = grund
        .filter(|g| [ZUSAETZE, LOKAL, GEMISCHT, GIT].contains(g))
        .unwrap_or("Der Dienst hat keinen Versionsnachweis vom Wächter erhalten.");
    format!(
        "Commit unbekannt. {grund} Dieser Bau wird nicht als Programmstand gesichert. Starte DepotSchlopf nach der Prüfung über DepotSchlopf.cmd neu."
    )
}

/// Der Baum, auf dem der Projektordner steht, wenn er sauber ist.
///
/// # Errors
/// Git antwortet nicht, oder es gibt Aenderungen oder unbekannte Dateien ausserhalb von
/// `.gitignore`: Dann ist nicht sicher, woraus gebaut wird.
pub fn sauberer_baum(wurzel: &Path) -> Result<String, String> {
    let status = git(wurzel, &["status", "--porcelain"]).map_err(|_| GIT)?;
    if !status.is_empty() {
        let zusatz = |zeile: &str| zeile.starts_with("?? ");
        return Err(
            match (status.lines().any(zusatz), status.lines().all(zusatz)) {
                (false, _) => LOKAL,
                (true, true) => ZUSAETZE,
                (true, false) => GEMISCHT,
            }
            .into(),
        );
    }
    let baum = git(wurzel, &["rev-parse", "--verify", "HEAD^{tree}"]).map_err(|_| GIT)?;
    if !ist_baum(&baum) {
        return Err(GIT.into());
    }
    Ok(baum)
}

/// Nennt den Commit nur, wenn HEAD denselben Quellbaum wie das Programm hat.
pub fn commit_fuer_baum(wurzel: &Path, baum: &str) -> Option<String> {
    let git = git(wurzel, &["rev-parse", "HEAD^{commit}", "HEAD^{tree}"]).ok()?;
    let mut zeilen = git.lines();
    let commit = zeilen.next()?;
    (ist_baum(commit) && zeilen.next() == Some(baum) && zeilen.next().is_none())
        .then(|| commit.to_owned())
}

/// Einmal beim Start oder Sichern prüfen. Der laufende Commit bleibt auch dann
/// maßgeblich, wenn sich HEAD inzwischen weiterbewegt hat.
pub fn neustart_meldung(wurzel: &Path, commit: Option<&str>, gesichert: &str) -> (bool, String) {
    let Some(commit) = commit.filter(|c| ist_baum(c)) else {
        return (
            true,
            "Commit unbekannt. Git konnte den laufenden Quellstand nicht eindeutig dem aktuellen Commit zuordnen. Prüfe git status und git rev-parse HEAD vor dem Neustart.".into(),
        );
    };
    match git(
        wurzel,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    ) {
        Ok(baum) if baum == gesichert => (false, "Beim Neustart läuft dieselbe Version.".into()),
        Ok(_) => (
            true,
            format!(
                "Die gesicherte Version weicht von der laufenden Version {} ab. Bitte prüfe die Installation vor dem Neustart.",
                crate::rueckfall::kurz(commit)
            ),
        ),
        Err(_) => (
            true,
            "Die gesicherte Version konnte nicht geprüft werden.".into(),
        ),
    }
}

/// Hat genau dieser Baum das Gate bestanden?
pub fn geprueft(wurzel: &Path, baum: &str) -> bool {
    lies_falls_da(&geprueft_pfad(wurzel)).is_ok_and(|t| {
        t.unwrap_or_default()
            .lines()
            .any(|z| z.strip_prefix(GEPRUEFT_KOPF) == Some(baum))
    })
}

/// Der zuletzt gesicherte Stand, mit geprueften Abdruecken.
///
/// # Errors
/// Datei unlesbar oder fremd, oder ein Programm fehlt oder weicht ab.
pub fn aktuell(wurzel: &Path) -> Result<Option<Stand>, String> {
    let Some(name) = lies_falls_da(&aktuell_pfad(wurzel))? else {
        return Ok(None);
    };
    let name = name.trim();
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("aktuell.txt: unbekannte Form".into());
    }
    let dir = ordner(wurzel).join(name);
    let text = lies_falls_da(&dir.join("stand.txt"))?.ok_or("stand.txt fehlt")?;
    let s = lies(&text, dir)?;
    for (n, soll) in &s.abdruecke {
        let ist = fs::read(s.programm(n))
            .map(|b| sha256_hex(&b))
            .map_err(|e| format!("{n}: {e}"))?;
        if &ist != soll {
            return Err(format!("{n}: Abdruck weicht ab"));
        }
    }
    Ok(Some(s))
}

/// Der gesicherte Stand, wenn der Waechter ihn ohne Cargo starten darf.
///
/// # Errors
/// Warum nicht, in Worten.
pub fn startklar(wurzel: &Path) -> Result<Stand, String> {
    if crate::rueckfall::offen_pfad(wurzel).exists() {
        return Err("Ein Update läuft zur Probe".into());
    }
    let s = aktuell(wurzel)?.ok_or("Kein Programmstand gesichert")?;
    let baum = sauberer_baum(wurzel)?;
    if baum != s.baum {
        return Err("Der Projektordner steht auf einem anderen Stand als der gesicherte.".into());
    }
    if !geprueft(wurzel, &baum) {
        return Err("Dieser Stand hat das Gate hier noch nicht bestanden".into());
    }
    Ok(s)
}

/// Sichert die Programme aus `von` als Stand des Baums `baum`.
///
/// # Errors
/// Der Baum ist nicht geprueft, der Projektordner nicht sauber oder auf anderem Stand, eine
/// Datei fehlt oder laesst sich nicht schreiben. Dann bleibt der alte Stand.
pub fn sichere(wurzel: &Path, baum: &str, von: &Path) -> Result<Stand, String> {
    if !ist_baum(baum) {
        return Err("Baum unbekannter Form".into());
    }
    if !geprueft(wurzel, baum) {
        return Err(
            "Dieser Stand hat das Gate hier noch nicht bestanden. Einmal run.cmd ausführen \
             oder ein Update einspielen."
                .into(),
        );
    }
    if sauberer_baum(wurzel)? != baum {
        return Err("Der Projektordner hat sich seit dem Bau bewegt".into());
    }
    let name: String = baum.chars().take(16).collect();
    let ziel = ordner(wurzel).join(&name);
    let beleg = geldbeleg(wurzel, baum)?;
    let stand = match aktuell(wurzel) {
        Ok(Some(s)) if s.baum == baum && s.abdruck(AUFTRAGSPROGRAMM).is_some() => {
            crate::werkbank::schreibe_bytes(&ziel.join(geldstand::DATEI), &beleg)?;
            s
        }
        _ => kopiere(baum, von, &ziel, &beleg)?,
    };
    let alt = lies_falls_da(&aktuell_pfad(wurzel)).ok().flatten();
    schreibe_ganz(&aktuell_pfad(wurzel), &format!("{name}\n"))?;
    aufraeumen(wurzel, &name, alt.as_deref().map(str::trim));
    Ok(stand)
}

fn kopiere(baum: &str, von: &Path, ziel: &Path, beleg: &[u8]) -> Result<Stand, String> {
    let neu = ziel.with_extension("neu");
    let _ = fs::remove_dir_all(&neu);
    fs::create_dir_all(&neu).map_err(|e| format!("{}: {e}", neu.display()))?;
    let mut abdruecke = Vec::new();
    for n in PROGRAMME {
        let q = von.join(datei(n));
        let bytes = fs::read(&q).map_err(|e| format!("{}: {e}", q.display()))?;
        let a = neu.join(datei(n));
        fs::write(&a, &bytes).map_err(|e| format!("{}: {e}", a.display()))?;
        // Unter Unix bleibt die Datei ausfuehrbar wie das Original.
        if let Ok(m) = fs::metadata(&q) {
            let _ = fs::set_permissions(&a, m.permissions());
        }
        abdruecke.push((n.to_string(), sha256_hex(&bytes)));
    }
    let stand = Stand {
        baum: baum.to_string(),
        ordner: ziel.to_path_buf(),
        abdruecke,
    };
    crate::werkbank::schreibe_bytes(&neu.join(geldstand::DATEI), beleg)?;
    schreibe_ganz(&neu.join("stand.txt"), &stand.als_text())?;
    let _ = fs::remove_dir_all(ziel);
    depot_journal::dateiersatz::ersetze(&neu, ziel)
        .map_err(|e| format!("{}: {e}", ziel.display()))?;
    Ok(stand)
}

/// Loescht alte Staende ausser dem neuen und dem vorigen. Was in Gebrauch ist (der laufende
/// Waechter unter Windows), bleibt einfach liegen.
fn aufraeumen(wurzel: &Path, neu: &str, vorher: Option<&str>) {
    let Ok(eintraege) = fs::read_dir(ordner(wurzel)) else {
        return;
    };
    for e in eintraege.flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let behalten = n == neu || Some(n.as_str()) == vorher;
        if !behalten && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

pub(crate) fn programmbefehl(programm: &Path, wurzel: &Path, args: &[&str]) -> Command {
    let mut c = Command::new(programm);
    c.current_dir(wurzel).args(args);
    c
}

/// Der Starter fuer Auftraege aus einem gesicherten Stand: Kurse, Termine, Papiertag und das
/// Einrichten des Journals direkt mit den Programmen des Stands; das Update ueber Cargo.
pub fn starter(stand: &Stand) -> Starter {
    let auftrag = stand.programm(AUFTRAGSPROGRAMM);
    let sammler = stand.programm("depot_sammler");
    let berater = stand.programm("depot_berater");
    let cargo = cargo_starter();
    Box::new(move |art: Art, wurzel: &Path| {
        let (programm, args): (&Path, &[&str]) = match art {
            Art::IbkrPapierproben | Art::IbkrEchthandel | Art::IbkrEchtWiederanlauf => {
                (&auftrag, art.argumente())
            }
            Art::Kurse
            | Art::Kursdiagnose
            | Art::KurseVon(_)
            | Art::Termine
            | Art::Nachrichten
            | Art::EstrIndex
            | Art::IbkrPapier
            | Art::IbkrEchtKontoart
            | Art::IbkrEchtAbgleich
            | Art::IbkrKursprobe
            | Art::IbkrHistorienprobe
            | Art::IbkrJournal
            | Art::IbkrAbgleich
            | Art::IbkrNeustartVorschau
            | Art::IbkrNeustart
            | Art::IbkrGeldbewegung
            | Art::Einrichten => (&sammler, art.argumente()),
            Art::Papier
            | Art::Papierdiagnose
            | Art::Vorbereiten
            | Art::Wochenrueckschau
            | Art::Modelltest
            | Art::Simulation
            | Art::Gemini
            | Art::NeuroFrage
            | Art::NeuroAbrechnung
            | Art::LokaleKi => (&berater, art.argumente()),
            Art::UpdatePruefen | Art::Update | Art::PapierAusgelassen | Art::Sicherung => {
                return cargo(art, wurzel);
            }
        };
        programmbefehl(programm, wurzel, args)
    })
}

/// Prüfgegenstand für die unabhängige technische Abnahme. Dieser Datensatz
/// bestätigt weder die Abnahme noch die persönliche Handelsfreigabe.
#[derive(Debug, PartialEq, Eq)]
pub struct Abnahmeziel {
    pub commit: String,
    pub build: String,
    pub festschreibung: String,
}

/// Bindet die vollständige Programmliste einschließlich Auftragsstelle.
/// Der Stand wird vor jeder Verwendung neu ermittelt.
///
/// # Errors
/// Ein fehlender oder veränderter Programmbeleg sperrt die Vorbereitung.
pub fn abnahmeziel(wurzel: &Path) -> Result<Abnahmeziel, String> {
    let stand = startklar(wurzel)?;
    let programm = depot_journal::programmbeleg::aktives_auftragsprogramm(&wurzel.join("daten"))?;
    if programm != stand.programm(AUFTRAGSPROGRAMM) || stand.abdruck(AUFTRAGSPROGRAMM).is_none() {
        return Err("Aktive Auftragsstelle weicht vom Programmstand ab.".into());
    }
    let commit = commit_fuer_baum(wurzel, &stand.baum).ok_or("Aktiver Commit fehlt.")?;
    let text = fs::read_to_string(wurzel.join("kodex/festschreibung.txt"))
        .map_err(|_| "Festschreibung fehlt.")?;
    if text.trim().is_empty() {
        return Err("Festschreibung ist leer.".into());
    }
    let ziel = Abnahmeziel {
        commit,
        build: sha256_hex(stand.als_text().as_bytes()),
        festschreibung: sha256_hex(text.replace("\r\n", "\n").as_bytes()),
    };
    if startklar(wurzel)? != stand
        || commit_fuer_baum(wurzel, &stand.baum).as_ref() != Some(&ziel.commit)
    {
        return Err("Stand während der Prüfung gewechselt.".into());
    }
    Ok(ziel)
}
