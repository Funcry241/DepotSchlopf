//! WebAuthn, das Eigentümerregister und lokale Freigabebelege ohne Netzschnittstelle.
use std::fmt::Write as _;

pub mod abnahme;
pub mod beleg;
pub mod erstfreigabe;
pub mod registerbeleg;
pub mod schluesselregister;
pub mod webauthn;

pub const ORIGIN: &str = "http://localhost:47410";
pub const RP_ID: &str = "localhost";

pub fn hex_text(bytes: &[u8]) -> String {
    let mut text = String::new();
    for wert in bytes {
        let _ = write!(text, "{wert:02x}");
    }
    text
}

pub fn lies_hex(text: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let (paare, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || paare.is_empty() || paare.len() > max_bytes {
        return None;
    }
    paare
        .iter()
        .map(|[a, b]| ziffer(*a)?.checked_mul(16)?.checked_add(ziffer(*b)?))
        .collect()
}

fn ziffer(wert: u8) -> Option<u8> {
    match wert {
        b'0'..=b'9' => wert.checked_sub(b'0'),
        b'a'..=b'f' => wert.checked_sub(b'a')?.checked_add(10),
        _ => None,
    }
}
