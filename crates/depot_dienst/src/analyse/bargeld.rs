//! Abstand in Basispunkten, positiv bedeutet Rückstand. Die Vorperiode
//! bestimmt die Quote. So wird die heutige Kursbewegung nicht vorweggenommen.
use super::Zeitraum;
use depot_journal::Stand;
use depot_kern::{Boerse, Cent, Datum, Isin, Preis, TopfId};
use depot_lage::{depotverlauf::depotverlauf, papiervergleich::Messung, vergleich::rendite_bp};
use std::fmt::Write as _;
mod schatten;

#[derive(Clone, Copy)]
struct Punkt {
    wert: Cent,
    bar: Cent,
    basis: Cent,
}

fn zerlege(a: Punkt, b: Punkt) -> Option<(i64, i64, i64, i64)> {
    if b.basis.0 <= 0 {
        return None;
    }
    let quote = a.wert.checked_sub(a.bar)?.in_bp_von(a.wert)?;
    let markt = rendite_bp(a.basis, b.basis)?;
    let luecke = markt.checked_sub(rendite_bp(a.wert, b.wert)?)?;
    let bar = markt.checked_mul(a.bar.0)?.checked_div(a.wert.0)?;
    Some((quote, luecke, bar, luecke.checked_sub(bar)?))
}

fn kopf(name: &str) -> String {
    format!(
        "\n### {name} · Basispunkte\n\nPositiv bedeutet Rückstand. Barzins 0 %. Baranteil vom vorigen Abschluss × Marktrendite, Rest einschließlich Auswahl, Handel, Kosten und möglicher Umbuchungen. Ohne Vorwert oder Kurs bleibt der Abstand offen.\n\n| Tag | Reihe | Quote Schluss | Quote vorher | Abstand | Baranteil | Rest |\n|---|---|---:|---:|---:|---:|---:|\n"
    )
}
fn zeile(s: &mut String, tag: Datum, name: &str, a: Option<Punkt>, b: Option<Punkt>) {
    let q = b
        .and_then(|p| p.wert.checked_sub(p.bar)?.in_bp_von(p.wert))
        .map_or_else(|| "–".into(), |x| x.to_string());
    let daten = a.zip(b).and_then(|(a, b)| zerlege(a, b)).map_or_else(
        || "– | – | – | –".into(),
        |(v, l, k, r)| format!("{v} | {l} | {k} | {r}"),
    );
    let _ = writeln!(s, "| {tag} | {name} | {q} | {daten} |");
}
pub(crate) fn vergleich(m: &Messung, von: Datum) -> String {
    let mut s = kopf("R2 gegen R0 · bestätigte v3-Tage");
    let mut alt = None;
    for t in &m.tage {
        let neu = Some(Punkt {
            wert: t.forschung.netto,
            bar: t.forschung.bar,
            basis: t.halten.netto,
        });
        if t.tag >= von {
            zeile(&mut s, t.tag, "R2", alt, neu);
        }
        alt = neu;
    }
    s
}

fn schluss(stand: &Stand, tag: Datum, isin: &Isin) -> Option<Preis> {
    let belege = stand.schlussbeleg(tag)?;
    let bezug = if stand
        .wissensstichtag(tag)
        .is_some_and(depot_kern::liste::morgenlauf)
    {
        Boerse::Xetra.bezugstag(tag)?
    } else {
        tag
    };
    stand
        .kurse_bis_stichtag(tag)
        .unwrap_or(belege.kurse)
        .iter()
        .rev()
        .find(|b| {
            b.isin() == isin
                && b.kurs().handelstag() == bezug
                && b.kurs().herkunft() == depot_kern::Herkunft::Quelle
        })
        .map(|b| b.kurs().preis())
}

