//! Eine Sitzung, ein gebundenes Konto, maximal ein Versand. Kein Auftrag aus der Kommandozeile.
use crate::{
    echtversand::{self, Ausgang, Brokerstand, Echtbroker, Fehler, Sendeantwort, Vorbereitung},
    versand, vorpruefung,
};
use depot_journal::{
    AuftragsBeleg, Journal, Kontoauszug, Stand,
    bereich::{Bereich, Echt},
    echtversand::{Versandabsicht, offene_absichten},
    freigaben::erstfreigabe,
    ibkr_auftrag::{Brokerausfall, Brokerorder, Kontrakt},
    konto::Brokerdeckung,
};
use depot_kern::{Cent, Datum, Rundung, TopfId, Zeitpunkt};
use depot_regelwerk::{
    GenehmigterAuftrag,
    langfrist::{self, Entscheidung, Lage},
};
use depot_sammler::ibkr::echtabgleich::eunl_kontrakt;
use depot_sammler::ibkr::echtabgleich::handelssaldo;
use depot_sammler::ibkr::echtabgleich::orderstand;
use ibapi::{Client, client::blocking::NoticeStream, contracts::Contract, orders::Order};
use std::path::Path;

const DATEN: Brokerausfall = Brokerausfall::Unvollstaendig;
const STOP: &str = "Echtgeld gesperrt. Abgleich, Programmstand und Freigabe prüfen.";
const OFFEN: &str = "Auftrag ungeklärt. Rest und Gebühren bleiben gesperrt. Brokerstand prüfen.";
mod schutz;
pub use schutz::bestandspruefung;

struct Sitzung<'a> {
    client: Client,
    hinweise: NoticeStream,
    daten: &'a Path,
    bereich: &'a Bereich<Echt>,
    stand: Stand,
    broker_id: Option<u64>,
}

impl Sitzung<'_> {
    fn gesund(&self) -> Result<(), Brokerausfall> {
        if !self.client.is_connected()
            || std::iter::from_fn(|| self.hinweise.try_next())
                .any(|n| versand::verbindungsbruch(n.code))
        {
            return Err(Brokerausfall::KeineAntwort);
        }
        Ok(())
    }

    fn orderbeleg(
        &self,
        a: &Versandabsicht,
        auftrag: &AuftragsBeleg,
        erste: Option<schutz::Kennung>,
    ) -> Result<Brokerorder, Brokerausfall> {
        let erwartet = versand::limitorder(
            self.bereich.konto(),
            a.referenz(),
            auftrag.richtung,
            auftrag.limit,
            auftrag.stueck,
        )?;
        let gebucht = self.stand.echt_broker_id(a.nr());
        let kennung = |o: &ibapi::orders::OrderData| {
            schutz::identitaet(o, &erwartet, self.broker_id, gebucht)
        };
        let passt = |o: &ibapi::orders::OrderData| kennung(o).map(|_| ());
        let blick = orderstand(
            &self.client,
            self.daten,
            self.bereich,
            a,
            auftrag,
            &self.stand,
            (
                erste.map(|k| k.id).or(self.broker_id),
                erste.map(|k| k.api),
                passt,
            ),
        )?;
        let id = kennung(&blick.echo)?;
        let mut journal = self.schutzjournal(a, auftrag, id)?;
        let grenzen = journal.schutzgrenzen(a, id).map_err(|_| DATEN)?;
        let mut kostenhalt = false;
        let beleg = blick
            .beleg(
                grenzen,
                |teil, ende, provision| {
                    kostenhalt |= journal
                        .schutzfuellungen(self.bereich.konto(), a, id, teil, ende, provision)
                        .map_err(|_| DATEN)?;
                    Ok(())
                },
                passt,
            )
            .map_err(|e| if kostenhalt { DATEN } else { e })?;
        drop(journal);
        if beleg.broker_id != id {
            return Err(DATEN);
        }
        self.gesund()
            .map_err(|e| if kostenhalt { DATEN } else { e })?;
        Ok(beleg)
    }

    fn saldo(
        &self,
        kon: &Contract,
        nach_ablehnung: bool,
    ) -> Result<(Kontoauszug, Cent), Brokerausfall> {
        let wert = handelssaldo(
            &self.client,
            self.daten,
            self.bereich,
            &self.stand,
            kon.contract_id,
            nach_ablehnung,
        )
        .map_err(|_| DATEN)?;
        self.gesund()?;
        Ok(wert)
    }
}

