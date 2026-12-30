use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::ibkr_auftrag::{
    Brokerausfall, Brokerorder, EuroTageslimit, Kontrakt, Papierbroker, Papierpilot, Papiersender,
    Suche, Vorpruefung,
};
use depot_journal::{AuftragsZustand, KontoStatus, Meldung};
use depot_kern::{
    BeraterId, Cent, Datum, Grenzen, Herkunft, Instrument, InstrumentArt, Kurs, Kurse, Preis,
    Universum, Vorschlag, Zeitpunkt,
};
use depot_regelwerk::{Eingabe, GenehmigterAuftrag, Kennungsvergabe, entscheide};

use super::super::{OffeneOrder, Salden};
use super::*;

const KONTO: &str = "DU12345";
const ANDERES_KONTO: &str = "DU54321";
const KONTRAKT: i32 = 73;
const BROKER_ID: i64 = 9_876_543_210;
const START: Cent = LANGFRIST.startkapital;
const KURS: Cent = Cent(5_000);

const BAUM: &str = "0123456789abcdef0123456789abcdef01234567";

fn programmbeleg(daten: &std::path::Path) -> Result<(), String> {
    use depot_journal::programmbeleg::{PROGRAMME, Stand};
    static ABDRUCK: std::sync::OnceLock<Result<String, String>> = std::sync::OnceLock::new();
    let abdruck = ABDRUCK
        .get_or_init(|| {
            let bytes = vorbedingung(fs::read(vorbedingung(std::env::current_exe())?))?;
            Ok(depot_kern::abdruck::sha256_hex(&bytes))
        })
        .clone()?;
    depot_journal::papierabgleich::dienststart(daten, &"1".repeat(64))?;
    let name = BAUM.get(..16).ok_or("Standzeiger")?;
    let ordner = daten.join("programm").join(name);
    vorbedingung(fs::create_dir_all(&ordner))?;
    let stand = Stand {
        baum: BAUM.into(),
        ordner,
        abdruecke: PROGRAMME
            .iter()
            .map(|n| (n.to_string(), abdruck.clone()))
            .collect(),
    };
    vorbedingung(fs::write(stand.ordner.join("stand.txt"), stand.als_text()))?;
    vorbedingung(fs::write(
        daten.join("programm/aktuell.txt"),
        format!("{name}\n"),
    ))?;
    vorbedingung(fs::write(
        daten.join("geprueft.txt"),
        format!("geprueft-v1;{BAUM}\n"),
    ))?;
    vorbedingung(fs::write(
        daten.join(depot_kern::ibkr_papier::KONTO_DATEI),
        KONTO,
    ))
}

fn frischer_abgleich(daten: &std::path::Path, journal: &mut Journal) -> Result<(), String> {
    let papier = vorbedingung(depot_journal::bereich::Bereich::<
        depot_journal::bereich::Papier,
    >::laden(daten))?;
    let tag = Datum::neu(2026, 12, 4).ok_or("Tag")?;
    let mut lauf = depot_journal::papierabgleich::Papierabgleich::beginne(&papier, journal, tag)?;
    vorbedingung(
        lauf.journal()
            .beobachte(tag, depot_kern::ibkr_papier::ABGLEICH_OK),
    )?;
    lauf.abschliessen()
}

fn vorbedingung<T, E: std::fmt::Debug>(r: Result<T, E>) -> Result<T, String> {
    r.map_err(|fehler| format!("{fehler:?}"))
}

struct Testjournal(PathBuf);

impl Testjournal {
    fn neu() -> Result<Self, String> {
        static NR: AtomicU32 = AtomicU32::new(0);
        let nr = NR.fetch_add(1, Ordering::Relaxed);
        let wurzel =
            std::env::temp_dir().join(format!("depot-ibkr-c2-{}-{nr}", std::process::id()));
        vorbedingung(fs::create_dir(&wurzel))?;
        let test = Self(wurzel);
        vorbedingung(fs::create_dir_all(ordner(&test.0, KONTO)))?;
        programmbeleg(&test.0.join("daten"))?;
        vorbedingung(Journal::einrichten(&test.pfad()))?;
        Ok(test)
    }

