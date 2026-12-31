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

fn vor_buchung(b: &Bereich<Echt>) -> io::Result<(Zeitpunkt, Isin, Brokerorder)> {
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
    Ok((zeit, isin, order))
}

fn vier_stueck(b: &Bereich<Echt>) -> io::Result<(Zeitpunkt, Isin, Brokerorder)> {
    let (zeit, isin, order) = vor_buchung(b)?;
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

fn gebuehren(order: &mut Brokerorder, abc: Option<i64>, def: Option<i64>) -> io::Result<()> {
    for f in &mut order.ausfuehrungen {
        f.gebuehr = match f.id.as_str() {
            "ABC" => abc,
            "DEF" => def,
            _ => return Err(testfehler("ID")),
        }
        .map(Cent);
    }
    order.auszug.bargeld = Cent(
        42_400_i64
            .checked_sub(abc.unwrap_or_default())
            .and_then(|v| v.checked_sub(def.unwrap_or_default()))
            .ok_or_else(|| testfehler("Saldo"))?,
    );
    Ok(())
}

fn erste_provision(alt: i64, neu: i64) -> io::Result<()> {
    for drehen in [false, true] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, isin, mut order) = vor_buchung(&b)?;
        gegenfuellung(&mut order, &isin, zeit);
        let pfad = b.daten().join("journal.txt");
        let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
        let halt = || bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler);
        gebuehren(&mut order, Some(alt), None)?;
        if drehen {
            order.ausfuehrungen.reverse();
        }
        assert!(lesen(&order).is_err());
        assert_eq!(halt()?, alt > 218);
        let offen = fs::read(&pfad)?;
        order.ausfuehrungen.reverse();
        assert!(lesen(&order).is_err());
        assert_eq!(fs::read(&pfad)?, offen);
        // Später fehlt auch die erste Provision. Kein Vergessen, keine Nullbuchung.
        gebuehren(&mut order, None, None)?;
        assert!(lesen(&order).is_err());
        assert_eq!(halt()?, alt > 218);
        gebuehren(&mut order, Some(neu), Some(167))?;
        order.zustand = KontoStatus::Storniert;
        order.auszug.offene.clear();
        if alt != neu {
            assert!(lesen(&order).is_err());
            assert!(halt()?);
            let nachher = fs::read(&pfad)?;
            assert!(nachher.starts_with(&offen));
            assert!(nachher.len() > offen.len());
            assert!(lesen(&order).is_err());
            assert_eq!(fs::read(&pfad)?, nachher);
            let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
            let a = j.stand().auftrag(1).ok_or_else(|| testfehler("Auftrag"))?;
            assert_eq!((a.gefuellt(), a.offen_stueck()), (0, 10));
            continue;
        }
        assert_eq!(
            lesen(&order).map_err(testfehler)?,
            Some(AuftragsZustand::Storniert)
        );
        assert_eq!(lesen(&order).map_err(testfehler)?, None);
        pruefe_gegenfuellung(&pfad, &isin, 0, order.auszug.bargeld)?;
        assert_eq!(halt()?, alt > 218 || alt != neu || neu > 51);
    }
    Ok(())
}

#[test]
fn bekannte_ueberschreitung_sperrt_vor_erstbuchung_und_bleibt() -> io::Result<()> {
    erste_provision(219, 50)?;
    erste_provision(219, 219)
}

#[test]
fn vorgemerkter_cent_widerspruch_in_beide_richtungen_sperrt() -> io::Result<()> {
    erste_provision(50, 51)?;
    erste_provision(51, 50)
}

#[test]
fn bestaetigte_null_ist_keine_fehlende_provision() -> io::Result<()> {
    erste_provision(0, 0)?;
    erste_provision(0, 1)?;
    erste_provision(1, 0)
}

#[test]
fn nachlieferung_ohne_widerspruch_bleibt_frei() -> io::Result<()> {
    erste_provision(50, 50)?;
    erste_provision(51, 51)
}

#[test]
fn wechselnde_luecken_addieren_nur_bekannte_gebuehren_je_id() -> io::Result<()> {
    for def in [168, 169] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, isin, mut order) = vor_buchung(&b)?;
        gegenfuellung(&mut order, &isin, zeit);
        let lesen = |o: &Brokerorder| echtversand::wiederanlauf(&b, |_, _| Ok(o.clone()));
        let halt = || bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler);
        gebuehren(&mut order, Some(50), None)?;
        assert!(lesen(&order).is_err());
        assert!(!halt()?);
        gebuehren(&mut order, None, Some(def))?;
        assert!(lesen(&order).is_err());
        assert_eq!(halt()?, def == 169);
        // Gleiche Summe (218) verdeckt bei DEF=168 zwei Änderungen.
        gebuehren(&mut order, Some(51), Some(167))?;
        order.zustand = KontoStatus::Storniert;
        order.auszug.offene.clear();
        assert!(lesen(&order).is_err());
        assert!(halt()?);
        let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
        let a = j.stand().auftrag(1).ok_or_else(|| testfehler("Auftrag"))?;
        assert_eq!((a.gefuellt(), a.offen_stueck()), (0, 10));
    }
    Ok(())
}

