use super::{FRIST, Testdaten, handschlag, lese, nachricht, rahmen, testclient, verwaltete};
use depot_auftrag::echtversand::{
    self, Brokerstand, Echtbroker, Fehler, Sendeantwort, Vorbereitung,
};
use depot_journal::bereich::{Bereich, Echt};
use depot_journal::freigaben::erstfreigabe::{self, Nachweis, Stand};
use depot_journal::ibkr_auftrag::Brokerausfall;
use depot_journal::{AuftragsZustand, Journal, Kontoauszug};
use depot_kern::{
    BeraterId, Cent, Grenzen, Herkunft, Instrument, InstrumentArt, Isin, Kurs, Kurse, Preis, Topf,
    TopfId, Universum, Vorschlag, Zeitpunkt,
};
use depot_regelwerk::{
    Eingabe, GenehmigterAuftrag, Kennungsvergabe, entscheide, notbremse_auftraege,
};
use ibapi::contracts::Contract;
use ibapi::orders::Order;
use ibapi::{Client, IncomingMessages, OutgoingMessages};
use ring::{
    digest,
    rand::SystemRandom,
    signature::{self, KeyPair as _},
};
use std::{
    collections::BTreeMap,
    fs, io,
    net::{Ipv4Addr, TcpListener, TcpStream},
    path::Path,
    thread,
};

mod ablehnung;
mod auftragslauf;

const KONTO: &str = "U61723";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::new();
    for wert in bytes {
        let _ = write!(text, "{wert:02x}");
    }
    text
}

fn base64url(bytes: &[u8]) -> String {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    let mut bits = 0_u32;
    let mut laenge = 0_u32;
    for &byte in bytes {
        bits = (bits << 8) | u32::from(byte);
        laenge = laenge.saturating_add(8);
        while laenge >= 6 {
            laenge = laenge.saturating_sub(6);
            let index = usize::try_from((bits >> laenge) & 63).unwrap_or_default();
            text.push(char::from(alphabet.get(index).copied().unwrap_or_default()));
        }
    }
    if laenge != 0 {
        let index =
            usize::try_from((bits << 6_u32.saturating_sub(laenge)) & 63).unwrap_or_default();
        text.push(char::from(alphabet.get(index).copied().unwrap_or_default()));
    }
    text
}

fn testfreigabe(
    daten: &Path,
    bereich: &Bereich<Echt>,
    stand: Stand<'_>,
    zeit: Zeitpunkt,
) -> io::Result<()> {
    bereich
        .setze_leseautomatik(true)
        .map_err(io::Error::other)?;
    let rng = SystemRandom::new();
    let algo = &signature::ECDSA_P256_SHA256_ASN1_SIGNING;
    let pkcs8 = signature::EcdsaKeyPair::generate_pkcs8(algo, &rng)
        .map_err(|_| io::Error::other("Testschlüssel"))?;
    let schluessel = signature::EcdsaKeyPair::from_pkcs8(algo, pkcs8.as_ref(), &rng)
        .map_err(|_| io::Error::other("Testschlüssel"))?;
    let kennung = b"test-fido";
    fs::write(
        bereich.daten().join("ki-budget-hello.txt"),
        format!(
            "ki-budget-hello-v2\n{KONTO}\n0\n{}\nsicherheitsschluessel\nes256\n{}\n",
            hex(kennung),
            hex(schluessel.public_key().as_ref()),
        ),
    )?;
    let zufall = [81; 32];
    let aufgabe = erstfreigabe::challenge(bereich, stand, zeit, &zufall)
        .ok_or_else(|| io::Error::other("Testaufgabe"))?;
    let clientdaten = format!(
        r#"{{"type":"webauthn.get","origin":"http://localhost:47410","challenge":"{}"}}"#,
        base64url(&aufgabe)
    );
    let mut auth = digest::digest(&digest::SHA256, b"localhost")
        .as_ref()
        .to_vec();
    auth.push(0x05);
    auth.extend_from_slice(&1_u32.to_be_bytes());
    let mut signiert = auth.clone();
    signiert.extend_from_slice(digest::digest(&digest::SHA256, clientdaten.as_bytes()).as_ref());
    let signatur = schluessel
        .sign(&rng, &signiert)
        .map_err(|_| io::Error::other("Testsignatur"))?;
    let nachweis = Nachweis {
        bestaetigt_am: zeit,
        zufall: &zufall,
        kennung,
        clientdaten: clientdaten.as_bytes(),
        authentifikatordaten: &auth,
        signatur: signatur.as_ref(),
    };
    erstfreigabe::speichern(daten, stand, zeit, &nachweis).map_err(io::Error::other)
}

struct Testbroker {
    historische_verkaufsprobe: bool,
    kontrakt: Contract,
    client: Option<Client>,
    stand: Kontoauszug,
    zweiter: Option<Kontoauszug>,
    zeit: Zeitpunkt,
    preis: Preis,
    aufrufe: usize,
    gesendet: Option<Order>,
}

