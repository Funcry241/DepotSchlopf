use super::{
    Duration, Ergebnis, Instant, Journal, Json, Path, SystemTime, Zeitpunkt, fs, json, probe,
    prozess,
};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
pub(super) enum Start {
    Hand,
    Nacht,
    Jetzt,
}

fn zeitfenster(dauer: Duration, stunde: u8, sofort: bool) -> bool {
    (sofort || (1..5).contains(&stunde)) && dauer < Duration::from_secs(1500)
}

pub(super) fn jetzt() -> Ergebnis<Zeitpunkt> {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .and_then(|d| d.as_secs().try_into().ok())
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or("Uhr")
}

pub(super) fn pause(ordner: &Path) -> Ergebnis<fs::File> {
    fs::create_dir_all(ordner).map_err(|_| "Ordner")?;
    let pfad = ordner.join("qwen4-pause");
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(pfad)
        .map_err(|_| "Sperre")?;
    f.try_lock().map_err(|_| "Messung läuft")?;
    let meta = f.metadata().map_err(|_| "Zeitmarke")?;
    if meta.len() != 0
        && meta
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_none_or(|d| d.as_secs() < 1800)
    {
        return Err("30 Minuten Kühlpause");
    }
    f.set_len(1)
        .and_then(|()| f.set_modified(SystemTime::now()))
        .map_err(|_| "Zeitmarke")?;
    Ok(f)
}
fn kuehl(messung: &str, start: bool) -> Ergebnis<usize> {
    let j = json::lies(messung).map_err(|_| "Sensoren")?;
    let karten = j
        .feld("karten")
        .and_then(Json::liste)
        .filter(|k| !k.is_empty())
        .ok_or("Sensoren")?;
    for k in karten {
        let grad = k.feld("grad").and_then(Json::anzahl).ok_or("Temperatur")?;
        let stopp = k
            .feld("stopp")
            .and_then(Json::anzahl)
            .ok_or("Grenze")?
            .min(70);
        if grad.saturating_add(if start { 10 } else { 1 }) > stopp {
            return Err("Kühlpause");
        }
    }
    Ok(karten.len())
}
// Kurz auf einen aktiven Schreiber prüfen. Keine Sperre über die Modellanfrage halten.
fn frei(pfad: &Path) -> Ergebnis<()> {
    let journal = fs::File::open(pfad).map_err(|_| "Journal")?;
    journal.try_lock_shared().map_err(|_| "Papierlauf aktiv")
}

enum Quelle {
    Nacht((u64, String), Option<std::sync::mpsc::Receiver<u64>>),
    // Der Dienst hält die Leitung nur für diesen einzelnen Download offen.
    Direkt(std::sync::mpsc::Receiver<u64>),
}