#[test]
fn gemeinsame_vormerkung_v2_ohne_gebuehr_ist_keine_null() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut order) = vor_buchung(&b)?;
    gegenfuellung(&mut order, &isin, zeit);
    let pfad = b.daten().join("journal.txt");
    Journal::oeffnen(&pfad)
        .map_err(testfehler)?
        .beobachte(
            zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?,
            &format!(
                "echt-fuellungen-v2;1;4711;ABC;IBIS;{zeit};4;9600|4711;DEF;IBIS;{zeit};2;9600"
            ),
        )
        .map_err(testfehler)?;
    gebuehren(&mut order, Some(50), Some(167))?;
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    echtversand::wiederanlauf(&b, |_, _| Ok(order)).map_err(testfehler)?;
    assert!(!bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
    pruefe_gegenfuellung(&pfad, &isin, 0, Cent(42_183))
}

// Reale Vermerkstruktur, reproduzierbare Schnitte vor und nach einem
// Teilanhang. Der Test liest ausschließlich die eigene synthetische Kopie.
#[test]
fn abgebrochener_anhang_darf_alten_storno_nicht_freigeben() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut alt) = vier_stueck(&b)?;
    let pfad = b.daten().join("journal.txt");
    let vermerk = b.daten().join("journal.vermerk");
    let vorher = fs::read(&pfad)?;
    let mut neu = alt.clone();
    gegenfuellung(&mut neu, &isin, zeit);
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(neu.clone())).is_err());
    let nachher = fs::read(&pfad)?;
    let laenge = nachher
        .len()
        .checked_sub(vorher.len())
        .ok_or_else(|| testfehler("Anhang"))?;
    let plan = depot_journal::vermerk_fuer(&vorher, u64::try_from(laenge).map_err(testfehler)?)
        .ok_or_else(|| testfehler("Plan"))?;
    alt.zustand = KontoStatus::Storniert;
    alt.auszug.offene.clear();
    for ende in vorher.len()..nachher.len() {
        let schnitt = nachher.get(..ende).ok_or_else(|| testfehler("Schnitt"))?;
        fs::write(&pfad, schnitt)?;
        fs::write(&vermerk, &plan)?;
        for _ in 0..2 {
            // Parallel gestartete Kindprozesse können die Dateisperre kurz
            // erben. Belegt gilt ausdrücklich nicht als bestandene Haltprobe.
            let mut ergebnis = Journal::oeffnen(&pfad);
            for _ in 0..50 {
                if !matches!(&ergebnis, Err(depot_journal::JournalFehler::Belegt)) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
                ergebnis = Journal::oeffnen(&pfad);
            }
            assert!(
                matches!(
                    &ergebnis,
                    Err(depot_journal::JournalFehler::Halt(grund)) if grund.contains("Unvollständiger Anhang")
                ),
                "Schnitt {ende} von {}..{} {:?}",
                vorher.len(),
                nachher.len(),
                ergebnis.err()
            );
            assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt.clone())).is_err());
            assert_eq!(fs::read(&pfad)?, schnitt);
            assert_eq!(fs::read_to_string(&vermerk)?, plan);
        }
    }
    fs::write(&pfad, nachher)?;
    drop(Journal::oeffnen(&pfad).map_err(testfehler)?);
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
    pruefe_stand(&pfad, 6, zeit)
}

#[test]
fn alter_storno_passt_nicht_zum_brokerbestand_von_sechs_stueck() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut alt) = vier_stueck(&b)?;
    alt.zustand = KontoStatus::Storniert;
    alt.auszug.offene.clear();
    alt.auszug.bestand.insert(isin, 6);
    alt.auszug.bargeld = Cent(42_350);
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
    pruefe_stand(&b.daten().join("journal.txt"), 6, zeit)
}

#[test]
fn gebuchte_provision_zaehlt_bei_spaeterer_luecke_weiter() -> io::Result<()> {
    for def in [168, 169] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, isin, mut order) = vier_stueck(&b)?;
        gegenfuellung(&mut order, &isin, zeit);
        gebuehren(&mut order, None, Some(def))?;
        order.auszug.bargeld = Cent(42_350 - def);
        for _ in 0..2 {
            assert!(echtversand::wiederanlauf(&b, |_, _| Ok(order.clone())).is_err());
            assert_eq!(
                bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?,
                def == 169
            );
            pruefe_stand(&b.daten().join("journal.txt"), 6, zeit)?;
        }
    }
    Ok(())
}

