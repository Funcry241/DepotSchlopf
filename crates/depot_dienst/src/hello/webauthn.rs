//! Prüft die Browsernachweise für Windows Hello.
//! Grundlage: https://www.w3.org/TR/2026/REC-webauthn-3-20260825/#sctn-rp-operations

use depot_kern::json::{self, Json};
use ring::{digest, signature};

use super::ORIGIN;

const RP_ID: &[u8] = super::RP_ID.as_bytes();
const MAX_CLIENTDATEN: usize = 2_048;
pub(super) const MAX_ATTESTIERUNG: usize = 4_096;
pub(super) const MAX_RSA_BYTES: usize = 1_024;
const MIN_RSA_BYTES: usize = 256;
pub(super) const MAX_KENNUNG: usize = 1_023;
const UP: u8 = 0x01;
const UV: u8 = 0x04;
const AT: u8 = 0x40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Zugang<S = [u8; 65]> {
    pub id: Vec<u8>,
    pub schluessel: S,
    pub zaehler: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Schluessel {
    Es256([u8; 65]),
    Rs256 { modulus: Vec<u8>, exponent: Vec<u8> },
}

impl Schluessel {
    pub(super) fn rs256(modulus: &[u8], exponent: &[u8]) -> Option<Self> {
        let erstes = *modulus.first()?;
        if exponent.len() > 5 || exponent.first() == Some(&0) {
            return None;
        }
        let exponent_wert = exponent
            .iter()
            .fold(0_u64, |wert, &byte| (wert << 8) | u64::from(byte));
        if !(MIN_RSA_BYTES..=MAX_RSA_BYTES).contains(&modulus.len())
            || erstes == 0
            || (modulus.len() == MIN_RSA_BYTES && erstes < 0x80)
            || modulus.last()? & 1 == 0
            || !(3..(1 << 33)).contains(&exponent_wert)
            || exponent_wert & 1 == 0
        {
            return None;
        }
        Some(Self::Rs256 {
            modulus: modulus.to_vec(),
            exponent: exponent.to_vec(),
        })
    }
}

pub(super) trait Signaturschluessel {
    fn pruefe_signatur(&self, nachricht: &[u8], signatur: &[u8]) -> Option<()>;
}

impl Signaturschluessel for [u8; 65] {
    fn pruefe_signatur(&self, nachricht: &[u8], signatur: &[u8]) -> Option<()> {
        if signatur.is_empty() || signatur.len() > 72 {
            return None;
        }
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_ASN1, self)
            .verify(nachricht, signatur)
            .ok()
    }
}

impl Signaturschluessel for Schluessel {
    fn pruefe_signatur(&self, nachricht: &[u8], signatur: &[u8]) -> Option<()> {
        match self {
            Self::Es256(punkt) => punkt.pruefe_signatur(nachricht, signatur),
            Self::Rs256 { modulus, exponent } => signature::RsaPublicKeyComponents {
                n: modulus.as_slice(),
                e: exponent.as_slice(),
            }
            .verify(&signature::RSA_PKCS1_2048_8192_SHA256, nachricht, signatur)
            .ok(),
        }
    }
}

fn base64url(bytes: &[u8; 32]) -> Option<String> {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::with_capacity(43);
    let mut rest = 0_u16;
    let mut bits = 0_u16;
    for &byte in bytes {
        rest = (rest << 8) | u16::from(byte);
        bits = bits.saturating_add(8);
        while bits >= 6 {
            bits = bits.saturating_sub(6);
            let stelle = usize::from((rest >> bits) & 63);
            text.push(char::from(*alphabet.get(stelle)?));
        }
    }
    if bits != 0 {
        let stelle = usize::from((rest << 6_u16.saturating_sub(bits)) & 63);
        text.push(char::from(*alphabet.get(stelle)?));
    }
    Some(text)
}

