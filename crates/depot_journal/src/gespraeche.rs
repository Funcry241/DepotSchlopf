//! Lokale Gesprächsansicht. Das Protokoll ist von Journal und Abrechnung getrennt.
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use depot_kern::json::{self, Json, zitiere};
use depot_kern::{BeraterId, Cent, Datum, Zeitpunkt};

pub const LAUF_ENV: &str = "DEPOT_GESPRAECH_LAUF";
const SCHREIBSPERRE: &str = ".schreibsperre";
const MAX_DATEI: u64 = 8 * 1024 * 1024;
const MAX_ZEILE: usize = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheToken {
    pub geschrieben: u64,
    pub gelesen: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gespraech {
    pub zeit: Zeitpunkt,
    pub lauf: String,
    pub wer: String,
    pub rolle: String,
    pub modell: String,
    pub zweck: String,
    pub ergebnis: String,
    pub http: Option<u16>,
    pub token_ein: Option<u64>,
    pub token_aus: Option<u64>,
    pub cache: Option<CacheToken>,
    pub buchung: Option<usize>,
    pub schlopfmodell: Option<Zeitpunkt>,
    pub kosten_cent: Option<u64>,
    pub system: Option<String>,
    pub frage: Option<String>,
    pub antwort: Option<String>,
    pub fehler: Option<String>,
}

fn zahl(n: Option<impl ToString>) -> String {
    n.map_or_else(|| "null".into(), |n| n.to_string())
}

fn text(t: Option<&str>) -> String {
    t.map_or_else(|| "null".into(), zitiere)
}

pub const GEMINI_ZWECK: &str = "nachrichten-vorsortieren";
pub const GEMINI_VORLAUF_VERFALLEN: &str =
    "Gemini-Vorlauf verfallen. Das Zeitfenster vor der Papierberatung ist geschlossen.";
pub const GEMINI_FOLGE_VERFALLEN: &str =
    "Gemini-Folgeversuch verfallen. Nachrichtenstand geändert oder Papierlauf begonnen.";

impl Gespraech {
    /// Ohne tatsächlichen Versand bleibt dieser Eintrag eine ausgelassene Anfrage.
    pub fn gemini_vorlauf(zeit: Zeitpunkt, lauf: &str) -> Self {
        Self {
            zeit,
            lauf: lauf.into(),
            wer: depot_kern::gemini::DIENST.into(),
            rolle: "zusatz".into(),
            modell: depot_kern::gemini::MODELL.into(),
            zweck: GEMINI_ZWECK.into(),
            ergebnis: "uebersprungen".into(),
            http: None,
            token_ein: None,
            token_aus: None,
            cache: None,
            buchung: None,
            schlopfmodell: None,
            kosten_cent: None,
            system: None,
            frage: None,
            antwort: None,
            fehler: None,
        }
    }

    fn zeile(&self) -> String {
        format!(
            "{{\"v\":1,\"zeit\":{},\"lauf\":{},\"wer\":{},\"rolle\":{},\"modell\":{},\"zweck\":{},\"ergebnis\":{},\"http\":{},\"token_ein\":{},\"token_aus\":{},\"cache_geschrieben\":{},\"cache_gelesen\":{},\"buchung\":{},\"schlopfmodell\":{},\"kosten_cent\":{},\"system\":{},\"frage\":{},\"antwort\":{},\"fehler\":{}}}",
            zitiere(&self.zeit.to_string()),
            zitiere(&self.lauf),
            zitiere(&self.wer),
            zitiere(&self.rolle),
            zitiere(&self.modell),
            zitiere(&self.zweck),
            zitiere(&self.ergebnis),
            zahl(self.http),
            zahl(self.token_ein),
            zahl(self.token_aus),
            zahl(self.cache.map(|c| c.geschrieben)),
            zahl(self.cache.map(|c| c.gelesen)),
            zahl(self.buchung),
            zahl(self.schlopfmodell.map(Zeitpunkt::sekunden)),
            zahl(self.kosten_cent),
            text(self.system.as_deref()),
            text(self.frage.as_deref()),
            text(self.antwort.as_deref()),
            text(self.fehler.as_deref())
        )
    }

    fn lies(zeile: &str) -> Option<Self> {
        let j = json::lies(zeile).ok()?;
        if j.doppelte_felder() || j.feld("v")?.ganz()? != 1 {
            return None;
        }
        let t = |name| j.feld(name)?.text();
        let optional = |name| match j.feld(name)? {
            Json::Null => Some(None),
            wert => Some(Some(wert.text()?.to_owned())),
        };
        let n = |name| match j.feld(name)? {
            Json::Null => Some(None),
            wert => Some(Some(wert.anzahl()?)),
        };
        let cache_zahl = |name| match j.feld(name) {
            None | Some(Json::Null) => Some(None),
            Some(wert) => Some(Some(wert.anzahl()?)),
        };
        let cache = match (
            cache_zahl("cache_geschrieben")?,
            cache_zahl("cache_gelesen")?,
        ) {
            (Some(geschrieben), Some(gelesen)) => Some(CacheToken {
                geschrieben,
                gelesen,
            }),
            (None, None) => None,
            _ => return None,
        };
        let rolle = t("rolle")?;
        if !matches!(rolle, "haupt" | "zusatz") {
            return None;
        }
        Some(Self {
            zeit: Zeitpunkt::lies(t("zeit")?)?,
            lauf: t("lauf")?.into(),
            wer: t("wer")?.into(),
            rolle: rolle.into(),
            modell: t("modell")?.into(),
            zweck: t("zweck")?.into(),
            ergebnis: t("ergebnis")?.into(),
            http: match n("http")? {
                Some(http) => Some(u16::try_from(http).ok()?),
                None => None,
            },
            token_ein: n("token_ein")?,
            token_aus: n("token_aus")?,
            cache,
            buchung: match j.feld("buchung") {
                None | Some(Json::Null) => None,
                Some(wert) => Some(usize::try_from(wert.anzahl()?).ok()?),
            },
            schlopfmodell: match j.feld("schlopfmodell") {
                None | Some(Json::Null) => None,
                Some(wert) => Some(Zeitpunkt::aus_sekunden(wert.ganz()?)?),
            },
            kosten_cent: n("kosten_cent")?,
            system: optional("system")?,
            frage: optional("frage")?,
            antwort: optional("antwort")?,
            fehler: optional("fehler")?,
        })
    }
}

fn ordner(daten: &Path) -> PathBuf {
    daten.join("gespraeche")
}

fn datei(daten: &Path, tag: Datum) -> PathBuf {
    ordner(daten).join(format!("{tag}.jsonl"))
}

fn verzeichnis(daten: &Path) -> io::Result<()> {
    let info = fs::symlink_metadata(ordner(daten))?;
    if info.is_dir() {
        Ok(())
    } else {
        Err(io::Error::other(
            "Gesprächsordner ist kein reguläres Verzeichnis",
        ))
    }
}

/// Der Aufrufer prüft Gesprächsinhalte vor dem Speichern auf Zugangsdaten.
pub fn anhaengen(daten: &Path, e: &Gespraech) -> io::Result<()> {
    let (tag, ..) = e
        .zeit
        .in_frankfurt()
        .ok_or_else(|| io::Error::other("Datum fehlt"))?;
    match fs::create_dir(ordner(daten)) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => verzeichnis(daten)?,
        Err(e) => return Err(e),
    }
    // Gemini und die Hauptberater teilen die Tagesdatei. Nur eine kurze Kollision
    // beim Anhängen abwarten. Die Sperre bleibt außerhalb aller Anbieteraufrufe.
    let mut versuche = 0..5;
    let _sperre = loop {
        match sperre_schreiber(daten) {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && versuche.next().is_some() => {
                std::thread::sleep(Duration::from_millis(10));
            }
            ergebnis => break ergebnis?,
        }
    };
    let pfad = datei(daten, tag);
    if let Ok(info) = fs::symlink_metadata(&pfad)
        && !info.is_file()
    {
        return Err(io::Error::other("Gesprächsdatei ist keine reguläre Datei"));
    }
    let zeile = e.zeile();
    if zeile.len() > MAX_ZEILE {
        return Err(io::Error::other("Gesprächseintrag zu groß"));
    }
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(pfad)?;
    // Ein vorheriger abgebrochener Schreibvorgang darf die nächste Zeile nicht verschlucken.
    let bisher = vollstaendiger_anhang(&mut f)?;
    let zeile = format!("{zeile}\n");
    let groesse = u64::try_from(zeile.len()).map_err(io::Error::other)?;
    if bisher.saturating_add(groesse) > MAX_DATEI {
        return Err(io::Error::other("Gesprächsdatei zu groß"));
    }
    f.write_all(zeile.as_bytes())
}

