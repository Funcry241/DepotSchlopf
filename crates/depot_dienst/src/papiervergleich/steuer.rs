//! Anzeige nach #679. Keine Rückwirkung auf Buchungen, Deckung oder Urteil.
//! Modell und Grenzen siehe docs/Papiersteuer.md.
use super::{Cent, Datum, Tag, Wert, reihen};
use depot_kern::{Isin, liste::ETF_ISIN};
use depot_lage::papiervergleich::Steuerbeleg;
use std::collections::BTreeMap;

#[derive(Default)]
struct Jahr {
    aktien: i128,
    sonst: i128, // Zehntelcent, nach Teilfreistellung
    bisher: i128,
}

impl Jahr {
    fn grundlage(&self) -> Option<i128> {
        self.aktien.max(0).checked_mul(10)?.checked_add(self.sonst)
    }

    fn last(&self, frei: i128) -> Option<i128> {
        let basis = self.grundlage()?.checked_sub(frei.checked_mul(10)?)?.max(0);
        // 25 % einschließlich 5,5 % Zuschlag, einmal auf ganze Cent aufrunden.
        self.bisher.checked_add(
            basis
                .checked_mul(211)?
                .checked_add(7999)?
                .checked_div(8000)?,
        )
    }

    fn abschliessen(&mut self, frei: i128) -> Option<()> {
        self.bisher = self.last(frei)?;
        self.sonst = self.grundlage()?.min(0);
        self.aktien = self.aktien.min(0);
        Some(())
    }
}

struct Los {
    kosten: i128,
    monatszahl: i128,
    anfang: i128,
    stueck: i128,
    vorab: i128,
}

impl Los {
    fn wechsel(&mut self, schluss: Cent, zins_bp: u16) -> Option<i128> {
        let ende = i128::from(schluss.0).checked_mul(self.stueck)?;
        let plus = ende.checked_sub(self.anfang)?.max(0);
        let basis = self
            .anfang
            .checked_mul(7)?
            .checked_mul(i128::from(zins_bp))?;
        let pauschale = basis
            .min(plus.checked_mul(100_000)?)
            .checked_mul(self.monatszahl)?
            .checked_add(1_199_999)?
            .checked_div(1_200_000)?;
        self.vorab = self.vorab.checked_add(pauschale)?;
        self.anfang = ende;
        self.monatszahl = 12;
        Some(pauschale)
    }
}

#[derive(Default)]
struct Konto {
    posten: BTreeMap<Isin, Vec<Los>>,
    schluss: BTreeMap<Isin, Cent>,
    jahr: Jahr,
    zeit: Option<u16>,
}

fn fonds(isin: &Isin) -> bool {
    ETF_ISIN.contains(&isin.als_str())
}

fn zins(jahr: u16) -> Option<u16> {
    match std::env::var(format!("DEPOTSCHLOPF_BASISZINS_BP_{jahr}")) {
        Ok(s) => s.parse().ok(),
        Err(std::env::VarError::NotPresent) if jahr == 2026 => Some(320),
        _ => None,
    }
}

impl Konto {
    fn wechsle(&mut self, tag: Datum, lokal: bool) -> Option<i128> {
        let frei = |jahr| {
            if lokal {
                match std::env::var(format!("DEPOTSCHLOPF_FREIBETRAG_CENT_{jahr}")) {
                    Ok(s) => return s.parse::<u64>().ok().map(i128::from),
                    Err(std::env::VarError::NotUnicode(_)) => return None,
                    Err(std::env::VarError::NotPresent) => (),
                }
            }
            Some(0)
        };
        let jahr = tag.jahr();
        if let Some(alt) = self.zeit.replace(jahr)
            && alt != jahr
        {
            self.jahr.abschliessen(frei(alt)?)?;
            for (isin, lose) in &mut self.posten {
                if fonds(isin) {
                    let kurs = *self.schluss.get(isin)?;
                    let bp = zins(alt)?;
                    for los in lose {
                        let betrag = los.wechsel(kurs, bp)?;
                        self.jahr.sonst = self.jahr.sonst.checked_add(betrag.checked_mul(7)?)?;
                    }
                }
            }
        }
        frei(jahr)
    }

