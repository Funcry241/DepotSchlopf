//! Flüchtige Anzeigen pro Dienst und Bereich. Niemals für Handelsentscheidungen verwenden.
use crate::werkbank::{Art, Dienst};
use depot_journal::bereich::{Echt, Papier};
use depot_kern::Zeitpunkt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::{MutexGuard, PoisonError};
use std::time::Instant;

pub(crate) mod pruefung;
mod versionen;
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
    version: u64,
    pub panel: Option<String>,
    pub auswertung: Option<String>,
    pub chronik: Option<String>,
    pub instrumente: Option<std::sync::Arc<crate::analyse::instrumente::Messung>>,
    art: PhantomData<B>,
}

impl<B> Default for Anzeigestand<B> {
    fn default() -> Self {
        Self {
            version: 0,
            panel: None,
            auswertung: None,
            chronik: None,
            instrumente: None,
            art: PhantomData,
        }
    }
}
#[derive(Default)]
pub(crate) struct Speicher {
    pruefung: pruefung::Stand,
    pub(crate) zaehler: Zaehler,
    pub(super) teile: crate::teilstand::Abgleich,
    pub papier: Anzeigestand<Papier>,
    pub echt: Anzeigestand<Echt>,
    pub gemeinsam: Option<String>,
    pub uebersicht: Option<String>,
    pub aufgaben: Option<std::sync::Arc<crate::aufgaben::Aufgabenstand>>,
    pub front: Option<String>,
    pub lage: Option<std::sync::Arc<crate::lagezeile::Lage>>,
    pub echtstand: Option<std::sync::Arc<crate::echtstand::Stand>>,
    quellen: Option<Quellen>,
    versionen: versionen::Versionen,
    papier_nachlesen: bool,
    pub(crate) aufgaben_versuch: Option<i64>,
    pub(crate) aufgaben_faellig: bool,
    pub(crate) journalwartezeiten: crate::aufgaben::Journalwartezeiten,
    pub letzte_aufgaben: Option<crate::aufgaben::Rueckblick>,
}

// Auch außerhalb des Dienstes schreiben Sammler und Journal. Nur Metadaten der
// Belegordner abfragen, nie Journalzeilen, Anhangspeicher oder Unterbäume durchlaufen.
fn dateien(
    ordner: &Path,
    separat: &[&str],
    h: &mut DefaultHasher,
    journal: Option<&mut DefaultHasher>,
) {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(e) => e,
        Err(e) => {
            if let Some(j) = journal {
                e.kind().hash(j);
            }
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
            let geaendert = m.modified().ok();
            if name == "update_offen.txt" {
                crate::updatefrist_abgelaufen(geaendert).hash(h);
            }
            werte.push((name, m.len(), geaendert));
        }
    }
    werte.sort_unstable();
    if let Some(j) = journal {
        werte.retain(|eintrag| {
            let gemeinsam = eintrag.0 == "journal.txt" || eintrag.0 == "journal.vermerk";
            if gemeinsam {
                eintrag.hash(j);
            }
            !gemeinsam
        });
    }
    werte.hash(h);
}

// Konto und Abruf werden ohnehin gelesen. Eine nachlaufende Verzeichniszeit
// darf keine zweite Version auslösen, ein neuer Betrag mit gleicher Zeit schon.
fn papierquelle(d: &Dienst, daten: &Path, jetzt: Zeitpunkt, q: &mut Quellen) {
    use depot_kern::ibkr_papier::KONTO_DATEI;

    let mut papier = DefaultHasher::new();
    let mut journal = DefaultHasher::new();
    let konto = crate::ibkr_papier::konto(d);
    let getrennt: &[&str] = if konto.is_some() {
        &[
            KONTO_DATEI,
            "ibkr-papier",
            "not-halt",
            "not-halt-kontoverwechslung",
            "halt-generation.txt",
        ]
    } else {
        &[
            "not-halt",
            "not-halt-kontoverwechslung",
            "halt-generation.txt",
        ]
    };
    dateien(daten, getrennt, &mut papier, Some(&mut journal));
    q.journal = journal.finish();
    q.papier = papier.finish();
    let Some(konto) = konto else {
        return;
    };
    let mut praxis = DefaultHasher::new();
    konto.hash(&mut praxis);
    let ordner = daten.join("ibkr-papier").join(&konto);
    dateien(&ordner, &["abrufstand.txt"], &mut praxis, None);
    q.praxis = praxis.finish();
    let mut h = DefaultHasher::new();
    let abruf = depot_journal::ibkr_abruf::lesen(&d.wurzel, &konto).map_err(|e| e.kind());
    abruf.hash(&mut h);
    if let Ok(Some(stand)) = abruf {
        // Die Frische wechselt nach 900 Sekunden auch innerhalb derselben Minute.
        crate::ib_gateway_start::einstufen(stand, jetzt).hash(&mut h);
    }
    q.abruf = h.finish();
}

