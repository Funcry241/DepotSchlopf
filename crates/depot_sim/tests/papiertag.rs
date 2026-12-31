//! Der Papiertag mit belegten Schlusskursen. Alle Zahlen sind fuer den Test gesetzt; die
//! Kurse tragen die Herkunft `Quelle`, wie der Sammler sie belegt. Jede Vorbereitung prueft
//! ihren Erfolg ausdruecklich und endet sonst mit „Vorbedingung …“.

use std::fs;
use std::sync::OnceLock;

use depot_journal::{Art, Journal, KursBeleg, NachrichtBeleg};
use depot_kern::{
    BeraterId, Cent, Datum, Herkunft, Instrument, InstrumentArt, Isin, Kurs, Preis, Topf, TopfId,
    Universum, Vorschlag, Zeitpunkt,
};
use depot_sim::{
    Antwort, Ausgang, Drehbuch, Gefragt, LaufFehler, Papierdatei, Papierkonto, Stumm, Urteil,
    gefragt, papiertag,
};

#[test]
fn schlagzeilenabdeckung_zaehlt_aktien_nach_abruf_einmal() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut journal = ort.oeffnen()?;
    let tag = tag(16)?;
    let frueh = some(Zeitpunkt::frankfurt(tag, 9, 0, 0), "Abruf")?;
    let spaet = some(Zeitpunkt::frankfurt(tag, 11, 0, 0), "Späterer Abruf")?;
    for (zeit, text) in [
        (frueh, "SAP meldet Zahlen"),
        (frueh, "SAP nennt Ausblick"),
        (frueh, "EUNL im Überblick"),
        (frueh, "Meldung ohne Bezug | https://example.test/allianz"),
        (spaet, "NVIDIA meldet Zahlen"),
    ] {
        let beleg = NachrichtBeleg::neu("rss-test", zeit, b"Testdaten", zeit, text)?;
        vorbedingung(journal.belege_nachricht(&beleg), "Nachrichtenbeleg")?;
    }
    let (aktien, anzahl) = papiertag::schlagzeilen_abdeckung(journal.stand(), tag, tag, frueh)?;
    assert_eq!(anzahl, 20);
    assert_eq!(aktien.into_iter().collect::<Vec<_>>(), [sap()?]);
    Ok(())
}

#[test]
fn sec_zaehlt_nur_in_der_auswahl_fuer_die_hauptfrage() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut journal = ort.oeffnen()?;
    let datum = tag(5)?;
    let zeit = some(Zeitpunkt::neu(datum, 15, 0, 0), "Abruf")?;
    let sec_zeit = some(Zeitpunkt::neu(datum, 16, 0, 0), "SEC-Abruf")?;
    let link = "https://example.test/jpm";
    for nr in 0..depot_sim::MAX_NACHRICHTEN_LAGE {
        let text = if nr == 0 {
            format!("Schlagzeile {nr:02} | {link}")
        } else {
            format!("Schlagzeile {nr:02}")
        };
        let beleg = NachrichtBeleg::neu("rss-test", zeit, b"Testdaten", zeit, &text)?;
        vorbedingung(journal.belege_nachricht(&beleg), "RSS-Beleg")?;
    }
    let sec = NachrichtBeleg::neu(
        depot_kern::quelle::QUELLE_SEC,
        sec_zeit,
        b"Testdaten",
        zeit,
        &format!("JPMorgan Chase (US46625H1005): Pflichtmeldung 8-K | {link}"),
    )?;
    vorbedingung(journal.belege_nachricht(&sec), "SEC-Beleg")?;
    let vor_sec = papiertag::nachrichtenbelege_am(journal.stand(), datum, zeit);
    assert!(!vor_sec.contains(&&sec));
    let hauptfrage = papiertag::nachrichtenbelege_am(journal.stand(), datum, sec_zeit);
    assert!(hauptfrage.contains(&&sec));
    assert_eq!(hauptfrage.len(), depot_sim::MAX_NACHRICHTEN_LAGE);
    let auswahl = papiertag::nachrichtenbelege_ohne_sec_am(journal.stand(), datum, sec_zeit);
    assert_eq!(auswahl, vor_sec, "SEC darf RSS nicht verdrängen");
    Ok(())
}

mod hilfe;
use hilfe::{Ort, Vorlage};

fn vorbedingung<T, E: std::fmt::Debug>(r: Result<T, E>, was: &str) -> Result<T, String> {
    r.map_err(|e| format!("Vorbedingung {was}: {e:?}"))
}

fn some<T>(o: Option<T>, was: &str) -> Result<T, String> {
    o.ok_or_else(|| format!("Vorbedingung {was}"))
}

fn tag(t: u8) -> Result<Datum, String> {
    some(Datum::neu(2026, 11, t), "Datum")
}

fn sap() -> Result<Isin, String> {
    vorbedingung(Isin::neu("DE0007164600"), "ISIN SAP")
}

fn allianz() -> Result<Isin, String> {
    vorbedingung(Isin::neu("DE0008404005"), "ISIN Allianz")
}

fn universum() -> Result<Universum, String> {
    Ok(Universum::neu(
        [("SAP", sap()?), ("Allianz", allianz()?)]
            .into_iter()
            .map(|(name, isin)| Instrument {
                isin,
                name: name.into(),
                art: InstrumentArt::Aktie,
            })
            .collect(),
    ))
}

fn start() -> Result<Vec<Topf>, String> {
    Ok(vec![
        vorbedingung(Topf::neu(TopfId::A, Cent(500_000)), "Topf A")?,
        vorbedingung(Topf::neu(TopfId::B, Cent(500_000)), "Topf B")?,
    ])
}

/// Belegt wie der Sammler: je Wert der Vortag und der Tag, abgerufen um 17:40 Uhr.
fn belege(j: &mut Journal, t: u8, preise: &[(&Isin, &str, &str)]) -> Result<(), String> {
    let heute = tag(t)?;
    let vortag = tag(t.saturating_sub(1))?;
    let abruf = some(Zeitpunkt::frankfurt(heute, 17, 40, 0), "Abruf")?;
    for (isin, alt, neu) in preise {
        for (d, p) in [(vortag, alt), (heute, neu)] {
            let zeit = some(Zeitpunkt::frankfurt(d, 17, 35, 0), "Schluss")?;
            let preis = some(Preis::lies_euro(p), "Preis")?;
            let kurs = vorbedingung(Kurs::exakt(preis, "EUR", d, zeit, Herkunft::Quelle), "Kurs")?;
            let beleg = vorbedingung(
                KursBeleg::neu("alphavantage", abruf, p.as_bytes(), (*isin).clone(), kurs),
                "Beleg",
            )?;
            vorbedingung(j.belege_kurs(&beleg), "Beleg schreiben")?;
        }
    }
    Ok(())
}

fn konto(ort: &Ort, j: &Journal) -> Result<Papierdatei, String> {
    Papierdatei::oeffnen(&ort.konto, !j.stand().toepfe().is_empty(), &start()?)
}

fn stumm_tag(ort: &Ort, heute: u8) -> Result<Result<Ausgang, LaufFehler>, String> {
    let mut j = ort.oeffnen()?;
    let mut k = konto(ort, &j)?;
    Ok(papiertag(
        &mut j,
        tag(heute)?,
        &universum()?,
        &start()?,
        &mut Stumm,
        &mut Stumm,
        &mut k,
    ))
}

fn verlaufsbeleg(j: &mut Journal, tag: Datum, abruf: Zeitpunkt, euro: i64) -> Result<(), String> {
    let zeit = some(Zeitpunkt::frankfurt(tag, 17, 35, 0), "Schluss")?;
    let preis = some(Preis::aus_cent(Cent(euro.saturating_mul(100))), "Preis")?;
    let kurs = vorbedingung(
        Kurs::exakt(preis, "EUR", tag, zeit, Herkunft::Quelle),
        "Kurs",
    )?;
    let beleg = vorbedingung(
        KursBeleg::neu("alphavantage", abruf, b"Verlaufsbeleg", sap()?, kurs),
        "Beleg",
    )?;
    vorbedingung(j.belege_kurs(&beleg), "Kurs schreiben")
}

fn verlaufsprobe(j: &mut Journal, fehlt: &[i64]) -> Result<(Datum, Zeitpunkt, Vec<Datum>), String> {
    let bis = tag(13)?;
    let wissen = some(Zeitpunkt::frankfurt(bis, 18, 0, 0), "Wissensstand")?;
    let abruf = some(Zeitpunkt::frankfurt(bis, 17, 40, 0), "Abruf")?;
    let mut tage = vec![bis];
    let mut datum = bis;
    for i in 0_i64..=20 {
        if !fehlt.contains(&i) {
            verlaufsbeleg(j, datum, abruf, 121_i64.saturating_sub(i))?;
        }
        datum = some(depot_kern::Boerse::Xetra.bezugstag(datum), "Handelstag")?;
        tage.push(datum);
    }
    Ok((bis, wissen, tage))
}

#[test]
fn verlauf_21_tage() -> Result<(), String> {
    use depot_sim::kursverlauf::{Verlauf, kursverlauf};
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let (bis, wissen, _) = verlaufsprobe(&mut j, &[])?;
    assert_eq!(
        kursverlauf(j.stand(), &sap()?, bis, wissen),
        Verlauf::Da {
            t1_bp: 83,
            t5_bp: 431,
            t20_bp: 1980,
            unter_hoch_bp: 0,
            ueber_tief_bp: 1980,
            schwankung: Some((5, 83)),
        }
    );
    Ok(())
}

fn nyse_verlaufsprobe(
    fehlender_tag: Option<Datum>,
) -> Result<depot_sim::kursverlauf::Verlauf, String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = vorbedingung(Isin::neu("US46625H1005"), "JPM")?;
    let bis = some(Datum::neu(2026, 4, 7), "Dienstag nach Ostern")?;
    let montag = some(Datum::neu(2026, 4, 6), "Ostermontag")?;
    let abruf = some(Zeitpunkt::frankfurt(bis, 22, 30, 0), "Abruf")?;
    let boerse = depot_kern::Boerse::Nyse;
    let mut datum = bis;
    let mut nr = 0;
    while nr < 21_u8 {
        if datum != montag {
            if fehlender_tag != Some(datum) {
                let schluss = some(boerse.schluss(datum), "NYSE-Schluss")?;
                let preis = if datum == bis { 10_100 } else { 10_000 };
                let kurs = vorbedingung(
                    Kurs::neu(Cent(preis), "EUR", datum, schluss, Herkunft::Quelle),
                    "Kurs",
                )?;
                let beleg = vorbedingung(
                    KursBeleg::neu("tiingo", abruf, b"Schlusskurs", isin.clone(), kurs),
                    "Beleg",
                )?;
                vorbedingung(j.belege_kurs(&beleg), "Kurs schreiben")?;
            }
            nr = nr.saturating_add(1);
        }
        datum = some(boerse.bezugstag(datum), "Handelstag")?;
    }
    Ok(depot_sim::kursverlauf::kursverlauf(
        j.stand(),
        &isin,
        bis,
        abruf,
    ))
}

#[test]
fn verlauf_ueber_ostermontag() -> Result<(), String> {
    use depot_sim::kursverlauf::Verlauf;
    let verlauf = nyse_verlaufsprobe(None)?;
    assert!(
        matches!(verlauf, Verlauf::Da { t1_bp: 100, .. }),
        "{verlauf:?}"
    );
    Ok(())
}

#[test]
fn verlauf_echte_luecke() -> Result<(), String> {
    let dienstag = some(Datum::neu(2026, 3, 31), "Dienstag")?;
    assert_eq!(
        nyse_verlaufsprobe(Some(dienstag))?,
        depot_sim::kursverlauf::Verlauf::ZuWenig
    );
    Ok(())
}

#[test]
fn zu_wenig_verlauf() -> Result<(), String> {
    use depot_sim::kursverlauf::{Verlauf, kursverlauf};
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let (bis, wissen, _) = verlaufsprobe(&mut j, &[20])?;
    assert_eq!(
        kursverlauf(j.stand(), &sap()?, bis, wissen),
        Verlauf::ZuWenig
    );
    Ok(())
}

#[test]
fn luecke_3_tage() -> Result<(), String> {
    use depot_sim::kursverlauf::{Verlauf, kursverlauf};
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let (bis, wissen, _) = verlaufsprobe(&mut j, &[7, 8, 9])?;
    assert_eq!(
        kursverlauf(j.stand(), &sap()?, bis, wissen),
        Verlauf::ZuWenig
    );
    Ok(())
}

#[test]
fn boersenfrei_zaehlt_nicht() -> Result<(), String> {
    use depot_sim::kursverlauf::kursverlauf;
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let (bis, wissen, _) = verlaufsprobe(&mut j, &[])?;
    let vorher = kursverlauf(j.stand(), &sap()?, bis, wissen);
    let samstag = tag(7)?;
    verlaufsbeleg(&mut j, samstag, wissen, 999)?;
    assert_eq!(kursverlauf(j.stand(), &sap()?, bis, wissen), vorher);
    Ok(())
}

#[test]
fn letzter_beleg_je_tag() -> Result<(), String> {
    use depot_sim::kursverlauf::{Verlauf, kursverlauf};
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let (bis, wissen, tage) = verlaufsprobe(&mut j, &[20])?;
    let datum = *some(tage.get(20), "Ältester Handelstag")?;
    for (minute, preis) in [(40, 99), (41, 101), (42, 999)] {
        let abruf = some(Zeitpunkt::frankfurt(bis, 17, minute, 0), "Abruf")?;
        verlaufsbeleg(&mut j, datum, abruf, preis)?;
    }
    let wissen = some(Zeitpunkt::frankfurt(bis, 17, 41, 0), "Wissensstand")?.min(wissen);
    assert!(matches!(
        kursverlauf(j.stand(), &sap()?, bis, wissen),
        Verlauf::Da { t20_bp: 1980, .. }
    ));
    Ok(())
}

#[test]
fn erster_papiertag_eroeffnet_depot_und_schliesst_ab() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "230.10", "231.00"), (&allianz()?, "350", "351.5")],
    )?;
    drop(j);
    let aus = stumm_tag(&ort, 5)?;
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    let j = ort.oeffnen()?;
    assert_eq!(j.stand().toepfe().len(), 2);
    assert_eq!(j.stand().abschluss().map(|a| a.datum), Some(tag(5)?));
    assert_eq!(
        depot_sim::papiervergleich::auftragswechsel(j.stand()),
        Some(tag(5)?)
    );
    assert!(
        j.stand().ki().buchungen().is_empty(),
        "ohne Anbindung wird nichts reserviert"
    );
    let texte: Vec<&str> = j
        .stand()
        .begruendungen()
        .iter()
        .map(|(_, _, t)| t.as_str())
        .collect();
    assert!(
        texte.iter().any(|t| t.contains("nicht angebunden")),
        "{texte:?}"
    );
    // Stumm nennt keinen Grund; im Journal steht dann keine Klammer.
    assert!(
        !texte.iter().any(|t| t.contains("nicht angebunden (")),
        "{texte:?}"
    );
    assert!(ort.konto.is_file(), "Papierkonto als Datei");
    drop(j);
    // Derselbe Tag noch einmal: nichts geschieht.
    let vorher = vorbedingung(fs::read(&ort.journal), "Journal lesen")?;
    let aus = stumm_tag(&ort, 5)?;
    assert_eq!(aus, Ok(Ausgang::SchonAbgeschlossen(tag(5)?)));
    assert_eq!(
        vorbedingung(fs::read(&ort.journal), "Journal lesen")?,
        vorher
    );
    Ok(())
}

#[test]
fn kurse_nicht_von_heute_halten_ohne_eintrag() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    drop(j);
    let vorher = vorbedingung(fs::read(&ort.journal), "Journal lesen")?;
    let aus = stumm_tag(&ort, 6)?;
    assert!(matches!(aus, Err(LaufFehler::Halt(_))), "{aus:?}");
    assert_eq!(
        vorbedingung(fs::read(&ort.journal), "Journal lesen")?,
        vorher
    );
    Ok(())
}

#[test]
fn kursbelege_nach_abschluss_beginnen_keinen_tag() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    drop(j);
    stumm_tag(&ort, 5)?.map_err(|e| format!("Tag 1: {e:?}"))?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        6,
        &[(&sap()?, "231", "232"), (&allianz()?, "351", "352")],
    )?;
    assert_eq!(j.stand().seit_abschluss(), 0);
    drop(j);
    let aus = stumm_tag(&ort, 6)?;
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    Ok(())
}

#[test]
fn veraendertes_papierkonto_haelt_beim_abgleich() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    drop(j);
    stumm_tag(&ort, 5)?.map_err(|e| format!("Tag 1: {e:?}"))?;
    let text = vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?;
    let falsch = text.replace("bargeld;1000000", "bargeld;1000001");
    assert_ne!(falsch, text, "Vorbedingung: Bargeld in der Datei");
    vorbedingung(fs::write(&ort.konto, falsch), "Konto schreiben")?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        6,
        &[(&sap()?, "231", "232"), (&allianz()?, "351", "352")],
    )?;
    drop(j);
    let aus = stumm_tag(&ort, 6)?;
    assert!(
        matches!(&aus, Err(LaufFehler::Halt(t)) if t.contains("Kontowächter: [Bargeld")),
        "{aus:?}"
    );
    Ok(())
}

#[test]
fn papierkonto_datei_passt_nur_zum_depot() -> Result<(), String> {
    let ort = Ort::neu()?;
    // Depot im Journal, aber keine Datei: Halt.
    assert!(Papierdatei::oeffnen(&ort.konto, true, &start()?).is_err());
    // Neues Konto ohne Depot: wird angelegt; unveraendert ohne Depot ist es eine angefangene
    // Einrichtung und wird fortgesetzt (K23-03).
    Papierdatei::oeffnen(&ort.konto, false, &start()?)?;
    Papierdatei::oeffnen(&ort.konto, false, &start()?)?;
    // Zu anderen Starttoepfen passt es nicht.
    let anders = [vorbedingung(Topf::neu(TopfId::A, Cent(1)), "Topf")?];
    assert!(Papierdatei::oeffnen(&ort.konto, false, &anders).is_err());
    Ok(())
}

#[test]
fn papierkonto_text_nur_in_eigener_form() -> Result<(), String> {
    let k = some(Papierkonto::eroeffne(&start()?), "Konto")?;
    let text = k.als_text();
    assert_eq!(Papierkonto::aus_text(&text), Ok(k));
    assert!(Papierkonto::aus_text(&text.replace("bargeld;", "bargeld;0")).is_err());
    assert!(Papierkonto::aus_text(&format!("{text}unbekannt;1\n")).is_err());
    assert!(Papierkonto::aus_text("").is_err());
    Ok(())
}