struct Schreibsperre(File);

impl Drop for Schreibsperre {
    fn drop(&mut self) {
        // Ein parallel gestarteter Prozess kann die Dateireferenz bis zum exec behalten.
        let _ = self.0.unlock();
    }
}

fn sperre_schreiber(daten: &Path) -> io::Result<Schreibsperre> {
    let pfad = ordner(daten).join(SCHREIBSPERRE);
    if let Ok(info) = fs::symlink_metadata(&pfad)
        && !info.is_file()
    {
        return Err(io::Error::other("Gesprächssperre ist keine reguläre Datei"));
    }
    let sperrdatei = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(pfad)?;
    sperrdatei.try_lock().map_err(io::Error::from)?;
    Ok(Schreibsperre(sperrdatei))
}

fn vollstaendige_laenge(bytes: &[u8]) -> usize {
    bytes
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |i| i.saturating_add(1))
}

fn vollstaendiger_anhang(f: &mut File) -> io::Result<u64> {
    let groesse = f.metadata()?.len();
    if groesse > MAX_DATEI {
        return Err(io::Error::other("Gesprächsdatei zu groß"));
    }
    if groesse == 0 {
        return Ok(0);
    }
    f.seek(SeekFrom::End(-1))?;
    let mut ende = [0];
    f.read_exact(&mut ende)?;
    if ende == *b"\n" {
        return Ok(groesse);
    }
    f.rewind()?;
    let mut bytes = Vec::new();
    f.take(MAX_DATEI).read_to_end(&mut bytes)?;
    let laenge = u64::try_from(vollstaendige_laenge(&bytes)).map_err(io::Error::other)?;
    f.set_len(laenge)?;
    f.seek(SeekFrom::Start(laenge))?;
    Ok(laenge)
}

