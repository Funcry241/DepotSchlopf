//! Der Papiertag als Programmschritt: Journal und Papierkonto aus dem Ordner `daten/` des
//! Projekts, Ausgabe als Zeilen. Aufgerufen von `run.cmd papier` (`depot_berater`), nach
//! `run.cmd kurse`. Beides bleibt auf dem eigenen Rechner (`.gitignore`, Export ohne `daten/`).

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use depot_journal::Journal;
use depot_kern::{Cent, Datum, Rundung, Topf, TopfId, Universum, Zeitpunkt};

use crate::lauf::{Beteiligte, HANDELSBUDGET};
use crate::papierdatei::Papierdatei;
use crate::papiertag::{Ausgang, papiertag_mit_modellreserve, tageskurse};
use crate::szenario::Berater;

/// Papiergeld je Topf beim ersten Papiertag: 5.000 Euro fuer Dachs (Topf A) und Maus (Topf B).
pub const START_JE_TOPF: Cent = Cent(500_000);

fn euro(c: Cent) -> String {
    depot_kern::Preis::aus_cent(c)
        .map_or_else(|| format!("{} Cent", c.0), depot_kern::Preis::euro_text)
}

/// Stand und Beträge, die der Eigentümer vor der Freigabe sieht.
#[derive(Clone, Debug)]
pub struct PapierFreigabeAngebot {
    pub abdruck: String,
    pub bargeld: Cent,
    pub hoechststand: Cent,
}

impl PapierFreigabeAngebot {
    pub fn neuer_start_text(&self) -> String {
        format!("{} EUR", euro(self.bargeld))
    }

    pub fn gesamtverlust_text(&self) -> String {
        let verlust = Cent(self.hoechststand.0.saturating_sub(self.bargeld.0).max(0));
        let bp = i128::from(verlust.0)
            .saturating_mul(10_000)
            .checked_div(i128::from(self.hoechststand.0))
            .unwrap_or_default();
        format!(
            "{} EUR ({},{:02} %)",
            euro(verlust),
            bp.div_euclid(100),
            bp.rem_euclid(100)
        )
    }
}

/// Der freigabefaehige Papierstand fuer die lokale Einrichtung.
pub fn papier_freigabe_angebot(wurzel: &Path) -> Option<PapierFreigabeAngebot> {
    let j = Journal::oeffnen(&wurzel.join("daten").join("journal.txt")).ok()?;
    let stand = j.stand();
    Some(PapierFreigabeAngebot {
        abdruck: j.bestaetigt().1,
        bargeld: stand.papier_freigabe_bargeld()?,
        hoechststand: stand.historischer_hoechststand()?,
    })
}

#[derive(Debug)]
pub enum PapierFreigabeFehler {
    Geaendert,
    Belegt,
    Abgelehnt(String),
}

/// Bestaetigt den angezeigten Stand unter derselben Journalsperre wie ein Papiertag.
pub fn papier_freigeben(
    wurzel: &Path,
    gesehen: &str,
    bestaetigt_am: Zeitpunkt,
) -> Result<(), PapierFreigabeFehler> {
    let daten = wurzel.join("daten");
    let mut j = Journal::oeffnen(&daten.join("journal.txt")).map_err(|e| match e {
        depot_journal::JournalFehler::Belegt => PapierFreigabeFehler::Belegt,
        e => PapierFreigabeFehler::Abgelehnt(format!("{e:?}")),
    })?;
    if j.bestaetigt().1 != gesehen {
        return Err(PapierFreigabeFehler::Geaendert);
    }
    let konto = Papierdatei::oeffnen(&daten.join("papierkonto.txt"), true, &[])
        .map_err(|e| PapierFreigabeFehler::Abgelehnt(format!("{e:?}")))?;
    j.gebe_papier_frei(gesehen, &konto, bestaetigt_am)
        .map_err(|e| PapierFreigabeFehler::Abgelehnt(format!("{e:?}")))
}

/// Lokale Papier-Einstellung. Ohne Datei gilt der festgeschriebene Standard.
///
/// # Errors
/// Die gespeicherte Einstellung ist unlesbar oder liegt außerhalb der Grenzen.
pub fn papier_mindesteinsatz(daten: &Path) -> Result<i64, String> {
    match std::fs::read_to_string(daten.join("mindesteinsatz.txt")) {
        Ok(text) => text
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|bp| (0..=10_000).contains(bp))
            .ok_or_else(|| "Mindesteinsatz: Erwartet werden 0 bis 10000 Basispunkte".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            Ok(depot_kern::Grenzen::standard().mindesteinsatz_bp())
        }
        Err(e) => Err(format!("Mindesteinsatz nicht lesbar: {e}")),
    }
}

/// Ein Papiertag mit den heute belegten Schlusskursen: Journal `daten/journal.txt`,
/// Papierkonto `daten/papierkonto.txt`. Liefert die Zeilen fuer die Ausgabe.
///
/// # Errors
/// Halt oder Fehler, als Text fuer die Ausgabe.
pub fn papier(
    wurzel: &Path,
    heute: Datum,
    universum: &Universum,
    dachs: &mut dyn Berater,
    maus: &mut dyn Berater,
) -> Result<Vec<String>, String> {
    papier_starten(wurzel, heute, universum, dachs, maus, false)
}

fn uhr() -> Option<Zeitpunkt> {
    let sekunden = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Zeitpunkt::aus_sekunden(i64::try_from(sekunden).ok()?)
}

