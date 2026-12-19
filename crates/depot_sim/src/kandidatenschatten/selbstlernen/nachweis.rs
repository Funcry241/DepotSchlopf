//! Ein unabhängiger Prüfstand je Quelle bzw. Kaufanlass. Nur vor dem Ergebnis
//! festgehaltene Abweichungen von der bisherigen Kaufentscheidung zählen zur Probe.

use depot_kern::Datum;

const TRAINING: usize = 8;
const PROBE: usize = 12;
const FRISCHE_TAGE: i64 = 90;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Votum {
    Kaufen,
    Beobachten,
    Auslassen,
}

impl Votum {
    pub(super) fn kennung(self) -> &'static str {
        match self {
            Self::Kaufen => "Kauf",
            Self::Beobachten => "Schatten",
            Self::Auslassen => "Auslassen",
        }
    }

    pub(super) fn lies(s: &str) -> Option<Self> {
        [Self::Kaufen, Self::Beobachten, Self::Auslassen]
            .into_iter()
            .find(|v| v.kennung() == s)
    }
}

/// Differenz Auslassen minus Kauf. Ein positiver Wert spricht für das Auslassen.
#[derive(Clone, Copy, Debug)]
pub(super) struct Paar {
    pub bis: Datum,
    pub cent: i64,
    pub bp: i64,
    pub votum: Votum,
}

#[derive(Default, Debug)]
pub(super) struct Reihe {
    paare: Vec<Paar>,
    probenbeginn: usize,
    letzte_probe: Option<Datum>,
}

impl Reihe {
    /// Überlappungen zählen gruppenweit nur einmal, auch bei verschiedenen Töpfen
    /// oder Werten. Die früheste Entscheidung hat Vorrang, unabhängig vom Ergebnis.
    pub(super) fn freies_fenster(&self, tag: Datum) -> bool {
        self.paare.last().is_none_or(|vor| vor.bis < tag)
    }

    pub(super) fn belege(&mut self, tag: Datum, paar: Paar) {
        if self.freies_fenster(tag) {
            if self
                .paare
                .last()
                .is_some_and(|p| p.bis.plus_tage(FRISCHE_TAGE).is_none_or(|bis| bis < tag))
            {
                self.paare.clear();
                self.probenbeginn = 0;
                self.letzte_probe = None;
            }
            // Reguläre Käufe erneuern nur das Lernfenster. Für die Gegenprobe
            // zählt der Abstand vom letzten Prüfende zum nächsten Prüfstart.
            if paar.votum != Votum::Kaufen {
                if self
                    .letzte_probe
                    .is_some_and(|ende| ende.plus_tage(FRISCHE_TAGE).is_none_or(|bis| bis < tag))
                {
                    self.probenbeginn = self.paare.len();
                }
                self.letzte_probe = Some(paar.bis);
            }
            self.paare.push(paar);
        }
    }

