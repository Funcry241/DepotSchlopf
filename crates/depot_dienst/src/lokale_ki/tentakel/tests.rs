use super::*;
use std::io::{self, Read, Write};

struct Probe {
    antwort: io::Cursor<Vec<u8>>,
    status: bool,
    folge: std::vec::IntoIter<u64>,
    falsch: bool,
    plan: std::collections::VecDeque<(Satz, Satz)>,
}
impl Read for Probe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.antwort.read(buf)
    }
}
impl Write for Probe {
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let w: Vec<_> = b
            .as_chunks::<8>()
            .0
            .iter()
            .map(|x| u64::from_le_bytes(*x))
            .collect();
        let modus = u64::from(self.status);
        let antwort: Satz = match w.as_slice() {
            [0, 5, 1, 1, 0, m, 0, 0] if *m == modus => [0, 5, 4, 8, 1, 1, 0, modus],
            _ if !self.plan.is_empty() => {
                let (frage, antwort) = self
                    .plan
                    .pop_front()
                    .ok_or_else(|| io::Error::other("Plan"))?;
                if w != frage {
                    return Err(io::Error::other("Auftrag"));
                }
                antwort
            }
            [20, _, 0, 0, 0, 0, 0, 0] if self.status => [0, 1, 1, 5000, 0, 2, 2, 0],
            [20, _, _, 0, 0, 0, 0, 0] if self.status && self.folge.next() == Some(21) => {
                [0, 3, 7, 5000, 4, 0, 1, 1]
            }
            [20, _, _, 0, 0, 0, 0, 0] if self.status => [0, 1, 1, 5000, 4, 1, 1, 1],
            [op, _, _, ..] if !self.status && self.folge.next() == Some(*op) => {
                match w.as_slice() {
                    [21, _, _, _, 7168, 0, 0, 0] => {
                        [0, 1, 7168, 0, 1, 2, 8000, u64::from(self.falsch)]
                    }
                    [22, _, _, 77, 0, 0, 0, 0] => [0, 7, 0, 0, 0, 0, 0, 0],
                    [22, _, _, 78, 0, 0, 0, 0] => [1, 0, 0, 0, 0, 0, 0, 0],
                    [23, _, _, 1, 96_000, 21_000, 0, 0] => [0, 90_000, 125_000, 0, 0, 0, 0, 0],
                    [23, _, _, 2, 20_000, 20_000, 0, 0] => [0, 20_000, 0, 0, 0, 0, 0, 0],
                    [23, _, _, 2, 96_000, 21_000, 0, 0] => [3, 540_000, 0, 0, 0, 0, 0, 0],
                    [22, _, _, 79, 0, 0, 0, 0]
                    | [24, _, _, 1 | 2, 0, 0, 0, 0]
                    | [26, _, _, 2, 8, 0, 0, 0] => [0; 8],
                    [25, _, _, 1 | 2, 0, 0, 0, 0] => [0, 8, 0, 0, 0, 0, 0, 0],
                    _ => return Err(io::Error::other("Felder")),
                }
            }
            _ => return Err(io::Error::other("Reihenfolge")),
        };
        self.antwort = io::Cursor::new(antwort.into_iter().flat_map(u64::to_le_bytes).collect());
        Ok(b.len())
    }
}
fn verbindung(status: bool, falsch: bool) -> Resultat<Leitung> {
    mit_folge(status, falsch, vec![21, 22, 23, 24, 25, 26])
}
fn mit_folge(status: bool, falsch: bool, folge: Vec<u64>) -> Resultat<Leitung> {
    Leitung::oeffnen(status, move || {
        Some(Probe {
            status,
            falsch,
            plan: std::collections::VecDeque::new(),
            folge: folge.into_iter(),
            antwort: io::Cursor::default(),
        })
    })
}
fn probe(ort: &Path) -> Resultat<Steuerung> {
    let mut t = Arc::into_inner(Steuerung::laden(ort)).ok_or(FEHLER)?;
    t.verbinden = |s| verbindung(s, false);
    Ok(t)
}
#[test]
fn standard_an_schritt_aus_und_neustart() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    assert!(t.aktiv());
    assert_eq!(t.wert(), ("grau", "Noch ungeprüft"));
    t.pruefen();
    assert_eq!(t.wert().0, "gut");
    let mut id = None;
    t.reservieren(7168, &mut id)?;
    assert_eq!(t.wert(), ("grau", "GPU reserviert"));
    assert_eq!(
        id.as_deref(),
        Some("GPU-00000000-0000-0001-0000-000000000002")
    );
    assert!(t.lesen("gpu-offen")?.is_some());
    t.anmelden(Some(77))?;
    assert!(t.fenster("modellholen", || Ok(()))?.is_none());
    let bis = t.fenster("analyse", || Ok(()))?.ok_or(FEHLER)?;
    assert!(bis.saturating_duration_since(Instant::now()) <= Duration::from_secs(89));
    t.gestartet(bis)?;
    assert_eq!(t.wert().0, "blau");
    t.schalten("gpu-aus");
    assert_eq!(t.wert().0, "bernstein");
    t.fertig(bis)?;
    assert!(t.fenster("weiter", || Ok(())).is_err());
    t.beenden(true, true)?;
    let neu = probe(&ort)?;
    assert!(!neu.aktiv());
    assert_eq!(neu.wert().0, "grau");
    assert!(neu.lesen("gpu-offen")?.is_none());
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}
#[test]
fn widerspruch_und_neustart_sperren_ersatz() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let mut t = probe(&ort)?;
    t.verbinden = |s| verbindung(s, true);
    assert!(t.reservieren(7168, &mut None).is_err());
    t.schalten("gpu-aus");
    let neu = probe(&ort)?;
    assert_eq!(neu.wert().0, "rot");
    assert!(neu.reservieren(7168, &mut None).is_err());
    assert!(neu.lesen("gpu-offen")?.is_some());
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}
#[test]
fn falscher_gruss_und_abbruch() {
    assert!(Leitung::oeffnen(true, || Some(io::Cursor::new(Vec::new()))).is_err());
    assert!(Leitung::oeffnen(false, || None::<std::fs::File>).is_err());
}
#[test]
fn ablauf_und_freigabe() -> Resultat<()> {
    let vorher = Instant::now();
    let bis = vorher.checked_add(Duration::from_millis(1)).ok_or(FEHLER)?;
    assert_eq!(Licht::Bereit(bis).wert(vorher), ("gut", "Bereit"));
    assert_eq!(Licht::Bereit(bis).wert(bis), ("grau", "Zuletzt bereit"));
    assert_eq!(
        Licht::Bereit(bis).wert(bis.checked_add(Duration::from_secs(30)).ok_or(FEHLER)?),
        ("grau", "Zuletzt bereit")
    );
    assert_eq!(Licht::Warten.wert(bis), ("bernstein", "Wartet auf GPU"));
    assert_eq!(Licht::Lauf(bis).wert(vorher), ("blau", "Rechnet"));
    assert_eq!(Licht::Lauf(bis).wert(bis), ("rot", "Auftrag ungeklärt"));
    assert_eq!(Licht::Fehler.wert(bis), ("rot", "Nicht verfügbar"));
    for falsch in [
        [0, 3, 7, 5000, 4, 0, 1, 1],
        [0, 1, 1, 5001, 4, 1, 1, 1],
        [0, 1, 1, 5000, 4, 1, 0, 1],
        [0, 4, 6, 5000, 6, 1, 2, 1],
    ] {
        assert!(!frei(falsch, 2));
    }
    Ok(())
}

