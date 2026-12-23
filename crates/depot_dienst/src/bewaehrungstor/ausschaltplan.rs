//! Ausschaltplan für einen späteren Aktienteil im Echtbereich (Forum #1787, V4).
//! Reine Rechnung ohne Journal, Broker, Anzeige oder Einstellung. Verdrahtung und
//! Grenzen erst nach Otters Grenzfreigabe.
//!
//! Je Xetra-Schluss kommen zwei Werte nach allen Kosten: der Aktienteil und derselbe
//! Startbetrag in EUNL. Bewusst kein e-Prozess: Mit einem Einsatz von höchstens 1
//! braucht e ≥ 20 mindestens ln(20)/μ Tage, bei 20 % Rückstand im Jahr also über drei
//! Jahre. Zur Schadensbegrenzung dienen deshalb zwei feste Grenzen. Einmal aus bleibt
//! aus: kein Wiederanlauf und keine Neuwahl des Starts.
use depot_kern::Cent;

/// Grund für das Ausschalten. `Weiter` heißt: Aktienteil darf bleiben.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Befund {
    Weiter,
    /// Der Aktienteil liegt mindestens `rueckstand_bp` hinter demselben Betrag in EUNL.
    Rueckstand,
    /// Der Aktienteil liegt mindestens `verlust_bp` unter seinem Startwert.
    Verlust,
}

#[derive(Debug)]
pub struct Ausschaltplan {
    verlustgrenze: Cent,
    rueckstand_rest_bp: i128,
    aus: Option<Befund>,
}

fn rest_bp(bp: i64) -> Option<i128> {
    if !(1..=10_000).contains(&bp) {
        return None;
    }
    Some(i128::from(10_000_i64.checked_sub(bp)?))
}

impl Ausschaltplan {
    /// Beide Grenzen zwischen 1 und 10.000 bp. Die Verlustgrenze wird zugunsten des
    /// Schutzes aufgerundet.
    pub fn neu(start: Cent, verlust_bp: i64, rueckstand_bp: i64) -> Option<Self> {
        if start <= Cent::NULL {
            return None;
        }
        let verlustgrenze = i64::try_from(
            i128::from(start.0)
                .checked_mul(rest_bp(verlust_bp)?)?
                .checked_add(9_999)?
                .checked_div(10_000)?,
        )
        .ok()?;
        Some(Self {
            verlustgrenze: Cent(verlustgrenze),
            rueckstand_rest_bp: rest_bp(rueckstand_bp)?,
            aus: None,
        })
    }

    /// Bucht einen Schluss. `None` bei nicht positiven Werten oder Überlauf:
    /// Der Aufrufer behandelt das wie einen fehlenden Beleg und schaltet nicht ein.
    pub fn buche(&mut self, aktien: Cent, eunl: Cent) -> Option<Befund> {
        if let Some(befund) = self.aus {
            return Some(befund);
        }
        if aktien <= Cent::NULL || eunl <= Cent::NULL {
            return None;
        }
        let links = i128::from(aktien.0).checked_mul(10_000)?;
        let rechts = i128::from(eunl.0).checked_mul(self.rueckstand_rest_bp)?;
        self.aus = if aktien <= self.verlustgrenze {
            Some(Befund::Verlust)
        } else if links <= rechts {
            Some(Befund::Rueckstand)
        } else {
            None
        };
        Some(self.aus.unwrap_or(Befund::Weiter))
    }
}

#[cfg(test)]
mod tests {
    use super::{Ausschaltplan, Befund};
    use depot_kern::Cent;

    // 3.000 € Aktienteil, aus bei 15 % Verlust oder 10 % Rückstand gegen EUNL.
    fn plan() -> Result<Ausschaltplan, String> {
        Ausschaltplan::neu(Cent(300_000), 1_500, 1_000).ok_or_else(|| "Plan".into())
    }

    #[test]
    fn gleichlauf_bleibt_an() -> Result<(), String> {
        let mut p = plan()?;
        for _ in 0..250 {
            assert_eq!(p.buche(Cent(300_000), Cent(300_000)), Some(Befund::Weiter));
        }
        Ok(())
    }

    #[test]
    fn rueckstand_greift_genau_und_bleibt_aus() -> Result<(), String> {
        let mut p = plan()?;
        // EUNL 3.300 €: Grenze 2.970 €. Kein Verlust gegen den Start, nur Rückstand.
        assert_eq!(p.buche(Cent(297_001), Cent(330_000)), Some(Befund::Weiter));
        assert_eq!(
            p.buche(Cent(297_000), Cent(330_000)),
            Some(Befund::Rueckstand)
        );
        assert_eq!(
            p.buche(Cent(600_000), Cent(330_000)),
            Some(Befund::Rueckstand)
        );
        Ok(())
    }

    #[test]
    fn verlustgrenze_hat_vorrang() -> Result<(), String> {
        let mut p = plan()?;
        // 15 % von 3.000 € → Grenze 2.550 €, auch wenn EUNL ebenso gefallen ist.
        assert_eq!(p.buche(Cent(255_001), Cent(255_001)), Some(Befund::Weiter));
        assert_eq!(p.buche(Cent(255_000), Cent(200_000)), Some(Befund::Verlust));
        assert_eq!(p.buche(Cent(400_000), Cent(300_000)), Some(Befund::Verlust));
        Ok(())
    }

    #[test]
    fn vorsprung_schaltet_nicht_aus() -> Result<(), String> {
        let mut p = plan()?;
        let (mut aktien, mut eunl) = (300_000_i64, 300_000_i64);
        for _ in 0..250 {
            eunl = eunl
                .checked_add(eunl.checked_div(1_000).ok_or("Null")?)
                .ok_or("Überlauf")?;
            aktien = aktien
                .checked_add(aktien.checked_div(500).ok_or("Null")?)
                .ok_or("Überlauf")?;
            assert_eq!(p.buche(Cent(aktien), Cent(eunl)), Some(Befund::Weiter));
        }
        Ok(())
    }

    #[test]
    fn ungueltige_eingaben() {
        assert!(Ausschaltplan::neu(Cent::NULL, 1_500, 1_000).is_none());
        assert!(Ausschaltplan::neu(Cent(1), 0, 1_000).is_none());
        assert!(Ausschaltplan::neu(Cent(1), 1_500, 10_001).is_none());
        let mut p = Ausschaltplan::neu(Cent(100), 1_000, 1_000);
        assert!(
            p.as_mut()
                .and_then(|p| p.buche(Cent::NULL, Cent(100)))
                .is_none()
        );
    }
}
