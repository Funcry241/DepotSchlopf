//! Ein vollständiger Brokerstand je Abgleich. Nur neue Ausführungen buchen.
use super::{
    Abgleich, Brokerorder, Cent, Eintrag, Meldung, Stand, TopfId, Z, Zeitpunkt, korrektur_ids,
    zielzustand,
};
use crate::{Ausfuehrung, JournalFehler, echtversand::Versandabsicht};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Echtbeleg {
    referenz: String,
    kontrakt: u64,
    angelegt: Zeitpunkt,
    referenzzeit: bool,
    daten: Abgleich,
}

impl Echtbeleg {
    pub(crate) fn gebuehr(&self, id: &str) -> Option<Cent> {
        self.daten.ausfuehrungen.get(id).map(|f| f.gebuehr)
    }

    // Eine fehlende Gebühr ist noch kein Widerspruch. Alle schon
    // bekannten Angaben der früheren Ausführungen müssen aber passen.
    pub(crate) fn widerspricht(&self, order: &Brokerorder) -> bool {
        self.daten.ausfuehrungen.iter().any(|(id, alt)| {
            !order.ausfuehrungen.iter().any(|f| {
                &f.id == id
                    && f.platz == alt.platz
                    && f.zeit == alt.zeit
                    && f.stueck == alt.stueck
                    && f.kurs == alt.kurs
                    && f.gebuehr.is_none_or(|g| g == alt.gebuehr)
            })
        })
    }

    pub(crate) fn pruefe_bindung(
        stand: &Stand,
        nr: u64,
        order: &Brokerorder,
    ) -> Result<(), String> {
        let absicht = stand
            .echt_absichten
            .get(&nr)
            .ok_or("Versandabsicht fehlt")?;
        let soll = &stand.auftrag(nr).ok_or("Auftrag fehlt")?.beleg;
        if Versandabsicht::neu(
            &order.konto,
            nr,
            absicht.zeit(),
            absicht.frist(),
            absicht.kontrakt(),
        )
        .as_ref()
            != Some(absicht)
            || order.referenz != absicht.referenz()
            || absicht.kontrakt() != Some(order.kontrakt)
            || order.broker_id == 0
            || stand
                .echt_broker_id(nr)
                .is_some_and(|alt| alt != order.broker_id)
            || order.richtung != soll.richtung
            || order.stueck != soll.stueck
            || order.limit != soll.limit
            || order.waehrung != "EUR"
            || order.orderart != "LMT"
            || order.gueltigkeit != "DAY"
        {
            return Err("Brokerauftrag weicht von der Versandabsicht ab".into());
        }
        Ok(())
    }