#[test]
fn statuspanel_liefert_auch_aus_dem_speicher_den_neuen_gpu_befund() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    std::fs::create_dir_all(ort.join("daten")).map_err(|_| FEHLER)?;
    let d = crate::werkbank::Dienst::neu(
        ort.clone(),
        "test".into(),
        crate::werkbank::cargo_starter(),
        crate::lagerechner(Arc::new(crate::System)),
    );
    let zeit = depot_kern::Zeitpunkt::lies("2026-12-27T18:00:00Z").ok_or(FEHLER)?;
    let version = crate::anzeige::version(&d, zeit);
    for (licht, klasse, text) in [
        (Licht::Warten, "wartet", "Wartet auf GPU"),
        (Licht::Bereit(Instant::now()), "neutral", "Zuletzt bereit"),
        (Licht::Offen, "fehler", "Auftrag ungeklärt"),
    ] {
        d.tentakel.zeige(licht);
        let panel = crate::statuspanel::antwort(&d, "profil=papier", zeit, true);
        let html = std::str::from_utf8(&panel).map_err(|_| FEHLER)?;
        assert!(html.contains(&format!(
            r#"id="statuslampe-tentakel" class="statuslampe statuslampe--{klasse}""#
        )));
        assert!(html.contains(&format!(r#"class="statuslampe-wert">{text}</span>"#)));
        assert!(html.contains(r#"data-signalart="""#));
        assert_eq!(crate::anzeige::version(&d, zeit), version);
    }
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

#[test]
fn restfenster_und_eindeutige_absagen() {
    for ms in [21_000, 88_000, 90_000, 95_999, 96_000] {
        assert_eq!(lauf::dauer([0, ms, 125_000, 0, 0, 0, 0, 0], 96_000), Ok(ms));
    }
    for ms in [0, 20_999, 96_001] {
        assert_eq!(
            lauf::dauer([0, ms, 125_000, 0, 0, 0, 0, 0], 96_000),
            Err(FEHLER)
        );
    }
    for (code, warte, grund) in [
        (2, 0, "gpubelegt"),
        (3, 420_000, "gpubudget"),
        (4, 0, "gpuvorrang"),
        (5, 0, FEHLER),
        (2, 1, FEHLER),
    ] {
        assert_eq!(
            lauf::dauer([code, warte, 0, 0, 0, 0, 0, 0], 96_000),
            Err(grund)
        );
        assert_ne!(super::super::fehlertext(grund), super::super::FEHLER);
    }
    assert_eq!(lauf::dauer([3, 5, 0, 0, 0, 0, 0, 1], 96_000), Err(FEHLER));
}

#[test]
fn temperaturwechsel_waehrend_zusage_sperrt_auch_folgeschritt() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    t.reservieren(7168, &mut None)?;
    t.anmelden(Some(77))?;
    let kalt = std::cell::Cell::new(true);
    assert_eq!(
        t.fenster("analyse", || if kalt.replace(false) {
            Ok(())
        } else {
            Err("gpureserve")
        }),
        Err("gpureserve")
    );
    assert_eq!(t.fenster("weiter", || Ok(())), Err("gpureserve"));
    assert_ne!(t.wert().0, "blau");
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

const STATUS: Satz = [20, 11, 22, 0, 0, 0, 0, 0];
const ABBRUCH: Satz = [26, 11, 22, 0, 33, 0, 0, 0];
const OFFEN: Satz = [0, 4, 6, 5000, 6, 1, 2, 2];
const FREI: Satz = [0, 1, 1, 5000, 5, 1, 0, 2];
thread_local! {
    static PLAN: std::cell::RefCell<std::collections::VecDeque<(Satz, Satz)>> = const {
        std::cell::RefCell::new(std::collections::VecDeque::new())
    };
}
fn geplant(status: bool) -> Resultat<Leitung> {
    let eintrag = PLAN.with_borrow_mut(std::collections::VecDeque::pop_front);
    assert!(eintrag.is_some(), "Unerwartete Verbindung");
    let (frage, antwort) = eintrag.ok_or(FEHLER)?;
    assert_eq!(status, frage.first() == Some(&20));
    let mut plan = std::collections::VecDeque::from([(frage, antwort)]);
    if status {
        // Aufeinanderfolgende Nachfragen zum selben Auftrag nutzen dieselbe Statusleitung.
        PLAN.with_borrow_mut(|p| {
            while let Some(paar) = p.pop_front_if(|(f, _)| *f == frage) {
                plan.push_back(paar);
            }
        });
    }
    Leitung::oeffnen(status, move || {
        Some(Probe {
            status,
            falsch: false,
            folge: Vec::new().into_iter(),
            antwort: io::Cursor::default(),
            plan,
        })
    })
}

fn alt(ort: &Path, plan: &[(Satz, Satz)]) -> Resultat<Steuerung> {
    PLAN.with_borrow_mut(|p| {
        assert!(p.is_empty());
        p.extend(plan);
    });
    let mut t = probe(ort)?;
    t.verbinden = geplant;
    Ok(t)
}

#[test]
fn ungeklart_nur_als_abbruch_mit_originalsitzung() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    t.sichern("gpu-client", "11")?;
    t.sichern("gpu-offen", "11 22 33 3")?;
    let neu = alt(&ort, &[(STATUS, OFFEN), (ABBRUCH, [0; 8]), (STATUS, FREI)])?;
    neu.schalten("gpu-status");
    assert_eq!(neu.wert().0, "gut");
    assert_eq!(neu.lesen("gpu-offen")?, None);
    assert_eq!(neu.klaeren(), Ok(false));
    PLAN.with_borrow(|p| assert!(p.is_empty()));
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

#[test]
fn ohne_prozessende_kein_abbruch_auch_wenn_aus() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    t.sichern("tentakel-v1", "aus")?;
    t.sichern("gpu-offen", "11 22 33 3")?;
    alt(&ort, &[])?.pruefen();
    assert_eq!(t.lesen("gpu-client")?, None);
    t.sichern("gpu-client", "44")?;
    alt(&ort, &[])?.pruefen();
    t.sichern("gpu-client", "11")?;
    for status in [
        [0, 4, 6, 5000, 6, 0, 2, 2],
        [0, 4, 6, 5000, 6, 2, 2, 0],
        [0, 4, 6, 5000, 6, 1, 2, 0],
        [0, 4, 6, 0, 6, 1, 2, 2],
        [0, 2, 5, 5000, 3, 0, 0, 2],
        [0, 1, 1, 5000, 4, 1, 1, 2],
    ] {
        let neu = alt(&ort, &[(STATUS, status)])?;
        assert!(neu.reservieren(7168, &mut None).is_err());
        assert_eq!(neu.wert().0, "rot");
        assert_eq!(neu.lesen("gpu-offen")?.as_deref(), Some("11 22 33 3"));
    }
    PLAN.with_borrow(|p| assert!(p.is_empty()));
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

#[test]
fn abschluss_braucht_bestaetigung_und_passendes_nachlesen() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    t.sichern("gpu-client", "11")?;
    t.sichern("gpu-offen", "11 22 33 3")?;
    for nachher in [
        None,
        Some(OFFEN),
        Some([0, 1, 1, 5000, 5, 1, 0, 3]),
        Some([0, 1, 1, 5000, 1, 1, 0, 0]),
        Some([0, 1, 1, 5000, 5, 0, 0, 2]),
    ] {
        let mut plan = vec![(STATUS, OFFEN)];
        if let Some(status) = nachher {
            plan.extend([(ABBRUCH, [0; 8]), (STATUS, status)]);
        } else {
            plan.push((ABBRUCH, [1; 8]));
        }
        let neu = alt(&ort, &plan)?;
        neu.pruefen();
        assert_eq!(neu.wert().0, "rot");
        assert_eq!(neu.lesen("gpu-offen")?.as_deref(), Some("11 22 33 3"));
    }
    // Bereits verbuchter Abbruch nach verlorener Antwort: kein zweites 26.
    let neu = alt(&ort, &[(STATUS, FREI)])?;
    neu.pruefen();
    assert_eq!(neu.lesen("gpu-offen")?, None);
    PLAN.with_borrow(|p| assert!(p.is_empty()));
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

#[test]
fn kurze_folge_nur_mit_zusage_und_budgetpause_nach_abschluss() -> Resultat<()> {
    for kurz in [true, false] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let mut t = probe(&ort)?;
        assert!(!t.folge_moeglich());
        assert_eq!(t.fenster("kurz", || Ok(())), Err(WARTEN));
        t.verbinden = if kurz {
            |s| mit_folge(s, false, vec![21, 22, 23, 24, 25, 23, 24, 25, 26])
        } else {
            |s| mit_folge(s, false, vec![21, 22, 23, 24, 25, 23, 26])
        };
        t.reservieren(7168, &mut None)?;
        t.anmelden(Some(77))?;
        let bis = t.fenster("weiter", || Ok(()))?.ok_or(FEHLER)?;
        t.gestartet(bis)?;
        assert!(!t.folge_moeglich());
        t.fertig(bis)?;
        assert!(t.folge_moeglich());
        if kurz {
            let bis = t.fenster("kurz", || Ok(()))?.ok_or(FEHLER)?;
            assert!(bis.saturating_duration_since(Instant::now()) <= Duration::from_secs(19));
            t.gestartet(bis)?;
            t.fertig(bis)?;
            assert_eq!(t.beenden(true, true)?, Some(Duration::ZERO));
        } else {
            assert_eq!(t.fenster("weiter", || Ok(())), Err("gpubudget"));
            assert!(!t.folge_moeglich());
            assert_eq!(t.beenden(true, true)?, Some(Duration::from_secs(540)));
        }
        assert!(!t.folge_moeglich());
        std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;
    }
    for ms in [19_999, 20_001] {
        assert_eq!(lauf::dauer([0, ms, 0, 0, 0, 0, 0, 0], 20_000), Err(FEHLER));
    }
    Ok(())
}

#[test]
fn ohne_aufseher_sofort_nur_bestaetigten_abbruch_nachmelden() -> Resultat<()> {
    for bestaetigt in [false, true] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let mut t = probe(&ort)?;
        t.reservieren(7168, &mut None)?;
        t.anmelden(Some(77))?;
        let marker = t.lesen("gpu-offen")?.ok_or(FEHLER)?;
        let ids = marker
            .split_whitespace()
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| FEHLER)?;
        let &[c, a, s, 3] = ids.as_slice() else {
            return Err(FEHLER);
        };
        let status = [20, c, a, 0, 0, 0, 0, 0];
        PLAN.with_borrow_mut(|p| {
            if bestaetigt {
                p.extend([
                    (status, OFFEN),
                    ([26, c, a, 0, s, 0, 0, 0], [0; 8]),
                    (status, FREI),
                ]);
            } else {
                p.push_back((status, [0, 4, 6, 5000, 6, 0, 2, 2]));
            }
        });
        t.verbinden = geplant;
        assert_eq!(t.beenden(false, true).is_ok(), bestaetigt);
        assert_eq!(t.lesen("gpu-offen")?, (!bestaetigt).then_some(marker));
        PLAN.with_borrow(|p| assert!(p.is_empty()));
        std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;
    }
    Ok(())
}

fn modelllauf(ort: &Path, budgetpause: bool) -> Resultat<(Steuerung, Satz, Satz)> {
    let mut t = probe(ort)?;
    t.verbinden = |s| mit_folge(s, false, vec![21, 22, 23, 24, 25, 23]);
    t.reservieren(7168, &mut None)?;
    t.anmelden(Some(77))?;
    let bis = t.fenster("weiter", || Ok(()))?.ok_or(FEHLER)?;
    t.gestartet(bis)?;
    t.fertig(bis)?;
    if budgetpause {
        assert_eq!(t.fenster("weiter", || Ok(())), Err("gpubudget"));
    }
    let merker = t.lesen("gpu-offen")?.ok_or(FEHLER)?;
    let mut teile = merker.split_ascii_whitespace();
    let mut zahl = || {
        teile
            .next()
            .ok_or(FEHLER)?
            .parse::<u64>()
            .map_err(|_| FEHLER)
    };
    let (c, a, s) = (zahl()?, zahl()?, zahl()?);
    t.verbinden = geplant;
    Ok((t, [20, c, a, 0, 0, 0, 0, 0], [26, c, a, 0, s, 0, 0, 0]))
}

#[test]
fn budgetpause_nur_nach_freigabe_des_eigenen_beendeten_schritts() -> Resultat<()> {
    let offen = [0, 4, 6, 5000, 6, 0, 2, 1];
    let baumende = [0, 4, 6, 5000, 6, 1, 2, 1];
    let frei = [0, 1, 1, 5000, 5, 1, 0, 1];
    for fall in [
        "sofort",
        "spaeter",
        "arbeitspipe",
        "belegt",
        "schritt",
        "wechsel",
        "aus",
        "leer",
        "nachlesen",
        "merker",
    ] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let (mut t, status, abbruch) = modelllauf(&ort, true)?;
        if fall == "wechsel" {
            t.verbinden = |s| {
                let mut l = geplant(s)?;
                l.generation = 5;
                Ok(l)
            };
        } else if fall == "aus" {
            t.schalten("gpu-aus");
            t.schalten("gpu-an");
        } else if fall == "merker" {
            t.sichern("gpu-offen", "11 22 33 3")?;
        }
        PLAN.with_borrow_mut(|plan| {
            assert!(plan.is_empty());
            match fall {
                "merker" => {}
                "belegt" => plan.extend([(status, offen), (status, offen)]),
                "schritt" => plan.push_back((status, OFFEN)),
                "wechsel" => plan.push_back((status, baumende)),
                _ => {
                    if fall == "spaeter" {
                        plan.push_back((status, offen));
                    } else if fall == "arbeitspipe" {
                        plan.push_back((status, [0, 3, 4, 5000, 2, 0, 0, 1]));
                    }
                    plan.extend([
                        (status, baumende),
                        (abbruch, [0; 8]),
                        (status, if fall == "nachlesen" { FREI } else { frei }),
                    ]);
                }
            }
        });
        let ergebnis = t.beenden(false, fall != "leer");
        match fall {
            "sofort" | "spaeter" | "arbeitspipe" => {
                assert_eq!(ergebnis, Ok(Some(Duration::from_secs(540))));
            }
            "aus" | "leer" => assert_eq!(ergebnis, Ok(None)),
            _ => assert_eq!(ergebnis, Err(FEHLER), "{fall}"),
        }
        assert_eq!(t.lesen("gpu-offen")?.is_some(), ergebnis.is_err(), "{fall}");
        PLAN.with_borrow(|p| assert!(p.is_empty()));
        std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;
    }
    Ok(())
}

#[test]
fn regulaeres_entladen_wartet_auf_arbeitsleitung_und_prozessbaum() -> Resultat<()> {
    let wartet = [0, 3, 4, 5000, 2, 0, 0, 1];
    let belegt = [0, 4, 6, 5000, 6, 0, 2, 1];
    let baumende = [0, 4, 6, 5000, 6, 1, 2, 1];
    let frei = [0, 1, 1, 5000, 5, 1, 0, 1];
    for fall in [
        "sofort",
        "spaeter",
        "belegt",
        "schritt",
        "ergebnis",
        "widerspruch",
        "ruecksprung",
        "leer",
    ] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let (t, status, abbruch) = modelllauf(&ort, false)?;
        PLAN.with_borrow_mut(|plan| {
            assert!(plan.is_empty());
            match fall {
                "belegt" => plan.extend([(status, belegt); 6]),
                "schritt" => plan.push_back((status, OFFEN)),
                "widerspruch" => {
                    plan.extend([(status, [0, 3, 7, 5000, 4, 0, 1, 1]), (status, frei)]);
                }
                "ruecksprung" => plan.extend([(status, belegt), (status, wartet), (status, frei)]),
                _ => {
                    if fall == "spaeter" {
                        plan.push_back((status, wartet));
                        plan.extend([(status, belegt); 4]);
                    }
                    let ende = if fall == "ergebnis" {
                        [0, 1, 1, 5000, 4, 1, 1, 1]
                    } else {
                        frei
                    };
                    plan.extend([(status, baumende), (abbruch, [0; 8]), (status, ende)]);
                }
            }
        });
        let ende = t.beenden(false, fall != "leer");
        match fall {
            "sofort" | "spaeter" => assert_eq!(ende, Ok(Some(Duration::ZERO)), "{fall}"),
            "leer" => assert_eq!(ende, Ok(None)),
            _ => assert_eq!(ende, Err(FEHLER), "{fall}"),
        }
        assert_eq!(t.lesen("gpu-offen")?.is_some(), ende.is_err(), "{fall}");
        PLAN.with_borrow(|p| assert!(p.is_empty()));
        std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;
    }
    Ok(())
}

