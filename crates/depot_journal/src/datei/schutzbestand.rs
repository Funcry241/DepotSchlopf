//! Ein Schutzstand ist keine Ausführung. Die Referenz bindet Konto, Kontrakt,
//! Auftragsnummer und Versandzeit. Der Journalgriff bleibt während des Paars
//! exklusiv. Ein abgerissener Abruf darf nicht durch einen alten Beleg verschwinden.
use super::{Journal, JournalFehler};
use crate::ibkr_auftrag::Ausfuehrungsnachweis;
use crate::{
    bereich::{Bereich, Echt},
    echtversand::Versandabsicht,
    ibkr_auftrag::{Brokerausfall, Brokerorder},
};
use depot_kern::{Cent, TopfId};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, io::Write};

/// Nur ein vollständig protokollierter Bestandswiderspruch mit gesetztem
/// Halt darf zum Reststorno führen. Journalfehler bleiben davon getrennt.
#[derive(Debug)]
pub enum Schutzbefund<T> {
    Abruf(Option<T>),
    Widerspruch,
}

#[derive(Default)]
struct Schutzstand {
    hoch: Option<u64>,
    zuletzt: Option<String>,
    unterbrochen: bool,
}

impl Schutzstand {
    fn vollstaendig(self) -> Result<Self, JournalFehler> {
        if self.unterbrochen {
            Err(unklar())
        } else {
            Ok(self)
        }
    }
}

fn unklar() -> JournalFehler {
    JournalFehler::Halt(
        "Schutzbestand widersprüchlich oder Prüfung unterbrochen. Kauf und Reserve bleiben offen."
            .into(),
    )
}

impl Journal {
    fn schutzstand(&self, a: &Versandabsicht, id: u64) -> Result<Schutzstand, JournalFehler> {
        let prefix = format!("echt-bestand-v1;{};", a.referenz());
        let mut stand = Schutzstand::default();
        let mut begonnen = false;
        for text in self
            .stand()
            .beobachtungen()
            .iter()
            .filter_map(|(_, t)| t.strip_prefix(&prefix))
        {
            let (kennung, wert) = text.split_once(';').ok_or_else(unklar)?;
            if kennung.parse() != Ok(id) {
                return Err(unklar());
            }
            match (begonnen, wert) {
                (false, "Start") => begonnen = true,
                (true, "Ausfall") => {
                    stand.zuletzt = Some(wert.to_owned());
                    begonnen = false;
                }
                (true, n) => {
                    let n = n.parse::<u64>().map_err(|_| unklar())?;
                    stand.hoch = Some(stand.hoch.unwrap_or_default().max(n));
                    stand.zuletzt = Some(wert.to_owned());
                    begonnen = false;
                }
                _ => return Err(unklar()),
            }
        }
        let marker = self.pfad.with_file_name("schutzabruf.txt");
        super::kein_link_im_pfad(&marker)?;
        if super::datei_da(&marker)? {
            if fs::read_to_string(&marker).map_err(|_| unklar())? != format!("{prefix}{id};Start\n")
            {
                return Err(unklar());
            }
            begonnen = true;
        }
        stand.unterbrochen = begonnen;
        Ok(stand)
    }

    /// Nur ein eindeutig zur Absicht und Broker-ID gehörender Abriss erlaubt
    /// nach Setzen des Halts die erneute Identitätsprüfung für den Reststorno.
    pub fn schutzabriss(&self, a: &Versandabsicht, id: u64) -> Result<bool, JournalFehler> {
        if id == 0
            || self.echtversand_absicht(a.nr()).as_ref() != Some(a)
            || self
                .stand()
                .echt_broker_id(a.nr())
                .is_some_and(|alt| alt != id)
            || self.stand().auftrag(a.nr()).is_none_or(|l| {
                !l.zustand.beim_broker() || l.beleg.richtung != depot_regelwerk::Richtung::Kauf
            })
        {
            return Err(unklar());
        }
        Ok(self.schutzstand(a, id)?.unterbrochen)
    }