/// Die Kauforder bleibt bis zum naechsten Schluss offen und uebersteht den Neustart.
/// Der spaetere Kurs wird zum aufgerundeten Cent ausgefuehrt.
#[test]
fn kauf_wartet_auf_spaeteren_kurs_und_rundet_auf() -> Result<(), String> {
    use depot_journal::Konto;
    use depot_sim::Broker;

    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap, "230", "230.105"), (&allianz, "350", "351")],
    )?;
    let heute = tag(5)?;
    let (mut dachs, mut maus) = kaeufer(heute, &sap);
    let mut k = konto(&ort, &j)?;
    let aus = papiertag(
        &mut j,
        heute,
        &universum()?,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    let lage = some(j.stand().offene_auftraege().next(), "Offene Kauforder")?;
    let nr = lage.beleg.nr;
    let versand = some(lage.versand, "Versandzeit")?;
    assert!(lage.ausfuehrungen.is_empty());
    drop(k);
    drop(j);

    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    let alte_kurse = vorbedingung(
        depot_sim::tageskurse(j.stand(), &universum()?),
        "Alte Kurse",
    )?;
    k.markt(&alte_kurse.heute);
    let order = some(k.order(nr), "Offene Order im Papierkonto")?;
    assert_eq!(order.status, depot_journal::KontoStatus::Offen);
    assert!(order.ausfuehrungen.is_empty());
    // Der Vortag wird beim naechsten Abruf nochmals belegt. Sein Kurs liegt vor dem Versand.
    belege(
        &mut j,
        6,
        &[(&sap, "230.105", "230.106"), (&allianz, "351", "351")],
    )?;
    let aus = papiertag(
        &mut j,
        tag(6)?,
        &universum()?,
        &start()?,
        &mut Stumm,
        &mut Stumm,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let lage = some(j.stand().auftrag(nr), "Kauforder")?;
    let fill = some(lage.ausfuehrungen.first(), "Ausfuehrung")?;
    let kurszeit = some(fill.kurszeit, "Kurszeit")?;
    assert_eq!(lage.versand, Some(versand));
    assert_eq!(kurszeit.datum(), Some(tag(6)?));
    assert!(kurszeit > versand);
    assert_eq!(k.konto().sendungen(), 1, "kein zweiter Versand");
    let a = some(j.stand().toepfe().get(&TopfId::A), "Topf A")?;
    let stueck = a.stueck(&sap);
    assert!(stueck > 0, "SAP gekauft");
    assert_eq!(fill.kurs, Cent(23_023), "Briefkurs zum aufgerundeten Cent");
    assert!(j.gleiche_ab(&k).map_err(|e| format!("{e:?}"))?.is_empty());
    // Das Konto in der Datei ist das Konto des Laufs.
    let datei = vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?;
    assert_eq!(datei, k.konto().als_text());
    assert!(
        j.eintraege().iter().any(|(art, _)| *art == Art::Abschluss),
        "abgeschlossen"
    );
    Ok(())
}

/// Ein Kauf von Dachs mit Zustimmung von Maus am Tag `t`.
fn kaeufer(d: Datum, sap: &Isin) -> (Drehbuch, Drehbuch) {
    let mut dachs = Drehbuch::default();
    dachs.antworten.insert(
        d,
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "SAP".into(),
            vorschlag: Some(Vorschlag {
                erwartung_bp: std::collections::BTreeMap::new(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                berater: BeraterId::Dachs,
                zielgewichte_bp: [(sap.clone(), 2_000)].into_iter().collect(),
                begruendung: [(sap.clone(), "beobachtet".to_string())]
                    .into_iter()
                    .collect(),
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        },
    );
    let mut maus = Drehbuch::default();
    maus.urteile.insert(
        d,
        Urteil {
            verwertbar: true,
            zustimmung: true,
            begruendung: "passt".into(),
            abgelehnt: None,
        },
    );
    (dachs, maus)
}

/// Maus' Gegenprobe 1 (PR #23): Laesst sich das Papierkonto nicht schreiben, haelt der Tag an,
/// bevor das Journal eine Ausfuehrung oder den Abschluss bestaetigt.
#[test]
fn schreibfehler_des_kontos_haelt_vor_jeder_bestaetigung() -> Result<(), String> {
    let ort = Ort::neu()?;
    let sap = sap()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    let mut k = konto(&ort, &j)?;
    let vorher = vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?;
    // Die Nebendatei ist ein Ordner: Jedes Schreiben des Kontos scheitert.
    vorbedingung(
        fs::create_dir_all(ort.konto.with_extension("txt.neu")),
        "Schreiben blockieren",
    )?;
    let d = tag(5)?;
    let (mut dachs, mut maus) = kaeufer(d, &sap);
    let aus = papiertag(
        &mut j,
        d,
        &universum()?,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(matches!(aus, Err(LaufFehler::Halt(_))), "{aus:?}");
    assert!(j.stand().abschluss().is_none(), "kein Abschluss");
    assert!(
        j.stand()
            .auftraege()
            .iter()
            .all(|l| l.ausfuehrungen.is_empty()),
        "keine bestaetigte Ausfuehrung"
    );
    assert_eq!(
        vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?,
        vorher
    );
    Ok(())
}

/// Maus' Gegenprobe 2 (PR #23): Auch ein schon abgeschlossener Tag gleicht zuerst ab.
#[test]
fn schon_abgeschlossen_erst_nach_dem_abgleich() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    drop(j);
    stumm_tag(&ort, 5)?.map_err(|e| format!("Tag 1: {e:?}"))?;
    let text = vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?;
    let falsch = text.replace("bargeld;1000000", "bargeld;1000001");
    assert_ne!(falsch, text, "Vorbedingung: Bargeld in der Datei");
    vorbedingung(fs::write(&ort.konto, falsch), "Konto schreiben")?;
    let aus = stumm_tag(&ort, 5)?;
    assert!(
        matches!(&aus, Err(LaufFehler::Halt(t)) if t.contains("Kontowächter: [Bargeld")),
        "{aus:?}"
    );
    Ok(())
}

/// Maus' Gegenprobe 3 (PR #23): Ein Erststart, der vor dem Depot anhaelt, laesst sich
/// wiederholen, sobald Kurse da sind.
#[test]
fn erststart_ohne_kurse_ist_wiederholbar() -> Result<(), String> {
    let ort = Ort::neu()?;
    let aus = stumm_tag(&ort, 5)?;
    assert!(matches!(aus, Err(LaufFehler::Halt(_))), "{aus:?}");
    let mut j = ort.oeffnen()?;
    assert!(j.stand().toepfe().is_empty(), "Vorbedingung: kein Depot");
    belege(
        &mut j,
        5,
        &[(&sap()?, "230", "231"), (&allianz()?, "350", "351")],
    )?;
    drop(j);
    let aus = stumm_tag(&ort, 5)?;
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    Ok(())
}

/// Ein angefangenes Konto mit Bewegung gilt ohne Depot im Journal nicht als Einrichtung.
#[test]
fn konto_mit_bewegung_ohne_depot_haelt() -> Result<(), String> {
    let ort = Ort::neu()?;
    Papierdatei::oeffnen(&ort.konto, false, &start()?)?;
    let text = vorbedingung(fs::read_to_string(&ort.konto), "Konto lesen")?;
    vorbedingung(
        fs::write(&ort.konto, text.replace("sendungen;0", "sendungen;1")),
        "Konto schreiben",
    )?;
    assert!(Papierdatei::oeffnen(&ort.konto, false, &start()?).is_err());
    Ok(())
}

/// Kostenschutz im Papiertag: Nach 23 Papiertagen mit Vorschlag und Zweitmeinung ist der
/// Monat beider KIs voll gebucht (46 Aufrufe). Am 24. Tag fragt der Papiertag niemanden, bucht
/// nichts und schreibt den Grund ins Journal. Der Tag schliesst trotzdem ab.
#[test]
fn neues_kontingent_erlaubt_regulaere_beratung_nach_46_aufrufen() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut dachs = Drehbuch::default();
    let mut maus = Drehbuch::default();
    for t in 2..=25_u8 {
        let d = tag(t)?;
        for (buch, wer) in [(&mut dachs, BeraterId::Dachs), (&mut maus, BeraterId::Maus)] {
            buch.antworten.insert(
                d,
                Antwort {
                    halten: std::collections::BTreeMap::new(),
                    prognose: None,
                    verwertbar: true,
                    einschaetzung: "SAP".into(),
                    vorschlag: Some(Vorschlag {
                        erwartung_bp: std::collections::BTreeMap::new(),
                        limit_bp: std::collections::BTreeMap::new(),
                        stopp_bp: std::collections::BTreeMap::new(),
                        berater: wer,
                        zielgewichte_bp: [(sap.clone(), 2_000)].into_iter().collect(),
                        begruendung: [(sap.clone(), "beobachtet".to_string())]
                            .into_iter()
                            .collect(),
                        belege: std::collections::BTreeMap::new(),
                        park: None,
                    }),
                },
            );
            buch.urteile.insert(
                d,
                Urteil {
                    verwertbar: true,
                    zustimmung: false,
                    begruendung: "abwarten".into(),
                    abgelehnt: None,
                },
            );
        }
    }
    for t in 2..=25_u8 {
        let mut j = ort.oeffnen()?;
        belege(&mut j, t, &[(&sap, "230", "231"), (&allianz, "350", "351")])?;
        let mut k = konto(&ort, &j)?;
        let aus = papiertag(
            &mut j,
            tag(t)?,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        );
        assert!(
            matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
            "Tag {t}: {aus:?}"
        );
    }
    assert_eq!(dachs.aufrufe, 48, "Dachs: 24 Tage zu je zwei Aufrufen");
    assert_eq!(maus.aufrufe, 48, "Maus: 24 Tage zu je zwei Aufrufen");
    let j = ort.oeffnen()?;
    assert_eq!(j.stand().ki().buchungen().len(), 96, "jede Frage gebucht");
    let t25 = tag(25)?;
    let schutz: Vec<&str> = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(d, wer, _)| *d == t25 && wer == "Kostenschutz")
        .map(|(_, _, t)| t.as_str())
        .collect();
    assert!(schutz.is_empty(), "{schutz:?}");
    Ok(())
}

/// Maus' Befund 2 zu PR #33: Was der Papiertag verwendet, steht im Journal, und nur das zaehlt.
/// Eine verworfene Antwort traegt keinen Vorschlag weiter, ein verworfenes Urteil ist keine
/// Zustimmung; beides steht ausdruecklich als verworfen da.
#[test]
fn verworfene_antwort_und_urteil_stehen_als_verworfen() -> Result<(), String> {
    let (sap, allianz) = (sap()?, allianz()?);
    let d = tag(5)?;
    for (antwort_gut, urteil_gut, zustimmung) in [
        (false, true, true),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        let ort = Ort::neu()?;
        let mut j = ort.oeffnen()?;
        belege(&mut j, 5, &[(&sap, "230", "231"), (&allianz, "350", "351")])?;
        let (mut dachs, mut maus) = kaeufer(d, &sap);
        for a in dachs.antworten.values_mut() {
            a.verwertbar = antwort_gut;
        }
        for u in maus.urteile.values_mut() {
            u.verwertbar = urteil_gut;
            u.zustimmung = zustimmung;
        }
        let mut k = konto(&ort, &j)?;
        let aus = papiertag(
            &mut j,
            d,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        );
        assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
        let gekauft = !j.stand().auftraege().is_empty();
        assert_eq!(gekauft, antwort_gut && (!urteil_gut || zustimmung));
        let ersatz = j.stand().begruendungen().iter().any(|(_, wer, text)| {
            wer == "Regelwerk" && text.contains("ZweitmeinungAusgefallen · Kaufzielgewichte × 0,5")
        });
        assert_eq!(ersatz, antwort_gut && !urteil_gut);
        let mit = |wer: &str| -> Vec<Gefragt> {
            j.stand()
                .begruendungen()
                .iter()
                .filter(|(_, w, _)| w == wer)
                .filter_map(|(_, _, t)| gefragt(t))
                .collect()
        };
        let erwartet = |gut: bool| {
            if gut {
                Gefragt::Verwendet
            } else {
                Gefragt::Verworfen
            }
        };
        assert!(
            mit("Dachs").contains(&erwartet(antwort_gut)),
            "{:?}",
            mit("Dachs")
        );
        if antwort_gut {
            assert!(
                mit("Maus").contains(&erwartet(urteil_gut)),
                "{:?}",
                mit("Maus")
            );
        } else {
            // Maus prueft nichts (kein Vorschlag); als Fragerin von Topf B antwortet sie.
            assert!(
                !mit("Maus").contains(&Gefragt::Verworfen),
                "{:?}",
                mit("Maus")
            );
        }
    }
    Ok(())
}

#[test]
fn gefragt_erkennt_nur_die_eigenen_begruendungszeilen() {
    // Lesen: nur die eigenen Worte nach dem Topf zaehlen.
    assert_eq!(
        gefragt("Topf A: Antwort verwendet: x"),
        Some(Gefragt::Verwendet)
    );
    assert_eq!(gefragt("Topf B: Veto: x"), Some(Gefragt::Verwendet));
    assert_eq!(
        gefragt("Topf B: Antwort verworfen, kein Urteil: x"),
        Some(Gefragt::Verworfen)
    );
    assert_eq!(
        gefragt("Topf A: nicht angebunden (kein Schlüssel), nicht gefragt; kein Vorschlag"),
        Some(Gefragt::NichtAngebunden(Some("kein Schlüssel".into())))
    );
    assert_eq!(
        gefragt("Topf A: nicht angebunden, nicht gefragt; kein Vorschlag"),
        Some(Gefragt::NichtAngebunden(None))
    );
    // Alte Journale (vor `verwertbar`): verworfene Antworten und Urteile sind kein Beitrag,
    // ein echtes Veto schon (Maus' Restbefund zu PR #33).
    assert_eq!(
        gefragt("Topf B: Veto: keine verwertbare Antwort: Limit [Kosten 0 von 24 Cent]"),
        Some(Gefragt::Verworfen)
    );
    assert_eq!(
        gefragt("Topf A: keine verwertbare Antwort: unlesbar [Kosten 3 von 24 Cent]"),
        Some(Gefragt::Verworfen)
    );
    assert_eq!(
        gefragt("Topf B: Veto: zu konzentriert [Kosten 3 von 24 Cent]"),
        Some(Gefragt::Verwendet)
    );
    assert_eq!(
        gefragt("Topf A: Antwort verwendet: keine verwertbare Antwort: x"),
        Some(Gefragt::Verworfen)
    );
    assert_eq!(gefragt("Topf A: SAP 2000 bp: Antwort verwendet: x"), None);
    assert_eq!(gefragt("Antwort verwendet: x"), None);
}

/// Nur gehaltene Werte sind Pflicht: Fehlt einem Kandidaten der Kurs von heute, laeuft der Tag
/// ohne ihn, und der Grund steht unter `Auswahl`. Fehlt er einem gehaltenen Wert, faellt der
/// Zyklus aus, und niemand wird gefragt.
#[test]
fn kandidat_ohne_kurs_faellt_aus_gehaltener_wert_haelt_den_zyklus() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    // Am 05.11. hat nur SAP einen Kurs; Allianz ist heute nicht handelbar.
    belege(&mut j, 5, &[(&sap, "230", "231")])?;
    let d = tag(5)?;
    let (mut dachs, mut maus) = kaeufer(d, &sap);
    let mut k = konto(&ort, &j)?;
    let aus = papiertag(
        &mut j,
        d,
        &universum()?,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    let begr = j.stand().begruendungen().to_vec();
    let auswahl: Vec<&str> = begr
        .iter()
        .filter(|(_, wer, _)| wer == depot_sim::AUSWAHL)
        .map(|(_, _, t)| t.as_str())
        .collect();
    assert_eq!(auswahl.len(), 1, "{auswahl:?}");
    assert!(
        auswahl.iter().all(|t| t.contains("KursFehlt")),
        "{auswahl:?}"
    );
    assert!(
        !begr.iter().any(|(_, wer, _)| wer == "Daten"),
        "kein Ausfall: {begr:?}"
    );
    assert!(j.stand().offene_auftraege().any(|l| l.beleg.isin == sap));
    // Zunaechst wird die Order am naechsten Schluss ausgefuehrt.
    belege(&mut j, 6, &[(&sap, "231", "231"), (&allianz, "350", "351")])?;
    drop(k);
    drop(j);
    let aus = stumm_tag(&ort, 6)?;
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let mut j = ort.oeffnen()?;
    assert!(some(j.stand().toepfe().get(&TopfId::A), "Topf A")?.stueck(&sap) > 0);

    // Am 09.11. fehlt der Kurs des nun gehaltenen SAP: Der Zyklus faellt aus.
    belege(&mut j, 9, &[(&allianz, "350", "351")])?;
    drop(j);
    let aus = stumm_tag(&ort, 9)?;
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    let j = ort.oeffnen()?;
    let montag = tag(9)?;
    let daten: Vec<&str> = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(tag, wer, _)| *tag == montag && wer == "Daten")
        .map(|(_, _, t)| t.as_str())
        .collect();
    assert!(
        daten.iter().any(|t| t.contains("KursFehlt")),
        "gehaltener Wert ohne Kurs: {daten:?}"
    );
    assert!(
        daten.iter().any(|t| t.starts_with("Zyklus faellt aus")),
        "{daten:?}"
    );
    Ok(())
}

/// Maus' Restbefund zu #34: Ein Sicherheitsabbruch des Sammlers (die Quelle gab den Schluessel
/// zurueck) hinterlaesst `daten/kurse.halt`. Solange sie liegt, beginnt auch ein von Hand
/// gestarteter Papiertag nicht; die schon belegten Teilkurse werden nicht verwendet.
#[test]
fn kurssperre_haelt_auch_den_handstart() -> Result<(), String> {
    let ort = Ort::neu()?;
    let daten = ort.dir.join("daten");
    vorbedingung(fs::create_dir_all(&daten), "daten")?;
    let pfad = daten.join("journal.txt");
    vorbedingung(Journal::einrichten(&pfad), "Einrichtung")?;
    let mut j = vorbedingung(Journal::oeffnen(&pfad), "Journal")?;
    belege(&mut j, 5, &[(&sap()?, "230", "231")])?;
    drop(j);
    vorbedingung(
        fs::write(daten.join("kurse.halt"), "Sicherheitsabbruch\n"),
        "Sperre",
    )?;
    let vorher = vorbedingung(fs::read(&pfad), "Journal lesen")?;
    let r = depot_sim::papierlauf::papier(&ort.dir, tag(5)?, &universum()?, &mut Stumm, &mut Stumm);
    assert!(
        r.as_ref().is_err_and(|e| e.contains("kurse.halt")),
        "Papiertag trotz Kurssperre: {r:?}"
    );
    assert_eq!(vorbedingung(fs::read(&pfad), "Journal lesen")?, vorher);
    assert!(!daten.join("papierkonto.txt").exists());
    Ok(())
}

#[test]
fn bereichshalt_und_nothalt_verhindern_den_papiertag_vor_der_einrichtung() -> Result<(), String> {
    for gemeinsam in [false, true] {
        let ort = Ort::neu()?;
        let daten = ort.dir.join("daten");
        if gemeinsam {
            depot_journal::bereichshalt::nothalt(&daten)?;
        } else {
            depot_journal::bereichshalt::setzen(&daten)?;
        }
        let lauf =
            depot_sim::papierlauf::papier(&ort.dir, tag(5)?, &universum()?, &mut Stumm, &mut Stumm);
        let erwartet = if gemeinsam { "Not-Halt" } else { "angehalten" };
        assert!(lauf.is_err_and(|grund| grund.contains(erwartet)));
        assert!(!daten.join("papierkonto.txt").exists());
        assert!(!daten.join("journal.txt").exists());
    }
    Ok(())
}

/// Abruf je Boerse (Wolfgang, 05.11.2026): Werte verschiedener Boersen werden je kurz nach
/// ihrem Schluss abgerufen. Das Alter eines Kurses misst sich an seinem eigenen Abruf, nicht am
/// spaetesten Abruf des Tages: Der Xetra-Kurs von 17:40 Uhr ist nicht zu alt, nur weil ein
/// anderer Wert um 22:00 Uhr abgerufen wurde.
#[test]
fn alter_je_abruf_nicht_je_spaetestem_abruf() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(&mut j, 5, &[(&sap()?, "230", "231")])?;
    // Allianz hier als Wert einer spaeteren Boerse: Schluss 21:50, Abruf 22:00 Uhr.
    let heute = tag(5)?;
    let vortag = tag(4)?;
    let abruf = some(Zeitpunkt::frankfurt(heute, 22, 0, 0), "Abruf")?;
    for (d, p, h, m) in [(vortag, "350", 21, 50), (heute, "351", 21, 50)] {
        let zeit = some(Zeitpunkt::frankfurt(d, h, m, 0), "Schluss")?;
        let preis = some(Preis::lies_euro(p), "Preis")?;
        let kurs = vorbedingung(Kurs::exakt(preis, "EUR", d, zeit, Herkunft::Quelle), "Kurs")?;
        let beleg = vorbedingung(
            KursBeleg::neu("alphavantage", abruf, p.as_bytes(), allianz()?, kurs),
            "Beleg",
        )?;
        vorbedingung(j.belege_kurs(&beleg), "Beleg schreiben")?;
    }
    drop(j);
    let aus = stumm_tag(&ort, 5)?;
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { .. })),
        "Ausgang: {aus:?}"
    );
    let j = ort.oeffnen()?;
    let begr = j.stand().begruendungen();
    assert!(
        !begr
            .iter()
            .any(|(_, wer, t)| (wer == "Daten" || wer == depot_sim::AUSWAHL)
                && t.contains("KursZuAlt")),
        "{begr:?}"
    );
    Ok(())
}

/// Merkt sich, was er in der Lage gesehen hat; schlaegt nichts vor.
#[derive(Default)]
struct Leser {
    gesehen: Vec<String>,
}

impl depot_sim::Berater for Leser {
    fn vorschlagen(
        &mut self,
        _erlaubnis: depot_journal::AufrufErlaubnis,
        lage: &depot_sim::Lage<'_>,
    ) -> Antwort {
        self.gesehen.extend(lage.ereignisse.iter().cloned());
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "gelesen".into(),
            vorschlag: None,
        }
    }

    fn pruefen(
        &mut self,
        _erlaubnis: depot_journal::AufrufErlaubnis,
        _lage: &depot_sim::Lage<'_>,
        _vorschlag: &Vorschlag,
    ) -> Urteil {
        Urteil {
            verwertbar: true,
            zustimmung: false,
            begruendung: "nicht gefragt".into(),
            abgelehnt: None,
        }
    }
}

/// Nachrichten des Sammlers stehen als eigene Belege im Journal und beginnen keinen Tag. Die
/// Berater sehen die vom Handelstag und vom Tag davor (UTC), hoechstens
/// `MAX_NACHRICHTEN_LAGE`, die neueste zuerst.
#[test]
fn berater_sehen_die_nachrichten_der_letzten_tage() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    // Wie `run.cmd kurse`: erst die Kurse, dann die Nachrichten.
    belege_kurse(&mut j)?;
    let notiz = format!(
        "Tiingo-Normalisierung: isin=US0378331005; abruf=2026-11-05T17:00:00Z; roh={}; zeile=2; feld=close; original=224.47999999999998; nach-millionstel-usd=224480000; rundung=halb-gerade; abweichung-hoechstens=0.000000001-USD",
        "a".repeat(64)
    );
    vorbedingung(j.beobachte(tag(5)?, &notiz), "Tiingo-Rundungsbeleg")?;
    assert_eq!(j.stand().seit_abschluss(), 0);
    let abruf = some(Zeitpunkt::neu(tag(5)?, 17, 0, 0), "Abruf")?;
    let mut belege = |zeit: Zeitpunkt, text: &str| -> Result<(), String> {
        let b = vorbedingung(
            NachrichtBeleg::neu("alphavantage-news", abruf, b"roh", zeit, text),
            "Nachricht",
        )?;
        vorbedingung(j.belege_nachricht(&b), "Beleg").map(|_| ())
    };
    belege(some(Zeitpunkt::neu(tag(3)?, 23, 59, 0), "Zeit")?, "zu alt")?;
    for i in 0..40u8 {
        belege(
            some(Zeitpunkt::neu(tag(4)?, i / 2, (i % 2) * 30, 0), "Zeit")?,
            &format!("gestern {i:02}"),
        )?;
    }
    let publiziert = some(Zeitpunkt::neu(tag(5)?, 15, 14, 0), "Zeit")?;
    belege(publiziert, "heute")?;
    assert!(depot_sim::papiertag_wiederabspielen(j.stand(), &universum()?, tag(5)?).is_err());
    let mut k = konto(&ort, &j)?;
    let mut dachs = Leser::default();
    let aus = papiertag(
        &mut j,
        tag(5)?,
        &universum()?,
        &start()?,
        &mut dachs,
        &mut Stumm,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let n: Vec<&String> = dachs
        .gesehen
        .iter()
        .filter(|t| t.starts_with("Nachricht "))
        .collect();
    assert_eq!(n.len(), depot_sim::MAX_NACHRICHTEN_LAGE);
    assert_eq!(
        n.first().map(|t| t.as_str()),
        Some("Nachricht 05.11.2026 15:14 UTC (alphavantage-news): heute")
    );
    // Von 40 Nachrichten des Vortags fallen die 11 aeltesten weg (00:00 bis 05:00).
    assert_eq!(
        n.last().map(|t| t.as_str()),
        Some("Nachricht 04.11.2026 05:30 UTC (alphavantage-news): gestern 11")
    );
    // Gegenprobe P40/#325: Die Frage nummeriert die Ereignisse in derselben Reihenfolge, in
    // der das Journal sie vermerkt. Beleg- und Ereignisnummern zeigen also auf denselben Text.
    assert_eq!(
        depot_sim::belegrang::kandidaten_am(j.stand(), tag(5)?),
        dachs.gesehen
    );
    assert!(!dachs.gesehen.iter().any(|t| t.contains("zu alt")));
    assert!(!dachs.gesehen.iter().any(|t| t.contains("Nachtrag")));
    assert!(
        j.stand().begruendungen().iter().any(|(_, wer, text)| {
            wer == "Papiertag" && text.contains("Weltmodell: Wissensstand")
        })
    );
    let spaeter = some(Zeitpunkt::frankfurt(tag(5)?, 23, 0, 0), "Spaeterer Abruf")?;
    let nachgereicht = vorbedingung(
        NachrichtBeleg::neu(
            "alphavantage-news",
            abruf,
            b"nachtrag",
            publiziert,
            "Nachtrag",
        ),
        "Nachgereichte Nachricht",
    )?;
    vorbedingung(j.belege_nachricht(&nachgereicht), "Nachtrag belegen")?;
    let wissensstand = depot_sim::weltlage_am(j.stand(), tag(5)?, abruf);
    assert!(!wissensstand.iter().any(|t| t.contains("Nachtrag")));
    let spaeterer_stand = depot_sim::weltlage_am(j.stand(), tag(5)?, spaeter);
    assert!(spaeterer_stand.iter().any(|t| t.contains("Nachtrag")));
    drop(k);
    drop(j);
    let j = ort.oeffnen()?;
    assert_eq!(j.stand().wissensstichtag(tag(5)?), Some(abruf));
    let wiederholung = vorbedingung(
        depot_sim::papiertag_wiederabspielen(j.stand(), &universum()?, tag(5)?),
        "Wiederabspielen",
    )?;
    assert_eq!(wiederholung.ereignisse, dachs.gesehen);
    Ok(())
}

fn belege_kurse(j: &mut Journal) -> Result<(), String> {
    belege(
        j,
        5,
        &[(&sap()?, "230.10", "231.00"), (&allianz()?, "350", "351.5")],
    )
}

#[test]
fn verkaufserloes_deckt_kauf_vor_der_abrechnung() -> Result<(), String> {
    use depot_journal::Konto;
    use depot_kern::{Grenzen, Kurse};
    use depot_regelwerk::{Eingabe, Kennungsvergabe, entscheide, notbremse_auftraege};
    use depot_sim::{Broker, Sendeantwort};

    let ort = Ort::neu()?;
    let isin = sap()?;
    let freitag = tag(6)?;
    let schluss = some(Zeitpunkt::frankfurt(freitag, 17, 35, 0), "Schluss")?;
    let kurs = vorbedingung(
        Kurs::neu(Cent(25_000), "EUR", freitag, schluss, Herkunft::Quelle),
        "Kurs",
    )?;
    let kurse = vorbedingung(Kurse::neu(schluss, vec![(isin.clone(), kurs)]), "Kurse")?;
    let mut start = vorbedingung(Topf::neu(TopfId::A, Cent::NULL), "Topf")?;
    start.setze_bestand(isin.clone(), 20);
    let grenzen = Grenzen::standard();
    let mut vergabe = Kennungsvergabe::nach(0);
    let verkauf = some(
        notbremse_auftraege(&grenzen, &start, &kurse, &mut vergabe),
        "Verkauf",
    )?;
    let verkauf = some(verkauf.first(), "Verkaufsauftrag")?;

    let liquid = vorbedingung(Topf::neu(TopfId::A, Cent(499_465)), "Liquid")?;
    let vorschlag = Vorschlag {
        erwartung_bp: std::collections::BTreeMap::new(),
        limit_bp: std::collections::BTreeMap::new(),
        stopp_bp: std::collections::BTreeMap::new(),
        berater: BeraterId::Dachs,
        zielgewichte_bp: [(isin.clone(), 2_000)].into_iter().collect(),
        begruendung: [(isin, "beobachtet".into())].into_iter().collect(),
        belege: std::collections::BTreeMap::new(),
        park: None,
    };
    let universum = universum()?;
    let eingabe = Eingabe {
        grenzen: &grenzen,
        universum: &universum,
        topf: &liquid,
        kurse: &kurse,
        vorschlag: Some(&vorschlag),
        halt: false,
        vor_valuta: &[],
    };
    let kauf = entscheide(&eingabe, &mut vergabe);
    let kauf = some(kauf.kaeufe.first(), "Kaufauftrag")?;

    let start = [start];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &start)?;
    assert_eq!(k.sende(verkauf), Sendeantwort::Angenommen);
    k.markt(&kurse);
    assert_eq!(k.auszug().bargeld, Cent(499_465));
    drop(k);

    // Vor der Valuta (Dienstag, 10.11.) deckt der gefüllte Erlös den Kauf schon (#311 H1a).
    let mut k = Papierdatei::oeffnen(&ort.konto, true, &start)?;
    k.rechne_ab(tag(9)?);
    assert_eq!(k.sende(kauf), Sendeantwort::Angenommen);
    assert_eq!(k.stoerung(), None);
    Ok(())
}

