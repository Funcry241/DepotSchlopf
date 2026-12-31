//! Die Datei des Journals: Hash-Kette, Anhangsvermerk, Sperre und Wiederherstellung.
//!
//! **Format (Kap. 9):** Jede Zeile ist `laenge;kette;eintrag\n`. `laenge` ist die Bytezahl des
//! Eintrags, `kette` der SHA-256 aus der Kette der Vorzeile und dem Eintrag. Ein Eintrag
//! enthaelt keine Steuerzeichen, also auch keinen Zeilenumbruch. Die erste Zeile ist der Kopf;
//! sie entsteht nur durch `einrichten`.
//!
//! **Anhangsvermerk:** Neben dem Journal liegt `*.vermerk` mit dem bestaetigten Stand (Laenge
//! und Kette) und der Laenge des geplanten Anhangs. Vor jedem Anhaengen wird der Plan
//! vermerkt und synchronisiert, dann die Zeile geschrieben und synchronisiert, dann der Stand
//! vorgerueckt. Erst danach gilt der Eintrag.
//!
//! **Wiederherstellung:** Was jenseits des bestaetigten Stands liegt, wird nur behandelt, wenn
//! der Vermerk es als geplanten Anhang ausweist. Ist es genau der vollstaendige Eintrag, wird
//! er geprueft und bestaetigt. Ist es kuerzer und ohne Zeilenende, war es ein Schreibabbruch:
//! Der Rest kommt byte-gleich in eine Quarantaenedatei, dann wird gekuerzt. Alles andere ist
//! Halt. Jeder Schritt ist wiederholbar und fuehrt beim naechsten Start zum selben Ergebnis.

pub mod kurzfristschutz;

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use depot_kern::modelle::{BeraterEinstellung, Modellwahl};
use depot_kern::{BeraterId, Cent, Datum, Herkunft, Kurse, Topf, TopfId, Zeitpunkt};
use depot_ki::Sperre;
use depot_regelwerk::{GenehmigterAuftrag, Kennungsvergabe};
use sha2::{Digest, Sha256};

use crate::auftrag::{Meldung, meldung_text};
use crate::jahresrahmen::{JahresrahmenAenderung, KEIN_BELEG, echtrahmen_laden};
use crate::kasse::{
    AufrufErlaubnis, bereichsbeleg, grenzabdruck_fuer_auswahl, grenzabdruck_fuer_zweck,
};
use crate::ki_einstellungen::{
    KiBudgetAenderung, KiBudgetStand, KiKontobereich, budget_konto_pruefen, budget_laden_mit_stand,
    budget_register_text, budget_schreiben, pruefe_budgetdeckung,
};
use crate::kursbeleg::{KURSGRUNDLAGE, KursBeleg, kursbeleg_text};
use crate::nachrichtbeleg::{NachrichtBeleg, nachrichtbeleg_text};
use crate::neurofrage::{NeuroAufrufErlaubnis, NeuroAuftragId, NeuroErgebnis, NeuroSperre};
use crate::stand::{
    Abschluss, Art, FORMAT, FORMAT_ALT, Stand, abschluss_text, begruendung_text, beleg_text,
    beobachtung_text, topf_text, trenne,
};
use crate::terminbeleg::{Fortschreibung, TerminBeleg, terminbeleg_text};

/// Kopf eines Journals im Format 2; neue Journale bekommen ihn.
const KOPF: &str = "journal-v2";
/// Kopf eines Journals im Format 1 (bis PR #15). Es wird nach seinen Regeln gelesen und erst
/// nach der Umstellung mit neuen Auftraegen fortgesetzt (K16-02).
const KOPF_ALT: &str = "journal-v1";
const VERMERK_KOPF: &str = "vermerk-v1";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JournalFehler {
    /// Ein anderer Lauf hat das Journal offen.
    Belegt,
    /// Das Journal fehlt, ist unstimmig, nicht les- oder schreibbar oder nach einem Fehler
    /// gesperrt. Halt bis zum geprueften Wiederanlauf (R25, R29).
    Halt(String),
    /// Der Eintrag ist unzulaessig. Nichts wurde geschrieben; das Journal arbeitet weiter.
    Abgelehnt(String),
}

fn halt(text: impl Into<String>) -> JournalFehler {
    JournalFehler::Halt(text.into())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn kette(vorher: &str, eintrag: &str) -> String {
    let mut p = Sha256::new();
    p.update(vorher.as_bytes());
    p.update(b";");
    p.update(eintrag.as_bytes());
    hex(&p.finalize())
}

fn kettenanfang() -> String {
    "0".repeat(64)
}

fn zeile(vorher: &str, eintrag: &str) -> (String, String) {
    let k = kette(vorher, eintrag);
    (format!("{};{k};{eintrag}\n", eintrag.len()), k)
}

fn als_u64(n: usize) -> Result<u64, String> {
    u64::try_from(n).map_err(|_| "Länge zu groß".to_string())
}

/// Prueft vollstaendige Zeilen ab der Kette `vorher`. Liefert die Eintraege und die letzte
/// Kette. Jede Abweichung ist ein Fehler: Laenge, Kette, Zeichen, fehlendes Zeilenende.
fn pruefe_zeilen(bytes: &[u8], vorher: &str) -> Result<(Vec<String>, String), String> {
    pruefe_zeilen_mit(bytes, vorher, &mut || Ok(()))
}

fn pruefe_zeilen_mit(
    bytes: &[u8],
    vorher: &str,
    schritt: &mut impl FnMut() -> Result<(), String>,
) -> Result<(Vec<String>, String), String> {
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        return Err("letzte Zeile ohne Zeilenende".into());
    }
    let mut k = vorher.to_string();
    let mut eintraege = Vec::new();
    for (i, z) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        schritt()?;
        let nr = i.saturating_add(1);
        let text = std::str::from_utf8(z)
            .ok()
            .and_then(|t| t.strip_suffix('\n'))
            .ok_or_else(|| format!("Zeile {nr} unlesbar"))?;
        let mut teile = text.splitn(3, ';');
        let (Some(laenge), Some(summe), Some(eintrag)) = (teile.next(), teile.next(), teile.next())
        else {
            return Err(format!("Zeile {nr} unlesbar"));
        };
        if laenge != eintrag.len().to_string() {
            return Err(format!("Zeile {nr}: Länge stimmt nicht"));
        }
        if eintrag.chars().any(char::is_control) {
            return Err(format!("Zeile {nr}: Steuerzeichen"));
        }
        let neu = kette(&k, eintrag);
        if summe != neu {
            return Err(format!("Zeile {nr}: Prüfsumme stimmt nicht"));
        }
        k = neu;
        eintraege.push(eintrag.to_string());
    }
    Ok((eintraege, k))
}

/// Bestaetigter Stand und geplanter Anhang laut Vermerk.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Vermerk {
    laenge: u64,
    kette: String,
    geplant: u64,
}

impl Vermerk {
    fn text(&self) -> String {
        format!(
            "{VERMERK_KOPF};{};{};{}\n",
            self.laenge, self.kette, self.geplant
        )
    }

    fn lies(text: &str) -> Option<Vermerk> {
        let teile: Vec<&str> = text.strip_suffix('\n')?.split(';').collect();
        let [kopf, laenge, kette, geplant] = teile.as_slice() else {
            return None;
        };
        let v = Vermerk {
            laenge: laenge.parse().ok()?,
            kette: (*kette).to_string(),
            geplant: geplant.parse().ok()?,
        };
        (*kopf == VERMERK_KOPF && v.text() == text).then_some(v)
    }
}

/// Der Inhalt eines eingerichteten Journals mit genau diesen Eintraegen, im aktuellen Format.
/// Er traegt keine Berechtigung und wird nicht geprueft: Wer ihn schreiben kann, kann auch
/// das Journal schreiben. Fuer Tests und Gegenproben.
pub fn inhalt_fuer(eintraege: &[(Art, &str)]) -> Vec<u8> {
    let (mut aus, mut k) = zeile(&kettenanfang(), KOPF);
    for (art, inhalt) in eintraege {
        let (z, neu) = zeile(&k, &format!("{};{inhalt}", art.name()));
        aus.push_str(&z);
        k = neu;
    }
    aus.into_bytes()
}

/// Der Vermerk fuer ein Journal mit genau diesem bestaetigten Inhalt und einem geplanten
/// Anhang von `geplant` Byte. `None`, wenn der Inhalt keine gueltige Kette ist.
pub fn vermerk_fuer(inhalt: &[u8], geplant: u64) -> Option<String> {
    let (_, k) = pruefe_zeilen(inhalt, &kettenanfang()).ok()?;
    Some(
        Vermerk {
            laenge: als_u64(inhalt.len()).ok()?,
            kette: k,
            geplant,
        }
        .text(),
    )
}

/// Kein Teil des uebergebenen Pfads darf ein Link sein (R24, K12-02). Unter Windows meldet
/// `is_symlink` auch Verzeichnisverknuepfungen (Junctions). Ein Teil, den es noch nicht gibt,
/// beendet die Pruefung. `..` ist verboten.
pub(crate) fn kein_link_im_pfad(pfad: &Path) -> Result<(), JournalFehler> {
    let mut bisher = PathBuf::new();
    for teil in pfad.components() {
        bisher.push(teil);
        match teil {
            Component::Normal(_) => {}
            Component::ParentDir => {
                return Err(halt(format!("{}: `..` im Pfad verboten", pfad.display())));
            }
            Component::Prefix(_) | Component::RootDir | Component::CurDir => continue,
        }
        match fs::symlink_metadata(&bisher) {
            Ok(m) if m.file_type().is_symlink() => {
                return Err(halt(format!("{}: Link im Pfad verboten", bisher.display())));
            }
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(halt(format!("{}: nicht lesbar: {e}", bisher.display()))),
        }
    }
    Ok(())
}

/// Gibt es die Datei? Ein Link oder etwas anderes als eine gewoehnliche Datei ist ein Fehler.
pub(crate) fn datei_da(pfad: &Path) -> Result<bool, JournalFehler> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.file_type().is_symlink() => {
            Err(halt(format!("{}: Link verboten", pfad.display())))
        }
        Ok(m) if m.is_file() => Ok(true),
        Ok(_) => Err(halt(format!("{}: keine Datei", pfad.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Err(e) => Err(halt(format!("{}: nicht lesbar: {e}", pfad.display()))),
    }
}

/// Synchronisiert den Verzeichniseintrag einer neuen oder umbenannten Datei.
#[cfg(unix)]
pub(crate) fn verzeichnis_sync(pfad: &Path) -> Result<(), String> {
    let dir = pfad
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(|e| format!("{}: Verzeichnis nicht synchronisiert: {e}", dir.display()))
}

/// Unter Windows laesst sich ein Verzeichnis so nicht oeffnen; dort uebernimmt das
/// Dateisystem den Verzeichniseintrag.
#[cfg(not(unix))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "gleiche Schnittstelle wie unter Unix"
)]
pub(crate) fn verzeichnis_sync(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Synchronisiert eine Datei. `was` nennt sie fuer die Modultests: Dort wird jede
/// Synchronisation mitgeschrieben, und es laesst sich ein Fehler einspeisen.
fn sync(datei: &File, was: &'static str) -> std::io::Result<()> {
    #[cfg(test)]
    crate::tests::protokolliere(was);
    #[cfg(not(test))]
    let _ = was;
    #[cfg(test)]
    if crate::tests::sync_scheitert() {
        return Err(std::io::Error::other(
            "eingespeister Synchronisationsfehler",
        ));
    }
    datei.sync_all()
}

/// Schreibt eine Datei atomar: Zwischendatei exklusiv neu anlegen, synchronisieren,
/// umbenennen, Verzeichnis synchronisieren. Eine liegen gebliebene Zwischendatei wird zuerst
/// entfernt; das entfernt nur ihren Namen, nie das Ziel eines Links (K12-01). Eine fremde
/// Datei wird nie geoeffnet, und das Umbenennen ersetzt nur den Namen des Ziels.
pub(crate) fn schreibe_atomar(ziel: &Path, inhalt: &[u8]) -> Result<(), String> {
    let mut name = ziel.as_os_str().to_owned();
    name.push(".tmp");
    let tmp = PathBuf::from(name);
    match fs::remove_file(&tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: alte Zwischendatei: {e}", tmp.display())),
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("{}: Zwischendatei: {e}", tmp.display()))?;
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    f.write_all(inhalt)
        .and_then(|()| sync(&f, "Zwischendatei"))
        .map_err(|e| format!("{}: schreiben: {e}", tmp.display()))?;
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    drop(f);
    crate::dateiersatz::ersetze(&tmp, ziel)
        .map_err(|e| format!("{}: umbenennen: {e}", ziel.display()))?;
    #[cfg(test)]
    crate::postausgang::tests::abbruchpunkt();
    verzeichnis_sync(ziel)
}

// Bei einer offenen Echtorder kann der fehlende Teil eine Füllung oder
// einen Gebührenkonflikt belegen. Vor jeder Reparatur und vor dem lesenden
// Wiederanlauf prüfen, solange das Journal gesperrt ist.
fn pruefe_echtanhang(
    stand: &Stand,
    vermerk: &Path,
    v: &Vermerk,
    rest: u64,
) -> Result<(), JournalFehler> {
    if !stand
        .offene_auftraege()
        .any(|a| a.zustand.beim_broker() && stand.echt_absichten.contains_key(&a.beleg.nr))
    {
        return Ok(());
    }
    if rest < v.geplant {
        return Err(halt(
            "Unvollständiger Anhang bei offener Echtorder. Brokerbelege und Journal prüfen.",
        ));
    }
    if v.geplant == 0 {
        // Vor dem ersten Umbenennen ist allein die Zwischendatei sichtbar.
        // Nur ein zum bestätigten Stand passender Abschluss ist harmlos.
        let mut name = vermerk.as_os_str().to_owned();
        name.push(".tmp");
        let tmp = PathBuf::from(name);
        if datei_da(&tmp)? && lies_vermerk(&tmp)? != *v {
            return Err(halt(
                "Unvollständiger Anhang bei offener Echtorder. Temporären Plan und Brokerbelege prüfen.",
            ));
        }
    }
    Ok(())
}

fn vermerk_pfad(pfad: &Path) -> PathBuf {
    pfad.with_extension("vermerk")
}

/// Die Quarantaene eines abgeschnittenen Rests. Der Name haengt an Stelle und Inhalt: Ein
/// wiederholter Start findet dieselbe Datei, ein anderer Rest bekommt eine eigene.
fn quarantaene_pfad(pfad: &Path, stelle: u64, rest: &[u8]) -> PathBuf {
    let summe = hex(&Sha256::digest(rest));
    let kurz = summe.get(..16).unwrap_or(&summe);
    pfad.with_extension(format!("q{stelle}-{kurz}"))
}

/// Sichert den Rest byte-gleich, auch wenn die Quarantaene schon existiert.
fn sichere(ziel: &Path, rest: &[u8]) -> Result<(), JournalFehler> {
    if !datei_da(ziel)? {
        schreibe_atomar(ziel, rest).map_err(halt)?;
    }
    // Windows verlangt Schreibrechte für sync_all. Über denselben Zugriff lesen,
    // bevor das Journal gekürzt wird; eine vorhandene Datei wird nie überschrieben.
    let da = OpenOptions::new()
        .read(true)
        .write(true)
        .open(ziel)
        .and_then(|mut f| {
            f.sync_all()?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)?;
            Ok(bytes)
        });
    match da {
        Ok(da) if da == rest => Ok(()),
        Ok(_) => Err(halt(format!(
            "{}: Quarantäne weicht vom Rest ab; nichts gekürzt",
            ziel.display()
        ))),
        Err(e) => Err(halt(format!("{}: Quarantäne: {e}", ziel.display()))),
    }
}

