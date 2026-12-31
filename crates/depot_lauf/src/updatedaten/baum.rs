//! Nur die externe Sicherung darf die zusätzlichen Laufzeitordner betreten.
mod papier;
use super::{Datenstand, journal_sperren_fuer, privat_anlegen, verzeichnis};
use sha2::{Digest, Sha256};
use std::fs::{self, File, Metadata};
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

const ZUSAETZE: [&str; 4] = ["ibkr-papier", "gespraeche", "lokale-ki", "roh/ki"];
pub(crate) const TEIL: &str = "TEILSICHERUNG.txt";
pub(crate) const AENDERUNG: &str = "Daten während der Sicherung verändert. Sicherung abgebrochen. Nach Ende des Schreibvorgangs erneut sichern.";
const DATEI: u64 = 128 * 1024 * 1024;
const GESAMT: u64 = 512 * 1024 * 1024;
pub(crate) const E3: &str = "echt/wiederanlauf-e3.halt";
pub(crate) const SPERRE: &str = "echt/ruecksicherung.halt";
pub(crate) const HINWEIS: &[u8] =
    "Rücksicherung-v1: Vollabgleich und erneute Freigabe erforderlich.\n".as_bytes();
pub(crate) const E3_TEXT: &[u8] = b"E3-Freigabe erforderlich\n";

const MAX_EINTRAEGE: usize = 50_000;
pub(crate) const PRUEFSUMME: &str = "sicherung.sha256";

pub(crate) fn link(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // Auch Junctions und sonstige Umleitungen abweisen.
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if m.is_file() && m.nlink() != 1 {
            return true;
        }
    }
    m.is_symlink()
}

fn bereich(name: &str) -> bool {
    name == "echt"
        || name
            .strip_prefix("ibkr-papier/")
            .is_some_and(|konto| !konto.contains('/') && !konto.ends_with("-altjournal"))
}

pub(crate) fn bereiche_pruefen(kopie: &Path, stand: &Datenstand) -> Result<(), String> {
    papier::pruefe(kopie, stand)?;
    for name in stand.keys() {
        let Some((ordner, datei)) = name.rsplit_once('/') else {
            continue;
        };
        if !bereich(ordner) || !matches!(datei, "journal.txt" | "journal.vermerk") {
            continue;
        }
        if !stand.contains_key(&format!("{ordner}/journal.txt"))
            || !stand.contains_key(&format!("{ordner}/journal.vermerk"))
        {
            return Err("Bereichsjournal oder Vermerk fehlt".into());
        }
        if datei == "journal.txt" {
            depot_journal::Journal::pruefe_lesend(&kopie.join(name), |_| ())
                .map_err(|e| format!("Bereichsjournal in Kopie ungültig: {e:?}"))?;
        }
    }
    Ok(())
}

fn teil(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return Err("Ungültiger Teilpfad in Sicherung".into());
    }
    Ok(())
}

pub(super) fn zielpfad(ziel: &Path, name: &str) -> Result<PathBuf, String> {
    let mut pfad = ziel.to_owned();
    let mut teile = name.split('/').peekable();
    while let Some(t) = teile.next() {
        teil(t)?;
        pfad.push(t);
        if teile.peek().is_some() && !verzeichnis(&pfad)? {
            privat_anlegen(&pfad).map_err(|e| format!("Sicherungsunterordner: {e}"))?;
        }
    }
    Ok(pfad)
}

fn datei(pfad: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(pfad).map_err(|e| e.to_string())?;
    if !meta.is_file() || link(&meta) {
        return Err("Keine reguläre Sicherungsdatei".into());
    }
    if meta.len() > limit {
        return Err("Größengrenze der Sicherung überschritten".into());
    }
    lesen(pfad, &meta).map_err(Fehler::text)
}

// Zwischen Auflisten, Öffnen und Nachkontrolle kann der Schreiber eine Datei ersetzen.
fn lesefehler(e: &std::io::Error) -> Fehler {
    if e.kind() == ErrorKind::NotFound {
        return Fehler::Geaendert;
    }
    #[cfg(windows)]
    if matches!(e.raw_os_error(), Some(32 | 33)) {
        // ERROR_SHARING_VIOLATION bzw. ERROR_LOCK_VIOLATION
        return Fehler::Belegt;
    }
    Fehler::Abbruch(e.to_string())
}

