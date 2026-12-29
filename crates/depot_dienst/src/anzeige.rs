//! Flüchtige Anzeigen pro Dienst und Bereich. Niemals für Handelsentscheidungen verwenden.
use crate::werkbank::{Art, Dienst};
use depot_journal::bereich::{Echt, Papier};
use depot_kern::Zeitpunkt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::{MutexGuard, PoisonError};
use std::time::Instant;

mod zaehler;
pub(crate) use zaehler::Baustein;
use zaehler::{Quellen, Zaehler};

pub(crate) const BUDGET_BELEGT: &str = "Das gemeinsame Journal ist gerade belegt. Budget und Schlüsselstatus werden beim nächsten Abruf geprüft.";

/// Die früheren direkten Lesungen der Seiten behalten ihre Sperrsemantik.
/// Auch ein warmer Cache liefert bei einem exklusiven Schreiber kein Ergebnis.
/// Im Rückruf keine Dienstsperren nehmen.
pub(super) fn journal_lesend<T>(
    d: &Dienst,
    auslesen: impl FnOnce(&depot_journal::Stand) -> T,
) -> Result<T, depot_journal::JournalFehler> {
    let mut cache = d
        .depot_lesecache
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let (stand, _) = cache.lesen(&d.wurzel.join("daten/journal.txt"), u64::MAX)?;
    Ok(auslesen(stand))
}

/// Nur ein sicher negatives Ergebnis spart das exklusive Öffnen. Das Angebot
/// selbst und sein Abdruck kommen weiterhin aus der vollständigen Prüfung.
pub(super) fn papierangebot(d: &Dienst) -> Option<depot_lage::PapierFreigabeAngebot> {
    if matches!(
        journal_lesend(d, depot_journal::Stand::papier_freigabe_bargeld),
        Ok(None)
    ) {
        return None;
    }
    depot_lage::papier_freigabe_angebot(&d.wurzel)
}

/// Nur für die Anzeige. Eine exklusive Sperre erlaubt weder eine Buchung
/// noch die ungeprüfte Übernahme eines früheren Standes.
pub(crate) fn gemeinsames_journal<T>(
    d: &Dienst,
    auslesen: impl FnOnce(&depot_journal::Stand) -> T,
) -> Result<T, depot_journal::JournalFehler> {
    use depot_journal::{Journal, JournalFehler};
    const GRENZE: u64 = 32 * 1024 * 1024;
    let pfad = d.wurzel.join("daten/journal.txt");
    let mut cache = d
        .depot_lesecache
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    match cache.lese_anzeige(&pfad, u64::MAX) {
        Ok((stand, _)) => Ok(auslesen(stand)),
        // Nur Systeme ohne obligatorische Byte-Sperre können kalt nachlesen.
        Err(JournalFehler::Belegt) if !cfg!(windows) => {
            drop(cache);
            Journal::pruefe_im_hintergrund(&pfad, GRENZE, &mut || Ok(()), |stand, _, _, _, _| {
                auslesen(stand)
            })
        }
        Err(fehler) => Err(fehler),
    }
}

pub(crate) struct Anzeigestand<B> {
    quelle: Option<u64>,
    version: u64,
    pub panel: Option<String>,
    pub auswertung: Option<String>,
    pub chronik: Option<String>,
    pub instrumente: Option<crate::analyse::instrumente::Messung>,
    art: PhantomData<B>,
}

impl<B> Default for Anzeigestand<B> {
    fn default() -> Self {
        Self {
            quelle: None,
            version: 0,
            panel: None,
            auswertung: None,
            chronik: None,
            instrumente: None,
            art: PhantomData,
        }
    }
}
impl<B> Anzeigestand<B> {
    fn erneuern(&mut self, quelle: u64) -> bool {
        if self.quelle == Some(quelle) {
            return false;
        }
        self.version = self.version.saturating_add(1);
        self.quelle = Some(quelle);
        self.panel = None;
        self.auswertung = None;
        self.chronik = None;
        self.instrumente = None;
        true
    }
}