    pub(super) fn entscheidung(&self, heute: Datum) -> Option<(Votum, String)> {
        let lernen: Vec<_> = self.paare.iter().rev().take(TRAINING).collect();
        let probe: Vec<_> = self
            .paare
            .get(self.probenbeginn..)?
            .iter()
            .rev()
            .filter(|p| p.votum != Votum::Kaufen)
            .take(PROBE)
            .collect();
        let frisch = |p: &&Paar| {
            p.bis
                .plus_tage(FRISCHE_TAGE)
                .is_some_and(|bis| bis >= heute)
        };
        let verluste = lernen.iter().filter(|p| p.bp > 0).count();
        let (lerncent, lernsumme) = bilanz(&lernen)?;
        let (cent, netto) = bilanz(&probe)?;
        let (zuletzt_cent, zuletzt_bp) = bilanz(probe.get(..3).unwrap_or(&probe))?;
        let treffer = probe.iter().filter(|p| p.bp > 0).count();
        let rest = cent.checked_sub(probe.iter().map(|p| i128::from(p.cent)).max().unwrap_or(0))?;
        let votum = if lernen.len() != TRAINING
            || !lernen.first().is_some_and(frisch)
            || verluste < 6
            || lerncent <= 0
            || lernsumme <= 0
        {
            Votum::Kaufen
        } else if probe.len() == PROBE
            && probe.first().is_some_and(frisch)
            && probe
                .iter()
                .find(|p| p.votum == Votum::Beobachten)
                .is_some_and(frisch)
            && treffer >= 10
            && cent > 0
            && rest > 0
            && zuletzt_cent > 0
            && zuletzt_bp > 0
            && vorsprung(&probe, netto)?
        {
            Votum::Auslassen
        } else {
            Votum::Beobachten
        };
        let belastung = if probe.len() == PROBE {
            format!(" Ohne besten Fall {rest:+} Cent.")
        } else {
            String::new()
        };
        let trend = if probe.len() >= 3 {
            format!(
                " Die letzten drei zusammen {zuletzt_cent:+} Cent ({zuletzt_bp:+} bp summiert)."
            )
        } else {
            String::new()
        };
        let grund = format!(
            "Lernfenster {}/{TRAINING}, davon {verluste} Verlustkäufe. Gegenprobe {}/{PROBE}, davon {treffer} besser. Vorteil des Auslassens in der Probe insgesamt {cent:+} Cent ({netto:+} bp summiert).{trend}{belastung}",
            lernen.len(),
            probe.len()
        );
        Some((votum, grund))
    }
}

/// Bei unterschiedlichen Einsätzen kann der Vergleich in Basispunkten
/// positiv ausfallen, obwohl das Auslassen Geld kostet. Beides zählt.
fn bilanz(paare: &[&Paar]) -> Option<(i128, i128)> {
    paare.iter().try_fold((0_i128, 0_i128), |(cent, bp), p| {
        Some((
            cent.checked_add(i128::from(p.cent))?,
            bp.checked_add(i128::from(p.bp))?,
        ))
    })
}

/// Mittelwert > drei geschätzte Standardfehler, ohne Gleitkomma oder Rundung
/// der Wurzel. Eine feste Entscheidungshürde, keine Garantie für künftige Erträge.
fn vorsprung(probe: &[&Paar], summe: i128) -> Option<bool> {
    if summe <= 0 {
        return Some(false);
    }
    let n = i128::try_from(probe.len()).ok()?;
    let quadrate = probe.iter().try_fold(0_i128, |s, p| {
        let bp = i128::from(p.bp);
        s.checked_add(bp.checked_mul(bp)?)
    })?;
    let s2 = summe.checked_mul(summe)?;
    let streuung = n.checked_mul(quadrate)?.checked_sub(s2)?;
    Some(s2.checked_mul(n.checked_sub(1)?)? > streuung.checked_mul(9)?)
}

#[cfg(test)]
mod einsatz_tests {
    use super::*;