fn unveraendert(pfad: &Path, vorher: &Metadata) -> Result<(), Fehler> {
    let nachher = fs::symlink_metadata(pfad).map_err(|e| lesefehler(&e))?;
    if link(&nachher) {
        return Err(Fehler::Abbruch("Verknüpfung in Sicherungsdaten".into()));
    }
    if vorher.file_type() != nachher.file_type()
        || vorher.len() != nachher.len()
        || vorher.modified().ok() != nachher.modified().ok()
    {
        return Err(Fehler::Geaendert);
    }
    Ok(())
}

#[cfg(test)]
std::thread_local! {
    // Reproduzierbare Änderung zwischen den beiden Metadatenabfragen ohne Zeitrennen.
    pub(crate) static VOR_LESEN: std::cell::Cell<fn(&Path)> = const { std::cell::Cell::new(|_| {}) };
}

fn lesen(pfad: &Path, meta: &Metadata) -> Result<Vec<u8>, Fehler> {
    #[cfg(test)]
    VOR_LESEN.with(|aktion| aktion.get()(pfad));
    let f = File::open(pfad).map_err(|e| lesefehler(&e))?;
    let mut bytes = Vec::new();
    f.take(meta.len().saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|e| lesefehler(&e))?;
    if bytes.len() as u64 != meta.len() {
        return Err(Fehler::Geaendert);
    }
    unveraendert(pfad, meta)?;
    Ok(bytes)
}

