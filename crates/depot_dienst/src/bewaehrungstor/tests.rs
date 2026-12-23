use super::{Abschluss, Boerse, Cent, Datum, Phase, STOPP, Tor, Verfahren};

fn start(art: Verfahren) -> Result<Tor, String> {
    let tag = Datum::neu(2026, 1, 5).ok_or("Datum")?;
    Tor::start(art, (2, 3), tag, Cent(100), 1, 1).ok_or_else(|| "Start".into())
}

fn folge(t: &Tor, faelle: u32) -> Result<Abschluss, String> {
    let tag = (1..=10)
        .filter_map(|n| t.stand.0.plus_tage(n))
        .find(|d| Boerse::Xetra.handelstag(*d))
        .ok_or("Tag")?;
    Ok(Abschluss {
        tag,
        alt: Cent(100),
        neu: Cent(3900),
        faelle,
        rang: None,
    })
}

#[test]
fn schwellen_und_getrennte_lauefe() -> Result<(), String> {
    for (art, minimum) in [(Verfahren::Urteil, 30_u32), (Verfahren::Ausfuehrung, 40)] {
        let mut tor = start(art)?;
        let mut ohne_vorteil = tor.clone();
        let mut gleich = folge(&tor, minimum)?;
        gleich.neu = gleich.alt;
        assert_eq!(ohne_vorteil.buche(gleich)?, None);
        assert_eq!(tor.buche(folge(&tor, minimum.saturating_sub(1))?)?, None);
        let w = tor.buche(folge(&tor, 1)?)?.ok_or("Wechsel fehlt")?;
        assert_eq!(w.e_nano, STOPP);
        assert_eq!(w.faelle, u64::from(minimum));
        assert_eq!(ohne_vorteil.phase(), Phase::Schatten);
        assert!(w.journalzeile().contains("2 → 3"));
    }
    Ok(())
}

#[test]
fn rueckfall_nach_zehn_xetra_tagen() -> Result<(), String> {
    let mut tor = start(Verfahren::Ausfuehrung)?;
    tor.buche(folge(&tor, 40)?)?.ok_or("Übernahme")?;
    for tag in 1..=10 {
        let mut a = folge(&tor, 1)?;
        if tag == 1 {
            a.neu = Cent(100);
        }
        let wechsel = tor.buche(a)?;
        if tag < 10 {
            assert_eq!(wechsel, None);
        } else {
            let w = wechsel.ok_or("Rückfall fehlt")?;
            assert_eq!((w.vorher, w.nachher, w.phase), (3, 2, Phase::Zurueck));
            assert_eq!(w.tag, a.tag);
        }
    }
    assert!(tor.buche(folge(&tor, 40)?).is_err());
    Ok(())
}

#[test]
fn luecke_wiederholung_und_ungueltiger_abschluss_bleiben_folgenlos() -> Result<(), String> {
    let mut tor = start(Verfahren::Lernteil)?;
    let mut a = folge(&tor, 2)?;
    assert!(tor.buche(a).is_err());
    a.faelle = 1;
    let mut luecke = a;
    luecke.tag = a.tag.plus_tage(1).ok_or("Lücke")?;
    assert!(tor.buche(luecke).is_err());
    assert_eq!(tor.buche(a)?, None);
    assert!(tor.buche(a).is_err());
    for _ in 1..59 {
        assert_eq!(tor.buche(folge(&tor, 1)?)?, None);
    }
    assert!(tor.buche(folge(&tor, 1)?)?.is_some());
    Ok(())
}

#[test]
fn quellen_brauchen_60_aufloesungstage_und_200_faelle_im_fenster() -> Result<(), String> {
    let mut tor = start(Verfahren::Quellen)?;
    for tag in 1..=60 {
        let mut a = folge(&tor, if tag == 1 { 200 } else { 1 })?;
        a.rang = Some((1, 1));
        assert_eq!(tor.buche(a)?, None);
    }
    let mut a = folge(&tor, 1)?;
    a.rang = Some((1, 2));
    assert_eq!(tor.buche(a)?, None);
    let mut b = folge(&tor, 141)?;
    b.rang = Some((1, 1));
    assert_eq!(tor.buche(b)?.ok_or("S1")?.faelle, 200);
    Ok(())
}
#[test]
fn rangpaar_uebernimmt_millionstel_unveraendert() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 6).ok_or("Tag")?;
    let messe = |paar| Abschluss::quellen(tag, Cent(100), Cent(100), paar);
    let wert = messe((4, 630_930, 1_000_000)).ok_or("Rang")?;
    assert_eq!(wert.rang, Some((630_930, 1_000_000)));
    assert_eq!(wert.faelle, 4);
    assert!(messe((0, 0, 1)).is_none());
    assert!(messe((4, 1_000_001, 0)).is_none());
    Ok(())
}

