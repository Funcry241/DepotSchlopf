//! B5. Vier Einzelvergleiche, kein addierbarer Depotbeitrag.
use super::{Datum, Stichprobe, prozent};

#[cfg(test)]
mod tests;

#[derive(Debug, Default)]
pub struct Tafel {
    pub(super) wahl: Stichprobe,
    pub(super) zeit: Stichprobe,
    verkauf: Stichprobe,
    pub(super) ruhe: Stichprobe,
}

#[derive(Debug)]
pub struct Zeile {
    pub frage: &'static str,
    pub vergleich: &'static str,
    pub ergebnis: String,
    pub faelle: usize,
    pub einordnung: &'static str,
}

impl Tafel {
    /// Nur die bereits belegten R2-Paare aus B1, ohne Papierverkäufe.
    pub fn verkauf(&mut self, tag: Datum, bis: Datum, bp: i64) {
        self.verkauf.paar(tag, bis, i128::from(bp));
    }

    pub fn zeilen(&self) -> [Zeile; 4] {
        [
            ("Kaufwahl", "KI gegen EUNL", &self.wahl),
            ("Kaufzeitpunkt", "Sofort gegen fünf Tage später", &self.zeit),
            ("Verkauf", "EUNL statt Weiterhalten", &self.verkauf),
            ("Nichtstun", "Bargeld ohne Kaufziel gegen EUNL", &self.ruhe),
        ]
        .map(|(frage, vergleich, probe)| {
            let faelle = probe.0.values().map(Vec::len).sum();
            let mut zeile = Zeile {
                frage,
                vergleich,
                faelle,
                ergebnis: "–".into(),
                einordnung: "noch zu früh",
            };
            if let Some((mittel, tage)) = probe.tagesmittel() {
                let bp = mittel.div_euclid(100);
                zeile.ergebnis = if bp > 0 {
                    format!("+{}", prozent(bp))
                } else {
                    prozent(bp)
                };
                if faelle >= 60 {
                    zeile.einordnung = probe.einordnung(mittel, &tage).unwrap_or("noch zu früh");
                }
            }
            zeile
        })
    }
}

impl Stichprobe {
    pub(super) fn paar(&mut self, tag: Datum, bis: Datum, bp: i128) {
        self.0.entry(tag).or_default().push(bp);
        // Mehrere Börsen am selben Tag bilden ein gemeinsames Fenster.
        self.1
            .entry(tag)
            .and_modify(|ende| *ende = (*ende).max(bis))
            .or_insert(bis);
    }

    fn einordnung(&self, mittel: i128, tage: &[i128]) -> Option<&'static str> {
        // Nur für die Einordnung: nach frühestem Ende auswählen, ohne
        // Ergebnis oder Vorzeichen zu berücksichtigen. Keine geteilten Schlüsse.
        let mut fenster = self
            .0
            .keys()
            .zip(tage)
            .map(|(von, wert)| Some((*self.1.get(von)?, *von, *wert)))
            .collect::<Option<Vec<_>>>()?;
        fenster.sort_unstable_by_key(|&(bis, von, _)| (bis, von));
        let mut ende = None;
        let mut getrennt = Vec::new();
        for (bis, von, wert) in fenster {
            if bis <= von {
                return None;
            }
            if ende.is_none_or(|tag| tag < von) {
                getrennt.push(wert);
                ende = Some(bis);
            }
        }
        let n = i128::try_from(getrennt.len()).ok()?;
        if n < 20 {
            return None;
        }
        let m = getrennt
            .iter()
            .copied()
            .try_fold(0i128, i128::checked_add)?
            .checked_div_euclid(n)?;
        let radius = Self::radius(&getrennt, m)?;
        // Beide Mittel müssen dieselbe Richtung zeigen. Ein Basispunkt
        // Abstand schützt vor einem Befund allein durch Rundung.
        Some(if mittel >= 100 && m.checked_sub(radius)? > 100 {
            "Hinweis auf Vorteil"
        } else if mittel <= -100 && m.checked_add(radius)? < -100 {
            "Hinweis auf Nachteil"
        } else {
            "nicht eindeutig"
        })
    }
}
