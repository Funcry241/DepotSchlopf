//! Nur das EUNL-Konto austauschen. Alle übrigen Geldflüsse und Stücke
//! bleiben gleich. Ein fehlender Abschluss unterbricht die ganze Kette.
use depot_journal::Stand;
use depot_kern::{Boerse, Cent, Datum, Grenzen, Isin, Preis, Rundung, TopfId};
use depot_regelwerk::Richtung;
use std::fmt::Write as _;
const SKALA: i128 = 1_000_000_000;
const STOPP: i128 = 20 * SKALA;

#[derive(Clone, Debug)]
struct Prozess {
    pub e: i128,
    summe: i128,
    quadrate: i128,
}

impl Default for Prozess {
    fn default() -> Self {
        Self {
            e: SKALA,
            summe: 0,
            quadrate: 0,
        }
    }
}

impl Prozess {
    // Nur Informationen bis t-1. Keine Kappung der eingetretenen Rendite.
    fn einsatz(&self) -> Option<i128> {
        if self.quadrate == 0 {
            return Some(SKALA / 2);
        }
        Some(
            // x liegt in Nanoteilen vor, x² in deren Quadrat. Erst bei
            // λ = Summe(x) / Summe(x²) auf die Ausgabeskala zurückrechnen.
            self.summe
                .checked_mul(SKALA)?
                .checked_mul(SKALA)?
                .checked_div(self.quadrate)?
                .clamp(0, SKALA),
        )
    }

    fn fortsetzen(&mut self, zaehler: i128, nenner: i128) -> Option<()> {
        if zaehler <= 0 || nenner <= 0 {
            return None;
        }
        let einsatz = self.einsatz()?;
        let x = zaehler
            .checked_mul(SKALA)?
            .checked_div(nenner)?
            .checked_sub(SKALA)?;
        // Auch bei negativen x nach unten runden, damit Rundung die Evidenz nicht erhöht.
        let faktor = SKALA.checked_add(einsatz.checked_mul(x)?.checked_div_euclid(SKALA)?)?;
        self.e = self.e.checked_mul(faktor)?.checked_div(SKALA)?;
        self.summe = self.summe.checked_add(x)?;
        self.quadrate = self.quadrate.checked_add(x.checked_mul(x)?)?;
        Some(())
    }
}

use super::bewertung::{abschlusskurse, kurse, stichtag};
#[derive(Clone, Copy, Debug)]
pub struct Punkt {
    pub wert: Cent,
    pub bar: Cent,
    pub basis: Cent,
}
pub type Tag = (Datum, Option<(Punkt, Preis, u64)>);

pub fn reihe(stand: &Stand, id: TopfId, isin: &Isin, bis: Datum) -> Vec<Tag> {
    let liste = depot_kern::liste::beobachtungsliste().unwrap_or_default();
    stand
        .tagesschluesse()
        .iter()
        .filter(|(d, _)| *d <= bis && Boerse::Xetra.handelstag(*d))
        .map(|(d, t)| {
            let punkt = (|| {
                let tag = *d;
                let topf = t.get(&id)?;
                let mut ersatz = std::collections::BTreeSet::new();
                for (_, wer, text) in stand.begruendungen().iter().filter(|(d, _, _)| *d == tag) {
                    if wer == "Daten"
                        && text.starts_with("Zyklus ")
                        && text.ends_with("niemand wird gefragt, kein Auftrag")
                    {
                        return None;
                    }
                    if wer == crate::AUSWAHL
                        && let Some((i, _)) = text
                            .strip_prefix(crate::ERSATZKURS)
                            .and_then(|v| v.split_once(" · "))
                        && let Ok(i) = Isin::neu(i)
                    {
                        ersatz.insert(i);
                    }
                }
                let belege = abschlusskurse(stand, tag, &liste, &ersatz).ok()?;
                let k = kurse(
                    stichtag(stand, tag)?,
                    belege
                        .into_values()
                        .filter(|b| b.isin() == isin || topf.stueck(b.isin()) > 0),
                )
                .ok()?;
                let preis = k.kurs(isin)?;
                let wert = topf.wert_gerundet(&k, Rundung::Ab)?;
                Some((
                    Punkt {
                        wert,
                        bar: topf.bargeld(),
                        basis: Cent(preis.fein()),
                    },
                    preis,
                    topf.stueck(isin),
                ))
            })();
            (*d, punkt)
        })
        .collect()
}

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

pub fn bericht(
    s: &mut String,
    stand: &Stand,
    id: TopfId,
    isin: &Isin,
    von: Datum,
    tage: &[Tag],
) -> Option<(Datum, i64)> {
    let mut rueckfall = None;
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
            if aktiv
                && rueckfall.is_none()
                && let Some(bp) = beste(&modelle)
            {
                rueckfall = Some((d, bp));
                let _ = writeln!(
                    s,
                    "| {d} | Hinweis an die KIs: feste {bp} bp vorn | | | e ≥ 20 |"
                );
            }
            if d >= von {
                let e = if aktiv {
                    modelle
                        .iter()
                        .map(|m| {
                            format!(
                                "{}{}",
                                m.test.e,
                                if m.test.e >= STOPP {
                                    " Hinweisschwelle"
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
    rueckfall
}
fn beste(modelle: &[Schatten; 3]) -> Option<i64> {
    modelle
        .iter()
        .zip([0, 3000, 9000])
        .max_by_key(|(m, _)| m.wert)
        .filter(|(m, _)| m.test.e >= STOPP)
        .map(|(_, bp)| bp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nur_die_beste_feste_quote_an_der_schwelle() {
        let mut modelle: [Schatten; 3] = std::array::from_fn(|_| Schatten::default());
        let [bar, _, hoch] = &mut modelle;
        bar.test.e = STOPP;
        hoch.wert = Cent(500_000);
        hoch.test.e = STOPP.saturating_sub(1);
        assert_eq!(beste(&modelle), None);
        let [_, _, hoch] = &mut modelle;
        hoch.test.e = STOPP;
        assert_eq!(beste(&modelle), Some(9000));
    }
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
