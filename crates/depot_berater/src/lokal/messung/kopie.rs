//! Nur das festgelegte Modell lesen. Das Manifest zuletzt veröffentlichen.
use super::super::verwaltung::qwen4::bestandteile;
use super::{
    ALT, Ergebnis, Path,
    download::eingang::{ALT_PFAD as BASIS, V2_PFAD, meta, ordner},
    fs, prozess, schutz,
};
use depot_kern::abdruck::{Sha256Abdruck, sha256_hex};
use std::io::{Read as _, Write as _};
use std::time::{Duration, Instant};

const RESERVE: u64 = 5_000_000_000;

pub(super) fn bereit(daten: &Path, ziel: &Path, wache: &schutz::Wache<'_>) -> Ergebnis<()> {
    geprueft(daten, ziel, wache, ALT)
}

pub(super) fn kandidat(
    daten: &Path,
    ziel: &Path,
    wache: &schutz::Wache<'_>,
    eingang: bool,
) -> Ergebnis<()> {
    geprueft(daten, ziel, wache, (super::NEU, super::SHA))?;
    if eingang {
        let pfad = vorlage(ziel, super::NEU)?.ok_or("Qwen-4-Manifest fehlt")?;
        let bytes = fs::read(pfad).map_err(|_| "Qwen-4-Manifest fehlt")?;
        if sha256_hex(&bytes) != super::SHA {
            return Err("Qwen-4-Abdruck");
        }
        let teile = bestandteile(&bytes).ok_or("Manifest")?;
        let bytes = teile
            .iter()
            .try_fold(0_u64, |summe, (_, n)| summe.checked_add(*n))
            .ok_or("Paketgröße")?;
        let paket = super::super::verwaltung::qwen4::Paket {
            digest: super::SHA.into(),
            bytes,
            teile,
        };
        if !super::download::eingang::stand(ziel, &paket)?.1 {
            return Err("Download unvollständig");
        }
    }
    wache.pruefen(None)?;
    Ok(())
}

fn geprueft(
    daten: &Path,
    ziel: &Path,
    wache: &schutz::Wache<'_>,
    modell: (&str, &str),
) -> Ergebnis<()> {
    let mut zuletzt = Instant::now();
    let stopp = daten.join("lokale-ki/qwen4-abbruch");
    kopieren(
        &daten.join("lokal/modelle"),
        ziel,
        modell,
        prozess::platz(daten)?,
        &mut || {
            if stopp.try_exists().unwrap_or(true) {
                return Err("Kopie abgebrochen");
            }
            if zuletzt.elapsed() >= Duration::from_secs(5) {
                wache.pruefen(None)?;
                zuletzt = Instant::now();
            }
            Ok(())
        },
    )?;
    wache.pruefen(None)?;
    Ok(())
}

fn verzeichnis(p: &Path) -> Ergebnis<()> {
    if !meta(p)?.is_some_and(|m| m.is_dir()) {
        return Err("Modellordner fehlt");
    }
    Ok(())
}

// Wie Ollama zuerst V2 verwenden. Bei einer falschen V2-Datei nie auf den alten Namen ausweichen.
fn vorlage(root: &Path, modell: &str) -> Ergebnis<Option<std::path::PathBuf>> {
    let (name, tag) = modell.split_once(':').ok_or("Modellkennung")?;
    'baum: for basis in [V2_PFAD, BASIS] {
        let mut p = root.to_owned();
        for teil in basis.split('/').chain([name]) {
            p.push(teil);
            let Some(m) = meta(&p)? else { continue 'baum };
            if !m.is_dir() {
                return Err("Modellordner fehlt");
            }
        }
        p.push(tag);
        if let Some(m) = meta(&p)? {
            if !m.is_file() || m.len() > 65536 {
                return Err("Modellmanifest ungültig");
            }
            return Ok(Some(p));
        }
    }
    Ok(None)
}

