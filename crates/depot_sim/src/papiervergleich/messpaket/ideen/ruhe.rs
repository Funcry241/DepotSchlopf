//! B4. Nur belegte gemeinsame Beratungstage. Erst nach Tagesende steht fest,
//! ob ein Kauf ausblieb. Der erste Modellkauf liegt daher am nächsten Xetra-Schluss.
use super::{BTreeMap, Belege, Datum, Depot, Isin, Stand, Stichprobe, belege, einstieg, zieltag};
use depot_kern::{Cent, Rundung, Universum};
use std::collections::BTreeSet;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Ruhe {
    offen: BTreeSet<Datum>,
    tage: BTreeMap<Datum, (Cent, bool)>,
}

fn frei(depot: &Depot, markt: &Belege, tag: Datum) -> Option<Cent> {
    let wert = depot
        .positionen
        .iter()
        .try_fold(depot.bar, |summe, (id, p)| {
            summe.checked_add(
                markt
                    .bewertung(id, tag)
                    .ok()?
                    .mal_stueck(p.stueck, Rundung::Ab)?,
            )
        })?;
    let geld = depot.frei(tag)?;
    if wert <= Cent::NULL || geld < Cent::NULL {
        return None;
    }
    Some(if geld >= wert.anteil_bp_auf(3000)? {
        geld
    } else {
        Cent::NULL
    })
}

impl Ruhe {
    pub(super) fn gekauft(&mut self, tag: Datum) {
        self.offen.remove(&tag);
    }
    pub(super) fn vertage(&mut self, tag: Datum) {
        self.offen.insert(tag);
    }

    pub(super) fn merke(&mut self, tag: Datum, depot: &Depot, markt: &Belege, versucht: bool) {
        if self.offen.contains(&tag) {
            return;
        }
        match frei(depot, markt, tag) {
            Some(Cent::NULL) => (),
            Some(geld) => {
                self.tage.insert(tag, (geld, versucht));
            }
            None => self.vertage(tag),
        }
    }

    // Jeder Beratungstag zählt einmal, unabhängig von Alternative und Frist.
    fn ki_summe(&self, kosten: &Belege) -> Option<Cent> {
        self.tage.keys().try_fold(Cent::NULL, |summe, &tag| {
            let betrag = kosten.kosten(tag).ok()?;
            if betrag < Cent::NULL {
                return None;
            }
            summe.checked_add(betrag)
        })
    }

    pub(super) fn zeilen(
        &self,
        stand: &Stand,
        (start, bis): (Datum, Datum),
        b: &Belege,
        u: &Universum,
        etf: &Isin,
        tafel: &mut super::Tafel,
    ) -> Vec<String> {
        let mut z = vec![format!(
            "Ruhewert · {} Beratungstage ohne Kauf mit mindestens 30 % verfügbarem Bargeld · Davon unabhängig offen wegen späterer Ausführung oder fehlender Belege · {}.",
            self.tage.len(),
            self.offen.len()
        )];
        if self.tage.is_empty() {
            return z;
        }
        z.push("Positive Werte sprechen für Bargeld. Vergleich mit dem freien Betrag ab dem nächsten Xetra-Schluss, einschließlich Spread und Gebühren der Alternative. Einzelne Zeiträume können sich überschneiden. Hauptfrist 20 Tage.".into());
        let mut kosten = Belege::default();
        kosten.kosten_erfassen(stand, start, None);
        let summe = self
            .ki_summe(&kosten)
            .map_or_else(|| "offen".into(), |c| c.to_string());
        z.push(format!("KI-Kosten dieser Beratungstage · {summe} · Für beide Seiten gleich und daher im Ruhewert ausgelassen."));
        let mut still = Gruppe::default();
        let mut versucht = Gruppe::default();
        for (&tag, &(geld, auftrag)) in &self.tage {
            let gruppe = if auftrag { &mut versucht } else { &mut still };
            gruppe.tage = gruppe.tage.saturating_add(1);
            let Some(ab) = zieltag(etf, tag, 1).filter(|d| *d <= bis) else {
                continue;
            };
            let rang = belege::rangdaten(stand, u, tag)
                .ok()
                .and_then(|(wissen, _, liste)| {
                    if wissen.frankfurt_tag() != Some(tag) {
                        return None;
                    }
                    liste?.into_iter().next()
                });
            for (n, paar) in &mut gruppe.fristen {
                if let Some(ende) = zieltag(etf, ab, *n).filter(|d| *d <= bis) {
                    let fall = Fall {
                        tag,
                        ab,
                        ende,
                        geld,
                    };
                    fall.erfasse(b, etf, &mut paar.etf);
                    if let Some(id) = &rang {
                        fall.erfasse(b, id, &mut paar.rang);
                    }
                }
            }
        }
        still.zeige("Ohne Kaufziel", &mut z);
        versucht.zeige("Kaufziel ohne Ausführung", &mut z);
        for (n, paar) in still.fristen {
            if n == 20 {
                tafel.ruhe = paar.etf;
            }
        }
        z
    }
}

struct Fall {
    tag: Datum,
    ab: Datum,
    ende: Datum,
    geld: Cent,
}
impl Fall {
    fn wert(&self, b: &Belege, id: &Isin) -> Option<i128> {
        if self.ab <= self.tag {
            return None;
        }
        let netto = einstieg::ertrag(b, id, self.ab, self.ende, self.geld, None)?;
        let vorteil = Cent::NULL.checked_sub(netto)?;
        i128::from(vorteil.0)
            .checked_mul(10_000)?
            .checked_div_euclid(i128::from(self.geld.0))
    }
    fn erfasse(&self, b: &Belege, id: &Isin, probe: &mut Stichprobe) {
        if let Some(bp) = self.wert(b, id) {
            probe.paar(self.tag, self.ende, bp);
        }
    }
}

#[derive(Default)]
struct Paar {
    etf: Stichprobe,
    rang: Stichprobe,
}
struct Gruppe {
    tage: usize,
    fristen: [(u8, Paar); 3],
}
impl Default for Gruppe {
    fn default() -> Self {
        Self {
            tage: 0,
            fristen: [20, 5, 60].map(|n| (n, Paar::default())),
        }
    }
}
impl Gruppe {
    fn zeige(&self, art: &str, z: &mut Vec<String>) {
        if self.tage == 0 {
            return;
        }
        for (n, p) in &self.fristen {
            z.push(format!(
                "{art} · {n} Xetra-Tage · gegen EUNL {} · gegen R3-Spitze {}",
                einstieg::vergleich(&p.etf, self.tage),
                einstieg::vergleich(&p.rang, self.tage)
            ));
        }
    }
}
