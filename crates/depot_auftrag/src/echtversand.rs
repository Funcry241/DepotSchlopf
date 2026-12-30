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
use ibapi::Client;
use ibapi::client::blocking::Subscription;
use ibapi::orders::{Order, OrderOutcome, OrderUpdate};
use ibapi::subscriptions::SubscriptionItem;

/// Nur nach einem Fehler des einzelnen Auftragsabos aufrufen. ibapi 5.3 liefert
/// 201 dort als Fehler. Der vor dem Senden angemeldete Strom zeigt auch
/// widersprechende Ereignisse. Beide Sichten stammen aus derselben Meldung.
/// Erst die unabhängige Gegenprobe beim Broker schließt einen Auftrag aus.
pub fn pruefe_ablehnung(
    client: &Client,
    id: i32,
    meldungen: &Subscription<OrderUpdate>,
    rest: std::time::Duration,
    gegenprobe: impl FnOnce() -> Result<(), Brokerausfall>,
) -> Result<(), Brokerausfall> {
    if id <= 0
        || !client.is_connected()
        || !matches!(meldungen.try_next(), Some(Ok(SubscriptionItem::Notice(n)))
            if n.request_id == Some(id) && n.code == 201)
        || !matches!(client.wait_for_fill(id, rest), Ok(OrderOutcome::Rejected(n))
            if n.request_id == Some(id) && n.code == 201)
        || meldungen.try_next().is_some()
    {
        return Err(Brokerausfall::Unvollstaendig);
    }
    gegenprobe()?;
    if meldungen.try_next().is_some() || !client.is_connected() {
        return Err(Brokerausfall::KeineAntwort);
    }
    Ok(())
}

#[derive(Debug)]
pub enum Fehler {
    Freigabe,
    SchutzUngewiss,
    SchutzgrenzenAbweichend,
    Vorpruefung,
    Journal(JournalFehler),
    Versandbeleg,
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

/// Keine Verkaufsfreigabe durch die allgemeine Erstfreigabe.
pub fn pruefe_echtrichtung(richtung: depot_regelwerk::Richtung) -> Result<(), Fehler> {
    match richtung {
        depot_regelwerk::Richtung::Kauf => Ok(()),
        depot_regelwerk::Richtung::Verkauf => Err(Fehler::Freigabe),
    }
}

/// Einmalig geöffnete Sitzung für Vorprüfung, frischen Cash-Abruf und Versand.
pub trait Echtbroker {
    fn pruefe_richtung(&self, richtung: depot_regelwerk::Richtung) -> Result<(), Fehler> {
        pruefe_echtrichtung(richtung)
    }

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
        schutz: depot_journal::bereich::Versandschutz,
    ) -> Result<Sendeantwort, Brokerausfall>;
}

#[derive(Clone, Copy, Debug)]
pub struct Vorbereitung<'a> {
    pub daten: &'a Path,
    pub stand: erstfreigabe::Stand<'a>,
    pub auftrag: &'a GenehmigterAuftrag,
    pub frist: Zeitpunkt,
}

fn startzustand(
    vor: Vorbereitung<'_>,
    beginn: Zeitpunkt,
) -> Result<(Bereich<Echt>, String), Fehler> {
    if vor.auftrag.ist_papierprobe()
        || depot_kern::messlatte::ibkr::echtprofil(vor.stand.betrag)
            .is_none_or(|p| vor.auftrag.auftrag().isin.als_str() != p.etf_isin)
    {
        return Err(Fehler::Vorpruefung);
    }
    if !erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, beginn) {
        return Err(Fehler::Freigabe);
    }
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .ok()
        .flatten()
        .ok_or(Fehler::Vorpruefung)?;
    let generation = bereich.handelsgeneration().ok_or(Fehler::Freigabe)?;
    Ok((bereich, generation))
}

fn schutz_halt<T>(j: &mut Journal, vor: Vorbereitung<'_>, zeit: Zeitpunkt) -> Result<T, Fehler> {
    let tag = zeit.frankfurt_tag().ok_or(Fehler::Vorpruefung)?;
    j.schutz_ungewiss(
        depot_journal::postausgang::Meldebereich::Echt,
        tag,
        vor.auftrag,
    )?;
    Err(if vor.auftrag.beleg().schutzgrenzen_passen() {
        Fehler::SchutzUngewiss
    } else {
        Fehler::SchutzgrenzenAbweichend
    })
}

