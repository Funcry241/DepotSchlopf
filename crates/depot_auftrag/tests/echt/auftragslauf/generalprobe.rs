//! Nur ein neues Testverzeichnis, ein flüchtiger Schlüssel und ein lokaler Testbroker.
//! Die Wiederherstellung läuft in einem eigenen Prozess ohne sendefähigen Client.
use super::*;
use depot_journal::{bereichshalt, echtversand::offene_absichten};
use depot_kern::{abdruck::sha256_hex, messlatte::ibkr::LANGFRIST};
use depot_regelwerk::langfrist::{self, Entscheidung, Lage};

const NEUSTART: &str = "DEPOT_PROBE_GELESENE_REFERENZ";
const LIMIT: Cent = Cent(9_600);

fn erster_kauf() -> io::Result<GenehmigterAuftrag> {
    let geld = LANGFRIST.startkapital;
    let Some(Entscheidung::Auftrag(kauf)) = langfrist::entscheide(&Lage {
        geld: Cent(9_599),
        brief: LIMIT,
        bestand: 0,
        bargeld: geld,
        frei: geld,
        tagesstart: geld,
        hochstand: geld,
        letzte_kennung: 0,
    }) else {
        return Err(testfehler("Kein Erstkauf"));
    };
    let a = kauf.auftrag();
    assert_eq!((a.richtung, a.stueck, a.limit), (Richtung::Kauf, 10, LIMIT));
    assert_eq!(a.isin.als_str(), "IE00B4L5Y983");
    Ok(kauf)
}

fn anlegen(b: &Bereich<Echt>, zeit: Zeitpunkt) -> io::Result<()> {
    b.belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(testfehler)?;
    let pfad = b.daten().join("journal.txt");
    Journal::einrichten(&pfad).map_err(testfehler)?;
    let mut j = Journal::oeffnen(&pfad).map_err(testfehler)?;
    let topf = Topf::neu(TopfId::A, LANGFRIST.startkapital).map_err(testfehler)?;
    j.setze_topf(&topf).map_err(testfehler)?;
    j.beobachte(
        zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?,
        &format!("echt-start-v1;{};0", sha256_hex(KONTO.as_bytes())),
    )
    .map_err(testfehler)
}

fn pruefe_standwechsel<'a>(
    vor: Vorbereitung<'a>,
    broker: &mut Testbroker,
    b: &Bereich<Echt>,
    zeit: Zeitpunkt,
) -> io::Result<Vorbereitung<'a>> {
    let pfad = b.daten().join("journal.txt");
    let anfang = fs::read(&pfad)?;
    let abbruch = |b: &mut Testbroker, v| {
        auftragslauf(
            v,
            b,
            || Some(zeit),
            |_, _, _| Err(Brokerausfall::KeineAntwort),
        )
    };
    assert!(matches!(abbruch(broker, vor), Err(Fehler::Freigabe)));
    // Nach dem Update ist ein Beleg für den alten Build wirkungslos.
    let alt = Stand {
        build: &"a".repeat(64),
        ..vor.stand
    };
    testfreigabe(vor.daten, b, alt, zeit)?;
    assert!(erstfreigabe::pruefe_gespeichert(vor.daten, alt, zeit));
    assert!(matches!(abbruch(broker, vor), Err(Fehler::Freigabe)));
    assert_eq!(broker.aufrufe, 0);
    assert_eq!(fs::read(&pfad)?, anfang);

    // Auch nach einem gültigen v2-Beleg muss ein geänderter Geldstand
    // vor jeder Reservierung und vor dem ersten Brokerkontakt sperren.
    let geld = erstfreigabe::Geld {
        abdruck: "6666666666666666666666666666666666666666666666666666666666666666",
        voraussetzungen: "7777777777777777777777777777777777777777777777777777777777777777",
    };
    let stand = Stand {
        geld: Some(geld),
        ..vor.stand
    };
    testfreigabe(vor.daten, b, stand, zeit)?;
    let fremd = Stand {
        geld: Some(erstfreigabe::Geld {
            abdruck: &"8".repeat(64),
            ..geld
        }),
        ..stand
    };
    assert!(matches!(
        abbruch(
            broker,
            Vorbereitung {
                stand: fremd,
                ..vor
            }
        ),
        Err(Fehler::Freigabe)
    ));
    assert_eq!(broker.aufrufe, 0);
    assert_eq!(fs::read(&pfad)?, anfang);
    // Ein technisch neu abgenommener Stand mit identischen Geldteilen
    // verwendet die Unterschrift weiter. Die Abbruchprobe läuft damit.
    Ok(Vorbereitung {
        stand: Stand {
            commit: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            build: "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc",
            abnahme: "dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd",
            ..stand
        },
        ..vor
    })
}

