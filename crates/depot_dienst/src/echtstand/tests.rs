use super::*;
use depot_journal::{AuftragsBeleg, AuftragsLage, AuftragsZustand as Z, Ausfuehrung};
use depot_kern::{Cent, Isin, TopfId, messlatte::ibkr::LANGFRIST};
use depot_lage::ausfuehrung::{Anlass, Richtung};

fn bereit(t: Zeitpunkt) -> Belege {
    Belege {
        papier: true,
        gateway: Gateway {
            kontakt: Some(t),
            wertpapiersegment: false,
            art: Kontoart::Cash,
            lesen: Some(true),
            halt: false,
        },
        plan: Zeitplan::An,
        lauf: Dienstlauf::Leerlauf,
        fehler: false,
        technik: Technik::Belegt,
        journal: Journalstand::Abgeschlossen,
        fenster: true,
    }
}

#[test]
fn erstfreigabe_nur_nach_pruefung_des_aktuellen_stands() -> Result<(), String> {
    use Freigabe::*;
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    for belege in [
        Belege {
            papier: false,
            ..bereit(t)
        },
        Belege {
            gateway: Gateway {
                art: Kontoart::Unbestaetigt,
                ..bereit(t).gateway
            },
            ..bereit(t)
        },
        Belege {
            gateway: Gateway {
                lesen: Some(false),
                ..bereit(t).gateway
            },
            ..bereit(t)
        },
        Belege {
            gateway: Gateway {
                halt: true,
                ..bereit(t).gateway
            },
            ..bereit(t)
        },
        Belege {
            plan: Zeitplan::Fehler,
            ..bereit(t)
        },
        Belege {
            lauf: Dienstlauf::Beschaeftigt,
            ..bereit(t)
        },
        Belege {
            lauf: Dienstlauf::Update,
            ..bereit(t)
        },
        Belege {
            fehler: true,
            ..bereit(t)
        },
        Belege {
            technik: Technik::Offen,
            ..bereit(t)
        },
        Belege {
            journal: Journalstand::Fehlt,
            ..bereit(t)
        },
        Belege {
            journal: Journalstand::Offen,
            ..bereit(t)
        },
        Belege {
            journal: Journalstand::Ungeklaert,
            ..bereit(t)
        },
    ] {
        let mut aufgerufen = false;
        let f = belege.freigabe(|| {
            aufgerufen = true;
            Gueltig
        });
        assert!(!aufgerufen && f == Wartet);
        let status = belege.betrieb(f, t);
        assert_ne!(status.kopf, "AKTIV");
        let weg = belege.weg(&status, || ("bernstein", "Abgleich nötig".into()));
        assert!(!weg.contains("Mit YubiKey bestätigen"));
    }
    let b = bereit(t);
    for f in [Wartet, Schluessel, Faellig, Gueltig] {
        let status = b.betrieb(b.freigabe(|| f), t);
        assert!(status.freigabe == f);
        let weg = b.weg(&status, || ("bernstein", "Abgleich nötig".into()));
        let (felder, details) = weg
            .split_once("<details id=\"startdetails\"")
            .ok_or("Startdetails fehlen")?;
        assert_eq!(felder.matches("<a href=").count(), 6);
        assert_eq!(details.matches("<a href=").count(), 3);
        assert!(details.contains("/echt/einrichtung#generalprobe"));
        assert_eq!(weg.contains("Mit YubiKey bestätigen"), f == Faellig);
        assert_eq!(weg.contains("Schlüssel einrichten"), f == Schluessel);
        assert_eq!(status.kopf == "AKTIV", f == Gueltig);
        assert!(!status.veraltet(t));
        for sekunden in [1, 899, 900, 901, 902] {
            let jetzt = t
                .sekunden()
                .checked_add(sekunden)
                .and_then(Zeitpunkt::aus_sekunden)
                .ok_or("Zeit")?;
            assert_eq!(status.veraltet(jetzt), sekunden > 900);
            assert!(!b.betrieb(f, jetzt).veraltet(jetzt));
        }
    }
    Ok(())
}

