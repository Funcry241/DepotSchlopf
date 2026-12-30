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

/// Dieselben Grenzen für den Erstentscheid und für einen offenen Kaufrest.
pub fn verlusthalt(
    wert: Cent,
    start: Cent,
    hoch: Cent,
    schutz: &depot_kern::messlatte::ibkr::Schutz,
) -> Option<bool> {
    if start <= Cent::NULL || hoch < start {
        return None;
    }
    Some(
        verlust(wert, start, i64::from(schutz.halt_tagesverlust_bp))?
            || verlust(wert, hoch, i64::from(schutz.notbremse_hochstand_bp))?,
    )
}

/// Das Ziel begrenzt Erst- und Nachkäufe. Kursgewinne darüber lösen keinen Verkauf aus.
/// Beide Verlustgrenzen sperren neue Orders. Ein Verkauf bei Notbremse erfordert
/// eine eigene Bestätigung.
pub fn entscheide(l: &Lage) -> Option<Entscheidung> {
    mit_grund(l).map(|(entscheidung, _)| entscheidung)
}

/// Die Begründung entsteht im selben Zweig wie die Entscheidung. Keine zweite Berechnung.
pub fn mit_grund(l: &Lage) -> Option<(Entscheidung, &'static str)> {
    mit_einsatz(l, P.startkapital, false)
}

// Auch bei sehr kleinem Stückpreis nur logarithmisch viele Gebührenprüfungen.
pub(crate) fn stueckzahl(budget: Cent, brief: Cent, maximum: Cent) -> Option<u64> {
    let gebuehren = Grenzen::standard().gebuehren();
    let mut oben = u64::try_from(budget.0.checked_div(brief.0)?).ok()?;
    let mut unten = 0_u64;
    while unten < oben {
        let mitte = unten.checked_add(oben.checked_sub(unten)?.div_ceil(2))?;
        if gebuehren.fuer(brief.mal_stueck(mitte)?)? <= maximum {
            unten = mitte;
        } else {
            oben = mitte.checked_sub(1)?;
        }
    }
    Some(unten)
}

pub fn mit_einsatz(l: &Lage, betrag: Cent, erster: bool) -> Option<(Entscheidung, &'static str)> {
    let p = depot_kern::messlatte::ibkr::kaufprofil(betrag, erster)?;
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
    if verlusthalt(wert, l.tagesstart, l.hochstand, &p.schutz)? {
        return Some((Entscheidung::Halt, "Verlustgrenze erreicht."));
    }
    let isin = Isin::neu(p.etf_isin).ok()?;
    let ziel = p
        .startkapital
        .anteil_bp_ab(i64::from(p.etf_anteil_max_bp))?
        .checked_sub(p.ordergebuehr_max)?;
    let differenz = ziel.checked_sub(bestand)?;
    let schwelle = p.mindestorder.max(
        p.startkapital
            .anteil_bp_auf(i64::from(p.umschichtung_min_bp))?,
    );
    if differenz < schwelle {
        return Some((
            Entscheidung::Halten,
            "EUNL halten. Kein Auftrag erforderlich. Abstand zum Anlageziel unter der Mindestschwelle.",
        ));
    }
    let bar = l
        .frei
        .checked_sub(p.gebuehrenpuffer)?
        .checked_sub(p.ordergebuehr_max)?;
    let platz = ziel.checked_sub(l.brief.mal_stueck(l.bestand)?)?;
    let budget = bar.min(platz);
    if budget < schwelle {
        return Some((
            Entscheidung::Halten,
            "EUNL halten. Kein Auftrag erforderlich. Kaufbudget nach Reserven und Zielgrenze zu klein.",
        ));
    }
    let stueck = stueckzahl(budget, l.brief, p.ordergebuehr_max)?;
    if !crate::kauf_passt(&p, &isin, l.brief, stueck) {
        return Some((
            Entscheidung::Halten,
            "EUNL halten. Kein Auftrag erforderlich. Stückzahl oder Limit außerhalb der Kaufgrenzen.",
        ));
    }
    let volumen = l.brief.mal_stueck(stueck)?;
    if volumen < schwelle
        || volumen.anteil_bp_ab(i64::from(p.gebuehrenquote_max_bp))? < p.ordergebuehr_max
    {
        return Some((
            Entscheidung::Halten,
            "EUNL halten. Kein Auftrag erforderlich. Mindestvolumen oder Gebührenquote nicht erfüllt.",
        ));
    }
    let kennung = Kennungsvergabe::nach(l.letzte_kennung)
        .vergib(1)?
        .into_iter()
        .next()?;
    Some((
        Entscheidung::Auftrag(GenehmigterAuftrag::neu(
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
        )),
        "Kauf bis zur Zielgrenze innerhalb des verfügbaren Budgets.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verkaufsgrenze_gilt_auch_bei_kursgewinn() {
        let gebuehren = Grenzen::standard().gebuehren();
        let maximum = depot_kern::messlatte::ibkr::VERKAUF_MAX;
        assert_eq!(gebuehren.fuer(Cent(1_150_000)), Some(maximum));
        assert!(gebuehren.fuer(Cent(1_150_001)).is_some_and(|g| g > maximum));
    }

    #[test]
    fn teilfuellung_und_folgeauftrag() {
        let kapital = Cent(1_000_000);
        let mut lage = Lage {
            geld: Cent(9_600),
            brief: Cent(9_600),
            bestand: 0,
            bargeld: kapital,
            frei: kapital,
            tagesstart: kapital,
            hochstand: kapital,
            letzte_kennung: 0,
        };
        let kauf = |l: &Lage, erster| {
            let (Entscheidung::Auftrag(a), _) = mit_einsatz(l, kapital, erster)? else {
                return None;
            };
            Some(a.auftrag().stueck)
        };
        assert_eq!(kauf(&lage, true), Some(100));
        assert_eq!(
            Grenzen::standard().gebuehren().fuer(Cent(970_000)),
            Some(Cent(510))
        );
        lage.bestand = 40;
        lage.bargeld = Cent(615_800);
        lage.frei = lage.bargeld;
        lage.letzte_kennung = 1;
        assert_eq!(kauf(&lage, false), Some(40));
        assert_eq!(stueckzahl(Cent(600_000), Cent(100), Cent(218)), Some(3860));
        assert!(mit_einsatz(&lage, Cent(999_999), true).is_none());
    }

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
        assert!(mit_grund(&l).is_some_and(|(_, g)| g.starts_with("Kauf bis")));
        l.frei = Cent(21_999);
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halten)));
        assert!(mit_grund(&l).is_some_and(|(_, g)| g.contains("Kaufbudget")));
        l.bestand = 8;
        l.bargeld = Cent(3_702);
        l.frei = l.bargeld;
        assert!(matches!(entscheide(&l), Some(Entscheidung::Halten)));
        assert!(mit_grund(&l).is_some_and(|(_, g)| g.contains("Anlageziel")));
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
