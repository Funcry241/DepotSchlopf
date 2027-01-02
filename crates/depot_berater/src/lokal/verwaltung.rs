use super::messung::VIER;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use depot_kern::json::{self, Json, zitiere};
use depot_kern::modelle::{LOKAL_GROSS as GROSS, LOKAL_KLEIN as KLEIN};

pub(super) mod qwen4;
pub(super) mod transfer;
#[cfg(any(windows, test))]
mod windows;

const AKTUELL: &str = "laufzeit";
const VORHER: &str = "vorige-laufzeit";
const ALIAS_A: &str = "depotschlopf-analyse:a";
const ALIAS_B: &str = "depotschlopf-analyse:b";

struct Modellstand<'a> {
    alias: &'a str,
    digest: &'a str,
    klasse: &'a str,
    quelle: &'a str,
}

impl<'a> Modellstand<'a> {
    fn lies(text: &'a str) -> Option<Self> {
        let mut felder = text.split(';');
        let alias = felder.next()?;
        let digest = felder.next()?;
        let klasse = felder.next()?;
        let quelle = felder.next()?;
        (felder.next().is_none()
            && matches!(alias, ALIAS_A | ALIAS_B)
            && vorgabe(klasse).ok()? == (quelle, digest))
            .then_some(Self {
                alias,
                digest,
                klasse,
                quelle,
            })
    }

    fn text(&self) -> String {
        format!(
            "{};{};{};{}",
            self.alias, self.digest, self.klasse, self.quelle
        )
    }
}

fn ordner(daten: &Path) -> PathBuf {
    daten.join("lokal").join("ollama")
}

fn lesen(daten: &Path, name: &str) -> Option<String> {
    let pfad = ordner(daten).join(name);
    let meta = fs::symlink_metadata(&pfad).ok()?;
    if !meta.is_file() || meta.len() > 200 {
        return None;
    }
    fs::read_to_string(pfad).ok()
}

fn speichern(daten: &Path, name: &str, text: &str) -> io::Result<()> {
    let ziel = ordner(daten);
    fs::create_dir_all(&ziel)?;
    let temp = ziel.join(format!("{name}.neu"));
    let mut f = fs::File::create(&temp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    depot_journal::dateiersatz::ersetze(&temp, ziel.join(name))
}

pub(super) fn version(tag: &str) -> Option<(u32, u32, u32)> {
    let mut felder = tag.strip_prefix('v')?.split('.');
    let zahlen = (
        felder.next()?.parse().ok()?,
        felder.next()?.parse().ok()?,
        felder.next()?.parse().ok()?,
    );
    if felder.next().is_some() || tag != format!("v{}.{}.{}", zahlen.0, zahlen.1, zahlen.2) {
        return None;
    }
    Some(zahlen)
}

pub(super) fn programm(daten: &Path, tag: &str) -> Option<PathBuf> {
    version(tag)?;
    let laufzeit = ordner(daten).join(tag);
    let exe = laufzeit.join("ollama.exe");
    ["ollama.exe", "fertig"]
        .iter()
        .all(|n| fs::symlink_metadata(laufzeit.join(n)).is_ok_and(|m| m.is_file()))
        .then_some(exe)
}

#[cfg(any(windows, test))]
fn datei_hash(pfad: &Path) -> Result<String, &'static str> {
    use std::io::Read as _;

    let mut datei = fs::File::open(pfad).map_err(|_| "installation")?;
    let mut sha = depot_kern::abdruck::Sha256Abdruck::default();
    let mut puffer = [0; 8192];
    loop {
        let n = datei.read(&mut puffer).map_err(|_| "installation")?;
        if n == 0 {
            return Ok(sha.abschliessen());
        }
        sha.abschnitt(puffer.get(..n).ok_or("installation")?);
    }
}

#[cfg(windows)]
pub(super) fn geprueftes_programm(daten: &Path, tag: &str) -> Result<PathBuf, &'static str> {
    let exe = programm(daten, tag).ok_or("installation")?;
    let marker = exe.with_file_name("fertig");
    if !fs::symlink_metadata(&marker).is_ok_and(|m| m.is_file() && m.len() == 129) {
        return Err("integritaet");
    }
    let beleg = fs::read_to_string(marker).map_err(|_| "integritaet")?;
    let (archiv, erwartet) = beleg.split_once(';').ok_or("integritaet")?;
    if (tag == windows::STARTVERSION && archiv != windows::STARTHASH)
        || archiv.len() != 64
        || !archiv.bytes().all(|b| b.is_ascii_hexdigit())
        || datei_hash(&exe)? != erwartet
    {
        return Err("integritaet");
    }
    let root = ordner(daten).canonicalize().map_err(|_| "installation")?;
    let ziel = exe.canonicalize().map_err(|_| "installation")?;
    if ziel.parent().and_then(Path::parent) != Some(root.as_path()) {
        return Err("installation");
    }
    Ok(ziel)
}

