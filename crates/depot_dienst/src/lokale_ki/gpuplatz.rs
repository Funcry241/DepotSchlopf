//! GPUSchlopf vergibt Speicher je Lauf und Rechenzeit je Schritt. Fehlt der Dienst,
//! bleibt `platz` leer und jeder Schritt läuft wie bisher.
use super::{
    auftrag::{GROSS_MIB, KLEIN_MIB},
    leitung::{Absage, Platz, kennung},
};
use depot_kern::modelle::{LOKAL_GROSS, LOKAL_KLEIN};
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

/// Darunter lohnt kein Schritt, weil das Modell womöglich erst laden muss.
const MINDESTENS: Duration = Duration::from_secs(30);

// Unabhängig vom Windows-Prozess: dieselbe Warteschlangenkennung bei jedem Lauf.
const PROJEKT: u64 = u64::from_be_bytes(*b"DepotSch");

#[derive(Debug, Default)]
struct Protokoll {
    platz: Cell<Duration>,
    pid: Cell<Duration>,
    zeit: Cell<Duration>,
    ende: Cell<Duration>,
    antwort: Cell<Duration>,
    anzahl: Cell<usize>,
    phase: Cell<&'static str>,
    fehler: Cell<Option<(&'static str, &'static str)>>,
}
impl Protokoll {
    fn messen<T>(
        &self,
        phase: &'static str,
        dauer: &Cell<Duration>,
        arbeit: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        if let Some((_, grund)) = self.fehler.get() {
            return Err(grund);
        }
        let start = Instant::now();
        let ergebnis = arbeit();
        dauer.set(dauer.get().saturating_add(start.elapsed()));
        match &ergebnis {
            Ok(_) => self.phase.set(phase),
            Err(e) => self.fehler.set(Some((phase, e))),
        }
        ergebnis
    }
    fn text(&self) -> String {
        let phase = self.phase.get();
        let phase = if phase.is_empty() { "keine" } else { phase };
        let fehler = self
            .fehler
            .get()
            .map(|(p, g)| format!(" Erster Fehler {p} ({g})."))
            .unwrap_or_default();
        format!(
            " Zuletzt bestätigt {phase}.{fehler} Summen in µs · anfragen {} · besitzer {} · rechnen {} · fertig {} · Modellantworten {} in {} µs.",
            self.platz.get().as_micros(),
            self.pid.get().as_micros(),
            self.zeit.get().as_micros(),
            self.ende.get().as_micros(),
            self.anzahl.get(),
            self.antwort.get().as_micros()
        )
    }
}
#[derive(Debug, Default)]
pub(super) struct Gpu {
    log: Protokoll,
    platz: RefCell<Option<Platz>>,
    modell: Cell<u64>,
    offen: Cell<bool>,
    besitzer_ok: Cell<bool>,
    ohne_dienst: bool,
    transfer: bool,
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
        self.reservieren(None)
    }

    fn reservieren(
        &mut self,
        klasse: Option<&str>,
    ) -> Result<Option<(&'static str, String)>, &'static str> {
        let start = Instant::now();
        let (groessen, digest): (&[u64], _) = match klasse {
            None => (&[GROSS_MIB, KLEIN_MIB], LOKAL_GROSS.1),
            Some("gross") => (&[GROSS_MIB], LOKAL_GROSS.1),
            Some("klein") => (&[KLEIN_MIB], LOKAL_KLEIN.1),
            _ => return Err("modell"),
        };
        let ziel = kennung(digest).ok_or("modell")?;
        let platz = std::env::var_os("LOCALAPPDATA")
            .ok_or(Absage::Fehlt)
            .and_then(|heim| Platz::anfragen_fuer(heim.as_ref(), groessen, ziel, PROJEKT));
        self.log
            .platz
            .set(self.log.platz.get().saturating_add(start.elapsed()));
        self.uebernehmen(platz, klasse)
    }

    pub fn transfer_begonnen(&self) -> bool {
        self.transfer
    }
    pub fn transfer(
        &mut self,
        klasse: &str,
        holen: impl FnOnce() -> Result<(), &'static str>,
    ) -> Result<String, &'static str> {
        if self.transfer
            || self.offen()
            || !self.besitzer_ok.get()
            || self.platz.get_mut().is_none()
        {
            return Err("leitung");
        }
        // Der Aufseher ist bereits beendet. Durch Schließen der Leitung geht
        // der Platz zurück, sobald GPUSchlopf keine Runner mehr im Job sieht.
        self.besitzer_ok.set(false);
        self.transfer = true;
        self.platz.get_mut().take();
        self.log.phase.set("Server beendet");
        holen()?;
        let (_, karte) = self.reservieren(Some(klasse))?.ok_or("leitung")?;
        Ok(karte)
    }

    fn pause_merken(&self, a: Absage) {
        if let Absage::Pause(d) = a {
            self.pause.set(self.pause.get().max(d));
        }
    }

    fn uebernehmen(
        &mut self,
        antwort: Result<Platz, Absage>,
        fest: Option<&str>,
    ) -> Result<Option<(&'static str, String)>, &'static str> {
        let platz = match antwort {
            Ok(p) => p,
            Err(Absage::Fehlt) if fest.is_none() => {
                self.ohne_dienst = true;
                return Ok(None);
            }
            Err(e) => {
                self.pause_merken(e);
                let code = grund(e, "leitungsplatz", "leitungsplatzzeit");
                self.log.fehler.set(Some(("anfragen", code)));
                return Err(code);
            }
        };
        self.log.phase.set("anfragen");
        let (klasse, digest) = if platz.wahl == 0 && fest != Some("klein") {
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
            None if self.transfer => Err("leitung"),
            None => Ok(()),
            Some(p) => {
                // Ein zweiter Startversuch beginnt mit einem neuen Prozess.
                self.offen.set(false);
                self.besitzer_ok.set(false);
                self.zeit_ok.set(false);
                self.log.messen("besitzer", &self.log.pid, || {
                    p.besitzer(pid.ok_or("installation")?)
                        .map_err(|e| grund(e, "leitungspid", "leitungspidzeit"))
                })?;
                self.besitzer_ok.set(true);
                Ok(())
            }
        }
    }

    pub fn verwaltet(&self) -> bool {
        self.platz.borrow().is_some()
    }
    pub fn offen(&self) -> bool {
        self.offen.get()
    }

    /// Nach bestätigter Entladung steht auch ein abgebrochener Schritt still.
    pub fn entladen(&self) -> Result<(), &'static str> {
        if let Some(p) = self.platz.borrow_mut().as_mut()
            && self.offen.replace(false)
        {
            self.quittung(p)?;
        }
        Ok(())
    }

    fn quittung(&self, p: &mut Platz) -> Result<Duration, &'static str> {
        self.log.messen("fertig", &self.log.ende, || {
            p.fertig()
                .map_err(|e| grund(e, "leitungsende", "leitungsendezeit"))
        })
    }

    pub fn pause(&self) -> Duration {
        self.pause.get()
    }

    pub fn beleg(&self) -> String {
        let mut text = match self
            .nachweis
            .get()
            .filter(|_| self.log.fehler.get().is_none() && !self.offen.get())
        {
            Some(d) => format!(
                " GPUSchlopf · anfragen, besitzer, rechnen, fertig bestätigt · Ollama-Antwort · {} ms gemessen.",
                d.as_millis()
            ),
            None if self.ohne_dienst => {
                format!(
                    " GPUSchlopf nicht erreichbar · lokaler Betrieb ohne Zusage. Anfrage {} µs.",
                    self.log.platz.get().as_micros()
                )
            }
            None if self.nachweis.get().is_some() => {
                " GPUSchlopf · frühere Analyse bestätigt, Folgeschritt unvollständig.".into()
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
        };
        if !self.log.phase.get().is_empty() || self.log.fehler.get().is_some() {
            text.push_str(&self.log.text());
        }
        text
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
            return if self.transfer {
                Err("leitung")
            } else {
                rechnen(rest)
            };
        };
        if !self.besitzer_ok.get() {
            return Err("leitungspid");
        }
        if self.offen.get() {
            return Err("leitung");
        }
        let minimum = rest.min(MINDESTENS);
        let zeit = self.log.messen("rechnen", &self.log.zeit, || {
            p.rechnen(self.modell.get(), rest, minimum).map_err(|e| {
                self.pause_merken(e);
                grund(e, "leitungszeit", "leitungswarte")
            })
        })?;
        if zeit.is_zero() || zeit > rest || zeit < minimum {
            let _ = self.quittung(p);
            self.log.fehler.set(Some(("rechnen", "leitungszeit")));
            return Err("leitungszeit");
        }
        self.zeit_ok.set(true);
        self.offen.set(true);
        let start = Instant::now();
        let ergebnis = rechnen(zeit);
        if analyse && ergebnis.is_ok() {
            self.log.anzahl.set(self.log.anzahl.get().saturating_add(1));
            self.log
                .antwort
                .set(self.log.antwort.get().saturating_add(start.elapsed()));
        }
        // Bei Frist oder Abbruch kann Ollama noch rechnen. Dann bleibt der Schritt offen.
        if matches!(
            ergebnis,
            Ok(_) | Err("format" | "kontext" | "speicher" | "modell")
        ) {
            self.offen.set(false);
            // Eine Modellpflege, ein Abbruch oder eine verlorene Quittung ist kein Beleg.
            let dauer = self.quittung(p)?;
            if analyse && ergebnis.is_ok() {
                self.nachweis.set(Some(dauer));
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
        let zusage = g.uebernehmen(
            Platz::ueber(
                Attrappe(skript.into_iter(), senden),
                &[GROSS_MIB, KLEIN_MIB],
                0,
                0,
                0,
            ),
            None,
        )?;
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
        assert!(g.verwaltet());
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
        assert_eq!(g.uebernehmen(Err(Absage::Fehlt), None), Ok(None));
        assert!(g.beleg().contains("ohne Zusage"));
        assert!(!g.verwaltet());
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
    fn kurze_zusage_nutzt_tatsaechliches_modell_und_keine_doppelte_buchung()
    -> Result<(), &'static str> {
        let kurz = [0, 20_000, 0, 0, 0, 0, 0, 0];
        let (g, _, rahmen) = gpu(KLEIN, &[JA, kurz, JA, kurz])?;
        g.besitzer(Some(42))?;
        let d = Duration::from_secs(20);
        assert_eq!(g.analyse(d, Ok), Ok(d));
        assert!(g.beleg().contains("fertig bestätigt"));
        assert_eq!(g.analyse(d, Ok), Err("leitungsendezeit"));
        assert_eq!(g.analyse(d, Ok), Err("leitungsendezeit"));
        let text = g.beleg();
        assert!(text.contains("Modellantworten 2") && text.contains("Erster Fehler fertig"));
        assert!(!text.contains("fertig bestätigt"));
        let mut arten = Vec::new();
        for r in rahmen.try_iter() {
            let op = r.first().copied().ok_or("rahmen")?;
            arten.push(op);
            if op == 12 {
                let wort = |a, b| {
                    r.get(a..b)
                        .and_then(|v| v.try_into().ok())
                        .map(u64::from_le_bytes)
                };
                assert_eq!(wort(8, 16), kennung(LOKAL_KLEIN.1));
                assert_eq!(wort(16, 24), Some(20_000));
                assert_eq!(wort(24, 32), Some(20_000));
            }
        }
        assert_eq!(arten, [0, 10, 11, 12, 13, 12, 13]);
        Ok(())
    }

    #[test]
    fn keine_wiederholung_nach_verlorener_freigabe_bei_formatfehler() -> Result<(), &'static str> {
        let (g, _, rahmen) = gpu(KLEIN, &[JA, [0, 40_000, 0, 0, 0, 0, 0, 0]])?;
        g.besitzer(Some(42))?;
        let d = Duration::from_secs(92);
        assert_eq!(
            g.analyse(d, |_| Err::<(), _>("format")),
            Err("leitungsendezeit")
        );
        assert_eq!(g.analyse(d, Ok), Err("leitungsendezeit"));
        assert_eq!(rahmen.try_iter().count(), 5);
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
    #[test]
    fn platzpause_und_verlust_nach_transfer() {
        let mut g = Gpu::default();
        for sek in [60, 5] {
            assert_eq!(
                g.uebernehmen(Err(Absage::Pause(Duration::from_secs(sek))), Some("klein")),
                Err("rechenzeit")
            );
        }
        assert_eq!(g.pause(), Duration::from_secs(60));
        assert_eq!(
            g.uebernehmen(Err(Absage::Fehlt), Some("klein")),
            Err("leitungsplatzzeit")
        );
        assert!(!g.ohne_dienst);
    }

    #[test]
    fn transfer_erst_nach_schliessen_ohne_lokalen_rueckfall() -> Result<(), &'static str> {
        let (mut g, _, rahmen) = gpu(KLEIN, &[JA])?;
        assert_eq!(g.transfer("klein", || Err("zu frueh")), Err("leitung"));
        g.besitzer(Some(42))?;
        let ablauf = g.transfer("klein", || {
            let mut arten = Vec::new();
            loop {
                match rahmen.recv_timeout(Duration::from_secs(3)) {
                    Ok(b) => arten.push(b.first().copied().ok_or("rahmen")?),
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(_) => return Err("Leitung belegt"),
                }
            }
            assert_eq!(arten, [0, 10, 11]);
            Err("downloadfrist")
        });
        assert_eq!(ablauf, Err("downloadfrist"));
        assert_eq!(g.analyse(Duration::from_secs(92), Ok), Err("leitung"));
        assert_eq!(g.besitzer(Some(42)), Err("leitung"));
        Ok(())
    }
}
