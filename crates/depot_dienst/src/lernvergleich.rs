//! S4: dieselbe vor Börsenschluss eingefrorene Tagesfrage in drei Fassungen.
//! Der Aufrufer stellt ein einziges lokales Modell im bestehenden Abendfenster.
//! Kein freier Text aus einem Vorschlag darf den Auftrag überschreiben.
use depot_kern::{Boerse, Datum, Zeitpunkt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lernteil {
    Bestand,
    Termine,
    Gewinnwarnungen,
}

impl Lernteil {
    fn text(self) -> &'static str {
        match self {
            Self::Bestand => "",
            Self::Termine => {
                "Unterscheide bevorstehende Termine von bereits veröffentlichten Ergebnissen. Nenne fehlende Zeitangaben."
            }
            Self::Gewinnwarnungen => {
                "Prüfe bei einer Gewinnwarnung, ob die neue Prognose von der bisher bekannten abweicht. Kennzeichne fehlende Vergleichsdaten."
            }
        }
    }
}

pub struct Tagesfrage<'a> {
    tag: Datum,
    kern: &'a str,
    schutz: &'a str,
    lage: &'a str,
    modell: &'a str,
    schluss: Zeitpunkt,
}

impl std::fmt::Debug for Tagesfrage<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tagesfrage")
            .field("tag", &self.tag)
            .finish_non_exhaustive()
    }
}

impl<'a> Tagesfrage<'a> {
    pub fn einfrieren(
        zeit: Zeitpunkt,
        kern: &'a str,
        schutz: &'a str,
        lage: &'a str,
        modell: &'a str,
    ) -> Option<Self> {
        let tag = zeit.frankfurt_tag()?;
        if !Boerse::Xetra.handelstag(tag)
            || zeit >= Boerse::Xetra.schluss(tag)?
            || [kern, schutz, lage, modell]
                .iter()
                .any(|s| s.trim().is_empty())
        {
            return None;
        }
        let schluss = Boerse::ALLE
            .into_iter()
            .filter(|b| b.handelstag(tag))
            .map(|b| b.schluss(tag))
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            .max()?;
        Some(Self {
            tag,
            kern,
            schutz,
            lage,
            modell,
            schluss,
        })
    }

    /// Vor dem ersten Aufruf speichern. Die Feldlängen trennen auch Freitext
    /// mit Zeilenumbrüchen eindeutig. Keine Frage im Diagnoseprotokoll.
    pub fn abdruck(&self) -> String {
        let mut hash = depot_kern::abdruck::Sha256Abdruck::default();
        for feld in [
            "S4-v1",
            &self.tag.to_string(),
            self.modell,
            self.kern,
            self.schutz,
            self.lage,
            Lernteil::Bestand.text(),
            Lernteil::Termine.text(),
            Lernteil::Gewinnwarnungen.text(),
        ] {
            hash.abschnitt(format!("{}:", feld.len()).as_bytes());
            hash.abschnitt(feld.as_bytes());
        }
        hash.abschliessen()
    }

    /// Die drei Aufrufe liefern nur als vollständige Gruppe einen Vergleich.
    /// Bei Abbruch oder Modellwechsel gibt es keinen verwertbaren Entscheidungstag.
    pub fn abends<T>(
        self,
        erwartet: &str,
        mut uhr: impl FnMut() -> Option<Zeitpunkt>,
        mut lokal: impl FnMut(&str, &str, &str) -> Option<(String, T)>,
    ) -> Option<[(Lernteil, T); 3]> {
        if self.abdruck() != erwartet {
            return None;
        }
        let mut letzte = self.schluss;
        let mut pruefe = || {
            let jetzt = uhr()?;
            if jetzt <= self.schluss || jetzt < letzte || jetzt.frankfurt_tag() != Some(self.tag) {
                return None;
            }
            letzte = jetzt;
            Some(())
        };
        let mut aufruf = |teil: Lernteil| {
            pruefe()?;
            let text = format!(
                "{}\n\nLernteil\n{}\n\n{}",
                self.kern,
                teil.text(),
                self.schutz
            );
            let (kennung, antwort) = lokal(self.modell, &text, self.lage)?;
            pruefe()?;
            (kennung == self.modell).then_some((teil, antwort))
        };
        Some([
            aufruf(Lernteil::Bestand)?,
            aufruf(Lernteil::Termine)?,
            aufruf(Lernteil::Gewinnwarnungen)?,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frage() -> Option<Tagesfrage<'static>> {
        Tagesfrage::einfrieren(
            Zeitpunkt::lies("2026-03-02T14:00:00Z")?,
            "Kern",
            "Schutz",
            "Geheime Lage",
            "Lokal",
        )
    }

    #[test]
    fn gleicher_kern_und_schutz_nur_abends() -> Result<(), String> {
        let frueh = Zeitpunkt::lies("2026-03-02T17:00:00Z").ok_or("Tag")?;
        let abend = Zeitpunkt::lies("2026-03-02T21:15:00Z").ok_or("Abend")?;
        let mut zahl = 0_u8;
        let mut lokal = |modell: &str, text: &str, lage: &str| {
            zahl = zahl.saturating_add(1);
            assert!(text.starts_with("Kern\n\nLernteil\n"));
            assert!(text.ends_with("\n\nSchutz"));
            assert_eq!(lage, "Geheime Lage");
            Some((modell.to_owned(), text.to_owned()))
        };
        let vorher = frage().ok_or("Frage")?;
        assert!(!format!("{vorher:?}").contains("Geheime"));
        let fest = vorher.abdruck();
        assert!(vorher.abends(&fest, || Some(frueh), &mut lokal).is_none());
        let [amt, eins, zwei] = frage()
            .ok_or("Frage")?
            .abends(&fest, || Some(abend), lokal)
            .ok_or("Vergleich")?;
        assert_eq!(zahl, 3);
        assert_ne!(amt.1, eins.1);
        assert_ne!(eins.1, zwei.1);
        assert!(
            frage()
                .ok_or("Frage")?
                .abends(
                    &fest,
                    || Some(abend),
                    |_, _, _| Some(("Anderes".into(), ()))
                )
                .is_none()
        );
        Ok(())
    }

    #[test]
    fn abbruch_bei_neuem_tag_oder_veraenderter_lage() -> Result<(), String> {
        let abend = Zeitpunkt::lies("2026-03-02T21:15:00Z").ok_or("Abend")?;
        let morgen = Zeitpunkt::lies("2026-03-02T23:00:00Z").ok_or("Morgen")?;
        let fest = frage().ok_or("Frage")?.abdruck();
        let mut anders = frage().ok_or("Frage")?;
        anders.lage = "Nachträglicher Bericht";
        let mut anzahl = 0_u8;
        let mut lokal = |modell: &str, _: &str, _: &str| {
            anzahl = anzahl.saturating_add(1);
            Some((modell.to_owned(), ()))
        };
        assert!(anders.abends(&fest, || Some(abend), &mut lokal).is_none());
        let mut zeit = [abend, abend, abend, morgen].into_iter();
        assert!(
            frage()
                .ok_or("Frage")?
                .abends(&fest, || zeit.next(), lokal)
                .is_none()
        );
        assert_eq!(anzahl, 2);
        Ok(())
    }
}