#[test]
fn papiertag_gleicht_abrechnung_ab_und_tauscht_am_selben_schluss() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut a = vorbedingung(Topf::neu(TopfId::A, Cent::NULL), "Topf A")?;
    a.setze_bestand(sap.clone(), 20);
    let b = vorbedingung(Topf::neu(TopfId::B, Cent(500_000)), "Topf B")?;
    let start = [a, b];
    let universum = universum()?;
    let preise = [(&sap, "250", "250"), (&allianz, "200", "200")];
    for t in [5, 6, 9, 10, 11] {
        let datum = tag(t)?;
        let mut j = ort.oeffnen()?;
        belege(&mut j, t, &preise)?;
        let (mut dachs, mut maus) = kaeufer(datum, &allianz);
        if let Some(v) = dachs
            .antworten
            .get_mut(&datum)
            .and_then(|a| a.vorschlag.as_mut())
        {
            v.zielgewichte_bp.insert(sap.clone(), 3_500);
            v.begruendung.insert(sap.clone(), "Bestand halten".into());
        }
        if t == 9 {
            let text = vorbedingung(fs::read_to_string(&ort.konto), "Kontodatei")?;
            let ohne: String = text
                .split_inclusive('\n')
                .filter(|z| !z.starts_with("abrechnung;"))
                .collect();
            assert_ne!(text, ohne, "Verkauf und Abrechnung muessen belegt sein");
            vorbedingung(fs::write(&ort.konto, ohne), "Abrechnung entfernen")?;
            let mut k = Papierdatei::oeffnen(&ort.konto, true, &start)?;
            let aus = papiertag(
                &mut j, datum, &universum, &start, &mut dachs, &mut maus, &mut k,
            );
            assert!(
                matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Abrechnung")),
                "{aus:?}"
            );
            assert_eq!(j.stand().seit_abschluss(), 0, "Halt vor Beginn des Tages");
            assert_eq!(dachs.aufrufe, 0);
            vorbedingung(fs::write(&ort.konto, text), "Kontodatei wiederherstellen")?;
        }
        let mut k = Papierdatei::oeffnen(&ort.konto, t != 5, &start)?;
        let aus = papiertag(
            &mut j, datum, &universum, &start, &mut dachs, &mut maus, &mut k,
        );
        assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
        let a = some(j.stand().toepfe().get(&TopfId::A), "Topf A nach dem Lauf")?;
        assert_eq!(
            a.bargeld() > Cent::NULL,
            t != 5,
            "Verkaufserloes am Tag {t}"
        );
        // Tausch am selben Schluss (#311 H1b): Der Kauf hängt am SAP-Verkauf und füllt mit ihm
        // am Freitag. Vor #311 H1a kam der Kauf erst am Mittwoch, mit H1a am Montag.
        assert_eq!(a.stueck(&allianz) > 0, t >= 6, "Kauf am Tag {t}");
        if t == 6 {
            let kauf = j
                .stand()
                .auftraege()
                .iter()
                .find(|l| l.beleg.topf == TopfId::A && l.beleg.isin == allianz)
                .ok_or("Tauschkauf fehlt")?;
            assert!(!kauf.beleg.nach.is_empty(), "{kauf:?}");
            // Mit Erlös vor Valuta gekauft: bis Dienstag kein freiwilliger Verkauf.
            assert_eq!(
                j.stand().vor_valuta(TopfId::A, datum),
                vec![(allianz.clone(), tag(10)?)]
            );
            assert!(j.stand().vor_valuta(TopfId::A, tag(10)?).is_empty());
        }
        assert!(
            !j.stand().begruendungen().iter().any(|(d, wer, text)| {
                *d == datum && wer == "Kontowaechter" && text.contains("keine Deckung")
            }),
            "Das Regelwerk darf keinen ungedeckten Kauf planen (Tag {t})"
        );
        assert!(
            vorbedingung(j.gleiche_ab(&k), "Abgleich")?.is_empty(),
            "Abgleich am Tag {t}"
        );
    }
    Ok(())
}

#[test]
fn papiertag_kauft_mit_gefuelltem_erloes_vor_valuta() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut topf_a = vorbedingung(Topf::neu(TopfId::A, Cent(45_000)), "Topf A")?;
    topf_a.setze_bestand(sap.clone(), 20);
    let topf_b = vorbedingung(Topf::neu(TopfId::B, Cent(500_000)), "Topf B")?;
    let start = [topf_a, topf_b];
    let universum = universum()?;
    let preise = [(&sap, "250", "250"), (&allianz, "200", "200")];
    for tagnummer in [5, 6] {
        let datum = tag(tagnummer)?;
        let mut journal = ort.oeffnen()?;
        belege(&mut journal, tagnummer, &preise)?;
        let (mut dachs, mut maus) = kaeufer(datum, &allianz);
        let vorschlag = dachs
            .antworten
            .get_mut(&datum)
            .and_then(|antwort| antwort.vorschlag.as_mut())
            .ok_or("Vorschlag fehlt")?;
        vorschlag.zielgewichte_bp.insert(sap.clone(), 3_500);
        if tagnummer == 5 {
            vorschlag.zielgewichte_bp.remove(&allianz);
        }
        let mut konto = Papierdatei::oeffnen(&ort.konto, tagnummer != 5, &start)?;
        let aus = papiertag(
            &mut journal,
            datum,
            &universum,
            &start,
            &mut dachs,
            &mut maus,
            &mut konto,
        );
        assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
        let kauf = journal
            .stand()
            .offene_auftraege()
            .find(|l| l.beleg.topf == TopfId::A && l.beleg.isin == allianz);
        assert_eq!(
            kauf.map(|l| (l.beleg.stueck, l.versand.is_some())),
            // 450 € Bargeld plus der gefüllte SAP-Erlös: ungekürzt 5 Stück (vor #311 H1a: 2).
            (tagnummer == 6).then_some((5, true)),
            "{:?}",
            journal.stand().begruendungen()
        );
        assert!(vorbedingung(journal.gleiche_ab(&konto), "Abgleich")?.is_empty());
    }
    Ok(())
}

#[test]
fn notbremse_arbeitet_verkaeufe_nach_neustart_ab_und_bleibt_aktiv() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut topf = vorbedingung(Topf::neu(TopfId::A, Cent(100_000)), "Topf A")?;
    topf.setze_bestand(sap.clone(), 10);
    let start = [
        topf,
        vorbedingung(Topf::neu(TopfId::B, Cent::NULL), "Topf B")?,
    ];
    let universum = universum()?;
    {
        Papierdatei::oeffnen(&ort.konto, false, &start)?;
        let mut j = ort.oeffnen()?;
        for topf in &start {
            vorbedingung(j.setze_topf(topf), "Topf belegen")?;
        }
        vorbedingung(
            j.schliesse_ab(tag(4)?, Cent(500_000), &"a".repeat(64)),
            "Vorheriger Hoechststand",
        )?;
    }
    for (t, vorher, kurs, sendungen, bestand) in [
        (5, "250", "250", 1, 10),
        (6, "250", "240", 2, 10),
        (9, "240", "230", 3, 10),
        (10, "230", "230", 3, 0),
    ] {
        let mut j = ort.oeffnen()?;
        belege(&mut j, t, &[(&sap, vorher, kurs), (&allianz, "200", "200")])?;
        let mut k = Papierdatei::oeffnen(&ort.konto, true, &start)?;
        let (mut dachs, mut maus) = kaeufer(tag(t)?, &allianz);
        let aus = papiertag(
            &mut j,
            tag(t)?,
            &universum,
            &start,
            &mut dachs,
            &mut maus,
            &mut k,
        );
        assert!(matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Notbremse")));
        assert_eq!(dachs.aufrufe, 0);
        assert_eq!(k.konto().sendungen(), sendungen);
        let a = some(j.stand().toepfe().get(&TopfId::A), "Topf A")?;
        assert_eq!(a.stueck(&sap), bestand);
        assert_eq!(
            j.stand().offene_auftraege().count(),
            usize::from(bestand > 0)
        );
    }
    Ok(())
}

#[test]
fn notbremse_oeffnet_erst_nach_einem_vollstaendig_geprueften_tag_wieder() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let start = start()?;
    let universum = universum()?;
    {
        Papierdatei::oeffnen(&ort.konto, false, &start)?;
        let mut j = ort.oeffnen()?;
        for topf in &start {
            vorbedingung(j.setze_topf(topf), "Topf belegen")?;
        }
        let vorher = tag(4)?;
        vorbedingung(
            j.begruende(
                vorher,
                "Waechter",
                "Notbremse aktiv: nur offene Verkaeufe weiter abgleichen",
            ),
            "Aktive Notbremse nach Schutzverkauf",
        )?;
        vorbedingung(
            j.schliesse_ab(vorher, Cent(1_250_000), &"a".repeat(64)),
            "Historischer Hoechststand",
        )?;
    }
    for (t, vollstaendig, bleibt_halt, aufrufe) in [
        (5, false, true, 0),
        (6, true, false, 0),
        (9, true, false, 1),
    ] {
        let mut j = ort.oeffnen()?;
        let preise = [(&sap, "250", "250"), (&allianz, "200", "200")];
        let preise = if vollstaendig {
            preise.as_slice()
        } else {
            preise.get(..1).ok_or("Vorbedingung: SAP-Kurs")?
        };
        belege(&mut j, t, preise)?;
        let mut papierkonto = Papierdatei::oeffnen(&ort.konto, true, &start)?;
        let datum = tag(t)?;
        let (mut dachs, mut maus) = kaeufer(datum, &allianz);
        let aus = papiertag(
            &mut j,
            datum,
            &universum,
            &start,
            &mut dachs,
            &mut maus,
            &mut papierkonto,
        );
        assert_eq!(aus.is_err(), bleibt_halt, "{aus:?}");
        assert_eq!(j.stand().notbremse_aktiv(), bleibt_halt);
        assert_eq!(dachs.aufrufe, aufrufe);
        assert_eq!(j.stand().historischer_hoechststand(), Some(Cent(1_250_000)));
        assert_eq!(papierkonto.konto().sendungen(), usize::from(t == 9));
    }
    let j = ort.oeffnen()?;
    assert_eq!(
        j.eintraege()
            .iter()
            .filter(|(art, _)| *art == Art::NotbremseFreigabe)
            .count(),
        1
    );
    Ok(())
}

#[test]
fn gesamtverlust_sperrt_vor_beratung_und_bleibt_nach_neustart() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut topf = vorbedingung(Topf::neu(TopfId::A, Cent(450_000)), "Topf A")?;
    topf.setze_bestand(sap.clone(), 10);
    let start = [
        topf,
        vorbedingung(Topf::neu(TopfId::B, Cent::NULL), "Topf B")?,
    ];
    let universum = universum()?;
    Papierdatei::oeffnen(&ort.konto, false, &start)?;
    {
        let mut j = ort.oeffnen()?;
        for topf in &start {
            vorbedingung(j.setze_topf(topf), "Topf belegen")?;
        }
        for (tag_nr, hoch) in [(3, 1_000_000), (4, 800_000)] {
            vorbedingung(
                j.schliesse_ab(tag(tag_nr)?, Cent(hoch), &"a".repeat(64)),
                "Hoechststand belegen",
            )?;
        }
    }
    for (t, sendungen) in [(5, 1), (6, 1), (9, 1)] {
        let mut j = ort.oeffnen()?;
        belege(&mut j, t, &[(&sap, "250", "250"), (&allianz, "200", "200")])?;
        let mut konto = Papierdatei::oeffnen(&ort.konto, true, &start)?;
        let (mut dachs, mut maus) = kaeufer(tag(t)?, &allianz);
        let aus = papiertag(
            &mut j,
            tag(t)?,
            &universum,
            &start,
            &mut dachs,
            &mut maus,
            &mut konto,
        );
        assert!(matches!(aus, Err(LaufFehler::Halt(grund)) if grund.contains("30 %")));
        assert!(j.stand().papier_verlustsperre_aktiv());
        assert_eq!(j.stand().historischer_hoechststand(), Some(Cent(1_000_000)));
        assert_eq!(dachs.aufrufe, 0);
        assert_eq!(konto.konto().sendungen(), sendungen);
    }
    let j = ort.oeffnen()?;
    assert!(
        j.eintraege()
            .iter()
            .any(|(art, inhalt)| { *art == Art::PapierHalt && inhalt.ends_with(";gesamtverlust") })
    );
    Ok(())
}

#[test]
fn alte_verlustsperre_bleibt_beim_oeffnen_erhalten() -> Result<(), String> {
    let ort = Ort::neu()?;
    {
        let mut j = ort.oeffnen()?;
        vorbedingung(
            j.begruende(
                tag(4)?,
                "Waechter",
                "Notbremse: 30 % Gesamtverlust erreicht. Neue Kaeufe gesperrt; Freigabe des Eigentuemers noetig",
            ),
            "Alte Verlustsperre belegen",
        )?;
        vorbedingung(
            j.schliesse_ab(tag(4)?, Cent(1_000_000), &"a".repeat(64)),
            "Abschluss",
        )?;
    }
    assert!(ort.oeffnen()?.stand().papier_verlustsperre_aktiv());
    Ok(())
}

#[test]
fn ausdrueckliche_papierfreigabe_bindet_konto_und_startet_neue_verlustmessung() -> Result<(), String>
{
    let ort = Ort::neu()?;
    let start = start()?;
    let bargeld = Cent(1_000_000);
    let historisch = Cent(1_500_000);
    let mut konto = Papierdatei::oeffnen(&ort.konto, false, &start)?;
    let ab = "a".repeat(64);
    let tag_vorher = tag(4)?;
    let bestaetigt_am = some(Zeitpunkt::neu(tag(5)?, 11, 1, 23), "Freigabezeit")?;
    let freigeben = |j: &mut Journal, abdruck: &str, konto: &Papierdatei| {
        j.gebe_papier_frei(abdruck, konto, bestaetigt_am)
    };
    let mut j = ort.oeffnen()?;
    for topf in &start {
        vorbedingung(j.setze_topf(topf), "Topf belegen")?;
    }
    vorbedingung(j.beginne_abrechnung(tag_vorher), "Tag starten")?;
    vorbedingung(
        j.belege_papier_halt(tag_vorher, depot_journal::PapierHalt::Gesamtverlust),
        "Sperre",
    )?;
    let abdruck = j.bestaetigt().1;
    assert!(
        freigeben(&mut j, &abdruck, &konto).is_err(),
        "Tag noch offen"
    );
    vorbedingung(j.schliesse_ab(tag_vorher, historisch, &ab), "Abschluss")?;
    let anker = j.bestaetigt();
    let falsches_konto = Papierdatei::oeffnen(
        &ort.dir.join("falsch.txt"),
        false,
        &[vorbedingung(
            Topf::neu(TopfId::A, Cent(900_000)),
            "Abweichendes Bargeld",
        )?],
    )?;
    assert!(
        freigeben(&mut j, &ab, &konto).is_err(),
        "Fremder Journalstand"
    );
    assert!(
        freigeben(&mut j, &anker.1, &falsches_konto).is_err(),
        "Konto weicht ab"
    );
    assert_eq!(j.bestaetigt(), anker);
    vorbedingung(freigeben(&mut j, &anker.1, &konto), "Papierfreigabe")?;
    assert!(
        freigeben(&mut j, &anker.1, &konto).is_err(),
        "Doppelte Freigabe"
    );
    drop(j);

    let mut j = ort.oeffnen()?;
    assert!(!j.stand().notbremse_aktiv());
    assert_eq!(j.stand().historischer_hoechststand(), Some(historisch));
    assert_eq!(j.stand().papier_waechterreferenz(), Some(bargeld));
    assert_eq!(
        j.stand().papier_gesamtverlust_erreicht(Cent(700_001), None),
        Some(false)
    );
    assert_eq!(
        j.stand().papier_gesamtverlust_erreicht(Cent(700_000), None),
        Some(true)
    );

    let (sap, allianz) = (sap()?, allianz()?);
    belege(&mut j, 5, &[(&sap, "250", "250"), (&allianz, "200", "200")])?;
    vorbedingung(
        papiertag(
            &mut j,
            tag(5)?,
            &universum()?,
            &start,
            &mut Stumm,
            &mut Stumm,
            &mut konto,
        ),
        "Erster regulaerer Papiertag nach Freigabe",
    )?;
    assert_eq!(j.stand().historischer_hoechststand(), Some(historisch));

    // Ein belegter Hoechststand der neuen Phase liegt unter dem historischen Hoechststand.
    // Der anschliessende echte Papiertag bewertet das reale Testkonto bei 1.000.000 Cent.
    vorbedingung(j.beginne_abrechnung(tag(6)?), "Tag mit neuem Hoechststand")?;
    vorbedingung(
        j.schliesse_ab(tag(6)?, Cent(1_428_572), &ab),
        "Hoechststand der neuen Phase",
    )?;
    drop(j);
    let mut j = ort.oeffnen()?;
    belege(&mut j, 9, &[(&sap, "250", "250"), (&allianz, "200", "200")])?;
    let (mut dachs, mut maus) = kaeufer(tag(9)?, &allianz);
    let aus = papiertag(
        &mut j,
        tag(9)?,
        &universum()?,
        &start,
        &mut dachs,
        &mut maus,
        &mut konto,
    );
    assert!(matches!(aus, Err(LaufFehler::Halt(grund)) if grund.contains("30 %")));
    assert_eq!(dachs.aufrufe, 0);
    assert!(j.stand().papier_verlustsperre_aktiv());
    assert_eq!(j.stand().historischer_hoechststand(), Some(historisch));
    Ok(())
}

#[test]
fn ohne_eintrag_bleibt_offen() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut journal = ort.oeffnen()?;
    belege(
        &mut journal,
        5,
        &[(&sap, "250", "250"), (&allianz, "200", "200")],
    )?;
    let mut papierkonto = konto(&ort, &journal)?;
    let (mut dachs, mut maus) = kaeufer(tag(5)?, &allianz);
    vorbedingung(
        papiertag(
            &mut journal,
            tag(5)?,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut papierkonto,
        ),
        "Kaufauftrag",
    )?;
    let order = some(journal.stand().offene_auftraege().next(), "Offene Order")?;
    let nr = order.beleg.nr;
    assert_eq!(order.beleg.isin, allianz);
    drop(papierkonto);
    drop(journal);

    let mut journal = ort.oeffnen()?;
    belege(&mut journal, 6, &[(&sap, "250", "250")])?;
    let mut papierkonto = konto(&ort, &journal)?;
    let (mut dachs, mut maus) = kaeufer(tag(6)?, &sap);
    vorbedingung(
        papiertag(
            &mut journal,
            tag(6)?,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut papierkonto,
        ),
        "Papiertag ohne Kurs der offenen Order",
    )?;
    let order = some(journal.stand().auftrag(nr), "Offene Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Angenommen);
    assert!(order.ausfuehrungen.is_empty());
    Ok(())
}

fn reduktionsbestand(stueck: u64) -> Result<Vec<Topf>, String> {
    let mut toepfe = start()?;
    // 5000 EUR Gesamtwert bei 100 EUR je Stück.
    let bargeld = some(Cent(10_000).mal_stueck(stueck), "Bestandswert")?;
    let mut topf = vorbedingung(
        Topf::neu(
            TopfId::A,
            some(Cent(500_000).checked_sub(bargeld), "Bargeld")?,
        ),
        "Topf A",
    )?;
    topf.setze_bestand(sap()?, stueck);
    *some(toepfe.first_mut(), "Topf A")? = topf;
    Ok(toepfe)
}

fn reduktionslauf(
    toepfe: &[Topf],
    dachs: &mut dyn depot_sim::Berater,
    maus: &mut dyn depot_sim::Berater,
) -> Result<(Ort, Journal), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "100", "100"), (&allianz()?, "100", "100")],
    )?;
    let mut konto = Papierdatei::oeffnen(&ort.konto, false, toepfe)?;
    vorbedingung(
        papiertag(
            &mut j,
            tag(5)?,
            &universum()?,
            toepfe,
            dachs,
            maus,
            &mut konto,
        ),
        "Papiertag",
    )?;
    Ok((ort, j))
}

fn reduktion_pruefen(
    bestand: u64,
    ziel: i64,
    tausch: bool,
    verkauf: Option<u64>,
) -> Result<(), String> {
    let heute = tag(5)?;
    let sap = sap()?;
    let mut zielgewichte_bp = std::collections::BTreeMap::from([(sap.clone(), ziel)]);
    if tausch {
        zielgewichte_bp.insert(allianz()?, 2000);
    }
    let mut dachs = Drehbuch::default();
    dachs.antworten.insert(
        heute,
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "Eigene Handelsidee".into(),
            vorschlag: Some(Vorschlag {
                erwartung_bp: std::collections::BTreeMap::new(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                berater: BeraterId::Dachs,
                zielgewichte_bp,
                begruendung: std::collections::BTreeMap::new(),
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        },
    );
    let mut maus = Drehbuch::default();
    maus.urteile.insert(
        heute,
        Urteil {
            verwertbar: true,
            zustimmung: false,
            begruendung: "Veto zum Vorschlag".into(),
            abgelehnt: None,
        },
    );
    let (_ort, j) = reduktionslauf(&reduktionsbestand(bestand)?, &mut dachs, &mut maus)?;
    let auftraege = j.stand().auftraege();
    if let Some(stueck) = verkauf {
        let [order] = auftraege else {
            return Err(format!("Genau ein Verkauf erwartet: {auftraege:?}"));
        };
        assert_eq!(order.beleg.richtung, depot_regelwerk::Richtung::Verkauf);
        assert_eq!(order.beleg.isin, sap);
        assert_eq!(order.beleg.stueck, stueck);
        assert_eq!(maus.aufrufe, 1, "nur ihre eigene Erstmeinung");
    } else {
        assert!(auftraege.is_empty(), "{auftraege:?}");
        assert_eq!(maus.aufrufe, 2, "eigene Erstmeinung und Veto");
    }
    assert_eq!(
        j.stand()
            .begruendungen()
            .iter()
            .any(|(_, _, text)| { text == "Topf A: Verkleinerung ohne Zweitmeinung" }),
        verkauf.is_some()
    );
    Ok(())
}

#[test]
fn verkauf_ohne_zweitmeinung() -> Result<(), String> {
    reduktion_pruefen(10, 0, false, Some(10))
}

#[test]
fn verkleinern_ohne_zweitmeinung() -> Result<(), String> {
    reduktion_pruefen(15, 1500, false, Some(7))
}

#[test]
fn tausch_braucht_zustimmung() -> Result<(), String> {
    reduktion_pruefen(10, 0, true, None)
}

#[test]
fn aufstocken_braucht_zustimmung() -> Result<(), String> {
    reduktion_pruefen(10, 3000, false, None)
}

// Reale Aufrufreihenfolge mit erfundenen Beratern und bestätigter Tokenabrechnung.
struct Diskutant {
    wer: BeraterId,
    plan: Drehbuch,
    runden: std::collections::VecDeque<Option<i64>>,
    gesehen: Vec<depot_sim::abstimmung::AbstimmungsStand>,
    kosten: Option<depot_journal::KiAbrechnung>,
    veto: bool,
    zieht_zurueck: bool,
}
impl depot_sim::Berater for Diskutant {
    fn vorschlagen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        lage: &depot_sim::Lage<'_>,
    ) -> Antwort {
        assert!(self.gesehen.is_empty(), "Erstmeinung vor jeder Abstimmung");
        self.kosten = e.abrechnung(100, 100);
        depot_sim::Berater::vorschlagen(&mut self.plan, e, lage)
    }
    fn pruefen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        lage: &depot_sim::Lage<'_>,
        v: &Vorschlag,
    ) -> Urteil {
        self.kosten = e.abrechnung(100, 100);
        depot_sim::Berater::pruefen(&mut self.plan, e, lage, v)
    }
    fn kann_abstimmen(&self) -> bool {
        true
    }
    fn abrechnung(&mut self) -> Option<depot_journal::KiAbrechnung> {
        self.kosten.take()
    }
    fn abstimmen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        _: &depot_sim::Lage<'_>,
        stand: &depot_sim::abstimmung::AbstimmungsStand,
    ) -> depot_sim::abstimmung::AbstimmungsAntwort {
        self.gesehen.push(stand.clone());
        let Some(Some(bp)) = self.runden.pop_front() else {
            return depot_sim::abstimmung::AbstimmungsAntwort::unverwertbar();
        };
        self.kosten = e.abrechnung(100, 100);
        let Some(mut v) = stand.eigener_vorschlag.clone() else {
            return depot_sim::abstimmung::AbstimmungsAntwort::unverwertbar();
        };
        assert_eq!(v.berater, self.wer);
        for gewicht in v.zielgewichte_bp.values_mut() {
            *gewicht = bp;
        }
        depot_sim::abstimmung::AbstimmungsAntwort {
            eigene: Antwort {
                halten: std::collections::BTreeMap::new(),
                prognose: None,
                verwertbar: true,
                einschaetzung: format!(
                    "Runde {} begründet Änderung oder Beibehaltung",
                    stand.runde
                ),
                vorschlag: (!self.zieht_zurueck).then_some(v),
            },
            zustimmung_fremd: !self.veto,
        }
    }
}
fn diskutant(wer: BeraterId, runden: Vec<Option<i64>>, veto: bool) -> Result<Diskutant, String> {
    let mut plan = Drehbuch::default();
    let sap = sap()?;
    plan.antworten.insert(
        tag(5)?,
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: format!("Unabhängige Erstmeinung {wer:?}"),
            vorschlag: Some(Vorschlag {
                erwartung_bp: std::collections::BTreeMap::new(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                berater: wer,
                zielgewichte_bp: [(sap.clone(), 2000)].into_iter().collect(),
                begruendung: [(sap, "Belegte Lage".into())].into_iter().collect(),
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        },
    );
    plan.urteile.insert(
        tag(5)?,
        Urteil {
            verwertbar: true,
            // Maus legt in der Zweitmeinung ein Veto gegen Topf A ein; nur dann ist ein Punkt
            // offen und die Abstimmung läuft (#312-1, P35).
            zustimmung: wer != BeraterId::Maus,
            begruendung: format!("Unabhängige Zweitmeinung {wer:?}"),
            abgelehnt: None,
        },
    );
    Ok(Diskutant {
        wer,
        plan,
        runden: runden.into(),
        gesehen: Vec::new(),
        kosten: None,
        veto,
        zieht_zurueck: false,
    })
}
fn dialoglauf(a: &mut Diskutant, b: &mut Diskutant) -> Result<(Ort, Journal), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(
        &mut j,
        5,
        &[(&sap()?, "229", "230"), (&allianz()?, "350", "351")],
    )?;
    let mut k = konto(&ort, &j)?;
    papiertag(&mut j, tag(5)?, &universum()?, &start()?, a, b, &mut k)
        .map_err(|e| format!("{e:?}"))?;
    Ok((ort, j))
}
#[test]
fn reihenfolge_zweitmeinung() -> Result<(), String> {
    use BeraterId::{Dachs, Maus};
    let mut a = diskutant(Dachs, vec![Some(1_000)], false)?;
    let mut b = diskutant(Maus, vec![Some(1_000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    let reihenfolge: Vec<_> = j
        .stand()
        .ki()
        .buchungen()
        .iter()
        .take(4)
        .map(|b| b.berater)
        .collect();
    assert_eq!(reihenfolge, [Maus, Dachs, Dachs, Maus]);
    Ok(())
}

#[test]
fn abstimmung_verkleinert_auch_bei_veto_oder_ausfall() -> Result<(), String> {
    for antwort in [Some(2000), None] {
        let mut a = diskutant(BeraterId::Dachs, vec![Some(0), Some(0)], true)?;
        let mut b = diskutant(BeraterId::Maus, vec![antwort, antwort], true)?;
        let (_ort, j) = reduktionslauf(&reduktionsbestand(10)?, &mut a, &mut b)?;
        let [order] = j.stand().auftraege() else {
            return Err("Genau ein Verkauf aus der Abstimmung erwartet".into());
        };
        assert_eq!(order.beleg.topf, TopfId::A);
        assert_eq!(order.beleg.richtung, depot_regelwerk::Richtung::Verkauf);
        assert_eq!(order.beleg.stueck, 10);
        assert!(
            j.stand()
                .begruendungen()
                .iter()
                .any(|(_, _, text)| { text == "Topf A: Verkleinerung ohne Zweitmeinung" })
        );
    }
    Ok(())
}

#[test]
fn aenderung_braucht_eine_weitere_gesehene_zustimmung() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(1000), Some(1000)], false)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(1000), Some(1000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 2);
    assert_eq!(b.gesehen.len(), 2);
    assert!(j.stand().auftraege().iter().all(|l| l.beleg.stueck == 2));
    assert_eq!(j.stand().auftraege().len(), 2);
    let erster = a.gesehen.first().ok_or("Erste Runde")?;
    assert!(
        erster
            .fremde_beitraege
            .contains("Unabhängige Erstmeinung Maus")
    );
    assert!(
        erster
            .fremde_beitraege
            .contains("Unabhängige Zweitmeinung Maus")
    );
    let zweiter = a.gesehen.get(1).ok_or("Zweite Runde")?;
    assert!(zweiter.fremde_beitraege.contains("Letzte Abstimmung"));
    assert_eq!(j.stand().ki().buchungen().len(), 8);
    Ok(())
}
#[test]
fn unklare_runde_stoppt_ohne_ungepruefte_aenderung() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(1000), None, Some(1000)], false)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(1000), Some(1000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 2);
    assert_eq!(b.gesehen.len(), 1);
    assert!(j.stand().auftraege().is_empty());
    Ok(())
}
#[test]
fn zustimmung_zum_alten_stand_bestaetigt_keine_aenderung() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(1000)], false)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(2000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    let [auftrag] = j.stand().auftraege() else {
        return Err("Nur der unveränderte Vorschlag darf zu einem Auftrag führen".into());
    };
    assert_eq!(auftrag.beleg.topf, TopfId::B);
    assert_eq!(auftrag.beleg.stueck, 4);
    Ok(())
}
#[test]
fn aenderung_oder_rueckzug_gilt_auch_ohne_zweite_antwort() -> Result<(), String> {
    for rueckzug in [false, true] {
        let mut a = diskutant(BeraterId::Dachs, vec![Some(1000)], false)?;
        a.zieht_zurueck = rueckzug;
        let mut b = diskutant(BeraterId::Maus, vec![None], false)?;
        let (_ort, j) = dialoglauf(&mut a, &mut b)?;
        let [auftrag] = j.stand().auftraege() else {
            return Err(
                "Nur der bisher gültige Vorschlag von Maus darf zu einem Auftrag führen".into(),
            );
        };
        assert_eq!(auftrag.beleg.topf, TopfId::B);
    }
    Ok(())
}
#[test]
fn widerruf_gilt_auch_ohne_verwertbare_zweite_antwort() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(2000)], true)?;
    let mut b = diskutant(BeraterId::Maus, vec![None], false)?;
    // Hier trägt Maus' Zweitmeinung Topf A; offen ist Topf B nach Dachs' Veto.
    for (urteile, zustimmung) in [(&mut a.plan.urteile, false), (&mut b.plan.urteile, true)] {
        for u in urteile.values_mut() {
            u.zustimmung = zustimmung;
        }
    }
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 1);
    assert_eq!(b.gesehen.len(), 1);
    let [auftrag] = j.stand().auftraege() else {
        return Err("Nur der nicht widerrufene Vorschlag darf zu einem Auftrag führen".into());
    };
    assert_eq!(auftrag.beleg.topf, TopfId::A);
    Ok(())
}
#[test]
fn abstimmung_kann_die_zweitmeinung_auch_widerrufen() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(2000)], true)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(2000)], true)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert!(j.stand().auftraege().is_empty());
    assert_eq!(a.gesehen.len(), 1);
    Ok(())
}
#[test]
fn hoechstens_zwei_runden() -> Result<(), String> {
    let folge: Vec<_> = (0..100).map(|n| Some(1000_i64.saturating_add(n))).collect();
    let mut a = diskutant(BeraterId::Dachs, folge.clone(), false)?;
    let mut b = diskutant(BeraterId::Maus, folge, false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 2);
    assert_eq!(b.gesehen.len(), 2);
    assert_eq!(j.stand().ki().buchungen().len(), 8);
    assert!(j.stand().auftraege().is_empty());
    Ok(())
}

