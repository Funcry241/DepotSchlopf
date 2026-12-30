//! Gemeinsame Anzeige pro Version. Der Rückblick enthält weder Formulare noch Freigaben.
use super::{Aufgabenstand, Dienst, Zeitpunkt, faellige, sammeln};
use crate::anzeige::{Baustein, Speicher, abschluss, lesen};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Nur für die Aufgabenanzeige. Ein Uhrsprung darf keine Warnung auslösen.
#[derive(Default)]
pub(crate) struct Journalwartezeiten {
    gemeinsam: Option<Instant>,
    papier: Option<Instant>,
}

fn ueberfaellig(seit: &mut Option<Instant>, belegt: bool, jetzt: Instant) -> bool {
    if !belegt {
        *seit = None;
        return false;
    }
    jetzt.saturating_duration_since(*seit.get_or_insert(jetzt)) >= Duration::from_secs(15 * 60)
}

impl Journalwartezeiten {
    fn pruefe(&mut self, hinweise: &mut Vec<&'static str>, jetzt: Instant) {
        let gemeinsam =
            |h: &&str| matches!(*h, super::RAHMEN_BELEGT | crate::anzeige::BUDGET_BELEGT);
        if ueberfaellig(&mut self.gemeinsam, hinweise.iter().any(gemeinsam), jetzt) {
            hinweise.retain(|h| !gemeinsam(h));
            hinweise.push("Gemeinsames Journal seit mindestens 15 Minuten nicht lesbar. Prüfe unter Verlauf, welcher Vorgang noch läuft.");
        }
        if ueberfaellig(&mut self.papier, hinweise.contains(&super::BELEGT), jetzt) {
            hinweise.retain(|h| *h != super::BELEGT);
            hinweise.push("IBKR-Papierjournal seit mindestens 15 Minuten nicht lesbar. Prüfe den Papierabgleich und die laufenden Aufträge.");
        }
    }
}

#[derive(Clone)]
pub(crate) struct Rueckblick {
    zeit: Zeitpunkt,
    text: String,
}

impl Rueckblick {
    fn gueltig(&self, jetzt: Zeitpunkt) -> bool {
        jetzt
            .sekunden_seit(self.zeit)
            .is_some_and(|s| (0..=120).contains(&s))
    }
}

impl Speicher {
    pub(crate) fn rueckblick_abgelaufen(&mut self, jetzt: Zeitpunkt) -> bool {
        if self
            .letzte_aufgaben
            .as_ref()
            .is_some_and(|r| !r.gueltig(jetzt))
        {
            self.letzte_aufgaben = None;
            self.aufgaben
                .as_ref()
                .is_some_and(|a| a.rueckblick.is_some())
        } else {
            false
        }
    }
}

impl Aufgabenstand {
    pub(super) fn kennung(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        self.hinweise.hash(&mut h);
        for a in faellige(&self.liste) {
            (a.anker, a.bereich, &a.titel).hash(&mut h);
        }
        h.finish()
    }

    fn merke(&mut self, alt: &mut Option<Rueckblick>, jetzt: Zeitpunkt) {
        if self.hinweise.is_empty() {
            let offen = faellige(&self.liste);
            let text = if offen.is_empty() {
                "0 offene Aufgaben".to_owned()
            } else {
                offen
                    .iter()
                    .map(|a| format!("{} · {}", a.bereich, a.titel))
                    .collect::<Vec<_>>()
                    .join(" / ")
            };
            *alt = Some(Rueckblick { zeit: jetzt, text });
        } else if let Some(letzter) = alt.as_ref()
            && letzter.gueltig(jetzt)
        {
            self.rueckblick = Some(format!(
                "Letzter vollständiger Stand vom {} · {}",
                depot_lage::zeit_text(letzter.zeit),
                letzter.text
            ));
        }
    }

    pub(crate) fn unvollstaendig(&self) -> bool {
        !self.hinweise.is_empty()
    }
}

