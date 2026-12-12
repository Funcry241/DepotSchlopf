//! Deskriptive Stärke je Horizont. Alle Rechnungen bleiben im Papierbericht.
use super::{Datum, Ereignisart, Quellenstand};
use std::collections::BTreeMap;

const EINHEIT: u128 = 1_000_000;

pub(super) fn kalender(mut bis: Datum, von: Datum) -> BTreeMap<Datum, u128> {
    let mut aus = BTreeMap::new();
    let mut faktor = 1_000_000_000_000_u128;
    while bis >= von && faktor >= EINHEIT {
        aus.insert(bis, faktor / EINHEIT);
        if depot_kern::liste::handelstag(bis) {
            // 2^(-1/120), auf zwölf Nachkommastellen gerundet.
            faktor = faktor.saturating_mul(994_240_423_818) / 1_000_000_000_000;
        }
        let Some(vorher) = bis.plus_tage(-1) else {
            break;
        };
        bis = vorher;
    }
    aus
}

#[derive(Default, Clone, Copy)]
pub(super) struct Probe {
    masse: u128,
    summe: u128,
    quadrate: u128,
}

impl Probe {
    pub(super) fn fall(self, wert: u64, anteil: u128) -> Option<Self> {
        let x = u128::from(wert);
        self.plus(Self {
            masse: anteil,
            summe: x.checked_mul(anteil)?,
            quadrate: x.checked_mul(x)?.checked_mul(anteil)?,
        })
    }

    fn plus(self, andere: Self) -> Option<Self> {
        Some(Self {
            masse: self.masse.checked_add(andere.masse)?,
            summe: self.summe.checked_add(andere.summe)?,
            quadrate: self.quadrate.checked_add(andere.quadrate)?,
        })
    }

    fn mittel(self) -> Option<u128> {
        self.summe.checked_div(self.masse)
    }

    fn streusumme(self) -> Option<u128> {
        let m = self.mittel()?;
        self.quadrate
            .checked_sub(m.checked_mul(self.summe)?)?
            .checked_sub(m.checked_mul(self.summe.checked_rem(self.masse)?)?)
    }
}

struct Modell {
    innen: u128,
    zwischen: u128,
}

impl Modell {
    // Momentenschätzer bei verschiedenen Stichprobengrößen.
    fn aus(proben: &[Probe], alle: Probe) -> Option<Self> {
        let k = u128::try_from(proben.len()).ok()?;
        if k < 2 {
            return None;
        }
        let mut rest = 0_u128;
        let mut korrektur = 0_u128;
        for p in proben {
            rest = rest.checked_add(p.streusumme()?)?;
            korrektur =
                korrektur.checked_add(p.masse.checked_mul(p.masse)?.checked_div(alle.masse)?)?;
        }
        let innen = rest.checked_div(alle.masse.checked_sub(k.checked_mul(EINHEIT)?)?)?;
        let rauschen = innen.checked_mul(k.checked_sub(1)?)?.checked_mul(EINHEIT)?;
        let zwischen = alle
            .streusumme()?
            .saturating_sub(rest)
            .saturating_sub(rauschen)
            .checked_div(alle.masse.checked_sub(korrektur)?)?;
        Some(Self { innen, zwischen })
    }

    fn schaetze(&self, p: Probe, ziel: u128) -> Option<u128> {
        if self.zwischen == 0 {
            return Some(ziel);
        }
        let eigen = p.masse.checked_mul(self.zwischen)?;
        let gruppe = self.innen.checked_mul(EINHEIT)?;
        p.mittel()?
            .checked_mul(eigen)?
            .checked_add(ziel.checked_mul(gruppe)?)?
            .checked_div(eigen.checked_add(gruppe)?)
    }
}

fn gemeinsam(proben: &[Probe]) -> Option<(Probe, Option<Modell>)> {
    let alle = proben
        .iter()
        .copied()
        .try_fold(Probe::default(), Probe::plus)?;
    Some((alle, Modell::aus(proben, alle)))
}

pub(super) fn schaetze(zeilen: &mut [(Quellenstand, Option<Probe>)]) {
    let mut arten = BTreeMap::<Ereignisart, Vec<Probe>>::new();
    for (q, p) in zeilen.iter() {
        let Some(probe) = p else { return };
        if probe.masse > 0 {
            arten.entry(q.art).or_default().push(*probe);
        }
    }
    let mut gruppen = BTreeMap::new();
    for (art, proben) in arten {
        let Some(g) = gemeinsam(&proben) else { return };
        gruppen.insert(art, g);
    }
    let summen: Vec<_> = gruppen.values().map(|g| g.0).collect();
    let Some((alle, oberstufe)) = gemeinsam(&summen) else {
        return;
    };
    for (q, p) in zeilen {
        let Some((art, Some(modell))) = gruppen.get(&q.art) else {
            continue;
        };
        let Some(probe) = p.filter(|p| p.masse > 0) else {
            continue;
        };
        let ziel = match &oberstufe {
            Some(m) => alle.mittel().and_then(|gesamt| m.schaetze(*art, gesamt)),
            None => art.mittel(),
        };
        q.artmittel_millionstel = art.mittel().and_then(|x| u64::try_from(x).ok());
        q.gewicht_millionstel = ziel
            .and_then(|z| modell.schaetze(probe, z))
            .and_then(|x| u64::try_from(x).ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schaetzung_bleibt_zwischen_einzelwert_und_gruppenmittel() -> Result<(), &'static str> {
        let paar = |x, y| Probe::default().fall(x, EINHEIT)?.fall(y, EINHEIT);
        let a = paar(100, 200).ok_or("a")?;
        let b = paar(500, 600).ok_or("b")?;
        let (alle, modell) = gemeinsam(&[a, b]).ok_or("Gruppe")?;
        let m = modell.ok_or("Modell")?;
        let ziel = alle.mittel().ok_or("Mittel")?;
        assert_eq!(ziel, 350);
        assert!(m.schaetze(a, ziel).is_some_and(|x| (151..350).contains(&x)));
        assert!(m.schaetze(b, ziel).is_some_and(|x| (351..550).contains(&x)));
        assert!(Modell::aus(&[a], a).is_none());
        let (_, gleich) = gemeinsam(&[a, a]).ok_or("gleich")?;
        assert_eq!(gleich.ok_or("gleich")?.zwischen, 0);
        assert!(Probe::default().fall(u64::MAX, EINHEIT).is_none());
        Ok(())
    }

    #[test]
    fn halbwertszeit_ist_120_handelsstage() -> Result<(), &'static str> {
        let bis = Datum::neu(2026, 12, 10).ok_or("Datum")?;
        let mut von = bis;
        let mut n = 0;
        while n < 120 {
            n += usize::from(depot_kern::liste::handelstag(von));
            von = von.plus_tage(-1).ok_or("Tag")?;
        }
        let k = kalender(bis, von);
        assert_eq!(k.get(&bis), Some(&EINHEIT));
        assert!(k.get(&von).is_some_and(|x| x.abs_diff(500_000) <= 1));
        Ok(())
    }
}