#[derive(Debug)]
pub struct Journal {
    pfad: PathBuf,
    vermerk: PathBuf,
    /// Die geoeffnete und vom Betriebssystem gesperrte Datei.
    datei: File,
    laenge: u64,
    kette: String,
    eintraege: Vec<(Art, String)>,
    stand: Stand,
    /// Grund, falls ein Schreibfehler das Journal gesperrt hat (R29).
    gesperrt: Option<String>,
}

impl Drop for Journal {
    fn drop(&mut self) {
        // Unter Unix kann ein gleichzeitig gestarteter Kindprozess den Dateideskriptor
        // bis zum exec erben. Explizit entsperren, damit der naechste Lauf nicht darauf wartet.
        let _ = self.datei.unlock();
    }
}

/// Prueft alle Eintraege nach dem Kopf und rechnet den Stand nach.
fn nachrechnen(zeilen: &[String]) -> Result<(Vec<(Art, String)>, Stand), JournalFehler> {
    nachrechnen_mit(zeilen, &mut || Ok(()))
}

fn nachrechnen_mit(
    zeilen: &[String],
    schritt: &mut impl FnMut() -> Result<(), String>,
) -> Result<(Vec<(Art, String)>, Stand), JournalFehler> {
    let mut alle = zeilen.iter();
    let format = match alle.next().map(String::as_str) {
        Some(KOPF) => FORMAT,
        Some(KOPF_ALT) => FORMAT_ALT,
        _ => return Err(halt("Kopfzeile fehlt")),
    };
    let mut stand = Stand::im_format(format);
    let mut eintraege = Vec::new();
    zeilen_anwenden(&mut stand, &mut eintraege, alle, schritt)?;
    Ok((eintraege, stand))
}

fn zeilen_anwenden<'a>(
    stand: &mut Stand,
    eintraege: &mut Vec<(Art, String)>,
    zeilen: impl Iterator<Item = &'a String>,
    schritt: &mut impl FnMut() -> Result<(), String>,
) -> Result<(), JournalFehler> {
    for z in zeilen {
        schritt().map_err(halt)?;
        let nr = eintraege.len().saturating_add(2);
        let (art, inhalt) = trenne(z).ok_or_else(|| halt(format!("Zeile {nr}: Art unbekannt")))?;
        pruefe_erstanlage(art, eintraege.is_empty())
            .map_err(|e| halt(format!("Zeile {nr}: {e}")))?;
        stand
            .anwenden(art, inhalt)
            .map_err(|e| halt(format!("Zeile {nr}: {e}")))?;
        eintraege.push((art, inhalt.to_string()));
    }
    Ok(())
}

fn pruefe_erstanlage(art: Art, neues_journal: bool) -> Result<(), &'static str> {
    if art == Art::IbkrPapierStart && !neues_journal {
        return Err("IBKR-Papiereröffnung muss der erste Journaleintrag sein");
    }
    Ok(())
}

fn lies_vermerk(pfad: &Path) -> Result<Vermerk, JournalFehler> {
    if !datei_da(pfad)? {
        return Err(halt("Anhangsvermerk fehlt"));
    }
    let mut text = String::new();
    File::open(pfad)
        .and_then(|f| f.take(4097).read_to_string(&mut text))
        .ok()
        .filter(|n| *n <= 4096)
        .and_then(|_| Vermerk::lies(&text))
        .ok_or_else(|| halt("Anhangsvermerk unlesbar"))
}

/// Bestätigter Journalstand für wiederholte Anzeigen im laufenden Dienst.
/// Schreibpfade und Exporte prüfen das Journal weiterhin vollständig.
#[derive(Debug, Default)]
pub struct Lesecache {
    stand: Option<Lesestand>,
}

#[derive(Debug)]
struct Lesestand {
    pfad: PathBuf,
    geaendert: Option<SystemTime>,
    voll_geprueft: Instant,
    vermerk: Vermerk,
    eintraege: Vec<(Art, String)>,
    stand: Stand,
}

// Regelmäßig auch den alten Teil prüfen, falls sich Dateizeit und Vermerk nicht ändern.
const LESECACHE_VOLLPRUEFUNG: Duration = Duration::from_secs(300);

/// Der bestätigte Stand und seine lesbaren Einträge im Cache.
pub type GelesenerJournalstand<'a> = (&'a Stand, &'a [(Art, String)]);

impl Lesecache {
    /// Anker der zuletzt aus diesem Cache gelesenen bestätigten Daten.
    pub fn bestaetigt(&self) -> Option<(u64, String)> {
        let v = &self.stand.as_ref()?.vermerk;
        Some((v.laenge, v.kette.clone()))
    }

    /// Nur für die Anzeige bei exklusiver Dateisperre. Keine Freigabe für Buchungen.
    /// Die Frist der Vollprüfung wird durch diese Abfrage nicht verlängert.
    ///
    /// # Errors
    /// Ohne passenden, unveränderten und bestätigten Stand bleibt die Anzeige offen.
    pub fn anzeige_bei_sperre(&self, pfad: &Path, limit: u64) -> Result<&Stand, JournalFehler> {
        let alt = self.stand.as_ref().ok_or(JournalFehler::Belegt)?;
        if alt.pfad != pfad
            || alt.voll_geprueft.elapsed() >= LESECACHE_VOLLPRUEFUNG
            || alt.vermerk.laenge > limit
            || alt.geaendert.is_none()
        {
            return Err(JournalFehler::Belegt);
        }
        let anker = Journal::hintergrund_abdruck(pfad)?;
        if anker.0 != alt.vermerk.laenge || anker.1 != alt.vermerk.kette {
            return Err(JournalFehler::Belegt);
        }
        let meta = fs::metadata(pfad).map_err(|e| halt(e.to_string()))?;
        if meta.len() != anker.0
            || meta.modified().ok() != alt.geaendert
            || Journal::hintergrund_abdruck(pfad)? != anker
        {
            return Err(JournalFehler::Belegt);
        }
        Ok(&alt.stand)
    }

    /// Ausschließlich für Anzeigen. Bei belegter Datei dürfen Stand und
    /// Einträge nur zusammen aus derselben bestätigten Version stammen.
    /// Für Buchungen, Zeitplan, Auftrags- und Freigabeprüfungen gilt weiter `lesen`.
    ///
    /// # Errors
    /// Gibt die Lesesperre weiter, falls kein passender geprüfter Stand vorliegt.
    /// Andere Lesefehler werden nie durch frühere Werte ersetzt.
    pub fn lese_anzeige(
        &mut self,
        pfad: &Path,
        limit: u64,
    ) -> Result<GelesenerJournalstand<'_>, JournalFehler> {
        match self.lesen(pfad, limit) {
            Ok(_) => {}
            Err(JournalFehler::Belegt) => {
                self.anzeige_bei_sperre(pfad, limit.min(32 * 1024 * 1024))?;
            }
            Err(fehler) => return Err(fehler),
        }
        let stand = self.stand.as_ref().ok_or(JournalFehler::Belegt)?;
        Ok((&stand.stand, &stand.eintraege))
    }

    /// Liest unter geteilter Sperre. Ein bestätigter Anhang wird ab der letzten
    /// bekannten Kette geprüft. Der erste Zugriff und die regelmäßige
    /// Vollprüfung prüfen die ganze Datei.
    ///
    /// # Errors
    /// Bei einer belegten Sperre oder einem unvollständigen Journalstand.
    pub fn lesen(
        &mut self,
        pfad: &Path,
        leselimit: u64,
    ) -> Result<GelesenerJournalstand<'_>, JournalFehler> {
        let vorher = self.stand.take();
        if !Journal::eingerichtet(pfad)? {
            return Err(halt("nicht eingerichtet: Journal und Vermerk fehlen"));
        }
        let mut datei = File::open(pfad).map_err(|e| halt(format!("Journal lesen: {e}")))?;
        match datei.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => {
                self.stand = vorher;
                return Err(JournalFehler::Belegt);
            }
            Err(TryLockError::Error(e)) => return Err(halt(format!("sperren: {e}"))),
        }
        let vermerk = lies_vermerk(&vermerk_pfad(pfad))?;
        if vermerk.laenge > leselimit {
            return Err(halt("Journal überschreitet die Lesegrenze"));
        }
        let metadata = datei.metadata().map_err(|e| halt(e.to_string()))?;
        if vermerk.geplant != 0 || metadata.len() != vermerk.laenge {
            return Err(halt(
                "Journal hat einen offenen oder unvollständigen Anhang",
            ));
        }

        let geaendert = metadata.modified().ok();
        let alt = vorher
            .filter(|alt| alt.pfad == pfad && alt.voll_geprueft.elapsed() < LESECACHE_VOLLPRUEFUNG);
        let neu = match alt {
            Some(alt)
                if alt.vermerk == vermerk && geaendert.is_some() && geaendert == alt.geaendert =>
            {
                alt
            }
            Some(mut alt) if alt.vermerk.laenge < vermerk.laenge => {
                match lesecache_zeilen(&mut datei, alt.vermerk.laenge, &vermerk, &alt.vermerk.kette)
                {
                    Ok(zeilen) => {
                        zeilen_anwenden(
                            &mut alt.stand,
                            &mut alt.eintraege,
                            zeilen.iter(),
                            &mut || Ok(()),
                        )?;
                        alt.vermerk = vermerk;
                        alt.geaendert = geaendert;
                        alt
                    }
                    Err(_) => lesestand_voll(&mut datei, pfad, vermerk, geaendert)?,
                }
            }
            _ => lesestand_voll(&mut datei, pfad, vermerk, geaendert)?,
        };
        pruefe_echtanhang(&neu.stand, &vermerk_pfad(pfad), &neu.vermerk, 0)?;
        let _ = datei.unlock();
        let stand = self.stand.insert(neu);
        Ok((&stand.stand, &stand.eintraege))
    }
}

fn lesestand_voll(
    datei: &mut File,
    pfad: &Path,
    vermerk: Vermerk,
    geaendert: Option<SystemTime>,
) -> Result<Lesestand, JournalFehler> {
    let zeilen = lesecache_zeilen(datei, 0, &vermerk, &kettenanfang())?;
    let (eintraege, stand) = nachrechnen(&zeilen)?;
    Ok(Lesestand {
        pfad: pfad.to_owned(),
        geaendert,
        voll_geprueft: Instant::now(),
        vermerk,
        eintraege,
        stand,
    })
}

