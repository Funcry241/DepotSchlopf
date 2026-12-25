use std::path::PathBuf;
use std::sync::{
    Arc, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use depot_kern::{Datum, Zeitpunkt, json::Json};

use super::{
    Betrieb, JE_PAKET, LokaleKiStart, PAKETE, Steuerung, Vorschau, Zustand, aufraeumen,
    belege::{self, Beleg, Ergebnis},
    fehlertext, fortschritt, ollama, speicher,
};

// Ohne gesondert begrenzte Downloads und Installation. Reserve für Status, Entladen und Serverende.
const LAUFFENSTER: Duration = Duration::from_secs(270);
const FRIST: Duration = LAUFFENSTER.saturating_sub(Duration::from_secs(50));
// Eine laufende Anfrage darf noch bis zu 92 Sekunden benötigen.
const ANFRAGE: Duration = Duration::from_secs(92);
const PAKETSTART_BIS: Duration = FRIST.saturating_sub(ANFRAGE);
const SPARSAM_PAKET: usize = 3;
pub(super) const GROSS_MIB: u64 = 20_480;
pub(super) const KLEIN_MIB: u64 = 7_168;

pub(super) struct Auftrag {
    pub a: Zustand,
    pub start: LokaleKiStart,
    pub daten: PathBuf,
    pub vorlage: Vorschau,
    pub steuerung: Steuerung,
    pub alias: String,
    pub gross: bool,
    pub quelle: String,
    pub gpu: super::gpuplatz::Gpu,
    pub abend: Option<Datum>,
    pub zeit: Zeitpunkt,
    pub abbruch: Arc<AtomicBool>,
}

struct Verlauf {
    bearbeitet: usize,
    erfolgreich: usize,
    sparsam: bool,
    grund: &'static str,
}

// Nur derselbe Server und dasselbe warme Modell. Zwei zügige, gültige
// Antworten mit mindestens vergleichbarer Eingabe, dazu Reserve für Streuung.
#[derive(Default)]
struct Tempo {
    zuletzt: Option<(usize, usize, Instant)>,
    davor: Option<(usize, usize, Instant)>,
}
impl Tempo {
    fn fenster(&self, n: usize, bytes: usize) -> Duration {
        if [self.davor, self.zuletzt].into_iter().all(|probe| {
            probe.is_some_and(|(anzahl, umfang, ende)| {
                n <= anzahl && bytes <= umfang && ende.elapsed() < Duration::from_secs(40)
            })
        }) {
            Duration::from_secs(20)
        } else {
            ANFRAGE
        }
    }
    fn messen(&mut self, n: usize, bytes: usize, zeit: Duration, weiter: bool) {
        self.davor = self.zuletzt;
        self.zuletzt =
            (weiter && zeit <= Duration::from_secs(12)).then(|| (n, bytes, Instant::now()));
    }
}

impl Auftrag {
    fn schritt(&self, name: &'static str) {
        let mut a = self.a.lock().unwrap_or_else(PoisonError::into_inner);
        if a.betrieb == Betrieb::Analysiert {
            a.schritt = name;
        }
    }

    pub(super) fn ladezeit(&self, j: &Json) {
        if let Some(ns) = j.feld("lade_ns").and_then(Json::anzahl) {
            let mut a = self.a.lock().unwrap_or_else(PoisonError::into_inner);
            a.gpu.lade_ns = Some(a.gpu.lade_ns.unwrap_or_default().saturating_add(ns));
        }
    }
    fn auswerten(
        &self,
        paket: &[Beleg],
        letzter: bool,
        rest: Duration,
        eingabe: &str,
        sparsam: bool,
    ) -> Result<Ergebnis, &'static str> {
        let modus = if sparsam {
            "sparsam"
        } else if letzter {
            "analyse"
        } else {
            "weiter"
        };
        self.rechnen(modus, eingabe, rest).and_then(|j| {
            self.ladezeit(&j);
            let text = j.feld("antwort").and_then(Json::text).ok_or("format")?;
            belege::ergebnis(text, paket).ok_or("format")
        })
    }

    /// Einziger Weg zu einer Modellberechnung nach der Vorbereitung.
    pub(super) fn rechnen(
        &self,
        modus: &str,
        eingabe: &str,
        rest: Duration,
    ) -> Result<Json, &'static str> {
        if self.gpu.offen() {
            // Der vorige Schritt brach ab. Erst die Entladung belegt seinen Stillstand.
            self.versuch_vorbereiten()?;
        }
        self.gpu.analyse(rest, |rest| {
            let antwort = ollama::aufrufen_bis(
                &self.start,
                modus,
                Some(&self.alias),
                Some(eingabe),
                Some(&self.abbruch),
                rest,
            )?;
            if antwort
                .feld("antwort")
                .and_then(Json::text)
                .is_none_or(|t| t.trim().is_empty())
            {
                return Err("format");
            }
            Ok(antwort)
        })
    }

    /// GPUSchlopf vergibt Karte und Speicher. Ohne den Dienst wie bisher über nvidia-smi.
    fn klasse(&mut self) -> Result<&'static str, &'static str> {
        if let Some((klasse, karte)) = self.gpu.anfragen()? {
            self.start.p40 = Some(karte);
            return Ok(klasse);
        }
        let gpu = ollama::aufrufen(&self.start, "gpu", None, None, Some(&self.abbruch))?;
        if gpu.doppelte_felder() {
            return Err("gpu");
        }
        self.start.p40 = match gpu.feld("p40") {
            None | Some(Json::Null) => None,
            Some(v) => Some(v.text().ok_or("gpu")?.to_owned()),
        };
        let platz = gpu.feld("frei_mib").and_then(Json::anzahl).ok_or("gpu")?;
        modellklasse(platz).ok_or("gpu")
    }

    fn vorbereiten(
        &mut self,
        uhr: &mut super::download::Uhr,
    ) -> Result<ollama::Server, &'static str> {
        // Während der Installation bleibt der GPU-Platz frei.
        let versionen = uhr.holen(&self.start, None, &self.abbruch)?;
        if self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        let klasse = self.klasse()?;
        self.schritt("Ollama und Modell vorbereiten");
        let start = &mut self.start;
        let (
            server,
            aktiver_start,
            ollama::Modell {
                alias,
                quelle,
                gross,
            },
        ) = ollama::Server::vorbereiten(
            start,
            klasse,
            &self.abbruch,
            &mut self.gpu,
            &versionen,
            uhr,
        )?;
        if !aufraeumen(&aktiver_start, &self.daten) {
            return Err("entladung");
        }
        speicher::modell_notieren(&self.daten, &alias).map_err(|_| "ablage")?;
        self.start = aktiver_start;
        self.gross = klasse == "gross" && gross;
        self.alias = alias;
        self.quelle = quelle;
        Ok(server)
    }

    fn speichern(
        &self,
        antwort: Result<Ergebnis, &'static str>,
        index: usize,
        paket: &[Beleg],
    ) -> Result<bool, &'static str> {
        let a = self.a.lock().unwrap_or_else(PoisonError::into_inner);
        if a.betrieb == Betrieb::Abbruch || self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        match antwort {
            Ok(bericht) => {
                speicher::sichern(&self.daten, &self.quelle, self.zeit, index, paket, &bericht)
                    .map(|()| true)
                    .map_err(|_| "ablage")
            }
            Err(e @ ("format" | "kontext")) if paket.len() == 1 => speicher::ueberspringen(
                &self.daten,
                &self.quelle,
                self.zeit,
                index,
                paket,
                fehlertext(e),
            )
            .map(|()| false)
            .map_err(|_| "ablage"),
            Err(e) => Err(e),
        }
    }

    fn analysieren(&self, start: Instant, v: &mut Verlauf) {
        let mut breite = if v.sparsam { SPARSAM_PAKET } else { JE_PAKET };
        let mut tempo = Tempo::default();
        let mut transport_wiederholt = false;
        for index in 0..PAKETE {
            if v.bearbeitet == self.vorlage.offen.len() {
                return;
            }
            if self.abbruch.load(Ordering::Acquire) {
                v.grund = "abbruch";
                return;
            }
            if start.elapsed() >= PAKETSTART_BIS {
                v.grund = "zeitfenster";
                return;
            }
            let Some(offen) = self.vorlage.offen.get(v.bearbeitet..) else {
                return;
            };
            let (n, eingabe) = breitengrenze(offen, breite, v.sparsam);
            let Some(paket) = offen.get(..n).filter(|p| !p.is_empty()) else {
                return;
            };
            self.schritt("Belegpaket auswerten");
            let beginn = Instant::now();
            let letzter = n == offen.len();
            let rest = if !v.sparsam && self.gpu.verwaltet() {
                tempo.fenster(n, eingabe.len())
            } else {
                ANFRAGE
            };
            let antwort = paketversuch(
                rest,
                start,
                &self.abbruch,
                |frist| self.auswerten(paket, letzter, frist, &eingabe, v.sparsam),
                || {
                    tempo = Tempo::default();
                    transport_wiederholt = true;
                    self.versuch_vorbereiten()
                },
            );
            tempo.messen(
                n,
                eingabe.len(),
                beginn.elapsed(),
                !letzter && !v.sparsam && antwort.is_ok(),
            );
            match antwort {
                Err("speicher") if !v.sparsam => {
                    v.sparsam = true;
                    breite = (n / 2).clamp(1, SPARSAM_PAKET);
                    if let Err(e) = self.versuch_vorbereiten() {
                        v.grund = e;
                        return;
                    }
                    continue;
                }
                Err("kontext" | "format") if n > 1 => {
                    breite = (n / 2).max(1);
                    continue;
                }
                Err("frist" | "ollama" | "offline") if n > 1 && !transport_wiederholt => {
                    if let Err(e) = self.versuch_vorbereiten() {
                        v.grund = e;
                        return;
                    }
                    breite = (n / 2).max(1);
                    transport_wiederholt = true;
                    continue;
                }
                _ => {}
            }
            if antwort.is_ok() {
                self.schritt("Ergebnis sichern");
            }
            match self.speichern(antwort, index, paket) {
                Ok(erfolg) => {
                    transport_wiederholt = false;
                    v.bearbeitet = v.bearbeitet.saturating_add(n);
                    if erfolg {
                        breite = anpassen(breite, n, beginn.elapsed(), v.sparsam);
                        v.erfolgreich = v.erfolgreich.saturating_add(n);
                    }
                }
                Err(e) => {
                    v.grund = e;
                    return;
                }
            }
        }
        if v.bearbeitet < self.vorlage.offen.len() {
            v.grund = "grenze";
        }
    }

    fn versuch_vorbereiten(&self) -> Result<(), &'static str> {
        if !aufraeumen(&self.start, &self.daten) {
            return Err("entladung");
        }
        self.gpu.entladen()?;
        if self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        speicher::modell_notieren(&self.daten, &self.alias).map_err(|_| "ablage")
    }

    pub fn laufen(mut self) {
        let seit = Instant::now();
        let mut uhr = super::download::Uhr::neu(&self.a, Arc::clone(&self.abbruch), FRIST);
        let mut v = Verlauf {
            bearbeitet: 0,
            erfolgreich: 0,
            sparsam: self.steuerung.sparsam,
            grund: "fertig",
        };
        let muster_fehler = self.vorlage.muster.is_some_and(|n| {
            self.schritt("Langzeitmuster prüfen");
            let ergebnis = super::muster::pruefen(&self.daten, self.zeit, n, &self.abbruch);
            // Nachgereichte Dateien ändern den Journalabdruck nicht.
            if matches!(ergebnis, Ok(true)) {
                self.vorlage.stand = None;
            }
            ergebnis.is_err()
        });
        let (entladen, verschoben) = if self.vorlage.offen.is_empty() {
            (true, muster_fehler)
        } else {
            self.schritt("Grafikspeicher prüfen");
            self.bewacht(&mut uhr, &mut v)
        };
        if uhr.beendet() && v.grund != "abbau" {
            v.grund = "laufgrenze";
        }
        self.abschliessen(seit, &v, entladen, verschoben, muster_fehler);
    }

    fn bewacht(&mut self, uhr: &mut super::download::Uhr, v: &mut Verlauf) -> (bool, bool) {
        let wache = super::kuehlung::wache(
            self.start.clone(),
            Arc::clone(&self.a),
            Arc::clone(&self.abbruch),
        );
        let (fertig, thread) = match wache {
            Ok(w) => w,
            Err(e) => {
                v.grund = e;
                return (true, true);
            }
        };
        let (entladen, verschoben) = self.modelllauf(uhr, v);
        drop(fertig);
        let fehler = thread.join().is_err();
        let grund = self
            .a
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .gpu
            .grund;
        if let Some(e) = grund.or(fehler.then_some("temperatur")) {
            if v.grund != "abbau" {
                v.grund = e;
            }
            return (entladen, true);
        }
        (entladen, verschoben)
    }

    fn modelllauf(&mut self, uhr: &mut super::download::Uhr, v: &mut Verlauf) -> (bool, bool) {
        match self.vorbereiten(uhr) {
            Ok(server) => {
                let seit = uhr.start;
                if !v.sparsam
                    && self.abend.is_some()
                    && self.gross
                    && super::lernprobe::aktiv(&self.daten).is_some()
                {
                    self.schritt("S4 · Lerntexte vergleichen");
                    let _ = super::lernprobe::abends(self, seit, s4_bis(seit.elapsed()));
                }
                self.analysieren(seit, v);
                if matches!(
                    v.grund,
                    "fertig" | "grenze" | "zeitfenster" | "rechenzeit" | "gpuvorrang"
                ) {
                    self.schritt("Modell entladen");
                }
                // Bei Abbruch während eines Entladeversuchs den eigenen Server
                // direkt beenden, statt ein zweites Mal auf Statusantworten zu warten.
                let entladen =
                    !self.abbruch.load(Ordering::Acquire) && aufraeumen(&self.start, &self.daten);
                let beendet = server.stoppen();
                if beendet.is_err() {
                    v.grund = "abbau";
                }
                (entladen || beendet.is_ok(), false)
            }
            Err(e) => {
                v.grund = if e == "frist" { "startfrist" } else { e };
                (true, e != "plattform")
            }
        }
    }

    fn abschliessen(
        self,
        start: Instant,
        v: &Verlauf,
        entladen: bool,
        verschoben: bool,
        muster_fehler: bool,
    ) {
        let mut a = self.a.lock().unwrap_or_else(PoisonError::into_inner);
        let dauer = start.elapsed();
        let grund = if !entladen {
            "entladung"
        } else if matches!(
            v.grund,
            "laufgrenze" | "abbau" | "temperatur" | "kuehlpause"
        ) {
            v.grund
        } else if self.abbruch.load(Ordering::Acquire) {
            if a.vorrang { "vorrang" } else { "abbruch" }
        } else {
            v.grund
        };
        let mut pause_gesichert = false;
        if let Some(mut steuerung) = Steuerung::laden(&self.daten) {
            // Auch nach Fehler, Abbruch oder Umschalten bleibt die Reservierung gültig.
            steuerung.sperre_bis = naechste_pruefung(
                steuerung.sperre_bis,
                self.steuerung.sperre_bis,
                grund,
                dauer,
            );
            let pause = self.gpu.pause();
            if !pause.is_zero() {
                let sekunden = dauer.saturating_add(pause).as_millis().div_ceil(1000);
                let bis = self
                    .zeit
                    .sekunden()
                    .saturating_add(i64::try_from(sekunden).unwrap_or(i64::MAX));
                steuerung.sperre_bis = steuerung.sperre_bis.max(bis);
            }
            steuerung.sparsam = v.sparsam;
            if !verschoben {
                steuerung.abend = self.abend.or(steuerung.abend);
            }
            pause_gesichert = steuerung.speichern(&self.daten).is_ok();
        }
        a.betrieb = Betrieb::Ruhe;
        let rest = self.vorlage.offen.len().saturating_sub(v.bearbeitet);
        if rest == 0 && grund == "fertig" && !muster_fehler {
            a.leer = self.vorlage.stand;
        }
        let modell = if entladen {
            "Kein eigenes Modell aus diesem Lauf aktiv."
        } else {
            "Entladen noch nicht bestätigt. DepotSchlopf prüft erneut."
        };
        let fehler = if pause_gesichert {
            ""
        } else {
            " Die neue Sperrfrist konnte nicht gespeichert werden."
        };
        if v.erfolgreich > 0
            && matches!(
                grund,
                "fertig" | "zeitfenster" | "grenze" | "rechenzeit" | "gpuvorrang"
            )
        {
            fortschritt::sichern(&self.daten, self.zeit, v.erfolgreich, rest, dauer);
        }
        let hinweis = if muster_fehler {
            " Langzeitprüfung unvollständig. Der letzte Musterstand bleibt unverändert."
        } else {
            ""
        };
        let beleg = self.gpu.beleg();
        let text = format!(
            "{} Schritt · {}. {} Belege ausgewertet, {} übersprungen. {rest} offen. Laufzeit {} ms. {modell}{fehler}{hinweis}{beleg}",
            fehlertext(grund),
            a.schritt,
            v.erfolgreich,
            v.bearbeitet.saturating_sub(v.erfolgreich),
            dauer.as_millis()
        );
        let _ = speicher::ausgang_sichern(
            &self.daten,
            &format!("{} · {text}", depot_lage::zeit_text(self.zeit)),
        );
    }
}

