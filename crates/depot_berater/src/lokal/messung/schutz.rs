use super::{
    Duration, Ergebnis, Instant, Journal, Json, Path, SystemTime, Zeitpunkt, fs, json, probe,
    prozess,
};
use std::sync::atomic::{AtomicBool, Ordering};

fn zeitfenster(dauer: Duration, stunde: u8) -> bool {
    (1..5).contains(&stunde) && dauer < Duration::from_secs(1500)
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

pub(super) struct Wache<'a> {
    daten: &'a Path,
    anker: (u64, String),
    seit: Instant,
    transfer: bool,
    karten: usize,
}
impl<'a> Wache<'a> {
    pub(super) fn neu(daten: &'a Path) -> Ergebnis<Self> {
        let w = Self {
            daten,
            anker: Journal::hintergrund_abdruck(&daten.join("journal.txt"))
                .map_err(|_| "Journal")?,
            seit: Instant::now(),
            transfer: false,
            karten: kuehl(&prozess::messung()?, true)?,
        };
        w.pruefen(None)?;
        Ok(w)
    }
    pub(super) fn pruefen(&self, pid: Option<u32>) -> Ergebnis<bool> {
        let (_, stunde, _, _, _) = jetzt()?.in_frankfurt().ok_or("Uhr")?;
        let erlaubt = if self.transfer {
            (1..5).contains(&stunde) && self.seit.elapsed() < Duration::from_secs(10800)
        } else {
            zeitfenster(self.seit.elapsed(), stunde)
        };
        if !erlaubt {
            return Err("Zeitfenster");
        }
        if self
            .daten
            .join("lokale-ki/qwen4-abbruch")
            .try_exists()
            .unwrap_or(true)
        {
            return Err("Abbruch");
        }
        frei(&self.daten.join("journal.txt"))?;
        if Journal::hintergrund_abdruck(&self.daten.join("journal.txt"))
            .ok()
            .as_ref()
            != Some(&self.anker)
        {
            return Err("Papierjournal geändert");
        }
        ports(&prozess::anschluesse()?, pid)
    }
    pub(super) fn modell(
        &self,
        ablage: &Path,
        modell: (&str, &str),
        fragen: &[(&str, String)],
        bericht: &mut String,
    ) -> Ergebnis<([probe::Wert; 2], bool)> {
        self.server(ablage, |flag| probe::messen(modell, fragen, bericht, flag))
    }
    pub(super) fn download(
        mut self,
        ablage: &Path,
        arbeit: impl FnOnce(&AtomicBool) -> Ergebnis<()> + Send,
    ) -> Ergebnis<()> {
        self.transfer = true;
        self.server(ablage, arbeit)?;
        self.pruefen(None)?;
        Ok(())
    }
    fn server<T: Send>(
        &self,
        ablage: &Path,
        auftrag: impl FnOnce(&AtomicBool) -> Ergebnis<T> + Send,
    ) -> Ergebnis<T> {
        self.pruefen(None)?;
        if kuehl(&prozess::messung()?, true)? != self.karten {
            return Err("Kartenwechsel");
        }
        let mut kind = prozess::versuch(self.daten, ablage)?;
        let pid = kind.id();
        let aktiv = AtomicBool::new(true);
        std::thread::scope(|s| {
            let start = Instant::now();
            let prozess = &mut kind;
            let flag = &aktiv;
            let ergebnis = (move || {
                while !self.pruefen(Some(pid))? {
                    if start.elapsed() > Duration::from_secs(8)
                        || prozess.try_wait().map_err(|_| "Prozess")?.is_some()
                    {
                        return Err("Serverstart");
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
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
                        if arbeit.is_finished() {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                arbeit.join().map_err(|_| "Messlauf")?
            })();
            aktiv.store(false, Ordering::Release);
            prozess::ende(&mut kind)?;
            ergebnis
        })
    }
}

fn ports(tabelle: &str, pid: Option<u32>) -> Ergebnis<bool> {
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
    fn budget_fuer_vier_laeufe_bleibt_in_der_nacht() {
        // 40 Antworten zu 5 s, 40 zu 7,5 s und zweimal 60 s Vorbereitung.
        let dauer = Duration::from_secs(620);
        assert!(zeitfenster(dauer, 1));
        assert!(zeitfenster(Duration::from_secs(1499), 4));
        assert!(!zeitfenster(Duration::from_secs(1500), 2));
        assert!(!zeitfenster(dauer, 5));
        assert!(!zeitfenster(Duration::ZERO, 0));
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
    fn fremder_server() {
        let tab = "TCP 127.0.0.1:11436 0.0.0.0:0 LISTEN 54";
        assert_eq!(ports(tab, Some(54)), Ok(true));
        assert!(ports(tab, Some(55)).is_err());
        assert!(ports(&tab.replace("11436", "47410"), None).is_err());
        assert!(ports("", None).is_err());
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
