use super::*;
use depot_kern::Preis;

fn reihe() -> Result<(Kauf, Isin, Belege, Datum), String> {
    let tag = Datum::neu(2026, 11, 2).ok_or("Tag")?;
    let kauf = Kauf {
        ab: Zeitpunkt::frankfurt(tag, 10, 0, 0).ok_or("Zeit")?,
        tag,
        id: Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?,
        stueck: 10,
        einsatz: Cent(100_200),
    };
    let etf = Isin::neu("IE00B4L5Y983").map_err(|e| format!("{e:?}"))?;
    let mut markt = Belege::default();
    for n in 0..=60 {
        let t = zieltag(&kauf.id, tag, n).ok_or("Handelstag")?;
        for (id, preis) in [
            (&kauf.id, if n < 5 { 10_000 } else { 11_000 }),
            (&etf, 10_000),
        ] {
            markt.preise.insert(
                (t, id.clone()),
                Preis::aus_cent(Cent(preis)).ok_or("Preis")?,
            );
        }
    }
    let ende = zieltag(&kauf.id, tag, 20).ok_or("Ende")?;
    Ok((kauf, etf, markt, ende))
}

#[test]
fn anstieg_vor_dem_spaetkauf_und_gleicher_verkauf() -> Result<(), String> {
    let (k, etf, b, ende) = reihe()?;
    // 10 × 109,94 abzüglich 1,50 Gebühr und 1.002,00 Einsatz.
    assert_eq!(
        ertrag(&b, &k.id, k.tag, ende, k.einsatz, Some(10)),
        Some(Cent(9590))
    );
    let spaet = zieltag(&k.id, k.tag, 5).ok_or("Tag")?;
    // Später passen noch neun Stück. Je 12 Cent Spread und zwei Gebühren.
    assert_eq!(
        ertrag(&b, &k.id, spaet, ende, k.einsatz, None),
        Some(Cent(-408))
    );
    let mut g = Gruppe::default();
    g.erfasse(&k, &b, ende, &etf, Some(&k.id), Some(Cent(101)));
    assert_eq!(g.zeit.daten(20), Some((99700, None)));
    assert_eq!(g.etf.daten(20), Some((98600, None)));
    assert_eq!(g.rang.daten(20), Some((-1100, None)));
    Ok(())
}

#[test]
fn fehlende_belege_und_keine_ersatzwerte() -> Result<(), String> {
    let (k, etf, mut b, ende) = reihe()?;
    let mut g = Gruppe::default();
    g.erfasse(&k, &b, ende, &etf, None, None);
    assert!(g.etf.0.is_empty() && g.rang.0.is_empty());
    assert!(g.zeit.daten(20).is_some());
    let tag = zieltag(&k.id, k.tag, 9).ok_or("Tag")?;
    b.preise.remove(&(tag, k.id.clone()));
    let mut l = Gruppe::default();
    l.erfasse(&k, &b, ende, &etf, Some(&etf), Some(Cent::NULL));
    assert!(l.etf.0.is_empty() && l.rang.0.is_empty() && l.zeit.0.is_empty());
    Ok(())
}

#[test]
fn kein_spaetkauf_am_ausstieg_keine_nachtraegliche_auswahl() -> Result<(), String> {
    let (mut k, etf, b, _) = reihe()?;
    let ende = zieltag(&k.id, k.tag, 5).ok_or("Ende")?;
    let mut g = Gruppe::default();
    g.erfasse(&k, &b, ende, &etf, None, Some(Cent::NULL));
    assert!(g.zeit.0.is_empty() && g.rang.0.is_empty());
    assert!(g.etf.daten(5).is_some());
    k.ab = Zeitpunkt::frankfurt(k.tag, 22, 0, 0).ok_or("Zeit")?;
    let mut h = Gruppe::default();
    h.erfasse(&k, &b, ende, &etf, Some(&k.id), Some(Cent::NULL));
    assert!(h.etf.0.is_empty() && h.rang.0.is_empty());
    Ok(())
}

#[test]
fn tageskosten_nur_einmal() {
    assert_eq!(
        [0, 1, 2].map(|i| anteil(Cent(101), 3, i)),
        [Some(Cent(34)), Some(Cent(34)), Some(Cent(33))]
    );
    assert_eq!(anteil(Cent(100), 0, 0), None);
}

