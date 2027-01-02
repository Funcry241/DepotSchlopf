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
    bilanz, fehlertext, fortschritt, ollama, speicher, tempo,
};

// Ohne gesondert begrenzte Downloads und Installation. Reserve für Status, Entladen und Serverende.
const LAUFFENSTER: Duration = Duration::from_secs(270);
pub(super) const FRIST: Duration = LAUFFENSTER.saturating_sub(Duration::from_secs(50));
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
    pub abend: Option<Datum>,
    pub zeit: Zeitpunkt,
    pub abbruch: Arc<AtomicBool>,
}

struct Verlauf {
    ausweichgrund: String,
    bearbeitet: usize,
    erfolgreich: usize,
    sparsam: bool,
    grund: &'static str,
    diagnose: Option<ollama::Stoppfehler>,
    vor_abbau: Option<&'static str>,
    gpu_pause: Option<Duration>,
    kurz_belege: usize,
    breite: usize,
    vorher_leer: bool,
}

pub(super) const NACHWEIS: &str = " GPUSchlopf hat das Ende des Ollama-Prozessbaums unabhängig bestätigt. Der GPU-Auftrag ist als Abbruch verbucht.";

impl Verlauf {
    fn stoppfehler(&mut self, fehler: ollama::Stoppfehler) {
        self.diagnose = Some(fehler);
        self.vor_abbau = (self.grund != "abbau").then_some(self.grund);
        self.grund = "abbau";
    }

    fn freigabe(&mut self, entladen: bool, pause: Option<Duration>) {
        if self.grund == "abbau" {
            // Nur bei unabhängig bestätigtem Abbruch gilt für die Terminplanung
            // wieder der ursprüngliche Anlass mit seiner eigenen Kühlgrenze.
            let Some(grund @ ("gpubudget" | "fertig" | "grenze" | "zeitfenster")) = self.vor_abbau
            else {
                return;
            };
            if self.diagnose != Some(ollama::Stoppfehler::Windows)
                || !entladen
                || self.erfolgreich == 0
                || pause.is_none()
            {
                return;
            }
            self.grund = grund;
            self.vor_abbau = None;
        }
        self.gpu_pause = pause;
    }

