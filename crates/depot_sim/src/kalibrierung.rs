//! S2 im Schatten. Eine Renditeerwartung ist keine Zuversicht.
//! Nur vorab bezifferte Wahrscheinlichkeiten und aufgelöste Nettothesen zählen.
use depot_kern::{BeraterId, Datum};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stimme {
    Bezahlt(BeraterId),
    Lokal,
}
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
pub struct Gruppe {
    pub stimme: Stimme,
    pub zweck: Zweck,
    pub frist: Frist,
}

#[derive(Debug, Clone, Copy)]
pub struct These {
    pub gruppe: Gruppe,
    pub nummer: u64,
    pub gestellt: Datum,
    pub boerse: depot_kern::Boerse,
    /// Erster Tag mit vollständigem Ergebnisbeleg.
    pub bekannt: Datum,
    pub aufgeloest: Datum,
    pub zuversicht_bp: u16,
    /// Vorteil der vorgeschlagenen Handlung gegenüber EUNL nach Kosten.
    pub netto_gegen_eunl_bp: i64,
}

#[derive(Debug, Clone, Copy, Default)]
struct Block {
    ab: u16,
    n: u64,
    treffer: u64,
}

impl Block {
    fn groesser(self, rechts: Self) -> bool {
        u128::from(self.treffer).saturating_mul(u128::from(rechts.n))
            > u128::from(rechts.treffer).saturating_mul(u128::from(self.n))
    }

    fn vereinige(self, rechts: Self) -> Option<Self> {
        Some(Self {
            ab: self.ab,
            n: self.n.checked_add(rechts.n)?,
            treffer: self.treffer.checked_add(rechts.treffer)?,
        })
    }
}

/// Benachbarte Blöcke mit fallender Trefferquote zusammenlegen.
/// Verglichen wird vor jeder Rundung und mit den wirklichen Fallzahlen.
fn isotonisch(stufen: BTreeMap<u16, Block>) -> Option<Vec<Block>> {
    let mut kurve = Vec::<Block>::new();
    for mut block in stufen.into_values() {
        while kurve.last().is_some_and(|links| links.groesser(block)) {
            block = kurve.pop()?.vereinige(block)?;
        }
        kurve.push(block);
    }
    Some(kurve)
}

#[derive(Debug)]
pub struct Kurve {
    gruppe: Gruppe,
    gesamt: Block,
    bloecke: Vec<Block>,
    brier: u64,
}

impl Kurve {
    pub fn faelle(&self) -> u64 {
        self.gesamt.n
    }

    /// Mittlerer quadratischer Fehler der ursprünglichen Prognosen, in Millionsteln.
    pub fn brier_millionstel(&self) -> u64 {
        self.brier
    }

    fn block(&self, bp: u16) -> Option<Block> {
        if bp > 10_000 {
            return None;
        }
        self.bloecke
            .iter()
            .rev()
            .find(|b| b.ab <= bp)
            .or_else(|| self.bloecke.first())
            .copied()
    }

    pub fn chance_bp(&self, bp: u16) -> Option<u64> {
        let b = self.block(bp)?;
        b.treffer.checked_mul(10_000)?.checked_div(b.n)
    }

    /// Reiner Vergleichswert, hat keine Verbindung zur Ordergröße.
    /// Ohne Treffer ist das Verhältnis zur eigenen Grundquote undefiniert und bleibt neutral.
    pub fn schattenfaktor_bp(&self, bp: u16) -> Option<u64> {
        let b = self.block(bp)?;
        if self.gruppe.zweck != Zweck::Kauf || self.gesamt.n < 30 || self.gesamt.treffer == 0 {
            return Some(10_000);
        }
        let zaehler = u128::from(b.treffer)
            .checked_mul(u128::from(self.gesamt.n))?
            .checked_mul(10_000)?;
        let nenner = u128::from(b.n).checked_mul(u128::from(self.gesamt.treffer))?;
        u64::try_from(zaehler.checked_div(nenner)?.clamp(5_000, 10_000)).ok()
    }
}

/// Stichtag exklusiv, damit eine heutige Auflösung die heutige Prognose nicht beeinflusst.
/// Der Aufrufer liefert die zum Horizont passenden, vollständig abgerechneten Ergebnisse.
pub fn lerne(gruppe: Gruppe, heute: Datum, thesen: &[These]) -> Option<Kurve> {
    let mut nummern = BTreeSet::new();
    let mut gesamt = Block::default();
    let mut fehler = 0_u128;
    let mut stufen = BTreeMap::new();
    for t in thesen
        .iter()
        .filter(|t| t.gruppe == gruppe && t.aufgeloest < heute && t.bekannt < heute)
    {
        let ab = t.zuversicht_bp;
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
        if start != t.gestellt {
            return None;
        }
        if t.gestellt >= t.aufgeloest || ab > 10_000 || !nummern.insert(t.nummer) {
            return None;
        }
        let treffer = u64::from(t.netto_gegen_eunl_bp > 0);
        let abstand = u64::from(ab).abs_diff(treffer.checked_mul(10_000)?);
        fehler = fehler.checked_add(u128::from(abstand).checked_pow(2)?)?;
        let fall = Block { ab, n: 1, treffer };
        gesamt = gesamt.vereinige(fall)?;
        let stufe = stufen.entry(ab).or_insert(Block {
            ab,
            ..Block::default()
        });
        *stufe = stufe.vereinige(fall)?;
    }
    let brier = u64::try_from(fehler.checked_div(u128::from(gesamt.n))?.checked_div(100)?).ok()?;
    Some(Kurve {
        gruppe,
        gesamt,
        bloecke: isotonisch(stufen)?,
        brier,
    })
}