fn lesecache_zeilen(
    datei: &mut File,
    ab: u64,
    vermerk: &Vermerk,
    vorher: &str,
) -> Result<Vec<String>, JournalFehler> {
    datei
        .seek(SeekFrom::Start(ab))
        .map_err(|e| halt(format!("Journal lesen: {e}")))?;
    let erwartet = vermerk
        .laenge
        .checked_sub(ab)
        .ok_or_else(|| halt("Vermerk ist zu kurz"))?;
    let mut inhalt = Vec::new();
    datei
        .take(erwartet.saturating_add(1))
        .read_to_end(&mut inhalt)
        .map_err(|e| halt(format!("Journal lesen: {e}")))?;
    if als_u64(inhalt.len()).map_err(halt)? != erwartet {
        return Err(halt(
            "Journal hat einen offenen oder unvollständigen Anhang",
        ));
    }
    let (zeilen, kette) = pruefe_zeilen(&inhalt, vorher).map_err(halt)?;
    if kette != vermerk.kette {
        return Err(halt("Journal weicht vom bestätigten Stand ab"));
    }
    Ok(zeilen)
}

impl Journal {
    /// Richtet ein Journal mit Kopfzeile und Vermerk ein. Nur ein ausdruecklicher Aufruf legt
    /// es an; gibt es Journal oder Vermerk schon, wird nichts veraendert.
    ///
    /// # Errors
    /// `Halt`, wenn eine der Dateien schon da ist oder nicht geschrieben werden kann.
    pub fn einrichten(pfad: &Path) -> Result<(), JournalFehler> {
        kein_link_im_pfad(pfad)?;
        let vermerk = vermerk_pfad(pfad);
        if datei_da(pfad)? || datei_da(&vermerk)? {
            return Err(halt("Einrichtung: Journal oder Vermerk gibt es schon"));
        }
        let (kopf, k) = zeile(&kettenanfang(), KOPF);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(pfad)
            .and_then(|mut f| {
                f.write_all(kopf.as_bytes())?;
                sync(&f, "Journal")
            })
            .map_err(|e| halt(format!("Einrichtung: {e}")))?;
        verzeichnis_sync(pfad).map_err(halt)?;
        let v = Vermerk {
            laenge: als_u64(kopf.len()).map_err(halt)?,
            kette: k,
            geplant: 0,
        };
        schreibe_atomar(&vermerk, v.text().as_bytes()).map_err(halt)
    }

    /// Ist hier ein Journal eingerichtet? `false` nur, wenn weder Journal noch Vermerk da
    /// sind: Dann, und nur dann, darf `einrichten` neu beginnen. Fehlt nur das Journal, ist der
    /// Datenbestand unvollstaendig, nicht neu (K26-01). Liest nichts und sperrt nichts; ob ein
    /// vorhandenes Journal stimmt, entscheidet `oeffnen`.
    ///
    /// # Errors
    /// `Halt`, wenn das Journal fehlt, aber der Vermerk da ist, bei einem Link im Pfad und wenn
    /// sich nicht feststellen laesst, ob die Dateien da sind.
    pub fn eingerichtet(pfad: &Path) -> Result<bool, JournalFehler> {
        kein_link_im_pfad(pfad)?;
        if datei_da(pfad)? {
            return Ok(true);
        }
        if datei_da(&vermerk_pfad(pfad))? {
            return Err(halt(
                "Journal fehlt, der Vermerk ist da: Datenbestand unvollständig",
            ));
        }
        Ok(false)
    }

    /// Prüft einen vollständig bestätigten Stand ohne Wiederherstellung oder Schreibzugriff.
    /// Ein noch geplanter Anhang verlangt zuerst die normale Wiederherstellung.
    pub fn pruefe_lesend<R>(
        pfad: &Path,
        pruefe: impl FnOnce(&Stand) -> R,
    ) -> Result<R, JournalFehler> {
        Self::pruefe_lesend_begrenzt(pfad, u64::MAX, pruefe)
    }

    /// Prüft einen gemeinsamen Journalstand, ohne mehr als das Leselimit zu laden.
    pub fn pruefe_lesend_begrenzt<R>(
        pfad: &Path,
        leselimit: u64,
        pruefe: impl FnOnce(&Stand) -> R,
    ) -> Result<R, JournalFehler> {
        Self::pruefe_lesend_mit_eintraegen(pfad, leselimit, |stand, _, _| pruefe(stand))
    }

