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

/// Das Ziel begrenzt Erst- und Nachkäufe. Kursgewinne darüber lösen keinen Verkauf aus.
/// Beide Verlustgrenzen sperren neue Orders. Ein Verkauf bei Notbremse erfordert
/// eine eigene Bestätigung.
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
    if differenz < schwelle {
        return Some(Entscheidung::Halten);
    }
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
    let volumen = l.brief.mal_stueck(stueck)?;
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
            richtung: Richtung::Kauf,
            stueck,
            limit: l.brief,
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
    fn nachkauf_begrenzt_den_gesamten_bestand_zum_briefkurs() -> Result<(), String> {
        // Acht Stück kosten je nach Briefkurs 967,76 € oder 967,84 € bei 967,82 € Kaufziel.
        for (brief, stueck) in [(Cent(12_097), 3), (Cent(12_098), 2)] {
            let l = Lage {
                geld: Cent(12_096),
                brief,
                bestand: 5,
                bargeld: Cent(40_000),
                frei: Cent(40_000),
                tagesstart: P.startkapital,
                hochstand: P.startkapital,
                letzte_kennung: 1,
            };
            let Some(Entscheidung::Auftrag(a)) = entscheide(&l) else {
                return Err(format!("Nachkauf bei {brief}"));
            };
            let kauf = a.auftrag();
            assert_eq!(
                (kauf.richtung, kauf.stueck, kauf.limit),
                (Richtung::Kauf, stueck, brief)
            );
        }
        Ok(())
    }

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
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halten)));
        l.hochstand = Cent(160_000);
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halt)));
        l.hochstand = Cent(131_000);
        l.tagesstart = l.hochstand;
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halt)));
        Ok(())
    }
}