#[test]
fn erstkauf_abbruch_neustart_teilfuellung_und_reststorno() -> io::Result<()> {
    if let Ok(referenz) = std::env::var(NEUSTART) {
        return wiederherstellen(&referenz);
    }
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
    anlegen(&b, zeit)?;
    let kauf = erster_kauf()?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand: teststand(),
        auftrag: &kauf,
        frist: Zeitpunkt::lies("2026-11-02T10:01:00Z").ok_or_else(|| testfehler("Frist"))?,
    };
    let mut broker = testbroker(zeit, kauf.auftrag().isin.clone(), LIMIT)?;
    broker.stand = Kontoauszug {
        bargeld: LANGFRIST.startkapital,
        ..Kontoauszug::default()
    };
    let pfad = b.daten().join("journal.txt");
    let vor = pruefe_standwechsel(vor, &mut broker, &b, zeit)?;
    let abbruch = |b: &mut Testbroker, v| {
        auftragslauf(
            v,
            b,
            || Some(zeit),
            |_, _, _| Err(Brokerausfall::KeineAntwort),
        )
    };
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let netz = thread::spawn(move || {
        let mut strom = handschlag(&listener, KONTO)?;
        melde_cash(&mut strom)?;
        let order = lese(&mut strom)?;
        assert!(order.starts_with(&nachricht_kopf()));
        // Der Testbroker hat die Order erhalten und trennt vor der Quittung.
        Ok(order)
    });
    let client = testclient(adresse)?;
    assert_eq!(client.managed_accounts().map_err(testfehler)?, [KONTO]);
    broker.client = Some(client);
    assert!(matches!(
        abbruch(&mut broker, vor),
        Ok(Ausgang::AbgleichOffen {
            nr: 1,
            grund: Fehler::Unklar(_)
        })
    ));
    pruefe_draht(netz, &broker, true)?;
    assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    let offen = fs::read(&pfad)?;
    assert!(abbruch(&mut broker, vor).is_err());
    assert_eq!(broker.aufrufe, 1);
    assert_eq!(fs::read(&pfad)?, offen);
    let referenz = broker
        .gesendet
        .take()
        .ok_or_else(|| testfehler("Order"))?
        .order_ref;
    drop(broker);
    b.setze_leseautomatik(false).map_err(testfehler)?;
    b.setze_leseautomatik(true).map_err(testfehler)?;
    let aus = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", "echt::auftragslauf::generalprobe::erstkauf_abbruch_neustart_teilfuellung_und_reststorno", "--nocapture"])
        .env(NEUSTART, referenz).current_dir(&daten.0).output()?;
    assert!(
        aus.status.success() && String::from_utf8_lossy(&aus.stdout).contains("Reststorno belegt"),
        "{aus:?}"
    );
    assert!(offene_absichten(&b).map_err(testfehler)?.is_empty());
    assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    Ok(())
}