pub(super) enum Fehler {
    Grenze(&'static str),
    Geaendert,
    Belegt,
    Papier(&'static str),
    Abbruch(String),
}

impl From<String> for Fehler {
    fn from(text: String) -> Self {
        Self::Abbruch(text)
    }
}

impl Fehler {
    pub fn text(self) -> String {
        match self {
            Self::Grenze(grund) => grund.to_string(),
            Self::Geaendert => AENDERUNG.into(),
            Self::Papier(grund) => grund.into(),
            Self::Belegt => "Sicherungsdaten gesperrt. Erneut sichern.".into(),
            Self::Abbruch(text) => text,
        }
    }
}

#[derive(Default)]
pub(super) struct Auswahl {
    pub stand: Datenstand,
    bytes: u64,
    eintraege: usize,
}

impl Auswahl {
    pub fn aufnehmen(&mut self, pfad: &Path, name: String, tiefe: usize) -> Result<(), String> {
        self.sammeln(pfad, name, tiefe).map_err(Fehler::text)
    }

    fn sammeln(&mut self, pfad: &Path, name: String, tiefe: usize) -> Result<(), Fehler> {
        self.eintraege = self.eintraege.saturating_add(1);
        if tiefe > 16 || self.eintraege > MAX_EINTRAEGE {
            return Err(Fehler::Grenze(
                "Zu viele oder zu tief verschachtelte Sicherungseinträge",
            ));
        }
        let m = fs::symlink_metadata(pfad).map_err(|e| lesefehler(&e))?;
        if link(&m) {
            return Err(Fehler::Abbruch("Verknüpfung in Sicherungsdaten".into()));
        }
        if m.is_dir() {
            if tiefe == 0 {
                return Err(Fehler::Abbruch("Verzeichnis statt Sicherungsdatei".into()));
            }
            // Erst sperren, dann Journal und Vermerk gemeinsam einlesen. Nicht auf den Broker warten.
            let _journal = if bereich(&name) {
                journal_sperren_fuer(pfad, "Sicherung", || false)?
            } else {
                None
            };
            let vorher = self.stand.len();
            for e in fs::read_dir(pfad).map_err(|e| lesefehler(&e))? {
                let e = e.map_err(|e| lesefehler(&e))?;
                let t = e
                    .file_name()
                    .into_string()
                    .map_err(|_| "Dateiname nicht darstellbar".to_owned())?;
                teil(&t)?;
                self.sammeln(&e.path(), format!("{name}/{t}"), tiefe.saturating_add(1))?;
            }
            unveraendert(pfad, &m)?;
            // Leere Beobachtungsordner sind fachlich von fehlenden Ordnern verschieden.
            if self.stand.len() == vorher
                && (name == "papier/bewaehrung" || name.starts_with("papier/bewaehrung/"))
            {
                self.stand.insert(format!("{name}/"), Vec::new());
            }
        } else {
            if !m.is_file() {
                return Err(Fehler::Abbruch("Keine reguläre Sicherungsdatei".into()));
            }
            if m.len() > DATEI {
                return Err(Fehler::Grenze("Größengrenze 128 MiB je Datei"));
            }
            if m.len() > GESAMT.saturating_sub(self.bytes) {
                return Err(Fehler::Grenze("Größengrenze 512 MiB insgesamt"));
            }
            let bytes = lesen(pfad, &m)?;
            papier::format_pruefen(&name, &bytes)?;
            self.bytes = self.bytes.saturating_add(bytes.len() as u64);
            self.stand.insert(name, bytes);
        }
        Ok(())
    }

    pub fn ergaenze(
        &mut self,
        daten: &Path,
        mut ausnahmen: Option<&mut Vec<String>>,
    ) -> Result<(), String> {
        let echt = daten.join("echt");
        if verzeichnis(&echt)? {
            self.aufnehmen(&echt, "echt".into(), 1)?;
            if ausnahmen.is_some() && self.stand.contains_key("echt/journal.txt") {
                // Schutzdateien und maximal zwei neue Ordner vor den Zusätzen einplanen.
                for (name, inhalt) in [(E3, E3_TEXT), (SPERRE, HINWEIS)] {
                    if !self.stand.contains_key(name) {
                        self.bytes = self.bytes.saturating_add(inhalt.len() as u64);
                        self.eintraege = self.eintraege.saturating_add(1);
                    }
                }
                self.eintraege = self.eintraege.saturating_add(2);
                if self.bytes > GESAMT || self.eintraege > MAX_EINTRAEGE {
                    return Err("Kein Platz für die Rücksicherungssperre".into());
                }
            }
        }
        self.papier(daten, ausnahmen.as_deref_mut())?;
        for name in ZUSAETZE {
            if name == "roh/ki" && !verzeichnis(&daten.join("roh"))? {
                continue;
            }
            let pfad = daten.join(name);
            if !verzeichnis(&pfad)? {
                continue;
            }
            match (self.zusatz(&pfad, name), ausnahmen.as_mut()) {
                (Ok(()), _) => (),
                (Err(Fehler::Grenze(grund)), Some(liste)) => {
                    liste.push(format!("{name}/ ({grund})"));
                }
                // Nur beim Erstellen, nie bei der Probe. Bereichsjournale bleiben streng.
                (Err(Fehler::Geaendert), Some(liste))
                    if matches!(name, "gespraeche" | "lokale-ki") =>
                {
                    liste.push(format!("{name}/ (während der Sicherung verändert)"));
                }
                #[cfg(windows)]
                (Err(Fehler::Belegt), Some(liste))
                    if matches!(name, "gespraeche" | "lokale-ki") =>
                {
                    liste.push(format!("{name}/ (während der Sicherung gesperrt)"));
                }
                (Err(fehler), _) => return Err(fehler.text()),
            }
        }
        Ok(())
    }

    // Pro Ordner erst bei Erfolg übernehmen. Der nächste darf den Rest vollständig nutzen.
    fn zusatz(&mut self, pfad: &Path, name: &str) -> Result<(), Fehler> {
        let mut neu = Self {
            bytes: self.bytes,
            eintraege: self.eintraege,
            ..Self::default()
        };
        neu.sammeln(pfad, name.into(), name.split('/').count())?;
        self.stand.append(&mut neu.stand);
        self.bytes = neu.bytes;
        self.eintraege = neu.eintraege;
        Ok(())
    }
}

// Längen vor den Feldern machen Pfade und Inhalte eindeutig. BTreeMap ordnet stabil.
pub(crate) fn abdruck(stand: &Datenstand) -> Vec<u8> {
    let mut hash = Sha256::new();
    for (name, bytes) in stand {
        for feld in [name.as_bytes(), bytes] {
            hash.update((feld.len() as u64).to_le_bytes());
            hash.update(feld);
        }
    }
    format!("{:x}\n", hash.finalize()).into_bytes()
}

pub(crate) fn teilhinweis(quelle: &Path, stand: &mut Datenstand) -> Result<Option<String>, String> {
    let pfad = quelle.join(TEIL);
    let im_teilordner = quelle
        .parent()
        .and_then(Path::file_name)
        .is_some_and(|n| n == "DepotSchlopf-Teil");
    match fs::symlink_metadata(&pfad) {
        Err(e) if e.kind() == ErrorKind::NotFound && !im_teilordner => Ok(None),
        Ok(_) => {
            let bytes = datei(&pfad, 2048)?;
            let hinweis = std::str::from_utf8(&bytes)
                .map_err(|_| "Ungültiger Teilhinweis")?
                .to_owned();
            stand.insert(TEIL.into(), bytes);
            Ok(Some(hinweis))
        }
        _ => Err("Teilsicherung ohne lesbaren Auslassungsbeleg".into()),
    }
}

pub(crate) fn pruefen(quelle: &Path, stand: &Datenstand) -> Result<(), String> {
    let pfad = quelle.join(PRUEFSUMME);
    match fs::symlink_metadata(&pfad) {
        Err(e)
            if e.kind() == ErrorKind::NotFound
                && !stand.contains_key(TEIL)
                && !stand.keys().any(|k| k.contains('/')) =>
        {
            println!(
                "[Sicherungsprobe] Flacher Altbestand ohne Gesamtprüfsumme. Vollständigkeit nicht belegt."
            );
            Ok(())
        }
        Ok(_) if datei(&pfad, 65)? == abdruck(stand) => Ok(()),
        _ => Err(
            "Sicherung unvollständig oder verändert. Gesamtprüfsumme fehlt oder stimmt nicht."
                .into(),
        ),
    }
}

// Nur externe Sicherungen. Die interne Updateprobe hat eine eigene Auswahl.
pub(super) fn schutzdatei(name: &str) -> bool {
    matches!(
        name.strip_suffix(".tmp").unwrap_or(name),
        "not-halt"
            | "not-halt-kontoverwechslung"
            | "bereich.halt"
            | "halt-generation.txt"
            | "haltprobe-papier.txt"
            | "haltprobe-echt.txt"
            | "abgleich-nach-halt.txt"
    )
}

pub(crate) fn schutzabdruck(stand: &Datenstand) -> Vec<u8> {
    let mut hash = Sha256::new();
    for (name, bytes) in stand {
        if name.starts_with("echt/") || schutzdatei(&name.to_ascii_lowercase()) {
            for feld in [name.as_bytes(), bytes] {
                hash.update((feld.len() as u64).to_le_bytes());
                hash.update(feld);
            }
        }
    }
    hash.finalize().to_vec()
}

// Nach dem Schreiben der Zielkopie erneut prüfen, ohne die Haltverwaltung zu blockieren.
pub(crate) fn schutzstand(daten: &Path) -> Result<Vec<u8>, String> {
    let mut wahl = Auswahl::default();
    let echt = daten.join("echt");
    if verzeichnis(&echt)? {
        wahl.aufnehmen(&echt, "echt".into(), 1)?;
    }
    for e in fs::read_dir(daten).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        if let Ok(name) = e.file_name().into_string()
            && schutzdatei(&name.to_ascii_lowercase())
        {
            wahl.aufnehmen(&e.path(), name, 0)?;
        }
    }
    Ok(schutzabdruck(&wahl.stand))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pfadteile_bleiben_im_ziel() {
        for t in ["", ".", "..", "C:", "datei:strom", "a/b", "a\\b", "datei."] {
            assert!(teil(t).is_err());
        }
    }

    #[test]
    fn tiefe_und_gesamtgrenze_gelten_auch_fuer_kleine_dateien() {
        let mut auswahl = Auswahl {
            bytes: GESAMT,
            ..Auswahl::default()
        };
        let pfad = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(
            auswahl
                .aufnehmen(&pfad, "a".into(), 1)
                .is_err_and(|e| e.contains("Größengrenze"))
        );
        assert!(
            auswahl
                .aufnehmen(&pfad, "a".into(), 17)
                .is_err_and(|e| e.contains("tief"))
        );
        assert!(auswahl.stand.is_empty());
    }

    #[test]
    fn zusatz_passt_exakt_oder_entfaellt_ganz() -> std::io::Result<()> {
        let basis = std::env::temp_dir().join(format!("zusatz-{}", std::process::id()));
        fs::create_dir(&basis)?;
        let a = basis.join("gespraeche");
        fs::create_dir(&a)?;
        fs::write(a.join("eins"), b"1")?;
        fs::write(a.join("zwei"), b"2")?;
        for (bytes, eintraege, passt) in [
            (GESAMT - 2, MAX_EINTRAEGE - 3, true),
            (GESAMT - 1, 0, false),
            (0, MAX_EINTRAEGE - 2, false),
        ] {
            let mut wahl = Auswahl {
                bytes,
                eintraege,
                ..Auswahl::default()
            };
            let mut fehlt = Vec::new();
            wahl.ergaenze(&basis, Some(&mut fehlt))
                .map_err(std::io::Error::other)?;
            assert_eq!(fehlt.is_empty(), passt);
            assert_eq!(wahl.stand.len(), if passt { 2 } else { 0 });
            assert_eq!(wahl.bytes, if passt { GESAMT } else { bytes });
            assert_eq!(
                wahl.eintraege,
                if passt { MAX_EINTRAEGE } else { eintraege }
            );
        }
        let datei = a.join("eins");
        let vorher = fs::metadata(&datei)?;
        fs::write(&datei, b"12")?;
        assert!(matches!(lesen(&datei, &vorher), Err(Fehler::Geaendert)));
        fs::remove_dir_all(basis)
    }
}
