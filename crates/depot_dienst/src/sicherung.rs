//! Sicherungsziel und zuletzt gemeldeter Stand für Zeitplan und Oberfläche.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};

use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::werkbank::{lies_falls_da, schreibe_ganz};

fn zielpfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten/sicherung_ziel.txt")
}

pub fn ziel(wurzel: &Path) -> String {
    ziel_lesen(wurzel).unwrap_or_default()
}

pub(crate) fn ziel_lesen(wurzel: &Path) -> Result<String, String> {
    Ok(lies_falls_da(&zielpfad(wurzel))?
        .unwrap_or_default()
        .trim_end_matches(['\r', '\n'])
        .to_owned())
}

/// Das Ziel war gestern um 23:30 eingerichtet, und es gab keinen Versuch.
pub fn nachholen(wurzel: &Path, stand: &Stand, jetzt: Zeitpunkt) -> bool {
    let Some(termin) = jetzt
        .frankfurt_tag()
        .and_then(|tag| tag.plus_tage(-1))
        .and_then(|tag| Zeitpunkt::frankfurt(tag, 23, 30, 0))
    else {
        return false;
    };
    let eingestellt = fs::metadata(zielpfad(wurzel))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|zeit| zeit.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|zeit| i64::try_from(zeit.as_secs()).ok())
        .and_then(Zeitpunkt::aus_sekunden);
    eingestellt.is_some_and(|zeit| zeit <= termin)
        && stand
            .auto_start
            .into_iter()
            .chain(stand.erfolg)
            .all(|zeit| zeit.frankfurt_tag() < termin.frankfurt_tag())
}

pub fn setze_ziel(wurzel: &Path, text: &str) -> Result<(), String> {
    let text = text.trim();
    if text.contains(['\r', '\n', '\0']) || !text.is_empty() && !Path::new(text).is_absolute() {
        return Err("Sicherungsziel muss ein absoluter Pfad sein".into());
    }
    schreibe_ganz(&zielpfad(wurzel), &format!("{text}\n"))
}

#[derive(Default)]
pub struct Stand {
    auto_start: Option<Zeitpunkt>,
    erfolg: Option<Zeitpunkt>,
    ergebnis: String,
    dateien: Option<u32>,
    gleicher_datentraeger: bool,
    fremd: bool,
    fehler: String,
    lernstand: String,
    start: Option<Zeitpunkt>,
}

pub fn lies(wurzel: &Path) -> Stand {
    let text = match lies_falls_da(&wurzel.join("daten/sicherung_stand.txt")) {
        Ok(Some(text)) => text,
        Ok(None) => return Stand::default(),
        Err(_) => {
            return Stand {
                fremd: true,
                ..Stand::default()
            };
        }
    };
    let mut zeilen = text.lines();
    if zeilen.next() != Some("sicherung-stand-v1") {
        return Stand {
            fremd: true,
            ..Stand::default()
        };
    }
    let mut stand = Stand::default();
    let zeit = |text: &str| text.parse().ok().and_then(Zeitpunkt::aus_sekunden);
    for (name, wert) in zeilen.filter_map(|z| z.split_once('=')) {
        match name {
            "auto_start" => stand.auto_start = zeit(wert),
            "erfolg" => stand.erfolg = zeit(wert),
            "start" => stand.start = wert.split_once(';').and_then(|(z, _)| zeit(z)),
            "fehler" => wert.clone_into(&mut stand.fehler),
            "lernstand" => wert.clone_into(&mut stand.lernstand),
            "ergebnis" => wert.clone_into(&mut stand.ergebnis),
            "dateien" => stand.dateien = wert.parse().ok(),
            "gleicher_datentraeger" => stand.gleicher_datentraeger = wert == "ja",
            _ => {}
        }
    }
    stand
}

impl Stand {
    pub fn auto_faellig(&self, jetzt: Zeitpunkt, nachholen: bool) -> bool {
        let Some((tag, h, m, ..)) = jetzt.in_frankfurt() else {
            return false;
        };
        let heute = |zeit: Zeitpunkt| zeit.in_frankfurt().is_some_and(|(d, ..)| d == tag);
        ((h, m) >= (23, 30) || nachholen)
            && !self.auto_start.is_some_and(heute)
            && !self.erfolg.is_some_and(heute)
    }

