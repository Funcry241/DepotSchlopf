#[cfg(any(windows, test))]
use std::io::Read;
#[cfg(any(windows, test))]
use std::process::Command;

#[cfg(windows)]
enum WindowsProgramm {
    Ollama(std::path::PathBuf),
    Tar,
    Nvidia,
    Netstat,
    Taskkill,
}

#[cfg(windows)]
fn client(programm: WindowsProgramm) -> Option<Command> {
    use std::os::windows::process::CommandExt as _;
    use std::path::PathBuf;

    let system = |relativ| {
        let root = PathBuf::from(std::env::var_os("SystemRoot")?);
        root.is_absolute().then(|| root.join(relativ))
    };
    let pfad = match programm {
        WindowsProgramm::Ollama(pfad) => pfad,
        WindowsProgramm::Tar => system("System32/tar.exe")?,
        WindowsProgramm::Netstat => system("System32/netstat.exe")?,
        WindowsProgramm::Taskkill => system("System32/taskkill.exe")?,
        WindowsProgramm::Nvidia => system("System32/nvidia-smi.exe")
            .filter(|pfad| pfad.is_file())
            .or_else(|| {
                let root = PathBuf::from(std::env::var_os("ProgramFiles")?);
                root.is_absolute()
                    .then(|| root.join("NVIDIA Corporation/NVSMI/nvidia-smi.exe"))
            })?,
    };
    if !pfad.is_absolute() {
        return None;
    }
    let pfad = pfad.canonicalize().ok()?;
    if !pfad.is_file() {
        return None;
    }
    let mut c = Command::new(pfad);
    c.creation_flags(0x0800_0000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    Some(c)
}

#[cfg(any(windows, test))]
fn beenden(kind: &mut std::process::Child) -> Result<(), &'static str> {
    // Zwischen Prüfung und kill kann der Prozess bereits beendet sein.
    if kind.kill().is_err() && !matches!(kind.try_wait(), Ok(Some(_))) {
        return Err("abbau");
    }
    warte_auf_ende(kind, std::time::Duration::from_secs(3))
}

#[cfg(any(windows, test))]
fn warte_auf_ende(
    kind: &mut std::process::Child,
    frist: std::time::Duration,
) -> Result<(), &'static str> {
    use std::time::{Duration, Instant};
    let seit = Instant::now();
    loop {
        match kind.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) if seit.elapsed() < frist => {
                std::thread::sleep(Duration::from_millis(40));
            }
            _ => return Err("abbau"),
        }
    }
}

#[cfg(any(windows, test))]
fn baum_abschliessen(
    kind: &mut std::process::Child,
    baumauftrag: bool,
    frist: std::time::Duration,
) -> Result<(), &'static str> {
    if baumauftrag && warte_auf_ende(kind, frist).is_ok() {
        return Ok(());
    }
    // Nur ein erfolgreicher Baumauftrag deckt auch die Runner ab.
    // Der Ersatzstopp am eigenen Handle allein bestätigt nur den Server.
    beenden(kind)?;
    if baumauftrag { Ok(()) } else { Err("abbau") }
}

#[cfg(any(windows, test))]
fn ollama_beenden(kind: &mut std::process::Child) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        let baumauftrag = client(WindowsProgramm::Taskkill).is_some_and(|mut c| {
            matches!(kind.try_wait(), Ok(None))
                && begrenzt(
                    c.args(["/pid", &kind.id().to_string(), "/t", "/f"]),
                    std::time::Duration::from_secs(3),
                )
                .is_ok()
        });
        baum_abschliessen(kind, baumauftrag, std::time::Duration::from_secs(1))
    }
    #[cfg(not(windows))]
    beenden(kind)
}

