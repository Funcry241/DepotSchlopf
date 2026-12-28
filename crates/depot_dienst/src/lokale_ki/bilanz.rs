//! Die letzten zwölf Läufe mit offenen Belegen. Keine Texte oder Modellantworten.
use super::speicher::{datei, ordner};
use depot_kern::Zeitpunkt;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

const DATEI: &str = "laufbilanz.txt";

struct Lauf {
    ende: i64,
    offen: usize,
    gespeichert: usize,
    breite: usize,
    uebersprungen: Option<usize>,
}

fn lesen(daten: &Path, jetzt: Zeitpunkt) -> Vec<Lauf> {
    let mut grenze = jetzt.sekunden().saturating_add(1);
    let mut werte = Vec::new();
    let Ok(Some(text)) = datei(&ordner(daten).join(DATEI), 2048) else {
        return werte;
    };
    for zeile in text.lines().take(12) {
        let mut teile = zeile.split_whitespace();
        let mut zahl = || teile.next()?.parse::<usize>().ok();
        let (Some(sek), Some(offen), Some(gespeichert), Some(breite)) =
            (zahl(), zahl(), zahl(), zahl())
        else {
            break;
        };
        let Ok(ende) = i64::try_from(sek) else { break };
        // Vier Felder sind ein Altstand ohne belegte Zahl der Auslassungen.
        let Ok(uebersprungen) = teile.next().map(str::parse::<usize>).transpose() else {
            break;
        };
        if ende >= grenze || teile.next().is_some() || !(1..=super::JE_PAKET).contains(&breite) {
            break;
        }
        werte.push(Lauf {
            ende,
            offen,
            gespeichert,
            breite,
            uebersprungen,
        });
        grenze = ende;
    }
    werte
}

pub(super) fn start(daten: &Path, jetzt: Zeitpunkt, max: usize) -> (usize, bool) {
    lesen(daten, jetzt)
        .first()
        .filter(|l| l.offen > 0 && jetzt.sekunden().saturating_sub(l.ende) <= 7200)
        .map_or((max, false), |l| (l.breite.min(max), l.gespeichert == 0))
}

pub(super) fn sichern(
    daten: &Path,
    zeit: Zeitpunkt,
    dauer: Duration,
    offen: usize,
    gespeichert: usize,
    breite: usize,
    uebersprungen: usize,
) {
    let ende = zeit
        .sekunden()
        .saturating_add(i64::try_from(dauer.as_secs()).unwrap_or_default());
    let mut text = format!("{ende} {offen} {gespeichert} {breite} {uebersprungen}\n");
    for l in lesen(daten, zeit)
        .into_iter()
        .filter(|l| l.ende < ende)
        .take(11)
    {
        let _ = write!(
            text,
            "{} {} {} {}",
            l.ende, l.offen, l.gespeichert, l.breite
        );
        if let Some(n) = l.uebersprungen {
            let _ = write!(text, " {n}");
        }
        text.push('\n');
    }
    let _ = crate::werkbank::schreibe_ganz(&ordner(daten).join(DATEI), &text);
}

pub(super) fn text(daten: &Path, jetzt: Zeitpunkt) -> Option<String> {
    let werte = lesen(daten, jetzt);
    let (neu, alt) = (werte.first()?, werte.last()?);
    let sek = u128::try_from(neu.ende.checked_sub(alt.ende)?).ok()?;
    let leer = werte.iter().filter(|l| l.gespeichert == 0).count();

    if werte.len() == 1 {
        return Some(format!(
            "Erster Lauf · {} ausgewertet · {} offen",
            neu.gespeichert, neu.offen
        ));
    }
    let mut s = format!("{} Läufe · {leer} ohne Auswertung", werte.len());
    let delta = neu.offen.abs_diff(alt.offen) as u128;
    let rate = delta
        .saturating_mul(360_000)
        .saturating_add(sek / 2)
        .checked_div(sek)?;
    let richtung = match neu.offen.cmp(&alt.offen) {
        std::cmp::Ordering::Less => "Abbau",
        std::cmp::Ordering::Greater => "Zuwachs",
        std::cmp::Ordering::Equal => "unverändert",
    };
    let _ = write!(
        s,
        " · Rückstand {} → {} in {} Min. einschließlich Pausen · {richtung} {},{:02} Belege/h",
        alt.offen,
        neu.offen,
        sek.div_ceil(60),
        rate / 100,
        rate % 100
    );
    // Der älteste Stand ist der Ausgangspunkt. Alle nachfolgenden Abnahmen
    // müssen durch gespeicherte Auswertungen erklärbar sein.
    let belegt = werte.windows(2).all(|paar| {
        matches!(paar, [a, b] if a.uebersprungen == Some(0) && b.offen.saturating_sub(a.offen) <= a.gespeichert)
    });
    if neu.offen > 0 && neu.offen < alt.offen && werte.len() >= 3 && sek >= 600 && belegt {
        let minuten = (neu.offen as u128)
            .saturating_mul(sek)
            .div_ceil(delta.saturating_mul(60));
        let _ = write!(
            s,
            " · bei gleichem Nettoabbau noch ca. {} Std. {} Min.",
            minuten / 60,
            minuten % 60
        );
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keine_restzeit_bei_auslassung_altstand_oder_unerklaertem_abbau() -> Result<(), String> {
        let daten = std::env::temp_dir().join(crate::neues_token());
        let jetzt = Zeitpunkt::aus_sekunden(4000).ok_or("Zeit")?;
        for mitte in ["1900 95 5 2 1", "1900 95 5 2", "1900 95 4 2 0"] {
            let pfad = ordner(&daten).join(DATEI);
            crate::werkbank::schreibe_ganz(&pfad, &format!("{mitte}\n100 100 5 2\n"))?;
            sichern(&daten, jetzt, Duration::ZERO, 90, 5, 3, 0);
            let bericht = text(&daten, jetzt).ok_or("Bilanz")?;
            assert!(
                bericht.contains("100 → 90") && !bericht.contains("noch ca."),
                "{bericht}"
            );
            assert_eq!(start(&daten, jetzt, 10), (3, false));
        }
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn netto_mit_pause_leerlauf_und_zugang() -> Result<(), String> {
        let daten = std::env::temp_dir().join(crate::neues_token());
        let zeit = |s| Zeitpunkt::aus_sekunden(s).ok_or("Zeit");
        assert_eq!(start(&daten, zeit(100)?, 10), (10, false));
        for (t, offen, n) in [(100, 100, 5), (1900, 98, 4), (3700, 98, 0)] {
            sichern(&daten, zeit(t)?, Duration::from_secs(60), offen, n, 2, 0);
        }
        let zuletzt = zeit(3760)?;
        let s = text(&daten, zuletzt).ok_or("Bilanz")?;
        assert!(
            s.contains("1 ohne Auswertung") && s.contains("Abbau 2,00 Belege/h"),
            "{s}"
        );
        assert!(s.contains("49 Std. 0 Min."));
        assert_eq!(start(&daten, zuletzt, 10), (2, true));
        assert_eq!(start(&daten, zeit(12000)?, 10), (10, false));
        sichern(&daten, zeit(5500)?, Duration::ZERO, 103, 1, 4, 0);
        let s = text(&daten, zeit(5500)?).ok_or("Bilanz")?;
        assert!(s.contains("Zuwachs") && !s.contains("noch ca."));
        assert!(text(&daten, zeit(90)?).is_none());
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }
}