#[test]
fn technikbeleg_im_laufenden_dienst_folgt_zeit_und_programmstand()
-> Result<(), Box<dyn std::error::Error>> {
    use depot_journal::programmbeleg::{self, geldstand};
    use std::fs;

    // Synthetischer Git-Baum mit einer einzigen Cargo.lock, wie im Sammlertest.
    const COMMIT: &str = "d94190a5d032e72b6ea56111e290637833c3952b";
    const BAUM: &str = "08f0a95d75f77263fbad1d6776643822dc224e8a";
    let wurzel = std::env::temp_dir().join(format!("technik-{}", crate::neues_token()));
    let daten = wurzel.join("daten");
    let programm = daten.join("programm");
    let name = BAUM.get(..16).ok_or("Baumkennung")?;
    let ordner = programm.join(name);
    fs::create_dir_all(&ordner)?;
    let aktiv = programmbeleg::Stand {
        baum: BAUM.into(),
        ordner: ordner.clone(),
        abdruecke: programmbeleg::PROGRAMME
            .iter()
            .map(|&p| (p.to_owned(), "0".repeat(64)))
            .collect(),
    };
    fs::write(programm.join("aktuell.txt"), format!("{name}\n"))?;
    let manifest = ordner.join("stand.txt");
    fs::write(&manifest, aktiv.als_text())?;
    let belegpfad = ordner.join(geldstand::DATEI);
    let beleg = geldstand::beleg(
        COMMIT,
        BAUM,
        format!("tree {BAUM}\n\nProbe\n").as_bytes(),
        b"100644 blob 8b7c362149892ab72701c6e237242ba87a47328b\tCargo.lock\0",
    )
    .ok_or("Programmbeleg")?;
    fs::write(&belegpfad, &beleg)?;
    let b = Bereich::<Echt>::einrichten(&daten, "U12345").map_err(|e| e.to_string())?;
    let t = Zeitpunkt::lies("2026-12-17T10:00:17Z").ok_or("Zeit")?;
    let vorher = Zeitpunkt::lies("2026-12-17T10:00:16Z").ok_or("Zeit")?;
    abnahme::vermerke(&b, t, Some((COMMIT, BAUM, 15, 25)))?;
    let mut d = Dienst::neu(
        wurzel.clone(),
        "synthetisch".into(),
        crate::werkbank::cargo_starter(),
        crate::lagerechner(Arc::new(crate::System)),
    );
    d.version = Some(COMMIT.into());
    let pruefe = |zeit, erwartet| {
        assert_eq!(abnahme::technik_belegt(&b, zeit, COMMIT), erwartet);
        assert_eq!(lesen(&d, zeit).status.technik_belegt, erwartet);
    };
    // Alles innerhalb einer Minute. Kein periodischer Neuaufbau darf helfen.
    pruefe(vorher, false);
    pruefe(t, true);
    pruefe(vorher, false);
    pruefe(t, true);
    fs::remove_file(&belegpfad)?;
    pruefe(t, false);
    fs::write(&belegpfad, &beleg)?;
    pruefe(t, true);
    fs::remove_file(&manifest)?;
    pruefe(t, false);
    fs::write(&manifest, aktiv.als_text())?;
    pruefe(t, true);
    abnahme::vermerke(&b, t, None)?;
    pruefe(t, false);
    fs::remove_dir_all(wurzel)?;
    Ok(())
}

#[test]
fn gueltige_freigabe_ist_keine_aussage_ueber_den_naechsten_kauf() -> Result<(), String> {
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    let status = |b: Belege| b.betrieb(Freigabe::Gueltig, t);
    assert_eq!(
        status(Belege {
            plan: Zeitplan::Aus,
            ..bereit(t)
        })
        .kopf,
        "AUS"
    );
    assert_eq!(
        status(Belege {
            fenster: false,
            ..bereit(t)
        })
        .kopf,
        "WARTET"
    );
    let ende = Zeitpunkt::lies("2026-12-17T16:25:00Z").ok_or("Zeit")?;
    let bis_schluss = bereit(ende).betrieb(Freigabe::Gueltig, ende);
    assert!(!bis_schluss.veraltet(ende));
    assert!(bis_schluss.veraltet(Zeitpunkt::lies("2026-12-17T16:25:01Z").ok_or("Zeit")?));
    for (zeit, aktiv) in [
        ("2026-12-17T08:19:59Z", false),
        ("2026-12-17T08:20:00Z", true),
        ("2026-12-17T16:25:00Z", true),
        ("2026-12-17T16:25:01Z", false),
        ("2026-12-19T10:00:00Z", false),
    ] {
        let jetzt = Zeitpunkt::lies(zeit).ok_or("Zeit")?;
        assert_eq!(handelszeit(jetzt), aktiv, "{zeit}");
    }
    Ok(())
}

