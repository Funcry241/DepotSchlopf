//! Strukturierte Marktreaktionen für den lesenden Papier-Analyse-Export.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use depot_journal::{Art, Stand};
use depot_kern::{Zeitpunkt, abdruck::sha256_hex, json::zitiere, messlatte::ibkr::LANGFRIST};
use depot_lage::ereignisfolge::{
    Ereignisart, Ergebnis, Folge, Folgezeile, HORIZONTE, MIN_VORFENSTER, Vorfenster, tabelle,
};

use super::{TEXT_MAX, Zeitraum};

const FORMAT: &str = "depot-ereignisfolge-v1";
const BEGRENZT: &str = "{\"status\":\"datei_begrenzt\"}\n";

fn zahl_json(zahl: Option<impl ToString>) -> String {
    zahl.map_or_else(|| "null".into(), |zahl| zahl.to_string())
}

fn vorfenster_json(vor: &Vorfenster) -> String {
    let status = match (
        vor.paare < MIN_VORFENSTER,
        vor.beta_millionstel,
        vor.sigma_millionstel,
    ) {
        (true, _, _) => "zu_wenig_paare",
        (_, None, _) => "beta_fehlt",
        (_, _, None) => "sigma_fehlt",
        (_, _, Some(0)) => "keine_streuung",
        _ => "belegt",
    };
    let dimson_status = vor
        .dimson_status
        .as_ref()
        .map_or_else(|| "null".into(), |status| zitiere(status.kennung()));
    format!(
        concat!(
            r#"{{"paare":{},"beta_millionstel":{},"sigma_millionstel":{},"#,
            r#""beta_quelle":"{}","dimson_paare":{},"dimson_beta_millionstel":{},"#,
            r#""dimson_status":{dimson_status},"status":"{status}"}}"#,
        ),
        vor.paare,
        zahl_json(vor.beta_millionstel),
        zahl_json(vor.sigma_millionstel),
        vor.beta_quelle.kennung(),
        zahl_json(vor.dimson_paare),
        zahl_json(vor.dimson_beta_millionstel),
        dimson_status = dimson_status,
        status = status,
    )
}