#[cfg(any(windows, test))]
fn beaufsichtigen(
    c: &mut Command,
    mut pipe: impl Read + Send + 'static,
    bereit: impl FnOnce(u32) -> std::io::Result<()>,
) -> Result<(), &'static str> {
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::time::Duration;

    let mut kind = c.spawn().map_err(|_| "installation")?;
    if bereit(kind.id()).is_err() {
        let _ = ollama_beenden(&mut kind);
        return Err("installation");
    }
    let (ende, empfang) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut pipe, &mut std::io::sink());
        let _ = ende.send(());
    });
    while let Err(RecvTimeoutError::Timeout) = empfang.recv_timeout(Duration::from_millis(40)) {
        match kind.try_wait() {
            Ok(Some(_)) => return Err("offline"),
            Ok(None) => {}
            Err(_) => {
                let _ = ollama_beenden(&mut kind);
                return Err("abbau");
            }
        }
    }
    if matches!(kind.try_wait(), Ok(Some(_))) {
        // Ein unerwartet verschwundener Server belegt unter Windows kein Baumende.
        return if cfg!(windows) { Err("abbau") } else { Ok(()) };
    }
    ollama_beenden(&mut kind)
}

pub(super) fn server(daten: &std::path::Path, tag: &str) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        use std::io::Write as _;

        let programm = super::verwaltung::geprueftes_programm(daten, tag)?;
        let root = programm
            .parent()
            .and_then(std::path::Path::parent)
            .ok_or("installation")?;
        let port = super::port()?;
        let mut c = client(WindowsProgramm::Ollama(programm.clone())).ok_or("installation")?;
        if let Some(id) = std::env::var_os("DEPOTSCHLOPF_P40") {
            let ziel = id.to_str().filter(|s| gueltig(s)).ok_or("installation")?;
            if std::env::var_os("CUDA_VISIBLE_DEVICES").is_some_and(|v| v != id) {
                return Err("installation");
            }
            c.env("CUDA_VISIBLE_DEVICES", ziel)
                .env_remove("DEPOTSCHLOPF_P40");
        }
        c.arg("serve")
            .env("OLLAMA_HOST", format!("127.0.0.1:{port}"))
            .env(
                "OLLAMA_MODELS",
                root.parent().ok_or("installation")?.join("modelle"),
            )
            .env("OLLAMA_NO_CLOUD", "1")
            .env("OLLAMA_KEEP_ALIVE", "45s")
            .env("OLLAMA_NUM_PARALLEL", "1")
            .env("OLLAMA_MAX_LOADED_MODELS", "1");
        beaufsichtigen(&mut c, std::io::stdin(), |pid| {
            let mut out = std::io::stdout().lock();
            writeln!(out, "{pid}")?;
            out.flush()
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (daten, tag);
        Err("plattform")
    }
}

#[cfg(windows)]
fn begrenzt(c: &mut Command, frist: std::time::Duration) -> Result<Vec<u8>, &'static str> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut kind = c
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "installation")?;
    let aus = kind.stdout.take().ok_or("installation")?;
    let leser = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        aus.take(2_000_001).read_to_end(&mut bytes).map(|_| bytes)
    });
    let seit = Instant::now();
    loop {
        match kind.try_wait() {
            Ok(Some(s)) if s.success() => {
                return leser
                    .join()
                    .ok()
                    .and_then(Result::ok)
                    .filter(|bytes| bytes.len() <= 2_000_000)
                    .ok_or("installation");
            }
            Ok(Some(_)) => return Err("installation"),
            Ok(None) if seit.elapsed() < frist => std::thread::sleep(Duration::from_millis(40)),
            _ => {
                let _ = beenden(&mut kind);
                return Err("frist");
            }
        }
    }
}

#[cfg(windows)]
pub(super) fn entpacken(zip: &std::path::Path, ziel: &std::path::Path) -> Result<(), &'static str> {
    let mut c = client(WindowsProgramm::Tar).ok_or("installation")?;
    c.arg("-xf").arg(zip).arg("-C").arg(ziel);
    begrenzt(&mut c, std::time::Duration::from_secs(180)).map(|_| ())
}

