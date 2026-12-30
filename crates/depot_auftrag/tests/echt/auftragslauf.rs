//! Echte Auftragsstelle auf einem zufälligen Loopback-Port. Nur Testdaten.
use super::*;
mod generalprobe;
use depot_auftrag::echtversand::{Ausgang, auftragslauf};
use depot_journal::{
    KontoStatus,
    ibkr_auftrag::{Ausfuehrungsnachweis, Brokerorder},
};
use depot_regelwerk::Richtung;
use ibapi::orders::Action;

fn testfehler(e: impl std::fmt::Debug) -> io::Error {
    io::Error::other(format!("{e:?}"))
}

fn verbindung(
    broker: &mut Testbroker,
    menge: u64,
) -> io::Result<thread::JoinHandle<io::Result<Vec<u8>>>> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let netz = thread::spawn(move || {
        let mut strom = handschlag(&listener, KONTO)?;
        melde_cash(&mut strom)?;
        let order = lese(&mut strom)?;
        assert!(order.starts_with(&nachricht_kopf()));
        let mut status = b"\x08\x2a\x12\x09Submitted\x1a\x010\x22".to_vec();
        let zahl = menge.to_string();
        status.push(u8::try_from(zahl.len()).map_err(testfehler)?);
        status.extend_from_slice(zahl.as_bytes());
        status.extend_from_slice(b"\x30\xe7\x24\x48\xe5\x02");
        rahmen(
            &mut strom,
            &nachricht(IncomingMessages::OrderStatus as i32, &status),
        )?;
        super::super::keine_weitere_nachricht(&mut strom)?;
        Ok(order)
    });
    let client = testclient(adresse)?;
    assert_eq!(client.managed_accounts().map_err(testfehler)?, [KONTO]);
    broker.client = Some(client);
    Ok(netz)
}

