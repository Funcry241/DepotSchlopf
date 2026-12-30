//! Nur die bereits gespeicherte lokale Dreierprobe des letzten Xetra-Tags.
//! Der Plan bezeichnet eine Wahl, niemals eine Ausführung oder einen Gewinn.
use super::{
    BRUCH, Boerse, Datum, Ergebnis, Path, Verfahren, Zeitpunkt, binde_mit, lies, rechnung,
    sha256_hex,
};
use depot_kern::{Isin, liste::boerse_von};

pub(super) fn trenne(text: &str, art: Verfahren) -> Ergebnis<(&str, Option<&str>)> {
    let Some((rest, option)) = text.split_once(" S4-v1:") else {
        return Ok((text, None));
    };
    let (teil, modell) = option.split_once(':').ok_or(BRUCH)?;
    if art != Verfahren::Lernteil
        || !matches!(teil, "Termine" | "Gewinnwarnungen")
        || !rechnung::hash(modell)
    {
        return Err(BRUCH);
    }
    Ok((rest, Some(option)))
}

fn quelle(pfad: &Path, tag: Datum) -> Option<std::path::PathBuf> {
    let daten = pfad.parent()?.parent()?.parent()?;
    Some(
        daten
            .join("lokale-ki")
            .join(format!("s4-{}", Boerse::Xetra.bezugstag(tag)?)),
    )
}

pub(super) fn vorhanden(pfad: &Path, tag: Datum) -> bool {
    pfad.ends_with("S4")
        && quelle(pfad, tag).is_some_and(|p| {
            (p.with_extension("txt").is_file() || p.with_extension("ausfall").is_file())
                && p.with_extension("start").is_file()
        })
        && lies(&pfad.join("start.fix")).is_ok_and(|s| s.contains(" S4-v1:"))
}

pub(super) fn nachholen(pfad: &Path, tag: Datum, jetzt: Zeitpunkt) -> bool {
    pfad.ends_with("S4")
        && Zeitpunkt::frankfurt(tag, 9, 0, 0).is_some_and(|z| jetzt >= z)
        && Boerse::Xetra.schluss(tag).is_some_and(|z| jetzt < z)
        && quelle(pfad, tag).is_some_and(|p| {
            p.with_extension("start").is_file() && !p.with_extension("txt").is_file()
        })
        && lies(&pfad.join("start.fix")).is_ok_and(|s| s.contains(" S4-v1:"))
}

fn wahl(text: &str) -> bool {
    text == "kein-kauf" || Isin::neu(text).is_ok_and(|i| boerse_von(&i).is_some())
}

pub(super) enum Plan {
    Vergleich(String, String),
    Ausfall(String),
}