// Genau ein zweiter Versuch mit demselben Paket. Die bestehende Sperre für
// Transportwiederholungen schließt danach einen dritten Versuch aus.
fn paketversuch<T>(
    rest: Duration,
    start: Instant,
    stop: &AtomicBool,
    mut auswerten: impl FnMut(Duration) -> Result<T, &'static str>,
    entladen: impl FnOnce() -> Result<(), &'static str>,
) -> Result<T, &'static str> {
    let bereit = || {
        if stop.load(Ordering::Acquire) {
            Err("abbruch")
        } else if start.elapsed() >= PAKETSTART_BIS {
            Err("zeitfenster")
        } else {
            Ok(())
        }
    };
    bereit()?;
    match auswerten(rest) {
        Err("frist") if rest < ANFRAGE => {
            bereit()?;
            entladen()?;
            bereit()?;
            auswerten(ANFRAGE)
        }
        ergebnis => ergebnis,
    }
}

#[test]
fn kurzfrist_wiederholt_nur_nach_bestaetigtem_ende() {
    let stop = AtomicBool::new(false);
    let kurz = Duration::from_secs(20);
    for ende in [Ok(()), Err("leitungsendezeit"), Err("entladung")] {
        let mut zeiten = Vec::new();
        let ergebnis = paketversuch(
            kurz,
            Instant::now(),
            &stop,
            |d| {
                zeiten.push(d);
                Err::<(), _>("frist")
            },
            || ende,
        );
        assert_eq!(ergebnis, ende.and(Err("frist")));
        assert_eq!(
            zeiten,
            if ende.is_ok() {
                vec![kurz, ANFRAGE]
            } else {
                vec![kurz]
            }
        );
    }
    assert_eq!(
        paketversuch(
            ANFRAGE,
            Instant::now(),
            &stop,
            |_| Err::<(), _>("frist"),
            || Err("entladung")
        ),
        Err("frist")
    );
    assert_eq!(
        paketversuch(
            kurz,
            Instant::now(),
            &stop,
            |_| Err::<(), _>("rechenzeit"),
            || Err("entladung")
        ),
        Err("rechenzeit")
    );
    assert_eq!(
        paketversuch(
            kurz,
            Instant::now(),
            &stop,
            |d| if d == kurz { Err("frist") } else { Ok(()) },
            || Ok(())
        ),
        Ok(())
    );
    assert_eq!(
        paketversuch(
            kurz,
            Instant::now(),
            &stop,
            |_| Err::<(), _>("frist"),
            || {
                stop.store(true, Ordering::Release);
                Ok(())
            }
        ),
        Err("abbruch")
    );
}

