//! Ein einmaliger, lokal gespeicherter Vergleich. Keine Änderung der Modellwahl.
use super::{
    Dienst, Instant, Path, PoisonError, Zeitpunkt, auftrag, speicher, takt, tentakel, zeit_text,
};
use crate::werkbank::schreibe_ganz;

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::ChildStdin;

const DATEI: &str = "lokale-ki/nachtvergleich-v1";
const WARTET: &str = "Qwen 4 · Vergleich eingeplant. Der Rechner und der Dienst müssen nachts zwischen 1 und 5 Uhr laufen.";
const UNTERBROCHEN: &str = "Qwen 4 · Vergleich unterbrochen. Kein bestätigtes Ergebnis.";

#[derive(Default, Debug)]
pub(super) struct Plan {
    text: String,
    ab: Option<i64>,
    id: String,
    laeuft: bool,
    pipe: Option<ChildStdin>,
}

impl Plan {
    pub(super) fn status(&self) -> (&str, &str, bool, bool) {
        (&self.text, &self.id, self.laeuft, self.pipe.is_some())
    }
    pub(super) fn aktiv(&self) -> bool {
        self.laeuft
    }
    pub(super) fn geplant(&self) -> bool {
        self.ab.is_some()
    }
    pub(super) fn laden(daten: &Path) -> Self {
        let mut plan = Self::default();
        match speicher::datei(&daten.join(DATEI), 4096) {
            Ok(Some(s)) => {
                if let Some((zeit, text)) = s.split_once('\n')
                    && let Ok(ab) = zeit.parse::<i64>()
                    && ab >= 0
                {
                    plan.ab = Some(ab);
                    plan.text = text.into();
                } else {
                    plan.text = s;
                }
            }
            Ok(None) => {
                let test = daten.join("lokal/qwen4-messung");
                if test.join("modelle").is_dir()
                    || ["manifests/registry.ollama.ai", "manifests-v2/ollama.com"]
                        .iter()
                        .any(|basis| {
                            test.join("eingang")
                                .join(basis)
                                .join("library/qwen4/35b-a3b-q4_K_M")
                                .is_file()
                        })
                {
                    plan.text =
                        "Qwen 4 · Testdateien vorhanden. Vergleich kann eingeplant werden.".into();
                }
            }
            Err(_) => plan.text = "Nachtauftrag nicht lesbar.".into(),
        }
        if !plan.text.is_empty() {
            plan.id = crate::neues_token();
        }
        plan
    }
    fn speichern(&mut self, daten: &Path, ab: Option<i64>, text: String) {
        let s = ab.map_or_else(|| text.clone(), |n| format!("{n}\n{text}"));
        *self = Self::default();
        if schreibe_ganz(&daten.join(DATEI), &s).is_err() {
            self.text = format!("Speicherfehler · Nachtstatus nicht gesichert. {text}");
            return;
        }
        self.ab = ab;
        self.text = text;
        self.id = crate::neues_token();
    }
    pub(super) fn planen(&mut self, daten: &Path) {
        if !self.geplant() && !self.aktiv() {
            self.speichern(daten, Some(0), WARTET.into());
        }
    }
    pub(super) fn stoppen(&mut self, daten: &Path, id: Option<&str>) {
        if id != Some(self.id.as_str()) {
            return;
        }
        if self.laeuft {
            self.pipe = None;
            self.text = "Vergleich wird beendet …".into();
        } else if self.geplant() {
            self.speichern(daten, None, "Qwen 4 · Nachtvergleich abgewählt.".into());
        }
    }
    fn faellig(&self, jetzt: Zeitpunkt) -> bool {
        self.ab.is_some_and(|ab| jetzt.sekunden() >= ab)
            && jetzt
                .in_frankfurt()
                .is_some_and(|(_, h, m, _, _)| (1..4).contains(&h) || h == 4 && m < 35)
    }
}

