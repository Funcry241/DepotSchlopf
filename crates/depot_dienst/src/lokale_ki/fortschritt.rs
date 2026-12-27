//! Die letzten drei Papierläufe mit gespeicherten Auswertungen, unabhängig vom Laufabschluss.
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

use super::speicher::{datei, ordner};
use depot_kern::Zeitpunkt;

pub(super) fn lesen(daten: &Path) -> Vec<(Zeitpunkt, u64, u64, u64)> {
    datei(&ordner(daten).join("durchsatz.txt"), 512)
        .ok()
        .flatten()
        .unwrap_or_default()
        .lines()
        .take(3)
        .filter_map(|zeile| {
            let mut teile = zeile.split_whitespace();
            let zeit = Zeitpunkt::aus_sekunden(teile.next()?.parse().ok()?)?;
            let n = teile.next()?.parse().ok()?;
            let rest = teile.next()?.parse().ok()?;
            let ms = teile.next()?.parse().ok()?;
            (n > 0 && ms > 0 && teile.next().is_none()).then_some((zeit, n, rest, ms))
        })
        .collect()
}

pub(super) fn sichern(daten: &Path, zeit: Zeitpunkt, n: usize, rest: usize, dauer: Duration) {
    let mut text = format!(
        "{} {n} {rest} {}\n",
        zeit.sekunden(),
        dauer.as_millis().max(1)
    );
    for (z, anzahl, offen, ms) in lesen(daten).into_iter().filter(|(z, ..)| *z < zeit).take(2) {
        let _ = writeln!(text, "{} {anzahl} {offen} {ms}", z.sekunden());
    }
    let _ = crate::werkbank::schreibe_ganz(&ordner(daten).join("durchsatz.txt"), &text);
}

pub(super) fn trend(werte: &[(Zeitpunkt, u64, u64, u64)]) -> String {
    let [neu, .., alt] = werte else {
        return String::new();
    };
    let richtung = match neu.2.cmp(&alt.2) {
        std::cmp::Ordering::Less => "sinkt",
        std::cmp::Ordering::Equal => "unverändert",
        std::cmp::Ordering::Greater => "wächst",
    };
    format!(
        "Rückstand {richtung} · {} → {} Belege in {} Läufen.",
        alt.2,
        neu.2,
        werte.len()
    )
}
// Hundertstel pro Laufminute, ohne Gleitkomma. Die Leseprüfung schließt 0 ms aus.
pub(super) fn rate(n: u64, ms: u64) -> String {
    let ms = u128::from(ms);
    let wert = u128::from(n)
        .saturating_mul(6_000_000)
        .saturating_add(ms / 2)
        .checked_div(ms)
        .unwrap_or_default();
    if wert == 0 {
        return "unter 0,01".into();
    }
    format!("{},{:02}", wert / 100, wert % 100)
}

pub(super) fn anzeigen(daten: &Path, html: &mut String) {
    let werte = lesen(daten);
    let Some(&(zeit, n, rest, ms)) = werte.first() else {
        return;
    };
    let (summe, dauer) = werte.iter().fold((0_u64, 0_u64), |(s, d), &(_, k, _, ms)| {
        (s.saturating_add(k), d.saturating_add(ms))
    });
    let rate = rate(n, ms);
    let _ = write!(
        html,
        "<p>Letzte Belegauswertung · {} · {n} Belege ausgewertet · {rate} Belege je Laufminute · damals {rest} offen.",
        depot_lage::zeit_text(zeit)
    );
    if werte.len() == 3 && rest > 0 {
        let laeufe = rest.saturating_mul(3).div_ceil(summe);
        let minuten = rest
            .saturating_mul(dauer)
            .div_ceil(summe.saturating_mul(60_000));
        let _ = write!(
            html,
            " Schätzung aus 3 produktiven Läufen · {laeufe} weitere Läufe · etwa {minuten} Minuten Arbeitszeit ohne Pausen, Leerläufe und neue Meldungen."
        );
    }
    let _ = write!(html, " {}</p>", trend(&werte));
}

#[cfg(test)]
#[test]
fn schaetzung_erst_nach_drei_laeufen() -> Result<(), String> {
    let daten = std::env::temp_dir().join(crate::neues_token());
    std::fs::create_dir_all(ordner(&daten)).map_err(|e| e.to_string())?;
    for i in 1..=4 {
        let z = Zeitpunkt::aus_sekunden(i).ok_or("Zeit")?;
        sichern(&daten, z, 10, 21, Duration::from_secs(60));
        let mut html = String::new();
        anzeigen(&daten, &mut html);
        assert_eq!(html.contains("Rückstand unverändert"), i >= 2);
        assert!(html.contains("10,00 Belege je Laufminute"));
        assert_eq!(html.contains("3 weitere Läufe · etwa 3 Minuten"), i >= 3);
    }
    std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[cfg(test)]
#[test]
fn letzte_rate_und_schaetzung_haben_getrennte_bezuege() -> Result<(), String> {
    let daten = std::env::temp_dir().join(crate::neues_token());
    std::fs::create_dir_all(ordner(&daten)).map_err(|e| e.to_string())?;
    std::fs::write(
        ordner(&daten).join("durchsatz.txt"),
        "2 2 1680 139330\n1 2 1682 60000\n",
    )
    .map_err(|e| e.to_string())?;
    let zeit = Zeitpunkt::aus_sekunden(3).ok_or("Zeit")?;
    sichern(&daten, zeit, 20, 1678, Duration::from_millis(154_810));
    let mut html = String::new();
    anzeigen(&daten, &mut html);
    assert!(
        html.contains("20 Belege ausgewertet · 7,75 Belege je Laufminute"),
        "{html}"
    );
    assert!(
        html.contains("210 weitere Läufe · etwa 413 Minuten"),
        "{html}"
    );
    assert_eq!(rate(2, 139_330), "0,86");
    std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
}
