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
            p.with_extension("txt").is_file() && p.with_extension("start").is_file()
        })
        && lies(&pfad.join("start.fix")).is_ok_and(|s| s.contains(" S4-v1:"))
}

fn wahl(text: &str) -> bool {
    text == "kein-kauf" || Isin::neu(text).is_ok_and(|i| boerse_von(&i).is_some())
}

pub(super) fn plan(
    t: &super::lieferung::Tag<'_>,
    option: &str,
    start: Zeitpunkt,
    jetzt: Option<Zeitpunkt>,
) -> Ergebnis<(String, String)> {
    let tag = t.datum;
    let (teil, modell) = option.split_once(':').ok_or(BRUCH)?;
    let pfad = quelle(t.pfad, tag).ok_or(BRUCH)?;
    let original = lies(&pfad.with_extension("txt"))?;
    let felder: Vec<_> = original.split('|').collect();
    let [
        "S4-v1",
        datum,
        zeit,
        wer,
        nr,
        id,
        fest,
        amt,
        termine,
        warnung,
    ] = felder.as_slice()
    else {
        return Err(BRUCH);
    };
    let vor = Boerse::Xetra.bezugstag(tag).ok_or(BRUCH)?;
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
        || ![amt, termine, warnung].into_iter().all(|w| wahl(w))
    {
        return Err("S4-Abendbeleg unvollständig oder abweichend");
    }
    let neu = match teil {
        "Termine" => termine,
        "Gewinnwarnungen" => warnung,
        _ => return Err(BRUCH),
    };
    let fall = sha256_hex(original.as_bytes());
    let arm = |name: &str, wert: &str| sha256_hex(format!("{fall}|{name}|{wert}").as_bytes());
    let zeile = format!(
        "{}{} {} {} {} {fall}",
        t.kopf,
        t.versionen.0,
        t.versionen.1,
        arm("Bestand", amt),
        arm(teil, neu)
    );
    let grenze = Zeitpunkt::frankfurt(tag, 9, 0, 0).ok_or(BRUCH)?;
    let darf = jetzt.is_some_and(|z| z.frankfurt_tag() == Some(tag) && z < grenze);
    binde_mit(
        &t.pfad.join(format!("{tag}.plan")),
        &zeile,
        darf,
        &[
            (format!("lokale-ki/s4-{vor}.txt"), vor, original.clone()),
            (format!("lokale-ki/s4-{vor}.start"), vor, (*fest).to_owned()),
        ],
    )?;
    let fix = t.pfad.join(format!("{tag}.fix"));
    if !darf || fix.try_exists().map_err(|_| BRUCH)? {
        let fix = lies(&fix)?;
        if fix.split_once(' ').map(|(_, s)| s) != Some(zeile.as_str()) {
            return Err(BRUCH);
        }
    }
    Ok(((*amt).to_owned(), (*neu).to_owned()))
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
        assert!(super::plan(&pruefung, &option, zeit(tag, 8)?, Some(zeit(mo, 9)?)).is_err());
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
