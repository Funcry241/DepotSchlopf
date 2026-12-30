//! Der gepruefte Stand (R28, 1·R04, K14-01).
//!
//! Gate und Export nehmen denselben festgehaltenen Stand. Vor dem Gate haelt der Lauf den
//! Git-Index einmal als Baum fest (`git write-tree`) und schreibt jede gewoehnliche Datei
//! dieses Baums Byte fuer Byte aus ihrem Blob in eine eigene Arbeitskopie ausserhalb des
//! Projektordners (`ablage`), ohne Filter von Git (Zeilenenden, Attribute). Das Gate laeuft in
//! dieser Kopie, der Export nimmt dieselben Blobs. Was nur im Arbeitsbaum liegt, sehen also
//! weder Gate noch Export, gleich was Git ueber den Arbeitsbaum meldet. Nach dem Gate wird die
//! Kopie Byte fuer Byte mit den Blobs verglichen; weicht sie ab oder kam eine Datei hinzu, ist
//! der Lauf gescheitert, und der Export nennt den Quellstand ungeprueft.
//!
//! **Grenze:** Eine Aenderung an der Kopie, die waehrend des Gates entsteht und vor seinem Ende
//! genau zurueckgenommen wird, sieht der Vergleich nicht. Die Kopie gehoert nur dem Lauf.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use sha2::{Digest, Sha256};

use crate::export::{Lauf, Schritt, hat_git};

/// Ordner fuer Kopie und Build-Ordner des Gates: im temporaeren Ordner des Systems, je
/// Projektordner ein eigener, fest benannter. Ausserhalb des Projekts erbt Cargo dort keine
/// Konfiguration aus dem Projektordner, auch keine nicht vorgemerkte (K14-02). Fest bleibt er,
/// damit die Abhaengigkeiten nicht jedes Mal neu bauen.
pub fn ablage(wurzel: &Path) -> PathBuf {
    let abdruck = Sha256::digest(wurzel.to_string_lossy().as_bytes());
    let kurz: String = abdruck.iter().take(8).fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    });
    std::env::temp_dir().join(format!("depotschlopf-{kurz}"))
}

/// Build-Ordner des Gates neben der Kopie. Teilte es den des Projekts, koennte Cargo veraltete
/// Ergebnisse des einen fuer den anderen halten.
pub fn bau_ordner(wurzel: &Path) -> PathBuf {
    ablage(wurzel).join("bau")
}

/// Der Ordner der Cargo-Einstellungen des Nutzers: `CARGO_HOME`, sonst `.cargo` im
/// Benutzerordner.
fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".cargo"))
        })
}

/// Cargo-Konfigurationen in den Ordnern oberhalb der Kopie. Cargo liest sie alle; die Kopie
/// selbst bringt nur, was im festgehaltenen Stand steht. Die Einstellungen des Nutzers in
/// `cargo_home` gehoeren zur Werkzeugkette und zaehlen nicht.
pub fn fremde_cargo_konfiguration(kopie: &Path, cargo_home: Option<&Path>) -> Vec<PathBuf> {
    kopie
        .ancestors()
        .skip(1)
        .map(|a| a.join(".cargo"))
        .filter(|d| cargo_home != Some(d.as_path()))
        .flat_map(|d| [d.join("config.toml"), d.join("config")])
        .filter(|f| f.exists())
        .collect()
}

/// Ist das eine Umgebungsvariable, die beeinflusst, wie Cargo, Rust oder Git arbeiten?
/// Ausgenommen sind die Orte der Werkzeuge und die Netzangaben fuer das Laden von
/// Abhaengigkeiten, deren Inhalt `Cargo.lock` mit Pruefsummen festlegt.
fn bau_variable(name: &str) -> bool {
    let bau = ["CARGO", "RUST", "GIT_"]
        .iter()
        .any(|p| name.starts_with(p));
    let erlaubt = ["CARGO_HOME", "RUSTUP_HOME"].contains(&name)
        || name.starts_with("CARGO_HTTP_")
        || name.starts_with("CARGO_NET_");
    bau && !erlaubt
}

/// Der Aufruf des Gates in `dir` mit dem Build-Ordner `bau`. Das Gate erbt keine
/// Bau-Einstellungen aus der Umgebung (K14-02).
pub fn gate_befehl(dir: &Path, bau: &Path, args: &[String]) -> Command {
    let mut c = cargo_befehl(dir, bau);
    c.args(["run", "--quiet", "-p", "depot_kodex", "--"])
        .args(args);
    c
}

