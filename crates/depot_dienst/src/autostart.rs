//! Windows-Autostart für den aktuellen Benutzer. Der kleine WSH-Starter öffnet die
//! vorhandene DepotSchlopf.cmd ohne Konsolenfenster. Nur den eigenen Eintrag ändern,
//! bei einem anderen Projektpfad ausschließlich auf ausdrücklichen Wunsch.

use std::fs;
use std::io::{ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};

const CMD: &str = "DepotSchlopf.cmd";
const VBS: &str = "DepotSchlopf.vbs";
const MERKER: &str = "autostart-festgelegt.v1";
const MAX_DATEI: u64 = 4096;
const GEAENDERT: &str = "Der Autostart-Eintrag wurde inzwischen geändert";

// Historische Einträge, einschließlich der Fassung ohne Umlaute.
const KOPF: &str = "rem Autostart von DepotSchlopf. Entfernen über die Einrichtung.";
const KOPF_ASCII: &str = "rem Autostart von DepotSchlopf. Entfernen \x75eber die Einrichtung.";
const START: &str = "start \"DepotSchlopf\" /min \"";
const ENDE: &str = "\\DepotSchlopf.cmd\" --ohne-browser";
const AUFRUF: &str = r#"code = shell.Run("""%SystemRoot%\System32\cmd.exe"" /d /v:off /s /c """""#;

/// Der Autostart-Ordner des Benutzers, wenn APPDATA einen absoluten Pfad nennt.
pub fn ordner() -> Option<PathBuf> {
    Some(Orte::benutzer().ok()?.startup)
}

/// Inhalt der VBS-Datei für den Autostart.
pub fn inhalt(wurzel: &Path) -> Result<String, String> {
    startskript(wurzel, false)
}

/// WSH startet genau eine CMD und wartet auf deren Ende. Nur der Kindprozess
/// erbt die Einstellung für den Infobereich, das Benutzerprofil bleibt unverändert.
pub fn startskript(wurzel: &Path, mit_browser: bool) -> Result<String, String> {
    let w = sicherer_pfad(wurzel)?;
    // Während der Migration kann kurzzeitig beides existieren. Selbst nach einem
    // Abbruch zwischen Anlegen und Löschen bleibt dann nur die alte CMD aktiv.
    let schutz = if mit_browser {
        ""
    } else {
        "If CreateObject(\"Scripting.FileSystemObject\").FileExists(Left(WScript.ScriptFullName, Len(WScript.ScriptFullName) - 3) & \"cmd\") Then WScript.Quit 0\r\n"
    };
    let argument = if mit_browser { "" } else { " --ohne-browser" };
    let skript = format!(
        "' DepotSchlopf – Start im Infobereich\r\n\
         Option Explicit\r\n\
         {schutz}\
         Dim shell, env, code\r\n\
         Set shell = CreateObject(\"WScript.Shell\")\r\n\
         Set env = shell.Environment(\"Process\")\r\n\
         env(\"DEPOTSCHLOPF_TRAY\") = \"1\"\r\n\
         {AUFRUF}{w}\\{CMD}\"\"{argument}\"\"\", 0, True)\r\n\
         If code <> 0 Then MsgBox \"DepotSchlopf konnte nicht gestartet werden. Siehe daten\\start.log im Projektordner.\", 48, \"DepotSchlopf\"\r\n\
         WScript.Quit code\r\n"
    );
    if u64::try_from(vbs_bytes(&skript).len()).unwrap_or(u64::MAX) > MAX_DATEI {
        return Err("Projektpfad zu lang für den Windows-Starter".into());
    }
    Ok(skript)
}