fn quellen(d: &Dienst, jetzt: Zeitpunkt) -> Quellen {
    let daten = d.wurzel.join("daten");
    let mut p = DefaultHasher::new();
    let zeitplan;
    let ki_budget;
    {
        let z = d.sperre();
        zeitplan = z.zeitplan.an;
        ki_budget = crate::ki_ausblick::budgetquelle(&z, jetzt.frankfurt_tag());
        crate::werkbank::wartezeit_nach_lauf(&z, Art::Sicherung, jetzt)
            .is_some()
            .hash(&mut p);
        (z.lage_veraltet, z.lage.is_some(), z.naechste_nr, z.neustart).hash(&mut p);
        (
            z.zeitplan,
            z.update_wartet_auf_ruhe(),
            std::mem::discriminant(&z.updateautomatik),
            &z.zeitplan_fehler,
            z.automatik_fehler(),
            &z.verlauf_vermerkfehler,
            z.echt_lesefenster.is_some(),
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
            (a.nr, a.protokoll.len(), a.protokoll.last(), &a.hinweis).hash(&mut p);
        }
        (
            z.verlauf.front().map(|a| a.nr),
            z.warteschlange.len(),
            &z.update_meldung,
            z.restwarnung(),
        )
            .hash(&mut p);
    }
    // Die Bindung und das Ergebnis eines P7-Laufs können sich nach dem
    // Journalvergleich ändern. Die Sperre vor der lokalen KI wieder freigeben.
    let mut ki = DefaultHasher::new();
    d.neuro
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .modellstand()
        .hash(&mut ki);
    d.lokale_ki
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .stand()
        .hash(&mut ki);
    let mut dialog = DefaultHasher::new();
    d.desktopdialog
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref()
        .map(crate::desktopdialog::Stand::anzeigestand)
        .hash(&mut dialog);
    let betrieb = p.finish();
    let mut e = DefaultHasher::new();
    for name in [
        "not-halt",
        "not-halt-kontoverwechslung",
        "halt-generation.txt",
    ] {
        std::fs::symlink_metadata(daten.join(name))
            .map(|m| (m.len(), m.modified().ok()))
            .map_err(|x| x.kind())
            .hash(&mut e);
    }
    let halt = e.finish();
    let mut echt = DefaultHasher::new();
    dateien(&daten.join("echt"), &[], &mut echt, None);
    let mut freigaben = DefaultHasher::new();
    depot_journal::freigaben::abnahme::anzeigequelle(&daten, jetzt).hash(&mut freigaben);
    let mut q = Quellen {
        minute: jetzt.sekunden().div_euclid(60),
        tag: jetzt.frankfurt_tag(),
        betrieb,
        ki_budget,
        halt,
        echt: echt.finish(),
        freigaben: freigaben.finish(),
        ki: ki.finish(),
        dialog: dialog.finish(),
        zeitplan,
        ..Quellen::default()
    };
    papierquelle(d, &daten, jetzt, &mut q);
    q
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
    // Ein direkter Echtabruf kann den Fehler vor dem ersten Aufgabenbild sehen.
    (s.aufgaben.as_ref().is_some_and(|a| a.unvollstaendig())
        || s.echtstand.as_ref().is_some_and(|e| e.status.fehler))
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
    pruefung::lesen(d, jetzt, None)
}

