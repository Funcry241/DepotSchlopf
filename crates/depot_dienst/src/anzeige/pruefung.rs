//! Ein geprüfter Stand für die angemeldeten Seiten. Außerhalb des Takts
//! bleiben alle direkten Zugriffe frisch. Keine Sperre während der Quellprüfung.
use super::{Dienst, Quellen, Speicher, Zeitpunkt, aktualisieren, quellen};
use std::cell::Cell;
use std::sync::atomic::Ordering;
use std::sync::{MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const ABSTAND: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Leser {
    Direkt,
    Verteiler,
    Teil,
}

thread_local! {
    // Nur für die synchrone Aufrufkette des Verteilers oder eines Taktfragments.
    // Es gibt keinen veränderlichen Anfragemodus auf dem gemeinsamen Dienst.
    static LESER: Cell<Leser> = const { Cell::new(Leser::Direkt) };
}

fn im_takt<T>(leser: Leser, aktion: impl FnOnce() -> T) -> T {
    struct Vorher(Leser);
    impl Drop for Vorher {
        fn drop(&mut self) {
            LESER.set(self.0);
        }
    }
    let _vorher = Vorher(LESER.replace(leser));
    aktion()
}

pub(crate) fn anfrage<T>(a: &crate::http::Anfrage, antwort: impl FnOnce() -> T) -> T {
    if a.methode == "GET"
        && a.pfad.contains("/teil/")
        && !a.pfad.ends_with("/teil/takt")
        && a.kopf("x-anzeigetakt") == Some("1")
    {
        im_takt(Leser::Teil, antwort)
    } else {
        antwort()
    }
}

pub(crate) fn verteilen<T>(takt: impl FnOnce() -> T) -> T {
    im_takt(Leser::Verteiler, takt)
}

pub(crate) fn nach_post(d: &Dienst) {
    // Auch beim Not-Halt weder Dateizugriff noch Warten auf die Anzeigesperre.
    d.anzeige_post.fetch_add(1, Ordering::Release);
}

pub(crate) fn abmelden(d: &Dienst) {
    d.anzeige
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pruefung
        .aktiv = false;
}

pub(crate) fn wartezeit(d: &Dienst) -> Duration {
    let s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
    if s.bedienung() != d.anzeige_post.load(Ordering::Acquire) {
        return Duration::ZERO;
    }
    s.pruefung.letzte.map_or(Duration::ZERO, |p| {
        ABSTAND.saturating_sub(p.start.elapsed())
    })
}

#[derive(Clone, Copy)]
struct Lauf {
    nummer: u64,
    post: u64,
    zeit: Zeitpunkt,
    start: Instant,
}

#[derive(Default)]
pub(super) struct Stand {
    nummer: u64,
    letzte: Option<Lauf>,
    sicherungsvermerk: Option<(u64, bool)>,
    aktiv: bool,
}

impl Speicher {
    pub(crate) fn bedienung(&self) -> u64 {
        self.pruefung.letzte.map_or(0, |p| p.post)
    }
}

#[derive(Clone, Copy)]
enum Grund {
    Verteiler,
    Direkt,
    Abschluss,
    NachPost,
    Frist,
    Ersatz,
}

fn grund(s: &Speicher, leser: Leser, lauf: Lauf, fertig: Option<Instant>) -> Option<Grund> {
    let alt = s.pruefung.letzte;
    if s.bedienung() != lauf.post {
        return Some(Grund::NachPost);
    }
    if let Some(ende) = fertig {
        // Ein älterer oder bereits während der Berechnung begonnener Lauf reicht nicht.
        if alt.is_none_or(|p| p.start <= ende) {
            return Some(Grund::Abschluss);
        }
    } else if leser == Leser::Direkt || (leser == Leser::Teil && !s.pruefung.aktiv) {
        return Some(Grund::Direkt);
    }
    let regulaer = if leser == Leser::Verteiler {
        Grund::Verteiler
    } else {
        Grund::Ersatz
    };
    let Some(alt) = alt else {
        return Some(regulaer);
    };
    if !s.pruefung.aktiv || lauf.start.saturating_duration_since(alt.start) >= ABSTAND {
        return Some(regulaer);
    }
    // Kontoabruf und Freigaben können auch innerhalb einer Minute ablaufen.
    if alt.zeit != lauf.zeit || s.echtstand.as_ref().is_some_and(|e| e.veraltet(lauf.zeit)) {
        return Some(Grund::Frist);
    }
    None
}

pub(super) fn lesen(
    d: &Dienst,
    jetzt: Zeitpunkt,
    fertig: Option<Instant>,
) -> MutexGuard<'_, Speicher> {
    mit_pruefer(d, jetzt, fertig, quellen)
}

