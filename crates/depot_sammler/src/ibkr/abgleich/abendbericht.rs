//! Der Abgleich belegt seinen Kurzbericht im selben Journaleintrag. Nach einem Abbruch
//! vor der Übergabe kann der nächste Lauf den Postausgang daraus wiederherstellen.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io;
use std::path::Path;

use depot_journal::postausgang::{Abendstand, Meldebereich, abendbericht};
use depot_kern::ibkr_papier::{
    ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_OK, MAX_AUSFUEHRUNGEN,
};
use depot_kern::{Boerse, Datum};

use super::ausfuehrungen::{Fehler, Nachweis};

const BELEG: &str = "IBKR-Papier-Abendbericht: ";

pub(super) fn ergaenze_beleg(
    text: &mut String,
    halt: bool,
    ausfuehrungen: Option<&Result<Nachweis, Fehler>>,
) {
    let _ = write!(text, "{ABGLEICH_FELDTRENNER}{BELEG}");
    if halt {
        text.push_str("halt");
    } else if let Some(Ok(nachweis)) = ausfuehrungen {
        if let Some((kaeufe, verkaeufe)) = nachweis.geschaefte {
            let _ = write!(text, "{kaeufe} {verkaeufe}");
        } else {
            text.push_str("anzahl-unklar");
        }
    } else {
        text.push_str("nachweis-fehlt");
    }
}

fn aus_beleg(text: &str) -> Option<Abendstand> {
    let (kopf, rest) = text.split_once(ABGLEICH_FELDTRENNER)?;
    let titel = kopf.split_once(". ").map_or(kopf, |(titel, _)| titel);
    let status = rest
        .rsplit(ABGLEICH_FELDTRENNER)
        .next()?
        .strip_prefix(BELEG)?;
    match (titel, status) {
        (ABGLEICH_HALT, "halt") => Some(Abendstand::Halt),
        (ABGLEICH_OK, "anzahl-unklar") => Some(Abendstand::AnzahlUnklar),
        (ABGLEICH_OK, "nachweis-fehlt") => Some(Abendstand::AusfuehrungsnachweisFehlt),
        (ABGLEICH_OK, zahlen) => {
            let (kaeufe, verkaeufe) = zahlen.split_once(' ')?;
            let kaeufe = kaeufe.parse::<usize>().ok()?;
            let verkaeufe = verkaeufe.parse::<usize>().ok()?;
            (kaeufe.checked_add(verkaeufe)? <= MAX_AUSFUEHRUNGEN)
                .then_some(Abendstand::Abgeglichen { kaeufe, verkaeufe })
        }
        _ => None,
    }
}

pub(super) fn belegte_tage(beobachtungen: &[(Datum, String)]) -> BTreeMap<Datum, Abendstand> {
    let mut tage = BTreeMap::new();
    for (tag, text) in beobachtungen {
        if let Some(stand) = aus_beleg(text)
            && Boerse::Xetra.handelstag(*tag)
        {
            tage.entry(*tag).or_insert(stand);
        }
    }
    tage
}

pub(super) fn uebergebe(daten: &Path, berichte: BTreeMap<Datum, Abendstand>) -> io::Result<()> {
    for (tag, stand) in berichte {
        abendbericht(daten, Meldebereich::Papier, tag, stand)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::Journal;
    use std::fs;

    #[test]
    fn nur_belegte_abende_nach_neustart_auch_fuer_den_vortag() -> Result<(), String> {
        let wurzel = std::env::temp_dir().join(format!("u4-abgleich-{}", std::process::id()));
        fs::create_dir(&wurzel).map_err(|e| e.to_string())?;
        let journalpfad = wurzel.join("journal.txt");
        let tag = Datum::lies("2026-12-07").ok_or("Tag")?;
        let folgetag = tag.plus_tage(1).ok_or("Folgetag")?;
        let samstag = tag.plus_tage(5).ok_or("Samstag")?;
        let ausgang = wurzel.join("postausgang");
        Journal::einrichten(&journalpfad).map_err(|e| format!("{e:?}"))?;
        let mut journal = Journal::oeffnen(&journalpfad).map_err(|e| format!("{e:?}"))?;
        let mut ok = format!("{ABGLEICH_OK}. Privater Rohtext DU1234 http://beispiel 99 €");
        let nachweis = Ok(Nachweis {
            zeit: depot_kern::Zeitpunkt::frankfurt(tag, 20, 0, 0).ok_or("Zeit")?,
            ids: std::collections::BTreeSet::new(),
            geschaefte: Some((2, 0)),
        });
        ergaenze_beleg(&mut ok, false, Some(&nachweis));
        let mut halt = ABGLEICH_HALT.to_owned();
        ergaenze_beleg(&mut halt, true, None);
        // Vormittag und Altbestände haben keinen neuen Abendbeleg.
        for (t, text) in [
            (tag, ABGLEICH_OK),
            (tag, &ok),
            (tag, &halt),
            (samstag, &ok),
            (folgetag, &halt),
        ] {
            journal.beobachte(t, text).map_err(|e| format!("{e:?}"))?;
        }
        drop(journal); // Abbruch zwischen dem bestätigten Beleg und der Übergabe.
        assert!(!ausgang.exists());
        fs::write(&ausgang, "blockiert").map_err(|e| e.to_string())?;
        let journal = Journal::oeffnen(&journalpfad).map_err(|e| format!("{e:?}"))?;
        let tage = belegte_tage(journal.stand().beobachtungen());
        drop(journal);
        assert_eq!(tage.len(), 2);
        assert!(uebergebe(&wurzel, tage.clone()).is_err());
        fs::remove_file(&ausgang).map_err(|e| e.to_string())?;
        uebergebe(&wurzel, tage).map_err(|e| e.to_string())?;
        let brief = fs::read_to_string(ausgang.join(format!("{tag}_abendbericht.json")))
            .map_err(|e| e.to_string())?;
        assert!(brief.contains("2 Käufe, 0 Verkäufe"));
        assert!(
            !["http", "DU1234", "€"]
                .iter()
                .any(|wert| brief.contains(wert))
        );
        let brief = fs::read_to_string(ausgang.join(format!("{folgetag}_abendbericht.json")))
            .map_err(|e| e.to_string())?;
        assert!(brief.contains("Halt – Abgleich fehlgeschlagen"));
        fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }
}
