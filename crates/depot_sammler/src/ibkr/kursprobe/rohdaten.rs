//! Der ibapi-Byte-Tap enthält die ganze Verbindung. Für den Kursbeleg übernehmen
//! wir daraus ausschließlich die unveränderten Marktdaten-Frames der Snapshot-Anfrage.

use std::fs::{self, File};
use std::io::Read as _;
use std::path::Path;

use ibapi::IncomingMessages;

const MAX_BYTES: u64 = 4 * 1024 * 1024;
const PROTO_OFFSET: i32 = 200;
const ROH_FEHLT: &str = "Die Rohantwort der Snapshot-Anfrage ist nicht vollständig belegbar.";

fn varint(rest: &mut &[u8]) -> Option<u64> {
    let mut wert = 0;
    for verschiebung in (0..64).step_by(7) {
        let (&byte, danach) = rest.split_first()?;
        *rest = danach;
        let untere_bits = u64::from(byte & 0x7f);
        if verschiebung == 63 && untere_bits > 1 {
            return None;
        }
        wert |= untere_bits.checked_shl(verschiebung)?;
        if byte & 0x80 == 0 {
            return Some(wert);
        }
    }
    None
}

/// In den unten ausgewählten protobuf-Nachrichten ist die Anfrage-ID Feld 1.
fn anfragekennung(mut felder: &[u8]) -> Result<Option<i32>, &'static str> {
    let mut anfrage = None;
    while !felder.is_empty() {
        let tag = varint(&mut felder).ok_or(ROH_FEHLT)?;
        match (tag >> 3, tag & 7) {
            (1, 0) if anfrage.is_none() => anfrage = Some(varint(&mut felder).ok_or(ROH_FEHLT)?),
            (0 | 1, _) => return Err(ROH_FEHLT),
            (_, 0) => {
                varint(&mut felder).ok_or(ROH_FEHLT)?;
            }
            (_, 1) => felder = felder.get(8..).ok_or(ROH_FEHLT)?,
            (_, 2) => {
                let laenge = usize::try_from(varint(&mut felder).ok_or(ROH_FEHLT)?)
                    .map_err(|_| ROH_FEHLT)?;
                felder = felder.get(laenge..).ok_or(ROH_FEHLT)?;
            }
            (_, 5) => felder = felder.get(4..).ok_or(ROH_FEHLT)?,
            _ => return Err(ROH_FEHLT),
        }
    }
    Ok(anfrage.and_then(|id| i32::try_from(id).ok()))
}

fn snapshotart(rahmen: &[u8]) -> Option<(IncomingMessages, &[u8])> {
    let (kopf, felder) = rahmen.split_first_chunk::<4>()?;
    let wire_id = i32::from_be_bytes(*kopf);
    if wire_id <= PROTO_OFFSET {
        return None;
    }
    let art = IncomingMessages::from(wire_id.checked_sub(PROTO_OFFSET)?);
    matches!(
        art,
        IncomingMessages::MarketDataType
            | IncomingMessages::TickPrice
            | IncomingMessages::TickSize
            | IncomingMessages::TickString
            | IncomingMessages::TickGeneric
            | IncomingMessages::TickOptionComputation
            | IncomingMessages::TickReqParams
            | IncomingMessages::TickSnapshotEnd
    )
    .then_some((art, felder))
}

pub(super) fn auswahl(
    mut tap: &[u8],
    anfrage: i32,
    erwartet: &[IncomingMessages],
) -> Result<Vec<u8>, &'static str> {
    if anfrage <= 0 || erwartet.last() != Some(&IncomingMessages::TickSnapshotEnd) {
        return Err(ROH_FEHLT);
    }
    let mut erwartet = erwartet.iter().copied();
    let mut roh = Vec::new();
    while !tap.is_empty() {
        let (laenge, inhalt) = tap.split_first_chunk::<4>().ok_or(ROH_FEHLT)?;
        let laenge = usize::try_from(u32::from_be_bytes(*laenge)).map_err(|_| ROH_FEHLT)?;
        let (rahmen, danach) = inhalt.split_at_checked(laenge).ok_or(ROH_FEHLT)?;
        if let Some((art, felder)) = snapshotart(rahmen)
            && anfragekennung(felder)? == Some(anfrage)
        {
            if erwartet.next() != Some(art) {
                return Err(ROH_FEHLT);
            }
            let mit_praefix = tap
                .get(..laenge.checked_add(4).ok_or(ROH_FEHLT)?)
                .ok_or(ROH_FEHLT)?;
            roh.extend_from_slice(mit_praefix);
        }
        tap = danach;
    }
    if erwartet.next().is_some() {
        return Err(ROH_FEHLT);
    }
    Ok(roh)
}

