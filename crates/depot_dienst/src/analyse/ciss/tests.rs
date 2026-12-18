use super::*;
use depot_journal::KursBeleg;
use depot_kern::{Herkunft, Kurs, Kurse};
use std::fs;

fn zeit(text: &str) -> Result<Zeitpunkt, String> {
    Zeitpunkt::lies(text).ok_or_else(|| text.to_owned())
}

fn meldung(t: Zeitpunkt, text: &str) -> Result<NachrichtBeleg, String> {
    NachrichtBeleg::neu("ezb-ciss", t, b"Testdaten", t, text)
}

#[test]
fn am_stichtag_zaehlt_nur_ein_frueherer_abruf_desselben_tages() -> Result<(), String> {
    let t = zeit("2026-12-17T23:10:00Z")?;
    let tag = t.frankfurt_tag().ok_or("Tag")?;
    let wert = Lage::lies(&meldung(t, "v1 2026-12-17 48 48")?).ok_or("Messung")?;
    let archiv = Archiv(BTreeMap::from([(tag, wert)]));
    assert!(archiv.vorher(zeit("2026-12-17T23:09:59Z")?).is_none());
    assert!(archiv.vorher(t).is_none());
    assert!(
        archiv
            .vorher(zeit("2026-12-18T07:15:00Z")?)
            .is_some_and(Lage::abwarten)
    );
    assert!(archiv.vorher(zeit("2026-12-19T07:15:00Z")?).is_none());
    assert!(!Lage { usa: 47, ..wert }.abwarten());
    assert!(!Lage { euro: 47, ..wert }.abwarten());
    for text in [
        "v2 2026-12-17 60 60",
        "v1 2026-12-17 61 48",
        "v1 2026-12-18 60 60",
        "v1 2026-12-12 60 60",
    ] {
        assert!(Lage::lies(&meldung(t, text)?).is_none());
    }
    Ok(())
}

#[test]
fn stueckzahl_steht_vorher_fest_und_spread_und_gebuehren_gelten_beidseitig() -> Result<(), String> {
    let hundert = Preis::lies_euro("100").ok_or("Preis")?;
    let neunzig = Preis::lies_euro("90").ok_or("Preis")?;
    let teurer = Preis::lies_euro("101").ok_or("Preis")?;
    // 9 Stück zu 100,05 € statt 99,95 € Verkaufspreis, dazu 1,50 € je Seite.
    assert_eq!(
        modell(hundert, hundert, Some(hundert)),
        Some(Ergebnis::Netto(Cent(-390)))
    );
    // Bei niedrigerem Ausführungskurs weiter 9 Stück, keine nachträgliche Aufstockung.
    assert_eq!(
        modell(hundert, neunzig, Some(hundert)),
        Some(Ergebnis::Netto(Cent(8610)))
    );
    assert_eq!(
        modell(hundert, hundert, Some(neunzig)),
        Some(Ergebnis::Netto(Cent(-9390)))
    );
    assert_eq!(modell(hundert, teurer, None), Some(Ergebnis::KeinEinstieg));
    assert_eq!(modell(hundert, hundert, None), None);
    Ok(())
}

#[test]
fn abwarten_verrechnet_auch_entgangene_gewinne() -> Result<(), String> {
    let mut bilanz = Bilanz::default();
    for wert in [
        Ergebnis::Netto(Cent(-321)),
        Ergebnis::Netto(Cent(540)),
        Ergebnis::KeinEinstieg,
    ] {
        bilanz.erfasse(&wert).ok_or("Rechnung")?;
    }
    let text = bilanz.zeile("Probe");
    assert!(text.contains("2 bewertet, 1 ohne Einstieg"));
    assert!(text.contains("Verluste 3,21 €"));
    assert!(text.contains("Gewinne 5,40 €"));
    assert!(text.contains("-2,19 €"));
    assert!(text.contains("-1,10 € je möglichem Einstieg"));
    bilanz.erfasse(&Ergebnis::Offen).ok_or("Rechnung")?;
    assert!(!bilanz.zeile("Probe").contains("Saldo"));
    Ok(())
}

