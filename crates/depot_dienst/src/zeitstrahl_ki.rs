//! Modell und Ergebnis eines KI-Schritts, dem tatsächlichen Lauf zugeordnet.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use depot_kern::modelle::KiEinstellungen;
use depot_kern::{Datum, Zeitpunkt};
use depot_lage::gespraeche::{self, Gespraech};
use depot_lage::html::maskiere;

use crate::gespraeche::{gemini_uebersprungen, name, status};

#[derive(Default)]
pub(crate) struct Aufrufe {
    je_lauf: BTreeMap<String, BTreeMap<Beteiligung, BTreeSet<String>>>,
    handzeiten: BTreeMap<String, Vec<Zeitpunkt>>,
    pub(crate) gemini_aktiv: bool,
    schlopfmodell: Vec<Modellaufruf>,
}

struct Modellaufruf {
    tag: Datum,
    zeit: Zeitpunkt,
    stand: Option<Zeitpunkt>,
    lauf: String,
    wer: String,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Beteiligung {
    tag: Datum,
    wer: String,
    modell: String,
    optional: bool,
    gefragt: bool,
}

struct Kurz {
    zeit: Zeitpunkt,
    lauf: String,
    wer: String,
    modell: String,
    optional: bool,
    ergebnis: String,
    gefragt: bool,
    schlopfmodell: Option<Zeitpunkt>,
    modellfrage: bool,
    gemini_ergebnis: Option<GeminiErgebnis>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GeminiErgebnis {
    Verwertbar,
    Fehlgeschlagen,
}

impl From<Gespraech> for Kurz {
    fn from(e: Gespraech) -> Self {
        let ergebnis = gemini_uebersprungen(&e).map_or_else(
            || status(&e.ergebnis).to_owned(),
            |grund| format!("Nicht gefragt: {grund}"),
        );
        let gemini_ergebnis =
            (e.wer == depot_kern::gemini::DIENST && e.ergebnis != "uebersprungen").then(|| {
                if e.ergebnis == "ok" && e.antwort.as_deref().is_some_and(|t| !t.trim().is_empty())
                {
                    GeminiErgebnis::Verwertbar
                } else {
                    GeminiErgebnis::Fehlgeschlagen
                }
            });
        Self {
            zeit: e.zeit,
            lauf: e.lauf,
            wer: e.wer,
            modell: e.modell,
            optional: e.rolle == "zusatz",
            ergebnis,
            gefragt: e.ergebnis != "uebersprungen",
            gemini_ergebnis,
            schlopfmodell: e.schlopfmodell,
            modellfrage: e.rolle == "haupt"
                && matches!(e.zweck.as_str(), "erstmeinung" | "simulation"),
        }
    }
}

type Dateistand = (u64, SystemTime);
type Tagescache = BTreeMap<Datum, (Dateistand, Arc<Vec<Kurz>>)>;

#[derive(Default)]
pub(crate) struct Cache(Mutex<Tagescache>);

fn dateistand(pfad: &Path) -> Option<Dateistand> {
    let meta = fs::symlink_metadata(pfad).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.len(), meta.modified().ok()?))
}

impl Cache {
    fn tag(
        &self,
        daten: &Path,
        tag: Datum,
        lesen: impl FnOnce() -> io::Result<Vec<Kurz>>,
    ) -> Option<Arc<Vec<Kurz>>> {
        let mut cache = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let pfad = daten.join("gespraeche").join(format!("{tag}.jsonl"));
        let vorher = dateistand(&pfad);
        if let Some((stand, eintraege)) = cache.get(&tag)
            && vorher == Some(*stand)
        {
            return Some(Arc::clone(eintraege));
        }
        cache.remove(&tag);
        let eintraege = Arc::new(lesen().ok()?);
        if let Some(stand) = vorher
            && Some(stand) == dateistand(&pfad)
        {
            cache.insert(tag, (stand, Arc::clone(&eintraege)));
        }
        Some(eintraege)
    }

    pub(super) fn heute(&self, daten: &Path, tag: Datum) -> Option<usize> {
        let pfad = daten.join("gespraeche").join(format!("{tag}.jsonl"));
        let vorher = dateistand(&pfad)?;
        let liste = self.tag(daten, tag, || {
            gespraeche::lesen(daten, tag).map(|(e, _)| e.into_iter().map(Kurz::from).collect())
        })?;
        (Some(vorher) == dateistand(&pfad)).then(|| liste.iter().filter(|e| e.gefragt).count())
    }

