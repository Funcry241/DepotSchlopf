//! GPUSchlopf vergibt Speicher je Lauf und Rechenzeit je Schritt. Fehlt der Dienst,
//! bleibt `platz` leer und jeder Schritt läuft wie bisher.
use super::{
    auftrag::{GROSS_MIB, KLEIN_MIB},
    leitung::{Absage, Platz, kennung},
};
use depot_kern::modelle::{LOKAL_GROSS, LOKAL_KLEIN};
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Darunter lohnt kein Schritt, weil das Modell womöglich erst laden muss.
const MINDESTENS: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Gpu {
    platz: RefCell<Option<Platz>>,
    modell: Cell<u64>,
    offen: Cell<bool>,
    besitzer_ok: Cell<bool>,
    ohne_dienst: bool,
    zeit_ok: Cell<bool>,
    nachweis: Cell<Option<Duration>>,
    pause: Cell<Duration>,
}

fn grund(a: Absage, abgelehnt: &'static str, getrennt: &'static str) -> &'static str {
    match a {
        Absage::Pause(_) => "rechenzeit",
        Absage::Vorrang => "gpuvorrang",
        Absage::Belegt => "gpu",
        Absage::Fehlt | Absage::Verloren => getrennt,
        Absage::Ungueltig => abgelehnt,
    }
}

impl Gpu {
    /// Modellklasse und Gerätekennung der zugesagten Karte.
    pub fn anfragen(&mut self) -> Result<Option<(&'static str, String)>, &'static str> {
        let Some(heim) = std::env::var_os("LOCALAPPDATA") else {
            self.ohne_dienst = true;
            return Ok(None);
        };
        self.uebernehmen(Platz::anfragen(heim.as_ref(), &[GROSS_MIB, KLEIN_MIB]))
    }

    fn uebernehmen(
        &mut self,
        antwort: Result<Platz, Absage>,
    ) -> Result<Option<(&'static str, String)>, &'static str> {
        let platz = match antwort {
            Ok(p) => p,
            Err(Absage::Fehlt) => {
                self.ohne_dienst = true;
                return Ok(None);
            }
            Err(e) => return Err(grund(e, "leitungsplatz", "leitungsplatzzeit")),
        };
        let (klasse, digest) = if platz.wahl == 0 {
            ("gross", LOKAL_GROSS.1)
        } else {
            ("klein", LOKAL_KLEIN.1)
        };
        self.modell(digest)?;
        let karte = platz.karte.clone();
        self.platz = RefCell::new(Some(platz));
        Ok(Some((klasse, karte)))
    }

    /// Das tatsächlich verwendete Modell, auch nach einem Rückfall.
    pub fn modell(&self, digest: &str) -> Result<(), &'static str> {
        self.modell.set(kennung(digest).ok_or("modell")?);
        Ok(())
    }

    /// Arbeit ohne Rechenzeit, die nur mit GPUSchlopf getrennt vom Schritt läuft.
    pub fn vorab<T>(&self, arbeit: impl FnOnce() -> T) -> Option<T> {
        let mit_dienst = self.platz.borrow().is_some();
        mit_dienst.then(arbeit)
    }

    pub fn besitzer(&self, pid: Option<u32>) -> Result<(), &'static str> {
        match self.platz.borrow_mut().as_mut() {
            None => Ok(()),
            Some(p) => {
                // Ein zweiter Startversuch beginnt mit einem neuen Prozess.
                self.offen.set(false);
                self.besitzer_ok.set(false);
                self.zeit_ok.set(false);
                p.besitzer(pid.ok_or("installation")?)
                    .map_err(|e| grund(e, "leitungspid", "leitungspidzeit"))?;
                self.besitzer_ok.set(true);
                Ok(())
            }
        }
    }

    pub fn offen(&self) -> bool {
        self.offen.get()
    }