#[test]
fn man_darf_zehn_stueck_nach_abbruch_nicht_mit_sechs_abschliessen() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut sechs) = vier_stueck(&b)?;
    gegenfuellung(&mut sechs, &isin, zeit);
    gebuehren(&mut sechs, Some(50), Some(168))?;
    sechs.zustand = KontoStatus::Storniert;
    sechs.auszug.offene.clear();
    let mut voll = sechs.clone();
    voll.ausfuehrungen
        .last_mut()
        .ok_or_else(|| testfehler("DEF"))?
        .stueck = 6;
    voll.auszug.bestand.insert(isin, 10);
    voll.auszug.bargeld = Cent(3782);
    voll.zustand = KontoStatus::Gefuellt;
    let pfad = b.daten().join("journal.txt");
    echtversand::wiederanlauf(&b, |_, _| Ok(voll)).map_err(testfehler)?;
    let ganz = fs::read(&pfad)?;
    // Der Abruf belegt zuerst seine Füllungen, dann folgt die Buchung als
    // eigener Anhang. Abgebrochen wird nur die Buchung.
    let spur = ganz
        .windows(22)
        .rposition(|w| w == b"echt-fuellungen-v3;1;4")
        .ok_or_else(|| testfehler("Spur"))?;
    let ende = ganz
        .get(spur..)
        .unwrap_or_default()
        .iter()
        .position(|&c| c == b'\n')
        .and_then(|i| spur.checked_add(i)?.checked_add(1))
        .ok_or_else(|| testfehler("Zeilenende"))?;
    let vorher = ganz.get(..ende).ok_or_else(|| testfehler("Teil"))?.to_vec();
    let laenge = ganz
        .len()
        .checked_sub(vorher.len())
        .ok_or_else(|| testfehler("Länge"))?;
    let plan = depot_journal::vermerk_fuer(&vorher, u64::try_from(laenge).map_err(testfehler)?)
        .ok_or_else(|| testfehler("Plan"))?;
    fs::write(&pfad, &vorher)?;
    fs::write(pfad.with_extension("vermerk"), plan)?;
    for _ in 0..2 {
        assert!(matches!(
            Journal::oeffnen(&pfad),
            Err(depot_journal::JournalFehler::Halt(_))
        ));
        assert!(echtversand::wiederanlauf(&b, |_, _| Ok(sechs.clone())).is_err());
        assert_eq!(fs::read(&pfad)?, vorher);
    }
    fs::write(&pfad, ganz)?;
    let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
    assert_eq!(
        j.stand()
            .auftrag(1)
            .map(depot_journal::AuftragsLage::gefuellt),
        Some(10)
    );
    Ok(())
}

/// Ein Abruf: Ausführungen (ID, Stück, Gebühr), Bargeld laut Auszug, Bestand,
/// storniert ja/nein. Jeder Abruf ist ein eigener Wiederanlauf (Neustart).
type Abruf<'a> = (&'a [(&'a str, u64, Option<i64>)], i64, u64, bool);

fn abrufe(
    vorgebucht: bool,
    vor_dem_lauf: impl Fn(&Path) -> io::Result<()>,
    folge: &[Abruf<'_>],
) -> io::Result<(Vec<bool>, Vec<bool>, u64, Cent)> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut order) = if vorgebucht {
        vier_stueck(&b)?
    } else {
        vor_buchung(&b)?
    };
    vor_dem_lauf(&b.daten().join("journal.txt"))?;
    let halt = || bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler);
    let (mut ok, mut halte) = (Vec::new(), Vec::new());
    for &(fuellungen, bargeld, stueck, storniert) in folge {
        order.ausfuehrungen = fuellungen
            .iter()
            .map(|&(id, stueck, g)| Ausfuehrungsnachweis {
                id: id.into(),
                platz: "IBIS".into(),
                zeit,
                stueck,
                kurs: LIMIT,
                gebuehr: g.map(Cent),
            })
            .collect();
        order.auszug.bargeld = Cent(bargeld);
        order.auszug.bestand = BTreeMap::from([(isin.clone(), stueck)]);
        order.zustand = if storniert {
            KontoStatus::Storniert
        } else {
            KontoStatus::Offen
        };
        order.auszug.offene = if storniert {
            std::collections::BTreeSet::new()
        } else {
            [1].into()
        };
        ok.push(echtversand::wiederanlauf(&b, |_, _| Ok(order.clone())).is_ok());
        halte.push(halt()?);
    }
    let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
    let gefuellt = j
        .stand()
        .auftrag(1)
        .ok_or_else(|| testfehler("Auftrag"))?
        .gefuellt();
    let bar = j
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .ok_or_else(|| testfehler("Topf"))?
        .bargeld();
    Ok((ok, halte, gefuellt, bar))
}

const ABC: (&str, u64, Option<i64>) = ("ABC", 4, Some(50));

/// #2247 (Kostenmaus): Ein vollständiger erster Abruf, den der Kontovergleich
/// verwirft, bleibt belegt. Späteres Fehlen oder Ändern sperrt.
#[test]
fn verworfener_kontovergleich_verliert_keine_fuellung() -> io::Result<()> {
    for vorgebucht in [false, true] {
        for saldo in [42_181, 42_183] {
            for storniert in [false, true] {
                for fuellungen in [[ABC, ("DEF", 2, Some(168))], [("DEF", 2, Some(168)), ABC]] {
                    pruefe_abweichenden_saldo(vorgebucht, (&fuellungen, saldo, 6, storniert))?;
                }
            }
        }
    }
    Ok(())
}

