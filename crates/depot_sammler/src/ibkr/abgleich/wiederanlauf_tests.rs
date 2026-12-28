use std::cell::Cell;
use std::fs;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::papierabgleich::dienststart;

use super::super::{GATEWAY_NICHT_BEREIT, Salden};
use super::*;

const KONTO: &str = "DU12345";
const ANDERES_KONTO: &str = "DU12346";

fn fehler(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

struct Papierjournal {
    wurzel: PathBuf,
    papier: Bereich<Papier>,
    pfad: PathBuf,
}

impl Papierjournal {
    fn neu() -> Result<Self, String> {
        static NR: AtomicU32 = AtomicU32::new(0);
        let nr = NR.fetch_add(1, Ordering::Relaxed);
        let wurzel = std::env::temp_dir().join(format!(
            "depot-abgleich-dienststart-{}-{nr}",
            std::process::id()
        ));
        fs::create_dir(&wurzel).map_err(fehler)?;
        let daten = wurzel.join("daten");
        Bereich::<Papier>::einrichten(&daten, KONTO).map_err(fehler)?;
        let papier = Bereich::<Papier>::laden(&daten).map_err(fehler)?;
        let ordner = ordner(&wurzel, KONTO);
        fs::create_dir_all(&ordner).map_err(fehler)?;
        let pfad = ordner.join("journal.txt");
        let test = Self {
            wurzel,
            papier,
            pfad,
        };
        Journal::einrichten(&test.pfad).map_err(fehler)?;
        dienststart(&daten, &"1".repeat(64))?;
        {
            let mut journal = Journal::oeffnen(&test.pfad).map_err(fehler)?;
            journal
                .eroeffne_ibkr_papier(KONTO, LANGFRIST.startkapital)
                .map_err(fehler)?;
            let tag = Datum::neu(2026, 12, 8).ok_or("Tag fehlt")?;
            let mut lauf = Papierabgleich::beginne(&test.papier, &mut journal, tag)?;
            lauf.journal().beobachte(tag, ABGLEICH_OK).map_err(fehler)?;
            lauf.abschliessen()?;
        }
        dienststart(&daten, &"2".repeat(64))?;
        Ok(test)
    }

    fn journal_und_beleg(&self) -> Result<(Vec<u8>, Vec<u8>), String> {
        let journal = fs::read(&self.pfad).map_err(fehler)?;
        let beleg = fs::read(ordner(&self.wurzel, KONTO).join("abgleich-dienststart.txt"))
            .map_err(fehler)?;
        Ok((journal, beleg))
    }
}

impl Drop for Papierjournal {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.wurzel);
    }
}

fn auszug(gesamt: Cent) -> Auszug {
    Auszug {
        salden: Salden {
            gesamt,
            abgerechnet: None,
            verfuegbar: None,
        },
        positionen: BTreeMap::new(),
        orders: Vec::new(),
    }
}

#[test]
fn wiederanlauf_ohne_gateway_laesst_journal_und_beleg_unberuehrt() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let vorher = test.journal_und_beleg()?;
    let ergebnis = abgleich_mit_abruf::<()>(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T09:00:00Z"),
        |papier, wiederanlauf| {
            assert_eq!(papier.konto(), KONTO);
            assert!(wiederanlauf);
            Err(GATEWAY_NICHT_BEREIT)
        },
        |(), _, _| Err(ausfuehrungen::Fehler::Gateway),
        |_| (),
    );
    assert_eq!(
        ergebnis.as_ref().map_err(String::as_str),
        Err(GATEWAY_NICHT_BEREIT)
    );
    assert!(gateway_anmeldung_noetig(GATEWAY_NICHT_BEREIT));
    assert_eq!(test.journal_und_beleg()?, vorher);
    Ok(())
}