fn pruefe_vor_reservierung(
    journal: &mut Journal,
    vor: Vorbereitung<'_>,
    bereich: &Bereich<Echt>,
    beginn: Zeitpunkt,
    broker: &mut impl Echtbroker,
    uhr: &mut impl FnMut() -> Option<Zeitpunkt>,
) -> Result<(Brokerstand, Zeitpunkt, Option<GenehmigterAuftrag>), Fehler> {
    // Ein schon belegter Versuch hat nur noch einen Abgleich, nie eine neue Bepreisung.
    if journal
        .stand()
        .auftrag(vor.auftrag.auftrag().kennung.nr())
        .is_some()
    {
        return Err(Fehler::Journal(JournalFehler::Abgelehnt(
            "Auftrag bereits belegt.".into(),
        )));
    }
    depot_journal::bereichshalt::pruefe(vor.daten, bereich.daten())
        .map_err(|_| Fehler::Freigabe)?;
    let order = vor.auftrag.auftrag();
    broker.pruefe_richtung(order.richtung)?;
    if order.richtung == depot_regelwerk::Richtung::Kauf {
        let erster = journal.stand().erster_echtkauf(order.kennung.nr());
        let profil = depot_kern::messlatte::ibkr::kaufprofil(vor.stand.betrag, erster)
            .ok_or(Fehler::Vorpruefung)?;
        if !depot_regelwerk::kauf_passt(&profil, &order.isin, order.limit, order.stueck) {
            return Err(Fehler::Vorpruefung);
        }
    }
    let zwingend = vor.auftrag.beleg().anlass.zwingend();
    let konto = match broker.lies_stand(bereich, vor.auftrag) {
        Ok(konto) => konto,
        Err(_) if zwingend => return schutz_halt(journal, vor, beginn),
        Err(_) => return Err(Fehler::Vorpruefung),
    };
    let jetzt = uhr()
        .filter(|zeit| *zeit >= beginn)
        .ok_or(Fehler::Vorpruefung)?;
    if !super::versand::handelskontrakt(&konto.kontrakt)
        || journal
            .stand()
            .startgeld_je_topf(TopfId::A)
            .is_none_or(|geld| geld != vor.stand.betrag)
    {
        return Err(Fehler::Vorpruefung);
    }
    let neu = if zwingend {
        let Some(verkauf) = vor.auftrag.mit_schutzkurs(
            &vor.auftrag.auftrag().isin,
            konto.letzter_kurs,
            konto.kurszeit,
            jetzt,
        ) else {
            return schutz_halt(journal, vor, jetzt);
        };
        Some(verkauf)
    } else {
        None
    };
    let auftrag = neu.as_ref().unwrap_or(vor.auftrag).auftrag();
    if !kurs_passt(&konto, auftrag.limit, jetzt) {
        return Err(Fehler::Vorpruefung);
    }
    Ok((konto, jetzt, neu))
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
    let (bereich, generation) = startzustand(vor, beginn)?;
    let mut journal = Journal::oeffnen(&bereich.daten().join("journal.txt"))?;
    let (konto, jetzt, neu) =
        pruefe_vor_reservierung(&mut journal, vor, &bereich, beginn, broker, &mut uhr)?;
    let genehmigung = neu.as_ref().unwrap_or(vor.auftrag);
    let auftrag = genehmigung.auftrag();
    let deckung = Brokerdeckung {
        auszug: &konto.auszug,
        abgerechnet: konto.abgerechnetes_eur,
        nicht_verwendbar: konto.nicht_verwendbar,
    };
    // Unter derselben Journalsperre. Eigene neue Reservierung nicht doppelt abziehen.
    let vorher = journal.stand().clone();
    let mut versuch = journal.beginne_echtversand(
        &bereich,
        genehmigung,
        u64::try_from(konto.kontrakt.contract_id).map_err(|_| Fehler::Vorpruefung)?,
        &deckung,
        jetzt,
        vor.frist,
    )?;
    let mut kurs_abgelaufen = false;
    let mut frisch = |zeit| {
        let passt = kurs_passt(&konto, auftrag.limit, zeit);
        kurs_abgelaufen |= !passt;
        passt
    };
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
        if !frisch(sendezeit)
            || !erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, sendezeit)
            || depot_journal::bereichshalt::pruefe(vor.daten, bereich.daten()).is_err()
        {
            return Err(Brokerausfall::Unvollstaendig);
        }
        broker
            .pruefe_cash_frisch(vor.daten, &bereich)?
            .pruefe(&vorher, auftrag)
            .ok_or(Brokerausfall::Unvollstaendig)?;
        let nach_abruf = uhr()
            .filter(|zeit| *zeit >= sendezeit && *zeit < vor.frist)
            .ok_or(Brokerausfall::Unvollstaendig)?;
        let schutz = bereich
            .versandschutz(&generation)
            .map_err(|_| Brokerausfall::Unvollstaendig)?;
        if !uhr().is_some_and(|zeit| {
            zeit >= nach_abruf
                && zeit < vor.frist
                && frisch(zeit)
                && erstfreigabe::pruefe_gespeichert(vor.daten, vor.stand, zeit)
        }) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        Ok((order, schutz))
    };
    let (entwurf, schutz) = match bereite_order_vor() {
        Ok(paar) => paar,
        Err(fehler) => {
            versuch.nicht_gesendet()?;
            if neu.is_some()
                && (kurs_abgelaufen
                    || uhr().is_some_and(|zeit| {
                        zeit >= jetzt && !kurs_passt(&konto, auftrag.limit, zeit)
                    }))
            {
                return schutz_halt(&mut journal, vor, jetzt);
            }
            return Err(Fehler::NichtGesendet(fehler));
        }
    };
    let order = versandorder(&mut versuch, &bereich, &entwurf, &auftrag.isin, &konto)?;
    let fehler = match broker.sende_limitorder(&konto.kontrakt, &order, schutz) {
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

// Bei Widerspruch nichts nachtragen. Der Beleg bleibt für die Klärung erhalten.
fn versandorder(
    versuch: &mut depot_journal::echtversand::BegonnenerVersand<'_>,
    bereich: &Bereich<Echt>,
    entwurf: &Order,
    isin: &depot_kern::Isin,
    konto: &Brokerstand,
) -> Result<Order, Fehler> {
    let (absicht, beleg) = versuch
        .pruefe_beleg(bereich.konto())
        .map_err(|_| Fehler::Versandbeleg)?;
    order_aus_beleg(
        absicht.referenz(),
        absicht.kontrakt(),
        &beleg,
        bereich.konto(),
        entwurf,
        isin,
        konto.kontrakt.contract_id,
    )
}

fn order_aus_beleg(
    referenz: &str,
    kontrakt_id: Option<u64>,
    beleg: &depot_journal::AuftragsBeleg,
    konto: &str,
    entwurf: &Order,
    isin: &depot_kern::Isin,
    kontrakt: i32,
) -> Result<Order, Fehler> {
    if beleg.isin != *isin
        || kontrakt_id != Some(u64::try_from(kontrakt).map_err(|_| Fehler::Versandbeleg)?)
    {
        return Err(Fehler::Versandbeleg);
    }
    let order =
        super::versand::limitorder(konto, referenz, beleg.richtung, beleg.limit, beleg.stueck)
            .map_err(|_| Fehler::Versandbeleg)?;
    if order != *entwurf {
        return Err(Fehler::Versandbeleg);
    }
    Ok(order)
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
    if absicht.kontrakt().is_none()
        || absicht.kontrakt() != u64::try_from(kontrakt.contract_id).ok()
        || &beleg.isin != isin
        || !super::versand::handelskontrakt(kontrakt)
    {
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
    if treffer.next().is_some() || !super::versand::handelskontrakt(&echo.contract) {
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

/// Bucht nur den abgerufenen Beleg. Die Auftragsstelle kann vor dem
/// erneuten Abruf im Schutzlauf den eigenen offenen Kaufrest stornieren.
/// Ohne eindeutige Antwort bleibt die Reservierung unverändert. Kein zweiter
/// Versand und keine Aufhebung eines bereits gesetzten Bereichshalts.
pub fn wiederanlauf(
    bereich: &Bereich<Echt>,
    lies: impl FnOnce(
        &Versandabsicht,
        &depot_journal::AuftragsBeleg,
    ) -> Result<depot_journal::ibkr_auftrag::Brokerorder, Brokerausfall>,
) -> Result<Option<depot_journal::AuftragsZustand>, Fehler> {
    let offen = depot_journal::echtversand::offene_absichten(bereich)?;
    let (absicht, beleg) = match offen.as_slice() {
        [] => return Ok(None),
        [(a, b)] if a.kontrakt().is_some() => (a, b),
        _ => return Err(Fehler::Vorpruefung),
    };
    let antwort = lies(absicht, beleg).map_err(Fehler::Unklar)?;
    let mut journal = Journal::oeffnen(&bereich.daten().join("journal.txt"))?;
    let nr = absicht.nr();
    if journal.echtversand_absicht(nr).as_ref() != Some(absicht)
        || journal
            .stand()
            .auftrag(nr)
            .is_none_or(|a| &a.beleg != beleg || !a.zustand.beim_broker())
    {
        return Err(Fehler::Vorpruefung);
    }
    journal.gleiche_echt_ab(bereich, nr, antwort)?;
    Ok(journal.stand().auftrag(nr).map(|a| a.zustand))
}

/// Ausgang nach dem einzigen Versandversuch. Ohne vollständigen Brokerbeleg
/// bleiben nur Schutzstorno und Abgleich, auch nach einem Neustart.
#[derive(Debug)]
pub enum Ausgang {
    Abgeglichen(depot_journal::AuftragsZustand),
    AbgleichOffen { nr: u64, grund: Fehler },
}

/// Nimmt nur eine bereits genehmigte Order entgegen. Ein Fehler nach dem
/// Versand wird vom Ergebnis der Vorprüfung getrennt. Keine Wiederholschleife.
pub fn auftragslauf<B: Echtbroker>(
    vor: Vorbereitung<'_>,
    broker: &mut B,
    uhr: impl FnMut() -> Option<Zeitpunkt>,
    lies: impl FnOnce(
        &B,
        &Versandabsicht,
        &depot_journal::AuftragsBeleg,
    ) -> Result<depot_journal::ibkr_auftrag::Brokerorder, Brokerausfall>,
) -> Result<Ausgang, Fehler> {
    let bereich = Bereich::<Echt>::laden(vor.daten)
        .ok()
        .flatten()
        .ok_or(Fehler::Vorpruefung)?;
    let order = vor.auftrag.auftrag();
    // Die verbindliche Profilprüfung erfolgt unter der Journalsperre vor der Reservierung.
    let nr = order.kennung.nr();
    let gesendet = match versuche(vor, broker, uhr) {
        Ok(a) => a,
        Err(grund @ Fehler::Unklar(_)) => return Ok(Ausgang::AbgleichOffen { nr, grund }),
        Err(e) => return Err(e),
    };
    let befund = wiederanlauf(&bereich, |a, b| {
        if a != &gesendet {
            return Err(Brokerausfall::Unvollstaendig);
        }
        lies(broker, a, b)
    });
    let grund = match befund {
        Ok(Some(status)) => return Ok(Ausgang::Abgeglichen(status)),
        Ok(None) => Fehler::Unklar(Brokerausfall::Unvollstaendig),
        Err(e) => e,
    };
    Ok(Ausgang::AbgleichOffen { nr, grund })
}

#[test]
fn nur_der_zum_beleg_passende_entwurf_darf_zum_broker() -> Result<(), &'static str> {
    use depot_regelwerk::{Anlass, Richtung};
    let isin = depot_kern::Isin::neu("IE00B4L5Y983").map_err(|_| "Testwert")?;
    let mut beleg = depot_journal::AuftragsBeleg {
        nr: 1,
        topf: TopfId::A,
        isin: isin.clone(),
        richtung: Richtung::Kauf,
        stueck: 10,
        limit: Cent(9600),
        anlass: Anlass::Umschichtung,
        stopp_bp: None,
        nach: Vec::new(),
    };
    let original = super::versand::limitorder("U61723", "test", Richtung::Kauf, Cent(9600), 10)
        .map_err(|_| "Testorder")?;
    let pruefe = |b: &depot_journal::AuftragsBeleg, entwurf: &Order, id| {
        order_aus_beleg("test", Some(123), b, "U61723", entwurf, &isin, id)
    };
    assert_eq!(
        pruefe(&beleg, &original, 123).map_err(|_| "Normalfall")?,
        original
    );
    assert!(pruefe(&beleg, &original, 456).is_err());
    let mut anders = original.clone();
    anders.action = ibapi::orders::Action::Sell;
    assert!(pruefe(&beleg, &anders, 123).is_err());
    anders = original.clone();
    anders.limit_price = Some(96.01);
    assert!(pruefe(&beleg, &anders, 123).is_err());
    anders = original.clone();
    anders.account.push('X');
    assert!(pruefe(&beleg, &anders, 123).is_err());
    anders = original.clone();
    anders.order_ref.push('X');
    assert!(pruefe(&beleg, &anders, 123).is_err());
    anders = original.clone();
    anders.order_type = "MKT".into();
    assert!(pruefe(&beleg, &anders, 123).is_err());
    anders = original.clone();
    anders.total_quantity = 11.0;
    assert!(pruefe(&beleg, &anders, 123).is_err());
    beleg.richtung = Richtung::Verkauf;
    assert!(pruefe(&beleg, &original, 123).is_err());
    beleg.richtung = Richtung::Kauf;
    beleg.isin = depot_kern::Isin::neu("DE0007164600").map_err(|_| "Zweiter Testwert")?;
    assert!(pruefe(&beleg, &original, 123).is_err());
    Ok(())
}
