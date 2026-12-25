//! Der Verlauf ueber Neustarts: `daten/dienst_verlauf.txt`.
//!
//! Jeder Auftrag schreibt beim Start und beim Ende eine Zeile. Nach einem Neustart (Fenster zu,
//! Rechner neu gestartet, Absturz) zeigt die Oberflaeche so, was zuletzt lief und wie es endete.
//! Ein Start ohne Ende heisst: Der Dienst endete waehrend des Laufs. Was der Lauf geschafft hat,
//! steht im Journal, und das Lagebild zeigt den Stand (etwa einen angefangenen Papiertag als
//! Halt).
//!
//! Die Datei entscheidet nichts; sie dient nur der Anzeige. Zeilen:
//! `verlauf-v1;start;<kennung>;<art>;<anlass>;<start>` und
//! Bei einem Kurslauf darf nach Ende und Erfolg ein typisierter Kursbeleg folgen.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Path, PathBuf};

use crate::zeitplan::kursbeleg::Kursbeleg;
use depot_kern::{Datum, Zeitpunkt};

use crate::werkbank::{Anlass, Art, Auftrag, Frueher, VERLAUF, schreibe_bytes, schreibe_ganz};

const KOPF: &str = "verlauf-v1";

pub fn pfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("dienst_verlauf.txt")
}

fn anlass_kurz(a: Anlass) -> &'static str {
    match a {
        Anlass::Hand => "hand",
        Anlass::Zeitplan => "zeitplan",
        Anlass::Hintergrund => "hintergrund",
        Anlass::Dienststart => "dienststart",
    }
}

fn anlass_aus(k: &str) -> Option<Anlass> {
    match k {
        "hand" => Some(Anlass::Hand),
        "zeitplan" => Some(Anlass::Zeitplan),
        "hintergrund" => Some(Anlass::Hintergrund),
        "dienststart" => Some(Anlass::Dienststart),
        _ => None,
    }
}

fn kennung_gut(k: &str) -> bool {
    !k.is_empty() && k.len() <= 40 && k.bytes().all(|b| b.is_ascii_digit() || b == b'-')
}

/// Die Zeile beim Start.
pub fn start_zeile(a: &Auftrag) -> String {
    format!(
        "{KOPF};start;{};{};{};{}",
        a.kennung,
        a.art.kurz(),
        anlass_kurz(a.anlass),
        a.start.sekunden()
    )
}

/// Die Zeile beim Ende.
pub fn ende_zeile(a: &Auftrag) -> String {
    let mut zeile = format!(
        "{KOPF};ende;{};{};{};{};{};{}",
        a.kennung,
        a.art.kurz(),
        anlass_kurz(a.anlass),
        a.start.sekunden(),
        a.ende
            .map_or_else(|| "-".into(), |e| e.sekunden().to_string()),
        if a.erfolg == Some(true) {
            "ok"
        } else {
            "fehler"
        }
    );
    if let Some(k) = a.kursbeleg {
        zeile.push(';');
        zeile.push_str(&k.feld());
    }
    zeile
}

/// Ein gelesener Eintrag: Kennung, Art, Anlass, Start und, falls beendet, Ende und Erfolg.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Zeile {
    kennung: String,
    art: Art,
    anlass: Anlass,
    start: Zeitpunkt,
    ende: Option<(Option<Zeitpunkt>, bool)>,
    kursbeleg: Option<Kursbeleg>,
}

fn zeit(t: &str) -> Option<Zeitpunkt> {
    let s: i64 = t.parse().ok()?;
    (s.to_string() == t).then_some(())?;
    Zeitpunkt::aus_sekunden(s)
}

