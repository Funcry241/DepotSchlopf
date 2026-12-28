//! TENTAKEL 1.1.0, Transport 5. Genau eine ausstehende Nachricht je Pipe.
use super::{FEHLER, Resultat};
use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

pub(super) type Satz = [u64; 8];
const FRIST: Duration = Duration::from_secs(3);

#[cfg(windows)]
fn pipe() -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt as _;
    let basis = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let name =
        super::super::speicher::datei(&basis.join(".gpuschlopf").join("adresse"), 80).ok()??;
    let zahl = name.strip_prefix("gpuschlopf-")?;
    if zahl.is_empty() || !zahl.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .security_qos_flags(0x0010_0000)
        .open(format!(r"\\.\pipe\{name}"))
        .ok()
}

fn tausche(stream: &mut (impl Read + Write), satz: Satz) -> std::io::Result<Satz> {
    let mut bytes = [0u8; 64];
    for (ziel, wort) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(satz) {
        ziel.copy_from_slice(&wort.to_le_bytes());
    }
    stream.write_all(&bytes)?;
    stream.read_exact(&mut bytes)?;
    let (werte, _) = bytes.as_chunks::<8>();
    let antwort: [[u8; 8]; 8] = werte.try_into().map_err(std::io::Error::other)?;
    Ok(antwort.map(u64::from_le_bytes))
}

pub(super) struct Leitung {
    pub generation: u64,
    pub sitzung: u64,
    tx: Option<SyncSender<Satz>>,
    rx: Receiver<Satz>,
}

impl Leitung {
    pub fn neu(status: bool) -> Resultat<Self> {
        #[cfg(not(windows))]
        let pipe = || None::<std::fs::File>;
        Self::oeffnen(status, pipe)
    }
    pub(super) fn oeffnen<S: Read + Write>(
        status: bool,
        verbinden: impl FnOnce() -> Option<S> + Send + 'static,
    ) -> Resultat<Self> {
        let (tx, an) = mpsc::sync_channel(1);
        let (ab, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .spawn(move || {
                let Some(mut stream) = verbinden() else {
                    return;
                };
                while let Ok(satz) = an.recv() {
                    let Ok(antwort) = tausche(&mut stream, satz) else {
                        break;
                    };
                    if ab.send(antwort).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| FEHLER)?;
        let mut l = Self {
            generation: 0,
            sitzung: 0,
            tx: Some(tx),
            rx,
        };
        let m = u64::from(status);
        match l.ruf([0, 5, 1, 1, 0, m, 0, 0])? {
            [0, 5, g @ 1..=u64::MAX, s @ 1..=u64::MAX, 1, 1, 0, art] if art == m => {
                l.generation = g;
                l.sitzung = s;
                Ok(l)
            }
            _ => Err(FEHLER),
        }
    }
    pub fn ruf(&mut self, s: Satz) -> Resultat<Satz> {
        self.bis(s, FRIST)
    }
    pub fn bis(&mut self, s: Satz, rest: Duration) -> Resultat<Satz> {
        let tx = self.tx.take().ok_or(FEHLER)?;
        if rest.is_zero() {
            return Err(FEHLER);
        }
        let seit = Instant::now();
        tx.try_send(s).map_err(|_| FEHLER)?;
        let a = self
            .rx
            .recv_timeout(rest.min(FRIST).saturating_sub(seit.elapsed()))
            .map_err(|_| FEHLER)?;
        self.tx = Some(tx);
        Ok(a)
    }
}
