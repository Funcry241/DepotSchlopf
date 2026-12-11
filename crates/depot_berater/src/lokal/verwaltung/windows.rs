use std::fs;
use std::io::{self, Read as _};
#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{lesen, ordner, programm, speichern, version};

const ASSET: &str = "ollama-windows-amd64.zip";
const ASSET_MAX: u64 = 4 * 1024 * 1024 * 1024;
const PLATZ: u64 = 30 * 1024 * 1024 * 1024;
const STARTVERSION: &str = "v0.40.21";
const STARTHASH: &str = "fa72024c5efea1161a595d09838e045f2a100feb8ab0c01f4d5b3c9d92c64130";

fn fensterlos(c: &mut Command) {
    #[cfg(windows)]
    c.creation_flags(0x0800_0000);
    #[cfg(not(windows))]
    let _ = c;
}

fn powershell(script: &str) -> Result<Command, &'static str> {
    let win = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("installation")?;
    let mut c = Command::new(win.join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    fensterlos(&mut c);
    c.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    Ok(c)
}

fn warten(c: &mut Command, frist: Duration) -> Result<(), &'static str> {
    match warte_code(c, frist)? {
        0 => Ok(()),
        _ => Err("installation"),
    }
}

fn warte_code(c: &mut Command, frist: Duration) -> Result<i32, &'static str> {
    let mut kind = c.spawn().map_err(|_| "installation")?;
    let start = Instant::now();
    loop {
        match kind.try_wait() {
            Ok(Some(s)) => return s.code().ok_or("installation"),
            Ok(None) if start.elapsed() < frist => std::thread::sleep(Duration::from_millis(100)),
            _ => {
                let _ = kind.kill();
                let _ = kind.wait();
                return Err("installation");
            }
        }
    }
}

pub(super) fn platz_pruefen(daten: &Path, bedarf: u64) -> Result<(), &'static str> {
    let pfad = ordner(daten);
    ordner_sicher(&pfad)?;
    let mut c = powershell(
        "$ErrorActionPreference='Stop'; $p=Get-Item -LiteralPath $env:DEPOT_OLLAMA_ORT; \
         if ($null -eq $p.PSDrive.Free -or [uint64]$p.PSDrive.Free -lt [uint64]$env:DEPOT_OLLAMA_PLATZ) {exit 1}",
    )?;
    c.env("DEPOT_OLLAMA_ORT", pfad)
        .env("DEPOT_OLLAMA_PLATZ", bedarf.to_string());
    warten(&mut c, Duration::from_secs(8)).map_err(|_| "platz")
}

fn herunterladen(pfad: &Path) -> Result<(), &'static str> {
    let mut url =
        format!("https://github.com/ollama/ollama/releases/download/{STARTVERSION}/{ASSET}");
    let agent = super::super::agent(Duration::from_secs(25 * 60));
    let offset = match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() && m.len() <= ASSET_MAX => m.len(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
        Ok(_) | Err(_) => return Err("installation"),
    };
    for _ in 0..3 {
        let c = agent.get(&url).header("User-Agent", "DepotSchlopf");
        let r = if offset > 0 {
            c.header("Range", format!("bytes={offset}-")).call()
        } else {
            c.call()
        }
        .map_err(|_| "laden")?;
        match r.status().as_u16() {
            200 | 206 => return speichere_download(r, pfad, offset),
            416 if offset > 0 => return Ok(()), // Ein vollständiger Teil wird anschließend gehasht.
            _ => {}
        }
        let weiter = r
            .headers()
            .get("Location")
            .and_then(|h| h.to_str().ok())
            .ok_or("laden")?;
        if !r.status().is_redirection() || !asset_host(weiter) {
            return Err("laden");
        }
        weiter.clone_into(&mut url);
    }
    Err("laden")
}

fn asset_host(url: &str) -> bool {
    url.starts_with("https://release-assets.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn speichere_download(
    r: ureq::http::Response<ureq::Body>,
    pfad: &Path,
    offset: u64,
) -> Result<(), &'static str> {
    let laenge = r
        .headers()
        .get("Content-Length")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .ok_or("laden")?;
    let teil = r.status().as_u16() == 206;
    let erwartetes_ende = if teil {
        let bereich = r
            .headers()
            .get("Content-Range")
            .and_then(|h| h.to_str().ok())
            .ok_or("laden")?;
        download_ende(bereich, offset, laenge).ok_or("laden")?
    } else {
        laenge
    };
    if erwartetes_ende > ASSET_MAX {
        return Err("laden");
    }
    let mut reader = r.into_body().into_reader().take(laenge.saturating_add(1));
    let mut f = fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(teil)
        .truncate(!teil)
        .open(pfad)
        .map_err(|_| "platz")?;
    let geschrieben = io::copy(&mut reader, &mut f).map_err(|_| "laden")?;
    if geschrieben != laenge {
        return Err("laden");
    }
    f.sync_all().map_err(|_| "platz")
}

fn download_ende(bereich: &str, offset: u64, laenge: u64) -> Option<u64> {
    let (daten, gesamt) = bereich.strip_prefix("bytes ")?.split_once('/')?;
    let (beginn, ende) = daten.split_once('-')?;
    let gesamt = gesamt.parse::<u64>().ok()?;
    (beginn.parse::<u64>().ok()? == offset
        && ende.parse::<u64>().ok()?.checked_add(1)? == gesamt
        && offset.checked_add(laenge)? == gesamt)
        .then_some(gesamt)
}