#[test]
fn wiederanlauf_abends_belegt_abgleich_und_ausfuehrungen_aus_derselben_sitzung()
-> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let vorher = test.journal_und_beleg()?;
    let zeit = Zeitpunkt::lies("2026-12-08T17:30:00Z").ok_or("Zeit fehlt")?;
    let schon_abgerufen = Cell::new(false);
    abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Some(zeit),
        |papier, wiederanlauf| {
            assert_eq!(papier.konto(), KONTO);
            assert!(wiederanlauf && !schon_abgerufen.replace(true));
            Ok((73, auszug(LANGFRIST.startkapital), "Einzelkonto", true))
        },
        |sitzung, papier, tag| {
            assert_eq!(
                (*sitzung, papier.konto(), Some(tag)),
                (73, KONTO, zeit.frankfurt_tag())
            );
            Ok(ausfuehrungen::Nachweis {
                zeit,
                ids: BTreeSet::new(),
                geschaefte: Some((0, 0)),
            })
        },
        |_| (),
    )?;
    let nachher = test.journal_und_beleg()?;
    assert_ne!(nachher.1, vorher.1);
    let journal = String::from_utf8(nachher.0).map_err(fehler)?;
    assert!(journal.contains(ABGLEICH_AUSFUEHRUNGEN));
    assert!(journal.contains(depot_journal::ibkr_kontobestaetigung::BASIS_EUR));
    Ok(())
}

#[test]
fn gleiche_base_meldungen_lassen_abendabruf_zu_ohne_euronachweis() -> Result<(), String> {
    use crate::ibkr::{AccountSummary, basiswaehrung};
    use depot_journal::ibkr_kontobestaetigung::euro_belegt;

    let test = Papierjournal::neu()?;
    let zeit = Zeitpunkt::lies("2026-12-08T17:30:00Z").ok_or("Zeit fehlt")?;
    let tag = zeit.frankfurt_tag().ok_or("Datum fehlt")?;
    let saldo = |konto: &str, wert: &str| AccountSummary {
        account: konto.into(),
        tag: "CashBalance".into(),
        currency: "BASE".into(),
        value: wert.into(),
    };
    let doppelt =
        basiswaehrung::befund(&[saldo(KONTO, "1000.00"), saldo("All", "1000.0000")], KONTO)?;
    let lauf = |anlass: Anlass<'_>, basis, gesamt, abruf_ok: bool| {
        let abgerufen = Cell::new(false);
        let ergebnis = abgleich_mit_abruf(
            &test.wurzel,
            anlass,
            || Some(zeit),
            |_, _| Ok((73, auszug(gesamt), "Einzelkonto", anlass.basis_euro(basis)?)),
            |sitzung, papier, datum| {
                assert_eq!((*sitzung, papier.konto(), datum), (73, KONTO, tag));
                abgerufen.set(true);
                if !abruf_ok {
                    return Err(ausfuehrungen::Fehler::Gateway);
                }
                Ok(ausfuehrungen::Nachweis {
                    zeit,
                    ids: BTreeSet::new(),
                    geschaefte: Some((0, 0)),
                })
            },
            |_| (),
        );
        assert!(abgerufen.get());
        ergebnis
    };
    let regulaer = Anlass::Regulaer(None);
    let mut cache = depot_journal::Lesecache::default();
    lauf(
        regulaer,
        basiswaehrung::Befund::Euro,
        LANGFRIST.startkapital,
        true,
    )?;
    assert!(euro_belegt(&test.papier, tag, &mut cache));
    lauf(regulaer, doppelt, LANGFRIST.startkapital, true)?;
    assert!(!euro_belegt(&test.papier, tag, &mut cache));
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    assert!(!Anlass::Dienststart(&abdruck).basis_euro(doppelt)?);
    let einzahlung = IbkrPapierGeldbewegung::neu(tag, Cent(500), "IBKR-123")?;
    assert!(
        Anlass::Regulaer(Some((KONTO, &einzahlung)))
            .basis_euro(doppelt)
            .is_err()
    );
    assert!(lauf(regulaer, doppelt, Cent::NULL, true).is_err());
    assert!(lauf(regulaer, doppelt, LANGFRIST.startkapital, false).is_err());
    Ok(())
}