fn ausfuehrung(
    broker: &Testbroker,
    a: &depot_journal::echtversand::Versandabsicht,
    b: &depot_journal::AuftragsBeleg,
) -> Result<Brokerorder, Brokerausfall> {
    let fehler = Brokerausfall::Unvollstaendig;
    let order = broker
        .gesendet
        .as_ref()
        .ok_or(Brokerausfall::KeineAntwort)?;
    let kauf = order.action == Action::Buy;
    assert_eq!(
        order.action,
        if b.richtung == Richtung::Kauf {
            Action::Buy
        } else {
            Action::Sell
        }
    );
    assert_eq!(order.order_ref, a.referenz());
    assert_eq!(order.account, KONTO);
    assert_eq!(order.order_type, "LMT");
    assert_eq!(order.total_quantity.to_string(), b.stueck.to_string());
    assert_eq!(order.tif, ibapi::orders::TimeInForce::Day);
    assert!(order.transmit && !order.outside_rth);
    let gebuehr = Cent(50);
    let volumen = b
        .limit
        .mal_stueck(b.stueck)
        .ok_or(Brokerausfall::Unvollstaendig)?;
    let mut auszug = broker.stand.clone();
    let vorher = auszug.bestand.get(&b.isin).copied().unwrap_or_default();
    let danach = if kauf {
        vorher.checked_add(b.stueck)
    } else {
        vorher.checked_sub(b.stueck)
    }
    .ok_or(Brokerausfall::Unvollstaendig)?;
    if danach == 0 {
        auszug.bestand.remove(&b.isin);
    } else {
        auszug.bestand.insert(b.isin.clone(), danach);
    }
    auszug.bargeld = if kauf {
        auszug.bargeld.checked_sub(volumen)
    } else {
        auszug.bargeld.checked_add(volumen)
    }
    .and_then(|v| v.checked_sub(gebuehr))
    .ok_or(fehler)?;
    Ok(Brokerorder {
        konto: order.account.clone(),
        kontrakt: 123,
        referenz: order.order_ref.clone(),
        broker_id: 4711,
        angelegt: Some(broker.zeit),
        richtung: b.richtung,
        stueck: b.stueck,
        limit: b.limit,
        orderart: order.order_type.clone(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Gefuellt,
        korrektur: false,
        ausfuehrungen: vec![Ausfuehrungsnachweis {
            id: "test.1.01".into(),
            platz: "IBIS".into(),
            zeit: broker.zeit,
            stueck: b.stueck,
            kurs: b.limit,
            gebuehr: Some(gebuehr),
        }],
        auszug,
    })
}

fn testauftrag(
    kauf: bool,
    pfad: &std::path::Path,
    zeit: Zeitpunkt,
    isin: &Isin,
) -> io::Result<(Topf, depot_regelwerk::GenehmigterAuftrag)> {
    let mut topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(testfehler)?;
    Journal::einrichten(pfad).map_err(testfehler)?;
    let mut j = Journal::oeffnen(pfad).map_err(testfehler)?;
    j.setze_topf(&topf).map_err(testfehler)?;
    let auftrag = if kauf {
        let kurs = Kurs::neu(
            Cent(8000),
            "EUR",
            zeit.frankfurt_tag().ok_or_else(|| testfehler("Tag"))?,
            zeit,
            Herkunft::Simulation,
        )
        .map_err(testfehler)?;
        kauf_mit_kursen(
            isin,
            &topf,
            &Kurse::neu(zeit, vec![(isin.clone(), kurs)]).map_err(testfehler)?,
        )?
    } else {
        topf.setze_bestand(isin.clone(), 3);
        j.setze_topf(&topf).map_err(testfehler)?;
        verkauf(isin, zeit, &topf, 0)?
    };
    drop(j);
    Ok((topf, auftrag))
}

#[test]
fn erstfreigabe_erlaubt_keinen_echtverkauf() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| testfehler("Frist"))?;
    let isin = Isin::neu("IE00B4L5Y983").map_err(testfehler)?;
    let pfad = bereich.daten().join("journal.txt");
    let (topf, auftrag) = testauftrag(false, &pfad, zeit, &isin)?;
    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(testfehler)?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand: teststand(),
        auftrag: &auftrag,
        frist,
    };
    testfreigabe(&daten.0, &bereich, vor.stand, zeit)?;
    let mut broker = testbroker(zeit, isin, auftrag.auftrag().limit)?;
    broker.stand.bargeld = topf.bargeld();
    broker.stand.bestand = topf.positionen().clone();
    let vorher = fs::read(&pfad)?;
    assert!(matches!(
        auftragslauf(
            vor,
            &mut broker,
            || Some(zeit),
            |_, _, _| Err(Brokerausfall::KeineAntwort)
        ),
        Err(Fehler::Freigabe)
    ));
    assert_eq!(broker.aufrufe, 0);
    assert!(broker.gesendet.is_none());
    assert_eq!(vorher, fs::read(&pfad)?);
    Ok(())
}

fn broker_fuer_altprobe(
    zeit: Zeitpunkt,
    isin: &Isin,
    limit: Cent,
    verkaufspreis: Option<Preis>,
) -> io::Result<Testbroker> {
    let mut broker = testbroker(zeit, isin.clone(), limit)?;
    if let Some(preis) = verkaufspreis {
        broker.historische_verkaufsprobe = true;
        broker.preis = preis;
    }
    Ok(broker)
}

