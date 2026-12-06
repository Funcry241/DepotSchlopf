//! Lokale Kennung für den lesenden Abruf eines IBKR-Papierkontos.

pub const KONTO_DATEI: &str = "ibkr-papierkonto.txt";
/// Präfixe der im IBKR-Papierjournal belegten Abgleiche.
pub const ABGLEICH_OK: &str = "IBKR-Papierabgleich: ohne Abweichung";
pub const ABGLEICH_HALT: &str = "IBKR-Papierabgleich: Halt";
pub const ABGLEICH_FELDTRENNER: &str = " | ";
pub const ABGLEICH_KONTOSTRUKTUR: &str = "IBKR-Papier-Kontostruktur: ";
pub const ABGLEICH_AUSFUEHRUNGEN: &str = "IBKR-Papier-Ausführungen: ";
pub const ABGLEICH_HALTGRUND: &str = "IBKR-Papier-Halt: ";
pub const MAX_AUSFUEHRUNGEN: usize = 128;

pub fn ausfuehrungs_id_gueltig(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn kontonummer_gueltig(konto: &str) -> bool {
    konto
        .strip_prefix("DUR")
        .or_else(|| konto.strip_prefix("DU"))
        .is_some_and(|nr| {
            !nr.is_empty() && nr.len() <= 20 && nr.bytes().all(|b| b.is_ascii_digit())
        })
}