/// WSH liest Unicode-Skripte als UTF-16LE mit Byte-Reihenfolgezeichen.
pub fn vbs_bytes(skript: &str) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(skript.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Nur absolute lokale Windows-Pfade. WSH und CMD expandieren Prozentzeichen,
/// auch innerhalb von Anführungszeichen. Die Projekt-CMD wechselt mit cd /d dorthin.
pub fn sicherer_pfad(p: &Path) -> Result<&str, String> {
    let w = p.to_str().ok_or("Pfad ist kein gültiger Text")?;
    if !matches!(w.as_bytes(), [laufwerk, b':', b'\\', _, ..] if laufwerk.is_ascii_alphabetic())
        || w.split('\\').skip(1).any(|teil| {
            teil.is_empty()
                || teil.ends_with(['.', ' '])
                || teil
                    .chars()
                    .any(|c| c.is_control() || "\"%!^&|<>:/?*\u{2028}\u{2029}".contains(c))
        })
    {
        return Err("Windows-Projektpfad fehlt oder enthält Sonderzeichen".into());
    }
    Ok(w)
}

/// Zu welchem Projektordner der Autostart gehört.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    Aus,
    An,
    Veraltet { ziel: PathBuf },
    Fremd,
    NichtVerfuegbar,
}

impl Stand {
    /// Status ohne lokalen Pfad für den Analyse-Export.
    pub(crate) fn exporttext(&self) -> &'static str {
        match self {
            Self::Aus => "Aus",
            Self::An => "An",
            Self::Veraltet { .. } => "Veraltet",
            Self::Fremd => "Fremd",
            Self::NichtVerfuegbar => "NichtVerfuegbar",
        }
    }
}

fn cmd_ziel(bytes: &[u8]) -> Option<PathBuf> {
    let mut zeilen = std::str::from_utf8(bytes).ok()?.lines();
    if zeilen.next()? != "@echo off" || !matches!(zeilen.next()?, KOPF | KOPF_ASCII) {
        return None;
    }
    let ziel = zeilen.next()?.strip_prefix(START)?.strip_suffix(ENDE)?;
    if zeilen.next().is_some() {
        return None;
    }
    sicherer_pfad(Path::new(ziel)).ok().map(PathBuf::from)
}

fn vbs_ziel(bytes: &[u8]) -> Option<PathBuf> {
    let (paare, rest) = bytes.strip_prefix(&[0xff, 0xfe])?.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let teile: Vec<_> = paare.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&teile).ok()?;
    let (_, befehl) = text.split_once(AUFRUF)?;
    let (ziel, _) = befehl.split_once("\\DepotSchlopf.cmd\"\"")?;
    let ziel = PathBuf::from(ziel);
    // Ein passender Kommentar oder Aufruf allein genügt niemals als Besitznachweis.
    (inhalt(&ziel).ok()? == text).then_some(ziel)
}

fn datei_lesen(p: &Path) -> Result<Vec<u8>, Stand> {
    match fs::symlink_metadata(p) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(Stand::Aus),
        Err(_) => return Err(Stand::NichtVerfuegbar),
        Ok(m) if !m.is_file() || m.len() > MAX_DATEI => return Err(Stand::Fremd),
        Ok(_) => {}
    }
    let mut bytes = Vec::new();
    fs::File::open(p)
        .and_then(|f| f.take(MAX_DATEI.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|_| Stand::NichtVerfuegbar)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_DATEI {
        return Err(Stand::Fremd);
    }
    Ok(bytes)
}

fn datei_stand(p: &Path, wurzel: &Path, lesen: fn(&[u8]) -> Option<PathBuf>) -> Stand {
    let bytes = match datei_lesen(p) {
        Ok(bytes) => bytes,
        Err(stand) => return stand,
    };
    match lesen(&bytes) {
        Some(ziel) if ziel == wurzel => Stand::An,
        Some(ziel) => Stand::Veraltet { ziel },
        None => Stand::Fremd,
    }
}

#[derive(PartialEq, Eq)]
struct Bestand {
    cmd: Stand,
    vbs: Stand,
}

impl Bestand {
    fn stand(&self) -> Stand {
        match (&self.cmd, &self.vbs) {
            (Stand::Aus, s) | (s, Stand::Aus) => s.clone(),
            (Stand::An, Stand::An) => Stand::An,
            (Stand::NichtVerfuegbar, _) | (_, Stand::NichtVerfuegbar) => Stand::NichtVerfuegbar,
            _ => Stand::Fremd,
        }
    }
}

#[derive(Clone, Copy)]
enum Wunsch {
    Dienststart { tray: bool },
    Einschalten,
    Ausschalten,
}

struct Orte {
    startup: PathBuf,
    profil: PathBuf,
}

