//! 3·P3. Reiner Leseabgleich eines bereits ausgeführten Papierverkaufs.
//! Die Pilotproben bleiben auf Käufe beschränkt. Keine Versandabsicht,
//! keine neue Probe und keine Freigabe entstehen aus einem Abschluss.
use super::{
    Abgleich, Ausfuehrung, Cent, Eintrag, Haltgrund, KontoStatus, LANGFRIST, Meldung, Pilotstand,
    Richtung, Stand, TopfId, Z, Zeitpunkt, korrektur_ids, waehrend_xetra, zielzustand,
};
use crate::ibkr_auftrag::{Papierbroker, Papierpilot, Pilotfehler, Suche, brokerausfall};
use crate::stand::{HandelskostenBeleg, beleg_text};
use depot_regelwerk::GenehmigterAuftrag;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Abschluss {
    kauf: u64,
    konto: String,
    kontrakt: u64,
    referenz: String,
    angelegt: Zeitpunkt,
    auftrag: String,
    daten: Abgleich,
}

fn referenz(pilot: &Pilotstand, nr: u64) -> String {
    format!("{}-v{nr}", pilot.versand.referenz)
}

impl Papierpilot {
    /// Nur die Suche ist zulässig. Der Aufrufer muss den erwarteten,
    /// vom Regelwerk genehmigten Verkauf unabhängig vom Broker liefern.
    /// Mehrfach gelesene identische Belege verändern das Journal nicht.
    pub fn gleiche_verkaufsabschluss_ab(
        &mut self,
        broker: &mut impl Papierbroker,
        verkauf: &GenehmigterAuftrag,
        jetzt: Zeitpunkt,
    ) -> Result<Z, Pilotfehler> {
        let falsch = || Pilotfehler::Halt(Haltgrund::Widerspruch);
        let pilot = self.stand().letzter_ibkr_pilot().ok_or_else(falsch)?;
        let kauf = pilot.versand.nr;
        let a = verkauf.auftrag();
        let nr = a.kennung.nr();
        let alt = pilot.verkaeufe.get(&nr);
        let gekauft = self.stand().auftrag(kauf).ok_or_else(falsch)?;
        if a.richtung != Richtung::Verkauf
            || a.isin != gekauft.beleg.isin
            || gekauft.zustand.offen()
            || gekauft.gefuellt() == 0
            || pilot.versand.konto != self.konto
            || pilot.abgleich.is_none()
            || pilot.halt.is_some_and(Haltgrund::endgueltig)
            || verkauf.ist_papierprobe()
            || !verkauf.nach().is_empty()
            || verkauf.stopp_bp().is_some()
            || verkauf.beleg().grenzen_abdruck != depot_kern::Grenzen::standard().fingerabdruck()
            || (alt.is_none() && self.stand().letzte_kennung().checked_add(1) != Some(nr))
        {
            return Err(falsch());
        }
        let referenz = referenz(pilot, nr);
        let order = broker
            .suche(&Suche {
                konto: &self.konto,
                nr,
                referenz: &referenz,
                versuch: pilot.versand.zeit,
                broker_id: alt.map(|b| b.daten.broker_id),
            })
            .map_err(|e| Pilotfehler::Halt(brokerausfall(e)))?
            .ok_or(Pilotfehler::Halt(Haltgrund::KeinEindeutigerAuftrag))?;
        let angelegt = order.angelegt.ok_or_else(falsch)?;
        if order.konto != self.konto
            || order.kontrakt != pilot.versand.kontrakt
            || order.referenz != referenz
            || order.richtung != a.richtung
            || order.limit != a.limit
            || order.stueck != a.stueck
            || order.waehrung != LANGFRIST.waehrung
            || order.orderart != "LMT"
            || order.gueltigkeit != "DAY"
            || order.ausfuehrungen.iter().any(|b| b.zeit > jetzt)
        {
            return Err(falsch());
        }
        let anzahl = order.ausfuehrungen.len();
        let daten = Abgleich::neu(nr, &a.isin, order).map_err(Pilotfehler::Halt)?;
        if daten.ausfuehrungen.len() != anzahl {
            return Err(falsch());
        }
        let kosten = HandelskostenBeleg::neu(angelegt.frankfurt_tag(), LANGFRIST.ordergebuehr_max);
        let beleg = Abschluss {
            kauf,
            konto: self.konto.clone(),
            kontrakt: pilot.versand.kontrakt,
            referenz,
            angelegt,
            auftrag: beleg_text(TopfId::A, verkauf, None, Some(kosten)),
            daten,
        };
        match alt {
            Some(alt) if *alt != beleg => return Err(Pilotfehler::Halt(Haltgrund::Korrektur)),
            Some(_) => (),
            None => self
                .journal
                .schreibe_ibkr_pilot(&format!("verkaufsabschluss;{}", beleg.text()))?,
        }
        self.stand()
            .auftrag(nr)
            .map(|l| l.zustand)
            .ok_or_else(falsch)
    }
}

impl Abschluss {
    fn text(&self) -> String {
        format!(
            "{};{};{};{};{};{}#{}",
            self.kauf,
            self.konto,
            self.kontrakt,
            self.referenz,
            self.angelegt,
            self.auftrag,
            Eintrag::Abgleich(self.daten.clone()).text()
        )
    }

