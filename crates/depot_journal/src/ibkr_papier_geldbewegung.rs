//! Extern veranlasste Ein- und Auszahlungen im IBKR-Papierkonto.

use depot_kern::{Cent, Datum};

/// Eine belegte EUR-Geldbewegung. Ein positiver Betrag ist eine Einzahlung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IbkrPapierGeldbewegung {
    tag: Datum,
    betrag: Cent,
    referenz: String,
}

impl IbkrPapierGeldbewegung {
    pub fn neu(tag: Datum, betrag: Cent, referenz: &str) -> Result<Self, &'static str> {
        if betrag == Cent::NULL {
            return Err("Der Betrag muss ungleich null sein.");
        }
        let referenz: String = referenz
            .chars()
            .filter(|zeichen| !zeichen.is_whitespace())
            .take(129)
            .map(|zeichen| zeichen.to_ascii_uppercase())
            .collect();
        if referenz.is_empty()
            || referenz.len() > 128
            || !referenz.bytes().all(|b| b.is_ascii_graphic() && b != b';')
        {
            return Err("Die IBKR-Belegreferenz fehlt oder enthält ungültige Zeichen.");
        }
        Ok(Self {
            tag,
            betrag,
            referenz,
        })
    }

    pub fn tag(&self) -> Datum {
        self.tag
    }

    pub fn betrag(&self) -> Cent {
        self.betrag
    }

    pub fn referenz(&self) -> &str {
        &self.referenz
    }

    pub(crate) fn text(&self, konto: &str) -> String {
        format!("{konto};{};{};{}", self.tag, self.betrag.0, self.referenz)
    }

    pub(crate) fn lies(inhalt: &str) -> Option<(&str, Self)> {
        let mut felder = inhalt.splitn(4, ';');
        let konto = felder.next()?;
        let tag = Datum::lies(felder.next()?)?;
        let betrag = Cent(felder.next()?.parse().ok()?);
        let bewegung = Self::neu(tag, betrag, felder.next()?).ok()?;
        Some((konto, bewegung))
    }
}
