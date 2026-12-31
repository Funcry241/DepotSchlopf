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
                "Verknüpfung erkannt. Prüfe den Ablagepfad und seine Unterordner.",
            ));
        }
    }
    if !m.is_dir() && !m.is_file() {
        return Err(stopp(
            "Sonderpfad erkannt. Prüfe den Ablagepfad und seine Unterordner.",
        ));
    }
    Ok(Some(m))
}

fn vorhanden(p: &Path, ordner: bool) -> io::Result<bool> {
    match metadaten(p)? {
        None => Ok(false),
        Some(m) if m.is_dir() == ordner => Ok(true),
        Some(_) => Err(stopp(
            "Falscher Typ erkannt. Prüfe den Ablagepfad und seine Unterordner.",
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
            return Err(stopp("Inhalt nicht zuordenbar. Prüfe die Update-Ablage."));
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
            "Ziel nicht sicher nutzbar. Prüfe Inhalt und Zugriffsrechte der Update-Ablage.",
            |h| h.0,
        );
    format!("Bauordner: {text}")
}

pub(super) fn bauablage(temp: &Path, lokal: Option<&Path>) -> io::Result<std::path::PathBuf> {
    if !cfg!(windows) {
        return Ok(temp.to_owned());
    }
    lokales_ziel(temp, lokal)
}

fn lokales_ziel(temp: &Path, lokal: Option<&Path>) -> io::Result<std::path::PathBuf> {
    let ort = lokal
        .filter(|p| p.is_absolute())
        .ok_or_else(|| stopp("LOCALAPPDATA fehlt oder ist relativ."))?;
    let projekt = temp
        .file_name()
        .ok_or_else(|| stopp("Projektkennung fehlt."))?;
    Ok(ort.join("DepotSchlopf").join(projekt))
}

mod ersatz;
pub(super) use ersatz::Bau;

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
    fn lokale_ablage_und_einmaliger_vorbau() -> io::Result<()> {
        let p = Probe::neu()?;
        let temp = p.0.join("temp/projekt");
        assert!(lokales_ziel(&temp, None).is_err());
        assert!(lokales_ziel(&temp, Some(Path::new("relativ"))).is_err());
        assert_eq!(
            lokales_ziel(&temp, Some(&p.0))?,
            p.0.join("DepotSchlopf/projekt")
        );
        let bau = Bau::waehlen(&p.0)?
            .vorbau(&p.0, |_| unreachable!(), |_| unreachable!())
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        p.cargo()?;
        let bau = bau
            .vorbau(&p.0, |_| Ok(true), |_| unreachable!())
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        assert_eq!(bau.ziel, p.ziel());
        let neu = bau
            .vorbau(&p.0, |_| Ok(false), |_| Ok(u64::MAX))
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        assert_eq!(neu.ziel, p.0.join("bau-update-neu"));
        assert!(!neu.ziel.exists());
        assert!(p.ziel().join("CACHEDIR.TAG").exists());
        let neu = neu
            .vorbau(&p.0, |_| unreachable!(), |_| unreachable!())
            .map_err(|e| io::Error::other(format!("{e:?}")))?;
        neu.vor_start()?;
        Ok(())
    }

    #[test]
    fn quellfehler_sperrt_den_folgelauf_nicht() -> io::Result<()> {
        for (intakt, gleich) in [(true, true), (true, false), (false, true)] {
            let p = Probe::neu()?;
            p.cargo()?;
            let neu = Bau::waehlen(&p.0)?
                .vorbau(&p.0, |_| Ok(false), |_| Ok(u64::MAX))
                .map_err(|e| io::Error::other(format!("{e:?}")))?;
            let ziel = neu.ziel.clone();
            fs::create_dir(&ziel)?;
            if intakt {
                fs::write(ziel.join("CACHEDIR.TAG"), TAG)?;
            }
            assert_eq!(neu.nach_ablehnung(Some(101), || gleich).is_ok(), intakt);
            if intakt && gleich {
                assert_eq!(Bau::waehlen(&p.0)?.ziel, ziel);
            } else {
                assert!(Bau::waehlen(&p.0).is_err());
            }
        }
        Ok(())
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
        assert_eq!(Bau::waehlen(&p.0)?.ziel, p.ziel());
        Bau::kontrolle(&p.ziel())?;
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

    #[test]
    fn abgelehntes_gate_ist_keine_baufreigabe_fuer_defekten_ersatz() -> io::Result<()> {
        for intakt in [false, true] {
            let p = defekt()?;
            let bau = Bau::mit_platz(&p.0, |_| Ok(u64::MAX))?;
            let ziel = bau.ziel.clone();
            fs::create_dir(&ziel)?;
            if intakt {
                fs::write(ziel.join("CACHEDIR.TAG"), TAG)?;
            }
            assert_eq!(bau.nach_ablehnung(Some(1), || true).is_ok(), intakt);
            assert_eq!(Bau::waehlen(&p.0).is_ok(), intakt);
        }
        Ok(())
    }

    #[test]
    fn abbruch_signal_oder_geaenderte_kopie_bestaetigen_nichts() -> io::Result<()> {
        for (code, unveraendert) in [
            (Some(101), true),
            (Some(14), true),
            (None, true),
            (Some(1), false),
        ] {
            let p = defekt()?;
            let bau = Bau::mit_platz(&p.0, |_| Ok(u64::MAX))?;
            fs::create_dir(&bau.ziel)?;
            fs::write(bau.ziel.join("CACHEDIR.TAG"), TAG)?;
            bau.nach_ablehnung(code, || unveraendert)?;
            assert!(fs::read(p.0.join("bau-update-neu.status"))?.is_empty());
            let e = Bau::waehlen(&p.0)
                .err()
                .ok_or_else(|| io::Error::other("Ersatz ungeprüft übernommen"))?;
            assert!(meldung(e).contains("Prüfe den Ersatzordner"));
        }
        Ok(())
    }

    fn defekt() -> io::Result<Probe> {
        let p = Probe::neu()?;
        p.cargo()?;
        fs::remove_file(p.ziel().join("CACHEDIR.TAG"))?;
        let paket = p.ziel().join("debug/build/serde_core-1234567890abcdef");
        fs::create_dir_all(paket.join("out"))?;
        fs::write(paket.join("output"), "")?;
        fs::write(paket.join("root-output"), "")?;
        Ok(p)
    }

    #[test]
    fn platz_fehlt_oder_unbekannt() -> io::Result<()> {
        let p = defekt()?;
        for platz in [Ok(0), Err(io::Error::other("offline"))] {
            assert!(Bau::mit_platz(&p.0, |_| platz).is_err());
            assert_eq!(fs::read_dir(&p.0)?.count(), 1);
        }
        // Reale Plattformabfrage ohne Mindestanforderung an den Testrechner.
        crate::update::update_dialog::frei(&p.0)?;
        Ok(())
    }

    #[test]
    fn unterbrechung_und_zielwechsel_sperren_weitere_versuche() -> io::Result<()> {
        let p = defekt()?;
        let bau = Bau::mit_platz(&p.0, |_| Ok(u64::MAX))?;
        assert!(!bau.ziel.exists());
        assert!(Bau::mit_platz(&p.0, |_| Ok(u64::MAX)).is_err());
        fs::create_dir(&bau.ziel)?;
        assert!(bau.vor_start().is_err());
        drop(bau);
        // Selbst eine gültige Kennung ersetzt kein bestandenes Gate.
        fs::write(p.0.join("bau-update-neu/CACHEDIR.TAG"), TAG)?;
        assert!(Bau::mit_platz(&p.0, |_| Ok(u64::MAX)).is_err());
        assert_eq!(fs::read_dir(&p.0)?.count(), 3);
        Ok(())
    }

    #[test]
    fn echter_neubau_und_folgelauf_verwenden_dasselbe_ziel() -> io::Result<()> {
        let p = defekt()?;
        fs::write(p.ziel().join("beleg"), "unverändert")?;
        let bau = Bau::mit_platz(&p.0, |_| Ok(u64::MAX))?;
        let projekt = p.0.join("projekt");
        fs::create_dir_all(projekt.join("src"))?;
        fs::write(
            projekt.join("Cargo.toml"),
            "[workspace]\n[package]\nname='bauprobe'\nversion='0.1.0'\nedition='2024'\n",
        )?;
        fs::write(projekt.join("src/lib.rs"), "")?;
        bau.vor_start()?;
        let status = crate::abbild::cargo_befehl(&projekt, &bau.ziel)
            .args(["check", "--offline", "--quiet"])
            .status()?;
        assert!(status.success());
        let ziel = bau.nach_gate(true)?;
        assert_eq!(ziel, p.0.join("bau-update-neu"));
        assert_eq!(Bau::waehlen(&p.0)?.ziel, ziel);
        assert_eq!(fs::read_to_string(p.ziel().join("beleg"))?, "unverändert");
        assert!(!p.ziel().join("CACHEDIR.TAG").exists());
        fs::write(ziel.join("CACHEDIR.TAG"), "defekt")?;
        assert!(Bau::mit_platz(&p.0, |_| Ok(u64::MAX)).is_err());
        Ok(())
    }

    #[test]
    fn intakt_ohne_platzabfrage_und_belegt_ohne_reservierung() -> io::Result<()> {
        let p = Probe::neu()?;
        p.cargo()?;
        assert_eq!(
            Bau::mit_platz(&p.0, |_| Err(io::Error::other("unerwartet")))?.ziel,
            p.ziel()
        );
        fs::write(p.ziel().join("CACHEDIR.TAG"), "defekt")?;
        let f = File::options()
            .write(true)
            .open(p.ziel().join("debug/.cargo-build-lock"))?;
        f.try_lock().map_err(io::Error::other)?;
        assert!(Bau::mit_platz(&p.0, |_| Ok(u64::MAX)).is_err());
        assert_eq!(fs::read_dir(&p.0)?.count(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn junction_im_altbaum_blockiert() -> io::Result<()> {
        let p = defekt()?;
        let link = p.ziel().join("fremd");
        fs::create_dir(p.0.join("ziel"))?;
        let status = std::process::Command::new("cmd.exe")
            .current_dir(&p.0)
            .args(["/d", "/c", "mklink", "/J", r"bau-update\fremd", "ziel"])
            .status()?;
        assert!(status.success());
        let ergebnis = Bau::mit_platz(&p.0, |_| Ok(u64::MAX));
        fs::remove_dir(link)?;
        assert!(ergebnis.is_err());
        Ok(())
    }
}