pub fn cargo_befehl(dir: &Path, bau: &Path) -> Command {
    let mut c = Command::new("cargo");
    c.current_dir(dir);
    for (k, _) in std::env::vars_os() {
        if bau_variable(&k.to_string_lossy()) {
            c.env_remove(k);
        }
    }
    // Die Prüfkopie enthält die Bytes der Git-Blobs. Auch Git-Aufrufe des Gates
    // und seiner Test-Repositories müssen LF behalten, unabhängig von Nutzer- und Systemconfig.
    c.envs([
        ("GIT_CONFIG_COUNT", "2"),
        ("GIT_CONFIG_KEY_0", "core.autocrlf"),
        ("GIT_CONFIG_VALUE_0", "false"),
        ("GIT_CONFIG_KEY_1", "core.eol"),
        ("GIT_CONFIG_VALUE_1", "lf"),
    ]);
    c.env("CARGO_TARGET_DIR", bau);
    c
}

#[cfg(test)]
mod fristtest;

// Die Prüfkinder erhalten eine eigene Ausgabeleitung. Ein übrig gebliebener
// Enkel kann so die Leseschleife des Dienstes nicht am Ende hindern.
pub(crate) fn prueflauf(
    befehl: &mut Command,
    abgelaufen: impl Fn() -> bool,
) -> Result<Option<std::process::ExitStatus>, String> {
    use std::io;
    use std::time::Duration;
    if abgelaufen() {
        return Ok(None);
    }
    let (mut eingang, ausgang) = io::pipe().map_err(|e| e.to_string())?;
    let (fertig, ende) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let _ = io::copy(&mut eingang, &mut io::stderr());
            let _ = fertig.send(());
        })
        .map_err(|e| format!("Protokoll der Prüfung nicht startbar: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        befehl.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        befehl.creation_flags(0x0800_0000);
    }
    let mut kind = befehl
        .stdin(Stdio::null())
        .stdout(ausgang.try_clone().map_err(|e| e.to_string())?)
        .stderr(ausgang)
        .spawn()
        .map_err(|e| format!("Prüfung nicht startbar: {e}"))?;
    befehl.stdout(Stdio::inherit()).stderr(Stdio::inherit());
    let ergebnis = loop {
        match kind.try_wait() {
            Ok(Some(status)) => break Ok(Some(status)),
            Ok(None) if !abgelaufen() => std::thread::sleep(Duration::from_millis(200)),
            zustand => {
                if let Err(grund) = baum_beenden(&mut kind) {
                    // Keinen zweiten Bau auf derselben möglicherweise belegten Kopie.
                    if let Some((_, Some(pfad))) =
                        befehl.get_envs().find(|(k, _)| *k == "CARGO_TARGET_DIR")
                        && let Some(ablage) = Path::new(pfad).parent()
                        && let Ok(mut datei) = fs::File::create_new(ablage.join(ABBRUCH_OFFEN))
                    {
                        use std::io::Write;
                        let _ =
                            datei.write_all("Update-Prüfung nicht sicher beendet.\n".as_bytes());
                    }
                    break Err(format!(
                        "Ende der Update-Prüfung unklar. {grund} Vor dem nächsten Versuch den Rechner neu starten und den Abbruchvermerk prüfen."
                    ));
                }
                break zustand
                    .map(|_| None)
                    .map_err(|e| format!("Prüfung nicht lesbar: {e}"));
            }
        }
    };
    let _ = ende.recv_timeout(Duration::from_secs(2));
    ergebnis
}

pub(crate) const ABBRUCH_OFFEN: &str = "update-abbruch-offen.txt";

fn warte_begrenzt(kind: &mut std::process::Child) -> Option<std::process::ExitStatus> {
    let beginn = std::time::Instant::now();
    while beginn.elapsed() < std::time::Duration::from_secs(10) {
        match kind.try_wait() {
            Ok(Some(status)) => return Some(status),
            Err(_) => break,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
        }
    }
    let _ = kind.kill();
    kind.try_wait().ok().flatten()
}

