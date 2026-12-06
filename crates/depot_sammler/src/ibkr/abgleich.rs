//! Gleicht das lokale Journal für ein IBKR-Papierkonto mit einem vollständigen Abruf ab.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use depot_journal::konto::{Kontoauszug, abweichungen};
use depot_journal::{Journal, Stand};
use depot_kern::ibkr_papier::{
    ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND,
    ABGLEICH_KONTOSTRUKTUR, ABGLEICH_OK,
};
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Isin, Topf, TopfId};
use depot_regelwerk::Richtung;

use super::{Auszug, ausfuehrungen, auszug, kontonummer, saldo_text, verbinde};

fn ordner(wurzel: &Path, konto: &str) -> PathBuf {
    wurzel.join("daten").join("ibkr-papier").join(konto)
}

fn ausgang(ergebnis: Result<(), String>) -> ExitCode {
    match ergebnis {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[IBKR-Papier] Halt: {e}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn einrichten(wurzel: &Path) -> ExitCode {
    ausgang((|| {
        let konto = kontonummer(wurzel)?;
        let ordner = ordner(wurzel, &konto);
        std::fs::create_dir_all(&ordner).map_err(|_| "Journalordner nicht verfügbar.")?;
        let pfad = ordner.join("journal.txt");
        if !Journal::eingerichtet(&pfad).map_err(|_| "Journal nicht prüfbar.")? {
            Journal::einrichten(&pfad).map_err(|_| "Journal nicht eingerichtet.")?;
        }
        let mut journal = Journal::oeffnen(&pfad).map_err(|_| "Journal nicht verfügbar.")?;
        if !journal.stand().toepfe().is_empty() {
            bereich(journal.stand())?;
            println!("[IBKR-Papier] Journal bereits eingerichtet.");
            return Ok(());
        }
        let topf = Topf::neu(TopfId::A, LANGFRIST.startkapital)
            .map_err(|_| "IBKR-Startkapital unzulässig.")?;
        journal
            .setze_topf(&topf)
            .map_err(|_| "Startkapital konnte nicht belegt werden.")?;
        println!(
            "[IBKR-Papier] Separates Journal eingerichtet. Soll-Bargeld: {} Cent.",
            LANGFRIST.startkapital.0
        );
        Ok(())
    })())
}

fn bereich(stand: &Stand) -> Result<&Topf, &'static str> {
    stand
        .toepfe()
        .get(&TopfId::A)
        .filter(|_| stand.toepfe().len() == 1)
        .ok_or("Das IBKR-Papierjournal braucht genau einen Langfristbereich.")
}

fn kontrakte(text: &str) -> Result<BTreeMap<i32, Isin>, &'static str> {
    let mut werte = BTreeSet::new();
    let mut karte = BTreeMap::new();
    for zeile in text.lines().filter(|z| !z.trim().is_empty()) {
        let mut felder = zeile.split_whitespace();
        let id = felder
            .next()
            .and_then(|k| k.parse::<i32>().ok())
            .filter(|id| *id > 0)
            .ok_or("Ungültige IBKR-Kontraktkennung.")?;
        let isin = felder
            .next()
            .and_then(|i| Isin::neu(i).ok())
            .ok_or("Ungültige ISIN in der Kontraktzuordnung.")?;
        if felder.next().is_some()
            || !(LANGFRIST.aktien_isins.contains(&isin.als_str())
                || isin.als_str() == LANGFRIST.etf_isin)
            || !werte.insert(isin.clone())
            || karte.insert(id, isin).is_some()
        {
            return Err("Kontraktzuordnung doppelt, außerhalb des Langfristprofils oder ungültig.");
        }
    }
    Ok(karte)
}

