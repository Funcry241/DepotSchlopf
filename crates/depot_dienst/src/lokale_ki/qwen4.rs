//! Erst ein erfolgreicher Transfer plant den Nachtvergleich ein.
use super::{Anzeige, Dienst, PoisonError, download, maskiere};
use std::io::Write as _;
use std::path::Path;
use std::process::ChildStdin;
use std::time::Instant;

#[derive(Debug, Default)]
pub(super) struct Stand {
    lauf: Option<String>,
    leitung: Option<ChildStdin>,
    meldung: String,
    vorhanden: u64,
    platz: Option<(Instant, Option<u64>)>,
    misst: bool,
}

impl Stand {
    pub(super) fn status(&self) -> (Option<&str>, bool, &str, Option<u64>, bool) {
        (
            self.lauf.as_deref(),
            self.leitung.is_some(),
            &self.meldung,
            self.platz.and_then(|p| p.1),
            self.misst,
        )
    }
    pub(super) fn aktiv(&self) -> bool {
        self.lauf.is_some()
    }

    pub(super) fn abbrechen(&mut self, lauf: Option<&str>) {
        if self.aktiv() && self.lauf.as_deref() == lauf {
            self.leitung = None;
        }
    }

    pub(super) fn laden(daten: &Path) -> Self {
        let pfad = daten.join("lokal/qwen4-messung/eingang/blobs");
        let vorhanden = std::fs::read_dir(pfad)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|f| {
                f.file_type().is_ok_and(|t| t.is_file())
                    && f.file_name()
                        .to_str()
                        .is_some_and(|s| s.starts_with("sha256-") && !s.contains("-partial-"))
            })
            .filter_map(|f| f.metadata().ok())
            .fold(0_u64, |sum, m| sum.saturating_add(m.len()));
        Self {
            vorhanden,
            ..Self::default()
        }
    }
}
pub(super) fn start(d: &Dienst, a: &mut Anzeige) {
    let auftrag = d.lokale_ki_starter();
    let daten = d.wurzel.join("daten");
    let mut fehler = Stand {
        vorhanden: a.qwen.vorhanden,
        meldung: "Qwen-4-Download konnte nicht gestartet werden.".into(),
        ..Stand::default()
    };
    let Ok(mut kind) = auftrag.starten("qwen4-download", Some("--schaltwarte"), true) else {
        a.qwen = fehler;
        return;
    };
    let (Some(mut leitung), Some(pipe)) = (kind.stdin.take(), kind.stderr.take()) else {
        let _ = kind.kill();
        let _ = kind.wait();
        a.qwen = fehler;
        return;
    };
    if leitung.write_all(b"START").is_err() {
        drop(leitung);
        let _ = kind.wait();
        a.qwen = fehler;
        return;
    }
    a.transfer = None;
    a.qwen = Stand {
        lauf: Some(crate::neues_token()),
        leitung: Some(leitung),
        ..Stand::default()
    };
    if std::thread::Builder::new()
        .spawn(move || {
            use std::io::{BufRead as _, BufReader};
            let mut grund = String::new();
            for zeile in BufReader::new(pipe).lines().map_while(Result::ok) {
                if let Some(t) = download::Transfer::lesen(&zeile) {
                    auftrag
                        .messung
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .transfer = Some(t);
                } else if let Some(g) = zeile.strip_prefix("Qwen-4-Download beendet · ") {
                    grund = g.chars().take(180).collect();
                }
            }
            let ok = kind.wait().is_ok_and(|s| s.success());
            let rest = Stand::laden(&daten);
            let mut a = auftrag
                .messung
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let meldung = if ok && a.qwen.leitung.is_some() {
                a.nacht.planen(&daten);
                String::new()
            } else if a.qwen.leitung.is_none() {
                "Abbruch".into()
            } else if grund.is_empty() {
                "Download fehlgeschlagen. Testeingang prüfen.".into()
            } else {
                grund
            };
            a.transfer = None;
            a.qwen = Stand { meldung, ..rest };
        })
        .is_err()
    {
        fehler.meldung = "Downloadüberwachung fehlgeschlagen. Abbruch angefordert.".into();
        a.qwen = fehler;
    }
}

