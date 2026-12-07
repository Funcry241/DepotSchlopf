//! Ordnet dem belegten Papierauftrag Ausführungen und EUR-Provisionen zu.

use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};

use depot_journal::ibkr_auftrag::{Ausfuehrungsnachweis, Pilotabfrage};
use depot_kern::ibkr_papier::ausfuehrungs_id_gueltig;
use depot_kern::{Cent, Zeitpunkt};
use ibapi::orders::{Execution, ExecutionSide, Executions};

use super::ausfuehrungen::ausfuehrungszeit_mit_versatz;

const ZUORDNUNG: &str = "Die Ausführung gehört nicht eindeutig zur Papierprobe.";
const DATEN: &str = "Die Ausführungsdaten der Papierprobe sind ungültig.";
const ZEIT: &str = "Die Ausführungszeit liegt außerhalb des belegten Gateway-Zeitfensters.";
const KORREKTUR: &str = "Das Gateway meldet eine Korrektur zur Ausführung.";
const PREIS_AUSSTEHEND: &str = "Der Ausführungspreis ist noch nicht bestätigt.";
const GEBUEHR: &str = "Die EUR-Gebühr der Ausführung ist ungültig oder widersprüchlich.";
const GEBUEHR_AUSSTEHEND: &str = "Gebühr ausstehend";

/// Verknüpft die vollständig abgefragten Ausführungen nach `ExecutionDataEnd` mit
/// den verfügbaren Gebührenberichten. Berichte können später eintreffen als die
/// zugehörige Ausführung oder in beiden Gateway-Streams enthalten sein.
pub(super) fn ausfuehrungen(
    antwort: Vec<Executions>,
    abfrage: &Pilotabfrage,
    konto: &str,
    broker_id: i64,
    gateway_ende: Zeitpunkt,
    gateway_versatz: i64,
) -> Result<Vec<Ausfuehrungsnachweis>, &'static str> {
    let perm_id = u64::try_from(broker_id).map_err(|_| ZUORDNUNG)?;
    if perm_id == 0 || abfrage.broker_id.is_some_and(|id| id != perm_id) {
        return Err(ZUORDNUNG);
    }
    let mut belege = BTreeMap::new();
    let mut fremde_ids = BTreeSet::new();
    let mut provisionen = Vec::new();
    for zeile in antwort {
        let daten = match zeile {
            Executions::ExecutionData(daten) => daten,
            Executions::CommissionReport(provision) => {
                provisionen.push(provision);
                continue;
            }
        };
        let meldung = daten.execution;
        let referenz_passt = meldung.order_reference == abfrage.referenz;
        let perm_id_passt = meldung.perm_id == broker_id;
        if !referenz_passt && !perm_id_passt {
            fremde_ids.insert(meldung.execution_id);
            continue;
        }
        if !referenz_passt
            || !perm_id_passt
            || meldung.account_number != konto
            || u64::try_from(daten.contract.contract_id).ok() != Some(abfrage.kontrakt)
            || daten.contract.currency.0 != "EUR"
            || meldung.side != ExecutionSide::Bought
            || meldung.liquidation != 0
        {
            return Err(ZUORDNUNG);
        }
        let beleg = nachweis(meldung, abfrage, gateway_ende, gateway_versatz)?;
        match belege.entry(beleg.id.clone()) {
            Entry::Vacant(fach) => {
                fach.insert(beleg);
            }
            Entry::Occupied(fach) if fach.get() != &beleg => return Err(DATEN),
            Entry::Occupied(_) => {}
        }
    }

    let mut staemme = BTreeSet::new();
    for id in belege.keys() {
        if fremde_ids.contains(id) {
            return Err(ZUORDNUNG);
        }
        if revisionsstamm(id).is_some_and(|stamm| !staemme.insert(stamm.to_owned())) {
            return Err(KORREKTUR);
        }
    }
    for provision in provisionen {
        let Some(beleg) = belege.get_mut(&provision.execution_id) else {
            if revisionsstamm(&provision.execution_id).is_some_and(|stamm| staemme.contains(stamm))
            {
                return Err(KORREKTUR);
            }
            continue;
        };
        let gebuehr = super::eurocent(&provision.commission.to_string())
            .filter(|gebuehr| provision.currency == "EUR" && *gebuehr >= Cent::NULL)
            .ok_or(GEBUEHR)?;
        if beleg
            .gebuehr
            .replace(gebuehr)
            .is_some_and(|alt| alt != gebuehr)
        {
            return Err(GEBUEHR);
        }
    }
    let mut gesamtmenge = 0u64;
    for beleg in belege.values() {
        if beleg.gebuehr.is_none() {
            return Err(GEBUEHR_AUSSTEHEND);
        }
        gesamtmenge = gesamtmenge
            .checked_add(beleg.stueck)
            .filter(|menge| *menge <= abfrage.stueck)
            .ok_or(DATEN)?;
    }
    Ok(belege.into_values().collect())
}

