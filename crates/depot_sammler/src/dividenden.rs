//! Ausdrücklicher B6.4-Abruf. Keine Änderung des Kursjournals oder des Zeitplans.
use crate::{Anbieter, Https, Netz, Schluessel, jetzt, kontingent::KontingentNetz};
use depot_kern::{
    Boerse, Zeitpunkt,
    dividenden::{Reihe, aktien},
    liste::{WEITERE_ABRUFE_ALPHA_VANTAGE, Wert, beobachtungsliste},
};
use std::{fs::OpenOptions, io::Write as _, path::Path, time::Duration};

fn hole(
    netz: &mut impl Netz,
    key: &Schluessel,
    w: &Wert,
    zeit: Zeitpunkt,
) -> Result<Vec<u8>, &'static str> {
    let url = format!(
        "https://www.alphavantage.co/query?function=DIVIDENDS&symbol={}&apikey={}",
        w.kuerzel,
        key.als_str()
    );
    let roh = netz.hole(&url).map_err(|_| "Abruf fehlgeschlagen")?;
    if key.steht_in(&roh) {
        return Err("Antwort verworfen");
    }
    if std::str::from_utf8(&roh)
        .ok()
        .and_then(|s| Reihe::lesen(w, zeit, s))
        .is_none()
    {
        return Err("Kein eindeutiger Dividendenbeleg. Symbol, Tarif oder Daten prüfen");
    }
    Ok(roh)
}

fn speichern(daten: &Path, w: &Wert, zeit: Zeitpunkt, roh: &[u8]) -> Result<(), &'static str> {
    let pfad = daten.join(format!("b64-{}-{}.json", w.isin.als_str(), zeit.sekunden()));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pfad)
        .map_err(|_| "Beleg nicht angelegt")?;
    f.write_all(roh)
        .and_then(|()| f.sync_all())
        .map_err(|_| "Beleg unvollständig")
}

fn frei(reserve: usize, benutzt: usize) -> usize {
    depot_journal::abrufkontingent::AV_TAG
        .saturating_sub(benutzt)
        .saturating_sub(reserve)
}

fn reihenfolge(daten: &Path, werte: &mut [Wert], zeit: Zeitpunkt) -> Result<(), String> {
    let mut letzte = std::collections::BTreeMap::new();
    for eintrag in std::fs::read_dir(daten).map_err(|_| "Belegordner fehlt")? {
        let beleg = eintrag.map_err(|_| "Belegordner unlesbar")?;
        let name = beleg.file_name();
        let Some((id, s)) = name.to_str().and_then(|n| {
            n.strip_prefix("b64-")?
                .strip_suffix(".json")?
                .split_once('-')
        }) else {
            continue;
        };
        let Some(t) = s.parse().ok().and_then(Zeitpunkt::aus_sekunden) else {
            continue;
        };
        if t <= zeit
            && t.sekunden().to_string() == s
            && werte.iter().any(|w| w.isin.als_str() == id)
        {
            let alt = letzte.entry(id.to_owned()).or_insert((t, beleg.path()));
            if t > alt.0 {
                *alt = (t, beleg.path());
            }
        }
    }
    werte.sort_by_cached_key(|w| {
        let (t, p) = letzte.get(w.isin.als_str())?;
        let m = p.symlink_metadata().ok()?;
        if !m.is_file() || m.len() > 262_144 {
            return None;
        }
        Reihe::lesen(w, *t, &std::fs::read_to_string(p).ok()?)?;
        Some(*t)
    });
    Ok(())
}

