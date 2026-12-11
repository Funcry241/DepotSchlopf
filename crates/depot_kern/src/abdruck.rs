//! SHA-256 als Hex-Text, fuer Abdruecke von Dateien ausserhalb des Journals (etwa des
//! gesicherten Programmstands im Dienst).

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

/// SHA-256 der Bytes, klein geschrieben, 64 Zeichen.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Fortlaufender SHA-256 für abschnittsweise gelieferte Bytes.
#[derive(Debug, Default)]
pub struct Sha256Abdruck(Sha256);

impl Sha256Abdruck {
    pub fn abschnitt(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub fn abschliessen(self) -> String {
        hex(&self.0.finalize())
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}
