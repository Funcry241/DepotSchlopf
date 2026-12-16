//! Konservative Wertzuordnung aus dem Titel eines Nachrichtenbelegs.

use depot_kern::{Isin, liste::Wert};

#[derive(Debug)]
struct Wort {
    klein: String,
    gross: bool,
    angeschlossen: bool,
}

fn woerter(text: &str) -> Vec<Wort> {
    let mut woerter = Vec::new();
    let mut start = None;
    let mut zuletzt = 0;
    for (pos, zeichen) in text
        .char_indices()
        .chain(std::iter::once((text.len(), '\0')))
    {
        if zeichen.is_alphanumeric() {
            start.get_or_insert(pos);
        } else if let Some(von) = start.take()
            && let Some(original) = text.get(von..pos)
        {
            let angeschlossen = text.get(zuletzt..von).is_some_and(|luecke| {
                !luecke.is_empty() && luecke.chars().all(char::is_whitespace)
            });
            woerter.push(Wort {
                klein: original.to_lowercase(),
                gross: original.starts_with(char::is_uppercase),
                angeschlossen,
            });
            zuletzt = pos;
        }
    }
    woerter
}

fn name_im_titel(titel: &[Wort], name: &str) -> bool {
    if name.chars().count() < 3 {
        return false;
    }
    let muster = woerter(name);
    !muster.is_empty()
        && titel
            .windows(muster.len())
            .enumerate()
            .any(|(index, fenster)| {
                fenster.iter().zip(&muster).all(|(a, b)| a.klein == b.klein)
                    && !namensfortsetzung(titel, index.saturating_add(muster.len()))
            })
}

fn namensfortsetzung(titel: &[Wort], index: usize) -> bool {
    let Some(wort) = titel.get(index) else {
        return false;
    };
    if !wort.angeschlossen {
        return false;
    }
    // Eine Rechtsform kann einen Firmennamen abschließen. Ein anschließendes
    // großgeschriebenes Wort bleibt auch nach der Rechtsform mehrdeutig.
    let index = if matches!(wort.klein.as_str(), "ag" | "se" | "inc" | "plc" | "corp") {
        index.saturating_add(1)
    } else {
        index
    };
    titel
        .get(index)
        .is_some_and(|danach| danach.angeschlossen && danach.gross)
}

pub(super) fn genannte_werte(titel: &str, werte: &[Wert]) -> (Vec<Isin>, bool) {
    // Der vorhandene Wertbezug liefert mögliche Treffer anhand der Beobachtungsliste.
    let moeglich = crate::nachricht_wertnennungen(titel, werte);
    let titel = woerter(titel);
    let eindeutig: Vec<_> = werte
        .iter()
        .filter(|wert| moeglich.contains(&wert.isin))
        .filter(|wert| {
            let isin = wert.isin.als_str().to_lowercase();
            let kuerzel = wert.kuerzel.strip_suffix(".DEX").unwrap_or(&wert.kuerzel);
            titel.iter().any(|wort| wort.klein == isin)
                || name_im_titel(&titel, &wert.name)
                || name_im_titel(&titel, kuerzel)
        })
        .map(|wert| wert.isin.clone())
        .collect();
    let namensanschluss_unklar = eindeutig.len() < moeglich.len();
    (eindeutig, namensanschluss_unklar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::{Boerse, liste::pruefe_liste};

    #[test]
    fn namensfortsetzung_wird_allgemein_geprueft() -> Result<(), String> {
        let werte = pruefe_liste(&[
            ("DE0007236101", Boerse::Xetra, "SIE.DEX", "Siemens"),
            ("DE0005140008", Boerse::Xetra, "DBK.DEX", "Deutsche Bank"),
            ("DE000BASF111", Boerse::Xetra, "BAS.DEX", "BASF"),
        ])?;
        let bezug = |titel| {
            genannte_werte(titel, &werte)
                .0
                .into_iter()
                .map(|isin| isin.als_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert!(bezug("Siemens Energy erhält Großauftrag").is_empty());
        assert!(genannte_werte("Siemens Aktie im Plus", &werte).1);
        assert!(!genannte_werte("Wetter bleibt wechselhaft", &werte).1);
        assert!(bezug("SIEMENS ENERGY ERHÄLT GROSSAUFTRAG").is_empty());
        assert_eq!(bezug("Siemens meldet Zahlen"), ["DE0007236101"]);
        assert_eq!(bezug("Siemens AG meldet Zahlen"), ["DE0007236101"]);
        assert_eq!(bezug("Siemens-Aktie legt zu"), ["DE0007236101"]);
        assert_eq!(
            bezug("Deutsche Bank Research senkt Ziel für BASF"),
            ["DE000BASF111"]
        );
        assert_eq!(
            bezug("SIEMENS ENERGY / DE0007236101 BASISWERT"),
            ["DE0007236101"]
        );
        Ok(())
    }
}
