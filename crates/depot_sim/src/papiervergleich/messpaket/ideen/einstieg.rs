//! Gepaarte Einzelvergleiche nach der Prüfung des R2-Nachspiels.
//! Die Auswahl steht durch den Wissensstand am Beratungstag fest.
use super::super::{Grenzen, Rundung, Steuerbeleg, boerse_von};
use super::{BTreeMap, Belege, Datum, Isin, Stand, Stichprobe, belege, zieltag};
use depot_kern::{Cent, Universum, Zeitpunkt, liste::papierorder_schluss};
use std::fmt::Write as _;

#[cfg(test)]
mod tests;

struct Kauf {
    ab: Zeitpunkt,
    tag: Datum,
    id: Isin,
    stueck: u64,
    einsatz: Cent,
}

#[derive(Default)]
pub(super) struct Proben {
    // Leere Plätze bewahren den Kostenteiler und die Reihenfolge der Centreste.
    tage: BTreeMap<Datum, Vec<Option<Kauf>>>,
}

impl Proben {
    pub(super) fn merke(
        &mut self,
        rat: Datum,
        ab: Zeitpunkt,
        tag: Datum,
        id: &Isin,
        beleg: Option<&Steuerbeleg>,
    ) {
        let kauf = if let Some(Steuerbeleg::Kauf(t, i, n, wert, geb)) = beleg
            && t == &tag
            && i == id
            && *n > 0
            && let Some(einsatz) = wert.checked_add(*geb)
            && einsatz > Cent::NULL
        {
            Some(Kauf {
                ab,
                tag,
                id: id.clone(),
                stueck: *n,
                einsatz,
            })
        } else {
            None
        };
        self.tage.entry(rat).or_default().push(kauf);
    }

    pub(super) fn zeilen(
        &self,
        stand: &Stand,
        (start, bis): (Datum, Datum),
        markt: &Belege,
        u: &Universum,
        etf: &Isin,
        tafel: &mut super::Tafel,
    ) -> Vec<String> {
        if self.tage.is_empty() {
            return vec!["Auswahl und Einstieg · noch keine eindeutig belegte Kaufserie".into()];
        }
        let gesamt = self.tage.values().flatten().flatten().count();
        let unklar = self.tage.values().flatten().filter(|k| k.is_none()).count();
        let hinweis = format!("Auswahl und Einstieg · nicht zuordenbare R2-Käufe · {unklar}");
        if gesamt == 0 {
            return vec![hinweis];
        }
        let mut kosten = Belege::default();
        kosten.kosten_erfassen(stand, start, None);
        let mut fristen = [
            (20, Gruppe::default()),
            (5, Gruppe::default()),
            (60, Gruppe::default()),
        ];
        for (&rat, kaeufe) in &self.tage {
            let rang = belege::rangdaten(stand, u, rat).ok();
            let betrag = kosten.kosten(rat).ok();
            for (nr, k) in kaeufe.iter().enumerate() {
                let Some(k) = k else { continue };
                let spitze = rang.as_ref().and_then(|(wissen, _, liste)| {
                    if *wissen > k.ab || wissen.frankfurt_tag() != Some(rat) {
                        return None;
                    }
                    liste.as_ref()?.first()
                });
                let ki = betrag.and_then(|summe| anteil(summe, kaeufe.len(), nr));
                for (n, g) in &mut fristen {
                    if let Some(ende) = zieltag(&k.id, k.tag, *n).filter(|d| *d <= bis) {
                        g.erfasse(k, markt, ende, etf, spitze, ki);
                    }
                }
            }
        }
        let mut z = vec!["Gemeinsame R2-Käufe · Ø Vorsprung je Einstiegstag · 20 Tage maßgeblich. Gleicher Einsatz samt Gebühr, ganze Stücke, Rest bar. Schlusskurse mit Spread und Gebühren, ohne vorzeitigen Ausstieg.".into(),
        "Auswahl abzüglich der auf Käufe verteilten KI-Kosten des Beratungstags. Für R3 zählt nur der damalige Spitzenwert. Beim Zeitvergleich bleibt die Beratung gleich. Gezählt werden vollständige Paare je Vergleich. Die Zeiträume können sich überschneiden.".into()];
        if unklar > 0 {
            z.push(hinweis);
        }
        for (n, g) in fristen {
            let mut zeile = format!(
                "{n} Börsentage · Auswahl gegen EUNL {} · gegen R3-Spitze {}",
                vergleich(&g.etf, gesamt),
                vergleich(&g.rang, gesamt)
            );
            if n > 5 {
                let _ = write!(
                    zeile,
                    " · sofort gegen fünf Börsentage später bei gleichem Verkauf {}",
                    vergleich(&g.zeit, gesamt)
                );
            }
            z.push(zeile);
            if n == 20 {
                tafel.wahl = g.etf;
                tafel.zeit = g.zeit;
            }
        }
        z
    }
}