#[test]
fn wiederanlauf_meldet_zeitgrund_und_behaelt_journalcode_bei() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let mut protokoll = Vec::new();
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T17:30:00Z"),
        |_, _| Ok(((), auszug(LANGFRIST.startkapital), "Einzelkonto", true)),
        |(), _, _| {
            Err(ausfuehrungen::Fehler::Zeitfenster(
                ausfuehrungen::Zeitgrund::Versatz {
                    gemeldet: 0,
                    erwartet: 3_600,
                },
            ))
        },
        |zeile| protokoll.push(zeile.to_owned()),
    );
    assert_eq!(
        ergebnis.as_ref().map_err(String::as_str),
        Err(concat!(
            "Der Ausführungsabruf liegt nicht im belegbaren Gateway-Handelstag. ",
            "Zeitdiagnose: versatz gemeldet=0 erwartet=3600: UTC-Versatz in Sekunden."
        ))
    );
    assert!(protokoll.is_empty());
    let (journal, beleg) = test.journal_und_beleg()?;
    let journal = String::from_utf8(journal).map_err(fehler)?;
    assert!(journal.contains(&format!("{ABGLEICH_AUSFUEHRUNGEN}fehlt zeitfenster")));
    assert!(!journal.contains("gemeldet=0 erwartet=3600"));
    assert_eq!(beleg, b"begonnen\n");
    Ok(())
}

#[test]
fn wiederanlauf_protokolliert_zeitgrund_bei_gleichzeitigem_kontofehler() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let abweichender_auszug = auszug(Cent::NULL);
    let kontofehler = Journal::pruefe_lesend(&test.pfad, |stand| {
        vergleiche(stand, KONTO, &abweichender_auszug, &BTreeMap::new(), None).map_err(String::from)
    })
    .map_err(fehler)?
    .err()
    .ok_or("Kontovergleich muss mit einer Abweichung enden.")?;
    let mut protokoll = Vec::new();
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T17:30:00Z"),
        |_, _| Ok(((), auszug(Cent::NULL), "Einzelkonto", true)),
        |(), _, _| {
            Err(ausfuehrungen::Fehler::Zeitfenster(
                ausfuehrungen::Zeitgrund::Versatz {
                    gemeldet: 0,
                    erwartet: 3_600,
                },
            ))
        },
        |zeile| protokoll.push(zeile.to_owned()),
    );
    assert_eq!(ergebnis, Err(kontofehler));
    assert_eq!(
        protokoll,
        [concat!(
            "[IBKR-Papier] Ausführungsabruf: ",
            "Der Ausführungsabruf liegt nicht im belegbaren Gateway-Handelstag. ",
            "Zeitdiagnose: versatz gemeldet=0 erwartet=3600: UTC-Versatz in Sekunden."
        )]
    );
    let (journal, beleg) = test.journal_und_beleg()?;
    let journal = String::from_utf8(journal).map_err(fehler)?;
    assert!(journal.lines().any(|zeile| {
        zeile.contains(ABGLEICH_HALT)
            && zeile.contains(&format!("{ABGLEICH_AUSFUEHRUNGEN}fehlt zeitfenster"))
    }));
    assert!(!journal.contains("gemeldet=0 erwartet=3600"));
    assert_eq!(beleg, b"begonnen\n");
    Ok(())
}

#[test]
fn wiederanlauf_verwirft_abruf_nach_generationwechsel() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let vorher = test.journal_und_beleg()?;
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T09:00:00Z"),
        |papier, _| {
            dienststart(papier.daten(), &"3".repeat(64)).map_err(|_| "Test-Dienststart")?;
            Ok(((), auszug(LANGFRIST.startkapital), "Einzelkonto", true))
        },
        |(), _, _| Err(ausfuehrungen::Fehler::Gateway),
        |_| (),
    );
    assert!(ergebnis.is_err());
    assert_eq!(test.journal_und_beleg()?, vorher);
    Ok(())
}

