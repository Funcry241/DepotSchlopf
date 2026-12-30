use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::bereich::{Bereich, BereichFehler, Papier};
use depot_journal::ibkr_auftrag::{
    Ausfuehrungsnachweis, Brokerausfall, Brokerorder, EigenerStornoversuch, EuroTageslimit,
    Fuellversuch, Haltgrund, Kontrakt, Papierbroker, Papierpilot, Papiersender, Pilotabfrage,
    Pilotfehler, Praxisprobe, StornoAntwort, StornoKennung, Suche, Vorpruefung,
};
use depot_journal::{
    Art, AuftragsZustand as Z, Journal, JournalFehler, KontoStatus, Kontoauszug, Meldung,
};
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{
    BeraterId, Cent, Datum, Grenzen, Herkunft, Instrument, InstrumentArt, Isin, Kurs, Kurse, Preis,
    Topf, TopfId, Universum, Vorschlag, Zeitpunkt,
};
use depot_regelwerk::{
    Eingabe, GenehmigterAuftrag, Kennungsvergabe, entscheide, notbremse_auftraege,
};

static NR: AtomicU32 = AtomicU32::new(0);
const KONTO: &str = "DU12345";
const ID: u64 = 4711;
const FUELL_ID: u64 = 4712;
const KONTRAKT: u64 = 73;
const START: Cent = Cent(100_000);
const KURS: Cent = Cent(5_000);
const BROKERKURS: Preis = Preis::aus_fein(50_000_000);
const API_ORDER: i32 = 88;
const API_CLIENT: i32 = 356;

#[derive(Debug)]
struct Testfall {
    wurzel: PathBuf,
    pfad: PathBuf,
    genehmigung: GenehmigterAuftrag,
    zeit: Zeitpunkt,
}

impl Drop for Testfall {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.wurzel);
    }
}

// Git-Baum der unten verwendeten kleinen Cargo.lock.
const BAUM: &str = "08f0a95d75f77263fbad1d6776643822dc224e8a";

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
    r.map_err(|e| format!("{e:?}"))
}

fn genehmigung(
    isin: &Isin,
    zeit: Zeitpunkt,
    topf: &Topf,
    gewicht: i64,
    letzte_kennung: u64,
    limitabstand: Option<i64>,
) -> Result<GenehmigterAuftrag, String> {
    let universum = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "Prüfwert".into(),
        art: InstrumentArt::Aktie,
    }]);
    let datum = zeit.frankfurt_tag().ok_or("Tag")?;
    let kurs = vorbedingung(Kurs::neu(KURS, "EUR", datum, zeit, Herkunft::Simulation))?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(isin.clone(), kurs)]))?;
    let vorschlag = Vorschlag {
        erwartung_bp: BTreeMap::new(),
        limit_bp: limitabstand
            .map(|abstand| (isin.clone(), abstand))
            .into_iter()
            .collect(),
        stopp_bp: BTreeMap::new(),
        berater: BeraterId::Dachs,
        zielgewichte_bp: [(isin.clone(), gewicht)].into_iter().collect(),
        begruendung: [(isin.clone(), "Offline-Fixture".into())]
            .into_iter()
            .collect(),
        belege: BTreeMap::new(),
        park: None,
    };
    let ent = entscheide(
        &Eingabe {
            grenzen: &Grenzen::standard(),
            universum: &universum,
            topf,
            kurse: &kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut Kennungsvergabe::nach(letzte_kennung),
    );
    match ent.kaeufe.as_slice() {
        [kauf] if ent.verkaeufe.is_empty() => Ok(kauf.clone()),
        _ => Err(format!("Kein einzelner genehmigter Kauf: {ent:?}")),
    }
}

impl Testfall {
    fn altjournal() -> Result<Self, String> {
        let test = Self::uninitialisiert()?;
        let mut j = vorbedingung(Journal::oeffnen(&test.pfad))?;
        let topf = vorbedingung(Topf::neu(TopfId::A, START))?;
        vorbedingung(j.setze_topf(&topf))?;
        let datum = test.zeit.frankfurt_tag().ok_or("Datum")?;
        vorbedingung(j.beobachte(datum, "Bestehender lesender Papierabgleich"))?;
        Ok(test)
    }

    fn uninitialisiert() -> Result<Self, String> {
        let nr = NR.fetch_add(1, Ordering::Relaxed);
        let wurzel =
            std::env::temp_dir().join(format!("depot-ibkr-c1-{}-{nr}", std::process::id()));
        vorbedingung(fs::create_dir(&wurzel))?;
        let ordner = wurzel.join("daten/ibkr-papier").join(KONTO);
        let pfad = ordner.join("journal.txt");
        let datum = Datum::neu(2026, 12, 4).ok_or("Datum")?;
        let zeit = Zeitpunkt::frankfurt(datum, 10, 0, 0).ok_or("Zeit")?;
        let isin = vorbedingung(Isin::neu("DE0007164600"))?;
        let topf = vorbedingung(Topf::neu(TopfId::A, START))?;
        let genehmigung = genehmigung(&isin, zeit, &topf, 2_800, 0, None)?;
        let test = Self {
            wurzel,
            pfad,
            genehmigung,
            zeit,
        };
        vorbedingung(fs::create_dir_all(ordner))?;
        programmbeleg(&test.wurzel.join("daten"))?;
        vorbedingung(Journal::einrichten(&test.pfad))?;
        Ok(test)
    }

    fn mit_papierkonto() -> Result<Self, String> {
        let test = Self::uninitialisiert()?;
        let mut journal = vorbedingung(Journal::oeffnen(&test.pfad))?;
        vorbedingung(journal.eroeffne_ibkr_papier(KONTO, START))?;
        frischer_abgleich(&test.wurzel.join("daten"), &mut journal)?;
        Ok(test)
    }

    fn probegenehmigung(
        &self,
        zeit: Zeitpunkt,
        gewicht: i64,
        letzte_kennung: u64,
        limitabstand: Option<i64>,
    ) -> Result<GenehmigterAuftrag, String> {
        let topf = vorbedingung(Topf::neu(TopfId::A, START))?;
        genehmigung(
            &self.genehmigung.auftrag().isin,
            zeit,
            &topf,
            gewicht,
            letzte_kennung,
            limitabstand,
        )
    }

    fn oeffnen(&self) -> Result<Papierpilot, String> {
        vorbedingung(Papierpilot::oeffnen(&self.wurzel, KONTO))
    }

    fn papierbereich(&self) -> Result<Bereich<Papier>, String> {
        vorbedingung(Bereich::<Papier>::laden(&self.wurzel.join("daten")))
    }

    fn journaldateien(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        Ok((
            vorbedingung(fs::read(&self.pfad))?,
            vorbedingung(fs::read(self.pfad.with_extension("vermerk")))?,
        ))
    }

    fn broker(&self) -> Fake {
        Fake {
            port: 4002,
            gateway_konten: vec![KONTO.into()],
            wechsel: None,
            identitaetspruefungen: 0,
            vorpruefung: Vorpruefung {
                konto: KONTO.into(),
                papier: true,
                waehrung: "EUR".into(),
                tarif: "Tiered".into(),
                aktien_etf_rechte: true,
                auszug: Kontoauszug {
                    bargeld: START,
                    ..Kontoauszug::default()
                },
                abgerechnet: Some(START),
                verfuegbar: Some(START),
                kontrakt: Kontrakt {
                    id: KONTRAKT,
                    isin: self.genehmigung.auftrag().isin.clone(),
                    waehrung: "EUR".into(),
                    routing: "SmartRouting".into(),
                    fortlaufender_handel: true,
                    letzter_kurs: BROKERKURS,
                    vortagesschluss: BROKERKURS,
                    geld: Preis::aus_fein(49_990_000),
                    brief: Preis::aus_fein(50_010_000),
                    abruf: self.zeit,
                },
            },
            pfad: self.pfad.clone(),
            vorpruefungen: 0,
            sendungen: 0,
            versandvermerk: None,
            schicken: Err(Brokerausfall::KeineAntwort),
            fuelloeffnung: None,
            sendeecho: None,
            sendeecho_abweichung: None,
            storno_client: Some(API_CLIENT),
            storno_antwort: None,
            storno_abweichung: None,
            stornos: 0,
            stornovermerk: None,
            abgleichen: Ok(None),
            gesucht: Vec::new(),
            referenz: String::new(),
        }
    }

    fn antwort(
        &self,
        zustand: KontoStatus,
        ausfuehrungen: Vec<Ausfuehrungsnachweis>,
    ) -> Result<Brokerorder, String> {
        Self::antwort_fuer(&self.genehmigung, ID, zustand, ausfuehrungen)
    }

    fn antwort_fuer(
        genehmigung: &GenehmigterAuftrag,
        broker_id: u64,
        zustand: KontoStatus,
        ausfuehrungen: Vec<Ausfuehrungsnachweis>,
    ) -> Result<Brokerorder, String> {
        let auftrag = genehmigung.auftrag();
        let stueck = ausfuehrungen
            .iter()
            .try_fold(0_u64, |summe, a| summe.checked_add(a.stueck))
            .ok_or("Fixture-Menge")?;
        let bargeld = ausfuehrungen
            .iter()
            .try_fold(START, |saldo, a| {
                saldo
                    .checked_sub(a.kurs.mal_stueck(a.stueck)?)?
                    .checked_sub(a.gebuehr.unwrap_or(Cent::NULL))
            })
            .ok_or("Fixture-Bargeld")?;
        let auszug = Kontoauszug {
            bargeld,
            bestand: (stueck > 0)
                .then(|| (auftrag.isin.clone(), stueck))
                .into_iter()
                .collect(),
            offene: (zustand == KontoStatus::Offen)
                .then_some(auftrag.kennung.nr())
                .into_iter()
                .collect(),
            ..Kontoauszug::default()
        };
        Ok(Brokerorder {
            konto: KONTO.into(),
            kontrakt: KONTRAKT,
            referenz: String::new(),
            broker_id,
            angelegt: None,
            richtung: auftrag.richtung,
            stueck: auftrag.stueck,
            limit: auftrag.limit,
            orderart: "LMT".into(),
            gueltigkeit: "DAY".into(),
            waehrung: "EUR".into(),
            zustand,
            korrektur: false,
            ausfuehrungen,
            auszug,
        })
    }

    fn ausfuehrung(
        &self,
        id: &str,
        stueck: u64,
        spaeter: i64,
        gebuehr: Option<Cent>,
    ) -> Result<Ausfuehrungsnachweis, String> {
        let sekunden = self
            .zeit
            .sekunden()
            .checked_add(spaeter)
            .ok_or("Zeitüberlauf")?;
        Ok(Ausfuehrungsnachweis {
            id: id.into(),
            platz: "IBIS".into(),
            zeit: Zeitpunkt::aus_sekunden(sekunden).ok_or("Ausführungszeit")?,
            stueck,
            kurs: KURS,
            gebuehr,
        })
    }
}

#[derive(Debug)]
enum Sitzungswechsel {
    Konto(String),
    Halt(PathBuf),
}

struct Fake {
    port: u16,
    gateway_konten: Vec<String>,
    wechsel: Option<(u32, Sitzungswechsel)>,
    identitaetspruefungen: u32,
    vorpruefung: Vorpruefung,
    pfad: PathBuf,
    vorpruefungen: u32,
    sendungen: u32,
    versandvermerk: Option<(String, Vec<u8>)>,
    schicken: Result<Brokerorder, Brokerausfall>,
    fuelloeffnung: Option<(u64, bool)>,
    sendeecho: Option<StornoKennung>,
    sendeecho_abweichung: Option<fn(&mut StornoKennung)>,
    storno_client: Option<i32>,
    storno_antwort: Option<Result<Option<Brokerorder>, Brokerausfall>>,
    storno_abweichung: Option<fn(&mut StornoKennung)>,
    stornos: u32,
    stornovermerk: Option<(String, Vec<u8>)>,
    abgleichen: Result<Option<Brokerorder>, Brokerausfall>,
    gesucht: Vec<(String, String, u64, Option<u64>)>,
    referenz: String,
}

impl Fake {
    fn fuelle_referenz(mut order: Brokerorder, referenz: &str) -> Brokerorder {
        if order.referenz.is_empty() {
            order.referenz = referenz.into();
        }
        order
    }

    fn suche_erwartet(&self, id: Option<u64>) -> (String, String, u64, Option<u64>) {
        (KONTO.into(), self.referenz.clone(), 1, id)
    }

    fn pruefe_dauerhaften_versand(&self) -> Result<(), String> {
        let (referenz, tatsaechlich) =
            self.versandvermerk.as_ref().ok_or("Versandvermerk fehlt")?;
        self.pruefe_vermerk(tatsaechlich, |text| {
            text.split(';').any(|feld| feld == referenz)
        })
    }

    fn pruefe_dauerhaftes_storno(&self) -> Result<(), String> {
        let (storno, tatsaechlich) = self.stornovermerk.as_ref().ok_or("Stornovermerk fehlt")?;
        self.pruefe_vermerk(tatsaechlich, |text| text == storno)
    }

    fn pruefe_vermerk(
        &self,
        tatsaechlich: &[u8],
        passt: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let j = vorbedingung(Journal::oeffnen(&self.pfad))?;
        let eintraege = j.eintraege();
        let index = eintraege
            .iter()
            .position(|(art, text)| *art == Art::IbkrPilot && passt(text))
            .ok_or("Der Versandversuch fehlt im Journal")?;
        let bis_versand = eintraege
            .iter()
            .take(index.saturating_add(1))
            .map(|(art, text)| (*art, text.as_str()))
            .collect::<Vec<_>>();
        let inhalt = depot_journal::inhalt_fuer(&bis_versand);
        let erwartet = depot_journal::vermerk_fuer(&inhalt, 0).ok_or("Versandpräfix ungültig")?;
        assert_eq!(tatsaechlich, erwartet.as_bytes());
        Ok(())
    }

    fn stelle_storno_bereit(
        &mut self,
        genehmigung: &GenehmigterAuftrag,
        antwort: Result<Option<Brokerorder>, Brokerausfall>,
    ) -> Result<(), String> {
        self.schicken = Ok(Testfall::antwort_fuer(
            genehmigung,
            ID,
            KontoStatus::Offen,
            Vec::new(),
        )?);
        self.storno_antwort = Some(antwort);
        Ok(())
    }
}

impl Papierbroker for Fake {
    fn vorpruefung(&mut self, _: &str, _: &Isin) -> Result<Vorpruefung, Brokerausfall> {
        self.vorpruefungen = self.vorpruefungen.saturating_add(1);
        Ok(self.vorpruefung.clone())
    }

