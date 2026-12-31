//! Ein Schutzstand ist keine Ausführung. Die Referenz bindet Konto, Kontrakt,
//! Auftragsnummer und Versandzeit. Der Journalgriff bleibt während des Paars
//! exklusiv. Ein abgerissener Abruf darf nicht durch einen alten Beleg verschwinden.
use super::{Journal, JournalFehler};
use crate::{
    bereich::{Bereich, Echt},
    echtversand::Versandabsicht,
    ibkr_auftrag::{Brokerausfall, Brokerorder},
};
use depot_kern::TopfId;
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