fn baum_beenden(kind: &mut std::process::Child) -> Result<(), String> {
    // Ausschließlich die eigene laufende Prüfung. Die Nummer wird weder
    // gespeichert noch nach dem Abholen des Prozessendes erneut verwendet.
    if matches!(kind.try_wait(), Ok(Some(_))) {
        return Ok(());
    }
    #[cfg(unix)]
    let stop = (kind.id() > 1).then(|| {
        Command::new("/bin/kill")
            .args(["-KILL", "--", &format!("-{}", kind.id())])
            .spawn()
    });
    #[cfg(windows)]
    let stop = crate::update::update_dialog::pruefbaum_stoppen(kind.id());
    #[cfg(not(any(unix, windows)))]
    let stop: Option<std::io::Result<std::process::Child>> = None;
    let baum = stop
        .ok_or_else(|| "Abbruchwerkzeug nicht verfügbar.".to_owned())
        .and_then(|hilfe| hilfe.map_err(|e| format!("Abbruchwerkzeug nicht startbar: {e}.")))
        .and_then(|mut hilfe| {
            let status = warte_begrenzt(&mut hilfe)
                .ok_or_else(|| "Ende des Abbruchwerkzeugs nicht bestätigt.".to_owned())?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("Abbruchwerkzeug meldet {status}."))
            }
        });
    if baum.is_err() {
        let _ = kind.kill();
    }
    let ende = warte_begrenzt(kind);
    baum?;
    ende.map(|_| ())
        .ok_or_else(|| "Ende des Prüfprozesses nicht bestätigt.".into())
}

/// Der festgehaltene Stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Abbild {
    /// Der Baum des Index beim Festhalten.
    pub baum: String,
    /// Jede gewoehnliche Datei des Baums mit ihrem Blob, nach Pfad sortiert.
    pub dateien: Vec<(String, String)>,
    /// Die Arbeitskopie, in der das Gate prueft.
    pub kopie: PathBuf,
}

pub fn git_roh(dir: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    // Feste Angaben fuer `commit-tree`: Der Lauf braucht keine Identitaet des Nutzers.
    let aus = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "DepotSchlopf")
        .env("GIT_AUTHOR_EMAIL", "lauf@depotschlopf.invalid")
        .env("GIT_COMMITTER_NAME", "DepotSchlopf")
        .env("GIT_COMMITTER_EMAIL", "lauf@depotschlopf.invalid")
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

pub fn git_text(dir: &Path, args: &[&str]) -> Result<String, String> {
    Ok(String::from_utf8_lossy(&git_roh(dir, args)?)
        .trim()
        .to_string())
}

/// Ein Git-Prozess pro Durchgang wie in depot_kodex::git::index_inhalte.
/// Nur festgehaltene Objektkennungen verwenden, den Index nie erneut lesen.
/// Anfrage und Antwort wechseln sich ab, damit keine der beiden Leitungen blockiert.
/// Neben Pfad und Blob kann der Aufrufer etwa das Ausführungsrecht mitgeben.
pub(crate) fn lies_blobs<'a, T>(
    wurzel: &Path,
    dateien: impl Iterator<Item = (&'a str, &'a str, T)>,
    mut verarbeite: impl FnMut(&str, Vec<u8>, T) -> Result<(), String>,
) -> Result<(), String> {
    let mut dateien = dateien.peekable();
    if dateien.peek().is_none() {
        return Ok(());
    }
    let mut kind = Command::new("git")
        .arg("-C")
        .arg(wurzel)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("git cat-file nicht startbar: {e}"))?;
    let ergebnis = (|| -> Result<(), String> {
        let mut eingabe = kind.stdin.take().ok_or("Git-Eingabe fehlt")?;
        let mut ausgabe = BufReader::new(kind.stdout.take().ok_or("Git-Ausgabe fehlt")?);
        for (pfad, blob, zusatz) in dateien {
            let inhalt = lies_batch_blob(&mut eingabe, &mut ausgabe, blob)
                .map_err(|e| format!("{pfad} (Index): nicht lesbar: {e}"))?;
            verarbeite(pfad, inhalt, zusatz)?;
        }
        Ok(())
    })();
    if ergebnis.is_err() {
        let _ = kind.kill();
    }
    let status = kind.wait();
    ergebnis?;
    let status = status.map_err(|e| format!("git cat-file: {e}"))?;
    if !status.success() {
        return Err(format!("git cat-file: {status}"));
    }
    Ok(())
}

