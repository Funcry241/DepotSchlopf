//! Privates P7-Paket nur aus festgelegten Benutzerordnern und mit bekanntem Abdruck.
//! Bau und Gruppentest im Hintergrund, CPU-Abnahme vor dem nächsten gesicherten Start.
mod gruppentest;
mod nachweis;
mod paket;
use super::baufrist::Baufrist;
use depot_kern::abdruck::sha256_hex;
use nachweis::Stand;
use std::{
    fs,
    io::{self, Read as _, Write as _},
    path::{Path, PathBuf},
};

const PAKET: &str = "DepotSchlopf-Neuro2026-P7.zip";
const SHA: &str = "a8410b24197c8c19d110f7e56b77db6468f912b3b7e8b9538559433b213cc043";
const EXE: &str = "depot-neuro-worker.exe";

static SITZUNG: std::sync::OnceLock<String> = std::sync::OnceLock::new();

// Nur feste Meldungen der laufenden Sitzung, keine Pfade oder Prozessausgaben.
static PHASE: std::sync::Mutex<Option<&'static str>> = std::sync::Mutex::new(None);

pub(super) fn melde(wurzel: &Path, text: &'static str) {
    *PHASE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(text);
    super::start::melde(wurzel, text);
}

pub(crate) fn hinweis() -> Option<&'static str> {
    if !cfg!(windows) || bindung().is_some() {
        return None;
    }
    Some(
        PHASE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unwrap_or("P7 noch nicht vorbereitet. Gesicherten Dienststart prüfen."),
    )
}

pub(crate) fn bindung() -> Option<&'static str> {
    option_env!("DEPOT_NEURO_WORKER_SHA256").or_else(|| SITZUNG.get().map(String::as_str))
}

pub(super) fn vorbereite_sitzung(wurzel: &Path, baum: &str) {
    if bindung().is_none()
        && let Some(sha) = super::modellbindung(wurzel)
    {
        if super::gepruefter_baum(wurzel).as_deref() == Some(baum)
            && crate::neuroschlopf::einstellung(&wurzel.join("daten")) == Ok(true)
            && SITZUNG.set(sha).is_ok()
        {
            melde(wurzel, "P7 geprüft und für diese Sitzung gebunden.");
        } else {
            melde(
                wurzel,
                "P7 nicht gebunden. Programmstand oder Einstellung geändert.",
            );
        }
    }
}

fn basis() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("DepotSchlopf/Neuro2026"))
}