    fn papierpilot() -> Result<Self, String> {
        let test = Self::neu()?;
        let mut journal = test.oeffnen()?;
        vorbedingung(journal.eroeffne_ibkr_papier(KONTO, START))?;
        frischer_abgleich(&test.0.join("daten"), &mut journal)?;
        Ok(test)
    }

    fn pfad(&self) -> PathBuf {
        ordner(&self.0, KONTO).join("journal.txt")
    }

    fn oeffnen(&self) -> Result<Journal, String> {
        vorbedingung(Journal::oeffnen(&self.pfad()))
    }
}

impl Drop for Testjournal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn genehmigung(isin: &Isin, zeit: Zeitpunkt) -> Result<GenehmigterAuftrag, String> {
    let universum = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "Prüfwert".into(),
        art: InstrumentArt::Aktie,
    }]);
    let datum = zeit.frankfurt_tag().ok_or("Datum fehlt")?;
    let kurs = vorbedingung(Kurs::neu(KURS, "EUR", datum, zeit, Herkunft::Simulation))?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(isin.clone(), kurs)]))?;
    let topf = vorbedingung(Topf::neu(TopfId::A, START))?;
    let vorschlag = Vorschlag {
        berater: BeraterId::Dachs,
        zielgewichte_bp: BTreeMap::from([(isin.clone(), 2_800)]),
        begruendung: BTreeMap::from([(isin.clone(), "Offline-Prüfung".into())]),
        erwartung_bp: BTreeMap::new(),
        limit_bp: BTreeMap::new(),
        stopp_bp: BTreeMap::new(),
        belege: BTreeMap::new(),
        park: None,
    };
    let entscheidung = entscheide(
        &Eingabe {
            grenzen: &Grenzen::standard(),
            universum: &universum,
            topf: &topf,
            kurse: &kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut Kennungsvergabe::nach(0),
    );
    match entscheidung.kaeufe.as_slice() {
        [kauf] if entscheidung.verkaeufe.is_empty() => Ok(kauf.clone()),
        _ => Err(format!("Kein einzelner genehmigter Kauf: {entscheidung:?}")),
    }
}

struct Probebroker {
    zeit: Zeitpunkt,
    referenz: String,
    bestaetigung_fehlt: bool,
}

impl Papierbroker for Probebroker {
    fn vorpruefung(&mut self, konto: &str, isin: &Isin) -> Result<Vorpruefung, Brokerausfall> {
        let kurs = Preis::aus_cent(KURS).ok_or(Brokerausfall::Unvollstaendig)?;
        Ok(Vorpruefung {
            konto: konto.into(),
            papier: true,
            waehrung: LANGFRIST.waehrung.into(),
            tarif: LANGFRIST.tarif.into(),
            aktien_etf_rechte: true,
            auszug: Kontoauszug {
                bargeld: START,
                ..Kontoauszug::default()
            },
            abgerechnet: Some(START),
            verfuegbar: Some(START),
            kontrakt: Kontrakt {
                id: u64::try_from(KONTRAKT).map_err(|_| Brokerausfall::Unvollstaendig)?,
                isin: isin.clone(),
                waehrung: LANGFRIST.waehrung.into(),
                routing: LANGFRIST.routing.into(),
                fortlaufender_handel: true,
                letzter_kurs: kurs,
                vortagesschluss: kurs,
                geld: Preis::aus_fein(49_990_000),
                brief: Preis::aus_fein(50_010_000),
                abruf: self.zeit,
            },
        })
    }

    fn versandverbindung(&mut self) -> Result<&mut dyn Papiersender, Brokerausfall> {
        Ok(self)
    }

    fn suche(&mut self, _: &Suche<'_>) -> Result<Option<Brokerorder>, Brokerausfall> {
        Err(Brokerausfall::KeineAntwort)
    }
}

impl Papiersender for Probebroker {
    fn identitaet(&mut self) -> Result<(u16, Vec<String>), Brokerausfall> {
        Ok((4002, vec![KONTO.into()]))
    }

