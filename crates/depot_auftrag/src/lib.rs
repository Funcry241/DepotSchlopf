//! Manuelle Auftragsstelle für die beiden C2-Proben am fest gebundenen Papierkonto.

#![forbid(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

mod abruf;
mod versand;
mod vorpruefung;

use std::path::Path;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{
    Brokerausfall, Brokerorder, EigenerStornoversuch, EuroTageslimit, Papierbroker, Papierpilot,
    Papiersender, Pilotabfrage, Pilotfehler, StornoAntwort, StornoKennung, Suche, Vorpruefung,
};
use depot_journal::{AuftragsZustand, KontoStatus};
use depot_kern::Isin;
use depot_regelwerk::GenehmigterAuftrag;
use ibapi::contracts::Contract;
use ibapi::orders::OrderStatusKind;

use versand::{Versand, WireOrder};

/// Die Reihenfolge und der Wiederanlauf werden vom Papierjournal durchgesetzt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    Storno,
    Fuellung,
}

impl Probe {
    pub fn letzte_kennung(self) -> u64 {
        match self {
            Self::Storno => 0,
            Self::Fuellung => 1,
        }
    }

    fn passendes_limit(self, genehmigung: &GenehmigterAuftrag, nachweis: &Vorpruefung) -> bool {
        let limit = genehmigung.auftrag().limit;
        match self {
            Self::Storno => limit < nachweis.kontrakt.geld,
            Self::Fuellung => limit >= nachweis.kontrakt.brief,
        }
    }
}

struct Broker<'a> {
    bereich: &'a Bereich<Papier>,
    sitzung: Versand,
    probe: Probe,
    genehmigung: &'a GenehmigterAuftrag,
    kontrakt: Option<Contract>,
    offen: Option<(Pilotabfrage, StornoKennung)>,
}

impl Papierbroker for Broker<'_> {
    fn vorpruefung(&mut self, konto: &str, isin: &Isin) -> Result<Vorpruefung, Brokerausfall> {
        if konto != self.bereich.konto() || isin != &self.genehmigung.auftrag().isin {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let jetzt = depot_sammler::jetzt().ok_or(Brokerausfall::Unvollstaendig)?;
        let (nachweis, kontrakt) =
            vorpruefung::vorpruefen(self.sitzung.client(), self.bereich, isin, jetzt)?;
        if !self.probe.passendes_limit(self.genehmigung, &nachweis) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        self.kontrakt = Some(kontrakt);
        Ok(nachweis)
    }

    fn versandverbindung(&mut self) -> Result<&mut dyn Papiersender, Brokerausfall> {
        self.sitzung.gesund()?;
        Ok(self)
    }

    fn suche(&mut self, _: &Suche<'_>) -> Result<Option<Brokerorder>, Brokerausfall> {
        // Der getrennte Wiederanlauf nimmt nur einen bestätigten Journalversuch an.
        Err(Brokerausfall::Unvollstaendig)
    }
}

impl Papiersender for Broker<'_> {
    fn identitaet(&mut self) -> Result<(u16, Vec<String>), Brokerausfall> {
        self.sitzung.identitaet()
    }

    fn sende(&mut self, auftrag: &EuroTageslimit<'_>) -> Result<Brokerorder, Brokerausfall> {
        let kontrakt = self
            .kontrakt
            .as_ref()
            .ok_or(Brokerausfall::Unvollstaendig)?;
        let wire = self.sitzung.platziere(auftrag, kontrakt)?;
        let soll = auftrag.genehmigung().auftrag();
        let abfrage = Pilotabfrage {
            nr: soll.kennung.nr(),
            referenz: auftrag.referenz().into(),
            versuch: auftrag.versuch(),
            broker_id: Some(wire.kennung.broker_id),
            kontrakt: auftrag.kontrakt(),
            stueck: soll.stueck,
            limit: soll.limit,
        };
        let order = self.abgleichen(&abfrage, &wire, false)?;
        if order.zustand == KontoStatus::Offen {
            self.offen = Some((abfrage, wire.kennung));
        }
        Ok(order)
    }

    fn storno_client(&self) -> Option<i32> {
        (self.probe == Probe::Storno).then(|| self.sitzung.client_id())
    }

    fn storno_kennung(
        &mut self,
        order: &Brokerorder,
    ) -> Result<Option<StornoKennung>, Brokerausfall> {
        Ok(self
            .offen
            .as_ref()
            .map(|(_, kennung)| kennung)
            .filter(|kennung| {
                kennung.broker_id == order.broker_id && kennung.referenz == order.referenz
            })
            .cloned())
    }

    fn storniere(
        &mut self,
        versuch: &EigenerStornoversuch<'_>,
    ) -> Result<Option<StornoAntwort>, Brokerausfall> {
        let (abfrage, kennung) = self.offen.take().ok_or(Brokerausfall::Unvollstaendig)?;
        if &kennung != versuch.kennung() {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let wire = self.sitzung.storniere(versuch)?;
        let order = self.abgleichen(&abfrage, &wire, wire.zustand == OrderStatusKind::Cancelled)?;
        Ok(Some(StornoAntwort {
            kennung: wire.kennung,
            order,
        }))
    }
}

