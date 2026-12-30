//! Haltgenerationen bleiben auch nach dem Aufheben erhalten. Jede Änderung ist mit
//! demselben Betriebssystem-Lock serialisiert; ein unterbrochenes Setzen bleibt gesperrt.
use super::{VERWECHSLUNG, ist_gesetzt};
use crate::datei::{kein_link_im_pfad, schreibe_atomar};
use std::fs::{self, File, OpenOptions};
use std::path::Path;

pub(super) const BEGONNEN: &str = "halt-wird-gesetzt-v1\n";

pub(crate) fn sperren(daten: &Path) -> Result<File, String> {
    let pfad = daten.join("haltverwaltung.lock");
    kein_link_im_pfad(&pfad).map_err(|_| "Haltverzeichnis nicht sicher lesbar")?;
    fs::create_dir_all(daten).map_err(|_| "Haltverzeichnis nicht verfügbar")?;
    ist_gesetzt(&pfad)?;
    let waechter = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(pfad)
        .map_err(|_| "Haltverwaltung nicht verfügbar")?;
    waechter
        .lock()
        .map_err(|_| "Haltverwaltung nicht sperrbar")?;
    Ok(waechter)
}

pub(super) fn lesen(pfad: &Path) -> Result<Option<String>, String> {
    if !ist_gesetzt(pfad)? {
        return Ok(None);
    }
    fs::read_to_string(pfad)
        .map(Some)
        .map_err(|_| "Haltbeleg ist nicht lesbar.".into())
}

pub(super) fn schreiben(pfad: &Path, text: &str) -> Result<(), String> {
    ist_gesetzt(pfad)?;
    schreibe_atomar(pfad, text.as_bytes())
        .map_err(|_| "Haltbeleg konnte nicht gesichert werden.".into())
}

pub(super) fn nummer(text: &str) -> Result<u64, String> {
    text.parse::<u64>()
        .ok()
        .filter(|n| *n > 0 && n.to_string() == text)
        .ok_or_else(|| "Ungültige Generation im Haltbeleg.".into())
}

pub(super) fn hoechste(daten: &Path) -> Result<Option<u64>, String> {
    lesen(&daten.join("halt-generation.txt"))?
        .map(|t| {
            t.strip_suffix('\n')
                .ok_or("Ungültiger Generationszähler.".into())
                .and_then(nummer)
        })
        .transpose()
}

pub(super) fn naechste(daten: &Path) -> Result<u64, String> {
    let pfad = daten.join("halt-generation.txt");
    let alt = hoechste(daten)?.unwrap_or_else(|| {
        // Der Zähler eines neu angelegten Datenordners beginnt in einem eigenen
        // Nummernbereich. Die Eindeutigkeit im Betrieb sichert das dauerhafte Hochzählen.
        use std::hash::{BuildHasher as _, RandomState};
        RandomState::new().hash_one(daten) >> 1
    });
    let neu = alt.checked_add(1).ok_or("Generationszähler erschöpft.")?;
    schreiben(&pfad, &format!("{neu}\n"))?;
    Ok(neu)
}

pub(super) fn echtpflicht(text: &str) -> bool {
    text.ends_with(";echt\n")
}

pub(super) fn beginnen(ziel: &Path, beginn: &str) -> Result<(), String> {
    use std::io::Write;
    let mut f = File::create_new(ziel).map_err(|_| "Halt konnte nicht beginnen.")?;
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    f.write_all(beginn.as_bytes())
        .and_then(|()| f.sync_all())
        .map_err(|_| "Halt unvollständig.")?;
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    crate::datei::verzeichnis_sync(ziel)
}

pub(super) fn neu(daten: &Path, name: &str) -> Result<u64, String> {
    neu_mit_einrichtung(daten, name, false)
}

pub(super) fn neu_mit_einrichtung(
    daten: &Path,
    name: &str,
    echt_wird_eingerichtet: bool,
) -> Result<u64, String> {
    let ziel = daten.join(name);
    let echt = name == VERWECHSLUNG
        && (echt_wird_eingerichtet
            || lesen(&ziel)?.is_some_and(|alt| echtpflicht(&alt))
            || !matches!(
                crate::bereich::Bereich::<crate::bereich::Echt>::laden(daten),
                Ok(None)
            ));
    // Auch nach einem Abbruch bleibt eine bereits belegte Verpflichtung für Echt erhalten.
    let zusatz = if echt { ";echt" } else { "" };
    // Bereits der erste Verzeichniseintrag sperrt. Auch ein Fehler beim
    // Anlegen der atomaren Zwischendatei darf keinen freien Bereich hinterlassen.
    let beginn = format!("halt-wird-gesetzt-v1{zusatz}\n");
    if ist_gesetzt(&ziel)? {
        schreiben(&ziel, &beginn)?;
    } else {
        beginnen(&ziel, &beginn)?;
    }
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    let nr = naechste(daten)?;
    schreiben(&ziel, &format!("halt-v1;{name};{nr}{zusatz}\n"))?;
    Ok(nr)
}

pub(super) fn generation(name: &str, text: &str) -> Result<Option<u64>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    let zeile = text
        .strip_suffix('\n')
        .ok_or("Der Haltbeleg ist unvollständig.")?;
    let zeile = if name == VERWECHSLUNG {
        zeile.strip_suffix(";echt").unwrap_or(zeile)
    } else {
        zeile
    };
    if zeile == "halt-wird-gesetzt-v1" {
        return Ok(None);
    }
    let rest = zeile
        .strip_prefix("halt-v1;")
        .and_then(|r| r.split_once(';'));
    match rest {
        Some((art, nr)) if art == name => Ok(Some(nummer(nr)?)),
        _ => Err("Der Haltbeleg ist ungültig. Der Halt bleibt gesetzt.".into()),
    }
}

pub(super) fn verwechslung(daten: &Path) -> Result<Option<u64>, String> {
    lesen(&daten.join(VERWECHSLUNG))?
        .map(|t| generation(VERWECHSLUNG, &t))
        .transpose()
        .map(Option::flatten)
}

pub(super) fn markierung(daten: &Path, name: &str) -> Result<(), String> {
    let _waechter = sperren(daten)?;
    neu(daten, name).map(|_| ())
}