#[derive(Default)]
pub(crate) struct Speicher {
    pub(crate) zaehler: Zaehler,
    pub papier: Anzeigestand<Papier>,
    pub echt: Anzeigestand<Echt>,
    pub gemeinsam: Option<String>,
    pub uebersicht: Option<String>,
    pub aufgaben: Option<std::sync::Arc<crate::aufgaben::Aufgabenstand>>,
    pub front: Option<String>,
    pub lage: Option<std::sync::Arc<crate::lagezeile::Lage>>,
    pub echtstand: Option<std::sync::Arc<crate::echtstand::Stand>>,
    pub(super) betrieb: u64,
    pub(crate) aufgaben_versuch: Option<i64>,
    pub(crate) aufgaben_faellig: bool,
    pub(crate) journalwartezeiten: crate::aufgaben::Journalwartezeiten,
    pub letzte_aufgaben: Option<crate::aufgaben::Rueckblick>,
}

// Auch außerhalb des Dienstes schreiben Sammler und Journal. Nur Metadaten der
// Belegordner abfragen, nie Journalzeilen, Anhangspeicher oder Unterbäume durchlaufen.
fn dateien(ordner: &Path, separat: &[&str], h: &mut DefaultHasher) {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(e) => e,
        Err(e) => {
            e.kind().hash(h);
            return;
        }
    };
    let mut werte = Vec::new();
    for eintrag in eintraege.flatten() {
        let name = eintrag.file_name();
        let text = name.to_string_lossy();
        if text.ends_with(".lock") || name == "echt" || separat.contains(&text.as_ref()) {
            continue;
        }
        if let Ok(m) = eintrag.metadata() {
            werte.push((name, m.len(), m.modified().ok()));
        }
    }
    werte.sort_unstable();
    werte.hash(h);
}

// Konto und Abruf werden ohnehin gelesen. Eine nachlaufende Verzeichniszeit
// darf keine zweite Version auslösen, ein neuer Betrag mit gleicher Zeit schon.
fn papierquelle(d: &Dienst, daten: &Path, jetzt: Zeitpunkt, h: &mut DefaultHasher) {
    use depot_kern::ibkr_papier::KONTO_DATEI;

    let Some(konto) = crate::ibkr_papier::konto(d) else {
        dateien(daten, &[], h);
        return;
    };
    dateien(daten, &[KONTO_DATEI, "ibkr-papier"], h);
    konto.hash(h);
    let ordner = daten.join("ibkr-papier").join(&konto);
    dateien(&ordner, &["abrufstand.txt"], h);
    let abruf = depot_journal::ibkr_abruf::lesen(&d.wurzel, &konto).map_err(|e| e.kind());
    abruf.hash(h);
    if let Ok(Some(stand)) = abruf {
        // Die Frische wechselt nach 900 Sekunden auch innerhalb derselben Minute.
        crate::ib_gateway_start::einstufen(stand, jetzt).hash(h);
    }
}

