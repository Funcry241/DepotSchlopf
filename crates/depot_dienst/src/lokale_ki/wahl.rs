//! Die Wahl gilt erst ab dem nächsten Auftrag. Jede Modellklasse bekommt
//! ihre eigene passende GPU-Zusage, auch nach einem fehlgeschlagenen Start.
use super::{Anzeige, Path, maskiere, speicher};
use std::fmt::Write as _;

const DATEI: &str = "hauptmodell-v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Wahl {
    Vier,
    #[default]
    Gross,
    Klein,
    Reserve,
}

fn bestanden(bericht: &str) -> bool {
    bericht.contains("Technische Kriterien erfüllt · Rückfall bestätigt · Qwen 4 kalt ")
        && bericht.contains(" · Qwen 3.6 kalt ")
        && bericht.contains("Nur Antwortformat und Laufzeit bewertet")
}

impl Wahl {
    pub(super) fn laden(daten: &Path, bericht: &str) -> Self {
        match speicher::datei(&speicher::ordner(daten).join(DATEI), 32) {
            Ok(Some(s)) => match s.as_str() {
                "vier" => Self::Vier,
                "klein" => Self::Klein,
                "reserve" => Self::Reserve,
                _ => Self::Gross,
            },
            Ok(None) if bestanden(bericht) => Self::Vier,
            _ => Self::Gross,
        }
    }

    fn wert(self) -> &'static str {
        match self {
            Self::Vier => "vier",
            Self::Gross => "gross",
            Self::Klein => "klein",
            Self::Reserve => "reserve",
        }
    }

    pub(super) fn speichern(self, daten: &Path) -> Result<(), String> {
        crate::werkbank::schreibe_ganz(&speicher::ordner(daten).join(DATEI), self.wert())
    }

    pub(super) fn klasse(self, platz: &'static str, p40: bool) -> &'static str {
        match self {
            Self::Klein => "klein",
            Self::Vier if platz == "gross" && p40 => "vier",
            _ => platz,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Vier => "Qwen 4 · 35B-A3B",
            Self::Gross | Self::Reserve => "Qwen 3.6 · 27B",
            Self::Klein => "Qwen 3 · 8B",
        }
    }
}

pub(super) fn wechseln(
    dienst: &super::Dienst,
    a: &mut Anzeige,
    felder: &[(String, String)],
) -> Vec<u8> {
    if felder.len() != 3
        || a.aktiv()
        || dienst.update_offen()
        || setzen(
            a,
            &dienst.wurzel.join("daten"),
            super::feld(felder, "modell").unwrap_or_default(),
        )
        .is_err()
    {
        return crate::seiten::gemeinsamer_fehler(
            409,
            "Modellwahl nicht gespeichert. Bitte laufenden Auftrag abwarten und Modell prüfen.",
        );
    }
    super::umleitung("/einrichtung#qwen4")
}

fn setzen(a: &mut Anzeige, daten: &Path, wert: &str) -> Result<(), String> {
    let neu = match wert {
        "vier" if bestanden(a.nacht.status().0) => Wahl::Vier,
        "gross" => Wahl::Gross,
        "klein" => Wahl::Klein,
        _ => return Err("Modell nicht verfügbar".into()),
    };
    neu.speichern(daten)?;
    a.wahl = neu;
    Ok(())
}

pub(super) fn status(a: &Anzeige) -> String {
    let mut html = format!(
        r#"<p data-schluessel="papier/hauptmodell" data-roh="{}">Hauptmodell · <strong>{}</strong></p>"#,
        a.wahl.wert(),
        a.wahl.name()
    );
    if let Some(quelle) = &a.zuletzt {
        let _ = write!(html, "<p>Zuletzt bereitgestellt · {}</p>", maskiere(quelle));
    }
    if a.wahl == Wahl::Reserve {
        html.push_str("<p>Qwen 4 konnte nicht vorbereitet werden. Der nächste Lauf verwendet die Reserve. Du kannst Qwen 4 erneut wählen.</p>");
    }
    html
}

pub(super) fn formular(a: &Anzeige, token: &str) -> String {
    let mut html = status(a);
    let _ = write!(
        html,
        r#"<form method="post" action="/neuroschlopf/lokal"><input type="hidden" name="t" value="{}"><input type="hidden" name="aktion" value="hauptmodell">"#,
        maskiere(token)
    );
    for w in [Wahl::Vier, Wahl::Gross, Wahl::Klein] {
        let aktiv = a.wahl == w || (a.wahl == Wahl::Reserve && w == Wahl::Gross);
        let fehlt = w == Wahl::Vier && !bestanden(a.nacht.status().0);
        let sperre = if aktiv || fehlt || a.aktiv() {
            " disabled"
        } else {
            ""
        };
        let _ = write!(
            html,
            r#"<button name="modell" value="{}" aria-pressed="{aktiv}"{sperre}>{}</button>"#,
            w.wert(),
            w.name()
        );
    }
    html.push_str("</form><p>Die Auswahl gilt ab dem nächsten Lauf. Qwen 4 nutzt die geprüften Dateien auf der P40. Bei knappem Grafikspeicher übernimmt Qwen 3 mit 8B.</p>");
    if !bestanden(a.nacht.status().0) && a.wahl != Wahl::Vier {
        html.push_str(
            "<p>Für Qwen 4 zuerst den Modellvergleich mit bestätigtem Rückfall abschließen.</p>",
        );
    }
    html.push_str("<h3>Modellvergleich</h3>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reihenfolge_auswahl_und_rueckfall() -> Result<(), String> {
        let daten = std::env::temp_dir().join(crate::neues_token());
        let bericht = "Technische Kriterien erfüllt · Rückfall bestätigt · Qwen 4 kalt 20/20 · Qwen 3.6 kalt 20/20. Nur Antwortformat und Laufzeit bewertet.";
        assert_eq!(Wahl::laden(&daten, ""), Wahl::Gross);
        assert_eq!(Wahl::laden(&daten, bericht), Wahl::Vier);
        assert_eq!(Wahl::Vier.klasse("gross", true), "vier");
        assert_eq!(Wahl::Vier.klasse("klein", true), "klein");
        assert_eq!(Wahl::Vier.klasse("gross", false), "gross");
        assert_eq!(Wahl::Klein.klasse("gross", true), "klein");
        let mut a = Anzeige::default();
        let html = formular(&a, "t");
        assert!(html.find("value=\"vier\"") < html.find("value=\"gross\""));
        assert!(html.find("value=\"gross\"") < html.find("value=\"klein\""));
        assert!(setzen(&mut a, &daten, "vier").is_err());
        assert!(setzen(&mut a, &daten, "fremd").is_err());
        setzen(&mut a, &daten, "klein")?;
        assert_eq!(Wahl::laden(&daten, bericht), Wahl::Klein);
        Wahl::Reserve.speichern(&daten)?;
        assert_eq!(Wahl::laden(&daten, bericht).klasse("gross", true), "gross");
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }
}