fn wiederherstellen(referenz: &str) -> io::Result<()> {
    let daten = fs::canonicalize(std::env::current_dir()?)?;
    assert_eq!(
        daten.parent(),
        Some(fs::canonicalize(std::env::temp_dir())?.as_path())
    );
    assert!(
        daten
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("depot-auftrag-papier-test-"))
    );
    let b = Bereich::<Echt>::laden(&daten)
        .map_err(testfehler)?
        .ok_or_else(|| testfehler("Konto"))?;
    assert_eq!(b.konto(), KONTO);
    let pfad = b.daten().join("journal.txt");
    let vorher = fs::read(&pfad)?;
    let offen = offene_absichten(&b).map_err(testfehler)?;
    let [(a, l)] = offen.as_slice() else {
        return Err(testfehler("Genau eine Absicht erwartet"));
    };
    assert_eq!((a.referenz(), l.stueck, l.limit), (referenz, 10, LIMIT));
    assert_eq!(
        Journal::oeffnen(&pfad)
            .map_err(testfehler)?
            .stand()
            .auftrag(a.nr())
            .map(|x| x.zustand),
        Some(AuftragsZustand::Unbekannt)
    );
    assert!(echtversand::wiederanlauf(&b, |_, _| Err(Brokerausfall::KeineAntwort)).is_err());
    let mut order = Brokerorder {
        konto: KONTO.into(),
        kontrakt: 123,
        referenz: referenz.into(),
        broker_id: 4711,
        angelegt: None,
        richtung: Richtung::Kauf,
        stueck: 10,
        limit: LIMIT,
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Offen,
        korrektur: false,
        ausfuehrungen: vec![Ausfuehrungsnachweis {
            id: "erstkauf.01".into(),
            platz: "IBIS".into(),
            zeit: a.zeit(),
            stueck: 4,
            kurs: LIMIT,
            gebuehr: None,
        }],
        auszug: Kontoauszug {
            bargeld: Cent(61_550),
            bestand: BTreeMap::from([(l.isin.clone(), 4)]),
            offene: [a.nr()].into(),
            ..Kontoauszug::default()
        },
    };
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
    assert!(lesen(&order).is_err());
    assert_ne!(fs::read(&pfad)?, vorher);
    for f in &mut order.ausfuehrungen {
        f.gebuehr = Some(Cent(50));
    }
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Teilgefuellt)
    );
    let teil = fs::read(&pfad)?;
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Teilgefuellt)
    );
    assert_eq!(fs::read(&pfad)?, teil);
    pruefe_stand(&pfad, 6, a.zeit())?;
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Storniert)
    );
    pruefe_stand(&pfad, 0, a.zeit())?;
    let ende = fs::read(&pfad)?;
    assert_eq!(lesen(&order).map_err(testfehler)?, None);
    assert_eq!(fs::read(&pfad)?, ende);
    println!("Reststorno belegt");
    Ok(())
}

fn pruefe_stand(pfad: &Path, rest: u64, zeit: Zeitpunkt) -> io::Result<()> {
    let j = Journal::oeffnen(pfad).map_err(testfehler)?;
    let s = j.stand();
    let [a] = s.auftraege() else {
        return Err(testfehler("Genau ein Auftrag erwartet"));
    };
    assert_eq!((a.gefuellt(), a.offen_stueck()), (4, rest));
    assert_eq!(a.ausfuehrungen.len(), 1);
    assert_eq!(a.ausfuehrungen.first().map(|f| f.gebuehr), Some(Cent(50)));
    let t = s
        .toepfe()
        .get(&TopfId::A)
        .ok_or_else(|| testfehler("Topf A"))?;
    assert_eq!((t.stueck(&a.beleg.isin), t.bargeld()), (4, Cent(61_550)));
    assert!(!s.echtfenster_frei(zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?));
    Ok(())
}

#[test]
fn veraenderter_vermerk_stoppt_vor_der_uebergabe() -> io::Result<()> {
    pruefe_belegstoerung("journal.vermerk", |text| {
        text.replacen("vermerk-v1", "vermerk-v2", 1)
    })
}

// Unter Windows sperrt das Betriebssystem bereits den zweiten Schreibzugriff.
#[cfg(unix)]
#[test]
fn ein_byte_im_limit_stoppt_vor_der_uebergabe() -> io::Result<()> {
    pruefe_belegstoerung("journal.txt", |text| {
        text.replacen(";10;9600;", ";10;9601;", 1)
    })
}

fn pruefe_belegstoerung(ziel: &str, aendere: impl Fn(&str) -> String) -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
    anlegen(&b, zeit)?;
    let kauf = erster_kauf()?;
    testfreigabe(&daten.0, &b, teststand(), zeit)?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand: teststand(),
        auftrag: &kauf,
        frist: Zeitpunkt::lies("2026-11-02T10:01:00Z").ok_or_else(|| testfehler("Frist"))?,
    };
    let mut broker = testbroker(zeit, kauf.auftrag().isin.clone(), LIMIT)?;
    broker.stand = Kontoauszug {
        bargeld: LANGFRIST.startkapital,
        ..Kontoauszug::default()
    };
    broker.zweiter = Some(broker.stand.clone());
    let pfad = b.daten().join(ziel);
    let mut takt = 0_u32;
    let mut gestoert = None;
    let ergebnis = echtversand::versuche(vor, &mut broker, || {
        takt = takt.saturating_add(1);
        if takt == 5 {
            let original = fs::read_to_string(&pfad).ok()?;
            let neu = aendere(&original);
            assert_eq!(original.len(), neu.len());
            assert_eq!(
                original
                    .bytes()
                    .zip(neu.bytes())
                    .filter(|(a, b)| a != b)
                    .count(),
                1
            );
            let position = original
                .bytes()
                .zip(neu.bytes())
                .position(|(a, b)| a != b)?;
            let mut ausgabe = fs::OpenOptions::new().write(true).open(&pfad).ok()?;
            io::Seek::seek(
                &mut ausgabe,
                io::SeekFrom::Start(u64::try_from(position).ok()?),
            )
            .ok()?;
            io::Write::write_all(&mut ausgabe, &[*neu.as_bytes().get(position)?]).ok()?;
            ausgabe.sync_all().ok()?;
            gestoert = Some(neu);
        }
        Some(zeit)
    });
    assert!(
        matches!(ergebnis, Err(Fehler::Versandbeleg)),
        "{ergebnis:?}"
    );
    assert!(broker.gesendet.is_none());
    assert_eq!(Some(fs::read_to_string(&pfad)?), gestoert);
    Ok(())
}

