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
        let adresse =
            std::fs::read_to_string(heim.join(".gpuschlopf/adresse")).map_err(|_| Absage::Fehlt)?;
        // Nur der eigene Rechner. Ein fremder Pfad in der Datei darf nicht hinausführen.
        if !adresse
            .strip_prefix("gpuschlopf-")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(Absage::Fehlt);
        }
        let leitung = File::options()
            .read(true)
            .write(true)
            .open(format!(r"\\.\pipe\{adresse}"))
            .map_err(|_| Absage::Fehlt)?;
        Self::ueber(leitung, groessen)
    }

    pub fn ueber(
        mut leitung: impl Read + Write + Send + 'static,
        groessen: &[u64],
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
            .map_err(|_| Absage::Fehlt)?;
        let mut platz = Self {
            hin,
            her,
            karte: String::new(),
            wahl: 0,
        };
        let gruss = platz
            .roh([0, VERSION, 0, 0, 0, 0, 0, 0])
            .map_err(|_| Absage::Fehlt)?;
        if !matches!(gruss, [0, VERSION, ..]) {
            return Err(Absage::Fehlt);
        }
        let mut r = [10, 0, 0, 0, 0, 0, 0, 0];
        if groessen.is_empty() || groessen.len() > 3 {
            return Err(Absage::Ungueltig);
        }
        for (ziel, mib) in r.iter_mut().skip(2).zip(groessen) {
            *ziel = *mib;
        }
        let [_, _, _, wahl, hoch, tief, ..] = platz.ruf(r)?;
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
        platz.wahl = usize::try_from(wahl).map_err(|_| Absage::Ungueltig)?;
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
