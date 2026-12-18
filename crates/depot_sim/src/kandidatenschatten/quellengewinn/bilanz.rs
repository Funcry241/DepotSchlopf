//! Gebuchte Erträge und davon getrennte Verkaufsszenarien. Alle Beträge in Cent.
use depot_kern::{Cent, Datum};
use std::fmt::Write as _;

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct Summe {
    pub faelle: usize,
    pub einstand: Cent,
    pub netto: Cent,
}

impl Summe {
    pub(super) fn buche(&mut self, einstand: Cent, netto: Cent) -> Option<()> {
        self.faelle = self.faelle.checked_add(1)?;
        self.einstand = self.einstand.checked_add(einstand)?;
        self.netto = self.netto.checked_add(netto)?;
        Some(())
    }

    pub fn rendite_bp(self) -> Option<i64> {
        self.netto.in_bp_von(self.einstand)
    }

    fn text(self) -> String {
        format!("{} {} {}", self.faelle, self.einstand.0, self.netto.0)
    }

    fn lies(felder: &mut std::str::SplitWhitespace<'_>) -> Option<Self> {
        let s = Self {
            faelle: felder.next()?.parse().ok()?,
            einstand: Cent(felder.next()?.parse().ok()?),
            netto: Cent(felder.next()?.parse().ok()?),
        };
        (s == Self::default() || (s.faelle > 0 && s.einstand > Cent::NULL)).then_some(s)
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bilanz {
    pub gesamt: Summe,
    pub kurz: Summe,
    pub lang: Summe,
    pub ki: Cent,
    pub offen: usize,
    pub luecken: usize,
    pub luecken_aktiv: usize,
    pub bloecke: usize,
    /// Gedachter Verkauf nach 1, 5 und 20 Handelstagen, kein Bestandteil des Rangs.
    pub modell: [Summe; 3],
    /// Positive Werte ziehen eine Quelle vor, negative stellen sie zurück.
    pub gewicht_bp: i64,
}

impl Bilanz {
    pub(super) fn schreibe(&self, text: &mut String, quelle: &str) {
        let [eins, fuenf, zwanzig] = self.modell;
        let _ = write!(
            text,
            " | {quelle} {} {} {} {} {} {} {} {} {} {} {} {}",
            self.gewicht_bp,
            self.offen,
            self.luecken,
            self.luecken_aktiv,
            self.bloecke,
            self.ki.0,
            self.gesamt.text(),
            self.kurz.text(),
            self.lang.text(),
            eins.text(),
            fuenf.text(),
            zwanzig.text()
        );
    }

    pub(super) fn lies(text: &str) -> Option<(String, Self)> {
        let mut f = text.split_whitespace();
        let q = f.next()?;
        if !q
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return None;
        }
        let b = Self {
            gewicht_bp: f.next()?.parse().ok()?,
            offen: f.next()?.parse().ok()?,
            luecken: f.next()?.parse().ok()?,
            luecken_aktiv: f.next()?.parse().ok()?,
            bloecke: f.next()?.parse().ok()?,
            ki: Cent(f.next()?.parse().ok()?),
            gesamt: Summe::lies(&mut f)?,
            kurz: Summe::lies(&mut f)?,
            lang: Summe::lies(&mut f)?,
            modell: [
                Summe::lies(&mut f)?,
                Summe::lies(&mut f)?,
                Summe::lies(&mut f)?,
            ],
        };
        (f.next().is_none()
            && b.luecken_aktiv <= b.luecken
            && b.ki >= Cent::NULL
            && b.kurz.faelle <= b.lang.faelle
            && b.lang.faelle <= b.gesamt.faelle
            && b.bloecke <= b.lang.faelle
            && (b.gewicht_bp == 0
                || (b.bloecke >= 8
                    && b.luecken_aktiv == 0
                    && b.gewicht_bp.signum() == b.kurz.netto.0.signum()
                    && b.gewicht_bp.signum() == b.lang.netto.0.signum())))
        .then_some((q.to_owned(), b))
    }
}

/// Eine vollständig geschlossene, eindeutig zugeordnete Position.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fall {
    pub von: Datum,
    pub bis: Datum,
    pub einstand: Cent,
    pub netto: Cent,
    pub ki: Cent,
}