fn kopieren(
    quelle: &Path,
    ziel: &Path,
    modell: (&str, &str),
    frei: u64,
    pruefen: &mut impl FnMut() -> Ergebnis<()>,
) -> Ergebnis<()> {
    let (name, tag) = modell.0.split_once(':').ok_or("Modellkennung")?;
    verzeichnis(&ziel.join("blobs"))?;
    let bestehend = vorlage(ziel, modell.0)?;
    let vorhanden = bestehend.is_some();
    let (alt, vorlage) = if let Some(p) = bestehend {
        (ziel, p)
    } else {
        if modell.0 == super::NEU {
            return Err("Qwen-4-Manifest fehlt");
        }
        verzeichnis(quelle)?;
        verzeichnis(&quelle.join("blobs"))?;
        (
            quelle,
            vorlage(quelle, modell.0)?.ok_or("Modellmanifest fehlt oder ist ungültig")?,
        )
    };
    let bytes = fs::read(&vorlage).map_err(|_| "Manifest nicht lesbar")?;
    if sha256_hex(&bytes) != modell.1 {
        return Err("Falscher Modellstand");
    }
    let teile = bestandteile(&bytes).ok_or("Ungültiges Manifest")?;
    let mut bedarf = if vorhanden { 0 } else { bytes.len() as u64 };
    for (datei, n) in &teile {
        if meta(&ziel.join("blobs").join(datei))?.is_none() {
            if vorhanden {
                return Err("Bestehende Testkopie unvollständig");
            }
            bedarf = bedarf.checked_add(*n).ok_or("Paket zu groß")?;
        }
    }
    if bedarf > 0 && frei.saturating_sub(RESERVE) < bedarf {
        eprintln!("{bedarf} Byte für die Kopie plus 5 GB Reserve nötig, {frei} Byte frei");
        return Err("Zu wenig Plattenplatz für Qwen 3.6");
    }
    // Auch nach einem Prozessabbruch darf Ollama keinen halben Modellnamen sehen.
    let temp = ziel.join(format!(".qwen36-{}.kopie", std::process::id()));
    let mut puffer = vec![0; 1024 * 1024];
    for (datei, n) in teile {
        let hash = datei.strip_prefix("sha256-").ok_or("Prüfsumme fehlt")?;
        datei_kopieren(
            &temp,
            &alt.join("blobs").join(&datei),
            &ziel.join("blobs").join(&datei),
            n,
            hash,
            &mut puffer,
            pruefen,
        )?;
    }
    pruefen()?;
    if !vorhanden {
        let mut pfad = ziel.to_owned();
        for teil in BASIS.split('/').chain([name]) {
            pfad.push(teil);
            ordner(&pfad)?;
        }
        let manifest = pfad.join(tag);
        datei_kopieren(
            &temp,
            &vorlage,
            &manifest,
            bytes.len() as u64,
            modell.1,
            &mut puffer,
            pruefen,
        )?;
    }
    Ok(())
}

fn datei_kopieren(
    temp: &Path,
    quelle: &Path,
    ziel: &Path,
    n: u64,
    hash: &str,
    puffer: &mut [u8],
    pruefen: &mut impl FnMut() -> Ergebnis<()>,
) -> Ergebnis<()> {
    if meta(ziel)?.is_some() {
        return kontrollieren(ziel, n, hash, puffer, pruefen);
    }
    let mut eingang = oeffnen(quelle, n)?;
    let mut ausgang = fs::File::create_new(temp).map_err(|_| "Temporäre Kopie nicht anlegbar")?;
    let ergebnis = (|| -> Ergebnis<()> {
        let mut rest = n;
        while rest > 0 {
            pruefen()?;
            let teil = puffer
                .get_mut(..usize::try_from(rest).unwrap_or(usize::MAX).min(1024 * 1024))
                .ok_or("Kopierpuffer")?;
            eingang
                .read_exact(teil)
                .map_err(|_| "Kopie abgebrochen · Lesefehler")?;
            ausgang
                .write_all(teil)
                .map_err(|_| "Kopie abgebrochen · Schreibfehler, freien Platz prüfen")?;
            rest = rest.saturating_sub(teil.len() as u64);
        }
        ausgang.sync_all().map_err(|_| "Kopie nicht gespeichert")?;
        Ok(())
    })();
    drop(ausgang);
    let ergebnis = ergebnis.and_then(|()| {
        kontrollieren(temp, n, hash, puffer, pruefen)?;
        pruefen()?;
        if meta(ziel)?.is_some() {
            return Err("Ziel inzwischen belegt");
        }
        fs::rename(temp, ziel).map_err(|_| "Kopie nicht übernommen")
    });
    if ergebnis.is_err() {
        fs::remove_file(temp)
            .map_err(|_| "Abbruch · temporäre Kopie konnte nicht entfernt werden")?;
    }
    ergebnis
}

fn oeffnen(p: &Path, n: u64) -> Ergebnis<fs::File> {
    if !meta(p)?.is_some_and(|m| m.is_file() && m.len() == n) {
        return Err("Modelldatei fehlt oder hat eine falsche Größe");
    }
    fs::File::open(p).map_err(|_| "Modelldatei nicht lesbar")
}

