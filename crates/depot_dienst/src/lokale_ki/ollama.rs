use std::io::{Read as _, Write as _};
use std::process::Child;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use depot_kern::json::{self, Json};

use crate::werkbank::LokaleKiStart;

pub(super) fn befehl(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
) -> Result<Json, &'static str> {
    aufrufen(start, modus, modell, eingabe, None)
}

pub(super) struct Modell {
    pub alias: String,
    pub quelle: String,
    pub gross: bool,
}
pub(super) fn aufrufen(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
    abbruch: Option<&AtomicBool>,
) -> Result<Json, &'static str> {
    aufrufen_bis(start, modus, modell, eingabe, abbruch, Duration::MAX)
}
pub(super) fn aufrufen_bis(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
    abbruch: Option<&AtomicBool>,
    rest: Duration,
) -> Result<Json, &'static str> {
    ausfuehren(start, modus, modell, eingabe, abbruch, rest, None)
}
pub(super) fn holen(
    start: &LokaleKiStart,
    modus: &str,
    klasse: Option<&str>,
    flag: &AtomicBool,
    a: &super::Zustand,
) -> Result<Json, &'static str> {
    ausfuehren(
        start,
        modus,
        klasse,
        None,
        Some(flag),
        Duration::MAX,
        Some(a),
    )
}
fn ausfuehren(
    start: &LokaleKiStart,
    modus: &str,
    modell: Option<&str>,
    eingabe: Option<&str>,
    abbruch: Option<&AtomicBool>,
    rest: Duration,
    anzeige: Option<&super::Zustand>,
) -> Result<Json, &'static str> {
    let seit = Instant::now();
    if rest.is_zero() {
        return Err("frist");
    }
    if abbruch.is_some_and(|a| a.load(Ordering::Acquire)) {
        return Err("abbruch");
    }
    // Gleiche Reservierung und Temperaturprüfung wie beim letzten Sparpaket.
    let fenstermodus = if modus == "sparfolge" {
        "sparsam"
    } else {
        modus
    };
    let fenster = start.tentakel.fenster(fenstermodus, || {
        start
            .messung
            .lock()
            .map_err(|_| "temperatur")?
            .gpu
            .startbereit()
    })?;
    if abbruch.is_some_and(|a| a.load(Ordering::Acquire)) || seit.elapsed() >= rest {
        return Err("abbruch");
    }
    // Kurze Folgepakete benutzen dieselbe bereits geladene Modellinstanz.
    let modus = if modus == "kurz" { "weiter" } else { modus };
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
    if let Some(bis) = fenster
        && start.tentakel.gestartet(bis).is_err()
    {
        let _ = kind.kill();
        let _ = kind.wait();
        return Err("tentakel");
    }
    let rest = fenster.map_or(rest, |bis| rest.min(bis.saturating_duration_since(seit)));
    let fortschritt = anzeige.and_then(|a| {
        kind.stderr.take().map(|pipe| {
            let a = std::sync::Arc::clone(a);
            std::thread::spawn(move || super::download::lesen(pipe, &a))
        })
    });
    let aus = warten(
        &mut kind,
        abbruch,
        match modus {
            "laufzeit" => Duration::from_secs(32 * 60),
            "modellholen" | "modellpruefen" => Duration::from_secs(63 * 60),
            "temperatur" | "status" | "entladen" | "versionsprobe" => Duration::from_secs(5),
            _ => Duration::from_secs(92),
        }
        .min(rest.saturating_sub(seit.elapsed())),
    );
    if let Some(f) = fortschritt {
        let _ = f.join();
    }
    let aus = aus.map_err(|e| match (fenster, e) {
        (Some(bis), "frist") if Instant::now() >= bis => "gpufrist",
        (Some(_), _) => "tentakel",
        _ => e,
    })?;
    let j = antwort_lesen(&aus);
    if let Some(bis) = fenster {
        // Bei verlorenem Modellkontakt ist der Rechenstillstand nicht belegt.
        if matches!(
            j,
            Err("frist" | "offline" | "ollama" | "probefrist" | "programm" | "format")
        ) {
            return Err("tentakel");
        }
        start.tentakel.fertig(bis)?;
    }
    // Erst nach dem bestätigten Abschluss darf eine unbrauchbare
    // Klassifikation die reguläre Paketverkleinerung auslösen.
    j.map_err(|e| if e == "meldungsformat" { "format" } else { e })
}
fn antwort_lesen(aus: &[u8]) -> Result<Json, &'static str> {
    if aus.len() > 160_000 {
        return Err("programm");
    }
    let j = json::lies(std::str::from_utf8(aus).map_err(|_| "format")?).map_err(|_| "format")?;
    match j.feld("fehler").and_then(Json::text) {
        Some("frist") => Err("frist"),
        Some("portfrist") => Err("portfrist"),
        Some("listenfrist") => Err("listenfrist"),
        Some("kopierfrist") => Err("kopierfrist"),
        Some("downloadfrist") => Err("downloadfrist"),
        Some("probefrist") => Err("probefrist"),
        Some("ollama") => Err("ollama"),
        Some("modell") => Err("modell"),
        Some("offline") => Err("offline"),
        Some("meldungsformat") if matches!(&j, Json::Objekt(o) if o.len() == 1) => {
            Err("meldungsformat")
        }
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
    abbruch: Option<&AtomicBool>,
    frist: Duration,
) -> Result<Vec<u8>, &'static str> {
    let stdout = kind.stdout.take().ok_or("programm")?;
    let (fertig, ende) = std::sync::mpsc::sync_channel(1);
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let ergebnis = stdout.take(160_001).read_to_end(&mut bytes).map(|_| bytes);
        let _ = fertig.send(ergebnis);
    });
    let start = Instant::now();
    let mut gelesen = None;
    let mut pause = Duration::from_millis(1);
    let mut beendet = false;
    loop {
        let abbrechen = abbruch.is_some_and(|flag| flag.load(Ordering::Acquire));
        if abbrechen || start.elapsed() >= frist {
            if !beendet {
                let _ = kind.kill();
                let _ = kind.wait();
            }
            return Err(if abbrechen { "abbruch" } else { "frist" });
        }
        if !beendet {
            match kind.try_wait() {
                Ok(Some(s)) if s.success() => beendet = true,
                Ok(Some(_)) => return Err("programm"),
                Ok(None) => (),
                Err(_) => {
                    let _ = kind.kill();
                    let _ = kind.wait();
                    return Err("programm");
                }
            }
        }
        // EOF und ein erfolgreicher Prozessabschluss sind beide erforderlich.
        // Auch bei geerbter offener Pipe gilt die ursprüngliche Zeitgrenze.
        let rest = frist
            .saturating_sub(start.elapsed())
            .min(Duration::from_millis(40));
        if let Some(bytes) = gelesen.take() {
            if beendet {
                return Ok(bytes);
            }
            gelesen = Some(bytes);
            std::thread::sleep(rest.min(pause));
            pause = pause.saturating_mul(2).min(Duration::from_millis(40));
        } else {
            match ende.recv_timeout(rest) {
                Ok(Ok(bytes)) => gelesen = Some(bytes),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
                _ => {
                    if !beendet {
                        let _ = kind.kill();
                        let _ = kind.wait();
                    }
                    return Err("programm");
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Server(Option<Child>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Stoppfehler {
    Vorzeitig,
    Windows,
    Aufseher,
    Frist,
}

impl Stoppfehler {
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Vorzeitig => " Der Server endete vor dem Stopp.",
            Self::Windows => " Windows hat das Beenden des Prozessbaums nicht bestätigt.",
            Self::Aufseher => " Der Aufseher endete mit Fehler.",
            Self::Frist => " Die Wartezeit auf den Aufseher endete ohne Bestätigung.",
        }
    }
}

impl Server {
    fn starten(
        &mut self,
        vier: bool,
        start: &LokaleKiStart,
        tag: &str,
        flag: &AtomicBool,
    ) -> Result<LokaleKiStart, &'static str> {
        if flag.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        #[cfg(windows)]
        let port = std::net::TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 11435))
            .map_err(|_| "port")?;
        #[cfg(windows)]
        drop(port);
        self.0 = Some(
            start
                .starten(if vier { "server-vier" } else { "server" }, Some(tag), true)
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
                if flag.load(Ordering::Acquire) {
                    return Err("abbruch");
                }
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
        aktiv.tentakel.anmelden(aktiv.pid)?;
        while frist.elapsed() < Duration::from_secs(25) && !flag.load(Ordering::Acquire) {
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
        flag: &AtomicBool,
        versionen: &Json,
        uhr: &mut super::download::Uhr,
    ) -> Result<(Self, LokaleKiStart, Modell), &'static str> {
        let zuerst = versionen
            .feld("laufzeit")
            .and_then(Json::text)
            .ok_or("installation")?;
        let fallback = versionen
            .feld("rueckfall")
            .and_then(Json::text)
            .filter(|v| !v.is_empty() && *v != zuerst);
        let mut server = Self::default();
        let mut versuch = server.probiere(start, zuerst, klasse, flag, uhr);
        if matches!(versuch, Err(e) if laufzeitwechsel(e))
            && let Some(fallback) = fallback
            && !flag.load(Ordering::Acquire)
        {
            // Der Aufseher muss den alten Prozessbaum zuerst erfolgreich beenden.
            server.stoppe_kind()?;
            versuch = server.probiere(start, fallback, klasse, flag, uhr);
        }
        if versuch.is_err() {
            server.stoppe_kind()?;
        }
        let (aktiv, modell) = versuch?;
        Ok((server, aktiv, modell))
    }

    fn probiere(
        &mut self,
        start: &LokaleKiStart,
        tag: &str,
        klasse: &str,
        flag: &AtomicBool,
        uhr: &mut super::download::Uhr,
    ) -> Result<(LokaleKiStart, Modell), &'static str> {
        let aktiv = self.starten(klasse == "vier", start, tag, flag)?;
        // Der Transfer hat eine eigene Frist und zählt nicht zum Analysefenster.
        let bestand = uhr.holen(&aktiv, Some(klasse), flag)?;
        if flag.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        let modell = if bestand.feld("modell").is_some() {
            bestand
        } else {
            aufrufen(&aktiv, "modellpruefen", Some(klasse), None, Some(flag))?
        };
        let alias = modell.feld("modell").and_then(Json::text).ok_or("modell")?;
        let quelle = modell.feld("quelle").and_then(Json::text).ok_or("modell")?;
        aufrufen(start, "aktivieren", Some(tag), None, Some(flag))?;
        Ok((
            aktiv,
            Modell {
                alias: alias.to_owned(),
                quelle: quelle.to_owned(),
                gross: modell.feld("gross").and_then(Json::wahr) == Some(true),
            },
        ))
    }
    pub fn stoppen(mut self) -> Result<(), Stoppfehler> {
        self.stoppe_kind_detail()
    }

    fn stoppe_kind(&mut self) -> Result<(), &'static str> {
        self.stoppe_kind_detail().map_err(|_| "abbau")
    }

    fn stoppe_kind_detail(&mut self) -> Result<(), Stoppfehler> {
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
                        Err(match status.code() {
                            Some(41) => Stoppfehler::Vorzeitig,
                            Some(42) => Stoppfehler::Windows,
                            _ => Stoppfehler::Aufseher,
                        })
                    };
                }
                Ok(None) if start.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(40));
                }
                _ => {
                    let _ = kind.kill();
                    // Nach Schließen der Pipe räumt der Aufseher sein eigenes Kind auf.
                    let _ = kind.try_wait();
                    return Err(Stoppfehler::Frist);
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

fn laufzeitwechsel(grund: &str) -> bool {
    !matches!(
        grund,
        "abbruch" | "platz" | "port" | "integritaet" | "gpu" | "abbau" | "downloadfrist"
    )
}

#[test]
fn kein_laufzeitwechsel_bei_eindeutigem_grund() {
    for fehler in ["abbau", "downloadfrist", "gpu", "integritaet", "abbruch"] {
        assert!(!laufzeitwechsel(fehler));
    }
    assert!(laufzeitwechsel("installation"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn nur_eindeutiger_meldungsfehler_bestaetigt_die_modellantwort() {
        let code = |aus: &[u8]| super::antwort_lesen(aus).err();
        assert_eq!(
            code(br#"{"fehler":"meldungsformat"}"#),
            Some("meldungsformat")
        );
        for defekt in [
            br#"{"fehler":"meldungsformat","fehler":"format"}"#.as_slice(),
            br#"{"fehler":"meldungsformat","antwort":"x"}"#,
            br#"{"fehler":"format"}"#,
            b"{",
        ] {
            assert_eq!(code(defekt), Some("format"));
        }
    }

    use super::*;
    #[cfg(windows)]
    #[test]
    fn fremder_port_bleibt_unberuehrt() -> std::io::Result<()> {
        let fremd = std::net::TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 11435))?;
        let start = crate::werkbank::Dienst::neu(
            std::env::temp_dir().join(crate::neues_token()),
            "lokal".into(),
            Box::new(|_, _| std::process::Command::new("darf-nicht-starten")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        )
        .lokale_ki_starter();
        let mut server = Server::default();
        let ergebnis = server.starten(false, &start, "v1.2.3", &AtomicBool::new(false));
        assert_eq!(ergebnis.err(), Some("port"));
        assert!(server.0.is_none());
        // Der fremde Dienst hält den Port weiter.
        assert!(std::net::TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, 11435)).is_err());
        drop(fremd);
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn ausgabe_ersetzt_keinen_exitstatus() -> std::io::Result<()> {
        for (skript, erwartet) in [
            ("printf ok; exit 1", "programm"),
            ("exec 1>&-; exec sleep 1", "frist"),
            ("sleep 1 & exit 0", "frist"),
        ] {
            let mut kind = std::process::Command::new("sh")
                .args(["-c", skript])
                .stdout(std::process::Stdio::piped())
                .spawn()?;
            let frist = if erwartet == "frist" {
                Duration::from_millis(100)
            } else {
                Duration::from_secs(5)
            };
            assert_eq!(warten(&mut kind, None, frist), Err(erwartet));
        }
        Ok(())
    }
}