fn nachweis(
    meldung: Execution,
    abfrage: &Pilotabfrage,
    gateway_ende: Zeitpunkt,
    gateway_versatz: i64,
) -> Result<Ausfuehrungsnachweis, &'static str> {
    if meldung.pending_price_revision {
        return Err(PREIS_AUSSTEHEND);
    }
    let zeit = ausfuehrungszeit_mit_versatz(&meldung.time, Some(gateway_versatz))
        .filter(|zeit| (abfrage.versuch..=gateway_ende).contains(zeit))
        .ok_or(ZEIT)?;
    let stueck = super::stueck(meldung.shares).map_err(|_| DATEN)?;
    let kurs = super::eurocent(&meldung.price.to_string())
        .filter(|kurs| *kurs > Cent::NULL && *kurs <= abfrage.limit)
        .ok_or(DATEN)?;
    if stueck == 0 || !ausfuehrungs_id_gueltig(&meldung.execution_id) || meldung.exchange.is_empty()
    {
        return Err(DATEN);
    }
    Ok(Ausfuehrungsnachweis {
        id: meldung.execution_id,
        platz: meldung.exchange,
        zeit,
        stueck,
        kurs,
        gebuehr: None,
    })
}

fn revisionsstamm(id: &str) -> Option<&str> {
    let (stamm, revision) = id.rsplit_once('.')?;
    (!revision.is_empty() && revision.bytes().all(|b| b.is_ascii_digit())).then_some(stamm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::orders::{CommissionReport, ExecutionData};

    const KONTO: &str = "DU1234";
    const PERM_ID: i64 = 329;
    const REFERENZ: &str = "c1-test";
    const ERSTE_ID: &str = "probe.1.01";
    const ZWEITE_ID: &str = "probe.2.01";

    fn zeitpunkt(text: &str) -> Result<Zeitpunkt, &'static str> {
        Zeitpunkt::lies(text).ok_or("Ungültige Testzeit")
    }

    fn pruefe(antwort: Vec<Executions>) -> Result<Vec<Ausfuehrungsnachweis>, &'static str> {
        ausfuehrungen(
            antwort,
            &Pilotabfrage {
                nr: 1,
                referenz: REFERENZ.into(),
                versuch: zeitpunkt("2026-12-07T12:00:00Z")?,
                broker_id: Some(329),
                kontrakt: 142,
                stueck: 2,
                limit: Cent(1020),
            },
            KONTO,
            PERM_ID,
            zeitpunkt("2026-12-07T12:02:00Z")?,
            -18_000,
        )
    }

    fn ausfuehrung(id: &str) -> ExecutionData {
        let mut daten = ExecutionData::default();
        daten.contract.contract_id = 142;
        daten.contract.currency.0 = "EUR".into();
        daten.execution.execution_id = id.into();
        daten.execution.account_number = KONTO.into();
        daten.execution.order_reference = REFERENZ.into();
        daten.execution.perm_id = PERM_ID;
        daten.execution.side = ExecutionSide::Bought;
        daten.execution.time = "20261207-12:01:00".into();
        daten.execution.exchange = "IBIS".into();
        daten.execution.shares = 1.0;
        daten.execution.price = 10.12;
        daten
    }

    fn gebuehr(id: &str) -> Executions {
        Executions::CommissionReport(CommissionReport {
            execution_id: id.into(),
            commission: 0.25,
            currency: "EUR".into(),
            ..CommissionReport::default()
        })
    }

    #[test]
    fn spaete_gebuehr_belegt_dieselbe_zweite_fuellung_beim_naechsten_abruf()
    -> Result<(), &'static str> {
        let abruf = || {
            vec![
                Executions::ExecutionData(ausfuehrung(ERSTE_ID)),
                gebuehr(ERSTE_ID),
                Executions::ExecutionData(ausfuehrung(ZWEITE_ID)),
            ]
        };
        assert_eq!(pruefe(abruf()), Err("Gebühr ausstehend"));

        let mut nachtrag = abruf();
        nachtrag.push(Executions::ExecutionData(ausfuehrung(ERSTE_ID)));
        nachtrag.extend([gebuehr(ERSTE_ID), gebuehr(ZWEITE_ID), gebuehr(ZWEITE_ID)]);
        let belege = pruefe(nachtrag)?;
        assert!(
            belege
                .iter()
                .map(|beleg| beleg.id.as_str())
                .eq([ERSTE_ID, ZWEITE_ID])
        );
        assert!(belege.iter().all(|beleg| {
            beleg.kurs == Cent(1012)
                && beleg.stueck == 1
                && beleg.gebuehr == Some(Cent(25))
                && beleg.platz == "IBIS"
        }));
        Ok(())
    }

    #[test]
    fn unbeteiligte_order_bleibt_ohne_einfluss_bis_ihre_ausfuehrungskennung_kollidiert()
    -> Result<(), &'static str> {
        let mut fremd = ausfuehrung(ERSTE_ID);
        fremd.execution.order_reference = "andere-order".into();
        fremd.execution.perm_id = 330;
        assert!(
            pruefe(vec![
                Executions::ExecutionData(fremd.clone()),
                gebuehr(ERSTE_ID),
            ])?
            .is_empty()
        );
        assert_eq!(
            pruefe(vec![
                Executions::ExecutionData(fremd),
                Executions::ExecutionData(ausfuehrung(ERSTE_ID)),
                gebuehr(ERSTE_ID),
            ]),
            Err(ZUORDNUNG),
        );
        Ok(())
    }

    #[test]
    fn teilweise_passende_identitaet_reicht_nicht() {
        let aenderungen: [fn(&mut ExecutionData); 6] = [
            |daten| daten.execution.order_reference = "andere-order".into(),
            |daten| daten.execution.perm_id = 330,
            |daten| daten.execution.account_number = "DU1235".into(),
            |daten| daten.contract.contract_id = 143,
            |daten| daten.contract.currency.0 = "USD".into(),
            |daten| daten.execution.side = ExecutionSide::Sold,
        ];
        for aenderung in aenderungen {
            let mut daten = ausfuehrung(ERSTE_ID);
            aenderung(&mut daten);
            assert_eq!(
                pruefe(vec![Executions::ExecutionData(daten)]),
                Err(ZUORDNUNG)
            );
        }
    }

    #[test]
    fn widerspruechliche_gebuehren_werden_abgewiesen() {
        for (provision, waehrung) in [(0.23, "EUR"), (0.25, "USD"), (0.251, "EUR"), (-0.25, "EUR")]
        {
            let zweite_provision = Executions::CommissionReport(CommissionReport {
                execution_id: ERSTE_ID.into(),
                commission: provision,
                currency: waehrung.into(),
                ..CommissionReport::default()
            });
            assert_eq!(
                pruefe(vec![
                    gebuehr(ERSTE_ID),
                    Executions::ExecutionData(ausfuehrung(ERSTE_ID)),
                    zweite_provision,
                ]),
                Err(GEBUEHR),
            );
        }
    }

    #[test]
    fn zweifelhafte_ausfuehrungsrevisionen_bleiben_offen() {
        let revision = "probe.1.02";
        for zweiter_beleg in [
            Executions::ExecutionData(ausfuehrung(revision)),
            gebuehr(revision),
        ] {
            assert_eq!(
                pruefe(vec![
                    Executions::ExecutionData(ausfuehrung(ERSTE_ID)),
                    gebuehr(ERSTE_ID),
                    zweiter_beleg,
                ]),
                Err(KORREKTUR),
            );
        }
        let mut offen = ausfuehrung(ERSTE_ID);
        offen.execution.pending_price_revision = true;
        assert_eq!(
            pruefe(vec![Executions::ExecutionData(offen), gebuehr(ERSTE_ID)]),
            Err(PREIS_AUSSTEHEND),
        );
    }

    #[test]
    fn ungenaue_oder_unvereinbare_preise_und_mengen_werden_abgewiesen() {
        for (kurs, menge) in [
            (10.123, 1.0),
            (10.21, 1.0),
            (10.12, 0.0),
            (10.12, 1.5),
            (10.12, 3.0),
        ] {
            let mut daten = ausfuehrung(ERSTE_ID);
            daten.execution.price = kurs;
            daten.execution.shares = menge;
            assert_eq!(
                pruefe(vec![Executions::ExecutionData(daten), gebuehr(ERSTE_ID)]),
                Err(DATEN),
            );
        }
    }

    #[test]
    fn ausfuehrungszeit_respektiert_format_und_sitzungsversatz() -> Result<(), &'static str> {
        let erwartet = zeitpunkt("2026-12-07T12:01:00Z")?;
        for zeit in [
            "20261207-12:01:00",
            "20261207  07:01:00",
            "20261207 13:01:00 Europe/Berlin",
            "2026-12-07T12:01:00Z",
        ] {
            let mut daten = ausfuehrung(ERSTE_ID);
            daten.execution.time = zeit.into();
            let belege = pruefe(vec![Executions::ExecutionData(daten), gebuehr(ERSTE_ID)])?;
            assert!(belege.iter().map(|beleg| beleg.zeit).eq([erwartet]));
        }
        for zeit in [
            "20261207 12:01:00",
            "20261207-11:59:59",
            "20261207-12:02:01",
        ] {
            let mut daten = ausfuehrung(ERSTE_ID);
            daten.execution.time = zeit.into();
            assert_eq!(pruefe(vec![Executions::ExecutionData(daten)]), Err(ZEIT));
        }
        Ok(())
    }
}