fn kontrollieren(
    p: &Path,
    n: u64,
    hash: &str,
    puffer: &mut [u8],
    pruefen: &mut impl FnMut() -> Ergebnis<()>,
) -> Ergebnis<()> {
    let mut f = oeffnen(p, n)?;
    let mut sha = Sha256Abdruck::default();
    loop {
        pruefen()?;
        let anzahl = f.read(puffer).map_err(|_| "Testkopie nicht lesbar")?;
        if anzahl == 0 {
            break;
        }
        sha.abschnitt(puffer.get(..anzahl).ok_or("Prüfpuffer")?);
    }
    if sha.abschliessen() != hash {
        return Err("Prüfsumme der Testkopie stimmt nicht");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn kopie_platz_abbruch_wiederholung_und_fremddaten() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("qwen-kopie-{}", std::process::id()));
        fs::create_dir(&root)?;
        let q = root.join("quelle");
        let z = root.join("test");
        let m = Path::new(BASIS).join("qwen3.6/27b-q4_K_M");
        for p in [&q, &z] {
            fs::create_dir_all(p.join(BASIS))?;
            fs::create_dir(p.join("blobs"))?;
        }
        fs::create_dir(q.join(BASIS).join("qwen3.6"))?;
        let config = sha256_hex(b"cfg");
        let modell = sha256_hex(b"gguf");
        let text = format!(
            r#"{{"schemaVersion":2,"config":{{"digest":"sha256:{config}","size":3}},"layers":[{{"digest":"sha256:{modell}","size":4,"mediaType":"application/vnd.ollama.image.model"}}]}}"#
        );
        let hash = sha256_hex(text.as_bytes());
        let blob = format!("blobs/sha256-{modell}");
        let gemeinsam = format!("blobs/sha256-{config}");
        fs::write(q.join(&m), &text)?;
        fs::write(q.join(&blob), "gguf")?;
        fs::write(z.join(&gemeinsam), "cfg")?;
        let versuch = |frei, stopp: &mut dyn FnMut() -> Ergebnis<()>| {
            kopieren(&q, &z, (ALT.0, &hash), frei, &mut || stopp())
        };
        let mut ok = || Ok(());
        assert_eq!(
            versuch(RESERVE, &mut ok),
            Err("Zu wenig Plattenplatz für Qwen 3.6")
        );
        assert!(!z.join(&blob).exists());
        assert_eq!(
            versuch(u64::MAX, &mut || {
                if z.join(format!(".qwen36-{}.kopie", std::process::id()))
                    .exists()
                {
                    Err("Abbruch")
                } else {
                    Ok(())
                }
            }),
            Err("Abbruch")
        );
        assert_eq!(fs::read_dir(&z)?.count(), 2);
        assert_eq!(fs::read_dir(z.join("blobs"))?.count(), 1);
        assert!(!z.join(&m).exists());
        fs::write(q.join(&m), "falsch")?;
        assert_eq!(versuch(u64::MAX, &mut ok), Err("Falscher Modellstand"));
        fs::write(q.join(&m), &text)?;
        fs::write(q.join(&blob), "oops")?;
        assert_eq!(
            versuch(u64::MAX, &mut ok),
            Err("Prüfsumme der Testkopie stimmt nicht")
        );
        assert!(!z.join(&m).exists());
        fs::write(q.join(&blob), "gguf")?;
        let v2 = q.join(V2_PFAD).join("qwen3.6");
        fs::create_dir_all(&v2)?;
        let original = v2.join("27b-q4_K_M");
        fs::write(&original, "falsch")?;
        assert_eq!(versuch(u64::MAX, &mut ok), Err("Falscher Modellstand"));
        fs::write(&original, &text)?;
        fs::write(q.join(&m), "Kompatibilitätsvermerk")?;
        assert_eq!(versuch(u64::MAX, &mut ok), Ok(()));
        assert_eq!(fs::read_to_string(z.join(&m))?, text);
        assert_eq!(versuch(0, &mut ok), Ok(()));
        fs::write(z.join(&blob), "alt!")?;
        assert!(versuch(u64::MAX, &mut ok).is_err());
        assert_eq!(fs::read(z.join(&blob))?, b"alt!");
        assert_eq!(fs::read(q.join(&blob))?, b"gguf");
        assert_eq!(fs::read(z.join(gemeinsam))?, b"cfg");
        assert_eq!(fs::read_to_string(q.join(m))?, "Kompatibilitätsvermerk");
        assert_eq!(fs::read_to_string(original)?, text);
        fs::remove_dir_all(root)
    }
}