fn uebernehmen(s: &mut Speicher, mut neu: Aufgabenstand, jetzt: Zeitpunkt) -> Arc<Aufgabenstand> {
    // Nicht das Ergebnis des schnelleren Parallelabrufs überschreiben.
    if let Some(a) = &s.aufgaben {
        return Arc::clone(a);
    }
    // Nur einen stabil übernommenen Befund zählen, nie eine verworfene Teilansicht.
    s.journalwartezeiten
        .pruefe(&mut neu.hinweise, Instant::now());
    neu.merke(&mut s.letzte_aufgaben, jetzt);
    let bild = Arc::new(neu);
    s.aufgaben = Some(Arc::clone(&bild));
    bild
}

pub(super) fn stand(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> Arc<Aufgabenstand> {
    for _ in 0..2 {
        let (version, nachlesen, echtprobe, vorher) = {
            let mut s = lesen(d, jetzt);
            if s.quellen_offen() {
                return wechselbild(&mut s, jetzt);
            }
            // Ein Leser übernimmt die Nachprobe, die anderen sehen bis dahin
            // den offenen Hinweis. Ein älterer Abruf darf keine neuere Probe verdrängen.
            let nachlesen =
                s.aufgaben_faellig && s.aufgaben_versuch == Some(jetzt.sekunden().div_euclid(5));
            if !nachlesen && let Some(a) = &s.aufgaben {
                return Arc::clone(a);
            }
            s.aufgaben_faellig = false;
            let echtprobe = nachlesen && s.echtstand.as_ref().is_some_and(|e| e.status.fehler);
            let vorher = s
                .aufgaben
                .as_ref()
                .filter(|a| a.rueckblick.is_none())
                .and_then(|a| a.nur_schluessel);
            (
                (
                    s.version_fuer(Baustein::Aufgaben),
                    s.aufgaben_versuch,
                    s.bedienung(),
                ),
                nachlesen,
                echtprobe,
                vorher,
            )
        };
        let start = Instant::now();
        let schluessel = super::Anbieterstand::lesen(d, u);
        // Nur bei reinen Schlüsselhinweisen reichen die vier aktuellen
        // Schlüsselstände samt Anbieterprotokoll. Kein Formular neu erzeugen.
        if nachlesen && !echtprobe && vorher == Some(schluessel) {
            // Es wird nichts neu gespeichert. Hier genügt der geprüfte Takt,
            // sofern seitdem weder Bedienung noch Versionswechsel stattfand.
            let s = lesen(d, jetzt);
            if (
                s.version_fuer(Baustein::Aufgaben),
                s.aufgaben_versuch,
                s.bedienung(),
            ) == version
                && let Some(a) = &s.aufgaben
            {
                return Arc::clone(a);
            }
            continue;
        }
        // Ein gesperrtes Echtjournal kann ohne geänderte Nutzdaten wieder
        // lesbar werden. Nur dann muss auch dessen Fehlerstand neu geprüft werden.
        let echtstart = Instant::now();
        let echtstand = if echtprobe {
            crate::echtstand::aus_quelle(d, jetzt)
        } else {
            crate::echtstand::lesen(d, jetzt)
        };
        let echtdauer = echtstart.elapsed();
        let neu = sammeln(d, schluessel, jetzt, &echtstand);
        let fertig = Instant::now();
        let dauer = fertig.saturating_duration_since(start);
        let mut s = abschluss(d, jetzt, fertig);
        if s.quellen_offen() {
            return wechselbild(&mut s, jetzt);
        }
        if echtprobe {
            s.zaehler.berechnet(Baustein::Echtstand, echtdauer);
        }
        s.zaehler.berechnet(Baustein::Aufgaben, dauer);
        if (
            s.version_fuer(Baustein::Aufgaben),
            s.aufgaben_versuch,
            s.bedienung(),
        ) != version
        {
            continue;
        }
        if !nachlesen {
            return uebernehmen(&mut s, neu, jetzt);
        }
        let echt_geaendert = echtprobe && s.echtstand.as_ref() != Some(&echtstand);
        if echt_geaendert {
            s.echtstand = Some(echtstand);
            s.echt_erneuern();
        }
        let alt = s.aufgaben.take();
        let bild = uebernehmen(&mut s, neu, jetzt);
        // Die Kurzkennung erfasst weder Formulare noch den befristeten Rückblick.
        // Nach dem Minutenwechsel kann nur der Echtstand gefüllt sein.
        // Der erste Aufgabenaufbau gehört dann noch zur selben Version.
        if echt_geaendert || alt.as_ref().is_some_and(|a| a != &bild) {
            s.uebersicht_erneuern();
        }
        return bild;
    }
    // Kein leeres Fehlerbild in eine neuere, noch ungeprüfte Version schreiben.
    wechselbild(&mut lesen(d, jetzt), jetzt)
}

fn wechselbild(s: &mut Speicher, jetzt: Zeitpunkt) -> Arc<Aufgabenstand> {
    if let Some(bild) = &s.aufgaben {
        return Arc::clone(bild);
    }
    let mut wechsel = Aufgabenstand {
        liste: Vec::new(),
        weg: String::new(),
        nur_schluessel: None,
        rueckblick: None,
        hinweise: vec![super::WECHSEL],
    };
    wechsel.merke(&mut s.letzte_aufgaben, jetzt);
    Arc::new(wechsel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aufgaben::{Aufgabe, BELEGT, kurzliste, tafel};

    fn probe(liste: Vec<Aufgabe>, hinweise: Vec<&'static str>) -> Aufgabenstand {
        Aufgabenstand {
            liste,
            hinweise,
            weg: String::new(),
            nur_schluessel: None,
            rueckblick: None,
        }
    }

    #[test]
    fn lesesperren_eskalieren_getrennt_und_enden_mit_dem_leseerfolg() {
        use crate::anzeige::BUDGET_BELEGT;
        use crate::aufgaben::{RAHMEN_BELEGT, lage};
        let start = Instant::now();
        let mut zeiten = Journalwartezeiten::default();
        let mut lesen = |sek, mut h: Vec<&'static str>| {
            zeiten.pruefe(&mut h, start + Duration::from_secs(sek));
            h
        };
        let kurz = lesen(0, vec![BUDGET_BELEGT]);
        assert_eq!(lage(0, &kurz).0, "lesen");
        let vorher = lesen(899, vec![RAHMEN_BELEGT, BELEGT]);
        assert_eq!(lage(0, &vorher).0, "lesen");
        let lang = lesen(900, vec![BUDGET_BELEGT, RAHMEN_BELEGT, BELEGT]);
        assert_eq!(lage(0, &lang).0, "fehler");
        assert!(lang.contains(&BELEGT));
        assert_eq!(lang.iter().filter(|h| h.contains("15 Minuten")).count(), 1);
        assert!(tafel(&[], &lang).contains("data-signal=\"fehler\""));
        assert_eq!(lage(0, &lesen(901, vec![BELEGT])).0, "lesen");
        let getrennt = lesen(1799, vec![BUDGET_BELEGT, BELEGT, "Defekt"]);
        assert!(getrennt.contains(&BUDGET_BELEGT) && getrennt.contains(&"Defekt"));
        assert!(
            getrennt
                .iter()
                .any(|h| h.starts_with("IBKR-Papierjournal seit"))
        );
        assert_eq!(lage(0, &lesen(1800, vec![])).0, "frei");
        assert_eq!(lage(0, &lesen(1801, vec![BELEGT])).0, "lesen");
    }

    #[test]
    fn quellwechsel_verdeckt_keinen_neuen_stand() -> Result<(), String> {
        let jetzt = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Zeitpunkt")?;
        let mut s = Speicher::default();
        let wechsel = wechselbild(&mut s, jetzt);
        assert!(wechsel.unvollstaendig());
        assert!(s.aufgaben.is_none());
        let neu = uebernehmen(&mut s, probe(vec![], vec![]), jetzt);
        assert!(!neu.unvollstaendig());
        assert!(Arc::ptr_eq(&neu, &wechselbild(&mut s, jetzt)));
        Ok(())
    }

    #[test]
    fn eine_version_ein_stand_und_kein_altes_formular() -> Result<(), String> {
        let jetzt = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Zeitpunkt")?;
        let mut s = Speicher::default();
        let alt = Aufgabe::neu(
            "gateway",
            "Anmeldung <prüfen>",
            "Papiergeld",
            "",
            "<form>privat</form>".to_owned(),
        );
        let a = uebernehmen(&mut s, probe(vec![alt], vec![]), jetzt);
        let b = uebernehmen(&mut s, probe(vec![], vec![BELEGT]), jetzt);
        assert!(Arc::ptr_eq(&a, &b));
        s.aufgaben = None;
        let halt = Aufgabe::neu(
            "echt-versand",
            "Versand ungeklärt",
            "Echtgeld",
            "",
            String::new(),
        );
        let c = uebernehmen(
            &mut s,
            probe(vec![halt], vec![BELEGT, "Echtgeld · Budget prüfen"]),
            jetzt,
        );
        assert_ne!(a.kennung(), c.kennung());
        for grenze in [3, usize::MAX] {
            let html = kurzliste(&c, grenze);
            assert!(
                html.contains("Letzter vollständiger Stand")
                    && html.contains("Anmeldung &lt;prüfen&gt;")
            );
            assert!(html.contains("Versand ungeklärt") && html.contains("Budget prüfen"));
            assert!(!html.contains("privat") && !html.contains("schritt-gateway"));
        }
        let lampe = tafel(&c.liste, &c.hinweise);
        assert!(lampe.contains("lesefehler") && lampe.contains("echt-versand"));
        assert!(!lampe.contains("Keine fällige Aufgabe"));
        Ok(())
    }

    #[test]
    fn warmer_rueckblick_endet_exakt_nach_120_sekunden() -> Result<(), String> {
        let jetzt = |sek| {
            Zeitpunkt::aus_sekunden(1_800_000_000_i64.saturating_add(sek)).ok_or("Zeitpunkt")
        };
        let mut s = Speicher::default();
        uebernehmen(&mut s, probe(vec![], vec![]), jetzt(0)?);
        s.aufgaben = None;
        let bild = uebernehmen(&mut s, probe(vec![], vec![BELEGT]), jetzt(120)?);
        assert!(bild.rueckblick.is_some());
        assert!(!s.rueckblick_abgelaufen(jetzt(120)?));
        assert!(s.rueckblick_abgelaufen(jetzt(121)?));
        assert!(!s.rueckblick_abgelaufen(jetzt(121)?));
        s.aufgaben = None;
        let bild = uebernehmen(&mut s, probe(vec![], vec![BELEGT]), jetzt(121)?);
        assert!(bild.rueckblick.is_none());
        Ok(())
    }

    #[test]
    fn leseluecke_bleibt_offen_und_erneuert_den_rueckblick_nicht() -> Result<(), String> {
        let mut s = Speicher::default();
        for (sekunden, fehler, historisch) in [
            (0, true, false),
            (1, false, false),
            (5, true, true),
            (122, true, false),
            (125, false, false),
        ] {
            let jetzt = Zeitpunkt::aus_sekunden(1_800_000_000_i64.saturating_add(sekunden))
                .ok_or("Zeitpunkt")?;
            s.aufgaben = None;
            let a = uebernehmen(
                &mut s,
                probe(vec![], if fehler { vec![BELEGT] } else { vec![] }),
                jetzt,
            );
            let html = kurzliste(&a, 3);
            assert_eq!(html.contains("0 offene Aufgaben"), historisch);
            assert_eq!(html.contains("Alles erledigt"), !fehler);
            assert_eq!(html.contains("Papierjournal in Benutzung"), fehler);
        }
        Ok(())
    }
}