    fn grenzen(&self, nr: u64) -> Result<(u64, u64), JournalFehler> {
        let lage = self.stand().auftrag(nr).ok_or_else(unklar)?;
        let gebucht = self
            .stand()
            .toepfe()
            .get(&TopfId::A)
            .ok_or_else(unklar)?
            .stueck(&lage.beleg.isin);
        let anfang = gebucht.checked_sub(lage.gefuellt()).ok_or_else(unklar)?;
        Ok((
            gebucht,
            anfang.checked_add(lage.beleg.stueck).ok_or_else(unklar)?,
        ))
    }

    /// Auch ein einzelner Empfang außerhalb dieser Grenzen widerspricht
    /// dem Journal. Ein Teilauszug darf die Grenzen niemals fortschreiben.
    pub fn schutzgrenzen(
        &self,
        a: &Versandabsicht,
        id: u64,
    ) -> Result<std::ops::RangeInclusive<u64>, JournalFehler> {
        let (gebucht, maximum) = self.grenzen(a.nr())?;
        let hoch = self
            .schutzstand(a, id)?
            .vollstaendig()?
            .hoch
            .unwrap_or(gebucht)
            .max(gebucht);
        Ok(hoch..=maximum)
    }

    /// Liest nur ein vollständig geprüftes Auszugspaar. Kein Messwert bei Abruffehler.
    pub fn schutzbestand<T>(
        &mut self,
        b: &Bereich<Echt>,
        a: &Versandabsicht,
        id: u64,
        lesen: impl FnOnce() -> Option<(u64, T)>,
    ) -> Result<Option<T>, JournalFehler> {
        match self.schutzbefund(b, a, id, || lesen().ok_or(Brokerausfall::KeineAntwort))? {
            Schutzbefund::Abruf(wert) => Ok(wert),
            Schutzbefund::Widerspruch => Err(unklar()),
        }
    }

    /// Die Auftragsstelle muss beim Widerspruch den Haltpfad durchlaufen.
    pub fn schutzbefund<T>(
        &mut self,
        b: &Bereich<Echt>,
        a: &Versandabsicht,
        id: u64,
        lesen: impl FnOnce() -> Result<(u64, T), Brokerausfall>,
    ) -> Result<Schutzbefund<T>, JournalFehler> {
        let nr = a.nr();
        if self.pfad != b.daten().join("journal.txt")
            || id == 0
            || a.kontrakt().is_none()
            || Versandabsicht::neu(b.konto(), nr, a.zeit(), a.frist(), a.kontrakt()).as_ref()
                != Some(a)
            || self.echtversand_absicht(nr).as_ref() != Some(a)
            || self.stand().echt_broker_id(nr).is_some_and(|alt| alt != id)
            || self.stand().auftrag(nr).is_none_or(|l| {
                !l.zustand.beim_broker() || l.beleg.richtung != depot_regelwerk::Richtung::Kauf
            })
        {
            return Err(unklar());
        }
        let (gebucht, maximum) = self.grenzen(nr)?;
        let stand = self.schutzstand(a, id)?.vollstaendig()?;
        let hoch = stand.hoch.unwrap_or(gebucht).max(gebucht);
        let tag = a.zeit().frankfurt_tag().ok_or_else(unklar)?;
        let prefix = format!("echt-bestand-v1;{};{id};", a.referenz());
        // Der Ausgang ist vor dem Lesen unbekannt. Nur der flüchtige
        // Prüfvermerk muss bei jedem Abruf absturzfest gesetzt werden.
        // Ein früherer Vermerk wird niemals überschrieben oder weggeräumt.
        let marker = self.pfad.with_file_name("schutzabruf.txt");
        let mut f = fs::File::create_new(&marker).map_err(|_| unklar())?;
        writeln!(f, "{prefix}Start")
            .and_then(|()| f.sync_all())
            .map_err(|_| unklar())?;
        drop(f);
        super::verzeichnis_sync(&marker).map_err(JournalFehler::Halt)?;
        let paar = match lesen() {
            Ok(paar) => Some(paar),
            Err(Brokerausfall::KeineAntwort) => None,
            Err(_) => {
                // Keine sichere Orderidentität: Halt vor Entfernen des
                // Abrufvermerks. Niemals als Bestand oder Timeout behandeln.
                if !crate::bereichshalt::ist_bereichshalt(b.daten(), b.daten())
                    .map_err(JournalFehler::Halt)?
                {
                    crate::bereichshalt::setzen(b.daten()).map_err(JournalFehler::Halt)?;
                }
                fs::remove_file(&marker).map_err(|_| unklar())?;
                super::verzeichnis_sync(&marker).map_err(JournalFehler::Halt)?;
                return Err(unklar());
            }
        };
        let wert = paar
            .as_ref()
            .map_or_else(|| "Ausfall".to_owned(), |(n, _)| n.to_string());
        // Das bisherige Paarformat bleibt lesbar. Ein Wechsel zurück zum
        // früheren Wert ist ein neuer Beleg, auch nach einem Abrufausfall.
        if stand.zuletzt.as_ref() != Some(&wert) {
            self.beobachte(tag, &format!("{prefix}Start"))?;
            self.beobachte(tag, &format!("{prefix}{wert}"))?;
        }
        let widerspruch = paar
            .as_ref()
            .is_some_and(|(n, _)| *n < hoch || *n > maximum);
        if widerspruch
            && !crate::bereichshalt::ist_bereichshalt(b.daten(), b.daten())
                .map_err(JournalFehler::Halt)?
        {
            crate::bereichshalt::setzen(b.daten()).map_err(JournalFehler::Halt)?;
        }
        fs::remove_file(&marker).map_err(|_| unklar())?;
        super::verzeichnis_sync(&marker).map_err(JournalFehler::Halt)?;
        if widerspruch {
            return Ok(Schutzbefund::Widerspruch);
        }
        Ok(Schutzbefund::Abruf(paar.map(|(_, daten)| daten)))
    }

