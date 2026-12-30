//! Ein Vortagsbeleg bestätigt nur den Bestand. Die Historie bleibt unbelegt.
use super::{
    Bereich, Cent, Haltgrund, LANGFRIST, Papier, Papierpilot, Pilotabfrage, Pilotfehler, Probe,
    Stand, Zeitpunkt, ausgangskonto,
};
const STOP: &str = "Vortagsprobe ungeklärt. Papierkonto und Tagesauszug prüfen.";
impl Stand {
    pub fn vortage_unbelegt(&self) -> u64 {
        self.vortage
    }

    pub fn vortag_soll(&self, konto: &str, zeit: Zeitpunkt) -> Result<Cent, &'static str> {
        let p = self.letzter_ibkr_pilot().ok_or(STOP)?;
        let tag = p.versand.zeit.frankfurt_tag().ok_or(STOP)?;
        if p.versand.nr != self.vortage.saturating_add(1)
            || p.versand.nr != self.letzte_kennung()
            || p.versand.konto != konto
            || p.versand.probe == Probe::Fuellung
            || p.abgleich.is_some()
            || p.storno_versuch.is_some()
            || !matches!(
                p.halt,
                None | Some(
                    Haltgrund::KeineAntwort
                        | Haltgrund::Unvollstaendig
                        | Haltgrund::KeinEindeutigerAuftrag
                )
            )
            || zeit.frankfurt_tag().ok_or(STOP)? <= tag
            || !ausgangskonto(self)
            || self.ibkr_papier_geldbewegungen().any(|g| g.tag() >= tag)
        {
            return Err(STOP);
        }
        LANGFRIST
            .startkapital
            .checked_add(self.ibkr_papier_ueberschuss(konto)?)
            .ok_or(STOP)
    }
}
fn text(nr: u64, zeit: Zeitpunkt, soll: Cent) -> String {
    format!(
        "{nr};{};position=0;offen=0;eur={};netto={};verlauf-unbelegt",
        zeit.sekunden(),
        soll.0,
        soll.0
    )
}
pub(crate) fn anwenden(stand: &mut Stand, inhalt: &str) -> Result<(), String> {
    let zeit = inhalt
        .split(';')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or(STOP)?;
    let p = stand.letzter_ibkr_pilot().ok_or(STOP)?;
    let nr = p.versand.nr;
    if text(nr, zeit, stand.vortag_soll(&p.versand.konto, zeit)?) != inhalt {
        return Err(STOP.into());
    }
    stand.vortag_schliessen(nr)
}
impl Papierpilot {
    /// Nur nach beidseitig leerer Ordersicht, leerem Bestand und übereinstimmenden EUR-Summen.
    pub fn belege_vortag(
        &mut self,
        bereich: &Bereich<Papier>,
        abfrage: &Pilotabfrage,
        zeit: Zeitpunkt,
        soll: Cent,
    ) -> Result<(), Pilotfehler> {
        let _sperre =
            crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
        self.pruefe_halt()?;
        if &Bereich::<Papier>::laden(&self.daten).map_err(Pilotfehler::Bereich)? != bereich
            || bereich.konto() != self.konto
            || self
                .stand()
                .pilotabfrage(&self.konto)
                .map_err(Pilotfehler::Vorpruefung)?
                .as_ref()
                != Some(abfrage)
            || self.stand().vortag_soll(&self.konto, zeit) != Ok(soll)
        {
            return Err(Pilotfehler::Vorpruefung(STOP));
        }
        self.journal
            .schreibe_vortag(&text(abfrage.nr, zeit, soll))?;
        Ok(())
    }
}