struct Sender<'a> {
    sitzung: Sitzung<'a>,
    beleg: erstfreigabe::Stand<'a>,
    markt: Kontrakt,
    kontrakt: Contract,
    auszug: Kontoauszug,
    frei: Cent,
    versucht: bool,
    pruefung: &'a dyn Fn() -> bool,
}

impl Sender<'_> {
    fn pruefe(&self) -> Result<(), Brokerausfall> {
        let jetzt = depot_sammler::jetzt().ok_or(DATEN)?;
        if !self.markt.markt_passt(jetzt)
            || !(self.pruefung)()
            || self
                .sitzung
                .bereich
                .pruefe_echtlauf(self.beleg, jetzt)
                .is_err()
        {
            return Err(DATEN);
        }
        self.sitzung.gesund()
    }
}

impl Echtbroker for Sender<'_> {
    fn lies_stand(
        &mut self,
        b: &Bereich<Echt>,
        auftrag: &GenehmigterAuftrag,
    ) -> Result<Brokerstand, Brokerausfall> {
        // Vor Reservierung und Versandabsicht sperren. Die Erstfreigabe ersetzt
        // weder 24 Stunden ab Auslösung noch Otters einzelne Verkaufsbestätigung.
        if auftrag.auftrag().richtung != depot_regelwerk::Richtung::Kauf
            || auftrag.beleg().anlass.zwingend()
            || b != self.sitzung.bereich
            || auftrag.auftrag().isin != self.markt.isin
            || u64::try_from(self.kontrakt.contract_id).ok() != Some(self.markt.id)
        {
            return Err(DATEN);
        }
        self.pruefe()?;
        Ok(Brokerstand {
            kontrakt: self.kontrakt.clone(),
            auszug: self.auszug.clone(),
            abgerechnetes_eur: Some(self.frei),
            nicht_verwendbar: Cent::NULL,
            letzter_kurs: self.markt.letzter_kurs,
            kurszeit: self.markt.abruf,
        })
    }
    fn pruefe_cash_frisch(
        &mut self,
        daten: &Path,
        b: &Bereich<Echt>,
    ) -> Result<Brokerdeckung<'_>, Brokerausfall> {
        if b != self.sitzung.bereich || daten != self.sitzung.daten {
            return Err(DATEN);
        }
        let (neu, frei) = self.sitzung.saldo(&self.kontrakt, false)?;
        if neu.bargeld != self.auszug.bargeld
            || neu.bestand != self.auszug.bestand
            || frei < self.frei
        {
            return Err(DATEN);
        }
        self.pruefe()?;
        Ok(Brokerdeckung {
            auszug: &self.auszug,
            abgerechnet: Some(frei),
            nicht_verwendbar: Cent::NULL,
        })
    }
    fn sende_limitorder(
        &mut self,
        k: &Contract,
        order: &Order,
        schutz: depot_journal::bereich::Versandschutz,
    ) -> Result<Sendeantwort, Brokerausfall> {
        if self.versucht
            || k.contract_id != self.kontrakt.contract_id
            || order.account != self.sitzung.bereich.konto()
        {
            return Err(DATEN);
        }
        self.versucht = true;
        let antwort = versand::echt_senden(&self.sitzung.client, k, order, schutz, || {
            let (neu, frei) = self.sitzung.saldo(k, true)?;
            if neu.bargeld != self.auszug.bargeld
                || neu.bestand != self.auszug.bestand
                || frei != self.frei
            {
                return Err(DATEN);
            }
            Ok(())
        })?;
        self.sitzung.gesund()?;
        match antwort {
            versand::Platzierung::Angenommen(id) => {
                self.sitzung.broker_id = Some(id);
                Ok(Sendeantwort::Gesendet)
            }
            versand::Platzierung::Abgelehnt => Ok(Sendeantwort::EndgueltigAbgelehnt {
                konto: order.account.clone(),
                referenz: order.order_ref.clone(),
                code: 201,
            }),
        }
    }
}

fn verlaufswerte(stand: &Stand, tag: Datum) -> Option<(Cent, Cent, bool)> {
    let mut letzter = stand.echtprofil()?.startkapital;
    let mut hoch = letzter;
    let mut vortag = None;
    let mut start = letzter;
    let mut halt = false;
    for (datum, text) in stand.beobachtungen() {
        if let Some(wert) = text.strip_prefix("echt-wert-v1;") {
            let wert = Cent(wert.parse().ok()?);
            if *datum > tag || wert <= Cent::NULL {
                return None;
            }
            if vortag.is_some_and(|d| d > *datum) {
                return None;
            }
            if vortag != Some(*datum) {
                start = letzter;
                vortag = Some(*datum);
            }
            // Auch alte Journale aus dem Fenster zwischen Beobachtung und Halt.
            halt |= langfrist::verlusthalt(wert, start, hoch, &stand.echtprofil()?.schutz)?;
            letzter = wert;
            hoch = hoch.max(wert);
        }
    }
    Some((
        if vortag == Some(tag) { start } else { letzter },
        hoch,
        halt,
    ))
}

