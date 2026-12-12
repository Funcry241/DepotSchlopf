//! Langfrist-Orderpfad mit eingesetzter Brokersitzung. Ein unklarer Versuch bleibt
//! mit seiner festen Referenz im Journal und wird nur lesend abgeglichen.

use std::path::Path;

use depot_journal::bereich::{Bereich, Echt};
use depot_journal::echtversand::Versandabsicht;
use depot_journal::freigaben::erstfreigabe;
use depot_journal::ibkr_auftrag::{Brokerausfall, limitkorridor};
use depot_journal::konto::Brokerdeckung;
use depot_journal::{Journal, JournalFehler, Kontoauszug};
use depot_kern::{Cent, Grenzen, Preis, TopfId, Zeitpunkt};
use depot_regelwerk::GenehmigterAuftrag;
use ibapi::orders::Order;

#[derive(Debug)]
pub enum Fehler {
    Freigabe,
    Vorpruefung,
    Journal(JournalFehler),
    NichtGesendet(Brokerausfall),
    Unklar(Brokerausfall),
    Abgelehnt(i32),
}

impl From<JournalFehler> for Fehler {
    fn from(fehler: JournalFehler) -> Self {
        Self::Journal(fehler)
    }
}

#[derive(Debug)]
pub struct Brokerstand {
    pub kontrakt: ibapi::contracts::Contract,
    pub auszug: Kontoauszug,
    pub abgerechnetes_eur: Option<Cent>,
    pub nicht_verwendbar: Cent,
    pub letzter_kurs: Preis,
    pub kurszeit: Zeitpunkt,
}

/// Nur nach abgeschlossener Echo-Abfrage ohne Ausführung und ohne permId.
/// Transportfehler und unvollständige Antworten bleiben Err.
#[derive(Debug)]
pub enum Sendeantwort {
    Gesendet,
    EndgueltigAbgelehnt {
        konto: String,
        referenz: String,
        code: i32,
    },
}

/// Einmalig geöffnete Sitzung für Vorprüfung, frischen Cash-Abruf und Versand.
pub trait Echtbroker {
    fn lies_stand(
        &mut self,
        bereich: &Bereich<Echt>,
        auftrag: &GenehmigterAuftrag,
    ) -> Result<Brokerstand, Brokerausfall>;
    fn pruefe_cash_frisch(
        &mut self,
        daten: &Path,
        bereich: &Bereich<Echt>,
    ) -> Result<Brokerdeckung<'_>, Brokerausfall>;
    fn sende_limitorder(
        &mut self,
        kontrakt: &ibapi::contracts::Contract,
        order: &Order,
    ) -> Result<Sendeantwort, Brokerausfall>;
}

#[derive(Clone, Copy, Debug)]
pub struct Vorbereitung<'a> {
    pub daten: &'a Path,
    pub stand: erstfreigabe::Stand<'a>,
    pub auftrag: &'a GenehmigterAuftrag,
    pub frist: Zeitpunkt,
}