fn pruefe_abweichenden_saldo(vorgebucht: bool, erst: Abruf<'_>) -> io::Result<()> {
    for (name, zweit, sperrt) in [
        ("nur ABC", (&[ABC][..], 61_550, 4, true), true),
        (
            "DEF 167",
            (&[ABC, ("DEF", 2, Some(167))][..], 42_183, 6, true),
            true,
        ),
        (
            "ABC 51",
            (
                &[("ABC", 4, Some(51)), ("DEF", 2, Some(167))][..],
                42_182,
                6,
                true,
            ),
            true,
        ),
        (
            "unverändert",
            (&[ABC, ("DEF", 2, Some(168))][..], 42_182, 6, true),
            false,
        ),
    ] {
        let (ok, halte, gefuellt, bar) = abrufe(vorgebucht, |_| Ok(()), &[erst, zweit])?;
        let fall = format!("{name}, vorgebucht {vorgebucht}, Erstabruf {erst:?}");
        assert_eq!(ok.first(), Some(&false), "{fall}");
        if sperrt {
            assert_eq!(halte.last(), Some(&true), "{fall}");
            // Kein Abschluss aus dem zweiten Abruf.
            assert_eq!(ok.get(1), Some(&false), "{fall}");
            assert_eq!(halte.first(), Some(&false), "{fall}");
            let erwartet = if vorgebucht {
                (4, Cent(61_550))
            } else {
                (0, Cent(100_000))
            };
            assert_eq!((gefuellt, bar), erwartet, "{fall}");
        } else {
            assert_eq!(
                (ok, halte, gefuellt, bar),
                (vec![false, true], vec![false, false], 6, Cent(42_182)),
                "{fall}"
            );
        }
    }
    Ok(())
}

/// Echtgeldprüfmaus (#2251): Abbruch vor dem Umbenennen des Plans bei offener
/// Echtorder sperrt, auch beim zweiten Neustart. Ohne offene Echtorder oder mit
/// reinem Abschlussvermerk sperrt die Zwischendatei nicht.
#[test]
fn unterbrochener_plan_bei_offener_echtorder_sperrt() -> io::Result<()> {
    for vorgebucht in [false, true] {
        pruefe_planabbruch(vorgebucht)?;
    }
    let spaet: Abruf<'_> = (&[ABC, ("DEF", 2, Some(168))], 42_182, 6, true);
    // Kontrolle: Abschlussvermerk (geplant 0) als Zwischendatei stört nicht.
    let abschluss = |pfad: &Path| -> io::Result<()> {
        let inhalt = fs::read(pfad)?;
        let v = depot_journal::vermerk_fuer(&inhalt, 0).ok_or_else(|| testfehler("Vermerk"))?;
        fs::write(pfad.with_extension("vermerk.tmp"), v)
    };
    let (ok, halte, gefuellt, bar) = abrufe(false, abschluss, &[spaet])?;
    assert_eq!(
        (ok, halte, gefuellt, bar),
        (vec![true], vec![false], 6, Cent(42_182))
    );
    // Kontrolle: ohne offene Echtorder sperrt ein liegen gebliebener Plan nicht.
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (_, _, mut order) = vier_stueck(&b)?;
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    echtversand::wiederanlauf(&b, |_, _| Ok(order.clone())).map_err(testfehler)?;
    let pfad = b.daten().join("journal.txt");
    let plan =
        depot_journal::vermerk_fuer(&fs::read(&pfad)?, 198).ok_or_else(|| testfehler("Plan"))?;
    fs::write(pfad.with_extension("vermerk.tmp"), plan)?;
    Journal::oeffnen(&pfad).map_err(testfehler)?;
    Ok(())
}

#[test]
fn leerer_kaufabruf_verhindert_keine_spaetere_fuellung() -> io::Result<()> {
    let offen: Abruf<'_> = (&[], 100_000, 0, false);
    let danach: Abruf<'_> = (&[ABC, ("DEF", 2, Some(168))], 42_182, 6, true);
    let (ok, halte, gefuellt, bar) = abrufe(false, |_| Ok(()), &[offen, danach])?;
    assert_eq!(
        (ok, halte, gefuellt, bar),
        (vec![true, true], vec![false, false], 6, Cent(42_182))
    );
    Ok(())
}

// Synthetische Platte unmittelbar vor und nach dem ersten Planersatz.
// Der Wiederanlauf darf keinen der drei Belege verändern.
fn pruefe_planabbruch(vorgebucht: bool) -> io::Result<()> {
    use depot_journal::JournalFehler::Halt;
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (zeit, isin, mut spaet) = if vorgebucht {
        vier_stueck(&b)?
    } else {
        vor_buchung(&b)?
    };
    if !vorgebucht {
        gegenfuellung(&mut spaet, &isin, zeit);
        gebuehren(&mut spaet, Some(50), Some(168))?;
    }
    spaet.zustand = KontoStatus::Storniert;
    spaet.auszug.offene.clear();
    let pfad = b.daten().join("journal.txt");
    let vermerk = pfad.with_extension("vermerk");
    let tmp = pfad.with_extension("vermerk.tmp");
    let bytes = fs::read(&pfad)?;
    let vorher = fs::read(&vermerk)?;
    let plan = depot_journal::vermerk_fuer(&bytes, 198).ok_or_else(|| testfehler("Plan"))?;
    let mut cache = depot_journal::Lesecache::default();
    cache.lesen(&pfad, u64::MAX).map_err(testfehler)?;
    for rest in ["", "vermerk-v1;", &plan] {
        fs::write(&tmp, rest)?;
        fs::File::options().write(true).open(&tmp)?.sync_all()?;
        for _ in 0..2 {
            assert!(matches!(cache.lesen(&pfad, u64::MAX), Err(Halt(_))));
            assert!(matches!(
                Journal::pruefe_lesend(&pfad, |_| ()),
                Err(Halt(_))
            ));
            assert!(matches!(Journal::oeffnen(&pfad), Err(Halt(_))));
            assert!(echtversand::wiederanlauf(&b, |_, _| Ok(spaet.clone())).is_err());
            assert_eq!(fs::read(&pfad)?, bytes);
            assert_eq!(fs::read(&vermerk)?, vorher);
            assert_eq!(fs::read_to_string(&tmp)?, rest);
        }
    }
    fs::rename(&tmp, &vermerk)?;
    for _ in 0..2 {
        assert!(matches!(Journal::oeffnen(&pfad), Err(Halt(_))));
        assert!(echtversand::wiederanlauf(&b, |_, _| Ok(spaet.clone())).is_err());
        assert_eq!(fs::read(&pfad)?, bytes);
        assert_eq!(fs::read_to_string(&vermerk)?, plan);
    }
    Ok(())
}