    fn versandverbindung(&mut self) -> Result<&mut dyn Papiersender, Brokerausfall> {
        Ok(self)
    }

    fn suche(&mut self, anfrage: &Suche<'_>) -> Result<Option<Brokerorder>, Brokerausfall> {
        self.gesucht.push((
            anfrage.konto.into(),
            anfrage.referenz.into(),
            anfrage.nr,
            anfrage.broker_id,
        ));
        self.abgleichen
            .clone()
            .map(|order| order.map(|o| Self::fuelle_referenz(o, anfrage.referenz)))
    }
}

impl Papiersender for Fake {
    fn identitaet(&mut self) -> Result<(u16, Vec<String>), Brokerausfall> {
        self.identitaetspruefungen = self.identitaetspruefungen.saturating_add(1);
        if let Some((_, wechsel)) = self
            .wechsel
            .take_if(|(nr, _)| *nr == self.identitaetspruefungen)
        {
            match wechsel {
                Sitzungswechsel::Konto(neu) => self.gateway_konten = vec![neu],
                Sitzungswechsel::Halt(pfad) => {
                    fs::write(pfad, []).map_err(|_| Brokerausfall::Unvollstaendig)?;
                }
            }
        }
        Ok((self.port, self.gateway_konten.clone()))
    }

    fn sende(&mut self, order: &EuroTageslimit<'_>) -> Result<Brokerorder, Brokerausfall> {
        self.sendungen = self.sendungen.saturating_add(1);
        self.referenz = order.referenz().into();
        self.sendeecho = self.sendeecho_abweichung.map(|abweichung| {
            let mut kennung = StornoKennung {
                konto: order.konto().into(),
                referenz: order.referenz().into(),
                broker_id: ID,
                api_order_id: API_ORDER,
                client_id: API_CLIENT,
            };
            abweichung(&mut kennung);
            kennung
        });
        // Der Pilot sperrt die Journaldatei weiterhin exklusiv. Der separat synchronisierte
        // Vermerk bindet den bestätigten Stand genau zum Zeitpunkt des simulierten Versands.
        self.versandvermerk = fs::read(self.pfad.with_extension("vermerk"))
            .ok()
            .map(|vermerk| (self.referenz.clone(), vermerk));
        self.schicken
            .clone()
            .map(|order| Self::fuelle_referenz(order, &self.referenz))
    }

    fn sende_fuellprobe(
        &mut self,
        order: &EuroTageslimit<'_>,
    ) -> Result<Fuellversuch, Brokerausfall> {
        let beleg = self.sende(order);
        let Some((broker_id, teilgefuellt)) = self.fuelloeffnung else {
            return beleg.map(Box::new).map(Fuellversuch::Abgleich);
        };
        Ok(Fuellversuch::Offen {
            kennung: StornoKennung {
                konto: order.konto().into(),
                referenz: order.referenz().into(),
                broker_id,
                api_order_id: API_ORDER + 1,
                client_id: API_CLIENT,
            },
            teilgefuellt,
        })
    }

    fn belegtes_sendeecho(&self) -> Option<&StornoKennung> {
        self.sendeecho.as_ref()
    }

    fn storno_client(&self) -> Option<i32> {
        self.storno_client
    }

    fn storno_kennung(
        &mut self,
        order: &Brokerorder,
    ) -> Result<Option<StornoKennung>, Brokerausfall> {
        Ok(self.storno_antwort.as_ref().map(|_| StornoKennung {
            konto: order.konto.clone(),
            referenz: order.referenz.clone(),
            broker_id: order.broker_id,
            api_order_id: API_ORDER,
            client_id: API_CLIENT,
        }))
    }

    fn storniere(
        &mut self,
        versuch: &EigenerStornoversuch<'_>,
    ) -> Result<Option<StornoAntwort>, Brokerausfall> {
        let mut kennung = versuch.kennung().clone();
        self.stornos = self.stornos.saturating_add(1);
        let (art, nr) = match self.fuelloeffnung {
            Some((_, false)) => ("storno-gesendet-offen", 2),
            Some((_, true)) => ("storno-gesendet-teilgefuellt", 2),
            None => ("storno-gesendet", 1),
        };
        let text = format!(
            "{art};{nr};{};{};{};{};{}",
            kennung.konto,
            kennung.referenz,
            kennung.broker_id,
            kennung.api_order_id,
            kennung.client_id
        );
        self.stornovermerk = fs::read(self.pfad.with_extension("vermerk"))
            .ok()
            .map(|vermerk| (text, vermerk));
        if let Some(aendere) = self.storno_abweichung {
            aendere(&mut kennung);
        }
        self.storno_antwort
            .take()
            .ok_or(Brokerausfall::KeineAntwort)?
            .map(|order| {
                order.map(|order| StornoAntwort {
                    kennung,
                    order: Self::fuelle_referenz(order, &self.referenz),
                })
            })
    }
}

fn c2_storno_nachweisen(
    t: &Testfall,
    fake: &mut Fake,
    erste: &GenehmigterAuftrag,
    zweite: &GenehmigterAuftrag,
    zeit: Zeitpunkt,
) -> Result<String, String> {
    let mut pilot = t.oeffnen()?;
    assert!(pilot.starte_fuellprobe(fake, zweite, zeit).is_err());
    assert_eq!(fake.sendungen, 0);
    fake.stelle_storno_bereit(
        erste,
        Ok(Some(Testfall::antwort_fuer(
            erste,
            ID,
            KontoStatus::Storniert,
            Vec::new(),
        )?)),
    )?;
    assert_eq!(
        vorbedingung(pilot.starte_stornoprobe(fake, erste, t.zeit))?,
        Z::Storniert
    );
    assert_eq!(pilot.stand().ausstiegsreserve(1), Some(Cent::NULL));
    let erste_referenz = fake.referenz.clone();
    drop(pilot);
    fake.pruefe_dauerhaften_versand()?;
    fake.pruefe_dauerhaftes_storno()?;
    assert!(fake.gesucht.is_empty());
    assert_eq!(fake.sendungen, 1);
    assert_eq!(fake.stornos, 1);
    Ok(erste_referenz)
}

fn offene_fuellprobe(
    t: &Testfall,
    fake: &mut Fake,
) -> Result<(GenehmigterAuftrag, Zeitpunkt), String> {
    let zeit = Zeitpunkt::aus_sekunden(t.zeit.sekunden().checked_add(120).ok_or("Zeitüberlauf")?)
        .ok_or("Zweite Probezeit")?;
    let erste = t.probegenehmigung(t.zeit, 2_800, 0, Some(10))?;
    let zweite = t.probegenehmigung(zeit, 2_800, 1, Some(10))?;
    c2_storno_nachweisen(t, fake, &erste, &zweite, zeit)?;
    fake.vorpruefung.kontrakt.abruf = zeit;
    Ok((zweite, zeit))
}

#[test]
fn c2_stornoprobe_akzeptiert_brokerkurse_mit_halben_cents() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let kontrakt = &mut fake.vorpruefung.kontrakt;
    kontrakt.letzter_kurs = Preis::lies_euro("50.005").ok_or("Letzter Kurs")?;
    kontrakt.vortagesschluss = Preis::lies_euro("49.995").ok_or("Vortagesschluss")?;
    let erste = t.probegenehmigung(t.zeit, 2_800, 0, Some(10))?;
    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, Some(10))?;

    c2_storno_nachweisen(&t, &mut fake, &erste, &zweite, t.zeit)?;
    Ok(())
}

#[test]
fn c2_fuellprobe_belegt_eigenen_storno_ohne_fuellung_und_ohne_halt() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.fuelloeffnung = Some((FUELL_ID, false));
    fake.storno_antwort = Some(Ok(Some(Testfall::antwort_fuer(
        &zweite,
        FUELL_ID,
        KontoStatus::Storniert,
        Vec::new(),
    )?)));
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_fuellprobe(&mut fake, &zweite, zeit))?,
        Z::Storniert,
    );
    assert_eq!(pilot.stand().ausstiegsreserve(2), Some(Cent::NULL));
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO),
        (
            Praxisprobe::Journalbeleg,
            Praxisprobe::FuellungNichtGefuellt
        )
    );
    let daten = t.wurzel.join("daten");
    depot_journal::bereichshalt::pruefe(&daten, &daten)?;
    assert_eq!(fake.sendungen, 2);
    assert_eq!(fake.stornos, 2);
    assert!(fake.gesucht.is_empty());
    drop(pilot);
    fake.pruefe_dauerhaften_versand()?;
    fake.pruefe_dauerhaftes_storno()?;
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(journal.eintraege().iter().any(|(art, text)| {
        *art == Art::IbkrPilot && text.starts_with("fuellstorno-antwort;2;")
    }));
    Ok(())
}

#[test]
fn c2_vollfuellung_kommt_dem_fuellstorno_zuvor() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.fuelloeffnung = Some((FUELL_ID, false));
    let voll = t.ausfuehrung("F2.01", zweite.auftrag().stueck, 121, Some(Cent(50)))?;
    fake.storno_antwort = Some(Ok(Some(Testfall::antwort_fuer(
        &zweite,
        FUELL_ID,
        KontoStatus::Gefuellt,
        vec![voll],
    )?)));
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_fuellprobe(&mut fake, &zweite, zeit))?,
        Z::Gefuellt
    );
    assert_eq!(fake.stornos, 2);
    drop(pilot);
    fake.pruefe_dauerhaftes_storno()?;
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert_eq!(
        journal.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::Journalbeleg
    );
    let daten = t.wurzel.join("daten");
    depot_journal::bereichshalt::pruefe(&daten, &daten)
}

#[test]
fn c2_teilfuellung_storniert_den_rest_vor_dem_halt_und_bucht_gebuehren() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.fuelloeffnung = Some((FUELL_ID, true));
    let teil = t.ausfuehrung("F2.01", 1, 121, Some(Cent(50)))?;
    fake.storno_antwort = Some(Ok(Some(Testfall::antwort_fuer(
        &zweite,
        FUELL_ID,
        KontoStatus::Storniert,
        vec![teil],
    )?)));
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, zeit),
        Err(Pilotfehler::Halt(Haltgrund::FuellprobeTeilfuellung))
    ));
    let lage = pilot.stand().auftrag(2).ok_or("Füllprobe fehlt")?;
    assert_eq!(lage.zustand, Z::Storniert);
    assert_eq!(lage.gefuellt(), 1);
    assert_eq!(
        lage.ausfuehrungen
            .first()
            .ok_or("Ausführung fehlt")?
            .gebuehr,
        Cent(50)
    );
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeTeilfuellung)
    );
    assert_eq!(fake.stornos, 2);
    assert!(fake.gesucht.is_empty());
    let daten = t.wurzel.join("daten");
    assert!(depot_journal::bereichshalt::pruefe(&daten, &daten).is_err());
    drop(pilot);
    fake.pruefe_dauerhaftes_storno()?;
    Ok(())
}

#[test]
fn c2_unbestaetigter_reststorno_bleibt_bis_zur_freigabe_im_halt() -> Result<(), String> {
    use depot_journal::bereichshalt;
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.fuelloeffnung = Some((FUELL_ID, true));
    fake.storno_antwort = Some(Err(Brokerausfall::KeineAntwort));
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, zeit),
        Err(Pilotfehler::Halt(Haltgrund::FuellprobeStornoUnbestaetigt))
    ));
    assert_eq!(fake.stornos, 2);
    let daten = t.wurzel.join("daten");
    assert!(bereichshalt::pruefe(&daten, &daten).is_err());
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeStornoUnbestaetigt)
    );
    assert!(
        pilot
            .stand()
            .auftrag(2)
            .ok_or("Füllprobe fehlt")?
            .ausfuehrungen
            .is_empty()
    );
    drop(pilot);
    fake.pruefe_dauerhaftes_storno()?;

    simuliere_abbruch_beim_fuellstorno(&t)?;

    let teil = t.ausfuehrung("F2.01", 1, 121, Some(Cent(50)))?;
    let mut order = Testfall::antwort_fuer(&zweite, FUELL_ID, KontoStatus::Storniert, vec![teil])?;
    order.referenz.clone_from(&fake.referenz);
    let bereich = t.papierbereich()?;
    let mut pilot = t.oeffnen()?;
    assert!(bereichshalt::pruefe(&daten, &daten).is_err());
    assert_eq!(
        pilot
            .stand()
            .pilot_fuellstornokennung(KONTO)
            .ok_or("Orderkennung fehlt")?
            .api_order_id,
        API_ORDER + 1
    );
    let mut ohne_gebuehr = order.clone();
    ohne_gebuehr
        .ausfuehrungen
        .first_mut()
        .ok_or("Ausführung fehlt")?
        .gebuehr = None;
    assert!(matches!(
        pilot.bestaetige_wiederanlauf(&bereich, ohne_gebuehr),
        Err(Pilotfehler::Halt(Haltgrund::GebuehrAusstehend))
    ));
    assert!(
        pilot
            .stand()
            .auftrag(2)
            .ok_or("Füllprobe fehlt")?
            .ausfuehrungen
            .is_empty()
    );
    assert!(bereichshalt::pruefe(&daten, &daten).is_err());
    assert_eq!(
        vorbedingung(pilot.bestaetige_wiederanlauf(&bereich, order.clone()))?,
        Z::Storniert
    );
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::FuellungStornoLesendBelegt
    );
    let auftrag = pilot.stand().auftrag(2).ok_or("Füllprobe fehlt")?;
    assert_eq!(auftrag.ausfuehrungen.len(), 1);
    drop(pilot);
    let vorher = t.journaldateien()?;
    let angebot = bereichshalt::papier_angebot(&daten, zeit)?.ok_or("Geführter Halt fehlt")?;
    bereichshalt::papier_aufheben(&daten, angebot.abdruck(), zeit)?;
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.bestaetige_wiederanlauf(&bereich, order))?,
        Z::Storniert
    );
    bereichshalt::pruefe(&daten, &daten)?;
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::FuellungStornoLesendBelegt
    );
    assert_eq!(fake.sendungen, 2);
    assert_eq!(fake.stornos, 2);
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(!journal.eintraege().iter().any(|(art, text)| {
        *art == Art::IbkrPilot && text.starts_with("fuellstorno-antwort;2;")
    }));
    Ok(())
}

