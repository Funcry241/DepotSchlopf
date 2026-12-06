//! Letzte erfolgreiche, rein lesende Identitätsprüfung am Echt-Gateway.
use depot_kern::Zeitpunkt;

use super::{Bereich, BereichFehler, Echt, einrichtung_sperren, lies};
use crate::datei::schreibe_atomar;

const DATEI: &str = "gateway-identitaet.txt";
const FORMAT: &str = "echt-gateway-identitaet-v1";

impl Bereich<Echt> {
    /// Historischer Identitätsbeleg für dieses Konto. Er belegt weder Salden noch Handelsrechte.
    pub fn letzte_gatewayidentitaet(&self) -> Result<Option<Zeitpunkt>, BereichFehler> {
        if Self::laden(&self.basis)?.as_ref() != Some(self) {
            return Err(BereichFehler::Kontobeleg);
        }
        let Some(text) = lies(&self.daten.join(DATEI))? else {
            return Ok(None);
        };
        let mut f = text.trim_end_matches('\n').split(';');
        if f.next() != Some(FORMAT) || f.next() != Some("4001") || f.next() != Some(self.konto()) {
            return Err(BereichFehler::Kontobeleg);
        }
        let zeit = f
            .next()
            .and_then(Zeitpunkt::lies)
            .ok_or(BereichFehler::Kontobeleg)?;
        if text != self.gatewaybeleg_text(zeit) {
            return Err(BereichFehler::Kontobeleg);
        }
        Ok(Some(zeit))
    }

    fn gatewaybeleg_text(&self, zeit: Zeitpunkt) -> String {
        format!("{FORMAT};{};{};{zeit}\n", self.port(), self.konto())
    }

    /// Schreibt nach dem lesenden Gateway-Abruf nur bei exakt einer passenden Kennung.
    /// Die Kontonummer bleibt im lokalen Beleg, der Export erhält nur den Zeitpunkt.
    pub fn belege_gatewayidentitaet(
        &self,
        port: u16,
        konten: &[String],
        zeit: Zeitpunkt,
    ) -> Result<(), BereichFehler> {
        if port != self.port() || !matches!(konten, [konto] if konto == self.konto()) {
            return Err(BereichFehler::Gateway);
        }
        let _sperre = einrichtung_sperren(&self.daten)?;
        if self
            .letzte_gatewayidentitaet()?
            .is_none_or(|alt| zeit > alt)
        {
            schreibe_atomar(
                &self.daten.join(DATEI),
                self.gatewaybeleg_text(zeit).as_bytes(),
            )
            .map_err(|_| BereichFehler::Kontobeleg)?;
        }
        Ok(())
    }
}
