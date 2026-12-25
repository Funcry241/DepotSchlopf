use super::super::{PLAN_PAPIER, X, handelstage_ab, messen};
use super::*;
use depot_kern::Preis;

fn kurs(tag: Datum, wert: i64) -> Result<Schluss, String> {
    Ok(Schluss {
        preis: Preis::aus_cent(Cent(wert)).ok_or("Preis")?,
        abruf: X.schluss(tag).ok_or("Zeit")?,
    })
}

#[test]
fn rangfenster_und_strenger_trend() -> Result<(), String> {
    let tag = Datum::neu(2020, 1, 2).ok_or("Tag")?;
    let mut spur = Spur {
        folge: VecDeque::from(vec![kurs(tag, 10_000)?; 251]),
    };
    assert_eq!(spur.signal().trend, Some(false));
    *spur.folge.get_mut(0).ok_or("Jahr")? = kurs(tag, 8_000)?;
    *spur.folge.get_mut(110).ok_or("Lang")? = kurs(tag, 12_500)?;
    *spur.folge.back_mut().ok_or("Ende")? = kurs(tag, 11_000)?;
    let signal = spur.signal();
    assert_eq!(signal.staerke, [Some(1000), Some(-2000), Some(2500)]);
    assert_eq!(signal.trend, Some(true));
    spur.folge.truncate(199);
    assert_eq!(spur.signal().trend, None);
    Ok(())
}

#[test]
fn vorabend_entscheidet_bei_gleichstand_und_schnitt() -> Result<(), String> {
    let tage: Vec<_> = handelstage_ab(X, Datum::neu(2020, 1, 1).ok_or("Tag")?)
        .take(22)
        .collect();
    let ids = ["DE0007164600", "DE0005557508"]
        .into_iter()
        .map(Isin::neu)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    let etf = Isin::neu(PLAN_PAPIER.etf_isin).map_err(|e| format!("{e:?}"))?;
    let mut h = Historie::default();
    let (&heute, vorher) = tage.split_last().ok_or("Heute")?;
    for id in &ids {
        for &tag in &tage {
            h.kurse
                .entry(id.clone())
                .or_default()
                .insert(tag, kurs(tag, 10_000)?);
        }
    }
    let id = ids.first().ok_or("Aktie")?;
    h.kurse
        .entry(id.clone())
        .or_default()
        .insert(heute, kurs(heute, 10_500)?);
    let mut b = Bericht::default();
    let mut wahl = [None; 3];
    for &tag in vorher {
        wahl = b.signale(&h, tag, &ids, &etf).wahl;
    }
    assert_eq!(wahl, [Some(1), None, None]);
    h.schnitt(id, heute);
    assert_eq!(b.signale(&h, heute, &ids, &etf).wahl, [None; 3]);
    Ok(())
}

#[test]
fn gleiche_tage_fuer_filter_kein_nachruecken() -> Result<(), String> {
    let tag = Datum::neu(2020, 1, 2).ok_or("Tag")?;
    let mut b = Bericht::default();
    let mut s = Signale {
        wahl: [Some(0); 3],
        daten: vec![Signal {
            staerke: [Some(10); 3],
            trend: Some(false),
        }],
        markt: Some(true),
    };
    let gewinn = Verlauf::Fertig([Cent(3000); 3]);
    let verlust = Verlauf::Fertig([Cent(-3000); 3]);
    let etf = Verlauf::Fertig([Cent(1500); 3]);
    b.tag(tag, &s, &[gewinn, verlust], etf).ok_or("Wahl")?;
    let r = b.reihen.first().ok_or("Reihe")?;
    assert_eq!(r.gegen_etf.bp(1), Some([50; 3]));
    assert_eq!(r.gegen_liste.bp(2), Some([100; 3]));
    assert_eq!(r.aktie.wirkung.bp(1), Some([-100; 3]));
    assert_eq!(r.aktie.gegen_etf.bp(1), Some([-50; 3]));
    assert_eq!(r.markt.wirkung.bp(1), Some([0; 3]));
    s.markt = None;
    b.tag(tag, &s, &[Verlauf::KeinKauf, gewinn], etf)
        .ok_or("Limit")?;
    b.tag(tag, &s, &[Verlauf::Luecke, gewinn], etf)
        .ok_or("Lücke")?;
    let r = b.reihen.first().ok_or("Reihe")?;
    assert_eq!(r.gegen_etf.bp(1), Some([0; 3]));
    assert_eq!(
        (r.gegen_etf.n, r.ohne_kauf, r.luecken, r.markt.wirkung.n),
        (2, 1, 1, 1)
    );
    Ok(())
}

#[test]
fn xetra_fristen_und_kosten_im_bericht() -> Result<(), String> {
    let tage: Vec<_> = handelstage_ab(X, Datum::neu(2020, 1, 1).ok_or("Tag")?)
        .take(312)
        .collect();
    let jetzt = X.schluss(*tage.last().ok_or("Ende")?).ok_or("Zeit")?;
    let mut h = Historie::default();
    for isin in PLAN_PAPIER
        .aktien_isins
        .iter()
        .copied()
        .chain([PLAN_PAPIER.etf_isin])
    {
        let id = Isin::neu(isin).map_err(|e| format!("{e:?}"))?;
        let preise = h.kurse.entry(id).or_default();
        for &tag in &tage {
            preise.insert(tag, kurs(tag, 10_000)?);
        }
    }
    let b = messen(&h, jetzt).ok_or("Messung")?;
    assert!(!b.auswahl_fehler);
    assert_eq!(b.auswahl.offen, 60);
    let mut text = String::new();
    b.auswahl.schreiben(&mut text, 10);
    for n in [231, 111, 1] {
        assert!(text.contains(&format!("| Auswahl gegen EUNL | {n} | +0 | +0 | +0 |")));
    }
    // Bei gleichem Kurs spart der Filter 631 Cent auf 300.000 Cent.
    assert!(text.contains("| Wirkung des Aktienfilters | 1 | +21 | +21 | +21 |"));
    Ok(())
}
