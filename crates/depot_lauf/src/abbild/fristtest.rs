//! Die Frist erst auslösen, wenn der Enkel nachweislich eine Datei sperrt.

#[cfg(test)]
mod prozesse {
    use crate::abbild::prueflauf;
    use std::cell::Cell;
    use std::fs::{self, File, TryLockError};
    use std::io;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const ROLLE: &str = "DEPOTSCHLOPF_PRUEFLAUF_TEST";

    fn prozess(rolle: &str) -> io::Result<Command> {
        let mut c = Command::new(std::env::current_exe()?);
        c.args(["--exact", "abbild::fristtest::prozesse::helfer"])
            .env(ROLLE, rolle)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Ok(c)
    }

    fn bis_zur_freigabe() -> io::Result<()> {
        // Auch bei fehlerhaftem Abbruch bleibt kein Dauerläufer zurück.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60)
            && !std::path::Path::new("beenden").try_exists()?
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    #[test]
    fn helfer() -> io::Result<()> {
        match std::env::var(ROLLE).as_deref() {
            Ok("kind") => {
                let status = prozess("enkel")?.status()?;
                // taskkill /T beendet zuerst den Enkel. Das Kind muss bis zum
                // eigenen Abbruch leben, sonst meldet taskkill ein fehlendes Ziel.
                bis_zur_freigabe()?;
                assert!(status.success());
            }
            Ok("enkel") => {
                let sperre = File::create_new("sperre")?;
                sperre.lock()?;
                bis_zur_freigabe()?;
                File::create_new("selbst_beendet")?;
                drop(sperre);
            }
            _ => {}
        }
        Ok(())
    }

    #[test]
    fn frist_beendet_auch_den_enkel() -> io::Result<()> {
        let zeit = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let ort = std::env::temp_dir().join(format!(
            "depot_frist_{}_{}",
            std::process::id(),
            zeit.as_nanos()
        ));
        fs::create_dir(&ort)?;
        let bereit = Cell::new(false);
        let start = Instant::now();
        let ergebnis = prueflauf(prozess("kind")?.current_dir(&ort), || {
            if File::open(ort.join("sperre"))
                .is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
            {
                bereit.set(true);
            }
            bereit.get() || start.elapsed() >= Duration::from_secs(60)
        });
        // Ein überlebender Enkel beendet sich selbst und hinterlässt einen Beleg.
        File::create_new(ort.join("beenden"))?;
        let ende = Instant::now();
        let datei = File::open(ort.join("sperre"))?;
        while let Err(e) = datei.try_lock() {
            if !matches!(e, TryLockError::WouldBlock) || ende.elapsed() >= Duration::from_secs(5) {
                return Err(e.into());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let selbst_beendet = ort.join("selbst_beendet").try_exists()?;
        drop(datei);
        fs::remove_dir_all(ort)?;
        assert!(bereit.get(), "Der Enkel hat die Datei nie gesperrt");
        assert!(ergebnis.map_err(io::Error::other)?.is_none());
        assert!(!selbst_beendet, "Der Enkel überlebte den Abbruch");
        Ok(())
    }

    #[test]
    fn rechtzeitiges_ende_liefert_den_exitstatus() -> io::Result<()> {
        let start = Instant::now();
        let status = prueflauf(&mut prozess("kurz")?, || {
            start.elapsed() >= Duration::from_secs(60)
        })
        .map_err(io::Error::other)?;
        assert!(status.is_some_and(|s| s.success()));
        Ok(())
    }
}
