//! Ein Besitzer für Reservierung, Prozessbindung und alle Rechenschritte.
use super::{FEHLER, Leitung, Licht, Resultat, Steuerung, WARTEN, nummer};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub(crate) struct Lauf {
    c: u64,
    a: u64,
    leitung: Leitung,
    n: u64,
    angemeldet: bool,
    stopp: Option<&'static str>,
    offen: bool,
    wechsel: u64,
    pause: Duration,
}
// Bis einschließlich 20 s begrenzt r21 auch den Wunsch auf 20 s.
// Darüber kann der Dienst das ganze verfügbare Restfenster gewähren.
const MINIMUM_MS: u64 = 21_000;
const KURZ_MS: u64 = 20_000;

fn minimum(wunsch: u64) -> u64 {
    if wunsch == KURZ_MS {
        KURZ_MS
    } else {
        MINIMUM_MS
    }
}

pub(super) fn dauer(antwort: super::Satz, wunsch: u64) -> Resultat<u64> {
    match antwort {
        [0, d, _, 0, 0, 0, 0, 0] if (minimum(wunsch)..=wunsch).contains(&d) => Ok(d),
        [2, 0, 0, 0, 0, 0, 0, 0] => Err("gpubelegt"),
        [3, _, 0, 0, 0, 0, 0, 0] => Err("gpubudget"),
        [4, 0, 0, 0, 0, 0, 0, 0] => Err("gpuvorrang"),
        _ => Err(FEHLER),
    }
}
// Nur der Modellvergleich zeigt technische Details. Der normale Auftrag
// wertet weiterhin die bisherigen Steuerkennungen aus.
fn steuergrund(grund: &'static str) -> &'static str {
    if grund.starts_with("TENTAKEL ") {
        FEHLER
    } else {
        grund
    }
}

impl Steuerung {
    pub(crate) fn folge_moeglich(&self) -> bool {
        self.aktiv()
            && self.arbeit.try_lock().is_ok_and(|slot| {
                slot.as_ref().is_some_and(|l| {
                    l.n > 0
                        && !l.offen
                        && l.stopp.is_none()
                        && l.wechsel == self.generation.load(Ordering::Acquire)
                })
            })
    }

    pub(crate) fn reservieren(&self, mib: u64, ziel: &mut Option<String>) -> Resultat<()> {
        self.reserviere_modell(mib, ziel, 0x4445_504f_0000_0000 | mib)
            .map_err(steuergrund)
    }
    pub(crate) fn reserviere_modell(
        &self,
        mib: u64,
        ziel: &mut Option<String>,
        kennung: u64,
    ) -> Resultat<()> {
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        if slot.is_some() || self.klaeren().is_err() {
            self.zeige(Licht::Offen);
            return Err("TENTAKEL 21 · vorheriger Auftrag ungeklärt");
        }
        if !self.aktiv() {
            return Ok(());
        }
        self.zeige(Licht::Warten);
        let wechsel = self.generation.load(Ordering::Acquire);
        let c = self.client()?;
        let a = nummer()?;
        let mut leitung = (self.verbinden)(false)
            .inspect_err(|_| self.zeige(Licht::Fehler))
            .map_err(|_| "TENTAKEL 21 · Verbindung oder Begrüßung fehlgeschlagen")?;
        if !self.aktiv() || wechsel != self.generation.load(Ordering::Acquire) {
            self.zeige(Licht::Aus);
            return Err(WARTEN);
        }
        self.sichern("gpu-offen", &format!("{c} {a} {} 3", leitung.sitzung))?;
        self.zeige(Licht::Offen);
        let antwort = leitung
            .ruf([21, c, a, kennung, mib, 0, 0, 0])
            .map_err(|_| "TENTAKEL 21 · keine Antwort auf Reservierung")?;
        if matches!(antwort, [2 | 4, 0, 0, 0, 0, 0, 0, 0]) {
            self.klaeren()?;
            self.zeige(Licht::Warten);
            return Err(if antwort.first() == Some(&2) {
                "gpubelegt"
            } else {
                "gpuvorrang"
            });
        }
        let id = karte(antwort, mib).map_err(|_| match antwort {
            [1, 0, 0, 0, 0, 0, 0, 0] => "TENTAKEL 21 · Reservierung abgelehnt (Code 1)",
            [5, 0, 0, 0, 0, 0, 0, 0] => "TENTAKEL 21 · Auftragskonflikt (Code 5)",
            _ => "TENTAKEL 21 · ungültige Kartenantwort",
        })?;
        *slot = Some(Lauf {
            c,
            a,
            leitung,
            n: 0,
            angemeldet: false,
            stopp: None,
            offen: false,
            wechsel,
            pause: Duration::ZERO,
        });
        if ziel.as_ref().is_some_and(|s| !s.eq_ignore_ascii_case(&id)) {
            return Err("TENTAKEL 21 · reservierte Karte weicht von der angeforderten GPU ab");
        }
        if !self.aktiv() {
            return Err("TENTAKEL 21 · nach Reservierung ausgeschaltet");
        }
        *ziel = Some(id);
        self.zeige(Licht::Reserviert);
        Ok(())
    }
    pub(crate) fn anmelden(&self, pid: Option<u32>) -> Resultat<()> {
        self.prozess_anmelden(pid).map_err(steuergrund)
    }

    pub(crate) fn prozess_anmelden(&self, pid: Option<u32>) -> Resultat<()> {
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        let Some(l) = slot.as_mut() else {
            return Ok(());
        };
        let pid = u64::from(pid.filter(|p| *p > 0).ok_or(FEHLER)?);
        l.angemeldet = false;
        let antwort = l
            .leitung
            .ruf([22, l.c, l.a, pid, 0, 0, 0, 0])
            .map_err(|_| "TENTAKEL 22 · keine Antwort auf Prozessanmeldung")?;
        match antwort {
            [0, 1..=u64::MAX, 0, 0, 0, 0, 0, 0] => {}
            [1, 0, 0, 0, 0, 0, 0, 0] => {
                return Err("TENTAKEL 22 · Prozessanmeldung abgelehnt (Code 1)");
            }
            [4, 0, 0, 0, 0, 0, 0, 0] => return Err("TENTAKEL 22 · Karte nicht bereit (Code 4)"),
            [5, 0, 0, 0, 0, 0, 0, 0] => {
                return Err("TENTAKEL 22 · Auftrag nicht zugeordnet (Code 5)");
            }
            _ => return Err("TENTAKEL 22 · ungültige Anmeldeantwort"),
        }
        l.angemeldet = true;
        Ok(())
    }
    pub(crate) fn fenster(
        &self,
        modus: &str,
        startbereit: impl Fn() -> Resultat<()>,
    ) -> Resultat<Option<Instant>> {
        if !matches!(
            modus,
            "modellpruefen" | "analyse" | "kurz" | "weiter" | "sparsam" | "lernfrage"
        ) {
            return Ok(None);
        }
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        let Some(l) = slot.as_mut() else {
            return if modus == "kurz" {
                Err(WARTEN)
            } else {
                Ok(None)
            };
        };
        if l.offen {
            return Err(FEHLER);
        }
        if !self.aktiv() || l.wechsel != self.generation.load(Ordering::Acquire) {
            return Err(WARTEN);
        }
        if let Some(grund) = l.stopp {
            return Err(grund);
        }
        startbereit().inspect_err(|grund| l.stopp = Some(*grund))?;
        l.stopp = Some(FEHLER);
        let n = l.n.checked_add(1).ok_or(FEHLER)?;
        let seit = Instant::now();
        let wunsch = match modus {
            "modellpruefen" => 180_000,
            "kurz" if l.n > 0 => KURZ_MS,
            "kurz" => return Err(FEHLER),
            _ => 96_000,
        };
        let antwort = l
            .leitung
            .ruf([23, l.c, l.a, n, wunsch, minimum(wunsch), 0, 0])?;
        if let [3, ms, 0, 0, 0, 0, 0, 0] = antwort {
            l.pause = Duration::from_millis(ms);
        }
        let dauer = dauer(antwort, wunsch).inspect_err(|grund| l.stopp = Some(*grund))?;
        startbereit().inspect_err(|grund| l.stopp = Some(*grund))?;
        if !self.aktiv() || l.wechsel != self.generation.load(Ordering::Acquire) {
            return Err(WARTEN);
        }
        l.n = n;
        l.offen = true;
        l.stopp = None;
        Ok(Some(
            seit.checked_add(Duration::from_millis(dauer.saturating_sub(1000)))
                .ok_or(FEHLER)?,
        ))
    }
    pub(crate) fn gestartet(&self, bis: Instant) -> Resultat<()> {
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        let l = slot.as_mut().ok_or(FEHLER)?;
        if l.leitung.bis(
            [24, l.c, l.a, l.n, 0, 0, 0, 0],
            bis.saturating_duration_since(Instant::now()),
        )? != [0; 8]
            || Instant::now() >= bis
        {
            return Err(FEHLER);
        }
        self.zeige(Licht::Lauf(bis));
        Ok(())
    }
    pub(crate) fn fertig(&self, bis: Instant) -> Resultat<()> {
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        let l = slot.as_mut().ok_or(FEHLER)?;
        if Instant::now() >= bis
            || !matches!(
                l.leitung.ruf([25, l.c, l.a, l.n, 0, 0, 0, 0])?,
                [0, _, 0, 0, 0, 0, 0, 0]
            )
        {
            return Err(FEHLER);
        }
        l.offen = false;
        self.zeige(Licht::Reserviert);
        Ok(())
    }
    pub(crate) fn beenden(&self, sicher: bool, gespeichert: bool) -> Resultat<Option<Duration>> {
        let mut slot = self.arbeit.lock().map_err(|_| FEHLER)?;
        let Some(mut l) = slot.take() else {
            return Ok(None);
        };
        self.zeige(Licht::Offen);
        let wechsel = l.wechsel;
        let pause = l.pause;
        if !sicher {
            // Der Aufseher hat keinen Erfolg bestätigt. Zuerst die Arbeitspipe
            // schließen. Nur die unabhängige Dienstwache darf den Baum freigeben.
            let lauf = super::Nachpruefung {
                merker: format!("{} {} {} 3", l.c, l.a, l.leitung.sitzung),
                generation: l.leitung.generation,
                letzter_schritt: (l.angemeldet
                    && l.n > 0
                    && !l.offen
                    && matches!(l.stopp, None | Some("gpubudget")))
                .then_some(l.n),
            };
            drop(l);
            let status = self.freigabe(Some(&lauf))?.ok_or(FEHLER)?;
            // Ein nachgewiesener Abbruch ist kein erfolgreicher Abschluss.
            // Nur die Wartezeit für die nächste Prüfung darf übernommen werden.
            let frei =
                matches!(status, [0, 1, 1, _, 5, 1, 0, n] if Some(n) == lauf.letzter_schritt);
            return Ok((frei
                && gespeichert
                && self.aktiv()
                && wechsel == self.generation.load(Ordering::Acquire))
            .then_some(pause));
        }
        let ende = if gespeichert { 2 } else { 0 };
        let s = l.leitung.sitzung;
        self.sichern("gpu-offen", &format!("{} {} {s} {ende}", l.c, l.a))?;
        let antwort = l.leitung.ruf([26, l.c, l.a, ende, s, 0, 0, 0]);
        drop(l);
        if antwort? != [0; 8] {
            return Err(FEHLER);
        }
        if !self.klaeren()? {
            return Err(FEHLER);
        }
        Ok((self.aktiv() && wechsel == self.generation.load(Ordering::Acquire)).then_some(pause))
    }
}
pub(super) fn karte(s: super::Satz, mib: u64) -> Resultat<String> {
    let [0, 1..=u64::MAX, m, 0, h, t, frei, 0] = s else {
        return Err(FEHLER);
    };
    if m != mib || frei < m || h | t == 0 {
        return Err(FEHLER);
    }
    let id = format!("{h:016x}{t:016x}");
    let mut uuid = String::from("GPU-");
    for (n, c) in id.chars().enumerate() {
        if matches!(n, 8 | 12 | 16 | 20) {
            uuid.push('-');
        }
        uuid.push(c);
    }
    Ok(uuid)
}