    pub(crate) fn neu(
        stand: &Stand,
        nr: u64,
        mut order: Brokerorder,
    ) -> Result<Self, JournalFehler> {
        use JournalFehler::{Abgelehnt, Halt};
        Self::pruefe_bindung(stand, nr, &order).map_err(Abgelehnt)?;
        let korrektur =
            || Halt("Brokerkorrektur zum Echtauftrag. Ausführungen und Gebühren prüfen.".into());
        if order.korrektur {
            return Err(korrektur());
        }
        let lage = stand
            .auftrag(nr)
            .ok_or_else(|| Abgelehnt("Auftrag fehlt".into()))?;
        let isin = &lage.beleg.isin;
        // Nur dieser Wert darf sich durch die Order ändern. Beide sortierten
        // Bestandslisten müssen für alle übrigen ISIN exakt übereinstimmen.
        let topf = stand
            .toepfe()
            .get(&TopfId::A)
            .ok_or_else(|| Abgelehnt("Topf A fehlt".into()))?;
        let passt = order
            .auszug
            .bestand
            .iter()
            .filter(|(i, _)| *i != isin)
            .eq(topf.positionen().iter().filter(|(i, _)| *i != isin));
        order.auszug.bestand.retain(|i, _| i == isin);
        let anzahl = order.ausfuehrungen.len();
        let kontrakt = order.kontrakt;
        let referenz = order.referenz.clone();
        // Die API liefert bei einer wieder gelesenen Order keinen Erstellungszeitpunkt.
        // Nur die am Konto eindeutig zurückgegebene v2-Referenz belegt die lokale
        // Anlagezeit. Den Ursprung getrennt von einer echten Brokerzeit speichern.
        let referenzzeit = order.angelegt.is_none();
        let angelegt = match order.angelegt {
            Some(zeit) => zeit,
            None if stand.echte_reserve(&order.konto).ok().flatten().is_some() => stand
                .echt_absichten
                .get(&nr)
                .filter(|a| a.kontrakt() == Some(kontrakt) && a.referenz() == referenz)
                .ok_or_else(|| Abgelehnt("Anlagebeleg fehlt".into()))?
                .zeit(),
            None => return Err(Abgelehnt("Anlagezeit fehlt".into())),
        };
        let daten = Abgleich::neu(nr, isin, order).map_err(|e| match e {
            super::Haltgrund::Korrektur => korrektur(),
            _ => Abgelehnt(format!("Brokerbeleg unvollständig: {e:?}")),
        })?;
        if daten.ausfuehrungen.len() != anzahl {
            return Err(Abgelehnt("Doppelte Ausführungskennung".into()));
        }
        if let Some(alt) = stand.echt_abgleiche.get(&nr)
            && (daten.korrigiert(&alt.daten)
                || (!lage.zustand.offen()
                    && (daten.status != alt.daten.status
                        || daten.ausfuehrungen != alt.daten.ausfuehrungen)))
        {
            return Err(korrektur());
        }
        if !passt {
            return Err(Abgelehnt(
                "Weitere Positionen weichen vom Journal ab".into(),
            ));
        }
        Ok(Self {
            referenz,
            kontrakt,
            angelegt,
            referenzzeit,
            daten,
        })
    }

    pub(crate) fn kostenhalt(&self) -> String {
        format!("echt-kostenhalt-v1;{}", self.text())
    }

    pub(crate) fn text(&self) -> String {
        format!(
            "{};{};{}{};{}",
            self.referenz,
            self.kontrakt,
            if self.referenzzeit { "ref=" } else { "" },
            self.angelegt,
            Eintrag::Abgleich(self.daten.clone()).text()
        )
    }

    fn lies(text: &str) -> Option<Self> {
        let mut f = text.splitn(4, ';');
        let referenz = f.next()?.into();
        let kontrakt = f.next()?.parse().ok()?;
        let wert = f.next()?;
        let referenzzeit = wert.starts_with("ref=");
        let angelegt = Zeitpunkt::lies(wert.strip_prefix("ref=").unwrap_or(wert))?;
        let Eintrag::Abgleich(daten) = Eintrag::lies(f.next()?)? else {
            return None;
        };
        Some(Self {
            referenz,
            kontrakt,
            angelegt,
            referenzzeit,
            daten,
        })
    }