#[test]
fn einig_nach_runde_1() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(2000), Some(1000)], false)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(2000), Some(1000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 1);
    assert_eq!(b.gesehen.len(), 1);
    assert_eq!(j.stand().auftraege().len(), 2);
    Ok(())
}

#[test]
fn uneinig_nach_runde_2_kein_auftrag() -> Result<(), String> {
    let mut a = diskutant(
        BeraterId::Dachs,
        vec![Some(1000), Some(1500), Some(1500)],
        false,
    )?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(2000), Some(2000)], false)?;
    let (_ort, j) = dialoglauf(&mut a, &mut b)?;
    assert_eq!(a.gesehen.len(), 2);
    assert_eq!(b.gesehen.len(), 2);
    assert!(
        j.stand()
            .auftraege()
            .iter()
            .all(|a| a.beleg.topf != TopfId::A)
    );
    Ok(())
}

#[test]
fn budget_grenze_unveraendert() {
    assert_eq!(depot_ki::KiGrenzen::standard().aufrufe_je_zyklus(), 30);
}

#[test]
fn unbrauchbare_erstmeinung_loest_keine_abstimmung_aus() -> Result<(), String> {
    let mut a = diskutant(BeraterId::Dachs, vec![Some(1000)], false)?;
    let mut b = diskutant(BeraterId::Maus, vec![Some(1000)], false)?;
    let erste = a.plan.antworten.get_mut(&tag(5)?).ok_or("Erstmeinung")?;
    erste.verwertbar = false;
    let (_ort, _j) = dialoglauf(&mut a, &mut b)?;
    assert!(a.gesehen.is_empty() && b.gesehen.is_empty());
    Ok(())
}

#[test]
fn direkter_papiertag_wartet_schreibfrei_auf_updatebestaetigung() -> Result<(), String> {
    let ort = Ort::neu()?;
    let daten = ort.dir.join("daten");
    fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
    let pfad = daten.join("journal.txt");
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
    let vermerk = fs::read(pfad.with_extension("vermerk")).map_err(|e| e.to_string())?;
    let markierung = daten.join("update_offen.txt");
    fs::write(&markierung, "Probe").map_err(|e| e.to_string())?;
    let aus =
        depot_sim::papierlauf::papier(&ort.dir, tag(5)?, &universum()?, &mut Stumm, &mut Stumm);
    assert!(aus.is_err_and(|e| e.contains("Update ist noch nicht bestätigt")));
    assert_eq!(fs::read(&pfad).map_err(|e| e.to_string())?, vorher);
    assert_eq!(
        fs::read(pfad.with_extension("vermerk")).map_err(|e| e.to_string())?,
        vermerk
    );
    assert!(!daten.join("papierkonto.txt").exists());
    fs::remove_file(markierung).map_err(|e| e.to_string())?;
    let aus =
        depot_sim::papierlauf::papier(&ort.dir, tag(5)?, &universum()?, &mut Stumm, &mut Stumm);
    assert!(!aus.is_err_and(|e| e.contains("Update ist noch nicht bestätigt")));
    Ok(())
}

fn belege_morgen(j: &mut Journal, schluss: u8, abruf: Zeitpunkt) -> Result<(), String> {
    use depot_kern::Boerse;
    let aktuell = tag(schluss)?;
    let vorher = some(Boerse::Xetra.bezugstag(aktuell), "Vergleichstag")?;
    for isin in [sap()?, allianz()?] {
        for (datum, preis) in [(vorher, Cent(23_000)), (aktuell, Cent(23_010))] {
            let kurs = vorbedingung(
                Kurs::neu(
                    preis,
                    "EUR",
                    datum,
                    some(Boerse::Xetra.schluss(datum), "Schluss")?,
                    Herkunft::Quelle,
                ),
                "Kurs",
            )?;
            let beleg = vorbedingung(
                KursBeleg::neu("alphavantage", abruf, b"Morgenprobe", isin.clone(), kurs),
                "Kursbeleg",
            )?;
            vorbedingung(j.belege_kurs(&beleg), "Kurs speichern")?;
        }
    }
    Ok(())
}

#[test]
fn montagmorgen_nutzt_freitagskurse_und_schliesst_am_montag_ab() -> Result<(), String> {
    let ort = Ort::neu()?;
    let starttag = tag(9)?;
    let mut j = ort.oeffnen()?;
    let abruf = some(Zeitpunkt::frankfurt(starttag, 7, 30, 0), "Morgen")?;
    belege_morgen(&mut j, 6, abruf)?;
    drop(j);
    let ausgang = vorbedingung(stumm_tag(&ort, 9)?, "Montagmorgenlauf")?;
    assert!(matches!(ausgang, Ausgang::Abgeschlossen { datum, .. } if datum == starttag));
    let j = ort.oeffnen()?;
    assert_eq!(j.stand().abschluss().map(|a| a.datum), Some(starttag));
    let wiederholung = vorbedingung(
        depot_sim::papiertag_wiederabspielen(j.stand(), &universum()?, starttag),
        "Wiederabspielen",
    )?;
    assert_eq!(
        wiederholung.kurse.eintrag(&sap()?).map(Kurs::handelstag),
        Some(tag(6)?)
    );
    Ok(())
}

#[test]
fn kursgrundlage_erhaelt_den_neuesten_beleg_vor_dem_journalstichtag() -> Result<(), String> {
    let ort = Ort::neu()?;
    let freitag = tag(6)?;
    let montag = tag(9)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    let isin = sap()?;
    let schluss = some(depot_kern::Boerse::Xetra.schluss(freitag), "Schluss")?;
    let korrektur = |cent, roh: &[u8]| -> Result<KursBeleg, String> {
        let kurs = vorbedingung(
            Kurs::neu(Cent(cent), "EUR", freitag, schluss, Herkunft::Quelle),
            "Kurs",
        )?;
        KursBeleg::neu("alphavantage", abruf, roh, isin.clone(), kurs)
    };
    let mut j = ort.oeffnen()?;
    belege_morgen(&mut j, 6, abruf)?;
    let bekannt = korrektur(23_012, b"Vor der Entscheidung")?;
    vorbedingung(j.belege_kurs(&bekannt), "Frühe Korrektur")?;
    drop(j);
    vorbedingung(stumm_tag(&ort, 9)?, "Papiertag")?;
    let mut j = ort.oeffnen()?;
    let spaeter = korrektur(23_014, b"Nach der Entscheidung")?;
    vorbedingung(
        j.belege_kurs(&spaeter),
        "Späte Korrektur mit gleicher Abrufzeit",
    )?;
    drop(j);
    let j = ort.oeffnen()?;
    let belege = some(j.stand().kursgrundlage(montag), "Kursgrundlage")?;
    assert_eq!(
        belege.into_iter().find(|b| b.isin() == &isin),
        Some(&bekannt)
    );
    let universum = universum()?;
    let wiederholung = vorbedingung(
        depot_sim::papiertag_wiederabspielen(j.stand(), &universum, montag),
        "Wiederholung",
    )?;
    assert_eq!(wiederholung.kurse.kurs_cent(&isin), Some(Cent(23_012)));
    let jetzt = some(
        Zeitpunkt::frankfurt(montag, 8, 0, 0),
        "Späterer Wissensstand",
    )?;
    let aktuell = vorbedingung(
        depot_sim::morgenkurse(j.stand(), &universum, jetzt),
        "Aktuelle Kurse",
    )?;
    assert_eq!(aktuell.heute.kurs_cent(&isin), Some(Cent(23_014)));
    Ok(())
}

#[test]
fn verspaeteter_papiertag_nutzt_um_mittag_bezugskurse() -> Result<(), String> {
    let ort = Ort::neu()?;
    let starttag = tag(9)?;
    let mut j = ort.oeffnen()?;
    let abruf = some(Zeitpunkt::frankfurt(starttag, 12, 0, 0), "Mittag")?;
    belege_morgen(&mut j, 6, abruf)?;
    drop(j);
    let ausgang = vorbedingung(stumm_tag(&ort, 9)?, "Montagmorgenlauf")?;
    assert!(matches!(ausgang, Ausgang::Abgeschlossen { datum, .. } if datum == starttag));
    let j = ort.oeffnen()?;
    assert_eq!(j.stand().abschluss().map(|a| a.datum), Some(starttag));
    let wiederholung = vorbedingung(
        depot_sim::papiertag_wiederabspielen(j.stand(), &universum()?, starttag),
        "Wiederabspielen",
    )?;
    assert_eq!(
        wiederholung.kurse.eintrag(&sap()?).map(Kurs::handelstag),
        Some(tag(6)?)
    );
    Ok(())
}

#[test]
fn montagmorgen_mit_donnerstagskurs_schliesst_nichts_ab() -> Result<(), String> {
    let ort = Ort::neu()?;
    let starttag = tag(9)?;
    let mut j = ort.oeffnen()?;
    belege_morgen(
        &mut j,
        5,
        some(Zeitpunkt::frankfurt(starttag, 7, 30, 0), "Morgen")?,
    )?;
    drop(j);
    let fehler = stumm_tag(&ort, 9)?
        .err()
        .ok_or("Kein Halt bei Donnerstagskurs")?;
    assert!(format!("{fehler:?}").contains("KursNichtVomBezugstag"));
    assert!(ort.oeffnen()?.stand().abschluss().is_none());
    Ok(())
}

#[test]
fn montagmorgen_versendet_order_fuer_montag_und_belegt_spaeter_dessen_schluss() -> Result<(), String>
{
    use depot_kern::Boerse;
    let ort = Ort::neu()?;
    let montag = tag(9)?;
    let dienstag = tag(10)?;
    let sap = sap()?;
    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Morgen")?;
    belege_morgen(&mut j, 6, abruf)?;
    let (mut dachs, mut maus) = kaeufer(montag, &sap);
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Montag",
    )?;
    let order = j
        .stand()
        .offene_auftraege()
        .next()
        .ok_or_else(|| format!("Offene Order fehlt: {:?}", j.stand().begruendungen()))?;
    let nr = order.beleg.nr;
    assert_eq!(order.versand, Some(abruf));
    assert_eq!(order.frist, Boerse::Xetra.schluss(montag));
    assert!(order.ausfuehrungen.is_empty());
    belege_morgen(
        &mut j,
        9,
        some(Zeitpunkt::frankfurt(dienstag, 7, 30, 0), "Morgen")?,
    )?;
    vorbedingung(
        papiertag(
            &mut j,
            dienstag,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Dienstag",
    )?;
    let order = some(j.stand().auftrag(nr), "Erledigte Order")?;
    assert_eq!(
        order.ausfuehrungen.first().and_then(|a| a.kurszeit),
        Boerse::Xetra.schluss(montag)
    );
    assert!(vorbedingung(j.gleiche_ab(&k), "Kontoabgleich")?.is_empty());
    Ok(())
}

fn belege_sperrprobe(
    j: &mut Journal,
    isin: &Isin,
    preise: &[(u8, i64)],
    abruf: Zeitpunkt,
) -> Result<(), String> {
    for (nr, cent) in preise {
        let datum = tag(*nr)?;
        let kurs = vorbedingung(
            Kurs::neu(
                Cent(*cent),
                "EUR",
                datum,
                some(depot_kern::Boerse::Xetra.schluss(datum), "Schluss")?,
                Herkunft::Quelle,
            ),
            "Kurs",
        )?;
        let beleg = vorbedingung(
            KursBeleg::neu("alphavantage", abruf, b"Sperrprobe", isin.clone(), kurs),
            "Beleg",
        )?;
        vorbedingung(j.belege_kurs(&beleg), "Kurs belegen")?;
    }
    Ok(())
}

fn xetra_splitprobe() -> Result<(Ort, Journal, Papierdatei, Vec<Topf>, String), String> {
    let ort = Ort::neu()?;
    let mut toepfe = start()?;
    let sap = sap()?;
    some(toepfe.first_mut(), "Topf A")?.setze_bestand(sap.clone(), 10);
    some(toepfe.get_mut(1), "Topf B")?.setze_bestand(sap.clone(), 5);
    let konto = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let mut j = ort.oeffnen()?;
    for topf in &toepfe {
        vorbedingung(j.setze_topf(topf), "Bestand")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(6)?, Cent(1_600_000), &"a".repeat(64)),
        "Abschluss",
    )?;
    let datum = tag(9)?;
    let schluss = some(depot_kern::Boerse::Xetra.schluss(datum), "Schluss")?;
    let abruf = some(Zeitpunkt::frankfurt(datum, 17, 39, 0), "Splitabruf")?;
    belege_sperrprobe(&mut j, &sap, &[(6, 40_000), (9, 10_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz()?, &[(6, 35_000), (9, 35_000)], abruf)?;
    let beleg = NachrichtBeleg::neu(
        depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT,
        abruf,
        b"Sperrprobe",
        schluss,
        &format!("Möglicher Split 4:1 bei SAP ({sap}) am {datum}. Schluss 100 EUR."),
    )?;
    vorbedingung(j.belege_nachricht(&beleg), "Splitverdacht")?;
    Ok((
        ort,
        j,
        konto,
        toepfe,
        depot_journal::splitverdacht::kennung(&beleg),
    ))
}

#[test]
fn xetra_umbuchung_aus_einrichtung_schliesst_erst_nach_kontoabgleich() -> Result<(), String> {
    let (ort, j, k, _, kennung) = xetra_splitprobe()?;
    drop(j);
    drop(k);
    let jetzt = some(Zeitpunkt::frankfurt(tag(9)?, 18, 0, 0), "Bestätigung")?;
    assert!(
        depot_sim::splitumbuchung::xetra_bestaetigen(&ort.dir, &"0".repeat(64), jetzt).is_err()
    );
    depot_sim::splitumbuchung::xetra_bestaetigen(&ort.dir, &kennung, jetzt)?;
    let mut j = ort.oeffnen()?;
    let k = konto(&ort, &j)?;
    assert_eq!(j.stand().kapitalmassnahmen().len(), 2);
    assert!(depot_journal::splitverdacht::aktiv(j.stand(), None).is_empty());
    assert!(vorbedingung(j.gleiche_ab(&k), "Abgleich")?.is_empty());
    assert_eq!(j.stand().historischer_hoechststand(), Some(Cent(1_600_000)));
    Ok(())
}

#[test]
fn xetra_umbuchung_holt_unterbrochene_buchung_nach_und_haelt_wert_gleich() -> Result<(), String> {
    let (ort, mut j, altes_konto, toepfe, kennung) = xetra_splitprobe()?;
    let split = some(
        depot_journal::kapitalmassnahme::Kapitalmassnahme::xetra(j.stand(), TopfId::A, &kennung),
        "Split",
    )?;
    // Nur die erste Journalbuchung ist bestätigt. Das Papierkonto ist noch vollständig alt.
    vorbedingung(j.buche_kapitalmassnahmen(&[split]), "Erste Journalbuchung")?;
    drop(j);
    drop(altes_konto);
    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    let datum = tag(10)?;
    let abruf = some(Zeitpunkt::frankfurt(datum, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap()?, &[(6, 40_000), (9, 10_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz()?, &[(6, 35_000), (9, 35_000)], abruf)?;
    let run = papiertag(
        &mut j,
        datum,
        &universum()?,
        &toepfe,
        &mut Stumm,
        &mut Stumm,
        &mut k,
    );
    assert!(
        matches!(
            run,
            Ok(Ausgang::Abgeschlossen {
                hoechststand: Cent(1_600_000),
                ..
            })
        ),
        "{run:?}"
    );
    assert_eq!(j.stand().kapitalmassnahmen().len(), 2);
    for (id, n) in [(TopfId::A, 40), (TopfId::B, 20)] {
        assert_eq!(
            some(j.stand().toepfe().get(&id), "Topf")?.stueck(&sap()?),
            n
        );
    }
    assert!(depot_journal::splitverdacht::aktiv(j.stand(), None).is_empty());
    assert!(!j.stand().notbremse_aktiv());
    drop(k);
    let mut k = konto(&ort, &j)?;
    let wiederholt = papiertag(
        &mut j,
        datum,
        &universum()?,
        &toepfe,
        &mut Stumm,
        &mut Stumm,
        &mut k,
    );
    assert!(
        matches!(wiederholt, Ok(Ausgang::SchonAbgeschlossen(_))),
        "{wiederholt:?}"
    );
    assert_eq!(j.stand().kapitalmassnahmen().len(), 2);
    assert!(vorbedingung(j.gleiche_ab(&k), "Abgleich")?.is_empty());
    Ok(())
}

#[test]
fn xetra_splitverdacht_bleibt_nach_neustart_bei_plausiblem_folgekurs_gesperrt() -> Result<(), String>
{
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut a = vorbedingung(Topf::neu(TopfId::A, Cent(300_000)), "Topf A")?;
    let b = vorbedingung(Topf::neu(TopfId::B, Cent(400_000)), "Topf B")?;
    a.setze_bestand(sap.clone(), 10);
    let toepfe = [a, b];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let mut j = ort.oeffnen()?;
    for topf in &toepfe {
        vorbedingung(j.setze_topf(topf), "Topf belegen")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(6)?, Cent(1_100_000), &"a".repeat(64)),
        "Abschluss",
    )?;
    let split_tag = tag(9)?;
    let schluss = some(depot_kern::Boerse::Xetra.schluss(split_tag), "Schluss")?;
    let abruf = some(Zeitpunkt::frankfurt(split_tag, 17, 39, 0), "Splitabruf")?;
    belege_sperrprobe(&mut j, &sap, &[(6, 40_000)], abruf)?;
    let beleg = NachrichtBeleg::neu(
        depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT,
        abruf,
        b"Test-CSV",
        schluss,
        &format!("Möglicher Split 4:1 bei SAP ({sap}) am {split_tag}. Schluss 100 EUR."),
    )?;
    vorbedingung(j.belege_nachricht(&beleg), "Splitverdacht")?;
    belege_sperrprobe(&mut j, &sap, &[(9, 10_000)], abruf)?;
    drop(j);
    let mut j = ort.oeffnen()?;
    let mittwoch = tag(11)?;
    let morgen = some(Zeitpunkt::frankfurt(mittwoch, 7, 30, 0), "Morgen")?;
    belege_sperrprobe(&mut j, &sap, &[(9, 10_000), (10, 10_000)], morgen)?;
    belege_sperrprobe(&mut j, &allianz, &[(9, 35_000), (10, 35_000)], morgen)?;
    let (mut dachs, mut maus) = kaeufer(mittwoch, &sap);
    let aus = papiertag(
        &mut j,
        mittwoch,
        &universum()?,
        &toepfe,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(
        matches!(
            aus,
            Ok(Ausgang::Abgeschlossen {
                hoechststand: Cent(1_100_000),
                ..
            })
        ),
        "{aus:?}"
    );
    assert_eq!(dachs.aufrufe, 0);
    assert_eq!(k.konto().sendungen(), 0);
    assert!(j.stand().begruendungen().iter().any(|(tag, _, grund)| {
        *tag == mittwoch
            && grund == &format!("{}{sap} · Xetra-Splitverdacht", depot_sim::ERSATZKURS)
    }));
    assert!(depot_journal::splitverdacht::aktiv(j.stand(), None).contains_key(&sap));
    Ok(())
}

#[test]
fn gesperrt_ohne_vergleichskurs_haelt() -> Result<(), String> {
    let ort = Ort::neu()?;
    let sap = sap()?;
    let mut toepfe = start()?;
    some(toepfe.first_mut(), "Topf A")?.setze_bestand(sap.clone(), 10);
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let mut j = ort.oeffnen()?;
    for topf in &toepfe {
        vorbedingung(j.setze_topf(topf), "Topf belegen")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(6)?, Cent(1_200_000), &"a".repeat(64)),
        "Abschluss",
    )?;
    let montag = tag(9)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(5, 20_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz()?, &[(5, 35_000), (6, 35_000)], abruf)?;
    let vorher = j.eintraege().to_vec();
    let aus = papiertag(
        &mut j,
        montag,
        &universum()?,
        &toepfe,
        &mut Stumm,
        &mut Stumm,
        &mut k,
    );
    assert!(matches!(aus, Err(LaufFehler::Halt(grund)) if grund.contains("ohne Vergleichskurs")));
    assert_eq!(j.eintraege(), vorher);
    Ok(())
}

#[test]
fn alle_gehaltenen_gesperrt_schliesst_ab() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut a = vorbedingung(Topf::neu(TopfId::A, Cent(300_000)), "Topf A")?;
    let mut b = vorbedingung(Topf::neu(TopfId::B, Cent(400_000)), "Topf B")?;
    a.setze_bestand(sap.clone(), 10);
    b.setze_bestand(allianz.clone(), 3);
    let toepfe = [a, b];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let mut j = ort.oeffnen()?;
    for topf in &toepfe {
        vorbedingung(j.setze_topf(topf), "Topf belegen")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(6)?, Cent(1_005_000), &"a".repeat(64)),
        "Abschluss",
    )?;
    let montag = tag(9)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(4, 20_000), (5, 20_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(4, 35_000), (5, 35_000)], abruf)?;
    let (mut dachs, mut maus) = kaeufer(montag, &sap);
    let aus = papiertag(
        &mut j,
        montag,
        &universum()?,
        &toepfe,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(
        matches!(aus, Ok(Ausgang::Abgeschlossen { datum, .. }) if datum == montag),
        "{aus:?}"
    );
    assert_eq!(dachs.aufrufe, 0);
    assert_eq!(maus.aufrufe, 0);
    assert_eq!(k.konto().sendungen(), 0);
    for isin in [sap, allianz] {
        let prefix = format!("{}{isin} · ", depot_sim::ERSATZKURS);
        assert!(j.stand().begruendungen().iter().any(|(d, wer, text)| {
            *d == montag && wer == depot_sim::AUSWAHL && text.starts_with(&prefix)
        }));
    }
    Ok(())
}

fn gemischter_morgen(
    sap_cent: i64,
    allianz_alt: i64,
    allianz_neu: i64,
    hoch: Cent,
    halt: Option<depot_journal::PapierHalt>,
) -> Result<(Ort, Result<Ausgang, LaufFehler>, u32, u32), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut a = vorbedingung(Topf::neu(TopfId::A, Cent(200_000)), "Topf A")?;
    let mut b = vorbedingung(Topf::neu(TopfId::B, Cent(200_000)), "Topf B")?;
    a.setze_bestand(sap.clone(), 10);
    b.setze_bestand(allianz.clone(), 10);
    let toepfe = [a, b];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let mut j = ort.oeffnen()?;
    for topf in &toepfe {
        vorbedingung(j.setze_topf(topf), "Topf belegen")?;
    }
    if let Some(halt) = halt {
        vorbedingung(j.beginne_abrechnung(tag(6)?), "Abrechnung")?;
        vorbedingung(j.belege_papier_halt(tag(6)?, halt), "Sperre")?;
    }
    vorbedingung(j.schliesse_ab(tag(6)?, hoch, &"a".repeat(64)), "Abschluss")?;
    let montag = tag(9)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(4, sap_cent), (5, sap_cent)], abruf)?;
    belege_sperrprobe(
        &mut j,
        &allianz,
        &[(5, allianz_alt), (6, allianz_neu)],
        abruf,
    )?;
    let (mut dachs, mut maus) = kaeufer(montag, &allianz);
    let aus = papiertag(
        &mut j,
        montag,
        &universum()?,
        &toepfe,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    drop(j);
    Ok((ort, aus, dachs.aufrufe, maus.aufrufe))
}