fn simuliere_abbruch_beim_fuellstorno(t: &Testfall) -> Result<(), String> {
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    let eintraege = journal.eintraege().to_vec();
    drop(journal);
    let versuch = eintraege
        .iter()
        .position(|(art, text)| {
            *art == Art::IbkrPilot && text.starts_with("storno-gesendet-teilgefuellt;2;")
        })
        .ok_or("Stornoversuch fehlt")?;
    let bis_storno = eintraege
        .iter()
        .take(versuch.saturating_add(1))
        .map(|(art, text)| (*art, text.as_str()))
        .collect::<Vec<_>>();
    setze_fixture(&t.pfad, &bis_storno)?;
    vorbedingung(fs::remove_file(t.wurzel.join("daten/bereich.halt")))
}

#[test]
fn c2_fuellprobe_ohne_eindeutige_identitaet_haelt_ohne_storno() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.fuelloeffnung = Some((ID, false)); // Die Broker-ID gehört bereits Auftrag 1.
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, zeit),
        Err(Pilotfehler::Halt(Haltgrund::FuellprobeStornoUnbestaetigt))
    ));
    assert_eq!(fake.stornos, 1);
    assert!(pilot.stand().pilot_fuellstornokennung(KONTO).is_none());
    assert_eq!(
        pilot.stand().auftrag(2).ok_or("Füllprobe fehlt")?.zustand,
        Z::Unbekannt
    );
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).1,
        Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeStornoUnbestaetigt)
    );
    let daten = t.wurzel.join("daten");
    assert!(depot_journal::bereichshalt::pruefe(&daten, &daten).is_err());
    Ok(())
}

#[test]
fn c2_bewahrt_storno_und_fuellung_als_getrennte_proben_im_selben_journal() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::{FuellungAngehalten, Journalbeleg, Offen};
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let erste = t.probegenehmigung(t.zeit, 2_800, 0, Some(10))?;
    let zeit = Zeitpunkt::aus_sekunden(t.zeit.sekunden().checked_add(120).ok_or("Zeitüberlauf")?)
        .ok_or("Zweite Probezeit")?;
    let zweite = t.probegenehmigung(zeit, 2_800, 1, Some(10))?;
    let groessere = t.probegenehmigung(zeit, 2_800, 1, None)?;
    assert_eq!(groessere.auftrag().stueck, erste.auftrag().stueck);
    assert!(groessere.auftrag().limit > erste.auftrag().limit);

    let erste_referenz = c2_storno_nachweisen(&t, &mut fake, &erste, &zweite, zeit)?;
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert_eq!(
        journal.stand().ibkr_praxisproben(KONTO),
        (Journalbeleg, Offen)
    );
    let storno_belege = journal.eintraege().to_vec();
    drop(journal);

    let mut pilot = t.oeffnen()?;
    fake.vorpruefung.kontrakt.abruf = zeit;
    assert!(
        pilot
            .starte_fuellprobe(&mut fake, &groessere, zeit)
            .is_err()
    );
    fake.vorpruefung.konto = "DU54321".into();
    assert!(pilot.starte_fuellprobe(&mut fake, &zweite, zeit).is_err());
    assert_eq!(fake.sendungen, 1);
    assert!(pilot.stand().auftrag(2).is_none());

    fake.vorpruefung.konto = KONTO.into();
    fake.schicken = Err(Brokerausfall::KeineAntwort);
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    let zweite_referenz = fake.referenz.clone();
    assert_ne!(erste_referenz, zweite_referenz);
    assert_eq!(fake.sendungen, 2);
    drop(pilot);
    fake.pruefe_dauerhaften_versand()?;

    let zweite_id = 4_712;
    let fuellung = t.ausfuehrung("ZWEI.01", zweite.auftrag().stueck, 121, Some(Cent(50)))?;
    fake.abgleichen = Ok(Some(Testfall::antwort_fuer(
        &zweite,
        zweite_id,
        KontoStatus::Gefuellt,
        vec![fuellung],
    )?));
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO),
        (Journalbeleg, FuellungAngehalten(Haltgrund::KeineAntwort))
    );
    assert_eq!(pilot.stand().ibkr_praxisproben("DU54321"), (Offen, Offen));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Gefuellt);
    assert_eq!(
        fake.gesucht.last(),
        Some(&(KONTO.into(), zweite_referenz, 2, None))
    );
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Stornoprobe")?.zustand,
        Z::Storniert
    );
    assert_eq!(
        pilot.stand().auftrag(2).ok_or("Füllprobe")?.gefuellt(),
        zweite.auftrag().stueck
    );
    assert_eq!(
        pilot.stand().ausstiegsreserve(2),
        Some(LANGFRIST.ordergebuehr_max)
    );
    let dritte = t.probegenehmigung(zeit, 2_800, 2, Some(10))?;
    assert!(pilot.starte_fuellprobe(&mut fake, &dritte, zeit).is_err());
    assert!(pilot.starte_stornoprobe(&mut fake, &dritte, zeit).is_err());
    assert_eq!(fake.sendungen, 2);
    assert!(pilot.stand().auftrag(3).is_none());
    drop(pilot);

    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert_eq!(
        journal.stand().ibkr_praxisproben(KONTO),
        (Journalbeleg, Journalbeleg)
    );
    assert_eq!(journal.stand().ibkr_praxisproben("DU54321"), (Offen, Offen));
    assert!(journal.eintraege().starts_with(&storno_belege));
    assert!(journal.eintraege().iter().any(|(art, text)| {
        *art == Art::IbkrPilot && text.starts_with(&format!("kennung;2;{zweite_id};"))
    }));
    Ok(())
}

#[test]
fn c2_wiederanlauf_verwirft_zweite_reservierung_ohne_versandbeleg() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.stelle_storno_bereit(
        &t.genehmigung,
        Ok(Some(t.antwort(KontoStatus::Storniert, Vec::new())?)),
    )?;
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Storniert
    );
    drop(pilot);

    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &zweite))?;
    assert_eq!(journal.stand().ausstiegsreserve(2), None);
    drop(journal);

    let mut pilot = t.oeffnen()?;
    assert_eq!(pilot.stand().pilotabfrage(KONTO), Ok(None));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Verworfen);
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Stornoprobe")?.zustand,
        Z::Storniert
    );
    assert_eq!(
        pilot.stand().auftrag(2).ok_or("Füllprobe")?.zustand,
        Z::Verworfen
    );
    assert_eq!(pilot.stand().ausstiegsreserve(2), None);
    assert!(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit).is_err());
    drop(pilot);
    let mut pilot = t.oeffnen()?;
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Verworfen);
    assert!(fake.gesucht.is_empty());
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn c2_altes_storno_bleibt_lesbar_aber_oeffnet_keine_fuellprobe() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::Offen;
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, Vec::new())?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Angenommen
    );
    assert_eq!(
        pilot.stand().ausstiegsreserve(1),
        Some(LANGFRIST.ordergebuehr_max)
    );
    drop(pilot);
    let mut pilot = t.oeffnen()?;
    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Storniert, Vec::new())?));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Storniert);
    drop(pilot);
    let vorher = t.journaldateien()?;
    let mut pilot = t.oeffnen()?;
    assert_eq!(pilot.stand().ibkr_praxisproben(KONTO), (Offen, Offen));
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Stornoprobe fehlt")?.zustand,
        Z::Storniert
    );
    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(pilot.stand().auftrag(2).is_none());
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    assert_eq!((fake.sendungen, fake.stornos), (1, 0));
    Ok(())
}

#[test]
fn p3_teilfuellung_haelt_ausstiegsreserve_im_pilotkonto_nach_neustart() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let gebuehr = Cent(100);
    let teil = t.ausfuehrung("P3.01", 1, 1, Some(gebuehr))?;
    fake.stelle_storno_bereit(
        &t.genehmigung,
        Ok(Some(t.antwort(KontoStatus::Storniert, vec![teil])?)),
    )?;
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt))
    ));
    pruefe_buchung(&pilot, &t, Z::Storniert, 1, gebuehr)?;
    assert_eq!(
        pilot.stand().ausstiegsreserve(1),
        Some(LANGFRIST.ordergebuehr_max)
    );
    drop(pilot);

    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    let suffix = format!(";ibkr-langfrist-ausstieg={}", LANGFRIST.ordergebuehr_max.0);
    assert!(journal.eintraege().iter().any(|(art, text)| {
        *art == Art::Auftrag && text.starts_with("1;") && text.ends_with(&suffix)
    }));
    assert_eq!(
        journal.stand().ausstiegsreserve(1),
        Some(LANGFRIST.ordergebuehr_max)
    );
    let isin = &t.genehmigung.auftrag().isin;
    let datum = t.zeit.frankfurt_tag().ok_or("Datum")?;
    let kurs = vorbedingung(Kurs::neu(KURS, "EUR", datum, t.zeit, Herkunft::Simulation))?;
    let kurse = vorbedingung(Kurse::neu(t.zeit, vec![(isin.clone(), kurs)]))?;
    let topf = journal.stand().toepfe().get(&TopfId::A).ok_or("Topf")?;
    let grenzen = Grenzen::standard();
    let verkaeufe = notbremse_auftraege(&grenzen, topf, &kurse, &mut Kennungsvergabe::nach(1))
        .ok_or("Verkäufe")?;
    let [verkauf] = verkaeufe.as_slice() else {
        return Err("Genau ein Verkauf".into());
    };
    let bestaetigt = journal.bestaetigt();
    assert!(matches!(
        journal.reserviere_auftrag(&grenzen, TopfId::A, verkauf),
        Err(JournalFehler::Abgelehnt(grund)) if grund.contains("Handelsstand nur über Pilotbelege")
    ));
    assert_eq!(journal.bestaetigt(), bestaetigt);
    assert_eq!(
        journal.stand().ausstiegsreserve(1),
        Some(LANGFRIST.ordergebuehr_max)
    );

    let altbelege: Vec<_> = journal
        .eintraege()
        .iter()
        .map(|(art, text)| {
            let text = if *art == Art::Auftrag {
                let auftrag = text.split(';').take(7).collect::<Vec<_>>().join(";");
                format!("{auftrag}{suffix}")
            } else {
                text.clone()
            };
            (*art, text)
        })
        .collect();
    let altbelege: Vec<_> = altbelege
        .iter()
        .map(|(art, text)| (*art, text.as_str()))
        .collect();
    let inhalt = depot_journal::inhalt_fuer(&altbelege);
    let vermerk = depot_journal::vermerk_fuer(&inhalt, 0).ok_or("Altes Journalpräfix")?;
    drop(journal);
    vorbedingung(fs::write(&t.pfad, inhalt))?;
    vorbedingung(fs::write(t.pfad.with_extension("vermerk"), vermerk))?;

    let pilot = t.oeffnen()?;
    pruefe_buchung(&pilot, &t, Z::Storniert, 1, gebuehr)?;
    let jahresbudget = i128::from(LANGFRIST.handelsbudget_jahr_ohne_erstkauf.0);
    let folgejahr = Datum::neu(2027, 1, 1).ok_or("Folgejahr")?;
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, datum),
        jahresbudget - i128::from(LANGFRIST.ordergebuehr_max.0)
    );
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, folgejahr),
        jahresbudget
    );
    Ok(())
}

#[test]
fn c2_altjournal_mit_zweiter_probe_bleibt_lesbar() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::Offen;
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
    c2_storno_nachweisen(&t, &mut fake, &t.genehmigung, &zweite, t.zeit)?;
    fake.schicken = Ok(Testfall::antwort_fuer(
        &zweite,
        4_712,
        KontoStatus::Offen,
        Vec::new(),
    )?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit))?,
        Z::Angenommen
    );
    drop(pilot);

    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    let altbelege = journal
        .eintraege()
        .iter()
        .filter(|(art, text)| *art != Art::IbkrPilot || !text.starts_with("storno-"))
        .map(|(art, text)| (*art, text.as_str()))
        .collect::<Vec<_>>();
    let inhalt = depot_journal::inhalt_fuer(&altbelege);
    let vermerk = depot_journal::vermerk_fuer(&inhalt, 0).ok_or("Altes Journalpräfix")?;
    drop(journal);
    vorbedingung(fs::write(&t.pfad, inhalt))?;
    vorbedingung(fs::write(t.pfad.with_extension("vermerk"), vermerk))?;

    let pilot = t.oeffnen()?;
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Stornoprobe fehlt")?.zustand,
        Z::Storniert
    );
    assert_eq!(
        pilot
            .stand()
            .auftrag(2)
            .ok_or("Alte Füllprobe fehlt")?
            .zustand,
        Z::Angenommen
    );
    assert_eq!(pilot.stand().ibkr_praxisproben(KONTO), (Offen, Offen));
    Ok(())
}

#[test]
fn c2_verbindungsverlust_und_blosser_status_bleiben_unbestaetigt() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::Offen;
    for (antwort, halt) in [
        (Err(Brokerausfall::KeineAntwort), Haltgrund::KeineAntwort),
        (Ok(None), Haltgrund::Unvollstaendig),
    ] {
        let t = Testfall::mit_papierkonto()?;
        let mut fake = t.broker();
        fake.stelle_storno_bereit(&t.genehmigung, antwort)?;
        let mut pilot = t.oeffnen()?;
        assert!(
            matches!(pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit), Err(Pilotfehler::Halt(grund)) if grund == halt)
        );
        drop(pilot);
        fake.pruefe_dauerhaftes_storno()?;
        let mut pilot = t.oeffnen()?;
        fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Storniert, Vec::new())?));
        assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Storniert);
        assert_eq!(pilot.stand().ibkr_praxisproben(KONTO), (Offen, Offen));
        let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
        assert!(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit).is_err());
        assert!(
            pilot
                .starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit)
                .is_err()
        );
        assert!(pilot.stand().auftrag(2).is_none());
        assert_eq!((fake.sendungen, fake.stornos), (1, 1));
    }
    Ok(())
}

#[test]
fn c2_stornoantwort_braucht_alle_fuenf_orderkennungen() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::Offen;
    let aenderungen: [fn(&mut StornoKennung); 5] = [
        |k| k.konto = "DU54321".into(),
        |k| k.referenz = "c1-000000000000000000000099".into(),
        |k| k.broker_id = 4_712,
        |k| k.api_order_id = 89,
        |k| k.client_id = 357,
    ];
    for aendere in aenderungen {
        let t = Testfall::mit_papierkonto()?;
        let mut fake = t.broker();
        fake.stelle_storno_bereit(
            &t.genehmigung,
            Ok(Some(t.antwort(KontoStatus::Storniert, Vec::new())?)),
        )?;
        fake.storno_abweichung = Some(aendere);
        let mut pilot = t.oeffnen()?;
        assert!(matches!(
            pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
            Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
        ));
        assert_eq!(pilot.stand().ibkr_praxisproben(KONTO), (Offen, Offen));
        assert_eq!(
            pilot
                .stand()
                .auftrag(1)
                .ok_or("Offene Probe fehlt")?
                .zustand,
            Z::Angenommen
        );
        assert_eq!((fake.sendungen, fake.stornos), (1, 1));
    }
    Ok(())
}