pub(super) fn bericht(stand: &Stand, z: Zeitraum) -> String {
    let mut s = kopf("Papier A/B gegen EUNL");
    let (Ok(liste), Ok(isin)) = (
        depot_kern::liste::beobachtungsliste(),
        Isin::neu("IE00B4L5Y983"),
    ) else {
        return s + "offen\n";
    };
    let punkte = depotverlauf(stand, &liste);
    for (id, name) in [(TopfId::A, "A"), (TopfId::B, "B")] {
        let mut alt = None;
        let mut reihe = Vec::new();
        for p in punkte
            .iter()
            .filter(|p| p.tag <= z.bis && Boerse::Xetra.handelstag(p.tag))
        {
            let topf = stand.schlussbeleg(p.tag).and_then(|b| b.toepfe.get(&id));
            let kurs = schluss(stand, p.tag, &isin);
            let wert = p.topfwerte.get(&id).copied();
            let neu = wert.zip(topf).map(|(wert, t)| Punkt {
                wert,
                bar: t.bargeld(),
                basis: kurs.map_or(Cent::NULL, |k| Cent(k.fein())),
            });
            if p.tag >= z.von {
                zeile(
                    &mut s,
                    p.tag,
                    name,
                    alt.filter(|(d, _)| Some(*d) == Boerse::Xetra.bezugstag(p.tag))
                        .map(|(_, a)| a),
                    neu,
                );
            }
            alt = neu.map(|n| (p.tag, n));
            reihe.push((
                p.tag,
                neu.zip(kurs)
                    .zip(topf)
                    .map(|((n, k), t)| (n, k, t.stueck(&isin))),
            ));
        }
        schatten::bericht(&mut s, stand, id, &isin, z.von, &reihe);
        if id == TopfId::A {
            s.push_str(&kopf("Papier B gegen EUNL"));
        }
    }
    beratung(&mut s, stand, z);
    s
}

fn beratung(s: &mut String, stand: &Stand, z: Zeitraum) {
    s.push_str("\n### Erstmeinungen je Beratung\n\n| Tag | Lauf | Topf | Positive Ziele ohne EUNL | Parkwunsch | unter_mindesteinsatz |\n|---|---|---|---:|---:|---:|\n");
    let mut gruppen = std::collections::BTreeMap::new();
    let mut lauf = None;
    for (tag, wer, text) in stand
        .begruendungen()
        .iter()
        .filter(|(d, _, _)| (z.von..=z.bis).contains(d))
    {
        if wer == "Schattenberatung"
            && let Some(n) = text
                .strip_prefix("v1 Beginn ")
                .and_then(|t| t.split_whitespace().next()?.parse::<usize>().ok())
        {
            lauf = Some((*tag, n));
            for name in ["A", "B"] {
                gruppen.insert((*tag, n, name), (0usize, 0usize, 0usize));
            }
        }
        let Some((_, n)) = lauf.filter(|(d, _)| d == tag) else {
            continue;
        };
        for (name, ki) in [("A", "Dachs"), ("B", "Maus")] {
            let Some(rest) = text.strip_prefix(&format!("Topf {name}: ")) else {
                continue;
            };
            let Some((ziele, park, unter)) = gruppen.get_mut(&(*tag, n, name)) else {
                continue;
            };
            if wer == ki {
                if rest.starts_with("Parkwert ") {
                    *park = park.saturating_add(1);
                }
                if let Some((isin, bp)) = rest
                    .split_once(" bp: ")
                    .filter(|(_, grund)| *grund != "ausgelassen, unverändert gehalten")
                    .and_then(|(v, _)| v.split_once(' '))
                    && isin != "IE00B4L5Y983"
                    && Isin::neu(isin).is_ok()
                    && bp.parse::<i64>().is_ok_and(|v| v > 0)
                {
                    *ziele = ziele.saturating_add(1);
                }
            } else if wer == "Regelwerk" && rest.starts_with("unter_mindesteinsatz ") {
                *unter = unter.saturating_add(1);
            }
        }
    }
    for ((tag, n, name), (a, b, c)) in gruppen {
        let _ = writeln!(s, "| {tag} | {n} | {name} | {a} | {b} | {c} |");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vorquote_erklaert_beide_richtungen() {
        let a = Punkt {
            wert: Cent(10000),
            bar: Cent(7000),
            basis: Cent(10000),
        };
        for sign in [-1_i64, 1] {
            let b = Punkt {
                wert: Cent(10000 + sign * 20),
                bar: Cent(0),
                basis: Cent(10000 + sign * 100),
            };
            assert_eq!(zerlege(a, b), Some((3000, sign * 80, sign * 70, sign * 10)));
        }
    }
}
