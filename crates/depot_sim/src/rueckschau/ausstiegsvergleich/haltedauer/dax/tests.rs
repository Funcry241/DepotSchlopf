use super::*;
use crate::rueckschau::ausstiegsvergleich::Schluss;
use depot_kern::{Cent, Preis};

fn tag(s: &str) -> Result<Datum, String> {
    Datum::lies(s).ok_or(s.to_string())
}
fn kalender(bis: &str) -> Result<Kalender, String> {
    Kalender::neu(Zeitpunkt::neu(tag(bis)?, 21, 0, 0).ok_or("Zeit")?).ok_or("Kalender".into())
}

#[test]
fn alle_tage_genau_dreissig_oder_vierzig_und_keine_fortschreibung() -> Result<(), String> {
    let k = kalender("2027-01-15")?;
    assert_eq!((k.alle.len(), k.liste.len()), (62, 68));
    let ende = tag(GEPRUEFT)?;
    assert!(k.tage.last().is_some_and(|d| *d <= ende));
    assert!(mitglieder(&k.liste, tag("2026-12-28")?).is_none());
    let start = tag(START)?;
    let wechsel = tag("2021-09-20")?;
    for &d in k.tage.iter().filter(|d| **d >= start) {
        let ids = mitglieder(&k.liste, d).ok_or_else(|| d.to_string())?;
        assert_eq!(ids.len(), if d < wechsel { 30 } else { 40 });
    }
    Ok(())
}

#[test]
fn wirksamkeit_rueckkehr_und_umtausch() -> Result<(), String> {
    let k = kalender(GEPRUEFT)?;
    for (datum, drin, draussen) in [
        ("2015-09-03", "DE0005470405", "DE000A1ML7J1"),
        ("2015-09-21", "DE000A1ML7J1", "DE0005470405"),
        ("2016-07-18", "DE000A2AA253", "DE0005810055"),
        ("2017-04-04", "DE0005810055", "DE000A2AA253"),
        ("2018-10-29", "IE00BZ12WP82", "DE000A2E4L75"),
        ("2020-08-21", "DE0007472060", "DE000A2E4K43"),
        ("2020-08-24", "DE000A2E4K43", "DE0007472060"),
        ("2023-02-27", "DE000CBK1001", "IE00BZ12WP82"),
        ("2026-08-12", "DE0005785604", "DE000FRE5EN2"),
        ("2026-08-13", "DE000FRE5EN2", "DE0005785604"),
        ("2026-01-07", "NL0015002CX3", "NL0015002SN0"),
        ("2026-01-08", "NL0015002SN0", "NL0015002CX3"),
        ("2026-06-22", "DE0006070006", "DE000PAH0038"),
    ] {
        let ids = mitglieder(&k.liste, tag(datum)?).ok_or("Liste")?;
        assert!(ids.iter().any(|id| id.als_str() == drin));
        assert!(ids.iter().all(|id| id.als_str() != draussen));
    }
    Ok(())
}

#[test]
fn tausch_mit_vorlauf_ohne_nachruecken_und_ohne_zukunftswissen() -> Result<(), String> {
    let mut k = kalender("2016-01-29")?;
    let stichtag = tag("2015-09-21")?;
    let beginn = k
        .tage
        .binary_search(&stichtag)
        .map_err(|_| "Stichtag")?
        .checked_sub(21)
        .ok_or("Start")?;
    k.tage = k
        .tage
        .get(beginn..beginn.checked_add(82).ok_or("Ende")?)
        .ok_or("Fenster")?
        .to_vec();
    let mut h = Historie::default();
    let ids = mitglieder(&k.liste, stichtag).ok_or("Korb")?;
    let neu = Isin::neu("DE000A1ML7J1").map_err(|e| format!("{e:?}"))?;
    // Vonovia führt schon am Vorabend. Für Lanxess fehlt die ganze Reihe.
    for id in ids.iter().chain([&k.etf]) {
        for (i, &d) in k.tage.iter().enumerate() {
            let betrag = if id == &neu && i > 0 {
                if d > stichtag { 11_000 } else { 10_500 }
            } else {
                10_000
            };
            h.kurse.entry(id.clone()).or_default().insert(
                d,
                Schluss {
                    preis: Preis::aus_cent(Cent(betrag)).ok_or("Preis")?,
                    abruf: X.schluss(d).ok_or("Zeit")?,
                },
            );
        }
    }
    let mut text = String::new();
    k.rechnung(&h, None, &mut text).ok_or("Rechnung")?;
    assert!(text.contains("| Auswahl gegen EUNL | 1 | +4"), "{text}");
    let letzter = *k.tage.last().ok_or("Ende")?;
    h.kurse.get_mut(&neu).ok_or("Neu")?.remove(&letzter);
    text.clear();
    k.rechnung(&h, None, &mut text).ok_or("Rechnung")?;
    assert!(text.contains("kein vollständiger Vergleich"));
    text.clear();
    k.rechnung(&h, Some(&Buch::default()), &mut text)
        .ok_or("Dividenden")?;
    assert!(text.contains("zu wenige belegte Gattungen"));
    Ok(())
}

#[test]
fn keine_spaeteren_austritte_im_lueckenbericht() -> Result<(), String> {
    let k = kalender("2020-08-21")?;
    let mut text = String::new();
    luecken::schreiben(
        &mut text,
        &k,
        &Historie::default(),
        &Buch::default(),
        tag("2020-08-21")?,
    );
    assert!(text.contains("Wirecard"));
    assert!(!text.contains("Insolvenz"));
    assert!(!text.contains("Delivery Hero"));
    Ok(())
}

#[test]
fn historischer_kurs_bleibt_ausserhalb_des_festen_korbs() -> Result<(), String> {
    use depot_journal::KursBeleg;
    use depot_kern::{Herkunft, Kurs};
    let id = Isin::neu("DE0007472060").map_err(|e| format!("{e:?}"))?;
    let datum = tag("2019-06-03")?;
    let zeit = X.schluss(datum).ok_or("Schluss")?;
    let kurs = Kurs::neu(Cent(10_000), "EUR", datum, zeit, Herkunft::Quelle)
        .map_err(|e| format!("{e:?}"))?;
    let abruf = Zeitpunkt::neu(datum, 21, 0, 0).ok_or("Abruf")?;
    let beleg = KursBeleg::neu("kursprobe", abruf, b"Testkurs", id.clone(), kurs)?;
    let mut h = Historie::default();
    h.nimm_schluss(&beleg, abruf);
    assert!(!h.kurse.contains_key(&id));
    h.schluss_an(&beleg, zeit, X);
    assert!(!h.kurse.contains_key(&id));
    h.schluss_an(&beleg, abruf, X);
    assert!(h.kurse.contains_key(&id));
    Ok(())
}
