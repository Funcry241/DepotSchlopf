//! GPUSchlopf vergibt Speicher je Lauf und Rechenzeit je Schritt. Fehlt der Dienst,
//! bleibt `platz` leer und jeder Schritt läuft wie bisher.
use super::{
    auftrag::{GROSS_MIB, KLEIN_MIB},
    leitung::{Absage, Platz, kennung},
};
use depot_kern::modelle::{LOKAL_GROSS, LOKAL_KLEIN};
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Obergrenze eines einzelnen Schritts. Wie viel davon gewährt wird, entscheidet der Dienst.
const HOECHSTENS: Duration = Duration::from_secs(180);
/// Darunter lohnt kein Schritt, weil das Modell womöglich erst laden muss.
const MINDESTENS: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Gpu {
    platz: RefCell<Option<Platz>>,
    modell: Cell<u64>,
    offen: Cell<bool>,
}

fn grund(a: Absage) -> &'static str {
    match a {
        Absage::Pause(_) => "rechenzeit",
        Absage::Vorrang => "gpuvorrang",
        Absage::Belegt => "gpu",
        Absage::Fehlt | Absage::Verloren | Absage::Ungueltig => "leitung",
    }
}

impl Gpu {
    /// Modellklasse und Gerätekennung der zugesagten Karte.
    pub fn anfragen(&mut self) -> Result<Option<(&'static str, String)>, &'static str> {
        let Some(heim) = std::env::var_os("LOCALAPPDATA") else {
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
            Err(Absage::Fehlt) => return Ok(None),
            Err(e) => return Err(grund(e)),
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

    pub fn besitzer(&self, pid: Option<u32>) -> Result<(), &'static str> {
        match self.platz.borrow_mut().as_mut() {
            None => Ok(()),
            Some(p) => {
                // Ein zweiter Startversuch beginnt mit einem neuen Prozess.
                self.offen.set(false);
                p.besitzer(pid.ok_or("installation")?).map_err(grund)
            }
        }
    }

    /// Arbeit ohne Rechenzeit, die nur mit GPUSchlopf getrennt vom Schritt läuft.
    pub fn vorab<T>(&self, arbeit: impl FnOnce() -> T) -> Option<T> {
        let mit_dienst = self.platz.borrow().is_some();
        mit_dienst.then(arbeit)
    }

    pub fn offen(&self) -> bool {
        self.offen.get()
    }

    /// Nach bestätigter Entladung steht auch ein abgebrochener Schritt still.
    pub fn entladen(&self) -> Result<(), &'static str> {
        if let Some(p) = self.platz.borrow_mut().as_mut()
            && self.offen.replace(false)
        {
            p.fertig().map_err(grund)?;
        }
        Ok(())
    }

    /// Führt einen Schritt höchstens für die gewährte Zeit aus.
    pub fn schritt<T>(
        &self,
        rest: Duration,
        rechnen: impl FnOnce(Duration) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let mut platz = self.platz.borrow_mut();
        let Some(p) = platz.as_mut() else {
            return rechnen(rest);
        };
        let wunsch = rest.min(HOECHSTENS);
        let zeit = p
            .rechnen(self.modell.get(), wunsch, wunsch.min(MINDESTENS))
            .map_err(grund)?;
        self.offen.set(true);
        let ergebnis = rechnen(zeit);
        // Bei Frist oder Abbruch kann Ollama noch rechnen. Dann bleibt der Schritt offen.
        if matches!(
            ergebnis,
            Ok(_) | Err("format" | "kontext" | "speicher" | "modell")
        ) {
            self.offen.set(false);
            // Das Ergebnis liegt vor. Einen Ausfall meldet erst der nächste Schritt.
            let _ = p.fertig();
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
        g.besitzer(None)?;
        assert_eq!(g.vorab(|| 1), None);
        assert_eq!(g.schritt(Duration::MAX, Ok), Ok(Duration::MAX));
        assert_eq!(gpu([2, 0, 0, 0, 0, 0, 0, 0], &[]).err(), Some("gpu"));
        // Der Dienst fällt mitten im Lauf aus.
        let (g, _, _) = gpu(KLEIN, &[JA])?;
        g.besitzer(Some(42))?;
        assert_eq!(g.schritt(Duration::MAX, Ok), Err("leitung"));
        Ok(())
    }
}
