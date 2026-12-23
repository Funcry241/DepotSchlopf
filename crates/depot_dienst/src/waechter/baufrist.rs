//! Ein gemeinsames Zeitbudget für das Entpacken, den Test und den Bau von P7.
//! Auch das Windows-Werkzeug zum Beenden des Prozessbaums hat eine Frist.
use std::io;
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

const TAKT: Duration = Duration::from_millis(100);
const ABBRUCH: Duration = Duration::from_secs(10);

pub(super) struct Baufrist {
    beginn: Instant,
    dauer: Duration,
    pub(super) bereinigen: bool,
}

impl Baufrist {
    pub(super) fn neu() -> Self {
        Self {
            beginn: Instant::now(),
            dauer: Duration::from_secs(900),
            bereinigen: true,
        }
    }

    // Die CPU-Probe begrenzt sich intern auf 300 Sekunden. Kurzer Zuschlag
    // für Start, Abschlussbericht und geordnetes Ende des Prozesses.
    pub(super) fn cpu() -> Self {
        Self {
            dauer: Duration::from_secs(330),
            ..Self::neu()
        }
    }

    #[cfg(test)]
    pub(super) fn testdauer(&mut self, dauer: Duration) {
        self.dauer = dauer;
    }

    pub(super) fn pruefen(&self) -> io::Result<()> {
        if self.beginn.elapsed() >= self.dauer {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "P7-Zeitgrenze überschritten",
            ));
        }
        Ok(())
    }

    pub(super) fn ausfuehren(
        &mut self,
        start: impl FnOnce() -> io::Result<Child>,
    ) -> io::Result<ExitStatus> {
        self.pruefen()?;
        let mut kind = start()?;
        match warten(&mut kind, self.beginn, self.dauer) {
            Ok(status) => {
                self.pruefen()?;
                Ok(status)
            }
            Err(fehler) => {
                self.bereinigen = abbrechen(&mut kind);
                Err(fehler)
            }
        }
    }
}

fn warten(kind: &mut Child, beginn: Instant, dauer: Duration) -> io::Result<ExitStatus> {
    loop {
        if let Some(status) = kind.try_wait()? {
            return Ok(status);
        }
        let rest = dauer.saturating_sub(beginn.elapsed());
        if rest.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Prozessfrist abgelaufen",
            ));
        }
        thread::sleep(TAKT.min(rest));
    }
}

fn abbrechen(kind: &mut Child) -> bool {
    if matches!(kind.try_wait(), Ok(Some(_))) {
        return true;
    }
    // Erst den Baum beenden. Ohne die Wurzel wäre die Zuordnung der Kinder verloren.
    #[cfg(windows)]
    let baum = prozessbaum_beenden(kind.id()).is_ok_and(|s| s.success());
    #[cfg(not(windows))]
    let baum = true;
    if !cfg!(windows) || !baum {
        let _ = kind.kill();
    }
    if warten(kind, Instant::now(), ABBRUCH).is_err() {
        let _ = kind.kill();
        let _ = warten(kind, Instant::now(), Duration::from_secs(1));
        return false;
    }
    baum
}

#[cfg(windows)]
fn prozessbaum_beenden(pid: u32) -> io::Result<ExitStatus> {
    let system = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("Windows-Ordner fehlt"))?
        .join("System32");
    let mut stop = crate::programmstand::programmbefehl(
        &system.join("taskkill.exe"),
        &system,
        &["/PID", &pid.to_string(), "/T", "/F"],
    )
    .spawn()?;
    let ergebnis = warten(&mut stop, Instant::now(), ABBRUCH);
    if ergebnis.is_err() {
        let _ = stop.kill();
        let _ = warten(&mut stop, Instant::now(), Duration::from_secs(1));
    }
    ergebnis
}

// Nur ein nicht bestätigter Abbruch sperrt neue Bauten. Keine gespeicherte
// Prozessnummer später noch einmal verwenden oder fremde Ordner entfernen.
const SPERRE: &str = "p7-abbruch-offen.txt";

pub(super) fn gesperrt(root: &std::path::Path) -> bool {
    root.join(SPERRE).try_exists().unwrap_or(true)
}

pub(super) fn sperren(root: &std::path::Path) -> io::Result<()> {
    use std::io::Write as _;
    let mut datei = std::fs::File::create_new(root.join(SPERRE))?;
    datei.write_all(
        b"P7: Prozessende unklar. Nach einem Windows-Neustart diese Datei entfernen.\n",
    )?;
    datei.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, File};
    use std::process::{Command, Stdio};

    #[test]
    fn unsicherer_abbruch_sperrt_nur_den_neubau() -> io::Result<()> {
        let root = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&root)?;
        assert!(!gesperrt(&root));
        sperren(&root)?;
        assert!(gesperrt(&root));
        assert!(sperren(&root).is_err());
        fs::remove_dir_all(root)
    }

    fn testprozess() -> io::Result<Command> {
        let mut c = Command::new(std::env::current_exe()?);
        c.args(["--exact", "waechter::baufrist::tests::baukind"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(c)
    }

    #[test]
    fn baukind() -> io::Result<()> {
        let Ok(rolle) = std::env::var("DEPOT_P7_FRISTTEST") else {
            return Ok(());
        };
        if cfg!(windows) && rolle == "bau" {
            let status = testprozess()?.env("DEPOT_P7_FRISTTEST", "enkel").status()?;
            assert!(status.success());
        } else {
            let datei = File::create_new("sperre")?;
            datei.lock()?;
            fs::write("bereit", b"ja")?;
            thread::sleep(Duration::from_secs(30));
            drop(datei);
        }
        Ok(())
    }

    #[test]
    fn frist_beendet_bau_und_unter_windows_auch_den_enkel() -> io::Result<()> {
        let ort = std::env::temp_dir().join(crate::neues_token());
        fs::create_dir(&ort)?;
        let mut frist = Baufrist::neu();
        frist.dauer = Duration::from_millis(500);
        let ergebnis = frist.ausfuehren(|| {
            let mut kind = testprozess()?
                .current_dir(&ort)
                .env("DEPOT_P7_FRISTTEST", "bau")
                .spawn()?;
            let seit = Instant::now();
            while !ort.join("bereit").exists() && seit.elapsed() < Duration::from_secs(10) {
                if kind.try_wait()?.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
            Ok(kind)
        });
        assert!(ergebnis.is_err_and(|e| e.kind() == io::ErrorKind::TimedOut));
        assert!(frist.bereinigen && ort.join("bereit").exists());
        let datei = File::open(ort.join("sperre"))?;
        datei.try_lock().map_err(io::Error::from)?;
        drop(datei);
        fs::remove_dir_all(ort)
    }

    #[test]
    fn restzeit_gilt_auch_fuer_den_naechsten_schritt() -> io::Result<()> {
        let mut frist = Baufrist::neu();
        assert!(
            frist
                .ausfuehren(|| testprozess()?.env_remove("DEPOT_P7_FRISTTEST").spawn())?
                .success()
        );
        frist.dauer = frist.beginn.elapsed();
        let mut gestartet = false;
        let ergebnis = frist.ausfuehren(|| {
            gestartet = true;
            Err(io::Error::other("unerwarteter Start"))
        });
        assert!(!gestartet);
        assert!(ergebnis.is_err_and(|e| e.kind() == io::ErrorKind::TimedOut));
        Ok(())
    }
}