impl Echtbroker for Testbroker {
    // Nur für die bisherigen Loopback-Proben von Schutzkurs, Abbruch und Abgleich.
    fn pruefe_richtung(&self, richtung: depot_regelwerk::Richtung) -> Result<(), Fehler> {
        if self.historische_verkaufsprobe {
            return Ok(());
        }
        echtversand::pruefe_echtrichtung(richtung)
    }

    fn lies_stand(
        &mut self,
        _: &Bereich<Echt>,
        _: &GenehmigterAuftrag,
    ) -> Result<Brokerstand, Brokerausfall> {
        Ok(Brokerstand {
            kontrakt: self.kontrakt.clone(),
            auszug: self.stand.clone(),
            abgerechnetes_eur: Some(self.stand.bargeld),
            nicht_verwendbar: Cent::NULL,
            letzter_kurs: self.preis,
            kurszeit: self.zeit,
        })
    }

    fn pruefe_cash_frisch(
        &mut self,
        daten: &Path,
        bereich: &Bereich<Echt>,
    ) -> Result<depot_journal::konto::Brokerdeckung<'_>, Brokerausfall> {
        if self.client.is_some() {
            // Diagnose #2320: Ursache eines Startfehlers sichtbar machen, Ergebnis unverändert.
            let programm = std::env::current_exe().map_err(|e| {
                eprintln!(
                    "[Diagnose 2320] current_exe: {:?} os={:?} {e}",
                    e.kind(),
                    e.raw_os_error()
                );
                Brokerausfall::KeineAntwort
            })?;
            let aus = std::process::Command::new(&programm)
                .args(["--exact", "echt::zweiter_prozess", "--nocapture"])
                .env("DEPOT_TEST_JOURNAL", bereich.daten().join("journal.txt"))
                .output()
                .map_err(|e| {
                    eprintln!(
                        "[Diagnose 2320] Start {} vorhanden={}: {:?} os={:?} {e}",
                        programm.display(),
                        programm.exists(),
                        e.kind(),
                        e.raw_os_error()
                    );
                    Brokerausfall::KeineAntwort
                })?;
            assert!(
                aus.status.success()
                    && String::from_utf8_lossy(&aus.stdout).contains("Journal exklusiv belegt"),
                "{aus:?}"
            );
        }
        if self.zweiter.is_none() {
            let client = self.client.as_ref().ok_or(Brokerausfall::KeineAntwort)?;
            depot_sammler::ibkr::identitaet::pruefe_cash_in_sitzung(client, daten, bereich)
                .map_err(|_| Brokerausfall::Unvollstaendig)?;
        }
        let auszug = self.zweiter.as_ref().unwrap_or(&self.stand);
        Ok(depot_journal::konto::Brokerdeckung {
            auszug,
            abgerechnet: Some(auszug.bargeld),
            nicht_verwendbar: Cent::NULL,
        })
    }

    fn sende_limitorder(
        &mut self,
        kontrakt: &Contract,
        order: &Order,
        schutz: depot_journal::bereich::Versandschutz,
    ) -> Result<Sendeantwort, Brokerausfall> {
        self.gesendet = Some(order.clone());
        if self.zweiter.is_some() {
            return Ok(Sendeantwort::EndgueltigAbgelehnt {
                konto: order.account.clone(),
                referenz: order.order_ref.clone(),
                code: 201,
            });
        }
        self.aufrufe = self.aufrufe.saturating_add(1);
        let client = self.client.as_ref().ok_or(Brokerausfall::KeineAntwort)?;

        let abo = client
            .place_order(client.next_order_id(), kontrakt, order)
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        drop(schutz);
        // Eine Bestätigung belegt den Eingang, keine Ausführung.
        if let Some(Ok(ibapi::subscriptions::SubscriptionItem::Data(
            ibapi::orders::PlaceOrder::OrderStatus(status),
        ))) = abo.next_timeout(FRIST)
            && status.order_id == i32::from(super::ORDER)
            && status.client_id == super::CLIENT_ID
            && status.perm_id == super::DAUERHAFTE_ORDER_ID
            && status.status == ibapi::orders::OrderStatusKind::Submitted
        {
            return Ok(Sendeantwort::Gesendet);
        }
        Err(Brokerausfall::KeineAntwort)
    }
}

fn testkurse(isin: &Isin, zeit: Zeitpunkt) -> io::Result<Kurse> {
    let tag = zeit
        .frankfurt_tag()
        .ok_or_else(|| io::Error::other("Handelstag"))?;
    let kurs = Kurs::neu(Cent(10_000), "EUR", tag, zeit, Herkunft::Simulation)
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    Kurse::neu(zeit, vec![(isin.clone(), kurs)]).map_err(|e| io::Error::other(format!("{e:?}")))
}

