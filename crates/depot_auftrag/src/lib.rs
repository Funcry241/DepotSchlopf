//! Auftragsstelle für die beiden C2-Proben am fest gebundenen Papierkonto.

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
mod papierautomatik;
pub use papierautomatik::automatische_probe;
pub mod echtbroker;
pub mod echtversand;
mod versand;
mod vorpruefung;

use std::path::Path;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::{
    Brokerausfall, Brokerorder, EigenerStornoversuch, EuroTageslimit, Fuellversuch, Kontrakt,
    Papierbroker, Papierpilot, Papiersender, Pilotabfrage, Pilotfehler, StornoAntwort,
    StornoKennung, Suche, Vorpruefung, limitkorridor,
};
use depot_journal::{AuftragsZustand, KontoStatus};
use depot_kern::{Cent, Isin, Preis};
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

    fn pruefe_limit(self, limit: Cent, kontrakt: &Kontrakt) -> Result<(), Brokerausfall> {
        let limit = Preis::aus_cent(limit).ok_or(Brokerausfall::Unvollstaendig)?;
        let passt = match self {
            Self::Storno => {
                let minimum = limitkorridor(kontrakt.letzter_kurs)
                    .and_then(|korridor| Preis::aus_cent(*korridor.start()));
                if minimum.is_some_and(|minimum| kontrakt.geld <= minimum) {
                    return Err(Brokerausfall::KeinStornolimitUnterGeldkurs);
                }
                limit < kontrakt.geld
            }
            Self::Fuellung => {
                if !kontrakt.brief_im_limitkorridor() {
                    return Err(Brokerausfall::BriefkursAusserhalbLimit);
                }
                limit >= kontrakt.brief
            }
        };
        passt.then_some(()).ok_or(Brokerausfall::Unvollstaendig)
    }
}

struct Broker<'a> {
    bereich: &'a Bereich<Papier>,
    sitzung: Versand,
    probe: Probe,
    genehmigung: &'a GenehmigterAuftrag,
    leerstandsfehler: Option<&'static str>,
    kontrakt: Option<Contract>,
    offen: Option<(Pilotabfrage, StornoKennung)>,
    sendeecho: Option<StornoKennung>,
}