    fn sende(&mut self, order: &EuroTageslimit<'_>) -> Result<Brokerorder, Brokerausfall> {
        self.referenz = order.referenz().into();
        if self.bestaetigung_fehlt {
            return Err(Brokerausfall::KeineAntwort);
        }
        let auftrag = order.genehmigung().auftrag();
        Ok(Brokerorder {
            konto: order.konto().into(),
            kontrakt: order.kontrakt(),
            referenz: order.referenz().into(),
            broker_id: u64::try_from(BROKER_ID).map_err(|_| Brokerausfall::Unvollstaendig)?,
            angelegt: Some(self.zeit),
            richtung: auftrag.richtung,
            stueck: auftrag.stueck,
            limit: auftrag.limit,
            orderart: "LMT".into(),
            gueltigkeit: "DAY".into(),
            waehrung: LANGFRIST.waehrung.into(),
            zustand: KontoStatus::Offen,
            korrektur: false,
            ausfuehrungen: Vec::new(),
            auszug: Kontoauszug {
                bargeld: START,
                offene: BTreeSet::from([auftrag.kennung.nr()]),
                ..Kontoauszug::default()
            },
        })
    }
}

fn zeit_und_isin() -> Result<(Zeitpunkt, Isin), String> {
    let tag = Datum::neu(2026, 12, 4).ok_or("Datum fehlt")?;
    let zeit = Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or("Zeit fehlt")?;
    Ok((zeit, vorbedingung(Isin::neu("DE0007164600"))?))
}

fn order(referenz: String, stueck: u64) -> OffeneOrder {
    OffeneOrder {
        dauerhafte_id: BROKER_ID,
        referenz,
        kontrakt: KONTRAKT,
        richtung: "Kauf",
        stueck,
    }
}

fn auszug(orders: Vec<OffeneOrder>) -> Auszug {
    Auszug {
        salden: Salden {
            gesamt: START,
            abgerechnet: Some(START),
            verfuegbar: Some(START),
        },
        positionen: BTreeMap::new(),
        orders,
    }
}

#[test]
fn abgleich_erkennt_pilotauftrag_aus_dem_wieder_geoeffneten_journal() -> Result<(), String> {
    let (zeit, isin) = zeit_und_isin()?;
    let genehmigung = genehmigung(&isin, zeit)?;
    let test = Testjournal::papierpilot()?;
    let mut broker = Probebroker {
        zeit,
        referenz: String::new(),
        bestaetigung_fehlt: false,
    };
    let mut pilot = vorbedingung(Papierpilot::oeffnen(&test.0, KONTO))?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut broker, &genehmigung, zeit))?,
        AuftragsZustand::Angenommen
    );
    drop(pilot);

    let journal = test.oeffnen()?;
    let stand = journal.stand();
    let karte = BTreeMap::from([(KONTRAKT, isin.clone())]);
    assert!(broker.referenz.starts_with("c1-"));
    let auftrag = genehmigung.auftrag();
    let echte_order = || order(broker.referenz.clone(), auftrag.stueck);
    let passender_auszug = auszug(vec![echte_order()]);
    vergleiche(stand, KONTO, &passender_auszug, &karte, None)?;
    assert!(vergleiche(stand, ANDERES_KONTO, &passender_auszug, &karte, None).is_err());

    let mut fremde_referenz = broker.referenz.clone();
    let letztes_zeichen = fremde_referenz.pop().ok_or("Referenz fehlt")?;
    fremde_referenz.push(if letztes_zeichen == '0' { '1' } else { '0' });
    for (grund, abweichung) in [
        (
            "falsche dauerhafte Broker-ID",
            OffeneOrder {
                dauerhafte_id: BROKER_ID + 1,
                ..echte_order()
            },
        ),
        (
            "numerischer Alias",
            OffeneOrder {
                referenz: auftrag.kennung.nr().to_string(),
                ..echte_order()
            },
        ),
        (
            "fremde Pilot-Referenz",
            OffeneOrder {
                referenz: fremde_referenz,
                ..echte_order()
            },
        ),
    ] {
        assert!(
            vergleiche(stand, KONTO, &auszug(vec![abweichung]), &karte, None).is_err(),
            "Abgleich akzeptiert: {grund}"
        );
    }

    let anderer_kontrakt = OffeneOrder {
        kontrakt: KONTRAKT + 1,
        ..echte_order()
    };
    let andere_karte = BTreeMap::from([(KONTRAKT + 1, isin)]);
    assert!(
        vergleiche(
            stand,
            KONTO,
            &auszug(vec![anderer_kontrakt]),
            &andere_karte,
            None
        )
        .is_err()
    );
    assert!(vergleiche(stand, KONTO, &auszug(Vec::new()), &karte, None).is_err());
    Ok(())
}

