//! Reine Anzeige. Die Freigabe bleibt an den gemeinsamen Journalbeleg gebunden.
use super::{Anzeigenstand, Praxisprobe, Probenstand};
use depot_lage::html::maskiere;
use std::fmt::Write as _;

pub(super) fn links(stand: &Anzeigenstand, proben: Probenstand, frei: bool) -> String {
    use Anzeigenstand as A;
    use Praxisprobe::{FuellungVollstaendigLesendBelegt, Journalbeleg};
    let mut html = String::new();
    let mut zeile = |ziel: &str, text: &str| {
        let _ = write!(
            html,
            r#"<li><a href="/papier/einrichtung#{ziel}">{}</a></li>"#,
            maskiere(text)
        );
    };
    let abgleich = "ibkr-abgleich";
    let details = "ibkr-abgleich-details";
    let hilfe = "papierabgleich-hilfe";
    match stand {
        A::Journalhalt => zeile(hilfe, "Papierjournal angehalten. Ursache prüfen."),
        A::Fehlgeschlagen => zeile(hilfe, "Papierabgleich fehlgeschlagen. Ursache prüfen."),
        A::Bereichshalt(_) => zeile(abgleich, "Papiergeld angehalten. Halt prüfen."),
        _ => {}
    }
    match proben {
        Probenstand::NichtPruefbar(grund) => {
            let ziel = if matches!(stand, A::KeinAbgleich | A::KontoFehltNachHalt) {
                "ibkr-papierkonto"
            } else {
                abgleich
            };
            zeile(
                ziel,
                &format!("Papierproben derzeit nicht prüfbar. {grund}"),
            );
        }
        Probenstand::Gelesen(_, _) if !frei => {
            zeile(details, "Papierproben nach dem laufenden Vorgang prüfen.");
        }
        Probenstand::Gelesen(storno, fuellung) => {
            let storniert = matches!(storno, Journalbeleg);
            let voll = matches!(fuellung, Journalbeleg | FuellungVollstaendigLesendBelegt);
            if !storniert {
                zeile(details, "Storno noch nicht bestätigt.");
            }
            if !voll {
                zeile(details, "Vollständige Ausführung noch nicht bestätigt.");
            }
            if !storniert || !voll {
                zeile(details, "Nachabgleich erst nach beiden Proben prüfbar.");
            } else if !matches!(
                stand,
                A::Journalhalt | A::Fehlgeschlagen | A::Bereichshalt(_)
            ) {
                zeile(
                    abgleich,
                    "Nach der letzten Probe ist kein gültiger Nachabgleich bestätigt. Offene Aufträge und Journal prüfen.",
                );
            }
        }
    }
    html
}

pub(crate) fn liste(zeilen: &str) -> String {
    format!(
        r#"<ul>{zeilen}<li><a href="/papier/einrichtung#papierpraxis">Praxistage separat prüfen · Stand hier nicht belegt.</a></li></ul>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use Praxisprobe::{FuellungVollstaendigLesendBelegt, Journalbeleg, Offen};
    use Probenstand::Gelesen;

    #[test]
    fn fehlende_proben_einzeln() {
        for (s, f, storno, voll) in [
            (Offen, Offen, true, true),
            (Journalbeleg, Offen, false, true),
            (Offen, Journalbeleg, true, false),
        ] {
            let html = links(&Anzeigenstand::Noetig, Gelesen(s, f), true);
            assert_eq!(html.contains("Storno noch"), storno);
            assert_eq!(html.contains("Vollständige Ausführung"), voll);
            assert!(html.contains("#ibkr-abgleich-details"));
            assert!(html.contains("erst nach beiden Proben"));
        }
    }

    #[test]
    fn nachabgleich_mit_und_ohne_hilfe() {
        for f in [Journalbeleg, FuellungVollstaendigLesendBelegt] {
            let proben = Gelesen(Journalbeleg, f);
            let html = links(&Anzeigenstand::Noetig, proben, true);
            assert!(html.contains("#ibkr-abgleich\""));
            assert!(html.contains("Nachabgleich"));
            assert!(!html.contains("papierabgleich-hilfe"));
            for stand in [Anzeigenstand::Journalhalt, Anzeigenstand::Fehlgeschlagen] {
                assert!(links(&stand, proben, true).contains("#papierabgleich-hilfe"));
            }
        }
    }

    #[test]
    fn kein_geratener_probenstand_oder_tageszaehler() {
        let stand = Anzeigenstand::JournalUnlesbar;
        let html = links(&stand, Probenstand::NichtPruefbar("<Fehler>"), true);
        assert!(html.contains("nicht prüfbar") && !html.contains("<Fehler>"));
        assert!(!html.contains("Storno"));
        let wartet = links(&Anzeigenstand::Laeuft, Gelesen(Offen, Offen), false);
        assert!(wartet.contains("laufenden Vorgang") && !wartet.contains("Storno"));
        let separat = liste("");
        assert!(separat.contains("#papierpraxis") && !separat.contains("von 5"));
    }
}
