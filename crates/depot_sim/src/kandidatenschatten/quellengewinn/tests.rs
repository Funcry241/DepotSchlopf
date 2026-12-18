use super::*;
use depot_kern::{Boerse, Preis};

fn tag(i: i64) -> Result<Datum, &'static str> {
    Datum::neu(2026, 6, 1)
        .and_then(|d| d.plus_tage(i))
        .ok_or("Tag")
}

fn reihe(gewinne: &[i64], parallel: bool) -> Result<Bilanz, &'static str> {
    let mut r = Reihe::default();
    for (i, &betrag) in gewinne.iter().enumerate() {
        let bis = tag(i64::try_from(i).map_err(|_| "Nummer")?)?;
        r.faelle.push(Fall {
            von: if parallel { tag(0)? } else { bis },
            bis,
            einstand: Cent(10_000),
            netto: Cent(betrag),
            ki: Cent(7),
        });
    }
    r.abschliessen(tag(5)?, tag(0)?).ok_or("Berechnung")
}

#[test]
fn rang_braucht_getrennte_probe_und_gleiche_richtung() -> Result<(), &'static str> {
    let plus = reihe(&[100; 8], false)?;
    assert_eq!(plus.gesamt.netto, Cent(800));
    assert_eq!(plus.kurz.netto, Cent(300));
    assert_eq!(plus.ki, Cent(56));
    assert_eq!(plus.gewicht_bp, 38);
    assert_eq!(reihe(&[-100; 8], false)?.gewicht_bp, -38);
    assert_eq!(reihe(&[100; 7], false)?.gewicht_bp, 0);
    assert_eq!(reihe(&[100; 9], true)?.gewicht_bp, 0);
    // Ein großer Treffer verdeckt sieben Verluste. Auch eine hohe Trefferquote
    // mit einem einzigen großen Verlust ist kein positiver Gewinnbeleg.
    for werte in [
        [-1, -1, -1, -1, 900, -1, -1, -1],
        [4, 4, 4, 4, 4, 4, 4, -100],
        [50, 50, 50, 50, 50, 100, -5, -5],
        [-30, -30, -30, -30, -30, 10, 10, 10],
        [0; 8],
    ] {
        assert_eq!(reihe(&werte, false)?.gewicht_bp, 0);
    }
    Ok(())
}

#[test]
fn starke_quelle_verliert_bei_alter_oder_luecke_ihren_vorsprung() -> Result<(), &'static str> {
    let mut r = Reihe::default();
    for i in 0..10 {
        r.faelle.push(Fall {
            von: tag(i)?,
            bis: tag(i)?,
            einstand: Cent(5_000),
            netto: Cent(100),
            ki: Cent(2),
        });
    }
    let b = r.abschliessen(tag(10)?, tag(2)?).ok_or("Bilanz")?;
    assert_eq!(b.gesamt.faelle, 10);
    assert_eq!(b.lang.faelle, 8);
    assert_eq!(b.kurz.faelle, 0);
    assert_eq!(b.gewicht_bp, 0);
    let mut luecke = Reihe::default();
    luecke.luecken_ende.push(None);
    for i in 0..10 {
        luecke.faelle.push(Fall {
            von: tag(i)?,
            bis: tag(i)?,
            einstand: Cent(5_000),
            netto: Cent(100),
            ki: Cent(2),
        });
    }
    for (ende, aktiv) in [(1, 0), (2, 1)] {
        let r = Reihe {
            faelle: luecke.faelle.clone(),
            luecken_ende: vec![Some(tag(ende)?)],
            ..Reihe::default()
        };
        let b = r.abschliessen(tag(5)?, tag(2)?).ok_or("Altfall")?;
        assert_eq!((b.luecken, b.luecken_aktiv), (1, aktiv));
        assert_eq!(b.gewicht_bp > 0, aktiv == 0);
    }
    assert_eq!(
        luecke
            .abschliessen(tag(5)?, tag(0)?)
            .ok_or("Lücke")?
            .gewicht_bp,
        0
    );
    Ok(())
}