    /// Die ersten 20 Entscheidungen folgen der jeweils vorher belegten Lage.
    fn lauf() -> Result<(Reihe, Datum), &'static str> {
        let mut tag = Datum::neu(2025, 1, 6).ok_or("Tag")?;
        let mut reihe = Reihe::default();
        for _ in 0..TRAINING.saturating_add(PROBE) {
            let votum = reihe.entscheidung(tag).ok_or("Votum")?.0;
            let bis = tag.plus_tage(7).ok_or("Ende")?;
            reihe.belege(
                tag,
                Paar {
                    bis,
                    cent: 75,
                    bp: 75,
                    votum,
                },
            );
            tag = tag.plus_tage(14).ok_or("Tag")?;
        }
        assert_eq!(reihe.entscheidung(tag).ok_or("Votum")?.0, Votum::Auslassen);
        Ok((reihe, tag))
    }

    #[test]
    fn positiv_in_bp_aber_zuletzt_geld_verloren() -> Result<(), &'static str> {
        // Zwei mal +75 Cent auf je 100 Euro und einmal −240 Cent auf 400 Euro.
        // Der letzte Dreiervergleich ergibt +90 bp, aber −90 Cent.
        let (mut reihe, tag) = lauf()?;
        let bis = tag.plus_tage(7).ok_or("Ende")?;
        reihe.belege(
            tag,
            Paar {
                bis,
                cent: -240,
                bp: -60,
                votum: Votum::Auslassen,
            },
        );
        let (votum, grund) = reihe
            .entscheidung(tag.plus_tage(14).ok_or("Tag")?)
            .ok_or("Votum")?;
        assert_eq!(votum, Votum::Beobachten, "{grund}");
        assert!(grund.contains("-90 Cent"), "{grund}");
        Ok(())
    }

    #[test]
    fn centvorteil_muss_ohne_besten_fall_bleiben() -> Result<(), &'static str> {
        let (mut reihe, tag) = lauf()?;
        // Zehn kleine Treffer zu 75 Cent und ein großer zu 900 Cent.
        // Der Gegenfall liegt vor dem jüngsten Lernfenster.
        reihe.paare.get_mut(TRAINING).ok_or("Treffer")?.cent = 900;
        let stelle = TRAINING.checked_add(1).ok_or("Stelle")?;
        for (cent, erwartet, rest) in [
            (-751, Votum::Beobachten, "-1"),
            (-750, Votum::Beobachten, "+0"),
            (-749, Votum::Auslassen, "+1"),
        ] {
            let gegenfall = reihe.paare.get_mut(stelle).ok_or("Gegenfall")?;
            gegenfall.cent = cent;
            gegenfall.bp = -50;
            let (votum, grund) = reihe.entscheidung(tag).ok_or("Votum")?;
            assert_eq!(votum, erwartet, "{grund}");
            assert!(
                grund.contains(&format!("Ohne besten Fall {rest} Cent")),
                "{grund}"
            );
        }
        Ok(())
    }

    #[test]
    fn nach_langer_pause_neu_lernen() -> Result<(), &'static str> {
        let (mut reihe, tag) = lauf()?;
        let mut tag = tag.plus_tage(365).ok_or("Pause")?;
        for _ in 0..TRAINING {
            let (votum, grund) = reihe.entscheidung(tag).ok_or("Votum")?;
            assert_eq!(votum, Votum::Kaufen, "{grund}");
            let bis = tag.plus_tage(7).ok_or("Ende")?;
            reihe.belege(
                tag,
                Paar {
                    bis,
                    cent: 75,
                    bp: 75,
                    votum,
                },
            );
            tag = tag.plus_tage(14).ok_or("Tag")?;
        }
        assert_eq!(reihe.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aufbau(proben: &[i64]) -> Result<(Reihe, Datum), String> {
        let mut r = Reihe::default();
        let mut tag = Datum::neu(2026, 1, 2).ok_or("Tag")?;
        for bp in std::iter::repeat_n(50, TRAINING).chain(proben.iter().copied()) {
            let votum = r.entscheidung(tag).ok_or("Votum")?.0;
            let bis = tag.plus_tage(1).ok_or("Folge")?;
            r.belege(
                tag,
                Paar {
                    bis,
                    cent: bp,
                    bp,
                    votum,
                },
            );
            tag = bis.plus_tage(1).ok_or("Folge")?;
        }
        Ok((r, tag))
    }

    #[test]
    fn ein_ausreisser_oder_negative_euros_trotz_treffern_genuegen_nicht() -> Result<(), String> {
        let (mut r, tag) = aufbau(&[50; PROBE])?;
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Auslassen);
        let erstes = r.paare.get_mut(TRAINING).ok_or("Erste Probe")?;
        erstes.cent = -1000;
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        let erstes = r.paare.get_mut(TRAINING).ok_or("Erste Probe")?;
        erstes.cent = 5000;
        erstes.bp = 5000;
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        Ok(())
    }

    #[test]
    fn kein_hochzaehlen_durch_zweiten_topf_und_keine_dauerfreigabe() -> Result<(), String> {
        let (mut r, tag) = aufbau(&[50; 11])?;
        let letztes = *r.paare.last().ok_or("Paar")?;
        r.belege(letztes.bis, letztes);
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        r.belege(
            tag,
            Paar {
                bis: tag,
                ..letztes
            },
        );
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Auslassen);
        let alt = tag.plus_tage(91).ok_or("Datum")?;
        assert_eq!(r.entscheidung(alt).ok_or("Votum")?.0, Votum::Kaufen);
        r.belege(
            alt,
            Paar {
                bis: alt,
                ..letztes
            },
        );
        assert_eq!(r.paare.len(), 1);
        Ok(())
    }

    #[test]
    fn ausschliesslich_ausgelassene_kaeufe_bestaetigen_sich_nicht_selbst() -> Result<(), String> {
        let (mut r, mut tag) = aufbau(&[50; PROBE])?;
        for _ in 0..PROBE {
            let votum = r.entscheidung(tag).ok_or("Votum")?.0;
            assert_eq!(votum, Votum::Auslassen);
            let bis = tag.plus_tage(1).ok_or("Folge")?;
            r.belege(
                tag,
                Paar {
                    bis,
                    cent: 50,
                    bp: 50,
                    votum,
                },
            );
            tag = bis.plus_tage(1).ok_or("Tag")?;
        }
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        Ok(())
    }

    #[test]
    fn alte_treffer_ohne_damaliges_votum_sind_keine_gegenprobe() -> Result<(), String> {
        let (mut r, tag) = aufbau(&[50; PROBE])?;
        for paar in &mut r.paare {
            paar.votum = Votum::Kaufen;
        }
        assert_eq!(r.entscheidung(tag).ok_or("Votum")?.0, Votum::Beobachten);
        Ok(())
    }

    #[test]
    fn ein_grosser_einsatz_traegt_nicht_die_ganze_probe() -> Result<(), String> {
        let (mut r, tag) = aufbau(&[50; PROBE])?;
        let mut probe = r.paare.iter_mut().skip(TRAINING);
        probe.next().ok_or("Erste Probe")?.cent = 600;
        let zweite = probe.next().ok_or("Zweite Probe")?;
        zweite.cent = -500;
        zweite.bp = -10;
        let (v, grund) = r.entscheidung(tag).ok_or("Votum")?;
        assert_eq!(v, Votum::Beobachten, "{grund}");
        assert!(grund.contains("Ohne besten Fall +0 Cent"), "{grund}");
        Ok(())
    }

    #[test]
    fn normale_kaeufe_halten_alte_gegenprobe_nicht_frisch() -> Result<(), String> {
        for (pause, erwartet) in [(90, Votum::Auslassen), (91, Votum::Beobachten)] {
            let (mut r, _) = aufbau(&[50; 11])?;
            let letzte = *r.paare.last().ok_or("Paar")?;
            let bruecke = letzte.bis.plus_tage(45).ok_or("Tag")?;
            r.belege(
                bruecke,
                Paar {
                    bis: bruecke,
                    votum: Votum::Kaufen,
                    ..letzte
                },
            );
            let mut tag = letzte.bis.plus_tage(pause).ok_or("Tag")?;
            for i in 1..=PROBE {
                r.belege(tag, Paar { bis: tag, ..letzte });
                tag = tag.plus_tage(1).ok_or("Tag")?;
                let (v, grund) = r.entscheidung(tag).ok_or("Votum")?;
                assert_eq!(
                    v,
                    if i == PROBE {
                        Votum::Auslassen
                    } else {
                        erwartet
                    },
                    "{grund}"
                );
            }
        }
        Ok(())
    }
}