fn vergleiche(
    stand: &Stand,
    konto: &str,
    a: &Auszug,
    karte: &BTreeMap<i32, Isin>,
) -> Result<(), String> {
    bereich(stand)?;
    let pilot = stand.pilotauftragskennung(konto)?;
    let isin_von = |id| {
        karte
            .get(id)
            .ok_or("Für einen Broker-Kontrakt fehlt die ISIN.")
    };
    let bestand = a
        .positionen
        .iter()
        .map(|(id, n)| Ok((isin_von(id)?.clone(), *n)))
        .collect::<Result<BTreeMap<_, _>, &str>>()?;
    let mut offene = BTreeSet::new();
    for o in &a.orders {
        let nummer = if let Some(p) = pilot.filter(|p| p.referenz == o.referenz) {
            if u64::try_from(o.dauerhafte_id).ok() != Some(p.broker_id)
                || u64::try_from(o.kontrakt).ok() != Some(p.kontrakt)
            {
                return Err("Broker-ID oder Kontrakt des Pilotauftrags weicht ab.".into());
            }
            p.nr
        } else {
            o.referenz
                .parse::<u64>()
                .ok()
                .filter(|n| *n != 0 && n.to_string() == o.referenz)
                .filter(|n| pilot.is_none_or(|p| p.nr != *n))
                .ok_or("Offene Order hat keine eindeutige DepotSchlopf-Referenz.")?
        };
        let soll = stand
            .auftrag(nummer)
            .filter(|l| l.zustand.beim_broker())
            .ok_or("Gateway meldet eine offene Order ohne Journalbeleg.")?;
        let richtung = match soll.beleg.richtung {
            Richtung::Kauf => "Kauf",
            Richtung::Verkauf => "Verkauf",
        };
        if &soll.beleg.isin != isin_von(&o.kontrakt)?
            || soll.beleg.stueck != o.stueck
            || richtung != o.richtung
            || !offene.insert(nummer)
        {
            return Err("Eine offene Order weicht vom Journalbeleg ab.".into());
        }
    }

    let konto = Kontoauszug {
        bargeld: a.salden.gesamt,
        bestand,
        offene,
        ..Kontoauszug::default()
    };
    let fehler = abweichungen(stand, &konto);
    if !fehler.is_empty() {
        return Err(format!("Abweichung vom IBKR-Papierjournal: {fehler:?}"));
    }

    Ok(())
}

pub(crate) fn abgleichen(wurzel: &Path) -> ExitCode {
    ausgang((|| {
        let konto = kontonummer(wurzel)?;
        let ordner = ordner(wurzel, &konto);
        let pfad = ordner.join("journal.txt");
        let mut journal = Journal::oeffnen(&pfad).map_err(|_| "Journal nicht verfügbar.")?;
        let beginn = crate::jetzt().ok_or("Uhrzeit nicht verfügbar.")?;
        let tag = beginn.frankfurt_tag().ok_or("Datum nicht verfügbar.")?;
        let nach_schluss = ausfuehrungen::nach_schluss(tag, beginn);
        let mut saldenbericht = None;
        let mut kontostruktur = None;
        let mut ausfuehrungen = None;
        let mut fehlercode = "gateway";
        let vergleich: Result<(), String> = (|| {
            let client = verbinde(false)?;
            let (auszug, struktur) = auszug(&client, &konto, false, true)?;
            kontostruktur = Some(struktur);
            saldenbericht = Some(format!(
                "Abgerechnetes Bargeld: {}. Verfügbare Mittel: {}.",
                saldo_text(auszug.salden.abgerechnet),
                saldo_text(auszug.salden.verfuegbar),
            ));
            if nach_schluss {
                ausfuehrungen = Some(ausfuehrungen::lesen(&client, &konto, tag));
            }
            fehlercode = "zuordnung";
            let text = match std::fs::read_to_string(ordner.join("kontrakte.txt")) {
                Ok(t) => t,
                Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
                Err(_) => return Err("Kontraktzuordnung unlesbar.".into()),
            };
            let karte = kontrakte(&text)?;
            fehlercode = "abgleich";
            vergleiche(journal.stand(), &konto, &auszug, &karte)
        })();
        if let Some(bericht) = &saldenbericht {
            println!("[IBKR-Papier] {bericht}");
        }
        let beleg = belegtext(
            vergleich.is_err().then_some(fehlercode),
            saldenbericht.as_deref(),
            kontostruktur,
            nach_schluss,
            ausfuehrungen.as_ref(),
        );
        if journal.beobachte(tag, &beleg).is_err() {
            return Err(vergleich.err().map_or_else(
                || "Der Abgleich konnte nicht im Journal belegt werden.".into(),
                |e| format!("{e} Der Halt konnte nicht im Journal belegt werden."),
            ));
        }
        vergleich?;
        println!("[IBKR-Papier] Abgleich ohne Abweichung, im Journal belegt.");
        if let Some(Err(e)) = ausfuehrungen {
            return Err(e.text().into());
        }
        Ok(())
    })())
}