    pub(crate) fn gemini_verlauf(
        &self,
        daten: &Path,
        heute: Option<Datum>,
    ) -> crate::ki_ausblick::GeminiVerlauf {
        let mut aus = crate::ki_ausblick::GeminiVerlauf::default();
        let mut budget = 8 * 1024 * 1024;
        for tag in (-6..=0)
            .rev()
            .filter_map(|tage| heute.and_then(|d| d.plus_tage(tage)))
        {
            let Some(eintraege) = self.tag(daten, tag, || {
                gespraeche::lesen_begrenzt(daten, tag, &mut budget).map(|e| {
                    e.map_or_else(Vec::new, |(e, _)| e.into_iter().map(Kurz::from).collect())
                })
            }) else {
                break;
            };
            for (zeit, ergebnis) in eintraege
                .iter()
                .filter_map(|e| Some((e.zeit, e.gemini_ergebnis?)))
            {
                aus.beobachte(zeit, ergebnis == GeminiErgebnis::Verwertbar);
            }
            if aus.hat_erfolg() {
                break;
            }
        }
        aus
    }
}

impl Aufrufe {
    pub(crate) fn lesen(cache: &Cache, daten: &Path, heute: Option<Datum>) -> Self {
        let gestern = heute.and_then(|d| d.plus_tage(-1));
        cache
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|tag, _| {
                heute.is_some_and(|d| d.plus_tage(-6).is_some_and(|von| (von..=d).contains(tag)))
            });
        let mut aus = Self {
            gemini_aktiv: gespraeche::gemini_aktiv(daten),
            ..Self::default()
        };
        for tag in heute.into_iter().chain(gestern) {
            let Some(eintraege) = cache.tag(daten, tag, || {
                gespraeche::lesen(daten, tag).map(|(e, _)| e.into_iter().map(Kurz::from).collect())
            }) else {
                continue;
            };
            for e in eintraege.iter() {
                if e.modellfrage {
                    aus.schlopfmodell.push(Modellaufruf {
                        tag,
                        zeit: e.zeit,
                        stand: e.schlopfmodell,
                        lauf: e.lauf.clone(),
                        wer: e.wer.clone(),
                    });
                }
                if e.lauf.starts_with("hand-") {
                    aus.handzeiten
                        .entry(e.lauf.clone())
                        .or_default()
                        .push(e.zeit);
                }
                let modell = Beteiligung {
                    tag,
                    wer: e.wer.clone(),
                    modell: e.modell.clone(),
                    optional: e.optional,
                    gefragt: e.gefragt,
                };
                aus.je_lauf
                    .entry(e.lauf.clone())
                    .or_default()
                    .entry(modell)
                    .or_default()
                    .insert(e.ergebnis.clone());
            }
        }
        aus
    }

    pub(crate) fn schlopfmodell(&self, s: &mut String) {
        s.push_str("<h3>Übermittlung an Dachs und Maus</h3>");
        let mut laeufe: BTreeMap<(Datum, &str), Vec<&Modellaufruf>> = BTreeMap::new();
        for e in &self.schlopfmodell {
            laeufe.entry((e.tag, &e.lauf)).or_default().push(e);
        }
        let mut laeufe: Vec<_> = laeufe.into_values().collect();
        laeufe.sort_by_key(|e| std::cmp::Reverse(e.iter().map(|e| e.zeit).min()));
        if laeufe.is_empty() {
            s.push_str(
                "<p>Heute und gestern ist kein Beratungs- oder Simulationslauf protokolliert.</p>",
            );
        }
        for (nr, lauf) in laeufe.into_iter().enumerate() {
            let Some(erster) = lauf.iter().min_by_key(|e| e.zeit) else {
                continue;
            };
            let offen = if nr == 0 { " open" } else { "" };
            let _ = write!(
                s,
                "<details{offen}><summary>Lauf vom {}</summary><ul>",
                erster.zeit
            );
            for (wer, titel) in [("dachs", "Dachs"), ("maus", "Maus")] {
                let _ = write!(s, "<li><strong>{titel}</strong> · ");
                if let Some((e, stand)) = lauf
                    .iter()
                    .filter(|e| e.wer == wer)
                    .filter_map(|e| e.stand.map(|stand| (e, stand)))
                    .max_by_key(|(e, _)| e.zeit)
                {
                    let _ = write!(
                        s,
                        "<a href=\"/papier/gespraeche?tag={}&amp;wer={wer}&amp;lauf={}\">Belege übermittelt am {}</a> · Wissensstand {stand}",
                        e.tag,
                        abfragewert(&e.lauf),
                        e.zeit,
                    );
                } else {
                    s.push_str("Keine Übermittlung für diesen Lauf belegt");
                }
                s.push_str("</li>");
            }
            s.push_str("</ul></details>");
        }
    }

    pub(crate) fn hat_eintrag(&self, lauf: &str) -> bool {
        self.je_lauf.contains_key(lauf)
    }

    pub(crate) fn hand_kennung(
        &self,
        dienstlauf: &str,
        von: Zeitpunkt,
        bis: Zeitpunkt,
    ) -> Option<&str> {
        if self.je_lauf.contains_key(dienstlauf) {
            return None;
        }
        if !bis
            .sekunden_seit(von)
            .is_some_and(|dauer| (0..=7_200).contains(&dauer))
        {
            return None;
        }
        let mut passend = self
            .handzeiten
            .iter()
            .filter(|(_, zeiten)| zeiten.iter().all(|zeit| (von..=bis).contains(zeit)));
        let (lauf, _) = passend.next()?;
        passend.next().is_none().then_some(lauf.as_str())
    }

    pub(crate) fn gelaufen(&self, s: &mut String, lauf: Option<&str>, hand: Option<&str>) {
        let exakt = lauf.and_then(|id| self.je_lauf.get(id).map(|m| (id, m)));
        let gefunden = exakt.or_else(|| hand.and_then(|id| self.je_lauf.get(id).map(|m| (id, m))));
        let Some((lauf, modelle)) = gefunden else {
            s.push_str(" <span class=\"leise\">Modell nicht protokolliert</span>");
            return;
        };
        if exakt.is_none() {
            s.push_str(" <span class=\"leise\">Handlauf, nach Uhrzeit zugeordnet</span>");
        }
        for (m, ergebnisse) in modelle {
            let ergebnis = ergebnisse
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            let modell = if m.gefragt {
                m.modell.as_str()
            } else {
                "nicht gefragt"
            };
            let optional = if m.optional { " · optional" } else { "" };
            let klasse = if m.optional {
                " class=\"optional\""
            } else {
                ""
            };
            let _ = write!(
                s,
                " <span{klasse}><a href=\"/papier/gespraeche?tag={}&amp;wer={}&amp;lauf={}\">{} ({})</a> · {}{optional}</span>",
                m.tag,
                abfragewert(&m.wer),
                abfragewert(lauf),
                maskiere(name(&m.wer)),
                maskiere(modell),
                maskiere(&ergebnis),
            );
        }
    }

    pub(crate) fn konsolenlaeufe(&self, s: &mut String, tag: Datum, zugeordnet: &BTreeSet<&str>) {
        for (lauf, zeiten) in &self.handzeiten {
            if !zugeordnet.contains(lauf.as_str())
                && zeiten
                    .iter()
                    .any(|z| z.in_frankfurt().is_some_and(|(d, ..)| d == tag))
            {
                s.push_str("<li><b>Konsolenlauf</b>");
                self.gelaufen(s, Some(lauf), None);
                s.push_str("</li>");
            }
        }
    }
}

