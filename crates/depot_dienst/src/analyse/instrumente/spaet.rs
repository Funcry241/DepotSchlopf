//! Erst beim inneren Kostenvergleich sperren. Die vorherige Lesung muss
//! bereits einen geprüften Stand im gemeinsamen Lesecache hinterlassen haben.
use super::{Dienst, Messung, messung};
use crate::anzeige::{Baustein, lesen};
use depot_journal::{
    Journal, KursBeleg,
    bereich::{Bereich, Echt},
};
use depot_kern::{
    Boerse, Cent, Datum, Herkunft, Isin, Kurs, Topf, TopfId, Zeitpunkt, messlatte::ibkr::LANGFRIST,
};
use std::{
    cell::Cell,
    fs::{self, File},
    path::Path,
};

thread_local! {
    static BEREIT: Cell<Option<File>> = const { Cell::new(None) };
    static GESPERRT: Cell<Option<File>> = const { Cell::new(None) };
}

pub(super) fn haken(d: &Dienst) {
    let Some(sperre) = BEREIT.take() else { return };
    let pfad = d.wurzel.join("daten/journal.txt");
    assert!(
        d.depot_lesecache
            .try_lock()
            .is_ok_and(|cache| cache.anzeige_bei_sperre(&pfad, u64::MAX).is_ok())
    );
    assert!(sperre.try_lock().is_ok());
    GESPERRT.set(Some(sperre));
}

fn einrichten(pfad: &Path) -> Result<(), String> {
    Journal::einrichten(pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(pfad).map_err(|e| format!("{e:?}"))?;
    let start = Cent(1_000_000);
    let topf = Topf::neu(TopfId::A, start).map_err(|e| format!("{e:?}"))?;
    journal.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
    let etf = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
    for (tag, preis) in [14, 15, 16, 17, 18, 21, 22].into_iter().zip(12_000_i64..) {
        let datum = Datum::neu(2026, 12, tag).ok_or("Tag")?;
        let schluss = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
        let kurs = Kurs::neu(Cent(preis), "EUR", datum, schluss, Herkunft::Quelle)
            .map_err(|e| format!("{e:?}"))?;
        let beleg = KursBeleg::neu("alphavantage", schluss, b"Probe", etf.clone(), kurs)?;
        journal.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
        journal
            .schliesse_ab(datum, start, &"a".repeat(64))
            .map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

fn vergleiche(ist: &Messung, soll: &Messung) {
    assert_eq!(ist.wert, soll.wert);
    assert_eq!(ist.zaehlwerk, soll.zaehlwerk);
    assert_eq!(ist.details, soll.details);
}

#[test]
fn spaete_sperre_im_kostenvergleich_erneut_lesen_bei_gleicher_teilversion() -> Result<(), String> {
    const GRENZE: u64 = 32 * 1024 * 1024;
    let wurzel = std::env::temp_dir().join(crate::neues_token());
    let daten = wurzel.join("daten");
    fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
    let heute = Datum::neu(2026, 12, 22).ok_or("Datum")?;
    let jetzt = Zeitpunkt::frankfurt(heute, 19, 0, 0).ok_or("Zeit")?;
    let echt = Bereich::<Echt>::einrichten(&daten, "U12345").map_err(|e| e.to_string())?;
    let pfad = daten.join("journal.txt");
    einrichten(&echt.daten().join("journal.txt"))?;
    einrichten(&pfad)?;
    let neu = || {
        Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| unreachable!("Die Anzeige startet keinen Auftrag")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        )
    };
    for gross in [false, true] {
        if gross {
            Journal::oeffnen(&pfad)
                .map_err(|e| format!("{e:?}"))?
                .beobachte(heute, &"X".repeat(32 * 1024 * 1024))
                .map_err(|e| format!("{e:?}"))?;
        }
        let sperre = File::options()
            .read(true)
            .write(true)
            .open(&pfad)
            .map_err(|e| e.to_string())?;
        assert_eq!(
            sperre.metadata().map_err(|e| e.to_string())?.len() > GRENZE,
            gross
        );
        let referenz = messung(&neu(), jetzt, true);
        assert!(referenz.wert.is_ok());
        let d = neu();
        let version = || lesen(&d, jetzt).version_fuer(Baustein::InstrumenteEcht);
        let vorher = version();
        BEREIT.set(Some(sperre));
        let gesperrt = messung(&d, jetzt, true);
        assert_eq!(version(), vorher);
        assert!(GESPERRT.take().is_some(), "Sperrpunkt nicht erreicht");
        if gross {
            assert!(gesperrt.details.contains("<!--INSTRUMENT-NACHLESEN-->"));
            assert!(gesperrt.wert.is_err());
        } else {
            vergleiche(&gesperrt, &referenz);
        }
        // Sowohl das erste Nachlesen als auch der anschließend gespeicherte Stand.
        for _ in 0..2 {
            vergleiche(&messung(&d, jetzt, true), &referenz);
        }
        assert_eq!(version(), vorher);
    }
    fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
}