fn archiv_pruefen(zip: &Path) -> Result<(), &'static str> {
    let mut c = powershell(
        "$ErrorActionPreference='Stop'; if ((Get-FileHash -LiteralPath $env:DEPOT_OLLAMA_ZIP -Algorithm SHA256).Hash -ne $env:DEPOT_OLLAMA_HASH) {exit 2}",
    )?;
    c.env("DEPOT_OLLAMA_ZIP", zip)
        .env("DEPOT_OLLAMA_HASH", STARTHASH);
    match warte_code(&mut c, Duration::from_secs(120))? {
        0 => Ok(()),
        2 => Err("integritaet"),
        _ => Err("installation"),
    }
}

fn entpacken(zip: &Path, ziel: &Path) -> Result<(), &'static str> {
    let win = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("installation")?;
    ordner_sicher(ziel)?;
    let mut c = Command::new(win.join("System32/tar.exe"));
    fensterlos(&mut c);
    c.arg("-xf")
        .arg(zip)
        .arg("-C")
        .arg(ziel)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    warten(&mut c, Duration::from_secs(180))
}

fn ordner_sicher(pfad: &Path) -> Result<(), &'static str> {
    if fs::symlink_metadata(pfad).is_ok_and(|m| !m.is_dir() || m.file_type().is_symlink()) {
        return Err("installation");
    }
    fs::create_dir_all(pfad).map_err(|_| "platz")
}

fn staging_leeren(pfad: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {
            fs::remove_dir_all(pfad).map_err(|_| "installation")
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Ok(_) | Err(_) => Err("installation"),
    }
}

pub(super) fn bereitstellen(
    daten: &Path,
    bisher: Option<&str>,
) -> Result<Option<String>, &'static str> {
    if !cfg!(target_arch = "x86_64") {
        return Err("plattform");
    }
    if bisher
        .and_then(version)
        .is_some_and(|alt| version(STARTVERSION).is_none_or(|v| v <= alt))
    {
        return Ok(None);
    }
    if programm(daten, STARTVERSION).is_some() {
        return Ok(Some(STARTVERSION.into()));
    }
    if lesen(daten, "archiv-abgelehnt").as_deref() == Some(STARTHASH) {
        return Err("integritaet");
    }
    platz_pruefen(daten, PLATZ)?;
    let root = ordner(daten);
    let stage = root.join("staging");
    staging_leeren(&stage)?;
    ordner_sicher(&stage)?;
    let zip = root.join(format!("{STARTVERSION}.part"));
    let entpackt = stage.join("inhalt");
    let ergebnis = (|| {
        herunterladen(&zip)?;
        if let Err(fehler) = archiv_pruefen(&zip) {
            if fehler == "integritaet" {
                let _ = speichern(daten, "archiv-abgelehnt", STARTHASH);
                let _ = fs::remove_file(&zip);
            }
            return Err(fehler);
        }
        entpacken(&zip, &entpackt)?;
        if !fs::symlink_metadata(entpackt.join("ollama.exe")).is_ok_and(|m| m.is_file()) {
            return Err("installation");
        }
        fs::write(entpackt.join("fertig"), STARTHASH).map_err(|_| "platz")?;
        fs::rename(&entpackt, root.join(STARTVERSION)).map_err(|_| "installation")?;
        let _ = fs::remove_file(&zip);
        Ok(Some(STARTVERSION.into()))
    })();
    let _ = staging_leeren(&stage);
    ergebnis
}

pub(super) fn alte_laufzeiten(daten: &Path, aktiv: &str, fallback: Option<&str>) {
    if let Ok(eintraege) = fs::read_dir(ordner(daten)) {
        for e in eintraege.flatten() {
            let name = e.file_name();
            if let Some(tag) = name.to_str()
                && tag != aktiv
                && Some(tag) != fallback
                && programm(daten, tag).is_some()
            {
                let _ = staging_leeren(&e.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn download_erlaubt_nur_offizielle_asset_hosts() {
        assert!(asset_host(
            "https://release-assets.githubusercontent.com/file"
        ));
        assert!(asset_host("https://objects.githubusercontent.com/file"));
        for fremd in [
            "http://objects.githubusercontent.com/file",
            "https://objects.githubusercontent.com.example.org/file",
            "https://objects.githubusercontent.com@example.org/file",
            "https://127.0.0.1/file",
        ] {
            assert!(!asset_host(fremd));
        }
    }

    #[test]
    fn fortsetzung_erfordert_den_exakten_rest_des_archivs() {
        assert_eq!(download_ende("bytes 5-9/10", 5, 5), Some(10));
        assert_eq!(download_ende("bytes 4-9/10", 5, 5), None);
        assert_eq!(download_ende("bytes 5-8/10", 5, 4), None);
        assert_eq!(download_ende("bytes 5-9/10", 5, 6), None);
        // Hält die plattformneutrale Installationslogik auch in Linux-Prüfläufen typgeprüft.
        assert!(!std::hint::black_box(STARTVERSION).is_empty());
        std::hint::black_box(bereitstellen);
        std::hint::black_box(alte_laufzeiten);
    }
}
