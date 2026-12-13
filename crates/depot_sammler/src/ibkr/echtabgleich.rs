//! Lesender Vergleich auf Einzelabruf oder nach Einschalten der Leseautomatik. Keine Freigabe und keine
//! Buchung aus Momentaufnahmen. Eine offene Absicht braucht den Orderbeleg.
mod abnahme;
mod handel;
use super::ausfuehrungen::{ausfuehrungszeit_mit_versatz, gateway_uhr, verbindung_unterbrochen};
use super::{Auszug, FRIST, eurocent, stueck};
use depot_journal::{
    Journal, Stand,
    bereich::{Bereich, Echt},
    bereichshalt,
    ibkr_auftrag::Ausfuehrungsnachweis,
};
use depot_kern::{Cent, Zeitpunkt};
use depot_regelwerk::Richtung;
pub use handel::{eunl_kontrakt, handelssaldo, orderstand};
use ibapi::{
    Client,
    orders::{ExecutionFilter, ExecutionSide, Executions},
};
use std::{collections::BTreeMap, path::Path, process::ExitCode};

const SITZUNG: &str = "Echtgeld-Sitzung nicht durchgehend bestätigt. Erneut abgleichen.";
const DATEN: &str = "Ausführungen oder Gebühren unvollständig. Abgleich ausstehend.";
const ABWEICHUNG: &str = "Echtgeld angehalten. Bargeld, Positionen, offene Aufträge oder Ausführungen weichen vom Journal ab.";

fn auszug(client: &Client, konto: &str) -> Result<Auszug, &'static str> {
    Ok(Auszug {
        salden: super::summen_lesen(client, konto, false, false)?.0,
        positionen: super::positionen_lesen(client, konto, false)?,
        orders: super::orders_lesen(client, konto, false)?,
    })
}

struct Fuellung {
    referenz: String,
    broker_id: u64,
    kontrakt: u64,
    richtung: Richtung,
    beleg: Ausfuehrungsnachweis,
}

fn belege(
    konto: &str,
    antwort: Vec<Executions>,
    versatz: i64,
    ende: Zeitpunkt,
) -> Result<Vec<Fuellung>, &'static str> {
    let mut daten = BTreeMap::new();
    let mut kosten = BTreeMap::new();
    for zeile in antwort {
        match zeile {
            Executions::CommissionReport(g) => {
                let cent = eurocent(&g.commission.to_string())
                    .filter(|c| g.currency == "EUR" && *c >= Cent::NULL)
                    .ok_or(DATEN)?;
                if kosten
                    .insert(g.execution_id, cent)
                    .is_some_and(|alt| alt != cent)
                {
                    return Err(DATEN);
                }
            }
            Executions::ExecutionData(d) => {
                let e = d.execution;
                if e.account_number != konto
                    || d.contract.currency.0 != "EUR"
                    || e.liquidation != 0
                    || e.pending_price_revision
                    || e.exchange.is_empty()
                    || e.order_reference.is_empty()
                    || !depot_kern::ibkr_papier::ausfuehrungs_id_gueltig(&e.execution_id)
                {
                    return Err(DATEN);
                }
                let f = Fuellung {
                    referenz: e.order_reference,
                    broker_id: u64::try_from(e.perm_id)
                        .ok()
                        .filter(|v| *v > 0)
                        .ok_or(DATEN)?,
                    kontrakt: u64::try_from(d.contract.contract_id)
                        .ok()
                        .filter(|v| *v > 0)
                        .ok_or(DATEN)?,
                    richtung: match e.side {
                        ExecutionSide::Bought => Richtung::Kauf,
                        ExecutionSide::Sold => Richtung::Verkauf,
                    },
                    beleg: Ausfuehrungsnachweis {
                        id: e.execution_id.clone(),
                        platz: e.exchange,
                        zeit: ausfuehrungszeit_mit_versatz(&e.time, Some(versatz))
                            .filter(|z| *z <= ende)
                            .ok_or(DATEN)?,
                        stueck: stueck(e.shares).ok().filter(|s| *s > 0).ok_or(DATEN)?,
                        kurs: eurocent(&e.price.to_string())
                            .filter(|k| *k > Cent::NULL)
                            .ok_or(DATEN)?,
                        gebuehr: None,
                    },
                };
                if daten.insert(e.execution_id, f).is_some() {
                    return Err(DATEN);
                }
            }
        }
    }
    for (id, f) in &mut daten {
        f.beleg.gebuehr = Some(kosten.remove(id).ok_or(DATEN)?);
    }
    if !kosten.is_empty() {
        return Err(DATEN);
    }
    Ok(daten.into_values().collect())
}

