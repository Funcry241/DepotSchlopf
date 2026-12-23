//! Modell der v3. Liefert nur Stückzahlen, niemals einen Handelsauftrag.
use super::{Cent, Depot, Grenzen, Isin, START as KAPITAL};
use depot_kern::messlatte::ibkr::{PLAN_ECHT as E, PLAN_PAPIER as P};
use depot_regelwerk::langfrist::Lage;
fn gebuehr(wert: Cent) -> Option<Cent> {
    Grenzen::standard().gebuehren().fuer(wert)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kern {
    Halt,
    Stueck(u64),
}

// Nur im Papiermodell. Pro Schluss höchstens ein neuer Kernkauf.
// Jede weitere Entscheidung verwendet den dann aktuellen Bestand und Kurs.
pub(super) fn papierkern(l: &Lage, ziel: Cent) -> Option<Kern> {
    let wert = l.bargeld.checked_add(l.geld.mal_stueck(l.bestand)?)?;
    for (basis, bp) in [
        (l.tagesstart, P.schutz.halt_tagesverlust_bp),
        (l.hochstand, P.schutz.notbremse_hochstand_bp),
    ] {
        if wert <= basis.checked_sub(basis.anteil_bp_auf(i64::from(bp))?)? {
            return Some(Kern::Halt);
        }
    }
    let rest = ziel.checked_sub(l.brief.mal_stueck(l.bestand)?)?;
    let budget = l
        .frei
        .checked_sub(P.gebuehrenpuffer)?
        .min(rest)
        .checked_sub(P.ordergebuehr_max)?;
    let min = P
        .mindestorder
        .max(KAPITAL.anteil_bp_auf(i64::from(P.umschichtung_min_bp))?);
    if budget < min {
        return Some(Kern::Stueck(0));
    }
    let mut oben = u64::try_from(budget.0.checked_div(l.brief.0)?).ok()?;
    let mut unten = 0u64;
    while unten < oben {
        let n = unten.checked_add(oben.checked_sub(unten)?.div_ceil(2))?;
        if gebuehr(l.brief.mal_stueck(n)?)? <= P.ordergebuehr_max {
            unten = n;
        } else {
            oben = n.checked_sub(1)?;
        }
    }
    Some(Kern::Stueck(if l.brief.mal_stueck(unten)? >= min {
        unten
    } else {
        0
    }))
}

/// Die 97-Prozent-Regel ist ein Papiervergleich mit den tatsächlichen
/// Modellkosten. Die unbestätigte Erstkaufgrenze wird hier nicht angewendet.
pub(in crate::papiervergleich) fn regel(
    d: &Depot,
    id: &Isin,
    geld: Cent,
    brief: Cent,
) -> Option<(u64, &'static str)> {
    let bestand = d.positionen.get(id).map_or(0, |p| p.stueck);
    let wert = d.bar.checked_add(geld.mal_stueck(bestand)?)?;
    for (basis, bp) in [
        (d.vortag, E.schutz.halt_tagesverlust_bp),
        (d.hoch, E.schutz.notbremse_hochstand_bp),
    ] {
        if wert <= basis.checked_sub(basis.anteil_bp_auf(i64::from(bp))?)? {
            return Some((0, "Halt"));
        }
    }
    let ziel = KAPITAL.anteil_bp_ab(i64::from(E.etf_anteil_max_bp))?;
    let platz = ziel.checked_sub(brief.mal_stueck(bestand)?)?;
    let budget = d.bar.checked_sub(E.gebuehrenpuffer)?.min(platz);
    let minimum = E
        .mindestorder
        .max(KAPITAL.anteil_bp_auf(i64::from(E.umschichtung_min_bp))?);
    if budget < minimum {
        return Some((0, "Halten"));
    }
    let mut n = u64::try_from(budget.0.checked_div(brief.0)?).ok()?;
    while n > 0 {
        let v = brief.mal_stueck(n)?;
        if v < minimum {
            break;
        }
        let kosten = gebuehr(v)?;
        if v.checked_add(kosten)? <= budget && (bestand == 0 || kosten <= E.ordergebuehr_max) {
            return Some((n, "Kauf"));
        }
        n = n.checked_sub(1)?;
    }
    Some((0, "Halten"))
}
#[test]
fn kern_und_r1_getrennt() -> Result<(), String> {
    let brief = Cent(10_000);
    let id = Isin::neu(E.etf_isin).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        regel(&Depot::default(), &id, brief, brief),
        Some((96, "Kauf"))
    );
    assert_eq!(gebuehr(Cent(386_000)), Some(Cent(218)));
    assert_eq!(gebuehr(Cent(386_001)), Some(Cent(219)));
    let mut l = Lage {
        geld: brief,
        brief,
        bestand: 0,
        bargeld: KAPITAL,
        frei: KAPITAL,
        tagesstart: KAPITAL,
        hochstand: KAPITAL,
        letzte_kennung: 0,
    };
    assert_eq!(papierkern(&l, Cent(600_000)), Some(Kern::Stueck(38)));
    l.bargeld = Cent(950_000);
    l.frei = l.bargeld;
    assert_eq!(papierkern(&l, Cent(600_000)), Some(Kern::Halt));
    assert!(!depot_regelwerk::echtkauf_passt(&id, brief, 38));
    Ok(())
}