pub(crate) fn abschluss(d: &Dienst, jetzt: Zeitpunkt, fertig: Instant) -> MutexGuard<'_, Speicher> {
    pruefung::lesen(d, jetzt, Some(fertig))
}

fn aktualisieren(
    mut s: MutexGuard<'_, Speicher>,
    jetzt: Zeitpunkt,
    quellen: Quellen,
    start: Instant,
) -> MutexGuard<'_, Speicher> {
    let in_arbeit = std::mem::take(&mut s.papier_nachlesen);
    // Auch nach Freigabe einer .lock-Datei ohne Nutzdatenänderung erneut prüfen.
    let fenster = jetzt.sekunden().div_euclid(5);
    let nachlesen = hinweis_faellig(&s, fenster);
    let abgelaufen = s.echtstand.as_ref().is_some_and(|a| a.veraltet(jetzt));
    s.zaehler
        .lesung(quellen, nachlesen, abgelaufen, in_arbeit, start);
    // Änderungen der Budgetkarten und der externen Sicherung betreffen
    // ausschließlich Live und den jeweiligen Sicherungsabschnitt.
    s.teile.aktualisieren(quellen.ki_budget, quellen.sicherung);
    let allgemein = Quellen {
        ki_budget: 0,
        sicherung: false,
        ..quellen
    };
    let rueckblick_abgelaufen = s.rueckblick_abgelaufen(jetzt);
    if s.aktualisiere(allgemein, abgelaufen, in_arbeit, rueckblick_abgelaufen) {
        s.aufgaben_versuch = Some(fenster);
        s.aufgaben_faellig = false;
    } else if nachlesen {
        s.aufgaben_versuch = Some(fenster);
        s.aufgaben_faellig = true;
    }
    s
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
            if s.quellen_offen() {
                return None;
            }
            if verwenden && let Some(inhalt) = feld(&mut s) {
                return Some(inhalt.clone());
            }
            (s.version_fuer(typ), s.bedienung())
        };
        let start = Instant::now();
        let ergebnis = berechnen();
        let fertig = Instant::now();
        let dauer = fertig.saturating_duration_since(start);
        let Some(ergebnis) = ergebnis else {
            d.anzeige
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .zaehler
                .berechnet(typ, dauer);
            return None;
        };
        let mut s = abschluss(d, jetzt, fertig);
        s.zaehler.berechnet(typ, dauer);
        if s.quellen_offen() {
            return None;
        }
        if (s.version_fuer(typ), s.bedienung()) == version {
            *feld(&mut s) = Some(ergebnis.clone());
            return Some(ergebnis);
        }
    }
    None
}

pub(super) fn takt(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> Vec<u8> {
    crate::http::antwort(200, crate::HTML, takt_text(d, u, jetzt).as_bytes())
}

pub(super) fn version(d: &Dienst, jetzt: Zeitpunkt) -> (String, String) {
    let s = lesen(d, jetzt);
    (
        format!(
            "{}-{}-{}",
            s.papier.version,
            s.echt.version,
            s.version_gesamt()
        ),
        crate::teilstand::versionen(&s),
    )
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
        s.papier_nachlesen = true;
        drop(s);
        s = abschluss(d, jetzt, Instant::now());
    }
    format!(
        r#"<i data-start="{}" data-bereit="{}" data-update-laeuft="{}" data-version="{}-{}-{}" data-teilversionen="{}" data-depot="{depot}" data-gpu="{farbe}|{gpu}" data-pflanzen="{}"></i>"#,
        d.start,
        if bereit { "ja" } else { "nein" },
        if update { "ja" } else { "nein" },
        s.papier.version,
        s.echt.version,
        s.version_gesamt(),
        crate::teilstand::versionen(&s),
        if pflanzen { "an" } else { "aus" }
    )
}
