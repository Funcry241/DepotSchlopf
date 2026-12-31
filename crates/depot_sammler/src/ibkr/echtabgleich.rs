//! Lesender Vergleich auf Einzelabruf oder nach Einschalten der Leseautomatik. Keine Freigabe und keine
//! Buchung aus Momentaufnahmen. Eine offene Absicht braucht den Orderbeleg.
mod abnahme;
mod eunl;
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

fn sitzung(grund: &'static str) -> String {
    format!("{grund} Abgleich abgebrochen.")
}

// Der Handelspfad benötigt weiterhin die statische Abbruchmeldung.
const SITZUNG: &str = "Echtgeld-Sitzung nicht durchgehend bestätigt. Erneut abgleichen.";
const DATEN: &str = "E21 · Ausführungen oder Gebühren unvollständig. Abgleich ausstehend.";
const ABWEICHUNG: &str = "Echtgeld angehalten. Bargeld, Positionen, offene Aufträge oder Ausführungen weichen vom Journal ab.";

fn auszug(client: &Client, konto: &str) -> Result<Auszug, &'static str> {
    Ok(Auszug {
        salden: super::summen_lesen(client, konto, false, false)?.0,
        positionen: super::positionen_lesen(client, konto, false)?,
        orders: super::orders_lesen(client, konto, false)?,
    })
}

// Beide Auszüge unabhängig ergänzen. Ein Wechsel der Quelle zählt als Abweichung.
fn datiert(
    auszug: &Result<Auszug, &'static str>,
    abruf: impl FnOnce() -> Result<Cent, &'static str>,
) -> Result<Option<Cent>, &'static str> {
    match auszug {
        Ok(a) if a.salden.abgerechnet.is_none() && a.salden.verfuegbar.is_some() => {
            abruf().map(Some)
        }
        _ => Ok(None),
    }
}

fn ergaenze(
    vorher: &mut Auszug,
    nachher: &Auszug,
    erster: Result<Option<Cent>, &'static str>,
    zweiter: Result<Option<Cent>, &'static str>,
) -> Result<(), String> {
    pruefe_auszuege(vorher, nachher)?;
    let fehlt =
        || sitzung("E22 · Datierter EUR-Abrechnungsnachweis fehlt oder ist widersprüchlich.");
    let a = erster.map_err(|_| fehlt())?;
    if a != zweiter.map_err(|_| fehlt())? {
        return Err(fehlt());
    }
    if let Some(betrag) = a {
        if betrag < Cent::NULL || vorher.salden.abgerechnet.is_some() {
            return Err(fehlt());
        }
        super::pruefe_datierten_saldo(&vorher.salden, &nachher.salden, betrag)
            .map_err(|_| fehlt())?;
        vorher.salden.abgerechnet = Some(betrag);
    }
    Ok(())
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
    let daten = ausfuehrungen(konto, antwort, versatz, ende)?;
    if daten.iter().any(|f| f.beleg.gebuehr.is_none()) {
        return Err(DATEN);
    }
    Ok(daten)
}

fn ausfuehrungen(
    konto: &str,
    antwort: Vec<Executions>,
    versatz: i64,
    ende: Zeitpunkt,
) -> Result<Vec<Fuellung>, &'static str> {
    fuellstand(konto, &antwort, versatz, Some(ende), true)
}