fn start_erlaubt(wurzel: &Path) -> Result<(), String> {
    let daten = wurzel.join("daten");
    depot_journal::bereichshalt::pruefe_gemeinsam(&daten)?;
    if daten
        .join("update_offen.txt")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        return Err("Das Update ist noch nicht bestätigt. Kein Papiertag während der Probezeit; danach erneut starten.".into());
    }
    // Nach einem Sicherheitsabbruch des Sammlers beginnt kein Papiertag, auch nicht von Hand:
    // Seine Teilkurse werden nie verwendet (Maus, Restbefund zu #34).
    if let Some(grund) = depot_journal::kurssperre::kurssperre(&daten) {
        return Err(format!(
            "daten/{} liegt ({grund}). Kein Papiertag, bis ein Mensch geprüft und die Sperre \
             in der Einrichtung aufgehoben hat",
            depot_journal::kurssperre::KURSSPERRE
        ));
    }
    if depot_journal::bereichshalt::ist_bereichshalt(&daten, &daten)? {
        // Ausschließlich die unterbrochene, lesende Nachfrage. Der Halt bleibt gesetzt.
        let pfad = daten.join("journal.txt");
        if Journal::eingerichtet(&pfad).map_err(|e| format!("{e:?}"))? {
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            if depot_journal::schutzkurs::ausstehend(j.stand()).is_some() {
                let mut konto = Papierdatei::oeffnen(&daten.join("papierkonto.txt"), true, &[])?;
                crate::lauf::schutzkurs::wiederhole(&mut j, &mut konto, &uhr)
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
        return Err("Der Handel in diesem Bereich ist angehalten.".into());
    }
    depot_journal::bereichshalt::pruefe(&daten, &daten)
}

/// Startet den Papiertag mit optionaler Anlassprüfung für automatische Läufe.
pub fn papier_starten(
    wurzel: &Path,
    heute: Datum,
    universum: &Universum,
    dachs: &mut dyn Berater,
    maus: &mut dyn Berater,
    anlass_pruefen: bool,
) -> Result<Vec<String>, String> {
    start_erlaubt(wurzel)?;
    let mut zeilen = Vec::new();
    let pfad = wurzel.join("daten").join("journal.txt");
    let mut j = Journal::oeffnen(&pfad).map_err(|e| {
        format!(
            "Journal {}: {e:?}. Beim ersten Mal: run.cmd kurse einrichten",
            pfad.display()
        )
    })?;
    let start = [
        Topf::neu(TopfId::A, START_JE_TOPF).map_err(|e| format!("{e:?}"))?,
        Topf::neu(TopfId::B, START_JE_TOPF).map_err(|e| format!("{e:?}"))?,
    ];
    let depot = !j.stand().toepfe().is_empty();
    let mut konto =
        Papierdatei::oeffnen(&wurzel.join("daten").join("papierkonto.txt"), depot, &start)?;
    let mindesteinsatz_bp = papier_mindesteinsatz(&wurzel.join("daten"))?;
    dachs.setze_mindesteinsatz(mindesteinsatz_bp);
    maus.setze_mindesteinsatz(mindesteinsatz_bp);
    let mut beteiligte = Beteiligte {
        dachs,
        maus,
        konto: &mut konto,
        mindesteinsatz_bp,
        anlass_pruefen,
    };
    if let Some(zeit) = uhr() {
        let stichtag = j.stand().wissensstichtag(heute).unwrap_or(zeit).min(zeit);
        crate::schlopfmodell::vorbereiten(
            &wurzel.join("daten"),
            &mut j,
            stichtag,
            heute,
            beteiligte.dachs,
            beteiligte.maus,
        );
    }
    let begruendungen_vorher = j.stand().begruendungen().len();
    let ausgang =
        papiertag_mit_modellreserve(&mut j, heute, universum, &start, &mut beteiligte, &uhr);
    if let Some(f) = konto.fehler() {
        return Err(format!(
            "Papierkonto nicht geschrieben: {f}. Papierkonto und Journal weichen ab; der nächste Lauf hält an"
        ));
    }
    let ausgang = ausgang.map_err(|e| {
        let mut meldung = format!("{e:?}");
        for (_, wer, text) in j.stand().begruendungen().iter().skip(begruendungen_vorher) {
            if wer == HANDELSBUDGET {
                meldung.push('\n');
                meldung.push_str(text);
            }
        }
        meldung
    })?;
    let datum = match &ausgang {
        Ausgang::SchonAbgeschlossen(d) => {
            zeilen.push(format!(
                "Der Handelstag {d} ist schon abgeschlossen; nichts zu tun."
            ));
            *d
        }
        Ausgang::Abgeschlossen {
            datum,
            hoechststand,
        } => {
            zeilen.push(format!(
                "Papiertag {datum} abgeschlossen. Höchststand {} EUR.",
                euro(*hoechststand)
            ));
            *datum
        }
    };
    for (d, wer, text) in j.stand().begruendungen() {
        if *d == datum {
            zeilen.push(format!("  {wer}: {text}"));
        }
    }
    let kurse = tageskurse(j.stand(), universum).map_err(|e| format!("{e:?}"))?;
    for t in j.stand().toepfe().values() {
        let wert = t
            .wert_gerundet(&kurse.heute, Rundung::Ab)
            .map_or_else(|| "nicht bewertbar".into(), |w| format!("{} EUR", euro(w)));
        zeilen.push(format!(
            "  {:?}: Wert {wert}, Bargeld {} EUR, {} Positionen",
            t.id(),
            euro(t.bargeld()),
            t.positionen().len()
        ));
    }
    Ok(zeilen)
}
