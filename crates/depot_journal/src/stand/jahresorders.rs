use depot_kern::{Datum, TopfId, Zeitpunkt};
use depot_regelwerk::{Anlass, Richtung};

use crate::jahresrahmen::Jahresrahmen;
use crate::{AuftragsZustand, Stand};

fn schutzverkauf(richtung: Richtung, anlass: Anlass) -> bool {
    richtung == Richtung::Verkauf && anlass.zwingend()
}

impl Stand {
    /// Freie Plätze zum Profilwert, ohne eine persönlich bestätigte Erhöhung.
    pub fn langfrist_orders_rest(&self, tag: Datum) -> Option<u8> {
        u8::try_from(self.langfrist_orders_rest_mit_rahmen(tag, Jahresrahmen::profil())?).ok()
    }

    /// Freie Plätze unter dem für Konto und Frankfurter Kalenderjahr geprüften Rahmen.
    pub fn langfrist_orders_rest_mit_rahmen(
        &self,
        tag: Datum,
        rahmen: Jahresrahmen,
    ) -> Option<u64> {
        if !self.hat_ibkr_papier_start() {
            return None;
        }
        let erstkauf = self.ausfuehrungsfolge.iter().find_map(|&(auftrag, _)| {
            let beleg = &self.auftraege.get(auftrag)?.beleg;
            (beleg.topf == TopfId::A && beleg.richtung == Richtung::Kauf).then_some(beleg.nr)
        });
        let belegt = self
            .auftraege
            .iter()
            .filter(|lage| {
                let beleg = &lage.beleg;
                beleg.topf == TopfId::A
                    && Some(beleg.nr) != erstkauf
                    && lage.zustand != AuftragsZustand::Verworfen
                    && !schutzverkauf(beleg.richtung, beleg.anlass)
                    && self
                        .ibkr_piloten
                        .get(&beleg.nr)
                        .and_then(crate::ibkr_auftrag::Pilotstand::versandjahr)
                        .or_else(|| {
                            lage.versand
                                .and_then(Zeitpunkt::frankfurt_tag)
                                .map(Datum::jahr)
                        })
                        .or_else(|| self.reservierungsjahr(beleg.nr))
                        .is_none_or(|jahr| jahr == tag.jahr())
            })
            .count();
        Some(
            rahmen
                .orders
                .saturating_sub(u64::try_from(belegt).unwrap_or(u64::MAX)),
        )
    }