#[derive(Debug, Default)]
pub(super) struct Reihe {
    pub bilanz: Bilanz,
    pub faelle: Vec<Fall>,
    /// Ohne Abschlussdatum bleibt die Lücke aktiv.
    pub luecken_ende: Vec<Option<Datum>>,
}

// Die Mittelwerte zählen eingesetzte Euro. Die Verlässlichkeit zählt zeitlich
// getrennte Gelegenheiten. Parallelpositionen sind keine unabhängigen Bestätigungen.
#[derive(Debug)]
struct Block {
    bis: Datum,
    netto: Cent,
}

fn robust(bloecke: &[Block], richtung: i64) -> Option<bool> {
    let einfluss = |b: &Block| i128::from(b.netto.0).checked_mul(i128::from(richtung));
    let mut bester = 0;
    let mut summe = 0_i128;
    for block in bloecke {
        let ertrag = einfluss(block)?;
        bester = bester.max(ertrag);
        summe = summe.checked_add(ertrag)?;
    }
    Some(summe > bester)
}

fn gedaempft(s: Summe, n: usize) -> Option<i64> {
    // Acht neutrale Zeiträume als Gegengewicht zu kleinen Stichproben.
    let n = i128::try_from(n).ok()?;
    let zaehler = i128::from(s.rendite_bp()?).checked_mul(n)?;
    i64::try_from(zaehler.checked_div(n.checked_add(8)?)?).ok()
}

impl Reihe {
    pub(super) fn abschliessen(mut self, kurz: Datum, lang: Datum) -> Option<Bilanz> {
        self.faelle.sort_by_key(|f| f.von);
        let mut b = self.bilanz;
        b.luecken = self.luecken_ende.len();
        b.luecken_aktiv = self
            .luecken_ende
            .iter()
            .filter(|ende| ende.is_none_or(|tag| tag >= lang))
            .count();
        let mut bloecke: Vec<Block> = Vec::new();
        for f in self.faelle {
            b.gesamt.buche(f.einstand, f.netto)?;
            b.ki = b.ki.checked_add(f.ki)?;
            if f.bis < lang {
                continue;
            }
            b.lang.buche(f.einstand, f.netto)?;
            if f.bis >= kurz {
                b.kurz.buche(f.einstand, f.netto)?;
            }
            if let Some(letzter) = bloecke.last_mut().filter(|x| x.bis >= f.von) {
                letzter.bis = letzter.bis.max(f.bis);
                letzter.netto = letzter.netto.checked_add(f.netto)?;
            } else {
                bloecke.push(Block {
                    bis: f.bis,
                    netto: f.netto,
                });
            }
        }
        b.bloecke = bloecke.len();
        let aktuell = bloecke.iter().filter(|x| x.bis >= kurz).count();
        let richtung = b.lang.netto.0.signum();
        if b.luecken_aktiv > 0
            || b.bloecke < 8
            || aktuell < 2
            || richtung == 0
            || b.kurz.netto.0.signum() != richtung
        {
            return Some(b);
        }
        // Die letzten drei Blöcke lagern zeitlich hinter mindestens fünf Lernblöcken.
        // In beiden Abschnitten muss der Saldo auch ohne den größten Treffer tragen.
        let (lernen, probe) = bloecke.split_at_checked(b.bloecke.checked_sub(3)?)?;
        if robust(lernen, richtung)? && robust(probe, richtung)? {
            b.gewicht_bp = gedaempft(b.kurz, aktuell)?
                .checked_add(gedaempft(b.lang, b.bloecke)?)?
                .checked_div(2)?;
        }
        Some(b)
    }
}