/// Ausfallmaus #2267: Die Spur steht vor dem Halt. Ein Abbruch zwischen Spur und
/// Halt (nachgestellt durch Entfernen des noch nicht geschriebenen Halts) lässt
/// einen älteren Stornobeleg nur für ABC nicht abschließen.
#[test]
fn spur_vor_halt_bei_gebuehrenueberschreitung() -> io::Result<()> {
    for fuellungen in [[ABC, ("DEF", 2, Some(169))], [("DEF", 2, Some(169)), ABC]] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, isin, mut order) = vier_stueck(&b)?;
        let mit = |f: &[(&str, u64, Option<i64>)]| -> Vec<Ausfuehrungsnachweis> {
            f.iter()
                .map(|&(id, stueck, g)| Ausfuehrungsnachweis {
                    id: id.into(),
                    platz: "IBIS".into(),
                    zeit,
                    stueck,
                    kurs: LIMIT,
                    gebuehr: g.map(Cent),
                })
                .collect()
        };
        order.ausfuehrungen = mit(&fuellungen);
        order.auszug.bargeld = Cent(42_181);
        order.auszug.bestand.insert(isin.clone(), 6);
        order.zustand = KontoStatus::Storniert;
        order.auszug.offene.clear();
        let pfad = b.daten().join("journal.txt");
        let vorher = fs::read(&pfad)?;
        {
            let mut journal = Journal::oeffnen(&pfad).map_err(testfehler)?;
            let absicht = journal
                .echtversand_absicht(1)
                .ok_or_else(|| testfehler("Absicht"))?;
            for ende in [false, true] {
                assert!(
                    journal
                        .schutzfuellungen(KONTO, &absicht, 4711, &order.ausfuehrungen, ende, None)
                        .map_err(testfehler)?
                );
                assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
                assert_eq!(
                    journal
                        .stand()
                        .auftrag(1)
                        .map(depot_journal::AuftragsLage::gefuellt),
                    Some(4)
                );
            }
        }
        assert!(echtversand::wiederanlauf(&b, |_, _| Ok(order.clone())).is_ok());
        assert!(fs::read_to_string(&pfad)?.contains("echt-kostenhalt-v1;"));
        // Nachgestellter Abbruch nach der Spur, vor dem Halt: Journal bis
        // einschließlich Spur, kein Halt, keine Buchung.
        let ganz = fs::read(&pfad)?;
        let spur = ganz
            .windows(22)
            .rposition(|w| w == b"echt-fuellungen-v3;1;4")
            .ok_or_else(|| testfehler("Spur"))?;
        let ende = ganz
            .get(spur..)
            .unwrap_or_default()
            .iter()
            .position(|&c| c == b'\n')
            .and_then(|i| spur.checked_add(i)?.checked_add(1))
            .ok_or_else(|| testfehler("Zeilenende"))?;
        let teil = ganz.get(..ende).ok_or_else(|| testfehler("Teil"))?;
        assert!(teil.len() > vorher.len());
        fs::write(&pfad, teil)?;
        let v = depot_journal::vermerk_fuer(teil, 0).ok_or_else(|| testfehler("Vermerk"))?;
        fs::write(pfad.with_extension("vermerk"), v)?;
        fs::remove_file(b.daten().join("bereich.halt"))?;
        assert!(!bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
        let mut alt = order.clone();
        alt.ausfuehrungen = mit(&[ABC]);
        alt.auszug.bargeld = Cent(61_550);
        alt.auszug.bestand.insert(isin, 4);
        for _ in 0..2 {
            assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt.clone())).is_err());
            assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
        }
        let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
        let lage = j.stand().auftrag(1).ok_or_else(|| testfehler("Lage"))?;
        assert_eq!((lage.gefuellt(), lage.offen_stueck()), (4, 6));
    }
    Ok(())
}

fn schutzpaar(b: &Bereich<Echt>, n: Option<u64>) -> io::Result<()> {
    let mut j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
    let a = j
        .echtversand_absicht(1)
        .ok_or_else(|| testfehler("Absicht"))?;
    let ist = j
        .schutzbestand(b, &a, 4711, || n.map(|s| (s, ())))
        .map_err(testfehler)?;
    assert_eq!(ist.is_some(), n.is_some());
    Ok(())
}