impl Broker<'_> {
    fn abgleichen(
        &self,
        abfrage: &Pilotabfrage,
        wire: &WireOrder,
        eigener_storno: bool,
    ) -> Result<Brokerorder, Brokerausfall> {
        let order = abruf::order(
            self.sitzung.client(),
            self.sitzung.hinweise(),
            self.bereich,
            abfrage,
            &self.genehmigung.auftrag().isin,
            Some(wire.kennung.api_order_id),
            eigener_storno,
        )?;
        self.sitzung.gesund()?;
        if bestaetigt_wire(&order, wire) {
            Ok(order)
        } else {
            Err(Brokerausfall::Unvollstaendig)
        }
    }
}

fn bestaetigt_wire(order: &Brokerorder, wire: &WireOrder) -> bool {
    let zustand = match wire.zustand {
        OrderStatusKind::Submitted | OrderStatusKind::PreSubmitted => KontoStatus::Offen,
        OrderStatusKind::Filled => KontoStatus::Gefuellt,
        OrderStatusKind::Cancelled => KontoStatus::Storniert,
        _ => return false,
    };
    let stueck = order
        .ausfuehrungen
        .iter()
        .try_fold(0_u64, |summe, beleg| summe.checked_add(beleg.stueck));
    if order.konto != wire.kennung.konto
        || order.referenz != wire.kennung.referenz
        || order.broker_id != wire.kennung.broker_id
    {
        return false;
    }
    if order.zustand == zustand {
        return stueck == Some(wire.ausgefuehrt);
    }
    // Ein marktfähiges Limit kann während der unabhängigen Ordersicht vollständig füllen.
    // Für diesen Übergang muss dieselbe Order in voller Stückzahl ausgeführt sein.
    zustand == KontoStatus::Offen
        && order.zustand == KontoStatus::Gefuellt
        && stueck == Some(order.stueck)
        && wire.ausgefuehrt <= order.stueck
}

fn fehlender_broker(fehler: Brokerausfall) -> Pilotfehler {
    Pilotfehler::Halt(match fehler {
        Brokerausfall::KeineAntwort => depot_journal::ibkr_auftrag::Haltgrund::KeineAntwort,
        Brokerausfall::Unvollstaendig => depot_journal::ibkr_auftrag::Haltgrund::Unvollstaendig,
    })
}

/// Führt genau die manuell angeforderte, versiegelte Papierprobe aus.
pub fn starten(
    wurzel: &Path,
    probe: Probe,
    genehmigung: &GenehmigterAuftrag,
) -> Result<AuftragsZustand, Pilotfehler> {
    if !genehmigung.ist_papierprobe() {
        return Err(Pilotfehler::Vorpruefung(
            "Die manuell genehmigte Papierprobe fehlt.",
        ));
    }
    let bereich = Bereich::<Papier>::laden(&wurzel.join("daten")).map_err(Pilotfehler::Bereich)?;
    let mut pilot = Papierpilot::oeffnen(wurzel, bereich.konto())?;
    let sitzung = Versand::verbinde(&bereich).map_err(|_| {
        Pilotfehler::Vorpruefung("Papier-Gateway nicht erreichbar. Anmeldung prüfen.")
    })?;
    let mut broker = Broker {
        bereich: &bereich,
        sitzung,
        probe,
        genehmigung,
        kontrakt: None,
        offen: None,
    };
    match probe {
        Probe::Storno => {
            pilot.starte_stornoprobe_mit_uhr(&mut broker, genehmigung, depot_sammler::jetzt)
        }
        Probe::Fuellung => {
            pilot.starte_fuellprobe_mit_uhr(&mut broker, genehmigung, depot_sammler::jetzt)
        }
    }
}

/// Öffnet den bestehenden Journalversuch und ermittelt ausschließlich lesend seinen Status.
pub fn wiederanlauf(wurzel: &Path) -> Result<AuftragsZustand, Pilotfehler> {
    let bereich = Bereich::<Papier>::laden(&wurzel.join("daten")).map_err(Pilotfehler::Bereich)?;
    let mut pilot = Papierpilot::oeffnen(wurzel, bereich.konto())?;
    let Some(abfrage) = pilot
        .stand()
        .pilotabfrage(bereich.konto())
        .map_err(Pilotfehler::Vorpruefung)?
    else {
        return pilot.verwerfe_unversendete_reservierung();
    };
    let isin = &pilot
        .stand()
        .auftrag(abfrage.nr)
        .ok_or(Pilotfehler::Vorpruefung("Pilotauftrag fehlt."))?
        .beleg
        .isin;
    let sitzung = Versand::verbinde(&bereich).map_err(fehlender_broker)?;
    let order = abruf::order(
        sitzung.client(),
        sitzung.hinweise(),
        &bereich,
        &abfrage,
        isin,
        None,
        false,
    )
    .map_err(fehlender_broker)?;
    sitzung.gesund().map_err(fehlender_broker)?;
    pilot.bestaetige_wiederanlauf(&bereich, order)
}