#[test]
fn morgens_gehaltener_wert_mit_fehler_sperrt_nur_ihn() -> Result<(), String> {
    let (ort, aus, dachs, maus) = gemischter_morgen(20_000, 40_000, 40_000, Cent(1_000_000), None)?;
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    assert_eq!(dachs, 0);
    assert!(maus > 0);
    let j = ort.oeffnen()?;
    assert!(j.stand().begruendungen().iter().any(|(_, _, text)| {
        text.contains("DE0007164600 heute gesperrt") && text.contains("KI nicht gefragt")
    }));
    let sap = sap()?;
    assert!(j.stand().offene_auftraege().all(|a| a.beleg.isin != sap));
    Ok(())
}

#[test]
fn kein_hoechststand_mit_gesperrtem_wert() -> Result<(), String> {
    let (_, aus, _, _) = gemischter_morgen(20_000, 40_000, 43_000, Cent(1_000_000), None)?;
    assert!(
        matches!(
            aus,
            Ok(Ausgang::Abgeschlossen {
                hoechststand: Cent(1_000_000),
                ..
            })
        ),
        "{aus:?}"
    );
    Ok(())
}

#[test]
fn verlust_im_rest_loest_tageshalt_aus() -> Result<(), String> {
    let (_, aus, dachs, maus) = gemischter_morgen(20_000, 40_000, 34_500, Cent(1_000_000), None)?;
    assert!(
        matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Tagesverlust")),
        "{aus:?}"
    );
    assert_eq!((dachs, maus), (0, 0));
    Ok(())
}

#[test]
fn kleiner_verlust_im_rest_kein_halt() -> Result<(), String> {
    let (_, aus, dachs, maus) = gemischter_morgen(20_000, 40_000, 37_000, Cent(1_000_000), None)?;
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    assert_eq!(dachs, 0);
    assert!(maus > 0);
    Ok(())
}

#[test]
fn gesamtverlust_im_rest_sperrt() -> Result<(), String> {
    let (ort, aus, dachs, maus) = gemischter_morgen(20_000, 40_000, 34_500, Cent(1_350_000), None)?;
    assert!(
        matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("30 %")),
        "{aus:?}"
    );
    let j = ort.oeffnen()?;
    assert!(j.stand().papier_verlustsperre_aktiv());
    assert_eq!((dachs, maus), (0, 0));
    let auftraege: Vec<_> = j.stand().offene_auftraege().collect();
    assert_eq!(auftraege.len(), 1);
    assert_eq!(
        some(auftraege.first(), "Schutzauftrag")?.beleg.isin,
        allianz()?
    );
    Ok(())
}

#[test]
fn gesperrter_wert_fuellt_am_folgetag() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    let mut toepfe = start()?;
    some(toepfe.first_mut(), "Topf A")?.setze_bestand(sap.clone(), 1);
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let freitag = tag(6)?;
    let abruf = some(Zeitpunkt::frankfurt(freitag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(4, 20_000), (5, 20_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(4, 35_000), (5, 35_000)], abruf)?;
    let (mut dachs, mut maus) = kaeufer(freitag, &sap);
    vorbedingung(
        papiertag(
            &mut j,
            freitag,
            &universum()?,
            &toepfe,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Freitag",
    )?;
    let order = some(j.stand().offene_auftraege().next(), "SAP-Order")?;
    assert_eq!(order.beleg.isin, sap);
    let nr = order.beleg.nr;
    let montag = tag(9)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(6, 16_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(6, 35_000)], abruf)?;
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &toepfe,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Montag",
    )?;
    let order = some(j.stand().auftrag(nr), "SAP-Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Angenommen);
    assert!(order.ausfuehrungen.is_empty());
    let dienstag = tag(10)?;
    let abruf = some(Zeitpunkt::frankfurt(dienstag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(9, 17_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(9, 35_000)], abruf)?;
    vorbedingung(
        papiertag(
            &mut j,
            dienstag,
            &universum()?,
            &toepfe,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Dienstag",
    )?;
    drop(j);
    let j = ort.oeffnen()?;
    let order = some(j.stand().auftrag(nr), "Nachgeholte SAP-Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Gefuellt);
    let ausfuehrung = some(order.ausfuehrungen.first(), "Ausführung")?;
    assert_eq!(ausfuehrung.kurs, Cent(16_008));
    assert_eq!(
        ausfuehrung.kurszeit,
        depot_kern::Boerse::Xetra.schluss(freitag)
    );
    Ok(())
}

#[test]
fn notbremse_verkauft_alle_ausser_gesperrtem() -> Result<(), String> {
    let (ort, aus, _, _) = gemischter_morgen(
        20_000,
        40_000,
        40_000,
        Cent(1_000_000),
        Some(depot_journal::PapierHalt::Notbremse),
    )?;
    assert!(matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Notbremse")));
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    let auftraege: Vec<_> = j.stand().offene_auftraege().collect();
    assert_eq!(auftraege.len(), 1);
    assert_eq!(
        some(auftraege.first(), "Schutzauftrag")?.beleg.isin,
        allianz
    );
    assert!(j.stand().begruendungen().iter().any(|(_, _, text)| {
        text.contains(sap.als_str()) && text.contains("Verkauf beim nächsten Lauf")
    }));
    let dienstag = tag(10)?;
    let abruf = some(Zeitpunkt::frankfurt(dienstag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(9, 20_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(9, 40_000)], abruf)?;
    drop(j);
    assert!(
        matches!(stumm_tag(&ort, 10)?, Err(LaufFehler::Halt(ref grund)) if grund.contains("Notbremse"))
    );
    let j = ort.oeffnen()?;
    assert!(j.stand().offene_auftraege().any(|a| a.beleg.isin == sap));
    Ok(())
}

#[test]
fn verlustsperre_aktiv_mit_gesperrtem_wert() -> Result<(), String> {
    let (ort, aus, _, _) = gemischter_morgen(
        20_000,
        40_000,
        40_000,
        Cent(1_000_000),
        Some(depot_journal::PapierHalt::Gesamtverlust),
    )?;
    assert!(matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("30 %")));
    let j = ort.oeffnen()?;
    let auftraege: Vec<_> = j.stand().offene_auftraege().collect();
    assert_eq!(auftraege.len(), 1);
    assert_eq!(
        some(auftraege.first(), "Schutzauftrag")?.beleg.isin,
        allianz()?
    );
    Ok(())
}

#[test]
fn kauf_wartet_ueber_ausgefallenen_tag() -> Result<(), String> {
    journal_liest_nachgeholte_ausfuehrung(None)
}

fn journal_liest_nachgeholte_ausfuehrung(kopie: Option<&std::path::Path>) -> Result<(), String> {
    use depot_journal::{AuftragsZustand, Konto as _};
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    let montag = tag(16)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(12, 25_000), (13, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(12, 5_000), (13, 5_000)], abruf)?;
    let mut k = konto(&ort, &j)?;
    let (mut dachs, mut maus) = kaeufer(montag, &allianz);
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Kaufauftrag",
    )?;
    let auftrag = some(j.stand().offene_auftraege().next(), "Order")?;
    let (nr, frist) = (auftrag.beleg.nr, auftrag.frist);
    let vorher = k.auszug().bargeld;
    let mittwoch = tag(18)?;
    let abruf = some(Zeitpunkt::frankfurt(mittwoch, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(16, 25_000), (17, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(16, 5_000), (17, 5_050)], abruf)?;
    vorbedingung(
        papiertag(
            &mut j,
            mittwoch,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Nachholung",
    )?;
    let erwartet = k.auszug();
    drop(j);
    let mut j = ort.oeffnen()?;
    assert!(j.stand().begruendungen().iter().any(|(_, wer, text)| {
        wer == "Kostenhürde"
            && text.starts_with(&format!("Auftrag {nr}:"))
            && text.contains("3,00 € Gebühren für Kauf und Verkauf")
            && text.contains("Modellspread für Kauf und Verkauf zusammen 10 Basispunkte")
    }));
    let order = some(j.stand().auftrag(nr), "Order nach Neustart")?;
    let aus = some(order.ausfuehrungen.first(), "Ausführung")?;
    assert_eq!(order.zustand, AuftragsZustand::Gefuellt);
    assert_eq!(order.frist, frist);
    assert_eq!(aus.kurszeit, frist);
    assert_eq!((aus.kurs, aus.gebuehr), (Cent(5_003), Cent(150)));
    let buch = depot_sim::ausfuehrung::ausfuehrungsbuch(j.stand());
    let zeile = some(buch.iter().find(|zeile| zeile.nr == nr), "Ausführungsbuch")?;
    assert_eq!(zeile.zustand, AuftragsZustand::Gefuellt);
    assert_eq!(zeile.fuellpreis, Preis::aus_cent(Cent(5_003)));
    assert_eq!(zeile.modellspread_bp, Some(5));
    let kosten = some(
        aus.kurs
            .mal_stueck(aus.stueck)
            .and_then(|betrag| betrag.checked_add(aus.gebuehr)),
        "Kosten",
    )?;
    assert_eq!(Some(erwartet.bargeld), vorher.checked_sub(kosten));
    assert!(vorbedingung(j.gleiche_ab(&k), "Kontoabgleich")?.is_empty());
    if let Some(pfad) = kopie {
        for name in ["journal.txt", "journal.vermerk", "papierkonto.txt"] {
            vorbedingung(
                fs::copy(ort.dir.join(name), pfad.join(name)),
                "Probe kopieren",
            )?;
        }
    }
    Ok(())
}

#[test]
fn alter_vermerk_unlesbar_kein_zweiter_papiertag() -> Result<(), String> {
    use depot_sim::papiertag::{Tageslage, tageslage};
    let ort = Ort::neu()?;
    let datum = tag(13)?;
    let mut j = ort.oeffnen()?;
    vorbedingung(
        j.schliesse_ab(datum, Cent(500_000), &"a".repeat(64)),
        "Tagesabschluss",
    )?;
    drop(j);
    let j = ort.oeffnen()?;
    // Beim Rückweg kann der Dienst den Tagesvermerk verlieren. Der Lauf liest
    // den Abschluss aus dem Journal und lässt den Tag weiterhin geschlossen.
    assert!(
        matches!(vorbedingung(tageslage(j.stand(), datum), "Tageslage")?, Tageslage::Abgeschlossen(d) if d == datum)
    );
    Ok(())
}

#[test]
#[ignore = "Erzeugt die Gegenprobe für einen unveränderten Checkout vor P7"]
fn alter_stand_lehnt_nachholung_ab() -> Result<(), String> {
    let ziel = std::env::var_os("DEPOTSCHLOPF_P7_PROBE").ok_or("Pfad für Journalprobe fehlt")?;
    journal_liest_nachgeholte_ausfuehrung(Some(std::path::Path::new(&ziel)))
}

#[test]
fn notbremse_verkauf_ueber_ausfall() -> Result<(), String> {
    use depot_journal::AuftragsZustand;
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut a = vorbedingung(Topf::neu(TopfId::A, Cent(100_000)), "Topf A")?;
    a.setze_bestand(sap.clone(), 10);
    let start = [a, vorbedingung(Topf::neu(TopfId::B, Cent::NULL), "Topf B")?];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &start)?;
    let mut j = ort.oeffnen()?;
    for topf in &start {
        vorbedingung(j.setze_topf(topf), "Topf")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(13)?, Cent(500_000), &"a".repeat(64)),
        "Höchststand",
    )?;
    let montag = tag(16)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(12, 25_000), (13, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(12, 20_000), (13, 20_000)], abruf)?;
    let u = universum()?;
    let aus = papiertag(&mut j, montag, &u, &start, &mut Stumm, &mut Stumm, &mut k);
    assert!(
        matches!(aus, Err(LaufFehler::Halt(ref text)) if text.contains("Notbremse")),
        "{aus:?}"
    );
    let order = some(j.stand().offene_auftraege().next(), "Schutzauftrag")?;
    let (nr, frist) = (order.beleg.nr, order.frist);
    let mittwoch = tag(18)?;
    let abruf = some(Zeitpunkt::frankfurt(mittwoch, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(16, 25_000), (17, 25_200)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(16, 20_000), (17, 20_000)], abruf)?;
    let aus = papiertag(&mut j, mittwoch, &u, &start, &mut Stumm, &mut Stumm, &mut k);
    assert!(
        matches!(aus, Err(LaufFehler::Halt(ref text)) if text.contains("Notbremse")),
        "{aus:?}"
    );
    let order = some(j.stand().auftrag(nr), "Schutzauftrag")?;
    let aus = some(order.ausfuehrungen.first(), "Ausführung")?;
    assert_eq!(order.zustand, AuftragsZustand::Gefuellt);
    assert_eq!(aus.kurszeit, frist);
    assert_eq!(aus.kurs, Cent(24_987));
    let a = some(j.stand().toepfe().get(&TopfId::A), "Topf A")?;
    assert_eq!(a.stueck(&sap), 0);
    assert_eq!(a.bargeld(), Cent(349_720));
    assert_eq!(j.stand().nicht_gutgeschrieben(TopfId::A), Some(Cent::NULL));
    Ok(())
}

#[test]
fn schluss_ohne_ezb_verfaellt() -> Result<(), String> {
    use depot_journal::AuftragsZustand;
    use depot_kern::Boerse::{Nyse, Xetra};
    let ort = Ort::neu()?;
    let sap = sap()?;
    let jpm = vorbedingung(Isin::neu("US46625H1005"), "JPMorgan")?;
    let u = Universum::neu(
        [("SAP", sap.clone()), ("JPMorgan", jpm.clone())]
            .into_iter()
            .map(|(name, isin)| Instrument {
                isin,
                name: name.into(),
                art: InstrumentArt::Aktie,
            })
            .collect(),
    );
    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    let datum = |monat, tag| some(Datum::neu(2026, monat, tag), "Datum");
    let mut belege = |tag, werte: &[(Datum, depot_kern::Boerse, &Isin)]| -> Result<(), String> {
        let abruf = some(Zeitpunkt::frankfurt(tag, 7, 30, 0), "Abruf")?;
        for (schluss, boerse, isin) in werte {
            let zeit = some(boerse.schluss(*schluss), "Schluss")?;
            let kurs = vorbedingung(
                Kurs::neu(Cent(10_000), "EUR", *schluss, zeit, Herkunft::Quelle),
                "Kurs",
            )?;
            let beleg = vorbedingung(
                KursBeleg::neu("alphavantage", abruf, b"EZB-Probe", (*isin).clone(), kurs),
                "Beleg",
            )?;
            vorbedingung(j.belege_kurs(&beleg), "Kurs belegen")?;
        }
        Ok(())
    };
    let montag = datum(4, 6)?;
    belege(
        montag,
        &[
            (datum(4, 1)?, Nyse, &jpm),
            (datum(4, 2)?, Nyse, &jpm),
            (datum(4, 1)?, Xetra, &sap),
            (datum(4, 2)?, Xetra, &sap),
        ],
    )?;
    let (mut dachs, mut maus) = kaeufer(montag, &jpm);
    vorbedingung(
        papiertag(&mut j, montag, &u, &start()?, &mut dachs, &mut maus, &mut k),
        "Order am TARGET-Feiertag",
    )?;
    let order = some(j.stand().offene_auftraege().next(), "JPM-Order")?;
    assert_eq!(order.frist, Nyse.schluss(montag));
    let nr = order.beleg.nr;
    let mittwoch = datum(4, 8)?;
    let abruf = some(Zeitpunkt::frankfurt(mittwoch, 7, 30, 0), "Abruf")?;
    for (boerse, isin) in [(Nyse, &jpm), (Xetra, &sap)] {
        let dienstag = datum(4, 7)?;
        let zeit = some(boerse.schluss(dienstag), "Schluss")?;
        let kurs = vorbedingung(
            Kurs::neu(Cent(10_000), "EUR", dienstag, zeit, Herkunft::Quelle),
            "Kurs",
        )?;
        let beleg = vorbedingung(
            KursBeleg::neu("alphavantage", abruf, b"EZB-Probe", isin.clone(), kurs),
            "Beleg",
        )?;
        vorbedingung(j.belege_kurs(&beleg), "Kurs belegen")?;
    }
    vorbedingung(
        papiertag(
            &mut j,
            mittwoch,
            &u,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Morgenlauf nach TARGET-Feiertag",
    )?;
    let order = some(j.stand().auftrag(nr), "Order")?;
    assert_eq!(order.zustand, AuftragsZustand::Verfallen);
    assert!(order.ausfuehrungen.is_empty());
    Ok(())
}

#[test]
fn order_ausserhalb_auswahl_verfaellt() -> Result<(), String> {
    fehlender_schluss_verfaellt(false)
}

#[test]
fn order_mit_wiederholt_altem_kurs_verfaellt() -> Result<(), String> {
    fehlender_schluss_verfaellt(true)
}

fn fehlender_schluss_verfaellt(wert_in_auswahl: bool) -> Result<(), String> {
    use depot_journal::{AuftragsZustand, verfuegbar};
    use depot_kern::Grenzen;

    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    let start = start()?;
    let grenzen = Grenzen::standard();
    let mut k = konto(&ort, &j)?;
    let montag = tag(16)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(12, 25_000), (13, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(12, 20_000), (13, 20_000)], abruf)?;
    let (mut dachs, mut maus) = kaeufer(montag, &allianz);
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Kaufauftrag",
    )?;
    let order = some(j.stand().offene_auftraege().next(), "Offener Kauf")?;
    let (nr, topf) = (order.beleg.nr, order.beleg.topf);
    assert_eq!(order.beleg.isin, allianz);
    let bargeld = some(j.stand().toepfe().get(&topf), "Kauftopf")?.bargeld();
    assert!(some(verfuegbar(&grenzen, j.stand(), topf), "Freies Geld")? < bargeld);
    let auswahl = if wert_in_auswahl {
        universum()?
    } else {
        Universum::neu(vec![Instrument {
            isin: sap.clone(),
            name: "SAP".into(),
            art: InstrumentArt::Aktie,
        }])
    };
    for (heute, kurse, erwartet) in [
        (
            17,
            [(13, 25_000), (16, 25_000)],
            AuftragsZustand::Angenommen,
        ),
        (19, [(17, 25_000), (18, 25_000)], AuftragsZustand::Verfallen),
    ] {
        let heute = tag(heute)?;
        let abruf = some(Zeitpunkt::frankfurt(heute, 7, 30, 0), "Abruf")?;
        belege_sperrprobe(&mut j, &sap, &kurse, abruf)?;
        if wert_in_auswahl {
            belege_sperrprobe(&mut j, &allianz, &[(12, 20_000), (13, 20_000)], abruf)?;
        }
        vorbedingung(
            papiertag(
                &mut j, heute, &auswahl, &start, &mut Stumm, &mut Stumm, &mut k,
            ),
            "Morgenlauf ohne aktuellen Allianz-Kurs",
        )?;
        assert_eq!(
            some(j.stand().auftrag(nr), "Kaufauftrag")?.zustand,
            erwartet
        );
    }
    drop(j);
    let j = ort.oeffnen()?;
    assert_eq!(verfuegbar(&grenzen, j.stand(), topf), Some(bargeld));
    assert!(
        some(j.stand().auftrag(nr), "Kaufauftrag")?
            .ausfuehrungen
            .is_empty()
    );
    assert!(j.stand().begruendungen().iter().any(|(_, _, text)| {
        text.contains(&format!(
            "Auftrag {nr} verfällt: Schlusskurs nicht mehr nachholbar"
        ))
    }));
    assert!(j.stand().begruendungen().iter().any(|(tag, _, text)| {
        tag.tag() == 17
            && text.contains(&format!(
                "Auftrag {nr} wartet: kein verwendbarer Schlusskurs für {allianz} am 2026-11-16."
            ))
    }));
    Ok(())
}

#[test]
fn gesperrt_drei_tage_verfaellt() -> Result<(), String> {
    use depot_journal::AuftragsZustand;
    use depot_regelwerk::Richtung;

    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut topf = vorbedingung(Topf::neu(TopfId::A, Cent(100_000)), "Topf A")?;
    topf.setze_bestand(sap.clone(), 10);
    let start = [
        topf,
        vorbedingung(Topf::neu(TopfId::B, Cent::NULL), "Topf B")?,
    ];
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &start)?;
    let mut j = ort.oeffnen()?;
    for topf in &start {
        vorbedingung(j.setze_topf(topf), "Topf")?;
    }
    vorbedingung(
        j.schliesse_ab(tag(13)?, Cent(500_000), &"a".repeat(64)),
        "Höchststand",
    )?;
    let u = universum()?;
    let montag = tag(16)?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap, &[(12, 25_000), (13, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &allianz, &[(12, 20_000), (13, 20_000)], abruf)?;
    let aus = papiertag(&mut j, montag, &u, &start, &mut Stumm, &mut Stumm, &mut k);
    assert!(
        matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Notbremse")),
        "{aus:?}"
    );
    let order = some(j.stand().offene_auftraege().next(), "Offener Verkauf")?;
    let nr = order.beleg.nr;
    assert_eq!(order.beleg.richtung, Richtung::Verkauf);

    for (heute, schluss, kurs, erwartet) in [
        (17, 16, 20_000, AuftragsZustand::Angenommen),
        (18, 17, 25_000, AuftragsZustand::Angenommen),
        (19, 18, 20_000, AuftragsZustand::Verfallen),
    ] {
        let heute = tag(heute)?;
        let abruf = some(Zeitpunkt::frankfurt(heute, 7, 30, 0), "Abruf")?;
        belege_sperrprobe(&mut j, &sap, &[(schluss, kurs)], abruf)?;
        belege_sperrprobe(&mut j, &allianz, &[(schluss, 20_000)], abruf)?;
        let aus = papiertag(&mut j, heute, &u, &start, &mut Stumm, &mut Stumm, &mut k);
        assert!(
            matches!(aus, Err(LaufFehler::Halt(ref grund)) if grund.contains("Notbremse")),
            "{aus:?}"
        );
        let order = some(j.stand().auftrag(nr), "Verkaufsauftrag")?;
        assert_eq!(order.zustand, erwartet);
        assert!(order.ausfuehrungen.is_empty());
    }
    assert_eq!(
        some(j.stand().toepfe().get(&TopfId::A), "Topf A")?.stueck(&sap),
        10
    );
    assert!(
        j.stand()
            .offene_auftraege()
            .all(|order| order.beleg.isin != sap)
    );
    Ok(())
}

