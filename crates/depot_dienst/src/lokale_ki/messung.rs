//! Verbrauch im überwachten GPU-Intervall. Kein Schätzwert für den ganzen
//! Rechner und kein Ersatz für die externe Kostenbuchung im Papierjournal.
use super::speicher::{datei, ordner};
use crate::werkbank::schreibe_ganz;
use depot_kern::Zeitpunkt;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

const DATEI: &str = "aufwand.txt";
const TARIF: &str = "strompreis.txt";
const LAEUFE: usize = 12;

// Hundertstel Cent je kWh. Kein voreingestellter Tarif.
fn preis(s: &str) -> Option<u64> {
    let (a, b) = s.split_once([',', '.']).unwrap_or((s, "00"));
    if a.is_empty()
        || a.len() > 3
        || !(1..=2).contains(&b.len())
        || !a.bytes().chain(b.bytes()).all(|z| z.is_ascii_digit())
    {
        return None;
    }
    format!("{a}{b:0<2}").parse().ok()
}
fn tarif(daten: &Path) -> Option<u64> {
    preis(datei(&ordner(daten).join(TARIF), 16).ok()??.trim())
}
fn komma(v: u64) -> String {
    format!("{},{:02}", v / 100, v % 100)
}
pub(super) fn speichern(daten: &Path, wert: &str) -> Result<(), String> {
    let wert = wert.trim();
    let text = if wert.is_empty() {
        String::new()
    } else {
        komma(preis(wert).ok_or("Ungültiger Strompreis")?)
    };
    schreibe_ganz(&ordner(daten).join(TARIF), &text)
}
pub(super) fn formular(daten: &Path, token: &str) -> String {
    let wert = tarif(daten).map(komma).unwrap_or_default();
    format!(
        r#"<details id="gpu-kosten"><summary>GPU-Stromkosten schätzen</summary><form method="post" action="/aufgaben/lokale-ki"><input type="hidden" name="t" value="{token}"><label>Strompreis in Cent je kWh <input name="strompreis" inputmode="decimal" maxlength="6" value="{wert}"></label> <button name="aktion" value="strompreis">Speichern</button></form><p>Leer lassen zum Löschen. Der aktuelle Preis gilt für die gesamte angezeigte Stichprobe. Keine Buchung im Depot.</p></details>"#
    )
}

struct Lauf {
    zeit: i64,
    ms: u64,
    gut: u64,
    uebersprungen: u64,
    mwh: Option<u64>,
}

impl Lauf {
    fn lesen(s: &str) -> Option<Self> {
        let mut felder = s.split_whitespace();
        let zeit = felder.next()?.parse().ok()?;
        let ms = felder.next()?.parse().ok()?;
        let gut = felder.next()?.parse().ok()?;
        let uebersprungen = felder.next()?.parse::<u64>().ok()?;
        let mwh = match felder.next()? {
            "-" => None,
            v => Some(v.parse::<u64>().ok()?),
        };
        let max = u64::try_from(super::PAKETE.saturating_mul(super::JE_PAKET)).ok()?;
        (felder.next().is_none()
            && (1..=86_400_000).contains(&ms)
            && uebersprungen.checked_add(gut)? <= max)
            .then_some(Self {
                zeit,
                ms,
                gut,
                uebersprungen,
                mwh,
            })
    }
}
pub(super) fn erfassen(
    daten: &Path,
    start: Zeitpunkt,
    dauer: Duration,
    gut: usize,
    uebersprungen: usize,
    mwh: Option<u64>,
) {
    let pfad = ordner(daten).join(DATEI);
    let Ok(vorher) = datei(&pfad, 2048) else {
        return;
    };
    let mut grenze = start.sekunden();
    let mut text = format!(
        "{} {} {gut} {uebersprungen} {}\n",
        grenze,
        dauer.as_millis().max(1),
        mwh.map_or_else(|| "-".into(), |v| v.to_string())
    );
    for zeile in vorher
        .unwrap_or_default()
        .lines()
        .take(LAEUFE.saturating_sub(1))
    {
        let Some(l) = Lauf::lesen(zeile).filter(|l| l.zeit < grenze) else {
            break;
        };
        grenze = l.zeit;
        let _ = writeln!(text, "{zeile}");
    }
    let _ = schreibe_ganz(&pfad, &text);
}