#[test]
fn unbekannter_versand_bleibt_auch_mit_passender_referenz_offen() -> Result<(), String> {
    let (zeit, isin) = zeit_und_isin()?;
    let genehmigung = genehmigung(&isin, zeit)?;
    let test = Testjournal::papierpilot()?;
    let mut broker = Probebroker {
        zeit,
        referenz: String::new(),
        bestaetigung_fehlt: true,
    };
    let mut pilot = vorbedingung(Papierpilot::oeffnen(&test.0, KONTO))?;
    assert!(pilot.starten(&mut broker, &genehmigung, zeit).is_err());
    assert!(broker.referenz.starts_with("c1-"));
    drop(pilot);

    let journal = test.oeffnen()?;
    let stand = journal.stand();
    assert_eq!(
        stand.auftrag(1).map(|auftrag| auftrag.zustand),
        Some(AuftragsZustand::Unbekannt)
    );
    let karte = BTreeMap::from([(KONTRAKT, isin)]);
    let offene_order = order(broker.referenz, genehmigung.auftrag().stueck);
    assert!(vergleiche(stand, KONTO, &auszug(vec![offene_order]), &karte, None).is_err());
    assert!(vergleiche(stand, KONTO, &auszug(Vec::new()), &karte, None).is_err());
    Ok(())
}

#[test]
fn fehlende_kennung_wird_nur_aus_vollstaendigem_abruf_uebernommen() -> Result<(), String> {
    use super::super::pilotstand::fehlende_kennung_mit_abruf;

    let (zeit, isin) = zeit_und_isin()?;
    let genehmigung = genehmigung(&isin, zeit)?;
    let test = Testjournal::papierpilot()?;
    let papier = vorbedingung(papierbereich(&test.0))?;
    let mut broker = Probebroker {
        zeit,
        referenz: String::new(),
        bestaetigung_fehlt: true,
    };
    let mut pilot = vorbedingung(Papierpilot::oeffnen(&test.0, KONTO))?;
    assert!(pilot.starten(&mut broker, &genehmigung, zeit).is_err());
    drop(pilot);

    let vor = vorbedingung(fs::read(test.pfad()))?;
    let nachfrage = |papier: &Bereich<Papier>,
                     abfrage: &depot_journal::ibkr_auftrag::Pilotabfrage,
                     gelesen: &Isin,
                     storno: Option<&depot_journal::ibkr_auftrag::StornoKennung>|
     -> Result<Brokerorder, &'static str> {
        assert_eq!(papier.konto(), KONTO);
        assert_eq!(gelesen, &isin);
        assert_eq!(abfrage.referenz, broker.referenz);
        assert_eq!(abfrage.broker_id, None);
        assert!(storno.is_none());
        Ok(Brokerorder {
            konto: KONTO.into(),
            kontrakt: abfrage.kontrakt,
            referenz: abfrage.referenz.clone(),
            broker_id: u64::try_from(BROKER_ID).map_err(|_| "Broker-ID")?,
            angelegt: Some(zeit),
            richtung: Richtung::Kauf,
            stueck: abfrage.stueck,
            limit: abfrage.limit,
            orderart: "LMT".into(),
            gueltigkeit: "DAY".into(),
            waehrung: "EUR".into(),
            zustand: KontoStatus::Offen,
            korrektur: false,
            ausfuehrungen: Vec::new(),
            auszug: Kontoauszug {
                bargeld: START,
                offene: BTreeSet::from([abfrage.nr]),
                ..Kontoauszug::default()
            },
        })
    };
    assert!(
        fehlende_kennung_mit_abruf(&test.0, &papier, |_, _, _, _| Err("Mehrdeutig")).is_err()
    );
    assert_eq!(vorbedingung(fs::read(test.pfad()))?, vor);
    assert!(
        fehlende_kennung_mit_abruf(&test.0, &papier, |p, a, i, s| {
            let mut fremd = nachfrage(p, a, i, s)?;
            fremd.referenz.push('x');
            Ok(fremd)
        })
        .is_err()
    );
    assert_eq!(vorbedingung(fs::read(test.pfad()))?, vor);
    fehlende_kennung_mit_abruf(&test.0, &papier, nachfrage)?;
    let journal = test.oeffnen()?;
    let kennung = journal
        .stand()
        .pilotauftragskennung(KONTO)?
        .ok_or("Kennung fehlt")?;
    assert_eq!(
        kennung.broker_id,
        u64::try_from(BROKER_ID).map_err(|_| "Broker-ID")?
    );
    drop(journal);
    let nach = vorbedingung(fs::read(test.pfad()))?;
    let aufgerufen = std::cell::Cell::new(false);
    assert!(
        fehlende_kennung_mit_abruf(&test.0, &papier, |_, _, _, _| {
            aufgerufen.set(true);
            Err("Nicht erwartet")
        })
        .is_err()
    );
    assert!(!aufgerufen.get());
    assert_eq!(vorbedingung(fs::read(test.pfad()))?, nach);
    Ok(())
}