    /// Nach bestätigter Entladung steht auch ein abgebrochener Schritt still.
    pub fn entladen(&self) -> Result<(), &'static str> {
        if let Some(p) = self.platz.borrow_mut().as_mut()
            && self.offen.replace(false)
        {
            p.fertig()
                .map_err(|e| grund(e, "leitungsende", "leitungsendezeit"))?;
        }
        Ok(())
    }

    pub fn pause(&self) -> Duration {
        self.pause.get()
    }

    pub fn beleg(&self) -> String {
        match self.nachweis.get() {
            Some(d) => format!(
                " GPUSchlopf · anfragen, besitzer, rechnen, fertig bestätigt · Ollama-Antwort · {} ms gemessen.",
                d.as_millis()
            ),
            None if self.ohne_dienst => {
                " GPUSchlopf nicht erreichbar · lokaler Betrieb ohne Zusage.".into()
            }
            None if self.zeit_ok.get() => {
                " GPUSchlopf · Rechenzeit zugesagt, keine quittierte Analyse.".into()
            }
            None if self.besitzer_ok.get() => {
                " GPUSchlopf · Ollama angemeldet, noch keine Rechenzusage.".into()
            }
            None if self.platz.borrow().is_some() => {
                " GPUSchlopf · Speicher zugesagt, Ollama nicht angemeldet.".into()
            }
            None => String::new(),
        }
    }

    pub fn analyse<T>(
        &self,
        rest: Duration,
        rechnen: impl FnOnce(Duration) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        self.ausfuehren(rest, true, rechnen)
    }

    /// Führt einen Schritt höchstens für die gewährte Zeit aus.
    pub fn schritt<T>(
        &self,
        rest: Duration,
        rechnen: impl FnOnce(Duration) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        self.ausfuehren(rest, false, rechnen)
    }

    fn ausfuehren<T>(
        &self,
        rest: Duration,
        analyse: bool,
        rechnen: impl FnOnce(Duration) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let mut platz = self.platz.borrow_mut();
        let Some(p) = platz.as_mut() else {
            return rechnen(rest);
        };
        if !self.besitzer_ok.get() {
            return Err("leitungspid");
        }
        let minimum = rest.min(MINDESTENS);
        let zeit = p.rechnen(self.modell.get(), rest, minimum).map_err(|e| {
            if let Absage::Pause(d) = e {
                self.pause.set(self.pause.get().max(d));
            }
            grund(e, "leitungszeit", "leitungswarte")
        })?;
        if zeit.is_zero() || zeit > rest || zeit < minimum {
            let _ = p.fertig();
            return Err("leitungszeit");
        }
        self.zeit_ok.set(true);
        self.offen.set(true);
        let ergebnis = rechnen(zeit);
        // Bei Frist oder Abbruch kann Ollama noch rechnen. Dann bleibt der Schritt offen.
        if matches!(
            ergebnis,
            Ok(_) | Err("format" | "kontext" | "speicher" | "modell")
        ) {
            self.offen.set(false);
            // Eine Modellpflege, ein Abbruch oder eine verlorene Quittung ist kein Beleg.
            let quittung = p.fertig();
            if ergebnis.is_ok() {
                let dauer = quittung.map_err(|e| grund(e, "leitungsende", "leitungsendezeit"))?;
                if analyse {
                    self.nachweis.set(Some(dauer));
                }
            }
        }
        ergebnis
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Result as Io, Write};
    use std::sync::mpsc::{Receiver, Sender, channel};

    /// Antwortet nach Drehbuch und meldet jeden empfangenen Rahmen.
    struct Attrappe(std::vec::IntoIter<[u64; 8]>, Sender<Vec<u8>>);
    impl Write for Attrappe {
        fn write(&mut self, b: &[u8]) -> Io<usize> {
            let _ = self.1.send(b.to_vec());
            Ok(b.len())
        }
        fn flush(&mut self) -> Io<()> {
            Ok(())
        }
    }
    impl Read for Attrappe {
        fn read(&mut self, ziel: &mut [u8]) -> Io<usize> {
            let Some(r) = self.0.next() else {
                return Ok(0);
            };
            let b: Vec<u8> = r.into_iter().flat_map(u64::to_le_bytes).collect();
            b.as_slice().read(ziel)
        }
    }
    type Aufbau = (Gpu, Option<(&'static str, String)>, Receiver<Vec<u8>>);
    fn gpu(platz: [u64; 8], weitere: &[[u64; 8]]) -> Result<Aufbau, &'static str> {
        let (senden, rahmen) = channel();
        let mut skript = vec![[0, 4, 0, 0, 0, 0, 0, 0], platz];
        skript.extend(weitere);
        let mut g = Gpu::default();
        let zusage = g.uebernehmen(Platz::ueber(
            Attrappe(skript.into_iter(), senden),
            &[GROSS_MIB, KLEIN_MIB],
            0,
            0,
            0,
        ))?;
        Ok((g, zusage, rahmen))
    }
    const JA: [u64; 8] = [0; 8];
    const KLEIN: [u64; 8] = [0, 1, KLEIN_MIB, 1, 0x1234_5678_1234_1234, 7, 0, 0];

    #[test]
    fn zeit_wird_gekuerzt_und_abbruch_bleibt_offen() -> Result<(), &'static str> {
        let gewaehrt = [0, 40_000, 0, 0, 0, 0, 0, 0];
        let (g, zusage, rahmen) = gpu(
            KLEIN,
            &[JA, gewaehrt, JA, gewaehrt, JA, [3, 9000, 0, 0, 0, 0, 0, 0]],
        )?;
        assert_eq!(
            zusage,
            Some(("klein", "GPU-12345678-1234-1234-0000-000000000007".into()))
        );
        g.besitzer(Some(42))?;
        assert_eq!(g.vorab(|| 1), Some(1));
        let zeit = g.schritt(Duration::from_secs(92), Ok)?;
        assert_eq!((zeit, g.offen()), (Duration::from_secs(40), false));
        let aus: Result<(), _> = g.schritt(Duration::from_secs(92), |_| Err("frist"));
        assert_eq!((aus, g.offen()), (Err("frist"), true));
        g.entladen()?;
        assert!(!g.offen());
        let aus = g.schritt(Duration::from_secs(92), |_| Err::<(), _>("nie gestartet"));
        assert_eq!(aus, Err("rechenzeit"));
        assert_eq!(g.pause(), Duration::from_secs(9));
        assert!(!g.beleg().contains("fertig bestätigt"));
        let arten: Vec<_> = rahmen
            .try_iter()
            .filter_map(|b| b.first().copied())
            .collect();
        assert_eq!(arten, [0, 10, 11, 12, 13, 12, 13, 12]);
        Ok(())
    }

    #[test]
    fn fehlender_dienst_aendert_nichts_und_belegte_karte_wartet() -> Result<(), &'static str> {
        let mut g = Gpu::default();
        assert_eq!(g.uebernehmen(Err(Absage::Fehlt)), Ok(None));
        assert!(g.beleg().contains("ohne Zusage"));
        assert_eq!(g.vorab(|| 1), None);
        g.besitzer(None)?;
        assert_eq!(g.schritt(Duration::MAX, Ok), Ok(Duration::MAX));
        assert_eq!(gpu([2, 0, 0, 0, 0, 0, 0, 0], &[]).err(), Some("gpu"));
        // Der Dienst fällt mitten im Lauf aus.
        let (g, _, _) = gpu(KLEIN, &[JA])?;
        g.besitzer(Some(42))?;
        assert_eq!(g.schritt(Duration::MAX, Ok), Err("leitungswarte"));
        Ok(())
    }

    #[test]
    fn nur_quittierte_analyse_belegt_den_lauf() -> Result<(), &'static str> {
        let zeit = [0, 40_000, 0, 0, 0, 0, 0, 0];
        let quittung = [0, 1234, 0, 0, 0, 0, 0, 0];
        let (g, _, _) = gpu(KLEIN, &[JA, zeit, quittung, zeit, quittung])?;
        g.besitzer(Some(42))?;
        let rest = Duration::from_secs(270);
        g.schritt(rest, Ok)?;
        assert!(!g.beleg().contains("fertig bestätigt"));
        assert_eq!(g.analyse(rest, Ok)?, Duration::from_secs(40));
        assert!(g.beleg().contains("1234 ms"));
        let (g, _, _) = gpu(KLEIN, &[JA, zeit])?;
        g.besitzer(Some(42))?;
        assert_eq!(g.analyse(rest, Ok), Err("leitungsendezeit"));
        assert!(g.beleg().contains("keine quittierte Analyse"));
        let g = Gpu::default();
        g.analyse(rest, Ok)?;
        assert!(!g.beleg().contains("fertig bestätigt"));
        Ok(())
    }

    #[test]
    fn anmeldung_unterscheidet_ablehnung_und_abbruch() -> Result<(), &'static str> {
        for (antworten, fehler) in [(vec![[1; 8]], "leitungspid"), (vec![], "leitungspidzeit")] {
            let (g, _, rahmen) = gpu(KLEIN, &antworten)?;
            assert_eq!(g.besitzer(Some(42)), Err(fehler));
            assert_eq!(g.schritt(Duration::from_secs(92), Ok), Err("leitungspid"));
            assert!(g.beleg().contains("Speicher zugesagt"));
            assert!(super::super::fehlertext(fehler).contains("Anmeldung des Ollama-Prozesses"));
            assert_eq!(
                rahmen
                    .try_iter()
                    .filter_map(|b| b.first().copied())
                    .collect::<Vec<_>>(),
                [0, 10, 11]
            );
            assert!(!g.beleg().contains("fertig bestätigt"));
        }
        Ok(())
    }

    #[test]
    fn falsche_auswahl_und_zeit_abweisen() -> Result<(), &'static str> {
        let mut falsch = KLEIN;
        falsch[3] = 2;
        assert_eq!(gpu(falsch, &[]).err(), Some("leitungsplatz"));
        for ms in [0, 29_999, 92_001] {
            let (g, _, _) = gpu(KLEIN, &[JA, [0, ms, 0, 0, 0, 0, 0, 0], JA])?;
            g.besitzer(Some(42))?;
            assert_eq!(g.analyse(Duration::from_secs(92), Ok), Err("leitungszeit"));
            assert!(!g.beleg().contains("fertig bestätigt"));
        }
        Ok(())
    }
}