#[test]
fn centgenaue_aufteilung_auch_bei_verlusten() {
    for betrag in [i64::MIN, -501, -1, 0, 1, 501, i64::MAX] {
        for n in 1..=15 {
            let summe = (0..n).try_fold(Cent::NULL, |s, i| {
                s.checked_add(anteil(Cent(betrag), i, n)?)
            });
            assert_eq!(summe, Some(Cent(betrag)));
        }
    }
    assert_eq!(anteil(Cent(3), 0, 0), None);
}

fn order(nr: u64, richtung: Richtung) -> Result<AuftragsBeleg, &'static str> {
    Ok(AuftragsBeleg {
        nr,
        topf: TopfId::A,
        isin: Isin::neu("DE0007164600").map_err(|_| "ISIN")?,
        richtung,
        stueck: 5,
        limit: Cent(10_000),
        anlass: Anlass::Umschichtung,
        stopp_bp: None,
        nach: vec![],
    })
}

fn fuellung(i: i64, stueck: u64, kurs: i64) -> Result<Ausfuehrung, &'static str> {
    Ok(Ausfuehrung {
        stueck,
        kurs: Cent(kurs),
        gebuehr: Cent(100),
        kurszeit: Boerse::Xetra.schluss(tag(i)?),
    })
}

fn markt() -> Markt<'static> {
    Markt {
        kurse: BTreeMap::new(),
        wechsel: BTreeMap::new(),
        grenzen: Grenzen::standard(),
    }
}

#[test]
fn teilverkaeufe_erst_bei_glattstellung_und_ki_nur_einmal() -> Result<(), &'static str> {
    let kauf = order(1, Richtung::Kauf)?;
    let verkauf = order(2, Richtung::Verkauf)?;
    let mut p = Position::neu(1, Boerse::Xetra.schluss(tag(0)?).ok_or("Start")?);
    let kosten = BTreeMap::from([(1, Some(Cent(11))), (2, Some(Cent(6)))]);
    p.buche(&kauf, &fuellung(0, 5, 10_000)?, &kosten)
        .ok_or("Kauf")?;
    p.buche(&verkauf, &fuellung(1, 2, 10_100)?, &kosten)
        .ok_or("Teil")?;
    let q = BTreeSet::from(["a".into(), "b".into()]);
    let mut offen = BTreeMap::new();
    markt()
        .zuweisen(&mut offen, &kauf.isin, &p, &q)
        .ok_or("Offen")?;
    assert!(
        offen
            .values()
            .all(|r| r.faelle.is_empty() && r.bilanz.offen == 1)
    );
    p.buche(&verkauf, &fuellung(2, 3, 10_100)?, &kosten)
        .ok_or("Ende")?;
    let mut aus = BTreeMap::new();
    markt()
        .zuweisen(&mut aus, &kauf.isin, &p, &q)
        .ok_or("Ende")?;
    let faelle: Vec<_> = aus.values().flat_map(|r| &r.faelle).collect();
    assert_eq!(faelle.len(), 2);
    // +500 Cent Kursdifferenz minus 300 Handelsgebühr minus 17 KI-Kosten.
    assert_eq!(
        faelle.iter().map(|f| f.netto).collect::<Vec<_>>(),
        [Cent(92), Cent(91)]
    );
    assert_eq!(
        faelle.iter().map(|f| f.ki).collect::<Vec<_>>(),
        [Cent(9), Cent(8)]
    );
    Ok(())
}