    pub fn laeuft(&self, wurzel: &Path) -> bool {
        self.lauf_vermerkt() && Self::sperre_belegt(wurzel)
    }

    pub(super) fn lauf_vermerkt(&self) -> bool {
        self.ergebnis == "laeuft"
    }

    pub(super) fn sperre_belegt(wurzel: &Path) -> bool {
        let pfad = wurzel.join("daten/sicherung.lock");
        fs::symlink_metadata(&pfad).is_ok_and(|m| m.is_file())
            && File::open(pfad)
                .is_ok_and(|datei| matches!(datei.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    pub fn html(&self, jetzt: Zeitpunkt, laeuft: bool) -> String {
        let alter = self.erfolg.and_then(|e| jetzt.sekunden_seit(e));
        let offen = self.fremd
            || self.gleicher_datentraeger
            || matches!(self.ergebnis.as_str(), "fehler" | "laeuft" | "teil")
            || alter.is_none_or(|s| s >= 259_200);
        let erfolg = match (self.erfolg, self.dateien) {
            (Some(zeit), Some(n)) => {
                format!("{}, {n} Dateien, geprüft", depot_lage::zeit_text(zeit))
            }
            _ => "nie gesichert".into(),
        };
        let hinweis = match self.ergebnis.as_str() {
            _ if self.fremd => " · Standdatei hat ein unbekanntes Format",
            _ if laeuft => " · Sicherung läuft",
            "laeuft" => " · letzter Versuch abgebrochen",
            "teil" => " · nur Teilsicherung",
            "fehler" => " · letzter Versuch fehlgeschlagen (siehe Protokoll)",
            _ => "",
        };
        let detail = match self.ergebnis.as_str() {
            "laeuft" if !laeuft => self.start.map_or_else(String::new, |start| {
                format!(" ({})", depot_lage::zeit_text(start))
            }),
            "fehler" | "teil" if !self.fehler.is_empty() => {
                format!(" · {}", maskiere(&self.fehler))
            }
            _ => String::new(),
        };
        let datentraeger = if self.gleicher_datentraeger {
            " · gleicher Datenträger: schützt nicht vor Plattenausfall"
        } else {
            ""
        };
        let lernstand = if laeuft || self.fremd || !matches!(self.ergebnis.as_str(), "teil" | "ok")
        {
            "unbekannt (kein abgeschlossener Versuch)"
        } else if self.lernstand.is_empty() {
            "unbekannt (kein Soll)"
        } else {
            self.lernstand.as_str()
        };
        let lernklasse = if lernstand.starts_with("vollständig · ") {
            "gut"
        } else {
            "offen"
        };
        let klasse = if offen { "offen" } else { "gut" };
        format!(
            "<p class=\"{klasse}\">Technisch · Letzte vollständige Sicherung: {}{hinweis}{detail}{datentraeger}</p><p class=\"{lernklasse}\">Lernstand: {}</p>",
            maskiere(&erfolg),
            maskiere(lernstand)
        )
    }
}

pub fn info(ziel: &str, status: &str) -> String {
    if ziel.is_empty() {
        return "<p class=\"leise\">Wähle ein Laufwerk oder einen Ordner für deine Sicherungen.</p>".into();
    }
    let ziel = Path::new(ziel);
    let anzahl = match fs::read_dir(ziel.join("DepotSchlopf")) {
        Ok(eintraege) => eintraege
            .map(|eintrag| {
                let eintrag = eintrag?;
                Ok(eintrag.file_type()?.is_dir()
                    && eintrag
                        .file_name()
                        .to_str()
                        .is_some_and(depot_export::sicherung::sicherungsname))
            })
            .try_fold(0_usize, |anzahl, fertig: std::io::Result<bool>| {
                Ok(anzahl.saturating_add(usize::from(fertig?)))
            }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && ziel.is_dir() => Ok(0),
        Err(e) => Err(e),
    };
    let text = match anzahl {
        Ok(n) => format!("Sicherungen am Ziel: {n}"),
        Err(_) => {
            "Sicherungen am Ziel: Anzahl nicht verfügbar. Prüfe, ob das Laufwerk verbunden ist."
                .into()
        }
    };
    format!("<p>{text}</p>{status}")
}

#[derive(Clone, Copy)]
pub(crate) enum Start {
    Bereit,
    Belegt,
    WartenBis(i64),
}

pub(crate) fn abschnitt(ziel: &str, status: &str, start: Start) -> String {
    let info = info(ziel, status);
    let hinweis = match start {
        Start::Bereit => String::new(),
        Start::Belegt => r#"<span id="sicherung-wartezeit" class="leise">Eine Sicherung ist bereits eingereiht oder läuft.</span>"#.to_owned(),
        Start::WartenBis(zeit) => format!(
            r#"<span id="sicherung-wartezeit" class="leise" data-zeit="{zeit}" data-zeitart="rest">–</span>"#
        ),
    };
    let attribute = if matches!(start, Start::Bereit) {
        r#" class="primaer""#
    } else {
        r#" disabled aria-describedby="sicherung-wartezeit""#
    };
    format!(
        "<div role=\"status\">{info}</div><div class=\"sicherungszeile\">\
         <button{attribute} type=\"submit\" name=\"aktion\" value=\"starten\">Jetzt sichern</button>{hinweis}</div>"
    )
}

pub fn formular(token: &str, ziel: &str, info: &str) -> String {
    let auswahl = if cfg!(windows) {
        "<button type=\"submit\" name=\"aktion\" value=\"waehlen\">Laufwerk oder Ordner wählen</button>"
    } else {
        ""
    };
    format!(
        "<section id=\"sicherung\"><h2>Sicherung</h2>\
        <form method=\"post\" action=\"/sicherung-ziel\" data-aenderungen><input type=\"hidden\" name=\"t\" value=\"{token}\">\
        <label for=\"sicherungsziel\">Zielordner</label>\
        <div class=\"sicherungszeile\"><input id=\"sicherungsziel\" type=\"text\" name=\"ziel\" value=\"{}\">\
        {auswahl}</div>\
        <div data-teil=\"/teil/sicherung\">{info}</div>\
        <button type=\"submit\" name=\"aktion\" value=\"speichern\" data-speichern-hervorheben>Ziel speichern</button></form>\
        <details><summary>Hinweis zu Cloud-Ordnern</summary>\
        <p>Ein Cloud-Ordner wie OneDrive überträgt auch Echtgeldbelege, Freigaberegister, KI-Gespräche und lokale Analysen. Wähle für vertrauliche Daten einen geschützten, nicht synchronisierten Datenträger.</p>\
        </details></section>",
        maskiere(ziel),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Datum;

    #[test]
    fn cloud_hinweis_nennt_den_sicherungsumfang() {
        let html = formular("test", "", "");
        for hinweis in [
            "Echtgeldbelege",
            "Freigaberegister",
            "KI-Gespräche",
            "lokale Analysen",
        ] {
            assert!(html.contains(hinweis));
        }
    }

    fn zeit(h: u8, m: u8) -> Result<Zeitpunkt, String> {
        Datum::neu(2026, 11, 13)
            .and_then(|tag| Zeitpunkt::frankfurt(tag, h, m, 0))
            .ok_or_else(|| "Testzeit fehlt".into())
    }

    #[test]
    fn auto_hand_kein_zweiter_auto() -> Result<(), String> {
        let stand = Stand {
            auto_start: Some(zeit(23, 30)?),
            ergebnis: "fehler".into(),
            ..Stand::default()
        };
        assert!(!stand.auto_faellig(zeit(23, 50)?, false));
        Ok(())
    }

    #[test]
    fn hand_erfolg_ersetzt_auto() -> Result<(), String> {
        let stand = Stand {
            erfolg: Some(zeit(18, 0)?),
            ..Stand::default()
        };
        assert!(!stand.auto_faellig(zeit(23, 30)?, false));
        Ok(())
    }

    #[test]
    fn zeitplan_2330() -> Result<(), String> {
        let stand = Stand::default();
        assert!(!stand.auto_faellig(zeit(23, 29)?, false));
        assert!(stand.auto_faellig(zeit(23, 30)?, false));
        assert!(!stand.auto_faellig(zeit(8, 0)?, false));
        Ok(())
    }

    #[test]
    fn abbruch_zeigt_abgebrochen() -> Result<(), String> {
        let stand = Stand {
            ergebnis: "laeuft".into(),
            ..Stand::default()
        };
        let html = stand.html(zeit(23, 40)?, false);
        assert!(html.contains("abgebrochen") && html.contains("offen"));
        assert!(stand.html(zeit(23, 40)?, true).contains("Sicherung läuft"));
        Ok(())
    }

    #[test]
    fn standdatei_fremde_form() -> Result<(), String> {
        let stand = Stand {
            fremd: true,
            ..Stand::default()
        };
        let html = stand.html(zeit(23, 40)?, false);
        assert!(html.contains("unbekanntes Format") && html.contains("nie gesichert"));
        Ok(())
    }

    #[test]
    fn nachholen_einmal() -> Result<(), String> {
        let start = zeit(7, 0)?;
        let mut stand = Stand::default();
        assert!(stand.auto_faellig(start, true));
        stand.auto_start = Some(start);
        assert!(!stand.auto_faellig(zeit(23, 30)?, true));
        Ok(())
    }

    #[test]
    fn mitternacht() -> Result<(), String> {
        let stand = Stand {
            auto_start: Some(zeit(0, 30)?),
            ..Stand::default()
        };
        assert!(!stand.auto_faellig(zeit(23, 30)?, true));
        Ok(())
    }

    #[test]
    fn ohne_standdatei_gilt_nicht_gesichert() -> Result<(), String> {
        assert!(
            Stand::default()
                .html(zeit(23, 40)?, false)
                .contains("nie gesichert")
        );
        Ok(())
    }

    #[test]
    fn alter_erfolg_wird_gelb() -> Result<(), String> {
        let jetzt = zeit(23, 40)?;
        let alt = jetzt
            .sekunden()
            .checked_sub(259_200)
            .and_then(Zeitpunkt::aus_sekunden);
        let stand = Stand {
            erfolg: alt,
            dateien: Some(5),
            ..Stand::default()
        };
        assert!(stand.html(jetzt, false).contains("class=\"offen\""));
        Ok(())
    }

    #[test]
    fn teil_ist_auch_nach_frischem_erfolg_offen() -> Result<(), String> {
        let stand = Stand {
            ergebnis: "teil".into(),
            erfolg: Some(zeit(23, 39)?),
            dateien: Some(5),
            fehler: "Ausgelassen: gespraeche/".into(),
            ..Stand::default()
        };
        let html = stand.html(zeit(23, 40)?, false);
        for text in [
            "offen",
            "Letzte vollständige Sicherung",
            "nur Teilsicherung",
            "Ausgelassen: gespraeche/",
        ] {
            assert!(html.contains(text));
        }
        Ok(())
    }

    #[test]
    fn lernstand_unabhaengig_vom_kopiererfolg() -> Result<(), String> {
        let mut stand = Stand {
            ergebnis: "ok".into(),
            erfolg: Some(zeit(23, 39)?),
            dateien: Some(4),
            ..Stand::default()
        };
        let jetzt = zeit(23, 40)?;
        assert!(stand.html(jetzt, false).contains("unbekannt (kein Soll)"));
        stand.lernstand = "unvollständig · fehlt <Beleg>".into();
        let html = stand.html(jetzt, false);
        assert!(html.contains("class=\"gut\">Technisch"));
        assert!(html.contains("class=\"offen\">Lernstand: unvollständig"));
        assert!(!html.contains("<Beleg>"));
        stand.lernstand = "vollständig · S4 bis 2026-01-12".into();
        assert!(
            stand
                .html(jetzt, false)
                .contains("class=\"gut\">Lernstand: vollständig")
        );
        assert!(!stand.html(jetzt, true).contains("S4 bis"));
        Ok(())
    }
}
