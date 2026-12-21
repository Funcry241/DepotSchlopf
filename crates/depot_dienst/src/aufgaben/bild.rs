//! Gemeinsame Anzeige pro Version. Der Rückblick enthält weder Formulare noch Freigaben.
use super::{Aufgabenstand, Dienst, Zeitpunkt, faellige, sammeln};
use crate::anzeige::{Speicher, lesen};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct Rueckblick {
    zeit: Zeitpunkt,
    text: String,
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
            && jetzt
                .sekunden_seit(letzter.zeit)
                .is_some_and(|s| (0..=120).contains(&s))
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
    neu.merke(&mut s.letzte_aufgaben, jetzt);
    let bild = Arc::new(neu);
    s.aufgaben = Some(Arc::clone(&bild));
    bild
}

pub(super) fn stand(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> Arc<Aufgabenstand> {
    for _ in 0..2 {
        let version = {
            let s = lesen(d, jetzt);
            if let Some(a) = &s.aufgaben {
                return Arc::clone(a);
            }
            s.betrieb
        };
        let neu = sammeln(d, u, jetzt);
        let mut s = lesen(d, jetzt);
        if s.betrieb == version {
            return uebernehmen(&mut s, neu, jetzt);
        }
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
            rueckblick: None,
        }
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