const LINK: &str = r#"<a href="/einrichtung#qwen4">Zur Einrichtung</a>"#;
const PLAN: &str =
    "Vergleich heute Nacht zwischen 1 und 5 Uhr, PC anlassen und DepotSchlopf geöffnet lassen.";
const NEU: &str = "Qwen 4 herunterladen";
const WEITER: &str = "Weiterladen";
const NACHT: &str = "Nachtvergleich einplanen";

pub(super) struct Ansicht<'a> {
    text: String,
    knopf: Option<(&'static str, &'static str, Option<&'a str>)>,
    technik: &'a str,
    noetig: bool,
}

pub(super) fn sofort_id(a: &Anzeige) -> Option<&str> {
    let (text, id, ..) = a.nacht.status();
    (!a.aktiv() && !text.is_empty() && !id.is_empty() && a.qwen.meldung.is_empty()).then_some(id)
}

impl Ansicht<'_> {
    pub(super) fn link(&self) -> String {
        if self.technik.contains("Technische Kriterien erfüllt") && ergebnis(self.technik).is_some()
        {
            return format!("<p>Vergleich abgeschlossen · {LINK}</p>");
        }
        format!("<p>Vergleich · {} {LINK}</p>", maskiere(&self.text))
    }
    fn formular(&self, a: &Anzeige, token: &str) -> String {
        use std::fmt::Write as _;
        let mut html = format!(r#"<p role="status">{}</p>"#, maskiere(&self.text));
        if self.technik.contains("Qwen 4 kalt ") || self.technik.contains("Nur Antwortformat") {
            html.push_str(&super::vergleichsgrafik::grafik(self.technik));
        }
        if a.qwen.aktiv() {
            if let Some(t) = &a.transfer {
                let rest = if t.bytes == t.gesamt {
                    "Download wird geprüft".to_owned()
                } else if t.rate == 0 {
                    "Restzeit wird berechnet …".into()
                } else {
                    let sek = t.gesamt.saturating_sub(t.bytes).div_ceil(t.rate);
                    if sek < 60 {
                        format!("noch etwa {sek} s")
                    } else {
                        format!("noch etwa {} Min.", sek.div_ceil(60))
                    }
                };
                let _ = write!(
                    html,
                    r#"<progress aria-label="Qwen 4 herunterladen" max="{}" value="{}"></progress><p>{} von {} GB · {rest}</p>"#,
                    t.gesamt,
                    t.bytes,
                    gb(t.bytes),
                    gb(t.gesamt)
                );
            } else {
                html.push_str(r#"<progress aria-label="Download vorbereiten"></progress>"#);
            }
        }
        if let Some(id) = sofort_id(a) {
            html.push_str("<p>Während des Handels kann die lokale Zuarbeit bis zu 25 Minuten pausieren. Jede Änderung am Papierjournal bricht den Test ab.</p>");
            if a.nacht.geplant() {
                html.push_str("<p>Nur ein erfolgreicher Soforttest erledigt den Nachtauftrag. Bei Abbruch oder Fehler bleibt er eingeplant.</p>");
            }
            let _ = write!(
                html,
                r#"<form method="post" action="/neuroschlopf/lokal"><input type="hidden" name="t" value="{}"><input type="hidden" name="lauf" value="{}"><button name="aktion" value="qwen4-jetzt">Jetzt testen</button></form>"#,
                maskiere(token),
                maskiere(id)
            );
        }
        if let Some((aktion, titel, id)) = self.knopf {
            if aktion == "qwen4-start" {
                let frei = match a.qwen.platz {
                    _ if a.qwen.misst => "Freier Platz wird geprüft …".into(),
                    Some((_, Some(n))) => format!("{} GB frei", gb(n)),
                    Some((_, None)) => "Freier Platz nicht ermittelbar".into(),
                    None => "Freier Platz wird geprüft …".into(),
                };
                let bedarf = 45_000_000_000_u64
                    .saturating_sub(a.qwen.vorhanden)
                    .max(5_000_000_000);
                let _ = write!(
                    html,
                    "<p>{frei} · {} GB für den Download einschließlich Reserve benötigt.</p>",
                    gb(bedarf.div_ceil(100_000_000).saturating_mul(100_000_000))
                );
            }
            let stopp = if aktion == "qwen4-stopp" {
                " data-qwen-stopp"
            } else {
                ""
            };
            let _ = write!(
                html,
                r#"<form method="post" action="/neuroschlopf/lokal"{stopp}><input type="hidden" name="t" value="{}">"#,
                maskiere(token)
            );
            if let Some(id) = id {
                let _ = write!(
                    html,
                    r#"<input type="hidden" name="lauf" value="{}">"#,
                    maskiere(id)
                );
            }
            let _ = write!(
                html,
                r#"<button name="aktion" value="{aktion}">{titel}</button></form>"#
            );
        }
        if !self.technik.is_empty() {
            let _ = write!(
                html,
                r#"<details id="qwen4-technik"><summary>Technische Details</summary><pre>{}</pre><button type="button" data-protokoll-kopieren>Details kopieren</button> <span role="status"></span></details>"#,
                maskiere(&depot_kern::geheimnis::maskiere(self.technik))
            );
        }
        html
    }
}

fn gb(n: u64) -> String {
    let zehntel = n.saturating_add(50_000_000) / 100_000_000;
    format!("{},{}", zehntel / 10, zehntel % 10)
}

pub(super) fn zustand(a: &Anzeige) -> Ansicht<'_> {
    let q = &a.qwen;
    let (nacht, id, aktiv, pipe) = a.nacht.status();
    let mut bild = Ansicht {
        text: String::new(),
        knopf: None,
        technik: "",
        noetig: false,
    };
    if let Some(lauf) = q.lauf.as_deref() {
        if q.leitung.is_none() {
            bild.text = "Download wird abgebrochen …".into();
        } else {
            bild.text =
                "Download läuft. Anschließend wird der Nachtvergleich automatisch eingeplant."
                    .into();
            bild.knopf = Some(("qwen4-stopp", "Download abbrechen", Some(lauf)));
        }
    } else if aktiv || a.nacht.geplant() {
        bild.text = if aktiv {
            nacht.trim_start_matches("Qwen 4 · ").to_owned()
        } else if nacht.contains("unterbrochen")
            || nacht.contains("abgebrochen")
            || nacht.contains("nicht abgeschlossen")
            || nacht.contains("nicht starten")
        {
            bild.technik = nacht;
            "Soforttest nicht abgeschlossen. Der Nachtvergleich bleibt eingeplant. Lass Rechner und Dienst zwischen 1 und 5 Uhr laufen.".into()
        } else if nacht.contains("weiterer Versuch") {
            bild.technik = nacht;
            "Vergleich pausiert. Ein weiterer Versuch folgt nach mindestens 30 Minuten zwischen 1 und 5 Uhr. PC anlassen.".into()
        } else {
            PLAN.into()
        };
        if !aktiv || pipe {
            bild.knopf = Some((
                "nacht-stopp",
                if aktiv {
                    "Vergleich abbrechen"
                } else {
                    "Nachtvergleich abbrechen"
                },
                Some(id),
            ));
        }
    } else if !nacht.is_empty() && q.meldung.is_empty() {
        if let Some(satz) = ergebnis(nacht) {
            bild.text = satz;
            bild.technik = nacht;
        } else if nacht.contains("Nur Antwortformat") {
            bild.text = "Vergleich abgeschlossen. Die Messwerte stehen in der Einrichtung.".into();
            bild.technik = nacht;
        } else {
            bild.noetig = true;
            bild.text = if nacht.contains("Testdateien vorhanden") {
                "Download vorhanden. Teste jetzt oder plane den Nachtvergleich ein.".into()
            } else {
                bild.technik = nacht;
                format!("Vergleich abgebrochen. {}", hilfe(nacht, true))
            };
        }
        let titel = if bild.noetig {
            NACHT
        } else {
            "Vergleich wiederholen (heute Nacht)"
        };
        bild.knopf = Some(("nacht-plan", titel, Some(id)));
    } else {
        let weiter = q.vorhanden > 0;
        bild.knopf = Some(("qwen4-start", if weiter { WEITER } else { NEU }, None));
        bild.noetig = weiter || !q.meldung.is_empty();
        bild.text = if !q.meldung.is_empty() {
            if q.meldung != "Abbruch" {
                bild.technik = &q.meldung;
            }
            format!("Download abgebrochen. {}", hilfe(&q.meldung, false))
        } else if weiter {
            "Download unvollständig. Klicke auf „Weiterladen“.".into()
        } else {
            "Rund 37 GB. Nach dem Download vergleicht DepotSchlopf beide Modelle automatisch zwischen 1 und 5 Uhr.".into()
        };
    }
    bild
}