#[test]
fn sechzig_tage_und_centgenauer_beleg() -> Result<(), String> {
    let (k, etf, b, _) = reihe()?;
    let ende = zieltag(&k.id, k.tag, 60).ok_or("Tag")?;
    let mut g = Gruppe::default();
    g.erfasse(&k, &b, ende, &etf, None, Some(Cent::NULL));
    assert_eq!(vergleich(&g.zeit, 2), "9,97 % · 1 von 2 · Einstiegstage 1");
    assert_eq!(vergleich(&g.rang, 2), "offen (0 von 2)");
    assert_eq!(
        ertrag(&b, &k.id, k.tag, ende, Cent(100_201), Some(10)),
        None
    );
    Ok(())
}

#[test]
fn unklarer_kauf_bewahrt_den_anderen_und_seinen_kostenanteil() -> Result<(), String> {
    use depot_kern::liste::{als_universum, beobachtungsliste};
    let (kauf, etf, b, ende) = reihe()?;
    let u = als_universum(&beobachtungsliste().map_err(|_| "Liste")?);
    let mut proben = Proben::default();
    let mut tafel = super::super::Tafel::default();
    let mut zeilen = |proben: &Proben| {
        proben.zeilen(
            &Stand::default(),
            (kauf.tag, ende),
            &b,
            &u,
            &etf,
            &mut tafel,
        )
    };
    proben.merke(kauf.tag, kauf.ab, kauf.tag, &etf, None);
    assert_eq!(
        zeilen(&proben),
        ["Auswahl und Einstieg · nicht zuordenbare R2-Käufe · 1"]
    );
    let beleg = Steuerbeleg::Kauf(kauf.tag, kauf.id.clone(), 10, Cent(100_050), Cent(150));
    proben.merke(kauf.tag, kauf.ab, kauf.tag, &kauf.id, Some(&beleg));
    let bericht = zeilen(&proben);
    let [wahl, zeit, ..] = tafel.zeilen();
    assert_eq!((wahl.faelle, zeit.faelle), (1, 1));
    assert_eq!(zeit.ergebnis, "+9,97 %");
    assert!(
        bericht
            .iter()
            .any(|s| s.contains("nicht zuordenbare R2-Käufe · 1"))
    );
    assert!(
        bericht
            .iter()
            .any(|s| s.starts_with("20 Börsentage") && s.contains("1 von 1"))
    );
    let gruppe = proben.tage.get(&kauf.tag).ok_or("Tag")?;
    let nr = gruppe.iter().position(Option::is_some).ok_or("Kauf")?;
    assert_eq!(anteil(Cent(101), gruppe.len(), nr), Some(Cent(50)));
    Ok(())
}

#[test]
fn b2_kursrueckgang_beguenstigt_spaetkauf_unabhaengig_von_ki_kosten() -> Result<(), String> {
    let (k, etf, mut b, ende) = reihe()?;
    let spaet = zieltag(&k.id, k.tag, 5).ok_or("Tag")?;
    for ((tag, id), preis) in &mut b.preise {
        if id == &k.id && *tag >= spaet {
            *preis = Preis::aus_cent(Cent(9000)).ok_or("Preis")?;
        }
    }
    // Sofort zehn Stück: −10400 Cent. Später elf: −410 Cent.
    // −9990 / 100200 in Basispunkten, abgerundet. Beide nutzen denselben Rat.
    for kosten in [None, Some(Cent(501))] {
        let mut g = Gruppe::default();
        g.erfasse(&k, &b, ende, &etf, None, kosten);
        assert_eq!(g.zeit.daten(20), Some((-99800, None)));
    }
    Ok(())
}

#[test]
fn b3_luecke_in_eunl_laesst_rangvergleich_unberuehrt() -> Result<(), String> {
    let (k, etf, mut b, ende) = reihe()?;
    b.preise.remove(&(ende, etf.clone())).ok_or("EUNL")?;
    let mut g = Gruppe::default();
    // Wählt R3 dieselbe Aktie, bleiben nur 501 Cent KI-Kosten auf 100200 Cent.
    g.erfasse(&k, &b, ende, &etf, Some(&k.id), Some(Cent(501)));
    assert!(g.etf.0.is_empty());
    assert_eq!(g.rang.daten(20), Some((-5000, None)));
    Ok(())
}
