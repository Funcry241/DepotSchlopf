//! Eingebetteter Fotoatlas der lokalen Leerlaufansicht.
use std::sync::LazyLock;

const LAENGE: usize = 542_784;
// Lesbare Quellfassung für die Inhaltsprüfung. Die ausgelieferten Bytes
// entsprechen dem geprüften, eigens erzeugten WebP.
const QUELLE: &str = include_str!("../../../docs/ruhegarten/ruhegarten.webp.hex");
static ATLAS: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| dekodiere(QUELLE, LAENGE));
static EISBAEREN: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| {
    dekodiere(
        include_str!("../../../docs/schaltwarte/eisbaeren.webp.hex"),
        50_054,
    )
});

fn ziffer(zeichen: u8) -> Option<u8> {
    match zeichen {
        b'0'..=b'9' => zeichen.checked_sub(b'0'),
        b'a'..=b'f' => zeichen.checked_sub(b'a')?.checked_add(10),
        _ => None,
    }
}

fn dekodiere(quelle: &str, laenge: usize) -> Option<Vec<u8>> {
    let mut bild = Vec::with_capacity(laenge);
    for zeile in quelle.lines() {
        let (paare, rest) = zeile.as_bytes().as_chunks::<2>();
        if !rest.is_empty() || bild.len().checked_add(paare.len())? > laenge {
            return None;
        }
        for [hoch, tief] in paare {
            bild.push(ziffer(*hoch)?.checked_mul(16)? | ziffer(*tief)?);
        }
    }
    (bild.len() == laenge && bild.starts_with(b"RIFF") && bild.get(8..12) == Some(b"WEBP"))
        .then_some(bild)
}

pub(super) fn atlas_antwort() -> Vec<u8> {
    bild_antwort(ATLAS.as_deref())
}

pub(super) fn eisbaeren_antwort() -> Vec<u8> {
    bild_antwort(EISBAEREN.as_deref())
}

fn bild_antwort(bild: Option<&[u8]>) -> Vec<u8> {
    bild.map_or_else(
        || crate::http::text(404, "Der Fotoatlas ist nicht verfügbar."),
        |bild| crate::http::antwort(200, "image/webp", bild),
    )
}

use crate::werkbank::{Dienst, lies_falls_da, schreibe_ganz};

const DATEI: &str = "daten/pflanzenbewuchs.txt";

pub(super) fn aktiv(d: &Dienst) -> bool {
    match lies_falls_da(&d.wurzel.join(DATEI)) {
        Ok(None) => true,
        Ok(Some(wert)) => wert.trim() == "an",
        Err(_) => false,
    }
}

pub(super) fn formular(d: &Dienst) -> String {
    let (an, aus) = if aktiv(d) {
        (" selected", "")
    } else {
        ("", " selected")
    };
    format!(
        r#"<form id="pflanzen" method="post" action="/pflanzenbewuchs" data-aenderungen>
<input type="hidden" name="t" value="{}">
<label for="bewuchs">Pflanzenbewuchs</label>
<select id="bewuchs" name="bewuchs"><option value="an"{an}>an</option><option value="aus"{aus}>aus</option></select>
<button type="submit">Speichern</button></form>"#,
        depot_lage::html::maskiere(&d.token)
    )
}

pub(super) fn speichern(d: &Dienst, f: &[(String, String)]) -> Vec<u8> {
    let Some(wert @ ("an" | "aus")) = crate::http::feld(f, "bewuchs").filter(|_| f.len() == 2)
    else {
        return crate::seiten::fehler(400, "Wähle für den Pflanzenbewuchs an oder aus.");
    };
    let _zustand = d.sperre();
    if schreibe_ganz(&d.wurzel.join(DATEI), wert).is_err() {
        return crate::seiten::fehler(409, "Pflanzenbewuchs konnte nicht gespeichert werden.");
    }
    crate::http::umleitung("/einrichtung#pflanzen")
}
