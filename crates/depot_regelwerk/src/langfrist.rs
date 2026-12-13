//! Festes EUNL-Profil. Der Kontostand darf den signierten Einsatz nie erhöhen.
use crate::{Anlass, Auftrag, GenehmigterAuftrag, Kennungsvergabe, RegelBeleg, Richtung};
use depot_kern::{Cent, Grenzen, Isin, messlatte::ibkr::LANGFRIST as P};

#[derive(Debug)]
pub enum Entscheidung {
    Halten,
    Halt,
    Auftrag(GenehmigterAuftrag),
}

#[derive(Debug)]
pub struct Lage {
    pub geld: Cent,
    pub brief: Cent,
    pub bestand: u64,
    pub bargeld: Cent,
    pub frei: Cent,
    pub tagesstart: Cent,
    pub hochstand: Cent,
    pub letzte_kennung: u64,
}

fn verlust(wert: Cent, basis: Cent, grenze: i64) -> Option<bool> {
    Some(wert <= basis.checked_sub(basis.anteil_bp_auf(grenze)?)?)
}

/// Erstkauf und spätere Umschichtung nur in ganzen Stücken. Beide Verlustgrenzen
/// sperren neue Orders. Eine Notbremsenveräußerung erfordert eine eigene Bestätigung.
pub fn entscheide(l: &Lage) -> Option<Entscheidung> {
    if l.geld <= Cent::NULL
        || l.brief < l.geld
        || l.bargeld < Cent::NULL
        || l.frei < Cent::NULL
        || l.frei > l.bargeld
        || l.tagesstart <= Cent::NULL
        || l.hochstand < l.tagesstart
    {
        return None;
    }
    let bestand = l.geld.mal_stueck(l.bestand)?;
    let wert = l.bargeld.checked_add(bestand)?;
    if verlust(wert, l.tagesstart, i64::from(P.schutz.halt_tagesverlust_bp))?
        || verlust(
            wert,
            l.hochstand,
            i64::from(P.schutz.notbremse_hochstand_bp),
        )?
    {
        return Some(Entscheidung::Halt);
    }
    let isin = Isin::neu(P.etf_isin).ok()?;
    let ziel = P
        .startkapital
        .anteil_bp_ab(i64::from(P.etf_anteil_max_bp))?
        .checked_sub(P.ordergebuehr_max)?;
    let differenz = ziel.checked_sub(bestand)?;
    let schwelle = P.mindestorder.max(
        P.startkapital
            .anteil_bp_auf(i64::from(P.umschichtung_min_bp))?,
    );
    if differenz.abs()? < schwelle {
        return Some(Entscheidung::Halten);
    }
    let (richtung, limit, anzahl) = if differenz > Cent::NULL {
        let bar = l
            .frei
            .checked_sub(P.gebuehrenpuffer)?
            .checked_sub(P.ordergebuehr_max)?;
        let platz = ziel.checked_sub(l.brief.mal_stueck(l.bestand)?)?;
        let budget = bar.min(platz);
        if budget < schwelle {
            return Some(Entscheidung::Halten);
        }
        let stueck = u64::try_from(budget.0.checked_div(l.brief.0)?).ok()?;
        if !crate::echtkauf_passt(&isin, l.brief, stueck) {
            return Some(Entscheidung::Halten);
        }
        (Richtung::Kauf, l.brief, stueck)
    } else {
        let zielstueck = u64::try_from(ziel.0.checked_div(l.geld.0)?).ok()?;
        (
            Richtung::Verkauf,
            l.geld,
            l.bestand.checked_sub(zielstueck)?,
        )
    };
    let volumen = limit.mal_stueck(anzahl)?;
    if volumen < schwelle
        || volumen.anteil_bp_ab(i64::from(P.gebuehrenquote_max_bp))? < P.ordergebuehr_max
    {
        return Some(Entscheidung::Halten);
    }
    let kennung = Kennungsvergabe::nach(l.letzte_kennung)
        .vergib(1)?
        .into_iter()
        .next()?;
    Some(Entscheidung::Auftrag(GenehmigterAuftrag::neu(
        Auftrag {
            kennung,
            isin,
            richtung,
            stueck: anzahl,
            limit,
        },
        RegelBeleg {
            grenzen_abdruck: Grenzen::standard().fingerabdruck(),
            anlass: Anlass::Umschichtung,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nur_eunl_deckung_und_schutz_vor_umschichtung() -> Result<(), String> {
        let mut l = Lage {
            geld: Cent(12_000),
            brief: Cent(12_010),
            bestand: 0,
            bargeld: P.startkapital,
            frei: P.startkapital,
            tagesstart: P.startkapital,
            hochstand: P.startkapital,
            letzte_kennung: 0,
        };
        let Some(Entscheidung::Auftrag(a)) = entscheide(&l) else {
            return Err("Erstkauf".into());
        };
        assert_eq!(
            (
                a.auftrag().richtung,
                a.auftrag().stueck,
                a.auftrag().isin.als_str()
            ),
            (Richtung::Kauf, 8, P.etf_isin)
        );
        l.frei = Cent(21_999);
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halten)));
        l.bestand = 8;
        l.bargeld = Cent(3_702);
        l.frei = l.bargeld;
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halten)));
        l.geld = Cent(15_000);
        l.brief = Cent(15_010);
        let Some(Entscheidung::Auftrag(a)) = entscheide(&l) else {
            return Err("Umschichtung".into());
        };
        assert_eq!(
            (a.auftrag().richtung, a.auftrag().stueck),
            (Richtung::Verkauf, 2)
        );
        l.hochstand = Cent(160_000);
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halt)));
        l.hochstand = Cent(131_000);
        l.tagesstart = l.hochstand;
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halt)));
        Ok(())
    }
}