#[test]
fn gespeichertes_ergebnis_wartet_nur_auf_passende_freigabe() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let wartet = [0, 3, 7, 5000, 4, 0, 1, 2];
    let frei = [0, 1, 1, 5000, 4, 1, 1, 2];
    for ende in [FREI, [0, 1, 1, 5000, 4, 1, 1, 3], frei] {
        let t = alt(&ort, &[(STATUS, wartet), (STATUS, wartet), (STATUS, ende)])?;
        t.sichern("gpu-client", "11")?;
        t.sichern("gpu-offen", "11 22 33 2")?;
        assert_eq!(t.klaeren().is_ok(), ende == frei);
        assert_eq!(t.lesen("gpu-offen")?.is_none(), ende == frei);
        PLAN.with_borrow(|p| assert!(p.is_empty()));
    }
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)
}

#[test]
fn vergleich_trennt_kartenwechsel_und_prozessfehler() -> Resultat<()> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    let t = probe(&ort)?;
    let mut ziel = Some("andere Karte".to_owned());
    assert_eq!(
        t.reserviere_modell(7168, &mut ziel, 42),
        Err("TENTAKEL 21 · reservierte Karte weicht von der angeforderten GPU ab")
    );
    assert_eq!(ziel.as_deref(), Some("andere Karte"));
    assert!(t.lesen("gpu-offen")?.is_some());
    std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;

    for (pid, grund) in [
        (78, "TENTAKEL 22 · Prozessanmeldung abgelehnt (Code 1)"),
        (79, "TENTAKEL 22 · ungültige Anmeldeantwort"),
        (80, "TENTAKEL 22 · keine Antwort auf Prozessanmeldung"),
    ] {
        let ort = std::env::temp_dir().join(crate::neues_token());
        let t = probe(&ort)?;
        t.reserviere_modell(7168, &mut None, 42)?;
        assert_eq!(t.prozess_anmelden(Some(pid)), Err(grund));
        assert!(t.lesen("gpu-offen")?.is_some());
        std::fs::remove_dir_all(ort).map_err(|_| FEHLER)?;
    }
    Ok(())
}