    /// Liefert Stand, Einträge und Originaltext aus derselben bestätigten Lesung.
    pub fn pruefe_lesend_mit_eintraegen<R>(
        pfad: &Path,
        leselimit: u64,
        pruefe: impl FnOnce(&Stand, &[(Art, String)], &str) -> R,
    ) -> Result<R, JournalFehler> {
        if !Self::eingerichtet(pfad)? {
            return Err(halt("nicht eingerichtet: Journal und Vermerk fehlen"));
        }
        let datei = File::open(pfad).map_err(|e| halt(format!("Journal lesen: {e}")))?;
        match datei.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(JournalFehler::Belegt),
            Err(TryLockError::Error(e)) => return Err(halt(format!("sperren: {e}"))),
        }
        let vermerk = lies_vermerk(&vermerk_pfad(pfad))?;
        let mut inhalt = Vec::new();
        (&datei)
            .take(leselimit.saturating_add(1))
            .read_to_end(&mut inhalt)
            .map_err(|e| halt(format!("Journal lesen: {e}")))?;
        if als_u64(inhalt.len()).map_err(halt)? > leselimit {
            return Err(halt("Journal überschreitet die Lesegrenze"));
        }
        if vermerk.geplant != 0 || als_u64(inhalt.len()).map_err(halt)? != vermerk.laenge {
            return Err(halt(
                "Journal hat einen offenen oder unvollständigen Anhang",
            ));
        }
        let (zeilen, kette) = pruefe_zeilen(&inhalt, &kettenanfang()).map_err(halt)?;
        if kette != vermerk.kette {
            return Err(halt("Journal weicht vom bestätigten Stand ab"));
        }
        let (eintraege, stand) = nachrechnen(&zeilen)?;
        pruefe_echtanhang(&stand, &vermerk_pfad(pfad), &vermerk, 0)?;
        let original = std::str::from_utf8(&inhalt).map_err(|_| halt("Journal ist kein UTF-8"))?;
        let ergebnis = pruefe(&stand, &eintraege, original);
        let _ = datei.unlock();
        Ok(ergebnis)
    }

    /// Liefert die Identität des zuletzt bestätigten Journals. Der Vermerk ist ein
    /// Änderungssignal und ersetzt beim Hintergrundlesen nicht die Kettenprüfung.
    pub fn hintergrund_abdruck(pfad: &Path) -> Result<(u64, String), JournalFehler> {
        kein_link_im_pfad(pfad)?;
        let vermerk = lies_vermerk(&vermerk_pfad(pfad))?;
        if vermerk.geplant != 0 {
            return Err(JournalFehler::Belegt);
        }
        Ok((vermerk.laenge, vermerk.kette))
    }

    /// Prüft einen stabilen Journalausschnitt ohne eine Sperre gegen den Vordergrund.
    /// Schrittpunkte erlauben dem Aufrufer Drosselung und Abbruch. Ändert sich der
    /// Bestätigungsvermerk während der Lesung, ist ein erneuter Versuch erforderlich.
    pub fn pruefe_im_hintergrund<R>(
        pfad: &Path,
        leselimit: u64,
        schritt: &mut impl FnMut() -> Result<(), String>,
        pruefe: impl FnOnce(
            &Stand,
            &[(Art, String)],
            &[u8],
            (u64, String),
            &mut dyn FnMut() -> Result<(), String>,
        ) -> R,
    ) -> Result<R, JournalFehler> {
        let merke = Self::hintergrund_abdruck(pfad)?;
        if merke.0 > leselimit {
            return Err(halt("Journal überschreitet die Lesegrenze"));
        }
        let mut datei = File::open(pfad)
            .map_err(|e| halt(format!("Journal lesen: {e}")))?
            .take(merke.0.saturating_add(1));
        let mut inhalt = Vec::new();
        let mut block = [0_u8; 16_384];
        loop {
            schritt().map_err(halt)?;
            let n = datei
                .read(&mut block)
                .map_err(|e| halt(format!("Journal lesen: {e}")))?;
            if n == 0 {
                break;
            }
            let bytes = block.get(..n).ok_or_else(|| halt("Ungültige Blocklänge"))?;
            inhalt.extend_from_slice(bytes);
        }
        let erneut = || Self::hintergrund_abdruck(pfad);
        if erneut()? != merke {
            return Err(JournalFehler::Belegt);
        }
        if als_u64(inhalt.len()).map_err(halt)? != merke.0 {
            return Err(halt(
                "Journal hat einen unvollständigen oder unbestätigten Anhang",
            ));
        }
        let (zeilen, kette) = pruefe_zeilen_mit(&inhalt, &kettenanfang(), schritt).map_err(halt)?;
        if kette != merke.1 {
            return Err(halt("Journal weicht vom bestätigten Stand ab"));
        }
        let (eintraege, stand) = nachrechnen_mit(&zeilen, schritt)?;
        if erneut()? != merke {
            return Err(JournalFehler::Belegt);
        }
        Ok(pruefe(&stand, &eintraege, &inhalt, merke, schritt))
    }

    /// Wartet bei der Ereignissammlung und Vorbereitung bis zu fünf Sekunden
    /// auf eine freie Datei. Nur das Öffnen wird wiederholt, nie der Auftrag.
    ///
    /// # Errors
    /// Dauerhafte Belegung und alle übrigen Fehler wie bei `oeffnen`.
    pub fn oeffnen_fuer_ereignisse(pfad: &Path) -> Result<Journal, JournalFehler> {
        for _ in 0..50 {
            match Self::oeffnen(pfad) {
                Err(JournalFehler::Belegt) => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                ergebnis => return ergebnis,
            }
        }
        Self::oeffnen(pfad)
    }

    /// Oeffnet exklusiv, prueft die ganze Kette gegen den Vermerk, behandelt einen vermerkten
    /// Anhang und rechnet den Stand nach. Jede Unstimmigkeit ist Halt.
    ///
    /// # Errors
    /// `Belegt`, wenn ein anderer Lauf es offen hat; sonst `Halt`.
    pub fn oeffnen(pfad: &Path) -> Result<Journal, JournalFehler> {
        if !Journal::eingerichtet(pfad)? {
            return Err(halt("nicht eingerichtet: Journal und Vermerk fehlen"));
        }
        let vermerk = vermerk_pfad(pfad);
        // Erst sperren, dann alles Weitere lesen: Die Sperre gilt der Datei, nicht dem Namen.
        let mut datei = OpenOptions::new()
            .read(true)
            .write(true)
            .open(pfad)
            .map_err(|e| halt(format!("öffnen: {e}")))?;
        match datei.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(JournalFehler::Belegt),
            Err(TryLockError::Error(e)) => return Err(halt(format!("sperren: {e}"))),
        }
        let v = lies_vermerk(&vermerk)?;
        let mut inhalt = Vec::new();
        datei
            .read_to_end(&mut inhalt)
            .map_err(|e| halt(format!("lesen: {e}")))?;

        let grenze = usize::try_from(v.laenge).map_err(|_| halt("Vermerk: Länge"))?;
        let (bestaetigt, rest) = inhalt.split_at_checked(grenze).ok_or_else(|| {
            halt(format!(
                "kürzer als der bestätigte Stand: {} von {grenze} Byte",
                inhalt.len()
            ))
        })?;
        let (mut zeilen, k) = pruefe_zeilen(bestaetigt, &kettenanfang())
            .map_err(|e| halt(format!("bestätigter Stand beschädigt: {e}")))?;
        if k != v.kette {
            return Err(halt("weicht vom bestätigten Stand ab"));
        }
        let rest_laenge = als_u64(rest.len()).map_err(halt)?;

        // Was jenseits des bestaetigten Stands liegt, entscheidet allein der Vermerk.
        let mut neu = Vermerk {
            laenge: v.laenge,
            kette: k.clone(),
            geplant: 0,
        };
        let mut abschneiden = false;
        if rest.is_empty() {
            // Geplant, aber nichts geschrieben, oder schon gekuerzt.
        } else if v.geplant == 0 {
            return Err(halt("Anhang ohne Vermerk"));
        } else if rest_laenge > v.geplant {
            return Err(halt("mehr als der vermerkte Anhang"));
        } else if rest_laenge == v.geplant {
            let (z, k2) = pruefe_zeilen(rest, &k)
                .map_err(|e| halt(format!("unbestätigter Eintrag beschädigt: {e}")))?;
            if z.len() != 1 {
                return Err(halt("unbestätigter Anhang ist nicht genau ein Eintrag"));
            }
            zeilen.extend(z);
            neu.laenge = v
                .laenge
                .checked_add(rest_laenge)
                .ok_or_else(|| halt("Laenge"))?;
            neu.kette = k2;
        } else if rest.contains(&b'\n') {
            return Err(halt("unvollständiger Anhang mit Zeilenende: beschädigt"));
        } else {
            abschneiden = true;
        }

        // Erst den ganzen Stand pruefen, dann schreiben.
        let (eintraege, stand) = nachrechnen(&zeilen)?;
        pruefe_echtanhang(&stand, &vermerk, &v, rest_laenge)?;
        if abschneiden {
            sichere(&quarantaene_pfad(pfad, v.laenge, rest), rest)?;
            datei
                .set_len(v.laenge)
                .map_err(|e| halt(format!("kürzen: {e}")))?;
        }
        // Der Vermerk beschreibt nur, was dauerhaft auf der Platte steht (K13-01): Ein nach
        // einem Fehler nur im Cache lesbarer Eintrag oder eine Kuerzung wird erst
        // synchronisiert, dann rueckt der Vermerk vor.
        if neu != v {
            sync(&datei, "Journal").map_err(|e| halt(format!("synchronisieren: {e}")))?;
            schreibe_atomar(&vermerk, neu.text().as_bytes()).map_err(halt)?;
        }
        Ok(Journal {
            pfad: pfad.to_owned(),
            vermerk,
            datei,
            laenge: neu.laenge,
            kette: neu.kette,
            eintraege,
            stand,
            gesperrt: None,
        })
    }

    /// Alle Eintraege nach dem Kopf, mit Art und Inhalt.
    pub fn eintraege(&self) -> &[(Art, String)] {
        &self.eintraege
    }

    pub fn stand(&self) -> &Stand {
        &self.stand
    }

    pub(crate) fn liegt_an(&self, pfad: &Path) -> bool {
        self.pfad == pfad
    }

    /// Der bestaetigte Stand: Laenge in Byte und Kette der letzten Zeile. Er gehoert in den
    /// Abendbericht, als Anker ausserhalb des Rechners (R38).
    pub fn bestaetigt(&self) -> (u64, String) {
        (self.laenge, self.kette.clone())
    }

    /// Prüft, ob ein belegter Abschnitt noch zum geöffneten, bestätigten Journal gehört.
    /// Für Zwischenspeicher genügt die Prüfsumme an der genauen Zeilengrenze.
    pub fn hat_abschnitt(&mut self, ende: u64, hash: &str) -> bool {
        if ende == self.laenge {
            return self.kette == hash;
        }
        if ende == 0 || ende > self.laenge {
            return false;
        }
        let ab = ende.saturating_sub(128 * 1024);
        let Ok(position) = self.datei.stream_position() else {
            return false;
        };
        let mut bytes = Vec::new();
        let lesung = self.datei.seek(SeekFrom::Start(ab)).and_then(|_| {
            (&self.datei)
                .take(ende.saturating_sub(ab))
                .read_to_end(&mut bytes)
        });
        let zurueck = self.datei.seek(SeekFrom::Start(position));
        if lesung.is_err()
            || zurueck.is_err()
            || u64::try_from(bytes.len()).ok() != Some(ende.saturating_sub(ab))
        {
            return false;
        }
        let Some(zeile) = bytes
            .strip_suffix(b"\n")
            .and_then(|b| b.rsplit(|n| *n == b'\n').next())
        else {
            return false;
        };
        let mut teile = zeile.splitn(3, |n| *n == b';');
        teile
            .next()
            .is_some_and(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
            && teile.next() == Some(hash.as_bytes())
    }

    /// Die Vergabe der Auftragskennungen hinter der letzten belegten Kennung (R24, 1·F09).
    /// Belegt werden kann nur eine groessere Kennung; zwei Vergaben fuer dieselben Nummern
    /// scheitern also spaetestens beim Belegen.
    pub fn kennungsvergabe(&self) -> Kennungsvergabe {
        Kennungsvergabe::nach(self.stand.letzte_kennung())
    }

    /// Haengt einen Eintrag an. Er wird vorher genauso geprueft wie beim Oeffnen.
    ///
    /// KI-Buchungen und Grenzabdruecke entstehen nur ueber `reserviere`, immer unter den
    /// heutigen Grenzen (K13-03). Aeltere stehen nur im Journal, das geoeffnet wird. Auftraege
    /// entstehen nur ueber `reserviere_auftrag` mit der Deckung des Kontowaechters, ihre
    /// Zustaende nur ueber `melde` und `gleiche_ab`.
    ///
    /// # Errors
    /// `Abgelehnt` fuer einen unzulaessigen Eintrag, fuer jeden KI-Eintrag, jeden Auftrag und
    /// jeden Auftragszustand; nichts wird
    /// geschrieben. `Halt` nach einem Schreib- oder Synchronisationsfehler; dann bleibt das
    /// Journal gesperrt.
    pub fn anhaengen(&mut self, art: Art, inhalt: &str) -> Result<(), JournalFehler> {
        match art {
            Art::Vorbereitung => Err(JournalFehler::Abgelehnt(
                "Vorbereitung nur über ihre geprüften Methoden".into(),
            )),
            Art::Ki | Art::KiAbrechnung | Art::KiAufruf | Art::KiGrenzen | Art::NeuroErgebnis => {
                Err(JournalFehler::Abgelehnt(
                    "KI-Einträge entstehen nur über reserviere".into(),
                ))
            }
            Art::KiBudget => Err(JournalFehler::Abgelehnt(
                "Budgetbelege entstehen nur über die bestätigte Budgetfreigabe".into(),
            )),
            Art::Jahresrahmen => Err(JournalFehler::Abgelehnt(
                "Jahresrahmenbelege entstehen nur über die persönliche Bestätigung".into(),
            )),
            Art::TopfUmbuchung => Err(JournalFehler::Abgelehnt(
                "Topfumbuchung nur als atomare Bargeldbuchung".into(),
            )),
            Art::Auftrag | Art::EchtVersand => Err(JournalFehler::Abgelehnt(
                "Aufträge entstehen nur über reserviere_auftrag".into(),
            )),
            Art::EchtAbgleich
            | Art::Zustand
            | Art::Stopp
            | Art::IbkrPilot
            | Art::IbkrVortag
            | Art::Ausstiegsabgleich => Err(JournalFehler::Abgelehnt(
                "Auftragszustände entstehen nur über melde und gleiche_ab".into(),
            )),
            Art::IbkrPapierStart => Err(JournalFehler::Abgelehnt(
                "IBKR-Papiereröffnung nur über eroeffne_ibkr_papier".into(),
            )),
            Art::IbkrPapierGeldbewegung => Err(JournalFehler::Abgelehnt(
                "IBKR-Papier-Geldbewegung nur über den vollständigen Papierabgleich".into(),
            )),
            Art::Kapitalmassnahme => Err(JournalFehler::Abgelehnt(
                "Kapitalmaßnahmen nur über buche_kapitalmassnahmen".into(),
            )),
            Art::Weltprognose => Err(JournalFehler::Abgelehnt(
                "Weltprognose nur über belege_weltprognose".into(),
            )),
            Art::Aufloesung => Err(JournalFehler::Abgelehnt(
                "Auflösung nur über loese_prognosen_auf".into(),
            )),
            Art::Abrechnungstag => Err(JournalFehler::Abgelehnt(
                "Abrechnungstag nur über beginne_abrechnung".into(),
            )),
            Art::PapierFreigabe => Err(JournalFehler::Abgelehnt(
                "Papierfreigabe nur über gebe_papier_frei".into(),
            )),
            Art::PapierHalt => Err(JournalFehler::Abgelehnt(
                "Papier-Halt nur über belege_papier_halt".into(),
            )),
            Art::NotbremseFreigabe => Err(JournalFehler::Abgelehnt(
                "Notbremsenfreigabe nur über schließe_wiederanlauf_ab".into(),
            )),
            Art::Wissensstichtag => Err(JournalFehler::Abgelehnt(
                "Wissensstichtag nur über belege_wissensstichtag".into(),
            )),
            Art::Format => Err(JournalFehler::Abgelehnt(
                "Die Umstellung entsteht nur über stelle_um".into(),
            )),
            Art::Beobachtung
            | Art::Topf
            | Art::Kurs
            | Art::Termin
            | Art::Nachricht
            | Art::RssAbruf
            | Art::Lehre
            | Art::Begruendung
            | Art::Abschluss => self.schreibe_eintrag(art, inhalt),
        }
    }

    /// Prueft und schreibt einen Eintrag jeder Art.
    fn schreibe_eintrag(&mut self, art: Art, inhalt: &str) -> Result<(), JournalFehler> {
        if let Some(grund) = &self.gesperrt {
            return Err(halt(format!("gesperrt nach Fehler: {grund}")));
        }
        if inhalt.chars().any(char::is_control) {
            return Err(JournalFehler::Abgelehnt("Steuerzeichen im Eintrag".into()));
        }
        pruefe_erstanlage(art, self.eintraege.is_empty())
            .map_err(|grund| JournalFehler::Abgelehnt(grund.into()))?;
        let mut stand = self.stand.clone();
        stand
            .anwenden(art, inhalt)
            .map_err(JournalFehler::Abgelehnt)?;
        let eintrag = format!("{};{inhalt}", art.name());
        let (z, k) = zeile(&self.kette, &eintrag);
        if let Err(grund) = self.schreibe(&z, &k) {
            self.gesperrt = Some(grund.clone());
            return Err(halt(grund));
        }
        self.stand = stand;
        self.eintraege.push((art, inhalt.to_string()));
        Ok(())
    }

    pub(crate) fn schreibe_vortag(&mut self, inhalt: &str) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::IbkrVortag, inhalt)
    }
    pub(crate) fn schreibe_ibkr_pilot(&mut self, inhalt: &str) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::IbkrPilot, inhalt)
    }

    /// Belegt den verifizierten EUR-Kontostand und legt den Langfristtopf gemeinsam an.
    /// Der Aufrufer prüft vorab, dass das Papierkonto ohne Positionen und Orders ist.
    pub fn eroeffne_ibkr_papier(&mut self, konto: &str, gesamt: Cent) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::IbkrPapierStart, &format!("{konto};{}", gesamt.0))
    }

    pub(crate) fn bestaetige_ibkr_papier_geldbewegung(
        &mut self,
        konto: &str,
        bewegung: &crate::IbkrPapierGeldbewegung,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::IbkrPapierGeldbewegung, &bewegung.text(konto))
    }

    /// Vermerkt den Plan, schreibt und synchronisiert die Zeile, rueckt den Stand vor.
    fn schreibe(&mut self, z: &str, k: &str) -> Result<(), String> {
        let n = als_u64(z.len())?;
        let plan = Vermerk {
            laenge: self.laenge,
            kette: self.kette.clone(),
            geplant: n,
        };
        schreibe_atomar(&self.vermerk, plan.text().as_bytes())?;
        self.datei
            .seek(SeekFrom::Start(self.laenge))
            .and_then(|_| self.datei.write_all(z.as_bytes()))
            .and_then(|()| sync(&self.datei, "Journal"))
            .map_err(|e| format!("schreiben: {e}"))?;
        #[cfg(test)]
        crate::postausgang::tests::abbruchpunkt();
        let laenge = self.laenge.checked_add(n).ok_or("Länge zu groß")?;
        let fertig = Vermerk {
            laenge,
            kette: k.to_string(),
            geplant: 0,
        };
        schreibe_atomar(&self.vermerk, fertig.text().as_bytes())?;
        self.laenge = laenge;
        self.kette = k.to_string();
        Ok(())
    }

    /// Prüft alle betroffenen Töpfe vor der ersten Buchung.
    pub fn buche_kapitalmassnahmen(
        &mut self,
        massnahmen: &[crate::kapitalmassnahme::Kapitalmassnahme],
    ) -> Result<(), JournalFehler> {
        let mut stand = self.stand.clone();
        for m in massnahmen {
            stand
                .anwenden(Art::Kapitalmassnahme, &m.text())
                .map_err(JournalFehler::Abgelehnt)?;
        }
        for m in massnahmen {
            self.schreibe_eintrag(Art::Kapitalmassnahme, &m.text())?;
        }
        Ok(())
    }

    /// Belegt eine Beobachtung (R40).
    ///
    /// # Errors
    /// Wie `anhaengen`.
    pub fn beobachte(&mut self, datum: Datum, text: &str) -> Result<(), JournalFehler> {
        self.anhaengen(Art::Beobachtung, &beobachtung_text(datum, text))
    }

    /// Belegt eine Begruendung: wer was warum entschieden oder unterlassen hat.
    ///
    /// # Errors
    /// Wie `anhaengen`; `Abgelehnt` auch bei leerem `wer` oder Text und bei `;` in `wer`.
    pub fn buche_topfgeld(&mut self, datum: Datum, nach_a: Cent) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::TopfUmbuchung, &format!("{datum};{}", nach_a.0))
    }

    pub fn belege_lehre(
        &mut self,
        datum: Datum,
        wer: &str,
        text: &str,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::Lehre, &begruendung_text(datum, wer, text))
    }

    pub fn begruende(&mut self, datum: Datum, wer: &str, text: &str) -> Result<(), JournalFehler> {
        if wer.contains(';') {
            return Err(JournalFehler::Abgelehnt("`;` in wer".into()));
        }
        self.anhaengen(Art::Begruendung, &begruendung_text(datum, wer, text))
    }

    /// Schliesst einen Tag ab, mit dem Hoechststand des Depotwerts bis dahin.
    ///
    /// # Errors
    /// Wie `anhaengen`; `Abgelehnt` auch, wenn das Datum nicht nach dem letzten Abschluss liegt
    /// oder der Hoechststand nicht positiv ist.
    pub fn schliesse_ab(
        &mut self,
        datum: Datum,
        hoechststand: Cent,
        abdruck: &str,
    ) -> Result<(), JournalFehler> {
        self.anhaengen(
            Art::Abschluss,
            &abschluss_text(&Abschluss {
                datum,
                hoechststand,
                abdruck: abdruck.to_string(),
            }),
        )
    }

    /// Loest genau die ausdruecklich bestaetigte Papier-Sperre nach erneutem Kontoabgleich.
    pub fn gebe_papier_frei(
        &mut self,
        gesehen: &str,
        konto: &dyn crate::Konto,
        bestaetigt_am: Zeitpunkt,
    ) -> Result<(), JournalFehler> {
        if self.kette != gesehen {
            return Err(JournalFehler::Abgelehnt(
                "Papierfreigabe: Journalstand hat sich geändert".into(),
            ));
        }
        if !depot_kern::Grenzen::standard().papier_freigabe_neue_messung() {
            return Err(JournalFehler::Abgelehnt(
                "Neue Papier-Verlustmessung ist nicht freigegeben".into(),
            ));
        }
        let bargeld = self.stand.papier_freigabe_bargeld().ok_or_else(|| {
            JournalFehler::Abgelehnt("Papierfreigabe: keine freigabefähige Sperre".into())
        })?;
        let abweichungen = crate::konto::abweichungen(&self.stand, &konto.auszug());
        if !abweichungen.is_empty() {
            return Err(JournalFehler::Abgelehnt(format!(
                "Papierfreigabe: Kontowächter {abweichungen:?}"
            )));
        }
        let tag = self
            .stand
            .abschluss()
            .ok_or_else(|| JournalFehler::Abgelehnt("Papierfreigabe ohne Abschluss".into()))?
            .datum;
        let basis = crate::stand::papier_freigabe_text(tag, bargeld);
        self.schreibe_eintrag(Art::PapierFreigabe, &format!("{basis};{bestaetigt_am}"))
    }

    /// Belegt den Halt des laufenden Papiertags mit seiner dauerhaften Grundkennung.
    pub fn belege_papier_halt(
        &mut self,
        datum: Datum,
        grund: crate::PapierHalt,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::PapierHalt, &format!("{datum};{}", grund.kennung()))
    }

    /// Schreibt nach erfolgreicher Pruefung den Abschluss und die Papier-Freigabe zusammen.
    pub fn schliesse_wiederanlauf_ab(
        &mut self,
        datum: Datum,
        abdruck: &str,
    ) -> Result<Cent, JournalFehler> {
        let hoechststand = self.stand().papier_bargeld().ok_or_else(|| {
            JournalFehler::Abgelehnt("Notbremsenfreigabe: Bargeld nicht berechenbar".into())
        })?;
        self.schreibe_eintrag(
            Art::NotbremseFreigabe,
            &abschluss_text(&Abschluss {
                datum,
                hoechststand,
                abdruck: abdruck.to_string(),
            }),
        )?;
        Ok(hoechststand)
    }

    /// Fixiert eine unabhaengige Weltprognose im laufenden Papiertag.
    pub fn belege_weltprognose(
        &mut self,
        beleg: &crate::weltprognose::PrognoseBeleg,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::Weltprognose, &beleg.als_text())
    }

    /// Löst alle fälligen Prognosen auf (#114) und liefert, wie viele es waren. Jede
    /// Auflösung folgt allein aus dem Stand; ein Wiederanlauf löst nichts doppelt auf.
    ///
    /// # Errors
    /// Wie `anhaengen`.
    pub fn loese_prognosen_auf(&mut self) -> Result<usize, JournalFehler> {
        let faellig = self.stand.faellige_aufloesungen();
        for a in &faellig {
            self.schreibe_eintrag(Art::Aufloesung, &a.text())?;
        }
        Ok(faellig.len())
    }

    /// Belegt einen Kurs mit Quelle, Abrufzeit und Abdruck der rohen Antwort, bevor er
    /// verwendet wird (R12).
    ///
    /// # Errors
    /// Wie `anhaengen`; `Abgelehnt` auch im Format 1 und bei einem Abruf vor dem letzten
    /// belegten.
    pub fn belege_kurs(&mut self, beleg: &KursBeleg) -> Result<(), JournalFehler> {
        self.anhaengen(Art::Kurs, &kursbeleg_text(beleg))
    }

    /// Belegt einen Termin mit Quelle, Abrufzeit und Abdruck der rohen Antwort (R39, R12). Ein
    /// geaenderter Termin wird unter seiner Kennung fortgeschrieben; ein unveraenderter wird
    /// nicht noch einmal geschrieben.
    ///
    /// # Errors
    /// Wie `anhaengen`; `Abgelehnt` auch im Format 1 und bei einem Abruf vor dem letzten
    /// belegten.
    pub fn belege_termin(&mut self, beleg: &TerminBeleg) -> Result<Fortschreibung, JournalFehler> {
        let ergebnis = match self.stand.termin(beleg.termin().kennung()) {
            Some(alt) if alt.termin() == beleg.termin() => return Ok(Fortschreibung::Unveraendert),
            Some(_) => Fortschreibung::Geaendert,
            None => Fortschreibung::Neu,
        };
        self.anhaengen(Art::Termin, &terminbeleg_text(beleg))?;
        Ok(ergebnis)
    }

    /// Belegt eine Nachricht mit Quelle, Abrufzeit und Abdruck der rohen Antwort (R40, R12).
    /// Dieselbe Nachricht (gleiche Zeit, gleicher Text) wird nicht noch einmal geschrieben;
    /// dann `false`.
    ///
    /// # Errors
    /// Wie `anhaengen`; `Abgelehnt` auch im Format 1 und bei einem Abruf vor dem letzten
    /// belegten.
    pub fn belege_nachricht(&mut self, beleg: &NachrichtBeleg) -> Result<bool, JournalFehler> {
        if self.stand.nachrichten().iter().any(|alt| alt.gleich(beleg)) {
            return Ok(false);
        }
        self.anhaengen(Art::Nachricht, &nachrichtbeleg_text(beleg))?;
        Ok(true)
    }

    /// Belegt den ganzen Stand eines Topfes im Papierdepot.
    ///
    /// # Errors
    /// Wie `anhaengen`.
    pub fn setze_topf(&mut self, topf: &Topf) -> Result<(), JournalFehler> {
        self.anhaengen(Art::Topf, &topf_text(topf))
    }

    /// Schreibt einen genehmigten Auftrag; die Deckung hat `reserviere_auftrag` geprueft.
    pub(crate) fn schreibe_auftrag(
        &mut self,
        topf: TopfId,
        auftrag: &GenehmigterAuftrag,
        ausstiegsreserve: Option<crate::stand::AusstiegsreserveBeleg>,
        kosten: Option<crate::stand::HandelskostenBeleg>,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(
            Art::Auftrag,
            &beleg_text(topf, auftrag, ausstiegsreserve, kosten),
        )
    }

    fn pruefe_echtprofil(&self, order: &depot_regelwerk::Auftrag) -> Result<(), JournalFehler> {
        use depot_kern::messlatte::ibkr::kaufprofil;
        let fehler =
            || JournalFehler::Abgelehnt("Echtprofil oder Gebührenrahmen passt nicht.".into());
        let stand = self.stand();
        let p = stand.echtprofil().ok_or_else(fehler)?;
        let nr = order.kennung.nr();
        if order.isin.als_str() != p.etf_isin {
            return Err(fehler());
        }
        if order.richtung == depot_regelwerk::Richtung::Kauf {
            let kauf = kaufprofil(p.startkapital, stand.erster_echtkauf(nr)).ok_or_else(fehler)?;
            if !depot_regelwerk::kauf_passt(&kauf, &order.isin, order.limit, order.stueck) {
                return Err(fehler());
            }
        } else {
            let wert = order.limit.mal_stueck(order.stueck).ok_or_else(fehler)?;
            let kosten = depot_kern::Grenzen::standard()
                .gebuehren()
                .fuer(wert)
                .ok_or_else(fehler)?;
            if kosten > stand.echtgebuehr(nr, order.richtung).ok_or_else(fehler)? {
                return Err(JournalFehler::Abgelehnt("Verkauf überschreitet die Gebührengrenze. Kein Versand, auch bei Schutzverkauf. Bestand und Gebühren bei IBKR prüfen.".into()));
            }
        }
        Ok(())
    }

    /// Belegt Reservierung und Absicht in genau einem synchronisierten Eintrag.
    /// Eine begonnene und noch nicht eindeutig beantwortete Order sperrt jeden
    /// weiteren Versuch. Der Beleg erteilt keine Versandfreigabe.
    pub fn beginne_echtversand(
        &mut self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
        auftrag: &GenehmigterAuftrag,
        kontrakt: u64,
        deckung: &crate::konto::Brokerdeckung<'_>,
        zeit: depot_kern::Zeitpunkt,
        frist: depot_kern::Zeitpunkt,
    ) -> Result<crate::echtversand::BegonnenerVersand<'_>, JournalFehler> {
        let ablehnen = |grund: &str| JournalFehler::Abgelehnt(grund.into());
        if self.pfad != bereich.daten().join("journal.txt") || auftrag.ist_papierprobe() {
            return Err(ablehnen(
                "Auftrag oder Journal gehört nicht zum Echtgeldbereich.",
            ));
        }
        bereich
            .pruefe_kontosperre()
            .map_err(|fehler| ablehnen(&fehler.to_string()))?;
        if self
            .stand()
            .offene_auftraege()
            .any(|lage| lage.zustand.beim_broker())
        {
            return Err(ablehnen(
                "Echtgeldversand ungeklärt. Erst mit dem Broker abgleichen.",
            ));
        }
        let auftragsdaten = auftrag.auftrag();
        self.pruefe_echtprofil(auftragsdaten)?;
        deckung
            .pruefe(self.stand(), auftragsdaten)
            .ok_or_else(|| ablehnen("Geld- oder Bestandsdeckung beim Broker fehlt."))?;
        let tag = zeit
            .frankfurt_tag()
            .ok_or_else(|| ablehnen("Frankfurter Handelstag fehlt."))?;
        let profil = self
            .stand()
            .echtprofil()
            .ok_or_else(|| ablehnen("Echtprofil fehlt."))?;
        let rahmen = echtrahmen_laden(bereich.basis(), bereich.konto(), tag, profil)?;
        let nach_auftrag = self
            .stand()
            .pruefe_langfrist_orderzahl(
                KiKontobereich::Echt,
                auftragsdaten.richtung,
                auftrag.beleg().anlass,
                tag,
                rahmen,
            )
            .map_err(JournalFehler::Abgelehnt)?;

        let maximum = self
            .stand()
            .echtgebuehr(auftragsdaten.kennung.nr(), auftragsdaten.richtung)
            .ok_or_else(|| ablehnen("Gebührengrenze fehlt."))?;
        if nach_auftrag.is_some()
            && self
                .stand()
                .gebuehren_mit_auftrag(tag, maximum)
                .is_none_or(|gebuehren| gebuehren > rahmen.gebuehren)
        {
            return Err(ablehnen("Jahresrahmen für Ordergebühren ausgeschöpft."));
        }
        self.pruefe_reservierung(&depot_kern::Grenzen::standard(), TopfId::A, auftrag, None)?;
        let versuch = crate::echtversand::Versandabsicht::neu(
            bereich.konto(),
            auftragsdaten.kennung.nr(),
            zeit,
            frist,
            Some(kontrakt),
        )
        .ok_or_else(|| ablehnen("Versandzeit oder Auftragskennung ungültig."))?;
        let beleg = beleg_text(TopfId::A, auftrag, None, None);
        let anker = (self.laenge, self.kette.clone());
        self.schreibe_eintrag(Art::EchtVersand, &versuch.text(bereich.konto(), &beleg))?;
        Ok(crate::echtversand::BegonnenerVersand::neu(
            self, versuch, anker,
        ))
    }

    /// Liest nur die eben geschriebene Zeile über das weiterhin exklusiv gesperrte Handle.
    pub(crate) fn versandzeile(&mut self, anker: &(u64, String)) -> Result<String, JournalFehler> {
        let v = lies_vermerk(&self.vermerk)?;
        if v.geplant != 0 || v.laenge != self.laenge || v.kette != self.kette {
            return Err(halt(
                "Journalvermerk weicht vom bestätigten Versandstand ab.",
            ));
        }
        let zeilen = lesecache_zeilen(&mut self.datei, anker.0, &v, &anker.1)?;
        let [zeile] = zeilen.as_slice() else {
            return Err(halt("Genau ein Versandbeleg erwartet."));
        };
        let Some((Art::EchtVersand, text)) = trenne(zeile) else {
            return Err(halt("Versandbeleg fehlt am Journalende."));
        };
        Ok(text.to_owned())
    }

    /// Übernimmt nur eine vollständige, zur gespeicherten Absicht passende Brokersicht.
    ///
    /// # Errors
    /// Falsche Konten werden abgewiesen. Unvollständige Füllungen und
    /// Gebührenwidersprüche bleiben als Beobachtung erhalten.
    /// Bei einer gebundenen Brokerkorrektur bleibt der Echtgeldbereich angehalten.
    pub fn gleiche_echt_ab(
        &mut self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
        nr: u64,
        order: crate::ibkr_auftrag::Brokerorder,
    ) -> Result<(), JournalFehler> {
        if self.pfad != bereich.daten().join("journal.txt")
            || order.konto != bereich.konto()
            || crate::bereich::Bereich::<crate::bereich::Echt>::laden(bereich.basis())
                .ok()
                .flatten()
                .as_ref()
                != Some(bereich)
        {
            return Err(JournalFehler::Abgelehnt(
                "Echtkonto passt nicht zum Journal".into(),
            ));
        }
        // Ausführungs-IDs auch bei einem später verworfenen Auszug sichern.
        let kosten = self.sichere_kostenlage(bereich, nr, &order);
        if let Err(fehler) = self.pruefe_schutzbestand(nr, &order) {
            crate::bereichshalt::setzen(bereich.daten()).map_err(JournalFehler::Halt)?;
            return Err(fehler);
        }
        kosten?;
        let beleg = match crate::ibkr_auftrag::Echtbeleg::neu(self.stand(), nr, order) {
            Err(fehler @ JournalFehler::Halt(_)) => {
                let _sperre =
                    crate::bereichshalt::sperren(bereich.daten()).map_err(JournalFehler::Halt)?;
                crate::bereichshalt::setze_unter_sperre(bereich.daten())
                    .map_err(JournalFehler::Halt)?;
                return Err(fehler);
            }
            sonst => sonst?,
        };
        if self.stand().echt_abgleiche.get(&nr) == Some(&beleg) {
            return Ok(());
        }
        self.schreibe_eintrag(Art::EchtAbgleich, &beleg.text())
    }

    // Kaufgrenze und gebundene Brokerwirklichkeit unterscheiden. Bei fehlender
    // Provision zuerst die Ausführungs-ID sichern. Das ist noch keine Buchung.
    fn sichere_kostenlage(
        &mut self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
        nr: u64,
        order: &crate::ibkr_auftrag::Brokerorder,
    ) -> Result<(), JournalFehler> {
        use crate::ibkr_auftrag::Echtbeleg;
        use JournalFehler::{Abgelehnt, Halt};
        if order.richtung != depot_regelwerk::Richtung::Kauf {
            return Ok(());
        }
        Echtbeleg::pruefe_bindung(self.stand(), nr, order).map_err(Abgelehnt)?;
        let tag = self
            .echtversand_absicht(nr)
            .and_then(|a| a.zeit().frankfurt_tag())
            .ok_or_else(|| Abgelehnt("Versandtag fehlt".into()))?;
        let maximum = self
            .stand()
            .echtgebuehr(nr, order.richtung)
            .ok_or_else(|| Abgelehnt("Gebührenrahmen fehlt".into()))?;
        let lage = match Kostenlage::ermittle(self.stand(), nr, order) {
            Ok(lage) => lage,
            Err(grund) => {
                crate::bereichshalt::setzen(bereich.daten()).map_err(Halt)?;
                return Err(Halt(grund.into()));
            }
        };
        let sperren = lage.widerspruch || lage.bekannt > maximum;
        // Jeden gesehenen Abruf vor der Buchung und vor einem Halt belegen, auch
        // bei vollständiger Provision. Verwirft der Kontovergleich danach die
        // Buchung oder bricht der Lauf nach dem Halt ab, sperrt ein späteres
        // Fehlen oder Ändern dieser Füllungen (#2243, #2247, #2267).
        // Gebuchte Werte prüft weiterhin Echtbeleg.
        if !self
            .stand()
            .beobachtungen()
            .iter()
            .any(|(_, t)| t == &lage.text)
            && let Err(fehler) = self.beobachte(tag, &lage.text)
        {
            crate::bereichshalt::setzen(bereich.daten()).map_err(Halt)?;
            return Err(fehler);
        }
        if sperren {
            let _lock = crate::bereichshalt::sperren(bereich.daten()).map_err(Halt)?;
            crate::bereichshalt::setze_unter_sperre(bereich.daten()).map_err(Halt)?;
        }
        if lage.strittig {
            return Err(Halt(
                "Vorgemerkte Provision widersprüchlich. Klärung erforderlich.".into(),
            ));
        }
        if lage.unvollstaendig {
            return Err(if sperren {
                Halt("Provision offen und Kostenklärung erforderlich.".into())
            } else {
                Abgelehnt("Ausführung vorgemerkt. Provision offen.".into())
            });
        }
        if lage.bekannt > maximum {
            let beleg = Echtbeleg::neu(self.stand(), nr, order.clone())?;
            let text = beleg.kostenhalt();
            if !self.stand().beobachtungen().iter().any(|(_, t)| t == &text) {
                self.beobachte(tag, &text)?;
            }
        }
        Ok(())
    }

    /// Historische Referenz für den lesenden Abgleich, auch nach einem Neustart.
    pub fn echtversand_absicht(&self, nr: u64) -> Option<crate::echtversand::Versandabsicht> {
        self.eintraege
            .iter()
            .rev()
            .filter(|(art, _)| *art == Art::EchtVersand)
            .filter_map(|(_, text)| {
                crate::echtversand::Versandabsicht::lesen(text).map(|(absicht, _)| absicht)
            })
            .find(|absicht| absicht.nr() == nr)
    }

    /// W4. Auch bei einer Störung eines der drei Speicherwege die anderen versuchen.
    /// Die Warnung hebt weder einen bestehenden Halt auf noch ändert sie einen Auftrag.
    pub fn schutz_ungewiss(
        &mut self,
        bereich: crate::postausgang::Meldebereich,
        tag: Datum,
        auftrag: &GenehmigterAuftrag,
    ) -> Result<String, JournalFehler> {
        use crate::postausgang::Meldebereich;
        let fehler = || JournalFehler::Halt("Schutz ungewiss. Journalpfad fehlt.".into());
        let ordner = self.pfad.parent().ok_or_else(fehler)?;
        let (stamm, name) = match bereich {
            Meldebereich::Papier => (ordner, "Papiergeld"),
            Meldebereich::Echt => (ordner.parent().ok_or_else(fehler)?, "Echtgeld"),
        };
        let a = auftrag.auftrag();
        let grund = crate::postausgang::Schutzgrund::fuer(auftrag.beleg());
        let mut text = format!(
            "{name} · Schutz ungewiss für {} Stück {}. Kein Versand. {}",
            a.stueck,
            a.isin,
            grund.hinweis()
        );
        let sperre = crate::bereichshalt::setzen(ordner);
        #[cfg(test)]
        crate::postausgang::tests::abbruchpunkt();
        if crate::postausgang::schutz_ungewiss(stamm, bereich, tag, grund).is_err() {
            text.push_str(" Handy-Hinweis konnte nicht gespeichert werden.");
        }
        if sperre.is_err() {
            text.push_str(" Bereichshalt konnte nicht gespeichert werden.");
        }
        self.begruende(tag, "Schutzkurs", &text)?;
        #[cfg(test)]
        crate::postausgang::tests::abbruchpunkt();
        sperre.map_err(JournalFehler::Halt)?;
        Ok(text)
    }

    /// Verriegelt die Auftragsstelle nach einem mehrdeutigen Brokerergebnis. Die
    /// bereits belegte Absicht sperrt weitere Versuche auch bei Schreibfehlern.
    pub fn halte_echtversand_an(
        &mut self,
        bereich: &crate::bereich::Bereich<crate::bereich::Echt>,
        nr: u64,
    ) -> Result<(), JournalFehler> {
        use crate::AuftragsZustand::{Gesendet, Unbekannt};
        if self.pfad != bereich.daten().join("journal.txt")
            || self.echtversand_absicht(nr).is_none()
        {
            return Err(JournalFehler::Abgelehnt(
                "Echtgeld-Versandabsicht fehlt im Journal.".into(),
            ));
        }
        let zustand = self.stand().auftrag(nr).map(|lage| lage.zustand);
        if !matches!(zustand, Some(Gesendet | Unbekannt)) {
            return Err(JournalFehler::Abgelehnt(
                "Echtgeldauftrag ist nicht im unklaren Versand.".into(),
            ));
        }
        crate::bereichshalt::setzen(bereich.daten()).map_err(JournalFehler::Halt)?;
        if zustand == Some(Unbekannt) {
            return Ok(());
        }
        self.schreibe_meldung(nr, &Meldung::Unbekannt)
    }

    pub(crate) fn schreibe_ausstiegsabgleich(
        &mut self,
        verkauf: u64,
        kaeufer: &[u64],
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(
            Art::Ausstiegsabgleich,
            &crate::stand::ausstiegsabgleich_text(verkauf, kaeufer),
        )
    }

    /// Stellt ein abgeschlossenes Journal im Format 1 auf Format 2 um (K16-02). Seine Auftraege
    /// bleiben, wie sie sind: belegt, im Topf gebucht, ohne Reservierung. Danach gelten fuer
    /// jeden neuen Eintrag Auftragszustaende und Deckung. Im Format 2 tut der Aufruf nichts.
    ///
    /// # Errors
    /// `Abgelehnt`, wenn ein Tag angefangen ist; sonst wie `anhaengen`.
    pub fn stelle_um(&mut self) -> Result<(), JournalFehler> {
        if self.stand().format() == FORMAT {
            return Ok(());
        }
        self.schreibe_eintrag(Art::Format, &FORMAT.to_string())
    }

    /// Fixiert die beim Start des Papiertags verfuegbare Weltlage.
    pub fn belege_wissensstichtag(
        &mut self,
        tag: Datum,
        zeit: depot_kern::Zeitpunkt,
    ) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::Wissensstichtag, &format!("{tag};{zeit}"))
    }

    /// Referenziert die zum Papiertag ausgewählten Originalbelege, ohne die Kurswerte zu kopieren.
    pub fn belege_kursgrundlage(
        &mut self,
        tag: Datum,
        auswahl: &Kurse,
    ) -> Result<(), JournalFehler> {
        let stand = self.stand();
        let Some((stichtag, belege)) = stand
            .wissensstichtag(tag)
            .zip(stand.kurse_bis_stichtag(tag))
        else {
            return Ok(());
        };
        let mut offen: std::collections::BTreeSet<_> =
            auswahl.alle().map(|(isin, _)| isin).collect();
        let mut text = String::from("v1");
        for (nr, beleg) in belege.iter().enumerate().rev() {
            if offen.is_empty() {
                break;
            }
            if beleg.abruf() <= stichtag
                && beleg.kurs().herkunft() == Herkunft::Quelle
                && auswahl.abruf(beleg.isin()) == Some(beleg.abruf())
                && auswahl.eintrag(beleg.isin()) == Some(beleg.kurs())
                && offen.remove(beleg.isin())
            {
                let _ = write!(text, " {nr}");
            }
        }
        if offen.is_empty() {
            self.begruende(tag, KURSGRUNDLAGE, &text)?;
        }
        Ok(())
    }

    /// Belegt den Handelstag vor der ersten Ausfuehrung und gibt faellige Erloese frei.
    pub fn beginne_abrechnung(&mut self, tag: Datum) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::Abrechnungstag, &tag.to_string())
    }

    /// Schreibt den naechsten Zustand eines Auftrags.
    pub(crate) fn schreibe_meldung(&mut self, nr: u64, m: &Meldung) -> Result<(), JournalFehler> {
        match self
            .stand()
            .stoppmeldung(nr, m)
            .map_err(JournalFehler::Abgelehnt)?
        {
            Some(text) => self.schreibe_eintrag(Art::Stopp, &text),
            None => self.schreibe_eintrag(Art::Zustand, &meldung_text(nr, m)),
        }
    }

    /// Verwaltungsbeleg für das Quellenkontingent; keine Beobachtung eines Papiertags.
    pub fn belege_rss_abruf(&mut self, quelle: &str, zeit: Zeitpunkt) -> Result<(), JournalFehler> {
        let a = crate::rss_abruf::RssAbruf::neu(quelle, zeit)
            .ok_or_else(|| JournalFehler::Abgelehnt("RSS-Quelle unbekannt".into()))?;
        self.schreibe_eintrag(Art::RssAbruf, &a.text())
    }

    pub fn starte_vorbereitung(
        &mut self,
        zeit: Zeitpunkt,
        fuer: Datum,
        ereignisse: Vec<String>,
    ) -> Result<(), JournalFehler> {
        if self.stand.seit_abschluss() > 0 {
            return Err(JournalFehler::Abgelehnt(
                "Papiertag nicht abgeschlossen".into(),
            ));
        }
        let e = crate::vorbereitung::Eintrag::Start {
            zeit,
            fuer,
            ereignisse,
        };
        self.schreibe_eintrag(Art::Vorbereitung, &e.text())
    }

    pub fn reserviere_vorbereitung(
        &mut self,
        start: Zeitpunkt,
        berater: BeraterId,
    ) -> Result<AufrufErlaubnis, Sperre> {
        self.reserviere_vorbereitung_mit_einstellung(start, berater, None)
    }

    pub fn reserviere_vorbereitung_mit_einstellung(
        &mut self,
        start: Zeitpunkt,
        berater: BeraterId,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        let datum = start.datum().ok_or(Sperre::Rechenfehler)?;
        let zyklus =
            u32::try_from(start.sekunden().div_euclid(86_400)).map_err(|_| Sperre::Rechenfehler)?;
        let wahl = einstellung.unwrap_or_else(|| BeraterEinstellung::standard(berater));
        let auswahl = einstellung.map(|p| p.auswahl);
        let bereich = KiKontobereich::Papier;
        let (buchung, deckel) = self.stand.ki().naechste_mit_einstellung(
            bereich,
            berater,
            datum,
            zyklus,
            crate::KiZweck::Vorbereitung,
            wahl,
        )?;
        let budget = self.ki_budget(bereich)?;
        self.stand
            .ki()
            .pruefe_bereichsbudget(bereich, &buchung, budget.paket)?;
        let e = crate::vorbereitung::Eintrag::Budget {
            start,
            abdruck: grenzabdruck_fuer_auswahl(auswahl),
            buchung: buchung.clone(),
            auswahl,
            bereich_belegt: budget.beleg.is_some(),
        };
        self.schreibe_eintrag(Art::Vorbereitung, &e.text())
            .map_err(|e| Sperre::Kassenbuch(format!("{e:?}")))?;
        Ok(AufrufErlaubnis::neu(
            buchung,
            deckel,
            wahl.auswahl,
            self.stand.ki().buchungen().len().saturating_sub(1),
            crate::KiZweck::Vorbereitung,
        ))
    }

    pub fn belege_vorbereitungsantwort(
        &mut self,
        start: Zeitpunkt,
        antwort: crate::VorbereitungsAntwort,
    ) -> Result<(), JournalFehler> {
        let e = crate::vorbereitung::Eintrag::Antwort { start, antwort };
        self.schreibe_eintrag(Art::Vorbereitung, &e.text())
    }

    /// Verankert Modell, Vorlage und Rohdaten-Abdrücke im Journal.
    pub fn belege_ki_aufruf(&mut self, aufruf: &crate::KiAufruf) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::KiAufruf, &aufruf.text())
    }

    /// Bestätigt Minderkosten einer passenden Reservierung; bei Schreibfehlern bleiben die Höchstkosten gebucht.
    pub fn rechne_ki_ab(&mut self, abrechnung: &crate::KiAbrechnung) -> Result<(), JournalFehler> {
        self.schreibe_eintrag(Art::KiAbrechnung, &abrechnung.text())
    }

    /// Reserviert einen NeuroSchlopf-Versuch genau einmal, noch vor jedem Versand.
    pub fn reserviere_neurofrage(
        &mut self,
        id: &NeuroAuftragId,
        wer: BeraterId,
        datum: Datum,
        zyklus: u32,
        einstellung: BeraterEinstellung,
        neuro_max: usize,
    ) -> Result<NeuroAufrufErlaubnis, NeuroSperre> {
        let ki = self.stand.ki();
        ki.pruefe_neuroauftrag(id, wer)?;
        self.pruefe_neurobudget(wer, datum, einstellung, neuro_max)?;
        let auswahl = einstellung.auswahl;
        let zweck = crate::KiZweck::Neurofrage;
        let bereich = KiKontobereich::Papier;
        let (buchung, deckel) =
            ki.naechste_mit_einstellung(bereich, wer, datum, zyklus, zweck, einstellung)?;
        let budget = self.ki_budget(bereich)?;
        ki.pruefe_bereichsbudget(bereich, &buchung, budget.paket)?;
        let text = crate::kasse::buchung_fuer(&buchung, zweck, Some(auswahl));
        let abdruck = grenzabdruck_fuer_auswahl(Some(auswahl));
        let nr = ki.buchungen().len();
        self.schreibe_eintrag(
            Art::Ki,
            &bereichsbeleg(
                format!("{text};{};{};{abdruck}", id.fall(), id.runde().text()),
                budget.beleg.is_some().then_some(bereich),
            ),
        )
        .map_err(|e| Sperre::Kassenbuch(format!("Journal: {e:?}")))?;
        Ok(NeuroAufrufErlaubnis {
            id: id.clone(),
            erlaubnis: AufrufErlaubnis::neu(buchung, deckel, auswahl, nr, zweck),
        })
    }

    fn pruefe_neurobudget(
        &self,
        wer: BeraterId,
        datum: Datum,
        einstellung: BeraterEinstellung,
        neuro_max: usize,
    ) -> Result<(), NeuroSperre> {
        let ki = self.stand.ki();
        if ki.neuroaufrufe_am(datum) >= neuro_max.min(crate::ki_einstellungen::MAX_NEURO_AUFRUFE) {
            return Err(NeuroSperre::NeuroTageslimit);
        }
        if self.stand.seit_abschluss() != 0 {
            return Err(NeuroSperre::PapierlaufOffen);
        }
        if depot_kern::liste::handelstag(datum)
            && self.stand.abschluss().is_none_or(|a| a.datum < datum)
        {
            let aufrufe = ki
                .buchungen()
                .iter()
                .filter(|b| b.berater == wer && b.datum == datum)
                .count();
            if aufrufe >= einstellung.max_aufrufe.saturating_sub(5) {
                return Err(Sperre::ErstmeinungReserviert.into());
            }
        }
        Ok(())
    }

    /// Neue Erlaubnis für denselben Fall nach verbuchtem Abbruch am Ausgabelimit.
    pub fn reserviere_neuro_wiederholung(
        &mut self,
        ergebnis: &NeuroErgebnis,
        datum: Datum,
        einstellung: BeraterEinstellung,
        neuro_max: usize,
    ) -> Result<NeuroAufrufErlaubnis, NeuroSperre> {
        let ki = self.stand.ki();
        if !ki.neurofragen().iter().any(|v| {
            v.buchung == ergebnis.buchung
                && v.id == ergebnis.id
                && v.wer == ergebnis.wer
                && v.datum == datum
        }) || ki.neuroergebnis_zur_buchung(ergebnis.buchung) != Some(ergebnis)
        {
            return Err(
                Sperre::Kassenbuch("Kein passender NeuroSchlopf-Erstversuch".into()).into(),
            );
        }
        self.pruefe_neurobudget(ergebnis.wer, datum, einstellung, neuro_max)?;
        let erlaubnis = self.schreibe_ki_wiederholung(ergebnis.buchung, Some(einstellung))?;
        Ok(NeuroAufrufErlaubnis {
            id: ergebnis.id.clone(),
            erlaubnis,
        })
    }

    /// Belegt Bewertung und Abrechnung gemeinsam. Wiederholtes Einspielen ist unschädlich.
    pub fn belege_neuroergebnis(&mut self, ergebnis: &NeuroErgebnis) -> Result<(), JournalFehler> {
        if self.stand.ki().neuroergebnis_zur_buchung(ergebnis.buchung) == Some(ergebnis) {
            return Ok(());
        }
        self.schreibe_eintrag(Art::NeuroErgebnis, &ergebnis.text())
    }

    fn ki_budget(&self, bereich: KiKontobereich) -> Result<KiBudgetStand, Sperre> {
        let daten = self.pfad.parent().ok_or(Sperre::Rechenfehler)?;
        let stand = budget_laden_mit_stand(daten, &self.stand)?;
        if stand.beleg.is_none() {
            bereich.pruefe_freigabe()?;
        } else if !self.liegt_an(&daten.join("journal.txt")) {
            return Err(Sperre::Kassenbuch(
                "Für die Budgetaufteilung muss das gemeinsame Kassenbuch geöffnet sein.".into(),
            ));
        }
        Ok(stand)
    }

    /// Validiert die Aufteilung unter der Journalsperre und speichert sie zusammen mit ihrem Beleg.
    pub fn setze_ki_budget(
        &mut self,
        daten: &Path,
        aenderung: KiBudgetAenderung<'_>,
        stand_passt: impl FnOnce() -> bool,
    ) -> Result<(), Sperre> {
        let _halt = self.sperre_ki_budget(daten)?;
        self.pruefe_ki_budget_aenderung(daten, aenderung, |stand| {
            stand.register.is_none() && stand.jahresregister.is_none() && stand_passt()
        })?;
        budget_schreiben(daten, aenderung.konto, aenderung.paket, aenderung.beleg)
    }

    /// Übernimmt Register, Budgetwirkung und ihren Beleg in derselben Journalbuchung.
    /// Die Standprüfung erhält die bereits unter den Schreibsperren gelesene Freigabe.
    pub fn setze_ki_budget_mit_register(
        &mut self,
        daten: &Path,
        aenderung: KiBudgetAenderung<'_>,
        register: &str,
        stand_passt: impl FnOnce(&KiBudgetStand) -> bool,
    ) -> Result<(), Sperre> {
        let _halt = self.sperre_ki_budget(daten)?;
        self.pruefe_ki_budget_aenderung(daten, aenderung, stand_passt)?;
        let text = budget_register_text(aenderung, register)?;
        self.schreibe_eintrag(Art::KiBudget, &text).map_err(|_| {
            Sperre::Kassenbuch("Die KI-Budgetaufteilung konnte nicht gespeichert werden.".into())
        })
    }

    /// Bestätigt genau eine bereichsgebundene Erhöhung, mit Schlüsselzähler und Beleg.
    pub fn setze_jahresrahmen(
        &mut self,
        daten: &Path,
        aenderung: JahresrahmenAenderung<'_>,
        stand_passt: impl FnOnce(&KiBudgetStand) -> bool,
    ) -> Result<(), JournalFehler> {
        if !self.liegt_an(&daten.join("journal.txt")) || self.gesperrt.is_some() {
            return Err(JournalFehler::Abgelehnt(
                "Der Jahresrahmen gehört ins gemeinsame Journal.".into(),
            ));
        }
        let _halt = crate::bereichshalt::sperren(daten).map_err(JournalFehler::Halt)?;
        if !aenderung.bezug.ist_eingerichtet(daten)
            || budget_konto_pruefen(daten, aenderung.register_konto).is_err()
        {
            return Err(JournalFehler::Abgelehnt(
                "Das Konto passt nicht mehr zur Bestätigung des Jahresrahmens.".into(),
            ));
        }
        let tag = aenderung
            .zeit
            .frankfurt_tag()
            .ok_or_else(|| JournalFehler::Abgelehnt("Zeitpunkt des Jahresrahmens fehlt.".into()))?;
        let bezug = aenderung.bezug;
        let rahmen = self.stand.jahresrahmen(bezug.bereich, bezug.konto, tag);
        let bisher = self
            .stand
            .jahresrahmen_beleg(bezug)
            .map_or(KEIN_BELEG, |beleg| beleg.abdruck.as_str());
        let budget = budget_laden_mit_stand(daten, &self.stand)
            .map_err(|e| JournalFehler::Halt(format!("Freigabestand: {e:?}")))?;
        if rahmen != aenderung.alt
            || bisher != aenderung.erwartet
            || budget.register_abdruck() != aenderung.register_erwartet
            || !stand_passt(&budget)
        {
            return Err(JournalFehler::Abgelehnt(
                "Der Jahresrahmen hat sich geändert. Bestätige den aktuellen Stand erneut.".into(),
            ));
        }
        self.schreibe_eintrag(Art::Jahresrahmen, &aenderung.text()?)
    }

    fn sperre_ki_budget(&self, daten: &Path) -> Result<File, Sperre> {
        if !self.liegt_an(&daten.join("journal.txt")) || self.gesperrt.is_some() {
            return Err(Sperre::Kassenbuch(
                "Für die Budgetaufteilung muss das gemeinsame Kassenbuch geöffnet sein.".into(),
            ));
        }
        crate::bereichshalt::sperren(daten).map_err(Sperre::Kassenbuch)
    }

    fn pruefe_ki_budget_aenderung(
        &self,
        daten: &Path,
        aenderung: KiBudgetAenderung<'_>,
        stand_passt: impl FnOnce(&KiBudgetStand) -> bool,
    ) -> Result<(), Sperre> {
        budget_konto_pruefen(daten, aenderung.konto)?;
        let stand = budget_laden_mit_stand(daten, &self.stand)?;
        if stand.abdruck != aenderung.erwartet || !stand_passt(&stand) {
            return Err(Sperre::Kassenbuch(
                "Der Budgetstand hat sich geändert. Bestätige die aktuelle Aufteilung erneut."
                    .into(),
            ));
        }
        pruefe_budgetdeckung(&self.stand, aenderung.tag, aenderung.paket)
    }

    /// Prüft den gesamten manuellen Simulationslauf mit der aktuellen Papiergeldaufteilung.
    pub fn pruefe_ki_simulationslauf(
        &self,
        datum: Datum,
        zyklus: u32,
        aufrufe_je_berater: u32,
        auswahl: [Modellwahl; 2],
    ) -> Result<(), (BeraterId, Sperre)> {
        let paket = self
            .ki_budget(KiKontobereich::Papier)
            .map_err(|grund| (BeraterId::Dachs, grund))?
            .paket;
        self.stand.ki().pruefe_simulationslauf_mit_budget(
            datum,
            zyklus,
            aufrufe_je_berater,
            auswahl,
            paket,
        )
    }

    pub fn pruefe_ki(
        &self,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
    ) -> Result<(), Sperre> {
        self.pruefe_ki_mit_einstellung(berater, datum, zyklus, zweck, None)
    }

    pub fn pruefe_ki_mit_einstellung(
        &self,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<(), Sperre> {
        self.pruefe_ki_im_bereich(
            KiKontobereich::Papier,
            berater,
            datum,
            zyklus,
            zweck,
            einstellung,
        )
    }

    /// Prüft den Bereichsanteil und das gemeinsame Monats- und Jahresbudget.
    pub fn pruefe_ki_im_bereich(
        &self,
        bereich: KiKontobereich,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<(), Sperre> {
        let paket = self.ki_budget(bereich)?.paket;
        let wahl = einstellung.unwrap_or_else(|| BeraterEinstellung::standard(berater));
        let ki = self.stand.ki();
        let (buchung, _) =
            ki.naechste_mit_einstellung(bereich, berater, datum, zyklus, zweck, wahl)?;
        ki.pruefe_bereichsbudget(bereich, &buchung, paket)
    }

    pub fn reserviere_fuer(
        &mut self,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
    ) -> Result<AufrufErlaubnis, Sperre> {
        self.reserviere_mit_einstellung(berater, datum, zyklus, zweck, None)
    }

    pub fn reserviere_mit_einstellung(
        &mut self,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        self.reserviere_ki_im_bereich(
            KiKontobereich::Papier,
            berater,
            datum,
            zyklus,
            zweck,
            einstellung,
        )
    }

    /// Reserviert nach Prüfung der Profilfreigabe im einzigen gemeinsamen Kassenbuch.
    /// Das geöffnete Journal hält die exklusive Sperre bis nach der dauerhaften Buchung.
    pub fn reserviere_ki_im_bereich(
        &mut self,
        bereich: KiKontobereich,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
        zweck: crate::KiZweck,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        let budget = self.ki_budget(bereich)?;
        let wahl = einstellung.unwrap_or_else(|| BeraterEinstellung::standard(berater));
        let ki = self.stand.ki();
        let (buchung, deckel) =
            ki.naechste_mit_einstellung(bereich, berater, datum, zyklus, zweck, wahl)?;
        ki.pruefe_bereichsbudget(bereich, &buchung, budget.paket)?;
        if zweck == crate::KiZweck::Neurofrage {
            return Err(Sperre::Kassenbuch(
                "NeuroSchlopf braucht einen belegten Auftrag".into(),
            ));
        }
        self.schreibe_ki(
            buchung,
            deckel,
            zweck,
            einstellung.map(|p| p.auswahl),
            budget.beleg.is_some().then_some(bereich),
        )
    }

    /// Reserviert bezogen auf einen abgerechneten Aufruf am Ausgabelimit genau einen Folgeversuch.
    pub fn reserviere_ki_wiederholung(
        &mut self,
        erste: usize,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        if self
            .stand
            .ki()
            .buchungsbeleg(erste)
            .is_some_and(|(zweck, _)| zweck == crate::KiZweck::Neurofrage)
        {
            return Err(Sperre::Kassenbuch(
                "NeuroSchlopf braucht einen belegten Auftrag".into(),
            ));
        }
        self.schreibe_ki_wiederholung(erste, einstellung)
    }

    fn schreibe_ki_wiederholung(
        &mut self,
        erste: usize,
        einstellung: Option<BeraterEinstellung>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        let ki = self.stand.ki();
        let (buchung, deckel, zweck, wahl) = ki.wiederholung_fuer(erste)?;
        let einstellung =
            einstellung.unwrap_or_else(|| BeraterEinstellung::standard(buchung.berater));
        if einstellung.auswahl != wahl {
            return Err(Sperre::Kassenbuch(
                "Modellwahl für Wiederholung geändert".into(),
            ));
        }
        let bereich = ki.buchungsbereich(erste).ok_or(Sperre::Rechenfehler)?;
        ki.pruefe_tageslimit(bereich, buchung.berater, buchung.datum, zweck, einstellung)?;
        let budget = self.ki_budget(bereich)?;
        ki.pruefe_bereichsbudget(bereich, &buchung, budget.paket)?;
        let nr = ki.buchungen().len();
        let text = crate::kasse::buchung_text_mit_modell(&buchung, Some(wahl));
        self.schreibe_eintrag(
            Art::Ki,
            &bereichsbeleg(
                format!("{text};wiederholung;{erste}"),
                budget.beleg.is_some().then_some(bereich),
            ),
        )
        .map_err(|e| Sperre::Kassenbuch(format!("Journal: {e:?}")))?;
        Ok(AufrufErlaubnis::neu(buchung, deckel, wahl, nr, zweck)
            .mit_lernbereich(Some(bereich), self.pfad.parent()))
    }

    fn schreibe_ki(
        &mut self,
        buchung: depot_ki::Buchung,
        deckel: depot_ki::KiDeckel,
        zweck: crate::KiZweck,
        auswahl: Option<Modellwahl>,
        belegbereich: Option<KiKontobereich>,
    ) -> Result<AufrufErlaubnis, Sperre> {
        let sperre = |e: JournalFehler| Sperre::Kassenbuch(format!("Journal: {e:?}"));
        let text = crate::kasse::buchung_fuer(&buchung, zweck, auswahl);
        let abdruck = grenzabdruck_fuer_zweck(auswahl, zweck);
        if zweck.ohne_handelsbeginn() {
            self.schreibe_eintrag(
                Art::Ki,
                &bereichsbeleg(format!("{text};{abdruck}"), belegbereich),
            )
            .map_err(sperre)?;
        } else {
            if !self.stand.ki().abdruck_aktuell(&abdruck) {
                self.schreibe_eintrag(
                    Art::KiGrenzen,
                    &bereichsbeleg(
                        abdruck,
                        belegbereich.filter(|bereich| *bereich == KiKontobereich::Echt),
                    ),
                )
                .map_err(sperre)?;
            }
            self.schreibe_eintrag(Art::Ki, &bereichsbeleg(text, belegbereich))
                .map_err(sperre)?;
        }
        let wahl = auswahl.unwrap_or_else(|| Modellwahl::standard(buchung.berater));
        Ok(AufrufErlaubnis::neu(
            buchung,
            deckel,
            wahl,
            self.stand.ki().buchungen().len().saturating_sub(1),
            zweck,
        )
        .mit_lernbereich(belegbereich, self.pfad.parent()))
    }

    pub fn reserviere(
        &mut self,
        berater: BeraterId,
        datum: Datum,
        zyklus: u32,
    ) -> Result<AufrufErlaubnis, Sperre> {
        self.reserviere_fuer(berater, datum, zyklus, crate::KiZweck::Erstmeinung)
    }
}

#[cfg(test)]
mod ki_bereichsprobe;

/// Nur für Fehlergegenproben: über den eigenen, weiterhin gesperrten Zugriff lesen.
#[cfg(test)]
impl Journal {
    pub(crate) fn test_dateiinhalt(&mut self) -> std::io::Result<Vec<u8>> {
        let position = self.datei.stream_position()?;
        self.datei.rewind()?;
        let mut bytes = Vec::new();
        let gelesen = self.datei.read_to_end(&mut bytes);
        let zurueck = self.datei.seek(SeekFrom::Start(position));
        gelesen?;
        zurueck?;
        Ok(bytes)
    }
}

// V1 und V2 belegen nur die Ausführungen. In V3 ist „?“ unbekannt,
// „0“ dagegen ein bestätigter Betrag. Kein Nachtrag ersetzt den Originalbeleg.
struct Kostenlage {
    text: String,
    bekannt: Cent,
    unvollstaendig: bool,
    widerspruch: bool,
    strittig: bool,
}

impl Kostenlage {
    fn ermittle(
        stand: &Stand,
        nr: u64,
        order: &crate::ibkr_auftrag::Brokerorder,
    ) -> Result<Self, &'static str> {
        use std::collections::{BTreeMap, BTreeSet};
        let alt = stand.echt_abgleiche.get(&nr);
        let mut widerspruch = order.korrektur || alt.is_some_and(|a| a.widerspricht(order));
        let mut strittig = false;
        let mut ids = BTreeSet::new();
        let mut betraege = BTreeMap::new();
        let mut spuren = Vec::new();
        let mut unvollstaendig = false;
        for f in &order.ausfuehrungen {
            if !depot_kern::ibkr_papier::ausfuehrungs_id_gueltig(&f.id)
                || !ids.insert(&f.id)
                || f.platz.contains([';', '|'])
                || f.platz.is_empty()
                || f.stueck == 0
                || f.kurs <= Cent::NULL
                || f.kurs > order.limit
                || f.gebuehr.is_some_and(|g| g < Cent::NULL)
            {
                return Err("Ausführungsdaten ungültig oder doppelt.");
            }
            let spur = format!(
                "{};{};{};{};{};{}",
                order.broker_id, f.id, f.platz, f.zeit, f.stueck, f.kurs.0
            );
            let betrag = f
                .gebuehr
                .map_or_else(|| "?".to_owned(), |g| g.0.to_string());
            spuren.push(format!("{spur};{betrag}"));
            unvollstaendig |= f.gebuehr.is_none();
            let gebucht = alt.and_then(|a| a.gebuehr(&f.id));
            betraege.insert(spur, (f.gebuehr.or(gebucht), gebucht.is_some()));
        }
        let einzeln = format!("echt-fuellung-v1;{nr};");
        let gemeinsam = format!("echt-fuellungen-v2;{nr};");
        let prefix = format!("echt-fuellungen-v3;{nr};");
        let fehlt = "Früher belegte Füllung fehlt oder weicht ab.";
        for (_, text) in stand.beobachtungen() {
            if let Some(gruppe) = text.strip_prefix(&prefix) {
                // Ein früherer Abruf ohne Füllung enthält noch keine ID.
                // Ein späterer leerer Abruf muss alle älteren Spuren prüfen.
                if gruppe.is_empty() {
                    continue;
                }
                for eintrag in gruppe.split('|') {
                    let (spur, wert) = eintrag.rsplit_once(';').ok_or(fehlt)?;
                    let (betrag, gebucht) = betraege.get_mut(spur).ok_or(fehlt)?;
                    if wert != "?" {
                        let cent = wert
                            .parse::<i64>()
                            .ok()
                            .filter(|v| *v >= 0)
                            .map(Cent)
                            .ok_or("Ungültige vorgemerkte Gebühr.")?;
                        if *betrag.get_or_insert(cent) != cent {
                            widerspruch = true;
                            // Für gebuchte IDs bleibt der unveränderte Originalbeleg
                            // maßgeblich. Vor Erstbuchung fehlt diese Entscheidung.
                            strittig |= !*gebucht;
                        }
                    }
                }
            } else if text
                .strip_prefix(&einzeln)
                .is_some_and(|s| !betraege.contains_key(s))
                || text
                    .strip_prefix(&gemeinsam)
                    .is_some_and(|g| g.split('|').any(|s| !betraege.contains_key(s)))
            {
                return Err(fehlt);
            }
        }
        // Bekannte Teilsumme je ID, auch bei wechselnden Lücken. Ein früherer
        // Betrag darf niemals die fehlende Provision für eine Buchung ersetzen.
        let bekannt = betraege
            .values()
            .filter_map(|(g, _)| *g)
            .try_fold(Cent::NULL, Cent::checked_add)
            .ok_or("Gebührenüberlauf.")?;
        spuren.sort_unstable();
        Ok(Self {
            text: format!("{prefix}{}", spuren.join("|")),
            bekannt,
            unvollstaendig,
            widerspruch,
            strittig,
        })
    }
}

mod schutzbestand;
pub use schutzbestand::Schutzbefund;
