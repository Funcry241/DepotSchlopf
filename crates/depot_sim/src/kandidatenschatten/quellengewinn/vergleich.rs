//! Ein Durchlauf über die ungeteilten, vollständig gebuchten Positionen.
//! Neben der festen Belegregel steht die damals abgegebene Antwort. Die
//! beiden Vergleiche dürfen weder addiert noch zur Rangbildung benutzt werden.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::Stand;
use depot_kern::{Cent, Datum};

use super::{Bericht, bilanz::Fall, votum::Wahl};

pub(super) const BELEG: &str = "Quellenvergleich";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Paar {
    pub faelle: usize,
    pub bar: usize,
    pub mit: Cent,
    pub ohne: Cent,
}

impl Paar {
    fn buche(&mut self, f: Fall, w: Wahl) -> Option<()> {
        self.faelle = self.faelle.checked_add(1)?;
        self.mit = self.mit.checked_add(f.netto)?;
        // Die Beratung wurde auch für Bargeld bezahlt. Die vermiedenen
        // Handelskosten sind in der Differenz der Ausführungen schon enthalten.
        let ohne = match w {
            Wahl::Bar => {
                self.bar = self.bar.checked_add(1)?;
                Cent::NULL.checked_sub(f.ki)?
            }
            Wahl::Gleich => f.netto,
        };
        self.ohne = self.ohne.checked_add(ohne)?;
        Some(())
    }

    pub fn beitrag(self) -> Option<Cent> {
        (self.faelle > 0)
            .then(|| self.mit.checked_sub(self.ohne))
            .flatten()
    }

    fn schreibe(self, s: &mut String) {
        let _ = write!(
            s,
            " {} {} {} {}",
            self.faelle, self.bar, self.mit.0, self.ohne.0
        );
    }

    fn lies(f: &mut std::str::SplitWhitespace<'_>) -> Option<Self> {
        let p = Self {
            faelle: f.next()?.parse().ok()?,
            bar: f.next()?.parse().ok()?,
            mit: Cent(f.next()?.parse().ok()?),
            ohne: Cent(f.next()?.parse().ok()?),
        };
        (p == Self::default()
            || (p.bar <= p.faelle
                && p.beitrag().is_some()
                && (p.bar > 0 || p.ohne == p.mit)
                && (p.bar < p.faelle || p.ohne <= Cent::NULL)))
            .then_some(p)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Vergleich {
    /// Alle Käufe mit genau dieser Quelle unter den zitierten Belegen.
    pub regel: Paar,
    /// Davon nur explizite, vor dem Handel gebundene Antworten.
    pub vorab: Paar,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Gegenprobe {
    /// Jeweils 20, 120 Handelstage, seit Beginn. Pro Position nur ein Eintrag.
    pub referenz: [Paar; 3],
    pub quellen: BTreeMap<String, [Vergleich; 3]>,
}

impl Gegenprobe {
    pub(super) fn buche(
        &mut self,
        fall: Fall,
        quellen: &BTreeSet<String>,
        voten: &BTreeMap<String, Wahl>,
        kurz: Datum,
        lang: Datum,
    ) -> Option<()> {
        let auswahl = [fall.bis >= kurz, fall.bis >= lang, true];
        let regel = if quellen.len() == 1 {
            Wahl::Bar
        } else {
            Wahl::Gleich
        };
        for (summe, aktiv) in self.referenz.iter_mut().zip(auswahl) {
            if aktiv {
                summe.buche(fall, Wahl::Gleich)?;
            }
        }
        for q in quellen {
            let zeile = self.quellen.entry(q.clone()).or_default();
            for (vergleich, aktiv) in zeile.iter_mut().zip(auswahl) {
                if aktiv {
                    vergleich.regel.buche(fall, regel)?;
                    if let Some(&wahl) = voten.get(q) {
                        vergleich.vorab.buche(fall, wahl)?;
                    }
                }
            }
        }
        Some(())
    }

    pub(super) fn text(&self) -> String {
        let mut s = "v1".to_owned();
        for p in self.referenz {
            p.schreibe(&mut s);
        }
        for (q, reihe) in &self.quellen {
            let _ = write!(s, " | {q}");
            for v in reihe {
                v.regel.schreibe(&mut s);
                v.vorab.schreibe(&mut s);
            }
        }
        s
    }

    fn lies(text: &str, bericht: &Bericht) -> Option<Self> {
        let mut zeilen = text.split(" | ");
        let mut kopf = zeilen.next()?.strip_prefix("v1 ")?.split_whitespace();
        let mut aus = Self::default();
        for p in &mut aus.referenz {
            *p = Paar::lies(&mut kopf)?;
            if p.bar != 0 {
                return None;
            }
        }
        if kopf.next().is_some() {
            return None;
        }
        for zeile in zeilen {
            let mut f = zeile.split_whitespace();
            let q = f.next()?;
            let b = bericht.quellen.get(q)?;
            let mut reihe = [Vergleich::default(); 3];
            for ((v, summe), basis) in reihe
                .iter_mut()
                .zip([b.kurz, b.lang, b.gesamt])
                .zip(aus.referenz)
            {
                v.regel = Paar::lies(&mut f)?;
                v.vorab = Paar::lies(&mut f)?;
                if v.regel.faelle != summe.faelle
                    || v.regel.faelle > basis.faelle
                    || v.vorab.faelle > v.regel.faelle
                    || (v.vorab.faelle == v.regel.faelle && v.vorab.mit != v.regel.mit)
                {
                    return None;
                }
            }
            if f.next().is_some() || aus.quellen.insert(q.to_owned(), reihe).is_some() {
                return None;
            }
        }
        // Die Summe der aufgeteilten Nettobeträge muss auf den Cent mit der
        // nur einmal gezählten Kontrollgruppe aus ganzen Positionen stimmen.
        let mut summen = [Cent::NULL; 3];
        for (q, b) in &bericht.quellen {
            if (b.gesamt.faelle > 0) != aus.quellen.contains_key(q) {
                return None;
            }
            for (s, bilanz) in summen.iter_mut().zip([b.kurz, b.lang, b.gesamt]) {
                *s = s.checked_add(bilanz.netto)?;
            }
        }
        (summen == aus.referenz.map(|p| p.mit)).then_some(aus)
    }
}

/// Nur der damalige eindeutige Stand zwischen Quellenbilanz und Frageliste.
/// Alte Journale und unvollständige Tage bekommen keinen erfundenen Nullvergleich.
pub fn am(stand: &Stand, tag: Datum, bericht: &Bericht) -> Option<Gegenprobe> {
    let mut eintraege = stand.begruendungen().iter().filter(|(t, wer, _)| {
        *t == tag && (wer == super::BELEG || wer == BELEG || wer == crate::belegrang::FRAGELISTE)
    });
    let (_, art, _) = eintraege.next()?;
    let (_, wer, text) = eintraege.next()?;
    if art != super::BELEG || wer != BELEG || eintraege.any(|(_, w, _)| w == BELEG) {
        return None;
    }
    Gegenprobe::lies(text, bericht)
}