fn hilfe(grund: &str, nacht: bool) -> &'static str {
    let g = grund.to_lowercase();
    if g.contains("platz") || g.contains("45 gb") || g.contains("reserve") {
        "Schaffe freien Speicherplatz auf dem Datenlaufwerk und versuche es erneut."
    } else if g.contains("laufzeit") || g.contains("installation") {
        "Prüfe, ob Ollama ab Version 0.40.21 installiert ist."
    } else if g.contains("abdruck") || g.contains("manifest") || g.contains("prüfsumme") {
        "Details kopieren und an uns geben."
    } else if g.contains("registry") || g.contains("abruf") {
        "Prüfe die Internetverbindung und versuche es erneut."
    } else if g.contains("kühlpause") {
        "Warte nach dem letzten Test 30 Minuten und versuche es erneut."
    } else if g.contains("gpu") || g.contains("p40") {
        "Beende andere GPU-Aufgaben und versuche es erneut."
    } else if nacht {
        "Plane den Vergleich für die nächste Nacht erneut ein."
    } else {
        "Starte den Download erneut. Vorhandene Teile bleiben erhalten."
    }
}

// Auch Berichte aus der Version vor dem Umzug enthalten zwei gleich große Läufe pro Modell.
fn ergebnis(text: &str) -> Option<String> {
    let (urteil, werte) = text.split_once(" · Qwen 4 kalt ")?;
    let (neu, alt) = werte.split_once(" · Qwen 3.6 kalt ")?;
    let zeit = |s: &str| {
        let mut w = s
            .split("Ø ")
            .skip(1)
            .map(|t| t.split_once(" ms/Beleg")?.0.parse::<u64>().ok());
        let kalt = w.next()??;
        let warm = w.next()??;
        Some((kalt.checked_add(warm)?, kalt, warm))
    };
    let ((n, nk, nw), (a, ak, aw)) = (zeit(neu)?, zeit(alt)?);
    let tempo = if a == 0 && n > 0 {
        "benötigte mehr Zeit als Qwen 3.6".into()
    } else if n == a {
        "war in beiden Läufen zusammen gleich schnell wie Qwen 3.6".into()
    } else {
        let prozent = n
            .abs_diff(a)
            .saturating_mul(100)
            .saturating_add(a / 2)
            .checked_div(a)?;
        let zahl = if prozent == 0 {
            "unter 1".into()
        } else {
            prozent.to_string()
        };
        format!(
            "war im Mittel {zahl} % {} als Qwen 3.6",
            if n < a { "schneller" } else { "langsamer" }
        )
    };
    let urteil = if urteil.contains("Technische Kriterien erfüllt") {
        "Technische Kriterien erfüllt"
    } else {
        "Technische Kriterien nicht erfüllt"
    };
    Some(format!(
        "Qwen 4 {tempo}. Kaltstart {nk} gegenüber {ak} ms, Folgelauf {nw} gegenüber {aw} ms je Beleg. {urteil}."
    ))
}

