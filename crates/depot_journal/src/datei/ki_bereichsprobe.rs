use super::{Journal, JournalFehler, KiKontobereich, fs};
use crate::bereich::{Bereich, Echt};
use crate::ki_einstellungen::{
    KI_BUDGET_REGISTER_KOPF, KiBudgetAenderung, KiBudgetAufteilung, KiBudgetPaket, budget_laden,
    budget_laden_mit_stand,
};
use crate::{Art, KiZweck, inhalt_fuer, vermerk_fuer};
use depot_kern::modelle::BeraterEinstellung;
use depot_kern::{BeraterId, Cent, Datum};
use depot_ki::{KiDeckel, KiGrenzen, Sperre};
use std::path::{Path, PathBuf};
use std::sync::Barrier;

const BERATER: BeraterId = BeraterId::Dachs;
const KONTO: &str = "U345678";

fn journalpfad(fall: &str) -> Result<PathBuf, String> {
    let zeit = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let ordner = std::env::temp_dir().join(format!(
        "depot-ki-bereich-{}-{}-{fall}",
        std::process::id(),
        zeit.as_nanos()
    ));
    fs::create_dir(&ordner).map_err(|e| e.to_string())?;
    Ok(ordner.join("journal.txt"))
}

fn speichere(
    journal: &mut Journal,
    daten: &Path,
    tag: Datum,
    paket: KiBudgetPaket,
) -> Result<(), Sperre> {
    let vorher = budget_laden_mit_stand(daten, journal.stand())?;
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

fn register_text(generation: u64) -> String {
    format!(
        "{KI_BUDGET_REGISTER_KOPF}\nkonto={KONTO}\ngeneration={generation}\naktiv;plattform;0;0;aa;es256;04{}\n",
        "01".repeat(64)
    )
}

fn journalbudget_fixture(fall: &str) -> Result<(PathBuf, Datum), String> {
    let pfad = journalpfad(fall)?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    Bereich::<Echt>::einrichten(daten, KONTO).map_err(|e| format!("{e:?}"))?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let tag = Datum::neu(2026, 11, 30).ok_or("Datum")?;
    Ok((pfad, tag))
}

#[test]
fn registerbudget_wird_einmal_gebucht_und_verdraengt_die_altdatei() -> Result<(), String> {
    let (pfad, tag) = journalbudget_fixture("register-budget")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let alt = KiBudgetPaket::default();
    speichere(&mut journal, daten, tag, alt).map_err(|e| format!("{e:?}"))?;
    drop(journal);
    let vorher = budget_laden(daten).map_err(|e| format!("{e:?}"))?;
    assert_eq!(vorher.paket, alt);
    assert!(vorher.register.is_none());
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let anzahl = journal.eintraege().len();
    let register = register_text(1);
    let neu = KiBudgetPaket {
        dachs: KiBudgetAufteilung::neu(Cent::NULL, Cent(900)).ok_or("Aufteilung")?,
        ..alt
    };
    journal
        .setze_ki_budget_mit_register(
            daten,
            KiBudgetAenderung {
                konto: KONTO,
                tag,
                erwartet: &vorher.abdruck,
                paket: neu,
                beleg: "1234",
            },
            &register,
            |stand| {
                assert!(budget_laden(daten).is_err());
                stand == &vorher
            },
        )
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        journal
            .eintraege()
            .get(anzahl..)
            .map(|zeilen| zeilen.iter().map(|(art, _)| *art).collect::<Vec<_>>()),
        Some(vec![Art::KiBudget])
    );
    assert!(
        journal
            .reserviere_ki_im_bereich(
                KiKontobereich::Papier,
                BERATER,
                tag,
                1,
                KiZweck::Erstmeinung,
                None
            )
            .is_err()
    );
    drop(journal);
    let nachher = budget_laden(daten).map_err(|e| format!("{e:?}"))?;
    assert_eq!(nachher.paket, neu);
    assert_eq!(nachher.register.as_deref(), Some(register.as_str()));
    assert_eq!(nachher.beleg.as_deref(), Some("1234"));
    // Diese Datei darf auch beschädigt sein, sobald das Journal die Wirkung trägt.
    fs::write(
        daten.join("echt/ki-budget-freigabe.txt"),
        "ungültige alte Datei",
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(budget_laden(daten).map_err(|e| format!("{e:?}"))?, nachher);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[test]
fn registerbudget_lehnt_alte_erwartung_altapi_und_rohen_append_ab() -> Result<(), String> {
    let (pfad, tag) = journalbudget_fixture("register-cas")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    let vorher = budget_laden(daten).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let aenderung = KiBudgetAenderung {
        konto: KONTO,
        tag,
        erwartet: &vorher.abdruck,
        paket: vorher.paket,
        beleg: "1234",
    };
    let register = register_text(1);
    journal
        .setze_ki_budget_mit_register(daten, aenderung, &register, |_| true)
        .map_err(|e| format!("{e:?}"))?;
    let aktuell = budget_laden_mit_stand(daten, journal.stand()).map_err(|e| format!("{e:?}"))?;
    assert_ne!(aktuell.abdruck, vorher.abdruck);
    let spaeter = KiBudgetAenderung {
        erwartet: &aktuell.abdruck,
        ..aenderung
    };
    let stand = journal.bestaetigt();
    assert!(journal.setze_ki_budget(daten, spaeter, || true).is_err());
    assert!(
        journal
            .setze_ki_budget_mit_register(daten, aenderung, &register, |_| true)
            .is_err()
    );
    let text = crate::ki_einstellungen::budget_register_text(spaeter, &register)
        .map_err(|e| format!("{e:?}"))?;
    assert!(journal.anhaengen(Art::KiBudget, &text).is_err());
    assert_eq!(journal.bestaetigt(), stand);
    drop(journal);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[test]
fn registerbudget_replay_verlangt_den_unmittelbaren_vorgaenger() -> Result<(), String> {
    let (pfad, tag) = journalbudget_fixture("register-replay")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    let vor = budget_laden(daten).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let erste = KiBudgetAenderung {
        konto: KONTO,
        tag,
        erwartet: &vor.abdruck,
        paket: vor.paket,
        beleg: "1234",
    };
    journal
        .setze_ki_budget_mit_register(daten, erste, &register_text(1), |_| true)
        .map_err(|e| format!("{e:?}"))?;
    let aktuell = budget_laden_mit_stand(daten, journal.stand()).map_err(|e| format!("{e:?}"))?;
    let zweite = KiBudgetAenderung {
        erwartet: &aktuell.abdruck,
        beleg: "5678",
        ..erste
    };
    journal
        .setze_ki_budget_mit_register(daten, zweite, &register_text(2), |stand| stand == &aktuell)
        .map_err(|e| format!("{e:?}"))?;
    let eintraege = journal.eintraege().to_vec();
    drop(journal);
    let vorgespielt = budget_laden(daten).map_err(|e| format!("{e:?}"))?;
    assert_eq!(vorgespielt.register, Some(register_text(2)));
    let alte_fassung = crate::ki_einstellungen::budget_register_text(erste, &register_text(2))
        .map_err(|e| format!("{e:?}"))?;
    let gefaelscht = eintraege
        .iter()
        .take(eintraege.len().saturating_sub(1))
        .map(|(art, text)| (*art, text.as_str()))
        .chain([(Art::KiBudget, alte_fassung.as_str())])
        .collect::<Vec<_>>();
    let inhalt = inhalt_fuer(&gefaelscht);
    fs::write(&pfad, &inhalt).map_err(|e| e.to_string())?;
    fs::write(
        pfad.with_extension("vermerk"),
        vermerk_fuer(&inhalt, 0).ok_or("Vermerk")?,
    )
    .map_err(|e| e.to_string())?;
    assert!(budget_laden(daten).is_err());
    assert!(matches!(
        Journal::oeffnen(&pfad),
        Err(JournalFehler::Halt(_))
    ));
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[test]
fn echtprofil_gibt_ohne_bestaetigtes_budget_keine_aufruferlaubnis() -> Result<(), String> {
    let pfad = journalpfad("echt-aus")?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    let datum = Datum::neu(2026, 11, 30).ok_or("Datum")?;
    let vorab = journal.bestaetigt();
    let einstellung = Some(BeraterEinstellung::standard(BERATER));
    let zweck = KiZweck::Erstmeinung;
    let sperre =
        journal.pruefe_ki_im_bereich(KiKontobereich::Echt, BERATER, datum, 1, zweck, einstellung);
    assert!(
        matches!(sperre, Err(Sperre::Kassenbuch(ref text)) if text.contains("bestätigte Budgetaufteilung"))
    );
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
    let erlaubnis = journal
        .reserviere_ki_im_bereich(echt, BERATER, tag, zyklus, zweck, wahl)
        .map_err(|e| format!("{e:?}"))?;
    assert!(erlaubnis.hat_lernbereich());
    assert_eq!(journal.stand().seit_abschluss(), 0);
    drop(journal);

    let mut journal = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
    assert_eq!(journal.stand().seit_abschluss(), 0);
    assert_eq!(
        journal.pruefe_ki_im_bereich(echt, BERATER, tag, zyklus, zweck, wahl),
        Err(Sperre::TagVoll)
    );
    let erlaubnis = journal
        .reserviere_ki_im_bereich(papier, BERATER, tag, zyklus, zweck, wahl)
        .map_err(|e| format!("{e:?}"))?;
    assert!(!erlaubnis.hat_lernbereich());
    assert!(journal.stand().seit_abschluss() > 0);
    assert_eq!(
        journal.pruefe_ki_im_bereich(papier, BERATER, tag, zyklus, zweck, wahl),
        Err(Sperre::TagVoll)
    );
    drop(journal);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}

#[test]
fn echttakt_gilt_ueber_berater_zwecke_und_neustart() -> Result<(), String> {
    use depot_kern::messlatte::ibkr::{LANGFRIST, PLAN_ECHT};
    assert_eq!(LANGFRIST.ki_takt.ki_anfragen_pro_tag_max, 1);
    assert_eq!(PLAN_ECHT.ki_takt, LANGFRIST.ki_takt);
    let pfad = journalpfad("echttakt")?;
    let daten = pfad.parent().ok_or("Journalordner")?;
    Bereich::<Echt>::einrichten(daten, KONTO).map_err(|e| e.to_string())?;
    Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
    let oeffnen = || Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"));
    let mut j = oeffnen()?;
    let tag = Datum::neu(2026, 11, 26).ok_or("Datum")?;
    let anteil = KiBudgetAufteilung::neu(Cent(1_000), Cent(1_000)).ok_or("Anteil")?;
    speichere(
        &mut j,
        daten,
        tag,
        KiBudgetPaket {
            dachs: anteil,
            maus: anteil,
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let echt = KiKontobereich::Echt;
    let zweck = KiZweck::Erstmeinung;
    let aus = Some(crate::ki_einstellungen::echt_profil().dachs);
    assert_eq!(
        j.pruefe_ki_im_bereich(echt, BERATER, tag, 1, zweck, aus),
        Err(Sperre::TagVoll)
    );
    let erste = j
        .reserviere_ki_im_bereich(echt, BERATER, tag, 1, zweck, None)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        j.pruefe_ki_im_bereich(echt, BERATER, tag, 1, zweck, None),
        Err(Sperre::TagVoll)
    );
    drop(j);
    let mut j = oeffnen()?;
    let vorher = j.bestaetigt();
    let zwei = Some(BeraterEinstellung {
        max_aufrufe: 2,
        ..BeraterEinstellung::standard(BERATER)
    });
    for (wer, art, wahl) in [
        (BERATER, zweck, None),
        (BERATER, zweck, zwei),
        (BeraterId::Maus, zweck, None),
        (BeraterId::Maus, KiZweck::Simulation, None),
        (BERATER, KiZweck::Vorbereitung, None),
    ] {
        assert_eq!(
            j.pruefe_ki_im_bereich(echt, wer, tag, 1, art, wahl),
            Err(Sperre::TagVoll)
        );
        assert_eq!(
            j.reserviere_ki_im_bereich(echt, wer, tag, 1, art, wahl)
                .err(),
            Some(Sperre::TagVoll)
        );
    }
    assert_eq!(j.bestaetigt(), vorher);
    let nr = erste.buchungsnummer();
    j.belege_ki_aufruf(&crate::KiAufruf {
        nr,
        anbieter: "Probe".into(),
        modell: "Probe".into(),
        vorlage: "a".repeat(64),
        frage: Some("b".repeat(64)),
        antwort: Some("c".repeat(64)),
        token_ein: Some(10),
        token_aus: Some(2000),
        ergebnis: crate::KiAufrufErgebnis::Ausgabelimit,
    })
    .map_err(|e| format!("{e:?}"))?;
    j.rechne_ki_ab(&erste.abrechnung(10, 2000).ok_or("Abrechnung")?)
        .map_err(|e| format!("{e:?}"))?;
    drop(j);
    let mut j = oeffnen()?;
    assert_eq!(
        j.reserviere_ki_wiederholung(nr, None).err(),
        Some(Sperre::TagVoll)
    );
    assert_eq!(j.stand().ki().buchungen().len(), 1);
    j.reserviere(BERATER, tag, 1)
        .map_err(|e| format!("{e:?}"))?;
    let morgen = tag.plus_tage(1).ok_or("Folgetag")?;
    j.reserviere_ki_im_bereich(echt, BeraterId::Maus, morgen, 2, zweck, None)
        .map_err(|e| format!("{e:?}"))?;
    drop(j);
    fs::remove_dir_all(daten).map_err(|e| e.to_string())
}
