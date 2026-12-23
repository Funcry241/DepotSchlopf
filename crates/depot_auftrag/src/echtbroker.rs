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
const OFFEN: &str = "Auftrag ungeklärt. Nur lesender Abgleich möglich.";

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

    fn lese_order(
        &self,
        a: &Versandabsicht,
        auftrag: &AuftragsBeleg,
    ) -> Result<Brokerorder, Brokerausfall> {
        let (echo, beleg) = orderstand(
            &self.client,
            self.daten,
            self.bereich,
            a,
            auftrag,
            &self.stand,
        )
        .map_err(|_| DATEN)?;
        let erwartet = versand::limitorder(
            self.bereich.konto(),
            a.referenz(),
            auftrag.richtung,
            auftrag.limit,
            auftrag.stueck,
        )?;
        if !versand::handelskontrakt(&echo.contract)
            || versand::pruefe_orderdaten(&echo, &echo.contract, &erwartet)?
                != Some(beleg.broker_id)
            || self.broker_id.is_some_and(|id| id != beleg.broker_id)
        {
            return Err(DATEN);
        }
        self.gesund()?;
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
        if b != self.sitzung.bereich
            || auftrag.auftrag().isin != self.markt.isin
            || u64::try_from(self.kontrakt.contract_id).ok() != Some(self.markt.id)
        {
            return Err(DATEN);
        }
        if auftrag.beleg().anlass.zwingend() {
            // Der reguläre Langfristlauf genehmigt nur Umschichtungen. Für einen separat
            // genehmigten Zwangsausstieg exakt denselben Vertrag neu abfragen.
            let s = &self.sitzung;
            let details = eunl_kontrakt(&s.client, s.daten, s.bereich).map_err(|_| DATEN)?;
            let (markt, kontrakt) = vorpruefung::echtkurse(&s.client, details.paar())?;
            if kontrakt.contract_id != self.kontrakt.contract_id || markt.isin != self.markt.isin {
                return Err(DATEN);
            }
            self.markt = markt;
            self.kontrakt = kontrakt;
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

fn verlaufswerte(stand: &Stand, tag: Datum) -> Option<(Cent, Cent)> {
    let mut letzter = stand.echtprofil()?.startkapital;
    let mut hoch = letzter;
    for (datum, text) in stand.beobachtungen() {
        if let Some(wert) = text.strip_prefix("echt-wert-v1;") {
            let wert = Cent(wert.parse().ok()?);
            if *datum > tag || wert <= Cent::NULL {
                return None;
            }
            if *datum < tag {
                letzter = wert;
            }
            hoch = hoch.max(wert);
        }
    }
    Some((letzter, hoch))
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
    let (tagesstart, hochstand) = verlaufswerte(&s.stand, tag).ok_or(STOP)?;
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
    let text = format!("echt-wert-v1;{}", wert.0);
    if j.stand().beobachtungen().last() != Some(&(tag, text.clone())) {
        j.beobachte(tag, &text).map_err(|_| STOP)?;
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
        return match echtversand::wiederanlauf(&b, |a, l| sitzung.lese_order(a, l)) {
            Ok(Some(z)) if !z.offen() => Ok("Auftrag nach Wiederanlauf abgeglichen."),
            _ => Err(OFFEN),
        };
    }
    let beleg = freigabe.ok_or(STOP)?;
    if sitzung.stand.echtprofil().map(|p| p.startkapital) != Some(beleg.betrag) {
        return Err(STOP);
    }
    let details = eunl_kontrakt(&sitzung.client, daten, &b)?;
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
            depot_journal::bereichshalt::setzen(b.daten()).map_err(|_| STOP)?;
            return Err("Verlustgrenze erreicht. Echtgeld angehalten.");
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
        s.sitzung.lese_order(a, l)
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
