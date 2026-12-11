use std::io::{Read as _, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use depot_kern::json::{self, Json};

pub(super) fn befehl(
    start: &dyn Fn() -> Command,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
) -> Result<Json, &'static str> {
    aufrufen(start, modus, modell, eingabe, None)
}

pub(super) fn aufrufen(
    start: &dyn Fn() -> Command,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
    abbruch: Option<&AtomicBool>,
) -> Result<Json, &'static str> {
    if abbruch.is_some_and(|a| a.load(Ordering::Acquire)) {
        return Err("abbruch");
    }
    let mut c = start();
    c.arg(modus)
        .args(modell)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    c.stdin(if eingabe.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut kind = c.spawn().map_err(|_| "programm")?;
    if let Some(text) = eingabe
        && kind
            .stdin
            .take()
            .is_none_or(|mut s| s.write_all(text.as_bytes()).is_err())
    {
        let _ = kind.kill();
        let _ = kind.wait();
        return Err("programm");
    }
    let aus = if let Some(flag) = abbruch {
        warten(
            &mut kind,
            flag,
            match modus {
                "laufzeit" => Duration::from_secs(32 * 60),
                "modellpflege" => Duration::from_secs(63 * 60),
                _ => Duration::from_secs(92),
            },
        )?
    } else {
        let aus = kind.wait_with_output().map_err(|_| "programm")?;
        if !aus.status.success() {
            return Err("programm");
        }
        aus.stdout
    };
    if aus.len() > 160_000 {
        return Err("programm");
    }
    let j = json::lies(std::str::from_utf8(&aus).map_err(|_| "format")?).map_err(|_| "format")?;
    match j.feld("fehler").and_then(Json::text) {
        Some("frist") => Err("frist"),
        Some("ollama") => Err("ollama"),
        Some("modell") => Err("modell"),
        Some("offline") => Err("offline"),
        Some("kontext") => Err("kontext"),
        Some("speicher") => Err("speicher"),
        Some("installation") => Err("installation"),
        Some("plattform") => Err("plattform"),
        Some("platz") => Err("platz"),
        Some("laden") => Err("laden"),
        Some("integritaet") => Err("integritaet"),
        Some(_) => Err("format"),
        None => Ok(j),
    }
}

fn warten(
    kind: &mut Child,
    abbruch: &AtomicBool,
    frist: Duration,
) -> Result<Vec<u8>, &'static str> {
    let stdout = kind.stdout.take().ok_or("programm")?;
    let lesen = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(160_001).read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    let erfolg = loop {
        let abbrechen = abbruch.load(Ordering::Acquire);
        if abbrechen || start.elapsed() >= frist {
            let _ = kind.kill();
            let _ = kind.wait();
            return Err(if abbrechen { "abbruch" } else { "frist" });
        }
        match kind.try_wait() {
            Ok(Some(s)) => break s.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(_) => {
                let _ = kind.kill();
                let _ = kind.wait();
                break false;
            }
        }
    };
    if erfolg {
        lesen
            .join()
            .map_err(|_| "programm")?
            .map_err(|_| "programm")
    } else {
        Err("programm")
    }
}

#[derive(Default)]
pub(super) struct Server(Option<Child>);

impl Server {
    fn starten(
        &mut self,
        start: &dyn Fn() -> Command,
        tag: &str,
        flag: &AtomicBool,
    ) -> Result<(), &'static str> {
        if flag.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        #[cfg(windows)]
        let port = std::net::TcpListener::bind(("127.0.0.1", 11435)).map_err(|_| "port")?;
        #[cfg(windows)]
        drop(port);
        self.0 = Some(
            start()
                .args(["server", tag])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|_| "installation")?,
        );
        let frist = Instant::now();
        while frist.elapsed() < Duration::from_secs(25) && !flag.load(Ordering::Acquire) {
            if self
                .0
                .as_mut()
                .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))))
            {
                return Err("installation");
            }
            match aufrufen(start, "versionsprobe", Some(tag), None, Some(flag)) {
                Ok(_) => return Ok(()),
                Err("offline") => std::thread::sleep(Duration::from_millis(250)),
                Err(e) => return Err(e),
            }
        }
        Err("offline")
    }

    pub fn vorbereiten(
        start: &dyn Fn() -> Command,
        klasse: &str,
        flag: &AtomicBool,
    ) -> Result<(Self, String, String), &'static str> {
        let versionen = aufrufen(start, "laufzeit", None, None, Some(flag))?;
        let zuerst = versionen
            .feld("laufzeit")
            .and_then(Json::text)
            .ok_or("installation")?;
        let fallback = versionen
            .feld("rueckfall")
            .and_then(Json::text)
            .filter(|v| !v.is_empty() && *v != zuerst);
        let mut versuch = Self::probiere(start, zuerst, klasse, flag);
        if matches!(versuch, Err(e) if !matches!(e, "abbruch" | "platz" | "port" | "integritaet"))
            && let Some(fallback) = fallback
            && !flag.load(Ordering::Acquire)
        {
            versuch = Self::probiere(start, fallback, klasse, flag);
        }
        versuch
    }

    fn probiere(
        start: &dyn Fn() -> Command,
        tag: &str,
        klasse: &str,
        flag: &AtomicBool,
    ) -> Result<(Self, String, String), &'static str> {
        let mut server = Self::default();
        server.starten(start, tag, flag)?;
        let version = || {
            let mut c = start();
            c.env("DEPOTSCHLOPF_OLLAMA_VERSION", tag);
            c
        };
        let modell = aufrufen(&version, "modellpflege", Some(klasse), None, Some(flag))?;
        let alias = modell.feld("modell").and_then(Json::text).ok_or("modell")?;
        let quelle = modell.feld("quelle").and_then(Json::text).ok_or("modell")?;
        aufrufen(start, "aktivieren", Some(tag), None, Some(flag))?;
        Ok((server, alias.to_owned(), quelle.to_owned()))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(kind) = &mut self.0 {
            drop(kind.stdin.take());
            let _ = kind.wait();
        }
    }
}
