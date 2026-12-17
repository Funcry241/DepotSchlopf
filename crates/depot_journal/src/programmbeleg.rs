//! Das vom Dienst gesicherte Manifest und der Identitätsnachweis für den Papierversand.

pub mod geldstand;

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use crate::datei::{datei_da, kein_link_im_pfad};

/// Das einzige Programm mit Sendeberechtigung für die Papierprobe.
pub const AUFTRAGSPROGRAMM: &str = "depot_auftrag";

/// Die Programme eines neu gesicherten Stands.
pub const PROGRAMME: [&str; 5] = [
    "depot_waechter",
    "depot_dienst",
    "depot_sammler",
    "depot_berater",
    AUFTRAGSPROGRAMM,
];

const KOPF_ALT: &str = "programm-v1";
const KOPF: &str = "programm-v2";

/// Der Dateiname eines Programms auf diesem System (`.exe` unter Windows).
pub fn datei(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub fn ist_baum(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Ein gesicherter Stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stand {
    pub baum: String,
    pub ordner: PathBuf,
    /// Je Programm sein Abdruck.
    pub abdruecke: Vec<(String, String)>,
}

impl Stand {
    pub fn programm(&self, name: &str) -> PathBuf {
        self.ordner.join(datei(name))
    }

    pub fn kurz(&self) -> &str {
        self.baum.get(..10).unwrap_or(&self.baum)
    }

    pub fn abdruck(&self, name: &str) -> Option<&str> {
        self.abdruecke
            .iter()
            .find_map(|(programm, abdruck)| (programm == name).then_some(abdruck.as_str()))
    }

    pub fn als_text(&self) -> String {
        let kopf = if self.abdruck(AUFTRAGSPROGRAMM).is_some() {
            KOPF
        } else {
            KOPF_ALT
        };
        let mut t = format!("{kopf}\nbaum={}\n", self.baum);
        for (n, a) in &self.abdruecke {
            let _ = writeln!(t, "{n}={a}");
        }
        t
    }
}

/// Liest `stand.txt` streng. Alte Stände haben keine Auftragsstelle und bleiben für
/// Wiederanlauf und Datenleser gültig.
///
/// # Errors
/// Jede andere Form.
pub fn lies(text: &str, ordner: PathBuf) -> Result<Stand, String> {
    let mut z = text.lines();
    let anzahl = match z.next() {
        Some(KOPF) => PROGRAMME.len(),
        Some(KOPF_ALT) => PROGRAMME.len().saturating_sub(1),
        _ => return Err("stand.txt: Kopf fehlt".into()),
    };
    let baum = z
        .next()
        .and_then(|l| l.strip_prefix("baum="))
        .filter(|b| ist_baum(b))
        .ok_or("stand.txt: Baum fehlt")?
        .to_string();
    let mut abdruecke = Vec::new();
    for &name in PROGRAMME.iter().take(anzahl) {
        let a = z
            .next()
            .and_then(|l| l.strip_prefix(name))
            .and_then(|l| l.strip_prefix('='))
            .filter(|a| a.len() == 64 && a.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(|| format!("stand.txt: Abdruck von {name} fehlt"))?;
        abdruecke.push((name.to_string(), a.to_string()));
    }
    let s = Stand {
        baum,
        ordner,
        abdruecke,
    };
    if z.next().is_some() || s.als_text() != text {
        return Err("stand.txt: nicht in eigener Form".into());
    }
    Ok(s)
}

fn lese_beleg(pfad: &Path) -> Result<String, &'static str> {
    if !kein_link_im_pfad(pfad)
        .and_then(|()| datei_da(pfad))
        .map_err(|_| "Unsicherer Pfad zum Programmbeleg")?
    {
        return Err("Programmbeleg fehlt");
    }
    fs::read_to_string(pfad).map_err(|_| "Programmbeleg nicht lesbar")
}

pub(crate) fn aktiver_stand(daten: &Path) -> Result<Stand, &'static str> {
    let verzeichnis = daten.join("programm");
    let auswahl = lese_beleg(&verzeichnis.join("aktuell.txt"))?;
    let name = auswahl.strip_suffix('\n').ok_or("Ungültiger Standzeiger")?;
    if name.len() != 16 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("Ungültiger Standzeiger");
    }
    let ordner = verzeichnis.join(name);
    let text = lese_beleg(&ordner.join("stand.txt"))?;
    let stand = lies(&text, ordner).map_err(|_| "Ungültiger Programmbeleg")?;
    if !stand.baum.starts_with(name) {
        return Err("Standzeiger und Programmbeleg widersprechen sich");
    }
    Ok(stand)
}

