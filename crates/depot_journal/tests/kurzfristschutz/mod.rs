use super::*;
use depot_journal::datei::kurzfristschutz::{AktiverStopp, Schutz, Schutzbroker, Sicht};
use depot_journal::{KursBeleg, bereichshalt};

#[derive(Default)]
struct Testbroker {
    sicht: Option<Sicht>,
    gelesen: usize,
    stopps: Vec<(u64, Isin, u64, Cent)>,
    stornos: Vec<(u64, u64)>,
    verkaeufe: Vec<GenehmigterAuftrag>,
}

impl Schutzbroker for Testbroker {
    fn lesen(&mut self, _: u64) -> Option<Sicht> {
        self.gelesen = self.gelesen.saturating_add(1);
        self.sicht.take()
    }
    fn setze_stopp(&mut self, kauf: u64, isin: &Isin, stueck: u64, schwelle: Cent) {
        self.stopps.push((kauf, isin.clone(), stueck, schwelle));
    }
    fn storniere_rest(&mut self, kauf: u64, rest: u64) {
        self.stornos.push((kauf, rest));
    }
    fn sende_ausstieg(&mut self, auftrag: &GenehmigterAuftrag) {
        self.verkaeufe.push(auftrag.clone());
    }
}

fn zeit(s: i64) -> Result<Zeitpunkt, String> {
    Zeitpunkt::lies("2026-11-02T10:00:00Z")
        .and_then(|t| t.sekunden().checked_add(s))
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or("Zeit".into())
}

fn fuellung(stueck: u64) -> Ausfuehrung {
    Ausfuehrung {
        stueck,
        kurs: Cent(24_000),
        gebuehr: Cent(100),
        kurszeit: None,
    }
}

fn kauf_drei() -> Result<PathBuf, String> {
    let (pfad, mut j) = p3_bargeld_journal(Cent(1_000_000))?;
    let kauf = kauf_mit_stopp(0, Cent(24_000), Some(500))?;
    assert_eq!(kauf.auftrag().stueck, 10);
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&Grenzen::standard(), TopfId::A, &kauf),
        "Kauf",
    )?;
    for m in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(fuellung(3)),
    ] {
        vorbedingung(j.melde(1, &m), "Teilfüllung")?;
    }
    let lage = j.stand().auftrag(1).ok_or("Kauf fehlt")?;
    assert_eq!((lage.gefuellt(), lage.offen_stueck()), (3, 7));
    assert_eq!(j.stand().stoppkurs(TopfId::A, &wert()?), Some(Cent(22_800)));
    Ok(pfad)
}

fn order(status: KontoStatus, stueck: u64) -> KontoOrder {
    KontoOrder {
        status,
        ausfuehrungen: vec![fuellung(stueck)],
        versand: None,
    }
}

fn sicht(s: i64, aktiv: u64, offen: bool) -> Result<Sicht, String> {
    let abruf = zeit(s)?;
    let isin = wert()?;
    let mut auszug = Kontoauszug {
        bargeld: Cent(927_900),
        bestand: BTreeMap::from([(isin.clone(), 3)]),
        ..Kontoauszug::default()
    };
    let status = if offen {
        auszug.offene.insert(1);
        KontoStatus::Offen
    } else {
        KontoStatus::Storniert
    };
    let mut stopps = Vec::new();
    if aktiv != 0 {
        stopps.push(AktiverStopp {
            broker_id: 356,
            kauf: 1,
            isin: isin.clone(),
            stueck: aktiv,
            schwelle: Cent(22_800),
        });
    }
    let tag = abruf.frankfurt_tag().ok_or("Tag")?;
    let kurs = vorbedingung(
        Kurs::neu(Cent(24_000), "EUR", tag, abruf, Herkunft::Broker),
        "Kurs",
    )?;
    Ok(Sicht {
        abruf,
        auszug,
        stopps,
        orders: BTreeMap::from([(1, order(status, 3))]),
        kurs: Some(KursBeleg::neu(
            "ibkr-verzoegert",
            abruf,
            b"Testkurs",
            isin,
            kurs,
        )?),
    })
}

/// Vor jedem Aufruf wird das Journal erneut geöffnet.
fn schritt(p: &Path, b: &mut Testbroker, s: i64, sicht: Option<Sicht>) -> Result<Schutz, String> {
    b.sicht = sicht;
    vorbedingung(oeffnen(p)?.pruefe_papierschutz(1, zeit(s)?, b), "Schutz")
}