fn bekannte_laufzeit(daten: &Path, name: &str) -> Option<String> {
    let tag = lesen(daten, name)?;
    programm(daten, &tag)?;
    Some(tag)
}

pub(super) fn runtime(daten: &Path) -> Result<String, &'static str> {
    #[cfg(not(windows))]
    let _ = daten;
    #[cfg(not(windows))]
    return Err("plattform");
    #[cfg(windows)]
    {
        let alt = bekannte_laufzeit(daten, AKTUELL).or_else(|| bekannte_laufzeit(daten, VORHER));
        let kandidat = match windows::bereitstellen(daten, alt.as_deref()) {
            Ok(Some(tag)) => tag,
            Ok(None) => alt.clone().ok_or("installation")?,
            Err(e) => alt.clone().ok_or(e)?,
        };
        let rueckfall = alt
            .filter(|v| v != &kandidat)
            .or_else(|| bekannte_laufzeit(daten, VORHER).filter(|v| v != &kandidat));
        Ok(format!(
            "{{\"laufzeit\":{},\"rueckfall\":{}}}",
            zitiere(&kandidat),
            zitiere(rueckfall.as_deref().unwrap_or_default())
        ))
    }
}

pub(super) fn aktivieren(daten: &Path, tag: &str) -> Result<String, &'static str> {
    programm(daten, tag).ok_or("installation")?;
    let alt = bekannte_laufzeit(daten, AKTUELL);
    if alt.as_deref() != Some(tag) {
        if let Some(alt) = alt {
            speichern(daten, VORHER, &alt).map_err(|_| "installation")?;
        }
        speichern(daten, AKTUELL, tag).map_err(|_| "installation")?;
    }
    #[cfg(windows)]
    windows::alte_laufzeiten(daten, tag, bekannte_laufzeit(daten, VORHER).as_deref());
    Ok("{}".into())
}

// Beim ersten Start kann Ollama noch seine lokale Modellablage öffnen.
// Nur die Vorbereitung erhält mehr Zeit. Verbindungsaufbau und Analyse bleiben begrenzt.
const MODELLZUGRIFF: std::time::Duration = std::time::Duration::from_secs(12);

fn bei_frist(fehler: &'static str, schritt: &'static str) -> &'static str {
    if fehler == "frist" { schritt } else { fehler }
}

fn modell_url(pfad: &str) -> Result<String, &'static str> {
    super::url(pfad).map_err(|e| bei_frist(e, "portfrist"))
}

fn lokaler_digest(name: &str) -> Result<Option<String>, &'static str> {
    let j = super::lesen(
        super::agent(MODELLZUGRIFF)
            .get(modell_url("/api/tags")?)
            .call(),
    )
    .map_err(|e| bei_frist(e, "listenfrist"))?;
    let eintraege = j.feld("models").and_then(Json::liste).ok_or("format")?;
    if j.doppelte_felder() || eintraege.iter().any(Json::doppelte_felder) {
        return Err("format");
    }
    let mut treffer = eintraege
        .iter()
        .filter(|e| e.feld("name").and_then(Json::text) == Some(name));
    let eintrag = treffer.next();
    if treffer.next().is_some()
        || eintrag
            .and_then(|e| e.feld("model"))
            .is_some_and(|m| m.text() != Some(name))
    {
        return Err("format");
    }
    Ok(eintrag
        .filter(|e| {
            !super::entfernt(e)
                && e.feld("details")
                    .filter(|d| !d.doppelte_felder())
                    .and_then(|d| d.feld("format"))
                    .and_then(Json::text)
                    == Some("gguf")
        })
        .and_then(|e| e.feld("digest"))
        .and_then(Json::text)
        .map(str::to_owned))
}

fn vorgabe(klasse: &str) -> Result<(&'static str, &'static str), &'static str> {
    match klasse {
        "vier" => Ok(VIER),
        "gross" => Ok(GROSS),
        "klein" => Ok(KLEIN),
        _ => Err("modell"),
    }
}

