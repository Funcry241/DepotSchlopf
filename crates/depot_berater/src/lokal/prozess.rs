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
    Platz,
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
        WindowsProgramm::Platz => system("System32/WindowsPowerShell/v1.0/powershell.exe")?,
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
fn baumauftrag(
    kind: &mut std::process::Child,
    frist: std::time::Duration,
    mut stoppen: impl FnMut(&mut std::process::Child, std::time::Duration) -> Result<(), &'static str>,
) -> bool {
    use std::time::{Duration, Instant};
    let seit = Instant::now();
    let pause = Duration::from_millis(80);
    for versuch in 0..2 {
        // Ein Runner kann während taskkill /T verschwinden. Vor jedem
        // Versuch muss das eigene Serverhandle die PID noch bestätigen.
        if !matches!(kind.try_wait(), Ok(None)) {
            return false;
        }
        let rest = frist.saturating_sub(seit.elapsed());
        if rest.is_zero() {
            return false;
        }
        match stoppen(kind, rest) {
            Ok(()) => return seit.elapsed() < frist,
            Err(grund)
                if grund != "frist"
                    && versuch == 0
                    && frist.saturating_sub(seit.elapsed()) > pause =>
            {
                std::thread::sleep(pause);
            }
            Err(_) => return false,
        }
    }
    false
}

#[cfg(any(windows, test))]
fn ollama_beenden(kind: &mut std::process::Child) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        let bestaetigt = client(WindowsProgramm::Taskkill).is_some_and(|mut c| {
            c.args(["/pid", &kind.id().to_string(), "/t", "/f"]);
            baumauftrag(kind, std::time::Duration::from_secs(3), |_, rest| {
                begrenzt(&mut c, rest).map(|_| ())
            })
        });
        baum_abschliessen(kind, bestaetigt, std::time::Duration::from_secs(1))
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

pub(super) fn server(daten: &std::path::Path, tag: &str, vier: bool) -> Result<(), &'static str> {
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
        let mut modelle = root.parent().ok_or("installation")?.join("modelle");
        if vier {
            if super::verwaltung::version(tag) < Some((0, 40, 21)) {
                return Err("installation");
            }
            let basis = daten.canonicalize().map_err(|_| "integritaet")?;
            modelle = basis.join("lokal/qwen4-messung/modelle");
            if modelle.canonicalize().ok().as_ref() != Some(&modelle) || !modelle.is_dir() {
                return Err("integritaet");
            }
            c.env("OLLAMA_NOPRUNE", "1");
        }
        c.arg("serve")
            .env("OLLAMA_HOST", format!("127.0.0.1:{port}"))
            .env("OLLAMA_MODELS", modelle)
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
        let _ = (daten, tag, vier);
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
    fn baumstopp_hat_hoechstens_zwei_versuche_mit_gemeinsamer_frist() -> Result<(), String> {
        use std::time::Duration;
        let mut kind = server_kind(10000).map_err(|e| e.to_string())?;
        let frist = Duration::from_secs(3);
        for (zuerst, danach, anzahl, erfolg) in [
            (Ok(()), Err("installation"), 1, true),
            (Err("installation"), Ok(()), 2, true),
            (Err("installation"), Err("installation"), 2, false),
            (Err("frist"), Ok(()), 1, false),
        ] {
            let mut zeiten = Vec::new();
            let bestaetigt = baumauftrag(&mut kind, frist, |_, rest| {
                zeiten.push(rest);
                if zeiten.len() == 1 { zuerst } else { danach }
            });
            assert_eq!(bestaetigt, erfolg);
            assert_eq!(zeiten.len(), anzahl);
            if let [a, b] = zeiten.as_slice() {
                assert!(!b.is_zero() && b < a && *a <= frist);
            }
        }
        let mut aufgerufen = false;
        assert!(!baumauftrag(&mut kind, Duration::ZERO, |_, _| {
            aufgerufen = true;
            Ok(())
        }));
        assert!(!aufgerufen);
        beenden(&mut kind)?;
        Ok(())
    }

    #[test]
    fn kein_weiterer_baumstopp_nach_ende_des_servers() -> Result<(), String> {
        let mut kind = server_kind(10000).map_err(|e| e.to_string())?;
        let mut aufrufe = Vec::new();
        for _ in 0..2 {
            assert!(!baumauftrag(
                &mut kind,
                std::time::Duration::from_secs(3),
                |server, _| {
                    aufrufe.push(server.id());
                    beenden(server)?;
                    Err("installation")
                }
            ));
            assert!(matches!(kind.try_wait(), Ok(Some(_))));
            assert_eq!(aufrufe, [kind.id()]);
        }
        Ok(())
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

    #[cfg(windows)]
    fn baumprobe(rolle: &str) -> std::io::Result<Command> {
        let mut c = Command::new(std::env::current_exe()?);
        c.args([
            "--exact",
            "lokal::prozess::tests::probe_mit_runner",
            "--nocapture",
        ])
        .env("DEPOT_OLLAMA_BAUMPROBE", rolle)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
        Ok(c)
    }

    #[cfg(windows)]
    #[test]
    fn probe_mit_runner() -> std::io::Result<()> {
        use std::io::Write as _;
        match std::env::var("DEPOT_OLLAMA_BAUMPROBE").as_deref() {
            Ok("server") => {
                let _ = baumprobe("runner")?
                    .stderr(std::process::Stdio::inherit())
                    .status()?;
                // Auch nach Ende des Runners muss taskkill den Server noch antreffen.
            }
            Ok("runner") => std::io::stderr().write_all(b"R")?,
            _ => return Ok(()),
        }
        std::thread::sleep(std::time::Duration::from_secs(30));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_beendet_server_und_runner() -> std::io::Result<()> {
        use std::io::Error;
        use std::time::Duration;
        let mut kind = baumprobe("server")?
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        let mut pipe = kind
            .stderr
            .take()
            .ok_or_else(|| Error::other("Testpipe fehlt"))?;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut byte = [0];
            let _ = tx.send(pipe.read_exact(&mut byte).is_ok() && byte == *b"R");
            // Nur wenn beide Prozesse enden, sind alle Schreibenden weg.
            let _ = tx.send(matches!(pipe.read(&mut byte), Ok(0)));
        });
        let bereit = rx.recv_timeout(Duration::from_secs(20));
        let stopp = ollama_beenden(&mut kind);
        assert_eq!(bereit, Ok(true));
        stopp.map_err(Error::other)?;
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)), Ok(true));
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