fn absicht_ohne_netz(b: &Bereich<Echt>) -> io::Result<(Zeitpunkt, String)> {
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:01:00Z").ok_or_else(|| testfehler("Frist"))?;
    anlegen(b, zeit)?;
    let kauf = erster_kauf()?;
    let pfad = b.daten().join("journal.txt");
    let absicht = Journal::oeffnen(&pfad)
        .map_err(testfehler)?
        .beginne_echtversand(
            b,
            &kauf,
            123,
            &depot_journal::konto::Brokerdeckung {
                auszug: &Kontoauszug {
                    bargeld: Cent(100_000),
                    ..Kontoauszug::default()
                },
                abgerechnet: Some(Cent(100_000)),
                nicht_verwendbar: Cent::NULL,
            },
            zeit,
            frist,
        )
        .map_err(testfehler)?
        .in_absicht();
    Ok((zeit, absicht.referenz().into()))
}

#[test]
fn gegenfuellung_nach_abbruch_provision_und_endbeleg() -> io::Result<()> {
    for gebuehr in [168, 169] {
        pruefe_folge(gebuehr, None)?;
    }
    Ok(())
}

#[test]
fn erste_ueberschreitung_bleibt_nach_korrektur_gesperrt() -> io::Result<()> {
    pruefe_folge(169, Some(168))
}

#[test]
fn spaete_ueberschreitung_sperrt_auch_nach_ruecknahme() -> io::Result<()> {
    pruefe_folge(168, Some(169))
}

#[test]
fn korrektur_nach_unten_sperrt_ohne_doppelbuchung() -> io::Result<()> {
    pruefe_folge(168, Some(167))
}

fn pruefe_folge(gebuehr: i64, korrektur: Option<i64>) -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut order) = vier_stueck(&b)?;
    let pfad = b.daten().join("journal.txt");
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
    if let Some(neu) = korrektur {
        return pruefe_korrektur(&b, &isin, zeit, order, gebuehr, neu);
    }
    if gebuehr == 168 {
        bereichshalt::setzen(b.daten()).map_err(testfehler)?;
    }
    assert!(echtversand::wiederanlauf(&b, |_, _| Err(Brokerausfall::KeineAntwort)).is_err());
    pruefe_stand(&pfad, 6, zeit)?;
    gegenfuellung(&mut order, &isin, zeit);
    assert!(lesen(&order).is_err());
    let offen = fs::read(&pfad)?;
    assert!(String::from_utf8_lossy(&offen).contains(";DEF;"));
    assert!(lesen(&order).is_err());
    assert_eq!(offen, fs::read(&pfad)?);
    pruefe_stand(&pfad, 6, zeit)?;
    order
        .ausfuehrungen
        .last_mut()
        .ok_or_else(|| testfehler("DEF"))?
        .gebuehr = Some(Cent(gebuehr));
    let netto = Cent(
        42_350_i64
            .checked_sub(gebuehr)
            .ok_or_else(|| testfehler("Kosten"))?,
    );
    order.auszug.bargeld = netto;
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Teilgefuellt)
    );
    assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    let pruefe = |rest| pruefe_gegenfuellung(&pfad, &isin, rest, netto);
    pruefe(4)?;
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Storniert)
    );
    assert_eq!(lesen(&order).map_err(testfehler)?, None);
    pruefe(0)?;
    Ok(())
}

