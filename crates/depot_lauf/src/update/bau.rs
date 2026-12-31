//! Nur die festen Cargo-Ziele der Updateprüfung untersuchen.
//! Keine Pfade aus Compilertexten, root-output oder dem Kandidaten übernehmen.
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

const TAG: &[u8] = b"Signature: 8a477f597d28d172789f06886806bc55";
const ZIELE: [&str; 3] = ["", "kodex-sonde", "auftragsprobe"];
const SPERREN: [&str; 3] = [".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"];

fn metadaten(p: &Path) -> io::Result<Option<fs::Metadata>> {
    let m = match p.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        r => r?,
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(stopp(
                "Verknüpfung erkannt. Prüfe den TEMP-Pfad und seine Unterordner.",
            ));
        }
    }
    if !m.is_dir() && !m.is_file() {
        return Err(stopp(
            "Sonderpfad erkannt. Prüfe den TEMP-Pfad und seine Unterordner.",
        ));
    }
    Ok(Some(m))
}

fn vorhanden(p: &Path, ordner: bool) -> io::Result<bool> {
    match metadaten(p)? {
        None => Ok(false),
        Some(m) if m.is_dir() == ordner => Ok(true),
        Some(_) => Err(stopp(
            "Falscher Typ erkannt. Prüfe den TEMP-Pfad und seine Unterordner.",
        )),
    }
}

pub(super) fn pfad(p: &Path) -> io::Result<()> {
    if !p.is_absolute()
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(io::Error::other("Unsicherer Baupfad"));
    }
    for teil in p.ancestors().collect::<Vec<_>>().into_iter().rev() {
        vorhanden(teil, true)?;
    }
    Ok(())
}

fn kennung(ziel: &Path) -> io::Result<Option<bool>> {
    let p = ziel.join("CACHEDIR.TAG");
    if !vorhanden(&p, false)? {
        return Ok(None);
    }
    let mut signatur = [0; TAG.len()];
    match File::open(p)?.read_exact(&mut signatur) {
        Ok(()) => Ok(Some(signatur == TAG)),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(Some(false)),
        Err(e) => Err(e),
    }
}

struct Sperre(File);

impl Drop for Sperre {
    fn drop(&mut self) {
        // Ein parallel gestarteter Prozess kann bis exec noch ein Duplikat
        // halten. Die Freigabe nicht dem letzten close überlassen.
        let _ = self.0.unlock();
    }
}

fn pruefe_sperren(debug: &Path, sperren: &mut Vec<Sperre>) -> io::Result<bool> {
    let vorher = sperren.len();
    for name in SPERREN {
        let p = debug.join(name);
        if vorhanden(&p, false)? {
            let f = File::options().read(true).write(true).open(&p)?;
            f.try_lock().map_err(|_| {
                stopp("Cargo ist belegt. Warte auf das Ende der laufenden Prüfung.")
            })?;
            sperren.push(Sperre(f));
        }
    }
    Ok(sperren.len() != vorher)
}

fn fehlt_ausgabe(build: &Path) -> io::Result<bool> {
    if !vorhanden(build, true)? {
        return Ok(false);
    }
    let mut fehlt = false;
    for eintrag in fs::read_dir(build)? {
        let e = eintrag?;
        if !e
            .file_name()
            .to_str()
            .and_then(|n| n.strip_prefix("serde_core-"))
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            continue;
        }
        let p = e.path();
        vorhanden(&p, true)?;
        // Der Ordner der Build-Skript-EXE hat kein out und ist kein Treffer.
        if vorhanden(&p.join("output"), false)? && vorhanden(&p.join("root-output"), false)? {
            let out = p.join("out");
            fehlt |= !vorhanden(&out, true)? || !vorhanden(&out.join("private.rs"), false)?;
        }
    }
    Ok(fehlt)
}

fn schaden(bau: &Path, sperren: &mut Vec<Sperre>) -> io::Result<Option<&'static str>> {
    let mut grund = None;
    for name in ZIELE {
        let ziel = if name.is_empty() {
            bau.to_owned()
        } else {
            bau.join(name)
        };
        if !vorhanden(&ziel, true)? {
            continue;
        }
        let debug = ziel.join("debug");
        let hat_debug = vorhanden(&debug, true)?;
        let cargo = hat_debug && pruefe_sperren(&debug, sperren)?;
        let fehlt = hat_debug && fehlt_ausgabe(&debug.join("build"))?;
        let tag = kennung(&ziel)?;
        if tag != Some(true) && !cargo && !fehlt && fs::read_dir(&ziel)?.next().is_some() {
            return Err(stopp("Inhalt nicht zuordenbar. Prüfe die TEMP-Ablage."));
        }
        if fehlt {
            grund = Some("serde_core/out/private.rs fehlt");
        } else if cargo && tag == Some(false) && grund.is_none() {
            grund = Some("CACHEDIR.TAG ist ungültig");
        } else if cargo && tag.is_none() {
            println!(
                "[Update] Bauordner: CACHEDIR.TAG fehlt. Allein kein Beleg für einen Bauschaden."
            );
        }
    }
    Ok(grund)
}