#[test]
fn sendeecho_bleibt_bei_fehlendem_abgleich_dauerhaft_und_sperrt() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.sendeecho_abweichung = Some(|_| {});
    fake.schicken = Err(Brokerausfall::Unvollstaendig);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::Unvollstaendig))
    ));
    drop(pilot);

    let mut pilot = t.oeffnen()?;
    let abfrage = pilot.stand().pilotabfrage(KONTO)?.ok_or("Versuch fehlt")?;
    assert_eq!(abfrage.broker_id, Some(ID));
    assert_eq!(abfrage.referenz, fake.referenz);
    assert!(pilot.stand().pilotauftragskennung(KONTO).is_err());
    assert!(
        pilot
            .starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit)
            .is_err()
    );
    assert_eq!((fake.sendungen, fake.stornos), (1, 0));
    Ok(())
}

#[test]
fn fuellprobe_belegt_kennung_trotz_abbruch_und_bereichshalt() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    fake.sendeecho_abweichung = Some(|k| k.broker_id = FUELL_ID);
    fake.schicken = Err(Brokerausfall::FuellprobeUngeklaert);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &zweite, zeit),
        Err(Pilotfehler::Halt(Haltgrund::FuellprobeStornoUnbestaetigt))
    ));
    drop(pilot);

    let pilot = t.oeffnen()?;
    let abfrage = pilot.stand().pilotabfrage(KONTO)?.ok_or("Versuch fehlt")?;
    assert_eq!(abfrage.broker_id, Some(FUELL_ID));
    assert!(pilot.stand().pilotauftragskennung(KONTO).is_err());
    let daten = t.wurzel.join("daten");
    assert!(depot_journal::bereichshalt::pruefe(&daten, &daten).is_err());
    assert_eq!((fake.sendungen, fake.stornos), (2, 1));
    Ok(())
}

#[test]
fn fremdes_oder_ungueltiges_sendeecho_bleibt_unbelegt() -> Result<(), String> {
    let faelle: [fn(&mut StornoKennung); 5] = [
        |k| k.konto = "DU54321".into(),
        |k| k.referenz = "fremd".into(),
        |k| k.broker_id = 0,
        |k| k.api_order_id = 0,
        |k| k.client_id = 0,
    ];
    for abweichung in faelle {
        let t = Testfall::mit_papierkonto()?;
        let mut fake = t.broker();
        fake.sendeecho_abweichung = Some(abweichung);
        let mut pilot = t.oeffnen()?;
        assert!(matches!(
            pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
            Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
        ));
        drop(pilot);
        let pilot = t.oeffnen()?;
        let abfrage = pilot.stand().pilotabfrage(KONTO)?.ok_or("Versuch fehlt")?;
        assert_eq!(abfrage.broker_id, None);
        assert!(pilot.stand().pilotauftragskennung(KONTO).is_err());
        assert_eq!((fake.sendungen, fake.stornos), (1, 0));
    }
    Ok(())
}

#[test]
fn c2_neustart_belegt_eigenen_storno_ohne_zweitversand() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.stelle_storno_bereit(&t.genehmigung, Err(Brokerausfall::KeineAntwort))?;
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    drop(pilot);

    let bereich = t.papierbereich()?;
    let mut pilot = t.oeffnen()?;
    let kennung = pilot
        .stand()
        .pilot_stornokennung(KONTO)
        .ok_or("Stornokennung")?
        .clone();
    assert_eq!(kennung.referenz, fake.referenz);
    assert!(pilot.stand().pilot_stornokennung("DU54321").is_none());
    assert!(pilot.stand().pilot_fuellstornokennung(KONTO).is_none());
    let mut order = t.antwort(KontoStatus::Storniert, Vec::new())?;
    order.referenz.clone_from(&kennung.referenz);
    order.broker_id = kennung.broker_id;
    assert_eq!(
        vorbedingung(pilot.bestaetige_storno_wiederanlauf(&bereich, order.clone(), &kennung))?,
        Z::Storniert
    );
    drop(pilot);
    let vorher = t.journaldateien()?;
    assert!(String::from_utf8_lossy(&vorher.0).contains("storno-bestaetigt"));

    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.bestaetige_storno_wiederanlauf(&bereich, order, &kennung))?,
        Z::Storniert
    );
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    assert_eq!((fake.sendungen, fake.stornos), (1, 1));
    Ok(())
}

#[test]
fn c2_kontowechsel_nach_storno_sperrt_die_bestaetigung() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::Offen;
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.stelle_storno_bereit(
        &t.genehmigung,
        Ok(Some(t.antwort(KontoStatus::Storniert, Vec::new())?)),
    )?;
    fake.wechsel = Some((5, Sitzungswechsel::Konto("DU54321".into())));
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
    ));
    assert_eq!(pilot.stand().ibkr_praxisproben(KONTO), (Offen, Offen));
    assert_eq!((fake.sendungen, fake.stornos), (1, 1));
    Ok(())
}

#[test]
fn c2_fehlende_stornofaehigkeit_verhindert_schon_die_erste_sendung() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.storno_client = None;
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(pilot.stand().auftrag(1).is_none());
    assert_eq!((fake.sendungen, fake.stornos), (0, 0));
    Ok(())
}

#[test]
fn c2_ungeklaerte_stornoprobe_sperrt_zweite_order_auch_nach_neustart() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let mut fremde_antwort = t.antwort(KontoStatus::Storniert, Vec::new())?;
    fremde_antwort.konto = "DU54321".into();
    fake.schicken = Ok(fremde_antwort);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(_))
    ));
    drop(pilot);
    let mut pilot = t.oeffnen()?;
    assert!(pilot.abgleichen(&mut fake).is_err());
    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
    assert!(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit).is_err());
    assert!(pilot.stand().auftrag(2).is_none());
    assert_eq!(fake.sendungen, 1);
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Stornoprobe")?.zustand,
        Z::Unbekannt
    );
    Ok(())
}

#[test]
fn c2_stornoprobe_bucht_reale_teilfuellung_und_sperrt_die_fuellprobe() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::{Offen, StornoAusgefuehrt};
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, Vec::new())?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Angenommen
    );

    let gebuehr = Cent(100);
    let teil = t.ausfuehrung("STORNO.01", 1, 1, Some(gebuehr))?;
    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Storniert, vec![teil])?));
    assert!(matches!(
        pilot.abgleichen(&mut fake),
        Err(Pilotfehler::Halt(_))
    ));
    pruefe_buchung(&pilot, &t, Z::Storniert, 1, gebuehr)?;
    drop(pilot);

    let mut pilot = t.oeffnen()?;
    pruefe_buchung(&pilot, &t, Z::Storniert, 1, gebuehr)?;
    let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
    assert!(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit).is_err());
    assert!(pilot.stand().auftrag(2).is_none());
    assert_eq!(fake.sendungen, 1);
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO),
        (StornoAusgefuehrt, Offen)
    );
    Ok(())
}

#[test]
fn c2_ausfuehrung_waehrend_eigenem_storno_wird_einmal_gebucht() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Praxisprobe::{Offen, StornoAusgefuehrt};
    for (status, zustand, voll) in [
        (KontoStatus::Gefuellt, Z::Gefuellt, true),
        (KontoStatus::Offen, Z::Teilgefuellt, false),
        (KontoStatus::Storniert, Z::Storniert, false),
    ] {
        let t = Testfall::mit_papierkonto()?;
        let gebucht = if voll {
            t.genehmigung.auftrag().stueck
        } else {
            1
        };
        let gebuehr = Cent(100);
        let ausfuehrung = t.ausfuehrung("STORNO-RENNEN.01", gebucht, 1, Some(gebuehr))?;
        let rueckmeldung = t.antwort(status, vec![ausfuehrung])?;
        let mut fake = t.broker();
        fake.stelle_storno_bereit(&t.genehmigung, Ok(Some(rueckmeldung.clone())))?;
        let mut pilot = t.oeffnen()?;
        let ergebnis = pilot.starte_stornoprobe(&mut fake, &t.genehmigung, t.zeit);
        pruefe_buchung(&pilot, &t, zustand, gebucht, gebuehr)?;
        assert!(matches!(
            ergebnis,
            Err(Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt))
        ));
        drop(pilot);
        fake.pruefe_dauerhaftes_storno()?;
        let vorher = t.journaldateien()?;
        assert!(!String::from_utf8_lossy(&vorher.0).contains("storno-bestaetigt"));

        let mut pilot = t.oeffnen()?;
        fake.abgleichen = Ok(Some(rueckmeldung));
        assert!(matches!(
            pilot.abgleichen(&mut fake),
            Err(Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt))
        ));
        pruefe_buchung(&pilot, &t, zustand, gebucht, gebuehr)?;
        assert_eq!(
            pilot.stand().ibkr_praxisproben(KONTO),
            (StornoAusgefuehrt, Offen)
        );
        let zweite = t.probegenehmigung(t.zeit, 2_800, 1, None)?;
        assert!(pilot.starte_fuellprobe(&mut fake, &zweite, t.zeit).is_err());
        assert!(pilot.stand().auftrag(2).is_none());
        assert_eq!((fake.sendungen, fake.stornos), (1, 1));
        drop(pilot);
        assert_eq!(t.journaldateien()?, vorher);
    }
    Ok(())
}

#[test]
fn papiereroeffnung_bindet_konto_und_budget_einmalig() -> Result<(), String> {
    let t = Testfall::uninitialisiert()?;
    let gesamt = Cent(1_000_000);
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(journal.eroeffne_ibkr_papier("U12345", gesamt).is_err());
    assert!(journal.eroeffne_ibkr_papier(KONTO, Cent(99_999)).is_err());
    assert!(
        journal
            .anhaengen(Art::IbkrPapierStart, "DU12345;1000000")
            .is_err()
    );
    assert!(journal.eintraege().is_empty());
    assert!(journal.stand().toepfe().is_empty());

    vorbedingung(journal.eroeffne_ibkr_papier(KONTO, gesamt))?;
    assert_eq!(
        journal.eintraege(),
        &[(Art::IbkrPapierStart, "DU12345;1000000".into())]
    );
    assert!(
        journal
            .eroeffne_ibkr_papier(KONTO, Cent(1_100_000))
            .is_err()
    );
    let falscher_topf = vorbedingung(Topf::neu(TopfId::A, gesamt))?;
    assert!(journal.setze_topf(&falscher_topf).is_err());
    drop(journal);

    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert_eq!(journal.stand().startgeld_je_topf(TopfId::A), Some(START));
    assert_eq!(
        journal.stand().ibkr_papier_ueberschuss(KONTO),
        Ok(Cent(900_000))
    );
    assert!(journal.stand().ibkr_papier_ueberschuss("DU54321").is_err());
    assert!(journal.stand().ibkr_papier_ueberschuss("U12345").is_err());
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &t.genehmigung))?;
    assert!(journal.melde(1, &Meldung::Gesendet).is_err());
    drop(journal);

    let mut pilot = t.oeffnen()?;
    let mut broker = t.broker();
    assert_eq!(vorbedingung(pilot.abgleichen(&mut broker))?, Z::Verworfen);
    assert_eq!(broker.sendungen, 0);
    Ok(())
}

#[test]
fn papiereroeffnung_verweigert_legacy_journal_und_falschen_versandbeleg() -> Result<(), String> {
    let legacy = Testfall::altjournal()?;
    let mut journal = vorbedingung(Journal::oeffnen(&legacy.pfad))?;
    assert_eq!(
        journal.stand().ibkr_papier_ueberschuss(KONTO),
        Ok(Cent::NULL)
    );
    assert!(
        journal
            .eroeffne_ibkr_papier(KONTO, Cent(1_000_000))
            .is_err()
    );
    assert_eq!(journal.stand().startgeld_je_topf(TopfId::A), Some(START));

    drop(journal);
    let mut pilot = legacy.oeffnen()?;
    let mut broker = legacy.broker();
    assert!(matches!(
        pilot.starten(&mut broker, &legacy.genehmigung, legacy.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert_eq!(broker.vorpruefungen, 0);
    assert_eq!(broker.sendungen, 0);
    assert!(pilot.stand().auftrag(1).is_none());

    let falsch = Testfall::uninitialisiert()?;
    let mut journal = vorbedingung(Journal::oeffnen(&falsch.pfad))?;
    vorbedingung(journal.eroeffne_ibkr_papier("DU54321", Cent(1_000_000)))?;
    drop(journal);
    assert!(matches!(
        Papierpilot::oeffnen(&falsch.wurzel, KONTO),
        Err(Pilotfehler::Vorpruefung(_))
    ));

    let t = Testfall::uninitialisiert()?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    vorbedingung(journal.eroeffne_ibkr_papier(KONTO, START))?;
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &t.genehmigung))?;
    let vorgeschichte = journal.eintraege().to_vec();
    drop(journal);
    for konto in ["DU54321", "U12345"] {
        let versuch = format!(
            "versuch;1;{konto};{KONTRAKT};c1-000000000000000000000001;{}",
            t.zeit
        );
        let eintraege: Vec<_> = vorgeschichte
            .iter()
            .map(|(art, text)| (*art, text.as_str()))
            .chain([(Art::IbkrPilot, versuch.as_str())])
            .collect();
        setze_fixture(&t.pfad, &eintraege)?;
        assert!(matches!(
            Journal::oeffnen(&t.pfad),
            Err(depot_journal::JournalFehler::Halt(_))
        ));
    }
    Ok(())
}

#[test]
fn papierpilot_rechnet_mittel_und_ausfuehrung_mit_festem_ueberschuss_ab() -> Result<(), String> {
    let t = Testfall::uninitialisiert()?;
    let gesamt = Cent(1_000_000);
    let ueberschuss = Cent(900_000);
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    vorbedingung(journal.eroeffne_ibkr_papier(KONTO, gesamt))?;
    frischer_abgleich(&t.wurzel.join("daten"), &mut journal)?;
    drop(journal);

    let mut fake = t.broker();
    let mut pilot = t.oeffnen()?;
    fake.vorpruefung.auszug.bargeld = Cent(1_000_001);
    fake.vorpruefung.abgerechnet = Some(gesamt);
    fake.vorpruefung.verfuegbar = Some(gesamt);
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    fake.vorpruefung.auszug.bargeld = gesamt;
    fake.vorpruefung.verfuegbar = Some(Cent(900_001));
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    fake.vorpruefung.verfuegbar = Some(gesamt);
    fake.vorpruefung.abgerechnet = Some(Cent(900_001));
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert_eq!(fake.sendungen, 0);
    assert!(pilot.stand().auftraege().is_empty());

    fake.vorpruefung.abgerechnet = Some(gesamt);
    let ausfuehrung = t.ausfuehrung(
        "GEFUELLT.01",
        t.genehmigung.auftrag().stueck,
        1,
        Some(Cent(50)),
    )?;
    let mut brokerstand = t.antwort(KontoStatus::Gefuellt, vec![ausfuehrung])?;
    let journalbargeld = brokerstand.auszug.bargeld;
    let rohbestand = journalbargeld
        .checked_add(ueberschuss)
        .ok_or("Gesamtbargeld")?;
    brokerstand.auszug.bargeld = rohbestand;
    fake.schicken = Ok(brokerstand);
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Gefuellt
    );
    assert_eq!(fake.sendungen, 1);
    drop(pilot);

    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert_eq!(
        journal
            .stand()
            .toepfe()
            .get(&TopfId::A)
            .ok_or("Topf")?
            .bargeld(),
        journalbargeld
    );
    assert_eq!(
        journal.stand().ibkr_papier_ueberschuss(KONTO),
        Ok(ueberschuss)
    );
    let beleg = format!("abgleich;1;{ID};gefuellt;{};", rohbestand.0);
    assert!(
        journal
            .eintraege()
            .iter()
            .any(|(art, text)| *art == Art::IbkrPilot && text.starts_with(&beleg))
    );
    Ok(())
}