fn verkauf(
    isin: &Isin,
    zeit: Zeitpunkt,
    topf: &Topf,
    letzte_nr: u64,
) -> io::Result<GenehmigterAuftrag> {
    let kurse = testkurse(isin, zeit)?;
    notbremse_auftraege(
        &Grenzen::standard(),
        topf,
        &kurse,
        &mut Kennungsvergabe::nach(letzte_nr),
    )
    .and_then(|auftraege| auftraege.into_iter().next())
    .ok_or_else(|| io::Error::other("Testverkauf"))
}

fn fremdkauf(isin: &Isin, zeit: Zeitpunkt, topf: &Topf) -> io::Result<GenehmigterAuftrag> {
    kauf_mit_kursen(isin, topf, &testkurse(isin, zeit)?)
}

fn kauf_mit_kursen(isin: &Isin, topf: &Topf, kurse: &Kurse) -> io::Result<GenehmigterAuftrag> {
    let universum = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "Testwert".into(),
        art: InstrumentArt::Aktie,
    }]);
    let vorschlag = Vorschlag {
        berater: BeraterId::Dachs,
        zielgewichte_bp: BTreeMap::from([(isin.clone(), 2500)]),
        begruendung: BTreeMap::from([(isin.clone(), "Test".into())]),
        erwartung_bp: BTreeMap::new(),
        limit_bp: BTreeMap::new(),
        stopp_bp: BTreeMap::new(),
        belege: BTreeMap::new(),
        park: None,
    };
    entscheide(
        &Eingabe {
            grenzen: &Grenzen::standard(),
            universum: &universum,
            topf,
            kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut Kennungsvergabe::nach(0),
    )
    .kaeufe
    .into_iter()
    .next()
    .ok_or_else(|| io::Error::other("Testkauf"))
}

fn kauf(topf: &Topf) -> io::Result<GenehmigterAuftrag> {
    use depot_regelwerk::langfrist::{Entscheidung, Lage, entscheide};
    let geld = topf.bargeld();
    let lage = Lage {
        geld: Cent(10_000),
        brief: Cent(10_000),
        bestand: 0,
        bargeld: geld,
        frei: geld,
        tagesstart: geld,
        hochstand: geld,
        letzte_kennung: 0,
    };
    match entscheide(&lage) {
        Some(Entscheidung::Auftrag(a)) => Ok(a),
        _ => Err(io::Error::other("EUNL-Testkauf fehlt")),
    }
}

#[test]
fn signierter_versuch_sendet_einmal_an_loopback_und_verriegelt_nach_abbruch() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(io::Error::other)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| io::Error::other("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| io::Error::other("Frist"))?;
    let isin = Isin::neu("IE00B4L5Y983").map_err(|e| io::Error::other(format!("{e:?}")))?;
    let mut topf =
        Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let starttopf = topf.clone();
    topf.setze_bestand(isin.clone(), 5);
    let auftrag = verkauf(&isin, zeit, &topf, 0)?;
    let pfad = bereich.daten().join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    Journal::oeffnen(&pfad)
        .and_then(|mut j| {
            j.setze_topf(&starttopf)?;
            j.setze_topf(&topf)
        })
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(io::Error::other)?;
    let stand = teststand();
    let vor = Vorbereitung {
        daten: &daten.0,
        stand,
        auftrag: &auftrag,
        frist,
    };
    let mut broker = testbroker(zeit, isin.clone(), auftrag.auftrag().limit)?;
    let jetzt = || Some(zeit);
    assert!(matches!(
        echtversand::versuche(vor, &mut broker, jetzt),
        Err(Fehler::Freigabe)
    ));
    testfreigabe(&daten.0, &bereich, stand, zeit)?;
    pruefe_fremdstand(vor, &mut broker, zeit)?;
    broker.historische_verkaufsprobe = true;
    assert!(matches!(
        echtversand::versuche(vor, &mut broker, jetzt),
        Err(Fehler::Journal(_))
    ));
    let kauf = kauf(&starttopf)?;
    let verkaufskurs = broker.preis;
    broker.preis =
        Preis::aus_cent(kauf.auftrag().limit).ok_or_else(|| io::Error::other("Testkaufkurs"))?;
    assert!(matches!(
        echtversand::versuche(
            Vorbereitung {
                auftrag: &kauf,
                ..vor
            },
            &mut broker,
            jetzt
        ),
        Err(Fehler::Journal(_))
    ));
    broker.preis = verkaufskurs;
    assert_eq!(broker.aufrufe, 0);
    broker.stand.bestand.insert(isin.clone(), 5);
    broker.kontrakt.currency.0 = "USD".into();
    assert!(matches!(
        echtversand::versuche(vor, &mut broker, jetzt),
        Err(Fehler::Vorpruefung)
    ));
    broker.kontrakt.currency.0 = "EUR".into();
    pruefe_nicht_gesendet(vor, &bereich, &pfad, zeit, &mut broker)?;
    let sprung = verkauf(&isin, zeit, &topf, auftrag.auftrag().kennung.nr())?;
    pruefe_uhrsprung(
        Vorbereitung {
            auftrag: &sprung,
            ..vor
        },
        &bereich,
        &pfad,
        zeit,
        &mut broker,
    )?;

    let letzte = pruefe_zweite_deckung(
        vor,
        &bereich,
        &isin,
        &topf,
        zeit,
        &mut broker,
        sprung.auftrag().kennung.nr(),
    )?;
    let zweiter_auftrag = verkauf(&isin, zeit, &topf, letzte)?;
    pruefe_abbruch(
        Vorbereitung {
            auftrag: &zweiter_auftrag,
            ..vor
        },
        &pfad,
        zeit,
        &mut broker,
    )
}

