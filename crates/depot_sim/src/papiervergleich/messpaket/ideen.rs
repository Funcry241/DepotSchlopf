use super::{BTreeMap, Belege, Datum, Depot, Isin, Messung, Stand, belege, offen, prozent};
use depot_journal::aufloesung::zieltag;
use depot_kern::liste::{als_universum, beobachtungsliste};

mod einstieg;
mod ruhe;
mod tafel;
pub use tafel::{Tafel, Zeile};

#[derive(Debug, Default)]
struct Stichprobe(BTreeMap<Datum, Vec<i128>>, BTreeMap<Datum, Datum>);

impl Stichprobe {
    fn getrennt(&self, n: u8) -> bool {
        let mut ende = None;
        for &tag in self.0.keys() {
            if ende.is_some_and(|bis| tag < bis) || !super::XETRA.handelstag(tag) {
                return false;
            }
            let mut bis = tag;
            for _ in 0..n {
                loop {
                    let Some(d) = bis.plus_tage(1) else {
                        return false;
                    };
                    bis = d;
                    if super::XETRA.handelstag(bis) {
                        break;
                    }
                }
            }
            ende = Some(bis);
        }
        true
    }
    fn tagesmittel(&self) -> Option<(i128, Vec<i128>)> {
        // Hundertstel Basispunkte, gleiches Gewicht je Einstiegstag.
        let tage = self
            .0
            .values()
            .map(|werte| {
                werte
                    .iter()
                    .copied()
                    .try_fold(0i128, i128::checked_add)?
                    .checked_mul(100)?
                    .checked_div_euclid(i128::try_from(werte.len()).ok()?)
            })
            .collect::<Option<Vec<_>>>()?;
        let n = i128::try_from(tage.len()).ok()?;
        let mittel = tage
            .iter()
            .copied()
            .try_fold(0i128, i128::checked_add)?
            .checked_div_euclid(n)?;
        Some((mittel, tage))
    }

    fn daten(&self, horizont: u8) -> Option<(i128, Option<i128>)> {
        let (mittel, tage) = self.tagesmittel()?;
        let n = i128::try_from(tage.len()).ok()?;
        if n < 20 || !self.getrennt(horizont) {
            return Some((mittel, None));
        }
        Some((mittel, Some(Self::radius(&tage, mittel)?)))
    }

    fn radius(tage: &[i128], mittel: i128) -> Option<i128> {
        let n = i128::try_from(tage.len()).ok()?;
        let q = tage.iter().try_fold(0i128, |s, v| {
            s.checked_add(v.checked_sub(mittel)?.checked_pow(2)?)
        })?;
        let var = q
            .checked_mul(210 * 210)?
            .checked_div(n.checked_mul(n.checked_sub(1)?)?)?;
        var.checked_isqrt()?.checked_add(99)?.checked_div(100)
    }

    fn text(&self, horizont: u8) -> Option<String> {
        let (m, r) = self.daten(horizont)?;
        let band = if let Some(r) = r {
            format!(
                "{} bis {}",
                prozent(m.checked_sub(r)?.div_euclid(100)),
                prozent(m.checked_add(r)?.checked_add(99)?.div_euclid(100))
            )
        } else {
            "offen".into()
        };
        Some(format!(
            "{} Ideen an {} Tagen · Ø {} · 95-%-Band (Näherung) {band}",
            self.0.values().map(Vec::len).sum::<usize>(),
            self.0.len(),
            prozent(m.div_euclid(100))
        ))
    }
}

#[derive(Default)]
struct Fenster {
    brutto: Stichprobe,
    netto: Stichprobe,
}
impl Fenster {
    fn erfasse(&mut self, tag: Datum, bp: i128, kosten: Option<i64>) {
        self.brutto.0.entry(tag).or_default().push(bp);
        if let Some(n) = kosten
            .filter(|c| *c >= 0)
            .and_then(|c| bp.checked_sub(i128::from(c)))
        {
            self.netto.0.entry(tag).or_default().push(n);
        }
    }
}

fn rendite(
    markt: &Belege,
    id: &Isin,
    etf: &Isin,
    tag: Datum,
    bis: Datum,
    tage: u8,
) -> Option<i128> {
    let ende = zieltag(etf, tag, tage).filter(|d| *d <= bis)?;
    let start = if super::XETRA.handelstag(tag) {
        tag
    } else {
        super::XETRA.bezugstag(tag)?
    };
    let kurse = |i: &Isin, von| {
        let einstieg = i128::from(markt.schluss(i, von).ok()?.fein());
        let ausgang = i128::from(markt.bewertung(i, ende).ok()?.fein());
        Some((einstieg, ausgang))
    };
    let (einstieg, ausgang) = kurse(id, tag)?;
    let (basis, schluss) = kurse(etf, start)?;
    ausgang
        .checked_mul(basis)?
        .checked_sub(schluss.checked_mul(einstieg)?)?
        .checked_mul(10_000)?
        .checked_div_euclid(einstieg.checked_mul(basis)?)
}