impl Papierbroker for Broker<'_> {
    fn vorpruefung(&mut self, konto: &str, isin: &Isin) -> Result<Vorpruefung, Brokerausfall> {
        if konto != self.bereich.konto() || isin != &self.genehmigung.auftrag().isin {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let jetzt = depot_sammler::jetzt().ok_or(Brokerausfall::Unvollstaendig)?;
        let (nachweis, kontrakt) = vorpruefung::vorpruefen(
            self.sitzung.client(),
            self.bereich,
            isin,
            jetzt,
            &mut self.leerstandsfehler,
        )?;
        self.probe
            .pruefe_limit(self.genehmigung.auftrag().limit, &nachweis.kontrakt)?;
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
        self.sendeecho = None;
        let wire = self.sitzung.platziere(auftrag, kontrakt, self.probe)?;
        self.sendeecho = Some(wire.kennung.clone());
        let abfrage = abfrage_fuer_wire(auftrag, &wire);
        let order = self.abgleichen(&abfrage, &wire, false)?;
        if order.zustand == KontoStatus::Offen {
            self.offen = Some((abfrage, wire.kennung));
        }
        Ok(order)
    }

    fn sende_fuellprobe(
        &mut self,
        auftrag: &EuroTageslimit<'_>,
    ) -> Result<Fuellversuch, Brokerausfall> {
        if self.probe != Probe::Fuellung {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let kontrakt = self
            .kontrakt
            .as_ref()
            .ok_or(Brokerausfall::Unvollstaendig)?;
        self.sendeecho = None;
        let wire = self
            .sitzung
            .platziere(auftrag, kontrakt, self.probe)
            .map_err(|_| Brokerausfall::FuellprobeUngeklaert)?;
        self.sendeecho = Some(wire.kennung.clone());
        let abfrage = abfrage_fuer_wire(auftrag, &wire);
        if matches!(
            wire.zustand,
            OrderStatusKind::Submitted | OrderStatusKind::PreSubmitted
        ) {
            // Für den eigenen Reststorno genügt das gebundene Sendeecho. Ausführungen
            // und Gebühren werden erst im anschließenden lesenden Abgleich gebucht.
            self.offen = Some((abfrage, wire.kennung.clone()));
            return Ok(Fuellversuch::Offen {
                kennung: wire.kennung,
                teilgefuellt: wire.ausgefuehrt > 0,
            });
        }
        self.abgleichen(&abfrage, &wire, false)
            .map(Box::new)
            .map(Fuellversuch::Abgleich)
            .map_err(|_| Brokerausfall::FuellprobeUngeklaert)
    }

    fn belegtes_sendeecho(&self) -> Option<&StornoKennung> {
        self.sendeecho.as_ref()
    }

    fn storno_client(&self) -> Option<i32> {
        Some(self.sitzung.client_id())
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

fn abfrage_fuer_wire(auftrag: &EuroTageslimit<'_>, wire: &WireOrder) -> Pilotabfrage {
    let soll = auftrag.genehmigung().auftrag();
    Pilotabfrage {
        nr: soll.kennung.nr(),
        referenz: auftrag.referenz().into(),
        versuch: auftrag.versuch(),
        broker_id: Some(wire.kennung.broker_id),
        kontrakt: auftrag.kontrakt(),
        stueck: soll.stueck,
        limit: soll.limit,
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
        Brokerausfall::Unvollstaendig
        | Brokerausfall::BriefkursAusserhalbLimit
        | Brokerausfall::KeinStornolimitUnterGeldkurs
        | Brokerausfall::VortagesschlussFehlt
        | Brokerausfall::GeldOderBriefkursFehlt
        | Brokerausfall::FuellprobeUngeklaert => {
            depot_journal::ibkr_auftrag::Haltgrund::Unvollstaendig
        }
    })
}

/// Führt genau die angeforderte, versiegelte Papierprobe aus.
pub fn starten(
    wurzel: &Path,
    probe: Probe,
    genehmigung: &GenehmigterAuftrag,
) -> Result<AuftragsZustand, Pilotfehler> {
    if !genehmigung.ist_papierprobe() {
        return Err(Pilotfehler::Vorpruefung(
            "Die genehmigte Papierprobe fehlt.",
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
        leerstandsfehler: None,
        kontrakt: None,
        offen: None,
        sendeecho: None,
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
    let storno = pilot.stand().pilot_stornokennung(bereich.konto()).cloned();
    let order = abruf::wiederanlauf(
        sitzung.client(),
        sitzung.hinweise(),
        &bereich,
        &abfrage,
        isin,
        storno.as_ref(),
    )
    .map_err(fehlender_broker)?;
    sitzung.gesund().map_err(fehlender_broker)?;
    match &storno {
        Some(kennung) => pilot.bestaetige_storno_wiederanlauf(&bereich, order, kennung),
        None => pilot.bestaetige_wiederanlauf(&bereich, order),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Zeitpunkt;

    #[test]
    fn papierlimits_passen_zu_den_kursen_der_eunl_kursprobe() -> Result<(), Brokerausfall> {
        let daten = Brokerausfall::Unvollstaendig;
        let kontrakt = Kontrakt {
            id: 1,
            isin: Isin::neu("IE00B4L5Y983").map_err(|_| daten)?,
            waehrung: "EUR".into(),
            routing: "SMART".into(),
            fortlaufender_handel: true,
            letzter_kurs: Preis::aus_fein(128_955_000),
            vortagesschluss: Preis::aus_fein(128_325_000),
            geld: Preis::aus_fein(128_940_000),
            brief: Preis::aus_fein(128_950_000),
            abruf: Zeitpunkt::aus_sekunden(1_796_913_632).ok_or(daten)?,
        };
        assert_eq!(Probe::Storno.pruefe_limit(Cent(12_893), &kontrakt), Ok(()));
        assert_eq!(
            Probe::Storno.pruefe_limit(Cent(12_894), &kontrakt),
            Err(daten)
        );
        assert_eq!(
            Probe::Fuellung.pruefe_limit(Cent(12_895), &kontrakt),
            Ok(())
        );
        Ok(())
    }

    #[test]
    fn papierlimits_vergleichen_ganze_cent_mit_halbcentkursen() -> Result<(), Brokerausfall> {
        let daten = Brokerausfall::Unvollstaendig;
        let mut kontrakt = Kontrakt {
            id: 1,
            isin: Isin::neu("DE0007164600").map_err(|_| daten)?,
            waehrung: "EUR".into(),
            routing: "SMART".into(),
            fortlaufender_handel: true,
            letzter_kurs: Preis::aus_fein(49_925_000),
            vortagesschluss: Preis::aus_fein(49_905_000),
            geld: Preis::aus_fein(49_915_000),
            brief: Preis::aus_fein(49_925_000),
            abruf: Zeitpunkt::aus_sekunden(1_796_721_000).ok_or(daten)?,
        };
        assert_eq!(Probe::Storno.pruefe_limit(Cent(4_991), &kontrakt), Ok(()));
        assert_eq!(
            Probe::Storno.pruefe_limit(Cent(4_992), &kontrakt),
            Err(daten)
        );
        assert_eq!(Probe::Fuellung.pruefe_limit(Cent(4_993), &kontrakt), Ok(()));
        assert_eq!(
            Probe::Fuellung.pruefe_limit(Cent(4_992), &kontrakt),
            Err(daten)
        );

        kontrakt.geld = Preis::aus_fein(49_420_000);
        kontrakt.brief = Preis::aus_fein(49_425_000);
        assert_eq!(
            Probe::Fuellung.pruefe_limit(Cent(4_943), &kontrakt),
            Err(Brokerausfall::BriefkursAusserhalbLimit)
        );
        kontrakt.brief = Preis::aus_fein(49_427_000);
        assert_eq!(Probe::Fuellung.pruefe_limit(Cent(4_943), &kontrakt), Ok(()));

        kontrakt.brief = Preis::aus_fein(50_423_000);
        assert_eq!(
            Probe::Fuellung.pruefe_limit(Cent(5_042), &kontrakt),
            Err(Brokerausfall::BriefkursAusserhalbLimit)
        );

        // Das kleinste zulässige Cent-Limit liegt bei 49,43 Euro.
        kontrakt.brief = Preis::aus_fein(49_435_000);
        let kein_limit = Err(Brokerausfall::KeinStornolimitUnterGeldkurs);
        kontrakt.geld = Preis::aus_fein(49_430_000);
        assert_eq!(
            Probe::Storno.pruefe_limit(Cent(4_942), &kontrakt),
            kein_limit
        );
        for (geld, erwartet) in [
            (49_429_999, kein_limit),
            (49_430_000, kein_limit),
            (49_430_001, Ok(())),
        ] {
            kontrakt.geld = Preis::aus_fein(geld);
            assert_eq!(Probe::Storno.pruefe_limit(Cent(4_943), &kontrakt), erwartet);
        }
        assert_eq!(
            Probe::Storno.pruefe_limit(Cent(4_944), &kontrakt),
            Err(daten)
        );
        Ok(())
    }
}
