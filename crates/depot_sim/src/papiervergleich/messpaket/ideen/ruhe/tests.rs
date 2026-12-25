use super::*;
use depot_kern::{
    Preis,
    liste::{als_universum, beobachtungsliste},
};

fn fall() -> Result<(Fall, Isin, Belege), String> {
    let tag = Datum::neu(2026, 11, 2).ok_or("Tag")?;
    let id = Isin::neu("IE00B4L5Y983").map_err(|e| format!("{e:?}"))?;
    let ab = zieltag(&id, tag, 1).ok_or("Beginn")?;
    let ende = zieltag(&id, ab, 20).ok_or("Ende")?;
    let mut markt = Belege::default();
    for n in 0..=20 {
        let t = zieltag(&id, ab, n).ok_or("Tag")?;
        markt.preise.insert(
            (t, id.clone()),
            Preis::aus_cent(Cent(10_000)).ok_or("Preis")?,
        );
    }
    Ok((
        Fall {
            tag,
            ab,
            ende,
            geld: Cent(100_200),
        },
        id,
        markt,
    ))
}

#[test]
fn dreissig_prozent_erst_ab_valuta_und_nur_einmal_je_tag() -> Result<(), String> {
    let (fall, _, markt) = fall()?;
    let mut depot = Depot {
        bar: Cent(100_001),
        ..Depot::default()
    };
    depot.gutschriften.push((fall.ab, Cent(70_001)));
    assert_eq!(frei(&depot, &markt, fall.tag), Some(Cent::NULL));
    depot.gutschriften = vec![(fall.ab, Cent(70_000))];
    assert_eq!(frei(&depot, &markt, fall.tag), Some(Cent(30_001)));
    assert_eq!(frei(&depot, &markt, fall.ab), Some(Cent(100_001)));
    let mut ruhe = Ruhe::default();
    ruhe.merke(fall.tag, &depot, &markt, false);
    ruhe.merke(fall.tag, &depot, &markt, false);
    assert_eq!(ruhe.tage.len(), 1);
    Ok(())
}

#[test]
fn gebuehren_einmal_und_richtung_des_ruhewerts() -> Result<(), String> {
    let (fall, id, mut markt) = fall()?;
    // Zehn Stück, 300 Cent Gebühren und 100 Cent Spread erspart. Die Beratung ist auf beiden Seiten gleich.
    assert_eq!(fall.wert(&markt, &id), Some(39));
    markt.preise.insert(
        (fall.ende, id.clone()),
        Preis::aus_cent(Cent(11_000)).ok_or("Preis")?,
    );
    assert_eq!(fall.wert(&markt, &id), Some(-958));
    markt.preise.insert(
        (fall.ende, id.clone()),
        Preis::aus_cent(Cent(9_000)).ok_or("Preis")?,
    );
    assert!(fall.wert(&markt, &id).is_some_and(|bp| bp > 0));
    markt
        .preise
        .remove(&(zieltag(&id, fall.ab, 3).ok_or("Tag")?, id.clone()));
    assert_eq!(fall.wert(&markt, &id), None);
    Ok(())
}

#[test]
fn keine_vorwegnahme_kein_ersatzrang_und_getrennte_versuche() -> Result<(), String> {
    let (fall, id, markt) = fall()?;
    let depot = Depot::default();
    let mut ruhe = Ruhe::default();
    ruhe.vertage(fall.tag);
    ruhe.merke(fall.tag, &depot, &markt, false);
    assert!(ruhe.tage.is_empty());
    ruhe.gekauft(fall.tag);
    assert!(ruhe.offen.is_empty());
    let u = als_universum(&beobachtungsliste().map_err(|_| "Liste")?);
    let mut versuch = Ruhe::default();
    versuch.merke(fall.tag, &depot, &markt, true);
    let mut tafel = super::super::Tafel::default();
    let mut anzeige = |bis| {
        versuch.zeilen(
            &Stand::default(),
            (fall.tag, bis),
            &markt,
            &u,
            &id,
            &mut tafel,
        )
    };
    let frueh = anzeige(fall.ab);
    assert!(
        frueh
            .iter()
            .any(|s| s.contains("20 Xetra-Tage · gegen EUNL offen"))
    );
    let fertig = anzeige(fall.ende);
    let [.., still] = tafel.zeilen();
    assert_eq!(still.faelle, 0);
    ruhe.merke(fall.tag, &depot, &markt, false);
    ruhe.zeilen(
        &Stand::default(),
        (fall.tag, fall.ende),
        &markt,
        &u,
        &id,
        &mut tafel,
    );
    let [.., still] = tafel.zeilen();
    assert_eq!(still.faelle, 1);
    assert_eq!(
        fertig
            .iter()
            .filter(|s| s.starts_with("KI-Kosten dieser Beratungstage"))
            .count(),
        1
    );
    assert!(
        fertig
            .iter()
            .any(|s| s.starts_with("Kaufziel ohne Ausführung · 20")
                && s.contains("1 von 1")
                && s.contains("R3-Spitze offen"))
    );
    assert!(!fertig.iter().any(|s| s.starts_with("Ohne Kaufziel")));
    Ok(())
}

#[test]
fn beratung_je_tag_einmal_und_ohne_einfluss_auf_den_ruhewert() -> Result<(), String> {
    let (fall, id, mut markt) = fall()?;
    let mut ruhe = Ruhe::default();
    let depot = Depot::default();
    ruhe.merke(fall.tag, &depot, &markt, false);
    ruhe.merke(fall.tag, &depot, &markt, false);
    ruhe.merke(fall.ab, &depot, &markt, true);
    markt.kosten.insert(fall.ende, Some(Cent(900)));
    markt.kosten.insert(fall.ab, Some(Cent(37)));
    for betrag in [Cent::NULL, Cent(100), Cent(999)] {
        markt.kosten.insert(fall.tag, Some(betrag));
        assert_eq!(ruhe.ki_summe(&markt), betrag.checked_add(Cent(37)));
        assert_eq!(fall.wert(&markt, &id), Some(39));
    }
    markt.kosten.insert(fall.tag, None);
    assert_eq!(ruhe.ki_summe(&markt), None);
    assert_eq!(fall.wert(&markt, &id), Some(39));
    markt.kosten.insert(fall.tag, Some(Cent(i64::MAX)));
    assert_eq!(ruhe.ki_summe(&markt), None);
    Ok(())
}