fn pruefe_gegenfuellung(pfad: &Path, isin: &Isin, rest: u64, netto: Cent) -> io::Result<()> {
    let j = Journal::oeffnen(pfad).map_err(testfehler)?;
    let lage = j.stand().auftrag(1).ok_or_else(|| testfehler("Lage"))?;
    let topf = j
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .ok_or_else(|| testfehler("Topf"))?;
    assert_eq!(
        (
            lage.gefuellt(),
            lage.offen_stueck(),
            lage.ausfuehrungen.len()
        ),
        (6, rest, 2)
    );
    assert_eq!((topf.stueck(isin), topf.bargeld()), (6, netto));
    Ok(())
}

fn pruefe_korrektur(
    b: &Bereich<Echt>,
    isin: &Isin,
    zeit: Zeitpunkt,
    mut order: Brokerorder,
    gebuehr: i64,
    neu: i64,
) -> io::Result<()> {
    let pfad = b.daten().join("journal.txt");
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(b, |_, _| Ok(o.clone()));
    let halt = || {
        bereichshalt::ist_bereichshalt(
            b.daten().parent().ok_or_else(|| testfehler("Basis"))?,
            b.daten(),
        )
        .map_err(testfehler)
    };
    assert!(!halt()?);
    order.auszug.bestand.insert(isin.clone(), 6);
    let mut bericht = |betrag| -> io::Result<Brokerorder> {
        order.ausfuehrungen.truncate(1);
        order.ausfuehrungen.push(Ausfuehrungsnachweis {
            id: "DEF".into(),
            platz: "IBIS".into(),
            zeit,
            stueck: 2,
            kurs: LIMIT,
            gebuehr: Some(Cent(betrag)),
        });
        order.auszug.bargeld = Cent(
            42_350_i64
                .checked_sub(betrag)
                .ok_or_else(|| testfehler("Kosten"))?,
        );
        Ok(order.clone())
    };
    let mut original = bericht(gebuehr)?;
    let saldo = original.auszug.bargeld;
    if gebuehr == 169 {
        original.zustand = KontoStatus::Storniert;
        original.auszug.offene.clear();
    }
    lesen(&original).map_err(testfehler)?;
    assert_eq!(halt()?, gebuehr == 169);
    let mut aenderung = bericht(neu)?;
    aenderung.zustand = KontoStatus::Storniert;
    aenderung.auszug.offene.clear();
    // Der automatische Wiederanlauf liest nur offene Absichten.
    // Auch nach Abschluss muss ein expliziter Abgleich die Änderung erkennen.
    {
        let mut j = Journal::oeffnen(&pfad).map_err(testfehler)?;
        assert!(matches!(
            j.gleiche_echt_ab(b, 1, aenderung),
            Err(depot_journal::JournalFehler::Halt(_))
        ));
    }
    assert!(halt()?);
    original.zustand = KontoStatus::Storniert;
    original.auszug.offene.clear();
    lesen(&original).map_err(testfehler)?;
    pruefe_gegenfuellung(&pfad, isin, 0, saldo)?;
    assert!(halt()?);
    Ok(())
}

fn vier_stueck(b: &Bereich<Echt>) -> io::Result<(Zeitpunkt, Isin, Brokerorder)> {
    let (zeit, referenz) = absicht_ohne_netz(b)?;

    let isin = erster_kauf()?.auftrag().isin.clone();
    let fuellung = |id: &str, stueck, gebuehr| Ausfuehrungsnachweis {
        id: id.into(),
        platz: "IBIS".into(),
        zeit,
        stueck,
        kurs: LIMIT,
        gebuehr,
    };
    let order = Brokerorder {
        konto: KONTO.into(),
        kontrakt: 123,
        referenz,
        broker_id: 4711,
        angelegt: None,
        richtung: Richtung::Kauf,
        stueck: 10,
        limit: LIMIT,
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Offen,
        korrektur: false,
        ausfuehrungen: vec![fuellung("ABC", 4, Some(Cent(50)))],
        auszug: Kontoauszug {
            bargeld: Cent(61_550),
            bestand: BTreeMap::from([(isin.clone(), 4)]),
            offene: [1].into(),
            ..Kontoauszug::default()
        },
    };
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(b, |_, _| Ok(o.clone()));
    assert_eq!(
        lesen(&order).map_err(testfehler)?,
        Some(AuftragsZustand::Teilgefuellt)
    );
    Ok((zeit, isin, order))
}

