use super::{Anlass, Art, Dienst, Frueher, Zeitpunkt, gespeichert, maskiere, umleitung};
use depot_kern::ibkr_papier::historienruhe;
use std::fmt::Write as _;

const ART: Art = Art::IbkrHistorienprobe;
const FENSTER: &str = "Nur am Wochenende oder werktags von 22:00 bis vor 07:59 Uhr (Frankfurt).";

pub(crate) fn starten(d: &Dienst, jetzt: Zeitpunkt, felder: usize) -> Vec<u8> {
    if felder != 2 {
        return crate::seiten::fehler(400, "Die Historienprobe erwartet keine Eingaben.");
    }
    if !historienruhe(jetzt) {
        return crate::seiten::fehler(409, FENSTER);
    }
    if !gespeichert(d) {
        return super::zurueck("format");
    }
    if d.update_offen() || d.einreihen(ART, Anlass::Hand).is_err() {
        return crate::seiten::fehler(
            409,
            "Historienprobe belegt. Bitte warte auf den laufenden Auftrag.",
        );
    }
    umleitung("/papier/einrichtung#ibkr-historienprobe")
}

// Nur geprüfte Ergebnisfelder in die Schaltwarte übernehmen, nie Brokertext.
pub(crate) fn meldung(zeile: &str) -> Option<String> {
    let mut teile = zeile.strip_prefix("[Historie] ")?.split(' ');
    let name = teile.next()?;
    let feld = teile.next()?;
    let wert = teile.next()?;
    if teile.next().is_some()
        || !matches!(name, "EUNL" | "Adidas")
        || !matches!(feld, "2014" | "Woche" | "Beginn" | "Kontrakt")
    {
        return None;
    }
    let text = match wert {
        "zeit" => "nicht verfügbar (Zeitgrenze)".into(),
        "verbindung" => "nicht verfügbar (Verbindung)".into(),
        "offen" | "leer" => "nicht verfügbar".into(),
        _ if wert.starts_with("ibkr-") => {
            let code = wert.strip_prefix("ibkr-")?.parse::<u16>().ok()?;
            format!("nicht verfügbar (IBKR {code})")
        }
        _ if feld == "Beginn" => depot_kern::Datum::lies(wert)?.to_string(),
        "1" | "2" | "3" | "4" | "5" | "6" | "7" if matches!(feld, "2014" | "Woche") => {
            format!("{wert} Tageskurse")
        }
        _ => return None,
    };
    Some(format!("{name} · {feld} · {text}"))
}

pub(super) fn status(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let z = d.sperre();
    let mut s = if !gespeichert(d) {
        return "Speichere zuerst die Nummer des Papierkontos.".into();
    } else if historienruhe(jetzt) || z.auftrag_stand(ART).is_some() {
        crate::seiten::auftrag_knopf(&d.token, &z, ART, "Historie prüfen", false)
    } else {
        format!("<button type=\"button\" disabled>Historie prüfen</button><p>{FENSTER}</p>")
    };
    if let Some(a) = z
        .verlauf
        .iter()
        .find(|a| a.art == ART && a.frueher == Frueher::Nein && a.nr >= z.ibkr_pruefung_ab_nr)
    {
        let _ = write!(
            s,
            "<p>Letzte Probe · {}</p>",
            depot_lage::zeit_text(a.start)
        );
        for name in ["EUNL", "Adidas"] {
            let eintrag = |feld: &str| {
                let anfang = format!("{name} · {feld} · ");
                a.protokoll
                    .iter()
                    .find_map(|z| z.strip_prefix(&anfang))
                    .unwrap_or("nicht verfügbar")
            };
            let _ = write!(
                s,
                "<p role=\"status\"><strong>{name}</strong> · Januar 2014 · {}<br>Aktuelle Woche · {}<br>Gemeldeter Beginn · {}</p>",
                maskiere(eintrag("2014")),
                maskiere(eintrag("Woche")),
                maskiere(eintrag("Beginn"))
            );
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nur_feste_ergebnisse_ohne_rohantwort() {
        assert_eq!(
            meldung("[Historie] EUNL 2014 5").as_deref(),
            Some("EUNL · 2014 · 5 Tageskurse")
        );
        assert_eq!(
            meldung("[Historie] Adidas Beginn ibkr-162").as_deref(),
            Some("Adidas · Beginn · nicht verfügbar (IBKR 162)")
        );
        for zeile in [
            "DU123456",
            "[Historie] EUNL 2014 0",
            "[Historie] EUNL Woche 5 DU123456",
            "[Historie] Adidas Beginn ibkr-DU123456",
        ] {
            assert!(meldung(zeile).is_none());
        }
    }
}
