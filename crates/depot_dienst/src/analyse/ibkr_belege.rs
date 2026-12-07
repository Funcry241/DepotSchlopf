//! Konto- und bereichsgebundene Belege ohne Brokerkennungen oder Rohtexte.

use std::{fmt::Write as _, path::Path};

use depot_export::Zip;
use depot_journal::bereich::{Bereich, Echt, Papier};
use depot_journal::{Art, Journal};
use depot_kern::{Datum, Zeitpunkt};

use super::{JOURNAL_MAX, TEXT_MAX, Zeitraum, journal};
use crate::{http, seiten};

/// Exportiert Einrichtung und den Zeitpunkt einer belegten lesenden Identitätsprüfung.
pub(crate) fn echt_exportieren(bereich: &Bereich<Echt>) -> Vec<u8> {
    let mut csv = format!(
        "Bereich;Beleg;Gateway-Port;Zeitpunkt UTC\nEcht;Lokaler Einrichtungsbeleg;{};\n",
        bereich.port()
    );
    match bereich.letzte_gatewayidentitaet() {
        Ok(Some(zeit)) => {
            let _ = writeln!(
                csv,
                "Echt;Letzte erfolgreiche Gateway-Identitätsprüfung;{};{zeit}",
                bereich.port()
            );
        }
        Ok(None) => {}
        Err(_) => {
            return seiten::fehler_im_profil(
                seiten::Betriebsprofil::Echtgeld,
                409,
                "Lokaler Echt-Beleg ist ungültig oder gehört zu einem anderen Konto.",
            );
        }
    }
    let mut zip = Zip::default();
    match zip
        .datei("belege.csv", csv.as_bytes())
        .and_then(|()| zip.fertig())
    {
        Ok(zip) => http::download("DepotSchlopf_Echt_Belege.zip", &zip),
        Err(_) => seiten::fehler_im_profil(
            seiten::Betriebsprofil::Echtgeld,
            409,
            "Echt-Belege konnten nicht exportiert werden.",
        ),
    }
}

const KOPF: &str = "Bereich;Quelle;Datum;Journalzeile;Belegart\n";

// Bei Versandversuch und Brokerkennung enthält das letzte Feld den Zeitpunkt dieses Belegs.
fn pilotdatum(text: &str) -> Option<Datum> {
    let (art, felder) = text.split_once(';')?;
    match art {
        "versuch" | "stornoversuch" | "fuellversuch" | "kennung" => {
            Zeitpunkt::lies(felder.rsplit(';').next()?)?.frankfurt_tag()
        }
        _ => None,
    }
}