// Gleiche Reihenfolge und Platzprüfung wie R2. Einzelproben allein würden
// mehrere gleichzeitige Ideen fälschlich alle mit vollem Bargeld ausstatten.
pub(super) fn bilanz(
    stand: &Stand,
    m: &Messung,
    b: &Belege,
    tafel: &mut Tafel,
) -> Option<Vec<String>> {
    let bis = m.tage.last()?.tag;
    let etf = Isin::neu(super::super::P.etf_isin).ok()?;
    let u = als_universum(&beobachtungsliste().ok()?);
    let mut plan = BTreeMap::new();
    let (mut limit, mut platz, mut sonst, mut ausstehend) = (0usize, 0usize, 0usize, 0usize);
    let (beratung, ideen) = belege::beschluesse(stand, m.start, &u, false);
    let mut ruhe = ruhe::Ruhe::default();
    for (k, pruefung) in ideen.into_iter().filter(|(k, _)| k.tag <= bis) {
        let Ok((ab, kauf)) = pruefung else {
            ruhe.vertage(k.tag);
            sonst = sonst.checked_add(1)?;
            continue;
        };
        let d = super::super::auswahl::einstieg(&kauf, ab).ok()?;
        if d > k.tag {
            ruhe.vertage(k.tag);
        }
        if d > bis {
            ausstehend = ausstehend.checked_add(1)?;
            continue;
        }
        plan.entry(d).or_insert_with(Vec::new).push((
            kauf,
            k.kaufkalkulation.and_then(|k| k.modellkosten_bp),
            k.tag,
            ab,
        ));
    }
    let mut depot = Depot::default();
    let mut proben = einstieg::Proben::default();
    let mut fenster = [(5, Fenster::default()), (20, Fenster::default())];
    let mut tag = m.start;
    let mut gekauft = 0usize;
    let mut gehalten = 0usize;
    for t in &m.tage {
        while tag <= t.tag {
            let ziele = plan.remove(&tag).unwrap_or_default();
            let davor = gekauft;
            let versucht = !ziele.is_empty();
            for (k, ..) in &ziele {
                depot.bestaetige(k);
            }
            depot.ausstiege(b, tag, "R2", &mut Vec::new()).ok()?;
            for (k, c, rat, ab) in ziele {
                let vorher = depot.positionen.len();
                let grund = depot.vorschlag_v3(b, tag, &k).ok()?;
                if depot.positionen.len() == vorher {
                    let feld = match grund.as_str() {
                        "Limit verfehlt" => &mut limit,
                        "drei Positionen belegt" => &mut platz,
                        "bereits gehalten" => &mut gehalten,
                        _ => &mut sonst,
                    };
                    *feld = feld.checked_add(1)?;
                    continue;
                }
                gekauft = gekauft.checked_add(1)?;
                proben.merke(rat, ab, tag, &k.isin, depot.steuerbelege.last());
                for (n, f) in &mut fenster {
                    if let Some(bp) = rendite(b, &k.isin, &etf, tag, bis, *n) {
                        f.erfasse(tag, bp, c);
                    }
                }
            }
            if beratung.contains(&tag) && gekauft != davor {
                ruhe.gekauft(tag);
            } else if beratung.contains(&tag) {
                ruhe.merke(tag, &depot, b, versucht);
            }
            tag = tag.plus_tage(1)?;
        }
        if depot.bewerten(b, t.tag, t.ki).ok()? != t.forschung {
            return None;
        }
    }
    let mut z = vec![format!(
        "R2-Ideen gegen EUNL · {gekauft} gekauft · bereits gehalten {gehalten} · Limit verfehlt {limit} · Platz belegt {platz} · sonstige Ausfälle {sonst} · Einstieg offen {ausstehend}"
    )];
    z.push("Band erst ab 20 getrennten Einstiegstagen ohne überlappende Zeiträume. Netto nur mit belegten Modellkosten.".into());
    for (n, f) in fenster {
        z.push(format!(
            "{n} Xetra-Tage · brutto {} · nach Modellkosten {}",
            offen(f.brutto.text(n)),
            offen(f.netto.text(n))
        ));
    }
    z.extend(proben.zeilen(stand, (m.start, bis), b, &u, &etf, tafel));
    z.extend(ruhe.zeilen(stand, (m.start, bis), b, &u, &etf, tafel));
    Some(z)
}

#[test]
fn zwei_ideen_ein_cluster() -> Result<(), String> {
    let tag = Datum::neu(2026, 12, 18).ok_or("Tag")?;
    let mut f = Fenster::default();
    f.erfasse(tag, 100, Some(25));
    f.erfasse(tag, 300, Some(25));
    assert_eq!(f.brutto.daten(5), Some((20000, None)));
    assert_eq!(f.netto.daten(5), Some((17500, None)));
    f.erfasse(tag.plus_tage(3).ok_or("Tag")?, 400, None);
    assert_eq!(f.brutto.daten(5), Some((30000, None)));
    assert_eq!(f.netto.0.len(), 1);
    Ok(())
}

#[test]
fn band_nur_fuer_getrennte_fenster() -> Result<(), String> {
    let mut s = Stichprobe::default();
    let mut d = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    for i in 0..20 {
        s.0.insert(d, vec![if i % 2 == 0 { 100 } else { -100 }]);
        if i == 18 {
            assert_eq!(s.daten(5).and_then(|v| v.1), None);
        }
        d = d.plus_tage(14).ok_or("Tag")?;
        while !super::XETRA.handelstag(d) {
            d = d.plus_tage(1).ok_or("Tag")?;
        }
    }
    assert!(s.daten(5).and_then(|v| v.1).is_some());
    assert_eq!(s.daten(20).and_then(|v| v.1), None);
    Ok(())
}