    fn tag(&mut self, tag: Datum, wert: &Wert, lokal: bool) -> Option<Cent> {
        for beleg in &wert.steuerbelege {
            match beleg {
                Steuerbeleg::Kauf(d, isin, n, preis, gebuehr) => {
                    self.wechsle(*d, lokal)?;
                    let anfang = i128::from(preis.0);
                    self.posten.entry(isin.clone()).or_default().push(Los {
                        kosten: anfang.checked_add(i128::from(gebuehr.0))?,
                        anfang,
                        stueck: i128::from(*n),
                        vorab: 0,
                        monatszahl: 13_i128.checked_sub(i128::from(d.monat()))?,
                    });
                }
                Steuerbeleg::Verkauf(d, isin, netto) => {
                    self.wechsle(*d, lokal)?;
                    // Das Modell verkauft immer den gesamten Bestand.
                    let gewinn = self
                        .posten
                        .remove(isin)?
                        .iter()
                        .try_fold(i128::from(netto.0), |rest, los| {
                            rest.checked_sub(los.kosten)?.checked_sub(los.vorab)
                        })?;
                    if fonds(isin) {
                        self.jahr.sonst = self.jahr.sonst.checked_add(gewinn.checked_mul(7)?)?;
                    } else {
                        self.jahr.aktien = self.jahr.aktien.checked_add(gewinn)?;
                    }
                }
                Steuerbeleg::Fondsschluss(isin, kurs) => {
                    self.wechsle(tag, lokal)?;
                    self.schluss.insert(isin.clone(), *kurs);
                }
            }
        }
        let frei = self.wechsle(tag, lokal)?;
        wert.netto
            .checked_sub(Cent(i64::try_from(self.jahr.last(frei)?).ok()?))
    }
}

pub(super) fn verlauf<'a>(
    tage: impl Iterator<Item = &'a Tag>,
    lokal: bool,
) -> BTreeMap<Datum, [Option<Cent>; 4]> {
    let mut konten: [_; 4] = std::array::from_fn(|_| Some(Konto::default()));
    tage.map(|t| {
        let mut iter = konten.iter_mut();
        let werte = reihen(t).map(|(_, w)| {
            let konto = iter.next()?;
            let result = konto.as_mut()?.tag(t.tag, w, lokal);
            if result.is_none() {
                *konto = None;
            }
            result
        });
        (t.tag, werte)
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aktien_und_freibetrag() {
        let j = Jahr {
            aktien: 10_000,
            ..Jahr::default()
        };
        assert_eq!(j.last(0), Some(2638));
        assert_eq!(j.last(10_000), Some(0));
    }

    #[test]
    fn aktienverlust_bleibt_fuer_aktien() {
        let mut j = Jahr {
            aktien: -10_000,
            sonst: 70_000,
            bisher: 0,
        };
        assert_eq!(j.last(0), Some(1847));
        assert_eq!(j.abschliessen(0), Some(()));
        assert_eq!(j.aktien, -10_000);
        j.aktien = j.aktien.saturating_add(10_000);
        assert_eq!(j.last(0), Some(1847));
    }

    #[test]
    fn dezemberkauf_und_gewinnbegrenzung() {
        let mut los = Los {
            kosten: 120_000,
            anfang: 120_000,
            monatszahl: 1,
            stueck: 1,
            vorab: 0,
        };
        assert_eq!(los.wechsel(Cent(130_000), 320), Some(224));
        assert_eq!(los.wechsel(Cent(130_010), 320), Some(10));
        assert_eq!(los.wechsel(Cent(120_000), 320), Some(0));
    }

    #[test]
    fn eunl_bis_zum_verkauf_nur_vorab() -> Result<(), String> {
        let etf = Isin::neu("IE00B4L5Y983").map_err(|e| format!("{e:?}"))?;
        let alt = Datum::neu(2026, 1, 2).ok_or("Tag")?;
        let neu = Datum::neu(2027, 1, 4).ok_or("Tag")?;
        let mut konto = Konto::default();
        let mut w = Wert {
            netto: Cent(110_000),
            bar: Cent::NULL,
            gebuehren: Cent::NULL,
            nach_verkauf: None,
            steuerbelege: vec![
                Steuerbeleg::Kauf(alt, etf.clone(), 10, Cent(100_000), Cent::NULL),
                Steuerbeleg::Fondsschluss(etf.clone(), Cent(11_000)),
            ],
        };
        assert_eq!(konto.tag(alt, &w, false), Some(w.netto));
        w.steuerbelege.clear();
        // 2240 Cent Vorabpauschale, 1568 steuerpflichtig, 414 Steuer.
        assert_eq!(konto.tag(neu, &w, false), Some(Cent(109_586)));
        w.steuerbelege
            .push(Steuerbeleg::Verkauf(neu, etf, Cent(110_000)));
        assert_eq!(konto.tag(neu, &w, false), Some(Cent(108_153)));
        Ok(())
    }
}