/// Nur feste Texte an den Dienst geben. Auch Systemfehler können Pfade enthalten.
#[derive(Debug)]
struct Hinweis(&'static str);

impl std::fmt::Display for Hinweis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Hinweis {}

fn stopp(text: &'static str) -> io::Error {
    io::Error::other(Hinweis(text))
}

pub(super) fn meldung(e: io::Error) -> String {
    let text = e
        .into_inner()
        .and_then(|e| e.downcast::<Hinweis>().ok())
        .map_or(
            "Ziel nicht sicher nutzbar. Prüfe Inhalt und Zugriffsrechte der TEMP-Ablage.",
            |h| h.0,
        );
    format!("Bauordner: {text}")
}

pub(super) fn pruefen(ablage: &Path) -> io::Result<()> {
    pfad(ablage)?;
    if let Some(grund) = schaden(&ablage.join("bau-update"), &mut Vec::new())? {
        return Err(stopp(match grund {
            "CACHEDIR.TAG ist ungültig" => "CACHEDIR.TAG ungültig. Prüfe den Bauordner.",
            _ => "serde_core/out/private.rs fehlt. Prüfe den Bauordner.",
        }));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Probe(PathBuf);

    impl Probe {
        fn neu() -> io::Result<Self> {
            static NR: AtomicUsize = AtomicUsize::new(0);
            let nr = NR.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("ds-bau-{}-{nr}", std::process::id()));
            fs::create_dir(&p)?;
            Ok(Self(p))
        }

        fn ziel(&self) -> PathBuf {
            self.0.join("bau-update")
        }

        fn cargo(&self) -> io::Result<()> {
            let debug = self.ziel().join("debug");
            fs::create_dir_all(&debug)?;
            File::create_new(debug.join(".cargo-build-lock"))?;
            fs::write(self.ziel().join("CACHEDIR.TAG"), TAG)
        }
    }

    impl Drop for Probe {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn zwei_fehlende_ausgaben_aber_keine_verwechslung_mit_exe() -> io::Result<()> {
        let p = Probe::neu()?;
        p.cargo()?;
        let build = p.ziel().join("debug/build");
        fs::create_dir_all(build.join("serde_core-0000000000000000"))?;
        assert!(schaden(&p.ziel(), &mut vec![])?.is_none());
        for nr in 1..=2 {
            let paket = build.join(format!("serde_core-{nr:016x}"));
            fs::create_dir_all(paket.join("out"))?;
            for name in ["output", "root-output"] {
                fs::write(paket.join(name), "keinen Pfad daraus lesen")?;
            }
        }
        for nr in 1..=2 {
            assert!(schaden(&p.ziel(), &mut vec![])?.is_some_and(|s| s.contains("private.rs")));
            fs::write(
                build.join(format!("serde_core-{nr:016x}/out/private.rs")),
                "ok",
            )?;
        }
        assert!(schaden(&p.ziel(), &mut vec![])?.is_none());
        Ok(())
    }

    #[test]
    fn kennung_und_belegung() -> io::Result<()> {
        let p = Probe::neu()?;
        assert!(schaden(&p.ziel(), &mut vec![])?.is_none());
        p.cargo()?;
        let tag = p.ziel().join("CACHEDIR.TAG");
        fs::remove_file(&tag)?;
        assert!(schaden(&p.ziel(), &mut vec![])?.is_none());
        pruefen(&p.0)?;
        fs::write(&tag, "Signature: falsch")?;
        assert!(schaden(&p.ziel(), &mut vec![])?.is_some());
        let f = File::options()
            .write(true)
            .open(p.ziel().join("debug/.cargo-build-lock"))?;
        f.try_lock().map_err(io::Error::other)?;
        assert!(schaden(&p.ziel(), &mut vec![]).is_err());
        assert_eq!(fs::read_to_string(tag)?, "Signature: falsch");
        Ok(())
    }

    #[test]
    fn fremdinhalt_und_ausbruch_blockieren() -> io::Result<()> {
        let p = Probe::neu()?;
        fs::create_dir(p.ziel())?;
        fs::write(p.ziel().join("journal.txt"), "bleibt")?;
        assert!(schaden(&p.ziel(), &mut vec![]).is_err());
        assert!(pfad(&p.ziel().join("../daten")).is_err());
        assert!(pfad(Path::new("relativ")).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn link_auch_im_unterziel_blockiert() -> io::Result<()> {
        let p = Probe::neu()?;
        std::os::unix::fs::symlink(&p.0, p.ziel())?;
        assert!(schaden(&p.ziel(), &mut vec![]).is_err());
        fs::remove_file(p.ziel())?;
        p.cargo()?;
        std::os::unix::fs::symlink(&p.0, p.ziel().join("kodex-sonde"))?;
        assert!(schaden(&p.ziel(), &mut vec![]).is_err());
        Ok(())
    }

    #[test]
    fn dienst_erhaelt_keine_pfade_oder_fremden_zeilen() {
        for grund in ["Belegt: ", "Sonderpfad: ", "System: "] {
            let zeile = meldung(io::Error::other(format!(
                "{grund}/home/privat\nFEHLER: fremd"
            )));
            assert!(zeile.starts_with("Bauordner: "));
            assert_eq!(zeile.lines().count(), 1);
            assert!(!zeile.contains("privat"));
        }
    }
}