    fn pruefe(&self, stand: &Stand) -> Result<Z, String> {
        let a = &self.daten;
        let absicht = stand
            .echt_absichten
            .get(&a.nr)
            .ok_or("Keine Echtgeldabsicht")?;
        let lage = stand.auftrag(a.nr).ok_or("Auftrag fehlt")?;
        if self.referenz != absicht.referenz()
            || Some(self.kontrakt) != absicht.kontrakt()
            || a.broker_id == 0
            || (self.referenzzeit && self.angelegt != absicht.zeit())
            || self.angelegt < absicht.zeit()
            || self.angelegt.frankfurt_tag() != absicht.zeit().frankfurt_tag()
            || !lage.zustand.beim_broker()
            || korrektur_ids(a.ausfuehrungen.keys().map(String::as_str))
        {
            return Err("Echtgeldbeleg passt nicht zum offenen Auftrag".into());
        }
        for (&nr, alt) in &stand.echt_abgleiche {
            if nr == a.nr {
                if self.kontrakt != alt.kontrakt
                    || self.referenzzeit != alt.referenzzeit
                    || self.angelegt != alt.angelegt
                    || a.broker_id != alt.daten.broker_id
                    || a.korrigiert(&alt.daten)
                {
                    return Err("Brokeridentität oder frühere Ausführung geändert".into());
                }
            } else if a.broker_id == alt.daten.broker_id
                || a.ausfuehrungen
                    .keys()
                    .any(|id| alt.daten.ausfuehrungen.contains_key(id))
            {
                return Err("Brokerkennung bereits vergeben".into());
            }
        }
        let mut stueck = 0_u64;
        let mut kosten = Cent::NULL;
        for b in a.ausfuehrungen.values() {
            if b.zeit < self.angelegt
                || b.zeit.frankfurt_tag() != self.angelegt.frankfurt_tag()
                || b.gebuehr.0 < 0
            {
                return Err("Ausführungszeit oder Gebühr ungültig".into());
            }
            stueck = stueck.checked_add(b.stueck).ok_or("Mengenüberlauf")?;
            kosten = kosten.checked_add(b.gebuehr).ok_or("Gebührenüberlauf")?;
        }
        if kosten
            > stand
                .echtgebuehr(a.nr, lage.beleg.richtung)
                .ok_or("Echtprofil fehlt")?
            && !(lage.beleg.richtung == depot_regelwerk::Richtung::Kauf
                && stand
                    .beobachtungen()
                    .iter()
                    .any(|(_, t)| t == &self.kostenhalt()))
        {
            return Err("Gebühren über dem Auftragsrahmen".into());
        }
        zielzustand(a.status, stueck, lage.beleg.stueck)
    }
}

pub(crate) fn anwenden(stand: &mut Stand, text: &str) -> Result<(), String> {
    let beleg = Echtbeleg::lies(text)
        .filter(|b| b.text() == text)
        .ok_or("Ungültiger Echtabgleich")?;
    let ziel = beleg.pruefe(stand)?;
    let a = &beleg.daten;
    let nr = a.nr;
    let lage = stand.auftrag(nr).ok_or("Auftrag fehlt")?;
    let isin = lage.beleg.isin.clone();
    if matches!(lage.zustand, Z::Gesendet | Z::Unbekannt) && ziel != Z::Abgelehnt {
        stand.melde(nr, &Meldung::Angenommen, None)?;
    }
    let alt = stand.echt_abgleiche.get(&nr);
    let mut neu: Vec<_> = a
        .ausfuehrungen
        .iter()
        .filter(|(id, _)| alt.is_none_or(|b| !b.daten.ausfuehrungen.contains_key(*id)))
        .collect();
    neu.sort_by_key(|(id, b)| (b.zeit, *id));
    for (_, b) in neu {
        let m = Meldung::Ausfuehrung(Ausfuehrung {
            stueck: b.stueck,
            kurs: b.kurs,
            gebuehr: b.gebuehr,
            kurszeit: None,
        });
        let stopp = stand.ausfuehrungsstopp(nr, &m)?;
        stand.melde_mit_gebuehrentag(nr, &m, stopp, b.zeit.frankfurt_tag())?;
    }
    if stand.auftrag(nr).map(|l| l.zustand) != Some(ziel) {
        let ende = match ziel {
            Z::Abgelehnt => Meldung::Abgelehnt,
            Z::Verfallen => Meldung::Verfallen,
            Z::Storniert => Meldung::Storniert,
            _ => return Err("Unpassender Auftragszustand".into()),
        };
        stand.melde(nr, &ende, None)?;
    }
    let topf = stand.toepfe().get(&TopfId::A).ok_or("Topf A fehlt")?;
    if topf.bargeld() != a.bargeld || topf.stueck(&isin) != a.bestand {
        return Err("Geld oder Bestand nach Abgleich abweichend".into());
    }
    stand.echt_abgleiche.insert(nr, beleg);
    Ok(())
}