fn abfragewert(wert: &str) -> String {
    let mut aus = String::new();
    for b in wert.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            aus.push(char::from(b));
        } else {
            let _ = write!(aus, "%{b:02X}");
        }
    }
    aus
}

pub(crate) fn geplant(s: &mut String, tag: Datum, einstellungen: Option<KiEinstellungen>) {
    let Some(e) = einstellungen else {
        s.push_str(" <span class=\"leise\">KI-Einstellungen nicht verfügbar</span>");
        return;
    };
    for (wer, profil) in [("dachs", e.dachs), ("maus", e.maus)] {
        let modell = crate::ki_ausblick::modell_text(profil.auswahl);
        let hinweis = if profil.max_aufrufe == 0 {
            " · Tageslimit 0"
        } else {
            ""
        };
        let _ = write!(
            s,
            " <span><a href=\"/papier/gespraeche?tag={tag}&amp;wer={wer}\">{} ({modell})</a>{hinweis}</span>",
            name(wer)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn zeit(s: &str) -> io::Result<Zeitpunkt> {
        Zeitpunkt::lies(s).ok_or_else(|| io::Error::other("Zeit fehlt"))
    }

    #[test]
    fn gemini_nur_verwertbare_antwort_zaehlt_als_erfolg() -> io::Result<()> {
        let e = |status: &str, antwort: Option<&str>| -> io::Result<Gespraech> {
            Ok(Gespraech {
                zeit: zeit("2026-11-10T06:32:00Z")?,
                lauf: "probe".into(),
                wer: "gemini".into(),
                rolle: "zusatz".into(),
                modell: "test".into(),
                zweck: "nachrichten-vorsortieren".into(),
                ergebnis: status.into(),
                http: Some(200),
                token_ein: None,
                token_aus: None,
                cache: None,
                buchung: None,
                schlopfmodell: None,
                kosten_cent: None,
                system: None,
                frage: None,
                antwort: antwort.map(str::to_owned),
                fehler: None,
            })
        };
        for (status, antwort, erwartet) in [
            ("ok", Some("Sortiert"), Some(GeminiErgebnis::Verwertbar)),
            ("ok", None, Some(GeminiErgebnis::Fehlgeschlagen)),
            ("ok", Some(" "), Some(GeminiErgebnis::Fehlgeschlagen)),
            ("netz", None, Some(GeminiErgebnis::Fehlgeschlagen)),
            ("uebersprungen", None, None),
        ] {
            assert_eq!(Kurz::from(e(status, antwort)?).gemini_ergebnis, erwartet);
        }
        Ok(())
    }

    #[test]
    fn unveraenderte_datei_wird_nur_einmal_gelesen() -> io::Result<()> {
        let daten =
            std::env::temp_dir().join(format!("depot_zeitstrahl_cache_{}", std::process::id()));
        let ordner = daten.join("gespraeche");
        fs::create_dir_all(&ordner)?;
        let ergebnis = (|| {
            let tag = Datum::lies("2026-11-10").ok_or_else(|| io::Error::other("Datum fehlt"))?;
            let pfad = ordner.join(format!("{tag}.jsonl"));
            fs::write(&pfad, "vorher")?;
            let cache = Cache::default();
            let aufrufe = Cell::new(0_u32);
            let lesen = || {
                aufrufe.set(aufrufe.get().saturating_add(1));
                Ok(Vec::new())
            };
            assert!(cache.tag(&daten, tag, lesen).is_some());
            assert!(cache.tag(&daten, tag, lesen).is_some());
            assert_eq!(aufrufe.get(), 1);
            fs::write(&pfad, "nachher: neuer Eintrag")?;
            assert!(cache.tag(&daten, tag, lesen).is_some());
            assert_eq!(aufrufe.get(), 2);
            Ok(())
        })();
        fs::remove_dir_all(daten)?;
        ergebnis
    }

    #[test]
    fn schlopfmodell_zeigt_nur_belegte_uebermittlung_je_berater() -> io::Result<()> {
        let jetzt = zeit("2026-11-10T06:32:00Z")?;
        let tag = jetzt
            .frankfurt_tag()
            .ok_or_else(|| io::Error::other("Datum fehlt"))?;
        let mut aufrufe = Aufrufe::default();
        aufrufe.schlopfmodell.push(Modellaufruf {
            tag,
            zeit: jetzt,
            stand: Some(jetzt),
            lauf: "test-1".into(),
            wer: "dachs".into(),
        });
        aufrufe.schlopfmodell.push(Modellaufruf {
            tag,
            zeit: zeit("2026-11-10T07:32:00Z")?,
            stand: None,
            lauf: "test-2".into(),
            wer: "dachs".into(),
        });
        let mut html = String::new();
        aufrufe.schlopfmodell(&mut html);
        assert!(html.contains("wer=dachs&amp;lauf=test-1"));
        assert!(html.contains("<strong>Maus</strong> · Keine Übermittlung für diesen Lauf belegt"));
        assert!(!html.contains("wer=maus"));
        assert!(
            html.contains("<strong>Dachs</strong> · Keine Übermittlung für diesen Lauf belegt")
        );
        Ok(())
    }

    #[test]
    fn uhrzeit_ordnen_nur_eindeutige_handlaeufe_zu() -> io::Result<()> {
        let von = zeit("2026-11-10T06:31:00Z")?;
        let gesendet = zeit("2026-11-10T06:32:00Z")?;
        let bis = zeit("2026-11-10T06:34:00Z")?;
        let (tag, ..) = von
            .in_frankfurt()
            .ok_or_else(|| io::Error::other("Datum fehlt"))?;
        let mut aufrufe = Aufrufe::default();
        for (lauf, modell) in [("hand-123", "Handmodell"), ("123-1", "Dienstmodell")] {
            aufrufe.je_lauf.entry(lauf.into()).or_default().insert(
                Beteiligung {
                    tag,
                    wer: "dachs".into(),
                    modell: modell.into(),
                    optional: false,
                    gefragt: true,
                },
                BTreeSet::from(["ok".into()]),
            );
        }
        aufrufe.handzeiten.insert("hand-123".into(), vec![gesendet]);
        let mut s = String::new();
        aufrufe.gelaufen(
            &mut s,
            Some("unbekannt"),
            aufrufe.hand_kennung("unbekannt", von, bis),
        );
        assert!(s.contains("Handmodell") && s.contains("nach Uhrzeit zugeordnet"));
        assert!(!s.contains("Dienstmodell"));
        assert_eq!(aufrufe.hand_kennung("123-1", von, bis), None);
        aufrufe.handzeiten.insert("hand-456".into(), vec![gesendet]);
        assert_eq!(aufrufe.hand_kennung("unbekannt", von, bis), None);
        Ok(())
    }
}