#[test]
fn zwei_tage_ausfall_verfaellt() -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let mut j = ort.oeffnen()?;
    belege(&mut j, 5, &[(&sap, "250", "250"), (&allianz, "200", "200")])?;
    let mut k = konto(&ort, &j)?;
    let (mut dachs, mut maus) = kaeufer(tag(5)?, &allianz);
    vorbedingung(
        papiertag(
            &mut j,
            tag(5)?,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Kaufauftrag",
    )?;
    let nr = some(j.stand().offene_auftraege().next(), "Offene Order")?
        .beleg
        .nr;
    let tag = tag(10)?;
    let abruf = some(Zeitpunkt::frankfurt(tag, 7, 30, 0), "Abruf")?;
    // Selbst ein exakt belegter Schluss wird nach zwei ausgefallenen Läufen nicht nachgeholt.
    belege_sperrprobe(&mut j, &allianz, &[(5, 20_000), (9, 20_000)], abruf)?;
    belege_sperrprobe(&mut j, &sap, &[(6, 25_000), (9, 25_000)], abruf)?;
    vorbedingung(
        papiertag(
            &mut j,
            tag,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Morgenlauf",
    )?;
    let order = some(j.stand().auftrag(nr), "Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Verfallen);
    assert!(order.ausfuehrungen.is_empty());
    assert!(
        j.stand()
            .begruendungen()
            .iter()
            .any(|(_, _, text)| text.contains("Schlusskurs nicht belegt"))
    );
    Ok(())
}

fn belege_schlagzeilen(j: &mut Journal, bezug: u8, rest: u8) -> Result<Zeitpunkt, String> {
    let d = tag(5)?;
    let abruf = some(Zeitpunkt::neu(d, 17, 0, 0), "Abruf")?;
    for (zahl, stunde, titel) in [(bezug, 8, "SAP Meldung"), (rest, 9, "Sportmeldung")] {
        for nr in 0..zahl {
            let zeit = some(Zeitpunkt::neu(d, stunde, nr, 0), "Publikation")?;
            let text = format!("{titel} {nr}");
            let b = NachrichtBeleg::neu("rss-test", abruf, b"Quelle", zeit, &text)?;
            vorbedingung(j.belege_nachricht(&b), "Nachricht")?;
        }
    }
    Ok(abruf)
}

#[test]
fn frage_entdoppelt_nach_url() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut journal = ort.oeffnen()?;
    let d = tag(5)?;
    let publiziert = some(Zeitpunkt::neu(d, 8, 0, 0), "Publikation")?;
    let stichtag = some(Zeitpunkt::neu(d, 12, 0, 0), "Stichtag")?;
    for (stunde, text) in [
        (9, "Alter Titel | https://example.test/eins"),
        (10, "Korrigierter Titel | https://example.test/eins"),
        (11, "Korrigierter Titel | https://example.test/zwei"),
        (13, "Spätere Fassung | https://example.test/eins"),
    ] {
        let abruf = some(Zeitpunkt::neu(d, stunde, 0, 0), "Abruf")?;
        let beleg = NachrichtBeleg::neu("rss-test", abruf, b"Quelle", publiziert, text)?;
        vorbedingung(journal.belege_nachricht(&beleg), "Nachricht")?;
    }
    let ereignisse = depot_sim::papiertag::weltbelege_am(journal.stand(), d, stichtag);
    assert_eq!(ereignisse.len(), 2);
    assert!(
        ereignisse
            .iter()
            .any(|e| e.ends_with("https://example.test/eins"))
    );
    assert!(
        ereignisse
            .iter()
            .any(|e| e.ends_with("https://example.test/zwei"))
    );
    assert!(ereignisse.iter().all(|e| e.contains("Korrigierter Titel")));
    Ok(())
}

#[test]
fn kapitalmeldung_bleibt_ausserhalb_der_ki_weltlage() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let zeit = belege_schlagzeilen(&mut j, 1, 0)?;
    for quelle in [
        depot_kern::tiingo::QUELLE_KAPITAL,
        depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT,
    ] {
        let beleg = NachrichtBeleg::neu(quelle, zeit, b"Testdaten", zeit, quelle)?;
        assert!(vorbedingung(j.belege_nachricht(&beleg), "Kapitalmeldung")?);
    }
    assert_eq!(j.stand().seit_abschluss(), 0);
    let ereignisse = depot_sim::papiertag::weltbelege_am(j.stand(), tag(5)?, zeit);
    assert_eq!(ereignisse.len(), 1);
    assert!(ereignisse.iter().all(|e| e.contains("SAP Meldung")));
    Ok(())
}

#[test]
fn bestand_vor_sport() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let mut topf = vorbedingung(Topf::neu(TopfId::A, Cent(100_000)), "Topf")?;
    topf.setze_bestand(sap()?, 1);
    vorbedingung(j.setze_topf(&topf), "Bestand")?;
    let jetzt = belege_schlagzeilen(&mut j, 1, 30)?;
    let n = depot_sim::papiertag::nachrichtenbelege_am(j.stand(), tag(5)?, jetzt);
    assert_eq!(n.len(), 30);
    assert!(
        n.first()
            .is_some_and(|n| n.text().starts_with("SAP Meldung"))
    );
    Ok(())
}

#[test]
fn rest_behaelt_zehn() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let jetzt = belege_schlagzeilen(&mut j, 40, 10)?;
    let n = depot_sim::papiertag::nachrichtenbelege_am(j.stand(), tag(5)?, jetzt);
    assert_eq!(n.len(), 30);
    assert_eq!(
        n.iter()
            .filter(|n| n.text().starts_with("Sportmeldung"))
            .count(),
        10
    );
    assert_eq!(
        n.iter()
            .filter(|n| n.text().starts_with("SAP Meldung"))
            .count(),
        20
    );
    Ok(())
}

#[test]
fn zeile_markiert() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let jetzt = belege_schlagzeilen(&mut j, 1, 0)?;
    let welt = depot_sim::weltlage_am(j.stand(), tag(5)?, jetzt);
    assert!(welt.iter().any(|n| n.ends_with("[betrifft: SAP]")));
    Ok(())
}

/// Ein Stopp-Verkauf nach Montag (Kauf) und Dienstag (Halten), am Mittwochmorgen versendet.
struct Stoppprobe {
    _ort: Ort,
    j: Journal,
    k: Papierdatei,
    isin: Isin,
    gehalten: u64,
    nr: u64,
}

struct PapierVorlage {
    dateien: Vorlage,
    auszug: depot_journal::Kontoauszug,
}

impl PapierVorlage {
    fn lesen(ort: &Ort, j: Journal, k: &Papierdatei) -> Result<Self, String> {
        assert_eq!(depot_sim::Broker::stoerung(k), None);
        Ok(Self {
            dateien: Vorlage::lesen(ort, j)?,
            auszug: depot_journal::Konto::auszug(k),
        })
    }

    fn kopie(&self) -> Result<(Ort, Journal, Papierdatei), String> {
        let (ort, j) = self.dateien.kopie()?;
        let k = konto(&ort, &j)?;
        assert_eq!(depot_journal::Konto::auszug(&k), self.auszug);
        Ok((ort, j, k))
    }
}

struct StoppVorlage {
    papier: PapierVorlage,
    gehalten: u64,
    nr: u64,
}

fn stoppprobe() -> Result<Stoppprobe, String> {
    static MITTWOCH: OnceLock<Result<StoppVorlage, String>> = OnceLock::new();
    let probe = MITTWOCH
        .get_or_init(stopp_bis_mittwoch)
        .as_ref()
        .map_err(Clone::clone)?;
    let (ort, j, k) = probe.papier.kopie()?;
    Ok(Stoppprobe {
        _ort: ort,
        j,
        k,
        isin: sap()?,
        gehalten: probe.gehalten,
        nr: probe.nr,
    })
}

fn stopp_bis_mittwoch() -> Result<StoppVorlage, String> {
    use depot_regelwerk::Anlass;

    let ort = Ort::neu()?;
    let isin = sap()?;
    let montag = tag(9)?;
    let dienstag = tag(10)?;
    let mittwoch = tag(11)?;
    let morgen = |datum| some(Zeitpunkt::frankfurt(datum, 7, 30, 0), "Morgen");
    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    belege_morgen(&mut j, 6, morgen(montag)?)?;
    let (mut dachs, mut maus) = kaeufer(montag, &isin);
    let vorschlag = some(
        dachs
            .antworten
            .get_mut(&montag)
            .and_then(|a| a.vorschlag.as_mut()),
        "Vorschlag",
    )?;
    vorschlag.stopp_bp.insert(isin.clone(), 500);
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        ),
        "Montag",
    )?;

    belege_morgen(&mut j, 9, morgen(dienstag)?)?;
    vorbedingung(
        papiertag(
            &mut j,
            dienstag,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Dienstag",
    )?;
    assert_eq!(j.stand().stoppkurs(TopfId::A, &isin), Some(Cent(21_871)));
    let gehalten = some(j.stand().toepfe().get(&TopfId::A), "Topf")?.stueck(&isin);
    assert!(gehalten > 0);

    belege_sperrprobe(
        &mut j,
        &isin,
        &[(9, 23_010), (10, 21_860)],
        morgen(mittwoch)?,
    )?;
    belege_sperrprobe(
        &mut j,
        &allianz()?,
        &[(9, 23_010), (10, 23_010)],
        morgen(mittwoch)?,
    )?;
    vorbedingung(
        papiertag(
            &mut j,
            mittwoch,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut k,
        ),
        "Mittwoch",
    )?;
    let order = some(
        j.stand()
            .offene_auftraege()
            .find(|l| l.beleg.anlass == Anlass::Stopp),
        "Schutz-Stopp",
    )?;
    assert_eq!(order.beleg.isin, isin);
    assert_eq!(order.beleg.stueck, gehalten);
    assert_eq!(order.versand, Some(morgen(mittwoch)?));
    let nr = order.beleg.nr;
    Ok(StoppVorlage {
        papier: PapierVorlage::lesen(&ort, j, &k)?,
        gehalten,
        nr,
    })
}

#[test]
fn morgens_loest_der_schutzstopp_ohne_zweitmeinung_aus() -> Result<(), String> {
    stoppprobe().map(|_| ())
}

/// 218,60 € × 0,99 = 216,414 €. Der Mindestpreis wird aufgerundet.
#[test]
fn stopp_verkauf_mit_einem_prozent() -> Result<(), String> {
    let p = stoppprobe()?;
    let order = some(p.j.stand().auftrag(p.nr), "Order")?;
    assert_eq!(order.beleg.limit, Cent(21_642));
    Ok(())
}

/// Mittwochsschluss und Donnerstagmorgen fuer die Stoppprobe belegen und laufen lassen.
fn stopp_donnerstag(p: &mut Stoppprobe, schluss_mittwoch: i64) -> Result<(), String> {
    let donnerstag = tag(12)?;
    let morgen = some(Zeitpunkt::frankfurt(donnerstag, 7, 30, 0), "Morgen")?;
    belege_sperrprobe(&mut p.j, &p.isin, &[(11, schluss_mittwoch)], morgen)?;
    belege_sperrprobe(&mut p.j, &allianz()?, &[(11, 23_010)], morgen)?;
    vorbedingung(
        papiertag(
            &mut p.j,
            donnerstag,
            &universum()?,
            &start()?,
            &mut Stumm,
            &mut Stumm,
            &mut p.k,
        ),
        "Donnerstag",
    )?;
    Ok(())
}

/// Bei −2,5 % bleibt der Bestand erhalten. Das alte Limit wird nicht nachträglich gesenkt.
#[test]
fn stopp_verfaellt_bei_minus_2_5() -> Result<(), String> {
    let mut p = stoppprobe()?;
    stopp_donnerstag(&mut p, 21_314)?;
    let order = some(p.j.stand().auftrag(p.nr), "Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Verfallen);
    assert_eq!(order.beleg.limit, Cent(21_642));
    let topf = some(p.j.stand().toepfe().get(&TopfId::A), "Topf")?;
    assert_eq!(topf.stueck(&p.isin), p.gehalten);
    Ok(())
}

#[test]
fn stopp_fuellt_innerhalb_des_korridors() -> Result<(), String> {
    let mut p = stoppprobe()?;
    stopp_donnerstag(&mut p, 21_750)?;
    let order = some(p.j.stand().auftrag(p.nr), "Order")?;
    assert_eq!(order.zustand, depot_journal::AuftragsZustand::Gefuellt);
    let topf = some(p.j.stand().toepfe().get(&TopfId::A), "Topf")?;
    assert_eq!(topf.stueck(&p.isin), 0);
    assert!(p.gehalten > 0);
    Ok(())
}

/// −4 % am Folgetag: Die Order verfaellt, der Schluss liegt weiter unter dem Stopp. Am
/// nächsten Morgen ergibt 209,86 € × 0,99 aufgerundet 207,77 €.
#[test]
fn stopp_wiederholt_nach_verfall() -> Result<(), String> {
    use depot_regelwerk::Anlass;

    let mut p = stoppprobe()?;
    stopp_donnerstag(&mut p, 20_986)?;
    let alt = some(p.j.stand().auftrag(p.nr), "Order")?;
    assert_eq!(alt.zustand, depot_journal::AuftragsZustand::Verfallen);
    let neu = some(
        p.j.stand()
            .offene_auftraege()
            .find(|l| l.beleg.anlass == Anlass::Stopp),
        "neue Stopp-Order",
    )?;
    assert_ne!(neu.beleg.nr, p.nr);
    assert_eq!(neu.beleg.stueck, p.gehalten);
    assert_eq!(neu.beleg.limit, Cent(20_777));
    Ok(())
}

fn quartalskurs(
    j: &mut Journal,
    isin: &Isin,
    tag: Datum,
    preis: i64,
    abruf: Zeitpunkt,
) -> Result<(), String> {
    let boerse = some(depot_kern::liste::boerse_von(isin), "Börse")?;
    let schluss = some(boerse.schluss(tag), "Börsenschluss")?;
    let kurs = vorbedingung(
        Kurs::neu(Cent(preis), "EUR", tag, schluss, Herkunft::Quelle),
        "Kurs",
    )?;
    let beleg = vorbedingung(
        KursBeleg::neu("tiingo", abruf, b"Kursprobe", isin.clone(), kurs),
        "Kursbeleg",
    )?;
    vorbedingung(j.belege_kurs(&beleg), "Kurs belegen")?;
    Ok(())
}

fn quartalstermin(
    j: &mut Journal,
    isin: &Isin,
    tag: Datum,
    abruf: Zeitpunkt,
    zusatz: &str,
) -> Result<(), String> {
    use depot_kern::{Betroffen, Termin, Verlaesslichkeit, Zeitbezug};
    let termin = vorbedingung(
        Termin::neu(
            "ergebnis-probe-2026-09-30",
            &format!("Quartalszahlen{zusatz}"),
            Zeitbezug::Tag(tag),
            vec![Betroffen::Wert(isin.clone())],
            Verlaesslichkeit::Angekuendigt,
        ),
        "Quartalstermin",
    )?;
    let beleg = vorbedingung(
        depot_journal::TerminBeleg::neu(
            depot_kern::termin::QUELLE_ERGEBNISSE,
            Herkunft::Quelle,
            abruf,
            b"Terminprobe",
            termin,
        ),
        "Terminbeleg",
    )?;
    vorbedingung(j.belege_termin(&beleg), "Termin belegen")?;
    Ok(())
}

#[test]
fn quartalsreaktion_nutzt_ersten_belegten_schluss_nach_veroeffentlichung() -> Result<(), String> {
    use depot_kern::termin::{NACH_BOERSENSCHLUSS, VOR_BOERSENBEGINN};
    for (zusatz, bericht, preis, korb, split, erwartet) in [
        (
            NACH_BOERSENSCHLUSS,
            6,
            10_500,
            10_000,
            false,
            Some(("Zahlen-Überraschung", "+5,00")),
        ),
        (
            VOR_BOERSENBEGINN,
            9,
            9_400,
            10_000,
            false,
            Some(("Zahlen-Enttäuschung", "−6,00")),
        ),
        (VOR_BOERSENBEGINN, 9, 10_499, 10_000, false, None),
        (VOR_BOERSENBEGINN, 9, 10_600, 10_200, false, None),
        (
            VOR_BOERSENBEGINN,
            9,
            10_600,
            9_900,
            false,
            Some(("Zahlen-Überraschung", "+7,00")),
        ),
        (VOR_BOERSENBEGINN, 9, 5_000, 10_000, true, None),
        ("", 9, 10_500, 10_000, false, None),
    ] {
        let isin = vorbedingung(Isin::neu("US67066G1040"), "ISIN")?;
        let universum = Universum::neu(vec![Instrument {
            isin: isin.clone(),
            name: "Testwert".into(),
            art: InstrumentArt::Aktie,
        }]);
        let ort = Ort::neu()?;
        let mut j = ort.oeffnen()?;
        let abruf = |tag| some(Zeitpunkt::neu(tag, 22, 0, 0), "Abrufzeit");
        let dienstag = tag(10)?;
        let wissen = some(Zeitpunkt::frankfurt(dienstag, 8, 0, 0), "Morgenlauf")?;
        quartalstermin(&mut j, &isin, tag(bericht)?, abruf(tag(5)?)?, zusatz)?;
        for (t, wert, korb) in [(tag(6)?, 10_000, 10_000), (tag(9)?, preis, korb)] {
            quartalskurs(&mut j, &isin, t, wert, abruf(t)?)?;
            for kennung in depot_kern::liste::VERGLEICH_ISIN {
                let korb_isin = vorbedingung(Isin::neu(kennung), "Korb-ISIN")?;
                quartalskurs(&mut j, &korb_isin, t, korb, abruf(t)?)?;
            }
        }
        if split {
            quartalssplit(&mut j, &isin, abruf(tag(9)?)?)?;
        }
        vorbedingung(j.belege_wissensstichtag(dienstag, wissen), "Wissensstand")?;
        vorbedingung(
            j.schliesse_ab(dienstag, Cent(500_000), &"a".repeat(64)),
            "Abschluss",
        )?;
        drop(j);
        let mut j = ort.oeffnen()?;
        let reaktion = |j: &Journal, datum: Datum| -> Result<Option<String>, String> {
            let stand = vorbedingung(
                depot_sim::papiertag_wiederabspielen(j.stand(), &universum, datum),
                "Wiederabspielen",
            )?;
            Ok(stand
                .ereignisse
                .into_iter()
                .find(|e| e.starts_with("Zahlen-")))
        };
        let signal = reaktion(&j, dienstag)?;
        assert_eq!(signal.is_some(), erwartet.is_some(), "{signal:?}");
        if let (Some(signal), Some((art, prozent))) = (&signal, erwartet) {
            assert!(signal.starts_with(art), "{signal}");
            assert!(
                signal.contains(&format!("{prozent} Prozentpunkte")),
                "{signal}"
            );
            assert!(
                signal.contains("2026-11-06 bis zum Schluss am 2026-11-09"),
                "{signal}"
            );
        }
        // Eine nach dem eingefrorenen Stichtag bekannt gewordene Terminänderung
        // und Kurskorrektur dürfen die frühere Beratung nicht umschreiben.
        quartalskurs(&mut j, &isin, tag(9)?, 11_000, wissen)?;
        assert_eq!(reaktion(&j, dienstag)?, signal);
        if bericht == 6 {
            pruefe_fenster_quartalszahlen(&mut j, &isin, reaktion)?;
        }
    }
    Ok(())
}

fn pruefe_fenster_quartalszahlen(
    j: &mut Journal,
    isin: &Isin,
    reaktion: impl Fn(&Journal, Datum) -> Result<Option<String>, String>,
) -> Result<(), String> {
    let abruf = |tag| some(Zeitpunkt::neu(tag, 22, 0, 0), "Abrufzeit");
    for (letzter, start) in [(13, 16), (16, 17)] {
        let letzter = tag(letzter)?;
        let start = tag(start)?;
        quartalskurs(j, isin, letzter, 11_550, abruf(letzter)?)?;
        let wissen = some(Zeitpunkt::frankfurt(start, 8, 0, 0), "Morgenlauf")?;
        vorbedingung(j.belege_wissensstichtag(start, wissen), "Wissensstand")?;
        vorbedingung(
            j.schliesse_ab(start, Cent(500_000), &"a".repeat(64)),
            "Abschluss",
        )?;
        let belegt = reaktion(j, start)?;
        if start == tag(16)? {
            assert!(some(belegt, "Fünftes Signal")?.contains("seitdem +5,00 %"));
        } else {
            assert_eq!(belegt, None);
        }
    }
    Ok(())
}

fn quartalssplit(j: &mut Journal, isin: &Isin, am: Zeitpunkt) -> Result<(), String> {
    let hinweis = vorbedingung(
        NachrichtBeleg::neu(
            depot_kern::tiingo::QUELLE_KAPITAL,
            am,
            b"Splittest",
            some(depot_kern::Boerse::Nyse.schluss(tag(9)?), "NYSE-Schluss")?,
            &format!("Tiingo: Testwert ({isin}) · Split-Faktor 2 am 2026-11-09"),
        ),
        "Splitbeleg",
    )?;
    vorbedingung(j.belege_nachricht(&hinweis), "Split belegen")?;

    Ok(())
}

#[test]
fn kauf_erwartung_unter_huerde_und_unsinnige_erwartung_sind_keine_sperre() -> Result<(), String> {
    for (angabe, vermerk) in [
        (None, None),
        (Some(None), Some("unplausible Erwartung")),
        (Some(Some(200)), Some("Erwartung unter Hürde")),
    ] {
        let ort = Ort::neu()?;
        let mut j = ort.oeffnen()?;
        let isin = allianz()?;
        let datum = tag(16)?;
        let start = [TopfId::A, TopfId::B].map(|id| Topf::neu(id, Cent(55_000)));
        let start = start
            .into_iter()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{e:?}"))?;
        let mut konto = vorbedingung(Papierdatei::oeffnen(&ort.konto, false, &start), "Konto")?;
        let (mut dachs, mut maus) = kaeufer(datum, &isin);
        if let Some(angabe) = angabe {
            let v = some(
                dachs
                    .antworten
                    .get_mut(&datum)
                    .and_then(|a| a.vorschlag.as_mut()),
                "Vorschlag",
            )?;
            v.erwartung_bp.insert(isin.clone(), angabe);
            v.begruendung
                .insert(isin.clone(), "[Zahlen] [Ausstieg +800bp 10] Probe".into());
        }
        let abruf = some(Zeitpunkt::frankfurt(datum, 7, 30, 0), "Abruf")?;
        belege_sperrprobe(&mut j, &sap()?, &[(12, 25_000), (13, 25_000)], abruf)?;
        belege_sperrprobe(&mut j, &isin, &[(12, 5_150), (13, 5_150)], abruf)?;
        vorbedingung(
            papiertag(
                &mut j,
                datum,
                &universum()?,
                &start,
                &mut dachs,
                &mut maus,
                &mut konto,
            ),
            "Kaufauftrag",
        )?;
        assert!(j.stand().offene_auftraege().next().is_some());
        let erwartungen: Vec<_> = j
            .stand()
            .begruendungen()
            .iter()
            .filter(|(_, wer, _)| wer == "Erwartung")
            .collect();
        if let Some(teil) = vermerk {
            assert!(
                erwartungen.iter().any(|(_, _, text)| text.contains(teil)),
                "{erwartungen:?}"
            );
        } else {
            assert!(erwartungen.is_empty());
        }
    }
    Ok(())
}

fn fristantwort(
    dienstag: Datum,
    isin: &Isin,
    grund: Option<&str>,
    mit_idee: bool,
) -> Result<Antwort, String> {
    let vorschlag = if mit_idee {
        kaeufer(dienstag, &sap()?)
            .0
            .antworten
            .remove(&dienstag)
            .and_then(|a| a.vorschlag)
    } else {
        None
    };
    Ok(Antwort {
        halten: grund
            .into_iter()
            .map(|g| (isin.clone(), g.to_owned()))
            .collect(),
        prognose: None,
        verwertbar: true,
        einschaetzung: "Bestand geprüft".into(),
        vorschlag,
    })
}

fn pruefe_fristbeleg(j: &Journal, erwartet: bool, mit_idee: bool) {
    let schatten = j
        .stand()
        .begruendungen()
        .iter()
        .find(|(_, wer, _)| wer == "Fristschatten");
    assert_eq!(schatten.is_some(), erwartet);
    if mit_idee {
        assert!(
            schatten
                .is_some_and(|(_, _, text)| text.contains("DE0007164600")
                    && text.contains("Zweitmeinung fehlt")),
            "{schatten:?}"
        );
        assert_eq!(j.stand().offene_auftraege().count(), 1);
    }
}

fn pruefe_haltethese(
    j: &Journal,
    isin: &Isin,
    dienstag: Datum,
    grund: Option<&str>,
) -> Result<(), String> {
    let erlaubt = grund.is_some_and(|g| g.starts_with("[Neu +150bp 3] Ausblick"));
    if erlaubt {
        let topf = some(j.stand().toepfe().get(&TopfId::A), "Topf A")?;
        let kauf = some(
            depot_sim::positionskaeufe(j.stand(), topf)
                .into_iter()
                .find(|k| &k.isin == isin),
            "Kaufplan",
        )?;
        assert!(kauf.frist_abgelaufen(dienstag));
        assert_eq!(kauf.folge.map(|p| (p.tag, p.tage)), Some((dienstag, 3)));
    }
    let belege = j.stand().begruendungen();
    assert_eq!(belege.iter().any(|(_, wer, _)| wer == "Folgeplan"), erlaubt);
    if let Some(grund) = grund {
        assert!(belege.iter().any(
            |(_, wer, text)| wer == "Haltefrist" && text.ends_with(&format!("weiter: {grund}"))
        ));
        assert_eq!(
            belege.iter().any(|(_, wer, text)| wer == "Folgeprüfung"
                && text.contains("ohne auswertbaren Folgeplan")),
            !erlaubt
        );
        assert!(j.stand().offene_auftraege().next().is_none());
    }
    Ok(())
}

fn fristkauf(dauer: u8) -> Result<(PapierVorlage, Drehbuch, Drehbuch), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = allianz()?;
    let mut konto = konto(&ort, &j)?;
    let montag = tag(16)?;
    let dienstag = tag(17)?;
    let (mut dachs, mut maus) = kaeufer(montag, &isin);
    let these = format!("[Zahlen] [Ausstieg +800bp {dauer}] Testthese");
    some(
        dachs
            .antworten
            .get_mut(&montag)
            .and_then(|a| a.vorschlag.as_mut()),
        "Kaufvorschlag",
    )?
    .begruendung
    .insert(isin.clone(), these);
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap()?, &[(12, 25_000), (13, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &isin, &[(12, 5_000), (13, 5_000)], abruf)?;
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut konto,
        ),
        "Kaufauftrag",
    )?;
    let abruf = some(Zeitpunkt::frankfurt(dienstag, 7, 30, 0), "Abruf")?;
    belege_sperrprobe(&mut j, &sap()?, &[(13, 25_000), (16, 25_000)], abruf)?;
    belege_sperrprobe(&mut j, &isin, &[(13, 5_000), (16, 5_000)], abruf)?;
    Ok((PapierVorlage::lesen(&ort, j, &konto)?, dachs, maus))
}