pub(super) fn takt(d: &Dienst, jetzt: Zeitpunkt) {
    let Ok(mut a) = d.lokale_ki.try_lock() else {
        return;
    };
    if a.aktiv() || !a.nacht.faellig(jetzt) || !takt::frei(d) {
        return;
    }
    starten(d, &mut a, jetzt, false);
}

pub(super) fn starten(d: &Dienst, a: &mut super::Anzeige, jetzt: Zeitpunkt, sofort: bool) {
    let modus = if sofort { "--jetzt" } else { "--nacht" };
    let daten = d.wurzel.join("daten");
    // Nur ein automatischer Start verbraucht einen Nachtversuch. Auch bei
    // Dienstende bleibt die ursprüngliche Frist (0 = erster Versuch) erhalten.
    let behalten = if sofort { a.nacht.ab } else { None };
    let wiederholen = !sofort && a.nacht.ab == Some(0);
    a.nacht.speichern(&daten, behalten, UNTERBROCHEN.into());
    if a.nacht.id.is_empty() {
        return;
    }
    let start = d.lokale_ki_starter();
    let Ok(mut kind) = start.starten("qwen4-messung", Some(modus), true) else {
        a.nacht.speichern(
            &daten,
            behalten,
            "Qwen 4 · Messprogramm konnte nicht starten.".into(),
        );
        return;
    };
    let (Some(mut pipe), Some(lesen)) = (kind.stdin.take(), kind.stderr.take()) else {
        let _ = kind.kill();
        let _ = kind.wait();
        return;
    };
    if pipe.write_all(b"START").is_err() {
        drop(pipe);
        let _ = kind.wait();
        return;
    }
    a.nacht.pipe = Some(pipe);
    a.nacht.laeuft = true;
    a.nacht.text = "Qwen 4 · Testdateien und Stichprobe werden geprüft.".into();
    let ort = daten.clone();
    if std::thread::Builder::new()
        .spawn(move || {
            begleiten(&start, &ort, &mut kind, lesen, jetzt, wiederholen);
        })
        .is_err()
    {
        a.nacht.speichern(&daten, behalten, UNTERBROCHEN.into());
    }
}

fn begleiten(
    start: &super::LokaleKiStart,
    ort: &Path,
    kind: &mut std::process::Child,
    lesen: std::process::ChildStderr,
    jetzt: Zeitpunkt,
    wiederholen: bool,
) {
    let mut gpu = Freigabe::default();
    let mut grund = String::new();
    let mut resultat = None;
    let mut fehler = None;
    for zeile in BufReader::new(lesen).lines().map_while(Result::ok) {
        if let Some(text) = zeile.strip_prefix("Ergebnis ") {
            resultat = Some(text.chars().take(500).collect::<String>());
        } else if let Some(text) = zeile.strip_prefix("Qwen-Messung gestoppt · ") {
            grund = text.chars().take(180).collect();
        } else if zeile.starts_with("GPU") && fehler.is_none() {
            match gpu.schritt(&start.tentakel, &zeile) {
                Ok(ms) => {
                    let mut a = start.messung.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(pipe) = a.nacht.pipe.as_mut() {
                        if pipe.write_all(&ms.to_le_bytes()).is_err() {
                            a.nacht.pipe = None;
                        } else {
                            a.nacht.text = format!(
                                "Qwen 4 · Vergleich läuft · {} von 2 Modellen geprüft.",
                                gpu.fertig
                            );
                        }
                    }
                }
                Err(e) => {
                    fehler = Some(if e.starts_with("TENTAKEL ") {
                        let modell = if gpu.fertig == 0 {
                            "Qwen 4"
                        } else {
                            "Qwen 3.6"
                        };
                        format!("{modell} · {e}")
                    } else {
                        e.to_owned()
                    });
                    start
                        .messung
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .nacht
                        .pipe = None;
                }
            }
        }
    }
    let ok = kind.wait().is_ok_and(|s| s.success());
    if gpu.offen {
        let _ = start.tentakel.beenden(false, false);
    }
    let mut a = start.messung.lock().unwrap_or_else(PoisonError::into_inner);
    let ende = crate::jetzt().unwrap_or(jetzt);
    let abbruch = a.nacht.pipe.is_none() && fehler.is_none();
    let erfolg = ok && !abbruch && fehler.is_none() && gpu.fertig == 2 && !gpu.offen;
    let bericht = resultat.filter(|s| erfolg && !s.trim().is_empty());
    let behalten = if bericht.is_none() { a.nacht.ab } else { None };
    let (ab, text) = abschluss(
        ende,
        !wiederholen,
        abbruch,
        fehler.as_deref().unwrap_or(&grund),
        bericht,
    );
    a.nacht.speichern(ort, behalten.or(ab), text);
}

