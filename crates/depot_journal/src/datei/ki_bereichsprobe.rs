use super::{Journal, JournalFehler, KiKontobereich, fs};
use crate::{Art, KiZweck, inhalt_fuer, vermerk_fuer};
use depot_kern::modelle::BeraterEinstellung;
use depot_kern::{BeraterId, Cent, Datum};
use depot_ki::{KiDeckel, KiGrenzen, Sperre};
use std::path::{Path, PathBuf};
use std::sync::Barrier;

const BERATER: BeraterId = BeraterId::Dachs;

fn journalpfad(fall: &str) -> Result<PathBuf, String> {
    let ordner =
        std::env::temp_dir().join(format!("depot-ki-bereich-{}-{fall}", std::process::id()));
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    Ok(ordner.join("journal.txt"))
}

#[test]
fn echtprofil_gibt_ohne_hello_keine_aufruferlaubnis() -> Result<(), String> {
    let pfad = journalpfad("echt-aus")?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let datum = Datum::neu(2026, 11, 30).ok_or("Datum")?;
    let vorab = journal.bestaetigt();
    let einstellung = Some(BeraterEinstellung::standard(BERATER));
    let zweck = KiZweck::Erstmeinung;
    let sperre =
        journal.pruefe_ki_im_bereich(KiKontobereich::Echt, BERATER, datum, 1, zweck, einstellung);
    assert!(matches!(sperre, Err(Sperre::Kassenbuch(ref text)) if text.contains("Windows Hello")));
    assert_eq!(
        journal
            .reserviere_ki_im_bereich(KiKontobereich::Echt, BERATER, datum, 1, zweck, einstellung)
            .err(),
        sperre.err()
    );
    assert_eq!(journal.bestaetigt(), vorab);
    assert!(journal.stand().ki().buchungen().is_empty());
    drop(journal);
    fs::remove_dir_all(pfad.parent().ok_or("Journalordner")?).map_err(|e| e.to_string())
}

#[derive(Debug, PartialEq, Eq)]
enum Ergebnis {
    Gebucht,
    Belegt,
    Gesperrt(Sperre),
}

fn versuche_reservierung(
    start: &Barrier,
    pfad: &Path,
    bereich: KiKontobereich,
    datum: Datum,
) -> Result<Ergebnis, String> {
    start.wait();
    let mut journal = match Journal::oeffnen(pfad) {
        Ok(journal) => journal,
        Err(JournalFehler::Belegt) => return Ok(Ergebnis::Belegt),
        Err(grund) => return Err(format!("{grund:?}")),
    };
    let zweck = KiZweck::Erstmeinung;
    let ergebnis = match bereich {
        KiKontobereich::Papier => {
            journal.reserviere_ki_im_bereich(bereich, BERATER, datum, 2, zweck, None)
        }
        // Simuliert eine bereits erteilte E3-Freigabe ausschließlich in dieser Gegenprobe.
        // Im Betrieb verweigert die öffentliche Methode echte Aufruferlaubnisse.
        KiKontobereich::Echt => {
            journal.reserviere_aus_gemeinsamem_budget(BERATER, datum, 2, zweck, None)
        }
    };
    Ok(match ergebnis {
        Ok(_) => Ergebnis::Gebucht,
        Err(grund) => Ergebnis::Gesperrt(grund),
    })
}

#[test]
fn beide_kontobereiche_konkurrieren_am_monats_und_jahresrest() -> Result<(), String> {
    let limite = KiGrenzen::standard();
    let kosten = KiDeckel::standard(BERATER)
        .hoechstkosten()
        .ok_or("Höchstkosten")?;
    for (fall, tag_alt, monat, tag, budget, sperre) in [
        (
            "monat",
            "2026-11-02",
            11,
            30,
            limite.kosten_je_monat(),
            Sperre::MonatsbudgetErschoepft,
        ),
        (
            "jahr",
            "2026-01-02",
            12,
            31,
            limite.kosten_je_jahr(),
            Sperre::JahresbudgetErschoepft,
        ),
    ] {
        let pfad = journalpfad(fall)?;
        let datum = Datum::neu(2026, monat, tag).ok_or("Datum")?;
        let historisch = budget.checked_sub(kosten).ok_or("Altbudget")?;
        let buchung = format!("Dachs;{tag_alt};1;{}", historisch.0);
        let inhalt = inhalt_fuer(&[(Art::KiGrenzen, &"0".repeat(64)), (Art::Ki, &buchung)]);
        fs::write(&pfad, &inhalt).map_err(|e| e.to_string())?;
        fs::write(
            pfad.with_extension("vermerk"),
            vermerk_fuer(&inhalt, 0).ok_or("Vermerk")?,
        )
        .map_err(|e| e.to_string())?;

        let start = Barrier::new(2);
        let (papier, echt) = std::thread::scope(|s| -> Result<_, String> {
            let papier =
                s.spawn(|| versuche_reservierung(&start, &pfad, KiKontobereich::Papier, datum));
            let echt =
                s.spawn(|| versuche_reservierung(&start, &pfad, KiKontobereich::Echt, datum));
            Ok((
                papier.join().map_err(|_| "Papier-Thread")??,
                echt.join().map_err(|_| "Echt-Thread")??,
            ))
        })?;
        let nicht_gebucht = |e| e == Ergebnis::Belegt || e == Ergebnis::Gesperrt(sperre.clone());
        if papier == Ergebnis::Gebucht {
            assert!(nicht_gebucht(echt), "{fall}");
        } else {
            assert_eq!(echt, Ergebnis::Gebucht, "{fall}");
            assert!(nicht_gebucht(papier), "{fall}");
        }

        let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let buchungen = journal.stand().ki().buchungen();
        assert_eq!(buchungen.len(), 2, "{fall}");
        assert_eq!(
            buchungen
                .iter()
                .try_fold(Cent::NULL, |s, b| s.checked_add(b.reserviert)),
            Some(budget),
            "{fall}"
        );
        assert_eq!(
            journal.reserviere(BERATER, datum, 2).err(),
            Some(sperre),
            "{fall}"
        );
        drop(journal);
        fs::remove_dir_all(pfad.parent().ok_or("Journalordner")?).map_err(|e| e.to_string())?;
    }
    Ok(())
}