#[cfg(any(windows, test))]
fn port_besitz(tabelle: &str, pid: u32) -> Result<(), &'static str> {
    let mut eigen = false;
    for zeile in tabelle.lines() {
        let mut spalten = zeile.split_whitespace();
        if spalten.next() != Some("TCP") {
            continue;
        }
        let lokal = spalten.next();
        let fern = spalten.next();
        if !matches!(lokal, Some("127.0.0.1:11435" | "0.0.0.0:11435")) || fern != Some("0.0.0.0:0")
        {
            continue;
        }
        let besitzer = spalten.last().and_then(|wert| wert.parse::<u32>().ok());
        if lokal != Some("127.0.0.1:11435") || besitzer != Some(pid) {
            return Err("port");
        }
        eigen = true;
    }
    if eigen { Ok(()) } else { Err("offline") }
}

#[cfg(windows)]
pub(super) fn eigener_listener() -> Result<(), &'static str> {
    let pid = std::env::var("DEPOTSCHLOPF_OLLAMA_PID")
        .ok()
        .and_then(|wert| wert.parse::<u32>().ok())
        .filter(|pid| *pid > 0)
        .ok_or("offline")?;
    let mut c = client(WindowsProgramm::Netstat).ok_or("installation")?;
    let aus = begrenzt(
        c.args(["-ano", "-p", "tcp"]),
        std::time::Duration::from_secs(2),
    )?;
    port_besitz(&String::from_utf8_lossy(&aus), pid)
}

#[cfg(any(windows, test))]
fn auswahl(text: &str) -> Option<(u64, Option<&str>)> {
    let mut beste = None;
    let mut p40 = None;
    for zeile in text.lines() {
        let mut f = zeile.split(',').map(str::trim);
        let name = f.next()?;
        let uuid = f.next()?;
        let frei = f.next()?;
        if name.is_empty() || f.next().is_some() {
            return None;
        }
        if matches!(name, "Tesla P40" | "NVIDIA Tesla P40") {
            if p40.is_some() || !gueltig(uuid) {
                return None;
            }
            p40 = Some((frei.parse().ok()?, Some(uuid)));
        } else {
            let n = frei.parse::<u64>().ok()?;
            beste = beste.max(Some(n));
        }
    }
    p40.or_else(|| beste.map(|n| (n, None)))
}