fn lies_batch_blob(
    eingabe: &mut impl std::io::Write,
    ausgabe: &mut impl BufRead,
    blob: &str,
) -> Result<Vec<u8>, String> {
    if !matches!(blob.len(), 40 | 64) || !blob.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("ungültige Git-Objektkennung".into());
    }
    writeln!(eingabe, "{blob}").map_err(|e| e.to_string())?;
    eingabe.flush().map_err(|e| e.to_string())?;
    let mut kopf = String::new();
    ausgabe.read_line(&mut kopf).map_err(|e| e.to_string())?;
    let mut felder = kopf.split_ascii_whitespace();
    if felder.next() != Some(blob) || felder.next() != Some("blob") {
        return Err("Git lieferte keinen passenden Blob".into());
    }
    let laenge = felder
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|_| felder.next().is_none())
        .ok_or("ungültige Länge in der Git-Antwort")?;
    let mut inhalt = Vec::new();
    ausgabe
        .take(laenge)
        .read_to_end(&mut inhalt)
        .map_err(|e| e.to_string())?;
    let mut ende = [0_u8];
    ausgabe.read_exact(&mut ende).map_err(|e| e.to_string())?;
    if u64::try_from(inhalt.len()).ok() != Some(laenge) || ende != *b"\n" {
        return Err("unvollständiger Blob in der Git-Antwort".into());
    }
    Ok(inhalt)
}

/// Die gewoehnlichen Dateien eines Baums: Pfad, Blob, ausfuehrbar.
fn dateien_im_baum(wurzel: &Path, baum: &str) -> Result<Vec<(String, String, bool)>, String> {
    let roh = git_roh(wurzel, &["ls-tree", "-r", "-z", "--full-tree", baum])?;
    let mut aus = Vec::new();
    for zeile in roh.split(|b| *b == 0).filter(|z| !z.is_empty()) {
        let zeile = String::from_utf8(zeile.to_vec())
            .map_err(|_| "Baumzeile ist kein UTF-8".to_string())?;
        // "<modus> <typ> <objekt>\t<pfad>"
        let (kopf, pfad) = zeile
            .split_once('\t')
            .ok_or_else(|| format!("Baumzeile nicht lesbar: {zeile}"))?;
        let teile: Vec<&str> = kopf.split(' ').collect();
        let [modus, typ, objekt] = teile.as_slice() else {
            return Err(format!("Baumzeile nicht lesbar: {zeile}"));
        };
        if *typ == "blob" && (*modus == "100644" || *modus == "100755") {
            aus.push((pfad.to_string(), (*objekt).to_string(), *modus == "100755"));
        }
    }
    Ok(aus)
}

/// Setzt das Ausfuehrungsrecht unter Unix; unter Windows gibt es keins.
fn ausfuehrbar(p: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(p, fs::Permissions::from_mode(0o755))
            .map_err(|e| format!("{}: {e}", p.display()))?;
    }
    // Unter Windows bleibt nur zu pruefen, dass die Datei da ist.
    fs::metadata(p)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// Entfernt eine fruehere Kopie samt ihrer Anmeldung bei Git.
fn alte_kopie_weg(wurzel: &Path, kopie: &Path) -> Result<(), String> {
    let pfad = kopie.to_string_lossy();
    let _ = git_roh(wurzel, &["worktree", "remove", "--force", &pfad]);
    match fs::remove_dir_all(kopie) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: nicht entfernbar: {e}", kopie.display())),
    }
    git_roh(wurzel, &["worktree", "prune"]).map(|_| ())
}

/// Haelt den Index als Baum fest und legt die Arbeitskopie an. Ohne Git `None`.
///
/// # Errors
/// Git fehlt, der Index ist nicht lesbar oder hat offene Konflikte, oder die Kopie laesst sich
/// nicht anlegen.
pub fn festhalten(wurzel: &Path) -> Result<Option<Abbild>, String> {
    festhalten_in(wurzel, &ablage(wurzel))
}

/// Wie `festhalten`, mit der Kopie unter `ablage/stand`.
///
/// # Errors
/// Wie `festhalten`; dazu, wenn oberhalb der Kopie eine fremde Cargo-Konfiguration liegt.
pub fn festhalten_in(wurzel: &Path, ablage: &Path) -> Result<Option<Abbild>, String> {
    if !hat_git(wurzel)? {
        return Ok(None);
    }
    let baum = git_text(wurzel, &["write-tree"])?;
    let kopf = git_text(wurzel, &["rev-parse", "--verify", "-q", "HEAD"]).ok();
    let mut commit_args = vec!["commit-tree", baum.as_str(), "-m", "geprüfter Stand"];
    if let Some(k) = &kopf {
        commit_args.extend(["-p", k.as_str()]);
    }
    let commit = git_text(wurzel, &commit_args)?;
    kopie_anlegen(wurzel, &ablage.join("stand"), baum, &commit).map(Some)
}

