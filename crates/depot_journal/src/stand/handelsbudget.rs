use std::collections::BTreeMap;

use depot_kern::{BP_GANZ, Cent, Datum, Isin, TopfId, messlatte::ibkr::LANGFRIST};
use depot_regelwerk::{GenehmigterAuftrag, Richtung};

use crate::{AuftragsBeleg, AuftragsLage, jahresrahmen::Jahresrahmen};

use super::{AusstiegsreserveBeleg, Stand};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HandelskostenBeleg {
    jahr: Option<u16>,
    maximum: Cent,
}

impl HandelskostenBeleg {
    pub(crate) fn neu(tag: Option<Datum>, maximum: Cent) -> Self {
        Self {
            jahr: tag.map(Datum::jahr),
            maximum,
        }
    }

    pub(super) fn feld(self) -> String {
        let jahr = self
            .jahr
            .map_or_else(|| "-".into(), |jahr| jahr.to_string());
        format!("handelsbudget={jahr}:{}", self.maximum.0)
    }

    pub(super) fn letztes_feld(inhalt: &str) -> Option<(&str, Option<Self>)> {
        let Some((auftrag, feld)) = inhalt.rsplit_once(';') else {
            return Some((inhalt, None));
        };
        let Some(wert) = feld.strip_prefix("handelsbudget=") else {
            return Some((inhalt, None));
        };
        let (jahr, maximum) = wert.split_once(':')?;
        let jahr = match jahr {
            "-" => None,
            jahr => Some(Datum::neu(jahr.parse().ok()?, 1, 1)?.jahr()),
        };
        let maximum = Cent(maximum.parse().ok()?);
        (maximum >= Cent::NULL).then_some((auftrag, Some(Self { jahr, maximum })))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kostenauftrag {
    jahr: Option<u16>,
    maximum: Cent,
    erstkauf: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Handelsbudget {
    auftraege: BTreeMap<u64, Kostenauftrag>,
    gebucht: BTreeMap<(TopfId, Option<u16>), i128>,
    ausstiegsmehrkosten: BTreeMap<u64, i128>,
}

fn im_jahr(gebucht: Option<u16>, geprueft: Option<u16>) -> bool {
    // Bis zum ersten belegten Abrechnungstag gilt undatierte Vorgeschichte als laufend.
    gebucht.is_none() || geprueft.is_none() || gebucht == geprueft
}

impl Kostenauftrag {
    fn offenes_maximum(self, lage: &AuftragsLage) -> i128 {
        let gebucht = lage
            .ausfuehrungen
            .iter()
            .map(|a| i128::from(a.gebuehr.0))
            .fold(0, i128::saturating_add);
        i128::from(self.maximum.0).saturating_sub(gebucht).max(0)
    }
}

impl Stand {
    /// Saldo des Langfrist-Gebührenbudgets in Cent, einschließlich Reservierungen.
    /// Bei fehlendem Startkapital wird vorsorglich mit null Cent gerechnet.
    pub fn handelsbudget_rest(&self, topf: TopfId, tag: Datum) -> i128 {
        self.berechne_handelsbudget(topf, Some(tag.jahr()), None).0
    }

    /// Saldo unter dem für das IBKR-Konto und Kalenderjahr geprüften Gebührenrahmen.
    pub fn handelsbudget_rest_mit_rahmen(
        &self,
        topf: TopfId,
        tag: Datum,
        rahmen: Jahresrahmen,
    ) -> i128 {
        self.berechne_handelsbudget(topf, Some(tag.jahr()), Some(rahmen))
            .0
    }

    /// Gebuchte Gebühren eines Verkaufs oberhalb seiner Ausstiegsreserve in Cent.
    pub fn ausstiegsmehrkosten(&self, nr: u64) -> i128 {
        self.handelsbudget
            .ausstiegsmehrkosten
            .get(&nr)
            .copied()
            .unwrap_or(0)
    }

    pub(crate) fn pruefe_handelsbudget(
        &self,
        topf: TopfId,
        auftrag: &GenehmigterAuftrag,
        kosten: HandelskostenBeleg,
        reserve: Option<AusstiegsreserveBeleg>,
        rahmen: Option<Jahresrahmen>,
    ) -> Result<(), String> {
        let a = auftrag.auftrag();
        if a.richtung == Richtung::Verkauf && auftrag.beleg().anlass.zwingend() {
            return Ok(());
        }
        if self.handelsbudget_grenze_mit_rahmen(topf, rahmen).is_none() {
            return Err("Handelsbudget: Startkapital des Topfs nicht belegt. Schutzverkäufe bleiben möglich.".into());
        }
        let (rest, ausstiege) = self.berechne_handelsbudget(topf, kosten.jahr, rahmen);
        let gebuehr = i128::from(kosten.maximum.0);
        let bedarf = match a.richtung {
            Richtung::Kauf => match reserve {
                Some(AusstiegsreserveBeleg::IbkrLangfrist(reserve)) => i128::from(reserve.0),
                _ => gebuehr.saturating_add(reserve.map_or(0, |r| i128::from(r.betrag().0))),
            },
            Richtung::Verkauf => {
                let frei = ausstiege
                    .get(&a.isin)
                    .copied()
                    .unwrap_or_else(|| self.freie_ausstiegsgebuehren(topf, &a.isin));
                gebuehr.saturating_sub(frei).max(0)
            }
        };
        if bedarf > rest {
            return Err(format!(
                "Handelsbudget: {bedarf} Cent für Gebühren und Reserve benötigt, Rest {rest} Cent. Schutzverkäufe bleiben möglich."
            ));
        }
        Ok(())
    }

    fn berechne_handelsbudget(
        &self,
        topf: TopfId,
        jahr: Option<u16>,
        rahmen: Option<Jahresrahmen>,
    ) -> (i128, BTreeMap<&Isin, i128>) {
        let mut ausstiege = BTreeMap::new();
        let gebucht = self
            .handelsbudget
            .gebucht
            .iter()
            .filter(|((id, gebucht), _)| *id == topf && im_jahr(*gebucht, jahr))
            .map(|(_, gebuehr)| *gebuehr)
            .fold(0, i128::saturating_add);
        let mut rest = self
            .handelsbudget_grenze_mit_rahmen(topf, rahmen)
            .unwrap_or(0)
            .saturating_sub(gebucht);
        for lage in self.auftraege.iter().filter(|lage| lage.beleg.topf == topf) {
            let Some(kosten) = self.handelsbudget.auftraege.get(&lage.beleg.nr) else {
                continue;
            };
            if lage.beleg.richtung == Richtung::Kauf {
                if im_jahr(kosten.jahr, jahr) {
                    if (lage.zustand.offen() || lage.gefuellt() > 0)
                        && let Some(reserve) = self.ausstiegsreserven.get(&lage.beleg.nr)
                    {
                        rest = rest.saturating_sub(i128::from(reserve.betrag().0));
                    }
                    if lage.zustand.offen() && !kosten.erstkauf {
                        rest = rest.saturating_sub(kosten.offenes_maximum(lage));
                    }
                }
            } else if lage.zustand.offen() {
                let maximum = kosten.offenes_maximum(lage);
                let frei = ausstiege
                    .entry(&lage.beleg.isin)
                    .or_insert_with(|| self.freie_ausstiegsgebuehren(topf, &lage.beleg.isin));
                let gedeckt = maximum.min(*frei);
                *frei = frei.saturating_sub(gedeckt);
                if im_jahr(kosten.jahr, jahr) && !lage.beleg.anlass.zwingend() {
                    rest = rest.saturating_sub(maximum.saturating_sub(gedeckt));
                }
            }
        }
        (rest, ausstiege)
    }

    /// Jahresgrenze in Cent, sofern das Startkapital belegt ist.
    pub fn handelsbudget_grenze(&self, topf: TopfId) -> Option<i128> {
        self.handelsbudget_grenze_mit_rahmen(topf, None)
    }

    fn handelsbudget_grenze_mit_rahmen(
        &self,
        topf: TopfId,
        rahmen: Option<Jahresrahmen>,
    ) -> Option<i128> {
        if topf == TopfId::A && self.hat_ibkr_papier_start() {
            return Some(i128::from(
                rahmen.unwrap_or_else(Jahresrahmen::profil).gebuehren.0,
            ));
        }
        let start = i128::from(self.startgeld_je_topf(topf)?.0);
        start
            .checked_mul(i128::from(LANGFRIST.handelsbudget_jahr_ohne_erstkauf_bp))?
            .checked_div(i128::from(BP_GANZ))
    }

    pub(super) fn merke_kostenauftrag(
        &mut self,
        beleg: &AuftragsBeleg,
        kosten: Option<HandelskostenBeleg>,
        reserve: Option<AusstiegsreserveBeleg>,
    ) {
        if kosten.is_none() && reserve.is_none() {
            return;
        }
        let kosten = kosten.unwrap_or_else(|| {
            HandelskostenBeleg::neu(
                self.abrechnungstag,
                reserve.map_or(Cent::NULL, AusstiegsreserveBeleg::betrag),
            )
        });
        self.handelsbudget.auftraege.insert(
            beleg.nr,
            Kostenauftrag {
                jahr: kosten.jahr,
                maximum: kosten.maximum,
                erstkauf: matches!(reserve, Some(AusstiegsreserveBeleg::IbkrLangfrist(_))),
            },
        );
    }

    pub(super) fn reservierungsjahr(&self, nr: u64) -> Option<u16> {
        self.handelsbudget.auftraege.get(&nr)?.jahr
    }

    pub(crate) fn setze_versandjahr(&mut self, nr: u64, tag: Option<Datum>) {
        if let Some(kosten) = self.handelsbudget.auftraege.get_mut(&nr)
            && kosten.jahr.is_none()
        {
            kosten.jahr = tag.map(Datum::jahr);
        }
    }

    pub(super) fn ordne_undatierte_handelskosten_zu(&mut self, tag: Datum) {
        let jahr = Some(tag.jahr());
        for kosten in self.handelsbudget.auftraege.values_mut() {
            kosten.jahr = kosten.jahr.or(jahr);
        }
        for topf in [TopfId::A, TopfId::B] {
            if let Some(betrag) = self.handelsbudget.gebucht.remove(&(topf, None)) {
                self.handelsbudget.buche(topf, jahr, betrag);
            }
        }
    }

    pub(super) fn buche_handelsgebuehr(
        &mut self,
        beleg: &AuftragsBeleg,
        gebuehr: Cent,
        tag: Option<Datum>,
    ) {
        let betrag = match beleg.richtung {
            Richtung::Kauf => {
                if self.ibkr_piloten.contains_key(&beleg.nr)
                    || self
                        .handelsbudget
                        .auftraege
                        .get(&beleg.nr)
                        .is_some_and(|kosten| kosten.erstkauf)
                {
                    return;
                }
                i128::from(gebuehr.0)
            }
            Richtung::Verkauf => {
                let betrag = self.belaste_ausstiegsgebuehren(beleg.topf, &beleg.isin, gebuehr);
                if betrag > 0 {
                    let mehrkosten = self
                        .handelsbudget
                        .ausstiegsmehrkosten
                        .entry(beleg.nr)
                        .or_default();
                    *mehrkosten = mehrkosten.saturating_add(betrag);
                }
                betrag
            }
        };
        if betrag > 0 {
            self.handelsbudget
                .buche(beleg.topf, tag.map(Datum::jahr), betrag);
        }
    }
}

impl Handelsbudget {
    fn buche(&mut self, topf: TopfId, jahr: Option<u16>, betrag: i128) {
        let summe = self.gebucht.entry((topf, jahr)).or_default();
        *summe = summe.saturating_add(betrag);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Art, FORMAT};

    #[test]
    fn interne_toepfe_behalten_vier_prozent() -> Result<(), String> {
        let mut stand = Stand::im_format(FORMAT);
        for (id, name) in [(TopfId::A, "A"), (TopfId::B, "B")] {
            stand.anwenden(Art::Topf, &format!("{name};500000;"))?;
            assert_eq!(stand.handelsbudget_grenze(id), Some(20_000));
        }
        Ok(())
    }

    #[test]
    fn papierkauf_und_anzeige_verwenden_den_erhoehten_gebuehrenrahmen() -> Result<(), String> {
        let mut stand = Stand::im_format(FORMAT);
        stand.anwenden(Art::IbkrPapierStart, "DU12345;100000")?;
        let tag = Datum::lies("2026-12-30").ok_or("Handelstag")?;
        let topf = TopfId::A;
        stand.handelsbudget.buche(topf, Some(tag.jahr()), 3_900);

        let aktie = Isin::neu("DE0007164600").map_err(|e| format!("ISIN: {e:?}"))?;
        let auftrag =
            depot_regelwerk::papierprobe::genehmige_papierprobe(&aktie, 5, Cent(5_000), 0)
                .ok_or("Kaufprobe")?;
        let kosten = HandelskostenBeleg::neu(Some(tag), LANGFRIST.ordergebuehr_max);
        let abgang = Some(AusstiegsreserveBeleg::IbkrLangfrist(
            LANGFRIST.ordergebuehr_max,
        ));
        let profil = Jahresrahmen::profil();
        assert_eq!(stand.handelsbudget_rest_mit_rahmen(topf, tag, profil), 100);
        assert!(
            stand
                .pruefe_handelsbudget(topf, &auftrag, kosten, abgang, Some(profil))
                .is_err()
        );

        let erhoeht = Jahresrahmen {
            gebuehren: Cent(4_500),
            ..profil
        };
        assert_eq!(stand.handelsbudget_rest_mit_rahmen(topf, tag, erhoeht), 600);
        stand.pruefe_handelsbudget(topf, &auftrag, kosten, abgang, Some(erhoeht))?;
        Ok(())
    }
}