#[test]
fn dienstneustart_sperrt_bis_zum_eigenen_frischen_papierabgleich() -> Result<(), String> {
    use depot_journal::papierabgleich::{FEHLT, Papierabgleich, dienststart};
    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let papier = vorbedingung(depot_journal::bereich::Bereich::<
        depot_journal::bereich::Papier,
    >::laden(&daten))?;
    let pfad = t.pfad.with_file_name("abgleich-dienststart.txt");
    let vorhanden = vorbedingung(fs::read_to_string(&pfad))?;
    let tag = t.zeit.frankfurt_tag().ok_or("Tag")?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    {
        let mut lauf = Papierabgleich::beginne(&papier, &mut journal, tag)?;
        // Die Sitzung dauert über den Neustart hinweg.
        dienststart(&daten, &"2".repeat(64))?;
        vorbedingung(
            lauf.journal()
                .beobachte(tag, depot_kern::ibkr_papier::ABGLEICH_OK),
        )?;
        assert!(lauf.abschliessen().is_err());
    }
    drop(journal);
    let mut broker = t.broker();
    for beleg in [
        vorhanden.clone(),
        vorhanden.replace(&"1".repeat(64), &"2".repeat(64)),
        String::from("begonnen\n"),
    ] {
        vorbedingung(fs::write(&pfad, beleg))?;
        let mut pilot = t.oeffnen()?;
        assert!(
            matches!(pilot.starten(&mut broker, &t.genehmigung, t.zeit), Err(Pilotfehler::Vorpruefung(grund)) if grund == FEHLT)
        );
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
    }
    // Ein Abruf ohne abschließende Erfolgsbeobachtung zählt ebenfalls nicht.
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(
        Papierabgleich::beginne(&papier, &mut journal, tag)?
            .abschliessen()
            .is_err()
    );
    frischer_abgleich(&daten, &mut journal)?;
    drop(journal);
    // Echtgeld ist eingerichtet, sein Gateway bleibt abgeschaltet und hat keinen Beleg.
    let echt = vorbedingung(depot_journal::bereich::Bereich::<
        depot_journal::bereich::Echt,
    >::einrichten(&daten, "U54321"))?;
    assert_eq!(vorbedingung(echt.letzte_gatewayidentitaet())?, None);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    assert_eq!(broker.sendungen, 1);
    Ok(())
}

fn pruefe_wiederanlauf_nach_halt(t: &Testfall) -> Result<(), String> {
    use depot_journal::bereichshalt::{papier_angebot, papier_aufheben, pruefe};
    use depot_journal::papierabgleich::FEHLT;

    let daten = t.wurzel.join("daten");
    let angebot = papier_angebot(&daten, t.zeit)?.ok_or("Haltangebot fehlt")?;
    let mut broker = t.broker();
    broker.schicken = Ok(t.antwort(KontoStatus::Offen, Vec::new())?);
    assert!(papier_aufheben(&daten, "falscher Abdruck", t.zeit).is_err());
    assert!(pruefe(&daten, &daten).is_err());

    papier_aufheben(&daten, angebot.abdruck(), t.zeit)?;
    pruefe(&daten, &daten)?;
    {
        let mut pilot = t.oeffnen()?;
        let ergebnis = pilot.starten(&mut broker, &t.genehmigung, t.zeit);
        assert!(
            matches!(ergebnis, Err(Pilotfehler::Vorpruefung(grund)) if grund == FEHLT),
            "Der Abgleich vor dem Halt darf keinen Versand erlauben: {ergebnis:?}"
        );
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
    }
    {
        let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
        frischer_abgleich(&daten, &mut journal)?;
    }
    // Ein verspäteter zweiter Klick darf den inzwischen neu erbrachten Beleg nicht entwerten.
    assert!(papier_aufheben(&daten, angebot.abdruck(), t.zeit).is_err());
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut broker, &t.genehmigung, t.zeit))?,
        Z::Angenommen
    );
    assert_eq!(broker.sendungen, 1);
    Ok(())
}

#[test]
fn wiederanlauf_nach_papierhalt_verlangt_neuen_abgleich_vor_versand() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    depot_journal::bereichshalt::setzen(&t.wurzel.join("daten"))?;
    pruefe_wiederanlauf_nach_halt(&t)
}

#[test]
fn wiederanlauf_nach_nothalt_verlangt_neuen_abgleich_vor_versand() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    depot_journal::bereichshalt::nothalt(&t.wurzel.join("daten"))?;
    pruefe_wiederanlauf_nach_halt(&t)
}

#[test]
fn wiederanlauf_nach_kontoverwechslung_verlangt_neuen_abgleich_vor_versand() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    use depot_journal::bereichshalt::{probe_beginnen, probe_bestaetigen, pruefe_gatewaykonten};

    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let echt = vorbedingung(Bereich::<Echt>::einrichten(&daten, "U54321"))?;
    assert!(pruefe_gatewaykonten(&daten, 4002, &[echt.konto().into()]).is_err());
    for (port, konto) in [(4002, KONTO), (4001, echt.konto())] {
        let lauf = probe_beginnen(&daten, port)?.ok_or("Identitätsprobe fehlt")?;
        probe_bestaetigen(&daten, Some(&lauf), port, &[konto.into()], t.zeit)?;
    }
    pruefe_wiederanlauf_nach_halt(&t)
}

#[test]
fn wiederanlauf_nach_halt_verwirft_schon_laufenden_abgleich() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Papier};
    use depot_journal::bereichshalt::{papier_angebot, papier_aufheben, setzen};
    use depot_journal::papierabgleich::{FEHLT, Papierabgleich};

    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let papier = vorbedingung(Bereich::<Papier>::laden(&daten))?;
    let tag = t.zeit.frankfurt_tag().ok_or("Tag")?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    let mut lauf = Papierabgleich::beginne(&papier, &mut journal, tag)?;
    setzen(&daten)?;
    let angebot = papier_angebot(&daten, t.zeit)?.ok_or("Haltangebot fehlt")?;
    papier_aufheben(&daten, angebot.abdruck(), t.zeit)?;
    vorbedingung(
        lauf.journal()
            .beobachte(tag, depot_kern::ibkr_papier::ABGLEICH_OK),
    )?;
    assert_eq!(lauf.abschliessen(), Err(FEHLT.into()));
    drop(journal);

    let mut broker = t.broker();
    let mut pilot = t.oeffnen()?;
    assert!(matches!(pilot.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(grund)) if grund == FEHLT));
    assert_eq!(broker.sendungen, 0);
    drop(pilot);

    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    frischer_abgleich(&daten, &mut journal)?;
    drop(journal);
    broker.schicken = Ok(t.antwort(KontoStatus::Offen, Vec::new())?);
    assert_eq!(
        vorbedingung(t.oeffnen()?.starten(&mut broker, &t.genehmigung, t.zeit))?,
        Z::Angenommen
    );
    assert_eq!(broker.sendungen, 1);
    Ok(())
}

#[test]
fn wiederanlauf_nach_halt_verlorener_beleg_reaktiviert_alten_abgleich_nicht() -> Result<(), String>
{
    use depot_journal::bereichshalt::{papier_angebot, papier_aufheben, setzen};
    use depot_journal::papierabgleich::FEHLT;

    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    setzen(&daten)?;
    let angebot = papier_angebot(&daten, t.zeit)?.ok_or("Haltangebot fehlt")?;
    papier_aufheben(&daten, angebot.abdruck(), t.zeit)?;
    vorbedingung(fs::remove_file(daten.join("abgleich-nach-halt.txt")))?;
    assert!(depot_journal::papierabgleich::nach_halt_noetig(&daten));
    let mut broker = t.broker();
    let mut pilot = t.oeffnen()?;
    assert!(matches!(pilot.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(grund)) if grund == FEHLT));
    assert_eq!(broker.sendungen, 0);
    assert!(pilot.stand().auftrag(1).is_none());
    Ok(())
}

#[test]
fn wiederanlauf_nach_halt_bei_schreibfehler_bleibt_gesperrt() -> Result<(), String> {
    use depot_journal::bereichshalt::{papier_angebot, papier_aufheben, pruefe, setzen};

    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    setzen(&daten)?;
    let angebot = papier_angebot(&daten, t.zeit)?.ok_or("Haltangebot fehlt")?;
    let markierung = daten.join("abgleich-nach-halt.txt");
    vorbedingung(fs::create_dir(&markierung))?;
    assert!(papier_aufheben(&daten, angebot.abdruck(), t.zeit).is_err());
    assert!(pruefe(&daten, &daten).is_err());
    let mut broker = t.broker();
    assert!(matches!(
        t.oeffnen()?.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Bereichshalt(_))
    ));
    assert_eq!(broker.sendungen, 0);
    vorbedingung(fs::remove_dir(&markierung))?;
    pruefe_wiederanlauf_nach_halt(&t)
}

#[test]
fn gemeinsamer_kaufstatus_sperrt_vor_der_ibkr_reservierung() -> Result<(), String> {
    use depot_journal::papierkauf::{self, Kaufstatus, Sperrart};
    use depot_journal::{bereichshalt, kurssperre::KURSSPERRE};
    use depot_kern::ibkr_papier::ABGLEICH_HALT;

    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let datum = t.zeit.frankfurt_tag().ok_or("Tag")?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    vorbedingung(journal.beobachte(datum, ABGLEICH_HALT))?;
    drop(journal);
    vorbedingung(fs::write(daten.join("ki.halt"), "Kostensperre"))?;
    vorbedingung(fs::write(daten.join(KURSSPERRE), "Unplausibler Kurs"))?;
    bereichshalt::setzen(&daten)?;

    let pruefe = |art| -> Result<(), String> {
        let mut pilot = t.oeffnen()?;
        let Kaufstatus::Gesperrt(sperre) = papierkauf::status(
            &daten,
            Some(pilot.stand()),
            t.zeit,
            Some(depot_journal::jahresrahmen::Jahresrahmen::profil()),
        )
        .status
        else {
            return Err("Die Kaufentscheidung blendet die vorhandene Sperre aus.".into());
        };
        assert_eq!(sperre.art, art);
        let mut broker = t.broker();
        let ergebnis = pilot.starten(&mut broker, &t.genehmigung, t.zeit);
        assert!(matches!(
            ergebnis,
            Err(Pilotfehler::Bereichshalt(grund)
                | Pilotfehler::Journal(JournalFehler::Abgelehnt(grund))) if grund == sperre.grund
        ));
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
        Ok(())
    };
    pruefe(Sperrart::Bereichshalt)?;
    vorbedingung(fs::remove_file(daten.join("bereich.halt")))?;
    pruefe(Sperrart::Journalhalt)?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    frischer_abgleich(&daten, &mut journal)?;
    drop(journal);
    pruefe(Sperrart::Kurssperre)?;
    vorbedingung(fs::remove_file(daten.join(KURSSPERRE)))?;
    pruefe(Sperrart::KiHalt)?;
    Ok(())
}

#[test]
fn sendesitzung_prueft_port_und_einziges_gatewaykonto_vor_der_reservierung() -> Result<(), String> {
    use depot_journal::bereich::BereichFehler;
    for (port, konten, verriegelt) in [
        (4001, vec![KONTO], true),
        (4002, vec!["U12345"], true),
        (4002, vec![KONTO, "U12345"], true),
        (4002, vec!["DU54321"], false),
        (4002, vec![], false),
    ] {
        let t = Testfall::mit_papierkonto()?;
        let mut pilot = t.oeffnen()?;
        let mut broker = t.broker();
        broker.port = port;
        broker.gateway_konten = konten.into_iter().map(str::to_owned).collect();
        let ergebnis = pilot.starten(&mut broker, &t.genehmigung, t.zeit);
        if verriegelt {
            assert!(
                matches!(ergebnis, Err(Pilotfehler::Bereichshalt(grund)) if grund.contains("Kontoverwechslung"))
            );
        } else {
            assert!(matches!(
                ergebnis,
                Err(Pilotfehler::Bereich(BereichFehler::Gateway))
            ));
        }
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
        if verriegelt {
            let mut korrekt = t.broker();
            assert!(matches!(
                pilot.starten(&mut korrekt, &t.genehmigung, t.zeit),
                Err(Pilotfehler::Bereichshalt(grund)) if grund.contains("Kontoverwechslung")
            ));
            assert_eq!(korrekt.sendungen, 0);
        }
    }
    Ok(())
}