fn gepruefter_versandstand(daten: &Path) -> Result<Stand, &'static str> {
    let update = daten.join("update_offen.txt");
    if datei_da(&update).map_err(|_| "Der Zustand des Updates ist nicht belegbar.")? {
        return Err("Ein Update läuft zur Probe.");
    }
    let stand = aktiver_stand(daten)?;
    if !lese_beleg(&daten.join("geprueft.txt"))?
        .lines()
        .any(|zeile| zeile.strip_prefix("geprueft-v1;") == Some(stand.baum.as_str()))
    {
        return Err("Der aktive Stand ist nicht geprüft.");
    }
    Ok(stand)
}

/// Ermittelt den geprüften Programmweg für eine manuelle Papierprobe.
/// Die Auftragsstelle prüft beim Senden zusätzlich ihre laufende Programmdatei.
pub fn aktives_auftragsprogramm(daten: &Path) -> Result<PathBuf, &'static str> {
    let stand = gepruefter_versandstand(daten)?;
    let pfad = stand.programm(AUFTRAGSPROGRAMM);
    let soll = stand
        .abdruck(AUFTRAGSPROGRAMM)
        .ok_or("Im aktiven Stand fehlt die Auftragsstelle.")?;
    if !kein_link_im_pfad(&pfad)
        .and_then(|()| datei_da(&pfad))
        .map_err(|_| "Unsicherer Pfad zur Auftragsstelle.")?
    {
        return Err("Das Programm der Auftragsstelle fehlt.");
    }
    let bytes = fs::read(&pfad).map_err(|_| "Auftragsstelle nicht lesbar.")?;
    if depot_kern::abdruck::sha256_hex(&bytes) != soll {
        return Err("Die Auftragsstelle entspricht nicht dem gesicherten Stand.");
    }
    Ok(pfad)
}

fn eigener_abdruck() -> Result<String, &'static str> {
    // Unter Linux verweist /proc/self/exe auch nach einem Austausch auf die gestartete Datei.
    #[cfg(target_os = "linux")]
    let exe = Path::new("/proc/self/exe");
    #[cfg(not(target_os = "linux"))]
    let exe = std::env::current_exe().map_err(|_| "Laufendes Programm nicht bestimmbar")?;
    let bytes = fs::read(exe).map_err(|_| "Laufendes Programm nicht lesbar")?;
    Ok(depot_kern::abdruck::sha256_hex(&bytes))
}

/// Welcher gesicherte Baum enthält genau die laufende Auftragsstelle?
pub(crate) fn laufender_auftragsbaum(daten: &Path) -> Result<String, &'static str> {
    // Der Prozess bleibt derselbe. Standzeiger und Manifest werden bei jeder Prüfung neu gelesen.
    static EIGENER_ABDRUCK: std::sync::OnceLock<Result<String, &'static str>> =
        std::sync::OnceLock::new();
    let ist = EIGENER_ABDRUCK
        .get_or_init(eigener_abdruck)
        .as_ref()
        .map_err(|e| *e)?;
    let stand = gepruefter_versandstand(daten)?;
    if stand.abdruck(AUFTRAGSPROGRAMM) != Some(ist.as_str()) {
        return Err("Laufendes Programm entspricht nicht der gesicherten Auftragsstelle");
    }
    Ok(stand.baum)
}
