//! Nur das EUNL-Konto austauschen. Alle übrigen Geldflüsse und Stücke
//! bleiben gleich. Ein fehlender Abschluss unterbricht die ganze Kette.
use super::{Boerse, Cent, Datum, Isin, Preis, Punkt, Stand, TopfId};
use crate::bewaehrungstor::{Prozess, STOPP};
use depot_kern::{Grenzen, Rundung};
use depot_lage::ausfuehrung::Richtung;
use std::fmt::Write as _;

type Tag = (Datum, Option<(Punkt, Preis, u64)>);

#[derive(Default)]
struct Schatten {
    bar: Cent,
    anzahl: u64,
    wert: Cent,
    test: Prozess,
}

fn handel(n: u64, ziel: u64, bar: Cent, k: Preis) -> Option<Cent> {
    if n == ziel {
        return Some(bar);
    }
    let g = Grenzen::standard();
    let kauf = ziel > n;
    let preis = g.papierkurs(
        Boerse::Xetra,
        k,
        if kauf { Rundung::Auf } else { Rundung::Ab },
    )?;
    let volumen = preis.mal_stueck(n.abs_diff(ziel))?;
    let frei = if kauf {
        bar.checked_sub(volumen)?
    } else {
        bar.checked_add(volumen)?
    };
    frei.checked_sub(g.gebuehren().fuer(volumen)?)
}

impl Schatten {
    fn tag(&mut self, bp: i64, fluss: Cent, sat: Cent, k: Preis) -> Option<Cent> {
        let bar = self.bar.checked_add(fluss)?;
        let frei = bar.checked_add(k.mal_stueck(self.anzahl, Rundung::Ab)?)?;
        let ziel = frei
            .checked_add(sat)?
            .anteil_bp_ab(bp)?
            .min(frei)
            .max(Cent::NULL);
        let mut n = k.stueck_fuer(Preis::aus_cent(ziel)?)?;
        loop {
            let rest = handel(self.anzahl, n, bar, k)?;
            if rest >= Cent::NULL {
                self.bar = rest;
                self.anzahl = n;
                self.wert = sat
                    .checked_add(rest)?
                    .checked_add(k.mal_stueck(n, Rundung::Ab)?)?;
                return Some(self.wert);
            }
            n = n.checked_sub(1)?;
        }
    }
}

fn geldfluss(s: &Stand, id: TopfId, isin: &Isin, von: Datum, bis: Datum) -> Option<Cent> {
    s.ausfuehrungsfolge()
        .filter(|(a, _)| a.topf == id && a.isin == *isin)
        .try_fold(Cent::NULL, |sum, (a, f)| {
            let d = f.kurszeit?.frankfurt_tag()?;
            if d <= von || d > bis {
                return Some(sum);
            }
            let v = f.kurs.mal_stueck(f.stueck)?;
            match a.richtung {
                Richtung::Kauf => sum.checked_sub(v)?,
                Richtung::Verkauf => sum.checked_add(v)?,
            }
            .checked_sub(f.gebuehr)
        })
}

pub(super) fn bericht(
    s: &mut String,
    stand: &Stand,
    id: TopfId,
    isin: &Isin,
    von: Datum,
    tage: &[Tag],
) {
    let _ = writeln!(
        s,
        "\n### Topf {id:?} · feste EUNL-Schatten\n\nDifferenz zum Topf in Cent nach Spread und Gebühren. Gleiche Satelliten, Rest bar. Täglich zum Xetra-Schluss ganze Stücke bis zum Ziel. Erst ab dem ersten KI-Vermerk zählt der e-Prozess je Variante (Milliardstel, Schwelle 20 Milliarden).\n\n| Tag | S0 | S30 | S90 | e-Werte |\n|---|---:|---:|---:|---|"
    );
    let start = stand
        .begruendungen()
        .iter()
        .find(|(_, wer, t)| wer == "EUNL-Quote" && t.starts_with(&format!("{id:?} ")))
        .map(|x| x.0);
    let mut modelle: [Schatten; 3] = std::array::from_fn(|_| Schatten::default());
    let mut vorher = None;
    let mut aktiv = false;
    for &(d, p) in tage {
        let neu = start.is_some_and(|tag| d >= tag);
        if neu && !aktiv {
            vorher = None;
            modelle = std::array::from_fn(|_| Schatten::default());
            aktiv = true;
        }
        let result = (|| {
            let (punkt, k, n) = p?;
            let kern = k.mal_stueck(n, Rundung::Ab)?;
            let sat = punkt.wert.checked_sub(punkt.bar)?.checked_sub(kern)?;
            let (fluss, basis) = if let Some((tag, bar, wert)) = vorher {
                if Some(tag) != Boerse::Xetra.bezugstag(d) {
                    return None;
                }
                (
                    punkt
                        .bar
                        .checked_sub(bar)?
                        .checked_sub(geldfluss(stand, id, isin, tag, d)?)?,
                    wert,
                )
            } else {
                (punkt.bar.checked_add(kern)?, punkt.wert)
            };
            let mut zeile = String::new();
            for (m, bp) in modelle.iter_mut().zip([0, 3000, 9000]) {
                let alt = if vorher.is_some() { m.wert } else { basis };
                let wert = m.tag(bp, fluss, sat, k)?;
                if aktiv {
                    m.test.fortsetzen(
                        i128::from(wert.0).checked_mul(i128::from(basis.0))?,
                        i128::from(alt.0).checked_mul(i128::from(punkt.wert.0))?,
                    )?;
                }
                let _ = write!(zeile, " {} |", wert.checked_sub(punkt.wert)?.0);
            }
            vorher = Some((d, punkt.bar, punkt.wert));
            Some(zeile)
        })();
        if let Some(zeile) = result {
            if d >= von {
                let e = if aktiv {
                    modelle
                        .iter()
                        .map(|m| {
                            format!(
                                "{}{}",
                                m.test.e,
                                if m.test.e >= STOPP {
                                    " Rückfallschwelle"
                                } else {
                                    ""
                                }
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(" / ")
                } else {
                    "vor KI-Start".into()
                };
                let _ = writeln!(s, "| {d} |{zeile} {e} |");
            }
        } else {
            let _ = writeln!(s, "\nAb {d} offen · Kurs, Abschluss oder Deckung fehlt.");
            if aktiv {
                break;
            }
            vorher = None;
            modelle = std::array::from_fn(|_| Schatten::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gleiche_satelliten_und_kosten_nur_bei_handel() -> Result<(), String> {
        let k = Preis::lies_euro("100").ok_or("Kurs")?;
        let mut m = Schatten::default();
        let wert = m
            .tag(9000, Cent(400_000), Cent(100_000), k)
            .ok_or("Modell")?;
        assert!(wert < Cent(500_000) && m.bar >= Cent::NULL);
        assert_eq!(m.anzahl, 39);
        assert_eq!(m.tag(9000, Cent::NULL, Cent(100_000), k), Some(wert));
        assert_eq!(
            Schatten::default().tag(0, Cent(400_000), Cent(100_000), k),
            Some(Cent(500_000))
        );
        Ok(())
    }
}