fn ziel(root: &Path, sha: &str) -> Option<PathBuf> {
    (sha.len() == 64
        && sha
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')))
    .then(|| root.join(sha).join(EXE))
}

pub(crate) fn programm(sha: &str) -> Option<PathBuf> {
    let pfad = ziel(&basis()?, sha)?;
    pfad.is_file().then_some(pfad)
}

fn lesen(p: &Path, max: u64) -> io::Result<Vec<u8>> {
    let m = fs::symlink_metadata(p)?;
    if !m.is_file() || m.len() > max {
        return Err(io::Error::other("Keine passende Datei"));
    }
    let mut bytes = Vec::new();
    fs::File::open(p)?
        .take(max.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).is_ok_and(|n| n <= max) {
        Ok(bytes)
    } else {
        Err(io::Error::other("Datei zu groß"))
    }
}

fn pruefe_paket(bytes: &[u8]) -> io::Result<()> {
    if sha256_hex(bytes) != SHA {
        return Err(io::Error::other("P7-Paket weicht vom geprüften Stand ab"));
    }
    Ok(())
}

fn bereitstellen(root: &Path, bytes: &[u8]) -> io::Result<String> {
    let sha = sha256_hex(bytes);
    let ort = root.join(&sha);
    fs::create_dir_all(&ort)?;
    let pfad = ort.join(EXE);
    if !pfad.exists() {
        let neu = ort.join(crate::neues_token());
        let mut f = fs::File::create_new(&neu)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(neu, &pfad)?;
    }
    if lesen(&pfad, 64 * 1024 * 1024)? != bytes {
        return Err(io::Error::other("Modellprogramm weicht ab"));
    }
    Ok(sha)
}

fn installieren(
    wurzel: &Path,
    root: &Path,
    temp: &Path,
    bytes: &[u8],
    frist: &mut Baufrist,
) -> io::Result<()> {
    pruefe_paket(bytes)?;
    fs::write(temp.join("P7.zip"), bytes).inspect_err(|_| {
        melde(wurzel, "P7: Paket nicht im Bauordner speicherbar.");
    })?;
    let system = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| {
            melde(wurzel, "P7: Windows-Ordner fehlt.");
            io::Error::other("Windows-Ordner fehlt")
        })?;
    let tar = system.join("System32/tar.exe");
    let entpackt = frist.ausfuehren(|| {
        crate::programmstand::programmbefehl(&tar, temp, &["-xf", "P7.zip"]).spawn()
    });
    if !entpackt
        .as_ref()
        .is_ok_and(std::process::ExitStatus::success)
    {
        melde(wurzel, "P7: Entpacken mit Windows-tar fehlgeschlagen.");
        return Err(entpackt
            .err()
            .unwrap_or_else(|| io::Error::other("Entpacken fehlgeschlagen")));
    }
    let quelle = temp.join("Neuro2026-P7");
    gruppentest::vorbereiten(&quelle).inspect_err(|_| {
        melde(wurzel, "P7: Testkopie nicht prüfbar. Modellbau gesperrt.");
    })?;
    super::worker_bauen(&quelle, wurzel, frist)?;
    let exe = quelle.join("target/release").join(EXE);
    let inhalt = lesen(&exe, 64 * 1024 * 1024).inspect_err(|_| {
        melde(wurzel, "P7: Gebautes Modellprogramm nicht lesbar.");
    })?;
    frist.pruefen()?;
    let sha = bereitstellen(root, &inhalt).inspect_err(|_| {
        melde(wurzel, "P7: Modellprogramm nicht sicher ablegbar.");
    })?;
    frist.pruefen()?;
    nachweis::speichern(&sha, None).inspect_err(|_| {
        melde(
            wurzel,
            "P7: Windows-Prüfnachweis konnte nicht gespeichert werden.",
        );
    })?;
    melde(
        wurzel,
        "P7 gebaut und Gruppentest bestanden. CPU-Abnahme beim nächsten gesicherten Start.",
    );
    Ok(())
}

pub(super) fn cpu_vor_start(wurzel: &Path) -> io::Result<()> {
    if !nachweis::ausstehend()? || super::gepruefter_baum(wurzel).is_none() {
        return Ok(());
    }
    let Some(root) = basis() else { return Ok(()) };
    if super::baufrist::gesperrt(&root) || paket::laden(wurzel, &root)?.is_none() {
        return Ok(());
    }
    let Stand::CpuOffen(sha) = nachweis::stand(&root)? else {
        return Ok(());
    };
    // Ein belegter Dienstport ist kein gescheiterter CPU-Test. Erst der
    // gestartete Prüfversuch benötigt die dauerhafte Wiederanlaufsperre.
    if std::net::TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, crate::http::PORT)).is_err() {
        melde(
            wurzel,
            "P7: CPU-Abnahme wartet auf einen freien Dienstport.",
        );
        return Ok(());
    }
    nachweis::probe_beginnen(&sha)?;
    melde(
        wurzel,
        "P7: CPU-Abnahme vor dem Öffnen der Schaltwarte. Zeitgrenze 330 Sekunden.",
    );
    let ort = root.join(&sha);
    let exe = ort.join(EXE);
    // Verhindert unter Windows Austausch und Schreiben während der Abnahme.
    #[cfg(windows)]
    let _schutz = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).share_mode(1).open(&exe)?
    };
    if !nachweis::programm_passt(&root, &sha) {
        return Err(io::Error::other("P7 vor der CPU-Abnahme verändert"));
    }
    let neu = ort.join(crate::neues_token());
    let mut optionen = fs::OpenOptions::new();
    optionen.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        optionen.share_mode(0);
    }
    let datei = optionen.open(&neu)?;
    let mut frist = Baufrist::cpu();
    let ergebnis = cpu_bericht(datei, &mut frist, |ausgabe| {
        crate::programmstand::programmbefehl(&exe, &ort, &["cpu-abnahme"])
            .stdin(std::process::Stdio::null())
            .stdout(ausgabe)
            .stderr(std::process::Stdio::null())
            .spawn()
    });
    let bericht = ergebnis.inspect_err(|e| {
        if e.kind() == io::ErrorKind::TimedOut {
            melde(wurzel, "P7: Zeitgrenze der CPU-Abnahme erreicht.");
        }
        if frist.bereinigen {
            let _ = fs::remove_file(&neu);
        } else {
            let _ = super::baufrist::sperren(&root);
            melde(
                wurzel,
                "P7: Ende der CPU-Prozesse unklar. Modell bleibt gesperrt.",
            );
        }
    })?;
    if !nachweis::programm_passt(&root, &sha) {
        let _ = fs::remove_file(&neu);
        return Err(io::Error::other("P7 während der CPU-Abnahme verändert"));
    }
    fs::rename(neu, ort.join(nachweis::BERICHT))?;
    nachweis::speichern(&sha, Some(&bericht))?;
    melde(wurzel, "P7: CPU-Abnahme bestanden und gespeichert.");
    Ok(())
}