pub(super) fn papier(daten: &Path, zeitraum: Zeitraum, luecken: &mut String) -> String {
    let Ok(bereich) = Bereich::<Papier>::laden(daten) else {
        luecken.push_str(
            "- IBKR-Papierbelege fehlen. Das konfigurierte Papierkonto ist nicht nachgewiesen.\n",
        );
        return KOPF.to_owned();
    };
    let pfad = bereich
        .daten()
        .join("ibkr-papier")
        .join(bereich.konto())
        .join("journal.txt");
    let belege =
        Journal::pruefe_lesend_mit_eintraegen(&pfad, JOURNAL_MAX, |stand, eintraege, _| {
            // Bei einem Altjournal kann die erste geprüfte Geldbewegung das Konto binden.
            if !(matches!(eintraege.first(), Some((Art::IbkrPapierStart, _)))
                || eintraege
                    .iter()
                    .any(|(art, _)| *art == Art::IbkrPapierGeldbewegung))
                || stand.ibkr_papier_ueberschuss(bereich.konto()).is_err()
            {
                return Err("Der Eröffnungsbeleg oder Kontonachweis für das Papierkonto fehlt.");
            }
            let mut csv = KOPF.to_owned();
            let mut abrechnungstag = None;
            for (index, (art, text)) in eintraege.iter().enumerate() {
                let tag = if *art == Art::IbkrPilot {
                    pilotdatum(text)
                } else {
                    journal::datum(*art, text, &mut abrechnungstag, stand)
                };
                let datum = match tag {
                    Some(t) if (zeitraum.von..=zeitraum.bis).contains(&t) => t.to_string(),
                    None if *art == Art::IbkrPapierStart => String::new(),
                    _ => continue,
                };
                let _ = writeln!(
                    csv,
                    "Papier;IBKR;{datum};{};{}",
                    index.saturating_add(2),
                    art.name()
                );
                if csv.len() > usize::try_from(TEXT_MAX).unwrap_or(0) {
                    return Err("Der Belegindex überschreitet die Größenbegrenzung.");
                }
            }
            Ok(csv)
        })
        .map_err(|_| "Das Journal ist nicht lesbar oder nicht bestätigt.")
        .and_then(|belege| belege);
    match belege {
        Ok(csv) => csv,
        Err(grund) => {
            let _ = writeln!(luecken, "- IBKR-Papierbelege fehlen. {grund}");
            KOPF.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{IbkrPapierGeldbewegung, papierabgleich::Papierabgleich};
    use depot_kern::{Cent, Datum, ibkr_papier::KONTO_DATEI};
    use std::fs;

    #[test]
    fn belege_bleiben_beim_bereich_und_beim_gebundenen_konto() -> Result<(), String> {
        let daten =
            std::env::temp_dir().join(format!("depot-belegbereiche-{}", crate::neues_token()));
        let konto = "DU12345";
        let pfad = daten.join("ibkr-papier").join(konto);
        fs::create_dir_all(&pfad).map_err(|e| e.to_string())?;
        fs::write(daten.join(KONTO_DATEI), konto).map_err(|e| e.to_string())?;
        let journal = pfad.join("journal.txt");
        let jfehler = |e| format!("{e:?}");
        Journal::einrichten(&journal).map_err(jfehler)?;
        let tag = Datum::lies("2026-12-04").ok_or("Tag")?;
        let zeitraum = Zeitraum { von: tag, bis: tag };
        let mut luecken = String::new();
        assert_eq!(papier(&daten, zeitraum, &mut luecken), KOPF);
        assert!(luecken.contains("Eröffnungsbeleg"));
        let mut buch = Journal::oeffnen(&journal).map_err(jfehler)?;
        buch.eroeffne_ibkr_papier(konto, Cent(100_000))
            .map_err(jfehler)?;
        let bereich = Bereich::<Papier>::laden(&daten).map_err(|e| e.to_string())?;
        let bewegung = IbkrPapierGeldbewegung::neu(tag, Cent(500), "geheime Referenz")?;
        Papierabgleich::beginne(&bereich, &mut buch, tag)?.bestaetige_geldbewegung(&bewegung)?;
        buch.beobachte(tag, "Vertraulicher Brokertext")
            .map_err(jfehler)?;
        buch.beobachte(tag.plus_tage(1).ok_or("Folgetag")?, "Später")
            .map_err(jfehler)?;
        drop(buch);
        luecken.clear();
        let csv = papier(&daten, zeitraum, &mut luecken);
        assert_eq!(
            csv,
            format!(
                "{KOPF}Papier;IBKR;;2;ibkr-papier-start\nPapier;IBKR;{tag};3;ibkr-papier-geldbewegung\nPapier;IBKR;{tag};4;beobachtung\n"
            )
        );
        assert!(!csv.contains("GEHEIMEREFERENZ"));
        assert!(!csv.contains(konto));
        assert!(luecken.is_empty());

        let echt = Bereich::<Echt>::einrichten(&daten, "U98765").map_err(|e| e.to_string())?;
        fs::copy(&journal, echt.daten().join("journal.txt")).map_err(|e| e.to_string())?;
        fs::copy(
            journal.with_extension("vermerk"),
            echt.daten().join("journal.vermerk"),
        )
        .map_err(|e| e.to_string())?;
        let zeit = Zeitpunkt::lies("2026-12-04T17:01:00Z").ok_or("Zeit")?;
        assert!(
            !String::from_utf8_lossy(&echt_exportieren(&echt))
                .contains("Gateway-Identitätsprüfung")
        );
        echt.belege_gatewayidentitaet(4001, &[echt.konto().to_owned()], zeit)
            .map_err(|e| e.to_string())?;
        let antwort = echt_exportieren(&echt);
        let antwort = String::from_utf8_lossy(&antwort);
        assert!(antwort.contains("Echt;Lokaler Einrichtungsbeleg;4001"));
        assert!(antwort.contains(
            "Echt;Letzte erfolgreiche Gateway-Identitätsprüfung;4001;2026-12-04T17:01:00Z"
        ));
        for fremd in ["Papier", "Vertraulicher Brokertext", konto, echt.konto()] {
            assert!(!antwort.contains(fremd));
        }

        // Ein intakter Beleg im Verzeichnis eines anderen Kontos bleibt ausgeschlossen.
        let anderes = "DU54321";
        fs::rename(&pfad, daten.join("ibkr-papier").join(anderes)).map_err(|e| e.to_string())?;
        fs::write(daten.join(KONTO_DATEI), anderes).map_err(|e| e.to_string())?;
        assert_eq!(papier(&daten, zeitraum, &mut luecken), KOPF);
        assert!(luecken.contains("Eröffnungsbeleg"));
        fs::remove_dir_all(&daten).map_err(|e| e.to_string())
    }
}