    fn pause_fuer(&self, grund: &str) -> Option<Duration> {
        // Später Vorrang darf einen nachgewiesenen Abbruch beim Entladen
        // nicht auf die geringere Kühlreserve für Unterbrechungen umstellen.
        if self.diagnose.is_some() && self.grund != grund {
            return None;
        }
        self.gpu_pause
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
        modus: &str,
        eingabe: &str,
        start: Instant,
    ) -> Result<(Ergebnis, Duration), &'static str> {
        let frist = if modus == "kurz" {
            tempo::KURZ
        } else {
            ANFRAGE
        };
        let rest = FRIST.saturating_sub(start.elapsed());
        let j = self.rechnen(modus, eingabe, frist.min(rest))?;
        self.ladezeit(&j);
        let text = j.feld("antwort").and_then(Json::text).ok_or("format")?;
        let daten = belege::ergebnis(text, paket).ok_or("format")?;
        let laden = j
            .feld("lade_ns")
            .and_then(Json::anzahl)
            .map(Duration::from_nanos)
            .unwrap_or_default();
        Ok((daten, laden))
    }

    /// Einziger Weg zu einer Modellberechnung nach der Vorbereitung.
    pub(super) fn rechnen(
        &self,
        modus: &str,
        eingabe: &str,
        rest: Duration,
    ) -> Result<Json, &'static str> {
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
    }

    fn klasse(&mut self, v: &mut Verlauf) -> Result<&'static str, &'static str> {
        let gpu = ollama::aufrufen(&self.start, "gpu", None, None, Some(&self.abbruch))?;
        if gpu.doppelte_felder() {
            return Err("gpu");
        }
        self.start.p40 = match gpu.feld("p40") {
            None | Some(Json::Null) => None,
            Some(v) => Some(v.text().ok_or("gpu")?.to_owned()),
        };
        let platz = gpu.feld("frei_mib").and_then(Json::anzahl).ok_or("gpu")?;
        let klasse = modellklasse(platz).ok_or("gpu")?;
        let wahl = self.a.lock().unwrap_or_else(PoisonError::into_inner).wahl;
        let klasse = wahl.klasse(klasse, self.start.p40.is_some());
        let vorher = (wahl == super::wahl::Wahl::Reserve)
            .then(|| speicher::ausgang(&self.daten))
            .flatten();
        v.ausweichgrund = super::nutzung::auswahl(wahl, klasse, vorher.as_deref());
        Ok(klasse)
    }

    fn vorbereiten(
        &mut self,
        v: &mut Verlauf,
        uhr: &mut super::download::Uhr,
    ) -> Result<ollama::Server, &'static str> {
        let versionen = uhr.holen(&self.start, None, &self.abbruch)?;
        if self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        let klasse = self.klasse(v)?;
        self.modellstart(klasse, &versionen, uhr).map_err(|grund| {
            if klasse == "vier" && grund != "abbruch" {
                let schritt = self
                    .a
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .schritt;
                v.ausweichgrund = super::nutzung::fehler(schritt, grund);
            }
            startfehler(klasse, grund, &self.a, &self.daten)
        })
    }

    fn modellstart(
        &mut self,
        klasse: &str,
        versionen: &Json,
        uhr: &mut super::download::Uhr,
    ) -> Result<ollama::Server, &'static str> {
        let mib = if klasse == "klein" {
            KLEIN_MIB
        } else {
            GROSS_MIB
        };
        if klasse == "vier" {
            // Dieselbe Modellkennung wie beim Vergleich, damit das Zeitbudget geteilt bleibt.
            self.start
                .tentakel
                .reserviere_modell(mib, &mut self.start.p40, 0x4453_5157_3400_0000 | mib)
                .map_err(|e| {
                    if e.starts_with("TENTAKEL ") {
                        "tentakel"
                    } else {
                        e
                    }
                })?;
        } else {
            self.start.tentakel.reservieren(mib, &mut self.start.p40)?;
        }
        let start = &self.start;
        self.schritt("Ollama und Modell vorbereiten");
        let (
            server,
            aktiver_start,
            ollama::Modell {
                alias,
                quelle,
                gross,
            },
        ) = ollama::Server::vorbereiten(start, klasse, &self.abbruch, versionen, uhr)?;
        if !aufraeumen(&aktiver_start, &self.daten) {
            server.stoppen().map_err(|_| "abbau")?;
            return Err("entladung");
        }
        if speicher::modell_notieren(&self.daten, &alias).is_err() {
            server.stoppen().map_err(|_| "abbau")?;
            return Err("ablage");
        }
        self.start = aktiver_start;
        self.gross = klasse != "klein" && gross;
        self.a
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .zuletzt = Some(quelle.clone());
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
        let max = if v.sparsam { SPARSAM_PAKET } else { JE_PAKET };
        let mut breite = v.breite.min(max);
        if self.gross && self.vorlage.offen.len() > 5 {
            breite = breite.min(5);
        }
        let mut transport_wiederholt = false;
        let mut folge = tempo::Folge::default();
        let mut lernfrage = self.vorlage.lernfrage.as_ref().filter(|_| self.gross);
        for index in 0..PAKETE {
            if v.bearbeitet == self.vorlage.offen.len() {
                return;
            }
            if self.abbruch.load(Ordering::Acquire) {
                v.grund = "abbruch";
                return;
            }
            let Some(offen) = self.vorlage.offen.get(v.bearbeitet..) else {
                return;
            };
            let laufzeit = start.elapsed();
            let Some((modus, paket, eingabe)) =
                paketwahl(offen, breite, v.sparsam, laufzeit, &folge, || {
                    self.start.tentakel.folge_moeglich()
                })
            else {
                v.grund = "zeitfenster";
                return;
            };
            self.schritt("Belegpaket auswerten");
            let beginn = Instant::now();
            let n = paket.len();
            let kurz = modus == "kurz";
            let modus = folgemodus(modus, lernfrage.is_some(), laufzeit);
            let (antwort, laden) = match self.auswerten(paket, modus, &eingabe, start) {
                Ok((daten, ladung)) => (Ok(daten), ladung),
                Err(e) => (Err(e), Duration::ZERO),
            };
            if let Err(fehler) = antwort {
                if kurz {
                    v.grund = fehler;
                    return;
                }
                folge = tempo::Folge::default();
                match self.wiederholen(fehler, n, v, &mut transport_wiederholt) {
                    Ok(Some(neu)) => {
                        breite = neu;
                        // Eine vorübergehende Störung misst keine Paketleistung.
                        if laufzeit < PAKETSTART_BIS
                            && matches!(fehler, "format" | "kontext" | "speicher")
                        {
                            v.breite = neu;
                        }
                        continue;
                    }
                    Ok(None) => {}
                    Err(e) => {
                        v.grund = e;
                        return;
                    }
                }
            }
            if antwort.is_ok() {
                self.schritt("Ergebnis sichern");
            }
            match self.speichern(antwort, index, paket) {
                Ok(erfolg) => {
                    transport_wiederholt = false;
                    v.bearbeitet = v.bearbeitet.saturating_add(n);
                    if erfolg {
                        if kurz {
                            v.kurz_belege = v.kurz_belege.saturating_add(n);
                        }
                        let dauer = beginn.elapsed();
                        if matches!(modus, "weiter" | "kurz") {
                            folge.paket(n, eingabe.len(), dauer, v.erfolgreich);
                        }
                        if laufzeit < PAKETSTART_BIS {
                            let warm = tempo::warmzeit(dauer, laden);
                            breite = anpassen(breite, n, warm, v.sparsam);
                            v.breite = breite;
                        }
                        v.erfolgreich = v.erfolgreich.saturating_add(n);
                        if !v.sparsam
                            && zeit_fuer_frage(start.elapsed())
                            && let Some(frage) = lernfrage.take()
                        {
                            self.schritt("Papierentscheidungen prüfen");
                            let _ = super::papierlernen::fragen(self, frage, Instant::now());
                            folge = tempo::Folge::default();
                        }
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

    fn wiederholen(
        &self,
        fehler: &str,
        n: usize,
        v: &mut Verlauf,
        wiederholt: &mut bool,
    ) -> Result<Option<usize>, &'static str> {
        let kleiner = (n / 2).max(1);
        match fehler {
            "speicher" if !v.sparsam => {
                v.sparsam = true;
                self.versuch_vorbereiten()?;
                Ok(Some(kleiner.min(SPARSAM_PAKET)))
            }
            "kontext" | "format" if n > 1 => Ok(Some(kleiner)),
            "frist" | "ollama" | "offline" if n > 1 && !*wiederholt => {
                self.versuch_vorbereiten()?;
                *wiederholt = true;
                Ok(Some(kleiner))
            }
            _ => Ok(None),
        }
    }

    fn versuch_vorbereiten(&self) -> Result<(), &'static str> {
        if !aufraeumen(&self.start, &self.daten) {
            return Err("entladung");
        }
        if self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        speicher::modell_notieren(&self.daten, &self.alias).map_err(|_| "ablage")
    }

    pub fn laufen(mut self) {
        let seit = Instant::now();
        let mut uhr = super::download::Uhr::neu(&self.a, Arc::clone(&self.abbruch), FRIST);
        let (breite, vorher_leer) = bilanz::start(&self.daten, self.zeit, JE_PAKET);
        let mut v = Verlauf {
            ausweichgrund: String::new(),
            breite,
            vorher_leer,
            bearbeitet: 0,
            erfolgreich: 0,
            sparsam: self.steuerung.sparsam,
            grund: "fertig",
            diagnose: None,
            vor_abbau: None,
            gpu_pause: None,
            kurz_belege: 0,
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
        let (entladen, verschoben) =
            if self.vorlage.offen.is_empty() && self.vorlage.vorbereitung.is_none() {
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
        match self
            .start
            .tentakel
            .beenden(v.grund != "abbau", v.erfolgreich > 0)
        {
            Ok(pause) => v.freigabe(entladen, pause),
            Err(_) if v.grund != "abbau" => v.grund = "tentakel",
            Err(_) => {}
        }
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
        match self.vorbereiten(v, uhr) {
            Ok(server) => {
                let seit = uhr.start;
                let vorbereitung_offen = self.vorlage.vorbereitung.as_ref().is_some_and(|frage| {
                    self.schritt("Nächsten Handelstag lokal vorbereiten");
                    super::vorbereitung::fragen(self, frage, seit).is_none()
                });
                if !v.sparsam
                    && self.abend.is_some()
                    && self.gross
                    && super::lernprobe::aktiv(&self.daten).is_some()
                {
                    self.schritt("S4 · Lerntexte vergleichen");
                    let _ = super::lernprobe::abends(self, seit, s4_bis(seit.elapsed()));
                }
                self.analysieren(seit, v);
                if vorbereitung_offen && v.grund == "fertig" {
                    v.grund = "vorbereitung";
                }
                if matches!(v.grund, "fertig" | "grenze" | "zeitfenster") {
                    self.schritt("Modell entladen");
                }
                // Bei Abbruch während eines Entladeversuchs den eigenen Server
                // direkt beenden, statt ein zweites Mal auf Statusantworten zu warten.
                let entladen =
                    !self.abbruch.load(Ordering::Acquire) && aufraeumen(&self.start, &self.daten);
                let beendet = server.stoppen();
                if let Err(code) = beendet {
                    v.stoppfehler(code);
                }
                (entladen || beendet.is_ok(), false)
            }
            Err(e) => {
                v.grund = if e == "frist" { "startfrist" } else { e };
                (true, e != "plattform")
            }
        }
    }

    fn planen(
        &self,
        v: &Verlauf,
        grund: &str,
        dauer: Duration,
        entladen: bool,
        kuehlung: Option<u64>,
        verschoben: bool,
    ) -> bool {
        let mut pause_gesichert = false;
        if let Some(mut steuerung) = Steuerung::laden(&self.daten) {
            let abstand = if steuerung == self.steuerung
                && steuerung.an
                && !steuerung.nur_abends
                && v.bearbeitet < self.vorlage.offen.len()
                && entladen
                && !verschoben
                && let Some(pause) = v.pause_fuer(grund)
                && let Some(reserve) = kuehlung
            {
                tempo::abstand(grund, v.erfolgreich, reserve, dauer, pause, v.vorher_leer)
            } else {
                None
            };
            steuerung.sperre_bis = naechste_pruefung(
                steuerung.sperre_bis,
                self.steuerung.sperre_bis,
                grund,
                dauer,
                abstand,
            );
            steuerung.sparsam = v.sparsam;
            if !verschoben {
                steuerung.abend = self.abend.or(steuerung.abend);
            }
            pause_gesichert = steuerung.speichern(&self.daten).is_ok();
        }
        pause_gesichert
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
        let grund = if v.grund == "abbau" {
            "abbau"
        } else if !entladen {
            "entladung"
        } else if matches!(v.grund, "laufgrenze" | "temperatur" | "kuehlpause") {
            v.grund
        } else if self.abbruch.load(Ordering::Acquire) {
            if a.vorrang { "vorrang" } else { "abbruch" }
        } else {
            v.grund
        };
        let pause_gesichert =
            self.planen(v, grund, dauer, entladen, a.gpu.laufreserve(), verschoben);
        a.betrieb = Betrieb::Ruhe;
        let rest = self.vorlage.offen.len().saturating_sub(v.bearbeitet);
        if rest == 0 && grund == "fertig" && !muster_fehler && self.vorlage.lernfrage.is_none() {
            a.leer = self.vorlage.stand;
        }
        let modell = if grund == "abbau" {
            // Ohne bestätigtes Prozessende ist der Zustand des Modells unbekannt.
            if entladen {
                "Das Ende des Ollama-Prozessbaums ist nicht bestätigt."
            } else {
                "Entladen und Ende des Ollama-Prozessbaums sind nicht bestätigt."
            }
        } else if entladen {
            "Kein eigenes Modell aus diesem Lauf aktiv."
        } else {
            "Entladen noch nicht bestätigt. DepotSchlopf prüft erneut."
        };
        let fehler = if pause_gesichert {
            ""
        } else {
            " Die neue Sperrfrist konnte nicht gespeichert werden."
        };
        if !self.vorlage.offen.is_empty() || self.vorlage.vorbereitung.is_some() {
            super::messung::erfassen(
                &self.daten,
                self.zeit,
                dauer,
                v.erfolgreich,
                v.bearbeitet.saturating_sub(v.erfolgreich),
                a.gpu.milliwh(),
            );
        }
        if !self.vorlage.offen.is_empty() {
            bilanz::sichern(
                &self.daten,
                self.zeit,
                dauer,
                rest,
                v.erfolgreich,
                v.breite,
                v.bearbeitet.saturating_sub(v.erfolgreich),
            );
        }
        // Nur dauerhaft gespeicherte Auswertungen zählen, auch bei späterem Abbruch.
        if v.erfolgreich > 0 {
            fortschritt::sichern(&self.daten, self.zeit, v.erfolgreich, rest, dauer);
        }
        let hinweis = if muster_fehler {
            " Langzeitprüfung unvollständig. Der letzte Musterstand bleibt unverändert."
        } else {
            ""
        };
        let ursache = v
            .vor_abbau
            .filter(|code| !matches!(*code, "fertig" | "grenze" | "zeitfenster"))
            .map_or_else(String::new, |code| format!("{} ", fehlertext(code)));
        let zusatz = if v.kurz_belege > 0 {
            format!(" In kurzen GPU-Fenstern ausgewertet · {}.", v.kurz_belege)
        } else {
            String::new()
        };
        let diagnose = match v.diagnose {
            Some(ollama::Stoppfehler::Windows) if v.gpu_pause.is_some() => NACHWEIS,
            Some(fehler) => fehler.text(),
            None => "",
        };
        let beleg = super::nutzung::beleg(&self.quelle, v.erfolgreich, &v.ausweichgrund);
        let text = format!(
            "{ursache}{}{diagnose} Schritt · {}. {} Belege ausgewertet, {} übersprungen. {rest} offen. Laufzeit {} ms. {modell}{zusatz}{fehler}{hinweis}{beleg}",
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

fn s4_bis(bisher: Duration) -> Duration {
    bisher
        .saturating_add(Duration::from_secs(90))
        .min(PAKETSTART_BIS)
}
fn zeit_fuer_frage(laufzeit: Duration) -> bool {
    laufzeit.saturating_add(Duration::from_secs(30)) < PAKETSTART_BIS
}

// Bei kleinem Rückstand ist schon das erste Paket das letzte. Vor einer
// anschließenden Papierprüfung das Modell nicht entladen und neu laden.
fn folgemodus(modus: &'static str, frage: bool, laufzeit: Duration) -> &'static str {
    if modus == "analyse" && frage && zeit_fuer_frage(laufzeit) {
        "weiter"
    } else {
        modus
    }
}

fn anpassen(breite: usize, n: usize, dauer: Duration, sparsam: bool) -> usize {
    let max = if sparsam { SPARSAM_PAKET } else { JE_PAKET };
    if n < breite {
        // Ein durch Inhalt oder Restbestand begrenztes Paket ist kein Vollversuch.
        breite
    } else if dauer >= Duration::from_secs(45) {
        (n / 2).max(1)
    } else if dauer <= Duration::from_secs(15) {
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
    assert_eq!(anpassen(5, 2, s(50), false), 5);
    assert_eq!(anpassen(3, 3, s(10), true), 3);
    assert_eq!(anpassen(1, 1, s(60), false), 1);
}

// Erst im nächsten Auftrag mit eigener GPU-Zusage auf Qwen 3.6 zurückfallen.
fn startfehler(
    klasse: &str,
    grund: &'static str,
    zustand: &Zustand,
    daten: &std::path::Path,
) -> &'static str {
    if klasse == "vier" && grund != "abbruch" {
        let reserve = super::wahl::Wahl::Reserve;
        zustand.lock().unwrap_or_else(PoisonError::into_inner).wahl = reserve;
        // Ein ungeklärtes Prozessende muss die GPU-Freigabe weiter sperren.
        if reserve.speichern(daten).is_err() && grund != "abbau" {
            return "ablage";
        }
    }
    grund
}

#[test]
fn qwen4_startfehler_merkt_reserve_auch_nach_neustart_vor() -> Result<(), String> {
    use super::wahl::Wahl;
    let daten = std::env::temp_dir().join(crate::neues_token());
    let zustand = Zustand::default();
    let wahl = || zustand.lock().unwrap_or_else(PoisonError::into_inner).wahl;
    for grund in [
        "tentakel",
        "installation",
        "offline",
        "port",
        "modell",
        "unbekannt",
    ] {
        zustand.lock().unwrap_or_else(PoisonError::into_inner).wahl = Wahl::Vier;
        Wahl::Vier.speichern(&daten)?;
        assert_eq!(startfehler("vier", "abbruch", &zustand, &daten), "abbruch");
        assert_eq!(startfehler("klein", grund, &zustand, &daten), grund);
        assert_eq!(wahl(), Wahl::Vier);
        assert_eq!(Wahl::laden(&daten, ""), Wahl::Vier);
        assert_eq!(startfehler("vier", grund, &zustand, &daten), grund);
        assert_eq!(wahl(), Wahl::Reserve);
        let nach_neustart = Wahl::laden(&daten, "");
        assert_eq!(nach_neustart, Wahl::Reserve);
        assert_eq!(nach_neustart.klasse("gross", true), "gross");
    }
    std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

fn modellklasse(frei_mib: u64) -> Option<&'static str> {
    match frei_mib {
        GROSS_MIB.. => Some("gross"),
        KLEIN_MIB.. => Some("klein"),
        _ => None,
    }
}

fn paketwahl<'a>(
    offen: &'a [Beleg],
    breite: usize,
    sparsam: bool,
    laufzeit: Duration,
    folge: &tempo::Folge,
    aktiv: impl FnOnce() -> bool,
) -> Option<(&'static str, &'a [Beleg], String)> {
    let spaet = laufzeit >= PAKETSTART_BIS;
    let (kurz, limit, bytes) = if spaet {
        if sparsam || !aktiv() {
            return None;
        }
        if let Some((n, bytes)) = folge.kurz(laufzeit) {
            (true, n.min(breite), bytes)
        } else {
            let (n, bytes) = folge.restpaket(laufzeit)?;
            (false, n.min(breite), bytes)
        }
    } else {
        (
            false,
            if sparsam {
                breite.min(SPARSAM_PAKET)
            } else {
                breite
            },
            usize::MAX,
        )
    };
    let grenze = bytes.min(if sparsam { 2800 } else { 5800 });
    for n in (1..=offen.len().min(limit)).rev() {
        let paket = offen.get(..n)?;
        let eingabe = belege::eingabe(paket);
        if eingabe.len() > grenze && (spaet || n > 1) {
            continue;
        }
        let modus = if kurz {
            "kurz"
        } else if sparsam && n < offen.len() {
            "sparfolge"
        } else if sparsam {
            "sparsam"
        } else if n == offen.len() {
            "analyse"
        } else {
            "weiter"
        };
        return Some((modus, paket, eingabe));
    }
    None
}

#[cfg(test)]
#[test]
fn paketwahl_haelt_kurze_fenster_vom_kaltstart_fern() -> Result<(), &'static str> {
    let belege = vec![
        Beleg {
            id: "test".into(),
            tag: Datum::lies("2026-12-27").ok_or("Tag")?,
            text: "Probe".into(),
            neuigkeit: Some("neu"),
        };
        10
    ];
    let mut folge = tempo::Folge::default();
    let wahl = |f: &tempo::Folge, t, sparsam, aktiv| {
        paketwahl(&belege, 10, sparsam, Duration::from_secs(t), f, || aktiv)
            .map(|(modus, p, _)| (modus, p.len()))
    };
    assert_eq!(wahl(&folge, 127, false, true), Some(("analyse", 10)));
    assert_eq!(wahl(&folge, 128, false, true), None);
    let bytes = belege::eingabe(belege.get(..2).ok_or("Belege")?).len();
    for _ in 0..2 {
        folge.merken(5, bytes, Duration::from_secs(8));
    }
    assert_eq!(wahl(&folge, 128, false, true), Some(("kurz", 2)));
    assert_eq!(wahl(&folge, 128, true, true), None);
    assert_eq!(wahl(&folge, 128, false, false), None);
    assert_eq!(wahl(&folge, 200, false, true), None);
    let mut warm = tempo::Folge::default();
    warm.bestaetigt(5, bytes, Duration::from_secs(40));
    assert_eq!(wahl(&warm, 130, false, true), Some(("weiter", 2)));
    assert_eq!(wahl(&warm, 130, false, false), None);
    assert_eq!(wahl(&warm, 155, false, true), None);
    assert_eq!(wahl(&warm, 130, true, true), None);
    assert_eq!(wahl(&warm, 10, true, true), Some(("sparfolge", 3)));
    Ok(())
}

#[cfg(test)]
#[test]
fn gpu_grenzen_verhindern_start_bei_knappem_vram() {
    assert_eq!(modellklasse(24_576), Some("gross"));
    assert_eq!(modellklasse(19_000), Some("klein"));
    assert_eq!(modellklasse(7168), Some("klein"));
    assert_eq!(modellklasse(7167), None);
}

// Nur die unveränderte eigene Reservierung neu planen.
// Spätere Sperren haben Vorrang.
fn naechste_pruefung(
    aktuell: i64,
    reserviert: i64,
    grund: &str,
    dauer: Duration,
    abstand: Option<i64>,
) -> i64 {
    if aktuell == reserviert
        && let Some(s) = abstand
    {
        return reserviert
            .saturating_sub(super::STARTABSTAND)
            .saturating_add(s);
    }
    if aktuell == reserviert && matches!(grund, "laden" | "downloadfrist") {
        let start = reserviert.saturating_sub(super::STARTABSTAND);
        return start
            .saturating_add(i64::try_from(dauer.as_secs()).unwrap_or(i64::MAX))
            .saturating_add(300);
    }
    aktuell.max(reserviert)
}
#[test]
fn nur_eigene_pause_neu_planen() {
    let d = Duration::from_secs(220);
    assert_eq!(naechste_pruefung(1800, 1800, "vorrang", d, Some(600)), 600);
    assert_eq!(naechste_pruefung(1900, 1800, "vorrang", d, Some(600)), 1900);
    assert_eq!(naechste_pruefung(1800, 1800, "vorrang", d, None), 1800);
    assert_eq!(naechste_pruefung(1800, 1800, "laden", d, None), 520);
    assert_eq!(naechste_pruefung(1900, 1800, "laden", d, None), 1900);
    assert_eq!(naechste_pruefung(1800, 1800, "kuehlpause", d, None), 1800);
}

#[test]
fn kaltstart_verkleinert_folgepaket_nur_bei_langsamer_auswertung() {
    let naechstes = |sek, laden| {
        anpassen(
            5,
            5,
            tempo::warmzeit(Duration::from_secs(sek), Duration::from_secs(laden)),
            false,
        )
    };
    assert_eq!(naechstes(52, 23), 5);
    assert_eq!(naechstes(52, 45), 5);
    assert_eq!(naechstes(52, 7), 2);
    assert_eq!(naechstes(52, 0), 2);
    assert_eq!(naechstes(52, 53), 2);
    assert_eq!(naechstes(15, 2), 6);
}

#[test]
fn letzte_auswertung_bleibt_nur_fuer_moegliche_papierfrage_warm() {
    let s = Duration::from_secs;
    assert_eq!(folgemodus("analyse", true, s(97)), "weiter");
    assert_eq!(folgemodus("analyse", true, s(98)), "analyse");
    assert_eq!(folgemodus("analyse", false, s(0)), "analyse");
    for modus in ["sparsam", "sparfolge", "weiter", "kurz"] {
        assert_eq!(folgemodus(modus, true, s(10)), modus);
    }
}

#[test]
fn nur_nachgewiesenes_baumende_erlaubt_fruehere_pruefung() {
    use ollama::Stoppfehler::{Aufseher, Frist, Vorzeitig, Windows};
    let s = Duration::from_secs;
    for (fehler, entladen, vorher, pause, takt) in [
        (Windows, true, "gpubudget", Some(s(420)), Some(600)),
        (Windows, true, "gpubudget", Some(s(540)), Some(713)),
        (Windows, true, "zeitfenster", Some(s(0)), Some(900)),
        (Windows, true, "grenze", Some(s(0)), Some(900)),
        (Windows, true, "fertig", Some(s(0)), Some(900)),
        (Windows, true, "zeitfenster", None, None),
        (Windows, false, "zeitfenster", Some(s(0)), None),
        (Frist, true, "zeitfenster", Some(s(0)), None),
        (Windows, true, "temperatur", Some(s(0)), None),
        (Windows, true, "gpubudget", None, None),
        (Windows, false, "gpubudget", Some(s(420)), None),
        (Windows, true, "frist", Some(s(420)), None),
        (Vorzeitig, true, "gpubudget", Some(s(420)), None),
        (Aufseher, true, "gpubudget", Some(s(420)), None),
        (Frist, true, "gpubudget", Some(s(420)), None),
    ] {
        let mut v = Verlauf {
            ausweichgrund: String::new(),
            bearbeitet: 5,
            erfolgreich: 5,
            sparsam: false,
            grund: vorher,
            diagnose: None,
            vor_abbau: None,
            gpu_pause: None,
            kurz_belege: 0,
            breite: 5,
            vorher_leer: false,
        };
        v.stoppfehler(fehler);
        v.freigabe(entladen, pause);
        let abstand = |reserve| {
            v.pause_fuer(v.grund)
                .and_then(|p| tempo::abstand(v.grund, v.erfolgreich, reserve, s(173), p, false))
        };
        assert_eq!(abstand(19), takt);
        assert_eq!(abstand(14), None);
        if takt == Some(900) {
            assert_eq!(abstand(20), Some(600));
            assert_eq!(v.grund, vorher);
            assert_eq!(v.pause_fuer("vorrang"), None);
        }
        assert_eq!(v.grund == "abbau", takt.is_none());
        assert_eq!(v.vor_abbau.is_some(), takt.is_none());
    }
}