pub(super) fn bericht(daten: &Path, jetzt: Zeitpunkt) -> Option<String> {
    let text = datei(&ordner(daten).join(DATEI), 2048).ok()??;
    let laeufe = text.lines().map(Lauf::lesen).collect::<Option<Vec<_>>>()?;
    let neu = laeufe.first()?;
    if neu.zeit > jetzt.sekunden()
        || laeufe.len() > LAEUFE
        || laeufe
            .windows(2)
            .any(|p| matches!(p,[a,b] if a.zeit<=b.zeit))
    {
        return None;
    }
    let gut = laeufe.iter().map(|l| l.gut).sum::<u64>();
    let uebersprungen = laeufe.iter().map(|l| l.uebersprungen).sum::<u64>();
    let ms = laeufe.iter().map(|l| l.ms).sum::<u64>();
    let rate = if gut == 0 {
        "0,00".to_owned()
    } else {
        super::fortschritt::rate(gut, ms)
    };
    let anzahl = laeufe.len();
    let mut s = format!(
        "Letzte Läufe ({anzahl}) · {gut} Belege ausgewertet · {uebersprungen} übersprungen · {rate} Belege je Laufminute inklusive Leerläufen"
    );
    let messungen = laeufe.iter().filter(|l| l.mwh.is_some()).count();
    let vollstaendig = messungen == anzahl;
    if !vollstaendig {
        let _ = write!(
            s,
            " · GPU-Verbrauch für {messungen} von {anzahl} Läufen messbar. Gesamtpreis offen."
        );
        if messungen == 0 {
            return Some(s);
        }
        s.push_str(" Teilsumme");
    }
    let mwh = laeufe
        .iter()
        .filter_map(|l| l.mwh)
        .try_fold(0_u64, u64::checked_add)?;
    let _ = write!(
        s,
        " · alle GPUs zusammen geschätzt {} Wh",
        komma(mwh.checked_add(5)? / 10)
    );
    if let Some(ct) = tarif(daten) {
        // Erst nach dem Bezug auf die Belegzahl runden. Der Zähler umfasst
        // auch Anlauf, Tagesvorbereitung und ergebnislose Versuche.
        let zaehler = mwh.checked_mul(ct)?;
        let kosten = zaehler.checked_add(500_000)? / 1_000_000;
        let _ = write!(s, " · {} Cent bei {} Cent/kWh", komma(kosten), komma(ct));
        if vollstaendig && gut > 0 {
            let nenner = gut.checked_mul(10_000)?;
            let je_hundert = zaehler.checked_add(nenner / 2)?.checked_div(nenner)?;
            let _ = write!(
                s,
                " · {} Cent je 100 ausgewertete Belege",
                komma(je_hundert)
            );
        }
    } else {
        s.push_str(" · Strompreis offen");
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ohne_messung_oder_verwertbare_belege_keine_stueckkosten() -> Result<(), String> {
        let d = std::env::temp_dir().join(crate::neues_token());
        let t = Zeitpunkt::aus_sekunden(500).ok_or("Zeit")?;
        speichern(&d, "30")?;
        let lauf = |energie| {
            erfassen(&d, t, Duration::from_secs(30), 0, 3, energie);
            bericht(&d, t).ok_or("Bericht")
        };
        let ohne = lauf(None)?;
        assert!(ohne.contains("0 von 1") && !ohne.contains("Wh") && !ohne.contains("Cent"));
        let leer = lauf(Some(5000))?;
        assert!(leer.contains("0,15 Cent") && !leer.contains("je 100"));
        std::fs::remove_dir_all(d).map_err(|e| e.to_string())
    }

    #[test]
    fn strompreis_und_unvollstaendige_stichprobe() -> Result<(), String> {
        assert_eq!(preis("31.2"), Some(3120));
        assert_eq!(preis("1,23"), Some(123));
        assert_eq!(preis("31"), Some(3100));
        for falsch in ["1,", "-1", "1.003", "1.2,3", "NaN", ""] {
            assert_eq!(preis(falsch), None);
        }
        let d = std::env::temp_dir().join(crate::neues_token());
        let zeit = |s| Zeitpunkt::aus_sekunden(s).ok_or("Zeit");
        let neu = zeit(500)?;
        let minute = Duration::from_secs(60);
        erfassen(&d, zeit(100)?, minute, 10, 1, Some(12_000));
        erfassen(&d, zeit(200)?, minute, 0, 0, Some(8_000));
        assert!(
            bericht(&d, neu)
                .ok_or("Daten")?
                .contains("Strompreis offen")
        );
        speichern(&d, "35,5")?;
        let s = bericht(&d, neu).ok_or("Bericht")?;
        assert!(
            s.contains("5,00 Belege je Laufminute")
                && s.contains("20,00 Wh")
                && s.contains("0,71 Cent bei 35,50")
                && s.contains("7,10 Cent je 100 ausgewertete Belege"),
            "{s}"
        );
        erfassen(&d, zeit(300)?, minute, 5, 0, None);
        let s = bericht(&d, neu).ok_or("Messung")?;
        assert!(
            s.contains("2 von 3")
                && s.contains("Gesamtpreis offen")
                && s.contains("Teilsumme")
                && s.contains("20,00 Wh")
                && s.contains("0,71 Cent")
                && !s.contains("je 100"),
            "{s}"
        );
        assert!(bericht(&d, zeit(290)?).is_none());
        for i in 4_i64..=15 {
            erfassen(&d, zeit(i.saturating_mul(100))?, minute, 1, 0, Some(300));
        }
        assert!(
            bericht(&d, zeit(1600)?)
                .ok_or("Fenster")?
                .contains("12 Belege ausgewertet")
        );
        speichern(&d, "")?;
        assert_eq!(tarif(&d), None);
        std::fs::remove_dir_all(d).map_err(|e| e.to_string())
    }
}
