//! Leitung zu GPUSchlopf, Protokoll 4. Nur std, kein unsafe, kein Netz.
//! Diese Datei liegt wortgleich in GPUSchlopf (src/leitung.rs) und in den
//! Projekten, die sie nutzen. Vertrag und Rahmen stehen in GPUSchlopf, DIENST.md.
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

pub type Rahmen = [u64; 8];
const VERSION: u64 = 4;
/// Danach gilt der Dienst als verloren. Kein Aufruf blockiert länger.
const FRIST: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Absage {
    /// Kein passender Dienst. Das Projekt arbeitet wie ohne GPUSchlopf weiter.
    Fehlt,
    /// Speicher oder Modell ist vergeben.
    Belegt,
    /// Ein eiliger Auftrag wartet auf diese Karte.
    Vorrang,
    /// Rechenzeit des Modells verbraucht. Frühestens nach dieser Zeit wieder.
    Pause(Duration),
    /// Verbindung während der Arbeit verloren. Kein neues Paket beginnen.
    Verloren,
    /// Aufruf in falscher Reihenfolge oder mit ungültigen Werten.
    Ungueltig,
}

/// Modellnummer aus dem SHA-256 der Modelldatei. Umbenannte Kopien desselben
/// Modells teilen sich damit eine Rechenzeit.
pub fn kennung(digest: &str) -> Option<u64> {
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex.get(..16)?, 16)
        .ok()
        .filter(|n| *n != 0)
}

/// Windows meldet `ERROR_PIPE_BUSY`, solange der Dienst zwischen zwei
/// Verbindungen noch keine neue Instanz bereitgestellt hat.
const BESETZT: i32 = 231;

