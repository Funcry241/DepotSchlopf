use super::lernen::{Regel, lernen};
use super::*;
use depot_kern::Isin;

const LIEFERUNG: Regel = Regel {
    risiko: "Lieferkette",
    plan: "prüfen",
    dann: "meiden",
};

fn fall(wert: &Isin, monat: u8, erfolg: Option<bool>) -> Result<Fall<'_>, String> {
    Ok(Fall {
        isin: wert,
        start: Datum::neu(2026, monat, 1).ok_or("Start")?,
        ziel: Datum::neu(2026, monat.saturating_add(3), 1).ok_or("Ziel")?,
        monate: 3,
        nr: usize::from(monat),
        regel: Some(LIEFERUNG),
        besser: erfolg,
    })
}

#[test]
fn uebertragung_nur_aus_fremden_abgeschlossenen_faellen() -> Result<(), String> {
    let zielwert = Isin::neu("GB0007188757").map_err(|_| "ISIN")?;
    let erstwert = Isin::neu("DE0006231004").map_err(|_| "ISIN")?;
    let zweitwert = Isin::neu("DE000BASF111").map_err(|_| "ISIN")?;
    let drittwert = Isin::neu("DE0007236101").map_err(|_| "ISIN")?;
    let viertwert = Isin::neu("DE0008404005").map_err(|_| "ISIN")?;
    let heute = Datum::neu(2026, 8, 1).ok_or("Stichtag")?;
    let neu = fall(&zielwert, 9, None)?;
    let mut lang = fall(&drittwert, 1, Some(true))?;
    lang.monate = 6;
    let mut fremd = fall(&viertwert, 4, Some(false))?;
    fremd.regel = Some(Regel {
        risiko: "Zins",
        ..LIEFERUNG
    });
    let mut alt = vec![
        fall(&drittwert, 6, Some(true))?, // Zukunft
        fall(&drittwert, 5, Some(true))?, // gleicher Tag
        fall(&zielwert, 4, Some(true))?,  // Zielwert
        fall(&drittwert, 4, None)?,
        fremd,
        fall(&erstwert, 3, Some(true))?,
        fall(&zweitwert, 2, Some(false))?,
        fall(&erstwert, 1, Some(false))?,
        lang,
    ];
    assert!(lernen(&neu, &alt, heute).is_none());
    alt.push(fall(&drittwert, 1, Some(true))?);
    let t = lernen(&neu, &alt, heute).ok_or("Übertragung")?;
    assert_eq!((t.chance, t.basis), (60, 50));
    assert!(t.grund.contains("bei Widerlegung meiden"));
    assert!(!t.grund.contains(&zielwert.to_string()));
    assert!(lernen(&neu, &alt, neu.start).is_none());
    let letzter = alt.last_mut().ok_or("Fall")?;
    letzter.regel = Some(Regel {
        plan: "beobachten",
        ..LIEFERUNG
    });
    assert!(lernen(&neu, &alt, heute).is_some_and(|t| t.grund.contains("Pläne nicht eingegrenzt")));
    alt.last_mut().ok_or("Fall")?.regel = None;
    assert!(lernen(&neu, &alt, heute).is_none());
    Ok(())
}

#[test]
fn vorhersage_bleibt_nach_neustart_und_wird_erst_spaeter_bewertet() -> Result<(), String> {
    let ort = std::env::temp_dir().join(crate::neues_token());
    std::fs::create_dir_all(&ort).map_err(|e| e.to_string())?;
    let zielwert = Isin::neu("DE0007164600").map_err(|_| "ISIN")?;
    let mut neu = fall(&zielwert, 9, None)?;
    let t = Tipp {
        chance: 60,
        basis: 50,
        grund: "Lieferkette".into(),
    };
    let vorher = Stand {
        zeit: Zeitpunkt::lies("2026-08-31T12:00:00Z").ok_or("Zeit")?,
        journal: b"vorher\n",
    };
    ablage::festhalten(&ort, &neu, &vorher, &t)?;
    assert!(ablage::festhalten(&ort, &neu, &vorher, &Tipp { chance: 99, ..t }).is_err());
    let nachher = Stand {
        zeit: Zeitpunkt::lies("2026-12-02T12:00:00Z").ok_or("Zeit")?,
        journal: b"vorher\nnachher\n",
    };
    let pruefe =
        |f: &Fall<'_>, s: &Stand<'_>| auswertung(&ort, std::slice::from_ref(f), s, &mut || Ok(()));
    let offen = pruefe(&neu, &nachher)?;
    assert_eq!((offen.offen, offen.messbar), (1, 0));
    neu.besser = Some(false);
    let ergebnis = pruefe(&neu, &nachher)?;
    assert_eq!(
        (ergebnis.messbar, ergebnis.fehler, ergebnis.vergleich),
        (1, 3600, 2500)
    );
    let anders = Stand {
        journal: b"anders\nnachher\n",
        ..nachher
    };
    let verworfen = pruefe(&neu, &anders)?;
    assert_eq!((verworfen.luecken, verworfen.messbar), (1, 0));
    std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
}