#[test]
fn kontowechsel_oder_halt_nach_reservierung_verwirft_ohne_versand() -> Result<(), String> {
    use depot_journal::bereich::BereichFehler;
    for erwartet in [BereichFehler::Gateway, BereichFehler::Halt] {
        let t = Testfall::mit_papierkonto()?;
        let mut pilot = t.oeffnen()?;
        let mut broker = t.broker();
        broker.wechsel = Some((
            2,
            if erwartet == BereichFehler::Gateway {
                Sitzungswechsel::Konto("DU54321".into())
            } else {
                Sitzungswechsel::Halt(t.wurzel.join("daten/bereich.halt"))
            },
        ));
        let ergebnis = pilot.starten(&mut broker, &t.genehmigung, t.zeit);
        if erwartet == BereichFehler::Gateway {
            assert!(matches!(
                ergebnis,
                Err(Pilotfehler::Bereich(BereichFehler::Gateway))
            ));
        } else {
            assert!(matches!(ergebnis, Err(Pilotfehler::Bereichshalt(_))));
        }
        assert_eq!(broker.sendungen, 0);
        assert_eq!(
            pilot.stand().auftrag(1).map(|a| a.zustand),
            Some(Z::Verworfen)
        );
        drop(pilot);
        assert_eq!(
            vorbedingung(t.oeffnen()?.abgleichen(&mut broker))?,
            Z::Verworfen
        );
        assert!(broker.gesucht.is_empty());
        assert_eq!(broker.sendungen, 0);
    }
    Ok(())
}

#[test]
fn nothalt_nach_dauerhaftem_versandvermerk_sperrt_den_transport_und_wiederholungen()
-> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut pilot = t.oeffnen()?;
    let mut broker = t.broker();
    broker.wechsel = Some((3, Sitzungswechsel::Halt(t.wurzel.join("daten/not-halt"))));
    assert!(matches!(
        pilot.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Bereichshalt(grund)) if grund.contains("Not-Halt")
    ));
    assert_eq!(broker.sendungen, 0);
    assert_eq!(
        pilot.stand().auftrag(1).map(|a| a.zustand),
        Some(Z::Gesendet)
    );
    drop(pilot);

    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.abgleichen(&mut broker),
        Err(Pilotfehler::Halt(Haltgrund::KeinEindeutigerAuftrag))
    ));
    assert!(pilot.starten(&mut broker, &t.genehmigung, t.zeit).is_err());
    assert_eq!(broker.gesucht.len(), 1);
    assert_eq!(broker.sendungen, 0);
    Ok(())
}

#[test]
fn der_offene_pilot_liest_kontobeleg_halt_und_programmstand_fuer_jeden_versuch_neu()
-> Result<(), String> {
    use depot_journal::bereich::BereichFehler;
    let t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let mut pilot = t.oeffnen()?;
    let mut broker = t.broker();
    let ordner = format!("programm/{}", BAUM.get(..16).ok_or("Standzeiger")?);
    let relativ = format!("{ordner}/stand.txt");
    let standpfad = relativ.as_str();
    let stand = depot_journal::programmbeleg::lies(
        &vorbedingung(fs::read_to_string(daten.join(standpfad)))?,
        daten.join(ordner),
    )?;
    // Nur die Auftragsstelle weicht ab. Ein gleiches anderes Programm belegt den Versand nicht.
    let mut falsch = stand.clone();
    let (_, hash) = falsch
        .abdruecke
        .iter_mut()
        .find(|(programm, _)| programm == "depot_auftrag")
        .ok_or("Auftragsstelle fehlt")?;
    *hash = "0".repeat(64);
    let falscher_stand = falsch.als_text();
    let mut alt = stand;
    alt.abdruecke
        .retain(|(programm, _)| programm != "depot_auftrag");
    let alter_stand = alt.als_text();
    for (pfad, neu, erwartet) in [
        (
            "ibkr-papierkonto.txt",
            Some("DU54321"),
            BereichFehler::FremdesKonto,
        ),
        ("ibkr-papierkonto.txt", None, BereichFehler::Kontobeleg),
        (
            "geprueft.txt",
            Some("geprueft-v1;fremd\n"),
            BereichFehler::Programmstand,
        ),
        (
            "programm/aktuell.txt",
            Some("../fremd\n"),
            BereichFehler::Programmstand,
        ),
        (
            standpfad,
            Some(falscher_stand.as_str()),
            BereichFehler::Programmstand,
        ),
        (
            standpfad,
            Some(alter_stand.as_str()),
            BereichFehler::Programmstand,
        ),
        (standpfad, None, BereichFehler::Programmstand),
    ] {
        let pfad = daten.join(pfad);
        let alt = vorbedingung(fs::read(&pfad))?;
        match neu {
            Some(text) => vorbedingung(fs::write(&pfad, text))?,
            None => vorbedingung(fs::remove_file(&pfad))?,
        }
        assert!(matches!(
            pilot.starten(&mut broker, &t.genehmigung, t.zeit),
            Err(Pilotfehler::Bereich(grund)) if grund == erwartet
        ));
        vorbedingung(fs::write(pfad, alt))?;
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
    }
    for halt in ["bereich.halt", "not-halt", "HALT"] {
        let pfad = daten.join(halt);
        vorbedingung(fs::write(&pfad, []))?;
        assert!(pilot.starten(&mut broker, &t.genehmigung, t.zeit).is_err());
        assert_eq!(broker.sendungen, 0);
        assert!(pilot.stand().auftrag(1).is_none());
        vorbedingung(fs::remove_file(pfad))?;
    }
    assert!(matches!(
        pilot.starten(&mut broker, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    assert_eq!(broker.sendungen, 1);
    Ok(())
}

#[test]
fn uhr_nach_vorpruefung_bestimmt_den_dauerhaften_versuchszeitpunkt() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let abruf =
        Zeitpunkt::aus_sekunden(t.zeit.sekunden().saturating_add(10)).ok_or("Kursabrufzeit")?;
    let mut zeiten = [t.zeit, abruf, abruf].into_iter();
    let mut broker = t.broker();
    broker.vorpruefung.kontrakt.abruf = abruf;
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe_mit_uhr(&mut broker, &t.genehmigung, || zeiten.next()),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    assert_eq!(broker.sendungen, 1);
    let versuch = pilot
        .stand()
        .pilotabfrage(KONTO)?
        .ok_or("Versandversuch fehlt")?;
    assert_eq!(versuch.versuch, abruf);
    Ok(())
}

#[test]
fn handelsschluss_vor_transport_sperrt_trotz_dauerhaftem_versuchsvermerk() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let tag = t.zeit.frankfurt_tag().ok_or("Frankfurter Handelstag")?;
    let schluss = depot_kern::Boerse::Xetra
        .schluss(tag)
        .ok_or("Handelsschluss")?;
    let davor = Zeitpunkt::aus_sekunden(schluss.sekunden().saturating_sub(1))
        .ok_or("Zeitpunkt vor Handelsschluss")?;
    let mut zeiten = [davor, davor, schluss].into_iter();
    let mut broker = t.broker();
    broker.vorpruefung.kontrakt.abruf = davor;
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starte_stornoprobe_mit_uhr(&mut broker, &t.genehmigung, || zeiten.next()),
        Err(Pilotfehler::Halt(Haltgrund::Unvollstaendig))
    ));
    assert_eq!(broker.sendungen, 0);
    assert!(pilot.stand().pilotabfrage(KONTO)?.is_some());
    assert!(matches!(
        pilot.verwerfe_unversendete_reservierung(),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    Ok(())
}

#[test]
fn vorpruefung_sperrt_ungeeignete_papierkonto_und_kontrakt_belege() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let baseline = vorbedingung(fs::read(&t.pfad))?;
    let faelle: [fn(&mut Vorpruefung); 15] = [
        |n| n.konto = "DU54321".into(),
        |n| n.papier = false,
        |n| n.abgerechnet = n.auszug.bargeld.checked_add(Cent(1)),
        |n| n.waehrung = "USD".into(),
        |n| n.tarif = "Fixed".into(),
        |n| n.aktien_etf_rechte = false,
        |n| n.verfuegbar = Some(Cent(1)),
        |n| n.abgerechnet = None,
        |n| {
            n.auszug.offene.insert(8);
        },
        |n| n.kontrakt.id = 0,
        |n| n.kontrakt.fortlaufender_handel = false,
        |n| n.kontrakt.waehrung = "USD".into(),
        |n| n.kontrakt.brief = Preis::aus_fein(60_000_000),
        |n| n.kontrakt.vortagesschluss = Preis::aus_fein(30_000_000),
        |n| n.kontrakt.letzter_kurs = Preis::aus_fein(60_000_000),
    ];
    for veraendere in faelle {
        let mut broker = t.broker();
        veraendere(&mut broker.vorpruefung);
        let mut p = t.oeffnen()?;
        assert!(matches!(
            p.starten(&mut broker, &t.genehmigung, t.zeit),
            Err(Pilotfehler::Vorpruefung(_))
        ));
        assert_eq!(broker.sendungen, 0);
        drop(p);
        assert_eq!(vorbedingung(fs::read(&t.pfad))?, baseline);
    }
    let mut broker = t.broker();
    let mut p = t.oeffnen()?;
    let topf = p.stand().toepfe().get(&TopfId::A).cloned().ok_or("Topf")?;
    for gewicht in [1_500, 3_900] {
        let genehmigung = genehmigung(
            &t.genehmigung.auftrag().isin,
            t.zeit,
            &topf,
            gewicht,
            0,
            None,
        )?;
        assert_ne!(genehmigung.auftrag().stueck, t.genehmigung.auftrag().stueck);
        assert!(matches!(
            p.starten(&mut broker, &genehmigung, t.zeit),
            Err(Pilotfehler::Vorpruefung(_))
        ));
    }
    assert_eq!(broker.sendungen, 0);
    let samstag = Datum::neu(2026, 12, 5).ok_or("Tag")?;
    let samstag_vormittag = Zeitpunkt::frankfurt(samstag, 10, 0, 0).ok_or("Zeit")?;
    broker.vorpruefung.kontrakt.abruf = samstag_vormittag;
    assert!(matches!(
        p.starten(&mut broker, &t.genehmigung, samstag_vormittag),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert_eq!(broker.sendungen, 0);
    drop(p);
    assert_eq!(vorbedingung(fs::read(&t.pfad))?, baseline);
    Ok(())
}

#[test]
fn verbindungsverlust_klaert_offen_gefuellt_und_unbekannt_ohne_neuversand() -> Result<(), String> {
    for ziel in [Some(KontoStatus::Offen), Some(KontoStatus::Gefuellt), None] {
        let t = Testfall::mit_papierkonto()?;
        let mut fake = t.broker();
        {
            let mut p = t.oeffnen()?;
            assert_eq!(p.stand().pilotabfrage(KONTO), Ok(None));
            assert!(matches!(
                p.starten(&mut fake, &t.genehmigung, t.zeit),
                Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
            ));
            assert_eq!(fake.sendungen, 1);
        }
        fake.pruefe_dauerhaften_versand()?;
        let mut p = t.oeffnen()?;
        assert_eq!(p.stand().auftrag(1).ok_or("Auftrag")?.zustand, Z::Unbekannt);
        assert!(p.stand().pilotabfrage("DU54321").is_err());
        assert!(p.stand().pilotabfrage("U12345").is_err());
        let abfrage = Pilotabfrage {
            nr: 1,
            referenz: fake.referenz.clone(),
            versuch: t.zeit,
            broker_id: None,
            kontrakt: KONTRAKT,
            stueck: t.genehmigung.auftrag().stueck,
            limit: t.genehmigung.auftrag().limit,
        };
        assert_eq!(p.stand().pilotabfrage(KONTO), Ok(Some(abfrage.clone())));
        let ergebnis = match ziel {
            Some(KontoStatus::Offen) => (
                Some(t.antwort(KontoStatus::Offen, Vec::new())?),
                Some(Z::Angenommen),
            ),
            Some(KontoStatus::Gefuellt) => {
                let stueck = t.genehmigung.auftrag().stueck;
                let aus = t.ausfuehrung("F1.01", stueck, 3, Some(Cent(150)))?;
                (
                    Some(t.antwort(KontoStatus::Gefuellt, vec![aus])?),
                    Some(Z::Gefuellt),
                )
            }
            _ => (None, None),
        };
        fake.abgleichen = Ok(ergebnis.0);
        let abgleich = p.abgleichen(&mut fake);
        if let Some(z) = ergebnis.1 {
            assert_eq!(vorbedingung(abgleich)?, z);
            assert_eq!(
                p.stand().pilotabfrage(KONTO),
                Ok(Some(Pilotabfrage {
                    broker_id: Some(ID),
                    ..abfrage
                }))
            );
            drop(p);
            pruefe_wiederholten_abgleich(&t, &mut fake, z)?;
        } else {
            assert!(matches!(
                abgleich,
                Err(Pilotfehler::Halt(Haltgrund::KeinEindeutigerAuftrag))
            ));
        }
        assert_eq!(fake.gesucht.first(), Some(&fake.suche_erwartet(None)));
        assert_eq!(fake.sendungen, 1);
    }
    Ok(())
}

#[test]
fn teilfuellung_wartet_auf_provision_und_bucht_doppelte_belege_nur_einmal() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let tag = t.zeit.frankfurt_tag().ok_or("Tag")?;
    let folgejahr = Datum::neu(2027, 1, 1).ok_or("Folgejahr")?;
    let jahresbudget = i128::from(LANGFRIST.handelsbudget_jahr_ohne_erstkauf.0);
    let budget_mit_reserve = jahresbudget - i128::from(LANGFRIST.ordergebuehr_max.0);
    let orderlimit = LANGFRIST.orders_je_jahr_max_ohne_erstkauf;
    let mut fake = t.broker();
    let offen = t.ausfuehrung("F1.01", 2, 28_800, None)?;
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, vec![offen.clone()])?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(pilot.stand().langfrist_orders_rest(tag), Some(orderlimit));
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, tag),
        jahresbudget
    );
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::GebuehrAusstehend))
    ));
    assert!(
        pilot
            .stand()
            .auftrag(1)
            .ok_or("Auftrag")?
            .ausfuehrungen
            .is_empty()
    );
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, tag),
        budget_mit_reserve
    );
    assert_eq!(
        pilot.stand().langfrist_orders_rest(tag),
        Some(orderlimit - 1)
    );
    drop(pilot);

    let mut pilot = t.oeffnen()?;
    assert_eq!(
        pilot.stand().langfrist_orders_rest(tag),
        Some(orderlimit - 1)
    );
    let erste = Ausfuehrungsnachweis {
        gebuehr: Some(Cent(100)),
        ..offen
    };
    let mut teil = t.antwort(KontoStatus::Offen, vec![erste.clone()])?;
    teil.ausfuehrungen.push(erste.clone());
    fake.abgleichen = Ok(Some(teil));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Teilgefuellt);
    assert_eq!(fake.gesucht.last(), Some(&fake.suche_erwartet(Some(ID))));
    let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
    assert_eq!(lage.gefuellt(), 2);
    assert_eq!(lage.ausfuehrungen.len(), 1);
    assert!(lage.ausfuehrungen.iter().all(|aus| aus.kurszeit.is_none()));
    let rest = t
        .genehmigung
        .auftrag()
        .stueck
        .checked_sub(2)
        .ok_or("Restmenge")?;
    assert_eq!(lage.offen_stueck(), rest);
    assert_eq!(pilot.stand().langfrist_orders_rest(tag), Some(orderlimit));
    drop(pilot);

    let zweite = t.ausfuehrung("F2.01", rest, 28_700, Some(Cent(100)))?;
    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Gefuellt, vec![zweite, erste])?));
    let mut pilot = t.oeffnen()?;
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Gefuellt);
    let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
    assert_eq!(lage.gefuellt(), t.genehmigung.auftrag().stueck);
    assert_eq!(lage.ausfuehrungen.len(), 2);
    assert!(
        lage.ausfuehrungen
            .iter()
            .all(|aus| aus.gebuehr == Cent(100))
    );
    assert!(pilot.stand().abrechnungen().is_empty());
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, tag),
        budget_mit_reserve
    );
    assert_eq!(
        pilot.stand().handelsbudget_rest(TopfId::A, folgejahr),
        jahresbudget
    );
    assert_eq!(pilot.stand().langfrist_orders_rest(tag), Some(orderlimit));
    drop(pilot);
    pruefe_wiederholten_abgleich(&t, &mut fake, Z::Gefuellt)?;
    let pilot = t.oeffnen()?;
    assert_eq!(pilot.stand().langfrist_orders_rest(tag), Some(orderlimit));
    Ok(())
}