fn halt(p: &Path) -> Result<(), String> {
    let d = p.parent().ok_or("Daten")?;
    assert!(bereichshalt::ist_bereichshalt(d, d)?);
    assert!(bereichshalt::pruefe(d, d).is_err());
    assert!(!d.join("echt/bereich.halt").exists());
    let briefe = d.join("postausgang");
    let text = vorbedingung(
        fs::read_to_string(briefe.join("2026-11-02_teilfuellung_1_3.json")),
        "Warnung",
    )?;
    assert!(
        text.contains("Papier") && text.contains("3 Stück DE0007164600") && text.contains("hoch")
    );
    assert_eq!(
        vorbedingung(fs::read_dir(briefe), "Ausgang")?
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn befund_2_a02_3_p2_abbruch_drei_von_zehn_erst_abgleich_dann_aktiver_stopp() -> Result<(), String>
{
    let p = kauf_drei()?;
    let mut b = Testbroker::default();
    assert_eq!(schritt(&p, &mut b, 0, None)?, Schutz::Ungewiss);
    halt(&p)?;
    let bytes = lesen(&p)?;
    assert_eq!(schritt(&p, &mut b, 29, None)?, Schutz::Ungewiss);
    assert_eq!(lesen(&p)?, bytes);
    assert_eq!(b.gelesen, 1);
    assert_eq!(
        schritt(&p, &mut b, 30, Some(sicht(30, 0, true)?))?,
        Schutz::StoppAngefordert
    );
    assert_eq!(
        schritt(&p, &mut b, 31, Some(sicht(31, 0, true)?))?,
        Schutz::StoppAngefordert
    );
    assert_eq!(b.stopps, vec![(1, wert()?, 3, Cent(22_800))]);
    assert_eq!(
        schritt(&p, &mut b, 32, Some(sicht(32, 3, false)?))?,
        Schutz::Bestaetigt(3)
    );
    let bytes = lesen(&p)?;
    assert_eq!(
        schritt(&p, &mut b, 33, Some(sicht(33, 3, false)?))?,
        Schutz::Bestaetigt(3)
    );
    assert_eq!(lesen(&p)?, bytes);
    assert!(b.verkaeufe.is_empty() && b.stornos.is_empty());
    assert_eq!(
        oeffnen(&p)?
            .stand()
            .auftrag(1)
            .ok_or("Kauf")?
            .ausfuehrungen
            .len(),
        1
    );
    halt(&p)
}

#[test]
fn befund_3_p2_auszug_und_stopp_muessen_zum_kauf_passen() -> Result<(), String> {
    for fehler in 0..7 {
        let p = kauf_drei()?;
        let mut b = Testbroker::default();
        assert_eq!(schritt(&p, &mut b, 0, None)?, Schutz::Ungewiss);
        let mut s = sicht(30, 3, true)?;
        let stopp = s.stopps.first_mut().ok_or("Stopp")?;
        match fehler {
            0 => s.auszug.bargeld = Cent(1),
            1 => stopp.stueck = 10,
            2 => stopp.kauf = 2,
            3 => stopp.broker_id = 0,
            4 => stopp.schwelle = Cent(1),
            5 => s.abruf = zeit(29)?,
            _ => s.orders.clear(),
        }
        assert_eq!(schritt(&p, &mut b, 30, Some(s))?, Schutz::Ungewiss);
        assert!(b.verkaeufe.is_empty() && b.stornos.is_empty() && b.stopps.is_empty());
        assert_eq!(
            schritt(&p, &mut b, 60, Some(sicht(60, 3, true)?))?,
            Schutz::Bestaetigt(3)
        );
        halt(&p)?;
    }
    Ok(())
}

#[test]
fn befund_3_p2_erst_reststorno_dann_nur_ungeschuetzte_menge_verkaufen() -> Result<(), String> {
    for gedeckt in [0_u64, 1] {
        let p = kauf_drei()?;
        let mut b = Testbroker::default();
        assert_eq!(schritt(&p, &mut b, 0, None)?, Schutz::Ungewiss);
        for s in [30, 59] {
            assert_eq!(
                schritt(&p, &mut b, s, Some(sicht(s, gedeckt, true)?))?,
                Schutz::StoppAngefordert
            );
        }
        for s in [60, 61] {
            assert_eq!(
                schritt(&p, &mut b, s, Some(sicht(s, gedeckt, true)?))?,
                Schutz::ReststornoAngefordert
            );
        }
        assert_eq!(b.stornos, vec![(1, 7)]);
        assert!(b.verkaeufe.is_empty());
        assert_eq!(
            schritt(&p, &mut b, 62, Some(sicht(62, gedeckt, false)?))?,
            Schutz::VerkaufOffen
        );
        let [verkauf] = b.verkaeufe.as_slice() else {
            return Err("Genau ein Verkauf".into());
        };
        let a = verkauf.auftrag();
        let menge = 3_u64.checked_sub(gedeckt).ok_or("Menge")?;
        assert!(verkauf.ist_papierprobe());
        assert_eq!(
            (a.kennung.nr(), a.richtung, a.stueck, a.limit),
            (2, Richtung::Verkauf, menge, Cent(23_760))
        );
        assert_eq!(schritt(&p, &mut b, 63, None)?, Schutz::Ungewiss);
        let mut abschluss = sicht(93, gedeckt, false)?;
        abschluss
            .orders
            .insert(2, order(KontoStatus::Gefuellt, menge));
        abschluss.auszug.bargeld = Cent(927_800)
            .checked_add(Cent(24_000).mal_stueck(menge).ok_or("Erlös")?)
            .ok_or("Saldo")?;
        if gedeckt == 0 {
            abschluss.auszug.bestand.clear();
        } else {
            abschluss.auszug.bestand.insert(wert()?, gedeckt);
        }
        let ziel = if gedeckt == 0 {
            Schutz::Verkauft
        } else {
            Schutz::Bestaetigt(gedeckt)
        };
        assert_eq!(schritt(&p, &mut b, 93, Some(abschluss))?, ziel);
        assert_eq!(b.verkaeufe.len(), 1);
        let j = oeffnen(&p)?;
        assert_eq!(j.stand().auftrag(2).ok_or("Verkauf")?.gefuellt(), menge);
        assert_eq!(
            j.stand().ausstiegsreserve(1) == Some(Cent::NULL),
            gedeckt == 0
        );
        halt(&p)?;
    }
    Ok(())
}

#[test]
fn befund_2_a02_weitere_fuellung_und_teilverkauf_aendern_den_schutz() -> Result<(), String> {
    let p = kauf_drei()?;
    let mut b = Testbroker::default();
    assert_eq!(
        schritt(&p, &mut b, 0, Some(sicht(0, 3, true)?))?,
        Schutz::Bestaetigt(3)
    );
    let nachkauf = |s, stopp| -> Result<Sicht, String> {
        let mut a = sicht(s, stopp, false)?;
        a.auszug.bargeld = Cent(879_800);
        a.auszug.bestand.insert(wert()?, 5);
        a.orders
            .get_mut(&1)
            .ok_or("Kauf")?
            .ausfuehrungen
            .push(fuellung(2));
        Ok(a)
    };
    assert_eq!(
        schritt(&p, &mut b, 1, Some(nachkauf(1, 3)?))?,
        Schutz::StoppAngefordert
    );
    assert_eq!(
        schritt(&p, &mut b, 2, Some(nachkauf(2, 5)?))?,
        Schutz::Bestaetigt(5)
    );
    let mut j = oeffnen(&p)?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&Grenzen::standard(), TopfId::A, &verkauf(2, 5)?),
        "Verkauf",
    )?;
    vorbedingung(j.melde(2, &Meldung::Gesendet), "gesendet")?;
    drop(j);
    for (s, aktiv, ergebnis) in [
        (3, 5, Schutz::StoppAngefordert),
        (4, 3, Schutz::Bestaetigt(3)),
    ] {
        let mut teil = nachkauf(s, aktiv)?;
        teil.auszug.bestand.insert(wert()?, 3);
        teil.auszug.bargeld = Cent(927_700);
        teil.auszug.offene.insert(2);
        teil.orders.insert(2, order(KontoStatus::Offen, 2));
        assert_eq!(schritt(&p, &mut b, s, Some(teil))?, ergebnis);
    }
    assert_eq!(
        b.stopps,
        vec![(1, wert()?, 5, Cent(22_800)), (1, wert()?, 3, Cent(22_800))]
    );
    assert!(b.verkaeufe.is_empty());
    Ok(())
}