fn pruefe_clientdaten(clientdaten: &[u8], art: &str, challenge: &[u8; 32]) -> Option<()> {
    if clientdaten.len() > MAX_CLIENTDATEN {
        return None;
    }
    let daten = json::lies(std::str::from_utf8(clientdaten).ok()?).ok()?;
    let erwartet = base64url(challenge)?;
    (!daten.doppelte_felder()
        && daten.feld("type").and_then(Json::text) == Some(art)
        && daten.feld("origin").and_then(Json::text) == Some(ORIGIN)
        && daten.feld("challenge").and_then(Json::text) == Some(erwartet.as_str())
        && daten.feld("topOrigin").is_none()
        && daten
            .feld("crossOrigin")
            .is_none_or(|wert| wert.wahr() == Some(false)))
    .then_some(())
}

// Die Probe benötigt nur kurze ganze Zahlen, Byte- und Textfolgen sowie feste CBOR-Maps.
struct Lesen<'a>(&'a [u8]);

impl<'a> Lesen<'a> {
    fn nimm(&mut self, anzahl: usize) -> Option<&'a [u8]> {
        let (wert, rest) = self.0.split_at_checked(anzahl)?;
        self.0 = rest;
        Some(wert)
    }

    fn stelle<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.nimm(N)?.try_into().ok()
    }

    fn kopf(&mut self) -> Option<(u8, u16)> {
        let [kopf] = self.stelle()?;
        let wert = match kopf & 31 {
            direkt @ 0..=23 => u16::from(direkt),
            24 => {
                let [byte] = self.stelle()?;
                if byte < 24 {
                    return None;
                }
                u16::from(byte)
            }
            25 => {
                let wert = u16::from_be_bytes(self.stelle()?);
                if u8::try_from(wert).is_ok() {
                    return None;
                }
                wert
            }
            _ => return None,
        };
        Some((kopf >> 5, wert))
    }

    fn erwarteter_typ(&mut self, art: u8) -> Option<u16> {
        let (gelesen, wert) = self.kopf()?;
        (gelesen == art).then_some(wert)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let laenge = self.erwarteter_typ(2)?;
        self.nimm(usize::from(laenge))
    }

    fn text(&mut self) -> Option<&'a str> {
        let laenge = self.erwarteter_typ(3)?;
        std::str::from_utf8(self.nimm(usize::from(laenge))?).ok()
    }

    fn ganz(&mut self) -> Option<i32> {
        let (art, wert) = self.kopf()?;
        match art {
            0 => Some(i32::from(wert)),
            1 => (-1_i32).checked_sub(i32::from(wert)),
            _ => None,
        }
    }
}

fn attestierte_daten(attestierung: &[u8]) -> Option<&[u8]> {
    if attestierung.len() > MAX_ATTESTIERUNG {
        return None;
    }
    let mut lesen = Lesen(attestierung);
    if lesen.erwarteter_typ(5)? != 3 {
        return None;
    }
    let mut format = false;
    let mut aussage = false;
    let mut daten = None;
    for _ in 0..3 {
        match lesen.text()? {
            "fmt" if !format && lesen.text()? == "none" => format = true,
            "attStmt" if !aussage && lesen.erwarteter_typ(5)? == 0 => aussage = true,
            "authData" if daten.is_none() => daten = Some(lesen.bytes()?),
            _ => return None,
        }
    }
    if format && aussage && lesen.0.is_empty() {
        daten
    } else {
        None
    }
}

fn authentifikatorkopf(lesen: &mut Lesen<'_>, flags: u8) -> Option<u32> {
    let rp = digest::digest(&digest::SHA256, RP_ID);
    if lesen.nimm(32)? != rp.as_ref() || lesen.stelle::<1>()? != [flags] {
        return None;
    }
    Some(u32::from_be_bytes(lesen.stelle()?))
}

