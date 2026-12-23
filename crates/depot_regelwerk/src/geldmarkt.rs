//! Geldmarkt-Option für Echt-Bargeld (Forum #1787 V1). Otter-Karte 23.12.2026:
//! vorbereiten, ausgeschaltet. Reine Rechnung ohne Journal, Broker oder Versand.
//!
//! Einschalten braucht: Otters Grenzfreigabe, eine Gateway-Kontraktprobe der ISIN
//! (ISIN, IBIS, EUR, conId) und die Aufnahme in die Kaufgrenzen (`echtkauf_passt`).
//! Der mögliche Nutzen hängt vom freien Guthaben, der Verzinsung und den Kosten ab.
//! Hält das Echtprofil 97 % EUNL, bleibt kaum Bargeld zum Parken.
use crate::langfrist::stueckzahl;
use depot_kern::{
    Cent,
    messlatte::ibkr::{PLAN_ECHT as P, VERKAUF_MAX},
};

/// Bleibt `false`, bis Otter die Freigabe erteilt.
pub const AKTIV: bool = false;

/// Kandidat Xtrackers II EUR Overnight Rate Swap UCITS ETF 1C. Vor dem Einschalten belegen.
pub const ISIN: &str = "LU0290358497";

#[derive(Debug, PartialEq, Eq)]
pub enum Parken {
    Nichts(&'static str),
    Kauf { stueck: u64, limit: Cent },
    Verkauf { stueck: u64, limit: Cent },
}

#[derive(Debug)]
pub struct Lage {
    /// Frei verfügbares, abgerechnetes Bargeld.
    pub frei: Cent,
    /// Bargeld, das ein anstehender EUNL-Kauf braucht, einschließlich Gebühr.
    pub bedarf: Cent,
    pub brief: Cent,
    pub geld: Cent,
    /// Gehaltene Stücke des Geldmarkt-ETF.
    pub bestand: u64,
}

fn reserve() -> Option<Cent> {
    P.gebuehrenpuffer
        .checked_add(P.ordergebuehr_max)?
        .checked_add(VERKAUF_MAX)
}

/// Erst den Bedarf decken, dann nur den Überschuss über der Reserve parken.
pub fn entscheide(l: &Lage) -> Option<Parken> {
    if !AKTIV {
        return Some(Parken::Nichts("Geldmarkt ausgeschaltet."));
    }
    modell(l)
}

fn modell(l: &Lage) -> Option<Parken> {
    if l.frei < Cent::NULL || l.bedarf < Cent::NULL || l.geld <= Cent::NULL || l.brief < l.geld {
        return None;
    }
    if l.bedarf > l.frei {
        if l.bestand == 0 {
            return Some(Parken::Nichts("Kein Geldmarktbestand zum Auflösen."));
        }
        let fehlt = l.bedarf.checked_sub(l.frei)?.checked_add(VERKAUF_MAX)?;
        let stueck = u64::try_from(
            fehlt
                .0
                .checked_add(l.geld.0)?
                .checked_sub(1)?
                .checked_div(l.geld.0)?,
        )
        .ok()?
        .min(l.bestand);
        let stueck = stueckzahl(l.geld.mal_stueck(stueck)?, l.geld, VERKAUF_MAX)?;
        if stueck == 0 {
            return Some(Parken::Nichts("Verkaufsgebühr über der Grenze."));
        }
        return Some(Parken::Verkauf {
            stueck,
            limit: l.geld,
        });
    }
    let ueberschuss = l.frei.checked_sub(l.bedarf)?.checked_sub(reserve()?)?;
    if ueberschuss < P.mindestorder {
        return Some(Parken::Nichts("Überschuss unter der Mindestorder."));
    }
    let stueck = stueckzahl(ueberschuss, l.brief, P.ordergebuehr_max)?;
    let volumen = l.brief.mal_stueck(stueck)?;
    if volumen < P.mindestorder
        || volumen.anteil_bp_ab(i64::from(P.gebuehrenquote_max_bp))? < P.ordergebuehr_max
    {
        return Some(Parken::Nichts(
            "Mindestvolumen oder Gebührenquote nicht erfüllt.",
        ));
    }
    Some(Parken::Kauf {
        stueck,
        limit: l.brief,
    })
}

#[cfg(test)]
mod tests {
    use super::{Lage, Parken, modell};
    use depot_kern::Cent;
    use depot_kern::messlatte::ibkr::PLAN_ECHT;