#[test]
fn befund_3_p2_kein_zweiter_storno_kein_verkauf_bei_fehlendem_kurs() -> Result<(), String> {
    let p = kauf_drei()?;
    let mut b = Testbroker::default();
    assert_eq!(schritt(&p, &mut b, 0, None)?, Schutz::Ungewiss);
    let mut j = oeffnen(&p)?;
    let kauf = kauf_mit_stopp(1, Cent(24_000), Some(500))?;
    assert!(matches!(
        j.reserviere_papiermodell_auftrag(&Grenzen::standard(), TopfId::A, &kauf),
        Err(JournalFehler::Halt(_))
    ));
    drop(j);
    assert_eq!(schritt(&p, &mut b, 30, None)?, Schutz::Ungewiss);
    assert_eq!(
        schritt(&p, &mut b, 60, Some(sicht(60, 0, true)?))?,
        Schutz::StoppAngefordert
    );
    assert_eq!(
        schritt(&p, &mut b, 60, Some(sicht(60, 0, true)?))?,
        Schutz::ReststornoAngefordert
    );
    assert_eq!(schritt(&p, &mut b, 61, None)?, Schutz::Ungewiss);
    assert_eq!(
        schritt(&p, &mut b, 91, Some(sicht(91, 0, true)?))?,
        Schutz::ReststornoAngefordert
    );
    assert_eq!(b.stornos, vec![(1, 7)]);
    let mut s = sicht(92, 0, false)?;
    s.kurs = None;
    assert_eq!(schritt(&p, &mut b, 92, Some(s))?, Schutz::Ungewiss);
    assert!(b.verkaeufe.is_empty());
    assert_eq!(oeffnen(&p)?.stand().letzte_kennung(), 1);
    halt(&p)
}