#[test]
fn wiederanlauf_vermerkt_keinen_erfolg_bei_generationwechsel_waehrend_ausfuehrungen()
-> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let nachweise = |stand: &Stand| {
        stand
            .beobachtungen()
            .iter()
            .filter(|(_, text)| text.starts_with(ABGLEICH_OK))
            .count()
    };
    let vorher = Journal::pruefe_lesend(&test.pfad, nachweise).map_err(fehler)?;
    let zeit = Zeitpunkt::lies("2026-12-08T17:30:00Z").ok_or("Zeit fehlt")?;
    let geaendert = Cell::new(false);
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Some(zeit),
        |_, _| Ok(((), auszug(LANGFRIST.startkapital), "Einzelkonto", true)),
        |(), papier, _| {
            dienststart(papier.daten(), &"3".repeat(64))
                .map_err(|_| ausfuehrungen::Fehler::Gateway)?;
            geaendert.set(true);
            Ok(ausfuehrungen::Nachweis {
                zeit,
                ids: BTreeSet::new(),
                geschaefte: Some((0, 0)),
            })
        },
        |_| (),
    );
    assert!(geaendert.get());
    assert!(ergebnis.is_err());
    let nachher = Journal::pruefe_lesend(&test.pfad, nachweise).map_err(fehler)?;
    assert_eq!(nachher, vorher);
    Ok(())
}

#[test]
fn wiederanlauf_verwirft_abruf_nach_kontowechsel() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let vorher = test.journal_und_beleg()?;
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T09:00:00Z"),
        |papier, _| {
            Bereich::<Papier>::einrichten(papier.daten(), ANDERES_KONTO)
                .map_err(|_| "Test-Kontowechsel")?;
            Ok(((), auszug(LANGFRIST.startkapital), "Einzelkonto", true))
        },
        |(), _, _| Err(ausfuehrungen::Fehler::Gateway),
        |_| (),
    );
    assert!(ergebnis.is_err());
    assert_eq!(test.journal_und_beleg()?, vorher);
    Ok(())
}

#[test]
fn wiederanlauf_bucht_echte_abweichung_als_abgleichhalt() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let ergebnis = abgleich_mit_abruf(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T09:00:00Z"),
        |_, _| Ok(((), auszug(Cent::NULL), "Einzelkonto", true)),
        |(), _, _| Err(ausfuehrungen::Fehler::Gateway),
        |_| (),
    );
    assert!(ergebnis.is_err());
    let halt = Journal::pruefe_lesend(&test.pfad, |stand| {
        stand
            .beobachtungen()
            .last()
            .is_some_and(|(_, text)| text.starts_with(ABGLEICH_HALT))
    })
    .map_err(fehler)?;
    assert!(halt);
    Ok(())
}

#[test]
fn wiederanlauf_haelt_bei_verwechslung_der_kontoart_an() -> Result<(), String> {
    let test = Papierjournal::neu()?;
    let abdruck = wiederanlauf_abdruck(&test.papier)?;
    let vorher = test.journal_und_beleg()?;
    let ergebnis = abgleich_mit_abruf::<()>(
        &test.wurzel,
        Anlass::Dienststart(&abdruck),
        || Zeitpunkt::lies("2026-12-08T09:00:00Z"),
        |papier, _| {
            super::super::papierkonten_pruefen(papier, &["U12345".into()], false)?;
            Ok(((), auszug(LANGFRIST.startkapital), "Einzelkonto", true))
        },
        |(), _, _| Err(ausfuehrungen::Fehler::Gateway),
        |_| (),
    );
    assert!(matches!(ergebnis, Err(ref grund) if grund.starts_with("Not-Halt:")));
    assert!(depot_journal::bereichshalt::ist_kontoverwechslung(
        test.papier.daten()
    )?);
    assert_eq!(test.journal_und_beleg()?, vorher);
    Ok(())
}