fn kurs(isin: &Isin, tag: Datum, preis: i64, abruf: Zeitpunkt) -> Result<KursBeleg, String> {
    let zeit = Boerse::Xetra.schluss(tag).ok_or("Schluss")?;
    let k =
        Kurs::neu(Cent(preis), "EUR", tag, zeit, Herkunft::Quelle).map_err(|e| format!("{e:?}"))?;
    KursBeleg::neu("alphavantage", abruf, b"erfundener Kurs", isin.clone(), k)
}

#[test]
fn papierjournal_und_quellenjournal_erst_am_stichtag_verbinden() -> Result<(), String> {
    let daten = std::env::temp_dir().join(format!("ciss-{}", crate::neues_token()));
    fs::create_dir_all(daten.join("papier")).map_err(|e| e.to_string())?;
    let probe = (|| -> Result<(), String> {
        let fehler = |e| format!("{e:?}");
        let pfad = daten.join("journal.txt");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut papier = Journal::oeffnen(&pfad).map_err(fehler)?;
        let vor = zeit("2026-11-24T06:30:00Z")?;
        let wissen = zeit("2026-11-24T07:00:00Z")?;
        let tag = wissen.frankfurt_tag().ok_or("Tag")?;
        let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
        let bezug = Boerse::Xetra.bezugstag(tag).ok_or("Bezug")?;
        let vorpreis = kurs(&etf, bezug, 10_000, vor)?;
        papier.belege_kurs(&vorpreis).map_err(fehler)?;
        papier.belege_wissensstichtag(tag, wissen).map_err(fehler)?;
        let preise = Kurse::neu(vor, vec![(etf.clone(), vorpreis.kurs().clone())])
            .map_err(|e| format!("{e:?}"))?;
        papier.belege_kursgrundlage(tag, &preise).map_err(fehler)?;
        let z = Zeitraum { von: tag, bis: tag };
        assert!(bericht(&daten, papier.stand(), z, wissen).contains("Wissensstichtag · 1."));
        let pfad = daten.join("papier/ezb-ciss.txt");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut quelle = Journal::oeffnen(&pfad).map_err(fehler)?;
        quelle
            .belege_nachricht(&meldung(vor, "v1 2026-11-23 51 49")?)
            .map_err(fehler)?;
        drop(quelle);
        assert!(papier.stand().nachrichten().is_empty());
        assert!(
            Archiv::laden(&daten, wissen)
                .zum_tag(papier.stand(), tag)
                .contains("51/60")
        );
        papier
            .belege_kurs(&kurs(&etf, tag, 10_000, zeit("2026-11-24T17:00:00Z")?)?)
            .map_err(fehler)?;
        let ziel = zieltag(&etf, tag, 5).ok_or("Ziel")?;
        let ende = zeit("2026-12-01T17:00:00Z")?;
        papier
            .belege_kurs(&kurs(&etf, ziel, 9_000, ende)?)
            .map_err(fehler)?;
        let kurz = bericht(&daten, papier.stand(), z, zeit("2026-12-01T16:59:59Z")?);
        assert!(kurz.contains("0 bewertet, 0 ohne Einstieg, 1 offen"));
        let jetzt = bericht(&daten, papier.stand(), z, ende);
        assert!(jetzt.contains("Abwarten | -93,90 €"));
        assert!(jetzt.contains("Verluste 93,90 €"));
        let spaeter = zeit("2026-12-02T07:00:00Z")?;
        papier
            .belege_kurs(&kurs(&etf, ziel, 11_000, spaeter)?)
            .map_err(fehler)?;
        assert_eq!(jetzt, bericht(&daten, papier.stand(), z, spaeter));
        fs::write(&pfad, b"defekt").map_err(|e| e.to_string())?;
        assert!(bericht(&daten, papier.stand(), z, spaeter).contains("kein rechtzeitiger"));
        Ok(())
    })();
    let _ = fs::remove_dir_all(daten);
    probe
}