// Vor Streamende dürfen Gebühren noch auf die passende Ausführung warten.
// Zuordnung und Widersprüche sind schon mit der ersten Zeile prüfbar.
fn fuellstand(
    konto: &str,
    antwort: &[Executions],
    versatz: i64,
    ende: Option<Zeitpunkt>,
    vollstaendig: bool,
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
                    .insert(g.execution_id.clone(), cent)
                    .is_some_and(|alt| alt != cent)
                {
                    return Err(DATEN);
                }
            }
            Executions::ExecutionData(d) => {
                let e = &d.execution;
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
                    referenz: e.order_reference.clone(),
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
                        platz: e.exchange.clone(),
                        zeit: ausfuehrungszeit_mit_versatz(&e.time, Some(versatz))
                            .filter(|z| ende.is_none_or(|bis| *z <= bis))
                            .ok_or(DATEN)?,
                        stueck: stueck(e.shares).ok().filter(|s| *s > 0).ok_or(DATEN)?,
                        kurs: eurocent(&e.price.to_string())
                            .filter(|k| *k > Cent::NULL)
                            .ok_or(DATEN)?,
                        gebuehr: None,
                    },
                };
                if daten.insert(e.execution_id.clone(), f).is_some() {
                    return Err(DATEN);
                }
            }
        }
    }
    for (id, f) in &mut daten {
        f.beleg.gebuehr = kosten.remove(id);
    }
    if vollstaendig && !kosten.is_empty() {
        return Err(DATEN);
    }
    Ok(daten.into_values().collect())
}