fn mit_pruefer(
    d: &Dienst,
    jetzt: Zeitpunkt,
    fertig: Option<Instant>,
    pruefe: impl Fn(&Dienst, Zeitpunkt) -> Quellen,
) -> MutexGuard<'_, Speicher> {
    let start = Instant::now();
    let leser = LESER.get();
    loop {
        let mut s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
        let lauf = Lauf {
            nummer: s.pruefung.nummer.saturating_add(1),
            post: d.anzeige_post.load(Ordering::Acquire),
            zeit: jetzt,
            start: Instant::now(),
        };
        let grund = grund(&s, leser, lauf, fertig);
        let Some(grund) = grund else {
            s.zaehler.uebernommen(start);
            return s;
        };
        s.pruefung.nummer = lauf.nummer;
        let vermerk = s.pruefung.sicherungsvermerk;
        drop(s);

        let mut neu = pruefe(d, jetzt);
        // Die Standdatei gehört zum Papierordner. Die externe Sperre kann
        // dagegen ohne Dateiänderung enden, etwa bei einem abgebrochenen Lauf.
        let vermerkt = match vermerk {
            Some((quelle, wert)) if quelle == neu.papier => wert,
            _ => crate::sicherung::lies(&d.wurzel).lauf_vermerkt(),
        };
        neu.sicherung = vermerkt && crate::sicherung::Stand::sperre_belegt(&d.wurzel);
        let mut s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
        s.zaehler.pruefungen.erfasse(grund);
        if leser == Leser::Verteiler {
            s.pruefung.aktiv = true;
        }
        let post = d.anzeige_post.load(Ordering::Acquire);
        // Alte Ergebnisse dürfen weder nach einer Bedienung noch nach einer
        // schnelleren parallelen Prüfung einen neuen Stand überschreiben.
        if s.pruefung
            .letzte
            .is_some_and(|p| p.nummer > lauf.nummer && p.post == post)
        {
            s.zaehler.uebernommen(start);
            return s;
        }
        if post != lauf.post {
            continue;
        }
        s.pruefung.sicherungsvermerk = Some((neu.papier, vermerkt));
        s.pruefung.letzte = Some(lauf);
        return aktualisieren(s, jetzt, neu, start);
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Statistik {
    gesamt: u64,
    verteiler: u64,
    direkt: u64,
    abschluss: u64,
    post: u64,
    frist: u64,
    ersatz: u64,
    uebernommen: u64,
}

impl Statistik {
    fn erfasse(&mut self, grund: Grund) {
        self.gesamt = self.gesamt.saturating_add(1);
        let anzahl = match grund {
            Grund::Verteiler => &mut self.verteiler,
            Grund::Direkt => &mut self.direkt,
            Grund::Abschluss => &mut self.abschluss,
            Grund::NachPost => &mut self.post,
            Grund::Frist => &mut self.frist,
            Grund::Ersatz => &mut self.ersatz,
        };
        *anzahl = anzahl.saturating_add(1);
    }

    pub(super) fn uebernommen(&mut self) {
        self.uebernommen = self.uebernommen.saturating_add(1);
    }

    pub(super) fn text(self) -> String {
        format!(
            "\nQuellprüfungen insgesamt {}\nVerteiler {}\nDirekt {}\nAbschluss {}\n\
             Nach POST {}\nZeitgrenze {}\nTakt veraltet {}\n\
             Bereits geprüften Stand übernommen {}\n",
            self.gesamt,
            self.verteiler,
            self.direkt,
            self.abschluss,
            self.post,
            self.frist,
            self.ersatz,
            self.uebernommen,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anzeige::{Baustein, baustein};
    use crate::http::Anfrage;

    fn pruefdienst(test: impl FnOnce(&Dienst, Zeitpunkt)) -> Result<(), String> {
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:04Z").ok_or("Zeit")?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        test(&d, jetzt);
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    fn fragment() -> Anfrage {
        Anfrage {
            methode: "GET".into(),
            pfad: "/teil/staende".into(),
            abfrage: String::new(),
            kopf: vec![("X-Anzeigetakt".into(), "1".into())],
            rumpf: Vec::new(),
        }
    }

    #[test]
    fn nur_angemeldete_taktfragmente_teilen_eine_pruefung() -> Result<(), String> {
        pruefdienst(|d, jetzt| {
            let mut teil = fragment();
            let lesen = || super::lesen(d, jetzt, None).zaehler.pruefungen;
            assert_eq!(anfrage(&teil, lesen).direkt, 1);
            assert_eq!(verteilen(lesen).verteiler, 1);
            for _ in 0..10 {
                assert_eq!(anfrage(&teil, lesen).gesamt, 2);
            }
            assert_eq!(verteilen(lesen).uebernommen, 11);
            assert_eq!(lesen().direkt, 2);
            teil.pfad = "/teil/takt".into();
            assert_eq!(anfrage(&teil, lesen).direkt, 3);
            abmelden(d);
            assert_eq!(anfrage(&fragment(), lesen).direkt, 4);
        })
    }

    #[test]
    fn zwei_minuten_mit_fuenf_warmen_teilabrufen_je_halbsekunde() -> Result<(), String> {
        pruefdienst(|d, beginn| {
            let teil = fragment();
            for takt in 0_i64..240 {
                let sekunden = beginn.sekunden().saturating_add(takt.div_euclid(2));
                let jetzt = Zeitpunkt::aus_sekunden(sekunden).unwrap_or(beginn);
                drop(verteilen(|| lesen(d, jetzt, None)));
                for _ in 0..5 {
                    drop(anfrage(&teil, || lesen(d, jetzt, None)));
                }
                // Für den nächsten Takt die verstrichene Halbsekunde ohne Warten simulieren.
                let mut s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(lauf) = &mut s.pruefung.letzte {
                    lauf.start = lauf
                        .start
                        .checked_sub(Duration::from_millis(500))
                        .unwrap_or(lauf.start);
                }
            }
            let s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
            let z = s.zaehler.pruefungen;
            assert_eq!(z.verteiler, 240);
            assert_eq!(z.gesamt, 240);
            assert_eq!(z.uebernommen, 1_200);
        })
    }

    #[test]
    fn pruefgrenzen_und_abschluss_haben_verschiedene_zeitpunkte() -> Result<(), String> {
        pruefdienst(|d, jetzt| {
            let s = verteilen(|| lesen(d, jetzt, None));
            assert!(s.pruefung.letzte.is_some());
            let Some(alt) = s.pruefung.letzte else { return };
            let in_499_ms = Lauf {
                start: alt
                    .start
                    .checked_add(Duration::from_millis(499))
                    .unwrap_or(alt.start),
                ..alt
            };
            let in_500_ms = Lauf {
                start: alt.start.checked_add(ABSTAND).unwrap_or(alt.start),
                ..alt
            };
            assert!(grund(&s, Leser::Teil, in_499_ms, None).is_none());
            assert!(matches!(
                grund(&s, Leser::Verteiler, in_500_ms, None),
                Some(Grund::Verteiler)
            ));
            let vorher = alt.start.checked_sub(Duration::from_millis(1));
            assert!(vorher.is_some() && grund(&s, Leser::Teil, in_499_ms, vorher).is_none());
            assert!(matches!(
                grund(&s, Leser::Teil, in_499_ms, Some(alt.start)),
                Some(Grund::Abschluss)
            ));
            let naechste = Zeitpunkt::lies("2026-12-21T11:20:05Z").unwrap_or(jetzt);
            assert!(matches!(
                grund(
                    &s,
                    Leser::Teil,
                    Lauf {
                        zeit: naechste,
                        ..alt
                    },
                    None
                ),
                Some(Grund::Frist)
            ));
        })
    }

    #[test]
    fn not_halt_markiert_auch_ohne_verteiler_sofort_und_prueft_nicht_synchron() -> Result<(), String>
    {
        for aktiv in [false, true] {
            pruefdienst(|d, jetzt| {
                let mut post = Anfrage {
                    methode: "POST".into(),
                    pfad: "/not-halt".into(),
                    kopf: vec![
                        ("Host".into(), "127.0.0.1:47410".into()),
                        ("Origin".into(), "http://127.0.0.1:47410".into()),
                        (
                            "Content-Type".into(),
                            "application/x-www-form-urlencoded".into(),
                        ),
                    ],
                    rumpf: b"t=falsch".to_vec(),
                    abfrage: String::new(),
                };
                let s = if aktiv {
                    verteilen(|| lesen(d, jetzt, None))
                } else {
                    lesen(d, jetzt, None)
                };
                let version = s.version_fuer(Baustein::Front);
                drop(s);
                let sende = |a: &Anfrage| crate::behandle(d, &crate::System, a, jetzt);
                assert!(sende(&post).starts_with(b"HTTP/1.1 403"));
                assert_eq!(d.anzeige_post.load(Ordering::Acquire), 0);
                post.rumpf = b"t=test".to_vec();
                assert!(sende(&post).starts_with(b"HTTP/1.1 303"));
                assert_eq!(wartezeit(d), Duration::ZERO);
                let s = anfrage(&fragment(), || lesen(d, jetzt, None));
                assert_eq!(s.zaehler.pruefungen.gesamt, 2);
                assert_eq!(s.zaehler.pruefungen.post, 1);
                assert!(s.version_fuer(Baustein::Front) > version);
            })?;
        }
        Ok(())
    }

    #[test]
    fn ueberholter_lauf_und_bedienung_waehrend_der_pruefung() -> Result<(), String> {
        pruefdienst(|d, jetzt| {
            let s = mit_pruefer(d, jetzt, None, |d, jetzt| {
                let alt = quellen(d, jetzt);
                lesen(d, jetzt, None).front = Some("neuer".into());
                Quellen {
                    papier: !alt.papier,
                    ..alt
                }
            });
            assert_eq!(s.front.as_deref(), Some("neuer"));
            assert_eq!(s.zaehler.pruefungen.gesamt, 2);
            drop(s);
            let zuerst = Cell::new(true);
            let s = mit_pruefer(d, jetzt, None, |d, jetzt| {
                let neu = quellen(d, jetzt);
                if zuerst.replace(false) {
                    nach_post(d);
                }
                neu
            });
            assert_eq!(s.bedienung(), 1);
            assert_eq!(s.zaehler.pruefungen.gesamt, 4);
        })
    }

    #[test]
    fn wechsel_waehrend_der_berechnung_mit_und_ohne_post() -> Result<(), String> {
        for post in [true, false] {
            pruefdienst(|d, jetzt| {
                let zuerst = Cell::new(true);
                let ergebnis = verteilen(|| {
                    baustein(
                        d,
                        jetzt,
                        Baustein::Front,
                        |s| &mut s.front,
                        true,
                        || {
                            if zuerst.replace(false) {
                                if post {
                                    nach_post(d);
                                } else {
                                    d.sperre().neustart = true;
                                }
                                "vorher".into()
                            } else {
                                "nachher".into()
                            }
                        },
                    )
                });
                assert_eq!(ergebnis.as_deref(), Some("nachher"));
                let s = d.anzeige.lock().unwrap_or_else(PoisonError::into_inner);
                assert_eq!(s.zaehler.pruefungen.post, u64::from(post));
                assert_eq!(s.zaehler.pruefungen.abschluss, if post { 1 } else { 2 });
            })?;
        }
        Ok(())
    }
}