fn abschluss(
    zeit: Zeitpunkt,
    wiederholt: bool,
    abbruch: bool,
    grund: &str,
    resultat: Option<String>,
) -> (Option<i64>, String) {
    let datum = zeit_text(zeit);
    if abbruch {
        return (None, format!("Qwen 4 · {datum} · Vergleich abgebrochen."));
    }
    if let Some(text) = resultat {
        return (
            None,
            format!(
                "Qwen 4 · {datum} · {text}. Nur Antwortformat und Laufzeit bewertet. Modellwahl unverändert."
            ),
        );
    }
    if !wiederholt
        && matches!(
            grund,
            "Zeitfenster"
                | "30 Minuten Kühlpause"
                | "Kühlpause"
                | "GPU belegt"
                | "gpubelegt"
                | "gpubudget"
                | "gpuvorrang"
                | "Papierjournal geändert"
                | "Papierlauf aktiv"
                | "Dienst aktiv"
        )
    {
        return (
            Some(zeit.sekunden().saturating_add(1800)),
            format!(
                "Qwen 4 · {datum} · {grund}. Ein weiterer Versuch folgt nach mindestens 30 Minuten im Nachtfenster."
            ),
        );
    }
    let grund = if grund.is_empty() {
        "Kein vollständiger Bericht"
    } else {
        grund
    };
    (
        None,
        format!(
            "Qwen 4 · {datum} · Vergleich nicht abgeschlossen · {grund}. Modellwahl unverändert."
        ),
    )
}

#[derive(Default)]
struct Freigabe {
    offen: bool,
    bis: Option<Instant>,
    fertig: u8,
    quittiert: bool,
}

// Nur den Sammelfehler ersetzen. Die Wiederholungslogik braucht die
// ursprünglichen Gründe für belegte Karten, Vorrang und Zeitbudget.
fn schrittfehler(schritt: &'static str) -> impl FnOnce(&'static str) -> &'static str {
    move |grund| if grund == "tentakel" { schritt } else { grund }
}