/// # Errors
/// Fehlende Zugänge, Sperren und unvollständige Antworten brechen die Serie ab.
pub fn laden(daten: &Path, pause: Duration) -> Result<(), String> {
    let mut werte = aktien().ok_or("Papierliste fehlt")?;
    let key = Schluessel::aus_anmeldeverwaltung(Anbieter::AlphaVantage)
        .map_err(|_| "Alpha-Vantage-Zugang fehlt")?;
    let reserve = beobachtungsliste()?
        .iter()
        .filter(|w| w.boerse == Boerse::Xetra)
        .count()
        .saturating_add(WEITERE_ABRUFE_ALPHA_VANTAGE);
    let start = jetzt().ok_or("Uhr fehlt")?;
    let (benutzt, _) = depot_journal::abrufkontingent::stand(daten, start)?;
    let anzahl = frei(reserve, benutzt).min(werte.len());
    if anzahl == 0 {
        return Err("Kein freier Abruf neben der Kursreserve".into());
    }
    reihenfolge(daten, &mut werte, start)?;
    println!(
        "[Sammler] Dividenden · {anzahl} von {} möglichen Reihen",
        werte.len()
    );
    for (i, w) in werte.iter().take(anzahl).enumerate() {
        if i != 0 {
            std::thread::sleep(pause);
        }
        if depot_journal::kurssperre::kurssperre(daten).is_some() {
            return Err("Kurssperre aktiv".into());
        }
        // Zwischen den Abrufen die gemeinsame Sperre für den Kurslauf freigeben.
        let mut netz = KontingentNetz::neu(Https::neu(), daten, jetzt);
        netz.pruefe_alpha(reserve.saturating_add(1))?;
        let zeit = jetzt().ok_or("Uhr fehlt")?;
        if zeit.frankfurt_tag() != start.frankfurt_tag() {
            return Err("Tageswechsel".into());
        }
        println!("[Sammler] Prüfe Dividenden für {}", w.kuerzel);
        let roh = hole(&mut netz, &key, w, zeit)?;
        speichern(daten, w, zeit, &roh)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reserve_und_fehlende_zuerst() -> Result<(), String> {
        assert_eq!(
            (frei(14, 0), frei(14, 4), frei(14, 6), frei(14, 20)),
            (6, 2, 0, 0)
        );
        let pfad =
            std::env::temp_dir().join(format!("depot-b64-prioritaet-{}", std::process::id()));
        std::fs::create_dir(&pfad).map_err(|e| e.to_string())?;
        let mut werte = aktien().ok_or("Liste")?;
        let w = werte.first().ok_or("Aktie")?;
        let id = w.isin.clone();
        let t = Zeitpunkt::aus_sekunden(1_700_000_000).ok_or("Zeit")?;
        let roh = format!(
            r#"{{"symbol":"{}","data":[{{"ex_dividend_date":"2020-05-04","amount":"1.00"}}]}}"#,
            w.kuerzel
        );
        speichern(&pfad, w, t, roh.as_bytes())?;
        reihenfolge(&pfad, &mut werte, t)?;
        assert!(werte.last().is_some_and(|x| x.isin == id));
        assert!(werte.iter().take(frei(14, 0)).all(|x| x.isin != id));
        std::fs::remove_dir_all(pfad).map_err(|e| e.to_string())
    }
    struct Probe(String);
    impl Netz for Probe {
        fn hole(&mut self, adresse: &str) -> Result<Vec<u8>, crate::NetzFehler> {
            assert!(
                adresse.starts_with("https://www.alphavantage.co/query?function=DIVIDENDS&symbol=")
            );
            Ok(self.0.as_bytes().to_vec())
        }
    }

    #[test]
    fn symbol_und_antwort_vor_ablage_pruefen() -> Result<(), String> {
        let key = Schluessel::neu("TESTWERT1234")?;
        let zeit = Zeitpunkt::aus_sekunden(1_700_000_000).ok_or("Zeit")?;
        let w = aktien().and_then(|v| v.into_iter().next()).ok_or("Liste")?;
        let roh = format!(
            r#"{{"symbol":"{}","data":[{{"ex_dividend_date":"2020-05-04","amount":"1.00","payment_date":"2020-05-08"}}]}}"#,
            w.kuerzel
        );
        assert!(hole(&mut Probe(roh.clone()), &key, &w, zeit).is_ok());
        for schlecht in [
            roh.replace(&w.kuerzel, "IBM"),
            roh.replace("1.00", "TESTWERT1234"),
            r#"{"Information":"Kontingent"}"#.into(),
        ] {
            assert!(hole(&mut Probe(schlecht), &key, &w, zeit).is_err());
        }
        Ok(())
    }
}
