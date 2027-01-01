//! Erst ein erfolgreicher Transfer plant den Nachtvergleich ein.
use super::{Anzeige, Dienst, PoisonError, download, maskiere};
use std::io::Write as _;
use std::process::ChildStdin;

#[derive(Debug, Default)]
pub(super) struct Stand {
    lauf: Option<String>,
    leitung: Option<ChildStdin>,
    meldung: String,
}

impl Stand {
    pub(super) fn status(&self) -> (Option<&str>, bool, &str) {
        (self.lauf.as_deref(), self.leitung.is_some(), &self.meldung)
    }
    pub(super) fn aktiv(&self) -> bool {
        self.lauf.is_some()
    }

    pub(super) fn abbrechen(&mut self, lauf: Option<&str>) {
        if self.aktiv() && self.lauf.as_deref() == lauf {
            self.leitung = None;
        }
    }

    pub(super) fn html(&self, token: &str, transfer: Option<&download::Transfer>) -> String {
        let token = maskiere(token);
        let (zusatz, aktion) = match self.lauf.as_deref() {
            Some(_) if self.leitung.is_none() => {
                return "<p role=\"status\">Qwen-4-Download wird beendet …</p>".into();
            }
            Some(id) => {
                let text = transfer.map_or_else(
                    || "Qwen 4 wird vorbereitet …".into(),
                    download::Transfer::text,
                );
                return format!(
                    r#"<form method="post" action="/neuroschlopf/lokal" data-qwen-stopp><input type="hidden" name="t" value="{token}"><input type="hidden" name="lauf" value="{id}"><p role="status">Qwen 4 · {text}</p><button name="aktion" value="qwen4-stopp">Download abbrechen</button></form>"#
                );
            }
            None => (maskiere(&self.meldung), "Qwen 4 herunterladen"),
        };
        format!(
            r#"<form method="post" action="/neuroschlopf/lokal"><input type="hidden" name="t" value="{token}"><p role="status">{zusatz}</p><button name="aktion" value="qwen4-start">{aktion}</button> · rund 37 GB · automatischer Nachtvergleich von 1 bis 5 Uhr · keine Aktivierung</form>"#
        )
    }
}

pub(super) fn start(d: &Dienst, a: &mut Anzeige) {
    let auftrag = d.lokale_ki_starter();
    let daten = d.wurzel.join("daten");
    let mut fehler = Stand {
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
        meldung: String::new(),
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
            let mut a = auftrag
                .messung
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let meldung = if ok && a.qwen.leitung.is_some() {
                a.nacht.planen(&daten);
                String::new()
            } else if a.qwen.leitung.is_none() {
                "Download abgebrochen. Erneut klicken, um fortzusetzen.".into()
            } else if grund.is_empty() {
                "Download fehlgeschlagen. Testeingang prüfen.".into()
            } else {
                format!("Qwen-4-Download beendet · {grund}")
            };
            a.transfer = None;
            a.qwen = Stand {
                meldung,
                ..Stand::default()
            };
        })
        .is_err()
    {
        fehler.meldung = "Downloadüberwachung fehlgeschlagen. Abbruch angefordert.".into();
        a.qwen = fehler;
    }
}
