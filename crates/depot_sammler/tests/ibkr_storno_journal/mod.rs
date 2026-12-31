use std::io;
use std::net::SocketAddr;
use std::sync::mpsc::Sender;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{
    Brokerausfall, Brokerorder, EigenerStornoversuch, EuroTageslimit, Haltgrund, Kontrakt,
    Papierbroker, Papierpilot, Papiersender, Pilotfehler, Praxisprobe, StornoAntwort,
    StornoKennung, Suche, Vorpruefung,
};
use depot_journal::{Art, AuftragsZustand, Journal, KontoStatus, Kontoauszug};
use depot_kern::{Cent, Isin, Preis, Zeitpunkt};
use ibapi::Client;

use super::{CLIENT, KONTO, ORDER, pruefe_stornoabbruch, storno_mit_abbruch, verbinde_testbroker};
use vorbereitung::Vorbereitung;

mod vorbereitung;

const START: Cent = Cent(100_000);
const KURS: Preis = Preis::aus_fein(50_000_000);
const GELD: Cent = Cent(5_006);
const BRIEF: Cent = Cent(5_008);
const KONTRAKT: u64 = 73;
const DAUERHAFTE_ID: u64 = 4_711;

struct Testsender {
    client: Client,
    beginn_abruf: Sender<()>,
    api_order_id: i32,
    abruf: Zeitpunkt,
    platzierte_order: Option<Brokerorder>,
    stornobeleg: Option<(StornoKennung, Vec<u8>)>,
    vermerk: std::path::PathBuf,
    abbruch: Option<Result<(), String>>,
    vorpruefungen: u32,
    sendungen: u32,
    stornos: u32,
}

impl Papierbroker for Testsender {
    fn vorpruefung(&mut self, konto: &str, isin: &Isin) -> Result<Vorpruefung, Brokerausfall> {
        self.vorpruefungen = self.vorpruefungen.saturating_add(1);
        Ok(Vorpruefung {
            konto: konto.into(),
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
                isin: isin.clone(),
                waehrung: "EUR".into(),
                routing: "SmartRouting".into(),
                fortlaufender_handel: true,
                letzter_kurs: KURS,
                vortagesschluss: KURS,
                geld: Preis::aus_cent(GELD).ok_or(Brokerausfall::Unvollstaendig)?,
                brief: Preis::aus_cent(BRIEF).ok_or(Brokerausfall::Unvollstaendig)?,
                abruf: self.abruf,
            },
        })
    }

    fn versandverbindung(&mut self) -> Result<&mut dyn Papiersender, Brokerausfall> {
        Ok(self)
    }

    fn suche(&mut self, _: &Suche<'_>) -> Result<Option<Brokerorder>, Brokerausfall> {
        Err(Brokerausfall::Unvollstaendig)
    }
}

impl Papiersender for Testsender {
    fn identitaet(&mut self) -> Result<(u16, Vec<String>), Brokerausfall> {
        // Der Loopback-Testbroker nutzt einen freien Port. Für die Journalprüfung
        // modelliert der Adapter den konfigurierten Papierport mit dem gemeldeten Konto.
        self.beginn_abruf
            .send(())
            .map_err(|_| Brokerausfall::KeineAntwort)?;
        self.client
            .managed_accounts()
            .map(|konten| (4002, konten))
            .map_err(|_| Brokerausfall::KeineAntwort)
    }

    fn sende(&mut self, limit: &EuroTageslimit<'_>) -> Result<Brokerorder, Brokerausfall> {
        self.sendungen = self.sendungen.saturating_add(1);
        // Die Platzierung wird modelliert. Der anschließende Storno läuft über die TCP-Sitzung.
        let auftrag = limit.genehmigung().auftrag();
        let offen = Brokerorder {
            konto: limit.konto().into(),
            kontrakt: limit.kontrakt(),
            referenz: limit.referenz().into(),
            broker_id: DAUERHAFTE_ID,
            angelegt: None,
            richtung: auftrag.richtung,
            stueck: auftrag.stueck,
            limit: auftrag.limit,
            orderart: "LMT".into(),
            gueltigkeit: "DAY".into(),
            waehrung: "EUR".into(),
            zustand: KontoStatus::Offen,
            korrektur: false,
            ausfuehrungen: Vec::new(),
            auszug: Kontoauszug {
                bargeld: START,
                offene: [auftrag.kennung.nr()].into_iter().collect(),
                ..Kontoauszug::default()
            },
        };
        self.platzierte_order = Some(offen.clone());
        Ok(offen)
    }

    fn storno_client(&self) -> Option<i32> {
        Some(CLIENT)
    }

    fn storno_kennung(
        &mut self,
        order: &Brokerorder,
    ) -> Result<Option<StornoKennung>, Brokerausfall> {
        Ok(Some(StornoKennung {
            konto: order.konto.clone(),
            referenz: order.referenz.clone(),
            broker_id: order.broker_id,
            api_order_id: self.api_order_id,
            client_id: CLIENT,
        }))
    }

    fn storniere(
        &mut self,
        versuch: &EigenerStornoversuch<'_>,
    ) -> Result<Option<StornoAntwort>, Brokerausfall> {
        self.stornos = self.stornos.saturating_add(1);
        let kennung = versuch.kennung();
        let vermerk = std::fs::read(&self.vermerk).map_err(|_| Brokerausfall::Unvollstaendig)?;
        self.stornobeleg = Some((kennung.clone(), vermerk));
        self.abbruch = Some(storno_mit_abbruch(&self.client, kennung.api_order_id));
        Err(Brokerausfall::KeineAntwort)
    }
}

