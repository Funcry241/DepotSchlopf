//! Der Dienst liefert beim Sichern die Git-Objekte des geprüften Baums. Die
//! Auftragsstelle prüft sie ohne Git oder Netzwerk gegen die aktuelle Abnahme.
//! Eine abgelegte Prüfsumme allein ist kein Nachweis.
use std::collections::BTreeMap;

use super::{Stand, ist_baum};
use crate::freigaben::{beleg, hex_text, lies_hex};
use depot_kern::{abdruck::sha256_hex, messlatte::ibkr::geldrelevanter_pfad};
use ring::digest::{self, SHA1_FOR_LEGACY_USE_ONLY, SHA256};

pub const DATEI: &str = "geldstand-v1.bin";
const MAX: usize = 2 * 1024 * 1024;

// Nur für die Objektidentität des vorhandenen Git-Repositories. Die Bindung
// der Freigabe und der Inhaltsabdruck verwenden unabhängig davon SHA-256.
fn objekt_id(art: &str, inhalt: &[u8], laenge: usize) -> Option<String> {
    let verfahren = match laenge {
        40 => &SHA1_FOR_LEGACY_USE_ONLY,
        64 => &SHA256,
        _ => return None,
    };
    let mut hash = digest::Context::new(verfahren);
    hash.update(format!("{art} {}\0", inhalt.len()).as_bytes());
    hash.update(inhalt);
    Some(hex_text(hash.finish().as_ref()))
}

// Aus ls-tree -r -t -z werden einschließlich der nicht gebundenen Dateien
// alle Git-Verzeichnisse rekonstruiert. Jede Zeile benennt ihren direkten Vater.
fn geldbaum(baum: &str, liste: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(liste).ok()?.strip_suffix('\0')?;
    let mut ordner = BTreeMap::from([("", (baum, Vec::new()))]);
    let mut bindung = b"depotschlopf-geldstand-v1\0".to_vec();
    for zeile in text.split('\0') {
        let (eintrag, pfad) = zeile.split_once('\t')?;
        let (typ, id) = eintrag.rsplit_once(' ')?;
        if id.len() != baum.len() || !ist_baum(id) {
            return None;
        }
        let (vater, name) = pfad.rsplit_once('/').unwrap_or(("", pfad));
        if matches!(name, "" | "." | "..") || pfad.starts_with('/') || name.contains('\\') {
            return None;
        }
        let modus = match typ {
            "040000 tree" => {
                if ordner.insert(pfad, (id, Vec::new())).is_some() {
                    return None;
                }
                "40000"
            }
            "100644 blob" | "100755 blob" => {
                if geldrelevanter_pfad(pfad) {
                    bindung.extend_from_slice(zeile.as_bytes());
                    bindung.push(0);
                }
                typ.split_once(' ')?.0
            }
            _ => return None,
        };
        let (_, roh) = ordner.get_mut(vater)?;
        roh.extend_from_slice(format!("{modus} {name}\0").as_bytes());
        roh.extend(lies_hex(id, 32)?);
    }
    ordner
        .values()
        .all(|(id, roh)| objekt_id("tree", roh, id.len()).as_deref() == Some(*id))
        .then(|| sha256_hex(&bindung))
}

fn berechne(baum: &str, objekt: &[u8], liste: &[u8]) -> Option<(String, String)> {
    if !ist_baum(baum) || !objekt.starts_with(format!("tree {baum}\n").as_bytes()) {
        return None;
    }
    let commit = objekt_id("commit", objekt, baum.len())?;
    Some((commit, geldbaum(baum, liste)?))
}

/// Aus dem unveränderten Commit-Objekt und seiner vollständigen Baumliste.
/// Die erste Zeile ist lesbar, sie wird beim Lesen unabhängig nachgerechnet.
pub fn beleg(commit: &str, baum: &str, objekt: &[u8], liste: &[u8]) -> Option<Vec<u8>> {
    if objekt.contains(&0) || objekt.len().checked_add(liste.len())?.checked_add(66)? > MAX {
        return None;
    }
    let (id, abdruck) = berechne(baum, objekt, liste)?;
    if id != commit {
        return None;
    }
    Some([abdruck.as_bytes(), b"\n", objekt, b"\0", liste].concat())
}

impl Stand {
    /// Nur für den separat technisch abgenommenen Commit und dessen aktiven Baum.
    pub fn geldabdruck(&self, commit: &str) -> Option<String> {
        let (id, abdruck) = self.geldstand()?;
        (id == commit).then_some(abdruck)
    }

    /// Die Commit-ID kommt aus dem installierten Objekt. Auch zwei Commits mit
    /// identischem Baum haben eigene Abnahmen.
    pub(crate) fn geldstand(&self) -> Option<(String, String)> {
        let pfad = self.ordner.join(DATEI);
        crate::datei::kein_link_im_pfad(&pfad).ok()?;
        let daten = beleg::datei(&pfad, MAX).ok()??;
        let (soll, rest) = daten.split_at_checked(64)?;
        let rest = rest.strip_prefix(b"\n")?;
        let (objekt, liste) = rest.split_at_checked(rest.iter().position(|&b| b == 0)?)?;
        let (commit, ist) = berechne(&self.baum, objekt, liste.strip_prefix(&[0])?)?;
        (ist.as_bytes() == soll).then_some((commit, ist))
    }
}
