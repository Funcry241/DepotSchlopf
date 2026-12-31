//! S5 im gewählten Exportzeitraum. Der Schlüssel besteht ausschließlich aus
//! den festen Orts- und Ursachentexten der typisierten Ereignisse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{Datum, Ereignis, Zeitpunkt, zeit_text};

// Keine Zeiten, Laufnummern, Kontodaten oder Diagnosewerte in der Kennung.
fn abdruck(ort: &str, art: &str) -> String {
    let schluessel = format!("S5-v1|{}:{ort}{}:{art}", ort.len(), art.len());
    depot_kern::abdruck::sha256_hex(schluessel.as_bytes())
}

// Lokale, manuell bestätigte Nachweise. Der Export fragt GitHub nicht ab.
// Eine fehlerhafte Datei darf keinen Befund verbergen und keinen Freitext ausgeben.
pub(super) fn laden(daten: &std::path::Path, luecken: &mut String) -> BTreeMap<String, Zeitpunkt> {
    match super::textdatei(&daten.join("s5-abschluesse.txt")) {
        Ok(None) => return BTreeMap::new(),
        Ok(Some(text)) => {
            if let Some(werte) = crate::jetzt().and_then(|jetzt| lesen(&text, jetzt)) {
                return werte;
            }
        }
        Err(_) => {}
    }
    luecken
        .push_str("- S5-Abschlüsse unlesbar oder ungültig. Alle Befunde werden weiter gezählt.\n");
    BTreeMap::new()
}