#[cfg(any(windows, test))]
fn gueltig(id: &str) -> bool {
    let Some(s) = id.strip_prefix("GPU-") else {
        return false;
    };
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

pub(super) fn gpu() -> String {
    #[cfg(windows)]
    if let Some(mut c) = client(WindowsProgramm::Nvidia)
        && let Ok(aus) = begrenzt(
            c.args([
                "--query-gpu=name,uuid,memory.free",
                "--format=csv,noheader,nounits",
            ]),
            std::time::Duration::from_secs(2),
        )
        && let Ok(text) = std::str::from_utf8(&aus)
        && let Some((frei, id)) = auswahl(text)
    {
        let ziel = id.map_or_else(|| "null".to_owned(), depot_kern::json::zitiere);
        return format!(r#"{{"frei_mib":{frei},"p40":{ziel}}}"#);
    }
    r#"{"frei_mib":null}"#.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn p40_bindung_folgt_dem_modell_auch_bei_knappem_speicher() {
        let id = "GPU-12345678-1234-1234-1234-123456789abc";
        let a = "NVIDIA GeForce RTX 3070, GPU-andere, 7900";
        let b = format!("Tesla P40, {id}, 512");
        for text in [format!("{a}\n{b}"), format!("{b}\r\n{a}")] {
            assert_eq!(auswahl(&text), Some((512, Some(id))));
        }
        assert_eq!(auswahl(a), Some((7900, None)));
        assert_eq!(auswahl(&format!("{a}\nRTX, GPU-zweite, N/A")), None);
        assert_eq!(
            auswahl(&format!("{a}\nRTX, GPU-zweite, 8100")),
            Some((8100, None))
        );
        assert_eq!(auswahl(&format!("{b}\n{b}")), None);
        assert_eq!(auswahl(&b.replace("512", "N/A")), None);
        assert_eq!(auswahl("Tesla P40, 0, 9000"), None);
        assert_eq!(auswahl(""), None);
    }

    #[test]
    fn eigener_listener_ist_durch_adresse_und_pid_belegt() {
        let eigen = " TCP 127.0.0.1:11435 0.0.0.0:0 LISTENING 42";
        let fremd = " TCP 127.0.0.1:11435 0.0.0.0:0 LISTENING 24";
        let wildcard = " TCP 0.0.0.0:11435 0.0.0.0:0 LISTENING 42";
        let verbunden = " TCP 127.0.0.1:11435 127.0.0.1:50000 ESTABLISHED 42";
        assert_eq!(port_besitz(eigen, 42), Ok(()));
        assert_eq!(port_besitz(fremd, 42), Err("port"));
        assert_eq!(port_besitz(wildcard, 42), Err("port"));
        assert_eq!(port_besitz(verbunden, 42), Err("offline"));
        assert_eq!(port_besitz(&format!("{eigen}\n{fremd}"), 42), Err("port"));
    }

    #[test]
    fn probe_server() {
        if let Ok(ms) = std::env::var("DEPOT_TEST_SERVER_MS")
            && let Ok(ms) = ms.parse::<u64>()
        {
            std::thread::sleep(std::time::Duration::from_millis(ms.min(10000)));
        }
    }

    fn server_kind(ms: u64) -> std::io::Result<std::process::Child> {
        Command::new(std::env::current_exe()?)
            .args(["--exact", "lokal::prozess::tests::probe_server"])
            .env("DEPOT_TEST_SERVER_MS", ms.to_string())
            .stdout(std::process::Stdio::null())
            .spawn()
    }

    #[test]
    fn verzoegertes_ende_ohne_ersatzstopp() -> Result<(), String> {
        let mut kind = server_kind(100).map_err(|e| e.to_string())?;
        baum_abschliessen(&mut kind, true, std::time::Duration::from_secs(3))?;
        assert!(matches!(kind.try_wait(), Ok(Some(s)) if s.success()));
        Ok(())
    }

    #[test]
    fn ersatzstopp_braucht_baumauftrag() -> Result<(), String> {
        for baum in [true, false] {
            let mut kind = server_kind(10000).map_err(|e| e.to_string())?;
            let ergebnis = baum_abschliessen(&mut kind, baum, std::time::Duration::ZERO);
            assert!(matches!(kind.try_wait(), Ok(Some(s)) if !s.success()));
            assert_eq!(ergebnis, if baum { Ok(()) } else { Err("abbau") });
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_beendet_eigenen_probeserver() -> Result<(), String> {
        let mut kind = server_kind(10000).map_err(|e| e.to_string())?;
        ollama_beenden(&mut kind)?;
        assert!(matches!(kind.try_wait(), Ok(Some(_))));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn ende_der_pipe_beendet_das_eigene_kind() -> Result<(), String> {
        let start = std::time::Instant::now();
        let mut c = Command::new("sleep");
        c.arg("60");
        beaufsichtigen(&mut c, std::io::empty(), |_| Ok(()))?;
        assert!(start.elapsed() < std::time::Duration::from_secs(3));
        Ok(())
    }
}

#[cfg(any(windows, test))]
mod temperatur;

pub(super) fn messung() -> Result<String, &'static str> {
    #[cfg(windows)]
    {
        let mut c = client(WindowsProgramm::Nvidia).ok_or("installation")?;
        let aus = begrenzt(c.args(["-q", "-x"]), std::time::Duration::from_secs(2))?;
        temperatur::ausgabe(&String::from_utf8_lossy(&aus)).ok_or("format")
    }
    #[cfg(not(windows))]
    Err("plattform")
}