fn s4_bis(bisher: Duration) -> Duration {
    bisher
        .saturating_add(Duration::from_secs(90))
        .min(PAKETSTART_BIS)
}
fn anpassen(breite: usize, n: usize, dauer: Duration, sparsam: bool) -> usize {
    let max = if sparsam { SPARSAM_PAKET } else { JE_PAKET };
    if dauer >= Duration::from_secs(45) {
        (n / 2).max(1)
    } else if n == breite && dauer <= Duration::from_secs(15) {
        breite.saturating_add(1).min(max)
    } else {
        breite
    }
}
#[cfg(test)]
#[test]
fn pakettempo_und_abendbudget() {
    let s = Duration::from_secs;
    assert_eq!(s4_bis(s(10)), s(100));
    assert_eq!(s4_bis(s(100)), PAKETSTART_BIS);
    assert_eq!(anpassen(10, 10, s(45), false), 5);
    assert_eq!(anpassen(5, 5, s(10), false), 6);
    assert_eq!(anpassen(5, 2, s(10), false), 5);
    assert_eq!(anpassen(3, 3, s(10), true), 3);
    assert_eq!(anpassen(1, 1, s(60), false), 1);
}
fn modellklasse(frei_mib: u64) -> Option<&'static str> {
    match frei_mib {
        GROSS_MIB.. => Some("gross"),
        KLEIN_MIB.. => Some("klein"),
        _ => None,
    }
}