/// Legt die Arbeitskopie eines vorhandenen Commits unter `ablage/<name>` an, Byte fuer Byte aus
/// seinen Blobs wie bei `festhalten` (fuer das Update).
///
/// # Errors
/// Der Commit ist unbekannt, die Kopie laesst sich nicht anlegen, oder oberhalb der Kopie liegt
/// eine fremde Cargo-Konfiguration.
pub fn festhalten_commit(
    wurzel: &Path,
    ablage: &Path,
    name: &str,
    commit: &str,
) -> Result<Abbild, String> {
    let baum = git_text(
        wurzel,
        &["rev-parse", "--verify", &format!("{commit}^{{tree}}")],
    )?;
    kopie_anlegen(wurzel, &ablage.join(name), baum, commit)
}

fn kopie_anlegen(
    wurzel: &Path,
    kopie: &Path,
    baum: String,
    commit: &str,
) -> Result<Abbild, String> {
    let dateien = dateien_im_baum(wurzel, &baum)?;
    let kopie = kopie.to_path_buf();
    alte_kopie_weg(wurzel, &kopie)?;
    let pfad = kopie.to_string_lossy();
    git_roh(
        wurzel,
        &[
            "worktree",
            "add",
            "-q",
            "--no-checkout",
            "--detach",
            &pfad,
            commit,
        ],
    )?;
    let auftraege = dateien.iter().map(|(p, b, x)| (p.as_str(), b.as_str(), *x));
    lies_blobs(wurzel, auftraege, |datei, inhalt, x| {
        let ziel = kopie.join(datei);
        if let Some(eltern) = ziel.parent() {
            fs::create_dir_all(eltern).map_err(|e| format!("{datei}: {e}"))?;
        }
        fs::write(&ziel, inhalt).map_err(|e| format!("{datei}: {e}"))?;
        if x {
            ausfuehrbar(&ziel)?;
        }
        Ok(())
    })?;
    // Index der Kopie auf den festgehaltenen Stand, ohne die Dateien anzufassen.
    git_roh(&kopie, &["reset", "-q"])?;
    let fremd = fremde_cargo_konfiguration(&kopie, cargo_home().as_deref());
    if !fremd.is_empty() {
        return Err(format!(
            "Cargo-Konfiguration oberhalb der Kopie würde das Gate beeinflussen: {}",
            fremd
                .iter()
                .map(|f| f.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(Abbild {
        baum,
        dateien: dateien.into_iter().map(|(p, b, _)| (p, b)).collect(),
        kopie,
    })
}

/// Alle Dateien der Kopie ausser `.git` und dem Build-Ordner `target/`, relativ und mit `/`.
fn dateien_der_kopie(dir: &Path, rel: &str, aus: &mut Vec<String>, fehler: &mut Vec<String>) {
    let eintraege = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            fehler.push(format!("{rel}: nicht lesbar: {e}"));
            return;
        }
    };
    for e in eintraege {
        let e = match e {
            Ok(e) => e,
            Err(err) => {
                fehler.push(format!("{rel}: nicht lesbar: {err}"));
                continue;
            }
        };
        let name = e.file_name().to_string_lossy().into_owned();
        let pfad = if rel.is_empty() {
            name
        } else {
            format!("{rel}/{name}")
        };
        if pfad == ".git" || pfad == "target" {
            continue;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => dateien_der_kopie(&e.path(), &pfad, aus, fehler),
            Ok(t) if t.is_file() => aus.push(pfad),
            Ok(_) => fehler.push(format!("{pfad}: weder Datei noch Ordner")),
            Err(err) => fehler.push(format!("{pfad}: nicht lesbar: {err}")),
        }
    }
}

/// Was die Kopie nach dem Gate vom festgehaltenen Stand trennt; leer, wenn sie Byte fuer Byte
/// gleich ist.
pub fn vergleiche(wurzel: &Path, abbild: &Abbild) -> Vec<String> {
    let mut vorhanden = Vec::new();
    let mut probleme = Vec::new();
    dateien_der_kopie(&abbild.kopie, "", &mut vorhanden, &mut probleme);
    let soll: BTreeMap<&str, &str> = abbild
        .dateien
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_str()))
        .collect();
    for p in &vorhanden {
        if !soll.contains_key(p.as_str()) {
            probleme.push(format!("{p}: im festgehaltenen Stand nicht enthalten"));
        }
    }
    let auftraege = soll.into_iter().map(|(p, b)| (p, b, ()));
    let ergebnis = lies_blobs(wurzel, auftraege, |p, erwartet, ()| {
        match fs::read(abbild.kopie.join(p)) {
            Ok(i) if i == erwartet => {}
            Ok(_) => probleme.push(format!("{p}: während des Gates geändert")),
            Err(e) => probleme.push(format!("{p}: nicht lesbar: {e}")),
        }
        Ok(())
    });
    if let Err(e) = ergebnis {
        probleme.push(e);
    }
    probleme.sort();
    probleme
}

