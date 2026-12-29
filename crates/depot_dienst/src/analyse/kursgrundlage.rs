use std::fmt::Write as _;

use depot_journal::{KursBeleg, Stand};
use depot_kern::{Datum, Zeitpunkt};

use super::Zeitraum;
use depot_kern::{Devisen, Preis, abdruck::sha256_hex, liste::QUELLE_US};
use std::collections::BTreeMap;
use std::path::Path;

fn stempel(t: Zeitpunkt) -> String {
    t.to_string().replace(['-', ':'], "")
}

struct Archiv<'a> {
    daten: &'a Path,
    ezb: BTreeMap<String, Option<(String, Devisen)>>,
}

impl<'a> Archiv<'a> {
    fn neu(daten: &'a Path) -> Self {
        let mut ezb = BTreeMap::new();
        if let Ok(dateien) = std::fs::read_dir(daten.join("roh/ezb-referenzkurse")) {
            for datei in dateien.flatten() {
                let name = datei.file_name();
                let Some(t) = name.to_str().and_then(|n| n.strip_suffix(".xml")) else {
                    continue;
                };
                if t.len() == 16
                    && t.bytes().enumerate().all(|(i, c)| match i {
                        8 => c == b'T',
                        15 => c == b'Z',
                        _ => c.is_ascii_digit(),
                    })
                {
                    ezb.insert(t.to_owned(), None);
                }
            }
        }
        Self { daten, ezb }
    }

    fn referenz(&mut self, bis: &str, tag: Datum) -> Option<(Preis, &str, &str)> {
        let (zeit, eintrag) = self
            .ezb
            .range_mut::<str, _>((std::ops::Bound::Unbounded, std::ops::Bound::Included(bis)))
            .next_back()?;
        if eintrag.is_none() {
            let pfad = self
                .daten
                .join("roh/ezb-referenzkurse")
                .join(format!("{zeit}.xml"));
            let xml = super::textdatei(&pfad).ok()??;
            *eintrag = Some((sha256_hex(xml.as_bytes()), Devisen::lies_ezb(&xml).ok()?));
        }
        let (hash, kurse) = eintrag.as_ref()?;
        Some((kurse.usd_je_eur(tag)?, zeit, hash))
    }

    fn zerlegung(&mut self, beleg: &KursBeleg) -> String {
        if beleg.quelle() != QUELLE_US {
            return "— | — | — | — | EUR".into();
        }
        let bis = stempel(beleg.abruf());
        let tag = beleg.kurs().handelstag();
        let pfad = self
            .daten
            .join("roh/tiingo")
            .join(format!("{bis}_{}.csv", beleg.isin()));
        let usd = super::textdatei(&pfad)
            .ok()
            .flatten()
            .filter(|csv| sha256_hex(csv.as_bytes()) == beleg.roh())
            .and_then(|csv| depot_kern::tiingo::lies_tageskurse(&csv).ok())
            .and_then(|reihe| reihe.kurse.into_iter().find(|k| k.datum == tag))
            .map(|k| k.schluss);
        let schluss = usd.map_or_else(|| "offen".into(), Preis::euro_text);
        let Some((rate, zeit, hash)) = self.referenz(&bis, tag) else {
            return format!("{schluss} | offen | — | — | offen");
        };
        let status = match usd.and_then(|p| Devisen::mit_referenzkurs(p, rate)) {
            None => "offen",
            Some(p) if p == beleg.kurs().preis() => "stimmt",
            Some(_) => "Abweichung",
        };
        format!(
            "{schluss} | {} | {zeit} | `{hash}` | {status}",
            rate.euro_text()
        )
    }
}

pub(super) fn bericht(daten: &Path, stand: &Stand, zeitraum: Zeitraum) -> String {
    let mut text = String::from(
        "\n## Kursgrundlage des Papiertags\n\nHier stehen die als Kursgrundlage protokollierten Schlusskurse. Die Antwort-SHA-256 identifiziert die ursprüngliche Quellenantwort. Alle Zeitstempel stehen in UTC.\n",
    );
    let mut archiv = Archiv::neu(daten);
    text.push_str("\nVerlustzerlegung für US-Werte: Der USD-Schluss stammt aus der per SHA-256 geprüften Kursantwort. Die Gegenrechnung nutzt den Tageskurs des Handelstags aus der letzten archivierten EZB-Datei bis zum Kursabruf. Das Journal verknüpft die XML-Datei nicht eindeutig. Fehlende oder ungeprüfte Daten bleiben offen.\n");
    let mut stichtag_belegt = false;
    for tag in zeitraum.tage() {
        let Some(stichtag) = stand.wissensstichtag(tag) else {
            continue;
        };
        stichtag_belegt = true;
        let belege = stand.kursgrundlage(tag);
        tagesbericht(&mut archiv, &mut text, tag, stichtag, belege.as_deref());
    }
    if !stichtag_belegt {
        text.push_str("\nIm Zeitraum ist kein Wissensstichtag belegt.\n");
    }
    text
}

