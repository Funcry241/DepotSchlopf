use super::*;

fn tag(n: i64) -> Result<Datum, String> {
    Datum::neu(2020, 1, 1)
        .and_then(|d| d.plus_tage(n))
        .ok_or_else(|| "Datum".into())
}

#[test]
fn vier_zeilen_und_nur_ein_gewicht_je_tag() -> Result<(), String> {
    let mut t = Tafel::default();
    t.wahl.paar(tag(0)?, tag(28)?, 100);
    t.wahl.paar(tag(0)?, tag(28)?, 300);
    t.wahl.paar(tag(1)?, tag(29)?, -100);
    t.verkauf(tag(0)?, tag(28)?, -123);
    let [wahl, zeit, verkauf, ruhe] = t.zeilen();
    assert_eq!((wahl.faelle, wahl.ergebnis.as_str()), (3, "+0,50 %"));
    assert_eq!((verkauf.faelle, verkauf.ergebnis.as_str()), (1, "−1,23 %"));
    assert_eq!(zeit.faelle, 0);
    assert_eq!(ruhe.ergebnis, "–");
    assert!(t.zeilen().iter().all(|z| z.einordnung == "noch zu früh"));
    Ok(())
}

#[test]
fn viele_paare_im_selben_zeitraum_sind_zu_frueh() -> Result<(), String> {
    let mut t = Tafel::default();
    for n in 0_i64..60 {
        t.verkauf(tag(n)?, tag(n.saturating_add(28))?, 200);
    }
    let [_, _, v, _] = t.zeilen();
    assert_eq!(v.faelle, 60);
    assert_eq!(v.einordnung, "noch zu früh");
    Ok(())
}

#[test]
fn grenze_und_unsicherheit_getrennt_pruefen() -> Result<(), String> {
    let mut t = Tafel::default();
    for n in 0_i64..60 {
        let start = tag(n.saturating_mul(32))?;
        let ende = tag(n.saturating_mul(32).saturating_add(29))?;
        t.wahl.paar(start, ende, i128::from(n.saturating_add(100)));
        t.zeit
            .paar(start, ende, i128::from((-100_i64).saturating_sub(n)));
        t.ruhe
            .paar(start, ende, if n % 2 == 0 { 200 } else { -200 });
        if n == 58 {
            assert!(t.zeilen().iter().all(|z| z.einordnung == "noch zu früh"));
        }
    }
    let [wahl, zeit, _, ruhe] = t.zeilen();
    assert_eq!(wahl.einordnung, "Hinweis auf Vorteil");
    assert_eq!(zeit.einordnung, "Hinweis auf Nachteil");
    assert_eq!(ruhe.einordnung, "nicht eindeutig");
    Ok(())
}

#[test]
fn b5_gemeinsamer_schluss_zaehlt_nicht_als_getrenntes_fenster() -> Result<(), String> {
    let mut t = Tafel::default();
    for n in 0_i64..20 {
        let start = n.saturating_mul(28);
        let ende = tag(start.saturating_add(28))?;
        for bp in [100, 200, 300] {
            t.wahl.paar(tag(start)?, ende, bp);
        }
    }
    // 60 Paare, aber nur zehn Fenster ohne gemeinsamen Schluss.
    let [wahl, ..] = t.zeilen();
    assert_eq!((wahl.faelle, wahl.ergebnis.as_str()), (60, "+2,00 %"));
    assert_eq!(wahl.einordnung, "noch zu früh");
    Ok(())
}