#[test]
fn befund_2_a02_abgleich_ohne_order_erkennt_den_verbindungsabbruch() -> Result<(), String> {
    let pfad = kauf_drei()?;
    let mut j = oeffnen(&pfad)?;
    let ohne_order = Skript {
        auszug: Kontoauszug {
            bargeld: Cent(927_900),
            bestand: BTreeMap::from([(wert()?, 3)]),
            offene: [1].into_iter().collect(),
            ..Kontoauszug::default()
        },
        ..Skript::default()
    };
    let abw = vorbedingung(j.gleiche_ab(&ohne_order), "Abgleich")?;
    assert!(abw.contains(&Abweichung::OrderFehlt(1)));
    assert_eq!(j.stand().auftrag(1).ok_or("Kauf")?.offen_stueck(), 7);
    drop(j);
    let ordner = pfad.parent().ok_or("Pfad")?;
    let halt = depot_journal::bereichshalt::ist_bereichshalt(ordner, ordner)?;
    let brief = ordner.join("postausgang").is_dir();
    let text = oeffnen(&pfad)?
        .stand()
        .begruendungen()
        .iter()
        .any(|(_, _, t)| t.contains("Schutz ungewiss"));
    assert_eq!((halt, brief, text), (true, true, true));
    Ok(())
}

#[test]
fn befund_2_a02_neustart_nach_kontoabweichung_zaehlt_ab_laufzeit() -> Result<(), String> {
    let pfad = kauf_drei()?;
    let mut b = Testbroker::default();
    let jetzt = zeit(0)?;
    let abw = vorbedingung(
        oeffnen(&pfad)?.gleiche_ab_mit_uhr(&Skript::default(), &|| Some(jetzt)),
        "Historischer Abgleich",
    )?;
    assert!(abw.contains(&Abweichung::OrderFehlt(1)));
    halt(&pfad)?;
    let bytes = lesen(&pfad)?;
    assert_eq!(schritt(&pfad, &mut b, 29, None)?, Schutz::Ungewiss);
    assert_eq!(b.gelesen, 0);
    assert_eq!(lesen(&pfad)?, bytes);
    assert_eq!(
        schritt(&pfad, &mut b, 30, Some(sicht(30, 3, true)?))?,
        Schutz::Bestaetigt(3)
    );
    assert_eq!(b.gelesen, 1);
    // Ein echter Rücksprung bleibt ein Fehler.
    assert!(schritt(&pfad, &mut b, 29, None).is_err());
    assert_eq!(b.gelesen, 1);
    halt(&pfad)
}

#[test]
fn befund_2_a02_ohne_laufuhr_halt_ohne_erfundene_zeit() -> Result<(), String> {
    let pfad = kauf_drei()?;
    let daten = pfad.parent().ok_or("Pfad")?;
    let bytes = lesen(&pfad)?;
    assert!(oeffnen(&pfad)?.melde_schutzabbruch(&|| None).is_err());
    assert!(bereichshalt::ist_bereichshalt(daten, daten)?);
    assert_eq!(lesen(&pfad)?, bytes);
    let jetzt = zeit(0)?;
    vorbedingung(
        oeffnen(&pfad)?.melde_schutzabbruch(&|| Some(jetzt)),
        "Uhr wieder verfügbar",
    )?;
    halt(&pfad)
}