fn pruefe_zweite_deckung(
    vor: Vorbereitung<'_>,
    bereich: &Bereich<Echt>,
    isin: &Isin,
    topf: &Topf,
    zeit: Zeitpunkt,
    broker: &mut Testbroker,
    letzte: u64,
) -> io::Result<u64> {
    let jetzt = || Some(zeit);
    let weniger = verkauf(isin, zeit, topf, letzte)?;
    broker.zweiter = Some(Kontoauszug::default());
    assert!(matches!(
        echtversand::versuche(
            Vorbereitung {
                auftrag: &weniger,
                ..vor
            },
            broker,
            jetzt
        ),
        Err(Fehler::NichtGesendet(Brokerausfall::Unvollstaendig))
    ));
    let reject = verkauf(isin, zeit, topf, weniger.auftrag().kennung.nr())?;
    broker.zweiter = Some(broker.stand.clone());
    assert!(matches!(
        echtversand::versuche(
            Vorbereitung {
                auftrag: &reject,
                ..vor
            },
            broker,
            jetzt
        ),
        Err(Fehler::Abgelehnt(201))
    ));
    broker.zweiter = None;
    assert!(
        !depot_journal::bereichshalt::ist_bereichshalt(vor.daten, bereich.daten())
            .map_err(io::Error::other)?
    );
    let journal = Journal::oeffnen(&bereich.daten().join("journal.txt"))
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    let nr = reject.auftrag().kennung.nr();
    assert_eq!(
        journal
            .stand()
            .auftrag(nr)
            .map(|a| (a.zustand, a.offen_stueck(), a.versand)),
        Some((AuftragsZustand::Verworfen, 0, None))
    );
    assert!(
        !journal.stand().echtfenster_frei(
            zeit.frankfurt_tag()
                .ok_or_else(|| io::Error::other("Tag"))?
        )
    );
    Ok(nr)
}

