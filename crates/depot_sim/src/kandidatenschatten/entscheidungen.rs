//! Rein lesende Gegenrechnung. Innerhalb eines Tages zählen alle bewertbaren Ideen zusammen einmal.
use super::{
    Datum, Markt, Phase, Stand, Thesenstand, Zeitpunkt, beratungslaeufe, kandidaten, markt,
    phasenbelege, positionen,
};
use depot_kern::{Boerse, Isin, TopfId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

type Tage = BTreeMap<Datum, Vec<i64>>;
type Gruppen = BTreeMap<(&'static str, &'static str, u8), Tage>;
fn mittel(werte: &[i64]) -> Option<i64> {
    let summe = werte
        .iter()
        .try_fold(0i128, |s, x| s.checked_add(i128::from(*x)))?;
    i64::try_from(summe.checked_div(i128::try_from(werte.len()).ok()?)?).ok()
}

// Zirkuläre Blöcke von fünf bzw. zwanzig Beobachtungstagen. Feste Saat für dieselben Belege.
fn intervall(werte: &[i64], horizont: u8) -> Option<(i64, i64)> {
    let n = werte.len();
    let breite = usize::from(horizont.max(5));
    if n < breite.checked_mul(4)? {
        return None;
    }
    let mut saat = 20_261_221_u64;
    let mut proben = Vec::with_capacity(1000);
    let mut block = Vec::with_capacity(n);
    for _ in 0..1000 {
        block.clear();
        while block.len() < n {
            saat = saat.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let start = usize::try_from(saat >> 32).ok()?.checked_rem(n)?;
            for i in 0..breite.min(n.checked_sub(block.len())?) {
                block.push(*werte.get(start.checked_add(i)?.checked_rem(n)?)?);
            }
        }
        proben.push(mittel(&block)?);
    }
    proben.sort_unstable();
    Some((*proben.get(24)?, *proben.get(974)?))
}

fn wer(topf: TopfId) -> &'static str {
    match topf {
        TopfId::A => "Dachs",
        TopfId::B => "Maus",
    }
}

fn bargeld(m: &Markt<'_>, von: Datum, h: u8) -> Option<i64> {
    let etf = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()?;
    let bis = depot_journal::aufloesung::zieltag(&etf, von, h)?;
    if Boerse::Xetra.schluss(bis)? > m.jetzt || m.kapitalwechsel(&etf, von, bis).is_some() {
        return None;
    }
    let start = m.kurs(&etf, von)?;
    start.checked_sub(m.kurs(&etf, bis)?)?.in_bp_von(start)
}

fn ideen(s: &Stand, von: Datum, bis: Datum, m: &Markt<'_>, g: &mut Gruppen) {
    let laeufe = BTreeSet::from_iter(beratungslaeufe(s).into_iter().map(|l| (l.tag, l.lauf)));
    let phasen = BTreeSet::from_iter(
        phasenbelege(s)
            .into_iter()
            .map(|p| (p.tag, p.lauf, p.topf, p.phase)),
    );
    let alle = kandidaten(s);
    let vorhanden = BTreeSet::from_iter(
        alle.iter()
            .map(|k| (k.tag, k.lauf, k.topf, k.phase, &k.isin)),
    );
    for k in &alle {
        let Some(nr) = k.lauf else { continue };
        let belegt = |phase| phasen.contains(&(k.tag, nr, k.topf, phase));
        if !(von..=bis).contains(&k.tag) || !laeufe.contains(&(k.tag, nr)) || !belegt(k.phase) {
            continue;
        }
        let autor = match k.phase {
            Phase::Erstmeinung => wer(k.topf),
            Phase::Gemeinsam if belegt(Phase::Runde(1)) => "Abstimmung",
            _ => continue,
        };
        for h in [1, 5, 20] {
            let Some(Thesenstand::Bewertet {
                netto_gegen_eunl_bp: ertrag,
                netto_gegen_nichtkauf_bp: bar,
                ..
            }) = m.rueckblick(k, h)
            else {
                continue;
            };
            g.entry((autor, "Zukauf", h))
                .or_default()
                .entry(k.tag)
                .or_default()
                .push(ertrag);
            if k.phase != Phase::Erstmeinung {
                continue;
            }
            let Some(nichtkauf) = ertrag.checked_sub(bar) else {
                continue;
            };
            let fehlt = |phase| {
                belegt(phase) && !vorhanden.contains(&(k.tag, k.lauf, k.topf, phase, &k.isin))
            };
            if fehlt(Phase::Zweitmeinung) {
                let anderer = if k.topf == TopfId::A { "Maus" } else { "Dachs" };
                g.entry((anderer, "Veto", h))
                    .or_default()
                    .entry(k.tag)
                    .or_default()
                    .push(nichtkauf);
            }
            if belegt(Phase::Runde(1)) && fehlt(Phase::Gemeinsam) {
                g.entry(("Abstimmung", "Bargeld statt Kauf", h))
                    .or_default()
                    .entry(k.tag)
                    .or_default()
                    .push(nichtkauf);
            }
        }
    }
}

