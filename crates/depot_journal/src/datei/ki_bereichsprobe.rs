use super::{Journal, JournalFehler, KiKontobereich, fs};
use crate::bereich::{Bereich, Echt};
use crate::ki_einstellungen::{KiBudgetAenderung, KiBudgetAufteilung, KiBudgetPaket, budget_laden};
use crate::{Art, KiZweck, inhalt_fuer, vermerk_fuer};
use depot_kern::modelle::BeraterEinstellung;
use depot_kern::{BeraterId, Cent, Datum};
use depot_ki::{KiDeckel, KiGrenzen, Sperre};
use std::path::{Path, PathBuf};
use std::sync::Barrier;

const BERATER: BeraterId = BeraterId::Dachs;
const KONTO: &str = "U345678";

fn journalpfad(fall: &str) -> Result<PathBuf, String> {
    let ordner =
        std::env::temp_dir().join(format!("depot-ki-bereich-{}-{fall}", std::process::id()));
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    Ok(ordner.join("journal.txt"))
}

fn speichere(
    journal: &mut Journal,
    daten: &Path,
    tag: Datum,
    paket: KiBudgetPaket,
) -> Result<(), Sperre> {
    let vorher = budget_laden(daten)?;
    journal.setze_ki_budget(
        daten,
        KiBudgetAenderung {
            konto: KONTO,
            tag,
            erwartet: &vorher.abdruck,
            paket,
            beleg: "deadbeef",
        },
        || true,
    )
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
    let ergebnis = journal.reserviere_ki_im_bereich(bereich, BERATER, datum, 2, zweck, None);
    Ok(match ergebnis {
        Ok(_) => Ergebnis::Gebucht,
        Err(grund) => Ergebnis::Gesperrt(grund),
    })
}

