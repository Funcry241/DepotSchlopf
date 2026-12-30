use super::{DATEI, Datum, FEHLER, Liste, MAX, laden, sha256_hex, text, zuordnung};
use crate::datei::kein_link_im_pfad;
use std::{
    fs::{self, OpenOptions},
    io::{Read as _, Write as _},
    path::Path,
};

pub(super) fn lesen(p: &Path, max: usize) -> Result<Vec<u8>, String> {
    kein_link_im_pfad(p).map_err(|_| FEHLER)?;
    let m = fs::symlink_metadata(p).map_err(|_| FEHLER)?;
    if !m.is_file() || m.len() > max as u64 {
        return Err(FEHLER.into());
    }
    let mut bytes = Vec::new();
    fs::File::open(p)
        .and_then(|f| {
            f.take((max as u64).saturating_add(1))
                .read_to_end(&mut bytes)
        })
        .map_err(|_| FEHLER)?;
    if bytes.len() as u64 != m.len() {
        return Err(FEHLER.into());
    }
    Ok(bytes)
}

pub(super) fn bestand(daten: &Path) -> Result<Liste, String> {
    let p = daten.join(DATEI);
    kein_link_im_pfad(&p).map_err(|_| FEHLER)?;
    if !p.try_exists().map_err(|_| FEHLER)? {
        return Ok(Liste::new());
    }
    Ok(laden(&lesen(&p, MAX)?)?)
}

fn kontrolliere(daten: &Path, weg: &str, liste: &Liste) -> Result<(), String> {
    let start = format!("papier/bewaehrung/{weg}/start.fix");
    kein_link_im_pfad(&daten.join(&start)).map_err(|_| FEHLER)?;
    if !liste.contains_key(&start) && daten.join(&start).try_exists().map_err(|_| FEHLER)? {
        return Err(format!("kein Soll für {start}"));
    }
    for (pfad, (_, hash)) in liste {
        if zuordnung(pfad).is_some_and(|x| x.0 == weg) {
            let bytes = lesen(&daten.join(pfad), super::b64::grenze(pfad))
                .map_err(|_| format!("fehlt oder unlesbar {pfad}"))?;
            if let Some(("S4", _, ende @ ("txt" | "ausfall"))) = zuordnung(pfad) {
                super::ausfall::eindeutig(daten, liste, ende, liste.get(pfad).ok_or(FEHLER)?.0)?;
            }
            if pfad == "papier/bewaehrung/S4/start.fix" {
                super::abendquellen(liste, &bytes)?;
            }
            if sha256_hex(&bytes) != *hash {
                return Err(format!("abweichend {pfad}"));
            }
        }
    }
    Ok(())
}

/// Vor dem Schreiber und im lesenden Bericht, auch bei verschwundenem Ordner.
pub fn pruefe(daten: &Path, weg: &str) -> Result<(), String> {
    if !super::WEGE.contains(&weg) {
        return Err(FEHLER.into());
    }
    let liste = bestand(daten)?;
    kontrolliere(daten, weg, &liste)?;
    for name in liste.keys() {
        if zuordnung(name).is_some_and(|x| x.0 == weg && x.2 != "start")
            // Eine begonnene Abendprobe darf ohne Ergebnis enden. Gebundene Dateien bleiben Pflicht.
            && let Some(paar) = super::partner(name)
            && !liste.contains_key(&paar)
        {
            return Err(format!("fehlt {paar}"));
        }
    }
    Ok(())
}

fn ergaenze(liste: &mut Liste, pfad: &str, tag: Datum, bytes: &[u8]) -> Result<(), String> {
    let (_, datum, _) = zuordnung(pfad).ok_or(FEHLER)?;
    if !super::stichtag(pfad, datum, tag) {
        return Err(FEHLER.into());
    }
    let neu = (tag, sha256_hex(bytes));
    if liste.get(pfad).is_some_and(|alt| *alt != neu) {
        return Err(format!("abweichend {pfad}"));
    }
    liste.insert(pfad.into(), neu);
    Ok(())
}

