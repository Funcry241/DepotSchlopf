use std::path::PathBuf;
use std::sync::{
    Arc, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use depot_kern::{Datum, Zeitpunkt, json::Json};

use super::{
    Betrieb, JE_PAKET, LokaleKiStart, PAKETE, PAUSE, Steuerung, Vorschau, Zustand, aufraeumen,
    belege::{self, Beleg, Ergebnis},
    fehlertext, ollama, speicher,
};

const FRIST: Duration = Duration::from_secs(480);
const SPARSAM_PAKET: usize = 3;

pub(super) struct Auftrag {
    pub a: Zustand,
    pub start: LokaleKiStart,
    pub daten: PathBuf,
    pub vorlage: Vorschau,
    pub steuerung: Steuerung,
    pub alias: String,
    pub quelle: String,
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

impl Auftrag {
    fn auswerten(
        &self,
        paket: &[Beleg],
        letzter: bool,
        sparsam: bool,
    ) -> Result<Ergebnis, &'static str> {
        let modus = if sparsam {
            "sparsam"
        } else if letzter {
            "analyse"
        } else {
            "weiter"
        };
        let j = ollama::aufrufen(
            &self.start,
            modus,
            Some(&self.alias),
            Some(&belege::eingabe(paket)),
            Some(&self.abbruch),
        )?;
        let text = j.feld("antwort").and_then(Json::text).ok_or("format")?;
        belege::ergebnis(text, paket).ok_or("format")
    }

    fn vorbereiten(&mut self) -> Result<ollama::Server, &'static str> {
        let start = &self.start;
        let gpu = ollama::befehl(start, "gpu", None, None)?;
        let platz = gpu.feld("frei_mib").and_then(Json::anzahl).ok_or("gpu")?;
        let klasse = modellklasse(platz).ok_or("gpu")?;
        let (server, aktiver_start, alias, quelle) =
            ollama::Server::vorbereiten(start, klasse, &self.abbruch)?;
        if !aufraeumen(&aktiver_start, &self.daten) {
            return Err("entladung");
        }
        speicher::modell_notieren(&self.daten, &alias).map_err(|_| "ablage")?;
        self.start = aktiver_start;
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
        if a.betrieb == Betrieb::Abbruch {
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
        let mut transport_wiederholt = false;
        for index in 0..PAKETE {
            if self.abbruch.load(Ordering::Acquire) || start.elapsed() >= FRIST {
                v.grund = if self.abbruch.load(Ordering::Acquire) {
                    "abbruch"
                } else {
                    "frist"
                };
                return;
            }
            let Some(offen) = self.vorlage.offen.get(v.bearbeitet..) else {
                return;
            };
            let n = breitengrenze(offen, breite, v.sparsam);
            let Some(paket) = offen.get(..n).filter(|p| !p.is_empty()) else {
                return;
            };
            let antwort = self.auswerten(paket, n == offen.len(), v.sparsam);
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
            match self.speichern(antwort, index, paket) {
                Ok(erfolg) => {
                    transport_wiederholt = false;
                    v.bearbeitet = v.bearbeitet.saturating_add(n);
                    if erfolg {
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
        if self.abbruch.load(Ordering::Acquire) {
            return Err("abbruch");
        }
        speicher::modell_notieren(&self.daten, &self.alias).map_err(|_| "ablage")
    }

    pub fn laufen(mut self) {
        let seit = Instant::now();
        let mut v = Verlauf {
            bearbeitet: 0,
            erfolgreich: 0,
            sparsam: self.steuerung.sparsam,
            grund: "fertig",
        };
        let (entladen, verschoben) = match self.vorbereiten() {
            Ok(server) => {
                self.analysieren(Instant::now(), &mut v);
                let entladen = aufraeumen(&self.start, &self.daten);
                let beendet = server.stoppen();
                if beendet.is_err() {
                    v.grund = "abbau";
                }
                (entladen || beendet.is_ok(), false)
            }
            Err(e) => {
                v.grund = e;
                (true, e != "plattform")
            }
        };
        self.abschliessen(seit, &v, entladen, verschoben);
    }

    fn abschliessen(self, start: Instant, v: &Verlauf, entladen: bool, verschoben: bool) {
        let mut a = self.a.lock().unwrap_or_else(PoisonError::into_inner);
        let mut pause_gesichert = false;
        if let Some(mut steuerung) = Steuerung::laden(&self.daten) {
            steuerung.sperre_bis = self
                .zeit
                .sekunden()
                .saturating_add(i64::try_from(start.elapsed().as_secs()).unwrap_or_default())
                .saturating_add(PAUSE);
            steuerung.sparsam = v.sparsam;
            if !verschoben {
                steuerung.abend = self.abend.or(steuerung.abend);
            }
            pause_gesichert = steuerung.speichern(&self.daten).is_ok();
        }
        a.betrieb = Betrieb::Ruhe;
        a.vorschau = Some(Vorschau {
            offen: self.vorlage.offen.into_iter().skip(v.bearbeitet).collect(),
        });
        let grund = if self.abbruch.load(Ordering::Acquire) {
            "abbruch"
        } else {
            v.grund
        };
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
        let text = format!(
            "{} {} Belege ausgewertet, {} übersprungen. {modell}{fehler}",
            fehlertext(grund),
            v.erfolgreich,
            v.bearbeitet.saturating_sub(v.erfolgreich)
        );
        let _ = speicher::ausgang_sichern(&self.daten, &format!("{} · {text}", self.zeit));
    }
}

fn modellklasse(frei_mib: u64) -> Option<&'static str> {
    match frei_mib {
        20_480.. => Some("gross"),
        7_168.. => Some("klein"),
        _ => None,
    }
}

fn breitengrenze(offen: &[Beleg], breite: usize, sparsam: bool) -> usize {
    let grenze = if sparsam { 2800 } else { 5800 };
    let mut n = offen.len().min(breite);
    while n > 1
        && offen
            .get(..n)
            .is_some_and(|p| belege::eingabe(p).len() > grenze)
    {
        n = n.saturating_sub(1);
    }
    n
}

#[cfg(test)]
#[test]
fn gpu_grenzen_verhindern_start_bei_knappem_vram() {
    assert_eq!(modellklasse(24_576), Some("gross"));
    assert_eq!(modellklasse(19_000), Some("klein"));
    assert_eq!(modellklasse(7168), Some("klein"));
    assert_eq!(modellklasse(7167), None);
}
