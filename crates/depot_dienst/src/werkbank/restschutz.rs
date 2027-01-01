//! Der Sekundentakt beobachtet die Frist auch bei belegtem Arbeiter.
//! Der Dienst liest nur. Ein Start zählt erst nach erfolgreichem Prozessstart.
use super::{Art, Dienst, Zeitpunkt, Zustand};
use depot_journal::{
    bereich::{Bereich, Echt},
    bereichshalt,
    echtversand::offene_absichten,
};
use depot_kern::messlatte::ibkr;

#[derive(Debug, Default)]
pub(super) struct Restschutz {
    probe: Option<Zeitpunkt>,
    absicht: Option<u64>,
    faellig: Option<Zeitpunkt>,
    letzter_start: Option<Zeitpunkt>,
    fehler_seit: Option<Zeitpunkt>,
    fehler: u32,
    halt: bool,
    warnung: Option<&'static str>,
    letzter_startfehler: Option<Zeitpunkt>,
    grund: Option<&'static str>,
}

impl Zustand {
    pub(crate) fn restwarnung(&self) -> Option<&'static str> {
        self.restschutz.warnung
    }
}
impl Restschutz {
    pub(super) fn wecken(&mut self) {
        self.probe = None;
    }

    pub(super) fn warten(&self, t: Zeitpunkt) -> bool {
        self.grund.is_some()
            || (self.absicht.is_some()
                && (self.faellig.is_none()
                    || self
                        .letzter_startfehler
                        .and_then(|seit| t.sekunden_seit(seit))
                        .is_some_and(|s| s < self.abstand())))
    }
    pub(super) fn startfehler(&mut self, t: Zeitpunkt) {
        self.letzter_startfehler = Some(t);
        self.beendet(t, false);
    }

    fn abstand(&self) -> i64 {
        ibkr::restschutz_abstand_s(self.fehler)
    }

    fn beobachte(&mut self, jetzt: Zeitpunkt, nr: u64, halt: bool) {
        if self.absicht != Some(nr) {
            *self = Self {
                absicht: Some(nr),
                probe: Some(jetzt),
                ..Self::default()
            };
        }
        let wecken = halt && !self.halt || self.grund.is_some();
        self.grund = None;
        self.halt = halt;
        if wecken {
            self.letzter_startfehler = None;
        }
        if wecken || self.letzter_start.is_none() {
            self.faellig.get_or_insert(jetzt);
        } else if let Some(start) = self.letzter_start
            && jetzt
                .sekunden_seit(start)
                .is_none_or(|s| s >= self.abstand())
        {
            let abstand = self.abstand();
            self.faellig.get_or_insert_with(|| {
                start
                    .sekunden()
                    .checked_add(abstand)
                    .and_then(Zeitpunkt::aus_sekunden)
                    .unwrap_or(jetzt)
                    .min(jetzt)
            });
        }
    }

    pub(super) fn gestartet(&mut self, t: Zeitpunkt) {
        self.faellig = None;
        self.letzter_startfehler = None;
        self.warnung = self.meldung(t);
        self.letzter_start = Some(t);
    }

    pub(super) fn beendet(&mut self, t: Zeitpunkt, ok: bool) {
        if ok {
            self.fehler = 0;
            self.fehler_seit = None;
        } else {
            self.fehler = self.fehler.saturating_add(1);
            self.fehler_seit.get_or_insert(t);
        }
        self.probe = None;
    }

    fn meldung(&self, t: Zeitpunkt) -> Option<&'static str> {
        if self.grund.is_some() {
            return self.grund;
        }
        if self
            .faellig
            .and_then(|seit| t.sekunden_seit(seit))
            .is_some_and(|s| s >= ibkr::RESTSCHUTZ_FRIST_S)
        {
            return Some("Schutzlauf überfällig. Offenen Kauf im Broker prüfen.");
        }
        if self.fehler >= ibkr::RESTSCHUTZ_WARNUNG_FEHLER
            || self
                .fehler_seit
                .and_then(|seit| t.sekunden_seit(seit))
                .is_some_and(|s| s >= ibkr::RESTSCHUTZ_WARNUNG_S)
        {
            return Some("Echtauftrag ungeklärt. Kaufrest, Bestand und Gebühren im Broker prüfen.");
        }
        None
    }
}