fn schreibe_alte_buchung(pfad: &Path, tag: &str, kosten: Cent) -> Result<(), String> {
    let buchung = format!("Dachs;{tag};1;{}", kosten.0);
    let inhalt = inhalt_fuer(&[(Art::KiGrenzen, &"0".repeat(64)), (Art::Ki, &buchung)]);
    fs::write(pfad, &inhalt).map_err(|e| e.to_string())?;
    fs::write(
        pfad.with_extension("vermerk"),
        vermerk_fuer(&inhalt, 0).ok_or("Vermerk")?,
    )
    .map_err(|e| e.to_string())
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
        schreibe_alte_buchung(&pfad, tag_alt, historisch)?;

        let daten = pfad.parent().ok_or("Journalordner")?;
        Bereich::<Echt>::einrichten(daten, KONTO).map_err(|e| e.to_string())?;
        {
            let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            let papier = if fall == "monat" {
                historisch
            } else {
                Cent(1_000)
            };
            let dachs = KiBudgetAufteilung::neu(papier, kosten).ok_or("Aufteilung")?;
            speichere(
                &mut journal,
                daten,
                datum,
                KiBudgetPaket {
                    dachs,
                    ..KiBudgetPaket::default()
                },
            )
            .map_err(|e| format!("{e:?}"))?;
        }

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
        if fall == "monat" && echt == Ergebnis::Belegt && papier != Ergebnis::Gebucht {
            let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            journal
                .reserviere_ki_im_bereich(
                    KiKontobereich::Echt,
                    BERATER,
                    datum,
                    2,
                    KiZweck::Erstmeinung,
                    None,
                )
                .map_err(|e| format!("{e:?}"))?;
        } else if papier == Ergebnis::Gebucht {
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

#[test]
fn getrennte_anteile_zaehlen_offene_und_abgerechnete_buchungen() -> Result<(), String> {
    let pfad = journalpfad("aufteilung")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    Bereich::<Echt>::einrichten(daten, KONTO).map_err(|e| e.to_string())?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let heute = Datum::neu(2026, 11, 27).ok_or("Datum")?;
    let spaeter = Datum::neu(2026, 11, 30).ok_or("Datum")?;
    let papier = KiKontobereich::Papier;
    let echt = KiKontobereich::Echt;
    let reservierung = journal
        .reserviere(BERATER, heute, 1)
        .map_err(|e| format!("{e:?}"))?;
    drop(journal);
    assert!(
        !fs::read_to_string(&pfad)
            .map_err(|e| e.to_string())?
            .contains(";bereich=")
    );
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let kosten = reservierung.buchung().reserviert;
    let paket = |p| -> Result<KiBudgetPaket, String> {
        Ok(KiBudgetPaket {
            dachs: KiBudgetAufteilung::neu(p, kosten).ok_or("Aufteilung")?,
            maus: KiBudgetAufteilung::default(),
        })
    };
    assert!(matches!(
        speichere(&mut journal, daten, heute, paket(Cent::NULL)?),
        Err(Sperre::Kassenbuch(_))
    ));
    speichere(&mut journal, daten, heute, paket(kosten)?).map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        journal
            .stand()
            .ki()
            .bereich_monatskosten(BERATER, heute, papier),
        Ok(kosten)
    );
    assert_eq!(
        journal.reserviere(BERATER, spaeter, 2).err(),
        Some(Sperre::MonatsbudgetErschoepft)
    );
    assert!(journal.reserviere(BeraterId::Maus, spaeter, 2).is_ok());
    let abrechnung = reservierung.abrechnung(1, 1).ok_or("Abrechnung")?;
    let ist = abrechnung.kosten();
    journal
        .rechne_ki_ab(&abrechnung)
        .map_err(|e| format!("{e:?}"))?;
    assert!(ist > Cent::NULL && ist < kosten);
    assert!(matches!(
        speichere(&mut journal, daten, spaeter, paket(Cent::NULL)?),
        Err(Sperre::Kassenbuch(_))
    ));
    speichere(&mut journal, daten, spaeter, paket(ist)?).map_err(|e| format!("{e:?}"))?;
    let erlaubnis = journal
        .reserviere_ki_im_bereich(echt, BERATER, spaeter, 2, KiZweck::Erstmeinung, None)
        .map_err(|e| format!("{e:?}"))?;
    let nr = erlaubnis.buchungsnummer();
    drop(journal);

    let journalinhalt = fs::read_to_string(&pfad).map_err(|e| e.to_string())?;
    assert!(journalinhalt.contains(";bereich=papier"));
    assert!(journalinhalt.contains(";bereich=echt"));
    let wieder = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    assert_eq!(wieder.stand().ki().buchungsbereich(nr), Some(echt));
    assert_eq!(
        wieder
            .stand()
            .ki()
            .bereich_monatskosten(BERATER, spaeter, echt),
        Ok(kosten)
    );
    assert_eq!(
        wieder
            .stand()
            .ki()
            .bereich_monatskosten(BERATER, spaeter, papier),
        Ok(ist)
    );
    drop(wieder);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[test]
fn beide_profile_haben_eigene_tageslimits_und_echt_eroeffnet_keinen_papiertag() -> Result<(), String>
{
    let pfad = journalpfad("tagesprofile")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    Bereich::<Echt>::einrichten(daten, KONTO).map_err(|e| e.to_string())?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let tag = Datum::neu(2026, 11, 30).ok_or("Datum")?;
    let dachs = KiBudgetAufteilung::neu(Cent(1_000), Cent(1_000)).ok_or("Aufteilung")?;
    let paket = KiBudgetPaket {
        dachs,
        ..KiBudgetPaket::default()
    };
    speichere(&mut journal, daten, tag, paket).map_err(|e| format!("{e:?}"))?;

    let wahl = Some(BeraterEinstellung {
        max_aufrufe: 1,
        ..BeraterEinstellung::standard(BERATER)
    });
    let zweck = KiZweck::Erstmeinung;
    let papier = KiKontobereich::Papier;
    let echt = KiKontobereich::Echt;
    let zyklus = 1;
    journal
        .reserviere_ki_im_bereich(echt, BERATER, tag, zyklus, zweck, wahl)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(journal.stand().seit_abschluss(), 0);
    drop(journal);

    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    assert_eq!(journal.stand().seit_abschluss(), 0);
    assert_eq!(
        journal.pruefe_ki_im_bereich(echt, BERATER, tag, zyklus, zweck, wahl),
        Err(Sperre::TagVoll)
    );
    journal
        .reserviere_ki_im_bereich(papier, BERATER, tag, zyklus, zweck, wahl)
        .map_err(|e| format!("{e:?}"))?;
    assert!(journal.stand().seit_abschluss() > 0);
    assert_eq!(
        journal.pruefe_ki_im_bereich(papier, BERATER, tag, zyklus, zweck, wahl),
        Err(Sperre::TagVoll)
    );
    drop(journal);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}