fn folge_json(aus: &mut String, folge: &Folge) {
    let _ = write!(
        aus,
        r#"{{"handelstage":{},"wert_von":"{}","wert_bis":"{}","eunl_von":"{}","eunl_bis":"{}""#,
        folge.handelstage, folge.wert.von, folge.wert.bis, folge.eunl.von, folge.eunl.bis
    );
    let status = match &folge.ergebnis {
        Ergebnis::Ausstehend => "ausstehend",
        Ergebnis::KursFehlt(stellen) => {
            aus.push_str(r#","kursstellen":["#);
            for (index, stelle) in stellen.iter().enumerate() {
                if index != 0 {
                    aus.push(',');
                }
                aus.push_str(&zitiere(stelle.text()));
            }
            aus.push(']');
            "kurs_fehlt"
        }
        Ergebnis::DividendeOffen => "dividende_offen",
        Ergebnis::Kapitalmassnahme => "kapitalmassnahme",
        Ergebnis::Splitverdacht => "splitverdacht",
        Ergebnis::NichtBerechenbar => "nicht_berechenbar",
        Ergebnis::Aufgeloest(messung) => {
            let _ = write!(
                aus,
                r#","wert_bp":{},"eunl_bp":{},"ueberschuss_bp":{},"belegt_ab":"{}""#,
                messung.wert_bp, messung.eunl_bp, messung.ueberschuss_bp, messung.belegt_ab
            );
            "aufgeloest"
        }
    };
    if let Some(abnormal) = &folge.abnormal {
        let _ = write!(
            aus,
            r#","abnormal":{{"ar_millionstel":{},"z_millionstel":{},"z_betrag_millionstel":{}}}"#,
            abnormal.ar_millionstel,
            zahl_json(abnormal.z_millionstel),
            zahl_json(abnormal.z_millionstel.map(i64::unsigned_abs)),
        );
    } else {
        aus.push_str(r#","abnormal":null"#);
    }
    let _ = write!(aus, r#","status":"{status}"}}"#);
}

fn zeile_json(zeile: &Folgezeile, journalzeile: Option<usize>) -> String {
    let mut aus = format!(
        concat!(
            r#"{{"art":"{}","quelle":{},"isin":"{}","journalzeile":{},"beleg_nr":{},"abruf":"{}","anker":"{}","#,
            r#""zeit_unscharf":{},"erstmeldung":{},"nicht_trennbar":{},"ueberlagert_ab":{},"termin_nachgeaendert":{},"#,
            r#""dividende_unbelegt":{},"vorfenster":{},"folgen":["#
        ),
        zeile.art.kennung(),
        zitiere(&zeile.quelle),
        zeile.isin,
        zahl_json(journalzeile),
        zeile.beleg,
        zeile.abruf,
        zeile.anker,
        zeile.zeit_unscharf,
        zeile.zuordnung.erstmeldung,
        zeile.zuordnung.nicht_trennbar,
        zahl_json(zeile.zuordnung.ueberlagert_ab),
        zeile.termin_nachgeaendert,
        zeile.dividende_unbelegt,
        vorfenster_json(&zeile.vorfenster),
    );
    for (index, folge) in zeile.folgen.iter().enumerate() {
        if index != 0 {
            aus.push(',');
        }
        folge_json(&mut aus, folge);
    }
    aus.push_str("]}\n");
    aus
}

pub(super) fn jsonl(
    stand: &Stand,
    eintraege: &[(Art, String)],
    original: &str,
    zeitraum: Zeitraum,
    jetzt: Zeitpunkt,
) -> String {
    let Ok(werte) = depot_kern::liste::beobachtungsliste() else {
        return "{\"status\":\"beobachtungsliste_nicht_lesbar\"}\n".into();
    };
    let bericht = tabelle(stand, &werte, jetzt);
    let mut nachricht = Vec::new();
    let mut termin = Vec::new();
    for (index, (art, _)) in eintraege.iter().enumerate() {
        match art {
            Art::Nachricht => nachricht.push(index.saturating_add(2)),
            Art::Termin => termin.push(index.saturating_add(2)),
            _ => {}
        }
    }
    let horizonte = HORIZONTE.map(|tag| tag.to_string()).join(",");
    let mut unklare_namen = BTreeMap::<_, usize>::new();
    for (quelle, abruf) in &bericht.namensanschluss_unklar {
        if zeitraum.enthaelt(*abruf) {
            let n = unklare_namen.entry(quelle.as_str()).or_default();
            *n = n.saturating_add(1);
        }
    }
    let namensausschluesse = unklare_namen
        .into_iter()
        .map(|(quelle, n)| format!("{}:{n}", zitiere(quelle)))
        .collect::<Vec<_>>()
        .join(",");
    let mut aus = format!(
        concat!(
            r#"{{"format":"{format}","bereich":"papier","von":"{}","bis":"{}","stand":"{jetzt}","journal_sha":"{}","#,
            r#""eunl_isin":"{}","nicht_datierbar_im_journal":{},"raster":"tag","namensanschluss_unklar":{{{namensausschluesse}}},"horizonte":[{horizonte}]}}"#,
            "\n",
        ),
        zeitraum.von,
        zeitraum.bis,
        sha256_hex(original.as_bytes()),
        LANGFRIST.etf_isin,
        bericht.nicht_datierbar,
        format = FORMAT,
        jetzt = jetzt,
        horizonte = horizonte,
        namensausschluesse = namensausschluesse,
    );
    let grenze = usize::try_from(TEXT_MAX)
        .unwrap_or(0)
        .saturating_sub(BEGRENZT.len());
    for zeile in bericht
        .zeilen
        .iter()
        .filter(|zeile| zeitraum.enthaelt(zeile.anker))
    {
        let belegzeilen = match &zeile.art {
            Ereignisart::Meldung | Ereignisart::AdHoc => &nachricht,
            Ereignisart::Termin => &termin,
        };
        let journalzeile = zeile
            .beleg
            .checked_sub(1)
            .and_then(|index| belegzeilen.get(index))
            .copied();
        let text = zeile_json(zeile, journalzeile);
        if aus.len().saturating_add(text.len()) > grenze {
            aus.push_str(BEGRENZT);
            break;
        }
        aus.push_str(&text);
    }
    aus
}

#[cfg(test)]
mod tests {
    use std::fs;

    use depot_journal::{Journal, NachrichtBeleg};
    use depot_kern::Datum;
    use depot_kern::json::{Json, lies};
    use depot_lage::ereignisfolge::{Abnormal, Messung, Zeitraum as Kursfenster};

    use super::*;

    #[test]
    fn export_erhaelt_negative_rendite_und_beide_z_angaben() -> Result<(), String> {
        let datum = Datum::lies("2026-11-05").ok_or("Kurstag fehlt")?;
        let zeitraum = Kursfenster {
            von: datum,
            bis: datum.plus_tage(7).ok_or("Zieltag fehlt")?,
        };
        let zeit = Zeitpunkt::lies("2026-11-12T18:00:00Z").ok_or("Abrufzeit fehlt")?;
        for z in [None, Some(-12_345)] {
            let mut aus = String::new();
            folge_json(
                &mut aus,
                &Folge {
                    handelstage: 5,
                    wert: zeitraum,
                    eunl: zeitraum,
                    ergebnis: Ergebnis::Aufgeloest(Messung {
                        wert_bp: -175,
                        eunl_bp: -175,
                        ueberschuss_bp: 0,
                        belegt_ab: zeit,
                    }),
                    abnormal: Some(Abnormal {
                        ar_millionstel: -1_100,
                        z_millionstel: z,
                    }),
                },
            );
            let zeile = lies(&aus).map_err(|e| format!("{e:?}"))?;
            let abnormal = zeile.feld("abnormal").ok_or("Abnormale Rendite fehlt")?;
            assert_eq!(
                abnormal.feld("ar_millionstel").and_then(Json::ganz),
                Some(-1_100)
            );
            let z_export = abnormal.feld("z_millionstel").ok_or("z-Feld fehlt")?;
            let betrag = abnormal
                .feld("z_betrag_millionstel")
                .ok_or("z-Betrag-Feld fehlt")?;
            assert_eq!(z_export.ganz(), z);
            assert_eq!(betrag.anzahl(), z.map(i64::unsigned_abs));
            assert_eq!(zeile.feld("wert_bp").and_then(Json::ganz), Some(-175));
        }
        Ok(())
    }

    #[test]
    fn export_nutzt_ankertag_und_originale_journalzeile() -> Result<(), String> {
        let ordner =
            std::env::temp_dir().join(format!("depot-ereignisfolge-{}", crate::neues_token()));
        fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let probe = || -> Result<(), String> {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
            let zeit = |s| Zeitpunkt::lies(s).ok_or("Testzeitpunkt fehlt");
            let ausserhalb = zeit("2026-11-02T11:00:00Z")?;
            let innerhalb = zeit("2026-11-05T11:00:00Z")?;
            for (abruf, artikel) in [
                (
                    ausserhalb,
                    "Allianz meldet Zahlen | https://www.tagesschau.de/ausserhalb",
                ),
                (ausserhalb, "Siemens Energy außerhalb"),
                (innerhalb, "Siemens Energy im Zeitraum"),
                (
                    innerhalb,
                    "SAP meldet Zahlen | https://www.tagesschau.de/vertraulich",
                ),
            ] {
                let beleg = NachrichtBeleg::neu("tagesschau", abruf, b"Probe", abruf, artikel)?;
                assert!(j.belege_nachricht(&beleg).map_err(fehler)?);
            }
            let journalzeile = j
                .eintraege()
                .iter()
                .rposition(|(art, _)| *art == Art::Nachricht)
                .and_then(|i| u64::try_from(i.saturating_add(2)).ok())
                .ok_or("Journalzeile fehlt")?;
            let tag = innerhalb.frankfurt_tag().ok_or("Exporttag fehlt")?;
            // Windows sperrt die Journaldatei, solange das Journal offen ist.
            drop(j);
            let original = fs::read_to_string(&pfad).map_err(|e| e.to_string())?;
            let j = Journal::oeffnen(&pfad).map_err(fehler)?;
            let aus = jsonl(
                j.stand(),
                j.eintraege(),
                &original,
                Zeitraum { von: tag, bis: tag },
                zeit("2026-11-05T12:00:00Z")?,
            );
            assert!(!aus.contains("https://"));
            assert!(!aus.contains("meldet Zahlen"));
            let zeilen: Vec<_> = aus
                .lines()
                .map(lies)
                .collect::<Result<_, _>>()
                .map_err(|e| format!("{e:?}"))?;
            let [kopf, fall] = zeilen.as_slice() else {
                return Err("Es wird genau ein Ereignis im Exportzeitraum erwartet.".into());
            };
            assert_eq!(kopf.feld("format").and_then(Json::text), Some(FORMAT));
            assert_eq!(kopf.feld("raster").and_then(Json::text), Some("tag"));
            assert_eq!(
                kopf.feld("namensanschluss_unklar")
                    .and_then(|o| o.feld("tagesschau"))
                    .and_then(Json::anzahl),
                Some(1)
            );
            assert_eq!(fall.feld("isin").and_then(Json::text), Some("DE0007164600"));
            assert_eq!(
                fall.feld("journalzeile").and_then(Json::anzahl),
                Some(journalzeile)
            );
            let folgen = fall
                .feld("folgen")
                .and_then(Json::liste)
                .ok_or("Folgen fehlen")?;
            let horizonte: Vec<_> = folgen
                .iter()
                .filter_map(|f| f.feld("handelstage").and_then(Json::anzahl))
                .collect();
            assert_eq!(horizonte, (0..=20).collect::<Vec<_>>());
            let vorfenster = fall.feld("vorfenster").ok_or("Vorfenster fehlt")?;
            assert_eq!(
                vorfenster.feld("status").and_then(Json::text),
                Some("zu_wenig_paare")
            );
            assert!(matches!(vorfenster.feld("dimson_paare"), Some(Json::Null)));
            assert!(matches!(
                vorfenster.feld("dimson_beta_millionstel"),
                Some(Json::Null)
            ));
            assert!(matches!(vorfenster.feld("dimson_status"), Some(Json::Null)));
            assert_eq!(
                vorfenster.feld("beta_quelle").and_then(Json::text),
                Some("einfach")
            );
            assert!(matches!(fall.feld("ueberlagert_ab"), Some(Json::Null)));
            Ok(())
        };
        let ergebnis = probe();
        fs::remove_dir_all(&ordner).map_err(|e| e.to_string())?;
        ergebnis
    }
}