pub(super) fn plan(
    t: &super::lieferung::Tag<'_>,
    option: &str,
    start: Zeitpunkt,
    jetzt: Option<Zeitpunkt>,
    ausfall_erlaubt: Ergebnis<()>,
) -> Ergebnis<Plan> {
    let tag = t.datum;
    let (teil, modell) = option.split_once(':').ok_or(BRUCH)?;
    let pfad = quelle(t.pfad, tag).ok_or(BRUCH)?;
    let vor = Boerse::Xetra.bezugstag(tag).ok_or(BRUCH)?;
    let fest = lies(&pfad.with_extension("start"))?;
    if !rechnung::hash(&fest) {
        return Err(BRUCH);
    }
    let wurzel = t.pfad.ancestors().nth(3).ok_or(BRUCH)?;
    let grenze = Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or(BRUCH)?;
    let nachfrist =
        jetzt.is_some_and(|z| z >= grenze && Boerse::Xetra.schluss(tag).is_some_and(|s| z < s));
    let vorhanden = |ende: &str| pfad.with_extension(ende).try_exists().map_err(|_| BRUCH);
    if nachfrist && !vorhanden("txt")? && !vorhanden("ausfall")? {
        for ende in ["plan", "fix", "roh", "netto", "alt", "neu", "in"] {
            if t.pfad
                .join(format!("{tag}.{ende}"))
                .try_exists()
                .map_err(|_| BRUCH)?
            {
                return Err(BRUCH);
            }
        }
        depot_journal::lernstand::ausfall::vormerken(wurzel, vor, "unvollendet")
            .map_err(|_| BRUCH)?;
    }
    let ende = match (vorhanden("txt")?, vorhanden("ausfall")?) {
        (true, false) => "txt",
        (false, true) => "ausfall",
        _ => return Err("S4-Abendbeleg fehlt oder ist widersprüchlich"),
    };
    let original = lies(&pfad.with_extension(ende))?;
    let fall = sha256_hex(original.as_bytes());
    let (plan, arme) = if ende == "ausfall" {
        let hash = sha256_hex(format!("{fest}\n").as_bytes());
        let grund = depot_journal::lernstand::ausfall::grund(&original, vor, &hash).ok_or(BRUCH)?;
        ausfall_erlaubt?;
        (Plan::Ausfall(original.clone()), format!("Ausfall-{grund}"))
    } else {
        let felder: Vec<_> = original.split('|').collect();
        let [art, datum, zeit, wer, nr, id, fest, werte @ ..] = felder.as_slice() else {
            return Err(BRUCH);
        };

        let frage = Zeitpunkt::lies(zeit).ok_or(BRUCH)?;
        if Datum::lies(datum) != Some(vor)
            || frage.frankfurt_tag() != Some(vor)
            || frage < start
            || frage >= Boerse::Xetra.schluss(vor).ok_or(BRUCH)?
            || !matches!(*wer, "maus" | "dachs")
            || nr.parse::<u64>().is_err()
            || *id != modell
            || !rechnung::hash(fest)
            || lies(&pfad.with_extension("start"))? != *fest
        {
            return Err("S4-Abendbeleg unvollständig oder abweichend");
        }

        match (*art, werte) {
            ("S4-v1", [amt, termine, warnung]) if werte.iter().all(|w| wahl(w)) => {
                let neu = match teil {
                    "Termine" => termine,
                    "Gewinnwarnungen" => warnung,
                    _ => return Err(BRUCH),
                };
                let arm =
                    |name: &str, wert: &str| sha256_hex(format!("{fall}|{name}|{wert}").as_bytes());
                (
                    Plan::Vergleich((*amt).to_owned(), (*neu).to_owned()),
                    format!("{} {}", arm("Bestand", amt), arm(teil, neu)),
                )
            }

            _ => return Err(BRUCH),
        }
    };
    let zeile = format!(
        "{}{} {} {arme} {fall}",
        t.kopf, t.versionen.0, t.versionen.1
    );
    let darf = jetzt.is_some_and(|z| z.frankfurt_tag() == Some(tag) && z < grenze)
        || (nachfrist && arme == "Ausfall-unvollendet");
    binde_mit(
        &t.pfad.join(format!("{tag}.plan")),
        &zeile,
        darf,
        &[
            (format!("lokale-ki/s4-{vor}.{ende}"), vor, original.clone()),
            (format!("lokale-ki/s4-{vor}.start"), vor, fest),
        ],
    )?;
    let fix = t.pfad.join(format!("{tag}.fix"));
    if !darf || fix.try_exists().map_err(|_| BRUCH)? {
        let fix = lies(&fix)?;
        if fix.split_once(' ').map(|(_, s)| s) != Some(zeile.as_str()) {
            return Err(BRUCH);
        }
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::super::{Art, Schreiber, Stand};
    use super::*;
    #[test]
    fn abendquelle_nur_fuer_vorab_gewaehlten_lernteil() {
        let modell = sha256_hex(b"Modell");
        let text = format!("Start S4-v1:Gewinnwarnungen:{modell}");
        assert!(trenne(&text, Verfahren::Lernteil).is_ok());
        assert!(trenne(&text, Verfahren::Quellen).is_err());
        assert!(
            trenne(
                &text.replace("Gewinnwarnungen", "Sieger"),
                Verfahren::Lernteil
            )
            .is_err()
        );
        assert!(trenne("Start S4-v1:Termine:?", Verfahren::Lernteil).is_err());
    }
    #[test]
    fn nur_echte_vorherige_dreierprobe_ohne_erfundene_fuellungen() -> Result<(), String> {
        let basis = std::env::temp_dir().join(format!(
            "s4-plan-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos()
        ));
        let io = |e: std::io::Error| e.to_string();
        let weg = basis.join("papier/bewaehrung/S4");
        let lokal = basis.join("lokale-ki");
        std::fs::create_dir_all(&weg).map_err(io)?;
        std::fs::create_dir(&lokal).map_err(io)?;
        let tag = Datum::neu(2026, 1, 9).ok_or("Tag")?;
        let mo = tag.plus_tage(3).ok_or("Tag")?;
        let zeit = |d, h| Zeitpunkt::frankfurt(d, h, 0, 0).ok_or("Zeit");
        let modell = sha256_hex(b"Modell");
        let fest = sha256_hex(b"Frage");
        let start = format!(
            "S4 {tag} Start 1 2 4 5 100 {} S4-v1:Termine:{modell}\n",
            sha256_hex(super::super::s4::REGEL.as_bytes())
        );
        std::fs::write(weg.join("start.in"), start).map_err(io)?;
        let buch = [(Art::Abschluss, format!("{tag};100;abschluss"))];
        let stand = Stand::default();
        let tick = |d, h| -> Result<(), String> {
            Schreiber::default().aktualisiere(&basis, &stand, &buch, zeit(d, h)?);
            Ok(())
        };
        tick(tag, 8)?;
        tick(tag, 19)?;
        let sperre = lokal.join(format!("s4-{tag}.start"));
        let protokoll = lokal.join(format!("s4-{tag}.txt"));
        let plan = weg.join(format!("{mo}.plan"));
        let quelle = format!(
            "S4-v1|{tag}|{}|maus|17|{modell}|{fest}|kein-kauf|DE0007164600|kein-kauf\n",
            zeit(tag, 10)?
        );
        std::fs::write(&protokoll, &quelle).map_err(io)?;
        tick(mo, 6)?;
        assert!(!plan.exists());
        std::fs::write(&sperre, format!("{fest}\n")).map_err(io)?;
        std::fs::write(
            &protokoll,
            quelle.replace(&modell, &sha256_hex(b"Anderes Modell")),
        )
        .map_err(io)?;
        tick(mo, 7)?;
        assert!(!plan.exists());
        std::fs::write(&protokoll, &quelle).map_err(io)?;
        let pruefung = super::super::lieferung::Tag {
            stand: &stand,
            pfad: &weg,
            datum: mo,
            kopf: "S4 vorläufig ",
            versionen: (4, 5),
            kapital: (super::super::Cent(100), super::super::Cent(100)),
        };
        let option = format!("Termine:{modell}");
        assert!(
            super::plan(
                &pruefung,
                &option,
                zeit(tag, 8)?,
                Some(zeit(mo, 9)?),
                Ok(())
            )
            .is_err()
        );
        assert!(!plan.exists());
        tick(mo, 8)?;
        let gebunden = lies(&plan)?;
        let fall = sha256_hex(quelle.trim_end().as_bytes());
        assert!(gebunden.ends_with(&format!(
            "{} {fall}",
            sha256_hex(format!("{fall}|Termine|DE0007164600").as_bytes())
        )));
        assert!(weg.join(format!("{mo}.fix")).is_file());
        std::fs::write(&protokoll, quelle.replace("DE0007164600", "kein-kauf")).map_err(io)?;
        tick(mo, 19)?;
        assert_eq!(lies(&plan)?, gebunden);
        for ende in ["alt", "neu", "in", "roh", "netto"] {
            assert!(!weg.join(format!("{mo}.{ende}")).exists());
        }
        std::fs::remove_dir_all(basis).map_err(io)
    }
}
