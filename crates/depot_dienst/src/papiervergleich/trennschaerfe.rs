//! Reine Anzeige für variable Stichproben. Das feste Urteil bleibt unabhängig.
use super::{Cent, Messung};
const LAG: usize = 5;
// ln(w) = k ln(2) + 2 atanh((w - 2^k)/(w + 2^k)). Das Argument liegt
// zwischen 0 und 1/3. Erst nach der Reihe von Piko- auf Nanoeinheiten runden.
fn logarithmus(wert: Cent) -> Option<i128> {
    const PIKO: i128 = 1_000_000_000_000;
    let w = i128::from(wert.0);
    let k = w.checked_ilog2()?;
    let potenz = 1_i128.checked_shl(k)?;
    let x = w
        .checked_sub(potenz)?
        .checked_mul(PIKO)?
        .checked_div(w.checked_add(potenz)?)?;
    let quadrat = x.checked_mul(x)?.checked_div(PIKO)?;
    let mut term = x;
    let mut summe = 0_i128;
    for nenner in (1..=25).step_by(2) {
        summe = summe.checked_add(term.checked_div(nenner)?)?;
        term = term.checked_mul(quadrat)?.checked_div(PIKO)?;
    }
    i128::from(k)
        .checked_mul(693_147_180_560)?
        .checked_add(summe.checked_mul(2)?)?
        .checked_add(500)?
        .checked_div(1_000)
}

fn streuung(d: &[i128]) -> Option<(i128, i128)> {
    let n = i128::try_from(d.len()).ok()?;
    let summe = d.iter().copied().try_fold(0_i128, i128::checked_add)?;
    let z = d
        .iter()
        .map(|x| x.checked_mul(n)?.checked_sub(summe))
        .collect::<Option<Vec<_>>>()?;
    let mut s = 0_i128;
    for lag in 0..=LAG {
        let produkt = z
            .iter()
            .zip(z.iter().skip(lag))
            .try_fold(0_i128, |v, (x, y)| v.checked_add(x.checked_mul(*y)?))?;
        let gewicht = if lag == 0 {
            6
        } else {
            6_i128
                .checked_sub(i128::try_from(lag).ok()?)?
                .checked_mul(2)?
        };
        s = s.checked_add(produkt.checked_mul(gewicht)?)?;
    }

    if s <= 0 {
        return None;
    }
    // S = s / (6 n²). Tagesstreuung sqrt(S/n), Grenze 1,75 * 250 * sqrt(S)/n.
    let sigma = s
        .checked_div(6i128.checked_mul(n.checked_pow(3)?)?)?
        .checked_isqrt()?;
    let wurzel = s.checked_mul(6)?.checked_isqrt()?.checked_add(1)?;
    let grenze = wurzel
        .checked_mul(175 * 250)?
        .checked_div(600i128.checked_mul(n.checked_pow(2)?)?)?;
    Some((sigma, grenze))
}

fn zahl(v: i128) -> String {
    let z = v.saturating_add(5_000) / 10_000;
    format!("{},{:03} %", z / 1000, z % 1000)
}
fn paar(m: &Messung, rang: bool) -> Option<String> {
    let mut alt = 0i128;
    let mut d = Vec::new();
    for t in &m.tage {
        if rang && !t.rang_vollstaendig {
            return None;
        }
        let basis = if rang {
            t.mechanisch.netto
        } else {
            t.halten.netto
        };
        let neu = logarithmus(t.forschung.netto)?.checked_sub(logarithmus(basis)?)?;
        d.push(neu.checked_sub(alt)?);
        alt = neu;
    }
    let (sigma, x) = streuung(&d)?;
    Some(format!(
        "Rechnerische Schwelle bei t = 1,75 · {} p.a. (bisher {} Xetra-Tage, σ täglich {}), keine Aussage zur Trefferchance",
        zahl(x),
        d.len(),
        zahl(sigma)
    ))
}

pub(super) fn zeilen(m: &Messung) -> Vec<String> {
    if m.tage.len() < 20 {
        return vec!["Trennschärfe · noch zu wenige Tage".into()];
    }
    [("R0", false), ("R3", true)]
        .map(|(name, r)| {
            format!(
                "R2 gegen {name} · {}",
                paar(m, r).unwrap_or_else(|| "offen".into())
            )
        })
        .to_vec()
}

#[test]
fn zwei_entfernte_impulse() {
    // 20 Tage, +1 % und −1 % mehr als fünf Tage auseinander. S = 2 * 10^14.
    let mut d = vec![0; 20];
    if let Some(v) = d.first_mut() {
        *v = 10_000_000;
    }
    if let Some(v) = d.last_mut() {
        *v = -10_000_000;
    }
    assert_eq!(streuung(&d), Some((3_162_277, 309_359_216)));
    assert_eq!(streuung(&[0; 20]), None);
}