#[test]
fn schutzpaar_haelt_alten_storno_auch_nach_neustart_auf() -> io::Result<()> {
    for vorab in [false, true] {
        for status in [
            KontoStatus::Storniert,
            KontoStatus::Verfallen,
            KontoStatus::Abgelehnt,
        ] {
            let daten = Testdaten::neu()?;
            let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
            let (zeit, isin, mut alt) = if vorab {
                vier_stueck(&b)?
            } else {
                vor_buchung(&b)?
            };
            for n in [Some(6), Some(6), None] {
                schutzpaar(&b, n)?;
            }
            alt.zustand = status;
            alt.auszug.offene.clear();
            for _ in 0..3 {
                assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt.clone())).is_err());
                let j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
                let a = j.stand().auftrag(1).ok_or_else(|| testfehler("Order"))?;
                assert!(a.zustand.beim_broker());
                assert_eq!(a.gefuellt(), if vorab { 4 } else { 0 });
                let bar = j
                    .stand()
                    .toepfe()
                    .get(&TopfId::A)
                    .ok_or_else(|| testfehler("Topf"))?
                    .bargeld();
                assert_eq!(bar, if vorab { Cent(61550) } else { Cent(100_000) });
                assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
            }
            alt.zustand = KontoStatus::Storniert;
            gegenfuellung(&mut alt, &isin, zeit);
            gebuehren(&mut alt, Some(50), Some(168))?;
            alt.auszug.bargeld = Cent(42182);
            if vorab {
                alt.ausfuehrungen.reverse();
            }
            echtversand::wiederanlauf(&b, |_, _| Ok(alt)).map_err(testfehler)?;
            pruefe_gegenfuellung(&b.daten().join("journal.txt"), &isin, 0, Cent(42182))?;
            assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
        }
    }
    Ok(())
}

#[test]
fn schutzgrenze_sinkt_nicht_und_unterbrechung_sperrt() -> io::Result<()> {
    for fall in ["abbruch", "rueckgang", "zu viel", "passend"] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (zeit, _, mut alt) = vier_stueck(&b)?;
        schutzpaar(&b, Some(4))?;
        match fall {
            "abbruch" => {
                let mut j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
                let a = j
                    .echtversand_absicht(1)
                    .ok_or_else(|| testfehler("Absicht"))?;
                j.beobachte(
                    zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?,
                    &format!("echt-bestand-v1;{};4711;Start", a.referenz()),
                )
                .map_err(testfehler)?;
                assert!(j.schutzabriss(&a, 4711).map_err(testfehler)?);
                assert!(j.schutzabriss(&a, 4712).is_err());
                drop(j);
                assert!(schutzpaar(&b, Some(4)).is_err());
            }
            "rueckgang" => {
                for n in [6, 6, 8] {
                    schutzpaar(&b, Some(n))?;
                }
                assert!(schutzpaar(&b, Some(6)).is_err());
            }
            "zu viel" => assert!(schutzpaar(&b, Some(11)).is_err()),
            _ => {}
        }
        alt.zustand = KontoStatus::Storniert;
        alt.auszug.offene.clear();
        let ergebnis = echtversand::wiederanlauf(&b, |_, _| Ok(alt));
        assert_eq!(ergebnis.is_ok(), fall == "passend", "{fall}: {ergebnis:?}");
    }
    Ok(())
}

#[test]
fn schutzjournal_waechst_nur_bei_wechseln() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (_, _, mut alt) = vier_stueck(&b)?;
    let pfad = b.daten().join("journal.txt");
    let mut vorher = std::fs::read(&pfad)?;
    for stand in [Some(4), Some(6), None, Some(6), Some(8)] {
        schutzpaar(&b, stand)?;
        let nachher = std::fs::read(&pfad)?;
        assert!(nachher.len() > vorher.len() && nachher.starts_with(&vorher));
        for _ in 0..3 {
            schutzpaar(&b, stand)?;
            assert!(
                std::fs::read(&pfad)? == nachher,
                "Doppelte Zeilen bei {stand:?}"
            );
        }
        vorher = nachher;
    }
    assert!(schutzpaar(&b, Some(6)).is_err());
    let rueckgang = std::fs::read(&pfad)?;
    assert!(rueckgang.len() > vorher.len());
    assert!(schutzpaar(&b, Some(6)).is_err());
    assert_eq!(std::fs::read(&pfad)?, rueckgang);
    alt.auszug.offene.clear();
    alt.zustand = KontoStatus::Storniert;
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
    Ok(())
}

