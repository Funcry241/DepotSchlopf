//! Vor der Rohbindung sind auch noch nicht ausgewertete Abrufe Originale.
use super::{Auswahl, Fehler, Path, fs, link};
use depot_journal::lernstand::b64;

fn jetzt() -> Result<i64, Fehler> {
    use std::time::{SystemTime, UNIX_EPOCH};
    #[cfg(test)]
    if let Some(zeit) = PROBE.get() {
        return Ok(zeit);
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .ok_or(Fehler::Grenze("Uhrzeit ungültig"))
}

#[cfg(test)]
thread_local! {pub(crate) static PROBE:std::cell::Cell<Option<i64>>=const{std::cell::Cell::new(None)};}

impl Auswahl {
    pub(super) fn dividenden(
        &mut self,
        daten: &Path,
        ausnahmen: Option<&mut Vec<String>>,
    ) -> Result<(), String> {
        let mut neu = Self {
            bytes: self.bytes,
            eintraege: self.eintraege,
            ..Self::default()
        };
        let mut sammeln = || {
            let filter = if ausnahmen.is_some() {
                Some(b64::auswahl(&self.stand, jetzt()?).map_err(Fehler::Grenze)?)
            } else {
                None
            };
            neu.abrufe(daten, |n| filter.as_ref().map_or(Ok(true), |f| f(n)))
        };
        match (sammeln(), ausnahmen) {
            (Ok(()), _) => {
                self.stand.append(&mut neu.stand);
                self.bytes = neu.bytes;
                self.eintraege = neu.eintraege;
            }
            (Err(Fehler::Grenze(grund)), Some(liste)) => {
                liste.push(format!("B6.4-Dividendenbelege ({grund})"));
            }
            (Err(_), Some(liste)) => {
                liste.push("B6.4-Dividendenbelege (verändert oder nicht sicher lesbar)".into());
            }
            (Err(e), _) => return Err(e.text()),
        }
        Ok(())
    }

    fn abrufe(
        &mut self,
        daten: &Path,
        beachten: impl Fn(&str) -> Result<bool, &'static str>,
    ) -> Result<(), Fehler> {
        for e in fs::read_dir(daten).map_err(|e| e.to_string())? {
            let e = e.map_err(|e| e.to_string())?;
            let Ok(name) = e.file_name().into_string() else {
                continue;
            };
            if b64::name(&name).is_none() || !beachten(&name).map_err(Fehler::Grenze)? {
                continue;
            }
            let meta = fs::symlink_metadata(e.path()).map_err(|e| e.to_string())?;
            if !meta.is_file() || link(&meta) {
                return Err(Fehler::Abbruch("Keine reguläre B6.4-Datei".into()));
            }
            if meta.len() > b64::MAX_BYTES as u64 {
                return Err(Fehler::Grenze("über 256 KiB je Abruf"));
            }
            self.sammeln(&e.path(), name.clone(), 0)?;
            if !self
                .stand
                .get(&name)
                .is_some_and(|bytes| b64::gueltig(&name, bytes))
            {
                return Err(Fehler::Grenze("ungültiger Dividendenbeleg"));
            }
        }
        Ok(())
    }
}

#[test]
fn kein_ueberlauf_in_den_kern() -> Result<(), String> {
    PROBE.set(Some(1_768_323_900));
    let d = std::env::temp_dir().join(format!("b64-grenze-{}", std::process::id()));
    let io = |e: std::io::Error| e.to_string();
    fs::create_dir(&d).map_err(io)?;
    let p = d.join("b64-DE0007164600-1768323600.json");
    fs::write(&p, "{}").map_err(io)?;
    let mut neu = Auswahl {
        bytes: super::GESAMT - 1,
        ..Auswahl::default()
    };
    let mut fehlt = Vec::new();
    neu.dividenden(&d, Some(&mut fehlt))?;
    assert!(fehlt.iter().any(|s| s.contains("512 MiB")));
    assert!(neu.stand.is_empty());
    assert_eq!(neu.bytes, super::GESAMT - 1);
    #[cfg(unix)]
    {
        fs::hard_link(&p, d.join("verweis")).map_err(io)?;
        assert!(neu.dividenden(&d, None).is_err());
    }
    fs::remove_dir_all(d).map_err(io)
}