fn gegenfuellung(order: &mut Brokerorder, isin: &Isin, zeit: Zeitpunkt) {
    order.ausfuehrungen.push(Ausfuehrungsnachweis {
        id: "DEF".into(),
        platz: "IBIS".into(),
        zeit,
        stueck: 2,
        kurs: LIMIT,
        gebuehr: None,
    });
    order.auszug.bestand.insert(isin.clone(), 6);
    order.auszug.bargeld = Cent(42_350);
}

#[test]
fn erste_vormerkung_sichert_alle_ids_gegen_alten_storno() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut alt) = vier_stueck(&b)?;
    let pfad = b.daten().join("journal.txt");
    let mut neu = alt.clone();
    gegenfuellung(&mut neu, &isin, zeit);
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
    let vorher = fs::read_to_string(&pfad)?;
    assert!(lesen(&neu).is_err());
    let nachher = fs::read_to_string(&pfad)?;
    let mut zeilen = nachher
        .strip_prefix(&vorher)
        .ok_or_else(|| testfehler("Journal"))?
        .lines();
    let erste = zeilen.next().ok_or_else(|| testfehler("Vormerkung"))?;
    assert!(erste.contains(";ABC;") && erste.contains(";DEF;"));
    assert!(zeilen.next().is_none());
    neu.ausfuehrungen.reverse();
    assert!(lesen(&neu).is_err());
    assert_eq!(fs::read_to_string(&pfad)?, nachher);
    alt.zustand = KontoStatus::Storniert;
    alt.auszug.offene.clear();
    assert!(lesen(&alt).is_err());
    assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    pruefe_stand(&pfad, 6, zeit)
}

#[test]
fn offene_provision_verdeckt_keine_korrektur_der_ersten_fuellung() -> io::Result<()> {
    for umgekehrt in [false, true] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, isin, mut order) = vier_stueck(&b)?;
        gegenfuellung(&mut order, &isin, zeit);
        let mut widerspruch = order.clone();
        widerspruch
            .ausfuehrungen
            .first_mut()
            .ok_or_else(|| testfehler("ABC"))?
            .gebuehr = Some(Cent(51));
        widerspruch.auszug.bargeld = Cent(42_349);
        if umgekehrt {
            widerspruch.ausfuehrungen.reverse();
        }
        let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
        let halt = || bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler);
        assert!(!halt()?);
        assert!(lesen(&widerspruch).is_err());
        assert!(halt()?);
        order
            .ausfuehrungen
            .last_mut()
            .ok_or_else(|| testfehler("DEF"))?
            .gebuehr = Some(Cent(168));
        order.auszug.bargeld = Cent(42_182);
        order.zustand = KontoStatus::Storniert;
        order.auszug.offene.clear();
        lesen(&order).map_err(testfehler)?;
        pruefe_gegenfuellung(&b.daten().join("journal.txt"), &isin, 0, Cent(42_182))?;
        assert!(halt()?);
    }
    Ok(())
}

#[test]
fn einzelne_vormerkung_aus_v1_sperrt_weiter_den_alten_storno() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, _, mut alt) = vier_stueck(&b)?;
    let pfad = b.daten().join("journal.txt");
    Journal::oeffnen(&pfad)
        .map_err(testfehler)?
        .beobachte(
            zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?,
            &format!("echt-fuellung-v1;1;4711;DEF;IBIS;{zeit};2;9600"),
        )
        .map_err(testfehler)?;
    alt.zustand = KontoStatus::Storniert;
    alt.auszug.offene.clear();
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
    assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    pruefe_stand(&pfad, 6, zeit)
}