fn quellen(d: &Dienst, jetzt: Zeitpunkt) -> Quellen {
    let daten = d.wurzel.join("daten");
    let mut p = DefaultHasher::new();
    let mut auftrag_aktiv = false;
    {
        let z = d.sperre();
        (z.lage_veraltet, z.lage.is_some(), z.naechste_nr, z.neustart).hash(&mut p);
        (
            z.zeitplan,
            &z.berater_warten,
            z.neuro_wartet(),
            &z.letzter_einsatz,
        )
            .hash(&mut p);
        // Der Windows-Dialog kann ohne neuen Journal- oder Dateieintrag enden.
        if z.update_angebot().is_some_and(|a| a.abdruck.is_some()) {
            std::mem::discriminant(&d.update_freigabe(&z)).hash(&mut p);
        }
        for a in z.aktive_auftraege() {
            auftrag_aktiv = true;
            (a.nr, a.protokoll.len(), a.protokoll.last(), &a.hinweis).hash(&mut p);
        }
        (
            z.verlauf.front().map(|a| a.nr),
            z.warteschlange.len(),
            &z.update_meldung,
        )
            .hash(&mut p);
    }
    // Die Bindung und das Ergebnis eines P7-Laufs können sich nach dem
    // Journalvergleich ändern. Die Sperre vor der lokalen KI wieder freigeben.
    let neuro_aktiv = {
        let neuro = d.neuro.lock().unwrap_or_else(PoisonError::into_inner);
        neuro.modellstand().hash(&mut p);
        neuro.aktiv()
    };
    let lokal_aktiv = d
        .lokale_ki
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .aktiv();
    let nebenlauf = neuro_aktiv
        || lokal_aktiv
        || d.desktopdialog
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
    nebenlauf.hash(&mut p);
    let betrieb = p.finish();
    let mut e = DefaultHasher::new();
    for name in ["not-halt", "not-halt-kontoverwechslung"] {
        std::fs::symlink_metadata(daten.join(name))
            .map(|m| (m.len(), m.modified().ok()))
            .map_err(|x| x.kind())
            .hash(&mut e);
    }
    let halt = e.finish();
    let mut echt = DefaultHasher::new();
    dateien(&daten.join("echt"), &[], &mut echt);
    let mut freigaben = DefaultHasher::new();
    depot_journal::freigaben::abnahme::anzeigequelle(&daten, jetzt).hash(&mut freigaben);
    let mut papier = DefaultHasher::new();
    papierquelle(d, &daten, jetzt, &mut papier);
    Quellen {
        minute: jetzt.sekunden().div_euclid(60),
        sekunde: (auftrag_aktiv || nebenlauf).then_some(jetzt.sekunden()),
        betrieb,
        halt,
        echt: echt.finish(),
        freigaben: freigaben.finish(),
        papier: papier.finish(),
    }
}

pub(super) fn zaehlertext(d: &Dienst) -> String {
    // Der Export selbst löst weder eine Quellenprüfung noch ein Verwerfen aus.
    let zaehler = d
        .anzeige
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .zaehler;
    zaehler.text()
}

fn hinweis_faellig(s: &Speicher, fenster: i64) -> bool {
    s.aufgaben.as_ref().is_some_and(|a| a.unvollstaendig())
        && s.aufgaben_versuch.is_none_or(|vorher| vorher < fenster)
}

// Beim Direktaufruf fehlt der vorherige Takt. Vor dem Zugriff auf eine
// abhängige Anzeige nur bei fälliger Nachprobe erneut die Quellen lesen.
pub(super) fn vor_abruf(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) {
    let faellig = {
        let s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
        s.aufgaben_faellig || hinweis_faellig(&s, jetzt.sekunden().div_euclid(5))
    };
    if faellig {
        crate::aufgaben::lesen(d, u, jetzt);
    }
}

pub(crate) fn lesen(d: &Dienst, jetzt: Zeitpunkt) -> MutexGuard<'_, Speicher> {
    let start = Instant::now();
    let quellen = quellen(d, jetzt);
    let (p, e) = quellen.schluessel();
    let mut s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
    let in_arbeit = s.papier.quelle.is_none() && s.papier.version != 0;
    let papier = s.papier.erneuern(p);
    let echt = s.echt.erneuern(e);
    // Auch nach Freigabe einer .lock-Datei ohne Nutzdatenänderung erneut prüfen.
    let fenster = jetzt.sekunden().div_euclid(5);
    let nachlesen = hinweis_faellig(&s, fenster);
    let abgelaufen = s.echtstand.as_ref().is_some_and(|a| a.veraltet(jetzt));
    s.zaehler
        .lesung(quellen, nachlesen, abgelaufen, in_arbeit, start);
    if papier || echt || abgelaufen {
        s.aufgaben_versuch = Some(fenster);
        s.aufgaben_faellig = false;
        s.aufgaben = None;
        s.lage = None;
        s.echtstand = None;
        s.echt_erneuern(echt);
        s.uebersicht_erneuern();
    } else if nachlesen {
        s.aufgaben_versuch = Some(fenster);
        s.aufgaben_faellig = true;
    }
    s
}