#[test]
fn offene_kosten_oder_zukauf_geben_keinen_lernerfolg() -> Result<(), &'static str> {
    let kauf = order(1, Richtung::Kauf)?;
    for zweite in [true, false] {
        let mut p = Position::neu(1, Boerse::Xetra.schluss(tag(0)?).ok_or("Start")?);
        let k = BTreeMap::from([
            (1, zweite.then_some(Cent(10))),
            (2, Some(Cent(5))),
            (3, Some(Cent(4))),
        ]);
        p.buche(&kauf, &fuellung(0, 1, 1000)?, &k).ok_or("Kauf")?;
        if zweite {
            p.buche(&order(2, Richtung::Kauf)?, &fuellung(1, 1, 1000)?, &k)
                .ok_or("Zukauf")?;
        }
        p.buche(
            &order(3, Richtung::Verkauf)?,
            &fuellung(2, p.bestand.stueck, 2000)?,
            &k,
        )
        .ok_or("Verkauf")?;
        let mut aus = BTreeMap::new();
        markt()
            .zuweisen(
                &mut aus,
                &kauf.isin,
                &p,
                &BTreeSet::from(["probe".to_owned()]),
            )
            .ok_or("Zuweisung")?;
        let tag_ende = tag(2)?;
        assert!(
            aus.get("probe")
                .is_some_and(|r| r.faelle.is_empty() && r.luecken_ende == [Some(tag_ende)])
        );
    }
    Ok(())
}

#[test]
fn modell_zieht_spread_und_gebuehren_ab_ohne_die_bilanz_zu_aendern() -> Result<(), &'static str> {
    let kauf = order(1, Richtung::Kauf)?;
    let mut p = Position::neu(1, Boerse::Xetra.schluss(tag(0)?).ok_or("Start")?);
    p.buche(
        &kauf,
        &fuellung(0, 5, 10_000)?,
        &BTreeMap::from([(1, Some(Cent(7)))]),
    )
    .ok_or("Kauf")?;
    let isin = &kauf.isin;
    let preis = Preis::aus_cent(Cent(10_000)).ok_or("Kurs")?;
    let mut m = Markt {
        kurse: BTreeMap::from([((isin, tag(1)?), (p.von, preis))]),
        wechsel: BTreeMap::new(),
        grenzen: Grenzen::standard(),
    };
    assert!(m.modell(isin, &p, 1).is_some_and(|c| c < Cent(-257)));
    assert_eq!(m.modell(isin, &p, 5), None);
    assert_eq!(m.modell(isin, &p, 20), None);
    m.wechsel.insert(isin.clone(), BTreeSet::from([tag(1)?]));
    assert_eq!(m.modell(isin, &p, 1), None);
    Ok(())
}

#[test]
fn rang_bleibt_beim_neustart_gebunden_und_laesst_warnungen_am_platz() -> Result<(), String> {
    let b = Bericht {
        quellen: BTreeMap::from([
            ("hilfreich".into(), reihe(&[100; 8], false)?),
            ("schwach".into(), reihe(&[-100; 8], false)?),
        ]),
        ohne_zuordnung: 3,
    };
    let text = b.text();
    assert_eq!(Bericht::lies(&text), Some(b));
    let b = Bericht::lies(&text).ok_or("Lesen")?;
    assert_eq!(Bericht::lies("v2 0 | q"), None);
    assert_eq!(Bericht::lies(&format!("{text} | hilfreich")), None);
    let zeit = Boerse::Xetra.schluss(tag(0)?).ok_or("Zeit")?;
    let belege = [
        ("schwach", "SAP meldet Gewinn"),
        ("schwach", "Guardian of the Amazon"),
        ("neutral", "SAP hebt Prognose"),
        ("neutral", "EZB warnt vor Inflation"),
        ("hilfreich", "SAP verliert Umsatz"),
        ("neutral", "Allianz meldet Gewinn"),
    ]
    .map(|(q, t)| NachrichtBeleg::neu(q, zeit, b"Probe", zeit, t))
    .into_iter()
    .collect::<Result<Vec<_>, _>>()?;
    let mut liste: Vec<_> = belege.iter().collect();
    let bestand = BTreeSet::from([Isin::neu("DE0007164600").map_err(|_| "ISIN")?]);
    ordne(&mut liste, &bestand, &beobachtungsliste()?, &b);
    assert_eq!(
        liste.iter().map(|n| n.text()).collect::<Vec<_>>(),
        [
            "SAP verliert Umsatz",
            "Guardian of the Amazon",
            "SAP hebt Prognose",
            "EZB warnt vor Inflation",
            "SAP meldet Gewinn",
            "Allianz meldet Gewinn"
        ]
    );
    Ok(())
}

