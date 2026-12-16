//! Flüchtige Anzeigen pro Dienst und Bereich. Niemals für Handelsentscheidungen verwenden.
use crate::werkbank::{Art, Dienst};
use depot_journal::bereich::{Echt, Papier};
use depot_kern::Zeitpunkt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::marker::PhantomData;
use std::path::Path;
use std::sync::{MutexGuard, PoisonError};

pub(crate) struct Anzeigestand<B> {
    quelle: Option<u64>,
    version: u64,
    pub panel: Option<String>,
    art: PhantomData<B>,
}

impl<B> Default for Anzeigestand<B> {
    fn default() -> Self {
        Self {
            quelle: None,
            version: 0,
            panel: None,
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
        true
    }
}

#[derive(Default)]
pub(crate) struct Speicher {
    pub papier: Anzeigestand<Papier>,
    pub echt: Anzeigestand<Echt>,
    pub gemeinsam: Option<String>,
    betrieb: u64,
}

// Auch außerhalb des Dienstes schreiben Sammler und Journal. Nur Metadaten der
// Belegordner abfragen, nie Journalzeilen, Anhangspeicher oder Unterbäume durchlaufen.
fn dateien(ordner: &Path, h: &mut DefaultHasher) {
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
        if name.to_string_lossy().ends_with(".lock") || name == "echt" {
            continue;
        }
        if let Ok(m) = eintrag.metadata() {
            // Eine aktive Schreibsperre ändert weder Länge noch Änderungszeit.
            if name == "journal.txt" && m.is_file() {
                let frei =
                    std::fs::File::open(eintrag.path()).is_ok_and(|f| f.try_lock_shared().is_ok());
                frei.hash(h);
            }
            werte.push((name, m.len(), m.modified().ok()));
        }
    }
    werte.sort_unstable();
    werte.hash(h);
}

pub(crate) fn lesen(d: &Dienst, jetzt: Zeitpunkt) -> MutexGuard<'_, Speicher> {
    let mut s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
    let daten = d.wurzel.join("daten");
    let mut p = DefaultHasher::new();
    // Bei Tages- und Minutengrenzen werden Zeitplan und relative Texte neu geprüft.
    jetzt.sekunden().div_euclid(60).hash(&mut p);
    {
        let z = d.sperre();
        (z.lage_veraltet, z.lage.is_some(), z.naechste_nr, z.neustart).hash(&mut p);
        format!(
            "{:?}{:?}{:?}",
            z.zeitplan,
            z.berater_warten,
            z.neuro_wartet()
        )
        .hash(&mut p);
        for a in z.aktive_auftraege() {
            (
                a.nr,
                a.protokoll.len(),
                a.protokoll.last(),
                &a.hinweis,
                jetzt.sekunden(),
            )
                .hash(&mut p);
        }
        (
            z.verlauf.front().map(|a| a.nr),
            z.warteschlange.len(),
            &z.update_meldung,
        )
            .hash(&mut p);
    }
    if d.lokale_ki
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .aktiv()
        || d.neuro
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .aktiv()
        || d.desktopdialog
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    {
        jetzt.sekunden().hash(&mut p);
    }
    let mut e = p.clone();
    for name in ["not-halt", "not-halt-kontoverwechslung"] {
        std::fs::symlink_metadata(daten.join(name))
            .map(|m| (m.len(), m.modified().ok()))
            .map_err(|x| x.kind())
            .hash(&mut e);
    }
    dateien(&daten.join("echt"), &mut e);
    dateien(&daten, &mut p);
    if let Some(konto) = crate::ibkr_papier::konto(d) {
        dateien(&daten.join("ibkr-papier").join(konto), &mut p);
        // Wechsel der 900-s-Frische auch mitten in einer Minute erkennen.
        format!("{:?}", crate::ib_gateway_start::anmeldung(d, jetzt)).hash(&mut p);
    }
    let papier = s.papier.erneuern(p.finish());
    let echt = s.echt.erneuern(e.finish());
    if papier || echt {
        s.gemeinsam = None;
        s.betrieb = s.betrieb.saturating_add(1);
    }
    s
}

pub(super) fn takt(d: &Dienst, jetzt: Zeitpunkt) -> Vec<u8> {
    let bereit = !d.update_offen();
    let update = {
        let z = d.sperre();
        z.auftrag_stand(Art::Update).is_some() || z.neustart
    };
    let s = lesen(d, jetzt);
    let text = format!(
        r#"<i data-start="{}" data-bereit="{}" data-update-laeuft="{}" data-version="{}-{}-{}"></i>"#,
        d.start,
        if bereit { "ja" } else { "nein" },
        if update { "ja" } else { "nein" },
        s.papier.version,
        s.echt.version,
        s.betrieb
    );
    crate::http::antwort(200, crate::HTML, text.as_bytes())
}
