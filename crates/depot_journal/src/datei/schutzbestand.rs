//! Ein Schutzstand ist keine Ausführung. Die Referenz bindet Konto, Kontrakt,
//! Auftragsnummer und Versandzeit. Der Journalgriff bleibt während des Paars
//! exklusiv. Ein abgerissener Abruf darf nicht durch einen alten Beleg verschwinden.
use super::{Journal, JournalFehler};
use crate::{
    bereich::{Bereich, Echt},
    echtversand::Versandabsicht,
    ibkr_auftrag::Brokerorder,
};
use depot_kern::TopfId;

fn unklar() -> JournalFehler {
    JournalFehler::Halt(
        "Schutzbestand widersprüchlich oder Prüfung unterbrochen. Kauf und Reserve bleiben offen."
            .into(),
    )
}

impl Journal {
    fn schutzgrenze(&self, a: &Versandabsicht, id: u64) -> Result<Option<u64>, JournalFehler> {
        let prefix = format!("echt-bestand-v1;{};", a.referenz());
        let mut hoch: Option<u64> = None;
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
                (true, "Ausfall") => begonnen = false,
                (true, n) => {
                    let n = n.parse::<u64>().map_err(|_| unklar())?;
                    hoch = Some(hoch.unwrap_or_default().max(n));
                    begonnen = false;
                }
                _ => return Err(unklar()),
            }
        }
        if begonnen {
            return Err(unklar());
        }
        Ok(hoch)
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

    /// Liest nur ein vollständig geprüftes Auszugspaar. Kein Messwert bei Abruffehler.
    pub fn schutzbestand<T>(
        &mut self,
        b: &Bereich<Echt>,
        a: &Versandabsicht,
        id: u64,
        lesen: impl FnOnce() -> Option<(u64, T)>,
    ) -> Result<Option<T>, JournalFehler> {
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
        let hoch = self.schutzgrenze(a, id)?.unwrap_or(gebucht).max(gebucht);
        let tag = a.zeit().frankfurt_tag().ok_or_else(unklar)?;
        let prefix = format!("echt-bestand-v1;{};{id};", a.referenz());
        self.beobachte(tag, &format!("{prefix}Start"))?;
        let Some((n, daten)) = lesen() else {
            self.beobachte(tag, &format!("{prefix}Ausfall"))?;
            return Ok(None);
        };
        self.beobachte(tag, &format!("{prefix}{n}"))?;
        if n < hoch || n > maximum {
            crate::bereichshalt::setzen(b.daten()).map_err(JournalFehler::Halt)?;
            return Err(unklar());
        }
        Ok(Some(daten))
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
        let Some(hoch) = self.schutzgrenze(&a, order.broker_id)? else {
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