fn lauf(verkauf: Option<(Preis, Cent, f64)>, spaete_gebuehr: bool) -> io::Result<()> {
    let kauf = verkauf.is_none();
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| testfehler("Frist"))?;
    let isin = Isin::neu("IE00B4L5Y983").map_err(testfehler)?;
    let pfad = bereich.daten().join("journal.txt");
    let (topf, auftrag) = testauftrag(kauf, &pfad, zeit, &isin)?;
    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(testfehler)?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand: teststand(),
        auftrag: &auftrag,
        frist,
    };
    let order = auftrag.auftrag();
    let mut broker = broker_fuer_altprobe(zeit, &isin, order.limit, verkauf.map(|v| v.0))?;
    broker.stand = Kontoauszug {
        bargeld: topf.bargeld(),
        bestand: topf.positionen().clone(),
        ..Kontoauszug::default()
    };
    let jetzt = || Some(zeit);
    let lesen = |b: &Testbroker,
                 a: &depot_journal::echtversand::Versandabsicht,
                 l: &depot_journal::AuftragsBeleg| ausfuehrung(b, a, l);
    assert!(
        matches!(
            auftragslauf(vor, &mut broker, jetzt, lesen),
            Err(Fehler::Freigabe)
        ),
        "{order:?}"
    );
    assert_eq!(broker.aufrufe, 0);
    testfreigabe(&daten.0, &bereich, vor.stand, zeit)?;
    if kauf {
        let aktie = Isin::neu("DE0007164600").map_err(testfehler)?;
        let fremd = super::fremdkauf(&aktie, zeit, &topf)?;
        let vorher = fs::read(&pfad)?;
        assert!(matches!(
            echtversand::versuche(
                Vorbereitung {
                    auftrag: &fremd,
                    ..vor
                },
                &mut broker,
                jetzt
            ),
            Err(Fehler::Vorpruefung)
        ));
        assert_eq!(vorher, fs::read(&pfad)?);
        assert_eq!(broker.aufrufe, 0);
    }
    let netz = verbindung(&mut broker, order.stueck)?;
    let status = auftragslauf(vor, &mut broker, jetzt, |b, a, l| {
        let mut antwort = lesen(b, a, l)?;
        if spaete_gebuehr {
            for teil in &mut antwort.ausfuehrungen {
                teil.gebuehr = None;
            }
        }
        Ok(antwort)
    });
    drop(broker.client.take());
    if spaete_gebuehr {
        assert!(
            matches!(
                status,
                Ok(Ausgang::AbgleichOffen {
                    grund: Fehler::Journal(_),
                    ..
                })
            ),
            "{status:?}"
        );
        let vorher = fs::read(&pfad)?;
        assert!(auftragslauf(vor, &mut broker, jetzt, lesen).is_err());
        assert_eq!(vorher, fs::read(&pfad)?);
        let ende = echtversand::wiederanlauf(&bereich, |a, b| ausfuehrung(&broker, a, b))
            .map_err(testfehler)?;
        assert_eq!(ende, Some(AuftragsZustand::Gefuellt));
    } else {
        assert!(
            matches!(status, Ok(Ausgang::Abgeglichen(AuftragsZustand::Gefuellt))),
            "{status:?}"
        );
    }
    pruefe_draht(netz, &broker, kauf)?;
    let erwartet = erwartete_order(order, &broker, verkauf);
    pruefe_buchung(&pfad, &topf, &erwartet, kauf)?;
    let bytes = fs::read(&pfad)?;
    assert!(auftragslauf(vor, &mut broker, jetzt, lesen).is_err());
    assert_eq!(broker.aufrufe, 1);
    assert_eq!(bytes, fs::read(&pfad)?);
    Ok(())
}

fn erwartete_order(
    order: &depot_regelwerk::Auftrag,
    broker: &Testbroker,
    verkauf: Option<(Preis, Cent, f64)>,
) -> depot_regelwerk::Auftrag {
    let mut erwartet = order.clone();
    if let Some((_, limit, drahtpreis)) = verkauf {
        assert_eq!(order.limit, Cent(9_700));
        erwartet.limit = limit;
        assert_eq!(
            broker.gesendet.as_ref().and_then(|o| o.limit_price),
            Some(drahtpreis)
        );
    }
    erwartet
}

fn pruefe_draht(
    netz: thread::JoinHandle<io::Result<Vec<u8>>>,
    broker: &Testbroker,
    kauf: bool,
) -> io::Result<()> {
    let draht = netz.join().map_err(|_| testfehler("Testbroker"))??;
    let referenz = &broker
        .gesendet
        .as_ref()
        .ok_or_else(|| testfehler("Order"))?
        .order_ref;
    for feld in [
        referenz.as_str(),
        KONTO,
        if kauf { "BUY" } else { "SELL" },
        "LMT",
    ] {
        assert!(
            draht.windows(feld.len()).any(|w| w == feld.as_bytes()),
            "{feld}"
        );
    }
    Ok(())
}
fn pruefe_buchung(
    pfad: &Path,
    topf: &Topf,
    order: &depot_regelwerk::Auftrag,
    kauf: bool,
) -> io::Result<()> {
    let j = Journal::oeffnen(pfad).map_err(testfehler)?;
    let verbucht = j
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .ok_or_else(|| testfehler("Topf"))?;
    assert_eq!(
        verbucht.stueck(&order.isin),
        if kauf { order.stueck } else { 0 }
    );
    let volumen = order
        .limit
        .mal_stueck(order.stueck)
        .ok_or_else(|| testfehler("Volumen"))?;
    let geld = if kauf {
        topf.bargeld().checked_sub(volumen)
    } else {
        topf.bargeld().checked_add(volumen)
    };
    assert_eq!(
        Some(verbucht.bargeld()),
        geld.and_then(|g| g.checked_sub(Cent(50)))
    );
    assert!(j.stand().offene_auftraege().next().is_none());

    Ok(())
}