pub(crate) fn hinweis(d: &Dienst) -> Option<String> {
    let a = d.lokale_ki.try_lock().ok()?;
    let b = zustand(&a);
    b.noetig.then(|| b.link())
}

pub(crate) fn einrichtung(d: &Dienst) -> String {
    let mut a = d.lokale_ki.lock().unwrap_or_else(PoisonError::into_inner);
    if !a.qwen.aktiv()
        && a.nacht.status().0.is_empty()
        && a.qwen
            .platz
            .is_none_or(|(t, _)| t.elapsed().as_secs() >= 60)
    {
        let jetzt = Instant::now();
        a.qwen.platz = Some((jetzt, None));
        #[cfg(windows)]
        {
            a.qwen.misst = true;
            let daten = d.wurzel.join("daten");
            let anzeige = std::sync::Arc::clone(&d.lokale_ki);
            if std::thread::Builder::new()
                .spawn(move || {
                    let frei = platz(&daten);
                    let mut a = anzeige.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some((t, wert)) = &mut a.qwen.platz
                        && *t == jetzt
                    {
                        *wert = frei;
                        a.qwen.misst = false;
                    }
                })
                .is_err()
            {
                a.qwen.misst = false;
            }
        }
    }
    let mut html = super::wahl::formular(&a, &d.token);
    html.push_str(&zustand(&a).formular(&a, &d.token));
    html
}

