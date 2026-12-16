use std::collections::BTreeMap;

use depot_kern::{Cent, Isin, Topf, TopfId};
use depot_regelwerk::{Anlass, Richtung};

use crate::{AuftragsBeleg, AuftragsLage, AuftragsZustand};

use super::{FORMAT, Stand, kanonisch};

const IBKR: &str = "ibkr-langfrist-ausstieg";
const MODELL: &str = "papiermodell-ausstieg";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AusstiegsreserveBeleg {
    IbkrLangfrist(Cent),
    Papiermodell(Cent),
}

impl AusstiegsreserveBeleg {
    pub(crate) fn betrag(self) -> Cent {
        match self {
            Self::IbkrLangfrist(betrag) | Self::Papiermodell(betrag) => betrag,
        }
    }

    pub(super) fn feld(self) -> String {
        let art = match self {
            Self::IbkrLangfrist(_) => IBKR,
            Self::Papiermodell(_) => MODELL,
        };
        format!("{art}={}", self.betrag().0)
    }

    pub(super) fn letztes_feld(inhalt: &str) -> Option<(&str, Option<Self>)> {
        let Some((auftrag, feld)) = inhalt.rsplit_once(';') else {
            return Some((inhalt, None));
        };
        let quelle = match feld.split_once('=') {
            Some((IBKR, betrag)) => (Self::IbkrLangfrist as fn(Cent) -> Self, betrag),
            Some((MODELL, betrag)) => (Self::Papiermodell as fn(Cent) -> Self, betrag),
            _ => return Some((inhalt, None)),
        };
        let (beleg, betrag) = quelle;
        let betrag = Cent(betrag.parse().ok()?);
        (betrag > Cent::NULL).then_some((auftrag, Some(beleg(betrag))))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ausstiegsreserve {
    beleg: AusstiegsreserveBeleg,
    verbraucht: i128,
    verkauf: Option<u64>,
    freigegeben: bool,
}

impl Ausstiegsreserve {
    pub(super) fn neu(beleg: AusstiegsreserveBeleg) -> Self {
        Self {
            beleg,
            verbraucht: 0,
            verkauf: None,
            freigegeben: false,
        }
    }

    fn ist_offenes_modell(&self) -> bool {
        !self.freigegeben && matches!(self.beleg, AusstiegsreserveBeleg::Papiermodell(_))
    }

    pub(super) fn betrag(&self) -> Cent {
        self.beleg.betrag()
    }

    fn freie_gebuehr(&self, kauf: &AuftragsLage) -> i128 {
        if self.freigegeben || self.verkauf.is_some() || kauf.gefuellt() == 0 {
            return 0;
        }
        i128::from(self.betrag().0).saturating_sub(self.verbraucht)
    }

    fn aktiver_betrag(&self, lage: &AuftragsLage) -> Cent {
        if !self.freigegeben && (lage.zustand.offen() || lage.gefuellt() > 0) {
            self.beleg.betrag()
        } else {
            Cent::NULL
        }
    }
}

pub(crate) fn ausstiegsabgleich_text(verkauf: u64, kaeufer: &[u64]) -> String {
    let kaeufer: Vec<_> = kaeufer.iter().map(u64::to_string).collect();
    format!("{verkauf};{}", kaeufer.join("+"))
}

impl Stand {
    pub(super) fn freie_ausstiegsgebuehren(&self, topf: TopfId, isin: &Isin) -> i128 {
        self.auftraege
            .iter()
            .filter(|lage| lage.beleg.topf == topf && &lage.beleg.isin == isin)
            .filter_map(|lage| {
                self.ausstiegsreserven
                    .get(&lage.beleg.nr)
                    .map(|reserve| reserve.freie_gebuehr(lage))
            })
            .fold(0, i128::saturating_add)
    }

    pub(super) fn belaste_ausstiegsgebuehren(
        &mut self,
        topf: TopfId,
        isin: &Isin,
        gebuehr: Cent,
    ) -> i128 {
        let mut offen = i128::from(gebuehr.0);
        for lage in &self.auftraege {
            if offen == 0 {
                break;
            }
            if lage.beleg.topf == topf
                && &lage.beleg.isin == isin
                && let Some(reserve) = self.ausstiegsreserven.get_mut(&lage.beleg.nr)
            {
                let betrag = offen.min(reserve.freie_gebuehr(lage));
                reserve.verbraucht = reserve.verbraucht.saturating_add(betrag);
                offen = offen.saturating_sub(betrag);
            }
        }
        offen
    }

    /// Aktive Ausstiegsreserve eines Kaufs. `None` bedeutet, dass es zu ihm
    /// keinen Reservebeleg gibt. Eine freigegebene Reserve hat den Wert null.
    pub fn ausstiegsreserve(&self, kauf: u64) -> Option<Cent> {
        let reserve = self.ausstiegsreserven.get(&kauf)?;
        let lage = self.auftrag(kauf)?;
        Some(reserve.aktiver_betrag(lage))
    }

    /// Für die Deckungsprobe ersetzt eine noch nicht gebuchte Meldung die bisherige Lage.
    pub(crate) fn gebundene_ausstiegsreserven(
        &self,
        topf: TopfId,
        ersatz: Option<&AuftragsLage>,
    ) -> Option<Cent> {
        if self.ausstiegsreserven.is_empty() {
            return Some(Cent::NULL);
        }
        let ersetzt = ersatz.map(|lage| lage.beleg.nr);
        self.auftraege
            .iter()
            .filter(|lage| Some(lage.beleg.nr) != ersetzt)
            .chain(ersatz)
            .filter(|lage| lage.beleg.topf == topf)
            .filter_map(|lage| {
                self.ausstiegsreserven
                    .get(&lage.beleg.nr)
                    .map(|reserve| reserve.aktiver_betrag(lage))
            })
            .try_fold(Cent::NULL, Cent::checked_add)
    }

    pub(super) fn pruefe_ausstiegsreservierung(
        &self,
        auftrag: &AuftragsBeleg,
        beleg: AusstiegsreserveBeleg,
    ) -> Result<(), String> {
        let profil_passt = match beleg {
            AusstiegsreserveBeleg::IbkrLangfrist(_) => {
                self.hat_ibkr_papier_start() && auftrag.topf == TopfId::A
            }
            AusstiegsreserveBeleg::Papiermodell(_) => {
                !self.hat_ibkr_papier_start() && self.ibkr_piloten.is_empty()
            }
        };
        if self.format() != FORMAT
            || auftrag.richtung != Richtung::Kauf
            || auftrag.anlass != Anlass::Umschichtung
            || !profil_passt
        {
            return Err("Ausstiegsreserve passt nicht zum Kauf und Papierprofil".into());
        }
        Ok(())
    }

    /// Wird nur für eine tatsächlich gebuchte Ausführung aufgerufen.
    pub(super) fn fuehre_modell_ausstiegsreserven_fort(&mut self, neu: &AuftragsLage, topf: &Topf) {
        let beleg = &neu.beleg;
        if beleg.richtung == Richtung::Kauf {
            // Ein zwischenzeitlich vollständig verkaufter Teilkauf hat erneut Stücke erhalten.
            if let Some(reserve) = self.ausstiegsreserven.get_mut(&beleg.nr) {
                reserve.verkauf = None;
            }
        } else if !self.ausstiegsreserven.is_empty() && topf.stueck(&beleg.isin) == 0 {
            for kauf in &self.auftraege {
                if kauf.beleg.topf == beleg.topf
                    && kauf.beleg.isin == beleg.isin
                    && kauf.gefuellt() > 0
                    && let Some(reserve) = self.ausstiegsreserven.get_mut(&kauf.beleg.nr)
                    && reserve.ist_offenes_modell()
                {
                    reserve.verkauf.get_or_insert(beleg.nr);
                }
            }
        }
    }

    /// Ausschließlich für den kanonischen, bereits ausgeführten Pilotverkauf.
    /// Der normale Reservierungsweg des Piloten bleibt gesperrt.
    pub(crate) fn buche_pilotverkauf(
        &mut self,
        kauf: u64,
        nr: u64,
        zeit: depot_kern::Zeitpunkt,
        auftrag: &str,
    ) -> Result<u64, String> {
        let (b, reserve, kosten) = super::lies_auftrag(auftrag).ok_or("Verkaufsbeleg unlesbar")?;
        let alt = self.auftrag(kauf).ok_or("Pilotkauf fehlt")?;
        let betrag = depot_kern::messlatte::ibkr::LANGFRIST.ordergebuehr_max;
        if !self.hat_ibkr_papier_start()
            || self.letzte_kennung().checked_add(1) != Some(nr)
            || b.nr != nr
            || b.topf != TopfId::A
            || b.richtung != Richtung::Verkauf
            || b.isin != alt.beleg.isin
            || b.stueck == 0
            || b.limit <= Cent::NULL
            || b.stopp_bp.is_some()
            || !b.nach.is_empty()
            || reserve.is_some()
            || kosten != Some(super::HandelskostenBeleg::neu(zeit.frankfurt_tag(), betrag))
            || alt.beleg.richtung != Richtung::Kauf
            || alt.zustand.offen()
            || self.ausstiegsreserve(kauf) != Some(betrag)
            || self.offene_auftraege().next().is_some()
        {
            return Err("Abschluss passt nicht zum belegten Pilotkauf".into());
        }
        self.belege_auftrag(auftrag)?;
        self.melde(nr, &crate::Meldung::Gesendet, None)?;
        self.melde(nr, &crate::Meldung::Angenommen, None)?;
        Ok(b.stueck)
    }

    /// Die Gebühren werden bei jeder Ausführung belastet. Der ungenutzte
    /// Rest verfällt erst beim bestätigten vollständigen Ausstieg.
    pub(crate) fn schliesse_pilotreserve(&mut self, kauf: u64) -> Result<(), String> {
        let lage = self.auftrag(kauf).ok_or("Pilotkauf fehlt")?;
        if self
            .toepfe
            .get(&lage.beleg.topf)
            .is_none_or(|t| t.stueck(&lage.beleg.isin) != 0)
            || self.offene_auftraege().next().is_some()
        {
            return Err("Pilotposition noch nicht abgeschlossen".into());
        }
        let reserve = self
            .ausstiegsreserven
            .get_mut(&kauf)
            .filter(|r| {
                matches!(r.beleg, AusstiegsreserveBeleg::IbkrLangfrist(_)) && !r.freigegeben
            })
            .ok_or("Keine offene Pilotreserve")?;
        reserve.freigegeben = true;
        Ok(())
    }

    pub(crate) fn abgleichsreife_ausstiege(&self) -> BTreeMap<u64, Vec<u64>> {
        let mut ausstiege: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
        for (&kauf, reserve) in &self.ausstiegsreserven {
            if let Some(verkauf) = reserve.verkauf
                && self.auftrag(kauf).is_some_and(|l| !l.zustand.offen())
                && self.auftrag(verkauf).is_some_and(|l| {
                    matches!(
                        l.zustand,
                        AuftragsZustand::Gefuellt
                            | AuftragsZustand::Storniert
                            | AuftragsZustand::Verfallen
                    )
                })
            {
                ausstiege.entry(verkauf).or_default().push(kauf);
            }
        }
        ausstiege
    }

    pub(super) fn belege_ausstiegsabgleich(&mut self, inhalt: &str) -> Result<(), String> {
        let (verkauf, _) = inhalt.split_once(';').ok_or("Ausstiegsabgleich unlesbar")?;
        let verkauf: u64 = verkauf.parse().map_err(|_| "Ausstiegsabgleich unlesbar")?;
        let kaeufer = self
            .abgleichsreife_ausstiege()
            .remove(&verkauf)
            .ok_or("Keine abgleichsreife Ausstiegsreserve für den Verkauf")?;
        kanonisch(&ausstiegsabgleich_text(verkauf, &kaeufer), inhalt)?;
        for kauf in kaeufer {
            if let Some(reserve) = self.ausstiegsreserven.get_mut(&kauf) {
                reserve.freigegeben = true;
                reserve.verkauf = None;
            }
        }
        Ok(())
    }
}