pub(super) fn lese(
    ordner: &Path,
    anfrage: i32,
    erwartet: &[IncomingMessages],
    konto: &str,
) -> Result<Vec<u8>, &'static str> {
    let mut tap = None;
    for eintrag in fs::read_dir(ordner).map_err(|_| ROH_FEHLT)? {
        let eintrag = eintrag.map_err(|_| ROH_FEHLT)?;
        let name = eintrag.file_name();
        if name.to_str().is_some_and(|text| {
            text.contains("-inbound-")
                && Path::new(text)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bin"))
        }) {
            if tap.is_some() || !eintrag.file_type().map_err(|_| ROH_FEHLT)?.is_file() {
                return Err(ROH_FEHLT);
            }
            tap = Some(eintrag.path());
        }
    }
    let mut datei = File::open(tap.ok_or(ROH_FEHLT)?)
        .map_err(|_| ROH_FEHLT)?
        .take(MAX_BYTES + 1);
    let mut bytes = Vec::new();
    datei.read_to_end(&mut bytes).map_err(|_| ROH_FEHLT)?;
    if u64::try_from(bytes.len()).map_err(|_| ROH_FEHLT)? > MAX_BYTES {
        return Err(ROH_FEHLT);
    }
    let roh = auswahl(&bytes, anfrage, erwartet)?;
    pruefe_kontonummer(&roh, konto)?;
    Ok(roh)
}

fn pruefe_kontonummer(roh: &[u8], konto: &str) -> Result<(), &'static str> {
    if konto.is_empty()
        || roh
            .windows(konto.len())
            .any(|stelle| stelle == konto.as_bytes())
    {
        return Err(ROH_FEHLT);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rahmen(art: IncomingMessages, felder: &[u8]) -> Vec<u8> {
        let wire_id = (art as i32).saturating_add(PROTO_OFFSET).to_be_bytes();
        let laenge = u32::try_from(wire_id.len().saturating_add(felder.len())).unwrap_or(0);
        [laenge.to_be_bytes().as_slice(), &wire_id, felder].concat()
    }

    #[test]
    fn nur_snapshotframes_in_urspruenglichen_bytes() -> Result<(), &'static str> {
        use IncomingMessages as M;
        let konto = rahmen(M::ManagedAccounts, b"\x0a\x07DU12345");
        let typ = rahmen(M::MarketDataType, &[0x10, 3, 0x08, 37]);
        let fremd = rahmen(M::TickPrice, &[0x08, 38, 0x10, 68]);
        let preis = rahmen(M::TickPrice, &[0x08, 37, 0x10, 68]);
        let ende = rahmen(M::TickSnapshotEnd, &[0x08, 37]);
        let tap = [&konto[..], &typ, &fremd, &preis, &ende].concat();
        let roh = auswahl(
            &tap,
            37,
            &[M::MarketDataType, M::TickPrice, M::TickSnapshotEnd],
        )?;
        assert_eq!(roh, [&typ[..], &preis, &ende].concat());
        assert!(!roh.windows(7).any(|fenster| fenster == b"DU12345"));
        Ok(())
    }

    #[test]
    fn kontonummer_im_kandidaten_bleibt_ein_rohbelegfehler() {
        assert_eq!(pruefe_kontonummer(b"xDU12345x", "DU12345"), Err(ROH_FEHLT));
        assert_eq!(pruefe_kontonummer(b"x12345x", "DU12345"), Ok(()));
    }

    #[test]
    fn falscher_typ_doppelte_id_und_abgeschnittener_rahmen_werden_abgewiesen() {
        use IncomingMessages as M;
        let typ = rahmen(M::MarketDataType, &[0x08, 37, 0x10, 3]);
        let ende = rahmen(M::TickSnapshotEnd, &[0x08, 37]);
        let doppelt = rahmen(M::MarketDataType, &[0x08, 37, 0x08, 38]);
        let falsche_folge = [&typ[..], &ende].concat();
        assert_eq!(
            auswahl(&falsche_folge, 37, &[M::TickPrice, M::TickSnapshotEnd]),
            Err(ROH_FEHLT)
        );
        assert_eq!(
            auswahl(
                &[&doppelt[..], &ende].concat(),
                37,
                &[M::MarketDataType, M::TickSnapshotEnd]
            ),
            Err(ROH_FEHLT)
        );
        let kurz = falsche_folge
            .get(..falsche_folge.len().saturating_sub(1))
            .unwrap_or_default();
        assert_eq!(
            auswahl(kurz, 37, &[M::MarketDataType, M::TickSnapshotEnd]),
            Err(ROH_FEHLT)
        );
    }
}