#[test]
fn kennungsnachfrage_wiederholt_vollabgleich_nur_einmal() {
    use depot_journal::ibkr_auftrag::PILOTKENNUNG_FEHLT;
    let laeufe = std::cell::Cell::new(0_u32);
    let nachfragen = std::cell::Cell::new(0_u32);
    assert_eq!(
        abgleich_mit_kennungsnachfrage(
            Anlass::Dienststart("Generation"),
            || {
                laeufe.set(laeufe.get().saturating_add(1));
                Err(PILOTKENNUNG_FEHLT.into())
            },
            || {
                nachfragen.set(nachfragen.get().saturating_add(1));
                Ok(())
            }
        ),
        Err(PILOTKENNUNG_FEHLT.into())
    );
    assert_eq!((laeufe.get(), nachfragen.get()), (2, 1));
    laeufe.set(0);
    assert_eq!(
        abgleich_mit_kennungsnachfrage(
            Anlass::Regulaer(None),
            || {
                laeufe.set(laeufe.get().saturating_add(1));
                Err("Anderer Halt".into())
            },
            || {
                nachfragen.set(nachfragen.get().saturating_add(1));
                Ok(())
            }
        ),
        Err("Anderer Halt".into())
    );
    assert_eq!((laeufe.get(), nachfragen.get()), (1, 1));
}

#[test]
fn bisherige_numerische_referenz_bleibt_fuer_andere_auftraege_gueltig() -> Result<(), String> {
    let (zeit, isin) = zeit_und_isin()?;
    let genehmigung = genehmigung(&isin, zeit)?;
    let test = Testjournal::neu()?;
    let mut journal = test.oeffnen()?;
    vorbedingung(journal.setze_topf(&vorbedingung(Topf::neu(TopfId::A, START))?))?;
    let auftrag = genehmigung.auftrag();
    let nummer = auftrag.kennung.nr();
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &genehmigung))?;
    vorbedingung(journal.melde(nummer, &Meldung::Gesendet))?;
    vorbedingung(journal.melde(nummer, &Meldung::Angenommen))?;
    drop(journal);

    let stand = test.oeffnen()?;
    let karte = BTreeMap::from([(KONTRAKT, isin)]);
    let auszug = auszug(vec![order(nummer.to_string(), auftrag.stueck)]);
    vergleiche(stand.stand(), KONTO, &auszug, &karte, None)?;
    Ok(())
}
