use super::{BTreeMap, Belege, Datum, Depot, Isin, Messung, Stand, belege, offen, prozent};
use depot_journal::aufloesung::zieltag;
use depot_kern::liste::{als_universum, beobachtungsliste};

#[derive(Default)]
struct Stichprobe(BTreeMap<Datum, Vec<i128>>);

impl Stichprobe {
    fn daten(&self) -> Option<(i128, Option<i128>)> {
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
        if n < 2 {
            return Some((mittel, None));
        }
        let q = tage.iter().try_fold(0i128, |s, v| {
            s.checked_add(v.checked_sub(mittel)?.checked_pow(2)?)
        })?;
        let var = q
            .checked_mul(196 * 196)?
            .checked_div(n.checked_mul(n.checked_sub(1)?)?)?;
        Some((
            mittel,
            Some(var.checked_isqrt()?.checked_add(99)?.checked_div(100)?),
        ))
    }

    fn text(&self) -> Option<String> {
        let (m, r) = self.daten()?;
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
            "{} Ideen an {} Tagen · Ø {} · 95-%-Band {band}",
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
pub(super) fn bilanz(stand: &Stand, m: &Messung, b: &Belege) -> Option<Vec<String>> {
    let bis = m.tage.last()?.tag;
    let etf = Isin::neu(super::super::P.etf_isin).ok()?;
    let u = als_universum(&beobachtungsliste().ok()?);
    let mut plan = BTreeMap::new();
    let (mut limit, mut platz, mut sonst, mut ausstehend) = (0usize, 0usize, 0usize, 0usize);
    for k in belege::gemeinsame_ideen(stand, m.start)
        .1
        .into_iter()
        .filter(|k| k.tag <= bis)
    {
        let Ok((ab, kauf)) = belege::forschung(&k, &u) else {
            sonst = sonst.checked_add(1)?;
            continue;
        };
        let d = super::super::auswahl::einstieg(&kauf, ab).ok()?;
        if d > bis {
            ausstehend = ausstehend.checked_add(1)?;
            continue;
        }
        plan.entry(d)
            .or_insert_with(Vec::new)
            .push((kauf, k.kaufkalkulation.and_then(|k| k.modellkosten_bp)));
    }
    let mut depot = Depot::default();
    let mut fenster = [(5, Fenster::default()), (20, Fenster::default())];
    let mut tag = m.start;
    let mut gekauft = 0usize;
    for t in &m.tage {
        while tag <= t.tag {
            depot.ausstiege(b, tag, "R2", &mut Vec::new()).ok()?;
            for (k, c) in plan.remove(&tag).unwrap_or_default() {
                let vorher = depot.positionen.len();
                let grund = depot.vorschlag(b, tag, &k).ok()?;
                if depot.positionen.len() == vorher {
                    let feld = match grund.as_str() {
                        "Limit verfehlt" => &mut limit,
                        "drei Positionen belegt" | "bereits gehalten" => &mut platz,
                        _ => &mut sonst,
                    };
                    *feld = feld.checked_add(1)?;
                    continue;
                }
                gekauft = gekauft.checked_add(1)?;
                for (n, f) in &mut fenster {
                    if let Some(bp) = rendite(b, &k.isin, &etf, tag, bis, *n) {
                        f.erfasse(tag, bp, c);
                    }
                }
            }
            tag = tag.plus_tage(1)?;
        }
        if depot.bewerten(b, t.tag, t.ki).ok()? != t.forschung {
            return None;
        }
    }
    let mut z = vec![format!(
        "R2-Ideen gegen EUNL · {gekauft} gekauft · Limit verfehlt {limit} · Platz belegt {platz} · sonstige Ausfälle {sonst} · Einstieg offen {ausstehend}"
    )];
    for (n, f) in fenster {
        z.push(format!(
            "{n} Xetra-Tage · brutto {} · nach Modellkosten {}",
            offen(f.brutto.text()),
            offen(f.netto.text())
        ));
    }
    Some(z)
}

#[test]
fn zwei_ideen_ein_cluster() -> Result<(), String> {
    let tag = Datum::neu(2026, 12, 18).ok_or("Tag")?;
    let mut f = Fenster::default();
    f.erfasse(tag, 100, Some(25));
    f.erfasse(tag, 300, Some(25));
    assert_eq!(f.brutto.daten(), Some((20000, None)));
    assert_eq!(f.netto.daten(), Some((17500, None)));
    f.erfasse(tag.plus_tage(3).ok_or("Tag")?, 400, None);
    assert_eq!(f.brutto.daten(), Some((30000, Some(19600))));
    assert_eq!(f.netto.0.len(), 1);
    Ok(())
}