fn cose_es256(lesen: &mut Lesen<'_>) -> Option<[u8; 65]> {
    let (mut typ, mut algorithmus, mut kurve) = (false, false, false);
    let (mut x, mut y) = (None, None);
    for _ in 0..5 {
        match lesen.ganz()? {
            1 if !typ && lesen.ganz()? == 2 => typ = true, // EC2
            3 if !algorithmus && lesen.ganz()? == -7 => algorithmus = true, // ES256
            -1 if !kurve && lesen.ganz()? == 1 => kurve = true, // P-256
            -2 if x.is_none() => x = Some(lesen.bytes()?),
            -3 if y.is_none() => y = Some(lesen.bytes()?),
            _ => return None,
        }
    }
    let (x, y) = (x?, y?);
    if !typ || !algorithmus || !kurve || x.len() != 32 || y.len() != 32 || !lesen.0.is_empty() {
        return None;
    }
    // ring erwartet den unkomprimierten Punkt im X9.62-Format.
    let mut schluessel = [0; 65];
    *schluessel.first_mut()? = 4;
    schluessel.get_mut(1..33)?.copy_from_slice(x);
    schluessel.get_mut(33..)?.copy_from_slice(y);
    Some(schluessel)
}

fn cose_rs256(lesen: &mut Lesen<'_>) -> Option<Schluessel> {
    let (mut typ, mut algorithmus) = (false, false);
    let (mut modulus, mut exponent) = (None, None);
    for _ in 0..4 {
        match lesen.ganz()? {
            1 if !typ && lesen.ganz()? == 3 => typ = true, // RSA
            3 if !algorithmus && lesen.ganz()? == -257 => algorithmus = true, // RS256
            -1 if modulus.is_none() => modulus = Some(lesen.bytes()?),
            -2 if exponent.is_none() => exponent = Some(lesen.bytes()?),
            _ => return None,
        }
    }
    if !typ || !algorithmus || !lesen.0.is_empty() {
        return None;
    }
    Schluessel::rs256(modulus?, exponent?)
}

#[cfg(test)]
pub(super) fn registriere(
    challenge: &[u8; 32],
    clientdaten: &[u8],
    attestierung: &[u8],
    id: &[u8],
) -> Option<Zugang> {
    let Zugang {
        id,
        schluessel: Schluessel::Es256(schluessel),
        zaehler,
    } = registriere_probe(challenge, clientdaten, attestierung, id)?
    else {
        return None;
    };
    Some(Zugang {
        id,
        schluessel,
        zaehler,
    })
}

pub(super) fn registriere_probe(
    challenge: &[u8; 32],
    clientdaten: &[u8],
    attestierung: &[u8],
    id: &[u8],
) -> Option<Zugang<Schluessel>> {
    pruefe_clientdaten(clientdaten, "webauthn.create", challenge)?;
    let mut lesen = Lesen(attestierte_daten(attestierung)?);
    let zaehler = authentifikatorkopf(&mut lesen, UP | UV | AT)?;
    lesen.nimm(16)?; // AAGUID; bei `none` wird die Herkunft nicht attestiert.
    let laenge = usize::from(u16::from_be_bytes(lesen.stelle()?));
    if laenge == 0 || laenge > MAX_KENNUNG || lesen.nimm(laenge)? != id {
        return None;
    }
    let schluessel = match lesen.erwarteter_typ(5)? {
        5 => Schluessel::Es256(cose_es256(&mut lesen)?),
        4 => cose_rs256(&mut lesen)?,
        _ => return None,
    };
    Some(Zugang {
        id: id.to_vec(),
        schluessel,
        zaehler,
    })
}

pub(super) fn bestaetige<S: Signaturschluessel>(
    challenge: &[u8; 32],
    clientdaten: &[u8],
    authentifikatordaten: &[u8],
    signatur: &[u8],
    id: &[u8],
    zugang: &Zugang<S>,
) -> Option<u32> {
    if id != zugang.id {
        return None;
    }
    pruefe_clientdaten(clientdaten, "webauthn.get", challenge)?;
    let mut lesen = Lesen(authentifikatordaten);
    let zaehler = authentifikatorkopf(&mut lesen, UP | UV)?;
    let zaehler_passt = (zaehler == 0 && zugang.zaehler == 0) || zaehler > zugang.zaehler;
    if !lesen.0.is_empty() || !zaehler_passt {
        return None;
    }
    let hash = digest::digest(&digest::SHA256, clientdaten);
    let mut nachricht = authentifikatordaten.to_vec();
    nachricht.extend_from_slice(hash.as_ref());
    zugang.schluessel.pruefe_signatur(&nachricht, signatur)?;
    Some(zaehler)
}

#[cfg(test)]
pub(super) mod tests;