    pub(super) fn pruefe_schutzbestand(
        &self,
        nr: u64,
        order: &Brokerorder,
    ) -> Result<(), JournalFehler> {
        if order.richtung != depot_regelwerk::Richtung::Kauf {
            return Ok(());
        }
        let a = self.echtversand_absicht(nr).ok_or_else(unklar)?;
        let Some(hoch) = self.schutzstand(&a, order.broker_id)?.vollstaendig()?.hoch else {
            return Ok(());
        };
        let lage = self.stand().auftrag(nr).ok_or_else(unklar)?;
        let ist = order
            .auszug
            .bestand
            .get(&lage.beleg.isin)
            .copied()
            .unwrap_or_default();
        let (gebucht, maximum) = self.grenzen(nr)?;
        let belegt = order
            .ausfuehrungen
            .iter()
            .try_fold(
                gebucht.checked_sub(lage.gefuellt()).ok_or_else(unklar)?,
                |summe, f| summe.checked_add(f.stueck),
            )
            .ok_or_else(unklar)?;
        if ist < hoch || ist > maximum || belegt != ist {
            return Err(unklar());
        }
        Ok(())
    }
}

// Ein Streampräfix ist kein Kontoauszug. Die belegten IDs und Kosten
// bleiben trotzdem im bestehenden V3-Format gebunden, auch bei Abriss.
#[derive(Default)]
struct Teilkosten {
    spuren: BTreeMap<String, (String, u64, Option<Cent>)>,
}
impl Teilkosten {
    fn provision(
        &mut self,
        stand: &crate::Stand,
        wert: Option<(&str, Cent)>,
        neu: &mut Vec<String>,
    ) -> Result<(), JournalFehler> {
        let Some((id, g)) = wert else { return Ok(()) };
        if g < Cent::NULL
            || stand
                .echt_abgleiche
                .values()
                .any(|alt| alt.gebuehr(id).is_some_and(|gebucht| gebucht != g))
        {
            return Err(unklar());
        }
        if let Some((spur, _, betrag)) = self.spuren.get_mut(id) {
            match betrag {
                Some(alt) if *alt != g => return Err(unklar()),
                None => {
                    *betrag = Some(g);
                    neu.push(format!("{spur};{}", g.0));
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn summen(
        &self,
        stand: &crate::Stand,
        nr: u64,
        broker: u64,
    ) -> Result<(u64, Cent), JournalFehler> {
        let mut alle: BTreeSet<_> = self.spuren.keys().map(String::as_str).collect();

        let mut menge = 0u64;
        let mut summe = Cent::NULL;
        for (id, n, g) in stand.gebuchte_teile(nr) {
            alle.insert(id);
            if !self.spuren.contains_key(id) {
                menge = menge.checked_add(n).ok_or_else(unklar)?;
            }
            if self.spuren.get(id).is_none_or(|(_, _, geb)| geb.is_none()) {
                summe = summe.checked_add(g).ok_or_else(unklar)?;
            }
        }
        if !stand.pruefe_teilids(nr, broker, &alle, false) {
            return Err(unklar());
        }
        for (_, n, g) in self.spuren.values() {
            menge = menge.checked_add(*n).ok_or_else(unklar)?;
            summe = summe
                .checked_add(g.unwrap_or(Cent::NULL))
                .ok_or_else(unklar)?;
        }
        Ok((menge, summe))
    }

    fn merke(
        &mut self,
        spur: &str,
        gebuehr: Option<Cent>,
        broker: u64,
    ) -> Result<(), JournalFehler> {
        let mut teile = spur.split(';');
        if teile.next().and_then(|v| v.parse::<u64>().ok()) != Some(broker) {
            return Err(unklar());
        }
        let id = teile.next().ok_or_else(unklar)?;
        let n = teile
            .nth(2)
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(unklar)?;
        let (alt, _, betrag) = self
            .spuren
            .entry(id.to_owned())
            .or_insert_with(|| (spur.to_owned(), n, None));
        if alt.as_str() != spur {
            return Err(unklar());
        }
        if let Some(g) = gebuehr
            && (g < Cent::NULL || *betrag.get_or_insert(g) != g)
        {
            return Err(unklar());
        }
        Ok(())
    }

    fn bisher(stand: &crate::Stand, nr: u64, broker: u64) -> Result<Self, JournalFehler> {
        let mut kosten = Self::default();
        let v1 = format!("echt-fuellung-v1;{nr};");
        let v2 = format!("echt-fuellungen-v2;{nr};");
        let v3 = format!("echt-fuellungen-v3;{nr};");
        for (_, t) in stand.beobachtungen() {
            if let Some(liste) = t.strip_prefix(&v3).filter(|s| !s.is_empty()) {
                for zeile in liste.split('|') {
                    let (spur, g) = zeile.rsplit_once(';').ok_or_else(unklar)?;
                    let betrag = if g == "?" {
                        None
                    } else {
                        Some(Cent(g.parse().map_err(|_| unklar())?))
                    };
                    kosten.merke(spur, betrag, broker)?;
                }
            } else if let Some(liste) = t.strip_prefix(&v1).or_else(|| t.strip_prefix(&v2)) {
                for spur in liste.split('|') {
                    kosten.merke(spur, None, broker)?;
                }
            }
        }
        Ok(kosten)
    }
}

impl Journal {
    pub fn schutzfuellungen(
        &mut self,
        konto: &str,
        a: &Versandabsicht,
        broker: u64,
        teil: &[Ausfuehrungsnachweis],
        ende: bool,
        provision: Option<(&str, Cent)>,
    ) -> Result<bool, JournalFehler> {
        let nr = a.nr();
        let stand = self.stand();
        let soll = &stand.auftrag(nr).ok_or_else(unklar)?.beleg;
        let tag = a.zeit().frankfurt_tag().ok_or_else(unklar)?;
        if Versandabsicht::neu(konto, nr, a.zeit(), a.frist(), a.kontrakt()).as_ref() != Some(a)
            || broker == 0
            || self.echtversand_absicht(nr).as_ref() != Some(a)
            || soll.richtung != depot_regelwerk::Richtung::Kauf
        {
            return Err(unklar());
        }
        let maximum = stand.echtgebuehr(nr, soll.richtung).ok_or_else(unklar)?;
        let mut kosten = Teilkosten::bisher(stand, nr, broker)?;
        let mut ids = BTreeSet::new();
        let mut neu = Vec::new();
        for f in teil {
            if !depot_kern::ibkr_papier::ausfuehrungs_id_gueltig(&f.id)
                || !ids.insert(f.id.as_str())
                || f.platz.contains([';', '|'])
                || f.platz.is_empty()
                || f.stueck == 0
                || f.kurs <= Cent::NULL
                || f.kurs > soll.limit
                || f.zeit < a.zeit()
                || f.zeit.frankfurt_tag() != Some(tag)
            {
                return Err(unklar());
            }
            let spur = format!(
                "{broker};{};{};{};{};{}",
                f.id, f.platz, f.zeit, f.stueck, f.kurs.0
            );
            if stand
                .echt_abgleiche
                .get(&nr)
                .and_then(|b| b.gebuehr(&f.id))
                .is_some()
                && !stand.echtteil_passt(
                    konto,
                    a.referenz(),
                    broker,
                    a.kontrakt().ok_or_else(unklar)?,
                    soll.richtung,
                    f,
                )
            {
                return Err(unklar());
            }
            let alt = kosten.spuren.get(&f.id);
            let aenderung =
                alt.is_none() || (alt.is_some_and(|(_, _, g)| g.is_none()) && f.gebuehr.is_some());
            kosten.merke(&spur, f.gebuehr, broker)?;
            if aenderung {
                neu.push(format!(
                    "{spur};{}",
                    f.gebuehr
                        .map_or_else(|| "?".to_string(), |g| g.0.to_string())
                ));
            }
        }
        kosten.provision(stand, provision, &mut neu)?;
        if ende && kosten.spuren.keys().any(|id| !ids.contains(id.as_str())) {
            return Err(unklar());
        }
        if ende && !stand.pruefe_teilids(nr, broker, &ids, true) {
            return Err(unklar());
        }
        let (menge, summe) = kosten.summen(stand, nr, broker)?;
        let zu_viel = menge > soll.stueck;
        if !neu.is_empty() {
            neu.sort_unstable();
            self.beobachte(tag, &format!("echt-fuellungen-v3;{nr};{}", neu.join("|")))?;
        }
        // Überschrittene Kosten sperren sofort. Ein widerspruchsfreier
        // Vollbeleg muss weiterhin die Kostenbuchung unter Halt erreichen.
        if summe > maximum {
            let pfad = self.pfad.parent().ok_or_else(unklar)?;
            if !crate::bereichshalt::ist_bereichshalt(pfad, pfad).map_err(JournalFehler::Halt)? {
                crate::bereichshalt::setzen(pfad).map_err(JournalFehler::Halt)?;
            }
        }
        if zu_viel {
            return Err(unklar());
        }
        Ok(summe > maximum)
    }
}

impl crate::Stand {
    /// Eine noch nicht gebuchte ID kann bereits im Bestand oder in einer
    /// Kostenbeobachtung stehen. Widersprechende Quellen sperren vor dem Abruf.
    pub fn schutzkennung(&self, a: &Versandabsicht) -> Result<Option<u64>, Brokerausfall> {
        let fehler = Brokerausfall::Unvollstaendig;
        let nr = a.nr();
        let mut bekannt = self.echt_broker_id(nr);
        let bestand = format!("echt-bestand-v1;{};", a.referenz());
        let spuren = [
            format!("echt-fuellung-v1;{nr};"),
            format!("echt-fuellungen-v2;{nr};"),
            format!("echt-fuellungen-v3;{nr};"),
        ];
        for (_, text) in self.beobachtungen() {
            let treffer = text
                .strip_prefix(&bestand)
                .or_else(|| spuren.iter().find_map(|p| text.strip_prefix(p)));
            if let Some(gruppe) = treffer.filter(|g| !g.is_empty()) {
                for teil in gruppe.split('|') {
                    let id = teil
                        .split_once(';')
                        .and_then(|(id, _)| id.parse::<u64>().ok())
                        .filter(|id| *id > 0)
                        .ok_or(fehler)?;
                    if *bekannt.get_or_insert(id) != id {
                        return Err(fehler);
                    }
                }
            }
        }
        if bekannt == Some(0) {
            return Err(fehler);
        }
        Ok(bekannt)
    }
}
