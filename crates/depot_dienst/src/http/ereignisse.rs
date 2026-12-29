//! Ein gemeinsamer Ereigniskanal für sichtbare Seiten. Nur der Anzeigetakt
//! geht über die Leitung. Die Inhalte beziehen die Seiten weiter getrennt.
use super::{Anfrage, SICHERHEIT, host_erlaubt};
use crate::anzeige::pruefung;
use std::io::Write;
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

const PLAETZE: usize = 3;
const LEBENSZEICHEN: Duration = Duration::from_secs(2);

enum Impuls {
    Seite(TcpStream, mpsc::Sender<()>),
    Bedienung,
}

#[derive(Clone, Debug)]
pub struct Kanal(SyncSender<Impuls>);

impl Kanal {
    pub fn starten(d: Arc<crate::werkbank::Dienst>, u: Arc<dyn crate::Umwelt>) -> Self {
        let (sender, empfang) = mpsc::sync_channel(PLAETZE);
        std::thread::spawn(move || {
            verteile(&d, &empfang, || {
                Some(crate::anzeige::takt_text(&d, u.as_ref(), crate::jetzt()?))
            });
        });
        Self(sender)
    }

    pub fn anmelden(&self, a: &Anfrage, mut strom: TcpStream) {
        if !zugelassen(a) {
            let _ = strom.write_all(&super::text(403, "Nur für die eigene Oberfläche"));
            return;
        }
        // Bei Überlast fällt die Seite auf einzelne Taktabrufe zurück.
        // Der Platz zählt bis zum Schließen weiter zum Verbindungslimit des Dienstes.
        let (platz, ende) = mpsc::channel();
        if self.0.try_send(Impuls::Seite(strom, platz)).is_ok() {
            let _ = ende.recv();
        }
    }

    pub fn wecken(&self) {
        let _ = self.0.try_send(Impuls::Bedienung);
    }
}

fn zugelassen(a: &Anfrage) -> bool {
    let host = a.kopf("host");
    a.methode == "GET"
        && a.abfrage.is_empty()
        && host_erlaubt(host)
        && a.kopf("accept") == Some("text/event-stream")
        && a.kopf("sec-fetch-site").is_none_or(|s| s == "same-origin")
        && match a.kopf("origin") {
            Some(o) => o.strip_prefix("http://") == host,
            None => a.kopf("sec-fetch-site") == Some("same-origin"),
        }
}

fn verteile(
    d: &crate::werkbank::Dienst,
    empfang: &Receiver<Impuls>,
    mut takt: impl FnMut() -> Option<String>,
) {
    let mut seiten: Vec<(TcpStream, mpsc::Sender<()>)> = Vec::new();
    let mut zuletzt = String::new();
    let mut gesendet = Instant::now();
    loop {
        // Ohne sichtbare Seite weder Zeitgeber noch Dateizugriff. Nach Bedienung
        // sofort prüfen, sonst auch Änderungen externer Schreiber erfassen.
        let impuls = if seiten.is_empty() {
            pruefung::abmelden(d);
            empfang.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            empfang.recv_timeout(pruefung::wartezeit(d))
        };
        // Verlassene Seiten geben ihren Platz auch bei raschem Profilwechsel frei.
        seiten.retain(|(s, _)| matches!(s.peek(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
        match impuls {
            Err(RecvTimeoutError::Disconnected) => {
                pruefung::abmelden(d);
                return;
            }
            Ok(Impuls::Seite(mut strom, platz)) => {
                if seiten.len() >= PLAETZE || strom.set_nonblocking(true).is_err() {
                    continue;
                }
                let kopf = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n{SICHERHEIT}\r\n"
                );
                if strom.write_all(kopf.as_bytes()).is_err() {
                    continue;
                }
                seiten.push((strom, platz));
                zuletzt.clear();
            }
            Ok(Impuls::Bedienung) | Err(RecvTimeoutError::Timeout) => {}
        }
        if seiten.is_empty() {
            continue;
        }
        let Some(text) = pruefung::verteilen(&mut takt) else {
            seiten.clear();
            continue;
        };
        if text != zuletzt || gesendet.elapsed() >= LEBENSZEICHEN {
            let nachricht = format!("data: {text}\n\n");
            seiten.retain_mut(|(s, _)| s.write_all(nachricht.as_bytes()).is_ok());
            zuletzt = text;
            gesendet = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ereignisse_nur_fuer_die_eigene_seite() {
        let mut a = Anfrage {
            methode: "GET".into(),
            pfad: "/teil/ereignisse".into(),
            abfrage: String::new(),
            kopf: vec![
                ("Host".into(), "127.0.0.1:47410".into()),
                ("Accept".into(), "text/event-stream".into()),
            ],
            rumpf: Vec::new(),
        };
        assert!(!zugelassen(&a));
        a.kopf.push(("Sec-Fetch-Site".into(), "same-origin".into()));
        assert!(zugelassen(&a));
        a.kopf
            .push(("Origin".into(), "http://localhost:47410".into()));
        assert!(!zugelassen(&a));
        a.kopf.pop();
        a.kopf
            .push(("Origin".into(), "http://127.0.0.1:47410".into()));
        assert!(zugelassen(&a));
        a.methode = "POST".into();
        assert!(!zugelassen(&a));
    }
}