#[test]
fn schutzabriss_im_prozess_bleibt_erkennbar() -> io::Result<()> {
    const KIND: &str = "DEPOT_TEST_SCHUTZABRISS";
    if std::env::var_os(KIND).is_some() {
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
        let mut j = Journal::oeffnen(&b.daten().join("journal.txt")).map_err(testfehler)?;
        let a = j
            .echtversand_absicht(1)
            .ok_or_else(|| testfehler("Absicht"))?;
        j.schutzbestand::<()>(&b, &a, 4711, || std::process::exit(42))
            .map_err(testfehler)?;
        return Err(testfehler("Abbruch fehlt"));
    }
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (_, _, mut alt) = vier_stueck(&b)?;
    schutzpaar(&b, Some(4))?;
    let pfad = b.daten().join("journal.txt");
    let vorher = fs::read(&pfad)?;
    let aus = std::process::Command::new(std::env::current_exe()?)
        .args([
            "--exact",
            "echt::auftragslauf::generalprobe::schutzabriss_im_prozess_bleibt_erkennbar",
        ])
        .env(KIND, "1")
        .current_dir(&daten.0)
        .output()?;
    assert_eq!(aus.status.code(), Some(42), "{aus:?}");
    assert_eq!(fs::read(&pfad)?, vorher);
    let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
    let a = j
        .echtversand_absicht(1)
        .ok_or_else(|| testfehler("Absicht"))?;
    assert!(j.schutzabriss(&a, 4711).map_err(testfehler)?);
    assert!(j.schutzabriss(&a, 4712).is_err());
    drop(j);
    assert!(schutzpaar(&b, Some(4)).is_err());
    alt.zustand = KontoStatus::Storniert;
    alt.auszug.offene.clear();
    assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
    Ok(())
}

#[test]
fn schutzbestand_sechs_vier_vier_storniert_trotz_halt() -> io::Result<()> {
    for nothalt in [false, true] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (_, _, mut alt) = vier_stueck(&b)?;
        let pfad = b.daten().join("journal.txt");
        let mut versuche = 0;
        for n in [6, 4, 4] {
            if n == 4 && nothalt && versuche == 0 {
                bereichshalt::nothalt(&daten.0).map_err(testfehler)?;
            }
            let mut j = Journal::oeffnen(&pfad).map_err(testfehler)?;
            let a = j
                .echtversand_absicht(1)
                .ok_or_else(|| testfehler("Absicht"))?;
            let ergebnis = depot_auftrag::echtbroker::bestandspruefung(
                &mut j,
                &b,
                &a,
                4711,
                || Ok((n, n)),
                |_| {
                    assert!(matches!(
                        bereichshalt::ist_bereichshalt(&daten.0, b.daten()),
                        Ok(true)
                    ));
                    versuche += 1;
                    if versuche == 1 {
                        Err(Brokerausfall::KeineAntwort)
                    } else {
                        Ok(())
                    }
                },
            );
            if n == 6 {
                assert_eq!(ergebnis, Ok(Some(6)));
                assert_eq!(versuche, 0);
            } else if versuche == 1 {
                assert_eq!(ergebnis, Err(Brokerausfall::KeineAntwort));
            } else {
                assert_eq!(ergebnis, Err(Brokerausfall::Unvollstaendig));
            }
        }
        assert_eq!(versuche, 2);
        alt.zustand = KontoStatus::Storniert;
        alt.auszug.offene.clear();
        assert!(echtversand::wiederanlauf(&b, |_, _| Ok(alt)).is_err());
        assert_eq!(offene_absichten(&b).map_err(testfehler)?.len(), 1);
        assert!(bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?);
        assert_eq!(
            bereichshalt::nothalt_aktiv(&daten.0).map_err(testfehler)?,
            nothalt
        );
    }
    Ok(())
}

#[test]
fn schutzsaldo_konflikt_sperrt_ohne_storno_auch_nach_neustart() -> io::Result<()> {
    for fehler in [Brokerausfall::KeineAntwort, Brokerausfall::Unvollstaendig] {
        let daten = Testdaten::neu()?;
        let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        vier_stueck(&b)?;
        let pfad = b.daten().join("journal.txt");
        let mut j = Journal::oeffnen(&pfad).map_err(testfehler)?;
        let a = j
            .echtversand_absicht(1)
            .ok_or_else(|| testfehler("Absicht"))?;
        assert_eq!(j.stand().echt_broker_id(1), Some(4711));
        let mut storno = false;
        let befund = depot_auftrag::echtbroker::bestandspruefung::<()>(
            &mut j,
            &b,
            &a,
            4711,
            || Err(fehler),
            |_| {
                storno = true;
                Ok(())
            },
        );
        let konflikt = fehler == Brokerausfall::Unvollstaendig;
        assert_eq!(befund, if konflikt { Err(fehler) } else { Ok(None) });
        assert!(!storno);
        drop(j);
        assert_eq!(
            bereichshalt::ist_bereichshalt(&daten.0, b.daten()).map_err(testfehler)?,
            konflikt
        );
        let offen = offene_absichten(&b).map_err(testfehler)?;
        assert_eq!(offen.len(), 1);
        let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
        assert_eq!(j.echtversand_absicht(1), Some(a));
        assert_eq!(
            j.stand().auftrag(1).map(|o| (o.gefuellt(), o.zustand)),
            Some((4, AuftragsZustand::Teilgefuellt))
        );
        assert_eq!(
            j.stand()
                .beobachtungen()
                .iter()
                .any(|(_, t)| t.ends_with(";4711;Ausfall")),
            !konflikt
        );
    }
    Ok(())
}

