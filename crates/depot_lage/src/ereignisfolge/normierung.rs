//! Festkomma für die rein lesende Normierung der Ereignisfolge.

use depot_kern::Preis;

use super::MIN_VORFENSTER;

pub(super) const EINHEIT: i64 = 1_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Schaetzung {
    pub(super) paare: usize,
    pub(super) beta_millionstel: Option<i64>,
    pub(super) sigma_millionstel: Option<i64>,
}

#[derive(Default)]
struct Summen {
    wert: i128,
    eunl: i128,
    kreuzprodukt: i128,
    eunl_quadrat: i128,
}

impl Summen {
    fn aus(paare: &[(i64, i64)]) -> Option<Self> {
        paare.iter().try_fold(Self::default(), |s, &(wert, eunl)| {
            let wert = i128::from(wert);
            let eunl = i128::from(eunl);
            Some(Self {
                wert: s.wert.checked_add(wert)?,
                eunl: s.eunl.checked_add(eunl)?,
                kreuzprodukt: s.kreuzprodukt.checked_add(wert.checked_mul(eunl)?)?,
                eunl_quadrat: s.eunl_quadrat.checked_add(eunl.checked_mul(eunl)?)?,
            })
        })
    }

    fn beta(&self, n: i128) -> Option<i64> {
        let kovarianz = zentriert(n, self.wert, self.eunl, self.kreuzprodukt)?;
        let varianz = varianz_zaehler(n, self.eunl, self.eunl_quadrat)?;
        geteilt(kovarianz.checked_mul(i128::from(EINHEIT))?, varianz)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DimsonFehler {
    ZuWenigTripel,
    Kollinear,
    NichtBerechenbar,
}

#[derive(Default)]
struct DimsonSummen {
    wert: i128,
    eunl: i128,
    folge_eunl: i128,
    wert_eunl: i128,
    wert_folge: i128,
    eunl_folge: i128,
    eunl_quadrat: i128,
    folge_quadrat: i128,
}

impl DimsonSummen {
    fn aus(tripel: &[(i64, i64, i64)]) -> Option<Self> {
        tripel
            .iter()
            .try_fold(Self::default(), |s, &(wert, eunl, folge)| {
                let wert = i128::from(wert);
                let eunl = i128::from(eunl);
                let folge = i128::from(folge);
                Some(Self {
                    wert: s.wert.checked_add(wert)?,
                    eunl: s.eunl.checked_add(eunl)?,
                    folge_eunl: s.folge_eunl.checked_add(folge)?,
                    wert_eunl: s.wert_eunl.checked_add(wert.checked_mul(eunl)?)?,
                    wert_folge: s.wert_folge.checked_add(wert.checked_mul(folge)?)?,
                    eunl_folge: s.eunl_folge.checked_add(eunl.checked_mul(folge)?)?,
                    eunl_quadrat: s.eunl_quadrat.checked_add(eunl.checked_mul(eunl)?)?,
                    folge_quadrat: s.folge_quadrat.checked_add(folge.checked_mul(folge)?)?,
                })
            })
    }

    fn beta(&self, n: i128) -> Result<i64, DimsonFehler> {
        use DimsonFehler::{Kollinear, NichtBerechenbar};

        let varianz_eunl =
            varianz_zaehler(n, self.eunl, self.eunl_quadrat).ok_or(NichtBerechenbar)?;
        let varianz_folge =
            varianz_zaehler(n, self.folge_eunl, self.folge_quadrat).ok_or(NichtBerechenbar)?;
        let kovarianz_markt =
            zentriert(n, self.eunl, self.folge_eunl, self.eunl_folge).ok_or(NichtBerechenbar)?;
        // Die beiden Steigungen der zentrierten Normalgleichung nach Cramers Regel addieren.
        let varianzen = varianz_eunl
            .checked_mul(varianz_folge)
            .ok_or(NichtBerechenbar)?;
        let kovarianz_quadrat = kovarianz_markt
            .checked_mul(kovarianz_markt)
            .ok_or(NichtBerechenbar)?;
        let nenner = varianzen
            .checked_sub(kovarianz_quadrat)
            .ok_or(NichtBerechenbar)?;
        if nenner == 0 {
            return Err(Kollinear);
        }
        let zaehler = || {
            let kovarianz_wert_eunl = zentriert(n, self.wert, self.eunl, self.wert_eunl)?;
            let kovarianz_wert_folge = zentriert(n, self.wert, self.folge_eunl, self.wert_folge)?;
            let beitrag_eunl =
                kovarianz_wert_eunl.checked_mul(varianz_folge.checked_sub(kovarianz_markt)?)?;
            let beitrag_folge =
                kovarianz_wert_folge.checked_mul(varianz_eunl.checked_sub(kovarianz_markt)?)?;
            beitrag_eunl
                .checked_add(beitrag_folge)?
                .checked_mul(i128::from(EINHEIT))
        };
        geteilt(zaehler().ok_or(NichtBerechenbar)?, nenner).ok_or(NichtBerechenbar)
    }
}

fn zentriert(n: i128, summe_a: i128, summe_b: i128, produktsumme: i128) -> Option<i128> {
    n.checked_mul(produktsumme)?
        .checked_sub(summe_a.checked_mul(summe_b)?)
}

fn varianz_zaehler(n: i128, summe: i128, quadratsumme: i128) -> Option<i128> {
    zentriert(n, summe, summe, quadratsumme)
}

fn geteilt(zaehler: i128, nenner: i128) -> Option<i64> {
    if nenner <= 0 {
        return None;
    }
    i64::try_from(zaehler.checked_div(nenner)?).ok()
}

/// Ein Kursrückgang von 1 % ergibt −10.000 Millionstel einer einfachen Rendite.
pub(super) fn rendite(von: Preis, bis: Preis) -> Option<i64> {
    let vorher = i128::from(von.fein());
    let danach = i128::from(bis.fein());
    geteilt(
        danach
            .checked_sub(vorher)?
            .checked_mul(i128::from(EINHEIT))?,
        vorher,
    )
}

/// Die Paare enthalten je Sitzung die Rendite von Wert und EUNL in dieser Reihenfolge.
pub(super) fn schaetze(paare: &[(i64, i64)]) -> Schaetzung {
    let beta_millionstel = if paare.len() >= MIN_VORFENSTER
        && let Ok(n) = i128::try_from(paare.len())
        && let Some(summen) = Summen::aus(paare)
    {
        summen.beta(n)
    } else {
        None
    };
    Schaetzung {
        paare: paare.len(),
        beta_millionstel,
        sigma_millionstel: beta_millionstel.and_then(|beta| streuung(paare, beta)),
    }
}

/// Summe der Steigungen für EUNL derselben und der nächsten gemeinsamen Sitzung.
/// Die Tripel enthalten zuerst die Rendite des Werts, dann beide EUNL-Renditen.
pub(super) fn dimson(tripel: &[(i64, i64, i64)]) -> Result<i64, DimsonFehler> {
    if tripel.len() < MIN_VORFENSTER {
        return Err(DimsonFehler::ZuWenigTripel);
    }
    let n = i128::try_from(tripel.len()).map_err(|_| DimsonFehler::NichtBerechenbar)?;
    DimsonSummen::aus(tripel)
        .ok_or(DimsonFehler::NichtBerechenbar)?
        .beta(n)
}

fn abnormale_rendite(wert: i64, eunl: i64, beta: i64) -> Option<i64> {
    let einheit = i128::from(EINHEIT);
    let wert = i128::from(wert).checked_mul(einheit)?;
    let markt = i128::from(beta).checked_mul(i128::from(eunl))?;
    geteilt(wert.checked_sub(markt)?, einheit)
}

/// Stichprobenstreuung der Tagesresiduen mit demselben Beta wie die Vorwärtsmessung.
pub(super) fn streuung(paare: &[(i64, i64)], beta: i64) -> Option<i64> {
    if paare.len() < MIN_VORFENSTER {
        return None;
    }
    let n = i128::try_from(paare.len()).ok()?;
    let (summe, quadrate) = paare
        .iter()
        .try_fold((0_i128, 0_i128), |(s, q), &(wert, eunl)| {
            let ar = i128::from(abnormale_rendite(wert, eunl, beta)?);
            Some((s.checked_add(ar)?, q.checked_add(ar.checked_mul(ar)?)?))
        })?;
    let varianz =
        varianz_zaehler(n, summe, quadrate)?.checked_div(n.checked_mul(n.checked_sub(1)?)?)?;
    i64::try_from(u128::try_from(varianz).ok()?.isqrt()).ok()
}

/// Abnormale Rendite und Quotient zur Streuung im Messfenster, jeweils in Millionsteln.
pub(super) fn abnormal(
    s: Schaetzung,
    wert: i64,
    eunl: i64,
    handelstage: u8,
) -> (Option<i64>, Option<i64>) {
    let einheit = i128::from(EINHEIT);
    let ar = s
        .beta_millionstel
        .and_then(|beta| abnormale_rendite(wert, eunl, beta));
    let z = ar.zip(s.sigma_millionstel).and_then(|(ar, sigma)| {
        // +0 und +1 umfassen je eine Schlusskursänderung.
        let einheit_quadrat = einheit.checked_mul(einheit)?;
        let wurzel = i128::from(handelstage.max(1))
            .checked_mul(einheit_quadrat)?
            .isqrt();
        geteilt(
            i128::from(ar).checked_mul(einheit_quadrat)?,
            i128::from(sigma).checked_mul(wurzel)?,
        )
    });
    (ar, z)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identische_kurse_ergeben_beta_eins_und_abnormale_rendite_null() {
        let paare = [(-10_000, -10_000), (10_000, 10_000)].repeat(20);
        let s = schaetze(&paare);
        assert_eq!(s.beta_millionstel, Some(EINHEIT));
        assert_eq!(s.sigma_millionstel, Some(0));
        assert_eq!(abnormal(s, 12_345, 12_345, 1), (Some(0), None));
    }

    #[test]
    fn beta_ist_die_zentrierte_steigung() {
        let paare = [(7_000, 1_000), (11_000, 3_000)].repeat(20);
        let s = schaetze(&paare);
        assert_eq!(s.beta_millionstel, Some(2_000_000));
        assert_eq!(s.sigma_millionstel, Some(0));
        assert_eq!(abnormal(s, 11_000, 3_000, 5), (Some(5_000), None));
    }

    #[test]
    fn dimson_nimmt_eunl_der_folgesitzung_in_die_zentrierte_schaetzung_auf() {
        // Wert = 7000 + 2 * EUNL heute + 3 * EUNL der Folgesitzung.
        // Beide EUNL-Spalten sind korreliert und keine ist konstant.
        let mut tripel = [
            (6_000, 1_000, -1_000),
            (8_000, 2_000, -1_000),
            (13_000, 3_000, 0),
            (18_000, 4_000, 1_000),
        ]
        .repeat(10);
        let paare: Vec<_> = tripel.iter().map(|&(wert, eunl, _)| (wert, eunl)).collect();
        assert_eq!(schaetze(&paare).beta_millionstel, Some(4_100_000));
        assert_eq!(dimson(&tripel), Ok(5_000_000));
        let _ = tripel.pop();
        assert_eq!(dimson(&tripel), Err(DimsonFehler::ZuWenigTripel));
    }

    #[test]
    fn dimson_lehnt_singulaere_marktrenditen_und_ueberlauf_ab() {
        let singulaer = [(1_000, -1_000, -2_000), (2_000, 1_000, 2_000)].repeat(20);
        assert_eq!(dimson(&singulaer), Err(DimsonFehler::Kollinear));
        let ueberlauf = [(i64::MAX, i64::MIN, i64::MAX); 40];
        assert_eq!(dimson(&ueberlauf), Err(DimsonFehler::NichtBerechenbar));
    }

    #[test]
    fn streuung_des_ueberschusses_verwendet_n_minus_eins() {
        let paare = [
            (-20_000, -10_000),
            (0, -10_000),
            (0, 10_000),
            (20_000, 10_000),
        ]
        .repeat(10);
        let s = schaetze(&paare);
        assert_eq!(s.beta_millionstel, Some(EINHEIT));
        assert_eq!(s.sigma_millionstel, Some(10_127));
        assert_eq!(abnormal(s, 15_000, 5_000, 1), (Some(10_000), Some(987_459)));
        assert_eq!(
            abnormal(s, -15_000, -5_000, 1),
            (Some(-10_000), Some(-987_459))
        );
    }

    #[test]
    fn streuung_verwendet_beide_vorzeichen_und_das_gewaehlte_beta() {
        let paare = [
            (-30_000, -10_000),
            (-10_000, -10_000),
            (10_000, 10_000),
            (30_000, 10_000),
        ]
        .repeat(10);
        let s = schaetze(&paare);
        assert_eq!(s.beta_millionstel, Some(2_000_000));
        assert_eq!(s.sigma_millionstel, Some(10_127));
        assert_eq!(streuung(&paare, 2_000_000), Some(10_127));
        assert_eq!(streuung(&paare, EINHEIT), Some(14_322));
        assert_eq!(streuung(&[(1_000, 500); 39], 2_000_000), None);
    }

    #[test]
    fn z_normiert_mit_der_wurzel_der_horizontlaenge() {
        let s = Schaetzung {
            paare: 40,
            beta_millionstel: Some(EINHEIT),
            sigma_millionstel: Some(10_000),
        };
        for (tage, z) in [
            (0, EINHEIT),
            (1, EINHEIT),
            (4, 500_000),
            (5, 447_213),
            (20, 223_606),
        ] {
            assert_eq!(abnormal(s, 15_000, 5_000, tage), (Some(10_000), Some(z)));
        }
        assert_eq!(
            abnormal(s, -15_000, -5_000, 5),
            (Some(-10_000), Some(-447_213))
        );
    }

    #[test]
    fn zu_wenig_paare_und_konstanter_etf_lassen_beta_offen() {
        let kurz = schaetze(&[(20_000, 10_000); 39]);
        assert_eq!(kurz.paare, 39);
        assert_eq!(
            (kurz.beta_millionstel, kurz.sigma_millionstel),
            (None, None)
        );
        let konstant = schaetze(&[(20_000, 10_000), (-20_000, 10_000)].repeat(20));
        assert_eq!(konstant.beta_millionstel, None);
        assert_eq!(konstant.sigma_millionstel, None);
        assert_eq!(abnormal(konstant, 20_000, 10_000, 1), (None, None));
    }

    #[test]
    fn abschneiden_geht_in_beide_richtungen_zur_null() {
        let a = Preis::aus_fein(3);
        assert_eq!(rendite(a, Preis::aus_fein(4)), Some(333_333));
        assert_eq!(rendite(a, Preis::aus_fein(2)), Some(-333_333));
        assert_eq!(rendite(Preis::NULL, a), None);
        let s = Schaetzung {
            paare: 40,
            beta_millionstel: Some(1_500_000),
            sigma_millionstel: Some(20_000),
        };
        assert_eq!(abnormal(s, 10_000, 1_001, 1), (Some(8_498), Some(424_900)));
        assert_eq!(
            abnormal(s, -10_000, -1_001, 1),
            (Some(-8_498), Some(-424_900))
        );
    }

    #[test]
    fn ueberlauf_der_quadratsumme_laesst_schaetzung_offen() {
        let s = schaetze(&[(i64::MAX, i64::MIN); 40]);
        assert_eq!(s.paare, 40);
        assert_eq!((s.beta_millionstel, s.sigma_millionstel), (None, None));
    }
}