fn tagesbericht(
    archiv: &mut Archiv<'_>,
    text: &mut String,
    tag: Datum,
    stichtag: Zeitpunkt,
    belege: Option<&[&KursBeleg]>,
) {
    let _ = writeln!(text, "\n### {tag} · Wissensstichtag {stichtag}\n");
    match belege {
        None => text.push_str("Für diesen Papiertag ist keine Kursgrundlage protokolliert.\n"),
        Some([]) => {
            text.push_str("Für diesen Papiertag ist eine leere Kursgrundlage protokolliert.\n");
        }
        Some(belege) => {
            text.push_str(
                "| ISIN | Preis in EUR | Kurszeit | Abrufzeit | Quelle | Antwort-SHA-256 | Schluss USD | EZB USD je EUR | EZB-Stand UTC | EZB-SHA-256 | EUR-Gegenrechnung |\n|---|---:|---|---|---|---|---:|---:|---|---|---|\n",
            );
            for beleg in belege {
                let kurs = beleg.kurs();
                let _ = writeln!(
                    text,
                    "| {} | {} | {} | {} | {} | `{}` | {} |",
                    beleg.isin(),
                    kurs.preis().euro_text(),
                    kurs.zeitpunkt(),
                    beleg.abruf(),
                    beleg.quelle(),
                    beleg.roh(),
                    archiv.zerlegung(beleg),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::Journal;
    use depot_kern::{Herkunft, Isin, Kurs, Kurse, Preis};

    #[test]
    fn bericht_nutzt_protokollierten_kurs_statt_spaeterem_abruf() -> Result<(), String> {
        let tag = Datum::lies("2026-11-24").ok_or("Tag")?;
        let kurstag = tag.plus_tage(-1).ok_or("Kurstag")?;
        let kurszeit = Zeitpunkt::neu(kurstag, 20, 0, 0).ok_or("Kurszeit")?;
        let abruf = Zeitpunkt::neu(tag, 7, 0, 0).ok_or("Abrufzeit")?;
        let stichtag = Zeitpunkt::neu(tag, 8, 0, 0).ok_or("Stichtag")?;
        let spaeter = Zeitpunkt::neu(tag, 9, 0, 0).ok_or("Späterer Abruf")?;
        let isin = Isin::neu("DE0008404005").map_err(|e| format!("ISIN: {e:?}"))?;
        let preis = Preis::lies_cent_text("4115.5").ok_or("Preis")?;
        let kurs = Kurs::exakt(preis, "EUR", kurstag, kurszeit, Herkunft::Quelle)
            .map_err(|e| format!("Kurs: {e:?}"))?;
        let auswahl = Kurse::neu(abruf, vec![(isin.clone(), kurs.clone())])
            .map_err(|e| format!("Kursauswahl: {e:?}"))?;
        let beleg = KursBeleg::neu(
            "tiingo",
            abruf,
            b"date,close\n2026-11-23,49.386\n",
            isin.clone(),
            kurs.clone(),
        )?;
        let nachtrag = KursBeleg::neu("tiingo", spaeter, b"Neue Antwort", isin, kurs)?;
        let wurzel =
            std::env::temp_dir().join(format!("depot-kursgrundlage-{}", crate::neues_token()));
        std::fs::create_dir(&wurzel).map_err(|e| e.to_string())?;
        let ergebnis = (|| {
            let io = |e: std::io::Error| e.to_string();
            let roh = wurzel.join("roh");
            std::fs::create_dir_all(roh.join("tiingo")).map_err(io)?;
            std::fs::create_dir_all(roh.join("ezb-referenzkurse")).map_err(io)?;
            let csv = roh.join("tiingo/20261124T070000Z_DE0008404005.csv");
            std::fs::write(&csv, "date,close\n2026-11-23,49.386\n").map_err(io)?;
            let xml = r#"<gesmes:Envelope xmlns:gesmes="x" xmlns="y"><Cube><Cube time="2026-11-23"><Cube currency="USD" rate="1.2000"/></Cube></Cube></gesmes:Envelope>"#;
            std::fs::write(roh.join("ezb-referenzkurse/20261124T065900Z.xml"), xml).map_err(io)?;
            std::fs::write(
                roh.join("ezb-referenzkurse/20261124T070001Z.xml"),
                "zu spät",
            )
            .map_err(io)?;
            let pfad = wurzel.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            journal.belege_kurs(&beleg).map_err(fehler)?;
            journal
                .belege_wissensstichtag(tag, stichtag)
                .map_err(fehler)?;
            let zeitraum = Zeitraum { von: tag, bis: tag };
            let alt = bericht(&wurzel, journal.stand(), zeitraum);
            journal
                .belege_kursgrundlage(tag, &auswahl)
                .map_err(fehler)?;
            journal.belege_kurs(&nachtrag).map_err(fehler)?;
            let text = bericht(&wurzel, journal.stand(), zeitraum);
            std::fs::write(csv, "date,close\n2026-11-23,50\n").map_err(io)?;
            let offen = bericht(&wurzel, journal.stand(), zeitraum);
            Ok::<_, String>((alt, text, offen))
        })();
        std::fs::remove_dir_all(&wurzel).map_err(|e| e.to_string())?;
        let (alt, text, offen) = ergebnis?;
        assert!(text.contains("| 49,386 | 1,20 | 20261124T065900Z |"));
        assert!(text.contains("| stimmt |"));
        assert!(offen.contains("| offen | 1,20 |"));
        assert!(!offen.contains("| stimmt |"));
        assert!(alt.contains("keine Kursgrundlage protokolliert"));
        assert!(!alt.contains("| ISIN |"));
        assert!(text.contains("2026-11-24 · Wissensstichtag 2026-11-24T08:00:00Z"));
        assert!(text.contains(&format!(
            "| DE0008404005 | 41,155 | 2026-11-23T20:00:00Z | 2026-11-24T07:00:00Z | tiingo | `{}` |",
            beleg.roh()
        )));
        assert!(!text.contains("Originalantwort"));
        assert!(!text.contains(nachtrag.roh()));
        Ok(())
    }
}