fn pruefe_nicht_gesendet(
    vor: Vorbereitung<'_>,
    bereich: &Bereich<Echt>,
    pfad: &Path,
    zeit: Zeitpunkt,
    broker: &mut Testbroker,
) -> io::Result<()> {
    assert!(matches!(
        echtversand::versuche(vor, broker, || Some(zeit)),
        Err(Fehler::NichtGesendet(Brokerausfall::KeineAntwort))
    ));
    assert_eq!(broker.aufrufe, 0);
    assert!(
        !depot_journal::bereichshalt::ist_bereichshalt(vor.daten, bereich.daten())
            .map_err(io::Error::other)?
    );
    let journal = Journal::oeffnen(pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    assert_eq!(
        journal
            .stand()
            .auftrag(vor.auftrag.auftrag().kennung.nr())
            .map(|lage| (lage.zustand, lage.offen_stueck(), lage.versand)),
        Some((AuftragsZustand::Verworfen, 0, None))
    );
    Ok(())
}

fn pruefe_abbruch(
    vor: Vorbereitung<'_>,
    pfad: &Path,
    zeit: Zeitpunkt,
    broker: &mut Testbroker,
) -> io::Result<()> {
    let jetzt = || Some(zeit);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let adresse = listener.local_addr()?;
    let netz = thread::spawn(move || {
        let mut strom = handschlag(&listener, KONTO)?;
        melde_cash(&mut strom)?;
        lese(&mut strom)
    });
    let client = testclient(adresse)?;
    assert_eq!(
        client.managed_accounts().map_err(io::Error::other)?,
        [KONTO]
    );
    broker.client = Some(client);
    let ist = echtversand::auftragslauf(vor, broker, jetzt, |_, _, _| {
        Err(Brokerausfall::KeineAntwort)
    });
    assert!(
        matches!(
            &ist,
            Ok(echtversand::Ausgang::AbgleichOffen{nr,grund:Fehler::Unklar(_)}) if *nr==vor.auftrag.auftrag().kennung.nr()
        ),
        "{ist:?}"
    );
    let nachricht = netz.join().map_err(|_| io::Error::other("Testbroker"))??;
    let journal = Journal::oeffnen(pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let nr = vor.auftrag.auftrag().kennung.nr();
    let absicht = journal
        .echtversand_absicht(nr)
        .ok_or_else(|| io::Error::other("Versandabsicht"))?;
    assert!(nachricht.starts_with(&nachricht_kopf()));
    assert!(
        nachricht
            .windows(absicht.referenz().len())
            .any(|feld| feld == absicht.referenz().as_bytes())
    );
    assert!(
        journal
            .stand()
            .auftrag(nr)
            .is_some_and(|lage| lage.zustand == AuftragsZustand::Unbekannt)
    );
    drop(journal);
    let vorher = fs::read(pfad)?;
    pruefe_abgleich(vor, nr, broker)?;
    assert_eq!(vorher, fs::read(pfad)?);
    assert!(matches!(
        echtversand::versuche(vor, broker, jetzt),
        Err(Fehler::Journal(_))
    ));
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Testkonto"))?;
    assert!(echtversand::wiederanlauf(&bereich, |_, _| Err(Brokerausfall::KeineAntwort)).is_err());
    assert_eq!(vorher, fs::read(pfad)?);
    let status = echtversand::wiederanlauf(&bereich, |a, b| {
        Ok(depot_journal::ibkr_auftrag::Brokerorder {
            konto: KONTO.into(),
            kontrakt: 123,
            referenz: a.referenz().into(),
            broker_id: 4711,
            angelegt: Some(zeit),
            richtung: b.richtung,
            stueck: b.stueck,
            limit: b.limit,
            orderart: "LMT".into(),
            gueltigkeit: "DAY".into(),
            waehrung: "EUR".into(),
            zustand: depot_journal::KontoStatus::Storniert,
            korrektur: false,
            ausfuehrungen: vec![],
            auszug: Kontoauszug {
                bargeld: Cent(100_000),
                bestand: BTreeMap::from([(b.isin.clone(), 5)]),
                ..Kontoauszug::default()
            },
        })
    })
    .map_err(|e| io::Error::other(format!("{e:?}")))?;
    assert_eq!(status, Some(AuftragsZustand::Storniert));
    assert!(depot_journal::bereichshalt::pruefe(vor.daten, bereich.daten()).is_err());
    assert!(matches!(
        echtversand::wiederanlauf(&bereich, |_, _| Err(Brokerausfall::KeineAntwort)),
        Ok(None)
    ));
    assert_eq!(broker.aufrufe, 1);
    Ok(())
}

fn melde_cash(strom: &mut TcpStream) -> io::Result<()> {
    let konto_anfrage = nachricht(OutgoingMessages::RequestManagedAccounts as i32, &[]);
    let kontoabo = nachricht(OutgoingMessages::RequestAccountData as i32, &[]);
    assert!(lese(strom)?.starts_with(&konto_anfrage));
    verwaltete(strom, KONTO)?;
    assert!(lese(strom)?.starts_with(&kontoabo));
    // Protobuf-Stringfelder: key, value, account_name und abgeschlossenes Konto-Abo.
    let mut felder = b"\x0a\x0dTradingType-S\x12\x04CASH\x22\x06".to_vec();
    felder.extend_from_slice(KONTO.as_bytes());
    rahmen(
        strom,
        &nachricht(IncomingMessages::AccountValue as i32, &felder),
    )?;
    let mut ende = b"\x0a\x06".to_vec();
    ende.extend_from_slice(KONTO.as_bytes());
    rahmen(
        strom,
        &nachricht(IncomingMessages::AccountDownloadEnd as i32, &ende),
    )?;
    assert!(lese(strom)?.starts_with(&kontoabo));
    assert!(lese(strom)?.starts_with(&konto_anfrage));
    verwaltete(strom, KONTO)
}

fn nachricht_kopf() -> Vec<u8> {
    nachricht(OutgoingMessages::PlaceOrder as i32, &[])
}

fn pruefe_abgleich(vor: Vorbereitung<'_>, nr: u64, broker: &Testbroker) -> io::Result<()> {
    use ibapi::orders::{OrderData, OrderState};
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Testkonto"))?;
    let mut order = broker
        .gesendet
        .clone()
        .ok_or_else(|| io::Error::other("Order"))?;
    order.perm_id = 4711;
    let mut contract = Contract::stock("TEST").build();
    contract.contract_id = 123;
    contract.currency.0 = "EUR".into();
    let echo = OrderData {
        order_id: 42,
        contract: contract.clone(),
        order,
        order_state: OrderState::default(),
    };
    let abgleich = |id, daten: &[OrderData]| {
        echtversand::gleiche_lesend_ab(
            &bereich,
            nr,
            &vor.auftrag.auftrag().isin,
            &contract,
            id,
            daten,
        )
    };
    let liste = std::slice::from_ref(&echo);
    assert_eq!(abgleich(None, liste).ok(), Some(4711));
    assert_eq!(abgleich(Some(4711), liste).ok(), Some(4711));
    assert!(abgleich(Some(44), liste).is_err());
    assert!(abgleich(None, &[]).is_err());
    assert!(abgleich(None, &[echo.clone(), echo.clone()]).is_err());
    let mut falsch = echo.clone();
    falsch.order.order_ref.push('x');
    assert!(abgleich(None, &[echo.clone(), falsch]).is_err());
    let mut falsch = echo.clone();
    falsch.order.account.push('1');
    assert!(abgleich(None, &[falsch]).is_err());
    let mut simulation = echo.clone();
    simulation.order.what_if = true;
    assert!(matches!(
        abgleich(Some(4711), &[simulation]),
        Err(Fehler::Unklar(_))
    ));
    let mut entwurf = echo.clone();
    entwurf.order.transmit = false;
    assert!(matches!(
        abgleich(Some(4711), &[entwurf]),
        Err(Fehler::Unklar(_))
    ));
    let mut neu = echo.clone();
    neu.order_id = 908;
    neu.order.client_id = 116;
    assert_eq!(abgleich(Some(4711), &[neu]).ok(), Some(4711));
    let mut falsch = echo.clone();
    falsch.order.total_quantity = 99.0;
    assert!(abgleich(None, &[falsch]).is_err());
    let mut falsch = echo.clone();
    falsch.order.limit_price = Some(0.01);
    assert!(abgleich(None, &[falsch]).is_err());
    let mut falsch = echo.clone();
    falsch.contract.currency.0 = "USD".into();
    assert!(abgleich(None, &[falsch]).is_err());
    let mut falsch = echo;
    falsch.order.perm_id = 0;
    assert!(abgleich(None, &[falsch]).is_err());
    Ok(())
}

fn pruefe_fremdstand(
    vor: Vorbereitung<'_>,
    broker: &mut Testbroker,
    zeit: Zeitpunkt,
) -> io::Result<()> {
    let anders = "a".repeat(64);
    for stand in [
        Stand {
            build: &anders,
            ..vor.stand
        },
        Stand {
            commit: &anders,
            ..vor.stand
        },
        Stand {
            abnahme: &anders,
            ..vor.stand
        },
        Stand {
            festschreibung: &anders,
            ..vor.stand
        },
        Stand {
            betrag: Cent(1_000_000),
            ..vor.stand
        },
    ] {
        assert!(matches!(
            echtversand::versuche(Vorbereitung { stand, ..vor }, broker, || Some(zeit)),
            Err(Fehler::Freigabe)
        ));
    }
    let falsch = Stand {
        betrag: Cent(99_999),
        ..vor.stand
    };
    assert!(matches!(
        echtversand::versuche(
            Vorbereitung {
                stand: falsch,
                ..vor
            },
            broker,
            || Some(zeit)
        ),
        Err(Fehler::Vorpruefung)
    ));
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Testkonto"))?;
    assert!(
        depot_journal::echtversand::offene_absichten(&bereich)
            .map_err(|e| io::Error::other(format!("{e:?}")))?
            .is_empty()
    );
    assert_eq!(broker.aufrufe, 0);
    Ok(())
}

#[test]
fn zweiter_prozess() {
    let Some(pfad) = std::env::var_os("DEPOT_TEST_JOURNAL") else {
        return;
    };
    assert!(matches!(
        Journal::oeffnen(Path::new(&pfad)),
        Err(depot_journal::JournalFehler::Belegt)
    ));
    println!("Journal exklusiv belegt");
}

fn pruefe_uhrsprung(
    vor: Vorbereitung<'_>,
    bereich: &Bereich<Echt>,
    pfad: &Path,
    zeit: Zeitpunkt,
    broker: &mut Testbroker,
) -> io::Result<()> {
    let rueck = Zeitpunkt::lies("2026-11-02T09:59:59Z").ok_or_else(|| io::Error::other("Zeit"))?;
    let mut uhr = [zeit, zeit, rueck].into_iter();
    assert!(matches!(
        echtversand::versuche(vor, broker, || uhr.next()),
        Err(Fehler::NichtGesendet(Brokerausfall::Unvollstaendig))
    ));
    assert_eq!(broker.aufrufe, 0);
    assert!(
        !depot_journal::bereichshalt::ist_bereichshalt(vor.daten, bereich.daten())
            .map_err(io::Error::other)?
    );
    let j = Journal::oeffnen(pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    assert_eq!(
        j.stand()
            .auftrag(vor.auftrag.auftrag().kennung.nr())
            .map(|l| (l.zustand, l.offen_stueck())),
        Some((AuftragsZustand::Verworfen, 0))
    );
    Ok(())
}

#[test]
fn frankfurter_tageswechsel_auch_im_sommer_und_winter() -> Result<(), &'static str> {
    for (utc, tag) in [
        ("2026-12-31T23:30:00Z", "2027-01-01"),
        ("2026-03-28T22:30:00Z", "2026-03-28"),
        ("2026-03-29T22:30:00Z", "2026-03-30"),
        ("2026-10-24T22:30:00Z", "2026-10-25"),
        ("2026-10-25T22:30:00Z", "2026-10-25"),
    ] {
        assert_eq!(
            Zeitpunkt::lies(utc)
                .and_then(Zeitpunkt::frankfurt_tag)
                .ok_or("Tag")?
                .to_string(),
            tag
        );
    }
    Ok(())
}

fn testbroker(zeit: Zeitpunkt, isin: Isin, limit: Cent) -> io::Result<Testbroker> {
    let mut kontrakt = Contract::stock("TEST").build();
    kontrakt.contract_id = 123;
    kontrakt.currency.0 = "EUR".into();
    Ok(Testbroker {
        historische_verkaufsprobe: false,
        kontrakt,
        client: None,
        zeit,
        aufrufe: 0,
        gesendet: None,
        preis: Preis::aus_cent(limit).ok_or_else(|| io::Error::other("Testkurs"))?,
        zweiter: None,
        stand: Kontoauszug {
            bestand: BTreeMap::from([(isin, 4)]),
            ..Kontoauszug::default()
        },
    })
}

#[test]
fn zweiter_abruf_mit_fuenfzig_euro_weniger_stoppt_kauf() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(io::Error::other)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| io::Error::other("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| io::Error::other("Frist"))?;
    let isin = Isin::neu("IE00B4L5Y983").map_err(|e| io::Error::other(format!("{e:?}")))?;
    let topf =
        Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let auftrag = kauf(&topf)?;
    let pfad = bereich.daten().join("journal.txt");
    Journal::einrichten(&pfad)
        .and_then(|()| Journal::oeffnen(&pfad)?.setze_topf(&topf))
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(io::Error::other)?;
    let stand = teststand();
    testfreigabe(&daten.0, &bereich, stand, zeit)?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand,
        auftrag: &auftrag,
        frist,
    };
    let order = auftrag.auftrag();
    let mut broker = testbroker(zeit, isin, order.limit)?;
    let profil = depot_kern::messlatte::ibkr::LANGFRIST;
    let geld = order
        .limit
        .mal_stueck(order.stueck)
        .and_then(|v| v.checked_add(profil.ordergebuehr_max))
        .and_then(|v| v.checked_add(profil.gebuehrenpuffer))
        .ok_or_else(|| io::Error::other("Bedarf"))?;
    broker.stand = Kontoauszug {
        bargeld: geld,
        ..Kontoauszug::default()
    };
    broker.zweiter = Some(Kontoauszug {
        bargeld: geld
            .checked_sub(Cent(5000))
            .ok_or_else(|| io::Error::other("Abzug"))?,
        ..Kontoauszug::default()
    });
    let ergebnis = echtversand::versuche(vor, &mut broker, || Some(zeit));
    assert!(
        matches!(
            ergebnis,
            Err(Fehler::NichtGesendet(Brokerausfall::Unvollstaendig))
        ),
        "{ergebnis:?}"
    );
    assert_eq!(broker.aufrufe, 0);
    assert!(
        !depot_journal::bereichshalt::ist_bereichshalt(vor.daten, bereich.daten())
            .map_err(io::Error::other)?
    );
    let journal = Journal::oeffnen(&pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    assert!(journal.stand().offene_auftraege().next().is_none());
    Ok(())
}

fn teststand() -> Stand<'static> {
    Stand {
        geld: None,
        commit: "0123456789abcdef0123456789abcdef01234567",
        build: "1111111111111111111111111111111111111111111111111111111111111111",
        abnahme: "2222222222222222222222222222222222222222222222222222222222222222",
        festschreibung: "3333333333333333333333333333333333333333333333333333333333333333",
        betrag: Cent(100_000),
    }
}

#[derive(Debug, Clone, Copy)]
enum Stopp {
    Aus,
    AusUndWiederAn,
    Nothalt,
    Bereichshalt,
    Frist,
}

#[test]
fn stopp_nach_deckung_und_vor_uebergabe_verhindert_jeden_sendeaufruf() -> io::Result<()> {
    for fall in [
        Stopp::Aus,
        Stopp::AusUndWiederAn,
        Stopp::Nothalt,
        Stopp::Bereichshalt,
        Stopp::Frist,
    ] {
        pruefe_stopp(fall)?;
    }
    Ok(())
}

fn pruefe_stopp(stopp: Stopp) -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let bereich = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(io::Error::other)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| io::Error::other("Zeit"))?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or_else(|| io::Error::other("Frist"))?;
    let isin = Isin::neu("IE00B4L5Y983").map_err(|e| io::Error::other(format!("{e:?}")))?;
    let topf =
        Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| io::Error::other(format!("{e:?}")))?;
    let auftrag = kauf(&topf)?;
    let pfad = bereich.daten().join("journal.txt");
    Journal::einrichten(&pfad)
        .and_then(|()| Journal::oeffnen(&pfad)?.setze_topf(&topf))
        .map_err(|e| io::Error::other(format!("{e:?}")))?;
    bereich
        .belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(io::Error::other)?;
    let stand = teststand();
    testfreigabe(&daten.0, &bereich, stand, zeit)?;
    let vor = Vorbereitung {
        daten: &daten.0,
        stand,
        auftrag: &auftrag,
        frist,
    };
    let order = auftrag.auftrag();
    let mut broker = testbroker(zeit, isin, order.limit)?;

    broker.stand = Kontoauszug {
        bargeld: Cent(100_000),
        ..Kontoauszug::default()
    };
    broker.zweiter = Some(broker.stand.clone());
    let mut aufruf = 0_u32;
    let ergebnis = echtversand::versuche(vor, &mut broker, || {
        aufruf = aufruf.saturating_add(1);
        // Direkt nach dem zweiten, vollständig gedeckten Kontoauszug.
        if aufruf == 4 {
            match stopp {
                Stopp::Aus | Stopp::AusUndWiederAn => {
                    assert_eq!(bereich.setze_leseautomatik(false), Ok(()));
                    if matches!(stopp, Stopp::AusUndWiederAn) {
                        assert_eq!(bereich.setze_leseautomatik(true), Ok(()));
                    }
                }
                Stopp::Nothalt => {
                    assert_eq!(depot_journal::bereichshalt::nothalt(vor.daten), Ok(()));
                }
                Stopp::Bereichshalt => {
                    assert_eq!(depot_journal::bereichshalt::setzen(bereich.daten()), Ok(()));
                }
                Stopp::Frist => {}
            }
        }
        Some(if aufruf == 5 && matches!(stopp, Stopp::Frist) {
            frist
        } else {
            zeit
        })
    });
    assert_eq!(aufruf, if matches!(stopp, Stopp::Frist) { 5 } else { 4 });
    assert!(
        matches!(
            ergebnis,
            Err(Fehler::NichtGesendet(Brokerausfall::Unvollstaendig))
        ),
        "{stopp:?} {ergebnis:?}"
    );
    assert!(broker.gesendet.is_none());
    assert_eq!(broker.aufrufe, 0);
    let journal = Journal::oeffnen(&pfad).map_err(|e| io::Error::other(format!("{e:?}")))?;
    assert!(journal.stand().offene_auftraege().next().is_none());
    drop(journal);
    assert!(
        depot_journal::echtversand::offene_absichten(&bereich)
            .map_err(|e| io::Error::other(format!("{e:?}")))?
            .is_empty()
    );
    Ok(())
}