#[test]
fn vierzig_varianten_teilen_die_schwelle() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    let neu = |lauf, k| Tor::start(Verfahren::Ausfuehrung, (2, 3), tag, Cent(100), lauf, k);
    assert!(neu(0, 1).is_none());
    assert!(neu(1, 0).is_none());
    for (wert, erlaubt) in [(3900, false), (159_899, false), (159_900, true)] {
        let mut tor = neu(3, 40).ok_or("Start")?;
        let mut a = folge(&tor, 40)?;
        a.neu = Cent(wert);
        let w = tor.buche(a)?;
        assert_eq!(w.is_some(), erlaubt);
        if let Some(w) = w {
            assert!(w.journalzeile().contains("Lauf 3 · K 40"));
            for i in 1..=10 {
                let mut b = folge(&tor, 0)?;
                b.alt = Cent(3900);
                b.neu = a.neu;
                assert_eq!(tor.buche(b)?.is_some(), i == 10);
            }
        }
    }
    Ok(())
}

#[test]
fn rueckfall_ueber_den_jahreswechsel_auch_ohne_neue_order() -> Result<(), String> {
    let tag = Datum::neu(2026, 12, 21).ok_or("Tag")?;
    let mut tor =
        Tor::start(Verfahren::Ausfuehrung, (2, 3), tag, Cent(100), 1, 1).ok_or("Start")?;
    tor.buche(folge(&tor, 40)?)?.ok_or("Übernahme")?;
    for i in 1..=10 {
        let mut a = folge(&tor, 0)?;
        if i == 1 {
            a.neu = Cent(100);
        }
        let wechsel = tor.buche(a)?;
        if i < 10 {
            assert!(wechsel.is_none());
        } else {
            let w = wechsel.ok_or("Rückfall")?;
            assert_eq!(w.tag, Datum::neu(2027, 1, 11).ok_or("Tag")?);
            assert_eq!(w.faelle, 0);
            assert_eq!(w.e_nano, STOPP);
        }
    }
    Ok(())
}

#[test]
fn reichweite_der_marke_20() -> Result<(), String> {
    use super::Prozess;
    // +1 % je Schritt: Einsatz auf 1 gekappt, Wachstum ≈ 0,00995 → ≈ 302 Schritte.
    let mut p = Prozess::default();
    for _ in 0..10 {
        p.fortsetzen(101, 100).ok_or("Schritt")?;
    }
    assert_eq!(p.schritte_bis_stopp(10), Some(302));
    // Fast kein Mittel: praktisch keine Reichweite.
    let mut q = Prozess::default();
    for (a, b) in [(101, 100), (100, 101)].into_iter().cycle().take(20) {
        q.fortsetzen(a, b).ok_or("Schritt")?;
    }
    assert!(q.schritte_bis_stopp(20).is_none_or(|t| t > 100_000));
    // 0,1 % Mittel bei 1 % Streuung: weit jenseits von 125 Tagen.
    let mut r = Prozess::default();
    for (a, b) in [(1011, 1000), (991, 1000)].into_iter().cycle().take(40) {
        r.fortsetzen(a, b).ok_or("Schritt")?;
    }
    assert!(r.schritte_bis_stopp(40).is_some_and(|t| t > 1_000));
    Ok(())
}

#[test]
fn anzeige_ist_keine_uebernahme() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    for art in [
        Verfahren::Quellen,
        Verfahren::Urteil,
        Verfahren::Ausfuehrung,
        Verfahren::Lernteil,
    ] {
        let mut tor = Tor::start(art, (2, 3), tag, Cent(100), 1, 3).ok_or("Tor")?;
        assert!(tor.reichweite().contains("zu wenige Tage"));
        let a = folge(&tor, 0)?;
        assert!(tor.buche(a)?.is_none());
        let vorher = tor.prozess.e;
        let text = tor.reichweite();
        assert!(text.contains("20 erreicht") && text.contains("e = 60"));
        assert_eq!(tor.prozess.e, vorher);
        assert_eq!(tor.phase(), Phase::Schatten);
    }
    Ok(())
}
