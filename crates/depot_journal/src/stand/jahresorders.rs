use depot_kern::{Datum, TopfId, Zeitpunkt};
use depot_regelwerk::{Anlass, Richtung};

use crate::jahresrahmen::Jahresrahmen;
use crate::ki_einstellungen::KiKontobereich;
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
        self.hat_ibkr_papier_start().then(|| {
            rahmen
                .orders
                .saturating_sub(self.langfrist_orders_belegt(tag))
        })
    }

    fn langfrist_erstkauf(&self) -> Option<u64> {
        self.ausfuehrungsfolge.iter().find_map(|&(auftrag, _)| {
            let beleg = &self.auftraege.get(auftrag)?.beleg;
            (beleg.topf == TopfId::A && beleg.richtung == Richtung::Kauf).then_some(beleg.nr)
        })
    }

    fn langfrist_orders_belegt(&self, tag: Datum) -> u64 {
        let belegt = self.anrechenbar(tag).count();
        u64::try_from(belegt).unwrap_or(u64::MAX)
    }

    fn anrechenbar(&self, tag: Datum) -> impl Iterator<Item = &crate::AuftragsLage> {
        let erstkauf = self.langfrist_erstkauf();
        self.auftraege.iter().filter(move |lage| {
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
    }

    pub(crate) fn gebuehren_mit_auftrag(
        &self,
        tag: Datum,
        neu: depot_kern::Cent,
    ) -> Option<depot_kern::Cent> {
        self.anrechenbar(tag).try_fold(neu, |summe, lage| {
            summe.checked_add(self.echtgebuehr(lage.beleg.nr, lage.beleg.richtung)?)
        })
    }

    /// Die anrechenbare Zahl nach dem Auftrag. Erstkauf und Schutzverkauf
    /// belasten den Jahresrahmen nicht.
    pub(crate) fn pruefe_langfrist_orderzahl(
        &self,
        bereich: KiKontobereich,
        richtung: Richtung,
        anlass: Anlass,
        tag: Datum,
        rahmen: Jahresrahmen,
    ) -> Result<Option<u64>, String> {
        if schutzverkauf(richtung, anlass) {
            return Ok(None);
        }
        let profil_belegt = match bereich {
            KiKontobereich::Papier => self.hat_ibkr_papier_start(),
            KiKontobereich::Echt => self.startgeld_je_topf(TopfId::A).is_some(),
        };
        if !profil_belegt {
            return Err("Jahresorderrahmen: IBKR-Langfristprofil nicht belegt".into());
        }
        if bereich == KiKontobereich::Echt
            && richtung == Richtung::Kauf
            && self.langfrist_erstkauf().is_none()
            && !self
                .offene_auftraege()
                .any(|lage| lage.beleg.topf == TopfId::A && lage.beleg.richtung == Richtung::Kauf)
        {
            return Ok(None);
        }
        let belegt = self.langfrist_orders_belegt(tag);
        if belegt >= rahmen.orders {
            return Err(format!(
                "Orderlimit für {} erreicht. Schutzverkäufe bleiben möglich.",
                tag.jahr()
            ));
        }
        Ok(Some(belegt.saturating_add(1)))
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
            stand.pruefe_langfrist_orderzahl(
                KiKontobereich::Papier,
                Richtung::Kauf,
                Anlass::Umschichtung,
                tag,
                rahmen,
            )?;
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
                .pruefe_langfrist_orderzahl(
                    KiKontobereich::Papier,
                    Richtung::Kauf,
                    Anlass::Umschichtung,
                    tag,
                    rahmen
                )
                .is_err()
        );
        assert!(
            stand
                .pruefe_langfrist_orderzahl(
                    KiKontobereich::Papier,
                    Richtung::Verkauf,
                    Anlass::Umschichtung,
                    tag,
                    rahmen
                )
                .is_err()
        );

        stand.pruefe_langfrist_orderzahl(
            KiKontobereich::Papier,
            Richtung::Verkauf,
            Anlass::Notbremse,
            tag,
            rahmen,
        )?;

        let erhoeht = Jahresrahmen {
            orders: 300,
            ..rahmen
        };
        assert_eq!(
            stand.langfrist_orders_rest_mit_rahmen(tag, erhoeht),
            Some(276)
        );
        stand.pruefe_langfrist_orderzahl(
            KiKontobereich::Papier,
            Richtung::Kauf,
            Anlass::Umschichtung,
            tag,
            erhoeht,
        )?;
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
    fn echt_erster_ausgefuehrter_kauf_und_schutzverkauf_belasten_den_rahmen_nicht()
    -> Result<(), String> {
        let mut stand = Stand::im_format(FORMAT);
        let topf = depot_kern::Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
        stand.belege_topf(topf)?;
        let tag = Datum::lies("2026-12-30").ok_or("Datum")?;
        let rahmen = Jahresrahmen {
            orders: 1,
            ..Jahresrahmen::profil()
        };
        let echt = KiKontobereich::Echt;
        let kauf = Richtung::Kauf;
        let anlass = Anlass::Umschichtung;

        assert_eq!(
            stand.pruefe_langfrist_orderzahl(echt, kauf, anlass, tag, rahmen)?,
            None
        );
        stand.belege_auftrag("1;A;DE0007164600;Kauf;1;10000;Umschichtung")?;
        stand.melde(1, &Meldung::Gesendet, None)?;
        stand.melde(1, &Meldung::NichtGesendet, None)?;
        assert_eq!(
            stand.pruefe_langfrist_orderzahl(echt, kauf, anlass, tag, rahmen)?,
            None
        );

        stand.belege_auftrag("2;A;DE0007164600;Kauf;1;10000;Umschichtung")?;
        stand.melde(2, &Meldung::Gesendet, None)?;
        stand.melde(2, &Meldung::Angenommen, None)?;
        stand.melde(
            2,
            &Meldung::Ausfuehrung(Ausfuehrung {
                stueck: 1,
                kurs: Cent(10_000),
                gebuehr: Cent::NULL,
                kurszeit: None,
            }),
            None,
        )?;
        assert_eq!(
            stand.pruefe_langfrist_orderzahl(echt, kauf, anlass, tag, rahmen)?,
            Some(1)
        );

        stand.belege_auftrag("3;A;DE0007164600;Kauf;1;10000;Umschichtung")?;
        stand.melde(3, &Meldung::Gesendet, None)?;
        stand.melde(3, &Meldung::Angenommen, None)?;
        stand.melde(3, &Meldung::Storniert, None)?;
        assert!(
            stand
                .pruefe_langfrist_orderzahl(echt, kauf, anlass, tag, rahmen)
                .is_err()
        );
        assert_eq!(
            stand.pruefe_langfrist_orderzahl(
                echt,
                Richtung::Verkauf,
                Anlass::Notbremse,
                tag,
                rahmen
            )?,
            None
        );
        let erhoeht = Jahresrahmen {
            orders: 2,
            ..rahmen
        };
        assert_eq!(
            stand.pruefe_langfrist_orderzahl(echt, kauf, anlass, tag, erhoeht)?,
            Some(2)
        );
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