enum Befund {
    Offen(&'static str),
    Abweichung,
    MehrBargeld,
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
    if stand.echtprofil() == Some(&depot_kern::messlatte::ibkr::LANGFRIST)
        && stand.echte_reserve(konto).ok().flatten().is_some()
        && stand.letzte_kennung() == 0
        && stand.toepfe().get(&depot_kern::TopfId::A).is_some_and(|t| {
            t.positionen().is_empty()
                && t.bargeld() == depot_kern::messlatte::ibkr::LANGFRIST.startkapital
        })
        && stand.auftraege().is_empty()
        && ist.orders.is_empty()
        && ist.positionen.is_empty()
        && fuellungen.is_empty()
        && geld > depot_kern::messlatte::ibkr::LANGFRIST.startkapital
    {
        return Err(Befund::MehrBargeld);
    }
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

fn pruefe_auszuege(vorher: &Auszug, nachher: &Auszug) -> Result<(), String> {
    if vorher != nachher {
        return Err(sitzung(if vorher.salden != nachher.salden {
            "E15 · Salden während des Abrufs geändert. Stand prüfen."
        } else if vorher.positionen != nachher.positionen {
            "E16 · Positionen während des Abrufs geändert. Stand prüfen."
        } else {
            "E17 · Auftragsstand während des Abrufs geändert. Stand prüfen."
        }));
    }
    Ok(())
}

fn pruefe_tag(start: Zeitpunkt, rechner: Option<Zeitpunkt>) -> Result<depot_kern::Datum, String> {
    let tag = start.frankfurt_tag().ok_or_else(|| {
        sitzung("E04 · Gateway-Datum zu Beginn ungültig. Uhrzeit und Zeitzone prüfen.")
    })?;
    if rechner
        .and_then(Zeitpunkt::frankfurt_tag)
        .ok_or_else(|| sitzung("E05 · Rechnerzeit nicht lesbar. Windows-Uhr prüfen."))?
        != tag
    {
        return Err(sitzung(
            "E06 · Gateway und Rechner melden verschiedene Frankfurter Kalendertage. Uhren prüfen.",
        ));
    }
    Ok(tag)
}

fn pruefe_zeitfolge(start: Zeitpunkt, ende: Zeitpunkt) -> Result<(), String> {
    if ende < start {
        return Err(sitzung(
            "E09 · Gateway-Uhr ist zurückgesprungen. Uhrzeit und Zeitzone prüfen.",
        ));
    }
    if start.frankfurt_tag() != ende.frankfurt_tag() {
        return Err(sitzung(
            "E10 · Tageswechsel während des Abrufs. Erneut abgleichen.",
        ));
    }
    Ok(())
}

fn gateway_versatz(client: &Client) -> Result<i64, String> {
    Ok(i64::from(
        client
            .connection_time()
            .ok_or_else(|| {
                sitzung("E02 · Gateway-Verbindungszeit fehlt. Zeitzone des Gateways prüfen.")
            })?
            .offset()
            .whole_seconds(),
    ))
}

fn beginne_abgleich(b: &Bereich<Echt>, zeit: Zeitpunkt) -> Result<(), String> {
    depot_journal::freigaben::abnahme::vermerke(b, zeit, None)
}

#[derive(Clone, Copy)]
enum Abruf<'a> {
    Abgleich,
    Wechsel(Option<&'a str>),
}

fn lade_bereich(daten: &Path, modus: Abruf<'_>) -> Result<Bereich<Echt>, String> {
    let b = Bereich::<Echt>::laden(daten)
        .map_err(|e| e.to_string())?
        .ok_or("Echtgeld ist nicht eingerichtet.")?;
    if let Abruf::Wechsel(Some(alt)) = modus
        && b.wechselstand().as_deref() != Some(alt)
    {
        return Err("Profilwechsel veraltet. Aufgaben erneut öffnen.".into());
    }
    Ok(b)
}

fn pruefe(wurzel: &Path, modus: Abruf<'_>) -> Result<(), String> {
    let daten = wurzel.join("daten");
    let b = lade_bereich(&daten, modus)?;
    beginne_abgleich(
        &b,
        crate::jetzt()
            .ok_or_else(|| sitzung("E00 · Systemzeit fehlt. Uhrzeit und Zeitzone prüfen."))?,
    )?;
    let pfad = b.daten().join("journal.txt");
    let neu = !Journal::eingerichtet(&pfad).map_err(|_| "Echtjournal nicht lesbar.")?;
    let (client, hinweise) = Client::builder()
        .address(format!("127.0.0.1:{}", b.port()))
        .client_id(super::CLIENT_ID)
        .max_reconnect_attempts(0)
        .connect_with_notice_stream()
        .map_err(|_| {
            sitzung(
                "E01 · Verbindung zum Echt-Gateway fehlgeschlagen. Anmeldung und API-Port prüfen.",
            )
        })?;
    super::identitaet::pruefe_cash_in_sitzung(&client, &daten, &b)?;
    let versatz = gateway_versatz(&client)?;
    let start = gateway_uhr(&client).map_err(|_| {
        sitzung("E03 · Gateway-Uhr zu Beginn nicht abrufbar. Gateway-Verbindung prüfen.")
    })?;
    let tag = pruefe_tag(start, crate::jetzt())?;
    let abruf = || super::diagnose::echt::betrag(&client, b.konto(), tag);
    let vorher = auszug(&client, b.konto());
    let erster = datiert(&vorher, abruf);
    let antwort = client
        .executions(ExecutionFilter {
            account_code: b.konto().to_owned(),
            ..ExecutionFilter::default()
        })
        .and_then(|sub| sub.collect_to_end_within(FRIST))
        .map_err(|_| DATEN);
    let nachher = auszug(&client, b.konto());
    let zweiter = datiert(&nachher, abruf);
    let konten = super::konten_lesen(&client, false)
        .map_err(|_| sitzung("E20 · Kontenliste fehlt. Anmeldung prüfen."))?;
    bereichshalt::pruefe_gatewaykonten(&daten, b.port(), &konten)?;
    let mut vorher = vorher.map_err(|_| {
        sitzung("E18 · Erster Kontoauszug unvollständig. Gateway und API-Rechte prüfen.")
    })?;
    let ende = gateway_uhr(&client).map_err(|_| {
        sitzung("E07 · Gateway-Uhr am Ende nicht abrufbar. Gateway-Verbindung prüfen.")
    })?;
    if !matches!(konten.as_slice(), [k] if k == b.konto()) {
        return Err(sitzung(
            "E08 · Kontozuordnung am Ende nicht eindeutig. Anmeldung prüfen.",
        ));
    }
    pruefe_zeitfolge(start, ende)?;
    if !client.is_connected() {
        return Err(sitzung(
            "E11 · Gateway-Verbindung am Ende getrennt. Gateway-Verbindung prüfen.",
        ));
    }
    if let Some(n) =
        std::iter::from_fn(|| hinweise.try_next()).find(|n| verbindung_unterbrochen(n.code))
    {
        return Err(sitzung(if n.code == ibapi::NOTICE_STREAM_LAG_CODE {
            "E12 · Meldungsstrom unvollständig. Bei ruhigem Gateway erneut abgleichen."
        } else {
            "E13 · Verbindung unterbrochen. Gateway-Verbindung prüfen."
        }));
    }
    if Bereich::<Echt>::laden(&daten)
        .map_err(|e| e.to_string())?
        .as_ref()
        != Some(&b)
    {
        return Err(sitzung(
            "E14 · Einstellungen des Kontos während des Abrufs geändert. Stand prüfen.",
        ));
    }
    let nachher = nachher.map_err(|_| {
        sitzung("E19 · Zweiter Kontoauszug unvollständig. Gateway und API-Rechte prüfen.")
    })?;
    ergaenze(&mut vorher, &nachher, erster, zweiter)?;
    let fuellungen = belege(b.konto(), antwort?, versatz, ende)?;
    if let Abruf::Wechsel(alt) = modus {
        profil_vorbereiten(&b, &vorher, &fuellungen, tag, alt)?;
    } else if neu {
        bereichshalt::pruefe(&daten, b.daten())?;
        initialisiere(&b, &vorher, &fuellungen, tag)?;
    }
    auswerten(&b, &vorher, &fuellungen, tag)?;
    if b.leseautomatik() == Ok(true) && depot_journal::freigaben::abnahme::journal_bereit(&b) {
        abnahme::aktualisiere(&b, ende)?;
    }
    let probe = eunl::lese(&client, &daten);
    let verbunden = client.is_connected()
        && !std::iter::from_fn(|| hinweise.try_next()).any(|n| verbindung_unterbrochen(n.code));
    eunl::melde(probe, verbunden);
    Ok(())
}

fn profil_vorbereiten(
    b: &Bereich<Echt>,
    ist: &Auszug,
    fuellungen: &[Fuellung],
    tag: depot_kern::Datum,
    alt: Option<&str>,
) -> Result<(), String> {
    let s = &ist.salden;
    if !ist.orders.is_empty()
        || !ist.positionen.is_empty()
        || !fuellungen.is_empty()
        || s.gesamt < depot_kern::messlatte::ibkr::PLAN_ECHT.startkapital
        || s.abgerechnet != Some(s.gesamt)
        || s.verfuegbar != Some(s.gesamt)
    {
        return Err("Für das neue Profil müssen mindestens 10.000 € vollständig abgerechnet und verfügbar sein. Bestände, Aufträge und Ausführungen müssen leer sein.".into());
    }
    b.profil_zehntausend(s.gesamt, tag, alt)
}

pub fn profilwechsel(wurzel: &Path, alt: Option<&str>) -> ExitCode {
    match pruefe(wurzel, Abruf::Wechsel(alt)) {
        Ok(()) => {
            println!(
                "[IBKR-Echt] 10.000 € abgeglichen. Keine Handelsfreigabe. Neue persönliche Signatur erforderlich."
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[IBKR-Echt] Profilwechsel oder Abschlussprüfung fehlgeschlagen. {e}");
            ExitCode::FAILURE
        }
    }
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
        Err(Befund::MehrBargeld) => {
            Err("Mehr Bargeld als im Startbeleg. Kein Versand. Leseautomatik ausschalten und Profil unter Aufgaben prüfen.".into())
        }
        Err(Befund::Abweichung) => {
            bereichshalt::setzen(b.daten())?;
            Err(ABWEICHUNG.into())
        }
    }
}

pub fn ausfuehren(wurzel: &Path) -> ExitCode {
    match pruefe(wurzel, Abruf::Abgleich) {
        Ok(()) => {
            println!(
                "[IBKR-Echt] Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Bestehende Sperren bleiben erhalten."
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("[IBKR-Echt] Fehler · {e}");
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
    fn fehlende_provision_verwirft_keine_der_beiden_fuellungen() -> Result<(), &'static str> {
        let ende = Zeitpunkt::lies("2026-12-07T12:02:00Z").ok_or("Zeit")?;
        for spaet in [false, true] {
            let kauf = || order(ExecutionSide::Bought);
            let Executions::ExecutionData(mut zweite) = kauf() else {
                return Err("Kauf");
            };
            zweite.execution.execution_id = "test.2.01".into();
            let mut antwort = vec![kauf(), gebuehr(0.50), Executions::ExecutionData(zweite)];
            if spaet {
                let Executions::CommissionReport(mut g) = gebuehr(1.69) else {
                    return Err("Gebühr");
                };
                g.execution_id = "test.2.01".into();
                antwort.push(Executions::CommissionReport(g));
            }
            let daten = ausfuehrungen("U61723", antwort, 0, ende)?;
            let [a, b] = daten.as_slice() else {
                return Err("Beide Füllungen erwartet");
            };
            assert_eq!(
                (a.beleg.id.as_str(), a.beleg.gebuehr),
                ("test.1.01", Some(Cent(50)))
            );
            assert_eq!(
                (b.beleg.id.as_str(), b.beleg.gebuehr),
                ("test.2.01", spaet.then_some(Cent(169)))
            );
        }
        Ok(())
    }

    #[test]
    fn zeitdiagnose_trennt_tag_und_ruecksprung() -> Result<(), String> {
        let start = Zeitpunkt::lies("2026-12-18T22:59:59Z").ok_or("Start")?;
        let ende = Zeitpunkt::lies("2026-12-18T23:00:00Z").ok_or("Ende")?;
        assert!(pruefe_tag(start, None).is_err_and(|e| e.starts_with("E05")));
        assert!(pruefe_tag(start, Some(ende)).is_err_and(|e| e.starts_with("E06")));
        assert!(pruefe_zeitfolge(ende, start).is_err_and(|e| e.starts_with("E09")));
        assert!(pruefe_zeitfolge(start, ende).is_err_and(|e| e.starts_with("E10")));
        pruefe_zeitfolge(start, start)
    }

    #[test]
    fn auszug_diagnose_nennt_nur_die_kategorie() {
        let auszug = || Auszug {
            salden: super::super::Salden {
                gesamt: Cent(123_456),
                abgerechnet: None,
                verfuegbar: None,
            },
            positionen: BTreeMap::new(),
            orders: vec![],
        };
        let vorher = auszug();
        let mut neu = auszug();
        assert!(pruefe_auszuege(&vorher, &neu).is_ok());
        neu.positionen.insert(987_654, 1);
        assert!(
            pruefe_auszuege(&vorher, &neu)
                .is_err_and(|e| e.starts_with("E16") && !e.contains("987654"))
        );
        neu.salden.gesamt = Cent::NULL;
        assert!(
            pruefe_auszuege(&vorher, &neu)
                .is_err_and(|e| e.starts_with("E15") && !e.contains("123456"))
        );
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
        let offen = ausfuehrungen("U61723", vec![kauf()], 0, ende)?;
        assert!(matches!(offen.as_slice(),[f] if f.beleg.gebuehr.is_none() && f.beleg.stueck==2));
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

    fn pruefe_einzahlung(b: &Bereich<Echt>, neu: &Auszug, zeit: Zeitpunkt) -> Result<(), String> {
        let tag = zeit.frankfurt_tag().ok_or("Tag")?;
        b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
        let baum = "a".repeat(40);
        depot_journal::freigaben::abnahme::vermerke(b, zeit, Some((&baum, &baum, 12, 17)))?;
        let pfad = b.daten().join("echt-abnahme-v1.txt");
        let text = || std::fs::read_to_string(&pfad).map_err(|e| e.to_string());
        assert_ne!(text()?, "offen\n");
        beginne_abgleich(b, zeit)?;
        assert!(auswerten(b, neu, &[], tag).is_err_and(|e| e.contains("Kein Versand")));
        assert_eq!(text()?, "offen\n");
        assert!(!bereichshalt::ist_bereichshalt(
            b.daten().parent().ok_or("Basis")?,
            b.daten()
        )?);
        assert!(profil_vorbereiten(b, neu, &[], tag, None).is_err());
        b.setze_leseautomatik(false).map_err(|e| e.to_string())
    }

    #[test]
    fn einzahlung_aendert_keinen_einsatz_wechsel_archiviert() -> Result<(), String> {
        let basis =
            std::env::temp_dir().join(format!("depot-profilwechsel-{}", std::process::id()));
        std::fs::create_dir(&basis).map_err(|e| e.to_string())?;
        let b = Bereich::<Echt>::einrichten(&basis, "U61723").map_err(|e| e.to_string())?;
        let zeit = Zeitpunkt::lies("2026-12-23T10:00:00Z").ok_or("Zeit")?;
        let tag = zeit.frankfurt_tag().ok_or("Tag")?;
        b.belege_gatewaykontoart(zeit, Some("CASH"))
            .map_err(|e| e.to_string())?;
        let auszug = |geld| Auszug {
            salden: super::super::Salden {
                gesamt: geld,
                abgerechnet: Some(geld),
                verfuegbar: Some(geld),
            },
            positionen: BTreeMap::new(),
            orders: vec![],
        };
        let alt = auszug(Cent(100_000));
        initialisiere(&b, &alt, &[], tag)?;
        let pfad = b.daten().join("journal.txt");
        let vorher = std::fs::read(&pfad).map_err(|e| e.to_string())?;
        let mut neu = auszug(Cent(1_020_000));
        Journal::pruefe_lesend(&pfad, |s| {
            assert_eq!(
                s.startgeld_je_topf(depot_kern::TopfId::A),
                Some(Cent(100_000))
            );
            assert!(handel::pruefe_handelsstand(s, b.konto(), &neu, &[], zeit).is_err());
            assert!(matches!(
                vergleiche(s, b.konto(), &neu, &[], tag),
                Err(Befund::MehrBargeld)
            ));
        })
        .map_err(|e| format!("{e:?}"))?;
        pruefe_einzahlung(&b, &neu, zeit)?;
        assert!(profil_vorbereiten(&b, &alt, &[], tag, None).is_err());
        neu.positionen.insert(123, 1);
        assert!(profil_vorbereiten(&b, &neu, &[], tag, None).is_err());
        neu.positionen.clear();
        let bestaetigt = b.wechselstand().ok_or("Kein Wechselangebot")?;
        assert!(profil_vorbereiten(&b, &neu, &[], tag, Some("veraltet")).is_err());
        profil_vorbereiten(&b, &neu, &[], tag, Some(&bestaetigt))?;
        assert!(b.wechselstand().is_none());
        assert_eq!(
            std::fs::read(b.daten().join("profilwechsel-10000/journal.txt"))
                .map_err(|e| e.to_string())?,
            vorher
        );
        Journal::pruefe_lesend(&pfad, |s| {
            assert_eq!(
                s.startgeld_je_topf(depot_kern::TopfId::A),
                Some(Cent(1_000_000))
            );
            assert_eq!(s.echte_reserve(b.konto()), Ok(Some(Cent(20_000))));
        })
        .map_err(|e| format!("{e:?}"))?;
        assert!(profil_vorbereiten(&b, &neu, &[], tag, None).is_err());
        std::fs::remove_dir_all(basis).map_err(|e| e.to_string())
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
        let nachher = Auszug {
            salden: super::super::Salden {
                gesamt: geld,
                abgerechnet: None,
                verfuegbar: Some(geld),
            },
            positionen: BTreeMap::new(),
            orders: vec![],
        };
        let ok = Ok(Some(geld));
        for falsch in [Err("Abo"), Ok(None), Ok(Some(Cent(123_455)))] {
            assert!(ergaenze(&mut ist, &nachher, ok, falsch).is_err());
            assert!(ist.salden.abgerechnet.is_none());
        }
        let zu_viel = Ok(Some(Cent(123_457)));
        assert!(ergaenze(&mut ist, &nachher, zu_viel, zu_viel).is_err());
        let weniger = Ok(Some(Cent(123_455)));
        ergaenze(&mut ist, &nachher, weniger, weniger)?;
        assert!(initialisiere(&b, &ist, &[], tag).is_err());
        ist.salden.abgerechnet = None;
        ergaenze(&mut ist, &nachher, ok, ok)?;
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
