//! Identität beider Sitzungen nach derselben Kontoverwechslung.
use super::{GRUND, VERWECHSLUNG, ist_kontoverwechslung, speicher, verwechselt};
use crate::bereich::{Bereich, Echt, Papier};
use depot_kern::Zeitpunkt;
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Debug)]
pub struct Generation {
    vorfall: u64,
    versuch: u64,
    port: u16,
    kontoabdruck: String,
}

pub(super) fn abdruck(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn portkonto(daten: &Path, port: u16, konto: &str) -> Result<String, String> {
    let ort = std::fs::canonicalize(daten).map_err(|_| "Der Datenordner ist nicht verfügbar.")?;
    let mut hash = Sha256::new();
    hash.update(ort.as_os_str().as_encoded_bytes());
    hash.update(format!("\0konto-v1;{port};{konto}"));
    Ok(format!("{:x}", hash.finalize()))
}

fn kontoabdruck(daten: &Path, port: u16) -> Result<String, String> {
    let konto = match port {
        4002 => Bereich::<Papier>::laden(daten)
            .map(|p| p.konto().to_owned())
            .map_err(|e| e.to_string())?,
        4001 => Bereich::<Echt>::laden(daten)
            .map_err(|e| e.to_string())?
            .ok_or("Der Echtgeldbereich ist nicht eingerichtet.")?
            .konto()
            .to_owned(),
        _ => return Err("Für diesen Port gibt es keinen Identitätsbeleg.".into()),
    };
    portkonto(daten, port, &konto)
}

fn datei(port: u16) -> Result<&'static str, String> {
    match port {
        4002 => Ok("haltprobe-papier.txt"),
        4001 => Ok("haltprobe-echt.txt"),
        _ => Err("Unbekannter Gateway-Port.".into()),
    }
}

impl Generation {
    fn kopf(&self) -> String {
        format!(
            "haltprobe-v1;{};{};{};{};",
            self.vorfall, self.port, self.versuch, self.kontoabdruck
        )
    }
}

/// Vor dem Verbindungsaufbau aufrufen. Ein neuer Versuch entwertet den bisherigen
/// Beleg ausschließlich seines Ports. Eine Altsperre erhält zunächst eine Generation.
pub fn probe_beginnen(daten: &Path, port: u16) -> Result<Option<Generation>, String> {
    if !ist_kontoverwechslung(daten)? {
        return Ok(None);
    }
    let ziel = daten.join(datei(port)?);
    let _sperre = speicher::sperren(daten)?;
    let Some(text) = speicher::lesen(&daten.join(VERWECHSLUNG))? else {
        return Ok(None);
    };
    let vorfall = match speicher::generation(VERWECHSLUNG, &text)? {
        Some(nr) => nr,
        None => speicher::neu(daten, VERWECHSLUNG)?,
    };
    // Auch eine inzwischen unlesbare oder geänderte Kontoeinrichtung entwertet den Altbeleg.
    speicher::schreiben(&ziel, "ungültig\n")?;
    let probe = Generation {
        vorfall,
        versuch: speicher::naechste(daten)?,
        port,
        kontoabdruck: kontoabdruck(daten, port)?,
    };
    speicher::schreiben(&ziel, &format!("{}offen\n", probe.kopf()))?;
    Ok(Some(probe))
}

/// Ein negatives Ergebnis kann keinen jüngeren Versuch überschreiben.
pub fn probe_verwerfen(daten: &Path, lauf: Option<&Generation>, port: u16) -> Result<(), String> {
    let Some(lauf) = lauf else { return Ok(()) };
    let _sperre = speicher::sperren(daten)?;
    let ziel = daten.join(datei(port)?);
    if lauf.port == port
        && speicher::verwechslung(daten)? == Some(lauf.vorfall)
        && speicher::lesen(&ziel)?.is_some_and(|text| text.starts_with(&lauf.kopf()))
    {
        speicher::schreiben(&ziel, "ungültig\n")?;
    }
    Ok(())
}

/// Nach dem lesenden Abruf aufrufen. Eine falsche Kontoart verriegelt unabhängig davon,
/// ob die Abfrage vor oder nach dem letzten Halt angefangen hatte.
pub fn probe_bestaetigen(
    daten: &Path,
    lauf: Option<&Generation>,
    port: u16,
    gemeldet: &[String],
    zeit: Zeitpunkt,
) -> Result<(), String> {
    if verwechselt(port, gemeldet) {
        speicher::markierung(daten, VERWECHSLUNG)?;
        return Err(GRUND.into());
    }
    let Some(lauf) = lauf else { return Ok(()) };
    let _sperre = speicher::sperren(daten)?;
    let ziel = daten.join(datei(port)?);
    if lauf.port != port
        || speicher::verwechslung(daten)? != Some(lauf.vorfall)
        || speicher::lesen(&ziel)?.as_deref() != Some(&format!("{}offen\n", lauf.kopf()))
    {
        return Err("Der Gateway-Versuch gehört nicht mehr zum aktuellen Halt.".into());
    }
    let erwartet = kontoabdruck(daten, port)?;
    if lauf.kontoabdruck != erwartet
        || !matches!(gemeldet, [konto] if portkonto(daten, port, konto)? == erwartet)
    {
        speicher::schreiben(&ziel, "ungültig\n")?;
        return Err("Das Gateway meldet nicht genau das eingerichtete Konto.".into());
    }
    speicher::schreiben(&ziel, &format!("{}ok;{zeit}\n", lauf.kopf()))
}

pub(super) fn beleg(
    daten: &Path,
    vorfall: u64,
    zuletzt: u64,
    port: u16,
    jetzt: Zeitpunkt,
) -> Result<Option<String>, String> {
    let Some(text) = speicher::lesen(&daten.join(datei(port)?))? else {
        return Ok(None);
    };
    let Some(zeile) = text.strip_suffix('\n') else {
        return Ok(None);
    };
    let felder: Vec<_> = zeile.splitn(8, ';').collect();
    let &["haltprobe-v1", gen_nr, p, nr, konto, "ok", zeit] = felder.as_slice() else {
        return Ok(None);
    };
    if gen_nr == vorfall.to_string()
        && p == port.to_string()
        && speicher::nummer(nr).is_ok_and(|versuch| versuch > vorfall && versuch <= zuletzt)
        && konto == kontoabdruck(daten, port)?
        && Zeitpunkt::lies(zeit).is_some_and(|t| t <= jetzt)
    {
        return Ok(Some(text));
    }
    Ok(None)
}
