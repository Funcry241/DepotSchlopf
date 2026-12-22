use depot_journal::bereich::{Bereich, BereichFehler, Echt, Papier};
use depot_journal::ibkr_kontobestaetigung::{Kontomerkmale, anzeige, lesen, speichern};
use depot_kern::Datum;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

const BAUM: &str = "0123456789abcdef0123456789abcdef01234567";
const ANDERER_BAUM: &str = "0123456789abcdef0123456789abcdef01234222";
type Ergebnis = Result<(), Box<dyn Error>>;

struct Ordner(PathBuf);

impl Ordner {
    fn neu(name: &str) -> std::io::Result<Self> {
        let p = std::env::temp_dir().join(format!("depot-bereiche-{}-{name}", std::process::id()));
        fs::create_dir(&p)?;
        Ok(Self(p))
    }
}
impl Drop for Ordner {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn papierkontobestaetigung_wird_beim_kontowechsel_entwertet() -> Ergebnis {
    let ordner = Ordner::neu("kontobestaetigung")?;
    let datum = Datum::neu(2026, 12, 7).ok_or("Datum")?;
    let merkmale = Kontomerkmale {
        eur: true,
        tiered: true,
        aktien_etf_rechte: true,
    };
    Bereich::<Papier>::einrichten(&ordner.0, "DU1234")?;
    let papier = Bereich::<Papier>::laden(&ordner.0)?;
    assert_eq!(lesen(&papier)?, None);
    assert!(
        speichern(
            &papier,
            datum,
            Kontomerkmale {
                tiered: false,
                ..merkmale
            }
        )
        .is_err()
    );
    assert_eq!(lesen(&papier)?, None);
    speichern(&papier, datum, merkmale)?;
    assert!(anzeige(&papier, datum)?);
    assert!(anzeige(&papier, datum.plus_tage(-1).ok_or("Vortag")?).is_err());
    let belegpfad = ordner.0.join("ibkr-papier-kontobestaetigung.txt");
    assert!(fs::read_to_string(&belegpfad)?.starts_with("ibkr-papier-kontobestaetigung-v2;"));
    fs::write(
        &belegpfad,
        format!("ibkr-papier-kontobestaetigung-v1;DU1234;{datum};cash;eur;tiered;aktien-etf\n"),
    )?;
    assert_eq!(lesen(&papier)?, Some(datum));
    Bereich::<Papier>::einrichten(&ordner.0, "DU1234")?;
    assert_eq!(lesen(&papier)?, Some(datum));