fn entscheidung(
    sender: &Sender<'_>,
    tag: Datum,
) -> Result<(Entscheidung, &'static str), &'static str> {
    let s = &sender.sitzung;
    let bestand = sender
        .auszug
        .bestand
        .get(&sender.markt.isin)
        .copied()
        .unwrap_or_default();
    let geld = sender.markt.geld.mal_stueck(1, Rundung::Ab).ok_or(STOP)?;
    let brief = sender.markt.brief.mal_stueck(1, Rundung::Auf).ok_or(STOP)?;
    let bargeld = sender.auszug.bargeld;
    let (tagesstart, hochstand, _) = verlaufswerte(&s.stand, tag).ok_or(STOP)?;
    let letzte_kennung = s.stand.letzte_kennung();
    let lage = Lage {
        geld,
        brief,
        bestand,
        bargeld,
        frei: sender.frei,
        tagesstart,
        hochstand,
        letzte_kennung,
    };
    let wert = geld
        .mal_stueck(bestand)
        .and_then(|v| v.checked_add(bargeld))
        .ok_or(STOP)?;
    let mut j = Journal::oeffnen(&s.bereich.daten().join("journal.txt")).map_err(|_| STOP)?;
    if j.stand().echtprofil().map(|p| p.startkapital) != Some(sender.beleg.betrag)
        || j.stand().letzte_kennung() != letzte_kennung
        || j.stand().beobachtungen() != s.stand.beobachtungen()
        || j.stand().offene_auftraege().next().is_some()
    {
        return Err(STOP);
    }
    if schutz::wert(&mut j, s.bereich.daten(), tag, wert)? {
        return Ok((Entscheidung::Halt, "Verlustgrenze erreicht."));
    }
    let (mut entscheidung, mut grund) = langfrist::mit_einsatz(
        &lage,
        sender.beleg.betrag,
        s.stand
            .erster_echtkauf(letzte_kennung.checked_add(1).ok_or(STOP)?),
    )
    .ok_or(STOP)?;
    if !s.stand.echtfenster_frei(tag) && matches!(entscheidung, Entscheidung::Auftrag(_)) {
        entscheidung = Entscheidung::Halten;
        grund = "EUNL halten. Kein Auftrag erforderlich. Auftragsfenster ausgeschöpft.";
    }
    Ok((entscheidung, grund))
}

/// Ohne aktuellen Nachweis ist nur der Wiederanlauf möglich. Die erneute
/// Standprüfung muss auch bei exklusiv gesperrtem Echtjournal funktionieren.
pub fn lauf(
    daten: &Path,
    freigabe: Option<erstfreigabe::Stand<'_>>,
    pruefung: &dyn Fn() -> bool,
) -> Result<&'static str, &'static str> {
    ausfuehren(daten, freigabe, pruefung, freigabe.is_some())
}

/// Dienstpfad für bestehende Absichten. Ohne offene Order kein Übergang in den Kaufpfad.
pub fn schutzabgleich(daten: &Path) -> Result<&'static str, &'static str> {
    ausfuehren(daten, None, &|| false, true)
}

fn ausfuehren(
    daten: &Path,
    freigabe: Option<erstfreigabe::Stand<'_>>,
    pruefung: &dyn Fn() -> bool,
    schutzlauf: bool,
) -> Result<&'static str, &'static str> {
    let b = Bereich::<Echt>::laden(daten)
        .map_err(|_| STOP)?
        .ok_or(STOP)?;
    let offen = !offene_absichten(&b).map_err(|_| STOP)?.is_empty();
    let jetzt = depot_sammler::jetzt().ok_or(STOP)?;
    if !offen {
        b.pruefe_echtlauf(freigabe.ok_or(STOP)?, jetzt)
            .map_err(|_| STOP)?;
        if !pruefung() {
            return Err(STOP);
        }
    }
    let stand = Journal::pruefe_lesend_begrenzt(
        &b.daten().join("journal.txt"),
        48 * 1024 * 1024,
        Clone::clone,
    )
    .map_err(|_| STOP)?;
    if stand.echte_reserve(b.konto()).ok().flatten().is_none()
        || !stand.toepfe().contains_key(&TopfId::A)
    {
        return Err(STOP);
    }
    if offen && schutzlauf {
        b.pruefe_schutzlauf().map_err(|_| STOP)?;
    }
    let (client, hinweise) =
        versand::echtverbindung(&b).map_err(|_| "Echt-Gateway nicht erreichbar.")?;
    let sitzung = Sitzung {
        client,
        hinweise,
        daten,
        bereich: &b,
        stand,
        broker_id: None,
    };
    if offen {
        return match echtversand::wiederanlauf(&b, |a, l| {
            let erste = if schutzlauf {
                sitzung.schuetzen(a, l)?
            } else {
                None
            };
            sitzung.lese_order(a, l, erste)
        }) {
            Ok(Some(z)) if !z.offen() => Ok("Auftrag nach Wiederanlauf abgeglichen."),
            Ok(Some(_)) if schutzlauf => {
                Ok("Echtauftrag noch offen. Abgleich erfolgt, Reserve bleibt gebunden.")
            }
            _ => Err(OFFEN),
        };
    }
    neuauftrag(sitzung, freigabe.ok_or(STOP)?, pruefung, jetzt)
}

fn neuauftrag(
    sitzung: Sitzung<'_>,
    beleg: erstfreigabe::Stand<'_>,
    pruefung: &dyn Fn() -> bool,
    jetzt: Zeitpunkt,
) -> Result<&'static str, &'static str> {
    let daten = sitzung.daten;
    let b = sitzung.bereich;
    if !schutz::profil(sitzung.stand.echtprofil().ok_or(STOP)?) {
        return Err(STOP);
    }
    if sitzung.stand.echtprofil().map(|p| p.startkapital) != Some(beleg.betrag) {
        return Err(STOP);
    }
    let details = eunl_kontrakt(&sitzung.client, daten, b)?;
    let (markt, kontrakt) = vorpruefung::echtkurse(&sitzung.client, details.paar())
        .map_err(|_| "Kein hinreichend frischer EUNL-Kurs im Xetra-Handel.")?;
    let (auszug, frei) = sitzung.saldo(&kontrakt, false).map_err(|_| STOP)?;
    let mut sender = Sender {
        sitzung,
        beleg,
        markt,
        kontrakt,
        auszug,
        frei,
        versucht: false,
        pruefung,
    };
    sender.pruefe().map_err(|_| STOP)?;
    let tag = jetzt.frankfurt_tag().ok_or(STOP)?;
    let (wahl, grund) = entscheidung(&sender, tag)?;
    let auftrag = match wahl {
        Entscheidung::Halt => {
            // wert() hat vor der Beobachtung bereits dauerhaft gesperrt.
            return Err("Echtgeld angehalten. Verlustgrenzen und Sperrstatus prüfen.");
        }
        Entscheidung::Halten => return Ok(grund),
        Entscheidung::Auftrag(a) => a,
    };
    let frist = depot_sammler::jetzt()
        .and_then(|t| t.sekunden().checked_add(60))
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or(STOP)?
        .min(depot_kern::Boerse::Xetra.schluss(tag).ok_or(STOP)?);
    let vor = Vorbereitung {
        daten,
        stand: beleg,
        auftrag: &auftrag,
        frist,
    };
    match echtversand::auftragslauf(vor, &mut sender, depot_sammler::jetzt, |s, a, l| {
        let erste = s.sitzung.schuetzen(a, l)?;
        s.sitzung.lese_order(a, l, erste)
    }) {
        Ok(Ausgang::Abgeglichen(z)) if !z.offen() => Ok("EUNL-Auftrag abgeglichen."),
        Ok(_) | Err(Fehler::Unklar(_)) => Err(OFFEN),
        Err(Fehler::Versandbeleg) => Err(
            "Auftrag nicht gesendet. Versandbeleg oder Auftragsdaten widersprüchlich. Journal und Kontrakt prüfen.",
        ),
        Err(Fehler::SchutzgrenzenAbweichend) => Err(
            "Echtgeld angehalten. Die genehmigten Handelsgrenzen weichen ab. In DepotSchlopf die Grenzen und offenen Aufträge prüfen.",
        ),
        Err(Fehler::SchutzUngewiss) => Err(
            "Echtgeld angehalten. Schutz ungewiss. Kurs und offene Aufträge im Echtgeld-Gateway prüfen.",
        ),
        Err(Fehler::Abgelehnt(201)) => Err(
            "IBKR hat den Auftrag abgelehnt (201). Keine Ausführung. Das Tagesfenster bleibt verbraucht.",
        ),
        Err(_) => Err("Keine Ausführung bestätigt. Journal und Freigaben prüfen."),
    }
}