/// Gebührenfolge ABC 4 + DEF 2 Stück. Jeder Schritt ist ein eigener
/// Wiederanlauf, liest also das Journal neu von der Platte (Neustart).
/// Der letzte Schritt meldet die Order storniert. Ergebnis: Halt nach jedem
/// Schritt und das gebuchte Bargeld am Ende.
fn gebuehrenfolge(
    vorgebucht: Option<i64>,
    schritte: &[(Option<i64>, Option<i64>)],
    umgekehrt: bool,
) -> io::Result<(Vec<bool>, Cent)> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, referenz) = absicht_ohne_netz(&b)?;
    let isin = erster_kauf()?.auftrag().isin.clone();
    let f = |id: &str, stueck, gebuehr: Option<i64>| Ausfuehrungsnachweis {
        id: id.into(),
        platz: "IBIS".into(),
        zeit,
        stueck,
        kurs: LIMIT,
        gebuehr: gebuehr.map(Cent),
    };
    let mut order = Brokerorder {
        konto: KONTO.into(),
        kontrakt: 123,
        referenz,
        broker_id: 4711,
        angelegt: None,
        richtung: Richtung::Kauf,
        stueck: 10,
        limit: LIMIT,
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Offen,
        korrektur: false,
        ausfuehrungen: Vec::new(),
        auszug: Kontoauszug {
            offene: [1].into(),
            ..Kontoauszug::default()
        },
    };
    let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
    let halt = || bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler);
    if let Some(g) = vorgebucht {
        order.ausfuehrungen = vec![f("ABC", 4, Some(g))];
        order.auszug.bargeld = Cent(61_600_i64.saturating_sub(g));
        order.auszug.bestand = BTreeMap::from([(isin.clone(), 4)]);
        assert_eq!(
            lesen(&order).map_err(testfehler)?,
            Some(AuftragsZustand::Teilgefuellt)
        );
    }
    let mut halte = Vec::new();
    for (i, &(abc, def)) in schritte.iter().enumerate() {
        order.ausfuehrungen = vec![f("ABC", 4, abc), f("DEF", 2, def)];
        if umgekehrt {
            order.ausfuehrungen.reverse();
        }
        let bekannt = abc.unwrap_or(0).saturating_add(def.unwrap_or(0));
        order.auszug.bargeld = Cent(42_400_i64.saturating_sub(bekannt));
        order.auszug.bestand = BTreeMap::from([(isin.clone(), 6)]);
        if i == schritte.len().saturating_sub(1) {
            order.zustand = KontoStatus::Storniert;
            order.auszug.offene.clear();
        }
        let _ = lesen(&order);
        halte.push(halt()?);
    }
    let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
    let bar = j
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .map(Topf::bargeld)
        .unwrap_or_default();
    Ok((halte, bar))
}

type Folge<'a> = (Option<i64>, &'a [(Option<i64>, Option<i64>)], &'a [bool]);

/// E1 (#2223, #2222, #2220): eine bekannte Gebühr geht vor der ersten Buchung
/// nicht verloren. Jede Folge in beiden ID-Reihenfolgen.
#[test]
fn bekannte_gebuehr_bleibt_vor_der_ersten_buchung_belegt() -> io::Result<()> {
    type Folge = (
        Option<i64>,
        &'static [(Option<i64>, Option<i64>)],
        &'static [bool],
    );
    let faelle: [(&str, Folge); 11] = [
        // Fehler ohne Korrektur: 219 ist sofort über 2,18 €.
        (
            "219 dann 50/167",
            (
                None,
                &[(Some(219), None), (Some(50), Some(167))],
                &[true, true],
            ),
        ),
        (
            "51 dann 50/167",
            (
                None,
                &[(Some(51), None), (Some(50), Some(167))],
                &[false, true],
            ),
        ),
        (
            "50 dann 51/167",
            (
                None,
                &[(Some(50), None), (Some(51), Some(167))],
                &[false, true],
            ),
        ),
        (
            "0 dann 50/167",
            (
                None,
                &[(Some(0), None), (Some(50), Some(167))],
                &[false, true],
            ),
        ),
        (
            "50, offen/168, 51/167",
            (
                None,
                &[(Some(50), None), (None, Some(168)), (Some(51), Some(167))],
                &[false, false, true],
            ),
        ),
        // Kontrollen.
        (
            "219 unverändert",
            (
                None,
                &[(Some(219), None), (Some(219), Some(1))],
                &[true, true],
            ),
        ),
        (
            "50 Nachlieferung",
            (
                None,
                &[(Some(50), None), (Some(50), Some(167))],
                &[false, false],
            ),
        ),
        (
            "beide offen",
            (
                None,
                &[(None, None), (Some(50), Some(167))],
                &[false, false],
            ),
        ),
        // ABC 50 schon gebucht.
        (
            "gebucht 50, offen/169",
            (
                Some(50),
                &[(None, Some(169)), (Some(50), Some(169))],
                &[true, true],
            ),
        ),
        (
            "gebucht 50, offen/167",
            (
                Some(50),
                &[(None, Some(167)), (Some(50), Some(167))],
                &[false, false],
            ),
        ),
        (
            "gebucht 50, 51/167",
            (Some(50), &[(Some(51), Some(167))], &[true]),
        ),
    ];
    pruefe_gebuehrenfaelle(&faelle)
}