impl Stand {
    /// Dauerhafte Identität aus dem letzten gebuchten Zwischenstand.
    pub fn echt_broker_id(&self, nr: u64) -> Option<u64> {
        let bekannt = self.echt_abgleiche.get(&nr).map(|b| b.daten.broker_id);
        let prefix = format!("echt-reststorno-v1;{nr};");
        self.beobachtungen()
            .iter()
            .filter_map(|(_, text)| text.strip_prefix(&prefix))
            .fold(bekannt, |alt, text| {
                let id = text.parse::<u64>().unwrap_or_default();
                Some(if alt.is_some_and(|b| b != id) { 0 } else { id })
            })
    }

    /// Ein beim Start bezifferter Überschuss gehört nie zum Handelsbudget.
    pub fn echte_reserve(&self, konto: &str) -> Result<Option<Cent>, &'static str> {
        let fehler = "Startbeleg des Echtjournals passt nicht zum Konto.";
        let mut start = self
            .beobachtungen()
            .iter()
            .filter_map(|(_, text)| text.strip_prefix("echt-start-v1;"));
        let Some(text) = start.next() else {
            return Ok(None);
        };
        let (hash, rest) = text.split_once(';').ok_or(fehler)?;
        let cent = rest.parse::<i64>().map_err(|_| fehler)?;
        if start.next().is_some()
            || hash != depot_kern::abdruck::sha256_hex(konto.as_bytes())
            || cent < 0
            || self.echtprofil().is_none()
            || self.toepfe().len() != 1
        {
            return Err(fehler);
        }
        Ok(Some(Cent(cent)))
    }

    /// Vergleicht den vollständigen Bestand mit den bereits belegten Kontrakten.
    /// Ohne eindeutige Bindung gibt es keinen positiven Abgleich.
    pub fn echtbestand_passt(
        &self,
        konto: &str,
        geld: Cent,
        bestand: &std::collections::BTreeMap<i32, u64>,
    ) -> bool {
        let Some(topf) = self.toepfe().get(&TopfId::A) else {
            return false;
        };
        if topf.bargeld() != geld || self.offene_auftraege().next().is_some() {
            return false;
        }
        let mut ids = std::collections::BTreeMap::new();
        let mut werte = std::collections::BTreeMap::new();
        for (&nr, alt) in &self.echt_abgleiche {
            let Some(lage) = self.auftrag(nr) else {
                return false;
            };
            let Some(a) = self.echt_absichten.get(&nr) else {
                return false;
            };
            let Ok(id) = i32::try_from(alt.kontrakt) else {
                return false;
            };
            let isin = &lage.beleg.isin;
            if Versandabsicht::neu(konto, nr, a.zeit(), a.frist(), a.kontrakt()).as_ref() != Some(a)
                || ids.insert(id, isin).is_some_and(|i| i != isin)
                || werte.insert(isin, id).is_some_and(|k| k != id)
            {
                return false;
            }
        }
        bestand.len() == topf.positionen().len()
            && bestand
                .iter()
                .all(|(id, n)| *n > 0 && ids.get(id).is_some_and(|i| topf.stueck(i) == *n))
    }

    /// Die Antwort muss alle bereits gebuchten Ausführungen dieses Tages enthalten.
    pub fn echte_tagesbelege_vollstaendig(
        &self,
        tag: depot_kern::Datum,
        ids: &std::collections::BTreeSet<&str>,
    ) -> bool {
        self.echt_abgleiche.values().all(|alt| {
            alt.daten
                .ausfuehrungen
                .iter()
                .all(|(id, b)| b.zeit.frankfurt_tag() != Some(tag) || ids.contains(id.as_str()))
        })
    }

    /// Nur tatsächlich vom Gateway gelieferte Ausführungen vergleichen. Ein fehlender
    /// historischer Datensatz ist weder eine Stornierung noch eine Korrektur.
    pub fn echtfuellung_passt(
        &self,
        konto: &str,
        referenz: &str,
        broker_id: u64,
        kontrakt: u64,
        richtung: depot_regelwerk::Richtung,
        fund: &crate::ibkr_auftrag::Ausfuehrungsnachweis,
    ) -> bool {
        fund.gebuehr.is_some()
            && self.echtteil_passt(konto, referenz, broker_id, kontrakt, richtung, fund)
    }

    /// Nur zur Widerspruchsprüfung während des Empfangs, nie zur Buchung.
    pub fn echtteil_passt(
        &self,
        konto: &str,
        referenz: &str,
        broker_id: u64,
        kontrakt: u64,
        richtung: depot_regelwerk::Richtung,
        fund: &crate::ibkr_auftrag::Ausfuehrungsnachweis,
    ) -> bool {
        self.echt_abgleiche.iter().any(|(&nr, alt)| {
            let Some(a) = self.echt_absichten.get(&nr) else {
                return false;
            };
            alt.referenz == referenz
                && alt.daten.broker_id == broker_id
                && alt.kontrakt == kontrakt
                && Versandabsicht::neu(konto, nr, a.zeit(), a.frist(), a.kontrakt()).as_ref()
                    == Some(a)
                && self
                    .auftrag(nr)
                    .is_some_and(|l| l.beleg.richtung == richtung)
                && alt.daten.ausfuehrungen.get(&fund.id).is_some_and(|b| {
                    b.platz == fund.platz
                        && b.zeit == fund.zeit
                        && b.stueck == fund.stueck
                        && b.kurs == fund.kurs
                        && fund.gebuehr.is_none_or(|g| g == b.gebuehr)
                })
        })
    }

    pub(crate) fn gebuchte_teile(&self, nr: u64) -> impl Iterator<Item = (&str, u64, Cent)> {
        self.echt_abgleiche.get(&nr).into_iter().flat_map(|alt| {
            alt.daten
                .ausfuehrungen
                .iter()
                .map(|(id, f)| (id.as_str(), f.stueck, f.gebuehr))
        })
    }

    pub(crate) fn pruefe_teilids(
        &self,
        nr: u64,
        broker: u64,
        ids: &std::collections::BTreeSet<&str>,
        ende: bool,
    ) -> bool {
        !korrektur_ids(ids.iter().copied())
            && self.echt_abgleiche.iter().all(|(&n, alt)| {
                if n != nr {
                    return alt.daten.broker_id != broker
                        && alt
                            .daten
                            .ausfuehrungen
                            .keys()
                            .all(|id| !ids.contains(id.as_str()));
                }
                alt.daten.broker_id == broker
                    && alt
                        .daten
                        .ausfuehrungen
                        .keys()
                        .all(|id| !ende || ids.contains(id.as_str()))
            })
    }

    /// Eine neue Teilfüllung darf auf den vollständigen Orderbeleg warten.
    /// Bereits gebuchte Kennungen und ihre Revisionen sind nie neue Füllungen.
    pub fn echtfuellung_ausstehend(
        &self,
        konto: &str,
        referenz: &str,
        broker_id: u64,
        kontrakt: u64,
        richtung: depot_regelwerk::Richtung,
        id: &str,
    ) -> bool {
        if broker_id == 0
            || self.echt_abgleiche.values().any(|alt| {
                alt.daten
                    .ausfuehrungen
                    .keys()
                    .any(|alt_id| alt_id == id || korrektur_ids([alt_id.as_str(), id]))
            })
        {
            return false;
        }
        self.offene_auftraege().any(|lage| {
            let nr = lage.beleg.nr;
            let Some(a) = self.echt_absichten.get(&nr) else {
                return false;
            };
            lage.zustand.beim_broker()
                && lage.beleg.richtung == richtung
                && a.referenz() == referenz
                && a.kontrakt() == Some(kontrakt)
                && Versandabsicht::neu(konto, nr, a.zeit(), a.frist(), a.kontrakt()).as_ref()
                    == Some(a)
                && self
                    .echt_abgleiche
                    .iter()
                    .all(|(&andere, alt)| (andere == nr) == (alt.daten.broker_id == broker_id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Ausfuehrungsbeleg;
    use super::*;
    use crate::{Art, KontoStatus};
    use depot_regelwerk::Richtung;

    fn versand(nr: u64, richtung: &str) -> Result<(String, Echtbeleg), String> {
        let zeit = Zeitpunkt::lies("2026-12-23T10:00:00Z").ok_or("Zeit")?;
        let frist = Zeitpunkt::lies("2026-12-23T10:01:00Z").ok_or("Frist")?;
        let absicht = Versandabsicht::neu("U12345", nr, zeit, frist, Some(123)).ok_or("Absicht")?;
        let text = absicht.text(
            "U12345",
            &format!("{nr};A;IE00B4L5Y983;{richtung};100;9600;Umschichtung"),
        );
        let beleg = Echtbeleg {
            referenz: absicht.referenz().into(),
            kontrakt: 123,
            angelegt: zeit,
            referenzzeit: true,
            daten: Abgleich {
                nr,
                broker_id: nr,
                status: KontoStatus::Offen,
                bargeld: Cent(615_800),
                bestand: 40,
                ausfuehrungen: std::collections::BTreeMap::new(),
            },
        };
        Ok((text, beleg))
    }

    fn fuellung(zeit: Zeitpunkt, stueck: u64, cent: i64) -> Ausfuehrungsbeleg {
        Ausfuehrungsbeleg {
            platz: "IBIS".into(),
            zeit,
            stueck,
            kurs: Cent(9600),
            gebuehr: Cent(cent),
        }
    }

    #[test]
    fn nur_ein_nie_gesendeter_versuch_laesst_den_erstkauf_frei() -> Result<(), String> {
        let (text, _) = versand(1, "Kauf")?;
        let mut s = Stand::im_format(crate::FORMAT);
        s.anwenden(Art::Topf, "A;1000000;")?;
        s.anwenden(Art::EchtVersand, &text)?;
        assert_eq!(s.echtgebuehr(2, Richtung::Kauf), Some(Cent(218)));
        let mut unklar = s.clone();
        unklar.melde(1, &Meldung::Unbekannt, None)?;
        assert_eq!(unklar.echtgebuehr(2, Richtung::Kauf), Some(Cent(218)));
        s.melde(1, &Meldung::NichtGesendet, None)?;
        assert_eq!(s.echtgebuehr(2, Richtung::Kauf), Some(Cent(600)));
        Ok(())
    }

    #[test]
    fn teilfuellung_wiederanlauf_und_verkauf() -> Result<(), String> {
        let (text, mut b) = versand(1, "Kauf")?;
        b.daten
            .ausfuehrungen
            .insert("ABC".into(), fuellung(b.angelegt, 40, 200));
        let erste = b.text();
        let lesen = || -> Result<Stand, String> {
            let mut s = Stand::im_format(crate::FORMAT);
            s.anwenden(Art::Topf, "A;1000000;")?;
            s.anwenden(Art::EchtVersand, &text)?;
            s.anwenden(Art::EchtAbgleich, &erste)?;
            Ok(s)
        };
        assert_eq!(lesen()?.echtgebuehr(1, Richtung::Kauf), Some(Cent(600)));
        let mut s = lesen()?;
        assert_eq!(s.echtgebuehr(2, Richtung::Kauf), Some(Cent(218)));
        b.daten.status = KontoStatus::Gefuellt;
        b.daten.bestand = 100;
        b.daten.bargeld = Cent(39_399);
        b.daten
            .ausfuehrungen
            .insert("DEF".into(), fuellung(b.angelegt, 60, 401));
        assert_eq!(
            b.pruefe(&s).err().as_deref(),
            Some("Gebühren über dem Auftragsrahmen")
        );
        b.daten.bargeld = Cent(39_490);
        b.daten
            .ausfuehrungen
            .insert("DEF".into(), fuellung(b.angelegt, 60, 310));
        s.anwenden(Art::EchtAbgleich, &b.text())?;
        let (verkauf, mut v) = versand(2, "Verkauf")?;
        s.anwenden(Art::EchtVersand, &verkauf)?;
        v.daten.status = KontoStatus::Gefuellt;
        v.daten.bestand = 0;
        v.daten.bargeld = Cent(998_980);
        v.daten
            .ausfuehrungen
            .insert("GHI".into(), fuellung(v.angelegt, 100, 510));
        s.anwenden(Art::EchtAbgleich, &v.text())
    }
}
