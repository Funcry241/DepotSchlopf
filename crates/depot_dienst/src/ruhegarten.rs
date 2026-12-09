//! Eingebetteter Fotoatlas der lokalen Leerlaufansicht.
use std::sync::LazyLock;

const LAENGE: usize = 542_784;
// Lesbare Quellfassung für die Inhaltsprüfung. Die ausgelieferten Bytes
// entsprechen dem geprüften, eigens erzeugten WebP.
const QUELLE: &str = include_str!("../../../docs/ruhegarten/ruhegarten.webp.hex");
static ATLAS: LazyLock<Option<Vec<u8>>> = LazyLock::new(dekodiere);

fn ziffer(zeichen: u8) -> Option<u8> {
    match zeichen {
        b'0'..=b'9' => zeichen.checked_sub(b'0'),
        b'a'..=b'f' => zeichen.checked_sub(b'a')?.checked_add(10),
        _ => None,
    }
}

fn dekodiere() -> Option<Vec<u8>> {
    let mut bild = Vec::with_capacity(LAENGE);
    for zeile in QUELLE.lines() {
        let (paare, rest) = zeile.as_bytes().as_chunks::<2>();
        if !rest.is_empty() || bild.len().checked_add(paare.len())? > LAENGE {
            return None;
        }
        for [hoch, tief] in paare {
            bild.push(ziffer(*hoch)?.checked_mul(16)? | ziffer(*tief)?);
        }
    }
    (bild.len() == LAENGE && bild.starts_with(b"RIFF") && bild.get(8..12) == Some(b"WEBP"))
        .then_some(bild)
}

pub(super) fn atlas_antwort() -> Vec<u8> {
    ATLAS.as_deref().map_or_else(
        || crate::http::text(404, "Der Fotoatlas ist nicht verfügbar."),
        |bild| crate::http::antwort(200, "image/webp", bild),
    )
}