pub(super) fn platz(daten: &std::path::Path) -> Result<u64, &'static str> {
    #[cfg(windows)]
    {
        let mut c = client(WindowsProgramm::Platz).ok_or("Plattenplatz")?;
        let bytes=begrenzt(c.current_dir(daten).args(["-NoProfile","-NonInteractive","-Command","[IO.DriveInfo]::new([IO.Path]::GetPathRoot([Environment]::CurrentDirectory)).AvailableFreeSpace"]),std::time::Duration::from_secs(5))?;
        String::from_utf8_lossy(&bytes)
            .trim()
            .parse()
            .map_err(|_| "Plattenplatz")
    }
    #[cfg(not(windows))]
    {
        let _ = daten;
        Err("Windows erforderlich")
    }
}
pub(super) fn anschluesse() -> Result<String, &'static str> {
    #[cfg(windows)]
    {
        let mut c = client(WindowsProgramm::Netstat).ok_or("Netzstatus")?;
        let bytes = begrenzt(c.args(["-ano"]), std::time::Duration::from_secs(2))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
    #[cfg(not(windows))]
    Err("plattform")
}
pub(super) fn versuch(
    daten: &std::path::Path,
    ablage: &std::path::Path,
) -> Result<(std::process::Child, String), &'static str> {
    #[cfg(windows)]
    {
        use super::{Json, json, verwaltung};
        let tag =
            std::fs::read_to_string(daten.join("lokal/ollama/laufzeit")).map_err(|_| "Laufzeit")?;
        let tag = tag.trim();
        if verwaltung::version(tag) < Some((0, 40, 21)) {
            return Err("Laufzeit zu alt");
        }
        let exe = verwaltung::geprueftes_programm(daten, tag)?;
        let j = json::lies(&gpu()).map_err(|_| "GPU")?;
        let id = j.feld("p40").and_then(Json::text).ok_or("P40 fehlt")?;
        if j.feld("frei_mib").and_then(Json::anzahl) < Some(20480) {
            return Err("GPU belegt");
        }
        let mut c = client(WindowsProgramm::Ollama(exe)).ok_or("Installation")?;
        c.arg("serve")
            .env("CUDA_VISIBLE_DEVICES", id)
            .env("OLLAMA_HOST", "127.0.0.1:11436")
            .env("OLLAMA_NOPRUNE", "1")
            .env(
                "OLLAMA_MODELS",
                ablage.canonicalize().map_err(|_| "Ablage")?,
            )
            .env("OLLAMA_NO_CLOUD", "1")
            .env("OLLAMA_NUM_PARALLEL", "1")
            .env("OLLAMA_MAX_LOADED_MODELS", "1")
            .env("OLLAMA_KEEP_ALIVE", "3m")
            .spawn()
            .map(|kind| (kind, id.to_owned()))
            .map_err(|_| "Server")
    }
    #[cfg(not(windows))]
    {
        let _ = (daten, ablage);
        Err("plattform")
    }
}
pub(super) fn ende(kind: &mut std::process::Child) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        ollama_beenden(kind)
    }
    #[cfg(not(windows))]
    {
        let _ = kind;
        Err("plattform")
    }
}