// Die geprüfte Vergleichsablage hat eigene Aliase. Der zuletzt geprüfte
// Stand in der normalen Ablage bleibt für den Rückfall erhalten.
fn modellstand(klasse: &str) -> &'static str {
    if klasse == "vier" {
        "aktives-modell-vier"
    } else {
        "aktives-modell"
    }
}

/// Lädt ein fehlendes Modell nur auf die Platte. Rechnet nicht auf der Karte.
pub(super) fn modell_holen(daten: &Path, klasse: &str) -> Result<String, &'static str> {
    let (quelle, digest) = vorgabe(klasse)?;
    let bestand = lesen(daten, modellstand(klasse));
    if let Some(m) = bestand.as_deref().and_then(Modellstand::lies)
        && m.klasse == klasse
        && lokaler_digest(m.alias)?.as_deref() == Some(digest)
    {
        // Gleiche Prüfungen wie in modell(). Nur eine neue Laufzeit benötigt
        // noch eine Kurzprobe im Analysefenster.
        let tag = std::env::var("DEPOTSCHLOPF_OLLAMA_VERSION").map_err(|_| "installation")?;
        if bekannte_laufzeit(daten, AKTUELL).as_deref() == Some(tag.as_str()) {
            return Ok(antwort(m.alias, quelle));
        }
        return Ok("{}".into());
    }
    if klasse == "vier" {
        // Kein automatischer Transfer in die Vergleichsablage.
        if lokaler_digest(quelle)?.as_deref() != Some(digest) {
            return Err("integritaet");
        }
        return Ok("{}".into());
    }
    if let Err(fehler) = herunterladen(daten, quelle, digest) {
        // Nur eine bereits verifizierte, passende Reserve darf die Kurzprobe erreichen.
        if !matches!(bestand.as_deref().and_then(Modellstand::lies), Some(m)
            if klasse != "vier" && m.klasse != "vier" && (klasse == "gross" || m.klasse == "klein")
                && lokaler_digest(m.alias)?.as_deref() == Some(m.digest))
        {
            return Err(fehler);
        }
    }
    Ok("{}".into())
}

/// Prüft und aktiviert ein bereits geladenes Modell. Lädt selbst nichts herunter.
pub(super) fn modell(daten: &Path, klasse: &str) -> Result<String, &'static str> {
    let (quelle, digest) = vorgabe(klasse)?;
    let bestand = lesen(daten, modellstand(klasse));
    // Eine fehlgeschlagene Abfrage belegt kein fehlendes Modell.
    let alt = match bestand.as_deref().and_then(Modellstand::lies) {
        Some(m) if lokaler_digest(m.alias)?.as_deref() == Some(m.digest) => Some(m),
        _ => None,
    };
    if let Some(modell) = &alt
        && modell.klasse == klasse
    {
        let tag = std::env::var("DEPOTSCHLOPF_OLLAMA_VERSION").map_err(|_| "installation")?;
        if bekannte_laufzeit(daten, AKTUELL).as_deref() != Some(tag.as_str()) {
            kurzprobe(modell)?;
        }
        return Ok(antwort(modell.alias, quelle));
    }
    let kandidat = Modellstand {
        // Auch bei einem unbekannten Modell die bisherige Seite bis zur
        // erfolgreichen Kurzprobe unangetastet lassen.
        alias: if bestand.as_deref().and_then(|s| s.split(';').next()) == Some(ALIAS_A) {
            ALIAS_B
        } else {
            ALIAS_A
        },
        digest,
        klasse,
        quelle,
    };
    match modell_bereitstellen(daten, &kandidat) {
        Ok(()) => Ok(antwort(kandidat.alias, quelle)),
        Err(fehler) => {
            if let Some(modell) = alt
                && klasse != "vier"
                && modell.klasse != "vier"
                && (klasse == "gross" || modell.klasse == "klein")
            {
                kurzprobe(&modell)?;
                Ok(antwort(modell.alias, modell.quelle))
            } else {
                Err(fehler)
            }
        }
    }
}

fn antwort(alias: &str, quelle: &str) -> String {
    format!(
        r#"{{"modell":{},"quelle":{},"gross":{}}}"#,
        zitiere(alias),
        zitiere(quelle),
        quelle == GROSS.0 || quelle == VIER.0
    )
}