/// Beträge in Buchungsreihenfolge aus dem bestätigten KI-Kassenbuch.
pub fn gebuchte_kosten(daten: &Path) -> Result<Vec<(BeraterId, Cent)>, crate::JournalFehler> {
    crate::Journal::pruefe_lesend(&daten.join("journal.txt"), |stand| {
        stand
            .ki()
            .buchungen()
            .iter()
            .map(|b| (b.berater, b.reserviert))
            .collect()
    })
}

fn oeffnen(daten: &Path, tag: Datum) -> io::Result<Option<File>> {
    let oeffnen = || {
        verzeichnis(daten)?;
        let pfad = datei(daten, tag);
        if !fs::symlink_metadata(&pfad)?.is_file() {
            return Err(io::Error::other("Gesprächsdatei ist keine reguläre Datei"));
        }
        File::open(pfad)
    };
    match oeffnen() {
        Ok(f) => Ok(Some(f)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn tagesdatei(daten: &Path, tag: Datum) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(handle) = oeffnen(daten, tag)? {
        handle.take(MAX_DATEI).read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

pub fn lesen(daten: &Path, tag: Datum) -> io::Result<(Vec<Gespraech>, usize)> {
    Ok(aus_bytes(&tagesdatei(daten, tag)?, tag))
}

/// Nur die Gesprächsanzeige eines Dienstes. Keine Buchungs- oder Journalbelege.
/// Vor jeder Wiederverwendung den tatsächlichen Dateiinhalt prüfen, auch bei
/// unverändertem Zeitstempel und gleicher Länge.
#[derive(Default)]
pub struct Anzeigecache {
    tage: Mutex<BTreeMap<Datum, Tagesstand>>,
}

struct Tagesstand {
    abdruck: String,
    groesse: usize,
    eintraege: Arc<[Gespraech]>,
    fehler: usize,
}

impl std::fmt::Debug for Anzeigecache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Anzeigecache").finish_non_exhaustive()
    }
}

impl Anzeigecache {
    /// Dateireihenfolge für „Letzter Lauf heute“ erhalten. Lesefehler dürfen
    /// niemals ein früheres Ergebnis liefern. Keine Sperre beim Lesen oder Parsen.
    pub fn lesen(&self, daten: &Path, tag: Datum) -> io::Result<(Arc<[Gespraech]>, usize)> {
        let speicher = || self.tage.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = match tagesdatei(daten, tag) {
            Ok(b) if !b.is_empty() => b,
            leer => {
                speicher().remove(&tag);
                return leer.map(|_| (Arc::from([]), 0));
            }
        };
        let abdruck = depot_kern::abdruck::sha256_hex(&bytes);
        if let Some(alt) = speicher().get(&tag)
            && alt.abdruck == abdruck
        {
            return Ok((Arc::clone(&alt.eintraege), alt.fehler));
        }
        let (mut eintraege, fehler) = aus_bytes(&bytes, tag);
        for e in &mut eintraege {
            e.system = None;
        }
        let eintraege: Arc<[Gespraech]> = eintraege.into();
        let mut tage = speicher();
        tage.insert(
            tag,
            Tagesstand {
                abdruck,
                groesse: bytes.len(),
                eintraege: Arc::clone(&eintraege),
                fehler,
            },
        );
        // Höchstens die sieben neuesten Tage und insgesamt 8 MiB Quelldaten.
        while tage.len() > 7 || tage.values().map(|t| t.groesse).sum::<usize>() > 8 * 1024 * 1024 {
            tage.pop_first();
        }
        Ok((eintraege, fehler))
    }
}

/// Liest eine ganze Tagesdatei aus einem über mehrere Tage geteilten Budget.
pub fn lesen_begrenzt(
    daten: &Path,
    tag: Datum,
    lesebudget: &mut u64,
) -> io::Result<Option<(Vec<Gespraech>, usize)>> {
    let Some(mut handle) = oeffnen(daten, tag)? else {
        return Ok(None);
    };
    let grenze = (*lesebudget).min(MAX_DATEI);
    let zu_gross = || io::Error::other("Lesegrenze der Gesprächsdatei überschritten");
    if handle.metadata()?.len() > grenze {
        return Err(zu_gross());
    }
    let mut bytes = Vec::new();
    let gelesen = (&mut handle).take(grenze).read_to_end(&mut bytes);
    let laenge = u64::try_from(bytes.len()).map_err(io::Error::other)?;
    *lesebudget = lesebudget.saturating_sub(laenge);
    gelesen?;
    if laenge == grenze && handle.metadata()?.len() > grenze {
        return Err(zu_gross());
    }
    Ok(Some(aus_bytes(&bytes, tag)))
}

fn aus_bytes(bytes: &[u8], tag: Datum) -> (Vec<Gespraech>, usize) {
    let (bytes, _) = bytes.split_at(vollstaendige_laenge(bytes));
    let mut eintraege = Vec::new();
    let mut fehler = 0_usize;
    for zeile in bytes.split(|b| *b == b'\n').filter(|z| !z.is_empty()) {
        match std::str::from_utf8(zeile).ok().and_then(Gespraech::lies) {
            Some(e) if e.zeit.in_frankfurt().is_some_and(|(d, ..)| d == tag) => eintraege.push(e),
            _ => fehler = fehler.saturating_add(1),
        }
    }
    (eintraege, fehler)
}

pub fn aufraeumen(daten: &Path, heute: Datum) -> io::Result<()> {
    match verzeichnis(daten) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        r => r?,
    }
    let grenze = heute
        .plus_tage(-90)
        .ok_or_else(|| io::Error::other("Datum fehlt"))?;
    let mut fehler = None;
    for eintrag in fs::read_dir(ordner(daten))? {
        let eintrag = eintrag?;
        let name = eintrag.file_name();
        let tag = name
            .to_str()
            .and_then(|n| n.strip_suffix(".jsonl"))
            .and_then(Datum::lies);
        if tag.is_some_and(|d| d < grenze)
            && eintrag.file_type()?.is_file()
            && let Err(e) = fs::remove_file(eintrag.path())
        {
            fehler = Some(e);
        }
    }
    fehler.map_or(Ok(()), Err)
}

pub fn gemini_pfad(daten: &Path) -> PathBuf {
    daten.join("gemini.txt")
}

pub fn gemini_aktiv(daten: &Path) -> bool {
    fs::read_to_string(gemini_pfad(daten)).is_ok_and(|text| text == "gratisprojekt=ja\n")
}

pub fn gemini_kontingent(daten: &Path, tag: Datum) -> PathBuf {
    daten.join(format!("gemini-{tag}.kontingent"))
}

/// Ausstehender einmaliger Folgeversuch aus dem dauerhaft gezählten Kontingent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeminiWiederholung {
    pub faellig: Zeitpunkt,
    pub digest: String,
    pub vorrang: bool,
}