#[test]
fn fristverkauf_nur_bei_faelligkeit_und_ohne_haltebegruendung() -> Result<(), String> {
    use depot_regelwerk::Anlass;
    let mut referenz = None;
    let eintag = fristkauf(1)?;
    let zweitage = fristkauf(2)?;
    let isin = allianz()?;
    let dienstag = tag(17)?;
    for ((papier, dachs, maus), grund, erwartet, mit_idee) in [
        (&eintag, None, true, false),
        (&eintag, None, true, true),
        (
            &eintag,
            Some("[Neu +150bp 3] Ausblick laut Termin bestätigt | Absatz sinkt"),
            false,
            false,
        ),
        (
            &eintag,
            Some("Ausblick laut Termin bestätigt"),
            false,
            false,
        ),
        (
            &eintag,
            Some("[Neu +150bp 0] Ausblick | Absatz sinkt"),
            false,
            false,
        ),
        (&eintag, Some("Ziel noch offen"), false, false),
        (&zweitage, None, false, false),
    ] {
        let (_ort, mut j, mut konto) = papier.kopie()?;
        let (mut dachs, mut maus) = (dachs.clone(), maus.clone());
        dachs
            .antworten
            .insert(dienstag, fristantwort(dienstag, &isin, grund, mit_idee)?);
        let aufrufe_maus = maus.aufrufe;
        vorbedingung(
            papiertag(
                &mut j,
                dienstag,
                &universum()?,
                &start()?,
                &mut dachs,
                &mut maus,
                &mut konto,
            ),
            "Fristprüfung",
        )?;
        assert_eq!(
            j.stand()
                .offene_auftraege()
                .any(|a| a.beleg.anlass == Anlass::FristOhneBegruendung),
            erwartet,
        );
        if erwartet {
            let stand = (j.stand().toepfe().clone(), j.stand().auftraege().to_vec());
            if mit_idee {
                assert_eq!(
                    referenz.as_ref(),
                    Some(&stand),
                    "Unveränderte Aufträge, Füllungen, Gebühren und Topfsummen"
                );
            } else {
                referenz = Some(stand);
            }
        }
        pruefe_fristbeleg(&j, erwartet, mit_idee);
        pruefe_haltethese(&j, &isin, dienstag, grund)?;
        assert_eq!(
            maus.aufrufe,
            aufrufe_maus.saturating_add(1),
            "nur eigene Erstmeinung"
        );
    }
    Ok(())
}

#[test]
fn gesperrter_schluss_wird_auch_am_folgetag_kein_zieltreffer() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = allianz()?;
    let mut konto = konto(&ort, &j)?;
    let montag = tag(16)?;
    let (mut dachs, mut maus) = kaeufer(montag, &isin);
    some(
        dachs
            .antworten
            .get_mut(&montag)
            .and_then(|a| a.vorschlag.as_mut()),
        "Vorschlag",
    )?
    .begruendung
    .insert(
        isin.clone(),
        "[Zahlen] [Ausstieg +150bp 5] Testthese".to_owned(),
    );

    // Am 18. ist der Sprung um 18 % gesperrt. Am 19. liegt derselbe
    // Schluss als Vergleichskurs vor. Erst der 19. trifft das Ziel regulär.
    for (heute, alt, neu_tag, kurs_alt, kurs_neu) in [
        (16, 12, 13, 5000, 5000),
        (17, 13, 16, 5000, 5000),
        (18, 16, 17, 5000, 5900),
        (19, 17, 18, 5900, 5050),
        (20, 18, 19, 5050, 5100),
    ] {
        let datum = tag(heute)?;
        let abruf = some(Zeitpunkt::frankfurt(datum, 7, 30, 0), "Abruf")?;
        belege_sperrprobe(&mut j, &sap()?, &[(alt, 25_000), (neu_tag, 25_000)], abruf)?;
        belege_sperrprobe(
            &mut j,
            &isin,
            &[(alt, kurs_alt), (neu_tag, kurs_neu)],
            abruf,
        )?;
        if heute != 16 {
            dachs
                .antworten
                .insert(datum, fristantwort(datum, &isin, None, false)?);
        }
        vorbedingung(
            papiertag(
                &mut j,
                datum,
                &universum()?,
                &start()?,
                &mut dachs,
                &mut maus,
                &mut konto,
            ),
            "Papiertag",
        )?;
        let belege = j.stand().begruendungen();
        if heute == 18 {
            let sperre = format!("{}{isin} · ", depot_sim::ERSATZKURS);
            assert!(belege.iter().any(|(t, wer, text)| *t == datum
                && wer == depot_sim::AUSWAHL
                && text.starts_with(&sperre)));
        }
        let treffer: Vec<_> = belege
            .iter()
            .filter(|(_, wer, _)| wer == "Kaufziel erreicht")
            .collect();
        assert_eq!(treffer.len(), usize::from(heute == 20));
        if let Some((_, _, text)) = treffer.first() {
            assert!(text.ends_with(&tag(19)?.to_string()));
        }
    }
    Ok(())
}

#[test]
fn beide_zieltreffer_ueberstehen_rueckgang_und_neustart() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = allianz()?;
    let mut konto = konto(&ort, &j)?;
    let montag = tag(16)?;
    let (mut dachs, mut maus) = kaeufer(montag, &isin);
    some(
        dachs
            .antworten
            .get_mut(&montag)
            .and_then(|a| a.vorschlag.as_mut()),
        "Vorschlag",
    )?
    .begruendung
    .insert(
        isin.clone(),
        "[Zahlen] [Ausstieg +150bp 5] Testthese".to_owned(),
    );

    // Mittwochmorgen liegt der Dienstagsschluss vor. Der neue Plan darf erst
    // den danach eintreffenden Mittwochsschluss als eigenen Treffer zählen.
    let neu = "[Neu +100bp 3] Ausblick bestätigt | Aufträge sinken";
    let wiederholt = "[Neu +200bp 8] Ausblick bestätigt! | Marge sinkt";
    for (heute, alt, neu_tag, kurs_alt, kurs_neu, grund) in [
        (16, 12, 13, 5000, 5000, None),
        (17, 13, 16, 5000, 5000, None),
        (18, 16, 17, 5000, 5100, Some(neu)),
        (19, 17, 18, 5100, 5180, Some(wiederholt)),
        (20, 18, 19, 5180, 5050, Some(wiederholt)),
    ] {
        let datum = tag(heute)?;
        let abruf = some(Zeitpunkt::frankfurt(datum, 7, 30, 0), "Abruf")?;
        belege_sperrprobe(&mut j, &sap()?, &[(alt, 25_000), (neu_tag, 25_000)], abruf)?;
        belege_sperrprobe(
            &mut j,
            &isin,
            &[(alt, kurs_alt), (neu_tag, kurs_neu)],
            abruf,
        )?;
        if heute != 16 {
            dachs
                .antworten
                .insert(datum, fristantwort(datum, &isin, grund, false)?);
        }
        vorbedingung(
            papiertag(
                &mut j,
                datum,
                &universum()?,
                &start()?,
                &mut dachs,
                &mut maus,
                &mut konto,
            ),
            "Papiertag",
        )?;
        let anzahl = j
            .stand()
            .begruendungen()
            .iter()
            .filter(|(_, wer, _)| wer == "Kaufziel erreicht")
            .count();
        assert_eq!(
            anzahl,
            match heute {
                16 | 17 => 0,
                18 => 1,
                _ => 2,
            }
        );
    }

    drop(j);
    let j = ort.oeffnen()?;
    let topf = some(j.stand().toepfe().get(&TopfId::A), "Topf A")?;
    let kauf = some(
        depot_sim::positionskaeufe(j.stand(), topf)
            .into_iter()
            .find(|k| k.isin == isin),
        "Kauf",
    )?;
    assert_eq!(kauf.erster_treffer, Some(tag(17)?));
    assert!(!kauf.frist_abgelaufen(tag(20)?));
    assert!(kauf.frist_abgelaufen(tag(23)?));
    let plan = some(kauf.folge, "Folgeplan")?;
    assert_eq!(
        (plan.tag, plan.tage, plan.erster_treffer),
        (tag(18)?, 3, Some(tag(18)?))
    );
    assert_eq!(plan.grund, neu);
    assert_eq!(
        j.stand()
            .begruendungen()
            .iter()
            .filter(|(_, wer, _)| wer == "Folgeplan")
            .count(),
        1
    );
    assert!(j.stand().offene_auftraege().next().is_none());
    Ok(())
}

#[test]
fn papierhandel_vom_kauf_bis_zum_fristverkauf() -> Result<(), String> {
    depot_sim::papierdiagnose::papierhandel_pruefen(|_| {})
}

#[test]
fn schattenzahlen_kauft_nach_positiver_reaktion_ohne_papierorder_aenderung() -> Result<(), String> {
    use depot_sim::schatten::{Schattenstand, Variante};
    let ort = Ort::neu()?;
    let inhalt = depot_journal::inhalt_fuer(&[
        (Art::Topf, "A;500000;"),
        (Art::Auftrag, "1;A;DE0007164600;Kauf;1;10000;Umschichtung"),
        (Art::Zustand, "1;gesendet"),
        (Art::Zustand, "1;angenommen"),
        (Art::Zustand, "1;ausfuehrung;1;10000;150"),
    ]);
    let vermerk = some(depot_journal::vermerk_fuer(&inhalt, 0), "Journalvermerk")?;
    vorbedingung(fs::write(&ort.journal, &inhalt), "journal")?;
    vorbedingung(
        fs::write(ort.dir.join("journal.vermerk"), vermerk),
        "Vermerk",
    )?;
    let mut j = ort.oeffnen()?;
    let isin = vorbedingung(Isin::neu("US67066G1040"), "ISIN")?;
    let universum = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "Zahlenprobe".into(),
        art: InstrumentArt::Aktie,
    }]);
    let abruf = |datum| some(Zeitpunkt::neu(datum, 22, 0, 0), "Abruf");
    let wissen = |datum| some(Zeitpunkt::frankfurt(datum, 8, 0, 0), "Morgenlauf");
    quartalstermin(
        &mut j,
        &isin,
        tag(9)?,
        abruf(tag(5)?)?,
        depot_kern::termin::VOR_BOERSENBEGINN,
    )?;
    for (tag_nr, preis) in [(6, 10_000), (9, 10_600), (10, 10_600), (24, 11_500)] {
        let datum = tag(tag_nr)?;
        quartalskurs(&mut j, &isin, datum, preis, abruf(datum)?)?;
        if tag_nr <= 9 {
            for kennung in depot_kern::liste::VERGLEICH_ISIN {
                let ist = vorbedingung(Isin::neu(kennung), "Korb-ISIN")?;
                quartalskurs(&mut j, &ist, datum, 10_000, abruf(datum)?)?;
            }
        }
    }
    let mut schatten = Schattenstand::default();
    let vorher = j.stand().auftraege().to_vec();
    assert_eq!(vorher.len(), 1);
    let grenzen = depot_kern::Grenzen::standard();
    for (tag_nr, trades) in [(10, 0), (11, 0), (25, 1)] {
        let datum = tag(tag_nr)?;
        let zeit = wissen(datum)?;
        let kurse = vorbedingung(depot_sim::morgenkurse(j.stand(), &universum, zeit), "Kurse")?;
        let lage = depot_sim::Tag {
            datum,
            kurse: kurse.heute,
            ereignisse: Vec::new(),
        };
        schatten.fortschreiben(
            j.stand(),
            &grenzen,
            &universum,
            &lage,
            zeit,
            Variante::default(),
        );
        let [_, zahlen, _] = schatten.ergebnisse();
        assert_eq!(zahlen.trades, trades);
        assert_eq!(
            Schattenstand::lies(&schatten.text()),
            Some(schatten.clone())
        );
        if trades > 0 {
            assert!(zahlen.netto.is_some_and(|netto| netto > Cent::NULL));
        }
    }
    assert_eq!(j.stand().auftraege(), vorher.as_slice());
    Ok(())
}

fn pruefe_zielbelege(j: &Journal, isins: [&Isin; 2]) {
    let zielbelege: Vec<_> = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == depot_sim::belegrang::ZIELBELEG)
        .map(|(_, _, text)| text.clone())
        .collect();
    assert_eq!(zielbelege.len(), 2, "{zielbelege:?}");
    for isin in isins {
        assert!(
            zielbelege.contains(&format!("Dachs {isin} 2000 1")),
            "{zielbelege:?}"
        );
    }
}

/// P43 (#311 H4): Lehnt die Zweitmeinung nur Allianz ab, kauft Topf A trotzdem SAP. Das Journal
/// nennt das Teilveto lesbar wie ein Veto, mit den abgelehnten Werten.
#[test]
fn teilveto_kauft_die_uebrigen_werte() -> Result<(), String> {
    teilveto_mit_erwartung(Some(200), None)?;
    teilveto_mit_erwartung(Some(1), Some("höchstens auf Höhe der Kostenhürde"))?;
    teilveto_mit_erwartung(None, Some("Ertragserwartung fehlt"))
}

fn teilveto_mit_erwartung(erwartung: Option<i64>, kein_kauf: Option<&str>) -> Result<(), String> {
    let ort = Ort::neu()?;
    let (sap, allianz) = (sap()?, allianz()?);
    let d = tag(5)?;
    let mut dachs = Drehbuch::default();
    let mut maus = Drehbuch::default();
    dachs.antworten.insert(
        d,
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "SAP und Allianz".into(),
            vorschlag: Some(Vorschlag {
                erwartung_bp: [(sap.clone(), erwartung)].into_iter().collect(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                berater: BeraterId::Dachs,
                zielgewichte_bp: [(sap.clone(), 2_000), (allianz.clone(), 2_000)]
                    .into_iter()
                    .collect(),
                begruendung: [
                    (sap.clone(), "beobachtet".to_string()),
                    (allianz.clone(), "beobachtet".to_string()),
                ]
                .into_iter()
                .collect(),
                // Beleg↔These (#325): Nr. 99 gibt es nicht, Allianz fällt mit dem Veto heraus.
                belege: [(sap.clone(), vec![1, 99]), (allianz.clone(), vec![1])]
                    .into_iter()
                    .collect(),
                park: None,
            }),
        },
    );
    maus.urteile.insert(
        d,
        Urteil {
            verwertbar: true,
            zustimmung: false,
            begruendung: "Allianz zu teuer".into(),
            abgelehnt: Some(vec![allianz.clone()]),
        },
    );
    let mut j = ort.oeffnen()?;
    belege(&mut j, 5, &[(&sap, "229", "230"), (&allianz, "350", "351")])?;
    belege_schlagzeilen(&mut j, 1, 0)?;
    let mut k = konto(&ort, &j)?;
    let aus = papiertag(
        &mut j,
        d,
        &universum()?,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let isins: Vec<&Isin> = j
        .stand()
        .auftraege()
        .iter()
        .filter(|l| l.beleg.topf == TopfId::A)
        .map(|l| &l.beleg.isin)
        .collect();
    if let Some(erwarteter_grund) = kein_kauf {
        assert!(isins.is_empty());
        assert!(j.stand().begruendungen().iter().any(|(_, wer, grund)| {
            wer == "Kostenhürde"
                && grund.contains("aus Teilveto-Rest")
                && grund.contains(erwarteter_grund)
        }));
        return Ok(());
    }
    assert_eq!(isins, vec![&sap]);
    pruefe_zielbelege(&j, [&sap, &allianz]);
    let kaufbelege: Vec<&str> = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == depot_sim::belegrang::KAUFBELEG)
        .map(|(_, _, t)| t.as_str())
        .collect();
    let nr = j
        .stand()
        .auftraege()
        .iter()
        .find(|l| l.beleg.isin == sap)
        .map(|l| l.beleg.nr)
        .ok_or("SAP-Auftrag")?;
    assert_eq!(kaufbelege, vec![format!("{nr} Dachs 1")]);
    let zeile = format!("Topf A: Veto: nur {allianz}: Allianz zu teuer");
    assert!(
        j.stand()
            .begruendungen()
            .iter()
            .any(|(_, wer, t)| wer == "Maus" && t.starts_with(&zeile)),
        "{:?}",
        j.stand().begruendungen()
    );
    Ok(())
}

#[test]
fn kernanlage_kauft_eunl_nach_ki_wahl_und_bucht_den_anlagezweck() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = vorbedingung(Isin::neu("IE00B4L5Y983"), "ISIN EUNL")?;
    belege(&mut j, 5, &[(&isin, "122.24", "122.24")])?;
    let sap = sap()?;
    let allianz = allianz()?;
    belege(&mut j, 5, &[(&sap, "100", "100"), (&allianz, "100", "100")])?;
    let liste = Universum::neu(vec![
        Instrument {
            isin: isin.clone(),
            name: "EUNL".into(),
            art: InstrumentArt::EtfPhysischUcits,
        },
        Instrument {
            isin: sap.clone(),
            name: "SAP".into(),
            art: InstrumentArt::Aktie,
        },
        Instrument {
            isin: allianz.clone(),
            name: "Allianz".into(),
            art: InstrumentArt::Aktie,
        },
    ]);
    let mut k = konto(&ort, &j)?;
    kernaufbau(&mut j, &liste, &start()?, &mut k)?;
    let orders = j.stand().auftraege();
    assert_eq!(orders.len(), 2);
    for order in orders {
        assert_eq!(order.beleg.isin, isin);
        assert_eq!(order.beleg.richtung, depot_regelwerk::Richtung::Kauf);
        assert_eq!(order.beleg.stueck, 12);
        assert_eq!(order.beleg.limit, Cent(12_346));
        assert!(depot_sim::kernanlage::ist_kernauftrag(
            j.stand(),
            order.beleg.nr
        ));
    }
    pruefe_kernanlage_stoppvermerk(&j, &isin);
    let preise = [
        (&isin, "122.24", "122.24"),
        (&sap, "100", "100"),
        (&allianz, "100", "100"),
    ];
    belege(&mut j, 6, &preise)?;
    kernkauf_ausfuehren(&mut j, &liste, &start()?, &mut k)?;
    belege(&mut j, 12, &preise)?;
    // Fünf Xetra-Handelstage nach dem Aufbau darf die KI umschichten.
    let tag = tag(12)?;
    let (mut dachs, mut maus) = (Drehbuch::default(), Drehbuch::default());
    kernanlage_umschichtung(&mut dachs, &mut maus, tag, &sap, &allianz);
    let mut dachs = Kernwahl(dachs, Some(0));
    let aus = papiertag(
        &mut j,
        tag,
        &liste,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let verkauf = some(
        j.stand().auftraege().iter().find(|order| {
            order.beleg.topf == TopfId::A
                && order.beleg.isin == isin
                && order.beleg.richtung == depot_regelwerk::Richtung::Verkauf
        }),
        "Kernverkauf",
    )?;
    assert!(depot_sim::kernanlage::ist_kernauftrag(
        j.stand(),
        verkauf.beleg.nr
    ));
    let ki_kaeufe: Vec<_> = j
        .stand()
        .auftraege()
        .iter()
        .filter(|order| {
            order.beleg.topf == TopfId::A
                && order.beleg.isin != isin
                && order.beleg.richtung == depot_regelwerk::Richtung::Kauf
        })
        .collect();
    assert_eq!(ki_kaeufe.len(), 2);
    assert!(
        ki_kaeufe
            .iter()
            .all(|kauf| kauf.beleg.nr > verkauf.beleg.nr)
    );
    Ok(())
}

fn pruefe_kernanlage_stoppvermerk(j: &Journal, isin: &Isin) {
    assert!(
        !j.stand()
            .begruendungen()
            .iter()
            .any(|(_, _, text)| { text.contains("unter_mindesteinsatz") })
    );
    for topf in ["Topf A", "Topf B"] {
        let vermerk = format!("{topf}: {isin}: Kernanlage ohne hinterlegten Schutz-Stopp geplant");
        assert!(
            j.stand()
                .begruendungen()
                .iter()
                .any(|(_, wer, text)| wer == "Regelwerk" && *text == vermerk)
        );
    }
}