    pub(crate) fn pruefe_langfrist_orderzahl(
        &self,
        richtung: Richtung,
        anlass: Anlass,
        tag: Datum,
        rahmen: Jahresrahmen,
    ) -> Result<(), String> {
        if schutzverkauf(richtung, anlass) {
            return Ok(());
        }
        match self.langfrist_orders_rest_mit_rahmen(tag, rahmen) {
            Some(0) => Err(format!(
                "Orderlimit für {} erreicht. Schutzverkäufe bleiben möglich.",
                tag.jahr()
            )),
            Some(_) => Ok(()),
            None => Err("Jahresorderrahmen: IBKR-Langfristprofil nicht belegt".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Art, Ausfuehrung, FORMAT, Meldung};
    use depot_kern::{Cent, Isin, messlatte::ibkr::LANGFRIST};

    fn profil() -> Result<Stand, String> {
        let mut stand = Stand::im_format(FORMAT);
        stand.anwenden(Art::IbkrPapierStart, "DU12345;100000")?;
        Ok(stand)
    }

    #[test]
    fn jahreslimit_zaehlt_versand_storno_und_verwerfen() -> Result<(), String> {
        let mut stand = profil()?;
        let tag = Datum::lies("2026-12-30").ok_or("Datum")?;
        let folgejahr = Datum::lies("2027-01-01").ok_or("Folgejahr")?;
        let limit = LANGFRIST.orders_je_jahr_max_ohne_erstkauf;
        let rahmen = Jahresrahmen::profil();
        assert_eq!(limit, 24);

        // Der Papierpilot erlaubt nur seine zwei einzelnen Proben. Hier werden die
        // Zustände einer künftigen längeren Folge im Kontowächter nachgestellt.
        stand
            .belege_auftrag("1;A;DE0007164600;Kauf;1;10000;Umschichtung;handelsbudget=2026:218")?;
        assert_eq!(stand.langfrist_orders_rest(tag), Some(23));
        stand.melde(1, &Meldung::Verworfen, None)?;
        assert_eq!(stand.langfrist_orders_rest(tag), Some(24));

        for nr in 2..=25 {
            stand.pruefe_langfrist_orderzahl(Richtung::Kauf, Anlass::Umschichtung, tag, rahmen)?;
            stand.belege_auftrag(&format!(
                "{nr};A;DE0007164600;Kauf;1;10000;Umschichtung;handelsbudget=2026:218"
            ))?;
            for meldung in [Meldung::Gesendet, Meldung::Angenommen, Meldung::Storniert] {
                stand.melde(nr, &meldung, None)?;
            }
        }
        assert_eq!(stand.langfrist_orders_rest(tag), Some(0));
        assert_eq!(stand.langfrist_orders_rest(folgejahr), Some(24));
        assert_eq!(stand.handelsbudget_rest(TopfId::A, tag), 4_000);
        assert!(
            stand
                .pruefe_langfrist_orderzahl(Richtung::Kauf, Anlass::Umschichtung, tag, rahmen)
                .is_err()
        );
        assert!(
            stand
                .pruefe_langfrist_orderzahl(Richtung::Verkauf, Anlass::Umschichtung, tag, rahmen)
                .is_err()
        );

        stand.pruefe_langfrist_orderzahl(Richtung::Verkauf, Anlass::Notbremse, tag, rahmen)?;

        let erhoeht = Jahresrahmen {
            orders: 300,
            ..rahmen
        };
        assert_eq!(
            stand.langfrist_orders_rest_mit_rahmen(tag, erhoeht),
            Some(276)
        );
        stand.pruefe_langfrist_orderzahl(Richtung::Kauf, Anlass::Umschichtung, tag, erhoeht)?;
        let topf = stand.toepfe.get_mut(&TopfId::A).ok_or("Langfristtopf")?;
        topf.setze_bestand(Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?, 1);
        stand
            .belege_auftrag("26;A;DE0007164600;Verkauf;1;10000;Notbremse;handelsbudget=2026:218")?;
        assert_eq!(stand.langfrist_orders_rest(tag), Some(0));
        assert_eq!(stand.langfrist_orders_rest(folgejahr), Some(24));
        assert_eq!(Stand::default().langfrist_orders_rest(tag), None);
        Ok(())
    }

    #[test]
    fn versandjahr_in_frankfurt_geht_vor_reservierungsjahr() -> Result<(), String> {
        let mut stand = profil()?;
        let alt = Datum::lies("2026-12-31").ok_or("Datum")?;
        let neu = Datum::lies("2027-01-01").ok_or("Folgejahr")?;
        let versand = Zeitpunkt::lies("2026-12-31T23:30:00Z").ok_or("Versandzeit")?;
        let frist = Zeitpunkt::lies("2027-01-04T16:30:00Z").ok_or("Frist")?;
        stand
            .belege_auftrag("1;A;DE0007164600;Kauf;1;10000;Umschichtung;handelsbudget=2026:218")?;
        assert_eq!(stand.langfrist_orders_rest(alt), Some(23));
        stand.melde(1, &Meldung::GesendetAm(versand, frist), None)?;
        assert_eq!(stand.langfrist_orders_rest(alt), Some(24));
        assert_eq!(stand.langfrist_orders_rest(neu), Some(23));
        assert_eq!(stand.reservierungsjahr(1), Some(2026));
        Ok(())
    }

    #[test]
    fn teilausfuehrungen_ueber_den_jahreswechsel_bleiben_ein_auftrag() -> Result<(), String> {
        let mut stand = profil()?;
        let alt = Datum::lies("2026-12-30").ok_or("Datum")?;
        let neu = Datum::lies("2027-01-04").ok_or("Folgejahr")?;
        let fuellung = Meldung::Ausfuehrung(Ausfuehrung {
            stueck: 1,
            kurs: Cent(10_000),
            gebuehr: Cent(100),
            kurszeit: None,
        });
        stand
            .belege_auftrag("1;A;DE0007164600;Kauf;1;10000;Umschichtung;handelsbudget=2026:218")?;
        stand.melde(1, &Meldung::Gesendet, None)?;
        stand.melde(1, &Meldung::Angenommen, None)?;
        stand.melde_mit_gebuehrentag(1, &fuellung, None, Some(alt))?;
        assert_eq!(stand.langfrist_orders_rest(alt), Some(24));

        stand
            .belege_auftrag("2;A;DE0007164600;Kauf;2;10000;Umschichtung;handelsbudget=2026:218")?;
        stand.melde(2, &Meldung::Gesendet, None)?;
        stand.melde(2, &Meldung::Angenommen, None)?;
        stand.melde_mit_gebuehrentag(2, &fuellung, None, Some(alt))?;
        assert_eq!(stand.langfrist_orders_rest(alt), Some(23));
        stand.melde_mit_gebuehrentag(2, &fuellung, None, Some(neu))?;
        assert_eq!(stand.langfrist_orders_rest(alt), Some(23));
        assert_eq!(stand.langfrist_orders_rest(neu), Some(24));
        Ok(())
    }
}
