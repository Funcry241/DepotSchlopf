//! S5 im gewählten Exportzeitraum. Der Schlüssel besteht ausschließlich aus
//! den festen Orts- und Ursachentexten der typisierten Ereignisse.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use super::{Datum, Ereignis, Zeitpunkt, zeit_text};

struct Gruppe {
    tage: BTreeSet<Datum>,
    anzahl: usize,
    zuletzt: Zeitpunkt,
}

pub(super) fn ergaenze(aus: &mut String, ereignisse: &[&Ereignis]) {
    let mut gruppen = BTreeMap::new();
    for e in ereignisse {
        let Some(tag) = e.zeit.frankfurt_tag() else {
            continue;
        };
        let gruppe = gruppen.entry((e.ort, e.ursache)).or_insert_with(|| Gruppe {
            tage: BTreeSet::new(),
            anzahl: 0,
            zuletzt: e.zeit,
        });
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
                "| Ort | Ursache | Belege | Tage | Zuletzt |\n",
                "|---|---|---:|---:|---|\n",
            ));
            titel = true;
        }
        let _ = writeln!(
            aus,
            "| {ort} | {art} | {} | {} | {} |",
            gruppe.anzahl,
            gruppe.tage.len(),
            zeit_text(gruppe.zuletzt)
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Ereignis, Zeitpunkt, ergaenze, zeit_text};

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
}
