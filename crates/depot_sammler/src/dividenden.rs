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

/// # Errors
/// Fehlende Zugänge, Sperren und unvollständige Antworten brechen die Serie ab.
pub fn laden(daten: &Path, pause: Duration) -> Result<(), String> {
    let werte = aktien().ok_or("Papierliste fehlt")?;
    let key = Schluessel::aus_anmeldeverwaltung(Anbieter::AlphaVantage)
        .map_err(|_| "Alpha-Vantage-Zugang fehlt")?;
    let reserve = beobachtungsliste()?
        .iter()
        .filter(|w| w.boerse == Boerse::Xetra)
        .count()
        .saturating_add(WEITERE_ABRUFE_ALPHA_VANTAGE);
    for (i, w) in werte.iter().enumerate() {
        if i != 0 {
            std::thread::sleep(pause);
        }
        if depot_journal::kurssperre::kurssperre(daten).is_some() {
            return Err("Kurssperre aktiv".into());
        }
        // Zwischen den Abrufen die gemeinsame Sperre für den Kurslauf freigeben.
        let mut netz = KontingentNetz::neu(Https::neu(), daten, jetzt);
        netz.pruefe_alpha(reserve.saturating_add(werte.len().saturating_sub(i)))?;
        let zeit = jetzt().ok_or("Uhr fehlt")?;
        println!("[Sammler] Prüfe Dividenden für {}", w.kuerzel);
        let roh = hole(&mut netz, &key, w, zeit)?;
        speichern(daten, w, zeit, &roh)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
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