impl GeminiWiederholung {
    pub fn text(&self) -> String {
        format!(
            "wiederholung;{};{};{}",
            self.faellig.sekunden(),
            self.digest,
            self.vorrang
        )
    }

    pub fn lies(zeile: &str) -> Option<Self> {
        let mut f = zeile.strip_prefix("wiederholung;")?.split(';');
        let faellig = Zeitpunkt::aus_sekunden(f.next()?.parse().ok()?)?;
        let digest = f.next()?.to_owned();
        let vorrang = f.next()?.parse().ok()?;
        (f.next().is_none() && gemini_digest(&digest)).then_some(Self {
            faellig,
            digest,
            vorrang,
        })
    }
}

pub const GEMINI_WIEDERHOLUNG_VERFALLEN: &str = "wiederholung-verfallen";
pub const GEMINI_WIEDERHOLUNG_ERLEDIGT: &str = "wiederholung-erledigt";

pub fn gemini_digest(zeile: &str) -> bool {
    zeile.len() == 64 && zeile.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn gemini_wiederholung_aus(text: &str, tag: Datum) -> Option<GeminiWiederholung> {
    let zeile = text.lines().rev().find(|z| {
        matches!(
            *z,
            GEMINI_WIEDERHOLUNG_ERLEDIGT | GEMINI_WIEDERHOLUNG_VERFALLEN | "anbietersperre"
        ) || z.starts_with("wiederholung;")
    })?;
    GeminiWiederholung::lies(zeile).filter(|w| w.faellig.frankfurt_tag() == Some(tag))
}

pub fn gemini_wiederholung(daten: &Path, tag: Datum) -> Option<GeminiWiederholung> {
    let mut text = String::new();
    File::open(gemini_kontingent(daten, tag))
        .ok()?
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    text.ends_with('\n')
        .then(|| gemini_wiederholung_aus(&text, tag))
        .flatten()
}

pub fn raeume_gemini_auf(daten: &Path, heute: Datum) -> io::Result<()> {
    let Some(grenze) = heute.plus_tage(-7) else {
        return Ok(());
    };
    let ordner = match fs::read_dir(daten) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        eintraege => eintraege?,
    };
    for eintrag in ordner {
        let eintrag = eintrag?;
        let name = eintrag.file_name();
        let alt = name
            .to_str()
            .and_then(|s| s.strip_prefix("gemini-")?.strip_suffix(".kontingent"))
            .and_then(Datum::lies)
            .is_some_and(|tag| tag < grenze);
        if alt && eintrag.file_type()?.is_file() {
            fs::remove_file(eintrag.path())?;
        }
    }
    Ok(())
}

