use super::*;

fn tag(text: &str) -> Result<Datum, String> {
    Datum::lies(text).ok_or_else(|| "Datum".into())
}

#[test]
fn stichtag_und_kontodaten_bleiben_getrennt() -> Result<(), String> {
    let gestern = tag("2026-03-30")?;
    let heute = tag("2026-03-31")?;
    let mut belege = vec![
        (tag("2026-02-28")?, "echt-wert-v1;110077".into()),
        (gestern, "echt-wert-v1;777777".into()),
        (gestern, "echt-wert-v1;100055".into()),
        (gestern, "anderer-text;U123456".into()),
        (heute, "echt-wert-v1;999999".into()),
    ];
    let reihe = werte(&belege, heute).ok_or("Reihe")?;
    assert_eq!(reihe.len(), 2);
    let text = bericht(&reihe, heute).ok_or("Bericht")?;
    assert!(text.contains("zuvor · tiefer"));
    for geheim in ["110077", "777777", "100055", "U123456", "999999"] {
        assert!(!text.contains(geheim));
    }
    assert!(bericht(&reihe, tag("2026-04-07")?).is_none());
    belege.push((gestern, "echt-wert-v1;0".into()));
    assert!(werte(&belege, heute).is_none());
    Ok(())
}

#[test]
fn keine_doppelten_zeitraeume_und_keine_ersatzwerte() -> Result<(), String> {
    let start = tag("2026-01-31")?;
    assert_eq!(ziel(start, 3), Some(tag("2026-04-30")?));
    assert_eq!(ziel(tag("2023-11-30")?, 3), Some(tag("2024-02-29")?));
    let mut reihe = Reihe::new();
    for i in 0..=90 {
        reihe.insert(start.plus_tage(i).ok_or("Tag")?, i.saturating_add(100));
    }
    reihe.insert(tag("2025-12-31")?, 95);
    let kurz = lerne(&reihe, 3);
    assert_eq!(kurz.alle.hoeher, 1);
    assert_eq!(lerne(&reihe, 6).alle.anzahl(), 0);
    assert!(kurz.alle.text().contains("offen"));
    let luecke = Reihe::from([
        (tag("2025-12-31")?, 95),
        (start, 100),
        (tag("2026-05-08")?, 99),
    ]);
    assert_eq!(lerne(&luecke, 3).alle.anzahl(), 0);
    Ok(())
}

#[test]
fn bewertung_vor_aufnahme_des_neuen_falls() {
    use Ordering::{Equal, Greater, Less};
    let mut l = Lernen::default();
    for _ in 0..3 {
        l.fall(Greater, Greater);
        l.fall(Less, Less);
    }
    assert_eq!(l.proben, 0);
    l.fall(Greater, Equal);
    assert_eq!((l.proben, l.fehler, l.vergleich), (1, 6400, 2500));
    assert_eq!(l.alle.gleich, 1);
    assert!(
        l.zeile(Some(Greater))
            .contains("Muster 6400, Vergleich 2500")
    );
}