#[test]
fn gleiche_tage_und_doppelte_werte_reichen_nicht() -> Result<(), String> {
    let zielwert = Isin::neu("DE0007164600").map_err(|_| "ISIN")?;
    let erstwert = Isin::neu("DE0005557508").map_err(|_| "ISIN")?;
    let zweitwert = Isin::neu("DE000BASF111").map_err(|_| "ISIN")?;
    let drittwert = Isin::neu("DE0007236101").map_err(|_| "ISIN")?;
    let alle = [
        fall(&erstwert, 1, Some(true))?,
        fall(&zweitwert, 1, Some(true))?,
        fall(&drittwert, 1, Some(true))?,
    ];
    assert!(
        lernen(
            &fall(&zielwert, 9, None)?,
            &alle,
            Datum::neu(2026, 8, 1).ok_or("Zeit")?
        )
        .is_none()
    );
    Ok(())
}

#[test]
fn these_nur_vorab_und_messung_nur_einmal() -> Result<(), String> {
    use depot_lage::ereignisfolge::langfrist::{Bilanz, Frist, Lauf, Messung, Szenario, These};
    fn erste(b: &mut Bilanz) -> Result<&mut These, String> {
        b.laeufe
            .first_mut()
            .and_then(|l| l.thesen.first_mut())
            .ok_or("These".into())
    }
    let ort = std::env::temp_dir().join(crate::neues_token());
    let tag = Datum::neu(2026, 8, 31).ok_or("Tag")?;
    let start = Datum::neu(2026, 9, 1).ok_or("Start")?;
    let frist = |monate, ziel| Frist {
        monate,
        ziel,
        chance: 60,
        ergebnis: Err("offen"),
    };
    let these = |nr| {
        Ok::<_, String>(These {
            nr,
            wer: depot_kern::BeraterId::Maus,
            start,
            szenario: Szenario {
                isin: Isin::neu("DE0006231004").map_err(|_| "ISIN")?,
                anlass: "Engpass".into(),
                risiko: "Lieferkette",
                eingepreist: "teilweise".into(),
                basis: "Erholung".into(),
                gegenfall: "Ausfall".into(),
                signal: "Lieferzeit".into(),
                widerlegung: "Stillstand".into(),
                plan: "prüfen",
                dann: "meiden",
                chance3: 60,
                chance6: 60,
            },
            fristen: [
                frist(3, Datum::neu(2026, 12, 1).ok_or("Ziel")?),
                frist(6, Datum::neu(2027, 3, 1).ok_or("Ziel")?),
            ],
        })
    };
    let mut b = Bilanz {
        laeufe: vec![Lauf {
            tag,
            thesen: vec![these(7)?],
        }],
        ..Bilanz::default()
    };
    let vor = Stand {
        zeit: Zeitpunkt::lies("2026-08-31T12:00:00Z").ok_or("Zeit")?,
        journal: b"vorher\n",
    };
    let nach = Stand {
        zeit: Zeitpunkt::lies("2026-12-02T12:00:00Z").ok_or("Zeit")?,
        journal: b"vorher\nnachher\n",
    };
    let lauf = |b: &Bilanz, s: &Stand<'_>| register::erfassen(&ort, b, s, &mut || Ok(()));
    assert_eq!(lauf(&b, &nach)?, (0, 0, 0));
    assert_eq!(lauf(&b, &vor)?, (2, 0, 0));
    erste(&mut b)?.fristen[0].ergebnis = Ok(Messung {
        abstand_bp: 10,
        besser: true,
        brier: 1600,
    });
    assert_eq!(lauf(&b, &nach)?, (2, 1, 0));
    assert_eq!(lauf(&b, &nach)?, (2, 1, 0));
    erste(&mut b)?.fristen[0].ergebnis = Ok(Messung {
        abstand_bp: 20,
        besser: true,
        brier: 1600,
    });
    assert_eq!(lauf(&b, &nach)?, (2, 0, 1));
    erste(&mut b)?.szenario.gegenfall.clear();
    b.laeufe.first_mut().ok_or("Lauf")?.thesen.push(these(8)?);
    assert_eq!(lauf(&b, &vor)?, (2, 0, 2));
    assert_eq!(lauf(&b, &nach)?, (2, 0, 2));
    assert!(register::erfassen(&ort, &b, &nach, &mut || Err("Stopp".into())).is_err());
    std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
}