impl Dienst {
    fn reststand(&self) -> Result<Option<(u64, bool)>, &'static str> {
        let daten = self.wurzel.join("daten");
        let Some(b) = Bereich::<Echt>::laden(&daten)
            .map_err(|_| "Echtkonto nicht lesbar. Zuordnung prüfen.")?
        else {
            return Ok(None);
        };
        if !b
            .leseautomatik()
            .map_err(|_| "Leseautomatik nicht prüfbar. Echtkonto prüfen.")?
        {
            return Ok(None);
        }
        let offen = offene_absichten(&b)
            .map_err(|_| "Echtjournal nicht lesbar. Offene Käufe im Broker prüfen.")?;
        let a = match offen.as_slice() {
            [] => return Ok(None),
            [(a, _)] => a,
            _ => return Err("Mehrere offene Echtaufträge. Zuordnung prüfen."),
        };
        let halt = bereichshalt::nothalt_aktiv(&daten)
            .and_then(|h| {
                if h {
                    Ok(true)
                } else {
                    bereichshalt::ist_bereichshalt(&daten, b.daten())
                }
            })
            .map_err(|_| "Echtgeldhalt nicht lesbar. Kaufrest prüfen.")?;
        Ok(Some((a.nr(), halt)))
    }

    pub(super) fn resttakt(&self, z: &mut Zustand, t: Zeitpunkt) {
        let s = &mut z.restschutz;
        let laeuft = z
            .laufend
            .as_ref()
            .is_some_and(|a| matches!(a.art, Art::IbkrEchthandel | Art::IbkrEchtWiederanlauf));
        if z.zeitplan.an
            && !laeuft
            && s.probe.and_then(|p| t.sekunden_seit(p)).is_none_or(|d| {
                d >= if s.absicht.is_some() || s.grund.is_some() {
                    10
                } else {
                    60
                }
            })
        {
            match self.reststand() {
                Ok(Some((nr, halt))) => s.beobachte(t, nr, halt),
                Ok(None) => *s = Restschutz::default(),
                Err(grund) => s.grund = Some(grund),
            }
            s.probe = Some(t);
        }
        s.warnung = if z.laufend.as_ref().is_some_and(|a| {
            a.art == Art::IbkrEchtWiederanlauf
                && t.sekunden_seit(a.start)
                    .is_some_and(|sek| sek >= ibkr::RESTSCHUTZ_FRIST_S)
        }) {
            Some("Schutzlauf seit fünf Minuten ohne Abschluss. Offenen Kauf im Broker prüfen.")
        } else {
            s.meldung(t)
        };
        if s.faellig.is_some() && s.grund.is_none() && !laeuft {
            z.letzter_handelsblick = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn faelligkeit_zaehlt_bis_zum_echten_start() -> Result<(), String> {
        let mut s = Restschutz::default();
        let t = |sek| Zeitpunkt::aus_sekunden(sek).ok_or("Zeit");
        s.beobachte(t(1000)?, 1, false);
        s.beobachte(t(1299)?, 1, false);
        assert!(s.meldung(t(1299)?).is_none());
        assert!(
            s.meldung(t(1300)?)
                .is_some_and(|m| m.contains("überfällig"))
        );
        s.gestartet(t(1301)?);
        assert!(s.meldung(t(1301)?).is_none());
        s.beendet(t(1302)?, true);
        s.beobachte(t(1303)?, 1, true);
        assert_eq!(s.faellig, Some(t(1303)?));
        Ok(())
    }
    #[test]
    fn ausfaelle_warten_und_melden_halt_weckt_sofort() -> Result<(), String> {
        let mut s = Restschutz::default();
        let t = |sek| Zeitpunkt::aus_sekunden(sek).ok_or("Zeit");
        s.beobachte(t(1000)?, 7, false);
        for (start, warte) in [(1000, 60), (1060, 120), (1180, 240)] {
            s.gestartet(t(start)?);
            s.beendet(t(start)?, false);
            assert_eq!(s.abstand(), warte);
            assert_eq!(s.meldung(t(start)?).is_some(), start == 1180);
            s.beobachte(t(start.saturating_add(warte).saturating_sub(1))?, 7, false);
            assert!(s.faellig.is_none());
            s.beobachte(t(start.saturating_add(warte))?, 7, false);
            assert!(s.faellig.is_some());
        }
        s.gestartet(t(1420)?);
        s.beendet(t(1421)?, false);
        s.beobachte(t(1422)?, 7, true);
        assert_eq!(s.faellig, Some(t(1422)?));
        s.gestartet(t(1422)?);
        s.beendet(t(1423)?, true);
        assert!(s.meldung(t(1424)?).is_none());
        s.beendet(t(1425)?, false);
        assert!(s.meldung(t(2324)?).is_none());
        assert!(s.meldung(t(2325)?).is_some());
        Ok(())
    }
}
