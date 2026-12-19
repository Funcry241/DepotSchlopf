use super::*;
use crate::papiervergleich::urteil::{Prozess, STOPP};
use depot_kern::Cent;
use depot_lage::papiervergleich::Wert;

fn tag() -> Result<Tag, String> {
    let wert = |netto| Wert {
        steuerbelege: Vec::new(),
        netto,
        nach_verkauf: Some(netto),
        bar: Cent::NULL,
        gebuehren: Cent::NULL,
    };
    Ok(Tag {
        tag: Datum::neu(2026, 12, 21).ok_or("Tag")?,
        halten: wert(START),
        regel: wert(START),
        forschung: wert(START.checked_add(Cent(1)).ok_or("Gewinn")?),
        mechanisch: wert(START),
        ki: Cent::NULL,
        gruende: Vec::new(),
        rang_vollstaendig: true,
    })
}

#[test]
fn beide_schwellen_am_selben_tag_und_absoluter_gewinn() -> Result<(), String> {
    let mut t = tag()?;
    let trifft = |t: &Tag, n, a: i128, b: i128, frei| {
        let mut v = Verlauf::default();
        v.beobachte(t, n, a.saturating_mul(SKALA), b.saturating_mul(SKALA), frei);
        v.aktiv
    };
    assert!(!trifft(&t, 39, 50, 50, true));
    assert!(trifft(&t, 40, 50, 50, true));
    assert!(trifft(&t, 40, 40, 40, true));
    assert!(!trifft(&t, 40, 50, 30, true));
    assert!(!trifft(&t, 40, 30, 50, true));
    assert!(!trifft(&t, 40, 50, 50, false));
    assert!(!trifft(&t, N, 50, 50, true));
    t.rang_vollstaendig = false;
    assert!(!trifft(&t, 40, 50, 50, true));
    t.rang_vollstaendig = true;
    t.forschung.nach_verkauf = None;
    assert!(!trifft(&t, 40, 50, 50, true));
    t.forschung.nach_verkauf = Some(START);
    assert!(!trifft(&t, 40, 50, 50, true));
    t.forschung.netto = START.checked_sub(Cent(1)).ok_or("Verlust")?;
    t.halten.netto = Cent(1);
    t.mechanisch.netto = Cent(1);
    assert!(!trifft(&t, 40, 50, 50, true));
    Ok(())
}

// Die Stärke der Schwankung bleibt fünf Tage lang gleich. Die beiden
// Vergleiche teilen den Tagesschock. Das Vorzeichen wird täglich neu
// gezogen, sodass der bedingte mittlere Faktor jeweils genau eins ist.
// Wir zählen konservativ auch Treffer ohne absoluten Nettogewinn.
fn ziehung(saat: &mut u64) -> bool {
    *saat ^= *saat << 13;
    *saat ^= *saat >> 7;
    *saat ^= *saat << 17;
    *saat >> 63 != 0
}

#[test]
fn blockprobe_ohne_depotdaten() -> Result<(), String> {
    let mut saat = 6_762_026_u64;
    let mut treffer = 0_usize;
    for _ in 0..10_000 {
        let mut prozesse = [(); 2].map(|()| (Prozess::default(), Prozess::default()));
        let mut ausschlag = 0_i128;
        let mut signal = false;
        let mut stopp = false;
        for i in 0..N {
            if i % 5 == 0 {
                ausschlag = if ziehung(&mut saat) { 30 } else { 10 };
            }
            let positiv = ziehung(&mut saat);
            let mut beide = true;
            for ((v, n), delta) in prozesse
                .iter_mut()
                .zip([ausschlag, ausschlag.saturating_add(2)])
            {
                let faktor = if positiv {
                    100_i128.saturating_add(delta)
                } else {
                    100_i128.saturating_sub(delta)
                };
                v.fortsetzen(faktor, 100).ok_or("Vorteil")?;
                n.fortsetzen(100, faktor).ok_or("Nachteil")?;
                stopp |= n.e >= STOPP;
                beide &= v.e >= SCHWELLE;
            }
            signal |= !stopp && (MINDESTTAGE..N).contains(&i.saturating_add(1)) && beide;
        }
        if signal {
            treffer = treffer.saturating_add(1);
        }
    }
    eprintln!("Frühsignale {treffer} / 10000");
    assert_eq!(treffer, 66);
    assert!(treffer <= 500);
    Ok(())
}
