//! Erstmeinung vor Kursbeginn sichern. Spätere Messungen stehen getrennt.
use super::{Fall, Stand, Tipp, ablage, datei};
use depot_kern::{Datum, abdruck::sha256_hex, json::zitiere};
use depot_lage::ereignisfolge::langfrist::{Bilanz, Frist, These};
use std::{fs::OpenOptions, io::Write as _, path::Path};

pub(super) fn erfassen(
    ort: &Path,
    b: &Bilanz,
    stand: &Stand<'_>,
    schritt: &mut impl FnMut() -> Result<(), String>,
) -> Result<(usize, usize, usize), String> {
    let tag = stand.zeit.frankfurt_tag().ok_or("Tag fehlt")?;
    let mut abgewiesen = 0_usize;
    let mut fest = 0_usize;
    let mut fertig = 0_usize;
    for lauf in &b.laeufe {
        for t in &lauf.thesen {
            let pfad = ort.join(format!("these-{}-{:?}", t.nr, t.wer));
            for f in &t.fristen {
                schritt()?;
                if lauf.tag > tag {
                    continue;
                }
                match sichern(&pfad, lauf.tag, t, f, stand)? {
                    Sicherung::ZuSpaet => continue,
                    Sicherung::Konflikt => {
                        abgewiesen = abgewiesen.saturating_add(1);
                        continue;
                    }
                    Sicherung::Fest => {}
                }
                fest = fest.saturating_add(1);
                if tag >= f.ziel
                    && let Ok(m) = &f.ergebnis
                {
                    let ergebnis = pfad.join(format!(
                        "messung-{}-{}-{}.txt",
                        t.szenario.isin, t.start, f.monate
                    ));
                    let text = format!(
                        "{} {} {} {} {} {}",
                        f.ziel,
                        f.chance,
                        m.abstand_bp,
                        m.besser,
                        m.brier,
                        sha256_hex(grund(lauf.tag, t).as_bytes())
                    );
                    if !aufloesen(&ergebnis, &text)? {
                        abgewiesen = abgewiesen.saturating_add(1);
                        continue;
                    }
                    fertig = fertig.saturating_add(1);
                }
            }
        }
    }
    Ok((fest, fertig, abgewiesen))
}

fn grund(tag: Datum, t: &These) -> String {
    let s = &t.szenario;
    format!(
        "{tag} {:?}\nAnlass {}\nRisiko {}\nEingepreist {}\nBasis {}\nGegenfall {}\nSignal {}\nWiderlegung {}\nPlan {}\nDann {}",
        t.wer,
        zitiere(&s.anlass),
        zitiere(s.risiko),
        zitiere(&s.eingepreist),
        zitiere(&s.basis),
        zitiere(&s.gegenfall),
        zitiere(&s.signal),
        zitiere(&s.widerlegung),
        zitiere(s.plan),
        zitiere(s.dann)
    )
}

enum Sicherung {
    ZuSpaet,
    Konflikt,
    Fest,
}

fn sichern(
    pfad: &Path,
    tag: Datum,
    t: &These,
    f: &Frist,
    stand: &Stand<'_>,
) -> Result<Sicherung, String> {
    let fall = Fall {
        isin: &t.szenario.isin,
        start: t.start,
        ziel: f.ziel,
        monate: f.monate,
        nr: t.nr,
        regel: None,
        besser: f.ergebnis.as_ref().ok().map(|m| m.besser),
    };
    let chance = u64::from(f.chance);
    let Ok(beleg) = ablage::lesen(pfad, &fall, stand) else {
        return Ok(Sicherung::Konflikt);
    };
    if let Some((zeit, alt)) = beleg {
        if zeit.frankfurt_tag().is_none_or(|d| d < tag)
            || alt.chance != chance
            || alt.grund != grund(tag, t)
        {
            return Ok(Sicherung::Konflikt);
        }
        return Ok(Sicherung::Fest);
    }
    if stand.zeit.frankfurt_tag().is_none_or(|d| d >= t.start) || f.ergebnis.is_ok() {
        return Ok(Sicherung::ZuSpaet);
    }
    std::fs::create_dir_all(pfad).map_err(|e| e.to_string())?;
    ablage::festhalten(
        pfad,
        &fall,
        stand,
        &Tipp {
            chance,
            basis: 50,
            grund: grund(tag, t),
        },
    )?;
    Ok(Sicherung::Fest)
}

fn aufloesen(pfad: &Path, text: &str) -> Result<bool, String> {
    let Ok(beleg) = datei(pfad, 1024) else {
        return Ok(false);
    };
    if let Some(alt) = beleg {
        return Ok(alt == text);
    }
    let mut neu = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pfad)
        .map_err(|e| e.to_string())?;
    neu.write_all(text.as_bytes())
        .and_then(|()| neu.sync_all())
        .map(|()| true)
        .map_err(|e| e.to_string())
}