/// Hinweis fuer den Menschen: was im Arbeitsbaum anders ist und deshalb weder geprueft noch
/// exportiert wird. Nur ein Hinweis nach Git; die Zusage haengt nicht daran.
fn hinweise(wurzel: &Path) -> Vec<String> {
    git_roh(
        wurzel,
        &["status", "--porcelain", "-z", "--untracked-files=all"],
    )
    .map(|roh| {
        roh.split(|b| *b == 0)
            // "XY pfad": Y ist der Arbeitsbaum gegen den Index; "??" heisst unverfolgt.
            .filter(|z| z.get(1).is_some_and(|y| *y != b' '))
            .filter_map(|z| z.get(3..))
            .filter(|p| !p.is_empty())
            .map(|p| {
                format!(
                    "Hinweis: {} ist nicht vorgemerkt, weder geprüft noch exportiert",
                    String::from_utf8_lossy(p)
                )
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Haelt den Stand fest, fuehrt die Pruefung in seiner Kopie aus und vergleicht danach. Der
/// Schritt `stand` scheitert, wenn Gate und Export nicht denselben Stand saehen. Ohne Git
/// prueft das Gate den Projektordner, und es gibt keinen Quellstand.
pub fn gepruefter_lauf(
    wurzel: &Path,
    befehl: String,
    mut konsole: String,
    mut warnungen: Vec<String>,
    pruefung: impl FnOnce(&Path, &mut String) -> i32,
) -> Lauf {
    let mut probleme = Vec::new();
    let (exit, abbild) = match festhalten(wurzel) {
        Ok(Some(a)) => {
            warnungen.extend(hinweise(wurzel));
            let exit = pruefung(&a.kopie, &mut konsole);
            probleme = vergleiche(wurzel, &a);
            (exit, Some(a))
        }
        Ok(None) => (pruefung(wurzel, &mut konsole), None),
        Err(e) => {
            probleme.push(format!(
                "Stand nicht festhaltbar, Gate nicht ausgeführt: {e}"
            ));
            (1, None)
        }
    };
    for p in &probleme {
        let z = format!("[DepotSchlopf] Quellstand ungeprüft: {p}\n");
        eprint!("{z}");
        konsole.push_str(&z);
        warnungen.push(format!("Quellstand ungeprüft: {p}"));
    }
    Lauf {
        befehl,
        schritte: vec![
            Schritt {
                name: "kodex".into(),
                exit,
            },
            Schritt {
                name: "stand".into(),
                exit: i32::from(!probleme.is_empty()),
            },
        ],
        konsole,
        warnungen,
        abbild,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpassende_oder_unvollstaendige_antwort_scheitert() {
        let id = "a".repeat(40);
        for antwort in [
            format!("{id} missing\n"),
            format!("{} blob 1\nx\n", "b".repeat(40)),
            format!("{id} tree 1\nx\n"),
            format!("{id} blob 4\nx\n"),
            format!("{id} blob 1\nx!"),
            format!("{id} blob 1 extra\nx\n"),
        ] {
            assert!(lies_batch_blob(&mut Vec::new(), &mut antwort.as_bytes(), &id).is_err());
        }
        let mut anfrage = Vec::new();
        assert!(lies_batch_blob(&mut anfrage, &mut std::io::empty(), "HEAD\n").is_err());
        assert!(anfrage.is_empty());
    }
}
