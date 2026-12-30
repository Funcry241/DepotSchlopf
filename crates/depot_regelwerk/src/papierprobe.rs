//! Genehmigung eines manuell gewählten Limits für die beiden IBKR-Papierproben.

use depot_kern::messlatte::ibkr::PAPIER_LANGFRIST as LANGFRIST;
use depot_kern::{BP_GANZ, Cent, Grenzen, Isin};

use crate::{Anlass, Auftrag, GenehmigterAuftrag, Kennungsvergabe, RegelBeleg, Richtung};

/// Prüft das Kaufvolumen und liefert den Betrag einschließlich Kaufpuffer.
pub fn kaufvolumen_passt(isin: &Isin, limit: Cent, stueck: u64) -> Option<Cent> {
    let anteil = if isin.als_str() == LANGFRIST.etf_isin {
        LANGFRIST.etf_anteil_max_bp
    } else {
        LANGFRIST
            .aktien_isins
            .contains(&isin.als_str())
            .then_some(LANGFRIST.aktienanteil_max_bp)?
    };
    let volumen = limit.mal_stueck(stueck)?;
    let plus_puffer =
        volumen.anteil_bp_auf(BP_GANZ.checked_add(i64::from(LANGFRIST.kaufpuffer_bp))?)?;
    let hoechstwert = LANGFRIST.startkapital.anteil_bp_ab(i64::from(anteil))?;
    let gebuehrengrenze = volumen.anteil_bp_ab(i64::from(LANGFRIST.gebuehrenquote_max_bp))?;
    (limit > Cent::NULL
        && volumen >= LANGFRIST.mindestorder
        && plus_puffer <= hoechstwert
        && LANGFRIST.ordergebuehr_max <= gebuehrengrenze)
        .then_some(plus_puffer)
}

/// Genehmigt den genau eingegebenen Kauf innerhalb des festgeschriebenen Papierprofils.
/// Der Papierpilot prüft anschließend Konto, Abgleich, Kurs, Deckung und Probenfolge.
pub fn genehmige_papierprobe(
    isin: &Isin,
    stueck: u64,
    limit: Cent,
    letzte_kennung: u64,
) -> Option<GenehmigterAuftrag> {
    if letzte_kennung > 1 {
        return None;
    }
    papierprobe_nach_vortag(isin, stueck, limit, letzte_kennung, 0)
}

/// Die Probennummer bleibt auf zwei Schritte begrenzt. Der Pilot prüft den Versatz am Journal.
pub fn papierprobe_nach_vortag(
    isin: &Isin,
    stueck: u64,
    limit: Cent,
    schritt: u64,
    vortage: u64,
) -> Option<GenehmigterAuftrag> {
    if schritt > 1 {
        return None;
    }
    let letzte_kennung = vortage.checked_add(schritt)?;
    kaufvolumen_passt(isin, limit, stueck)?;
    let kennung = Kennungsvergabe::nach(letzte_kennung)
        .vergib(1)?
        .into_iter()
        .next()?;
    Some(GenehmigterAuftrag::neu_papierprobe(
        Auftrag {
            kennung,
            isin: isin.clone(),
            richtung: Richtung::Kauf,
            stueck,
            limit,
        },
        RegelBeleg {
            grenzen_abdruck: Grenzen::standard().fingerabdruck(),
            anlass: Anlass::Umschichtung,
        },
    ))
}

/// R35 am Testbroker. Ein Schutzverkauf bleibt auch bei einem späteren
/// Aufruf des Echtversands durch das Papierproben-Siegel ausgeschlossen.
pub fn schutzverkauf(
    topf: &depot_kern::Topf,
    isin: &Isin,
    geschuetzt: u64,
    kurse: &depot_kern::Kurse,
    vergabe: &mut Kennungsvergabe,
) -> Option<GenehmigterAuftrag> {
    let g = Grenzen::standard();
    let stueck = topf.stueck(isin).checked_sub(geschuetzt)?;
    let kurs = crate::entscheidung::frischer_kurs(&g, kurse, isin)?;
    let limit = crate::entscheidung::limit_fuer(g.limit_abstand_bp(), kurs, Richtung::Verkauf)?;
    let oben = crate::entscheidung::limit_fuer(g.limit_abstand_bp(), kurs, Richtung::Kauf)?;
    if stueck == 0 || limit <= Cent::NULL || limit > oben {
        return None;
    }
    limit.mal_stueck(stueck)?;
    let kennung = vergabe.vergib(1)?.into_iter().next()?;
    Some(GenehmigterAuftrag::neu_papierprobe(
        Auftrag {
            kennung,
            isin: isin.clone(),
            richtung: Richtung::Verkauf,
            stueck,
            limit,
        },
        RegelBeleg {
            grenzen_abdruck: g.fingerabdruck(),
            anlass: Anlass::Stopp,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prueflimit_und_menge_bleiben_exakt_und_an_papierprobe_gebunden() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let genehmigung =
            genehmige_papierprobe(&isin, 5, Cent(5_001), 1).ok_or("Papierprobe abgelehnt")?;
        assert!(genehmigung.ist_papierprobe());
        assert_eq!(&genehmigung.auftrag().isin, &isin);
        assert_eq!(
            (
                genehmigung.auftrag().stueck,
                genehmigung.auftrag().limit,
                genehmigung.auftrag().richtung,
                genehmigung.auftrag().kennung.nr()
            ),
            (5, Cent(5_001), Richtung::Kauf, 2)
        );
        assert!(genehmigung.nach().is_empty());
        assert!(genehmigung.stopp_bp().is_none());
        Ok(())
    }

    #[test]
    fn papierprobe_verwirft_fremden_wert_unzulaessiges_volumen_und_dritten_auftrag()
    -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let fremd = Isin::neu("US0378331005").map_err(|e| format!("{e:?}"))?;
        assert!(genehmige_papierprobe(&fremd, 5, Cent(5_000), 0).is_none());
        assert!(genehmige_papierprobe(&isin, 4, Cent(5_000), 0).is_none());
        assert!(genehmige_papierprobe(&isin, 6, Cent(5_000), 0).is_none());
        assert!(genehmige_papierprobe(&isin, 5, Cent(5_000), 2).is_none());
        Ok(())
    }
}