pub fn bericht(s: &Stand, von: Datum, bis: Datum) -> String {
    let Some(zeit) = Zeitpunkt::frankfurt(bis, 23, 59, 59) else {
        return String::new();
    };
    let m = markt(s, bis, zeit);
    let mut g = Gruppen::new();
    ideen(s, von, bis, &m, &mut g);
    for z in positionen::auswertung(s, von, bis, zeit) {
        let t = z.these;
        if t.richtung != positionen::Richtung::Verkaufen
            || depot_kern::liste::boerse_von(&t.isin) != Some(Boerse::Xetra)
        {
            continue;
        }
        let Some(start) = t.vergleichstag() else {
            continue;
        };
        for h in [1, 5, 20] {
            if let Some(bp) = positionen::abbau(&m, &t, h).and_then(|()| bargeld(&m, start, h)) {
                g.entry((wer(t.topf), "Abbau", h))
                    .or_default()
                    .entry(t.tag)
                    .or_default()
                    .push(bp);
            }
        }
    }
    if g.is_empty() {
        return String::from(
            "\n### L1 · Entscheidungen\n\nNoch keine auswertbaren Entscheidungen.\n",
        );
    }
    let mut text = String::from(
        "\n### L1 · Entscheidungen gegen EUNL\n\nXetra-Modell ab erreichbarem Schluss. Zukauf nach Spread und Gebühren, ohne KI-Kosten. Abbau ab vollständigem Verkauf zum Nettoerlös. Veto und nach Abstimmung entfallene Kaufideen belassen den jeweiligen Betrag in Bargeld. Nur belegte Phasen und bewertbare Kurse. Gleiches Gewicht je Entscheidungstag. 95-%-Intervall aus 1.000 Blockstichproben mit 5 bzw. 20 Beobachtungstagen, ab vier Blöcken. Alle Ergebnisse in Basispunkten.\n\n| Beratung | Entscheidung | Handelstage | Tage | Mittel | 95-%-Intervall |\n|---|---|---:|---:|---:|---:|\n",
    );
    for ((autor, art, h), tage) in g {
        let werte: Vec<_> = tage.values().filter_map(|v| mittel(v)).collect();
        let Some(bp) = mittel(&werte) else { continue };
        let band =
            intervall(&werte, h).map_or_else(|| "offen".into(), |(a, b)| format!("{a} bis {b}"));
        let _ = writeln!(
            text,
            "| {autor} | {art} | {h} | {} | {bp} | {band} |",
            werte.len()
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intervall_braucht_vier_bloecke_und_ist_wiederholbar() {
        assert_eq!(intervall(&[12; 79], 20), None);
        assert_eq!(intervall(&[12; 80], 20), Some((12, 12)));
        let v: Vec<_> = (-20..20).collect();
        let band = intervall(&v, 5);
        assert_eq!(band, intervall(&v, 5));
        assert!(band.is_some_and(|(a, b)| a < 0 && b > 0));
    }
}