fn pruefe_dauerhaften_storno(
    journal: &Journal,
    kennung: &StornoKennung,
    gelesen: &[u8],
) -> Result<(), String> {
    let text = format!(
        "storno-gesendet;1;{};{};{};{};{}",
        kennung.konto, kennung.referenz, kennung.broker_id, kennung.api_order_id, kennung.client_id
    );
    let eintraege = journal.eintraege();
    let index = eintraege
        .iter()
        .position(|(art, inhalt)| *art == Art::IbkrPilot && *inhalt == text)
        .ok_or("Stornoversuch fehlt im Journal")?;
    let praefix = eintraege
        .iter()
        .take(index.saturating_add(1))
        .map(|(art, inhalt)| (*art, inhalt.as_str()))
        .collect::<Vec<_>>();
    let inhalt = depot_journal::inhalt_fuer(&praefix);
    let vermerk = depot_journal::vermerk_fuer(&inhalt, 0).ok_or("Stornopräfix ungültig")?;
    assert_eq!(gelesen, vermerk.as_bytes());
    Ok(())
}

fn mit_journal(
    adresse: SocketAddr,
    beginn_abruf: Sender<()>,
    probe: &Vorbereitung,
) -> Result<(), String> {
    let daten = probe.wurzel.join("daten");
    let pfad = daten.join("ibkr-papier").join(KONTO).join("journal.txt");
    let bereich = Bereich::<Papier>::laden(&daten).map_err(|e| format!("{e:?}"))?;
    let client = verbinde_testbroker(adresse)?;
    let api_order_id = client.next_order_id();
    assert_eq!(api_order_id, i32::from(ORDER));
    let mut sender = Testsender {
        client,
        beginn_abruf,
        api_order_id,
        abruf: probe.zeit,
        platzierte_order: None,
        stornobeleg: None,
        vermerk: pfad.with_extension("vermerk"),
        abbruch: None,
        vorpruefungen: 0,
        sendungen: 0,
        stornos: 0,
    };

    let mut pilot = Papierpilot::oeffnen(&probe.wurzel, KONTO).map_err(|e| format!("{e:?}"))?;
    assert!(probe.erster.auftrag().limit < GELD);
    assert!(probe.zweiter.auftrag().limit >= BRIEF);
    let ergebnis = pilot.starte_stornoprobe(&mut sender, &probe.erster, probe.zeit);
    sender
        .abbruch
        .take()
        .ok_or("Der Transport-Storno wurde nicht aufgerufen")??;
    assert!(matches!(
        ergebnis,
        Err(Pilotfehler::Halt(Haltgrund::KeineAntwort))
    ));
    drop(pilot);

    let (kennung, vermerk) = sender
        .stornobeleg
        .take()
        .ok_or("Kein synchronisierter Stornobeleg")?;
    let journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    pruefe_dauerhaften_storno(&journal, &kennung, &vermerk)?;
    drop(journal);
    let journal_bytes = std::fs::read(&pfad).map_err(|e| e.to_string())?;
    let bestaetigte_bytes = std::fs::read(&sender.vermerk).map_err(|e| e.to_string())?;

    let mut spaete_sicht = sender
        .platzierte_order
        .take()
        .ok_or("Keine platzierte Probe")?;
    spaete_sicht.zustand = KontoStatus::Storniert;
    spaete_sicht.auszug.offene.clear();
    let mut pilot = Papierpilot::oeffnen(&probe.wurzel, KONTO).map_err(|e| format!("{e:?}"))?;
    assert!(matches!(
        pilot.bestaetige_wiederanlauf(&bereich, spaete_sicht),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(matches!(
        pilot.starte_fuellprobe(&mut sender, &probe.zweiter, probe.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert!(matches!(
        pilot.starte_stornoprobe(&mut sender, &probe.erster, probe.zeit),
        Err(Pilotfehler::Vorpruefung(_))
    ));
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO),
        (Praxisprobe::Offen, Praxisprobe::Offen)
    );
    assert_eq!(
        pilot
            .stand()
            .auftrag(1)
            .ok_or("Pilotauftrag fehlt")?
            .zustand,
        AuftragsZustand::Angenommen
    );
    assert!(pilot.stand().auftrag(2).is_none());
    assert_eq!(
        (sender.vorpruefungen, sender.sendungen, sender.stornos),
        (1, 1, 1)
    );
    drop(pilot);
    assert_eq!(
        std::fs::read(pfad).map_err(|e| e.to_string())?,
        journal_bytes
    );
    assert_eq!(
        std::fs::read(sender.vermerk).map_err(|e| e.to_string())?,
        bestaetigte_bytes
    );
    Ok(())
}

#[test]
fn c2_transportabbruch_laesst_spaetes_storno_und_erneuten_versand_gesperrt() -> io::Result<()> {
    let probe = Vorbereitung::neu(KONTO).map_err(io::Error::other)?;
    // Das Journal prüft das Konto dreimal vor der Order und einmal vor dem Storno.
    pruefe_stornoabbruch(4, move |adresse, beginn| {
        mit_journal(adresse, beginn, &probe)
    })
}