fn kernanlage_umschichtung(
    dachs: &mut Drehbuch,
    maus: &mut Drehbuch,
    tag: Datum,
    sap: &Isin,
    allianz: &Isin,
) {
    dachs.antworten.insert(
        tag,
        Antwort {
            einschaetzung: "Umschichtung".into(),
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            vorschlag: Some(Vorschlag {
                berater: BeraterId::Dachs,
                zielgewichte_bp: [(sap.clone(), 3_800), (allianz.clone(), 3_800)]
                    .into_iter()
                    .collect(),
                erwartung_bp: std::collections::BTreeMap::new(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                begruendung: std::collections::BTreeMap::new(),
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        },
    );
    maus.urteile.insert(
        tag,
        Urteil {
            verwertbar: true,
            zustimmung: true,
            begruendung: "Stimme der Umschichtung zu".into(),
            abgelehnt: None,
        },
    );
}

fn kernaufbau(
    j: &mut Journal,
    liste: &Universum,
    toepfe: &[Topf],
    broker: &mut dyn depot_sim::Broker,
) -> Result<(), String> {
    let aus = papiertag(
        j,
        tag(5)?,
        liste,
        toepfe,
        &mut kernstimme(),
        &mut kernstimme(),
        broker,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    Ok(())
}

fn kernkauf_ausfuehren(
    j: &mut Journal,
    liste: &Universum,
    toepfe: &[Topf],
    broker: &mut dyn depot_sim::Broker,
) -> Result<(), String> {
    let aus = vorbedingung(
        papiertag(j, tag(6)?, liste, toepfe, &mut Stumm, &mut Stumm, broker),
        "Kernkauf ausführen",
    )?;
    assert!(matches!(aus, Ausgang::Abgeschlossen { .. }), "{aus:?}");
    assert_eq!(j.stand().auftraege().len(), 2);
    assert!(
        j.stand()
            .auftraege()
            .iter()
            .all(|a| !a.ausfuehrungen.is_empty())
    );
    Ok(())
}

fn kernstimme() -> QuotenStimme {
    QuotenStimme {
        quote: Some(3500),
        zweit: Some(3100),
        sap: None,
        antwort: None,
        ausfall: false,
    }
}

/// Nur die eigene Wahl ergänzen. Das Urteil über den anderen Topf bleibt unverändert.
struct Kernwahl(Drehbuch, Option<i64>);

impl depot_sim::Berater for Kernwahl {
    fn vorschlagen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        l: &depot_sim::Lage<'_>,
    ) -> Antwort {
        self.0.vorschlagen(e, l)
    }
    fn quotenantwort(&mut self) -> Option<(i64, String)> {
        self.1
            .take()
            .map(|bp| (bp, "Umschichtung | Kursdrift".into()))
    }
    fn pruefen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        l: &depot_sim::Lage<'_>,
        v: &Vorschlag,
    ) -> Urteil {
        self.0.pruefen(e, l, v)
    }
}

#[test]
fn kernanlage_haelt_bei_kursdrift() -> Result<(), String> {
    kernanlage_mit_drei_aktien(None, None)
}

#[test]
fn kernanlage_macht_nur_nach_ki_wahl_platz_fuer_vierte_aktie() -> Result<(), String> {
    // Mit und ohne Zweitmeinung darf die vierte Aktie EUNL nicht eigenmächtig verdrängen.
    kernanlage_mit_drei_aktien(Some(false), None)?;
    kernanlage_mit_drei_aktien(Some(true), None)?;
    kernanlage_mit_drei_aktien(Some(false), Some(0))?;
    kernanlage_mit_drei_aktien(Some(true), Some(0))
}

fn kernanlage_mit_drei_aktien(zweitmeinung: Option<bool>, ziel: Option<i64>) -> Result<(), String> {
    let eunl = vorbedingung(Isin::neu("IE00B4L5Y983"), "ISIN EUNL")?;
    let basf = vorbedingung(Isin::neu("DE000BASF111"), "ISIN BASF")?;
    let telekom = vorbedingung(Isin::neu("DE0005557508"), "ISIN Telekom")?;
    let (sap, allianz) = (sap()?, allianz()?);
    let aktien = [&sap, &allianz, &basf, &telekom];
    let liste = Universum::neu(
        aktien
            .into_iter()
            .map(|isin| Instrument {
                isin: isin.clone(),
                name: isin.to_string(),
                art: InstrumentArt::Aktie,
            })
            .chain([Instrument {
                isin: eunl.clone(),
                name: "EUNL".into(),
                art: InstrumentArt::EtfPhysischUcits,
            }])
            .collect(),
    );
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let mut toepfe = start()?;
    let a = some(toepfe.first_mut(), "Topf A")?;
    for isin in [&sap, &allianz, &basf] {
        a.setze_bestand(isin.clone(), 5);
    }
    let mut broker = some(Papierkonto::eroeffne(&toepfe), "Papierkonto")?;
    let preise: Vec<_> = aktien
        .into_iter()
        .chain([&eunl])
        .map(|isin| (isin, "100", if isin == &sap { "103" } else { "100" }))
        .collect();
    belege(&mut j, 5, &preise)?;
    kernaufbau(&mut j, &liste, &toepfe, &mut broker)?;
    let kernkauf = some(
        j.stand()
            .auftraege()
            .iter()
            .find(|a| a.beleg.topf == TopfId::A && a.beleg.isin == eunl),
        "Kernkauf in Topf A",
    )?
    .beleg
    .nr;
    let preise: Vec<_> = preise
        .into_iter()
        .map(|(isin, _, preis)| (isin, preis, preis))
        .collect();
    belege(&mut j, 6, &preise)?;
    kernkauf_ausfuehren(&mut j, &liste, &toepfe, &mut broker)?;
    let drift: Vec<_> = preise
        .into_iter()
        .map(|(i, alt, neu)| {
            (
                i,
                alt,
                if i == &eunl && zweitmeinung.is_none() {
                    "105"
                } else {
                    neu
                },
            )
        })
        .collect();
    belege(&mut j, 12, &drift)?;
    let (dachs, mut maus) = if let Some(verwertbar) = zweitmeinung {
        let (dachs, mut maus) = kaeufer(tag(12)?, &telekom);
        for urteil in maus.urteile.values_mut() {
            urteil.verwertbar = verwertbar;
        }
        (dachs, maus)
    } else {
        (Drehbuch::default(), Drehbuch::default())
    };
    let mut dachs = Kernwahl(dachs, ziel);
    vorbedingung(
        papiertag(
            &mut j,
            tag(12)?,
            &liste,
            &toepfe,
            &mut dachs,
            &mut maus,
            &mut broker,
        ),
        "Nach Haltefrist",
    )?;
    let neu: Vec<_> = j
        .stand()
        .auftraege()
        .iter()
        .filter(|a| a.beleg.topf == TopfId::A && a.beleg.nr > kernkauf)
        .collect();
    if ziel == Some(0) && zweitmeinung == Some(true) {
        pruefe_kernverkauf(&j, &neu, &eunl, &telekom)?;
    } else {
        assert!(neu.is_empty(), "{neu:?}");
    }
    Ok(())
}

fn pruefe_kernverkauf(
    j: &Journal,
    neu: &[&depot_journal::AuftragsLage],
    eunl: &Isin,
    telekom: &Isin,
) -> Result<(), String> {
    let [verkauf, kauf] = neu else {
        return Err(format!("Kernverkauf und Aktienkauf erwartet: {neu:?}"));
    };
    assert_eq!(&verkauf.beleg.isin, eunl);
    assert_eq!(verkauf.beleg.richtung, depot_regelwerk::Richtung::Verkauf);
    assert!(depot_sim::kernanlage::ist_kernauftrag(
        j.stand(),
        verkauf.beleg.nr
    ));
    assert_eq!(&kauf.beleg.isin, telekom);
    assert_eq!(kauf.beleg.richtung, depot_regelwerk::Richtung::Kauf);
    assert_eq!(verkauf.beleg.stueck, 20);
    assert_eq!(kauf.beleg.stueck, 13);
    assert_eq!(kauf.beleg.nach, [verkauf.beleg.nr]);
    Ok(())
}

#[test]
fn papierquote_mit_zwei_stimmen_und_ausfall() -> Result<(), String> {
    struct Stimme {
        eigen: i64,
        zweit: Option<i64>,
        antwort: Option<i64>,
        anfragen: usize,
    }
    impl depot_sim::Berater for Stimme {
        fn quotenantwort(&mut self) -> Option<(i64, String)> {
            self.antwort
                .take()
                .map(|bp| (bp, "Trend | Rückgang".into()))
        }
        fn vorschlagen(
            &mut self,
            _: depot_journal::AufrufErlaubnis,
            lage: &depot_sim::Lage<'_>,
        ) -> Antwort {
            self.antwort = Some(self.eigen);
            self.anfragen = self.anfragen.saturating_add(1);
            Antwort {
                halten: std::collections::BTreeMap::new(),
                prognose: None,
                verwertbar: true,
                einschaetzung: "Liquidität".into(),
                vorschlag: Some(Vorschlag {
                    berater: lage.topf.id().berater(),
                    zielgewichte_bp: std::collections::BTreeMap::new(),
                    erwartung_bp: std::collections::BTreeMap::new(),
                    limit_bp: std::collections::BTreeMap::new(),
                    stopp_bp: std::collections::BTreeMap::new(),
                    begruendung: std::collections::BTreeMap::new(),
                    belege: std::collections::BTreeMap::new(),
                    park: None,
                }),
            }
        }
        fn pruefen(
            &mut self,
            _: depot_journal::AufrufErlaubnis,
            _: &depot_sim::Lage<'_>,
            _: &Vorschlag,
        ) -> Urteil {
            self.antwort = self.zweit;
            self.anfragen = self.anfragen.saturating_add(1);
            Urteil {
                verwertbar: true,
                zustimmung: true,
                begruendung: "Ja".into(),
                abgelehnt: None,
            }
        }
    }
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let isin = vorbedingung(Isin::neu("IE00B4L5Y983"), "EUNL")?;
    belege(&mut j, 5, &[(&isin, "100", "100")])?;
    let liste = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "EUNL".into(),
        art: InstrumentArt::EtfPhysischUcits,
    }]);
    let mut k = konto(&ort, &j)?;
    let mut dachs = Stimme {
        eigen: 9000,
        zweit: None,
        antwort: None,
        anfragen: 0,
    };
    let mut maus = Stimme {
        eigen: 9000,
        zweit: Some(7000),
        antwort: None,
        anfragen: 0,
    };
    let aus = papiertag(
        &mut j,
        tag(5)?,
        &liste,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    assert_eq!((dachs.anfragen, maus.anfragen), (2, 2));
    let orders = j.stand().auftraege();
    assert_eq!(orders.len(), 1);
    let order = orders.first().ok_or("Kernkauf fehlt")?;
    assert_eq!(order.beleg.topf, TopfId::A);
    assert_eq!(order.beleg.stueck, 35);
    assert!(depot_sim::kernanlage::ist_kernauftrag(
        j.stand(),
        order.beleg.nr
    ));
    Ok(())
}

struct QuotenStimme {
    quote: Option<i64>,
    zweit: Option<i64>,
    sap: Option<Isin>,
    antwort: Option<i64>,
    ausfall: bool,
}
impl depot_sim::Berater for QuotenStimme {
    fn quotenantwort(&mut self) -> Option<(i64, String)> {
        self.antwort
            .take()
            .map(|bp| (bp, "Trend | Rückgang".into()))
    }
    fn zweitmeinung_technisch_ausgefallen(&self) -> bool {
        self.ausfall
    }
    fn vorschlagen(
        &mut self,
        _: depot_journal::AufrufErlaubnis,
        lage: &depot_sim::Lage<'_>,
    ) -> Antwort {
        self.antwort = self.quote;
        let mut ziele = std::collections::BTreeMap::new();
        let mut erwartung = std::collections::BTreeMap::new();
        let mut grund = std::collections::BTreeMap::new();
        if let Some(sap) = &self.sap {
            ziele.insert(sap.clone(), 2000);
            erwartung.insert(sap.clone(), Some(500));
            grund.insert(sap.clone(), "Auftrag".into());
        }
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "Satellit".into(),
            vorschlag: Some(Vorschlag {
                berater: lage.topf.id().berater(),
                zielgewichte_bp: ziele,
                erwartung_bp: erwartung,
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                begruendung: grund,
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        }
    }
    fn pruefen(
        &mut self,
        _: depot_journal::AufrufErlaubnis,
        _: &depot_sim::Lage<'_>,
        _: &Vorschlag,
    ) -> Urteil {
        self.antwort = self.zweit;
        Urteil {
            verwertbar: !self.ausfall,
            zustimmung: !self.ausfall,
            begruendung: "Aus".into(),
            abgelehnt: None,
        }
    }
}

/// Dachs zu #905: Fällt die Zweitmeinung technisch aus, gilt die halbe Positionsgröße
/// (Otter 14.11.2026). Eine gültige EUNL-Quote darf daran nichts ändern.
#[test]
fn ersatzkauf_bleibt_halb_auch_mit_papierquote() -> Result<(), String> {
    let eunl = vorbedingung(Isin::neu("IE00B4L5Y983"), "EUNL")?;
    let sap = sap()?;
    let liste = Universum::neu(vec![
        Instrument {
            isin: eunl.clone(),
            name: "EUNL".into(),
            art: InstrumentArt::EtfPhysischUcits,
        },
        Instrument {
            isin: sap.clone(),
            name: "SAP".into(),
            art: InstrumentArt::Aktie,
        },
    ]);
    let mut stueck = Vec::new();
    for quote in [None, Some(3000)] {
        let ort = Ort::neu()?;
        let mut j = ort.oeffnen()?;
        belege(&mut j, 5, &[(&eunl, "100", "100"), (&sap, "230", "231")])?;
        let mut k = konto(&ort, &j)?;
        let mut dachs = QuotenStimme {
            quote,
            zweit: None,
            sap: Some(sap.clone()),
            antwort: None,
            ausfall: false,
        };
        let mut maus = QuotenStimme {
            quote: None,
            zweit: None,
            sap: None,
            antwort: None,
            ausfall: true,
        };
        let aus = papiertag(
            &mut j,
            tag(5)?,
            &liste,
            &start()?,
            &mut dachs,
            &mut maus,
            &mut k,
        );
        assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
        let n: u64 = j
            .stand()
            .auftraege()
            .iter()
            .filter(|a| a.beleg.topf == TopfId::A && a.beleg.isin == sap)
            .map(|a| a.beleg.stueck)
            .sum();
        stueck.push(n);
    }
    let [ohne, mit] = stueck.as_slice() else {
        return Err(format!("{stueck:?}"));
    };
    assert_eq!(*ohne, 2, "{stueck:?}");
    assert_eq!(ohne, mit, "ohne / mit Quote");
    Ok(())
}

/// Leitmaus #2600: Gefragt, aber ohne gültige Erstquote, bleibt der Bestand. Das gilt auch,
/// wenn es noch nie eine gültige Quote gab. Kein Rückfall auf die alte 30-%-Kernlogik.
#[test]
fn fehlende_erstquote_haelt_bestand_auch_beim_erststart() -> Result<(), String> {
    let eunl = vorbedingung(Isin::neu("IE00B4L5Y983"), "EUNL")?;
    let liste = Universum::neu(vec![Instrument {
        isin: eunl.clone(),
        name: "EUNL".into(),
        art: InstrumentArt::EtfPhysischUcits,
    }]);
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    belege(&mut j, 5, &[(&eunl, "100", "100")])?;
    let mut k = konto(&ort, &j)?;
    let stimme = |quote| QuotenStimme {
        quote,
        zweit: None,
        sap: None,
        antwort: None,
        ausfall: false,
    };
    // Topf A ungültig (10001 bp), Topf B ohne Quote.
    let (mut dachs, mut maus) = (stimme(Some(10_001)), stimme(None));
    let aus = papiertag(
        &mut j,
        tag(5)?,
        &liste,
        &start()?,
        &mut dachs,
        &mut maus,
        &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    assert!(
        j.stand().auftraege().is_empty(),
        "{:?}",
        j.stand().auftraege()
    );
    let pausen = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(_, w, _)| w == "EUNL-Pause")
        .count();
    assert_eq!(pausen, 2);
    Ok(())
}

#[test]
fn weltprognose_am_montagmorgen_behaelt_freitagskurs_und_entscheidungsdatum() -> Result<(), String>
{
    use depot_journal::{Prognoserichtung, Weltprognose};
    let ort = Ort::neu()?;
    let montag = tag(9)?;
    let mut j = ort.oeffnen()?;
    let abruf = some(Zeitpunkt::frankfurt(montag, 7, 30, 0), "Morgen")?;
    belege_morgen(&mut j, 6, abruf)?;
    let meldung = NachrichtBeleg::neu(
        "rss-test",
        abruf,
        b"Testdaten",
        abruf,
        "SAP meldet neue Aufträge",
    )?;
    vorbedingung(j.belege_nachricht(&meldung), "Nachricht")?;
    let mut k = konto(&ort, &j)?;
    let mut dachs = Drehbuch::default();
    dachs.antworten.insert(
        montag,
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: Some(Weltprognose {
                isin: sap()?,
                richtung: Prognoserichtung::Steigt,
                handelstage: 1,
                ereignis_nr: 1,
                begruendung: "Wachsende Nachfrage".into(),
                widerlegung: "Stornierungen nehmen zu".into(),
            }),
            verwertbar: true,
            einschaetzung: "Auftragslage prüfen".into(),
            vorschlag: None,
        },
    );
    vorbedingung(
        papiertag(
            &mut j,
            montag,
            &universum()?,
            &start()?,
            &mut dachs,
            &mut Stumm,
            &mut k,
        ),
        "Morgenlauf",
    )?;
    drop(j);
    let j = ort.oeffnen()?;
    let [beleg] = j.stand().weltprognosen() else {
        return Err(format!(
            "Genau eine Weltprognose erwartet. {:?}",
            j.stand()
                .begruendungen()
                .iter()
                .filter(|(_, _, text)| text.contains("Prognose verworfen"))
                .collect::<Vec<_>>()
        ));
    };
    assert_eq!(beleg.datum, montag);
    assert_eq!(
        beleg.ausgangskurs,
        some(Preis::aus_cent(Cent(23_010)), "Freitag")?
    );
    assert!(beleg.ereignis.contains("neue Aufträge"));
    let erwartet = format!(
        "v1 Dachs {} {} {abruf}",
        beleg.prognose.isin, beleg.prognose.ereignis_nr
    );
    assert!(
        j.stand()
            .begruendungen()
            .iter()
            .any(|(tag, wer, text)| *tag == montag
                && wer == "Weltprognosezeit"
                && text == &erwartet)
    );
    assert!(j.stand().offene_auftraege().next().is_none());
    assert_eq!(
        depot_journal::aufloesung::zieltag(&beleg.prognose.isin, beleg.datum, 1),
        Some(tag(10)?)
    );
    Ok(())
}

fn jahreskurse(
    j: &mut Journal,
    liste: &Universum,
    abruf: Zeitpunkt,
    xetra: Datum,
    nyse: Datum,
) -> Result<(), String> {
    use depot_kern::Boerse;
    for wert in liste.instrumente() {
        let isin = &wert.isin;
        let b = some(depot_kern::liste::boerse_von(isin), "Börse")?;
        let (quelle, bezug) = match b {
            Boerse::Xetra => ("alphavantage", xetra),
            Boerse::Nyse => ("tiingo", nyse),
        };
        for datum in [some(b.bezugstag(bezug), "Vergleich")?, bezug] {
            let zeit = some(b.schluss(datum), "Schluss")?;
            let kurs = vorbedingung(
                Kurs::neu(Cent(23_010), "EUR", datum, zeit, Herkunft::Quelle),
                "Kurs",
            )?;
            let beleg = vorbedingung(
                KursBeleg::neu(quelle, abruf, b"Jahresprobe", isin.clone(), kurs),
                "Beleg",
            )?;
            vorbedingung(j.belege_kurs(&beleg), "Kurs speichern")?;
        }
    }
    Ok(())
}

#[test]
fn erster_montag_2027_nutzt_je_boerse_den_letzten_schluss() -> Result<(), String> {
    use depot_kern::Boerse;
    let ort = Ort::neu()?;
    let sap = sap()?;
    let jpm = vorbedingung(Isin::neu("US46625H1005"), "JPM")?;
    let mut werte = universum()?.instrumente().to_vec();
    werte.push(Instrument {
        isin: jpm.clone(),
        name: "JPM".into(),
        art: InstrumentArt::Aktie,
    });
    let liste = Universum::neu(werte);
    let montag = some(Datum::lies("2027-01-04"), "Montag")?;
    let mittwoch = some(Datum::lies("2026-12-30"), "Xetra")?;
    let silvester = some(Datum::lies("2026-12-31"), "NYSE")?;
    let mut j = ort.oeffnen()?;
    let mut k = konto(&ort, &j)?;
    let stumm = |j: &mut Journal, k: &mut Papierdatei, tag| {
        vorbedingung(
            papiertag(j, tag, &liste, &start()?, &mut Stumm, &mut Stumm, k),
            "Papiertag",
        )
    };
    for tag in [silvester, montag] {
        let abruf = some(Zeitpunkt::frankfurt(tag, 7, 30, 0), "Morgen")?;
        jahreskurse(
            &mut j,
            &liste,
            abruf,
            mittwoch,
            if tag == montag { silvester } else { mittwoch },
        )?;
        let (mut dachs, mut maus) = if tag == montag {
            kaeufer(tag, &sap)
        } else {
            (Drehbuch::default(), Drehbuch::default())
        };
        let aus = vorbedingung(
            papiertag(
                &mut j,
                tag,
                &liste,
                &start()?,
                &mut dachs,
                &mut maus,
                &mut k,
            ),
            "Papiertag",
        )?;
        assert!(matches!(aus, Ausgang::Abgeschlossen { datum, .. } if datum == tag));
        if tag == montag {
            assert!(dachs.aufrufe > 0 && maus.aufrufe > 0);
        }
        drop((j, k));
        j = ort.oeffnen()?;
        k = konto(&ort, &j)?;
    }
    let replay = vorbedingung(
        depot_sim::papiertag_wiederabspielen(j.stand(), &liste, montag),
        "Wiederholung",
    )?;
    assert_eq!(
        replay.kurse.eintrag(&sap).map(Kurs::handelstag),
        Some(mittwoch)
    );
    assert_eq!(
        replay.kurse.eintrag(&jpm).map(Kurs::handelstag),
        Some(silvester)
    );
    let order = some(j.stand().offene_auftraege().next(), "Montagsorder")?;
    let nr = order.beleg.nr;
    assert_eq!(order.versand, Zeitpunkt::frankfurt(montag, 7, 30, 0));
    assert_eq!(order.frist, Boerse::Xetra.schluss(montag));
    assert!(order.ausfuehrungen.is_empty());
    let erneut = stumm(&mut j, &mut k, montag)?;
    assert_eq!(erneut, Ausgang::SchonAbgeschlossen(montag));
    assert_eq!(j.stand().offene_auftraege().count(), 1);
    let dienstag = some(Datum::lies("2027-01-05"), "Dienstag")?;
    let abruf = some(Zeitpunkt::frankfurt(dienstag, 7, 30, 0), "Folgetag")?;
    jahreskurse(&mut j, &liste, abruf, montag, montag)?;
    stumm(&mut j, &mut k, dienstag)?;
    let order = some(j.stand().auftrag(nr), "Erledigte Order")?;
    assert_eq!(order.ausfuehrungen.len(), 1);
    assert_eq!(
        order.ausfuehrungen.first().and_then(|a| a.kurszeit),
        Boerse::Xetra.schluss(montag)
    );
    assert!(vorbedingung(j.gleiche_ab(&k), "Abgleich")?.is_empty());
    Ok(())
}

#[test]
fn satelliten_f1_erhoehung() -> Result<(), String> {
    satellitenprobe(Some(9500), 3000, false, false, 0, 4)
}

#[test]
fn satelliten_f2_pause() -> Result<(), String> {
    satellitenprobe(None, 3000, false, false, 0, 4)
}

#[test]
fn satelliten_f3_kleine_senkung() -> Result<(), String> {
    satellitenprobe(Some(8000), 3000, false, false, 0, 4)
}

#[test]
fn satelliten_ersatz_nach_kuerzung() -> Result<(), String> {
    satellitenprobe(Some(6000), 3000, false, true, 0, 2)
}

#[test]
fn satelliten_verkauf_nur_bis_zur_wahl() -> Result<(), String> {
    satellitenprobe(Some(6000), 4000, false, false, 15, 19)?;
    satellitenprobe(Some(6000), 5000, false, false, 15, 19)
}

#[test]
fn satelliten_fuenf_tage_sperre() -> Result<(), String> {
    satellitenprobe(Some(6000), 3000, true, false, 0, 4)
}

#[test]
fn satelliten_passend_ohne_kuerzung() -> Result<(), String> {
    satellitenprobe(None, 800, false, false, 0, 4)
}

fn satellitenprobe(
    quote: Option<i64>,
    ziel: i64,
    sperre: bool,
    ausfall: bool,
    verkauf: u64,
    kauf: u64,
) -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.oeffnen()?;
    let eunl = vorbedingung(Isin::neu("IE00B4L5Y983"), "EUNL")?;
    let sap = sap()?;
    let liste = Universum::neu(vec![
        Instrument {
            isin: eunl.clone(),
            name: "EUNL".into(),
            art: InstrumentArt::EtfPhysischUcits,
        },
        Instrument {
            isin: sap.clone(),
            name: "SAP".into(),
            art: InstrumentArt::Aktie,
        },
    ]);
    let mut topf_a = vorbedingung(Topf::neu(TopfId::A, Cent(50_000)), "Topf A")?;
    topf_a.setze_bestand(eunl.clone(), 45);
    let topf_b = vorbedingung(Topf::neu(TopfId::B, Cent(500_000)), "Topf B")?;
    let toepfe = if sperre {
        start()?
    } else {
        vec![topf_a, topf_b]
    };
    let mut k = Papierdatei::oeffnen(&ort.konto, false, &toepfe)?;
    let preise = [(&eunl, "100", "100"), (&sap, "100", "100")];
    belege(&mut j, 5, &preise)?;
    let datum = if sperre {
        let stimme = || QuotenStimme {
            quote: Some(9000),
            zweit: Some(9000),
            ..kernstimme()
        };
        vorbedingung(
            papiertag(
                &mut j,
                tag(5)?,
                &liste,
                &toepfe,
                &mut stimme(),
                &mut stimme(),
                &mut k,
            ),
            "Aufbau",
        )?;
        belege(&mut j, 6, &preise)?;
        kernkauf_ausfuehren(&mut j, &liste, &toepfe, &mut k)?;
        belege(&mut j, 9, &preise)?;
        tag(9)?
    } else {
        tag(5)?
    };
    let vorher = j.stand().auftraege().len();
    let (mut buch, _) = kaeufer(datum, &sap);
    let vorschlag = some(
        buch.antworten
            .get_mut(&datum)
            .and_then(|a| a.vorschlag.as_mut()),
        "Aktienvorschlag",
    )?;
    vorschlag.zielgewichte_bp.insert(sap.clone(), ziel);
    vorschlag.erwartung_bp.insert(sap.clone(), Some(500));
    let mut dachs = Kernwahl(buch, quote);
    let mut maus = QuotenStimme {
        quote: None,
        zweit: quote,
        ausfall,
        ..kernstimme()
    };
    let aus = papiertag(
        &mut j, datum, &liste, &toepfe, &mut dachs, &mut maus, &mut k,
    );
    assert!(matches!(aus, Ok(Ausgang::Abgeschlossen { .. })), "{aus:?}");
    let orders = some(j.stand().auftraege().get(vorher..), "Neue Aufträge")?;
    let menge = |isin: &Isin| {
        orders
            .iter()
            .filter(|a| &a.beleg.isin == isin)
            .map(|a| a.beleg.stueck)
            .sum::<u64>()
    };
    assert_eq!(menge(&eunl), verkauf, "{orders:?}");
    assert_eq!(menge(&sap), kauf, "{orders:?}");
    let gekuerzt = j
        .stand()
        .begruendungen()
        .iter()
        .any(|(_, _, t)| t.contains("Satelliten auf"));
    assert_eq!(gekuerzt, ziel > if verkauf == 0 { 1000 } else { 4000 });
    if verkauf > 0 {
        // Nach Versand und vor Ausführung beide Dateien neu öffnen.
        assert_eq!(orders.len(), 2);
        drop(k);
        drop(j);
        let mut j = ort.oeffnen()?;
        let mut k = Papierdatei::oeffnen(&ort.konto, true, &toepfe)?;
        belege(&mut j, 6, &preise)?;
        kernkauf_ausfuehren(&mut j, &liste, &toepfe, &mut k)?;
    }
    Ok(())
}