impl Speicher {
    pub(crate) fn echt_erneuern(&mut self, bereits_gezaehlt: bool) {
        if !bereits_gezaehlt {
            self.echt.version = self.echt.version.saturating_add(1);
        }
        self.echt.panel = None;
        self.echt.instrumente = None;
        self.gemeinsam = None;
        self.front = None;
    }

    pub(crate) fn uebersicht_erneuern(&mut self) {
        self.zaehler.verworfen();
        self.uebersicht = None;
        self.betrieb = self.betrieb.saturating_add(1);
    }
}

/// Aufwendige Berechnungen laufen ohne Anzeigesperre. Falls die Quelle währenddessen
/// wechselt, wird die Ausgabe verworfen. Ein unsteter Stand erhält keine Entwarnung.
pub(super) fn baustein<T: Clone>(
    d: &Dienst,
    jetzt: Zeitpunkt,
    typ: Baustein,
    feld: fn(&mut Speicher) -> &mut Option<T>,
    verwenden: bool,
    berechnen: impl Fn() -> T,
) -> Option<T> {
    lesbarer_baustein(d, jetzt, typ, feld, verwenden, || Some(berechnen()))
}

/// Eine vorübergehende Lesesperre darf keinen leeren Stand im Speicher hinterlassen.
pub(super) fn lesbarer_baustein<T: Clone>(
    d: &Dienst,
    jetzt: Zeitpunkt,
    typ: Baustein,
    feld: fn(&mut Speicher) -> &mut Option<T>,
    verwenden: bool,
    berechnen: impl Fn() -> Option<T>,
) -> Option<T> {
    for _ in 0..2 {
        let version = {
            let mut s = lesen(d, jetzt);
            if verwenden && let Some(inhalt) = feld(&mut s) {
                return Some(inhalt.clone());
            }
            s.betrieb
        };
        let start = Instant::now();
        let ergebnis = berechnen();
        let dauer = start.elapsed();
        let Some(ergebnis) = ergebnis else {
            d.anzeige
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .zaehler
                .berechnet(typ, dauer);
            return None;
        };
        let mut s = lesen(d, jetzt);
        s.zaehler.berechnet(typ, dauer);
        if s.betrieb == version {
            *feld(&mut s) = Some(ergebnis.clone());
            return Some(ergebnis);
        }
    }
    None
}

pub(super) fn takt(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> Vec<u8> {
    crate::http::antwort(200, crate::HTML, takt_text(d, u, jetzt).as_bytes())
}

pub(super) fn version(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let s = lesen(d, jetzt);
    format!("{}-{}-{}", s.papier.version, s.echt.version, s.betrieb)
}

pub(crate) fn takt_text(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    let depot = d.depot_version().map(|v| v.to_string()).unwrap_or_default();
    let (farbe, gpu) = d.tentakel.wert();
    let pflanzen = crate::ruhegarten::aktiv(d);
    let bereit = !d.update_offen();
    let update = {
        let z = d.sperre();
        z.auftrag_stand(Art::Update).is_some() || z.neustart
    };
    let mut s = lesen(d, jetzt);
    // Auch ohne Seitenwechsel aufgelöste Lesesperren sichtbar machen.
    if s.aufgaben_faellig {
        drop(s);
        crate::aufgaben::lesen(d, u, jetzt);
        s = lesen(d, jetzt);
    }
    // Während einer Schreibsperre später neu lesen. Im Leerlauf keine eigene
    // Lesesperre auf das Journal setzen, die einen Schreiber abweisen könnte.
    if s.papier
        .panel
        .as_ref()
        .is_some_and(|p| p.contains("in Arbeit"))
    {
        s.papier.quelle = None;
        drop(s);
        s = lesen(d, jetzt);
    }
    format!(
        r#"<i data-start="{}" data-bereit="{}" data-update-laeuft="{}" data-version="{}-{}-{}" data-depot="{depot}" data-gpu="{farbe}|{gpu}" data-pflanzen="{}"></i>"#,
        d.start,
        if bereit { "ja" } else { "nein" },
        if update { "ja" } else { "nein" },
        s.papier.version,
        s.echt.version,
        s.betrieb,
        if pflanzen { "an" } else { "aus" }
    )
}