#[test]
fn auftragsbeleg_trennt_ungeklaert_teilfuellung_und_storno() -> Result<(), String> {
    let mut a = AuftragsLage {
        beleg: AuftragsBeleg {
            nr: 1,
            topf: TopfId::A,
            isin: Isin::neu(LANGFRIST.etf_isin).map_err(|_| "ISIN")?,
            richtung: Richtung::Kauf,
            stueck: 10,
            limit: Cent(9_600),
            anlass: Anlass::Umschichtung,
            stopp_bp: None,
            nach: Vec::new(),
        },
        zustand: Z::Unbekannt,
        versand: Zeitpunkt::lies("2026-12-17T10:00:00Z"),
        frist: None,
        ausfuehrungen: Vec::new(),
    };
    let kauf = auftrag::entscheidungen(std::slice::from_ref(&a));
    assert!(kauf.contains("id=\"echt-entscheidungen\""));
    assert!(kauf.contains("Kauf · Umschichtung zum Anlageziel"));
    assert!(kauf.contains("Ausführung ungeklärt") && !kauf.contains("0 von 10"));
    a.beleg.richtung = Richtung::Verkauf;
    a.beleg.anlass = Anlass::Stopp;
    let verkauf = auftrag::entscheidungen(std::slice::from_ref(&a));
    assert!(verkauf.contains("Verkauf · Schutzstopp"));
    a.beleg.richtung = Richtung::Kauf;
    a.beleg.anlass = Anlass::Umschichtung;
    let offen = auftrag::zeile(&a, false).ok_or("Auftrag fehlt")?;
    assert!(offen.contains("Versand ungeklärt") && offen.contains("Keine Order erneut aufgeben"));
    assert!(offen.contains("Noch kein Beleg") && !offen.contains("0 von 10 Stück"));
    assert!(!offen.contains("<form") && !offen.contains("0,00 €"));
    a.zustand = Z::Teilgefuellt;
    a.ausfuehrungen = vec![
        Ausfuehrung {
            stueck: 2,
            kurs: Cent(9_600),
            gebuehr: Cent(25),
            kurszeit: None
        };
        2
    ];
    let zwischen = auftrag::zeile(&a, true).ok_or("Teilauftrag")?;
    assert!(zwischen.contains("6 Stück offen") && zwischen.contains("Zwischenstand belegt"));
    a.zustand = Z::Storniert;
    let ende = auftrag::zeile(&a, true).ok_or("Storno")?;
    assert!(ende.contains("4 von 10 Stück") && ende.contains("6 Stück storniert"));
    assert!(ende.contains("0,50 €") && ende.matches("0,25 €").count() == 2);
    assert!(ende.contains("Abgeschlossen") && !ende.contains("erneut aufgeben"));
    assert!(!ende.contains("<form") && !ende.contains("<button"));
    a.beleg.richtung = Richtung::Verkauf;
    a.zustand = Z::Verworfen;
    a.ausfuehrungen.clear();
    let verworfen = auftrag::zeile(&a, false).ok_or("Verworfen")?;
    assert!(verworfen.contains("Verkauf") && verworfen.contains("Keine Ausführung gebucht"));
    Ok(())
}

#[test]
fn startdetails_trennen_leseplan_von_freigabe_und_versand() -> Result<(), String> {
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    let mut b = bereit(t);
    b.journal = Journalstand::Ungeklaert;
    let weg = b.weg(&b.betrieb(Freigabe::Wartet, t), || {
        ("bernstein", "Abgleich nötig".into())
    });
    assert!(weg.contains("Startprüfung im Detail"));
    assert!(weg.contains("Versand ungeklärt · keine Order erneut aufgeben"));
    assert!(weg.contains("Leseabgleich erteilt keine Handelsfreigabe"));
    b.fehler = true;
    b.journal = Journalstand::Unlesbar;
    let details = b.startdetails();
    assert!(details.contains("Nicht lesbar"));
    assert!(!details.contains("Kein Bereichshalt festgestellt"));
    assert!(!details.contains("<form"));
    assert!(!details.contains("<button"));
    Ok(())
}