#[cfg(windows)]
fn platz(daten: &Path) -> Option<u64> {
    use std::process::Stdio;
    let mut kind = crate::hinweis::powershell(
        "[IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:DEPOT_QWEN_PFAD)).AvailableFreeSpace",
    )
    .ok()?
    .env("DEPOT_QWEN_PFAD", daten)
    .stdin(Stdio::null())
    .stderr(Stdio::null())
    .stdout(Stdio::piped())
    .spawn()
    .ok()?;
    for _ in 0..50 {
        if kind.try_wait().ok().flatten().is_some() {
            let aus = kind.wait_with_output().ok()?;
            return std::str::from_utf8(&aus.stdout).ok()?.trim().parse().ok();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let _ = kind.kill();
    let _ = kind.wait();
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abbruch_und_fortsetzung_zeigen_nur_die_passende_aktion() {
        let mut a = Anzeige::default();
        a.qwen.vorhanden = 4_000_000_000;
        a.qwen.platz = Some((Instant::now(), Some(83_000_000_000)));
        a.qwen.meldung = "Plattenplatz <Fehler>".into();
        let b = zustand(&a);
        let s = b.formular(&a, "t");
        assert!(b.noetig && b.link().contains("/einrichtung#qwen4"));
        assert!(!b.link().contains("<button") && !b.link().contains("Fehler"));
        assert!(s.contains("83,0 GB frei") && s.contains("41,0 GB"));
        assert!(s.contains("Weiterladen") && !s.contains("Nachtvergleich einplanen"));
        assert!(s.contains("data-protokoll-kopieren") && !s.contains("<Fehler>"));
    }

    #[test]
    fn schneller_allein_genuegt_nicht() {
        let text = "Technische Kriterien nicht erfüllt · Rückfall fehlgeschlagen · Qwen 4 kalt 18/20 gültig, Ø 600 ms/Beleg, warm 20/20 gültig, Ø 400 ms/Beleg · Qwen 3.6 kalt 20/20 gültig, Ø 1100 ms/Beleg, warm 20/20 gültig, Ø 900 ms/Beleg";
        let s = ergebnis(text).unwrap_or_default();
        assert!(s.contains("50 % schneller") && s.contains("Technische Kriterien nicht erfüllt"));
        assert!(ergebnis("Kein Messwert").is_none());
    }
}