fn lesen(text: &str, jetzt: Zeitpunkt) -> Option<BTreeMap<String, Zeitpunkt>> {
    let hex = |s: &str, n| {
        s.len() == n
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && s.bytes().any(|b| b != b'0')
    };
    let mut werte = BTreeMap::<String, Zeitpunkt>::new();
    for zeile in text.lines() {
        let mut felder = zeile.split(';');
        let id = felder.next()?;
        let bis = Zeitpunkt::lies(felder.next()?)?;
        let commit = felder.next()?;
        let testname = felder.next()?;
        let lauf = felder.next()?.strip_prefix("ci-gruen=")?;
        if !lauf.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let lauf = lauf.parse::<u64>().ok()?;
        if !hex(id, 64)
            || bis > jetzt
            || !hex(commit, 40)
            || testname.is_empty()
            || !testname.split("::").all(|teil| {
                !teil.is_empty() && teil.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
            || lauf == 0
            || felder.next().is_some()
        {
            return None;
        }
        let alt = werte.entry(id.to_owned()).or_insert(bis);
        *alt = (*alt).max(bis);
    }
    Some(werte)
}

struct Gruppe {
    bis: Option<Zeitpunkt>,
    tage: BTreeSet<Datum>,
    anzahl: usize,
    zuletzt: Zeitpunkt,
}

pub(super) fn ergaenze(
    aus: &mut String,
    ereignisse: &[&Ereignis],
    abschluesse: &BTreeMap<String, Zeitpunkt>,
) {
    let mut gruppen = BTreeMap::new();
    for e in ereignisse {
        let Some(tag) = e.zeit.frankfurt_tag() else {
            continue;
        };
        let gruppe = gruppen.entry((e.ort, e.ursache)).or_insert_with(|| Gruppe {
            bis: abschluesse.get(&abdruck(e.ort, e.ursache)).copied(),
            tage: BTreeSet::new(),
            anzahl: 0,
            zuletzt: e.zeit,
        });
        if gruppe.bis.is_some_and(|bis| e.zeit <= bis) {
            continue;
        }
        gruppe.tage.insert(tag);
        gruppe.anzahl = gruppe.anzahl.saturating_add(1);
        gruppe.zuletzt = gruppe.zuletzt.max(e.zeit);
    }

    let mut titel = false;
    for ((ort, art), gruppe) in gruppen {
        if gruppe.tage.len() < 3 {
            continue;
        }
        if !titel {
            aus.push_str(concat!(
                "\n### Wiederkehrende Störungen im Zeitraum\n\n",
                "Gleicher Ort und gleiche Ursache an mindestens drei Frankfurter Kalendertagen. ",
                "Mehrere Belege am selben Tag zählen als ein Tag.\n\n",
                "| Ort | Ursache | Belege | Tage | Zuletzt | Zuletzt (UTC) | Fingerabdruck |\n",
                "|---|---|---:|---:|---|---|---|\n",
            ));
            titel = true;
        }
        let _ = writeln!(
            aus,
            "| {ort} | {art} | {} | {} | {} | {} | {} |",
            gruppe.anzahl,
            gruppe.tage.len(),
            zeit_text(gruppe.zuletzt),
            gruppe.zuletzt,
            abdruck(ort, art)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Ereignis, Zeitpunkt, zeit_text};
    fn ergaenze(aus: &mut String, ereignisse: &[&Ereignis]) {
        super::ergaenze(aus, ereignisse, &std::collections::BTreeMap::new());
    }
    #[test]
    fn nur_vollstaendige_abschluesse_zaehlen() -> Result<(), String> {
        let jetzt = Zeitpunkt::lies("2026-11-12T08:00:00Z").ok_or("Zeit")?;
        let id = super::abdruck("Abruf", "Netz");
        let commit = "a".repeat(40);
        let zeile = format!("{id};{jetzt};{commit};probe;ci-gruen=42");
        let alt = zeile.replace("08:00:00", "07:59:59");
        let text = format!("{zeile}\r\n{alt}\r\n{zeile}\r\n");
        let daten = super::lesen(&text, jetzt).ok_or("Abschluss")?;
        assert_eq!(daten.get(&id), Some(&jetzt));
        for falsch in [
            zeile.replace("ci-gruen", "ci-rot"),
            zeile.replace("=42", "=0"),
            zeile.replace("probe", ""),
            zeile.replace(&commit, "abc"),
            zeile.replace("08:00:00", "08:00:01"),
            format!("{zeile};Zusatz"),
        ] {
            assert!(super::lesen(&format!("{zeile}\n{falsch}"), jetzt).is_none());
        }
        Ok(())
    }

    fn stoerung(utc: &str) -> Result<Ereignis, String> {
        Ok(Ereignis {
            zeit: Zeitpunkt::lies(utc).ok_or("Testzeit")?,
            ort: "Abruf",
            stufe: "Fehler",
            ursache: "Netz",
            reaktion: "Geheimwert".into(),
            beleg: "Geheime Laufkennung".into(),
        })
    }

    #[test]
    fn frankfurter_tage_und_getrennte_ursachen() -> Result<(), String> {
        let a = stoerung("2026-11-10T23:15:00Z")?;
        let b = stoerung("2026-11-11T08:00:00Z")?;
        let c = stoerung("2026-11-12T08:00:00Z")?;
        let mut anderer_ort = stoerung("2026-11-13T08:00:00Z")?;
        anderer_ort.ort = "Abgleich";
        let mut andere_art = stoerung("2026-11-13T08:00:00Z")?;
        andere_art.ursache = "Limit";
        let mut aus = String::new();
        ergaenze(&mut aus, &[&a, &b, &c, &anderer_ort, &andere_art]);
        assert!(aus.is_empty());
        Ok(())
    }

    #[test]
    fn eine_zeile_ohne_freitext_und_mit_letzter_zeit() -> Result<(), String> {
        let a = stoerung("2026-11-10T12:15:00Z")?;
        let b = stoerung("2026-11-11T08:00:00Z")?;
        let c = stoerung("2026-11-12T08:00:00Z")?;
        let d = stoerung("2026-11-12T17:00:00Z")?;
        let mut aus = String::new();
        ergaenze(&mut aus, &[&d, &a, &b, &c]);
        assert_eq!(aus.matches("| Abruf |").count(), 1);
        assert!(aus.contains(&format!("| Abruf | Netz | 4 | 3 | {} |", zeit_text(d.zeit))));
        assert!(!aus.contains("Geheim"));
        Ok(())
    }

    #[test]
    fn gleicher_abdruck_ohne_werte_auch_bei_anderer_reihenfolge() -> Result<(), String> {
        let a = stoerung("2026-11-10T12:15:00Z")?;
        let b = stoerung("2026-11-11T08:00:00Z")?;
        let mut c = stoerung("2026-11-12T08:00:00Z")?;
        let mut vorher = String::new();
        ergaenze(&mut vorher, &[&a, &b, &c]);
        c.beleg = "Konto 123456".to_owned();
        c.reaktion = "Kennwort 123456".to_owned();
        let mut nachher = String::new();
        ergaenze(&mut nachher, &[&c, &a, &b]);
        let id = super::abdruck("Abruf", "Netz");
        assert!(nachher.contains(&id));
        assert_eq!(vorher, nachher);
        assert!(!nachher.contains("123456"));
        assert_ne!(id, super::abdruck("Abruf", "Limit"));
        assert_ne!(id, super::abdruck("Abgleich", "Netz"));
        assert_ne!(super::abdruck("ab", "c"), super::abdruck("a", "bc"));
        Ok(())
    }
}