fn belegtext(
    halt: Option<&str>,
    saldenbericht: Option<&str>,
    kontostruktur: Option<&str>,
    nach_schluss: bool,
    ausfuehrungen: Option<&Result<ausfuehrungen::Nachweis, ausfuehrungen::Fehler>>,
) -> String {
    let mut text = if halt.is_some() {
        ABGLEICH_HALT
    } else {
        ABGLEICH_OK
    }
    .to_owned();
    if let Some(salden) = saldenbericht {
        let _ = write!(text, ". {salden}");
    }
    if let Some(struktur) = kontostruktur {
        let _ = write!(
            text,
            "{ABGLEICH_FELDTRENNER}{ABGLEICH_KONTOSTRUKTUR}{struktur}"
        );
    }
    if let Some(grund) = halt {
        let _ = write!(text, "{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}{grund}");
    }
    if nach_schluss {
        let _ = write!(text, "{ABGLEICH_FELDTRENNER}{ABGLEICH_AUSFUEHRUNGEN}");
        match ausfuehrungen {
            Some(Ok(beleg)) => {
                let _ = write!(text, "{} {}", beleg.zeit, beleg.ids.len());
                for id in &beleg.ids {
                    let _ = write!(text, " {id}");
                }
            }
            Some(Err(grund)) => {
                let _ = write!(text, "fehlt {}", grund.code());
            }
            None => {
                let _ = write!(text, "fehlt {}", halt.unwrap_or("abgleich"));
            }
        }
    }
    text
}

#[cfg(test)]
mod pilot_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ibkr::{OffeneOrder, Salden};
    use depot_kern::Cent;

    #[test]
    fn belegt_null_ausfuehrungen_und_fehler_getrennt_vom_kontoabgleich() -> Result<(), &'static str>
    {
        let zeit = depot_kern::Zeitpunkt::lies("2026-11-20T17:00:00Z").ok_or("Zeit fehlt")?;
        let auszug = Ok(ausfuehrungen::Nachweis {
            zeit,
            ids: BTreeSet::new(),
        });
        assert_eq!(
            belegtext(None, None, Some("Einzelkonto"), true, Some(&auszug)),
            format!(
                "{ABGLEICH_OK} | IBKR-Papier-Kontostruktur: Einzelkonto | IBKR-Papier-Ausführungen: {zeit} 0"
            )
        );
        assert_eq!(
            belegtext(Some("abgleich"), None, None, true, Some(&auszug)),
            format!(
                "{ABGLEICH_HALT} | IBKR-Papier-Halt: abgleich | IBKR-Papier-Ausführungen: {zeit} 0"
            )
        );
        assert_eq!(
            belegtext(
                None,
                None,
                None,
                true,
                Some(&Err(ausfuehrungen::Fehler::Gateway))
            ),
            format!("{ABGLEICH_OK} | IBKR-Papier-Ausführungen: fehlt gateway")
        );
        assert_eq!(
            belegtext(Some("gateway"), None, None, false, None),
            format!("{ABGLEICH_HALT} | IBKR-Papier-Halt: gateway")
        );
        Ok(())
    }

    #[test]
    fn nur_gesamtbargeld_positionen_und_orders_muessen_uebereinstimmen() -> Result<(), String> {
        let ordner = std::env::temp_dir().join(format!("depot-ibkr-test-{}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let ergebnis = (|| {
            let pfad = ordner.join("journal.txt");
            let fehler = |e| format!("{e:?}");
            Journal::einrichten(&pfad).map_err(fehler)?;
            let mut journal = Journal::oeffnen(&pfad).map_err(fehler)?;
            let start = LANGFRIST.startkapital;
            journal
                .setze_topf(&Topf::neu(TopfId::A, start).map_err(|e| format!("{e:?}"))?)
                .map_err(fehler)?;
            let mut a = Auszug {
                salden: Salden {
                    gesamt: start,
                    abgerechnet: Some(start),
                    verfuegbar: Some(start),
                },
                positionen: BTreeMap::new(),
                orders: Vec::new(),
            };
            let karte = kontrakte("123 DE0007164600")?;
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte).is_ok());
            a.salden.gesamt = Cent::NULL;
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte).is_err());
            a.salden.gesamt = start;
            a.salden.abgerechnet = None;
            a.salden.verfuegbar = Some(Cent::NULL);
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte).is_ok());
            a.positionen.insert(123, 1);
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte).is_err());
            a.positionen.clear();
            a.orders.push(OffeneOrder {
                dauerhafte_id: 4,
                referenz: "7".into(),
                kontrakt: 123,
                richtung: "Kauf",
                stueck: 1,
            });
            assert!(vergleiche(journal.stand(), "DU12345", &a, &karte).is_err());
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(ordner);
        ergebnis
    }

    #[test]
    fn kontraktzuordnung_muss_eindeutig_und_freigegeben_sein() {
        assert!(kontrakte("123 DE0007164600").is_ok());
        assert!(kontrakte("123 DE0007164600\n124 DE0007164600").is_err());
        assert!(kontrakte("123 US0378331005").is_err());
    }
}