#[test]
fn kauf_und_verkauf_bis_zum_journal() -> io::Result<()> {
    lauf(None, false)?;
    lauf(
        Some((Preis::aus_fein(93_005_000), Cent(9_208), 92.08)),
        false,
    )?;
    lauf(None, true)?;
    println!("Testbroker bestätigt beide Endstände");
    Ok(())
}

#[test]
fn befund_2_w4_centgrenze_bis_zum_testbroker() -> io::Result<()> {
    lauf(
        Some((Preis::aus_fein(92_100_000), Cent(9_118), 91.18)),
        false,
    )?;
    lauf(
        Some((Preis::aus_fein(92_110_000), Cent(9_119), 91.19)),
        false,
    )
}

#[test]
fn befund_2_w4_kein_echtversand_mit_abgelaufenem_tick() -> io::Result<()> {
    for ablauf_beim_versand in [false, true] {
        let daten = Testdaten::neu()?;
        let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(testfehler)?;
        let jetzt = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| testfehler("Zeit"))?;
        let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| testfehler("Frist"))?;
        let isin = Isin::neu("IE00B4L5Y983").map_err(testfehler)?;
        let pfad = bereich.daten().join("journal.txt");
        let (topf, auftrag) = testauftrag(false, &pfad, jetzt, &isin)?;
        bereich
            .belege_gatewaykontoart(jetzt, Some("CASH"))
            .map_err(testfehler)?;
        let vor = Vorbereitung {
            daten: &daten.0,
            stand: teststand(),
            auftrag: &auftrag,
            frist,
        };
        testfreigabe(&daten.0, &bereich, vor.stand, jetzt)?;
        let tick = Zeitpunkt::lies(if ablauf_beim_versand {
            "2026-11-02T09:40:00Z"
        } else {
            "2026-11-02T09:39:59Z"
        })
        .ok_or_else(|| testfehler("Kurszeit"))?;
        let mut broker = testbroker(tick, isin.clone(), auftrag.auftrag().limit)?;
        broker.historische_verkaufsprobe = true;
        broker.stand = Kontoauszug {
            bargeld: topf.bargeld(),
            bestand: topf.positionen().clone(),
            ..Kontoauszug::default()
        };
        broker.zweiter = Some(broker.stand.clone());
        let spaeter =
            Zeitpunkt::lies("2026-11-02T10:00:01Z").ok_or_else(|| testfehler("Versandzeit"))?;
        let mut uhr = [jetzt, jetzt, jetzt, jetzt, spaeter].into_iter();
        assert!(echtversand::versuche(vor, &mut broker, || uhr.next()).is_err());
        assert!(broker.gesendet.is_none());
        assert!(
            depot_journal::bereichshalt::ist_bereichshalt(&daten.0, bereich.daten())
                .map_err(testfehler)?
        );
        assert!(!daten.0.join("bereich.halt").exists());
        let j = Journal::oeffnen(&pfad).map_err(testfehler)?;
        assert!(j.stand().offene_auftraege().next().is_none());
        assert_eq!(
            j.stand()
                .begruendungen()
                .iter()
                .filter(|(_, wer, s)| wer == "Schutzkurs" && s.contains("Schutz ungewiss"))
                .count(),
            1
        );
        assert_eq!(
            j.stand()
                .auftrag(auftrag.auftrag().kennung.nr())
                .map(|a| a.zustand),
            ablauf_beim_versand.then_some(AuftragsZustand::Verworfen)
        );
        drop(j);
        let bytes = fs::read(&pfad)?;
        assert!(echtversand::versuche(vor, &mut broker, || Some(spaeter)).is_err());
        assert_eq!(bytes, fs::read(&pfad)?);
        assert!(broker.gesendet.is_none());
    }
    Ok(())
}
