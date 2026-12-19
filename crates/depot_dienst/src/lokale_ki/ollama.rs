use super::Zustand;
use std::io::{Read as _, Write as _};
use std::process::Child;
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use depot_kern::json::{self, Json};

use crate::werkbank::LokaleKiStart;

pub(super) struct Kontrolle {
    pub seit: Instant,
    pub anzeige: Zustand,
    pub abbruch: Arc<std::sync::atomic::AtomicBool>,
}

impl Kontrolle {
    pub fn pruefe(&self) -> Result<(), &'static str> {
        if self.abbruch.load(Ordering::Acquire) {
            Err("abbruch")
        } else if self.seit.elapsed() >= super::ZEITFENSTER {
            Err("laufgrenze")
        } else {
            Ok(())
        }
    }

    pub fn schritt(&self, text: &'static str) {
        self.anzeige
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .schritt = text;
    }
}

pub(super) fn befehl(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
) -> Result<Json, &'static str> {
    aufrufen(start, modus, modell, eingabe, None)
}

pub(super) fn aufrufen(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
    abbruch: Option<&Kontrolle>,
) -> Result<Json, &'static str> {
    if let Some(k) = abbruch {
        k.pruefe()?;
        k.schritt(match modus {
            "gpu" => "Grafikspeicher prüfen",
            "laufzeit" => "Ollama vorbereiten",
            "versionsprobe" => "Ollama starten",
            "modellpflege" => "Modell prüfen und laden",
            "aktivieren" => "Modell aktivieren",
            _ => "Belegpaket auswerten",
        });
    }
    let mut kind = start
        .starten(modus, modell, eingabe.is_some())
        .map_err(|_| "programm")?;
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
    let aus = warten(
        &mut kind,
        abbruch,
        match modus {
            "laufzeit" => Duration::from_secs(32 * 60),
            "modellpflege" => Duration::from_secs(63 * 60),
            "status" | "entladen" | "versionsprobe" => Duration::from_secs(5),
            _ => Duration::from_secs(92),
        },
    )?;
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
        Some("port") => Err("port"),
        Some("laden") => Err("laden"),
        Some("integritaet") => Err("integritaet"),
        Some(_) => Err("format"),
        None => Ok(j),
    }
}