#[test]
fn teilausfuehrung_vor_abriss() -> io::Result<()> {
    for fall in 0..10 {
        let daten = Testdaten::neu()?;
        let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (_, _, order) = if fall >= 6 {
            vier_stueck(&bereich)?
        } else {
            vor_buchung(&bereich)?
        };
        let mut journal =
            Journal::oeffnen(&bereich.daten().join("journal.txt")).map_err(testfehler)?;
        let absicht = journal
            .echtversand_absicht(1)
            .ok_or_else(|| testfehler("Absicht"))?;
        let mut fuellung = order
            .ausfuehrungen
            .first()
            .ok_or_else(|| testfehler("Füllung"))?
            .clone();
        let mut teil = Vec::new();
        match fall {
            0 => fuellung.stueck = 11,
            1 => {
                fuellung.stueck = 6;
                teil.push(fuellung.clone());
                fuellung.id = "DEF".into();
                fuellung.stueck = 5;
            }
            2 => {
                fuellung.zeit =
                    Zeitpunkt::lies("2026-11-02T09:59:59Z").ok_or_else(|| testfehler("Zeit"))?;
            }
            3 => {
                fuellung.zeit =
                    Zeitpunkt::lies("2026-11-03T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
            }
            4 => fuellung.kurs = Cent(9601),
            5 => fuellung.gebuehr = Some(Cent(9999)),
            6 => {
                fuellung.stueck = 3;
                fuellung.gebuehr = None;
            }
            7 => fuellung.gebuehr = Some(Cent(51)),
            8 => fuellung.gebuehr = None,
            _ => {}
        }
        teil.push(fuellung);
        let befund = journal
            .schutzfuellungen(KONTO, &absicht, 4711, &teil, false, None)
            .map_or(Err::<(), _>(Brokerausfall::Unvollstaendig), |halt| {
                if halt {
                    Err(Brokerausfall::Unvollstaendig)
                } else {
                    Err(Brokerausfall::KeineAntwort)
                }
            });
        assert_eq!(
            befund,
            Err(if fall < 8 {
                Brokerausfall::Unvollstaendig
            } else {
                Brokerausfall::KeineAntwort
            }),
            "Fall {fall}"
        );
        if fall == 5 {
            assert!(
                journal
                    .stand()
                    .beobachtungen()
                    .iter()
                    .any(|(_, t)| t.contains(";ABC;") && t.ends_with(";9999"))
            );
        }
    }
    Ok(())
}

#[test]
fn gebuchte_fuellung_ohne_provision_bleibt_gebunden() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let (_, _, order) = vier_stueck(&bereich)?;
    let journal = Journal::oeffnen(&bereich.daten().join("journal.txt")).map_err(testfehler)?;
    let mut fuellung = order
        .ausfuehrungen
        .first()
        .ok_or_else(|| testfehler("Füllung"))?
        .clone();
    fuellung.gebuehr = None;
    let passt = |fuellung: &Ausfuehrungsnachweis| {
        journal
            .stand()
            .echtteil_passt(KONTO, &order.referenz, 4711, 123, Richtung::Kauf, fuellung)
    };
    assert!(passt(&fuellung));
    fuellung.stueck = 3;
    assert!(!passt(&fuellung));
    Ok(())
}

#[test]
fn provision_vor_ausfuehrung_und_abriss() -> io::Result<()> {
    for gebucht in [false, true] {
        let daten = Testdaten::neu()?;
        let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let (_, _, order) = if gebucht {
            vier_stueck(&bereich)?
        } else {
            vor_buchung(&bereich)?
        };
        let pfad = bereich.daten().join("journal.txt");
        let mut journal = Journal::oeffnen(&pfad).map_err(testfehler)?;
        let absicht = journal
            .echtversand_absicht(1)
            .ok_or_else(|| testfehler("Absicht"))?;
        if !gebucht {
            journal
                .schutzfuellungen(KONTO, &absicht, 4711, &order.ausfuehrungen, false, None)
                .map_err(testfehler)?;
        }
        drop(journal);
        let mut journal = Journal::oeffnen(&pfad).map_err(testfehler)?;
        assert_eq!(journal.stand().schutzkennung(&absicht), Ok(Some(4711)));
        for (id, wert, konflikt) in [("ABC", 50, false), ("DEF", 51, false), ("ABC", 51, true)] {
            let befund =
                journal.schutzfuellungen(KONTO, &absicht, 4711, &[], false, Some((id, Cent(wert))));
            assert_eq!(befund.is_err(), konflikt);
        }
    }
    Ok(())
}
#[test]
fn bestand_bindet_broker_vor_erster_buchung() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    vor_buchung(&bereich)?;
    let pfad = bereich.daten().join("journal.txt");
    let mut journal = Journal::oeffnen(&pfad).map_err(testfehler)?;
    let absicht = journal
        .echtversand_absicht(1)
        .ok_or_else(|| testfehler("Absicht"))?;
    assert_eq!(journal.stand().schutzkennung(&absicht), Ok(None));
    journal
        .schutzbestand(&bereich, &absicht, 4711, || Some((0, ())))
        .map_err(testfehler)?;
    drop(journal);
    let journal = Journal::oeffnen(&pfad).map_err(testfehler)?;
    assert_eq!(journal.stand().schutzkennung(&absicht), Ok(Some(4711)));
    Ok(())
}