fn cpu_bericht(
    mut datei: fs::File,
    frist: &mut Baufrist,
    start: impl FnOnce(fs::File) -> io::Result<std::process::Child>,
) -> io::Result<Vec<u8>> {
    use std::io::Seek as _;
    let status = frist.ausfuehren(|| start(datei.try_clone()?))?;
    if !status.success() {
        return Err(io::Error::other("CPU-Prüfung fehlgeschlagen"));
    }
    datei.sync_all()?;
    datei.rewind()?;
    let mut bytes = Vec::new();
    datei.take(1_048_577).read_to_end(&mut bytes)?;
    if bytes.len() > 1_048_576 || !belegt(&bytes) {
        return Err(io::Error::other("CPU-Bericht ungültig"));
    }
    Ok(bytes)
}

fn belegt(bytes: &[u8]) -> bool {
    let Some(j) = std::str::from_utf8(bytes)
        .ok()
        .and_then(|s| depot_kern::json::lies(s).ok())
    else {
        return false;
    };
    !j.doppelte_felder()
        && j.feld("format").and_then(depot_kern::json::Json::text)
            == Some("depot-neuro-windows-abnahme-v1")
        && j.feld("bestanden").and_then(depot_kern::json::Json::wahr) == Some(true)
}

pub(super) fn vorbereiten(wurzel: &Path) -> io::Result<Option<String>> {
    if !cfg!(windows) {
        return Ok(None);
    }
    if let Some(sha) = option_env!("DEPOT_NEURO_WORKER_SHA256")
        && let Some(pfad) = programm(sha)
        && lesen(&pfad, 64 * 1024 * 1024).is_ok_and(|b| sha256_hex(&b) == sha)
    {
        return Ok(Some(sha.into()));
    }
    if crate::neuroschlopf::einstellung(&wurzel.join("daten")) != Ok(true) {
        return Ok(None);
    }
    let Some(root) = basis() else {
        melde(wurzel, "P7: Privater Windows-Modellordner nicht verfügbar.");
        return Ok(None);
    };
    if super::baufrist::gesperrt(&root) {
        melde(
            wurzel,
            "P7: Ende eines früheren Baus unklar. Siehe p7-abbruch-offen.txt im Neuro2026-Ordner.",
        );
        return Ok(None);
    }
    let Some(bytes) = paket::laden(wurzel, &root)? else {
        return Ok(None);
    };
    melde(wurzel, "P7: Prüfe Paket und lokalen Nachweis.");
    match nachweis::stand(&root).inspect_err(|_| {
        melde(wurzel, "P7: Lokaler Windows-Prüfnachweis nicht lesbar.");
    })? {
        Stand::Geprueft(sha) => {
            melde(wurzel, "P7: Geprüftes Programm wiederverwendet.");
            return Ok(Some(sha));
        }
        Stand::CpuGesperrt => {
            melde(
                wurzel,
                "P7: CPU-Abnahme fehlgeschlagen oder abgebrochen. Keine automatische Wiederholung.",
            );
            return Ok(None);
        }
        Stand::CpuOffen(_) => {
            melde(
                wurzel,
                "P7: CPU-Abnahme beim nächsten gesicherten Neustart ausstehend.",
            );
            return Ok(None);
        }
        Stand::Neu => {}
    }
    let temp = root.join(crate::neues_token().chars().take(20).collect::<String>());
    fs::create_dir(&temp).inspect_err(|_| {
        melde(wurzel, "P7: Temporärer Bauordner nicht verfügbar.");
    })?;
    let mut frist = Baufrist::neu();
    let ergebnis = installieren(wurzel, &root, &temp, &bytes, &mut frist);
    if ergebnis
        .as_ref()
        .is_err_and(|e| e.kind() == io::ErrorKind::TimedOut)
    {
        melde(
            wurzel,
            "P7: Bauzeit von 15 Minuten überschritten. Modell bleibt gesperrt.",
        );
    }
    if !frist.bereinigen {
        if super::baufrist::sperren(&root).is_err() {
            melde(
                wurzel,
                "P7: Bausperre nicht gespeichert. Vor dem nächsten Bau Windows neu starten.",
            );
        }
        melde(
            wurzel,
            "P7: Ende des Prozessbaums nicht bestätigt. Bauordner bleibt erhalten.",
        );
    } else if fs::remove_dir_all(&temp).is_err() {
        super::start::melde(wurzel, "P7: Temporärer Bauordner blieb erhalten.");
    }
    ergebnis.map(|()| None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn haengende_cpu_probe_bleibt_trotz_grosser_ausgabe_begrenzt() -> io::Result<()> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&ort)?;
        let p = ort.join("probe");
        let datei = fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&p)?;
        let mut frist = Baufrist::cpu();
        frist.testdauer(std::time::Duration::from_secs(2));
        let ergebnis = cpu_bericht(datei, &mut frist, |ausgabe| {
            crate::programmstand::programmbefehl(
                &std::env::current_exe()?,
                &ort,
                &[
                    "--exact",
                    "waechter::neuro::tests::pruefkind",
                    "--nocapture",
                ],
            )
            .env("DEPOT_P7_PROBEKIND", "ja")
            .stdout(ausgabe)
            .spawn()
        });
        assert!(ergebnis.is_err_and(|e| e.kind() == io::ErrorKind::TimedOut));
        assert!(frist.bereinigen && fs::metadata(p)?.len() >= 131_072);
        fs::remove_dir_all(ort)
    }

    #[test]
    fn pruefkind() -> io::Result<()> {
        if std::env::var("DEPOT_P7_PROBEKIND").as_deref() == Ok("ja") {
            io::stdout().write_all(&vec![b'x'; 131_072])?;
            io::stdout().flush()?;
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
        Ok(())
    }

    #[test]
    fn kein_ersatz_durch_fremdes_paket_oder_programm() -> io::Result<()> {
        assert!(pruefe_paket(b"anderes Paket").is_err());
        let root = std::env::temp_dir().join(crate::neues_token());
        assert!(ziel(&root, "../fremd").is_none());
        let sha = bereitstellen(&root, b"Test")?;
        assert_eq!(bereitstellen(&root, b"Test")?, sha);
        let pfad = ziel(&root, &sha).ok_or_else(|| io::Error::other("Pfad"))?;
        fs::write(pfad, b"anders")?;
        assert!(bereitstellen(&root, b"Test").is_err());
        fs::remove_dir_all(root)
    }
    #[test]
    fn abnahme_verlangt_eindeutigen_erfolg() {
        assert!(belegt(
            br#"{"format":"depot-neuro-windows-abnahme-v1","bestanden":true}"#
        ));
        assert!(!belegt(
            br#"{"format":"depot-neuro-windows-abnahme-v1","bestanden":false}"#
        ));
        assert!(!belegt(br#"{"bestanden":true}"#));
        assert!(!belegt(
            br#"{"format":"depot-neuro-windows-abnahme-v1","bestanden":false,"bestanden":true}"#
        ));
    }
}