fn warten(
    kind: &mut Child,
    abbruch: Option<&Kontrolle>,
    frist: Duration,
) -> Result<Vec<u8>, &'static str> {
    let stdout = kind.stdout.take().ok_or("programm")?;
    let lesen = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.take(160_001).read_to_end(&mut bytes).map(|_| bytes)
    });
    let start = Instant::now();
    let erfolg = loop {
        let grund = abbruch.and_then(|k| k.pruefe().err());
        if grund.is_some() || start.elapsed() >= frist {
            let _ = kind.kill();
            let _ = kind.wait();
            return Err(grund.unwrap_or("frist"));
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
        start: &LokaleKiStart,
        tag: &str,
        flag: &Kontrolle,
    ) -> Result<LokaleKiStart, &'static str> {
        flag.pruefe()?;
        #[cfg(windows)]
        let port = std::net::TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 11435))
            .map_err(|_| "port")?;
        #[cfg(windows)]
        drop(port);
        self.0 = Some(
            start
                .starten("server", Some(tag), true)
                .map_err(|_| "installation")?,
        );
        let frist = Instant::now();
        let mut aktiv = start.clone();
        aktiv.version = Some(tag.to_owned());
        #[cfg(windows)]
        {
            use std::io::{BufRead as _, BufReader};
            let ausgabe = self
                .0
                .as_mut()
                .and_then(|kind| kind.stdout.take())
                .ok_or("installation")?;
            let (senden, empfangen) = std::sync::mpsc::sync_channel(1);
            std::thread::spawn(move || {
                let mut zeile = String::new();
                if BufReader::new(ausgabe.take(64))
                    .read_line(&mut zeile)
                    .is_ok()
                {
                    let zeile = zeile.trim();
                    let ergebnis = match zeile.parse::<u32>() {
                        Ok(pid) if pid > 0 => Ok(pid),
                        _ => {
                            let j = json::lies(zeile).ok();
                            Err(
                                match j
                                    .as_ref()
                                    .and_then(|j| j.feld("fehler"))
                                    .and_then(Json::text)
                                {
                                    Some("integritaet") => "integritaet",
                                    Some("offline") => "offline",
                                    _ => "installation",
                                },
                            )
                        }
                    };
                    let _ = senden.send(ergebnis);
                }
            });
            loop {
                flag.pruefe()?;
                match empfangen.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(pid)) => {
                        aktiv.pid = Some(pid);
                        break;
                    }
                    Ok(Err(fehler)) => return Err(fehler),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                        if frist.elapsed() < Duration::from_secs(5) => {}
                    _ => return Err("installation"),
                }
            }
        }
        while frist.elapsed() < Duration::from_secs(25) {
            flag.pruefe()?;
            if self
                .0
                .as_mut()
                .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))))
            {
                return Err("installation");
            }
            match aufrufen(&aktiv, "versionsprobe", Some(tag), None, Some(flag)) {
                Ok(_) => return Ok(aktiv),
                Err("offline" | "frist") => std::thread::sleep(Duration::from_millis(250)),
                Err(e) => return Err(e),
            }
        }
        Err("offline")
    }

    pub fn vorbereiten(
        start: &LokaleKiStart,
        klasse: &str,
        flag: &Kontrolle,
    ) -> Result<(Self, LokaleKiStart, String, String), &'static str> {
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
            && flag.pruefe().is_ok()
        {
            versuch = Self::probiere(start, fallback, klasse, flag);
        }
        versuch
    }

    fn probiere(
        start: &LokaleKiStart,
        tag: &str,
        klasse: &str,
        flag: &Kontrolle,
    ) -> Result<(Self, LokaleKiStart, String, String), &'static str> {
        let mut server = Self::default();
        let aktiv = server.starten(start, tag, flag)?;
        let modell = aufrufen(&aktiv, "modellpflege", Some(klasse), None, Some(flag))?;
        let alias = modell.feld("modell").and_then(Json::text).ok_or("modell")?;
        let quelle = modell.feld("quelle").and_then(Json::text).ok_or("modell")?;
        aufrufen(start, "aktivieren", Some(tag), None, Some(flag))?;
        Ok((server, aktiv, alias.to_owned(), quelle.to_owned()))
    }
    pub fn stoppen(mut self) -> Result<(), &'static str> {
        self.stoppe_kind()
    }

    fn stoppe_kind(&mut self) -> Result<(), &'static str> {
        let Some(mut kind) = self.0.take() else {
            return Ok(());
        };
        drop(kind.stdin.take());
        let start = Instant::now();
        loop {
            match kind.try_wait() {
                Ok(Some(status)) => {
                    return if status.success() {
                        Ok(())
                    } else {
                        Err("abbau")
                    };
                }
                Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                _ => {
                    let _ = kind.kill();
                    // Nach Schließen der Pipe räumt der Aufseher sein eigenes Kind auf.
                    let _ = kind.try_wait();
                    return Err("abbau");
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stoppe_kind();
    }
}

#[test]
fn abgelaufene_frist_sperrt_auch_die_vorbereitung() -> Result<(), String> {
    let k = Kontrolle {
        seit: Instant::now()
            .checked_sub(super::ZEITFENSTER)
            .ok_or("Startzeit")?,
        anzeige: Arc::default(),
        abbruch: Arc::default(),
    };
    assert_eq!(k.pruefe(), Err("laufgrenze"));
    k.abbruch.store(true, Ordering::Release);
    assert_eq!(k.pruefe(), Err("abbruch"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn laufende_anfrage_endet_an_der_gemeinsamen_frist() -> Result<(), String> {
    use std::process::{Command, Stdio};
    let k = Kontrolle {
        seit: Instant::now()
            .checked_sub(super::ZEITFENSTER.saturating_sub(Duration::from_millis(100)))
            .ok_or("Startzeit")?,
        anzeige: Arc::default(),
        abbruch: Arc::default(),
    };
    let mut kind = Command::new("sleep")
        .arg("4")
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        warten(&mut kind, Some(&k), Duration::from_secs(2)),
        Err("laufgrenze")
    );
    assert!(kind.try_wait().map_err(|e| e.to_string())?.is_some());
    Ok(())
}
