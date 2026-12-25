//! Lokaler Kontakt für den User-Agent der optionalen SEC-Quelle.

use depot_kern::quelle::{DATEI_SEC_KONTAKT, sec_kontakt_gueltig, sec_kontakt_zeile};
use depot_lage::html::maskiere;

use crate::http::{feld, umleitung};
use crate::werkbank::{Dienst, lies_falls_da, schreibe_ganz};

pub(crate) fn formular(d: &Dienst, abfrage: &str) -> String {
    let kontakt = lies_falls_da(&d.wurzel.join("daten").join(DATEI_SEC_KONTAKT));
    let (titel, abschalten) = match kontakt {
        Ok(Some(ref zeile)) if sec_kontakt_zeile(zeile).is_some() => {
            ("SEC: Kontakt hinterlegt", true)
        }
        Ok(None) => ("SEC: Kontakt eintragen", false),
        Ok(Some(ref zeile)) if zeile.trim().is_empty() => ("SEC: Kontakt eintragen", false),
        _ => ("SEC: Kontakt prüfen", true),
    };
    let offen = if abfrage == "m=sec_kontakt" {
        " open"
    } else {
        ""
    };
    let token = maskiere(&d.token);
    let deaktivieren = if abschalten {
        format!(
            "<form method=\"post\" action=\"/sec-kontakt\">\
             <input type=\"hidden\" name=\"t\" value=\"{token}\">\
             <button type=\"submit\" name=\"aktion\" value=\"aus\">SEC-Abruf ausschalten</button></form>"
        )
    } else {
        String::new()
    };
    format!(
        "<details id=\"sec-kontakt\"{offen}><summary>{titel}</summary>\
         <p class=\"leise\">Optional. Für öffentliche Unternehmensmeldungen erhält die SEC bei jedem Abruf deinen Namen und deine E-Mail-Adresse. Kein Benutzerkonto oder Kennwort nötig. Ohne Kontakt bleibt der Abruf aus.</p>\
         <form method=\"post\" action=\"/sec-kontakt\" data-aenderungen autocomplete=\"off\">\
         <input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <label>Name oder Organisation<input type=\"text\" name=\"sec_name\" placeholder=\"Erika Muster\" maxlength=\"200\" required></label>\
         <label>E-Mail-Adresse<input type=\"email\" name=\"sec_mail\" placeholder=\"erika@example.org\" maxlength=\"200\" required></label>\
         <button type=\"submit\">Kontakt speichern</button></form>{deaktivieren}</details>"
    )
}

pub(crate) fn speichern(d: &Dienst, formular: &[(String, String)]) -> Vec<u8> {
    let kontakt = match (
        feld(formular, "aktion"),
        feld(formular, "sec_name"),
        feld(formular, "sec_mail"),
    ) {
        (None, Some(name), Some(mail)) => {
            let name = name.trim_matches(' ');
            let mail = mail.trim_matches(' ');
            let zeile = format!("{name} {mail}");
            if name.contains('@')
                || mail.contains(['<', '>'])
                || mail.chars().any(char::is_whitespace)
                || !sec_kontakt_gueltig(&zeile)
            {
                return crate::seiten::fehler(
                    400,
                    "Prüfe Name und E-Mail-Adresse. Zusammen sind höchstens 200 Zeichen einschließlich Leerzeichen möglich.",
                );
            }
            zeile
        }
        (Some("aus"), None, None) => String::new(),
        _ => return crate::seiten::fehler(400, "Unbekannte Aktion für den SEC-Kontakt."),
    };

    let _zustand = d.sperre();
    let pfad = d.wurzel.join("daten").join(DATEI_SEC_KONTAKT);
    if schreibe_ganz(&pfad, &kontakt).is_err() {
        let _ = std::fs::remove_file(pfad.with_extension("neu"));
        return crate::seiten::fehler(409, "Der SEC-Kontakt konnte nicht gespeichert werden.");
    }
    umleitung("/einrichtung?m=sec_kontakt#sec-kontakt")
}
