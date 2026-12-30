//! Lokale Kennung für den lesenden Abruf eines IBKR-Papierkontos.

pub const KONTO_DATEI: &str = "ibkr-papierkonto.txt";
/// Eigener API-Client der Auftragsstelle und ihres lesenden Wiederanlaufs.
pub const AUFTRAGS_CLIENT_ID: i32 = 357;
/// Präfixe der im IBKR-Papierjournal belegten Abgleiche.
pub const ABGLEICH_OK: &str = "IBKR-Papierabgleich: ohne Abweichung";
pub const ABGLEICH_HALT: &str = "IBKR-Papierabgleich: Halt";
pub const ABGLEICH_FELDTRENNER: &str = " | ";
pub const ABGLEICH_KONTOSTRUKTUR: &str = "IBKR-Papier-Kontostruktur: ";
pub const ABGLEICH_AUSFUEHRUNGEN: &str = "IBKR-Papier-Ausführungen: ";
pub const ABGLEICH_HALTGRUND: &str = "IBKR-Papier-Halt: ";
pub const MAX_AUSFUEHRUNGEN: usize = 128;

/// Fester Diagnosehinweis zu einem bekannten Fehlercode der lesenden Papier-Kursprobe.
pub fn kursprobe_hinweis(code: &str) -> Option<&'static str> {
    Some(match code {
        "konfiguration" => {
            "Die Papierkonfiguration konnte nicht gelesen werden. Prüfe das gespeicherte Papierkonto und seinen Datenordner."
        }
        "papierkonto-ungueltig" => {
            "Das gespeicherte Papierkonto ist ungültig. Speichere die Papierkontonummer erneut."
        }
        "kontraktdatei-fehlt" => {
            "Die Datei daten/ibkr-papier/<Papierkonto>/kontrakte.txt fehlt. Lege sie mit Kontrakt-ID und ISIN an."
        }
        "kontraktdatei-unlesbar" => {
            "kontrakte.txt ist nicht lesbar. Prüfe Leserechte und UTF-8-Kodierung."
        }
        "kontraktdatei-ungueltig" => {
            "kontrakte.txt ist ungültig. Je Zeile: positive Kontrakt-ID und ISIN aus dem Langfristprofil, jeweils nur einmal."
        }
        "xetra-zuordnung-fehlt" => "In kontrakte.txt fehlt eine Zuordnung für einen Xetra-Wert.",
        "xetra-auswahl-nicht-zugeordnet" => {
            "Die gewählte ISIN ist in kontrakte.txt keinem Xetra-Kontrakt zugeordnet."
        }
        "gateway" => {
            "Die Verbindung zum Papier-Gateway ist fehlgeschlagen. Prüfe die Anmeldung im Papiermodus und den API-Port 4002."
        }
        "gateway-kontoliste" => {
            "Das Gateway ist verbunden. Die Liste der angemeldeten Konten konnte nicht gelesen werden. Prüfe die Anmeldung im Papiermodus."
        }
        "gateway-konto" => {
            "Das Gateway meldet eine unpassende Kontoliste. Gleiche die Anmeldung im Papier-Gateway mit dem gespeicherten Papierkonto ab."
        }
        "kontrakt" => {
            "IBKR konnte den Xetra-Kontrakt in EUR nicht eindeutig bestätigen. Prüfe Kontrakt-ID und ISIN in kontrakte.txt."
        }
        "snapshot-frist" => {
            "Der Snapshot wurde nicht rechtzeitig abgeschlossen. Prüfe die Gateway-Verbindung und wiederhole die Probe während des Xetra-Handels."
        }
        "berechtigung" => {
            "IBKR hat den Marktdatenabruf abgelehnt. Prüfe die Marktdatenberechtigung des Papierzugangs."
        }
        "verbindung" => {
            "Die Gateway-Verbindung ist während der Kursprobe abgebrochen. Warte, bis das Gateway wieder verbunden ist."
        }
        "rohbeleg" => {
            "Der Rohbeleg konnte nicht gesichert werden. Prüfe den Schreibzugriff auf den Projekt- und den temporären Ordner."
        }
        "marktdatentyp" => {
            "IBKR hat keine verzögerten Marktdaten bestätigt. Prüfe die Marktdatenberechtigung des Papierzugangs."
        }
        "preis" => {
            "Der letzte verzögerte Preis fehlt oder ist ungültig. Wiederhole die Probe während des fortlaufenden Xetra-Handels."
        }
        "handelszeit" => {
            "Die Handelszeit fehlt oder ist ungültig. Wiederhole die Probe während des fortlaufenden Xetra-Handels."
        }
        "zu-alt" => {
            "Der verzögerte Kurs ist älter als 20 Minuten. Wiederhole die Probe während des fortlaufenden Xetra-Handels."
        }
        "antwort" => "Der Snapshot ist unvollständig oder widersprüchlich.",
        _ => return None,
    })
}

pub fn ausfuehrungs_id_gueltig(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn kontonummer_gueltig(konto: &str) -> bool {
    konto
        .strip_prefix("DUR")
        .or_else(|| konto.strip_prefix("DU"))
        .is_some_and(|nr| {
            !nr.is_empty() && nr.len() <= 20 && nr.bytes().all(|b| b.is_ascii_digit())
        })
}

/// Konservatives Ruhefenster in Frankfurt, mit Reserve für den 60-Sekunden-Abbruch.
/// Werktags auch an Feiertagen gesperrt, damit keine Feiertagsannahme den Start erlaubt.
pub fn historienruhe(jetzt: crate::Zeitpunkt) -> bool {
    let Some((tag, stunde, minute, _, _)) = jetzt.in_frankfurt() else {
        return false;
    };
    match tag.wochentag() {
        Some(6 | 7) => true,
        Some(1..=5) => (stunde, minute) < (7, 59) || stunde >= 22,
        _ => false,
    }
}

#[cfg(test)]
mod historientests {
    use super::*;
    #[test]
    fn ruhe_mit_anlaufreserve() -> Result<(), &'static str> {
        for monat in [1, 7] {
            let tag = crate::Datum::neu(2026, monat, 6).ok_or("Tag")?;
            for (h, m, erlaubt) in [
                (7, 58, true),
                (7, 59, false),
                (8, 0, false),
                (21, 59, false),
                (22, 0, true),
            ] {
                assert_eq!(
                    historienruhe(crate::Zeitpunkt::frankfurt(tag, h, m, 0).ok_or("Zeit")?),
                    erlaubt
                );
            }
        }
        let sa = crate::Datum::neu(2026, 1, 10).ok_or("Samstag")?;
        assert!(historienruhe(
            crate::Zeitpunkt::frankfurt(sa, 12, 0, 0).ok_or("Zeit")?
        ));
        Ok(())
    }
}