fn pruefe_buchung(
    pilot: &Papierpilot,
    test: &Testfall,
    zustand: Z,
    gebucht: u64,
    gebuehr: Cent,
) -> Result<(), String> {
    let stand = pilot.stand();
    let lage = stand.auftrag(1).ok_or("Pilotauftrag fehlt")?;
    let topf = stand
        .toepfe()
        .get(&TopfId::A)
        .ok_or("Langfristtopf fehlt")?;
    let auftrag = test.genehmigung.auftrag();
    let bezahlt = KURS
        .mal_stueck(gebucht)
        .and_then(|kosten| kosten.checked_add(gebuehr))
        .ok_or("Gebuchter Betrag")?;
    let bargeld = START.checked_sub(bezahlt).ok_or("Bargeld")?;
    let rest = if zustand.offen() {
        auftrag.stueck.checked_sub(gebucht).ok_or("Restmenge")?
    } else {
        0
    };
    let grenzen = Grenzen::standard();
    let ausstiegsreserve = if zustand.offen() || gebucht > 0 {
        LANGFRIST.ordergebuehr_max
    } else {
        Cent::NULL
    };
    let kaufdeckung = if rest == 0 {
        bargeld
    } else {
        let restvolumen = auftrag.limit.mal_stueck(rest).ok_or("Restvolumen")?;
        let restgebuehr = grenzen.gebuehren().fuer(restvolumen).ok_or("Restgebühr")?;
        bargeld
            .checked_sub(restvolumen)
            .and_then(|wert| wert.checked_sub(restgebuehr))
            .ok_or("Verfügbares Bargeld")?
    };
    let frei = kaufdeckung
        .checked_sub(ausstiegsreserve)
        .ok_or("Bargeld nach Ausstiegsreserve")?;
    assert_eq!(lage.zustand, zustand);
    assert_eq!(lage.gefuellt(), gebucht);
    assert_eq!(lage.offen_stueck(), rest);
    assert_eq!(lage.ausfuehrungen.len(), usize::from(gebucht > 0));
    assert_eq!(topf.stueck(&auftrag.isin), gebucht);
    assert_eq!(topf.bargeld(), bargeld);
    assert_eq!(stand.ausstiegsreserve(1), Some(ausstiegsreserve));
    assert_eq!(
        depot_journal::verfuegbar(&grenzen, stand, TopfId::A),
        Some(frei)
    );
    Ok(())
}

fn pruefe_wiederholten_abgleich(
    test: &Testfall,
    fake: &mut Fake,
    zustand: Z,
) -> Result<(), String> {
    let journal = vorbedingung(fs::read(&test.pfad))?;
    let vermerk = test.pfad.with_extension("vermerk");
    let bestaetigung = vorbedingung(fs::read(&vermerk))?;
    let mut pilot = test.oeffnen()?;
    let stand = pilot.stand().clone();
    assert_eq!(vorbedingung(pilot.abgleichen(fake))?, zustand);
    assert_eq!(pilot.stand(), &stand);
    drop(pilot);
    assert_eq!(vorbedingung(fs::read(&test.pfad))?, journal);
    assert_eq!(vorbedingung(fs::read(&vermerk))?, bestaetigung);
    assert_eq!(fake.gesucht.last(), Some(&fake.suche_erwartet(Some(ID))));
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn storno_nach_teilfuellung_gibt_nur_den_rest_frei() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let gebuehr = Cent(100);
    let teil = t.ausfuehrung("F1.01", 2, 1, Some(gebuehr))?;
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, vec![teil.clone()])?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Teilgefuellt
    );
    pruefe_buchung(&pilot, &t, Z::Teilgefuellt, 2, gebuehr)?;

    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Storniert, vec![teil])?));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Storniert);
    pruefe_buchung(&pilot, &t, Z::Storniert, 2, gebuehr)?;
    drop(pilot);
    pruefe_wiederholten_abgleich(&t, &mut fake, Z::Storniert)
}

#[test]
fn verfall_ohne_fuellung_gibt_die_ganze_reservierung_frei() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, Vec::new())?);
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Angenommen
    );
    pruefe_buchung(&pilot, &t, Z::Angenommen, 0, Cent::NULL)?;

    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Verfallen, Vec::new())?));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Verfallen);
    pruefe_buchung(&pilot, &t, Z::Verfallen, 0, Cent::NULL)?;
    drop(pilot);
    pruefe_wiederholten_abgleich(&t, &mut fake, Z::Verfallen)
}

#[test]
fn direkte_ablehnung_nach_versand_gibt_reservierung_ohne_buchung_frei() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let ablehnung = t.antwort(KontoStatus::Abgelehnt, Vec::new())?;
    fake.schicken = Ok(ablehnung.clone());
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Abgelehnt
    );
    pruefe_buchung(&pilot, &t, Z::Abgelehnt, 0, Cent::NULL)?;
    drop(pilot);

    fake.pruefe_dauerhaften_versand()?;
    fake.abgleichen = Ok(Some(ablehnung));
    pruefe_wiederholten_abgleich(&t, &mut fake, Z::Abgelehnt)
}

#[test]
fn spaete_korrektur_haelt_ohne_zweite_buchung() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let aus = t.ausfuehrung("F1.01", 2, 1, Some(Cent(100)))?;
    let bericht = t.antwort(KontoStatus::Offen, vec![aus.clone()])?;
    fake.schicken = Ok(bericht.clone());
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &t.genehmigung, t.zeit))?,
        Z::Teilgefuellt
    );
    let vorher = pilot.stand().toepfe().clone();
    let korrektur = Ausfuehrungsnachweis {
        gebuehr: Some(Cent(105)),
        ..aus
    };
    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Offen, vec![korrektur])?));
    assert!(matches!(
        pilot.abgleichen(&mut fake),
        Err(Pilotfehler::Halt(Haltgrund::Korrektur))
    ));
    drop(pilot);
    let mut pilot = t.oeffnen()?;
    fake.abgleichen = Ok(Some(bericht));
    assert!(matches!(
        pilot.abgleichen(&mut fake),
        Err(Pilotfehler::Halt(Haltgrund::Korrektur))
    ));
    assert_eq!(pilot.stand().toepfe(), &vorher);
    assert_eq!(
        pilot
            .stand()
            .auftrag(1)
            .ok_or("Auftrag")?
            .ausfuehrungen
            .len(),
        1
    );
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn ausfuehrung_und_korrektur_im_selben_abruf_buchen_nichts() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let erstfassung = t.ausfuehrung("F1.01", 2, 1, Some(Cent(100)))?;
    let korrektur = t.ausfuehrung("F1.02", 1, 1, Some(Cent(100)))?;
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, vec![erstfassung, korrektur])?);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::Korrektur))
    ));
    let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
    assert!(lage.ausfuehrungen.is_empty());
    Ok(())
}

#[test]
fn fremder_versuch_erhaelt_keine_brokerbindung() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let mut anderer = t.antwort(KontoStatus::Offen, Vec::new())?;
    anderer.referenz = "c1-000000000000000000000012".into();
    fake.schicken = Ok(anderer);
    {
        let mut pilot = t.oeffnen()?;
        assert!(matches!(
            pilot.starten(&mut fake, &t.genehmigung, t.zeit),
            Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
        ));
        let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
        assert_eq!(lage.zustand, Z::Unbekannt);
    }
    let journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(
        journal
            .eintraege()
            .iter()
            .all(|(art, text)| *art != Art::IbkrPilot || !text.starts_with("kennung;"))
    );
    Ok(())
}

#[test]
fn fehlerhafter_mehrausfuehrungsbeleg_bucht_nichts() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let erste = t.ausfuehrung("F1.01", 2, 1, Some(Cent(100)))?;
    let mut zweite = t.ausfuehrung("F2.01", 1, 2, Some(Cent(100)))?;
    zweite.kurs = Cent(9_000);
    fake.schicken = Ok(t.antwort(KontoStatus::Offen, vec![erste, zweite])?);
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
    ));
    let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
    assert_eq!(lage.zustand, Z::Unbekannt);
    assert!(lage.ausfuehrungen.is_empty());
    assert_eq!(
        pilot
            .stand()
            .toepfe()
            .get(&TopfId::A)
            .ok_or("Topf")?
            .bargeld(),
        START
    );
    Ok(())
}

fn setze_fixture(pfad: &std::path::Path, eintraege: &[(Art, &str)]) -> Result<(), String> {
    let bytes = depot_journal::inhalt_fuer(eintraege);
    let vermerk = depot_journal::vermerk_fuer(&bytes, 0).ok_or("Fixture-Vermerk fehlt")?;
    vorbedingung(fs::write(pfad, bytes))?;
    vorbedingung(fs::write(pfad.with_extension("vermerk"), vermerk))
}

#[test]
fn wiederanlauf_vor_und_nach_versandbeleg_und_wiederlesen() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let mut fake = t.broker();
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    assert!(journal.anhaengen(Art::IbkrPilot, "kennung;1;4711").is_err());
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &t.genehmigung))?;
    let vorgeschichte = journal.eintraege().to_vec();
    drop(journal);

    let mut pilot = t.oeffnen()?;
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Altauftrag")?.zustand,
        Z::Reserviert
    );
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Verworfen);
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Verworfen);
    assert_eq!(
        depot_journal::verfuegbar(&Grenzen::standard(), pilot.stand(), TopfId::A),
        Some(START)
    );
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(fake.gesucht.is_empty());
    assert_eq!(fake.sendungen, 0);
    drop(pilot);

    // Gültig versiegelt bis zur belegten Absicht, aber Abbruch ohne gebuchte Antwort.
    let mut eintraege: Vec<_> = vorgeschichte
        .iter()
        .map(|(art, text)| (*art, text.as_str()))
        .collect();
    let versuch = format!(
        "versuch;1;{KONTO};{KONTRAKT};c1-000000000000000000000001;{}",
        t.zeit
    );
    eintraege.push((Art::IbkrPilot, &versuch));
    setze_fixture(&t.pfad, &eintraege)?;
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Auftrag")?.zustand,
        Z::Gesendet
    );
    fake.abgleichen = Ok(Some(t.antwort(KontoStatus::Offen, Vec::new())?));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Angenommen);
    assert_eq!(fake.sendungen, 0);
    drop(pilot);

    // Andere Kennung bei gültiger Hash-Kette. Beim Lesen gelten dieselben Belegregeln.
    eintraege.push((Art::IbkrPilot, "kennung;1;4711;"));
    eintraege.push((Art::IbkrPilot, "abgleich;1;4712;offen;100000;0;"));
    setze_fixture(&t.pfad, &eintraege)?;
    assert!(matches!(
        Journal::oeffnen(&t.pfad),
        Err(depot_journal::JournalFehler::Halt(_))
    ));
    Ok(())
}

