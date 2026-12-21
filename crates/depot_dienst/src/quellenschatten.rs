//! Lokale Untersuchung normalisierter Quellenbelege, ohne Journalzugriff oder Anbieteraufrufe.
use depot_kern::{Datum, Isin};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::process::ExitCode;

pub(super) fn start() -> ExitCode {
    let mut daten = String::new();
    if std::io::stdin()
        .take(4_000_001)
        .read_to_string(&mut daten)
        .is_err()
        || daten.len() > 4_000_000
    {
        eprintln!("Quellenprobe unlesbar oder zu groß.");
        return ExitCode::FAILURE;
    }
    let Ok(liste) = depot_kern::liste::beobachtungsliste() else {
        return ExitCode::FAILURE;
    };
    let werte = liste
        .into_iter()
        .filter(|w| w.isin.als_str().starts_with("DE"))
        .map(|w| w.isin)
        .collect();
    println!("{}", bericht(&daten, &werte));
    ExitCode::SUCCESS
}

#[derive(Default)]
struct Probe<'a> {
    daten: BTreeMap<(&'a str, Isin, &'a str, Datum), Option<i64>>,
    ausfall: usize,
    unklar: usize,
    doppelt: usize,
}

impl<'a> Probe<'a> {
    fn zeile(&mut self, zeile: &'a str, werte: &BTreeSet<Isin>) -> Option<()> {
        let mut f = zeile.split('\t');
        let art = f.next()?;
        if matches!(art, "429" | "Ausfall") {
            self.ausfall = self.ausfall.saturating_add(1);
            return Some(());
        }
        let datum = Datum::lies(f.next()?)?;
        let isin = Isin::neu(f.next()?).ok()?;
        let id = f.next()?.trim();
        if id.is_empty() || !werte.contains(&isin) {
            return None;
        }
        let wert = match art {
            "Adhoc" | "Eigengeschaeft" => 1,
            "GDELT" => f
                .next()?
                .parse::<i64>()
                .ok()
                .filter(|v| (-100_000..=100_000).contains(v))?,
            "Position" => f
                .next()?
                .parse::<i64>()
                .ok()
                .filter(|v| (0..=10_000).contains(v))?,
            _ => return None,
        };
        if f.next().is_some() {
            return None;
        }
        self.daten
            .entry((art, isin, id, datum))
            .and_modify(|alt| {
                self.doppelt = self.doppelt.saturating_add(1);
                if *alt != Some(wert) {
                    *alt = None;
                }
            })
            .or_insert(Some(wert));
        Some(())
    }
}

fn bericht(daten: &str, werte: &BTreeSet<Isin>) -> String {
    use std::fmt::Write as _;
    let mut p = Probe::default();
    for zeile in daten.lines() {
        if p.zeile(zeile, werte).is_none() {
            p.unklar = p.unklar.saturating_add(1);
        }
    }
    let mut tage = BTreeMap::new();
    let mut vorher = BTreeMap::new();
    let mut konflikte = 0_usize;
    for ((art, isin, id, tag), wert) in p.daten {
        let delta = if art == "Position" {
            vorher
                .insert((isin.clone(), id), wert)
                .flatten()
                .zip(wert)
                .and_then(|(alt, neu)| neu.checked_sub(alt))
        } else {
            wert
        };
        if wert.is_none() {
            konflikte = konflikte.saturating_add(1);
            continue;
        }
        let (n, summe, paare) = tage
            .entry((tag, isin, art))
            .or_insert((0_i64, 0_i64, 0_i64));
        *n = n.saturating_add(1);
        if let Some(x) = delta {
            *summe = summe.saturating_add(x);
            *paare = paare.saturating_add(1);
        }
    }
    let mut text = format!(
        "Unklar {} · Wiederholt {} · Widersprüchlich {konflikte} · Ausfälle {}\n",
        p.unklar, p.doppelt, p.ausfall
    );
    for ((tag, isin, art), (n, summe, paare)) in tage {
        let zahl = match art {
            "Position" if paare > 0 => format!(" · Änderung {summe} bp aus {paare} Paaren"),
            "Position" => " · Änderung offen".into(),
            "GDELT" => format!(
                " · Ton in Tausendsteln {}",
                summe.checked_div(n).unwrap_or_default()
            ),
            _ => String::new(),
        };
        let _ = writeln!(text, "{tag} · {isin} · {art} · {n}{zahl}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn doppelte_und_konflikte_zaehlen_nicht_als_zusaetzliche_positionen() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let werte = BTreeSet::from([isin]);
        let daten = "Position\t2026-12-02\tDE0007164600\tA\t70\nPosition\t2026-12-01\tDE0007164600\tA\t60\nPosition\t2026-12-02\tDE0007164600\tA\t70\n429\tQ3\nAdhoc\t2026-12-02\t?\tx\nGDELT\t2026-12-02\tDE0007164600\t1\t300\nGDELT\t2026-12-02\tDE0007164600\t2\t-100";
        let text = bericht(daten, &werte);
        for teil in [
            "Unklar 1",
            "Wiederholt 1",
            "Ausfälle 1",
            "Änderung 10 bp",
            "Tausendsteln 100",
        ] {
            assert!(text.contains(teil));
        }
        let fehler = bericht(
            &format!("{daten}\nPosition\t2026-12-02\tDE0007164600\tA\t80"),
            &werte,
        );
        assert!(fehler.contains("Widersprüchlich 1") && !fehler.contains("Änderung 10 bp"));
        Ok(())
    }
}
