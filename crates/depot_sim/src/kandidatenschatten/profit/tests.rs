use super::*;

pub(super) fn basis() -> Result<(Isin, Datum, Datum, Datum, Zeitpunkt), String> {
    let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
    let tag = Datum::neu(2026, 10, 19).ok_or("Tag")?;
    let start = zieltag(&isin, tag, 1).ok_or("Start")?;
    let ende = zieltag(&isin, start, 20).ok_or("Ende")?;
    Ok((
        isin,
        tag,
        start,
        ende,
        Boerse::Xetra.schluss(ende).ok_or("Zeit")?,
    ))
}

pub(super) fn fuelle<'a>(
    m: &mut Markt<'a>,
    isin: &'a Isin,
    tag: Datum,
    preise: impl Iterator<Item = i64>,
) -> Result<(), String> {
    for (d, p) in preise.enumerate() {
        let t = zieltag(isin, tag, u8::try_from(d).map_err(|_| "Überlauf")?).ok_or("Handelstag")?;
        m.kurse.insert(
            (isin, t),
            (
                Boerse::Xetra.schluss(t).ok_or("Schluss")?,
                Preis::aus_cent(Cent(p)).ok_or("Preis")?,
            ),
        );
    }
    Ok(())
}

#[test]
fn beide_seiten_spread_kosten_und_volle_stuecke() -> Result<(), String> {
    let (isin, tag, start, ende, jetzt) = basis()?;
    let stand = Stand::default();
    let mut m = markt(&stand, ende, jetzt);
    fuelle(&mut m, &isin, start, std::iter::repeat_n(10_000, 21))?;
    let f = Fenster {
        tag,
        markt: &m,
        etf: &isin,
        start,
        ende,
        budget: Cent(100_000),
    };
    let ziel = Ziel {
        isin: isin.clone(),
        limit: Cent(10_100),
        anteil: 10_000,
    };
    let r = f
        .rechne(std::slice::from_ref(&ziel), 0, Cent(11))
        .ok_or("Rechnung")?;
    assert_eq!(
        (r.netto, r.einsatz, r.gebuehr, r.umsatz),
        (-401, 90_195, 300, 180_000)
    );
    assert_eq!(r.pfad, vec![-401; 21]);
    assert_eq!(r.erholung, None);
    assert!(
        f.rechne(&[ziel.clone(), ziel.clone()], 0, Cent::NULL)
            .is_none()
    );
    assert!(f.rechne(&[ziel], 0, Cent(-1)).is_none());
    Ok(())
}

#[test]
fn limit_bleibt_bar_spaeterer_einstieg_gleiches_ende() -> Result<(), String> {
    let (isin, tag, start, ende, jetzt) = basis()?;
    let stand = Stand::default();
    let mut m = markt(&stand, ende, jetzt);
    fuelle(
        &mut m,
        &isin,
        start,
        std::iter::once(10_500).chain(std::iter::repeat_n(10_000, 20)),
    )?;
    let f = Fenster {
        tag,
        markt: &m,
        etf: &isin,
        start,
        ende,
        budget: Cent(100_000),
    };
    let z = [Ziel {
        isin: isin.clone(),
        limit: Cent(10_100),
        anteil: 10_000,
    }];
    let sofort = f.rechne(&z, 0, Cent(11)).ok_or("Start")?;
    assert_eq!((sofort.limit, sofort.netto, sofort.gebuehr), (1, -11, 0));
    for d in [1, 3, 5] {
        let r = f.rechne(&z, d, Cent(11)).ok_or("Später")?;
        assert_eq!(r.pfad.len(), 21);
        assert_eq!(r.pfad.first(), Some(&-11));
        assert_eq!(r.netto, -401);
    }
    Ok(())
}

#[test]
fn keine_nullrendite_bei_luecke_split_oder_zukunft() -> Result<(), String> {
    let (isin, tag, start, ende, jetzt) = basis()?;
    let stand = Stand::default();
    let mut m = markt(&stand, ende, jetzt);
    let z = [Ziel {
        isin: isin.clone(),
        limit: Cent(10_100),
        anteil: 3333,
    }];
    let probe = |markt: &Markt<'_>| {
        Fenster {
            tag,
            markt,
            etf: &isin,
            start,
            ende,
            budget: Cent(100_000),
        }
        .rechne(&z, 0, Cent::NULL)
    };
    fuelle(&mut m, &isin, start, std::iter::repeat_n(10_000, 20))?;
    assert!(probe(&m).is_none());
    fuelle(&mut m, &isin, ende, std::iter::once(10_000))?;
    assert!(probe(&m).is_some());
    m.kapitaltage.insert(isin.clone(), BTreeSet::from([ende]));
    assert!(probe(&m).is_none());
    m.kapitaltage.clear();
    m.jetzt = Boerse::Xetra.schluss(start).ok_or("zu früh")?;
    assert!(probe(&m).is_none());
    Ok(())
}

#[test]
fn kein_lauf_kein_urteil_kein_modellzugriff() -> Result<(), String> {
    let (_, tag, _, ende, jetzt) = basis()?;
    let stand = Stand::default();
    let gelesen = std::cell::Cell::new(false);
    let text = bericht(&stand, tag, ende, jetzt, Rangprobe::new(), |_| {
        gelesen.set(true);
        None
    });
    assert!(!gelesen.get());
    assert!(text.contains("Kein abgeschlossener"));
    assert!(text.contains("0 von 16"));
    assert!(!text.contains("Papierkandidat zur"));
    assert!(stand.auftraege().is_empty());
    Ok(())
}

#[test]
fn qwen_nur_im_belegten_zeitfenster() -> Result<(), String> {
    let (_, tag, start, _, jetzt) = basis()?;
    let ab = Boerse::Xetra.schluss(tag).ok_or("Tag")?;
    let schluss = Boerse::Xetra.schluss(start).ok_or("Start")?;
    assert!(rechtzeitig(ab, ab, Some(schluss), jetzt));
    assert!(!rechtzeitig(ab, schluss, Some(schluss), jetzt));
    assert!(!rechtzeitig(schluss, ab, Some(jetzt), jetzt));
    assert!(!rechtzeitig(ab, schluss, Some(jetzt), ab));
    assert!(!rechtzeitig(ab, ab, None, jetzt));
    Ok(())
}