/// Das Soll vor der Nutzdatei veröffentlichen. Ein Abbruch hinterlässt damit
/// eine sichtbare Lücke. Nie eine vorhandene Zeile reparieren oder nachtragen.
pub fn binde(
    daten: &Path,
    pfad: &str,
    tag: Datum,
    wert: &str,
    quellen: &[(String, Datum, String)],
) -> Result<(), String> {
    if super::b64::name(pfad).is_some() {
        return Err(FEHLER.into());
    }
    let (weg, datum, ende) = zuordnung(pfad).ok_or(FEHLER)?;
    let ziel = daten.join(pfad);
    let lock = daten.join("lernstand.lock");
    kein_link_im_pfad(&lock).map_err(|_| FEHLER)?;
    kein_link_im_pfad(&ziel).map_err(|_| FEHLER)?;
    let sperre = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock)
        .map_err(|_| FEHLER)?;
    sperre.lock().map_err(|_| "Lernstand in Arbeit")?;
    let mut liste = bestand(daten)?;
    kontrolliere(daten, weg, &liste)?;
    if ziel.try_exists().map_err(|_| FEHLER)? || liste.contains_key(pfad) {
        return Err(FEHLER.into());
    }
    if weg == "S4" && ende == "netto" {
        let roh = format!("papier/bewaehrung/S4/{tag}.roh");
        if !liste.contains_key(&roh) && daten.join(&roh).try_exists().map_err(|_| FEHLER)? {
            return Err(format!("kein Soll für {roh}"));
        }
    }
    if weg == "S4" && ende == "fix" && datum != "start" {
        let start = lesen(&daten.join("papier/bewaehrung/S4/start.fix"), 131_072)?;
        if std::str::from_utf8(&start)
            .map_err(|_| FEHLER)?
            .contains(" S4-v1:")
            && !liste.contains_key(&format!("papier/bewaehrung/S4/{tag}.plan"))
        {
            return Err("S4-Abendplan ohne vorherige Bindung".into());
        }
    }
    if matches!(ende, "ausfall" | "txt") {
        super::ausfall::eindeutig(daten, &liste, ende, tag)?;
        if ende == "ausfall" {
            let hash = &liste
                .get(&format!("lokale-ki/s4-{tag}.start"))
                .ok_or(FEHLER)?
                .1;
            super::ausfall::grund(wert, tag, hash).ok_or(FEHLER)?;
        }
    }
    for (name, datum, inhalt) in quellen {
        // Ein Abbruch darf niemals beim Einlesen eines fremden Plans nachgebunden werden.
        if matches!(zuordnung(name), Some(("S4", _, "ausfall"))) && !liste.contains_key(name) {
            return Err(FEHLER.into());
        }
        if zuordnung(name).is_none_or(|x| x.0 != weg)
            || lesen(&daten.join(name), super::b64::grenze(name))? != inhalt.as_bytes()
        {
            return Err(FEHLER.into());
        }
        ergaenze(&mut liste, name, *datum, inhalt.as_bytes())?;
    }
    let zeile = format!("{wert}\n");
    ergaenze(&mut liste, pfad, tag, zeile.as_bytes())?;
    let soll = text(&liste);
    if soll.len() > MAX || zeile.len() > 131_072 {
        return Err(FEHLER.into());
    }
    let tmp = daten.join("lernstand-soll.txt.tmp");
    let schreibe = |p: &Path, inhalt: &str| -> std::io::Result<()> {
        let mut f = OpenOptions::new().create_new(true).write(true).open(p)?;
        f.write_all(inhalt.as_bytes())?;
        f.sync_all()
    };
    schreibe(&tmp, &soll)
        .and_then(|()| crate::dateiersatz::ersetze(tmp, daten.join(DATEI)))
        .map_err(|_| FEHLER)?;
    schreibe(&ziel, &zeile).map_err(|_| format!("fehlt {pfad}"))
}

/// Nach dem Einsammeln auch einen Wechsel zwischen zwei Lesevorgängen erkennen.
/// Eine Änderung nach dieser Prüfung gehört zum nächsten Stand.
pub fn sicherungsanzeige(
    daten: &Path,
    stand: &std::collections::BTreeMap<String, Vec<u8>>,
) -> String {
    let befund = super::anzeige(stand);
    if befund.starts_with("unvollständig") {
        return befund;
    }
    let Ok(liste) = bestand(daten) else {
        return format!("unvollständig · {FEHLER}");
    };
    if liste.is_empty() == stand.contains_key(DATEI)
        || !liste.is_empty() && stand.get(DATEI).map(Vec::as_slice) != Some(text(&liste).as_bytes())
    {
        return "unvollständig · Sollbestand während der Sicherung geändert".into();
    }
    for (pfad, (_, hash)) in liste {
        if !lesen(&daten.join(&pfad), super::b64::grenze(&pfad))
            .is_ok_and(|bytes| sha256_hex(&bytes) == hash)
        {
            return format!("unvollständig · während der Sicherung geändert {pfad}");
        }
    }
    befund
}
