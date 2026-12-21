//! Zeitlich getrennter Vergleich der Stärke |z| mit dem Mittel der Ereignisart.
use super::{Bericht, Ergebnis, Quellenstand, Stand, Wert, Zeitpunkt, tabelle_mit_schritt};
use std::collections::BTreeMap;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Fehlervergleich {
    pub tage: u8,
    pub normiert: usize,
    pub paare: usize,
    pub quelle: u128,
    pub art: u128,
    quadrate: Option<(u128, u128)>,
}

impl Fehlervergleich {
    pub fn mittel(&self) -> Option<(u128, u128)> {
        let n = u128::try_from(self.paare).ok()?;
        Some((self.quelle.checked_div(n)?, self.art.checked_div(n)?))
    }

    pub fn quadratisches_mittel(&self) -> Option<(u128, u128)> {
        let n = u128::try_from(self.paare).ok()?;
        let (q, a) = self.quadrate?;
        Some((q.checked_div(n)?, a.checked_div(n)?))
    }

    fn zaehle(&mut self, ist: u64, paar: Option<(u64, u64)>) {
        self.normiert = self.normiert.saturating_add(1);
        if let Some((quelle, art)) = paar {
            let bisher = if self.paare == 0 {
                Some((0_u128, 0_u128))
            } else {
                self.quadrate
            };
            self.quadrate = bisher.and_then(|(q, a)| {
                Some((
                    q.checked_add(u128::from(quelle.abs_diff(ist)).checked_pow(2)?)?,
                    a.checked_add(u128::from(art.abs_diff(ist)).checked_pow(2)?)?,
                ))
            });
            self.paare = self.paare.saturating_add(1);
            self.quelle = self.quelle.saturating_add(u128::from(quelle.abs_diff(ist)));
            self.art = self.art.saturating_add(u128::from(art.abs_diff(ist)));
        }
    }
}

#[derive(Debug)]
pub struct Gegenprobe {
    pub schnitt: Zeitpunkt,
    pub fehler: Vec<Fehlervergleich>,
}

/// Der Stichtag liegt 60 Kalendertage vor dem Bericht. Das Training wird
/// mit dem damaligen Abrufstand neu berechnet, auch für die Zuordnung.
pub fn pruefe_spaeter<E>(
    stand: &Stand,
    werte: &[Wert],
    jetzt: Zeitpunkt,
    bericht: &Bericht,
    fortschritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<Option<Gegenprobe>, E> {
    let Some(schnitt) = jetzt
        .frankfurt_tag()
        .and_then(|d| d.plus_tage(-60))
        .and_then(|d| Zeitpunkt::frankfurt(d, 23, 59, 59))
    else {
        return Ok(None);
    };
    if !bericht.zeilen.iter().any(|z| z.anker <= schnitt) {
        return Ok(None);
    }
    let damals = tabelle_mit_schritt(stand, werte, schnitt, fortschritt)?;
    let train = damals.quellenvergleich(schnitt);
    Ok(Some(vergleiche(schnitt, &train, bericht)))
}

fn vergleiche(schnitt: Zeitpunkt, train: &[Quellenstand], bericht: &Bericht) -> Gegenprobe {
    let schaetzer: BTreeMap<_, _> = train
        .iter()
        .filter_map(|q| {
            Some((
                (q.handelstage, q.art, q.quelle.as_str()),
                (q.gewicht_millionstel?, q.artmittel_millionstel?),
            ))
        })
        .collect();
    let mut fehler = Vec::new();
    for tage in [1, 5, 20] {
        let mut f = Fehlervergleich {
            tage,
            ..Fehlervergleich::default()
        };
        for z in bericht
            .zeilen
            .iter()
            .filter(|z| z.abruf > schnitt && z.anker > schnitt)
        {
            let Some(folge) = z.folgen.iter().find(|a| a.handelstage == tage) else {
                continue;
            };
            if !matches!(folge.ergebnis,Ergebnis::Aufgeloest(m) if m.belegt_ab>schnitt) {
                continue;
            }
            if let Some((_, Some(ist))) = Quellenstand::neu(z, tage).zaehle(z, folge) {
                f.zaehle(
                    ist,
                    schaetzer.get(&(tage, z.art, z.quelle.as_str())).copied(),
                );
            }
        }
        fehler.push(f);
    }
    Gegenprobe { schnitt, fehler }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gleiche_faelle_fuer_beide_schaetzungen() {
        let mut f = Fehlervergleich::default();
        f.zaehle(991, None);
        assert_eq!(f.mittel(), None);
        f.zaehle(100, Some((70, 150)));
        f.zaehle(110, Some((120, 100)));
        assert_eq!((f.normiert, f.paare), (3, 2));
        assert_eq!(f.mittel(), Some((20, 30)));
        assert_eq!(f.quadratisches_mittel(), Some((500, 1300)));
        f.zaehle(0, Some((u64::MAX, u64::MAX)));
        f.zaehle(0, Some((u64::MAX, u64::MAX)));
        assert_eq!(f.quadratisches_mittel(), None);
    }
}
