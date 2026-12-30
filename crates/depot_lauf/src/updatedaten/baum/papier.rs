//! Nur vorhandene Lernbelege übernehmen. Keine Auswertung und kein Tagesnachtrag.
use super::{Auswahl, Datenstand, Fehler, lesefehler, link, verzeichnis};
use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::path::Path;

const V3: &str = "papier/vergleich-v3.tsv";
const FOLGE: &str = "papier/bewaehrung";
const CISS: &str = "papier/ezb-ciss.txt";
const VERMERK: &str = "papier/ezb-ciss.vermerk";

fn vorhanden(pfad: &Path) -> Result<bool, Fehler> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() && !link(&m) => Ok(true),
        Ok(_) => Err(Fehler::Abbruch("Keine reguläre Papierdatei".into())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(lesefehler(&e)),
    }
}

// V3 wird unter exklusiver Sperre ergänzt. Beim CISS-Journal gilt die Sperre auch für den Vermerk.
fn sperre(pfad: &Path) -> Result<File, Fehler> {
    let datei = File::open(pfad).map_err(|e| lesefehler(&e))?;
    datei.try_lock_shared().map_err(|e| match e {
        TryLockError::WouldBlock => Fehler::Belegt,
        TryLockError::Error(e) => lesefehler(&e),
    })?;
    Ok(datei)
}

impl Auswahl {
    fn papiergruppe(&mut self, daten: &Path, name: &str) -> Result<(), Fehler> {
        let pfad = daten.join(name);
        if name == FOLGE {
            if verzeichnis(&pfad)? {
                self.sammeln(&pfad, name.into(), 2)?;
            }
            return Ok(());
        }
        let da = vorhanden(&pfad)?;
        if name == CISS && da != vorhanden(&daten.join(VERMERK))? {
            return Err(Fehler::Papier("Journal oder Vermerk fehlt"));
        }
        if da {
            let _sperre = sperre(&pfad)?;
            self.sammeln(&pfad, name.into(), 0)?;
            if name == CISS {
                self.sammeln(&daten.join(VERMERK), VERMERK.into(), 0)?;
                depot_journal::Journal::pruefe_lesend_begrenzt(&pfad, 4 * 1024 * 1024, |_| ())
                    .map_err(|_| Fehler::Papier("CISS-Journal nicht bestätigt"))?;
            }
        }
        Ok(())
    }

    pub(super) fn papier(
        &mut self,
        daten: &Path,
        mut ausnahmen: Option<&mut Vec<String>>,
    ) -> Result<(), String> {
        if !verzeichnis(&daten.join("papier"))? {
            return Ok(());
        }
        for name in [
            V3,
            FOLGE,
            "papier/vergleich-v1.tsv",
            "papier/vergleich-v2.tsv",
            CISS,
        ] {
            let mut neu = Self {
                bytes: self.bytes,
                eintraege: self.eintraege,
                ..Self::default()
            };
            match (neu.papiergruppe(daten, name), ausnahmen.as_mut()) {
                (Ok(()), _) => {
                    self.stand.append(&mut neu.stand);
                    self.bytes = neu.bytes;
                    self.eintraege = neu.eintraege;
                }
                (Err(Fehler::Geaendert), Some(liste)) => {
                    liste.push(format!("{name} (während der Sicherung verändert)"));
                }
                (Err(Fehler::Belegt), Some(liste)) => liste.push(format!("{name} (gesperrt)")),
                (Err(Fehler::Grenze(grund) | Fehler::Papier(grund)), Some(liste)) => {
                    liste.push(format!("{name} ({grund})"));
                }
                (Err(fehler), _) => return Err(format!("{name}: {}", fehler.text())),
            }
        }
        Ok(())
    }
}

pub(super) fn pruefe(kopie: &Path, stand: &Datenstand) -> Result<(), String> {
    if stand.contains_key(CISS) {
        depot_journal::Journal::pruefe_lesend_begrenzt(&kopie.join(CISS), 4 * 1024 * 1024, |_| ())
            .map_err(|e| format!("CISS-Journal in Kopie ungültig: {e:?}"))?;
    }
    if !stand.contains_key(V3) {
        println!(
            "[Sicherungsprobe] Vergleich V3 fehlt. Vor Dienststart klären, keine Historie nachtragen."
        );
    }
    for arm in ["S1", "S2", "S3", "S4"] {
        if !stand.contains_key(&format!("{FOLGE}/{arm}/start.fix")) {
            println!("[Sicherungsprobe] {arm}: kein belegter Start. Folge offen lassen.");
        }
    }
    println!(
        "[Sicherungsprobe] Papierdaten nur auf Kopierintegrität geprüft. Fehlende Tage nicht ergänzen."
    );
    Ok(())
}

pub(super) fn format_pruefen(name: &str, bytes: &[u8]) -> Result<(), Fehler> {
    let unvollstaendig = || Fehler::Papier("unvollständiges oder ungültiges Papierformat");
    if let Some(version) = name
        .strip_prefix("papier/vergleich-v")
        .and_then(|n| n.strip_suffix(".tsv"))
    {
        let text = std::str::from_utf8(bytes).map_err(|_| unvollstaendig())?;
        if bytes.len() > 16 * 1024 * 1024
            || !text.starts_with(&format!("DepotSchlopf-Papiervergleich-v{version}\t"))
            || !text.ends_with('\n')
            || !text
                .lines()
                .nth(1)
                .is_some_and(|s| s.starts_with("Tag\tR0\t"))
            || text.lines().skip(2).any(|s| s.split('\t').count() != 18)
        {
            return Err(unvollstaendig());
        }
    }
    if name.starts_with("papier/bewaehrung/")
        && [".plan", ".fix", ".alt", ".neu", ".in", ".roh", ".netto"]
            .iter()
            .any(|e| name.ends_with(e))
    {
        let text = std::str::from_utf8(bytes).map_err(|_| unvollstaendig())?;
        if bytes.len() > 128 * 1024
            || !text.ends_with('\n')
            || text.lines().count() != 1
            || text.trim().is_empty()
        {
            return Err(unvollstaendig());
        }
    }
    Ok(())
}