fn breitengrenze(offen: &[Beleg], breite: usize, sparsam: bool) -> (usize, String) {
    let grenze = if sparsam { 2800 } else { 5800 };
    let mut n = offen.len().min(breite);
    loop {
        let eingabe = belege::eingabe(offen.get(..n).unwrap_or_default());
        if n <= 1 || eingabe.len() <= grenze {
            return (n, eingabe);
        }
        n = n.saturating_sub(1);
    }
}

#[test]
fn kurz_nur_nach_zwei_passenden_warmen_paketen() {
    let mut t = Tempo::default();
    let s = Duration::from_secs;
    t.messen(8, 900, s(10), true);
    assert_eq!(t.fenster(8, 900), ANFRAGE);
    t.messen(8, 1000, s(12), true);
    assert_eq!(t.fenster(8, 900), s(20));
    assert_eq!(t.fenster(9, 900), ANFRAGE);
    assert_eq!(t.fenster(8, 901), ANFRAGE);
    t.messen(8, 1000, s(13), true);
    assert_eq!(t.fenster(1, 100), ANFRAGE);
    t.messen(8, 1000, s(1), false);
    assert_eq!(t.fenster(1, 100), ANFRAGE);
}
#[cfg(test)]
#[test]
fn gpu_grenzen_verhindern_start_bei_knappem_vram() {
    assert_eq!(modellklasse(24_576), Some("gross"));
    assert_eq!(modellklasse(19_000), Some("klein"));
    assert_eq!(modellklasse(7168), Some("klein"));
    assert_eq!(modellklasse(7167), None);
}

// Nur die eigene Reservierung nach einem Transportfehler abkürzen.
// Spätere Sperren, insbesondere vom GPU-Dienst, haben Vorrang.
fn naechste_pruefung(aktuell: i64, reserviert: i64, grund: &str, dauer: Duration) -> i64 {
    if aktuell == reserviert && matches!(grund, "laden" | "downloadfrist") {
        let start = reserviert.saturating_sub(super::STARTABSTAND);
        return start
            .saturating_add(i64::try_from(dauer.as_secs()).unwrap_or(i64::MAX))
            .saturating_add(300);
    }
    aktuell.max(reserviert)
}
#[test]
fn nur_downloadfehler_verkuerzen_eigene_pause() {
    let d = Duration::from_secs(220);
    assert_eq!(naechste_pruefung(1800, 1800, "laden", d), 520);
    assert_eq!(naechste_pruefung(1900, 1800, "laden", d), 1900);
    assert_eq!(naechste_pruefung(1800, 1800, "kuehlpause", d), 1800);
}