pub(super) struct Wache<'a> {
    daten: &'a Path,
    quelle: Quelle,
    seit: Instant,
    sofort: bool,
    transfer: bool,
    karten: usize,
}
impl<'a> Wache<'a> {
    pub(super) fn neu(daten: &'a Path) -> Ergebnis<Self> {
        Self::vergleich(daten, Start::Hand)
    }
    pub(super) fn vergleich(daten: &'a Path, art: Start) -> Ergebnis<Self> {
        let leitung = match art {
            Start::Hand => None,
            Start::Jetzt | Start::Nacht => Some(Self::leitung()?),
        };
        let w = Self {
            daten,
            quelle: Quelle::Nacht(
                Journal::hintergrund_abdruck(&daten.join("journal.txt")).map_err(|_| "Journal")?,
                leitung,
            ),
            seit: Instant::now(),
            sofort: matches!(art, Start::Jetzt),
            transfer: false,
            karten: kuehl(&prozess::messung()?, true)?,
        };
        w.pruefen(None)?;
        Ok(w)
    }
    pub(super) fn direkt(daten: &'a Path) -> Ergebnis<Self> {
        let w = Self {
            daten,
            quelle: Quelle::Direkt(Self::leitung()?),
            seit: Instant::now(),
            sofort: false,
            transfer: true,
            karten: kuehl(&prozess::messung()?, true)?,
        };
        w.pruefen(None)?;
        Ok(w)
    }
    fn leitung() -> Ergebnis<std::sync::mpsc::Receiver<u64>> {
        use std::io::Read as _;
        let mut start = [0; 5];
        std::io::stdin()
            .read_exact(&mut start)
            .map_err(|_| "Freigabe fehlt")?;
        if &start != b"START" {
            return Err("Freigabe fehlt");
        }
        let (sender, ende) = std::sync::mpsc::sync_channel::<u64>(1);
        std::thread::Builder::new()
            .spawn(move || {
                let mut bytes = [0; 8];
                while std::io::stdin().read_exact(&mut bytes).is_ok() {
                    if sender.send(u64::from_le_bytes(bytes)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| "Abbruchleitung")?;
        Ok(ende)
    }
    fn antwort(&self) -> Ergebnis<u64> {
        let Quelle::Nacht(_, Some(rx)) = &self.quelle else {
            return Err("Dienstleitung fehlt");
        };
        rx.recv_timeout(Duration::from_secs(12))
            .map_err(|_| "GPU-Zusage fehlt")
    }
    fn frist(&self) -> Ergebnis<()> {
        if let Quelle::Direkt(ende) | Quelle::Nacht(_, Some(ende)) = &self.quelle
            && ende.try_recv() != Err(std::sync::mpsc::TryRecvError::Empty)
        {
            return Err("Abbruch");
        }
        if matches!(self.quelle, Quelle::Direkt(_)) {
            return if self.seit.elapsed() < Duration::from_secs(10800) {
                Ok(())
            } else {
                Err("Zeitfenster")
            };
        }
        let (_, stunde, _, _, _) = jetzt()?.in_frankfurt().ok_or("Uhr")?;
        let erlaubt = if self.transfer {
            (1..5).contains(&stunde) && self.seit.elapsed() < Duration::from_secs(10800)
        } else {
            zeitfenster(self.seit.elapsed(), stunde, self.sofort)
        };
        if !erlaubt {
            return Err("Zeitfenster");
        }
        Ok(())
    }
    pub(super) fn pruefen(&self, pid: Option<u32>) -> Ergebnis<bool> {
        self.frist()?;
        if self
            .daten
            .join("lokale-ki/qwen4-abbruch")
            .try_exists()
            .unwrap_or(true)
        {
            return Err("Abbruch");
        }
        if let Quelle::Nacht(anker, _) = &self.quelle {
            frei(&self.daten.join("journal.txt"))?;
            if Journal::hintergrund_abdruck(&self.daten.join("journal.txt"))
                .ok()
                .as_ref()
                != Some(anker)
            {
                return Err("Papierjournal geändert");
            }
        }
        ports(
            &prozess::anschluesse()?,
            pid,
            !matches!(self.quelle, Quelle::Nacht(_, None)),
        )
    }
    pub(super) fn modell(
        &self,
        ablage: &Path,
        modell: (&str, &str),
        fragen: &[(&str, String)],
        bericht: &mut String,
    ) -> Ergebnis<([probe::Wert; 2], bool)> {
        self.server(ablage, modell.0, |flag| {
            probe::messen(modell, fragen, bericht, flag)
        })
    }
    pub(super) fn download(
        mut self,
        ablage: &Path,
        arbeit: impl FnOnce(&AtomicBool) -> Ergebnis<()> + Send,
    ) -> Ergebnis<()> {
        self.transfer = true;
        self.server(ablage, "", arbeit)?;
        self.pruefen(None)?;
        Ok(())
    }
    fn server<T: Send>(
        &self,
        ablage: &Path,
        modell: &str,
        auftrag: impl FnOnce(&AtomicBool) -> Ergebnis<T> + Send,
    ) -> Ergebnis<T> {
        self.pruefen(None)?;
        if kuehl(&prozess::messung()?, true)? != self.karten {
            return Err("Kartenwechsel");
        }
        let (mut kind, karte) = prozess::versuch(self.daten, ablage)?;
        let pid = kind.id();
        let begleitet = matches!(self.quelle, Quelle::Nacht(_, Some(_)));
        let aktiv = AtomicBool::new(true);
        std::thread::scope(|s| {
            let prozess = &mut kind;
            let flag = &aktiv;
            let ergebnis = (move || {
                let bis = serverstart(
                    begleitet,
                    || {
                        eprintln!("GPU {pid} {karte} {modell}");
                        self.antwort()
                    },
                    || self.pruefen(Some(pid)),
                    || {
                        prozess
                            .try_wait()
                            .map(|status| status.is_some())
                            .map_err(|_| "Prozess")
                    },
                )?;
                let arbeit = s.spawn(move || auftrag(flag));
                while !arbeit.is_finished() {
                    if !self.pruefen(Some(pid))?
                        || prozess.try_wait().map_err(|_| "Prozess")?.is_some()
                    {
                        return Err("Server beendet");
                    }
                    if kuehl(&prozess::messung()?, false)? != self.karten {
                        return Err("Kartenwechsel");
                    }
                    for _ in 0..10 {
                        if bis.is_some_and(|b| Instant::now() >= b) {
                            return Err("GPU-Zeitfenster");
                        }
                        if arbeit.is_finished() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                let wert = arbeit.join().map_err(|_| "Messlauf")??;
                if begleitet {
                    eprintln!("GPU-Fertig");
                    if self.antwort()? != 0 {
                        return Err("GPU-Abschluss");
                    }
                }
                Ok(wert)
            })();
            aktiv.store(false, Ordering::Release);
            prozess::ende(&mut kind)?;
            if begleitet && ergebnis.is_ok() {
                eprintln!("GPU-Ende");
                if self.antwort()? != 0 {
                    return Err("GPU-Freigabe");
                }
            }
            ergebnis
        })
    }
}

// Ollama kann schon beim Öffnen des Ports Kinder starten. Die PID daher
// sofort an TENTAKEL melden, damit der Server früh an den Windows-Job gebunden wird.
fn serverstart(
    begleitet: bool,
    anmelden: impl FnOnce() -> Ergebnis<u64>,
    mut bereit: impl FnMut() -> Ergebnis<bool>,
    mut beendet: impl FnMut() -> Ergebnis<bool>,
) -> Ergebnis<Option<Instant>> {
    let start = Instant::now();
    let bis = if begleitet {
        match anmelden()? {
            0 => None,
            ms @ 1..=180_000 => Some(
                start
                    .checked_add(Duration::from_millis(ms))
                    .ok_or("GPU-Frist")?,
            ),
            _ => return Err("GPU-Zusage ungültig"),
        }
    } else {
        None
    };
    loop {
        let offen = bereit()?;
        if bis.is_some_and(|b| Instant::now() >= b) {
            return Err("GPU-Zeitfenster");
        }
        if offen {
            return Ok(bis);
        }
        if start.elapsed() > Duration::from_secs(8) || beendet()? {
            return Err("Serverstart");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn ports(tabelle: &str, pid: Option<u32>, direkt: bool) -> Ergebnis<bool> {
    let mut bereit = false;
    let mut tcp = false;
    for zeile in tabelle.lines() {
        let mut f = zeile.split_whitespace();
        if f.next() != Some("TCP") {
            continue;
        }
        tcp = true;
        let adresse = f.next().ok_or("Netzstatus")?;
        match adresse.rsplit(':').next() {
            Some("47410") if direkt => {}
            Some("47410" | "11435") => return Err("Dienst aktiv"),
            Some("11436")
                if !adresse.starts_with("127.0.0.1:") || f.clone().next() == Some("0.0.0.0:0") =>
            {
                if adresse != "127.0.0.1:11436"
                    || pid.is_none()
                    || f.next_back().and_then(|v| v.parse().ok()) != pid
                {
                    return Err("Port belegt");
                }
                bereit = true;
            }
            _ => {}
        }
    }
    if !tcp {
        return Err("Netzstatus");
    }
    Ok(bereit)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direkt_nur_dienst_und_eigener_testport() {
        let t = " TCP 127.0.0.1:47410 0.0.0.0:0 LISTENING 42";
        assert_eq!(ports(t, None, true), Ok(false));
        assert!(ports(t, None, false).is_err());
        for port in ["11435", "11436"] {
            assert!(ports(&t.replace("47410", port), None, true).is_err());
        }
    }
    #[test]
    fn leitung_geschlossen_stoppt_direktabruf() {
        let (tx, rx) = std::sync::mpsc::channel();
        let w = Wache {
            daten: Path::new("."),
            quelle: Quelle::Direkt(rx),
            seit: Instant::now(),
            sofort: false,
            transfer: true,
            karten: 1,
        };
        assert_eq!(w.frist(), Ok(()));
        drop(tx);
        assert_eq!(w.frist(), Err("Abbruch"));
    }
    #[test]
    fn budget_fuer_vier_laeufe_bleibt_in_der_nacht() {
        // 40 Antworten zu 5 s, 40 zu 7,5 s und zweimal 60 s Vorbereitung.
        let dauer = Duration::from_secs(620);
        assert!(!zeitfenster(dauer, 13, false));
        assert!(zeitfenster(dauer, 13, true));
        assert!(!zeitfenster(Duration::from_secs(1500), 13, true));
        assert!(zeitfenster(dauer, 1, false));
        assert!(zeitfenster(Duration::from_secs(1499), 4, false));
        assert!(!zeitfenster(Duration::from_secs(1500), 2, false));
        assert!(!zeitfenster(dauer, 5, false));
        assert!(!zeitfenster(Duration::ZERO, 0, false));
    }
    #[test]
    fn schreiber_und_pause_sperren_die_messung() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("qwen4-probe-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let journal = dir.join("journal.txt");
        let f = fs::File::create_new(&journal)?;
        f.try_lock().map_err(std::io::Error::from)?;
        assert!(frei(&journal).is_err());
        drop(f);
        assert!(frei(&journal).is_ok());
        let marke = pause(&dir).map_err(std::io::Error::other)?;
        assert!(pause(&dir).is_err());
        drop(marke);
        assert!(pause(&dir).is_err());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn prozessanmeldung_vor_der_ersten_portpruefung() {
        let schritt = std::cell::Cell::new("Start");
        let bis = serverstart(
            true,
            || {
                assert_eq!(schritt.replace("Anmeldung"), "Start");
                Ok(90_000)
            },
            || {
                assert_eq!(schritt.replace("Port"), "Anmeldung");
                Ok(true)
            },
            || Err("unerwartete Prozessprüfung"),
        );
        assert!(matches!(bis, Ok(Some(_))));
        assert_eq!(schritt.get(), "Port");
        assert_eq!(
            serverstart(true, || Err("abgelehnt"), || Err("Port"), || Ok(false)),
            Err("abgelehnt")
        );
        assert_eq!(
            serverstart(false, || Err("Anmeldung"), || Ok(true), || Ok(false)),
            Ok(None)
        );
    }

    #[test]
    fn fremder_server() {
        let tab = "TCP 127.0.0.1:11436 0.0.0.0:0 LISTEN 54";
        assert_eq!(ports(tab, Some(54), false), Ok(true));
        assert!(ports(tab, Some(55), false).is_err());
        assert!(ports(&tab.replace("11436", "47410"), None, false).is_err());
        assert!(ports("", None, false).is_err());
    }
    #[test]
    fn grenzen() {
        let m = r#"{"karten":[{"grad":60,"stopp":70}]}"#;
        assert_eq!(kuehl(m, true), Ok(1));
        assert!(kuehl(&m.replace("60", "61"), true).is_err());
        assert!(kuehl(&m.replace("60", "70"), false).is_err());
        assert!(kuehl("{}", false).is_err());
    }
}