/// Prüft den gespeicherten Beleg vor jedem Versuch und noch einmal nach dem
/// dauerhaften Journal-Eintrag. Der Aufrufer ermittelt den tatsächlich aktiven
/// Programm- und Abnahmestand, bevor er die Sitzung verwendet.
pub fn versuche(
    vor: Vorbereitung<'_>,
    broker: &mut impl Echtbroker,
    mut uhr: impl FnMut() -> Option<Zeitpunkt>,
) -> Result<Versandabsicht, Fehler> {
    let beginn = uhr().ok_or(Fehler::Vorpruefung)?;
    if !erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, beginn) {
        return Err(Fehler::Freigabe);
    }
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .ok()
        .flatten()
        .ok_or(Fehler::Vorpruefung)?;
    let mut journal = Journal::oeffnen(&bereich.daten().join("journal.txt"))?;
    let konto = broker
        .lies_stand(&bereich, vor.auftrag)
        .map_err(|_| Fehler::Vorpruefung)?;
    let jetzt = uhr()
        .filter(|zeit| *zeit >= beginn)
        .ok_or(Fehler::Vorpruefung)?;
    let auftrag = vor.auftrag.auftrag();
    if !super::versand::handelskontrakt(&konto.kontrakt)
        || !kurs_passt(&konto, auftrag.limit, jetzt)
        || journal
            .stand()
            .startgeld_je_topf(TopfId::A)
            .is_none_or(|geld| geld > vor.stand.betrag)
    {
        return Err(Fehler::Vorpruefung);
    }
    let deckung = Brokerdeckung {
        auszug: &konto.auszug,
        abgerechnet: konto.abgerechnetes_eur,
        nicht_verwendbar: konto.nicht_verwendbar,
    };
    // Unter derselben Journalsperre. Eigene neue Reservierung nicht doppelt abziehen.
    let vorher = journal.stand().clone();
    let versuch = journal.beginne_echtversand(&bereich, vor.auftrag, &deckung, jetzt, vor.frist)?;
    let mut bereite_order_vor = || {
        let order = super::versand::limitorder(
            bereich.konto(),
            versuch.absicht().referenz(),
            auftrag.richtung,
            auftrag.limit,
            auftrag.stueck,
        )?;
        let sendezeit = uhr()
            .filter(|zeit| *zeit >= jetzt && *zeit < vor.frist)
            .ok_or(Brokerausfall::Unvollstaendig)?;
        if !kurs_passt(&konto, auftrag.limit, sendezeit)
            || !erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, sendezeit)
            || depot_journal::bereichshalt::pruefe(vor.daten, bereich.daten()).is_err()
        {
            return Err(Brokerausfall::Unvollstaendig);
        }
        broker
            .pruefe_cash_frisch(vor.daten, &bereich)?
            .pruefe(&vorher, auftrag)
            .ok_or(Brokerausfall::Unvollstaendig)?;
        if !uhr().is_some_and(|zeit| {
            zeit >= sendezeit
                && zeit < vor.frist
                && kurs_passt(&konto, auftrag.limit, zeit)
                && erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, zeit)
                && depot_journal::bereichshalt::pruefe(vor.daten, bereich.daten()).is_ok()
                && Bereich::<Echt>::laden(vor.daten).ok().flatten().as_ref() == Some(&bereich)
        }) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        Ok(order)
    };
    let order = match bereite_order_vor() {
        Ok(order) => order,
        Err(fehler) => {
            versuch.nicht_gesendet()?;
            return Err(Fehler::NichtGesendet(fehler));
        }
    };
    let fehler = match broker.sende_limitorder(&konto.kontrakt, &order) {
        Ok(Sendeantwort::Gesendet) => return Ok(versuch.in_absicht()),
        Ok(Sendeantwort::EndgueltigAbgelehnt {
            konto,
            referenz,
            code,
        }) if konto == order.account && referenz == order.order_ref && code == 201 => {
            versuch.nicht_gesendet()?;
            return Err(Fehler::Abgelehnt(code));
        }
        Ok(Sendeantwort::EndgueltigAbgelehnt { .. }) => Brokerausfall::Unvollstaendig,
        Err(fehler) => fehler,
    };
    versuch.unklar(&bereich)?;
    Err(Fehler::Unklar(fehler))
}

fn kurs_passt(konto: &Brokerstand, limit: Cent, jetzt: Zeitpunkt) -> bool {
    konto.kurszeit.frankfurt_tag() == jetzt.frankfurt_tag()
        && jetzt
            .sekunden_seit(konto.kurszeit)
            .is_some_and(|alter| alter <= Grenzen::standard().kurs_hoechstalter_s())
        && limitkorridor(konto.letzter_kurs).is_some_and(|korridor| korridor.contains(&limit))
}

/// Vergleicht eine bereits gelesene Brokerliste mit der gespeicherten
/// Absicht. Gibt nur die dauerhafte Brokerkennung zurück. Kein Senden,
/// keine Ausführungsbuchung und keine Aufhebung des Halts.
///
/// # Errors
/// Fehlende, mehrdeutige oder widersprüchliche Belege bleiben ungeklärt.
pub fn gleiche_lesend_ab(
    bereich: &Bereich<Echt>,
    nr: u64,
    isin: &depot_kern::Isin,
    kontrakt: &ibapi::contracts::Contract,
    bekannt: Option<u64>,
    antworten: &[ibapi::orders::OrderData],
) -> Result<u64, Fehler> {
    let offen = depot_journal::echtversand::offene_absichten(bereich)?;
    let (absicht, beleg) = offen
        .iter()
        .find(|(a, _)| a.nr() == nr)
        .ok_or(Fehler::Vorpruefung)?;
    if &beleg.isin != isin || !super::versand::handelskontrakt(kontrakt) {
        return Err(Fehler::Vorpruefung);
    }
    let erwartet = super::versand::limitorder(
        bereich.konto(),
        absicht.referenz(),
        beleg.richtung,
        beleg.limit,
        beleg.stueck,
    )
    .map_err(Fehler::Unklar)?;
    let unklar = || Fehler::Unklar(Brokerausfall::Unvollstaendig);
    let mut treffer = antworten
        .iter()
        .filter(|a| a.order.order_ref == absicht.referenz());
    let echo = treffer.next().ok_or_else(unklar)?;
    if treffer.next().is_some()
        || !echo.order.transmit
        || !super::versand::handelskontrakt(&echo.contract)
    {
        return Err(unklar());
    }
    let id = super::versand::pruefe_orderdaten(echo, kontrakt, &erwartet)
        .map_err(Fehler::Unklar)?
        .ok_or_else(unklar)?;
    if bekannt.is_some_and(|p| p != id)
        || antworten.iter().any(|a| {
            a.order.perm_id == echo.order.perm_id && a.order.order_ref != absicht.referenz()
        })
    {
        return Err(unklar());
    }
    Ok(id)
}