enum Befund {
    Offen(&'static str),
    Abweichung,
}

fn vergleiche(
    stand: &Stand,
    konto: &str,
    ist: &Auszug,
    fuellungen: &[Fuellung],
    tag: depot_kern::Datum,
) -> Result<(), Befund> {
    if !stand.toepfe().contains_key(&depot_kern::TopfId::A) {
        return Err(Befund::Offen("Der Anfangsbestand im Echtjournal fehlt."));
    }
    let offen = stand.offene_auftraege().next().is_some();
    for f in fuellungen {
        if stand.echtfuellung_passt(
            konto,
            &f.referenz,
            f.broker_id,
            f.kontrakt,
            f.richtung,
            &f.beleg,
        ) {
            continue;
        }
        if !offen
            || !stand.echtfuellung_ausstehend(
                konto,
                &f.referenz,
                f.broker_id,
                f.kontrakt,
                f.richtung,
                &f.beleg.id,
            )
        {
            return Err(Befund::Abweichung);
        }
    }
    if offen {
        return Err(Befund::Offen(
            "Auftrag ungeklärt. Vollständigen Orderbeleg abwarten. Nicht erneut senden.",
        ));
    }
    let reserve = stand
        .echte_reserve(konto)
        .map_err(|_| Befund::Abweichung)?
        .unwrap_or(Cent::NULL);
    let geld = ist
        .salden
        .gesamt
        .checked_sub(reserve)
        .ok_or(Befund::Abweichung)?;
    if !ist.orders.is_empty() || !stand.echtbestand_passt(konto, geld, &ist.positionen) {
        return Err(Befund::Abweichung);
    }
    let ids = fuellungen.iter().map(|f| f.beleg.id.as_str()).collect();
    if !stand.echte_tagesbelege_vollstaendig(tag, &ids) {
        return Err(Befund::Offen(DATEN));
    }
    let s = &ist.salden;
    if [s.abgerechnet, s.verfuegbar]
        .iter()
        .any(|v| v.is_none_or(|c| c < Cent::NULL || c > s.gesamt))
    {
        return Err(Befund::Offen(
            "Abgerechnetes oder verfügbares EUR-Guthaben fehlt oder ist widersprüchlich.",
        ));
    }
    Ok(())
}

fn pruefe(wurzel: &Path) -> Result<(), String> {
    let daten = wurzel.join("daten");
    let b = Bereich::<Echt>::laden(&daten)
        .map_err(|e| e.to_string())?
        .ok_or("Echtgeld ist nicht eingerichtet.")?;
    depot_journal::freigaben::abnahme::vermerke(&b, crate::jetzt().ok_or(SITZUNG)?, None)?;
    let pfad = b.daten().join("journal.txt");
    let neu = !Journal::eingerichtet(&pfad).map_err(|_| "Echtjournal nicht lesbar.")?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", b.port()))
        .client_id(super::CLIENT_ID)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|_| SITZUNG)?;
    super::identitaet::pruefe_cash_in_sitzung(&client, &daten, &b)?;
    let versatz = i64::from(
        client
            .connection_time()
            .ok_or(SITZUNG)?
            .offset()
            .whole_seconds(),
    );
    let start = gateway_uhr(&client).map_err(|_| SITZUNG)?;
    let tag = start.frankfurt_tag().ok_or(SITZUNG)?;
    if crate::jetzt().and_then(Zeitpunkt::frankfurt_tag) != Some(tag) {
        return Err(SITZUNG.into());
    }
    let vorher = auszug(&client, b.konto());
    let antwort = client
        .executions(ExecutionFilter {
            account_code: b.konto().to_owned(),
            ..ExecutionFilter::default()
        })
        .and_then(|sub| sub.collect_to_end_within(FRIST))
        .map_err(|_| DATEN);
    let nachher = auszug(&client, b.konto());
    let konten = super::konten_lesen(&client, false)?;
    bereichshalt::pruefe_gatewaykonten(&daten, b.port(), &konten)?;
    let vorher = vorher?;
    let ende = gateway_uhr(&client).map_err(|_| SITZUNG)?;
    if !matches!(konten.as_slice(), [k] if k == b.konto())
        || ende < start
        || start.frankfurt_tag() != ende.frankfurt_tag()
        || !client.is_connected()
        || std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code))
        || Bereich::<Echt>::laden(&daten)
            .map_err(|e| e.to_string())?
            .as_ref()
            != Some(&b)
        || vorher != nachher?
    {
        return Err(SITZUNG.into());
    }
    let fuellungen = belege(b.konto(), antwort?, versatz, ende)?;
    if neu {
        bereichshalt::pruefe(&daten, b.daten())?;
        initialisiere(&b, &vorher, &fuellungen, tag)?;
    }
    auswerten(&b, &vorher, &fuellungen, tag)?;
    if b.leseautomatik() == Ok(true) && depot_journal::freigaben::abnahme::journal_bereit(&b) {
        abnahme::aktualisiere(&b, ende)?;
    }
    Ok(())
}