#[test]
fn ohne_quelle_rechnet_jeden_kauf_einmal_und_behaelt_die_beratung() -> Result<(), &'static str> {
    use super::votum::Wahl::{Bar, Gleich};
    let mut probe = Gegenprobe::default();
    let mut fall = Fall {
        von: tag(1)?,
        bis: tag(3)?,
        einstand: Cent(10_000),
        netto: Cent(-205),
        ki: Cent(5),
    };
    let kurz = tag(5)?;
    let lang = tag(2)?;
    // Ein Verzicht erspart den Handelsverlust, nicht die KI-Ausgabe.
    probe
        .buche(
            fall,
            &BTreeSet::from(["a".into()]),
            &BTreeMap::new(),
            kurz,
            lang,
        )
        .ok_or("Alt")?;
    fall.bis = tag(6)?;
    fall.netto = Cent(399);
    fall.ki = Cent(11);
    probe
        .buche(
            fall,
            &BTreeSet::from(["a".into(), "b".into()]),
            &BTreeMap::from([("a".into(), Bar), ("b".into(), Gleich)]),
            kurz,
            lang,
        )
        .ok_or("Gemeinsam")?;
    fall.bis = tag(0)?;
    fall.von = tag(0)?;
    fall.netto = Cent(33);
    probe
        .buche(
            fall,
            &BTreeSet::from(["b".into()]),
            &BTreeMap::new(),
            kurz,
            lang,
        )
        .ok_or("Früher")?;
    let [aktuell, weit, gesamt] = probe.referenz;
    assert_eq!((aktuell.faelle, weit.faelle, gesamt.faelle), (1, 2, 3));
    assert_eq!(
        (aktuell.mit, weit.mit, gesamt.mit),
        (Cent(399), Cent(194), Cent(227))
    );
    let [a, a_lang, _] = probe.quellen.get("a").ok_or("A")?;
    let [b, _, b_gesamt] = probe.quellen.get("b").ok_or("B")?;
    assert_eq!(a.regel.beitrag(), Some(Cent::NULL));
    assert_eq!(b.regel.beitrag(), Some(Cent::NULL));
    assert_eq!(a_lang.regel.beitrag(), Some(Cent(-200)));
    assert_eq!(a_lang.regel.ohne, Cent(394));
    assert_eq!(a_lang.vorab.faelle, 1);
    assert_eq!(
        (a.vorab.mit, a.vorab.ohne, a.vorab.beitrag()),
        (Cent(399), Cent(-11), Some(Cent(410)))
    );
    assert_eq!(b.vorab.beitrag(), Some(Cent::NULL));
    assert_eq!(b_gesamt.regel.beitrag(), Some(Cent(44)));
    assert_eq!(b_gesamt.vorab.faelle, 1);
    Ok(())
}

#[test]
fn ohne_quelle_keine_erfundene_null_bei_fehlern() -> Result<(), &'static str> {
    use super::vergleich::Paar;
    assert_eq!(Paar::default().beitrag(), None);
    let p = Paar {
        faelle: 1,
        bar: 1,
        mit: Cent(i64::MAX),
        ohne: Cent(-1),
    };
    assert_eq!(p.beitrag(), None);
    let mut gegenprobe = Gegenprobe::default();
    let f = Fall {
        von: tag(0)?,
        bis: tag(0)?,
        einstand: Cent(50),
        netto: Cent(i64::MIN),
        ki: Cent::NULL,
    };
    let q = BTreeSet::from(["a".to_owned()]);
    gegenprobe
        .buche(f, &q, &BTreeMap::new(), tag(0)?, tag(0)?)
        .ok_or("Fall")?;
    assert!(
        gegenprobe
            .buche(f, &q, &BTreeMap::new(), tag(0)?, tag(0)?)
            .is_none()
    );
    Ok(())
}