    fn lage(frei: i64, bedarf: i64, bestand: u64) -> Lage {
        Lage {
            frei: Cent(frei),
            bedarf: Cent(bedarf),
            brief: Cent(14_000),
            geld: Cent(13_990),
            bestand,
        }
    }

    #[test]
    fn ausgeschaltet_auch_bei_kauf_und_verkaufsbedarf() {
        for l in [lage(1_000_000, 0, 0), lage(0, 100_000, 8)] {
            assert_eq!(
                super::entscheide(&l),
                Some(Parken::Nichts("Geldmarkt ausgeschaltet."))
            );
        }
    }

    #[test]
    fn parkt_nur_den_ueberschuss_ueber_der_reserve() -> Result<(), String> {
        // Bei 140 € je Stück begrenzt die Kaufgebühr die Stückzahl auf 27.
        assert_eq!(
            modell(&lage(1_000_000, 0, 0)),
            Some(Parken::Kauf {
                stueck: 27,
                limit: Cent(14_000)
            })
        );
        let rest = Cent(1_000_000)
            .checked_sub(Cent(14_000).mal_stueck(27).ok_or("Rechnung")?)
            .ok_or("Rechnung")?;
        let reserve = super::reserve().ok_or("Reserve")?;
        assert_eq!(reserve, Cent(30_818));
        assert!(rest >= reserve);
        assert!(matches!(
            modell(&lage(1_000_000, 900_000, 0)),
            Some(Parken::Kauf { stueck: 4, .. })
        ));
        Ok(())
    }

    #[test]
    fn kleiner_ueberschuss_bleibt_bargeld() {
        assert!(matches!(
            modell(&lage(50_000, 0, 0)),
            Some(Parken::Nichts(_))
        ));
    }

    #[test]
    fn bedarf_loest_genug_stuecke_auf() {
        // 100.000 € fehlen plus 6 € → 715 Stück nötig, nur 69 gehalten → alle 69.
        assert_eq!(
            modell(&lage(10_000, 10_010_000, 69)),
            Some(Parken::Verkauf {
                stueck: 69,
                limit: Cent(13_990)
            })
        );
        // 1.000 € fehlen plus 6 € → 1.006 € / 139,90 € → 8 Stück (aufgerundet).
        assert_eq!(
            modell(&lage(10_000, 110_000, 69)),
            Some(Parken::Verkauf {
                stueck: 8,
                limit: Cent(13_990)
            })
        );
        assert!(matches!(
            modell(&lage(10_000, 110_000, 0)),
            Some(Parken::Nichts(_))
        ));
    }

    #[test]
    fn gebuehren_bleiben_innerhalb_der_reserve() -> Result<(), String> {
        let gebuehren = depot_kern::Grenzen::standard().gebuehren();
        for l in [lage(1_000_000, 0, 0), lage(0, 10_000_000, 900)] {
            let (n, preis, grenze) = match modell(&l) {
                Some(Parken::Kauf { stueck, limit }) => (stueck, limit, PLAN_ECHT.ordergebuehr_max),
                Some(Parken::Verkauf { stueck, limit }) => (stueck, limit, super::VERKAUF_MAX),
                _ => return Err("Order erwartet".into()),
            };
            let kosten = |zahl| gebuehren.fuer(preis.mal_stueck(zahl)?);
            assert!(kosten(n).is_some_and(|g| g <= grenze));
            assert!(kosten(n.checked_add(1).ok_or("Stückzahl")?).is_some_and(|g| g > grenze));
        }
        Ok(())
    }

    #[test]
    fn verkauf_deckt_sechs_euro_und_vermeidet_null_stueck() {
        assert!(matches!(
            modell(&lage(0, 13_500, 2)),
            Some(Parken::Verkauf { stueck: 2, .. })
        ));
        let mut l = lage(0, 1, 1);
        l.geld = Cent(1_150_001);
        l.brief = l.geld;
        assert!(matches!(modell(&l), Some(Parken::Nichts(_))));
    }

    #[test]
    fn ungueltige_lage() {
        assert!(modell(&lage(-1, 0, 0)).is_none());
        let mut l = lage(1_000, 0, 0);
        l.brief = Cent(1);
        assert!(modell(&l).is_none());
    }
}