    fn lies(text: &str) -> Option<Self> {
        let (kopf, rest) = text.split_once('#')?;
        let mut f = kopf.splitn(6, ';');
        let Eintrag::Abgleich(daten) = Eintrag::lies(rest)? else {
            return None;
        };
        Some(Self {
            kauf: f.next()?.parse().ok()?,
            konto: f.next()?.into(),
            kontrakt: f.next()?.parse().ok()?,
            referenz: f.next()?.into(),
            angelegt: Zeitpunkt::lies(f.next()?)?,
            auftrag: f.next()?.into(),
            daten,
        })
    }

    fn pruefe(&self, stand: &Stand) -> Result<(), String> {
        let a = &self.daten;
        let p = stand.letzter_ibkr_pilot().ok_or("Pilotkauf fehlt")?;
        let kauf = p.abgleich.as_ref().ok_or("Kaufabgleich fehlt")?;
        let vorgaenger = p
            .verkaeufe
            .values()
            .map(|b| &b.daten)
            .chain(std::iter::once(kauf));
        if p.versand.nr != self.kauf
            || p.versand.konto != self.konto
            || p.versand.kontrakt != self.kontrakt
            || self.referenz != referenz(p, a.nr)
            || p.halt.is_some_and(Haltgrund::endgueltig)
            || p.broker.is_none()
            || p.fuellstorno_halt_offen()
            || a.broker_id == 0
            || stand.ibkr_id_belegt(a.nr, a.broker_id)
            || !matches!(
                a.status,
                KontoStatus::Gefuellt | KontoStatus::Storniert | KontoStatus::Verfallen
            )
            || a.ausfuehrungen.is_empty()
            || waehrend_xetra(self.angelegt).is_none()
            || self.angelegt < p.versand.zeit
        {
            return Err("Verkauf passt nicht zum abgeschlossenen Papierkauf".into());
        }
        let mut ids = std::collections::BTreeSet::new();
        for alt in vorgaenger {
            if alt.broker_id == a.broker_id
                || alt.ausfuehrungen.values().any(|b| b.zeit > self.angelegt)
            {
                return Err("Doppelte Orderkennung oder unzulässige Zeitfolge".into());
            }
            ids.extend(alt.ausfuehrungen.keys().map(String::as_str));
        }
        if a.ausfuehrungen.keys().any(|id| !ids.insert(id.as_str())) || korrektur_ids(ids) {
            return Err("Ausführung bereits gebucht oder korrigiert".into());
        }
        Ok(())
    }

    fn buche(&self, stand: &mut Stand) -> Result<(), String> {
        let a = &self.daten;
        let nr = a.nr;
        let soll = stand.buche_pilotverkauf(self.kauf, nr, self.angelegt, &self.auftrag)?;
        let mut zeilen: Vec<_> = a.ausfuehrungen.iter().collect();
        zeilen.sort_by_key(|(id, b)| (b.zeit, *id));
        let mut stueck = 0_u64;
        for (_, b) in zeilen {
            if b.zeit < self.angelegt
                || b.zeit.frankfurt_tag() != self.angelegt.frankfurt_tag()
                || waehrend_xetra(b.zeit).is_none()
                || b.gebuehr < Cent::NULL
            {
                return Err("Zeit oder Gebühr der Verkaufsausführung ungültig".into());
            }
            stueck = stueck
                .checked_add(b.stueck)
                .ok_or("Verkaufsmenge zu groß")?;
            stand.melde_mit_gebuehrentag(
                nr,
                &Meldung::Ausfuehrung(Ausfuehrung {
                    stueck: b.stueck,
                    kurs: b.kurs,
                    gebuehr: b.gebuehr,
                    kurszeit: None,
                }),
                None,
                b.zeit.frankfurt_tag(),
            )?;
        }
        match zielzustand(a.status, stueck, soll)? {
            Z::Gefuellt => (),
            Z::Verfallen => stand.melde(nr, &Meldung::Verfallen, None)?,
            Z::Storniert => stand.melde(nr, &Meldung::Storniert, None)?,
            _ => return Err("Verkaufsabschluss fehlt".into()),
        }
        let topf = stand
            .toepfe()
            .get(&TopfId::A)
            .ok_or("Langfristtopf fehlt")?;
        let isin = &stand.auftrag(nr).ok_or("Verkauf fehlt")?.beleg.isin;
        let rest = stand.ibkr_papier_ueberschuss(&self.konto)?;
        if topf.bargeld().checked_add(rest) != Some(a.bargeld) || topf.stueck(isin) != a.bestand {
            return Err("Kontoauszug nach Verkauf widerspricht den Ausführungen".into());
        }
        if a.bestand == 0 {
            stand.schliesse_pilotreserve(self.kauf)?;
        }
        Ok(())
    }
}

pub(super) fn anwenden(stand: &mut Stand, text: &str) -> Result<(), String> {
    let beleg = Abschluss::lies(text)
        .filter(|b| b.text() == text)
        .ok_or("Verkaufsabschluss unlesbar")?;
    beleg.pruefe(stand)?;
    beleg.buche(stand)?;
    stand
        .ibkr_piloten
        .get_mut(&beleg.kauf)
        .ok_or("Pilotkauf fehlt")?
        .verkaeufe
        .insert(beleg.daten.nr, beleg);
    Ok(())
}