fn lies_zeile(z: &str) -> Option<Zeile> {
    let f: Vec<&str> = z.split(';').collect();
    let (kopf, typ, kennung, art, anlass, start) = (
        *f.first()?,
        *f.get(1)?,
        *f.get(2)?,
        *f.get(3)?,
        *f.get(4)?,
        *f.get(5)?,
    );
    if kopf != KOPF || !kennung_gut(kennung) {
        return None;
    }
    let mut zeile = Zeile {
        kennung: kennung.to_string(),
        art: Art::aus_kurz(art).or_else(|| {
            [Art::Gemini, Art::PapierAusgelassen, Art::Modelltest]
                .into_iter()
                .find(|a| a.kurz() == art)
        })?,
        anlass: anlass_aus(anlass)?,
        start: zeit(start)?,
        ende: None,
        kursbeleg: None,
    };
    match (typ, f.len()) {
        ("start", 6) => {}
        ("ende", 8 | 9) => {
            if let Some(feld) = f.get(8) {
                if !matches!(zeile.art, Art::KurseVon(_) | Art::Kurse) {
                    return None;
                }
                zeile.kursbeleg = Some(Kursbeleg::lies(feld)?);
            }
            let ende = match *f.get(6)? {
                "-" => None,
                t => Some(zeit(t)?),
            };
            let erfolg = match *f.get(7)? {
                "ok" => true,
                "fehler" => false,
                _ => return None,
            };
            zeile.ende = Some((ende, erfolg));
        }
        _ => return None,
    }
    Some(zeile)
}

/// Was nach einem Neustart vom Verlauf bekannt ist: die letzten Auftraege, neueste zuerst, und
/// die Zahl unlesbarer Zeilen.
#[derive(Debug, Default)]
pub struct Geladen {
    pub auftraege: Vec<Auftrag>,
    pub unlesbar: usize,
}

/// Für den Zeitstrahl bleibt je geplanter Auftragsart nur der jüngste Lauf
/// des jüngsten belegten Frankfurter Tages im Speicher.
#[derive(Debug, Default)]
pub(crate) struct ZeitstrahlVerlauf {
    tag: Option<Datum>,
    auftraege: Vec<Auftrag>,
    // Je Abrufart nur der letzte Versuch und Erfolg, ohne Protokolltexte.
    pub(crate) quellen: Vec<Auftrag>,
    pub(crate) sec_geprueft: Option<Zeitpunkt>,
}

impl ZeitstrahlVerlauf {
    pub(crate) fn finde(&self, tag: Datum, art: Art) -> Option<&Auftrag> {
        (self.tag == Some(tag)).then_some(())?;
        self.auftraege.iter().find(|a| a.art == art)
    }

    pub(crate) fn merke(&mut self, a: &Auftrag) {
        if a.art == Art::Termine
            && a.protokoll.iter().any(|zeile| {
                zeile
                    .strip_prefix("[Sammler] SEC: ")
                    .and_then(|rest| rest.split_once(" neue Meldungen, "))
                    .and_then(|(_, rest)| rest.split_once(" Antworten geprüft. Rohablage: "))
                    .is_some_and(|(anzahl, _)| anzahl.parse::<usize>().is_ok_and(|n| n > 0))
            })
        {
            self.sec_geprueft = self.sec_geprueft.max(a.ende);
        }
        if matches!(
            a.art,
            Art::Kurse | Art::KurseVon(_) | Art::Nachrichten | Art::Termine
        ) {
            let gleich = |b: &Auftrag| b.art == a.art && b.erfolg == a.erfolg;
            if !self.quellen.iter().any(|b| gleich(b) && b.start > a.start) {
                self.quellen.retain(|b| !gleich(b));
                self.quellen.push(Auftrag {
                    protokoll: Vec::new(),
                    hinweis: None,
                    ..a.clone()
                });
            }
        }
        if a.anlass != Anlass::Zeitplan
            || !matches!(
                a.art,
                Art::Termine
                    | Art::KurseVon(_)
                    | Art::Papier
                    | Art::PapierAusgelassen
                    | Art::IbkrAbgleich
            )
        {
            return;
        }
        let Some(tag) = a.start.frankfurt_tag() else {
            return;
        };
        if self.tag.is_some_and(|letzter| tag < letzter) {
            return;
        }
        if self.tag != Some(tag) {
            self.tag = Some(tag);
            self.auftraege.clear();
        }
        let beleg = Auftrag {
            nr: a.nr,
            kennung: a.kennung.clone(),
            art: a.art,
            anlass: a.anlass,
            start: a.start,
            ende: a.ende,
            erfolg: a.erfolg,
            protokoll: Vec::new(),
            hinweis: None,
            frueher: a.frueher,
            update_pause: None,
            kursbeleg: a.kursbeleg,
        };
        match self.auftraege.iter_mut().find(|alt| alt.art == a.art) {
            Some(alt) if (a.start, a.nr) > (alt.start, alt.nr) => *alt = beleg,
            Some(_) => {}
            None => self.auftraege.push(beleg),
        }
    }
}