impl Orte {
    fn benutzer() -> Result<Self, String> {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("Autostart-Ordner unbekannt (APPDATA fehlt)")?;
        Ok(Self {
            startup: appdata.join("Microsoft/Windows/Start Menu/Programs/Startup"),
            profil: appdata.join("DepotSchlopf"),
        })
    }

    fn bestand(&self, wurzel: &Path) -> Bestand {
        Bestand {
            cmd: datei_stand(&self.startup.join(CMD), wurzel, cmd_ziel),
            vbs: datei_stand(&self.startup.join(VBS), wurzel, vbs_ziel),
        }
    }

    // Der leere Merker bleibt nach dem Ausschalten bestehen, auch wenn der
    // Benutzer die Startup-Datei selbst löscht. Die Sperre gilt nur beim Ändern.
    fn festlegen(&self) -> std::io::Result<(fs::File, bool)> {
        ordner_anlegen(&self.profil)?;
        let p = self.profil.join(MERKER);
        let (datei, erst) = match fs::File::create_new(&p) {
            Ok(f) => (f, true),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let m = fs::symlink_metadata(&p)?;
                if !m.is_file() || m.len() != 0 {
                    return Err(std::io::Error::other("Unbekannter Autostart-Merker"));
                }
                (fs::File::open(p)?, false)
            }
            Err(e) => return Err(e),
        };
        datei.try_lock()?;
        Ok((datei, erst))
    }

    fn aendern(&self, wurzel: &Path, wunsch: Wunsch) -> Result<(), String> {
        let soll = vbs_bytes(&inhalt(wurzel)?);
        if !self.startup.is_dir() {
            return Err("Autostart-Ordner nicht verfügbar".into());
        }
        let vorher = self.bestand(wurzel);
        match (vorher.stand(), wunsch) {
            (Stand::Fremd, _) => return Err("Ein anderer Autostart-Eintrag ist vorhanden".into()),
            (Stand::NichtVerfuegbar, _) => return Err("Autostart-Eintrag nicht lesbar".into()),
            (Stand::Veraltet { .. }, Wunsch::Dienststart { .. }) => {
                return Err("Autostart zeigt auf einen anderen Projektordner".into());
            }
            (Stand::Aus, Wunsch::Dienststart { tray: false }) => return Ok(()),
            _ => {}
        }
        let (_sperre, erst) = self
            .festlegen()
            .map_err(|e| format!("Autostart-Merker: {e}"))?;
        if self.bestand(wurzel) != vorher {
            return Err(GEAENDERT.into());
        }
        let cmd = self.startup.join(CMD);
        let vbs = self.startup.join(VBS);
        if matches!(wunsch, Wunsch::Ausschalten) {
            if vorher.cmd != Stand::Aus {
                fs::remove_file(cmd).map_err(|e| e.to_string())?;
            }
            if vorher.vbs != Stand::Aus {
                if datei_stand(&vbs, wurzel, vbs_ziel) != vorher.vbs {
                    return Err(GEAENDERT.into());
                }
                fs::remove_file(vbs).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        if !erst && vorher.stand() == Stand::Aus && matches!(wunsch, Wunsch::Dienststart { .. }) {
            return Ok(());
        }

        // Erst den vollständig geschriebenen Nachfolger bereitstellen. Die alte
        // CMD bleibt bis zum letzten Schritt lauffähig und hat im Skript Vorrang.
        if vorher.vbs != Stand::An {
            self.schreiben(wurzel, &vorher, &soll)?;
        }
        if vorher.cmd != Stand::Aus {
            let jetzt = self.bestand(wurzel);
            if jetzt.cmd != vorher.cmd || jetzt.vbs != Stand::An {
                return Err(GEAENDERT.into());
            }
            if let Err(e) = fs::remove_file(cmd) {
                if vorher.vbs == Stand::Aus && datei_stand(&vbs, wurzel, vbs_ziel) == Stand::An {
                    fs::remove_file(vbs).map_err(|r| format!("CMD: {e}, VBS: {r}"))?;
                }
                return Err(e.to_string());
            }
        }
        Ok(())
    }

    fn schreiben(&self, wurzel: &Path, vorher: &Bestand, soll: &[u8]) -> Result<(), String> {
        let ziel = self.startup.join(VBS);
        bereitstellen(&self.profil, soll, |neben| {
            if self.bestand(wurzel) != *vorher {
                return Err(GEAENDERT.into());
            }
            if vorher.vbs == Stand::Aus {
                // Kein Überschreiben, auch wenn der Name inzwischen belegt wurde.
                fs::hard_link(neben, &ziel).map_err(|e| e.to_string())
            } else {
                depot_journal::dateiersatz::ersetze(neben, &ziel).map_err(|e| e.to_string())
            }
        })
    }
}

fn ordner_anlegen(p: &Path) -> std::io::Result<()> {
    match fs::create_dir(p) {
        Err(e) if e.kind() == ErrorKind::AlreadyExists && fs::symlink_metadata(p)?.is_dir() => {
            Ok(())
        }
        r => r,
    }
}

fn bereitstellen(
    ordner: &Path,
    soll: &[u8],
    ablegen: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let neben = ordner.join(format!("{}.neu", crate::neues_token()));
    let mut datei = fs::File::create_new(&neben).map_err(|e| e.to_string())?;
    let geschrieben = datei.write_all(soll).and_then(|()| datei.sync_all());
    drop(datei);
    let ergebnis = geschrieben
        .map_err(|e| e.to_string())
        .and_then(|()| ablegen(&neben));
    let _ = fs::remove_file(neben);
    ergebnis
}

/// Manueller Start mit Browser ohne Konsolenfenster über daten/DepotSchlopf.vbs.
/// Ein vorhandener Starter muss bis aufs letzte Byte für diesen Pfad stimmen.
pub fn handstart(wurzel: &Path) -> Result<(), String> {
    handstart_in(&wurzel.join("daten"), wurzel)
}

fn handstart_in(daten: &Path, wurzel: &Path) -> Result<(), String> {
    let soll = vbs_bytes(&startskript(wurzel, true)?);
    ordner_anlegen(daten).map_err(|e| e.to_string())?;
    let ziel = daten.join(VBS);
    match datei_lesen(&ziel) {
        Ok(bytes) if bytes == soll => Ok(()),
        Err(Stand::Aus) => bereitstellen(daten, &soll, |neben| {
            fs::hard_link(neben, &ziel).map_err(|e| e.to_string())
        }),
        _ => Err("Bitte die vorhandene Datei daten/DepotSchlopf.vbs prüfen".into()),
    }
}

/// Stand für den aktuellen Projektordner.
pub fn stand(wurzel: &Path) -> Stand {
    match Orte::benutzer() {
        Ok(o) if o.startup.is_dir() && inhalt(wurzel).is_ok() => o.bestand(wurzel).stand(),
        _ => Stand::NichtVerfuegbar,
    }
}

/// Die eigene CMD migrieren. Ohne bisherigen Eintrag ist nur der erste
/// bewusste Tray-Start Anlass, den Windows-Autostart einzuschalten.
pub fn vorbereiten(wurzel: &Path) -> Result<(), String> {
    let tray = std::env::var_os("DEPOTSCHLOPF_TRAY").as_deref() == Some("1".as_ref());
    Orte::benutzer()?.aendern(wurzel, Wunsch::Dienststart { tray })
}

/// Auf ausdrücklichen Wunsch einrichten oder einen eigenen alten Eintrag umstellen.
pub fn einrichten(wurzel: &Path) -> Result<(), String> {
    Orte::benutzer()?.aendern(wurzel, Wunsch::Einschalten)
}

/// Auf ausdrücklichen Wunsch entfernen und die Entscheidung für spätere Starts bewahren.
pub fn entfernen(wurzel: &Path) -> Result<(), String> {
    Orte::benutzer()?.aendern(wurzel, Wunsch::Ausschalten)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Wunsch::{Ausschalten, Dienststart, Einschalten};

    const ALT: &str = r"C:\Test\Alt";
    const NEU: &str = r"C:\Büro (neu)\Mäuse 🦦";
    type Ergebnis = Result<(), Box<dyn std::error::Error>>;

    fn mit_startup(pruefen: impl FnOnce(&Orte, &Path) -> Ergebnis) -> Ergebnis {
        let basis = std::env::temp_dir().join(format!("depot-autostart-{}", crate::neues_token()));
        let o = Orte {
            startup: basis.join("Startup"),
            profil: basis.join("DepotSchlopf"),
        };
        fs::create_dir(&basis)?;
        fs::create_dir(&o.startup)?;
        let ergebnis = pruefen(&o, Path::new(NEU));
        fs::remove_dir_all(basis)?;
        ergebnis
    }

    fn alte_cmd(ziel: &str) -> String {
        format!("@echo off\r\n{KOPF}\r\n{START}{ziel}{ENDE}\r\n")
    }

    #[test]
    fn handstart_nur_neu_anlegen_oder_exakt_passend_akzeptieren() -> Ergebnis {
        mit_startup(|o, w| {
            let daten = o.startup.join("daten");
            let vbs = daten.join(VBS);
            handstart_in(&daten, w)?;
            handstart_in(&daten, w)?;
            let soll = vbs_bytes(&startskript(w, true)?);
            assert!(soll.starts_with(&[0xff, 0xfe]));
            assert_eq!(fs::read(&vbs)?, soll);
            assert!(handstart_in(&daten, Path::new(ALT)).is_err());
            assert_eq!(fs::read(&vbs)?, soll);
            for fremd in [
                vbs_bytes(&inhalt(w)?),
                vbs_bytes(&format!("{}MsgBox 1\r\n", startskript(w, true)?)),
                b"fremd".to_vec(),
                Vec::new(),
            ] {
                fs::write(&vbs, &fremd)?;
                assert!(handstart_in(&daten, w).is_err());
                assert_eq!(fs::read(&vbs)?, fremd);
            }
            fs::remove_file(&vbs)?;
            fs::create_dir(&vbs)?;
            assert!(handstart_in(&daten, w).is_err());
            assert!(vbs.is_dir());
            assert_eq!(fs::read_dir(daten)?.count(), 1);
            assert!(!o.profil.exists());
            Ok(())
        })
    }

    #[test]
    fn erststart_nur_im_tray_und_ausschalten_bleibt_erhalten() -> Ergebnis {
        mit_startup(|o, w| {
            let vbs = o.startup.join(VBS);
            o.aendern(w, Dienststart { tray: false })?;
            assert_eq!(o.bestand(w).stand(), Stand::Aus);
            assert!(!o.profil.exists());

            o.aendern(w, Dienststart { tray: true })?;
            assert_eq!(o.bestand(w).stand(), Stand::An);
            assert!(o.profil.join(MERKER).is_file());
            assert!(!o.startup.join(CMD).exists());
            assert_eq!(fs::read(&vbs)?, vbs_bytes(&inhalt(w)?));
            assert_eq!(vbs_ziel(&fs::read(&vbs)?).as_deref(), Some(w));

            o.aendern(w, Ausschalten)?;
            for tray in [true, false, true] {
                o.aendern(w, Dienststart { tray })?;
                assert_eq!(o.bestand(w).stand(), Stand::Aus);
            }
            o.aendern(w, Einschalten)?;
            assert_eq!(o.bestand(w).stand(), Stand::An);
            fs::remove_file(vbs)?;
            o.aendern(w, Dienststart { tray: true })?;
            assert_eq!(o.bestand(w).stand(), Stand::Aus);
            Ok(())
        })
    }

    #[test]
    fn beiderlei_eigene_cmd_migrieren_auch_ohne_tray_und_nach_abbruch() -> Ergebnis {
        mit_startup(|o, w| {
            let cmd = o.startup.join(CMD);
            let vbs = o.startup.join(VBS);
            for kopf in [KOPF, KOPF_ASCII] {
                fs::write(&cmd, alte_cmd(NEU).replace(KOPF, kopf))?;
                assert_eq!(o.bestand(w).stand(), Stand::An);
                o.aendern(w, Dienststart { tray: false })?;
                assert!(!cmd.exists());
                assert_eq!(fs::read(&vbs)?, vbs_bytes(&inhalt(w)?));
                // Ein Abbruch nach dem Bereitstellen der VBS lässt beide Dateien liegen.
                fs::write(&cmd, alte_cmd(NEU))?;
                o.aendern(w, Dienststart { tray: true })?;
                assert!(!cmd.exists());
                assert_eq!(o.bestand(w).stand(), Stand::An);
                o.aendern(w, Ausschalten)?;
            }
            Ok(())
        })
    }

    #[test]
    fn veralteter_eigener_eintrag_nur_ausdruecklich_umstellen_oder_entfernen() -> Ergebnis {
        mit_startup(|o, w| {
            let alt = Path::new(ALT);
            for (name, bytes) in [
                (CMD, alte_cmd(ALT).into_bytes()),
                (VBS, vbs_bytes(&inhalt(alt)?)),
            ] {
                let p = o.startup.join(name);
                fs::write(&p, &bytes)?;
                assert_eq!(
                    o.bestand(w).stand(),
                    Stand::Veraltet {
                        ziel: alt.to_owned()
                    }
                );
                for tray in [false, true] {
                    assert!(o.aendern(w, Dienststart { tray }).is_err());
                    assert_eq!(fs::read(&p)?, bytes);
                }
                o.aendern(w, Einschalten)?;
                assert_eq!(o.bestand(w).stand(), Stand::An);
                assert!(!o.startup.join(CMD).exists());
                o.aendern(alt, Ausschalten)?;
                assert_eq!(o.bestand(w).stand(), Stand::Aus);
                fs::write(&p, &bytes)?;
                o.aendern(w, Ausschalten)?;
                assert_eq!(o.bestand(w).stand(), Stand::Aus);
            }
            Ok(())
        })
    }

    #[test]
    fn fremde_dateien_und_widerspruechliche_ziele_bewahren() -> Ergebnis {
        mit_startup(|o, w| {
            let cmd = o.startup.join(CMD);
            let vbs = o.startup.join(VBS);
            let alt = alte_cmd(ALT);
            let neu = inhalt(w)?;
            let desktop = startskript(w, true)?;
            assert!(!desktop.contains("--ohne-browser"));
            assert!(!desktop.contains("FileExists"));
            assert_ne!(desktop, neu);
            let mut defekt = vbs_bytes(&neu);
            defekt.pop();
            for (name, bytes) in [
                (CMD, format!("{alt}echo fremd\r\n").into_bytes()),
                (CMD, alt.replace(CMD, "Anderes.cmd").into_bytes()),
                (CMD, alt.replace("--ohne-browser", "--anderes").into_bytes()),
                (CMD, alte_cmd(r"C:\%ALT%").into_bytes()),
                (CMD, alte_cmd(r"C:\A&B").into_bytes()),
                (CMD, alte_cmd("Alt").into_bytes()),
                (VBS, vbs_bytes(&format!("{neu}MsgBox 1\r\n"))),
                (VBS, vbs_bytes(&desktop)),
                (VBS, vbs_bytes(&neu.replace(NEU, r"C:\A&B"))),
                (VBS, neu.as_bytes().to_vec()),
                (VBS, vec![0; 4097]),
                (VBS, defekt),
                (VBS, vbs_bytes(&inhalt(Path::new(ALT))?)),
            ] {
                fs::write(&cmd, alte_cmd(NEU))?;
                fs::write(&vbs, vbs_bytes(&neu))?;
                fs::write(o.startup.join(name), bytes)?;
                let vorher = (fs::read(&cmd)?, fs::read(&vbs)?);
                assert_eq!(o.bestand(w).stand(), Stand::Fremd);
                for aktion in [Dienststart { tray: true }, Einschalten, Ausschalten] {
                    assert!(o.aendern(w, aktion).is_err());
                    assert_eq!((fs::read(&cmd)?, fs::read(&vbs)?), vorher);
                }
                assert!(!o.profil.exists());
            }
            Ok(())
        })
    }

    #[test]
    fn gesperrter_oder_fremder_merker_bewahrt_den_bisherigen_start() -> Ergebnis {
        mit_startup(|o, w| {
            let cmd = o.startup.join(CMD);
            fs::write(&cmd, alte_cmd(NEU))?;
            let (sperre, _) = o.festlegen()?;
            assert!(o.aendern(w, Dienststart { tray: true }).is_err());
            drop(sperre);
            fs::write(o.profil.join(MERKER), "fremd")?;
            for aktion in [Dienststart { tray: true }, Einschalten, Ausschalten] {
                assert!(o.aendern(w, aktion).is_err());
                assert_eq!(fs::read_to_string(&cmd)?, alte_cmd(NEU));
                assert!(!o.startup.join(VBS).exists());
                assert_eq!(fs::read_to_string(o.profil.join(MERKER))?, "fremd");
            }
            Ok(())
        })
    }

    #[test]
    fn erneute_pruefung_vor_dem_ersetzen() -> Ergebnis {
        mit_startup(|o, w| {
            let vbs = o.startup.join(VBS);
            fs::create_dir(&o.profil)?;
            fs::write(&vbs, vbs_bytes(&inhalt(Path::new(ALT))?))?;
            let vorher = o.bestand(w);
            fs::write(&vbs, "fremd")?;
            assert!(o.schreiben(w, &vorher, &vbs_bytes(&inhalt(w)?)).is_err());
            assert_eq!(fs::read_to_string(vbs)?, "fremd");
            assert!(fs::read_dir(&o.profil)?.next().is_none());
            Ok(())
        })
    }

    #[cfg(unix)]
    #[test]
    fn verknuepfung_auf_eigenes_skript_ist_fremd() -> Ergebnis {
        mit_startup(|o, w| {
            let p = o.startup.join("anders.vbs");
            fs::write(&p, vbs_bytes(&inhalt(w)?))?;
            std::os::unix::fs::symlink(&p, o.startup.join(VBS))?;
            assert_eq!(o.bestand(w).stand(), Stand::Fremd);
            assert!(o.aendern(w, Ausschalten).is_err());
            assert!(o.startup.join(VBS).is_symlink());
            Ok(())
        })
    }

    #[cfg(windows)]
    #[test]
    fn gesperrte_cmd_bleibt_allein_lauffaehig() -> Ergebnis {
        use std::os::windows::fs::OpenOptionsExt as _;
        mit_startup(|o, w| {
            let cmd = o.startup.join(CMD);
            fs::write(&cmd, alte_cmd(NEU))?;
            let _sperre = fs::File::options().read(true).share_mode(3).open(&cmd)?;
            assert!(o.aendern(w, Dienststart { tray: false }).is_err());
            assert_eq!(fs::read_to_string(cmd)?, alte_cmd(NEU));
            assert!(!o.startup.join(VBS).exists());
            Ok(())
        })
    }

    #[cfg(windows)]
    #[test]
    fn wsh_startet_nur_die_probe_und_uebergibt_tray_und_argument() -> Ergebnis {
        mit_startup(|o, _| {
            let w = o.startup.join("Büro (Test)");
            fs::create_dir(&w)?;
            fs::write(
                w.join(CMD),
                "@echo off\r\n>\"%~dp0probe.txt\" echo %DEPOTSCHLOPF_TRAY%-%~1\r\nexit /b 0\r\n",
            )?;
            let vbs = o.startup.join(VBS);
            let probe = w.join("probe.txt");
            let cscript = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot fehlt")?)
                .join("System32/cscript.exe");
            for (mit_browser, mit_cmd) in [(false, true), (false, false), (true, false)] {
                if mit_cmd {
                    fs::write(o.startup.join(CMD), "@exit /b 1\r\n")?;
                }
                fs::write(&vbs, vbs_bytes(&startskript(&w, mit_browser)?))?;
                let ausgabe = std::process::Command::new(&cscript)
                    .args(["//nologo", "//B", "//T:15"])
                    .arg(&vbs)
                    .env_remove("DEPOTSCHLOPF_TRAY")
                    .current_dir(&o.startup)
                    .output()?;
                assert!(ausgabe.status.success(), "{ausgabe:?}");
                if mit_cmd {
                    assert!(!probe.exists());
                    fs::remove_file(o.startup.join(CMD))?;
                    continue;
                }
                let soll = if mit_browser {
                    "1-"
                } else {
                    "1---ohne-browser"
                };
                assert_eq!(fs::read_to_string(&probe)?.trim(), soll);
                fs::remove_file(&probe)?;
            }
            Ok(())
        })
    }
}
