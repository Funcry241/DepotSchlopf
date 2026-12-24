//! Geld ist austauschbar. Zwei zulässige Verbrauchsfolgen begrenzen die Summe
//! über alle tatsächlichen Folgekäufe eines Topfs, auch bei Teilfüllungen.
use std::collections::BTreeSet;
use std::fmt::Write as _;

use super::{Zeitraum, datum, topf};
use depot_journal::{Art, Stand};
use depot_kern::{Cent, TopfId};
use depot_lage::ausfuehrung::Richtung;

struct Kasse {
    bar: Cent,
    erloese: Cent,
    rest_min: Cent,
    rest_max: Cent,
}

impl Kasse {
    fn neu(bar: Cent) -> Self {
        Self {
            bar,
            erloese: Cent::NULL,
            rest_min: Cent::NULL,
            rest_max: Cent::NULL,
        }
    }

    fn zugang(&mut self, wert: Cent, im_zeitraum: bool) -> Option<()> {
        self.bar = self.bar.checked_add(wert)?;
        if im_zeitraum {
            self.erloese = self.erloese.checked_add(wert)?;
            self.rest_min = self.rest_min.checked_add(wert)?;
            self.rest_max = self.rest_max.checked_add(wert)?;
        }
        Some(())
    }

    fn kauf(&mut self, wert: Cent) -> Option<()> {
        self.bar = self.bar.checked_sub(wert).filter(|b| *b >= Cent::NULL)?;
        self.rest_min = self.rest_min.checked_sub(wert)?.max(Cent::NULL);
        self.rest_max = self.rest_max.min(self.bar);
        Some(())
    }

    fn spanne(&self) -> Option<(Cent, Cent)> {
        Some((
            self.erloese.checked_sub(self.rest_max)?,
            self.erloese.checked_sub(self.rest_min)?,
        ))
    }
}

fn auszug(stand: &Stand, zeilen: &[(Art, String)], id: TopfId, zeit: Zeitraum) -> Option<String> {
    let verkaeufe: BTreeSet<_> = stand
        .auftraege()
        .iter()
        .filter(|a| {
            a.beleg.topf == id
                && a.beleg.richtung == Richtung::Verkauf
                && !a.zustand.offen()
                && datum(a)
                    .is_some_and(|(tag, gleich)| gleich && (zeit.von..=zeit.bis).contains(&tag))
        })
        .map(|a| a.beleg.nr)
        .collect();
    if verkaeufe.is_empty() {
        return Some("keine zugeordneten Verkäufe".into());
    }
    let mut k = Kasse::neu(stand.startgeld_je_topf(id)?);
    let mut folge = stand.ausfuehrungsfolge();
    for (art, text) in zeilen {
        if *art == Art::TopfUmbuchung {
            let (_, betrag) = text.split_once(';')?;
            let a = Cent(betrag.parse().ok()?);
            let delta = if id == TopfId::A {
                a
            } else {
                Cent::NULL.checked_sub(a)?
            };
            // Ein Abfluss kann Verkaufsgeld übertragen. Dann keine Zuordnung erzwingen.
            if delta < Cent::NULL && k.rest_max > Cent::NULL {
                return None;
            }
            k.zugang(delta, false)?;
        }
        if !matches!(art, Art::Zustand | Art::Stopp) {
            continue;
        }
        let (_, meldung) = crate::analyse::journal::ordermeldung(*art, text)?;
        let mut felder = meldung.split(';');
        let nr = felder.next()?.parse::<u64>().ok()?;
        if felder.next()? != "ausfuehrung" {
            continue;
        }
        let (b, f) = folge.next()?;
        if b.nr != nr {
            return None;
        }
        if b.topf != id {
            continue;
        }
        let wert = f.kurs.mal_stueck(f.stueck)?;
        match b.richtung {
            Richtung::Kauf => k.kauf(wert.checked_add(f.gebuehr)?)?,
            Richtung::Verkauf => k.zugang(
                wert.checked_sub(f.gebuehr).filter(|c| *c > Cent::NULL)?,
                verkaeufe.contains(&nr),
            )?,
        }
    }
    if folge.next().is_some() || stand.toepfe().get(&id)?.bargeld() != k.bar {
        return None;
    }
    let (min, max) = k.spanne()?;
    Some(format!(
        "{} Erlös · für Folgekäufe nötig {min}, höchstens {max}",
        k.erloese
    ))
}

pub(super) fn bericht(stand: &Stand, zeilen: &[(Art, String)], zeit: Zeitraum) -> String {
    let mut s = String::from(
        "\n### Tatsächliche Folgekäufe bis zum Export\n\nGebuchte Käufe je Topf einschließlich Gebühren. Die Spanne beschreibt den möglichen Anteil aus den Verkaufserlösen im Zeitraum. Keine Renditezuordnung.\n\n",
    );
    for id in [TopfId::A, TopfId::B] {
        let text = auszug(stand, zeilen, id, zeit).unwrap_or_else(|| "Zuordnung offen".into());
        let _ = writeln!(s, "- {} · {text}", topf(id));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folgekauf_nutzt_erloese_nur_einmal() -> Result<(), String> {
        let mut k = Kasse::neu(Cent(30_000));
        k.zugang(Cent(45_000), true).ok_or("Verkauf")?;
        k.zugang(Cent(25_000), true).ok_or("Verkauf")?;
        k.kauf(Cent(60_000)).ok_or("Kauf")?;
        assert_eq!(k.spanne(), Some((Cent(30_000), Cent(60_000))));
        k.kauf(Cent(40_000)).ok_or("Rest")?;
        assert_eq!(k.spanne(), Some((Cent(70_000), Cent(70_000))));
        Ok(())
    }
}