#[test]
fn uebergabe_haelt_alle_drei_sperren_und_verwirft_die_alte_generation() -> io::Result<()> {
    let daten = Testdaten::neu()?;
    let b = Bereich::<Echt>::einrichten(&daten.0, KONTO).map_err(io::Error::other)?;
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or_else(|| io::Error::other("Zeit"))?;
    b.belege_gatewaykontoart(zeit, Some("CASH"))
        .map_err(io::Error::other)?;
    b.setze_leseautomatik(true).map_err(io::Error::other)?;
    let alt = b
        .handelsgeneration()
        .ok_or_else(|| io::Error::other("Schalter"))?;
    let schutz = b.versandschutz(&alt).map_err(io::Error::other)?;
    // Eigene Dateihandles prüfen die Sperren ohne Wartezeit oder zufällige Threadabfolge.
    let mut sperren = Vec::new();
    for pfad in [
        daten.0.join("haltverwaltung.lock"),
        b.daten().join("haltverwaltung.lock"),
        b.daten().join("einrichtung.lock"),
    ] {
        let sperrdatei = fs::OpenOptions::new().read(true).write(true).open(pfad)?;
        assert!(matches!(
            sperrdatei.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        sperren.push(sperrdatei);
    }
    drop(schutz);
    for sperrdatei in sperren {
        sperrdatei.try_lock().map_err(io::Error::other)?;
    }
    b.setze_leseautomatik(false).map_err(io::Error::other)?;
    b.setze_leseautomatik(true).map_err(io::Error::other)?;
    assert!(b.versandschutz(&alt).is_err());
    let neu = b
        .handelsgeneration()
        .ok_or_else(|| io::Error::other("Schalter"))?;
    assert_ne!(neu, alt);
    assert!(b.versandschutz(&neu).is_ok());
    Ok(())
}