impl Freigabe {
    fn schritt(&mut self, gpu: &tentakel::Steuerung, s: &str) -> Result<u64, &'static str> {
        if s == "GPU-Fertig" && self.offen && !self.quittiert {
            if let Some(bis) = self.bis.take() {
                gpu.fertig(bis)
                    .map_err(schrittfehler("TENTAKEL 25 · Schrittende fehlgeschlagen"))?;
            }
            self.quittiert = true;
            return Ok(0);
        }
        if s == "GPU-Ende" && self.offen && self.quittiert {
            self.quittiert = false;
            self.offen = false;
            gpu.beenden(true, false).map_err(schrittfehler(
                "TENTAKEL 26 · Abschluss und Freigabe fehlgeschlagen",
            ))?;
            self.fertig = self.fertig.saturating_add(1);
            return Ok(0);
        }
        let mut teile = s.split_whitespace();
        if self.offen || teile.next() != Some("GPU") {
            return Err("GPU-Protokoll");
        }
        let pid = teile
            .next()
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| *n > 0)
            .ok_or("GPU-Prozess")?;
        let mut karte = Some(teile.next().ok_or("GPU-Karte")?.to_owned());
        let mib = auftrag::GROSS_MIB;
        let kennung = match (self.fertig, teile.next()) {
            (0, Some("qwen4:35b-a3b-q4_K_M")) => 0x4453_5157_3400_0000 | mib,
            (1, Some(n)) if n == depot_kern::modelle::LOKAL_GROSS.0 => 0x4445_504f_0000_0000 | mib,
            _ => return Err("GPU-Modellfolge"),
        };
        if teile.next().is_some() {
            return Err("GPU-Protokoll");
        }
        self.offen = true;
        gpu.reserviere_modell(mib, &mut karte, kennung)
            .map_err(schrittfehler("TENTAKEL 21 · Reservierung fehlgeschlagen"))?;
        gpu.prozess_anmelden(Some(pid)).map_err(schrittfehler(
            "TENTAKEL 22 · Prozessanmeldung fehlgeschlagen",
        ))?;
        self.bis = gpu
            .fenster("modellpruefen", || Ok(()))
            .map_err(schrittfehler("TENTAKEL 23 · Zeitfenster fehlgeschlagen"))?;
        if let Some(bis) = self.bis {
            gpu.gestartet(bis).map_err(schrittfehler(
                "TENTAKEL 24 · Startbestätigung fehlgeschlagen",
            ))?;
            return u64::try_from(bis.saturating_duration_since(Instant::now()).as_millis())
                .ok()
                .filter(|n| *n > 0)
                .ok_or("GPU-Frist");
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Datum;

    #[test]
    fn diagnose_bewahrt_wiederholungsgruende() {
        for grund in ["gpubelegt", "gpubudget", "gpuvorrang", "gpuwechsel"] {
            assert_eq!(schrittfehler("Zeitfenster")(grund), grund);
        }
        assert_eq!(schrittfehler("Zeitfenster")("tentakel"), "Zeitfenster");
    }

    #[test]
    fn fenster_pause_abbruch_und_neustart() -> Result<(), String> {
        let daten = std::env::temp_dir().join(crate::neues_token());
        let zeit =
            |h, m| Zeitpunkt::neu(Datum::neu(2027, 1, 1).ok_or("Tag")?, h, m, 0).ok_or("Uhr");
        let mut plan = Plan::laden(&daten);
        assert!(!plan.faellig(zeit(0, 0)?));
        plan.planen(&daten);
        let id = plan.id.clone();
        let mut neu = Plan::laden(&daten);
        neu.stoppen(&daten, Some(&id));
        assert!(neu.faellig(zeit(0, 0)?));
        assert!(neu.faellig(zeit(3, 34)?));
        assert!(!neu.faellig(zeit(3, 35)?));
        assert!(!neu.faellig(zeit(4, 0)?));
        let (ab, text) = abschluss(zeit(0, 10)?, false, false, "Zeitfenster", None);
        neu.speichern(&daten, ab, text);
        let mut neu = Plan::laden(&daten);
        assert!(!neu.faellig(zeit(0, 39)?));
        assert!(neu.faellig(zeit(0, 40)?));
        assert!(
            abschluss(zeit(1, 0)?, true, false, "Zeitfenster", None)
                .0
                .is_none()
        );
        assert!(
            abschluss(zeit(1, 0)?, false, true, "Zeitfenster", None)
                .0
                .is_none()
        );
        let id = neu.id.clone();
        neu.stoppen(&daten, Some(&id));
        assert!(!Plan::laden(&daten).geplant());
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }
    #[test]
    fn kein_erfolg_bei_abbruch_oder_fehlendem_bericht() -> Result<(), String> {
        let zeit = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Uhr")?;
        assert!(
            abschluss(zeit, false, true, "", Some("Erfolg".into()))
                .1
                .contains("abgebrochen")
        );
        assert!(
            abschluss(zeit, false, false, "", None)
                .1
                .contains("Kein vollständiger Bericht")
        );
        Ok(())
    }
}