/// Liest den Verlauf. Ein Start ohne Ende wird als unterbrochen gezeigt.
pub fn lies(text: &str) -> Geladen {
    lies_bis(text.as_bytes(), VERLAUF)
}

/// Liest den gewählten Zeitraum ohne die Kürzung der Live-Ansicht und ohne zu schreiben.
pub(crate) fn lies_zeitraum(text: &str, von: depot_kern::Datum, bis: depot_kern::Datum) -> Geladen {
    let mut gelesen = lies_bis(text.as_bytes(), usize::MAX);
    gelesen.auftraege.retain(|lauf| {
        lauf.start
            .in_frankfurt()
            .is_some_and(|(tag, ..)| (von..=bis).contains(&tag))
            || lauf
                .ende
                .and_then(Zeitpunkt::in_frankfurt)
                .is_some_and(|(tag, ..)| (von..=bis).contains(&tag))
    });
    gelesen
}

fn lies_bis(text: &[u8], max: usize) -> Geladen {
    let mut zeilen: Vec<Zeile> = Vec::new();
    let mut positionen = std::collections::BTreeMap::new();
    let mut unlesbar = 0_usize;
    for z in text.split_inclusive(|&b| b == b'\n') {
        let zeile = z
            .strip_suffix(b"\n")
            .and_then(|z| std::str::from_utf8(z).ok());
        let zeile = zeile.map(|z| z.strip_suffix('\r').unwrap_or(z));
        if zeile == Some("") {
            continue;
        }
        match zeile.and_then(lies_zeile) {
            Some(neu) => match positionen
                .get(&neu.kennung)
                .and_then(|&i| zeilen.get_mut(i))
            {
                Some(alt) if neu.ende.is_some() => *alt = neu,
                Some(_) => unlesbar = unlesbar.saturating_add(1),
                None => {
                    positionen.insert(neu.kennung.clone(), zeilen.len());
                    zeilen.push(neu);
                }
            },
            None => unlesbar = unlesbar.saturating_add(1),
        }
    }
    let auftraege = zeilen
        .into_iter()
        .rev()
        .take(max)
        .map(|z| {
            let (ende, erfolg, frueher, protokoll) = match z.ende {
                Some((ende, erfolg)) => (
                    ende,
                    erfolg,
                    Frueher::Beendet,
                    "Vor dem letzten Neustart des Dienstes. Für diesen Lauf liegt kein gespeichertes Diagnoseprotokoll vor.",
                ),
                None => (
                    None,
                    false,
                    Frueher::Unterbrochen,
                    "Unterbrochen: Der Dienst endete während dieses Laufs (Fenster geschlossen, \
                     Rechner neu gestartet oder Absturz). Was der Lauf geschafft hat, steht im \
                     Journal; das Lagebild zeigt den Stand und was noch offen ist.",
                ),
            };
            Auftrag {
                nr: z.kennung.rsplit_once('-').and_then(|(_, nr)| nr.parse().ok()).unwrap_or(0),
                kennung: z.kennung,
                art: z.art,
                anlass: z.anlass,
                start: z.start,
                ende,
                erfolg: Some(erfolg),
                protokoll: vec![protokoll.to_string()],
                hinweis: None,
                frueher,
                update_pause: None,
                kursbeleg:z.kursbeleg,
            }
        })
        .collect();
    Geladen {
        auftraege,
        unlesbar,
    }
}

/// Lädt den Live-Verlauf und verdichtet die Datei für mehrwöchige Exporte.
/// Die letzten 20 Aufträge bleiben auch nach längerer Betriebspause verfügbar.
pub fn laden(wurzel: &Path) -> Result<Geladen, String> {
    laden_mit_zeitstrahl(wurzel).map(|(verlauf, _)| verlauf)
}

