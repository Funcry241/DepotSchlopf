//! Konservative Wertzuordnung aus dem Titel eines Nachrichtenbelegs.

use depot_kern::{Isin, liste::Wert};

pub(super) fn genannte_werte(quelle: &str, titel: &str, werte: &[Wert]) -> (Vec<Isin>, bool) {
    let bezug = depot_sim::firmenbezug::zuordnung(quelle, titel, werte);
    let genannt = werte
        .iter()
        .filter(|w| bezug.bestaetigt.contains_key(&w.isin))
        .map(|w| w.isin.clone())
        .collect();
    (genannt, !bezug.unklar.is_empty())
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
            genannte_werte("", titel, &werte)
                .0
                .into_iter()
                .map(|isin| isin.als_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert!(bezug("Siemens Energy erhält Großauftrag").is_empty());
        assert_eq!(bezug("Siemens Aktie im Plus"), ["DE0007236101"]);
        assert!(!genannte_werte("", "Wetter bleibt wechselhaft", &werte).1);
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