fn herunterladen(daten: &Path, quelle: &str, digest: &str) -> Result<(), &'static str> {
    if lokaler_digest(quelle)?.as_deref() != Some(digest) {
        if lesen(daten, "modell-abgelehnt").as_deref() == Some(digest) {
            return Err("integritaet");
        }
        let payload = format!(
            r#"{{"model":{},"stream":true,"insecure":false}}"#,
            zitiere(quelle)
        );
        let r = super::agent(std::time::Duration::from_secs(60 * 60))
            .post(modell_url("/api/pull")?)
            .header("Content-Type", "application/json")
            .send(payload)
            .map_err(|e| bei_frist(super::fehler(&e), "downloadfrist"))?;
        if r.status().as_u16() != 200 {
            super::lesen(Ok(r))?;
            return Err("modell");
        }
        transfer::modell(r.into_body().into_reader())?;
        if lokaler_digest(quelle)?.as_deref() != Some(digest) {
            let _ = speichern(daten, "modell-abgelehnt", digest);
            return Err("integritaet");
        }
    }
    Ok(())
}

fn modell_bereitstellen(daten: &Path, kandidat: &Modellstand<'_>) -> Result<(), &'static str> {
    let (quelle, ziel, digest) = (kandidat.quelle, kandidat.alias, kandidat.digest);
    if lokaler_digest(quelle)?.as_deref() != Some(digest) {
        return Err("modell");
    }
    let copy = format!(
        r#"{{"source":{},"destination":{}}}"#,
        zitiere(quelle),
        zitiere(ziel)
    );
    let r = super::agent(MODELLZUGRIFF)
        .post(modell_url("/api/copy")?)
        .header("Content-Type", "application/json")
        .send(copy)
        .map_err(|e| bei_frist(super::fehler(&e), "kopierfrist"))?;
    if r.status().as_u16() != 200 || lokaler_digest(ziel)?.as_deref() != Some(digest) {
        return Err("modell");
    }
    kurzprobe(kandidat)?;
    speichern(daten, modellstand(kandidat.klasse), &kandidat.text()).map_err(|_| "installation")?;
    Ok(())
}

fn kurzprobe(modell: &Modellstand<'_>) -> Result<(), &'static str> {
    let probe = format!(
        "{{\"model\":{},\"stream\":false,\"think\":false,\"format\":\"json\",\"keep_alive\":0,\"options\":{{\"num_ctx\":2048,\"num_predict\":64}},\"messages\":[{{\"role\":\"user\",\"content\":\"Antworte nur mit {{\\\"bereit\\\":true}}.\"}}]}}",
        zitiere(modell.alias)
    );
    let j = super::lesen(
        super::agent(super::ANALYSE)
            .post(modell_url("/api/chat")?)
            .header("Content-Type", "application/json")
            .send(probe),
    )
    .map_err(|e| bei_frist(e, "probefrist"))?;
    if j.doppelte_felder()
        || j.feld("message").is_some_and(Json::doppelte_felder)
        || j.feld("model").and_then(Json::text) != Some(modell.alias)
    {
        return Err("modell");
    }
    let bereit = super::vollstaendige_antwort(&j)
        .and_then(|t| json::lies(t).ok())
        .filter(|inhalt| !inhalt.doppelte_felder())
        .and_then(|inhalt| inhalt.feld("bereit").and_then(Json::wahr));
    if bereit != Some(true) || lokaler_digest(modell.alias)?.as_deref() != Some(modell.digest) {
        return Err("modell");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vier_hat_einen_eigenen_geprueften_stand() {
        let alt = format!("{ALIAS_A};{};gross;{}", GROSS.1, GROSS.0);
        let neu = format!("{ALIAS_B};{};vier;{}", VIER.1, VIER.0);
        assert!(Modellstand::lies(&alt).is_some());
        assert!(Modellstand::lies(&neu).is_some());
        assert!(Modellstand::lies(&neu.replace(VIER.1, GROSS.1)).is_none());
        assert_ne!(modellstand("vier"), modellstand("gross"));
        assert!(antwort(ALIAS_B, VIER.0).contains(r#""gross":true"#));
    }
    #[test]
    fn versionen_sind_strikte_lokale_namen() {
        assert_eq!(version("v0.40.21"), Some((0, 40, 21)));
        for schlecht in ["../v0.40.21", "v0.40.21-rc", "v0.40.021", "v0.40.21/new"] {
            assert_eq!(version(schlecht), None);
        }
    }
}