pub(crate) fn laden_mit_zeitstrahl(wurzel: &Path) -> Result<(Geladen, ZeitstrahlVerlauf), String> {
    let p = pfad(wurzel);
    let text = match fs::read(&p) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(format!("{}: {e}", p.display())),
    };
    let mut g = lies_bis(&text, usize::MAX);
    let mut zeitstrahl = ZeitstrahlVerlauf::default();
    for a in &g.auftraege {
        zeitstrahl.merke(a);
    }
    if g.unlesbar != 0 {
        let hash = depot_kern::abdruck::sha256_hex(&text);
        let sicherung = p.with_file_name(format!("dienst_verlauf-{hash}.quarantaene"));
        schreibe_bytes(&sicherung, &text)?;
    }
    let tag = |a: &Auftrag| a.ende.unwrap_or(a.start).frankfurt_tag();
    let grenze = g
        .auftraege
        .iter()
        .filter_map(tag)
        .max()
        .and_then(|neu| neu.plus_tage(-62));
    let mut position = 0_usize;
    g.auftraege.retain(|a| {
        position = position.saturating_add(1);
        position <= VERLAUF
            || zeitstrahl.quellen.iter().any(|q| q.kennung == a.kennung)
            || grenze.zip(tag(a)).is_none_or(|(von, tag)| tag >= von)
    });
    let mut neu = String::new();
    for a in g.auftraege.iter().rev() {
        let z = if a.frueher == Frueher::Unterbrochen {
            start_zeile(a)
        } else {
            ende_zeile(a)
        };
        neu.push_str(&z);
        neu.push('\n');
    }
    if let Err(e) = schreibe_ganz(&p, &neu) {
        eprintln!("[Dienst] Verlauf nicht gekürzt: {e}");
    }
    g.auftraege.truncate(VERLAUF);
    Ok((g, zeitstrahl))
}

/// Haengt eine Zeile an und schreibt sie auf den Datentraeger.
///
/// # Errors
/// Die Datei laesst sich nicht oeffnen oder schreiben. Die Werkbank startet dann keinen
/// Auftrag (Startzeile) oder zeigt den Fehler an (Endzeile).
pub fn vermerke(wurzel: &Path, zeile: &str) -> Result<(), String> {
    let p = pfad(wurzel);
    OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(&p)
        .and_then(|mut f| {
            if f.metadata()?.len() != 0 {
                f.seek(SeekFrom::End(-1))?;
                let mut ende = [0];
                f.read_exact(&mut ende)?;
                if ende != *b"\n" {
                    return Err(std::io::Error::other(
                        "Letzte Verlaufszeile unvollständig. Starte DepotSchlopf neu, um den Verlauf zu sichern und zu bereinigen.",
                    ));
                }
            }
            writeln!(f, "{zeile}")?;
            f.sync_all()
        })
        .map_err(|e| format!("{}: {e}", p.display()))
}

#[test]
fn modelltest_bleibt_im_verlauf_ohne_allgemeinen_startweg() -> Result<(), String> {
    let art = Art::Modelltest;
    assert_eq!(Art::aus_kurz(art.kurz()), None);
    let start = Zeitpunkt::aus_sekunden(1_790_000_000).ok_or("Start")?;
    let mut a = Auftrag {
        nr: 1,
        kennung: "1790000000-1".into(),
        art,
        anlass: Anlass::Hand,
        start,
        ende: None,
        erfolg: None,
        protokoll: Vec::new(),
        hinweis: None,
        frueher: Frueher::Nein,
        update_pause: None,
        kursbeleg: None,
    };
    let anfang = start_zeile(&a);
    assert_eq!(lies_zeile(&anfang).ok_or("Startzeile")?.art, art);
    let offen = lies(&format!("{anfang}\n"));
    assert_eq!(offen.unlesbar, 0);
    assert_eq!(
        offen.auftraege.first().ok_or("Lauf")?.frueher,
        Frueher::Unterbrochen
    );
    a.ende = Zeitpunkt::aus_sekunden(1_790_000_001);
    for erfolg in [true, false] {
        a.erfolg = Some(erfolg);
        let ende = ende_zeile(&a);
        assert_eq!(lies_zeile(&ende).ok_or("Endzeile")?.art, art);
        let geladen = lies(&format!("{anfang}\n{ende}\n"));
        assert_eq!(geladen.unlesbar, 0);
        assert_eq!(geladen.auftraege.len(), 1);
        let lauf = geladen.auftraege.first().ok_or("Verlauf")?;
        assert_eq!(
            (lauf.art, lauf.frueher, lauf.erfolg, lauf.ende),
            (art, Frueher::Beendet, Some(erfolg), a.ende)
        );
    }
    Ok(())
}
