//! B6.6-Inventur nach ISIN und Mitgliedschaft. Bereits fällige Handelstage
//! getrennt von noch nicht erreichbaren Fristenden zählen.
use super::{Buch, Datum, Historie, Isin, Kalender, START};
use std::fmt::Write as _;

#[derive(Default)]
struct Luecken {
    fehlt: usize,
    anfang: Option<Datum>,
    ende: Option<Datum>,
}

impl Luecken {
    fn merke(&mut self, tag: Datum) {
        self.fehlt = self.fehlt.saturating_add(1);
        self.anfang.get_or_insert(tag);
        self.ende = Some(tag);
    }

    fn zeitraum(&self) -> String {
        match self.anfang.zip(self.ende) {
            Some((a, b)) if a == b => a.to_string(),
            Some((a, b)) => format!("{a} bis {b}"),
            None => "–".to_owned(),
        }
    }
}

struct Bedarf<'a> {
    vorher: &'a [Datum],
    innen: &'a [Datum],
    danach: &'a [Datum],
}

impl<'a> Bedarf<'a> {
    fn neu(tage: &'a [Datum], von: Datum, bis: Option<Datum>) -> Option<Self> {
        let start = tage.partition_point(|d| *d < von);
        let ende = tage.partition_point(|d| bis.is_none_or(|ab| *d < ab));
        let innen = tage.get(start..ende)?;
        if innen.is_empty() {
            return None;
        }
        Some(Self {
            vorher: tage.get(start.saturating_sub(251)..start)?,
            innen,
            danach: tage.get(ende..ende.saturating_add(60).min(tage.len()))?,
        })
    }

    fn zeile(&self, id: &Isin, h: &Historie, buch: Option<&Buch>) -> String {
        let kurse = h.kurse.get(id);
        let reihe = buch.and_then(|b| b.0.get(id));
        let mut luecken = Luecken::default();
        let mut div = Luecken::default();
        let mut vorher = None;
        let mut brueche = 0usize;
        let mut spalten = String::new();
        for liste in [self.vorher, self.innen, self.danach] {
            let alt = luecken.fehlt;
            for &tag in liste {
                if kurse.is_some_and(|k| k.contains_key(&tag)) {
                    if vorher.is_some_and(|d| h.fenster(id, &[d, tag]).is_none()) {
                        brueche = brueche.saturating_add(1);
                    }
                    vorher = Some(tag);
                } else {
                    luecken.merke(tag);
                    vorher = None;
                }
                if buch.is_some() && reihe.is_none_or(|r| !r.gedeckt(tag, tag)) {
                    div.merke(tag);
                }
            }
            let _ = write!(
                spalten,
                " {} / {} |",
                luecken.fehlt.saturating_sub(alt),
                liste.len()
            );
        }
        let status = if buch.is_none() {
            "entfällt".to_owned()
        } else if reihe.is_none() {
            "Beleg fehlt".to_owned()
        } else if div.fehlt == 0 {
            "abgedeckt".to_owned()
        } else {
            format!("{} · {}", div.fehlt, div.zeitraum())
        };
        format!("{spalten} {} | {brueche} | {status} |", luecken.zeitraum())
    }
}

pub(super) fn schreiben(text: &mut String, k: &Kalender, h: &Historie, buch: &Buch, ende: Datum) {
    let relevant = k
        .alle
        .iter()
        .filter(|id| k.liste.iter().any(|a| a.id == **id && a.von <= ende))
        .collect::<Vec<_>>();
    let ohne_kurs = relevant
        .iter()
        .filter(|id| !h.kurse.contains_key(**id))
        .count();
    let ohne_div = relevant
        .iter()
        .filter(|id| !buch.0.contains_key(**id))
        .count();
    let _ = writeln!(
        text,
        "\n## B6.6 · Fehlende Belege je Mitgliedschaft\n\n{} verschiedene ISIN bis zum Stichtag · {ohne_kurs} ganz ohne Xetra-Kursreihe · {ohne_div} ohne Dividendenreihe.",
        relevant.len()
    );
    text.push_str("\nKurse als fehlende / fällige Xetra-Schlüsse. Bis zu 251 Tage Vorlauf und 60 Tage Nachlauf. Erste und letzte Lücke begrenzen den Suchbereich. Brüche zählen gesperrte Übergänge zwischen belegten Schlüssen. Bei Dividenden zählt die zeitliche Abdeckung der Belege, einzelne Ausfälle können unentdeckt bleiben. Folgeereignisse sind Prüfaufträge, keine gebuchten Auszahlungen.\n\n| Titel | ISIN | Ab | Austritt ab | Vorlauf | Mitglied | Nachlauf | Kurslücken von/bis | Brüche | Dividenden offen | Abgang prüfen |\n|---|---|---|---|---:|---:|---:|---|---:|---|---|\n");
    for a in &k.liste {
        let bis = a.bis.filter(|d| *d <= ende);
        let Some(b) = Bedarf::neu(&k.tage, a.von, bis) else {
            continue;
        };
        let austritt = bis.map_or_else(|| "–".to_string(), |d| d.to_string());
        let folge = if bis.is_some() { a.folge } else { "–" };
        let _ = writeln!(
            text,
            "| {} | {} | {} | {austritt} |{} {folge} |",
            a.name,
            a.id,
            a.von,
            b.zeile(&a.id, h, Some(buch))
        );
    }
    if let Some(mut b) = Datum::lies(START).and_then(|d| Bedarf::neu(&k.tage, d, None)) {
        // EUNL ist nur Vergleichswert und 200-Tage-Trend, kein Rangteilnehmer.
        b.vorher = b
            .vorher
            .get(b.vorher.len().saturating_sub(200)..)
            .unwrap_or_default();
        let _ = writeln!(
            text,
            "| EUNL | {} | {START} | – |{} – |",
            k.etf,
            b.zeile(&k.etf, h, None)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rueckschau::ausstiegsvergleich::handelstage_ab;
    #[test]
    fn nachlauf_bei_austritt_und_getrennte_luecken() -> Result<(), String> {
        let tage = handelstage_ab(super::super::X, Datum::lies(START).ok_or("Tag")?)
            .take(350)
            .collect::<Vec<_>>();
        let b = Bedarf::neu(
            &tage,
            *tage.get(260).ok_or("Beginn")?,
            tage.get(280).copied(),
        )
        .ok_or("Bedarf")?;
        let id = Isin::neu("DE0007472060").map_err(|e| format!("{e:?}"))?;
        let zeile = b.zeile(&id, &Historie::default(), Some(&Buch::default()));
        assert!(zeile.starts_with(" 251 / 251 | 20 / 20 | 60 / 60 |"));
        assert!(zeile.contains("Beleg fehlt"));
        Ok(())
    }
}
