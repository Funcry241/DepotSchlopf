//! S2: Nur explizite Wahrscheinlichkeiten. Renditeerwartungen sind keine Chancen.
use depot_kern::BeraterId;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zweck {
    Kauf,
    Halten,
    Verkauf,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frist {
    Fuenf,
    Sechzig,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stimme {
    Berater(BeraterId),
    Lokal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gruppe {
    pub ki: Stimme,
    pub zweck: Zweck,
    pub frist: Frist,
}

#[derive(Debug, Clone, Copy)]
pub struct Aufloesung {
    pub gruppe: Gruppe,
    pub nummer: u64,
    pub chance_bp: u16,
    /// Realisierter Nettoüberschuss gegenüber EUNL nach der angegebenen Frist.
    pub vorsprung_bp: i64,
}

#[derive(Default, Debug, Clone, Copy)]
struct Block {
    oben: u16,
    n: u128,
    treffer: u128,
}

impl Block {
    fn vereine(self, b: Self) -> Option<Self> {
        Some(Self {
            oben: b.oben,
            n: self.n.checked_add(b.n)?,
            treffer: self.treffer.checked_add(b.treffer)?,
        })
    }
}

#[derive(Debug)]
pub struct Kurve {
    gruppe: Gruppe,
    bloecke: Vec<Block>,
    gesamt: Block,
    brier: u128,
}

impl Kurve {
    /// Identische Wiederholungen zählen einmal. Widersprüche verwerfen die Gruppe.
    pub fn aus(gruppe: Gruppe, faelle: &[Aufloesung]) -> Option<Self> {
        let mut gesehen = BTreeMap::new();
        let mut stufen = BTreeMap::<u16, Block>::new();
        let mut brier = 0_u128;
        let mut gesamt = Block::default();
        for f in faelle.iter().filter(|f| f.gruppe == gruppe) {
            if f.chance_bp > 10_000 {
                return None;
            }
            let paar = (f.chance_bp, f.vorsprung_bp);
            if let Some(alt) = gesehen.insert(f.nummer, paar) {
                if alt != paar {
                    return None;
                }
                continue;
            }
            let treffer = u128::from(f.vorsprung_bp > 0);
            let fehler = u128::from(f.chance_bp).abs_diff(treffer.checked_mul(10_000)?);
            brier = brier.checked_add(fehler.checked_mul(fehler)?)?;
            let einzeln = Block {
                oben: f.chance_bp,
                n: 1,
                treffer,
            };
            gesamt = gesamt.vereine(einzeln)?;
            let stufe = stufen.entry(f.chance_bp).or_default();
            *stufe = stufe.vereine(einzeln)?;
        }
        let mut bloecke = Vec::<Block>::new();
        for mut rechts in stufen.into_values() {
            while let Some(links) = bloecke.last() {
                if links.treffer.checked_mul(rechts.n)? <= rechts.treffer.checked_mul(links.n)? {
                    break;
                }
                rechts = bloecke.pop()?.vereine(rechts)?;
            }
            bloecke.push(rechts);
        }
        Some(Self {
            gruppe,
            bloecke,
            gesamt,
            brier,
        })
    }

    pub fn brier_millionstel(&self) -> Option<u128> {
        self.brier.checked_div(self.gesamt.n)?.checked_div(100)
    }

    fn block(&self, chance_bp: u16) -> Option<&Block> {
        if chance_bp > 10_000 {
            return None;
        }
        self.bloecke
            .iter()
            .find(|b| b.oben >= chance_bp)
            .or_else(|| self.bloecke.last())
    }

    pub fn kalibriert_bp(&self, chance_bp: u16) -> Option<u128> {
        let b = self.block(chance_bp)?;
        b.treffer.checked_mul(10_000)?.checked_div(b.n)
    }

    /// Nur Schattenfaktor. Das separate Bewährungstor entscheidet über eine Übernahme.
    pub fn schattenfaktor_bp(&self, chance_bp: u16) -> u16 {
        if self.gruppe.zweck != Zweck::Kauf || self.gesamt.n < 30 {
            return 10_000;
        }
        let faktor = || {
            let b = self.block(chance_bp)?;
            let zaehler = b.treffer.checked_mul(self.gesamt.n)?.checked_mul(10_000)?;
            let anteil = zaehler.checked_div(b.n.checked_mul(self.gesamt.treffer)?)?;
            u16::try_from(anteil.clamp(5000, 10_000)).ok()
        };
        faktor().unwrap_or(10_000)
    }
}

/// Tagesangaben beziehen sich auf die Börse des Wertes, der Ergebnisbeleg
/// muss bereits vor der nächsten Frage vorliegen.
#[derive(Debug, Clone, Copy)]
pub struct These {
    pub gruppe: Gruppe,
    pub nummer: u64,
    pub boerse: depot_kern::Boerse,
    pub gestellt: depot_kern::Datum,
    pub aufgeloest: depot_kern::Datum,
    pub bekannt: depot_kern::Datum,
    pub zuversicht_bp: u16,
    pub netto_gegen_eunl_bp: i64,
}

pub fn lerne(gruppe: Gruppe, heute: depot_kern::Datum, thesen: &[These]) -> Option<Kurve> {
    let mut faelle = Vec::new();
    let mut daten = BTreeMap::new();
    for t in thesen
        .iter()
        .filter(|t| t.gruppe == gruppe && t.bekannt < heute)
    {
        if t.aufgeloest > t.bekannt || !t.boerse.handelstag(t.aufgeloest) {
            return None;
        }
        let mut start = t.aufgeloest;
        for _ in 0..match gruppe.frist {
            Frist::Fuenf => 5,
            Frist::Sechzig => 60,
        } {
            start = t.boerse.bezugstag(start)?;
        }
        let zeit = (t.gestellt, t.aufgeloest, t.boerse);
        if start != t.gestellt || daten.insert(t.nummer, zeit).is_some_and(|alt| alt != zeit) {
            return None;
        }
        faelle.push(Aufloesung {
            gruppe,
            nummer: t.nummer,
            chance_bp: t.zuversicht_bp,
            vorsprung_bp: t.netto_gegen_eunl_bp,
        });
    }
    if faelle.is_empty() {
        return None;
    }
    Kurve::aus(gruppe, &faelle)
}

impl Kurve {
    pub fn faelle(&self) -> u128 {
        self.gesamt.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GRUPPE: Gruppe = Gruppe {
        ki: Stimme::Lokal,
        zweck: Zweck::Kauf,
        frist: Frist::Fuenf,
    };

    #[test]
    fn isotonisch_mit_gleichstaenden_und_brier() -> Result<(), String> {
        let mut daten = Vec::new();
        for nummer in 0..30 {
            let (chance_bp, vorsprung_bp) = match nummer {
                0..10 => (0, 0),
                10..20 => (5000, 1),
                _ => (10000, -1),
            };
            daten.push(Aufloesung {
                gruppe: GRUPPE,
                nummer,
                chance_bp,
                vorsprung_bp,
            });
        }
        let k = Kurve::aus(GRUPPE, &daten).ok_or("Kurve")?;
        assert_eq!(k.kalibriert_bp(5000), Some(5000));
        assert_eq!(k.kalibriert_bp(10000), Some(5000));
        assert_eq!(k.brier_millionstel(), Some(416_666));
        assert_eq!(k.schattenfaktor_bp(0), 5000);
        assert_eq!(k.schattenfaktor_bp(10000), 10000);
        let mut letzter = daten.pop().ok_or("Fall")?;
        daten.push(*daten.first().ok_or("Erster")?);
        letzter.gruppe.frist = Frist::Sechzig;
        daten.push(letzter);
        assert_eq!(
            Kurve::aus(GRUPPE, &daten)
                .ok_or("Gruppe")?
                .schattenfaktor_bp(0),
            10000
        );
        letzter.gruppe = GRUPPE;
        letzter.nummer = 0;
        daten.push(letzter);
        assert!(Kurve::aus(GRUPPE, &daten).is_none());
        Ok(())
    }
}
