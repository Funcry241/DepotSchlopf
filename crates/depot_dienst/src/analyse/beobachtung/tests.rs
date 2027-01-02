use super::*;

fn tagbuch(tag: Datum, zeile: &str) -> [(Art, String); 2] {
    [
        (Art::Begruendung, format!("{tag};Bewaehrung-S2;{zeile}")),
        (Art::Abschluss, format!("{tag};100;{}", "0".repeat(64))),
    ]
}

#[test]
fn export_wiederholt_identisch_und_meldet_nur_simulierten_rueckfall() -> Result<(), String> {
    let mut tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    let start = Start {
        tag,
        verfahren: Verfahren::Urteil,
        versionen: (2, 3),
        kapital: Cent(100),
        lauf: 1,
        varianten: 1,
        regeln: [1; 32],
    };
    let mut folge = Folge::neu(start).ok_or("Start")?;
    let mut daten = tagbuch(
        tag,
        &format!("Start 1 1 2 3 100 {} {}", "01".repeat(32), folge.abdruck()),
    )
    .to_vec();
    let pruefe = |daten: &[(Art, String)], bis| auswerten(daten, bis, "S2", Verfahren::Urteil);
    let mut erster = tag;
    for i in 0..=10 {
        tag = (1..=10)
            .filter_map(|n| tag.plus_tage(n))
            .find(|d| Boerse::Xetra.handelstag(*d))
            .ok_or("Folgetag")?;
        if i == 0 {
            erster = tag;
        }
        let neu = if i == 1 { 100 } else { 3900 };
        let n = if i == 0 { 30 } else { 0 };
        folge.buche(Abschluss {
            tag,
            alt: Cent(100),
            neu: Cent(neu),
            faelle: n,
            rang: None,
        })?;
        daten.extend(tagbuch(
            tag,
            &format!("Netto 100 {neu} {n} - {}", folge.abdruck()),
        ));
        assert_eq!(
            befund(&daten, tag, "S2", Verfahren::Urteil)?.1,
            if i == 10 {
                Phase::Zurueck
            } else {
                Phase::Uebernommen
            }
        );
        assert_eq!(pruefe(&daten, tag)?.contains("Rückfall am"), i == 10);
    }
    let text = pruefe(&daten, tag)?;
    assert_eq!(text, pruefe(&daten, tag)?);
    assert!(text.contains("11 Tagespaare · 30 Fälle"));
    assert!(!pruefe(&daten, erster)?.contains("Rückfall am"));
    let mut falsch = daten.clone();
    falsch.get_mut(2).ok_or("Paar")?.1.push('0');
    assert!(pruefe(&falsch, tag).is_err());
    let mut doppelt = daten.clone();
    doppelt.insert(2, daten.get(2).ok_or("Paar")?.clone());
    assert!(pruefe(&doppelt, tag).is_err());
    daten.remove(2);
    assert_eq!(pruefe(&daten, tag), Err("Tagespaar fehlt"));
    Ok(())
}

#[test]
fn keine_ersatzwerte_bei_fehlenden_paaren() -> Result<(), String> {
    let tag = Datum::neu(2026, 1, 5).ok_or("Tag")?;
    for (name, weg, _) in WEGE {
        assert_eq!(auswerten(&[], tag, name, weg), Err("kein belegter Start"));
    }
    let hash = "01".repeat(32);
    let plan = ["Start", "1", "1", "1", "2", "500", &hash];
    assert!(beginn(tag, Verfahren::Ausfuehrung, &plan).is_none());
    assert_eq!(
        paar(tag, &["Netto", "100", "99", "2", "1:2"])
            .ok_or("Rang")?
            .rang,
        Some((1, 2))
    );
    Ok(())
}