pub fn gemini_aufrufe(daten: &Path, tag: Datum) -> usize {
    fs::read_to_string(gemini_kontingent(daten, tag))
        .map_or(0, |t| t.lines().filter(|z| gemini_digest(z)).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anzeigecache_prueft_auch_bei_gleicher_laenge_und_dateizeit_den_inhalt() -> io::Result<()> {
        let daten = std::env::temp_dir().join(format!("gespraechstag_{}", std::process::id()));
        fs::create_dir_all(ordner(&daten))?;
        let cache = Anzeigecache::default();
        let zeit =
            Zeitpunkt::lies("2026-11-10T10:00:00Z").ok_or_else(|| io::Error::other("Zeit"))?;
        let tag = zeit
            .frankfurt_tag()
            .ok_or_else(|| io::Error::other("Tag"))?;
        let pfad = datei(&daten, tag);
        let mut eintrag = Gespraech::gemini_vorlauf(zeit, "lauf-A");
        eintrag.system = Some("Nicht für die Anzeige".into());
        let zeile = format!("{}\n", eintrag.zeile());
        fs::write(&pfad, &zeile)?;
        let dateizeit = fs::metadata(&pfad)?.modified()?;
        let (alt, _) = cache.lesen(&daten, tag)?;
        assert_eq!(alt.len(), 1);
        assert!(alt.iter().all(|e| e.system.is_none()));
        assert!(lesen(&daten, tag)?.0.iter().all(|e| e.system.is_some()));
        assert!(Arc::ptr_eq(&alt, &cache.lesen(&daten, tag)?.0));

        fs::write(&pfad, zeile.replace("lauf-A", "lauf-B"))?;
        File::options()
            .write(true)
            .open(&pfad)?
            .set_modified(dateizeit)?;
        let (neu, _) = cache.lesen(&daten, tag)?;
        assert_eq!(neu.first().map(|e| e.lauf.as_str()), Some("lauf-B"));
        assert_eq!(alt.first().map(|e| e.lauf.as_str()), Some("lauf-A"));
        fs::write(&pfad, format!("{zeile}kaputt\n{}", eintrag.zeile()))?;
        let (teil, fehler) = cache.lesen(&daten, tag)?;
        assert_eq!((teil.len(), fehler), (1, 1));
        assert_eq!(cache.lesen(&daten, tag)?.1, 1);
        OpenOptions::new()
            .append(true)
            .open(&pfad)?
            .write_all(b"\n")?;
        assert_eq!(cache.lesen(&daten, tag)?.0.len(), 2);

        fs::remove_file(&pfad)?;
        fs::create_dir(&pfad)?;
        assert!(cache.lesen(&daten, tag).is_err());
        fs::remove_dir(&pfad)?;
        assert!(cache.lesen(&daten, tag)?.0.is_empty());
        fs::remove_dir_all(daten)
    }

    #[test]
    fn anzeigecache_begrenzt_tage_und_quellbytes() -> io::Result<()> {
        let daten = std::env::temp_dir().join(format!("gespraechsgrenze_{}", std::process::id()));
        fs::create_dir_all(ordner(&daten))?;
        let cache = Anzeigecache::default();
        let heute = Datum::lies("2026-11-10").ok_or_else(|| io::Error::other("Datum"))?;
        for tage in -7..=0 {
            let tag = heute
                .plus_tage(tage)
                .ok_or_else(|| io::Error::other("Datum"))?;
            fs::write(datei(&daten, tag), b"defekt\n")?;
            assert_eq!(cache.lesen(&daten, tag)?.1, 1);
        }
        let anzahl = || {
            cache
                .tage
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        };
        assert_eq!(anzahl(), 7);
        File::create(datei(&daten, heute))?.set_len(MAX_DATEI)?;
        assert!(cache.lesen(&daten, heute)?.0.is_empty());
        assert_eq!(anzahl(), 1);
        fs::remove_dir_all(daten)
    }

    #[test]
    fn tagesdateien_teilen_sich_das_lesebudget() -> io::Result<()> {
        let daten =
            std::env::temp_dir().join(format!("depot_gespraeche_budget_{}", std::process::id()));
        fs::create_dir_all(ordner(&daten))?;
        let ergebnis = (|| {
            let erster =
                Datum::lies("2026-11-10").ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let zweiter = erster
                .plus_tage(1)
                .ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let dritter = zweiter
                .plus_tage(1)
                .ok_or_else(|| io::Error::other("Datum fehlt"))?;
            fs::write(datei(&daten, erster), b"alt\n")?;
            fs::write(datei(&daten, zweiter), b"neu\n")?;
            let mut budget = 7;
            assert_eq!(
                lesen_begrenzt(&daten, erster, &mut budget)?,
                Some((Vec::new(), 1))
            );
            assert_eq!(budget, 3);
            assert!(lesen_begrenzt(&daten, zweiter, &mut budget).is_err());
            assert_eq!(lesen_begrenzt(&daten, dritter, &mut budget)?, None);
            assert_eq!(budget, 3);
            Ok(())
        })();
        fs::remove_dir_all(daten)?;
        ergebnis
    }

    #[test]
    fn nur_aeltere_tagesdateien_werden_aufgeraeumt() -> io::Result<()> {
        let daten = std::env::temp_dir().join(format!("depot_gespraeche_{}", std::process::id()));
        fs::create_dir_all(ordner(&daten))?;
        let ergebnis = (|| {
            let heute = Datum::lies("2026-11-10").ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let alt = heute
                .plus_tage(-91)
                .ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let neu = heute
                .plus_tage(-89)
                .ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let fremd = ordner(&daten).join("behalten.jsonl");
            let sperre = ordner(&daten).join(SCHREIBSPERRE);
            for pfad in [
                datei(&daten, alt),
                datei(&daten, neu),
                fremd.clone(),
                sperre.clone(),
            ] {
                fs::write(pfad, "")?;
            }
            aufraeumen(&daten, heute)?;
            assert!(!datei(&daten, alt).exists());
            assert!(datei(&daten, neu).is_file() && fremd.is_file() && sperre.is_file());
            Ok(())
        })();
        fs::remove_dir_all(daten)?;
        ergebnis
    }
    #[test]
    fn lesen_waehrend_schreibsperre_und_unfertiger_zeile() -> io::Result<()> {
        let daten =
            std::env::temp_dir().join(format!("depot_gespraeche_sperre_{}", std::process::id()));
        fs::create_dir_all(&daten)?;
        let ergebnis = (|| {
            let zeit = Zeitpunkt::lies("2026-11-10T10:00:00Z")
                .ok_or_else(|| io::Error::other("Zeit fehlt"))?;
            let (tag, ..) = zeit
                .in_frankfurt()
                .ok_or_else(|| io::Error::other("Tag fehlt"))?;
            let eintrag = Gespraech {
                zeit,
                lauf: "probe".into(),
                wer: "dachs".into(),
                rolle: "haupt".into(),
                modell: "probe".into(),
                zweck: "erstmeinung".into(),
                ergebnis: "ok".into(),
                http: None,
                token_ein: None,
                token_aus: None,
                cache: Some(CacheToken {
                    geschrieben: 12,
                    gelesen: 0,
                }),
                buchung: Some(7),
                schlopfmodell: None,
                kosten_cent: Some(3),
                system: None,
                frage: None,
                antwort: None,
                fehler: None,
            };
            let alt = eintrag
                .zeile()
                .replace("\"cache_geschrieben\":12,\"cache_gelesen\":0,", "")
                .replace("\"buchung\":7,", "");
            assert!(
                Gespraech::lies(&alt).is_some_and(|e| e.buchung.is_none() && e.cache.is_none())
            );
            anhaengen(&daten, &eintrag)?;
            let sperre = sperre_schreiber(&daten)?;
            let mut f = OpenOptions::new().append(true).open(datei(&daten, tag))?;
            f.write_all(eintrag.zeile().as_bytes())?;
            assert_eq!(lesen(&daten, tag)?, (vec![eintrag.clone()], 0));
            assert!(
                anhaengen(&daten, &eintrag).is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock)
            );
            drop(f);
            drop(sperre);
            anhaengen(&daten, &eintrag)?;
            assert_eq!(lesen(&daten, tag)?, (vec![eintrag.clone(), eintrag], 0));
            Ok(())
        })();
        fs::remove_dir_all(daten)?;
        ergebnis
    }
    #[test]
    fn gemini_raeumt_nur_alte_kontingente_auf() -> io::Result<()> {
        let daten = std::env::temp_dir().join(format!("depot_gemini_alt_{}", std::process::id()));
        fs::create_dir_all(&daten)?;
        let ergebnis = (|| {
            let heute = Datum::lies("2026-11-10").ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let alt = daten.join("gemini-2026-11-01.kontingent");
            let neu = daten.join("gemini-2026-11-05.kontingent");
            let schalter = gemini_pfad(&daten);
            for pfad in [&alt, &neu, &schalter] {
                fs::write(pfad, "")?;
            }
            raeume_gemini_auf(&daten, heute)?;
            assert!(!alt.exists() && neu.is_file() && schalter.is_file());
            Ok(())
        })();
        fs::remove_dir_all(daten)?;
        ergebnis
    }
}