// Je Datum gleiches Gewicht. Für gemischte Börsenkalender gilt die
// Xetra-Prüfung auf getrennte Fenster nicht, daher hier kein Band.
pub(super) fn vergleich(probe: &Stichprobe, gesamt: usize) -> String {
    let n = probe.0.values().map(Vec::len).sum::<usize>();
    let Some((mittel, _)) = probe.tagesmittel() else {
        return format!("offen (0 von {gesamt})");
    };
    format!(
        "{} · {n} von {gesamt} · Einstiegstage {}",
        super::prozent(mittel.div_euclid(100)),
        probe.0.len()
    )
}

// Centreste in der festen R2-Reihenfolge, vor der Prüfung späterer Kurse.
fn anteil(summe: Cent, anzahl: usize, nr: usize) -> Option<Cent> {
    if summe < Cent::NULL || nr >= anzahl {
        return None;
    }
    let n = i64::try_from(anzahl).ok()?;
    let rest = summe.0.checked_rem(n)?;
    Some(Cent(
        summe
            .0
            .checked_div(n)?
            .checked_add(i64::from(i64::try_from(nr).ok()? < rest))?,
    ))
}

#[derive(Default)]
struct Gruppe {
    etf: Stichprobe,
    rang: Stichprobe,
    zeit: Stichprobe,
}

impl Gruppe {
    fn erfasse(
        &mut self,
        k: &Kauf,
        markt: &Belege,
        ende: Datum,
        etf: &Isin,
        spitze: Option<&Isin>,
        ki: Option<Cent>,
    ) {
        let Some(netto) = ertrag(markt, &k.id, k.tag, ende, k.einsatz, Some(k.stueck)) else {
            return;
        };
        let paar = |id: &Isin, tag: Datum, kosten: Cent| -> Option<i128> {
            let gegen = ertrag(markt, id, tag, ende, k.einsatz, None)?;
            let delta = netto.checked_sub(kosten)?.checked_sub(gegen)?;
            i128::from(delta.0)
                .checked_mul(10_000)?
                .checked_div_euclid(i128::from(k.einsatz.0))
        };
        for (id, probe) in [(Some(etf), &mut self.etf), (spitze, &mut self.rang)] {
            if let (Some(id), Some(kosten)) = (id, ki)
                && papierorder_schluss(id, k.ab).and_then(Zeitpunkt::frankfurt_tag) == Some(k.tag)
                && let Some(bp) = paar(id, k.tag, kosten)
            {
                probe.paar(k.tag, ende, bp);
            }
        }
        if let Some(spaet) = zieltag(&k.id, k.tag, 5).filter(|d| *d < ende)
            && let Some(bp) = paar(&k.id, spaet, Cent::NULL)
        {
            self.zeit.paar(k.tag, ende, bp);
        }
    }
}

pub(super) fn ertrag(
    markt: &Belege,
    id: &Isin,
    start: Datum,
    ende: Datum,
    budget: Cent,
    original: Option<u64>,
) -> Option<Cent> {
    let platz = boerse_von(id)?;
    if start >= ende || !platz.handelstag(start) || !platz.handelstag(ende) {
        return None;
    }
    let g = Grenzen::standard();
    let brief = g.papierkurs(platz, markt.schluss(id, start).ok()?, Rundung::Auf)?;
    let aufwand = |n| {
        let wert = brief.mal_stueck(n)?;
        wert.checked_add(g.gebuehren().fuer(wert)?)
    };
    let n = if let Some(n) = original {
        if aufwand(n)? != budget {
            return None;
        }
        n
    } else {
        // Größte bezahlbare Stückzahl einschließlich der volumenabhängigen Gebühr.
        let mut unten = 0u64;
        let mut oben = u64::try_from(budget.0.checked_div(brief.0)?).ok()?;
        while unten < oben {
            let mitte = unten.checked_add(oben.checked_sub(unten)?.div_ceil(2))?;
            if aufwand(mitte)? <= budget {
                unten = mitte;
            } else {
                oben = mitte.checked_sub(1)?;
            }
        }
        unten
    };
    if n == 0 || brief.mal_stueck(n)? < g.min_order() {
        return None;
    }
    let mut tag = start;
    while tag < ende {
        tag = tag.plus_tage(1)?;
        if platz.handelstag(tag) {
            markt.schluss(id, tag).ok()?;
        }
    }
    let wert = g
        .papierkurs(platz, markt.schluss(id, ende).ok()?, Rundung::Ab)?
        .mal_stueck(n)?;
    wert.checked_sub(g.gebuehren().fuer(wert)?)?
        .checked_sub(aufwand(n)?)
}
