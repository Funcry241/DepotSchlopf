use super::*;
use depot_journal::{AuftragsBeleg, AuftragsLage, AuftragsZustand as Z, Ausfuehrung};
use depot_kern::{Cent, Isin, TopfId, messlatte::ibkr::LANGFRIST};
use depot_lage::ausfuehrung::{Anlass, Richtung};

fn bereit(t: Zeitpunkt) -> Belege {
    Belege {
        papier: true,
        gateway: Gateway {
            kontakt: Some(t),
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
        assert!(!belege.weg(&status).contains("Mit YubiKey bestätigen"));
    }
    let b = bereit(t);
    for f in [Wartet, Schluessel, Faellig, Gueltig] {
        let status = b.betrieb(b.freigabe(|| f), t);
        assert!(status.freigabe == f);
        let weg = b.weg(&status);
        assert_eq!(weg.matches("<a href=").count(), 6);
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
