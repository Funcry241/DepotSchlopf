//! Jede Berechnung wird gegen genau ihre Quellen geprüft. Die gemeinsame
//! Nummer bleibt für ältere Browser erhalten und entscheidet über keinen Cache.
use super::zaehler::ALLE;
use super::{Baustein, Quellen, Speicher};

#[derive(Default)]
pub(super) struct Versionen {
    gesamt: u64,
    teile: [u64; ALLE.len()],
}

impl Speicher {
    pub(crate) fn version_fuer(&self, teil: Baustein) -> u64 {
        self.versionen
            .teile
            .get(teil as usize)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn version_gesamt(&self) -> u64 {
        self.versionen.gesamt
    }

    fn zaehle(&mut self, teil: Baustein) {
        if let Some(n) = self.versionen.teile.get_mut(teil as usize) {
            *n = n.saturating_add(1);
        }
    }

    fn verwerfe(&mut self, teil: Baustein) {
        use Baustein as B;
        self.zaehle(teil);
        match teil {
            B::Lage => self.lage = None,
            B::Front => self.front = None,
            B::Uebersicht => self.uebersicht = None,
            B::Echtstand => self.echtstand = None,
            B::Aufgaben => self.aufgaben = None,
            B::PanelGemeinsam => self.gemeinsam = None,
            B::PanelPapier => {
                self.papier.panel = None;
                self.papier.version = self.version_fuer(teil);
            }
            B::PanelEcht => {
                self.echt.panel = None;
                self.echt.version = self.version_fuer(teil);
            }
            B::InstrumentePapier => self.papier.instrumente = None,
            B::InstrumenteEcht => self.echt.instrumente = None,
            B::AuswertungPapier => self.papier.auswertung = None,
            B::AuswertungEcht => self.echt.auswertung = None,
            B::ChronikPapier => self.papier.chronik = None,
            B::ChronikEcht => self.echt.chronik = None,
        }
    }

    fn wechsel(&mut self) {
        self.zaehler.verworfen();
        self.versionen.gesamt = self.versionen.gesamt.saturating_add(1);
    }

    // Bei einer Nachprobe ist der frische Stand bereits eingesetzt.
    pub(crate) fn echt_erneuern(&mut self) {
        self.zaehle(Baustein::Echtstand);
        for teil in [
            Baustein::PanelEcht,
            Baustein::PanelGemeinsam,
            Baustein::Front,
        ] {
            self.verwerfe(teil);
        }
    }

    // Nur die abhängigen Anzeigen erneuern. Die Instrumente lesen bei
    // fehlender Bestätigung auch ohne neue Nummer selbst nach.
    pub(super) fn journal_nachlesen(&mut self, papier: bool, echt: bool) {
        use Baustein as B;
        self.verwerfe(B::Uebersicht);
        if papier {
            self.verwerfe(B::Lage);
            self.verwerfe(B::ChronikPapier);
            self.verwerfe(B::AuswertungPapier);
        }
        if echt {
            self.verwerfe(B::ChronikEcht);
            self.verwerfe(B::AuswertungEcht);
        }
    }

    pub(crate) fn uebersicht_erneuern(&mut self) {
        self.zaehle(Baustein::Aufgaben);
        self.verwerfe(Baustein::Uebersicht);
        self.wechsel();
    }

    pub(super) fn alle_erneuern(&mut self) {
        for teil in ALLE {
            self.verwerfe(teil);
        }
        self.wechsel();
    }

    pub(super) fn aktualisiere(
        &mut self,
        neu: Quellen,
        abgelaufen: bool,
        in_arbeit: bool,
        rueckblick_abgelaufen: bool,
    ) -> bool {
        use Baustein as B;
        let Some(alt) = self.quellen.replace(neu) else {
            self.alle_erneuern();
            return true;
        };
        if alt == neu && !abgelaufen && !in_arbeit && !rueckblick_abgelaufen {
            return false;
        }
        let minute = alt.minute != neu.minute;
        // Auch bei unveränderten Metadaten die periodische Vollprüfung des
        // Journal-Lesecaches nach fünf Minuten wieder erreichen.
        let vollpruefung = alt.minute.div_euclid(5) != neu.minute.div_euclid(5);
        let tag = alt.tag != neu.tag;
        let dateien = alt.papier != neu.papier;
        let journal = alt.journal != neu.journal;
        let halt = alt.halt != neu.halt;
        let betrieb = alt.betrieb != neu.betrieb;
        let praxis = alt.praxis != neu.praxis;
        let papier = dateien || journal || praxis || alt.abruf != neu.abruf || in_arbeit;
        let echt = alt.echt != neu.echt;
        // Ein echter Freigabebeleg bezieht sich auf den bestätigten Praxisnachweis.
        // Ein neuer Papier-Kontostand allein ändert diesen Nachweis nicht.
        let gebunden = self
            .echtstand
            .as_ref()
            .is_none_or(|s| s.status.zugeordnet || s.status.fehler);
        let echtstand = echt
            || halt
            || alt.freigaben != neu.freigaben
            || abgelaufen
            || (gebunden && (minute || praxis || betrieb || dateien || journal || in_arbeit));
        let uhr_lage = self.lage.as_ref().is_none_or(|l| l.zeitabhaengig());
        let front = echtstand || papier || halt || betrieb || (minute && neu.zeitplan);
        let aufgaben = front
            || minute
            || alt.ki != neu.ki
            || alt.dialog != neu.dialog
            || rueckblick_abgelaufen;
        for teil in ALLE {
            let betroffen = match teil {
                B::Lage => vollpruefung || dateien || journal || tag || (minute && uhr_lage),
                B::Front => front,
                B::Uebersicht => aufgaben || echt || journal,
                B::Echtstand => echtstand,
                B::Aufgaben => aufgaben,
                B::PanelPapier => papier || echt || halt || betrieb || minute,
                B::PanelEcht => echtstand || betrieb || (minute && gebunden),
                B::PanelGemeinsam => front || minute,
                B::InstrumentePapier => echt || journal || dateien || praxis || minute,
                // Das Stammjournal belegt auch den gemeinsamen KI-Kostenanteil.
                B::InstrumenteEcht => echt || journal || minute,
                B::ChronikPapier => vollpruefung || journal || praxis || dateien,
                B::ChronikEcht => vollpruefung || echt,
                B::AuswertungPapier => journal || dateien || minute,
                B::AuswertungEcht => echt || minute,
            };
            if betroffen {
                self.verwerfe(teil);
            }
        }
        self.wechsel();
        aufgaben
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Dienst, lesen};
    use super::*;
    use crate::werkbank::{Anlass, Art, Auftrag, Frueher};
    use depot_kern::{Cent, Zeitpunkt};

    fn testdienst() -> Result<Dienst, String> {
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        Ok(Dienst::neu(
            wurzel,
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        ))
    }

    #[test]
    fn auftrag_mit_fortschritt_erneuert_instrumente_nur_einmal_pro_minute() -> Result<(), String> {
        use Baustein as B;
        let d = testdienst()?;
        let start = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        d.sperre().laufend = Some(Auftrag {
            nr: 1,
            kennung: "test".into(),
            art: Art::Kurse,
            anlass: Anlass::Hand,
            start,
            ende: None,
            erfolg: None,
            protokoll: Vec::new(),
            hinweis: None,
            frueher: Frueher::Nein,
            update_pause: None,
            kursbeleg: None,
        });
        let versionen = |zeit| {
            let s = lesen(&d, zeit);
            [
                B::InstrumentePapier,
                B::InstrumenteEcht,
                B::Front,
                B::ChronikPapier,
            ]
            .map(|b| s.version_fuer(b))
        };
        let vorher = versionen(start);
        for sek in 1..=60 {
            if sek == 30 {
                d.sperre()
                    .laufend
                    .as_mut()
                    .ok_or("Auftrag")?
                    .protokoll
                    .push("Fortschritt".into());
            }
            let jetzt =
                Zeitpunkt::aus_sekunden(start.sekunden().saturating_add(sek)).ok_or("Zeit")?;
            let [papier_alt, echt_alt, front_alt, chronik_alt] = vorher;
            let minute = u64::from(sek == 60);
            let [papier, echt, front, chronik] = versionen(jetzt);
            assert_eq!(
                (papier, echt, chronik),
                (
                    papier_alt.saturating_add(minute),
                    echt_alt.saturating_add(minute),
                    chronik_alt
                )
            );
            if sek < 60 {
                assert_eq!(front, front_alt.saturating_add(u64::from(sek >= 30)));
            }
        }
        std::fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn papierbetrag_aendert_keinen_echtbaustein() -> Result<(), String> {
        use Baustein as B;
        let d = testdienst()?;
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        let konto = "DU12345";
        std::fs::write(
            d.wurzel
                .join("daten")
                .join(depot_kern::ibkr_papier::KONTO_DATEI),
            konto,
        )
        .map_err(|e| e.to_string())?;
        let lesen_mit_betrag = |betrag| {
            depot_journal::ibkr_abruf::vermerken(&d.wurzel, konto, Some((jetzt, Cent(betrag))))
                .map_err(|e| e.to_string())?;
            let s = lesen(&d, jetzt);
            Ok::<_, String>((
                s.version_fuer(B::PanelPapier),
                [
                    B::Echtstand,
                    B::PanelEcht,
                    B::InstrumenteEcht,
                    B::ChronikEcht,
                    B::AuswertungEcht,
                ]
                .map(|b| s.version_fuer(b)),
            ))
        };
        let (p, e) = lesen_mit_betrag(123)?;
        let (neu, echt) = lesen_mit_betrag(456)?;
        assert_ne!(p, neu);
        assert_eq!(e, echt);
        std::fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn haltgeneration_ist_eigene_haltquelle() -> Result<(), String> {
        use Baustein as B;
        let d = testdienst()?;
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        let versionen = || {
            let s = lesen(&d, jetzt);
            [
                B::Front,
                B::Echtstand,
                B::Aufgaben,
                B::Uebersicht,
                B::PanelGemeinsam,
                B::PanelPapier,
                B::PanelEcht,
                B::InstrumentePapier,
                B::InstrumenteEcht,
            ]
            .map(|b| s.version_fuer(b))
        };
        let vorher = versionen();
        std::fs::write(d.wurzel.join("daten/halt-generation.txt"), "42\n")
            .map_err(|e| e.to_string())?;
        let neu = versionen();
        for (i, (a, b)) in vorher.into_iter().zip(neu).enumerate() {
            assert_eq!(b, a.saturating_add(u64::from(i < 7)));
        }
        assert_eq!(versionen(), neu);
        std::fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn rueckblick_und_quellenwechsel_verwerfen_aufgaben_nur_einmal() {
        use Baustein as B;
        for minute in [0, 1] {
            let basis = Quellen::default();
            let mut s = Speicher::default();
            s.aktualisiere(basis, false, false, false);
            s.uebersicht = Some("Alter Rückblick".into());
            let neu = Quellen { minute, ..basis };
            assert!(s.aktualisiere(neu, false, false, true));
            assert_eq!(s.version_fuer(B::Aufgaben), 2);
            assert_eq!(s.version_fuer(B::Uebersicht), 2);
            assert!(s.uebersicht.is_none());
            assert!(!s.aktualisiere(neu, false, false, false));
        }
    }

    #[test]
    fn freigabe_frist_und_halt_erneuern_abhaengige_staende() {
        use Baustein as B;
        let basis = Quellen::default();
        for (quelle, frist) in [
            (Quellen { halt: 1, ..basis }, false),
            (Quellen { echt: 1, ..basis }, false),
            (
                Quellen {
                    freigaben: 1,
                    ..basis
                },
                false,
            ),
            (basis, true),
        ] {
            let mut s = Speicher::default();
            s.aktualisiere(basis, false, false, false);
            assert!(s.aktualisiere(quelle, frist, false, false));
            for b in [
                B::Echtstand,
                B::Front,
                B::PanelEcht,
                B::Aufgaben,
                B::Uebersicht,
            ] {
                assert_eq!(s.version_fuer(b), 2, "{b:?}");
            }
            assert_eq!(s.version_fuer(B::ChronikPapier), 1);
        }
    }
}