fn pruefe_gebuehrenfaelle(faelle: &[(&str, Folge<'_>)]) -> io::Result<()> {
    for &(name, (vor, schritte, soll)) in faelle {
        for umgekehrt in [false, true] {
            let (halte, bar) = gebuehrenfolge(vor, schritte, umgekehrt)?;
            assert_eq!(halte, soll, "{name}, umgekehrt {umgekehrt}");
            if soll.last() == Some(&false) {
                assert_eq!(bar, Cent(42_183), "{name}, umgekehrt {umgekehrt}");
            }
        }
    }
    Ok(())
}

/// Nachstellung zu Echtgeldprüfmaus Punkt 1 (Kommentar 8230352966, Forum #2223).
/// Abbruch vor dem Anhang der ersten Vormerkung heißt für das Journal: der erste
/// Abruf hat nie stattgefunden. Danach meldet der Broker die Order storniert,
/// einmal mit einem in sich stimmigen alten Stand (nur ABC, 4 Stück) und einmal
/// mit dem echten Stand nach der DEF-Füllung (6 Stück), dessen Ausführungsliste
/// DEF noch nicht oder schon mit offener Provision enthält.
/// Ausgabe je Fall: gebucht?, Halt, gefüllt, offener Rest, Topfbargeld, Stück, offene Absichten.
fn reserve_nach_abbruch(fall: &str) -> io::Result<String> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, referenz) = absicht_ohne_netz(&b)?;
    let isin = erster_kauf()?.auftrag().isin.clone();
    let f = |id: &str, stueck, gebuehr: Option<i64>| Ausfuehrungsnachweis {
        id: id.into(),
        platz: "IBIS".into(),
        zeit,
        stueck,
        kurs: LIMIT,
        gebuehr: gebuehr.map(Cent),
    };
    let abc = f("ABC", 4, Some(50));
    let (ausfuehrungen, bargeld, stueck) = match fall {
        // Stimmig alter Stand: nur ABC, Konto passt dazu.
        "alt" => (vec![abc], 61_550, 4),
        // Echter Kontostand, Ausführungsliste noch ohne DEF.
        "echt-ohne-def" => (vec![abc], 42_350, 6),
        // Echter Kontostand, DEF da, Provision offen.
        "echt-def-offen" => (vec![abc, f("DEF", 2, None)], 42_350, 6),
        // Echter Kontostand, alles vollständig.
        "echt-voll" => (vec![abc, f("DEF", 2, Some(167))], 42_183, 6),
        _ => return Err(testfehler("Fall")),
    };
    let order = Brokerorder {
        konto: KONTO.into(),
        kontrakt: 123,
        referenz,
        broker_id: 4711,
        angelegt: None,
        richtung: Richtung::Kauf,
        stueck: 10,
        limit: LIMIT,
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Storniert,
        korrektur: false,
        ausfuehrungen,
        auszug: Kontoauszug {
            bargeld: Cent(bargeld),
            bestand: BTreeMap::from([(isin.clone(), stueck)]),
            ..Kontoauszug::default()
        },
    };
    let r = echtversand::wiederanlauf(&b, |_, _| Ok(order.clone()));
    let halt = bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?;
    let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
    let lage = j.stand().auftrag(1).ok_or_else(|| testfehler("Lage"))?;
    let topf = j
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .ok_or_else(|| testfehler("Topf"))?;
    let text = format!(
        "{fall}: gebucht {}, Halt {halt}, gefüllt {}, Rest {}, Bargeld {}, Stück {}",
        r.is_ok(),
        lage.gefuellt(),
        lage.offen_stueck(),
        topf.bargeld().0,
        topf.stueck(&isin),
    );
    drop(j);
    let offen = offene_absichten(&b).map_err(testfehler)?.len();
    Ok(format!("{text}, offene Absichten {offen}"))
}

#[test]
fn reserve_nach_abbruch_vor_der_vormerkung() -> io::Result<()> {
    for fall in ["alt", "echt-ohne-def", "echt-def-offen", "echt-voll"] {
        eprintln!("{}", reserve_nach_abbruch(fall)?);
    }
    Ok(())
}