#[test]
fn generalprobe_bleibt_ohne_order_und_trennt_freigaben() -> Result<(), String> {
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    let mut b = bereit(t);
    let status = b.betrieb(Freigabe::Faellig, t);
    let probe = generalprobe::pruefen(&b, &status, t);
    assert!(probe.contains("1 von 12 offen"));
    assert!(probe.contains("Offen · Persönliche Freigabe"));
    assert!(probe.contains("Leseabgleich · eingeplant"));
    b.gateway.halt = true;
    b.technik = Technik::Offen;
    b.gateway.kontakt = None;
    b.journal = Journalstand::Ungeklaert;
    let status = b.betrieb(Freigabe::Wartet, t);
    let s = generalprobe::pruefen(&b, &status, t);
    for punkt in [
        "Versand ungeklärt",
        "Offen · Technische v2-Abnahme",
        "Offen · Gatewaykontakt",
        "Offen · Kein Bereichshalt",
        "Offen · Auftragsfenster",
    ] {
        assert!(s.contains(punkt), "{punkt}");
    }
    let html = generalprobe::karte("unbekannt", t, "<form><script>", "");
    assert!(!html.contains("<form") && !html.contains("<script"));
    assert!(html.contains("Keine Order und keine Handelsfreigabe"));
    Ok(())
}

#[test]
fn nur_feste_haltegruende_aus_dem_echtlauf() {
    let basis = "[IBKR-Echt] EUNL halten. Kein Auftrag erforderlich.";
    assert_eq!(auftrag::haltegrund(&format!("[kein Datum] {basis}")), None);
    assert_eq!(
        auftrag::haltegrund(&format!("{basis} Auftragsfenster ausgeschöpft.")),
        Some("Auftragsfenster ausgeschöpft.")
    );
    assert_eq!(
        auftrag::haltegrund(&format!("{basis} U1234")),
        Some("Einzelgrund nicht protokolliert.")
    );
    assert_eq!(
        auftrag::haltegrund("fremd EUNL halten. Kein Auftrag erforderlich."),
        None
    );
}

#[test]
fn papieralarm_hat_vorrang_vor_laufendem_vorgang() -> Result<(), String> {
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    for lauf in [
        Dienstlauf::Update,
        Dienstlauf::Beschaeftigt,
        Dienstlauf::Liest,
        Dienstlauf::Vorgemerkt,
    ] {
        let b = Belege {
            lauf,
            papier: false,
            ..bereit(t)
        };
        let status = b.betrieb(Freigabe::Wartet, t);
        for grund in ["Papier-Halt", "Journal unlesbar", "Abgleich gescheitert"] {
            let weg = b.weg(&status, || ("rot", grund.into()));
            assert!(weg.contains(&feld(
                "Papierhandel",
                "rot",
                grund,
                "/papier/einrichtung#echtgeld-nachweise"
            )));
        }
        assert!(
            b.weg(&status, || ("bernstein", "Abgleich nötig".into()))
                .contains("Prüfung nach dem laufenden Vorgang")
        );
    }
    Ok(())
}

#[test]
fn offener_kauf_zeigt_restschutz_und_abschaltung_auch_bei_halt() -> Result<(), String> {
    let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    for journal in [Journalstand::Offen, Journalstand::Ungeklaert] {
        for halt in [true, false] {
            let mut b = bereit(t);
            b.journal = journal;
            b.gateway.halt = halt;
            let grund = |b: &Belege| b.betrieb(Freigabe::Wartet, t).grund;
            assert!(grund(&b).contains("Kaufrest stornieren"));
            for plan in [Zeitplan::Aus, Zeitplan::Fehler, Zeitplan::An] {
                b.plan = plan;
                if b.plan == Zeitplan::An {
                    b.gateway.lesen = Some(false);
                }
                assert!(grund(&b).contains("Restschutz nicht gesichert"));
                assert!(grund(&b).contains("IBKR"));
            }
        }
    }
    Ok(())
}