fn initialisiere(
    b: &Bereich<Echt>,
    ist: &Auszug,
    fuellungen: &[Fuellung],
    tag: depot_kern::Datum,
) -> Result<(), String> {
    use depot_kern::{Topf, TopfId, abdruck::sha256_hex, messlatte::ibkr::LANGFRIST};
    let geld = LANGFRIST.startkapital;
    let s = &ist.salden;
    if !ist.orders.is_empty()
        || !ist.positionen.is_empty()
        || !fuellungen.is_empty()
        || s.gesamt < geld
        || s.abgerechnet != Some(s.gesamt)
        || s.verfuegbar != Some(s.gesamt)
    {
        return Err("Für den Start sind ein leerer Bestand, keine Aufträge oder Ausführungen und mindestens 1.000 € vollständig abgerechnetes, verfügbares Bargeld nötig.".into());
    }
    let rest = s.gesamt.checked_sub(geld).ok_or(DATEN)?;
    let beleg = format!(
        "echt-start-v1;{};{}",
        sha256_hex(b.konto().as_bytes()),
        rest.0
    );
    let topf = Topf::neu(TopfId::A, geld).map_err(|_| DATEN)?;
    let pfad = b.daten().join("journal.txt");
    Journal::einrichten(&pfad)
        .and_then(|()| Journal::oeffnen(&pfad))
        .and_then(|mut j| {
            j.setze_topf(&topf)?;
            j.beobachte(tag, &beleg)
        })
        .map_err(|_| "Echtjournal konnte nicht neu eingerichtet werden.".into())
}

fn auswerten(
    b: &Bereich<Echt>,
    ist: &Auszug,
    fuellungen: &[Fuellung],
    tag: depot_kern::Datum,
) -> Result<(), String> {
    let pfad = b.daten().join("journal.txt");
    match Journal::pruefe_lesend_begrenzt(&pfad, 48 * 1024 * 1024, |stand| {
        vergleiche(stand, b.konto(), ist, fuellungen, tag)
    })
    .map_err(|_| "Echtjournal nicht lesbar.")?
    {
        Ok(()) => Ok(()),
        Err(Befund::Offen(grund)) => Err(grund.into()),
        Err(Befund::Abweichung) => {
            bereichshalt::setzen(b.daten())?;
            Err(ABWEICHUNG.into())
        }
    }
}