    Bereich::<Papier>::einrichten(&ordner.0, "DU5678")?;
    let anderes = Bereich::<Papier>::laden(&ordner.0)?;
    assert_eq!(lesen(&anderes)?, None);
    assert!(!anzeige(&anderes, datum)?);
    assert!(anzeige(&papier, datum).is_err());
    assert_eq!(lesen(&papier)?, None);
    assert!(speichern(&papier, datum, merkmale).is_err());
    Bereich::<Papier>::einrichten(&ordner.0, "DU1234")?;
    assert_eq!(lesen(&papier)?, None);
    Ok(())
}

#[test]
fn kontoart_sperrt_nur_echt_und_alte_abfragen_entsperren_nicht() -> Ergebnis {
    use depot_journal::bereichshalt;
    use depot_kern::Zeitpunkt;
    let ordner = Ordner::neu("kontoart")?;
    let echt = Bereich::<Echt>::einrichten(&ordner.0, "U12345")?;
    let vorher = Zeitpunkt::lies("2026-12-10T09:00:00Z").ok_or("Zeit")?;
    let margin = Zeitpunkt::lies("2026-12-10T09:01:00Z").ok_or("Zeit")?;
    let unbekannt = Zeitpunkt::lies("2026-12-10T09:02:00Z").ok_or("Zeit")?;
    let cash = Zeitpunkt::lies("2026-12-10T09:03:00Z").ok_or("Zeit")?;
    assert!(
        bereichshalt::pruefe(&ordner.0, echt.daten())
            .is_err_and(|grund| grund == depot_journal::bereich::KONTOART_FEHLT)
    );
    assert!(bereichshalt::pruefe(&ordner.0, &ordner.0).is_ok());
    assert!(
        echt.belege_gatewaykontoart(vorher, Some("Cash"))?
            .ist_cash()
    );
    assert!(
        !echt
            .belege_gatewaykontoart(margin, Some("Reg T Margin"))?
            .ist_cash()
    );
    assert!(
        bereichshalt::pruefe(&ordner.0, echt.daten())
            .is_err_and(|grund| grund.contains("Margin-Konto erkannt"))
    );
    assert!(
        !echt
            .belege_gatewaykontoart(vorher, Some("Cash"))?
            .ist_cash()
    );
    assert!(
        !echt
            .belege_gatewaykontoart(margin, Some("Cash"))?
            .ist_cash()
    );
    assert!(bereichshalt::pruefe(&ordner.0, &ordner.0).is_ok());

    echt.belege_gatewaykontoart(unbekannt, None)?;
    assert!(
        bereichshalt::pruefe(&ordner.0, echt.daten())
            .is_err_and(|grund| grund == depot_journal::bereich::KONTOART_FEHLT)
    );
    assert!(echt.belege_gatewaykontoart(cash, Some("cAsH"))?.ist_cash());
    assert!(bereichshalt::pruefe(&ordner.0, echt.daten()).is_ok());
    fs::write(echt.daten().join("umgebung.txt"), "echt\nU54321\n")?;
    assert!(bereichshalt::pruefe(&ordner.0, echt.daten()).is_err());
    Ok(())
}

fn aktiv(daten: &Path) -> std::io::Result<()> {
    let ordner = daten.join("programm").join("0123456789abcdef");
    fs::create_dir_all(&ordner)?;
    fs::write(daten.join("geprueft.txt"), format!("geprueft-v1;{BAUM}\n"))?;
    fs::write(daten.join("programm/aktuell.txt"), "0123456789abcdef\n")?;
    let hash = "0".repeat(64);
    fs::write(
        ordner.join("stand.txt"),
        format!(
            "programm-v1\nbaum={BAUM}\ndepot_waechter={hash}\ndepot_dienst={hash}\ndepot_sammler={hash}\ndepot_berater={hash}\n"
        ),
    )
}

#[test]
fn beide_bereiche_getrennt_und_einrichtung_ueberschreibt_nichts() -> Ergebnis {
    let d = Ordner::neu("einrichten")?;
    assert_eq!(Bereich::<Echt>::laden(&d.0)?, None);
    assert!(!d.0.join("echt").exists());
    for ungeeignet in [
        "DU123",
        "DUR123",
        "U",
        "UU123",
        "U١",
        "U123\necht",
        "U123456789012345678901",
    ] {
        assert_eq!(
            Bereich::<Echt>::einrichten(&d.0, ungeeignet),
            Err(BereichFehler::Kontonummer)
        );
    }
    assert!(!d.0.join("echt").exists());
    fs::write(d.0.join("ibkr-papierkonto.txt"), "DUR123\n")?;
    let papier = Bereich::<Papier>::laden(&d.0)?;
    let echt = Bereich::<Echt>::einrichten(&d.0, "U123")?;
    assert_eq!(papier.daten(), d.0);
    assert_eq!(echt.daten(), d.0.join("echt"));
    assert_eq!(papier.port(), 4002);
    assert_eq!(echt.port(), 4001);
    assert_eq!(echt.konto(), "U123");
    assert_eq!(Bereich::<Echt>::einrichten(&d.0, "U123")?, echt);
    assert_eq!(
        Bereich::<Echt>::einrichten(&d.0, "U456"),
        Err(BereichFehler::FremdesKonto)
    );
    assert_eq!(
        fs::read_to_string(echt.daten().join("umgebung.txt"))?,
        "echt\nU123\n"
    );
    assert_eq!(
        fs::read_to_string(d.0.join("ibkr-papierkonto.txt"))?,
        "DUR123\n"
    );
    assert_eq!(Bereich::<Echt>::laden(&d.0)?, Some(echt));
    Ok(())
}

#[test]
fn versand_braucht_aktuellen_gleichen_beleg_gateway_und_programmstand() -> Ergebnis {
    let d = Ordner::neu("versand")?;
    fs::write(d.0.join("ibkr-papierkonto.txt"), "DU123")?;
    let p = Bereich::<Papier>::laden(&d.0)?;
    let e = Bereich::<Echt>::einrichten(&d.0, "U123")?;
    assert_eq!(
        p.pruefe_versand(4002, "DU123", BAUM),
        Err(BereichFehler::Programmstand)
    );
    aktiv(&d.0)?;
    p.pruefe_versand(4002, "DU123", BAUM)?;
    for (port, konto) in [(4001, "DU123"), (4002, "U123"), (4002, "DU124")] {
        assert_eq!(
            p.pruefe_versand(port, konto, BAUM),
            Err(BereichFehler::Gateway)
        );
    }
    assert_eq!(
        e.pruefe_versand(4002, "DU123", BAUM),
        Err(BereichFehler::Gateway)
    );
    assert_eq!(
        e.pruefe_versand(4001, "U123", BAUM),
        Err(BereichFehler::Halt)
    );
    let zeit = depot_kern::Zeitpunkt::lies("2026-12-10T09:00:00Z").ok_or("Zeit")?;
    e.belege_gatewaykontoart(zeit, Some("Cash"))?;
    assert_eq!(
        e.pruefe_versand(4001, "U123", BAUM),
        Err(BereichFehler::Echtfreigabe)
    );
    fs::write(e.daten().join("bereich.halt"), "")?;
    assert_eq!(
        e.pruefe_versand(4001, "U123", BAUM),
        Err(BereichFehler::Halt)
    );
    p.pruefe_versand(4002, "DU123", BAUM)?;
    fs::remove_file(e.daten().join("bereich.halt"))?;
    fs::write(d.0.join("not-halt"), "")?;
    assert_eq!(
        e.pruefe_versand(4001, "U123", BAUM),
        Err(BereichFehler::Halt)
    );
    assert_eq!(
        p.pruefe_versand(4002, "DU123", BAUM),
        Err(BereichFehler::Halt)
    );
    fs::remove_file(d.0.join("not-halt"))?;
    fs::write(
        d.0.join("geprueft.txt"),
        format!("geprueft-v1;{ANDERER_BAUM}\n"),
    )?;
    assert_eq!(
        p.pruefe_versand(4002, "DU123", ANDERER_BAUM),
        Err(BereichFehler::Programmstand)
    );
    assert_eq!(
        p.pruefe_versand(4002, "DU123", BAUM),
        Err(BereichFehler::Programmstand)
    );
    aktiv(&d.0)?;
    fs::write(d.0.join("ibkr-papierkonto.txt"), "DU124")?;
    assert_eq!(
        p.pruefe_versand(4002, "DU123", BAUM),
        Err(BereichFehler::Kontobeleg)
    );
    fs::remove_file(e.daten().join("umgebung.txt"))?;
    assert_eq!(
        e.pruefe_versand(4001, "U123", BAUM),
        Err(BereichFehler::Kontobeleg)
    );
    Ok(())
}

#[test]
fn ungueltiger_umgebungsbeleg_bleibt_bei_einrichtung_erhalten() -> Ergebnis {
    let d = Ordner::neu("ungueltig")?;
    fs::create_dir(d.0.join("echt"))?;
    let beleg = d.0.join("echt/umgebung.txt");
    for falsch in [
        "",
        "papier\nU123\n",
        "echt\nDU123\n",
        "echt\nU123\nU124\n",
        "echt\n U123",
    ] {
        fs::write(&beleg, falsch)?;
        assert_eq!(Bereich::<Echt>::laden(&d.0), Err(BereichFehler::Kontobeleg));
        assert_eq!(
            Bereich::<Echt>::einrichten(&d.0, "U123"),
            Err(BereichFehler::Kontobeleg)
        );
        assert_eq!(fs::read_to_string(&beleg)?, falsch);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn verlinkte_konten_und_bereichsverzeichnisse_bleiben_gesperrt() -> Ergebnis {
    use std::os::unix::fs::symlink;
    let d = Ordner::neu("links")?;
    let fremd = Ordner::neu("fremd")?;
    fs::write(fremd.0.join("umgebung.txt"), "echt\nU123\n")?;
    symlink(&fremd.0, d.0.join("echt"))?;
    assert_eq!(Bereich::<Echt>::laden(&d.0), Err(BereichFehler::Kontobeleg));
    assert_eq!(
        Bereich::<Echt>::einrichten(&d.0, "U123"),
        Err(BereichFehler::Kontobeleg)
    );
    assert!(!fremd.0.join("einrichtung.lock").exists());
    fs::remove_file(d.0.join("echt"))?;
    fs::create_dir(d.0.join("echt"))?;
    symlink(fremd.0.join("umgebung.txt"), d.0.join("echt/umgebung.txt"))?;
    assert_eq!(Bereich::<Echt>::laden(&d.0), Err(BereichFehler::Kontobeleg));
    Ok(())
}

#[test]
fn parallele_einrichtung_ordnet_genau_ein_konto_zu() -> Ergebnis {
    let d = Ordner::neu("parallel")?;
    let bereit = std::sync::Barrier::new(2);
    std::thread::scope(|gruppe| -> Ergebnis {
        let versuch = |konto| {
            bereit.wait();
            Bereich::<Echt>::einrichten(&d.0, konto)
        };
        let a = gruppe.spawn(move || versuch("U123"));
        let b = versuch("U124");
        let a = a.join().map_err(|_| "Einrichtung wurde unterbrochen")?;
        let ((Ok(bereich), Err(BereichFehler::FremdesKonto))
        | (Err(BereichFehler::FremdesKonto), Ok(bereich))) = (a, b)
        else {
            return Err("Es muss genau eine Einrichtung erfolgreich sein".into());
        };
        assert_eq!(Bereich::<Echt>::laden(&d.0)?, Some(bereich));
        Ok(())
    })
}

#[test]
fn stkcash_nur_nach_neuem_exaktem_abruf() -> Ergebnis {
    use depot_kern::Zeitpunkt;
    let ordner = Ordner::neu("stkcash")?;
    let echt = Bereich::<Echt>::einrichten(&ordner.0, "U61723")?;
    let alt = Zeitpunkt::lies("2026-12-19T10:00:00Z").ok_or("Zeit")?;
    let neu = Zeitpunkt::lies("2026-12-19T10:01:00Z").ok_or("Zeit")?;
    let pfad = echt.daten().join("gateway-kontoart.txt");
    for version in [1, 2] {
        fs::write(
            &pfad,
            format!("echt-gateway-kontoart-v{version};U61723;{alt};STKCASH\n"),
        )?;
        assert!(echt.kontoart_ungelesen()?);
        assert!(depot_journal::bereichshalt::pruefe(&ordner.0, echt.daten()).is_err());
    }
    assert!(
        echt.belege_gatewaykontoart(neu, Some("STKCASH"))?
            .ist_cash()
    );
    assert!(
        echt.letzte_gatewaykontoart()?
            .ok_or("Beleg fehlt")?
            .ist_cash()
    );
    assert!(
        !echt
            .belege_gatewaykontoart(neu, Some("STKMRGN"))?
            .ist_cash()
    );
    assert!(
        !echt
            .belege_gatewaykontoart(neu, Some("STKCASH"))?
            .ist_cash()
    );
    for (konto, wert) in [
        ("U61723", "CASH"),
        ("U61723", "STKMRGN"),
        ("U61724", "STKCASH"),
    ] {
        fs::write(
            &pfad,
            format!("echt-gateway-kontoart-v3;{konto};{neu};{wert}\n"),
        )?;
        assert!(echt.letzte_gatewaykontoart().is_err());
    }
    Ok(())
}