#[test]
fn bestaetigter_wiederanlauf_schreibt_nur_mit_vollstaendigem_beleg() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let bereich = t.papierbereich()?;
    let mut fake = t.broker();
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    let stand = pilot.stand().clone();
    drop(pilot);
    let vorher = t.journaldateien()?;
    let rest = t
        .genehmigung
        .auftrag()
        .stueck
        .checked_sub(1)
        .ok_or("Restmenge")?;
    let erste = t.ausfuehrung("F1.01", 1, 1, Some(Cent(100)))?;
    let zweite = t.ausfuehrung("F2.01", rest, 2, Some(Cent(100)))?;
    let beleg = Fake::fuelle_referenz(
        t.antwort(KontoStatus::Gefuellt, vec![erste, zweite])?,
        &fake.referenz,
    );
    let mut fehlt = beleg.clone();
    fehlt
        .ausfuehrungen
        .last_mut()
        .ok_or("Zweite Ausführung")?
        .gebuehr = None;
    let mut fremd = beleg.clone();
    fremd.konto = "DU54321".into();
    let mut saldo = beleg.clone();
    saldo.auszug.bargeld = saldo.auszug.bargeld.checked_add(Cent(1)).ok_or("Saldo")?;
    let mut korrektur = beleg.clone();
    korrektur.korrektur = true;
    for (order, grund) in [
        (fehlt, Haltgrund::GebuehrAusstehend),
        (fremd, Haltgrund::Widerspruch),
        (saldo, Haltgrund::Widerspruch),
        (korrektur, Haltgrund::Korrektur),
    ] {
        let mut pilot = t.oeffnen()?;
        assert!(matches!(
            pilot.bestaetige_wiederanlauf(&bereich, order),
            Err(Pilotfehler::Halt(erhalten)) if erhalten == grund
        ));
        assert_eq!(pilot.stand(), &stand);
        drop(pilot);
        assert_eq!(t.journaldateien()?, vorher);
    }
    let mut pilot = t.oeffnen()?;
    vorbedingung(Bereich::<Papier>::einrichten(bereich.daten(), "DU54321"))?;
    assert!(matches!(
        pilot.bestaetige_wiederanlauf(&bereich, beleg),
        Err(Pilotfehler::Bereich(BereichFehler::FremdesKonto))
    ));
    assert_eq!(pilot.stand(), &stand);
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn bestaetigter_wiederanlauf_bucht_zwei_ausfuehrungen_ueber_neustart_nur_einmal()
-> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let bereich = t.papierbereich()?;
    let mut fake = t.broker();
    let mut pilot = t.oeffnen()?;
    assert!(matches!(
        pilot.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    let stueck = t.genehmigung.auftrag().stueck;
    let rest = stueck.checked_sub(1).ok_or("Restmenge")?;
    let erste = t.ausfuehrung("F1.01", 1, 1, Some(Cent(100)))?;
    let mut teil = Fake::fuelle_referenz(
        t.antwort(KontoStatus::Offen, vec![erste.clone()])?,
        &fake.referenz,
    );
    teil.angelegt = Some(t.zeit);
    assert_eq!(
        vorbedingung(pilot.bestaetige_wiederanlauf(&bereich, teil))?,
        Z::Teilgefuellt
    );
    pruefe_buchung(&pilot, &t, Z::Teilgefuellt, 1, Cent(100))?;
    drop(pilot);

    let zweite = t.ausfuehrung("F2.01", rest, 2, Some(Cent(100)))?;
    let voll = Fake::fuelle_referenz(
        t.antwort(KontoStatus::Gefuellt, vec![zweite, erste])?,
        &fake.referenz,
    );
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.bestaetige_wiederanlauf(&bereich, voll.clone()))?,
        Z::Gefuellt
    );
    let lage = pilot.stand().auftrag(1).ok_or("Auftrag")?;
    assert_eq!(lage.gefuellt(), stueck);
    assert_eq!(lage.ausfuehrungen.len(), 2);
    let stand = pilot.stand().clone();
    drop(pilot);

    let vorher = t.journaldateien()?;
    let mut pilot = t.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.bestaetige_wiederanlauf(&bereich, voll))?,
        Z::Gefuellt
    );
    assert_eq!(pilot.stand(), &stand);
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn unbelegtes_storno_im_wiederanlauf_gibt_die_fuellprobe_nicht_frei() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let bereich = t.papierbereich()?;
    let mut fake = t.broker();
    let mut pilot = t.oeffnen()?;
    let stornoprobe = t.probegenehmigung(t.zeit, 2_800, 0, Some(10))?;
    assert!(matches!(
        pilot.starte_stornoprobe(&mut fake, &stornoprobe, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    drop(pilot);
    let vorher = t.journaldateien()?;
    let mut pilot = t.oeffnen()?;
    let ungeklaert = Fake::fuelle_referenz(
        Testfall::antwort_fuer(&stornoprobe, ID, KontoStatus::Storniert, Vec::new())?,
        &fake.referenz,
    );
    let mut fremd = ungeklaert.clone();
    fremd.referenz = "c1-000000000000000000000099".into();
    assert!(matches!(
        pilot.bestaetige_wiederanlauf(&bereich, fremd),
        Err(Pilotfehler::Halt(Haltgrund::Widerspruch))
    ));
    assert!(matches!(
        pilot.bestaetige_wiederanlauf(&bereich, ungeklaert),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert_eq!(
        pilot.stand().auftrag(1).ok_or("Auftrag")?.zustand,
        Z::Unbekannt
    );
    let fuellprobe = t.probegenehmigung(t.zeit, 2_800, 1, Some(10))?;
    assert!(matches!(
        pilot.starte_fuellprobe(&mut fake, &fuellprobe, t.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(pilot.stand().auftrag(2).is_none());
    drop(pilot);
    assert_eq!(t.journaldateien()?, vorher);
    assert_eq!(fake.sendungen, 1);
    Ok(())
}

#[test]
fn vor_pilot_belegte_alte_zustaende_bleiben_lesbar() -> Result<(), String> {
    let t = Testfall::altjournal()?;
    let mut journal = vorbedingung(Journal::oeffnen(&t.pfad))?;
    vorbedingung(journal.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &t.genehmigung))?;
    vorbedingung(journal.melde(1, &Meldung::Gesendet))?;
    vorbedingung(journal.melde(1, &Meldung::Angenommen))?;
    let alt = journal.stand().clone();
    drop(journal);
    let mut pilot = t.oeffnen()?;
    assert_eq!(pilot.stand(), &alt);
    let mut fake = t.broker();
    assert!(matches!(
        pilot.abgleichen(&mut fake),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(fake.gesucht.is_empty());
    Ok(())
}

fn abnahmeprogramm(t: &Testfall) -> Result<(), String> {
    let daten = t.wurzel.join("daten");
    let name = BAUM.get(..16).ok_or("Standzeiger")?;
    let programm = daten.join("programm").join(name).join(format!(
        "{}{}",
        depot_journal::programmbeleg::AUFTRAGSPROGRAMM,
        std::env::consts::EXE_SUFFIX
    ));
    vorbedingung(fs::copy(vorbedingung(std::env::current_exe())?, &programm))?;
    vorbedingung(fs::create_dir(t.wurzel.join("kodex")))?;
    vorbedingung(fs::write(
        t.wurzel.join("kodex/festschreibung.txt"),
        "Grenzen\n",
    ))?;
    Ok(())
}

#[test]
fn erstfreigabe_braucht_beide_proben_und_spaeteren_abschluss() -> Result<(), String> {
    use depot_journal::{
        bereich::Echt,
        freigaben::{abnahme, erstfreigabe},
        ibkr_auftrag::Papierschritt,
        ibkr_kontobestaetigung::{Kontomerkmale, speichern},
    };
    let mut t = Testfall::mit_papierkonto()?;
    let daten = t.wurzel.join("daten");
    let tag = t.zeit.frankfurt_tag().ok_or("Tag")?;
    let isin = vorbedingung(Isin::neu(LANGFRIST.etf_isin))?;
    t.genehmigung = depot_regelwerk::papierprobe::genehmige_papierprobe(&isin, 5, KURS, 0)
        .ok_or("EUNL-Probe")?;
    speichern(
        &t.papierbereich()?,
        tag,
        Kontomerkmale {
            eur: true,
            tiered: true,
            aktien_etf_rechte: true,
        },
    )?;
    let b = vorbedingung(Bereich::<Echt>::einrichten(&daten, "U12345"))?;
    vorbedingung(b.setze_leseautomatik(true))?;
    vorbedingung(b.belege_gatewaykontoart(t.zeit, Some("CASH")))?;
    let pfad = b.daten().join("journal.txt");
    vorbedingung(Journal::einrichten(&pfad))?;
    let mut j = vorbedingung(Journal::oeffnen(&pfad))?;
    vorbedingung(j.setze_topf(&vorbedingung(Topf::neu(TopfId::A, START))?))?;
    let hash = depot_kern::abdruck::sha256_hex(b.konto().as_bytes());
    vorbedingung(j.beobachte(tag, &format!("echt-start-v1;{hash};0")))?;
    drop(j);
    assert!(abnahme::journal_bereit(&b));
    let commit = "d94190a5d032e72b6ea56111e290637833c3952b".to_string();
    abnahme::vermerke(&b, t.zeit, Some((&commit, BAUM, 12, 17)))?;
    abnahmeprogramm(&t)?;
    assert_eq!(
        t.oeffnen()?.stand().papierschritt(KONTO),
        Some(Papierschritt::Storno)
    );
    assert!(abnahme::ziel(&t.wurzel, t.zeit).is_err());
    let mut fake = t.broker();
    let (zweite, zeit) = offene_fuellprobe(&t, &mut fake)?;
    assert_eq!(
        t.oeffnen()?.stand().papierschritt(KONTO),
        Some(Papierschritt::Fuellung)
    );
    assert!(abnahme::ziel(&t.wurzel, zeit).is_err());
    fake.fuelloeffnung = Some((FUELL_ID, false));
    let voll = t.ausfuehrung("F2.01", zweite.auftrag().stueck, 121, Some(Cent(50)))?;
    fake.storno_antwort = Some(Ok(Some(Testfall::antwort_fuer(
        &zweite,
        FUELL_ID,
        KontoStatus::Gefuellt,
        vec![voll],
    )?)));
    assert_eq!(
        vorbedingung(t.oeffnen()?.starte_fuellprobe(&mut fake, &zweite, zeit))?,
        Z::Gefuellt
    );
    assert_eq!(fake.sendungen, 2);
    assert_eq!(t.oeffnen()?.stand().papierschritt(KONTO), None);
    assert!(abnahme::ziel(&t.wurzel, zeit).is_err());
    frischer_abgleich(&daten, &mut vorbedingung(Journal::oeffnen(&t.pfad))?)?;
    let ziel = pruefe_geldbeleg(&t, &b, zeit, &commit)?;
    assert_eq!(ziel.commit, commit);
    assert!(!erstfreigabe::pruefe_gespeichert(
        &daten,
        ziel.stand(),
        zeit
    ));
    depot_journal::papierabgleich::dienststart(&daten, &"2".repeat(64))?;
    assert!(abnahme::ziel(&t.wurzel, zeit).is_err());
    frischer_abgleich(&daten, &mut vorbedingung(Journal::oeffnen(&t.pfad))?)?;
    assert_eq!(abnahme::ziel(&t.wurzel, zeit)?, ziel);
    vorbedingung(b.setze_leseautomatik(false))?;
    assert!(abnahme::ziel(&t.wurzel, zeit).is_err());
    vorbedingung(b.setze_leseautomatik(true))?;
    let nach_stopp = abnahme::ziel(&t.wurzel, zeit)?;
    assert_eq!(nach_stopp.geldabdruck, ziel.geldabdruck);
    assert_ne!(nach_stopp.voraussetzungen, ziel.voraussetzungen);
    Ok(())
}

fn pruefe_geldbeleg(
    t: &Testfall,
    b: &Bereich<depot_journal::bereich::Echt>,
    zeit: Zeitpunkt,
    commit: &str,
) -> Result<depot_journal::freigaben::abnahme::Ziel, String> {
    use depot_journal::freigaben::abnahme;
    use depot_journal::programmbeleg::geldstand;
    let gesperrt = || {
        assert!(!abnahme::technik_belegt(b, zeit, commit));
        assert!(abnahme::ziel(&t.wurzel, zeit).is_err());
    };
    assert!(abnahme::installierter_stand(b).is_none());
    gesperrt();
    let geldpfad = t
        .wurzel
        .join("daten")
        .join("programm")
        .join(BAUM.get(..16).ok_or("Name")?)
        .join(geldstand::DATEI);
    let beleg = geldstand::beleg(
        commit,
        BAUM,
        format!("tree {BAUM}\n\nProbe\n").as_bytes(),
        b"100644 blob 8b7c362149892ab72701c6e237242ba87a47328b\tCargo.lock\0",
    )
    .ok_or("Prüfbaum")?;
    vorbedingung(fs::write(&geldpfad, &beleg))?;
    assert_eq!(
        abnahme::installierter_stand(b),
        Some((commit.to_string(), BAUM.to_string()))
    );
    let ziel = abnahme::ziel(&t.wurzel, zeit)?;
    let fremd = "a".repeat(40);
    for alter in [129_600, 129_601, 172_800, 604_800] {
        let abruf = zeit
            .sekunden()
            .checked_sub(alter)
            .and_then(Zeitpunkt::aus_sekunden)
            .ok_or("Zeit")?;
        abnahme::vermerke(b, abruf, Some((commit, BAUM, 12, 17)))?;
        assert!(abnahme::technik_belegt(b, zeit, commit));
        assert!(!abnahme::technik_belegt(b, zeit, &fremd));
        assert_eq!(abnahme::ziel(&t.wurzel, zeit)?, ziel);
    }
    let mut falsch = beleg.clone();
    *falsch.first_mut().ok_or("Abdruck fehlt")? ^= 1;
    vorbedingung(fs::write(&geldpfad, falsch))?;
    assert!(abnahme::installierter_stand(b).is_none());
    gesperrt();
    vorbedingung(fs::write(&geldpfad, &beleg))?;
    abnahme::vermerke(b, zeit, Some((&fremd, BAUM, 12, 17)))?;
    assert!(!abnahme::technik_belegt(b, zeit, &fremd));
    gesperrt();
    let zukunft = zeit
        .sekunden()
        .checked_add(1)
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or("Zeit")?;
    abnahme::vermerke(b, zukunft, Some((commit, BAUM, 12, 17)))?;
    gesperrt();
    abnahme::vermerke(b, zeit, None)?;
    gesperrt();
    abnahme::vermerke(b, t.zeit, Some((commit, BAUM, 12, 17)))?;
    Ok(ziel)
}

mod verkaufsabschluss;

#[test]
fn weg_v_ist_nie_storno_und_bleibt_nach_neustart_unbelegt() -> Result<(), String> {
    let t = Testfall::mit_papierkonto()?;
    let b = t.papierbereich()?;
    let mut fake = t.broker();
    let mut p = t.oeffnen()?;
    assert!(matches!(
        p.starten(&mut fake, &t.genehmigung, t.zeit),
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    let a = p.stand().pilotabfrage(KONTO)?.ok_or("Versuch fehlt")?;
    let morgen = Zeitpunkt::aus_sekunden(t.zeit.sekunden().saturating_add(86_400)).ok_or("Zeit")?;
    assert!(p.belege_vortag(&b, &a, t.zeit, START).is_err());
    assert!(p.belege_vortag(&b, &a, morgen, Cent(99999)).is_err());
    vorbedingung(p.belege_vortag(&b, &a, morgen, START))?;
    assert!(p.belege_vortag(&b, &a, morgen, START).is_err());
    drop(p);
    let p = t.oeffnen()?;
    assert_eq!(p.stand().vortage_unbelegt(), 1);
    assert_eq!(p.stand().pilotabfrage(KONTO)?, None);
    assert_eq!(
        p.stand().ibkr_praxisproben(KONTO),
        (Praxisprobe::Offen, Praxisprobe::Offen)
    );
    assert_eq!(
        p.stand().papierschritt(KONTO),
        Some(depot_journal::ibkr_auftrag::Papierschritt::Storno)
    );
    assert_eq!(fake.sendungen, 1);
    Ok(())
}
