//! Nur ausgewertete Belege belegen die Nutzung. Ein vorbereiteter Server genügt nicht.
use super::{fehlertext, wahl::Wahl};

pub(super) const MARKE: &str = " Beleganalyse · ";
const WECHSEL: &str = " Ausweichgrund · ";

pub(super) fn auswahl(wahl: Wahl, klasse: &str, vorher: Option<&str>) -> String {
    match (wahl, klasse) {
        (Wahl::Vier | Wahl::Gross | Wahl::Reserve, "klein") => {
            "Modellauswahl · Für das große Modell war zu wenig Grafikspeicher frei.".into()
        }
        (Wahl::Vier, "gross") => "Modellauswahl · Keine P40 für Qwen 4 erkannt.".into(),
        (Wahl::Reserve, _) => vorher
            .and_then(|s| s.rsplit_once(WECHSEL))
            .map(|(_, grund)| grund)
            .filter(|g| g.starts_with("Start von Qwen 4") && g.len() <= 400)
            .unwrap_or("Start von Qwen 4 · Vorbereitung fehlgeschlagen, Einzelgrund nicht belegt.")
            .into(),
        _ => String::new(),
    }
}

pub(super) fn fehler(schritt: &str, code: &str) -> String {
    format!(
        "Start von Qwen 4 · {schritt} · {}",
        fehlertext(if code == "frist" { "startfrist" } else { code })
    )
}

pub(super) fn beleg(quelle: &str, anzahl: usize, grund: &str) -> String {
    let name = match (anzahl, quelle) {
        (0, _) => "kein erfolgreicher Beleg",
        (_, "qwen4:35b-a3b-q4_K_M") => "Qwen 4 · 35B-A3B",
        (_, "qwen3.6:27b-q4_K_M") => "Qwen 3.6 · 27B",
        (_, "qwen3:8b-q4_K_M") => "Qwen 3 · 8B",
        _ => "Modell nicht belegt",
    };
    if grund.is_empty() {
        format!("{MARKE}{name}")
    } else {
        format!("{MARKE}{name}{WECHSEL}{grund}")
    }
}

pub(super) fn anzeigen(abschluss: Option<&str>) -> String {
    let aus = abschluss
        .and_then(|s| s.rsplit_once(MARKE))
        .map_or("Modell nicht belegt", |(_, s)| s);
    let (name, grund) = aus.split_once(WECHSEL).unwrap_or((aus, ""));
    let mut html = format!(
        "<p>Beleganalyse im letzten Lauf · <strong>{}</strong></p>",
        super::maskiere(name)
    );
    if !grund.is_empty() {
        html.push_str("<p>Ausweichgrund · ");
        html.push_str(&super::maskiere(&depot_kern::geheimnis::maskiere(grund)));
        html.push_str("</p>");
    }
    html
}

#[test]
fn beleg_statt_modellwahl() {
    assert!(anzeigen(None).contains("nicht belegt"));
    assert!(anzeigen(Some("Alter Abschluss")).contains("nicht belegt"));
    let quelle = "qwen4:35b-a3b-q4_K_M";
    assert!(anzeigen(Some(&beleg(quelle, 2, ""))).contains("Qwen 4"));
    let grund = fehler("Grafikspeicher prüfen", "tentakel");
    let start = beleg(quelle, 0, &grund);
    assert!(anzeigen(Some(&start)).contains("kein erfolgreicher Beleg"));
    let reserve = auswahl(Wahl::Reserve, "gross", Some(&start));
    let html = anzeigen(Some(&beleg("qwen3.6:27b-q4_K_M", 1, &reserve)));
    assert!(
        html.contains("Qwen 3.6")
            && html.contains("Grafikspeicher prüfen")
            && html.contains("GPUSchlopf")
    );
    assert!(auswahl(Wahl::Vier, "klein", None).contains("Grafikspeicher"));
    assert!(auswahl(Wahl::Vier, "gross", None).contains("P40"));
}