pub fn ausfuehren(wurzel: &Path) -> ExitCode {
    match pruefe(wurzel) {
        Ok(()) => {
            println!(
                "[IBKR-Echt] Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Bestehende Sperren bleiben erhalten."
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[IBKR-Echt] {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibapi::orders::{CommissionReport, ExecutionData};
    fn order(side: ExecutionSide) -> Executions {
        let mut d = ExecutionData::default();
        d.contract.currency.0 = "EUR".into();
        d.contract.contract_id = 123;
        let e = &mut d.execution;
        e.account_number = "U61723".into();
        e.execution_id = "test.1.01".into();
        e.order_reference = "test".into();
        e.perm_id = 4711;
        e.time = "20261207-12:01:00".into();
        e.exchange = "IBIS".into();
        e.side = side;
        e.shares = 2.0;
        e.price = 110.25;
        Executions::ExecutionData(d)
    }
    fn gebuehr(wert: f64) -> Executions {
        Executions::CommissionReport(CommissionReport {
            execution_id: "test.1.01".into(),
            commission: wert,
            currency: "EUR".into(),
            ..CommissionReport::default()
        })
    }
    #[test]
    fn kauf_und_verkauf_nur_mit_gebundener_gebuehr() -> Result<(), &'static str> {
        let ende = Zeitpunkt::lies("2026-12-07T12:02:00Z").ok_or("Zeit")?;
        for (seite, richtung) in [
            (ExecutionSide::Bought, Richtung::Kauf),
            (ExecutionSide::Sold, Richtung::Verkauf),
        ] {
            let d = belege("U61723", vec![gebuehr(0.25), order(seite)], 0, ende)?;
            let [f] = d.as_slice() else {
                return Err("Anzahl");
            };
            assert_eq!(f.richtung, richtung);
            assert_eq!(f.beleg.kurs, Cent(11025));
            assert_eq!(f.beleg.gebuehr, Some(Cent(25)));
            assert_eq!(f.beleg.stueck, 2);
        }
        let kauf = || order(ExecutionSide::Bought);
        for zeilen in [
            vec![kauf()],
            vec![gebuehr(0.25)],
            vec![kauf(), kauf(), gebuehr(0.25)],
            vec![kauf(), gebuehr(0.25), gebuehr(0.26)],
        ] {
            assert!(belege("U61723", zeilen, 0, ende).is_err());
        }
        assert!(belege("U99999", vec![kauf(), gebuehr(0.25)], 0, ende).is_err());
        Ok(())
    }

    #[test]
    fn start_bindet_ueberschuss_und_ueberschreibt_nichts() -> Result<(), String> {
        let basis = std::env::temp_dir().join(format!("depot-echt-start-{}", std::process::id()));
        std::fs::create_dir(&basis).map_err(|e| e.to_string())?;
        let b = Bereich::<Echt>::einrichten(&basis, "U61723").map_err(|e| e.to_string())?;
        let tag = depot_kern::Datum::neu(2026, 12, 7).ok_or("Tag")?;
        let geld = Cent(123_456);
        let mut ist = Auszug {
            salden: super::super::Salden {
                gesamt: geld,
                abgerechnet: None,
                verfuegbar: Some(geld),
            },
            positionen: BTreeMap::new(),
            orders: vec![],
        };
        assert!(initialisiere(&b, &ist, &[], tag).is_err());
        ist.salden.abgerechnet = Some(geld);
        ist.positionen.insert(123, 1);
        assert!(initialisiere(&b, &ist, &[], tag).is_err());
        ist.positionen.clear();
        initialisiere(&b, &ist, &[], tag)?;
        assert!(initialisiere(&b, &ist, &[], tag).is_err());
        auswerten(&b, &ist, &[], tag)?;
        Journal::pruefe_lesend(&b.daten().join("journal.txt"), |s| {
            assert_eq!(s.echte_reserve(b.konto()), Ok(Some(Cent(23_456))));
            assert!(s.echte_reserve("U61724").is_err());
        })
        .map_err(|e| format!("{e:?}"))?;
        std::fs::remove_dir_all(basis).map_err(|e| e.to_string())
    }

    #[test]
    fn abweichung_haelt_nur_echt_und_keine_probe_entsperrt() -> Result<(), String> {
        use depot_kern::{Datum, Topf, TopfId};
        let basis =
            std::env::temp_dir().join(format!("depot-leseabgleich-test-{}", std::process::id()));
        std::fs::create_dir(&basis).map_err(|e| e.to_string())?;
        let b = Bereich::<Echt>::einrichten(&basis, "U61723").map_err(|e| e.to_string())?;
        let pfad = b.daten().join("journal.txt");
        let geld = Cent(100_000);
        let tag = Datum::neu(2026, 12, 7).ok_or("Tag")?;
        b.belege_gatewaykontoart(Zeitpunkt::neu(tag, 12, 0, 0).ok_or("Zeit")?, Some("CASH"))
            .map_err(|e| e.to_string())?;
        let mut ist = Auszug {
            salden: super::super::Salden {
                gesamt: geld,
                abgerechnet: Some(geld),
                verfuegbar: Some(geld),
            },
            positionen: BTreeMap::new(),
            orders: vec![],
        };
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        assert!(auswerten(&b, &ist, &[], tag).is_err());
        let topf = Topf::neu(TopfId::A, geld).map_err(|e| format!("{e:?}"))?;
        Journal::oeffnen(&pfad)
            .and_then(|mut j| j.setze_topf(&topf))
            .map_err(|e| format!("{e:?}"))?;
        auswerten(&b, &ist, &[], tag)?;
        ist.salden.abgerechnet = None;
        assert!(auswerten(&b, &ist, &[], tag).is_err());
        bereichshalt::pruefe(&basis, b.daten())?;
        ist.salden.abgerechnet = Some(geld);
        ist.positionen.insert(123, 1);
        assert!(auswerten(&b, &ist, &[], tag).is_err());
        ist.positionen.clear();
        auswerten(&b, &ist, &[], tag)?;
        assert!(bereichshalt::ist_bereichshalt(&basis, b.daten())?);
        bereichshalt::pruefe_gemeinsam(&basis)?;
        std::fs::remove_dir_all(basis).map_err(|e| e.to_string())
    }
}
