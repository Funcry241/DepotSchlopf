use depot_kern::{BeraterId, Datum};
use depot_sim::kalibrierung::{Frist, Gruppe, Stimme, These, Zweck, lerne};

const GRUPPE: Gruppe = Gruppe {
    ki: Stimme::Berater(BeraterId::Maus),
    zweck: Zweck::Kauf,
    frist: Frist::Fuenf,
};

fn fall(nummer: u64, bp: u16, netto: i64) -> Result<These, &'static str> {
    Ok(These {
        gruppe: GRUPPE,
        nummer,
        boerse: depot_kern::Boerse::Xetra,
        bekannt: Datum::neu(2026, 12, 14).ok_or("Tag")?,
        gestellt: Datum::neu(2026, 12, 7).ok_or("Tag")?,
        aufgeloest: Datum::neu(2026, 12, 14).ok_or("Tag")?,
        zuversicht_bp: bp,
        netto_gegen_eunl_bp: netto,
    })
}

#[test]
fn gewichtet_zusammenlegen_und_brier() -> Result<(), &'static str> {
    let heute = Datum::neu(2026, 12, 15).ok_or("Tag")?;
    let daten = [
        fall(1, 2000, 1)?,
        fall(2, 4000, 0)?,
        fall(3, 4000, -1)?,
        fall(4, 9000, 1)?,
    ];
    let k = lerne(GRUPPE, heute, &daten).ok_or("Kurve")?;
    assert_eq!(k.brier_millionstel(), Some(242_500));
    assert_eq!(k.kalibriert_bp(2000), Some(3333));
    assert_eq!(k.kalibriert_bp(4000), Some(3333));
    assert_eq!(k.kalibriert_bp(9000), Some(10_000));
    assert_eq!(k.kalibriert_bp(10_001), None);
    Ok(())
}

#[test]
fn keine_vermischung_und_keine_vergroesserung() -> Result<(), &'static str> {
    let heute = Datum::neu(2026, 12, 15).ok_or("Tag")?;
    let mut daten = (1..30)
        .map(|nr| {
            if nr < 15 {
                fall(nr, 1000, 0)
            } else {
                fall(nr, 9000, 1)
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let neu = fall(30, 9000, 1)?;
    for gruppe in [
        Gruppe {
            ki: Stimme::Lokal,
            ..GRUPPE
        },
        Gruppe {
            ki: Stimme::Berater(BeraterId::Dachs),
            ..GRUPPE
        },
        Gruppe {
            zweck: Zweck::Halten,
            ..GRUPPE
        },
        Gruppe {
            frist: Frist::Sechzig,
            ..GRUPPE
        },
    ] {
        daten.push(These { gruppe, ..neu });
    }
    daten.push(These {
        bekannt: heute,
        ..neu
    });
    let k = lerne(GRUPPE, heute, &daten).ok_or("Kurve")?;
    assert_eq!(k.faelle(), 29);
    assert_eq!(k.schattenfaktor_bp(1000), 10_000);
    daten.push(neu);
    let k = lerne(GRUPPE, heute, &daten).ok_or("Kurve")?;
    assert_eq!(k.schattenfaktor_bp(1000), 5000);
    assert_eq!(k.schattenfaktor_bp(9000), 10_000);
    daten.push(These {
        zuversicht_bp: 7,
        ..neu
    });
    assert!(lerne(GRUPPE, heute, &daten).is_none());
    Ok(())
}

#[test]
fn ungueltige_daten_und_fehlende_grundquote() -> Result<(), &'static str> {
    let heute = Datum::neu(2026, 12, 15).ok_or("Tag")?;
    let daten = (0..30)
        .map(|nr| fall(nr, 8000, 0))
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        lerne(GRUPPE, heute, &daten).map(|k| k.schattenfaktor_bp(8000)),
        Some(10_000)
    );
    assert!(lerne(GRUPPE, heute, &[]).is_none());
    assert!(lerne(GRUPPE, heute, &[fall(1, 10001, 1)?]).is_none());
    assert!(
        lerne(
            GRUPPE,
            heute,
            &[These {
                gestellt: heute,
                ..fall(1, 1, 1)?
            }]
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn frist_und_spaete_belege() -> Result<(), &'static str> {
    let heute = Datum::neu(2026, 12, 15).ok_or("Tag")?;
    let mut probe = fall(1, 6000, 1)?;
    probe.gruppe.frist = Frist::Sechzig;
    assert!(lerne(probe.gruppe, heute, &[probe]).is_none());
    probe.gestellt = Datum::neu(2026, 9, 21).ok_or("Start")?;
    assert_eq!(
        lerne(probe.gruppe, heute, &[probe, probe]).map(|k| k.faelle()),
        Some(1)
    );
    probe.bekannt = heute;
    assert!(lerne(probe.gruppe, heute, &[probe]).is_none());
    Ok(())
}