/// Wiederholt nur bei besetzter Pipe, höchstens 200 ms und damit weit unter `FRIST`.
fn oeffnen<T>(mut versuch: impl FnMut() -> std::io::Result<T>) -> Option<T> {
    for _ in 0..20 {
        match versuch() {
            Ok(t) => return Some(t),
            Err(e) if e.raw_os_error() == Some(BESETZT) => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
    None
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn tausche(s: &mut (impl Read + Write), r: &Rahmen) -> Option<Rahmen> {
    let mut b = [0; 64];
    for (ziel, wort) in b.as_chunks_mut::<8>().0.iter_mut().zip(r) {
        ziel.copy_from_slice(&wort.to_le_bytes());
    }
    s.write_all(&b).ok()?;
    s.read_exact(&mut b).ok()?;
    let mut antwort = [0; 8];
    for (wort, teil) in antwort.iter_mut().zip(b.as_chunks::<8>().0) {
        *wort = u64::from_le_bytes(*teil);
    }
    Some(antwort)
}

/// Zugesagter Grafikspeicher auf genau einer Karte. Zurückgeben heißt verwerfen.
/// Frei wird er, sobald auch der gemeldete Modellprozess beendet ist.
#[derive(Debug)]
pub struct Platz {
    hin: mpsc::Sender<Rahmen>,
    her: mpsc::Receiver<Rahmen>,
    /// Gerätekennung für `CUDA_VISIBLE_DEVICES`.
    pub karte: String,
    /// Index der erfüllten Größe aus der Anfrage.
    pub wahl: usize,
}

impl Platz {
    /// Bis zu drei Größen in MiB, die liebste zuerst. Wartet nie auf freien Speicher.
    pub fn anfragen(heim: &Path, groessen: &[u64]) -> Result<Self, Absage> {
        Self::anfragen_fuer(heim, groessen, 0, u64::from(std::process::id()))
    }
    /// Für Wiederholungen dieselbe Modell- und Projektkennung benutzen.
    pub fn anfragen_fuer(
        heim: &Path,
        groessen: &[u64],
        modell: u64,
        projekt: u64,
    ) -> Result<Self, Absage> {
        Self::anfragen_mit_takt(heim, groessen, modell, projekt, Duration::ZERO)
    }
    /// Zeit bis zum nächsten Versuch nach einer Absage. Kein automatischer Aufruf.
    pub fn anfragen_mit_takt(
        heim: &Path,
        groessen: &[u64],
        modell: u64,
        projekt: u64,
        erneut: Duration,
    ) -> Result<Self, Absage> {
        if erneut > Duration::from_secs(300)
            || (!erneut.is_zero() && (modell == 0 || projekt == 0 || ms(erneut) == 0))
        {
            return Err(Absage::Ungueltig);
        }
        let adresse =
            std::fs::read_to_string(heim.join(".gpuschlopf/adresse")).map_err(|_| Absage::Fehlt)?;
        // Nur der eigene Rechner. Ein fremder Pfad in der Datei darf nicht hinausführen.
        if !adresse
            .strip_prefix("gpuschlopf-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(Absage::Fehlt);
        }
        let pfad = format!(r"\\.\pipe\{adresse}");
        let leitung =
            oeffnen(|| File::options().read(true).write(true).open(&pfad)).ok_or(Absage::Fehlt)?;
        Self::ueber(leitung, groessen, modell, projekt, ms(erneut))
    }

    pub fn ueber(
        mut leitung: impl Read + Write + Send + 'static,
        groessen: &[u64],
        modell: u64,
        projekt: u64,
        erneut: u64,
    ) -> Result<Self, Absage> {
        let (hin, auftraege) = mpsc::channel::<Rahmen>();
        let (antworten, her) = mpsc::channel();
        // Eigener Thread, weil eine Pipe in std keine Lesefrist kennt.
        std::thread::Builder::new()
            .name("GPU-Leitung".into())
            .spawn(move || {
                for r in auftraege {
                    let Some(antwort) = tausche(&mut leitung, &r) else {
                        break;
                    };
                    if antworten.send(antwort).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| Absage::Verloren)?;
        let mut platz = Self {
            hin,
            her,
            karte: String::new(),
            wahl: 0,
        };
        let gruss = platz
            .roh([0, VERSION, 0, 0, 0, 0, 0, 0])
            .map_err(|_| Absage::Verloren)?;
        if !matches!(gruss, [0, VERSION, ..]) {
            return Err(Absage::Ungueltig);
        }
        let mut r = [10, 0, 0, 0, 0, modell, projekt, erneut];
        if groessen.is_empty() || groessen.len() > 3 {
            return Err(Absage::Ungueltig);
        }
        for (ziel, mib) in r.iter_mut().skip(2).zip(groessen) {
            *ziel = *mib;
        }
        let [_, bus, mib, wahl, hoch, tief, ..] = platz.ruf(r)?;
        let wahl = usize::try_from(wahl).map_err(|_| Absage::Ungueltig)?;
        if bus == 0 || (hoch == 0 && tief == 0) || mib == 0 || groessen.get(wahl) != Some(&mib) {
            return Err(Absage::Ungueltig);
        }
        let hex = format!("{hoch:016x}{tief:016x}");
        let teil = |a, b| hex.get(a..b).unwrap_or_default();
        platz.karte = format!(
            "GPU-{}-{}-{}-{}-{}",
            teil(0, 8),
            teil(8, 12),
            teil(12, 16),
            teil(16, 20),
            teil(20, 32)
        );
        platz.wahl = wahl;
        Ok(platz)
    }

    fn roh(&self, r: Rahmen) -> Result<Rahmen, Absage> {
        self.hin.send(r).map_err(|_| Absage::Verloren)?;
        self.her.recv_timeout(FRIST).map_err(|_| Absage::Verloren)
    }

    fn ruf(&mut self, r: Rahmen) -> Result<Rahmen, Absage> {
        let antwort = self.roh(r);
        if antwort.is_err() {
            // Eine verspätete Antwort darf nie zur nächsten Frage passen.
            self.hin = mpsc::channel().0;
        }
        let antwort = antwort?;
        match antwort {
            [0, ..] => Ok(antwort),
            [2, ..] => Err(Absage::Belegt),
            [3, warten, ..] => Err(Absage::Pause(Duration::from_millis(warten))),
            [4, ..] => Err(Absage::Vorrang),
            _ => Err(Absage::Ungueltig),
        }
    }

    /// Meldet den Prozess, der das Modell lädt. Pflicht vor dem ersten `rechnen`.
    pub fn besitzer(&mut self, pid: u32) -> Result<(), Absage> {
        self.ruf([11, u64::from(pid), 0, 0, 0, 0, 0, 0]).map(|_| ())
    }

    /// Rechenzeit für einen Schritt. Gewährt höchstens den Wunsch und nie weniger
    /// als `mindestens`. Das Projekt bricht den Schritt nach der gewährten Zeit ab.
    pub fn rechnen(
        &mut self,
        modell: u64,
        wunsch: Duration,
        mindestens: Duration,
    ) -> Result<Duration, Absage> {
        self.ruf([12, modell, ms(wunsch), ms(mindestens), 0, 0, 0, 0])
            .map(|[_, zeit, ..]| Duration::from_millis(zeit))
    }

    /// Nur nach vollständiger Antwort oder bestätigter Entladung des Modells. Es zählt
    /// die vom Dienst gemessene Zeit. Ohne Meldung läuft sie bis zum Prozessende.
    pub fn fertig(&mut self) -> Result<Duration, Absage> {
        self.ruf([13, 0, 0, 0, 0, 0, 0, 0])
            .map(|[_, zeit, ..]| Duration::from_millis(zeit))
    }
}

#[cfg(test)]
#[test]
fn gleiche_datei_gleiche_nummer() {
    let d = "3a40c32f1450b8380412898385b0e00df5d6d2d801dd192ca1acb7e735cd050e";
    assert_eq!(kennung(d), Some(0x3a40_c32f_1450_b838));
    assert_eq!(kennung(&format!("sha256:{d}")), kennung(d));
    assert_eq!(kennung("depotschlopf-analyse:a"), None);
}

#[test]
fn offene_leitung_prueft_gruss_auswahl_und_pause() -> Result<(), Absage> {
    struct Probe(std::io::Cursor<Vec<u8>>);
    impl Read for Probe {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(buf)
        }
    }
    impl Write for Probe {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let test = |version: u64, wahl: u64, mib: u64| {
        let antworten = [
            [0, version, 0, 0, 0, 0, 0, 0],
            [0, 1, mib, wahl, 2, 7, 0, 0],
            [0; 8],
            [3, 75000, 0, 0, 0, 0, 0, 0],
        ];
        let daten = antworten
            .into_iter()
            .flatten()
            .flat_map(u64::to_le_bytes)
            .collect();
        Platz::ueber(Probe(std::io::Cursor::new(daten)), &[20480, 7168], 0, 0, 0)
    };
    assert_eq!(test(3, 0, 20480).err(), Some(Absage::Ungueltig));
    assert_eq!(test(4, 2, 7168).err(), Some(Absage::Ungueltig));
    assert_eq!(test(4, 1, 20480).err(), Some(Absage::Ungueltig));
    assert_eq!(
        Platz::ueber(Probe(std::io::Cursor::new(vec![])), &[1], 0, 0, 0).err(),
        Some(Absage::Verloren)
    );
    let mut p = test(4, 1, 7168)?;
    p.besitzer(2)?;
    assert_eq!(
        p.rechnen(9, Duration::from_secs(92), Duration::from_secs(30)),
        Err(Absage::Pause(Duration::from_secs(75)))
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn besetzte_leitung_kurz_wiederholen() {
    let besetzt = || std::io::Error::from_raw_os_error(BESETZT);
    let mut n = 0;
    let ok = oeffnen(|| {
        n += 1;
        if n < 3 {
            return Err(besetzt());
        }
        Ok(n)
    });
    assert_eq!(ok, Some(3));
    // Dauerhaft besetzt oder ein anderer Fehler: kein Dienst.
    assert_eq!(oeffnen::<()>(|| Err(besetzt())), None);
    let mut n = 0;
    let fehlt = oeffnen::<()>(|| {
        n += 1;
        Err(std::io::ErrorKind::NotFound.into())
    });
    assert_eq!((fehlt, n), (None, 1));
}
