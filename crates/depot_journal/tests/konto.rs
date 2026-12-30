//! Auftragszustaende und Kontowaechter (R37, Kap. 9 und 10, Befunde 2·A09, 1·F07, 6·N01).
//! Erfundene Daten (D12). Das Konto ist ein Skript: Es meldet genau, was der Test vorgibt.
//!
//! Jede Vorbereitung prueft ihren Erfolg ausdruecklich und endet sonst mit „Vorbedingung …“.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::{
    Abweichung, Art, AuftragsZustand, Ausfuehrung, Journal, JournalFehler, Konto, KontoOrder,
    KontoStatus, Kontoauszug, Meldung, inhalt_fuer, vermerk_fuer,
};
use depot_kern::{
    BeraterId, Cent, Datum, Grenzen, Herkunft, Instrument, InstrumentArt, Isin, Kurs, Kurse, Topf,
    TopfId, Universum, Vorschlag, Zeitpunkt,
};
use depot_regelwerk::{
    Eingabe, GenehmigterAuftrag, Kennungsvergabe, Richtung, entscheide, notbremse_auftraege,
};

static ZAEHLER: AtomicU32 = AtomicU32::new(0);

fn vorbedingung<T, E: std::fmt::Debug>(r: Result<T, E>, was: &str) -> Result<T, String> {
    r.map_err(|e| format!("Vorbedingung {was}: {e:?}"))
}

fn neuer_pfad() -> Result<PathBuf, String> {
    let n = ZAEHLER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("depot_konto_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    vorbedingung(fs::create_dir_all(&dir), "Testverzeichnis")?;
    Ok(dir.join("journal.txt"))
}

fn oeffnen(p: &Path) -> Result<Journal, String> {
    vorbedingung(Journal::oeffnen(p), "Journal oeffnen")
}

fn lesen(p: &Path) -> Result<Vec<u8>, String> {
    vorbedingung(fs::read(p), "Journal lesen")
}

fn wert() -> Result<Isin, String> {
    vorbedingung(Isin::neu("DE0007164600"), "ISIN")
}

/// Notbremse-Limit bei Kurs 100 € mit dem hoechsten Limitabstand 3 % (#311 H2a).
const LIMIT: i64 = 9_700;

/// Ein Topf mit `stueck` Stueck und 1.000 € Bargeld.
fn topf(id: TopfId, stueck: u64) -> Result<Topf, String> {
    let mut t = vorbedingung(Topf::neu(id, Cent(100_000)), "Topf")?;
    if stueck > 0 {
        t.setze_bestand(wert()?, stueck);
    }
    Ok(t)
}

/// Ein genehmigter Verkauf aller Stueck eines Topfes zum Kurs 100 € mit Kennung `nr`.
fn verkauf(nr: u64, stueck: u64) -> Result<GenehmigterAuftrag, String> {
    verkauf_fuer(nr, stueck, wert()?)
}

fn verkauf_fuer(nr: u64, stueck: u64, isin: Isin) -> Result<GenehmigterAuftrag, String> {
    let mut bestand = topf(TopfId::A, 0)?;
    bestand.setze_bestand(isin.clone(), stueck);
    let tag = vorbedingung(Datum::neu(2026, 11, 2).ok_or(()), "Datum")?;
    let zeit = Zeitpunkt::neu(tag, 10, 0, 0).ok_or("Vorbedingung: Zeit")?;
    let kurs = vorbedingung(
        Kurs::neu(Cent(10_000), "EUR", tag, zeit, Herkunft::Simulation),
        "Kurs",
    )?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(isin, kurs)]), "Kurse")?;
    let mut vergabe = Kennungsvergabe::nach(nr.checked_sub(1).ok_or("Vorbedingung: nr")?);
    let a = notbremse_auftraege(&Grenzen::standard(), &bestand, &kurse, &mut vergabe)
        .ok_or("Vorbedingung: Notbremse")?;
    match a.as_slice() {
        [g] if g.auftrag().limit == Cent(LIMIT) => Ok(g.clone()),
        _ => Err("Vorbedingung: ein Auftrag zum Limit".into()),
    }
}

fn eunl() -> Result<Isin, String> {
    vorbedingung(Isin::neu("IE00B4L5Y983"), "EUNL")
}

fn echtbestand(j: &mut Journal) -> Result<Topf, String> {
    let mut t = topf(TopfId::A, 0)?;
    vorbedingung(j.setze_topf(&t), "Eröffnung mit 1.000 Euro")?;
    t.setze_bestand(eunl()?, 10);
    Ok(t)
}

/// Ein eingerichtetes Journal mit Topf A (10 Stueck) und Topf B (leer).
fn mit_toepfen() -> Result<PathBuf, String> {
    let p = neuer_pfad()?;
    vorbedingung(Journal::einrichten(&p), "Einrichtung")?;
    let mut j = oeffnen(&p)?;
    vorbedingung(j.setze_topf(&topf(TopfId::A, 10)?), "Topf A")?;
    vorbedingung(j.setze_topf(&topf(TopfId::B, 0)?), "Topf B")?;
    Ok(p)
}

#[test]
fn echtversand_reserviert_atomar_und_sperrt_nach_neustart_ohne_brokerbeleg() -> Result<(), String> {
    use depot_journal::bereich::{Bereich, Echt};
    use depot_journal::konto::Brokerdeckung;
    let basis = neuer_pfad()?;
    let daten = basis.parent().ok_or("Datenverzeichnis")?;
    let bereich = vorbedingung(Bereich::<Echt>::einrichten(daten, "U61723"), "Testkonto")?;
    let pfad = bereich.daten().join("journal.txt");
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Versandzeit")?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or("Frist")?;
    vorbedingung(
        bereich.belege_gatewaykontoart(zeit, Some("CASH")),
        "Test-Cash-Beleg",
    )?;
    vorbedingung(Journal::einrichten(&pfad), "Journaleinrichtung")?;
    let mut journal = oeffnen(&pfad)?;
    let t = echtbestand(&mut journal)?;
    vorbedingung(journal.setze_topf(&t), "Topf")?;
    let verkauf_eins = verkauf_fuer(1, 5, eunl()?)?;
    let mut broker = Kontoauszug {
        bestand: BTreeMap::from([(eunl()?, 4)]),
        ..Kontoauszug::default()
    };
    let letzter_stand = journal.bestaetigt();
    let beginne = |j: &mut Journal, auszug: &Kontoauszug, auftrag: &GenehmigterAuftrag| {
        j.beginne_echtversand(
            &bereich,
            auftrag,
            123,
            &Brokerdeckung {
                auszug,
                abgerechnet: None,
                nicht_verwendbar: Cent::NULL,
            },
            zeit,
            frist,
        )
        .map(depot_journal::echtversand::BegonnenerVersand::in_absicht)
    };
    assert!(beginne(&mut journal, &broker, &verkauf_eins).is_err_and(
        |e| matches!(e, JournalFehler::Abgelehnt(grund) if grund.contains("Bestandsdeckung"))
    ));
    assert_eq!(journal.bestaetigt(), letzter_stand);
    broker.bestand.insert(eunl()?, 5);
    let absicht = vorbedingung(
        beginne(&mut journal, &broker, &verkauf_eins),
        "Versandabsicht",
    )?;
    assert_eq!(
        journal
            .eintraege()
            .iter()
            .filter(|(art, _)| *art == Art::EchtVersand)
            .count(),
        1
    );
    assert_eq!(
        journal
            .stand()
            .auftrag(1)
            .map(|lage| (lage.zustand, lage.offen_stueck())),
        Some((AuftragsZustand::Gesendet, 5))
    );
    drop(journal);

    let mut journal = oeffnen(&pfad)?;
    assert_eq!(journal.echtversand_absicht(1), Some(absicht));
    let letzter_stand = journal.bestaetigt();
    let verkauf_zwei = verkauf_fuer(2, 1, eunl()?)?;
    for auftrag in [&verkauf_eins, &verkauf_zwei] {
        assert!(beginne(&mut journal, &broker, auftrag).is_err_and(
            |e| matches!(e, JournalFehler::Abgelehnt(grund) if grund.contains("abgleichen"))
        ));
    }
    assert_eq!(journal.bestaetigt(), letzter_stand);
    assert!(matches!(
        journal.melde(1, &Meldung::Abgelehnt),
        Err(JournalFehler::Abgelehnt(_))
    ));
    vorbedingung(journal.halte_echtversand_an(&bereich, 1), "Halt")?;
    vorbedingung(journal.halte_echtversand_an(&bereich, 1), "Halt wiederholt")?;
    drop(journal);
    let journal = oeffnen(&pfad)?;
    assert_eq!(
        journal
            .stand()
            .auftrag(1)
            .map(|lage| (lage.zustand, lage.offen_stueck())),
        Some((AuftragsZustand::Unbekannt, 5))
    );
    assert!(
        depot_journal::bereichshalt::ist_bereichshalt(daten, bereich.daten())
            .is_ok_and(|gesetzt| gesetzt)
    );
    drop(journal);
    vorbedingung(fs::remove_dir_all(daten), "Testverzeichnis löschen")
}

#[test]
fn genehmigte_ibkr_papierprobe_kann_keinen_regulaeren_auftrag_reservieren() -> Result<(), String> {
    let pfad = mit_toepfen()?;
    let mut journal = oeffnen(&pfad)?;
    let genehmigung =
        depot_regelwerk::papierprobe::genehmige_papierprobe(&wert()?, 5, Cent(5_000), 0)
            .ok_or("Papierprobe")?;
    let grund = "Genehmigung gilt nur für die IBKR-Papierprobe";
    let grenzen = Grenzen::standard();
    assert!(matches!(
        journal.reserviere_auftrag(&grenzen, TopfId::B, &genehmigung),
        Err(JournalFehler::Abgelehnt(ref meldung)) if meldung == grund
    ));
    assert!(matches!(
        journal.reserviere_papiermodell_auftrag(&grenzen, TopfId::B, &genehmigung),
        Err(JournalFehler::Abgelehnt(ref meldung)) if meldung == grund
    ));
    assert!(journal.stand().auftrag(1).is_none());
    Ok(())
}

fn aus(stueck: u64, kurs: i64, gebuehr: i64) -> Ausfuehrung {
    Ausfuehrung {
        stueck,
        kurs: Cent(kurs),
        gebuehr: Cent(gebuehr),
        kurszeit: None,
    }
}

/// Das Konto als Skript.
#[derive(Clone, Debug, Default)]
struct Skript {
    auszug: Kontoauszug,
    orders: BTreeMap<u64, KontoOrder>,
}

impl Konto for Skript {
    fn auszug(&self) -> Kontoauszug {
        self.auszug.clone()
    }
    fn order(&self, nr: u64) -> Option<KontoOrder> {
        self.orders.get(&nr).cloned()
    }
}

impl Skript {
    /// Konto zum Startstand: 2.000 € und 10 Stueck.
    fn start() -> Result<Skript, String> {
        let mut s = Skript::default();
        s.auszug.bargeld = Cent(200_000);
        s.auszug.bestand.insert(wert()?, 10);
        Ok(s)
    }

    /// Order 1 (Verkauf 10 Stueck) mit diesem Status und diesen Ausfuehrungen. Bargeld und
    /// Bestand folgen den Ausfuehrungen; offen ist sie nur im Status `Offen`.
    fn mit_order(status: KontoStatus, ausfuehrungen: &[Ausfuehrung]) -> Result<Skript, String> {
        let mut s = Skript::start()?;
        for a in ausfuehrungen {
            s.auszug.bargeld = a
                .kurs
                .mal_stueck(a.stueck)
                .and_then(|v| s.auszug.bargeld.checked_add(v))
                .and_then(|b| b.checked_sub(a.gebuehr))
                .ok_or("Vorbedingung: Rechnung")?;
            let rest = s
                .auszug
                .bestand
                .get(&wert()?)
                .copied()
                .unwrap_or(0)
                .checked_sub(a.stueck)
                .ok_or("Vorbedingung: Bestand")?;
            if rest == 0 {
                s.auszug.bestand.remove(&wert()?);
            } else {
                s.auszug.bestand.insert(wert()?, rest);
            }
        }
        if status == KontoStatus::Offen {
            s.auszug.offene.insert(1);
        }
        s.orders.insert(
            1,
            KontoOrder {
                status,
                ausfuehrungen: ausfuehrungen.to_vec(),
                versand: None,
            },
        );
        Ok(s)
    }
}

fn zustand(j: &Journal, nr: u64) -> Option<AuftragsZustand> {
    j.stand().auftrag(nr).map(|l| l.zustand)
}

// ---------------------------------------------------------------------------------------------
// Zustandsmaschine (R37)
// ---------------------------------------------------------------------------------------------

/// Ungültige Meldung prüfen und unveränderte Bytes außerhalb der Dateisperre vergleichen.
fn pruefe_abgelehnt(
    j: Journal,
    p: &Path,
    fall: &str,
    m: &Meldung,
    offen: &mut Vec<String>,
) -> Result<Journal, String> {
    drop(j);
    let vorher = lesen(p)?;
    let mut j = oeffnen(p)?;
    match j.melde(1, m) {
        Err(JournalFehler::Abgelehnt(_)) => {}
        anders => offen.push(format!("{fall}: {anders:?}")),
    }
    drop(j);
    if lesen(p)? != vorher {
        offen.push(format!("{fall}: geschrieben"));
    }
    oeffnen(p)
}

/// Jeder Schritt ausserhalb der Zustandsmaschine wird abgelehnt und nichts geschrieben: ein
/// zweiter Versand, eine Ausfuehrung vor der Annahme, ausserhalb des Limits oder ueber die
/// Menge, ein Abschluss mit offenem Auftrag. Dieselben Eintraege in der Datei sind Halt.
#[test]
fn zustandsmaschine_laesst_nur_erlaubte_schritte_zu() -> Result<(), String> {
    let p = mit_toepfen()?;
    let mut j = oeffnen(&p)?;
    let grenzen = Grenzen::standard();
    vorbedingung(
        j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
        "reservieren",
    )?;
    let tag = vorbedingung(Datum::neu(2026, 11, 2).ok_or(()), "Datum")?;
    let abschluss = "0".repeat(64);
    let mut offen = Vec::new();
    let mut pruefe =
        |j: Journal, fall: &str, m: Meldung| pruefe_abgelehnt(j, &p, fall, &m, &mut offen);
    j = pruefe(j, "angenommen vor dem Versand", Meldung::Angenommen)?;
    j = pruefe(
        j,
        "Ausfuehrung vor dem Versand",
        Meldung::Ausfuehrung(aus(1, LIMIT, 0)),
    )?;
    vorbedingung(j.melde(1, &Meldung::Gesendet), "gesendet")?;
    j = pruefe(j, "zweiter Versand", Meldung::Gesendet)?;
    j = pruefe(j, "verworfen nach dem Versand", Meldung::Verworfen)?;
    j = pruefe(
        j,
        "Ausfuehrung vor der Annahme",
        Meldung::Ausfuehrung(aus(1, LIMIT, 0)),
    )?;
    vorbedingung(j.melde(1, &Meldung::Unbekannt), "unbekannt")?;
    j = pruefe(j, "Versand nach unbekannt", Meldung::Gesendet)?;
    vorbedingung(j.melde(1, &Meldung::Angenommen), "angenommen")?;
    j = pruefe(
        j,
        "unter dem Limit",
        Meldung::Ausfuehrung(aus(1, LIMIT - 1, 0)),
    )?;
    j = pruefe(
        j,
        "mehr als beauftragt",
        Meldung::Ausfuehrung(aus(11, LIMIT, 0)),
    )?;
    j = pruefe(j, "null Stueck", Meldung::Ausfuehrung(aus(0, LIMIT, 0)))?;
    match j.schliesse_ab(tag, Cent(1), &abschluss) {
        Err(JournalFehler::Abgelehnt(m)) if m.contains("offenem Auftrag") => {}
        anders => offen.push(format!("Abschluss mit offenem Auftrag: {anders:?}")),
    }
    vorbedingung(
        j.melde(1, &Meldung::Ausfuehrung(aus(10, LIMIT, 150))),
        "gefuellt",
    )?;
    if zustand(&j, 1) != Some(AuftragsZustand::Gefuellt) {
        offen.push(format!("nach voller Ausfuehrung: {:?}", zustand(&j, 1)));
    }
    let mut pruefe2 = |j: &mut Journal, fall: &str, m: Meldung| match j.melde(1, &m) {
        Err(JournalFehler::Abgelehnt(_)) => {}
        anders => offen.push(format!("{fall}: {anders:?}")),
    };
    pruefe2(&mut j, "Storno nach Endzustand", Meldung::Storniert);
    pruefe2(
        &mut j,
        "Ausfuehrung nach Endzustand",
        Meldung::Ausfuehrung(aus(1, LIMIT, 0)),
    );
    if j.schliesse_ab(tag, Cent(1), &abschluss).is_err() {
        offen.push("Abschluss ohne offenen Auftrag abgelehnt".into());
    }
    // Ueber `anhaengen` entsteht weder ein Auftrag noch ein Zustand.
    for (art, inhalt) in [
        (Art::Auftrag, "2;A;DE0007164600;Verkauf;5;9700;Notbremse"),
        (Art::Zustand, "1;storniert"),
    ] {
        if !matches!(j.anhaengen(art, inhalt), Err(JournalFehler::Abgelehnt(_))) {
            offen.push(format!("anhaengen {art:?} angenommen"));
        }
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

/// Ein zweiter Versand in der Datei ist Halt: Leser und Schreiber nehmen denselben
/// Zustandsraum an (R20).
#[test]
fn zweiter_versand_in_der_datei_ist_halt() -> Result<(), String> {
    let mut offen = Vec::new();
    let datei = neuer_pfad()?;
    let inhalt = inhalt_fuer(&[
        (Art::Topf, "A;100000;DE0007164600:10"),
        (Art::Auftrag, "1;A;DE0007164600;Verkauf;10;9700;Notbremse"),
        (Art::Zustand, "1;gesendet"),
        (Art::Zustand, "1;gesendet"),
    ]);
    vorbedingung(fs::write(&datei, &inhalt), "Datei")?;
    let v = vermerk_fuer(&inhalt, 0).ok_or("Vorbedingung: Vermerk")?;
    vorbedingung(fs::write(datei.with_extension("vermerk"), v), "Vermerk")?;
    match Journal::oeffnen(&datei) {
        Err(JournalFehler::Halt(m)) if m.contains("gesendet") => {}
        anders => offen.push(format!("zweiter Versand in der Datei: {anders:?}")),
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

// ---------------------------------------------------------------------------------------------
// Deckung (R37, Kap. 9; 2·A09 derselbe Wert in zwei Bereichen)
// ---------------------------------------------------------------------------------------------

/// Stueck in einem offenen Verkauf sind gebunden: Ein zweiter Verkauf derselben Stueck wird
/// nicht reserviert. Die Stueck eines anderen Topfes zaehlen nicht, auch wenn das Konto sie
/// fuehrt. Nach dem Endzustand ist die Reservierung frei.
#[test]
fn befund_2_a09_reservierung_bindet_stueck_je_topf() -> Result<(), String> {
    let p = neuer_pfad()?;
    vorbedingung(Journal::einrichten(&p), "Einrichtung")?;
    let mut j = oeffnen(&p)?;
    vorbedingung(j.setze_topf(&topf(TopfId::A, 10)?), "Topf A")?;
    vorbedingung(j.setze_topf(&topf(TopfId::B, 10)?), "Topf B")?;
    let grenzen = Grenzen::standard();
    let mut offen = Vec::new();
    vorbedingung(
        j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
        "erster",
    )?;
    match j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(2, 10)?) {
        Err(JournalFehler::Abgelehnt(m)) if m.contains("Deckung") => {}
        anders => offen.push(format!("zweiter Verkauf derselben Stueck: {anders:?}")),
    }
    // Topf B haelt dieselben Stueck noch einmal; Topf A darf sie nicht verkaufen.
    vorbedingung(
        j.reserviere_auftrag(&grenzen, TopfId::B, &verkauf(2, 10)?),
        "Topf B",
    )?;
    match j.reserviere_auftrag(&grenzen, TopfId::B, &verkauf(3, 10)?) {
        Err(JournalFehler::Abgelehnt(m)) if m.contains("Deckung") => {}
        anders => offen.push(format!("Topf B doppelt: {anders:?}")),
    }
    // Ein Topf ohne Stueck darf nicht verkaufen, auch wenn das Konto sie fuehrt.
    vorbedingung(j.melde(1, &Meldung::Verworfen), "verworfen")?;
    vorbedingung(j.setze_topf(&topf(TopfId::A, 0)?), "Topf A leer")?;
    match j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(4, 10)?) {
        Err(JournalFehler::Abgelehnt(m)) if m.contains("Deckung") => {}
        anders => offen.push(format!("Verkauf ohne Bestand im Topf: {anders:?}")),
    }
    // Ein Topf mit offenem Verkauf laesst sich nicht unter die gebundenen Stueck setzen.
    match j.setze_topf(&topf(TopfId::B, 5)?) {
        Err(JournalFehler::Abgelehnt(m)) if m.contains("Deckung") => {}
        anders => offen.push(format!("Topf unter gebundenen Stueck: {anders:?}")),
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

/// Ein genehmigter Kauf aus dem Regelwerk: Dachs will 25 % des Werts in Topf A mit 10.000 €.
fn kauf() -> Result<GenehmigterAuftrag, String> {
    kauf_mit_stopp(0, Cent(10_000), None)
}

fn kauf_mit_stopp(
    nach: u64,
    preis: Cent,
    stopp: Option<i64>,
) -> Result<GenehmigterAuftrag, String> {
    kauf_mit_topf(nach, preis, stopp, Cent(1_000_000))
}

fn kauf_mit_topf(
    nach: u64,
    preis: Cent,
    stopp: Option<i64>,
    start: Cent,
) -> Result<GenehmigterAuftrag, String> {
    let w = wert()?;
    let universum = Universum::neu(vec![Instrument {
        isin: w.clone(),
        name: "erfundener Wert".into(),
        art: InstrumentArt::Aktie,
    }]);
    let tag = vorbedingung(Datum::neu(2026, 11, 2).ok_or(()), "Datum")?;
    let zeit = Zeitpunkt::neu(tag, 10, 0, 0).ok_or("Vorbedingung: Zeit")?;
    let kurs = vorbedingung(
        Kurs::neu(preis, "EUR", tag, zeit, Herkunft::Simulation),
        "Kurs",
    )?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(w.clone(), kurs)]), "Kurse")?;
    let topf = vorbedingung(Topf::neu(TopfId::A, start), "Topf")?;
    let vorschlag = Vorschlag {
        erwartung_bp: std::collections::BTreeMap::new(),
        limit_bp: std::collections::BTreeMap::new(),
        stopp_bp: stopp.map(|bp| (w.clone(), bp)).into_iter().collect(),
        berater: BeraterId::Dachs,
        zielgewichte_bp: [(w.clone(), 2_500)].into_iter().collect(),
        begruendung: [(w, "erfunden".to_string())].into_iter().collect(),
        belege: std::collections::BTreeMap::new(),
        park: None,
    };
    let grenzen = Grenzen::standard();
    let ent = entscheide(
        &Eingabe {
            grenzen: &grenzen,
            universum: &universum,
            topf: &topf,
            kurse: &kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut Kennungsvergabe::nach(nach),
    );
    match ent.kaeufe.as_slice() {
        [k] if k.auftrag().richtung == Richtung::Kauf && ent.verkaeufe.is_empty() => Ok(k.clone()),
        _ => Err(format!("Vorbedingung: ein Kauf: {ent:?}")),
    }
}

/// Der Kontowaechter reserviert einen Kauf nur mit Limit mal Menge plus hoechstmoeglicher
/// Gebuehr. Reicht das Bargeld nur fuer Limit mal Menge, wird nicht reserviert; mit der Gebuehr
/// dazu schon. Danach ist der Betrag samt Gebuehr verplant.
#[test]
fn kauf_wird_nur_mit_gebuehr_reserviert() -> Result<(), String> {
    let grenzen = Grenzen::standard();
    let genehmigt = kauf()?;
    let beauftragt = genehmigt.auftrag();
    let volumen = beauftragt
        .limit
        .mal_stueck(beauftragt.stueck)
        .ok_or("Vorbedingung: Volumen")?;
    let gebuehr = grenzen
        .gebuehren()
        .fuer(volumen)
        .ok_or("Vorbedingung: Gebuehr")?;
    let mit = volumen.checked_add(gebuehr).ok_or("Vorbedingung: Summe")?;
    let mut offen = Vec::new();
    for (fall, bargeld, geht) in [("ohne Gebuehr", volumen, false), ("mit Gebuehr", mit, true)] {
        let p = neuer_pfad()?;
        vorbedingung(Journal::einrichten(&p), "Einrichtung")?;
        let mut j = oeffnen(&p)?;
        vorbedingung(
            j.setze_topf(&vorbedingung(Topf::neu(TopfId::A, bargeld), "Topf")?),
            "Topf A",
        )?;
        let ergebnis = j.reserviere_auftrag(&grenzen, TopfId::A, &genehmigt);
        match (&ergebnis, geht) {
            (Ok(()), true) => {
                if depot_journal::verfuegbar(&grenzen, j.stand(), TopfId::A) != Some(Cent::NULL) {
                    offen.push(format!("{fall}: Gebuehr nicht verplant"));
                }
            }
            (Err(JournalFehler::Abgelehnt(m)), false) if m.contains("keine Deckung") => {}
            _ => offen.push(format!("{fall}: {ergebnis:?}")),
        }
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

fn p3_bargeld_journal(start: Cent) -> Result<(PathBuf, Journal), String> {
    let pfad = neuer_pfad()?;
    vorbedingung(Journal::einrichten(&pfad), "Einrichtung")?;
    let mut journal = oeffnen(&pfad)?;
    let topf = vorbedingung(Topf::neu(TopfId::A, start), "Topf")?;
    vorbedingung(journal.setze_topf(&topf), "Bargeld")?;
    Ok((pfad, journal))
}

fn p3_modellbedarf(grenzen: &Grenzen, kauf: &GenehmigterAuftrag) -> Result<(Cent, Cent), String> {
    let a = kauf.auftrag();
    let volumen = a.limit.mal_stueck(a.stueck).ok_or("Kaufvolumen")?;
    let gebuehr = grenzen.gebuehren().fuer(volumen).ok_or("Gebühr")?;
    let bedarf = volumen
        .checked_add(gebuehr)
        .and_then(|b| b.checked_add(gebuehr))
        .ok_or("Gesamtbedarf")?;
    Ok((bedarf, gebuehr))
}

#[test]
fn p3_offene_ausstiegsreserve_sperrt_zweiten_kauf_bis_zum_ungefuellten_storno() -> Result<(), String>
{
    let g = Grenzen::standard();
    let erster = kauf()?;
    let zweiter = kauf_mit_stopp(1, Cent(10_000), None)?;
    let (bedarf, _) = p3_modellbedarf(&g, &erster)?;
    let knapp = bedarf.checked_sub(Cent(1)).ok_or("Knapp am Bedarf")?;
    let (_, mut allein) = p3_bargeld_journal(knapp)?;
    let stand = allein.bestaetigt();
    assert!(
        matches!(allein.reserviere_papiermodell_auftrag(&g, TopfId::A, &erster),
        Err(JournalFehler::Abgelehnt(m)) if m.contains("keine Deckung"))
    );
    assert_eq!(allein.bestaetigt(), stand);

    let start = bedarf.checked_add(knapp).ok_or("Start")?;
    let (_, mut j) = p3_bargeld_journal(start)?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &erster),
        "Erster Kauf",
    )?;
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(knapp)
    );
    assert!(
        matches!(j.reserviere_papiermodell_auftrag(&g, TopfId::A, &zweiter),
        Err(JournalFehler::Abgelehnt(m)) if m.contains("keine Deckung"))
    );
    assert!(j.stand().auftrag(2).is_none());

    for meldung in [Meldung::Gesendet, Meldung::Angenommen, Meldung::Storniert] {
        vorbedingung(j.melde(1, &meldung), "Ungefüllter Storno")?;
    }
    assert_eq!(j.stand().ausstiegsreserve(1), Some(Cent::NULL));
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(start)
    );
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &zweiter),
        "Zweiter Kauf",
    )?;
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(knapp)
    );
    assert_eq!(
        j.stand().toepfe().get(&TopfId::A).map(Topf::bargeld),
        Some(start)
    );
    Ok(())
}

#[test]
fn p3_teilfuellung_haelt_bargeld_nach_neustart_gebunden() -> Result<(), String> {
    let g = Grenzen::standard();
    let erster = kauf()?;
    let zweiter = kauf_mit_stopp(1, Cent(10_000), None)?;
    let (bedarf, reserve) = p3_modellbedarf(&g, &erster)?;
    let knapp = bedarf.checked_sub(Cent(1)).ok_or("Knapp am Bedarf")?;
    let kurs = erster.auftrag().limit;
    let teilgebuehr = g.gebuehren().fuer(kurs).ok_or("Teilgebühr")?;
    let start = knapp
        .checked_add(reserve)
        .and_then(|b| b.checked_add(kurs))
        .and_then(|b| b.checked_add(teilgebuehr))
        .ok_or("Start")?;
    let (pfad, mut j) = p3_bargeld_journal(start)?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &erster),
        "Erster Kauf",
    )?;
    for meldung in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(aus(1, kurs.0, teilgebuehr.0)),
        Meldung::Storniert,
    ] {
        vorbedingung(j.melde(1, &meldung), "Teilfüllung und Reststorno")?;
    }
    drop(j);

    let mut j = oeffnen(&pfad)?;
    assert_eq!(j.stand().ausstiegsreserve(1), Some(reserve));
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(knapp)
    );
    let stand = j.bestaetigt();
    assert!(
        matches!(j.reserviere_papiermodell_auftrag(&g, TopfId::A, &zweiter),
        Err(JournalFehler::Abgelehnt(m)) if m.contains("keine Deckung"))
    );
    assert_eq!(j.bestaetigt(), stand);
    Ok(())
}

#[test]
fn p3_topfumbuchung_bei_gebundener_reserve_ist_ohne_offenen_kauf_buchbar() -> Result<(), String> {
    let g = Grenzen::standard();
    let kauf = kauf()?;
    let a = kauf.auftrag();
    let (bedarf, reserve) = p3_modellbedarf(&g, &kauf)?;
    let (pfad, mut j) = p3_bargeld_journal(bedarf)?;
    vorbedingung(
        j.setze_topf(&vorbedingung(Topf::neu(TopfId::B, Cent::NULL), "Topf B")?),
        "Topf B belegen",
    )?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &kauf),
        "Kauf",
    )?;

    let lage = vorbedingung(
        Topf::neu(TopfId::A, reserve),
        "Topf mit verringertem Bargeld",
    )?;
    let bytes = j.bestaetigt();
    assert!(
        matches!(j.setze_topf(&lage), Err(JournalFehler::Abgelehnt(m)) if m.contains("Deckung"))
    );
    assert_eq!(j.bestaetigt(), bytes);

    for meldung in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(aus(a.stueck, a.limit.0, reserve.0)),
    ] {
        vorbedingung(j.melde(1, &meldung), "Kauf buchen")?;
    }
    let tag = Datum::neu(2026, 11, 2).ok_or("Tag")?;
    vorbedingung(j.beginne_abrechnung(tag), "Abrechnung beginnen")?;
    vorbedingung(j.buche_topfgeld(tag, Cent(-1)), "Topfgeld umbuchen")?;
    let bargeld = reserve
        .checked_sub(Cent(1))
        .ok_or("Bargeld nach Umbuchung")?;
    assert_eq!(
        j.stand().toepfe().get(&TopfId::B).map(Topf::bargeld),
        Some(Cent(1))
    );
    drop(j);

    let mut j = oeffnen(&pfad)?;
    assert_eq!(
        j.stand().toepfe().get(&TopfId::A).map(Topf::bargeld),
        Some(bargeld)
    );
    assert_eq!(j.stand().ausstiegsreserve(1), Some(reserve));
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(Cent(-1))
    );
    let zweiter = kauf_mit_stopp(1, Cent(10_000), None)?;
    assert!(
        matches!(j.reserviere_papiermodell_auftrag(&g, TopfId::A, &zweiter),
        Err(JournalFehler::Abgelehnt(m)) if m.contains("keine Deckung"))
    );
    assert!(j.stand().auftrag(2).is_none());
    Ok(())
}

#[test]
fn p3_wiederlesen_prueft_auch_neue_ausstiegsreserven_gegen_bargeld() -> Result<(), String> {
    let g = Grenzen::standard();
    let erster = kauf()?;
    let a = erster.auftrag();
    let volumen = a.limit.mal_stueck(a.stueck).ok_or("Kaufvolumen")?;
    let (_, reserve) = p3_modellbedarf(&g, &erster)?;
    let je_kauf = volumen
        .checked_add(reserve)
        .ok_or("Volumen mit Ausstiegsreserve")?;
    let knapp = je_kauf
        .mal_stueck(2)
        .and_then(|b| b.checked_sub(Cent(1)))
        .ok_or("Start")?;
    let (pfad, j) = p3_bargeld_journal(knapp)?;
    let topf = format!("A;{};", knapp.0);
    let beleg = |nr: u64| {
        format!(
            "{nr};A;{};Kauf;{};{};Umschichtung;handelsbudget=-:{};papiermodell-ausstieg={}",
            a.isin, a.stueck, a.limit.0, reserve.0, reserve.0
        )
    };
    let roh = inhalt_fuer(&[
        (Art::Topf, &topf),
        (Art::Auftrag, &beleg(1)),
        (Art::Auftrag, &beleg(2)),
    ]);
    let vermerk = vermerk_fuer(&roh, 0).ok_or("Vermerk")?;
    drop(j);
    vorbedingung(fs::write(&pfad, roh), "Journal")?;
    vorbedingung(
        fs::write(pfad.with_extension("vermerk"), vermerk),
        "Vermerk",
    )?;
    assert!(
        matches!(Journal::oeffnen(&pfad), Err(JournalFehler::Halt(m)) if m.contains("Deckung"))
    );
    Ok(())
}

#[test]
fn p3_zwingender_verkauf_bleibt_mit_gebundener_reserve_buchbar() -> Result<(), String> {
    let g = Grenzen::standard();
    let erster = kauf()?;
    let a = erster.auftrag();
    let (bedarf, reserve) = p3_modellbedarf(&g, &erster)?;
    let (_, mut j) = p3_bargeld_journal(bedarf)?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &erster),
        "Erster Kauf",
    )?;
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(Cent::NULL)
    );
    for meldung in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(aus(a.stueck, a.limit.0, reserve.0)),
    ] {
        vorbedingung(j.melde(1, &meldung), "Kauf buchen")?;
    }
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(Cent::NULL)
    );
    let zwangsverkauf = verkauf(2, a.stueck)?;
    let verkauf = zwangsverkauf.auftrag();
    let volumen = verkauf
        .limit
        .mal_stueck(verkauf.stueck)
        .ok_or("Verkaufsvolumen")?;
    let mehrkosten = volumen.checked_add(Cent(1)).ok_or("Mehrkosten")?;
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, &zwangsverkauf),
        "Zwingender Verkauf",
    )?;
    for meldung in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(aus(verkauf.stueck, verkauf.limit.0, mehrkosten.0)),
    ] {
        vorbedingung(j.melde(2, &meldung), "Zwingenden Verkauf buchen")?;
    }
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(Cent(-1))
    );
    assert_eq!(j.stand().ausstiegsreserve(1), Some(reserve));
    let bargeld = reserve.checked_sub(Cent(1)).ok_or("Bargeld nach Verkauf")?;
    let konto = Skript {
        auszug: Kontoauszug {
            bargeld,
            ..Kontoauszug::default()
        },
        orders: BTreeMap::from([(
            2,
            KontoOrder {
                status: KontoStatus::Gefuellt,
                ausfuehrungen: vec![aus(verkauf.stueck, verkauf.limit.0, mehrkosten.0)],
                versand: None,
            },
        )]),
    };
    assert!(vorbedingung(j.gleiche_ab(&konto), "Zwingenden Verkauf abgleichen")?.is_empty());
    assert_eq!(j.stand().ausstiegsreserve(1), Some(Cent::NULL));
    assert_eq!(
        depot_journal::verfuegbar(&g, j.stand(), TopfId::A),
        Some(bargeld)
    );
    Ok(())
}

#[test]
fn p3_papiermodell_gibt_mehrere_reserven_erst_nach_vollstaendigem_ausstieg_frei()
-> Result<(), String> {
    let p = neuer_pfad()?;
    vorbedingung(Journal::einrichten(&p), "Einrichtung")?;
    let mut j = oeffnen(&p)?;
    let start = Cent(1_000_000);
    vorbedingung(
        j.setze_topf(&vorbedingung(Topf::neu(TopfId::A, start), "Topf")?),
        "Topf",
    )?;
    let grenzen = Grenzen::standard();
    let (bestand, reserven) = p3_modellkaeufe(&mut j, &grenzen)?;
    drop(j);

    let mut j = oeffnen(&p)?;
    for (&nr, &reserve) in &reserven {
        assert_eq!(j.stand().ausstiegsreserve(nr), Some(reserve));
    }
    let mut konto = Skript::default();
    let rest = bestand.checked_sub(1).ok_or("Restbestand")?;
    let mut endbargeld = Cent::NULL;
    for (nr, menge, restbestand) in [(4, 1, rest), (5, rest, 0)] {
        let verkauf = verkauf(nr, menge)?;
        let a = verkauf.auftrag();
        let volumen = a.limit.mal_stueck(menge).ok_or("Verkaufsvolumen")?;
        let gebuehr = grenzen.gebuehren().fuer(volumen).ok_or("Verkaufsgebühr")?;
        let topf = j.stand().toepfe().get(&TopfId::A).ok_or("Topf")?;
        endbargeld = topf
            .bargeld()
            .checked_add(volumen)
            .and_then(|b| b.checked_sub(gebuehr))
            .ok_or("Endsaldo")?;
        vorbedingung(
            j.reserviere_papiermodell_auftrag(&grenzen, TopfId::A, &verkauf),
            "Verkaufsreserve",
        )?;
        assert_eq!(j.stand().ausstiegsreserve(nr), None);
        vorbedingung(j.melde(nr, &Meldung::Gesendet), "Verkaufsversand")?;
        konto.auszug.bargeld = if restbestand == 0 {
            Cent::NULL
        } else {
            endbargeld
        };
        konto.auszug.bestand = (restbestand > 0)
            .then(|| (a.isin.clone(), restbestand))
            .into_iter()
            .collect();
        konto.orders.insert(
            nr,
            KontoOrder {
                status: KontoStatus::Gefuellt,
                ausfuehrungen: vec![aus(menge, a.limit.0, gebuehr.0)],
                versand: None,
            },
        );
        let abweichungen = vorbedingung(j.gleiche_ab(&konto), "Verkaufsabgleich")?;
        assert_eq!(abweichungen.is_empty(), restbestand > 0);
        assert_eq!(
            j.stand().auftrag(nr).map(|l| l.zustand),
            Some(AuftragsZustand::Gefuellt)
        );
        for (&nr, &reserve) in &reserven {
            assert_eq!(j.stand().ausstiegsreserve(nr), Some(reserve));
        }
        assert!(j.anhaengen(Art::Ausstiegsabgleich, "5;1+2").is_err());
    }
    drop(j);

    let mut j = oeffnen(&p)?;
    konto.auszug.bargeld = endbargeld;
    let verkaufsbeleg = konto.orders.remove(&5).ok_or("Verkaufsbeleg")?;
    assert!(!vorbedingung(j.gleiche_ab(&konto), "Abgleich ohne Verkaufsbeleg")?.is_empty());
    for (&nr, &reserve) in &reserven {
        assert_eq!(j.stand().ausstiegsreserve(nr), Some(reserve));
    }
    konto.orders.insert(5, verkaufsbeleg);
    assert!(vorbedingung(j.gleiche_ab(&konto), "Erfolgreicher Verkaufsabgleich")?.is_empty());
    assert_eq!(
        j.eintraege()
            .last()
            .map(|(art, text)| (*art, text.as_str())),
        Some((Art::Ausstiegsabgleich, "5;1+2"))
    );
    for &nr in reserven.keys() {
        assert_eq!(j.stand().ausstiegsreserve(nr), Some(Cent::NULL));
    }
    assert_eq!(
        j.stand().toepfe().get(&TopfId::A).map(Topf::bargeld),
        Some(endbargeld)
    );
    assert_eq!(
        depot_journal::verfuegbar(&grenzen, j.stand(), TopfId::A),
        Some(endbargeld)
    );
    drop(j);
    let bytes = lesen(&p)?;
    let mut j = oeffnen(&p)?;
    for &nr in reserven.keys() {
        assert_eq!(j.stand().ausstiegsreserve(nr), Some(Cent::NULL));
    }
    assert!(vorbedingung(j.gleiche_ab(&konto), "Wiederholter Verkaufsabgleich")?.is_empty());
    drop(j);
    assert_eq!(lesen(&p)?, bytes);
    Ok(())
}

fn p3_modellkaeufe(
    j: &mut Journal,
    grenzen: &Grenzen,
) -> Result<(u64, BTreeMap<u64, Cent>), String> {
    let mut bestand = 0_u64;
    let mut reserven = BTreeMap::new();
    for (vorige_nr, teil) in [(0, Some(1_u64)), (1, None), (2, Some(0))] {
        let kauf = kauf_mit_stopp(vorige_nr, Cent(10_000), None)?;
        let a = kauf.auftrag();
        let nr = a.kennung.nr();
        let voll = a.limit.mal_stueck(a.stueck).ok_or("Kaufvolumen")?;
        let reserve = grenzen.gebuehren().fuer(voll).ok_or("Ausstiegsgebühr")?;
        vorbedingung(
            j.reserviere_papiermodell_auftrag(grenzen, TopfId::A, &kauf),
            "Kaufreserve",
        )?;
        assert_eq!(j.stand().ausstiegsreserve(nr), Some(reserve));
        vorbedingung(j.melde(nr, &Meldung::Gesendet), "Kaufversand")?;
        vorbedingung(j.melde(nr, &Meldung::Angenommen), "Kaufannahme")?;
        let stueck = teil.unwrap_or(a.stueck);
        if stueck > 0 {
            let volumen = a.limit.mal_stueck(stueck).ok_or("Ausführung")?;
            let gebuehr = grenzen.gebuehren().fuer(volumen).ok_or("Kaufgebühr")?;
            vorbedingung(
                j.melde(nr, &Meldung::Ausfuehrung(aus(stueck, a.limit.0, gebuehr.0))),
                "Kauffüllung",
            )?;
            bestand = bestand.checked_add(stueck).ok_or("Bestand")?;
            assert_eq!(j.stand().ausstiegsreserve(nr), Some(reserve));
        }
        if teil.is_some() {
            vorbedingung(j.melde(nr, &Meldung::Storniert), "Kaufstorno")?;
        }
        reserven.insert(nr, if stueck == 0 { Cent::NULL } else { reserve });
    }
    Ok((bestand, reserven))
}

fn budget_auftrag_buchen(
    journal: &mut Journal,
    grenzen: &Grenzen,
    genehmigt: &GenehmigterAuftrag,
    gebuehr: Cent,
) -> Result<Ausfuehrung, String> {
    let a = genehmigt.auftrag();
    let nr = a.kennung.nr();
    let fuellung = aus(a.stueck, a.limit.0, gebuehr.0);
    vorbedingung(
        journal.reserviere_papiermodell_auftrag(grenzen, TopfId::A, genehmigt),
        "Auftrag reservieren",
    )?;
    for meldung in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(fuellung),
    ] {
        vorbedingung(journal.melde(nr, &meldung), "Auftrag buchen")?;
    }
    Ok(fuellung)
}

fn budget_kauf_gesperrt(journal: &mut Journal, grenzen: &Grenzen, nach: u64) -> Result<(), String> {
    let start = journal
        .stand()
        .startgeld_je_topf(TopfId::A)
        .ok_or("Startgeld")?;
    let genehmigt = kauf_mit_topf(nach, Cent(10_000), None, start)?;
    let (bedarf, _) = p3_modellbedarf(grenzen, &genehmigt)?;
    assert!(depot_journal::verfuegbar(grenzen, journal.stand(), TopfId::A) >= Some(bedarf));
    assert!(matches!(
        journal.reserviere_papiermodell_auftrag(grenzen, TopfId::A, &genehmigt),
        Err(JournalFehler::Abgelehnt(grund)) if grund.contains("Handelsbudget")
    ));
    assert!(
        journal
            .stand()
            .auftrag(genehmigt.auftrag().kennung.nr())
            .is_none()
    );
    Ok(())
}

#[test]
fn befund_2_a04_kleiner_rest_wird_trotz_halt_einmal_netto_gebucht() -> Result<(), String> {
    use depot_regelwerk::{Anlass, Befund};

    let tag = Datum::neu(2026, 11, 2).ok_or("Handelstag")?;
    let valuta = Datum::neu(2026, 11, 4).ok_or("Valuta")?;
    let zeit = Zeitpunkt::neu(tag, 10, 0, 0).ok_or("Zeit")?;
    let kurs = vorbedingung(
        Kurs::neu(Cent(4_000), "EUR", tag, zeit, Herkunft::Simulation),
        "Kurs",
    )?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(wert()?, kurs)]), "Kurse")?;
    let g = Grenzen::standard();
    // 80 € liegen unter der Mindestorder. Die Gebühr von 1,50 € entspricht 1,875 %.
    assert!(Cent(8_000) < g.min_order());
    assert_eq!(g.gebuehren().fuer(Cent(8_000)), Some(Cent(150)));
    let bestand = topf(TopfId::A, 2)?;
    let (pfad, mut j) = p3_bargeld_journal(bestand.bargeld())?;
    vorbedingung(j.setze_topf(&bestand), "Altbestand ohne Ausstiegsreserve")?;
    vorbedingung(j.beginne_abrechnung(tag), "Handelstag beginnen")?;
    assert_eq!(j.stand().handelsbudget_rest(TopfId::A, tag), 4_000);

    let ent = entscheide(
        &Eingabe {
            grenzen: &g,
            universum: &Universum::default(),
            topf: &bestand,
            kurse: &kurse,
            vorschlag: None,
            halt: true,
            vor_valuta: &[],
        },
        &mut j.kennungsvergabe(),
    );
    assert!(ent.befunde.contains(&Befund::Halt));
    assert!(ent.kaeufe.is_empty());
    let [ausstieg] = ent.verkaeufe.as_slice() else {
        return Err(format!("Genau ein Restverkauf erwartet: {ent:?}"));
    };
    let a = ausstieg.auftrag();
    assert_eq!(ausstieg.beleg().anlass, Anlass::AusstiegPositivliste);
    assert_eq!(a.richtung, Richtung::Verkauf);
    assert_eq!(a.isin, wert()?);
    assert_eq!(a.stueck, 2);
    assert!(a.limit > Cent::NULL && a.limit <= Cent(4_000));
    let nr = a.kennung.nr();
    vorbedingung(
        j.reserviere_papiermodell_auftrag(&g, TopfId::A, ausstieg),
        "Restverkauf reservieren",
    )?;
    vorbedingung(j.melde(nr, &Meldung::Gesendet), "Versand vermerken")?;

    // Das Konto liefert die Füllung. Der erwartete Nettoerlös ist unabhängig vom Journal.
    let konto = Skript {
        auszug: Kontoauszug {
            bargeld: Cent(107_850),
            abrechnungen: Some(BTreeMap::from([(nr, (valuta, Cent(7_850)))])),
            ..Kontoauszug::default()
        },
        orders: BTreeMap::from([(
            nr,
            KontoOrder {
                status: KontoStatus::Gefuellt,
                ausfuehrungen: vec![aus(2, 4_000, 150)],
                versand: None,
            },
        )]),
    };
    let abweichungen = vorbedingung(j.gleiche_ab(&konto), "Restverkauf buchen")?;
    assert!(abweichungen.is_empty(), "{abweichungen:?}");
    drop(j);

    let bytes = lesen(&pfad)?;
    let mut j = oeffnen(&pfad)?;
    assert_eq!(zustand(&j, nr), Some(AuftragsZustand::Gefuellt));
    let rest = j.stand().toepfe().get(&TopfId::A).ok_or("Topf A")?;
    assert_eq!(rest.stueck(&wert()?), 0);
    assert_eq!(rest.bargeld(), Cent(107_850));
    assert_eq!(j.stand().ausstiegsmehrkosten(nr), 150);
    assert_eq!(j.stand().handelsbudget_rest(TopfId::A, tag), 3_850);
    assert!(vorbedingung(j.gleiche_ab(&konto), "Zweiter Abgleich")?.is_empty());
    drop(j);
    assert_eq!(lesen(&pfad)?, bytes);
    Ok(())
}

#[test]
fn befund_2_a05_zwingender_ausstieg_bleibt_bei_budget_null_buchbar() -> Result<(), String> {
    let grenzen = Grenzen::standard();
    let tag = Datum::neu(2026, 12, 30).ok_or("Handelstag")?;
    let start = Cent(100_000);
    let kauf = kauf_mit_topf(1, Cent(10_000), None, start)?;
    let (_, reserve) = p3_modellbedarf(&grenzen, &kauf)?;
    let kaufbudget = reserve.mal_stueck(2).ok_or("Kaufbudget")?;
    let vorher = Cent(4_000).checked_sub(kaufbudget).ok_or("Startbudget")?;

    for mehrkosten in [0, 1] {
        let (pfad, mut journal) = p3_bargeld_journal(start)?;
        let mut bestand = vorbedingung(Topf::neu(TopfId::A, start), "Topf")?;
        bestand.setze_bestand(wert()?, 10);
        vorbedingung(journal.setze_topf(&bestand), "Startbestand")?;
        vorbedingung(journal.beginne_abrechnung(tag), "Handelstag beginnen")?;

        // Der Altbestand hat keine zuvor bezahlte Ausstiegsreserve.
        budget_auftrag_buchen(&mut journal, &grenzen, &verkauf(1, 10)?, vorher)?;
        assert_eq!(
            journal.stand().handelsbudget_rest(TopfId::A, tag),
            i128::from(kaufbudget.0)
        );
        budget_auftrag_buchen(&mut journal, &grenzen, &kauf, reserve)?;
        assert_eq!(journal.stand().handelsbudget_rest(TopfId::A, tag), 0);
        budget_kauf_gesperrt(&mut journal, &grenzen, 2)?;

        let ausstieg = verkauf(3, kauf.auftrag().stueck)?;
        let gebuehr = reserve
            .checked_add(Cent(mehrkosten))
            .ok_or("Verkaufsgebühr")?;
        budget_auftrag_buchen(&mut journal, &grenzen, &ausstieg, gebuehr)?;
        assert_eq!(zustand(&journal, 3), Some(AuftragsZustand::Gefuellt));
        assert_eq!(
            journal.stand().handelsbudget_rest(TopfId::A, tag),
            -i128::from(mehrkosten)
        );
        drop(journal);

        let mut journal = oeffnen(&pfad)?;
        assert_eq!(
            journal.stand().handelsbudget_rest(TopfId::A, tag),
            -i128::from(mehrkosten)
        );
        budget_kauf_gesperrt(&mut journal, &grenzen, 3)?;
    }
    Ok(())
}

#[test]
fn befund_2_a05_geteilter_ausstieg_bucht_nur_mehrkosten_im_verkaufsjahr() -> Result<(), String> {
    let grenzen = Grenzen::standard();
    let kaufjahr = Datum::neu(2026, 12, 30).ok_or("Kauftag")?;
    let verkaufsjahr = Datum::neu(2027, 1, 4).ok_or("Verkaufstag")?;
    let limit = 40_000;
    let (pfad, mut journal) = p3_bargeld_journal(Cent(1_000_000))?;
    vorbedingung(journal.beginne_abrechnung(kaufjahr), "Kauftag beginnen")?;

    let erster = kauf()?;
    let zweiter = kauf_mit_stopp(1, Cent(10_000), None)?;
    let (_, reserve) = p3_modellbedarf(&grenzen, &erster)?;
    let bestand = erster.auftrag().stueck + zweiter.auftrag().stueck;
    for genehmigt in [&erster, &zweiter] {
        budget_auftrag_buchen(&mut journal, &grenzen, genehmigt, reserve)?;
    }
    let alter_rest = limit - 4 * i128::from(reserve.0);
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, kaufjahr),
        alter_rest
    );
    vorbedingung(
        journal.schliesse_ab(kaufjahr, Cent(1_000_000), &"0".repeat(64)),
        "Kauftag abschließen",
    )?;
    drop(journal);

    let mut journal = oeffnen(&pfad)?;
    vorbedingung(
        journal.beginne_abrechnung(verkaufsjahr),
        "Verkaufstag beginnen",
    )?;
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, verkaufsjahr),
        limit
    );
    let erster_teil = reserve
        .mal_stueck(2)
        .and_then(|b| b.checked_sub(Cent(1)))
        .ok_or("Erste Ausstiegsgebühr")?;
    budget_auftrag_buchen(&mut journal, &grenzen, &verkauf(3, 1)?, erster_teil)?;
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, verkaufsjahr),
        limit
    );
    drop(journal);

    let mut journal = oeffnen(&pfad)?;
    let letzte_fuellung =
        budget_auftrag_buchen(&mut journal, &grenzen, &verkauf(4, bestand - 1)?, Cent(2))?;
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, verkaufsjahr),
        limit - 1
    );
    let bargeld = journal
        .stand()
        .toepfe()
        .get(&TopfId::A)
        .ok_or("Topf")?
        .bargeld();
    let konto = Skript {
        auszug: Kontoauszug {
            bargeld,
            abrechnungen: Some(journal.stand().abrechnungen().clone()),
            ..Kontoauszug::default()
        },
        orders: BTreeMap::from([(
            4,
            KontoOrder {
                status: KontoStatus::Gefuellt,
                ausfuehrungen: vec![letzte_fuellung],
                versand: None,
            },
        )]),
    };
    assert!(vorbedingung(journal.gleiche_ab(&konto), "Ausstiegsabgleich")?.is_empty());
    assert_eq!(journal.stand().ausstiegsreserve(1), Some(Cent::NULL));
    assert_eq!(journal.stand().ausstiegsreserve(2), Some(Cent::NULL));
    drop(journal);

    let bytes = lesen(&pfad)?;
    let mut journal = oeffnen(&pfad)?;
    assert!(vorbedingung(journal.gleiche_ab(&konto), "Wiederholter Ausstiegsabgleich")?.is_empty());
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, kaufjahr),
        alter_rest
    );
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, verkaufsjahr),
        limit - 1
    );
    drop(journal);
    assert_eq!(lesen(&pfad)?, bytes);
    Ok(())
}

#[test]
fn befund_2_a05_undatierte_altauftraege_belasten_das_aktuelle_budget() -> Result<(), String> {
    let grenzen = Grenzen::standard();
    let start = Cent(100_000);
    let (pfad, journal) = p3_bargeld_journal(start)?;
    drop(journal);
    let genehmigt = kauf_mit_topf(0, Cent(10_000), None, start)?;
    let a = genehmigt.auftrag();
    assert!(
        a.stueck > 1,
        "Die vier Altaufträge sollen nur teilweise gefüllt sein"
    );
    let (_, reserve) = p3_modellbedarf(&grenzen, &genehmigt)?;
    let provision = Cent(800);
    let mut alt = vec![(Art::Topf, format!("A;{};", start.0))];
    for nr in 1..=4 {
        alt.extend([
            (
                Art::Auftrag,
                format!(
                    "{nr};A;{};Kauf;{};{};Umschichtung;papiermodell-ausstieg={}",
                    a.isin, a.stueck, a.limit.0, reserve.0
                ),
            ),
            (Art::Zustand, format!("{nr};gesendet")),
            (Art::Zustand, format!("{nr};angenommen")),
            (
                Art::Zustand,
                format!("{nr};ausfuehrung;1;{};{}", a.limit.0, provision.0),
            ),
            (Art::Zustand, format!("{nr};storniert")),
        ]);
    }
    let eintraege: Vec<_> = alt
        .iter()
        .map(|(art, text)| (*art, text.as_str()))
        .collect();
    let roh = inhalt_fuer(&eintraege);
    let vermerk = vermerk_fuer(&roh, 0).ok_or("Vermerk")?;
    vorbedingung(fs::write(&pfad, roh), "Altjournal")?;
    vorbedingung(
        fs::write(pfad.with_extension("vermerk"), vermerk),
        "Vermerk",
    )?;

    let mut journal = oeffnen(&pfad)?;
    let tag = Datum::neu(2027, 1, 4).ok_or("Handelstag")?;
    vorbedingung(journal.beginne_abrechnung(tag), "Handelstag beginnen")?;
    let limit = 4_000;
    let rest = limit - 4 * (i128::from(provision.0) + i128::from(reserve.0));
    assert_eq!(journal.stand().handelsbudget_rest(TopfId::A, tag), rest);
    budget_kauf_gesperrt(&mut journal, &grenzen, 4)?;
    drop(journal);

    let journal = oeffnen(&pfad)?;
    let folgejahr = Datum::neu(2028, 1, 3).ok_or("Handelstag im Folgejahr")?;
    assert_eq!(journal.stand().handelsbudget_rest(TopfId::A, tag), rest);
    assert_eq!(
        journal.stand().handelsbudget_rest(TopfId::A, folgejahr),
        limit
    );
    Ok(())
}

#[test]
fn befund_2_a05_budget_rundet_startgeld_je_topf_centgenau_ab() -> Result<(), String> {
    let tag = Datum::neu(2027, 1, 4).ok_or("Handelstag")?;
    for (start_a, start_b, budget_a, budget_b) in [
        (100_000, 500_000, 4_000, 20_000),
        (100_071, 500_072, 4_002, 20_002),
    ] {
        let (pfad, mut journal) = p3_bargeld_journal(Cent(start_a))?;
        let topf_b = vorbedingung(Topf::neu(TopfId::B, Cent(start_b)), "Topf B")?;
        vorbedingung(journal.setze_topf(&topf_b), "Startgeld Topf B")?;
        assert_eq!(journal.stand().handelsbudget_rest(TopfId::A, tag), budget_a);
        assert_eq!(journal.stand().handelsbudget_rest(TopfId::B, tag), budget_b);
        vorbedingung(journal.beginne_abrechnung(tag), "Handelstag beginnen")?;
        vorbedingung(
            journal.buche_topfgeld(tag, Cent(50_000)),
            "Umbuchung nach Topf A",
        )?;
        drop(journal);

        let journal = oeffnen(&pfad)?;
        assert_eq!(journal.stand().handelsbudget_rest(TopfId::A, tag), budget_a);
        assert_eq!(journal.stand().handelsbudget_rest(TopfId::B, tag), budget_b);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Absturz direkt nach dem Senden (Maus, Vorgabe fuer Schritt 1)
// ---------------------------------------------------------------------------------------------

/// Der Auftrag ist reserviert und als gesendet belegt, dann bricht der Lauf ab. Beim Neustart
/// gleicht der Kontowaechter zuerst ab und belegt, was das Konto meldet: offen, teilweise
/// ausgefuehrt, ganz ausgefuehrt oder abgelehnt. Ein zweiter Abgleich bucht nichts doppelt.
/// Kennt das Konto den Auftrag nicht, bleibt er offen, und es ist eine Abweichung: Halt.
#[test]
fn absturz_direkt_nach_dem_senden_wird_nur_abgeglichen() -> Result<(), String> {
    type Fall = (&'static str, KontoStatus, Vec<Ausfuehrung>, AuftragsZustand);
    let faelle: [Fall; 4] = [
        (
            "offen",
            KontoStatus::Offen,
            vec![],
            AuftragsZustand::Angenommen,
        ),
        (
            "teilweise",
            KontoStatus::Offen,
            vec![aus(4, 10_000, 150)],
            AuftragsZustand::Teilgefuellt,
        ),
        (
            "ganz",
            KontoStatus::Gefuellt,
            vec![aus(4, 10_000, 150), aus(6, 9_950, 150)],
            AuftragsZustand::Gefuellt,
        ),
        (
            "abgelehnt",
            KontoStatus::Abgelehnt,
            vec![],
            AuftragsZustand::Abgelehnt,
        ),
    ];
    let mut offen = Vec::new();
    for (fall, status, ausfuehrungen, erwartet) in faelle {
        let p = mit_toepfen()?;
        {
            let mut j = oeffnen(&p)?;
            let grenzen = Grenzen::standard();
            vorbedingung(
                j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
                "reservieren",
            )?;
            vorbedingung(j.melde(1, &Meldung::Gesendet), "gesendet")?;
            // Absturz: Die Antwort des Kontos kommt nicht mehr an.
        }
        let konto = Skript::mit_order(status, &ausfuehrungen)?;
        let mut j = oeffnen(&p)?;
        let abw = vorbedingung(j.gleiche_ab(&konto), "Abgleich")?;
        if !abw.is_empty() {
            offen.push(format!("{fall}: Abweichungen {abw:?}"));
        }
        if zustand(&j, 1) != Some(erwartet) {
            offen.push(format!("{fall}: Zustand {:?}", zustand(&j, 1)));
        }
        let gebucht = j.stand().auftrag(1).map(|l| l.ausfuehrungen.clone());
        if gebucht.as_ref() != Some(&ausfuehrungen) {
            offen.push(format!("{fall}: Ausfuehrungen {gebucht:?}"));
        }
        // Zweiter Neustart, derselbe Abgleich: nichts Neues im Journal.
        drop(j);
        let vorher = lesen(&p)?;
        let mut j = oeffnen(&p)?;
        let abw = vorbedingung(j.gleiche_ab(&konto), "zweiter Abgleich")?;
        drop(j);
        if !abw.is_empty() || lesen(&p)? != vorher {
            offen.push(format!(
                "{fall}: zweiter Abgleich schreibt oder weicht ab: {abw:?}"
            ));
        }
    }

    // Das Konto kennt den Auftrag nicht: unklar. Er bleibt gesendet, nichts wird geschrieben,
    // und die Abweichung haelt an.
    let p = mit_toepfen()?;
    {
        let mut j = oeffnen(&p)?;
        let grenzen = Grenzen::standard();
        vorbedingung(
            j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
            "reservieren",
        )?;
        vorbedingung(j.melde(1, &Meldung::Gesendet), "gesendet")?;
    }
    let vorher = lesen(&p)?;
    let mut j = oeffnen(&p)?;
    let abw = vorbedingung(j.gleiche_ab(&Skript::start()?), "Abgleich")?;
    drop(j);
    if abw != vec![Abweichung::OrderFehlt(1), Abweichung::OrderNichtImAuszug(1)] {
        offen.push(format!("unbekannt beim Konto: {abw:?}"));
    }
    if lesen(&p)? != vorher {
        offen.push("unbekannt beim Konto: geschrieben".into());
    }
    if zustand(&oeffnen(&p)?, 1) != Some(AuftragsZustand::Gesendet) {
        offen.push("unbekannt beim Konto: Zustand geaendert".into());
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

/// Absturz vor dem Versand: Reserviert, aber nie als gesendet belegt. Kennt das Konto den
/// Auftrag nicht, wird er verworfen und die Reservierung frei. Kennt es ihn doch, ist das eine
/// Abweichung, denn gesendet wird erst nach dem Beleg.
#[test]
fn absturz_vor_dem_senden_verwirft_nur_was_nie_gesendet_wurde() -> Result<(), String> {
    let mut offen = Vec::new();
    for (fall, konto, erwartet, abweichung) in [
        (
            "Konto kennt ihn nicht",
            Skript::start()?,
            AuftragsZustand::Verworfen,
            vec![],
        ),
        (
            "Konto kennt ihn",
            Skript::mit_order(KontoStatus::Offen, &[])?,
            AuftragsZustand::Reserviert,
            vec![
                Abweichung::OrderOhneVersand(1),
                Abweichung::OrderNurBeimKonto(1),
            ],
        ),
    ] {
        let p = mit_toepfen()?;
        {
            let mut j = oeffnen(&p)?;
            let grenzen = Grenzen::standard();
            vorbedingung(
                j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
                "reservieren",
            )?;
        }
        let mut j = oeffnen(&p)?;
        let abw = vorbedingung(j.gleiche_ab(&konto), "Abgleich")?;
        if abw != abweichung {
            offen.push(format!("{fall}: {abw:?}"));
        }
        if zustand(&j, 1) != Some(erwartet) {
            offen.push(format!("{fall}: Zustand {:?}", zustand(&j, 1)));
        }
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

// ---------------------------------------------------------------------------------------------
// Teilausfuehrung mit Neustart (Maus, Vorgabe fuer Schritt 1; 2·A09, 1·F07)
// ---------------------------------------------------------------------------------------------

/// Von 10 Stueck sind 4 verkauft. Nach dem Neustart steht genau das im Journal: Zustand
/// teilgefuellt, 4 Stueck gebucht, 6 gebunden, der Tag nicht abschliessbar. Meldet das Konto
/// danach den Rest, wird nur der Rest gebucht. Weicht eine schon gebuchte Ausfuehrung ab,
/// ist das eine Abweichung, und nichts wird gebucht.
#[test]
fn befund_2_a09_teilausfuehrung_mit_neustart() -> Result<(), String> {
    let p = mit_toepfen()?;
    let mut offen = Vec::new();
    {
        let mut j = oeffnen(&p)?;
        let grenzen = Grenzen::standard();
        vorbedingung(
            j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
            "reservieren",
        )?;
        vorbedingung(j.melde(1, &Meldung::Gesendet), "gesendet")?;
        vorbedingung(j.melde(1, &Meldung::Angenommen), "angenommen")?;
        let teil = Skript::mit_order(KontoStatus::Offen, &[aus(4, 10_000, 150)])?;
        let abw = vorbedingung(j.gleiche_ab(&teil), "Abgleich Teil")?;
        if !abw.is_empty() {
            offen.push(format!("Teil: {abw:?}"));
        }
    }
    let mut j = oeffnen(&p)?;
    let a = j.stand().toepfe().get(&TopfId::A).cloned();
    let lage = j.stand().auftrag(1).cloned();
    match (&a, &lage) {
        (Some(a), Some(l))
            if l.zustand == AuftragsZustand::Teilgefuellt
                && l.gefuellt() == 4
                && l.offen_stueck() == 6
                && a.stueck(&wert()?) == 6
                && a.bargeld() == Cent(139_850) => {}
        _ => offen.push(format!("nach dem Neustart: {a:?} {lage:?}")),
    }
    // Die 6 offenen Stueck sind gebunden.
    if j.reserviere_auftrag(&Grenzen::standard(), TopfId::A, &verkauf(2, 6)?)
        .is_ok()
    {
        offen.push("gebundene Stueck noch einmal verkauft".into());
    }
    let tag = vorbedingung(Datum::neu(2026, 11, 2).ok_or(()), "Datum")?;
    if j.schliesse_ab(tag, Cent(1), &"0".repeat(64)).is_ok() {
        offen.push("Abschluss trotz Teilausfuehrung".into());
    }
    // Eine schon gebuchte Ausfuehrung meldet das Konto anders: Abweichung, nichts gebucht.
    drop(j);
    let vorher = lesen(&p)?;
    let mut j = oeffnen(&p)?;
    let anders = Skript::mit_order(
        KontoStatus::Gefuellt,
        &[aus(5, 10_000, 150), aus(5, 9_950, 150)],
    )?;
    let abw = vorbedingung(j.gleiche_ab(&anders), "Abgleich anders")?;
    drop(j);
    if !abw
        .iter()
        .any(|a| matches!(a, Abweichung::Unbuchbar { nr: 1, .. }))
        || lesen(&p)? != vorher
    {
        offen.push(format!("abweichende Ausfuehrung: {abw:?}"));
    }
    let mut j = oeffnen(&p)?;
    // Der Rest kommt: nur er wird gebucht.
    let ganz = Skript::mit_order(
        KontoStatus::Gefuellt,
        &[aus(4, 10_000, 150), aus(6, 9_950, 150)],
    )?;
    let abw = vorbedingung(j.gleiche_ab(&ganz), "Abgleich Rest")?;
    let lage = j.stand().auftrag(1).cloned();
    if !abw.is_empty()
        || lage.as_ref().map(|l| (l.zustand, l.ausfuehrungen.len()))
            != Some((AuftragsZustand::Gefuellt, 2))
    {
        offen.push(format!("Rest: {abw:?} {lage:?}"));
    }
    if j.schliesse_ab(tag, Cent(1), &"0".repeat(64)).is_err() {
        offen.push("Abschluss nach dem Rest abgelehnt".into());
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

// ---------------------------------------------------------------------------------------------
// Halt bei widerspruechlichen Bestaenden (Maus, Vorgabe fuer Schritt 1; 6·N01)
// ---------------------------------------------------------------------------------------------

/// Jede Unstimmigkeit zwischen Summe der Toepfe und Konto ist eine Abweichung: anderer
/// Bestand, Saldo unter null, Saldo in fremder Waehrung, unbekannte Belastung, offene Order,
/// die das Journal nicht kennt. Der Abgleich schreibt dabei nichts und gleicht nichts aus.
#[test]
fn befund_6_n01_widerspruechliche_bestaende_sind_abweichungen() -> Result<(), String> {
    type Aenderung = fn(&mut Kontoauszug) -> Result<(), String>;
    let faelle: [(&str, Aenderung); 6] = [
        ("Bestand anders", |a| {
            a.bestand.insert(wert()?, 9);
            Ok(())
        }),
        ("Saldo -0,01 €", |a| {
            a.bargeld = Cent(-1);
            Ok(())
        }),
        ("Saldo in US-Dollar", |a| {
            a.fremde_waehrungen.insert("USD".into());
            Ok(())
        }),
        ("unbekannte Belastung", |a| {
            a.bargeld = a.bargeld.checked_sub(Cent(500)).ok_or("Rechnung")?;
            Ok(())
        }),
        ("fremde offene Order", |a| {
            a.offene.insert(99);
            Ok(())
        }),
        ("Wert, den kein Topf haelt", |a| {
            a.bestand
                .insert(vorbedingung(Isin::neu("DE0008404005"), "ISIN")?, 1);
            Ok(())
        }),
    ];
    let mut offen = Vec::new();
    let p = mit_toepfen()?;
    let mut j = oeffnen(&p)?;
    let stimmt = vorbedingung(j.gleiche_ab(&Skript::start()?), "Kontrolle")?;
    if !stimmt.is_empty() {
        return Err(format!("Vorbedingung: Startstand stimmt nicht: {stimmt:?}"));
    }
    drop(j);
    let vorher = lesen(&p)?;
    let mut j = oeffnen(&p)?;
    for (fall, aendere) in faelle {
        let mut konto = Skript::start()?;
        aendere(&mut konto.auszug)?;
        let abw = vorbedingung(j.gleiche_ab(&konto), fall)?;
        if abw.is_empty() {
            offen.push(format!("{fall}: keine Abweichung"));
        }
    }
    drop(j);
    if lesen(&p)? != vorher {
        offen.push("Abgleich hat geschrieben".into());
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

/// K16-01 (Maus, PR #16): Die Einzelabfrage meldet einen Auftrag als offen, im Kontoauszug
/// fehlt er. Das Konto widerspricht sich selbst; der Abgleich muss das melden, statt den
/// Auftrag still als angenommen zu fuehren. Ebenso umgekehrt: Der Auszug fuehrt ihn offen,
/// die Einzelabfrage meldet ein Ende.
#[test]
fn befund_k16_01_offene_auftraege_in_beide_richtungen() -> Result<(), String> {
    let mut offen = Vec::new();
    for (fall, status, im_auszug) in [
        (
            "offen laut Abfrage, fehlt im Auszug",
            KontoStatus::Offen,
            false,
        ),
        (
            "im Auszug offen, laut Abfrage storniert",
            KontoStatus::Storniert,
            true,
        ),
    ] {
        let p = mit_toepfen()?;
        let mut j = oeffnen(&p)?;
        let grenzen = Grenzen::standard();
        vorbedingung(
            j.reserviere_auftrag(&grenzen, TopfId::A, &verkauf(1, 10)?),
            "reservieren",
        )?;
        vorbedingung(j.melde(1, &Meldung::Gesendet), "gesendet")?;
        vorbedingung(j.melde(1, &Meldung::Angenommen), "angenommen")?;
        let mut konto = Skript::mit_order(status, &[])?;
        if im_auszug {
            konto.auszug.offene.insert(1);
        } else {
            konto.auszug.offene.remove(&1);
        }
        let abw = vorbedingung(j.gleiche_ab(&konto), "Abgleich")?;
        if abw.is_empty() {
            offen.push(format!(
                "{fall}: keine Abweichung, Zustand {:?}",
                zustand(&j, 1)
            ));
        }
    }
    if offen.is_empty() {
        Ok(())
    } else {
        Err(format!("{offen:#?}"))
    }
}

#[test]
fn papierabrechnung_verlangt_einen_nachweis_auch_ohne_verkaeufe() -> Result<(), String> {
    let p = mit_toepfen()?;
    let mut j = oeffnen(&p)?;
    let tag = Datum::neu(2026, 11, 5).ok_or("Vorbedingung: Datum")?;
    vorbedingung(j.beginne_abrechnung(tag), "Abrechnungstag")?;
    let mut konto = Skript::start()?;
    assert_eq!(
        vorbedingung(j.gleiche_ab(&konto), "Abgleich ohne Nachweis")?,
        vec![Abweichung::AbrechnungsnachweisFehlt]
    );
    konto.auszug.abrechnungen = Some(BTreeMap::new());
    assert!(vorbedingung(j.gleiche_ab(&konto), "Abgleich mit Nachweis")?.is_empty());
    Ok(())
}

#[test]
fn schutzstopp_ist_atomar_und_ueberlebt_neustart() -> Result<(), String> {
    let p = neuer_pfad()?;
    vorbedingung(Journal::einrichten(&p), "Einrichtung")?;
    let id = TopfId::A;
    let isin = wert()?;
    let g = Grenzen::standard();
    let mut j = oeffnen(&p)?;
    vorbedingung(
        j.setze_topf(&vorbedingung(Topf::neu(id, Cent(1_000_000)), "Topf")?),
        "Topf",
    )?;
    assert!(j.anhaengen(Art::Stopp, "").is_err());

    for (nr, bp, erwartet) in [(1, 500, Cent(11_728)), (2, 800, Cent(11_358))] {
        let kauf = kauf_mit_stopp(j.stand().letzte_kennung(), Cent(12_345), Some(bp))?;
        vorbedingung(j.reserviere_auftrag(&g, id, &kauf), "Kauf")?;
        vorbedingung(j.melde(nr, &Meldung::Gesendet), "Versand")?;
        vorbedingung(j.melde(nr, &Meldung::Angenommen), "Annahme")?;
        assert_ne!(j.stand().stoppkurs(id, &isin), Some(erwartet));
        drop(j);
        j = oeffnen(&p)?;
        let aus = Ausfuehrung {
            stueck: kauf.auftrag().stueck,
            kurs: Cent(12_345),
            gebuehr: Cent(150),
            kurszeit: None,
        };
        vorbedingung(j.melde(nr, &Meldung::Ausfuehrung(aus)), "Ausführung")?;
        assert!(
            j.eintraege()
                .last()
                .is_some_and(|(art, _)| *art == Art::Stopp)
        );
        assert_eq!(j.stand().stoppkurs(id, &isin), Some(erwartet));
        drop(j);
        j = oeffnen(&p)?;
        assert_eq!(j.stand().stoppkurs(id, &isin), Some(erwartet));
    }

    let stueck = j.stand().toepfe().get(&id).ok_or("Topf")?.stueck(&isin);
    vorbedingung(
        j.reserviere_auftrag(&g, id, &verkauf(3, stueck)?),
        "Verkauf",
    )?;
    vorbedingung(j.melde(3, &Meldung::Gesendet), "Versand")?;
    vorbedingung(j.melde(3, &Meldung::Angenommen), "Annahme")?;
    let aus = Ausfuehrung {
        stueck,
        kurs: Cent(10_000),
        gebuehr: Cent(150),
        kurszeit: None,
    };
    vorbedingung(j.melde(3, &Meldung::Ausfuehrung(aus)), "Ausführung")?;
    assert_eq!(j.stand().stoppkurs(id, &isin), None);
    drop(j);
    assert_eq!(oeffnen(&p)?.stand().stoppkurs(id, &isin), None);
    Ok(())
}

#[test]
fn ungueltige_stoppabstaende_werden_nicht_reserviert() -> Result<(), String> {
    for bp in [150, 2_500] {
        let kauf = kauf_mit_stopp(0, Cent(10_000), Some(bp))?;
        assert_eq!(kauf.stopp_bp(), None);
    }
    Ok(())
}

#[test]
fn echtabgleich_nach_neustart_ist_atomar_und_wiederholbar() -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Ausfuehrungsnachweis;
    use depot_journal::konto::Brokerdeckung;
    for ende in [
        KontoStatus::Gefuellt,
        KontoStatus::Verfallen,
        KontoStatus::Storniert,
    ] {
        let (bereich, mut order, teil) = teilauftrag()?;
        let pfad = bereich.daten().join("journal.txt");
        let spaeter = teil.zeit;
        pruefe_teilauftrag(&bereich, &order, &teil)?;
        let mut j = oeffnen(&pfad)?;
        let (offen, bestaetigt) = j.stand().letzter_echtauftrag().ok_or("Teilauftrag")?;
        assert!(bestaetigt && offen.zustand == AuftragsZustand::Teilgefuellt);
        order.auszug.offene.clear();
        order.zustand = ende;
        let ziel = match ende {
            KontoStatus::Gefuellt => {
                order.ausfuehrungen.push(Ausfuehrungsnachweis {
                    id: "zwei".into(),
                    stueck: 3,
                    ..teil
                });
                order.auszug.bestand.insert(eunl()?, 5);
                order.auszug.bargeld = Cent(149_900);
                AuftragsZustand::Gefuellt
            }
            KontoStatus::Verfallen => AuftragsZustand::Verfallen,
            _ => AuftragsZustand::Storniert,
        };
        vorbedingung(j.gleiche_echt_ab(&bereich, 1, order.clone()), "Endzustand")?;
        drop(j);
        let mut j = oeffnen(&pfad)?;
        let vorher = j.bestaetigt();
        vorbedingung(
            j.gleiche_echt_ab(&bereich, 1, order.clone()),
            "Nach Neustart",
        )?;
        assert_eq!(vorher, j.bestaetigt());
        let lage = j.stand().auftrag(1).ok_or("Auftrag")?;
        assert_eq!(j.stand().letzter_echtauftrag(), Some((lage, true)));
        assert_eq!((lage.zustand, lage.offen_stueck()), (ziel, 0));
        assert_eq!(lage.ausfuehrungen.len(), order.ausfuehrungen.len());
        let deckung = Brokerdeckung {
            auszug: &order.auszug,
            abgerechnet: None,
            nicht_verwendbar: Cent::NULL,
        };
        vorbedingung(
            j.beginne_echtversand(
                &bereich,
                &verkauf_fuer(2, 1, eunl()?)?,
                123,
                &deckung,
                spaeter,
                Zeitpunkt::lies("2026-11-02T10:30:15Z").ok_or("Frist")?,
            ),
            "Folgeauftrag",
        )?
        .nicht_gesendet()
        .map_err(|e| format!("{e:?}"))?;
        let (folge, bestaetigt) = j.stand().letzter_echtauftrag().ok_or("Folgeauftrag")?;
        assert_eq!(folge.beleg.nr, 2);
        assert!(!bestaetigt);
    }
    Ok(())
}

type Teilauftrag = (
    depot_journal::bereich::Bereich<depot_journal::bereich::Echt>,
    depot_journal::ibkr_auftrag::Brokerorder,
    depot_journal::ibkr_auftrag::Ausfuehrungsnachweis,
);
fn teilauftrag() -> Result<Teilauftrag, String> {
    teilauftrag_mit_bestand(None)
}

fn teilauftrag_mit_bestand(weitere: Option<Isin>) -> Result<Teilauftrag, String> {
    use depot_journal::bereich::{Bereich, Echt};
    use depot_journal::ibkr_auftrag::{Ausfuehrungsnachweis, Brokerorder};
    use depot_journal::konto::Brokerdeckung;
    let basis = neuer_pfad()?;
    let bereich = vorbedingung(
        Bereich::<Echt>::einrichten(basis.parent().ok_or("Basis")?, "U61723"),
        "Konto",
    )?;
    let pfad = bereich.daten().join("journal.txt");
    let zeit = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
    let frist = Zeitpunkt::lies("2026-11-02T10:00:15Z").ok_or("Frist")?;
    let spaeter = Zeitpunkt::lies("2026-11-02T10:30:00Z").ok_or("Ausführung")?;
    vorbedingung(bereich.belege_gatewaykontoart(zeit, Some("CASH")), "Cash")?;
    vorbedingung(Journal::einrichten(&pfad), "Journal")?;
    let mut j = oeffnen(&pfad)?;
    let mut t = echtbestand(&mut j)?;
    if let Some(isin) = weitere {
        t.setze_bestand(isin, 2);
    }
    vorbedingung(j.setze_topf(&t), "Topf")?;
    let mut konto = Kontoauszug {
        bestand: t.positionen().clone(),
        bargeld: Cent(100_000),
        ..Kontoauszug::default()
    };
    let deckung = Brokerdeckung {
        auszug: &konto,
        abgerechnet: None,
        nicht_verwendbar: Cent::NULL,
    };
    let absicht = vorbedingung(
        j.beginne_echtversand(
            &bereich,
            &verkauf_fuer(1, 5, eunl()?)?,
            123,
            &deckung,
            zeit,
            frist,
        ),
        "Absicht",
    )?
    .in_absicht();
    drop(j);
    konto.offene.insert(1);
    konto.bestand.insert(eunl()?, 8);
    konto.bargeld = Cent(119_950);
    let teil = Ausfuehrungsnachweis {
        id: "eins".into(),
        platz: "XETRA".into(),
        zeit: spaeter,
        stueck: 2,
        kurs: Cent(10_000),
        gebuehr: Some(Cent(50)),
    };
    let order = Brokerorder {
        konto: bereich.konto().into(),
        kontrakt: 123,
        referenz: absicht.referenz().into(),
        broker_id: 4711,
        angelegt: Some(zeit),
        richtung: Richtung::Verkauf,
        stueck: 5,
        limit: Cent(LIMIT),
        orderart: "LMT".into(),
        gueltigkeit: "DAY".into(),
        waehrung: "EUR".into(),
        zustand: KontoStatus::Offen,
        korrektur: false,
        ausfuehrungen: vec![teil.clone()],
        auszug: konto,
    };

    Ok((bereich, order, teil))
}
fn pruefe_teilauftrag(
    bereich: &depot_journal::bereich::Bereich<depot_journal::bereich::Echt>,
    order: &depot_journal::ibkr_auftrag::Brokerorder,
    teil: &depot_journal::ibkr_auftrag::Ausfuehrungsnachweis,
) -> Result<(), String> {
    use depot_journal::ibkr_auftrag::Ausfuehrungsnachweis;
    let pfad = bereich.daten().join("journal.txt");
    let mut j = oeffnen(&pfad)?;
    let vorher = j.bestaetigt();
    let mut falsch = order.clone();
    falsch.ausfuehrungen = vec![Ausfuehrungsnachweis {
        gebuehr: None,
        ..teil.clone()
    }];
    assert!(j.gleiche_echt_ab(bereich, 1, falsch).is_err());
    let mut falscher_kontrakt = order.clone();
    falscher_kontrakt.kontrakt = 124;
    assert!(j.gleiche_echt_ab(bereich, 1, falscher_kontrakt).is_err());
    let mut fremd = order.clone();
    fremd.konto = "U99999".into();
    assert!(j.gleiche_echt_ab(bereich, 1, fremd).is_err());
    let mut geld = order.clone();
    geld.auszug.bargeld = Cent(120_000);
    assert!(j.gleiche_echt_ab(bereich, 1, geld).is_err());
    assert_eq!(vorher, j.bestaetigt());
    vorbedingung(j.gleiche_echt_ab(bereich, 1, order.clone()), "Teilfüllung")?;
    drop(j);
    assert_eq!(
        vorbedingung(
            depot_journal::echtversand::offene_absichten(bereich),
            "Offen"
        )?
        .len(),
        1
    );
    let mut j = oeffnen(&pfad)?;
    let vorher = j.bestaetigt();
    vorbedingung(j.gleiche_echt_ab(bereich, 1, order.clone()), "Wiederholung")?;
    let mut falsch = order.clone();
    falsch.broker_id = 4712;
    assert!(j.gleiche_echt_ab(bereich, 1, falsch).is_err());
    let mut doppelt = order.clone();
    doppelt.ausfuehrungen.push(teil.clone());
    assert!(j.gleiche_echt_ab(bereich, 1, doppelt).is_err());
    assert_eq!(vorher, j.bestaetigt());
    assert_eq!(
        j.stand()
            .auftrag(1)
            .map(depot_journal::AuftragsLage::offen_stueck),
        Some(3)
    );

    Ok(())
}

#[test]
fn echtabgleich_prueft_auch_unbeteiligte_positionen() -> Result<(), String> {
    let weitere = wert()?;
    let (b, mut order, _) = teilauftrag_mit_bestand(Some(weitere.clone()))?;
    let pfad = b.daten().join("journal.txt");
    let mut j = oeffnen(&pfad)?;
    let vorher = j.bestaetigt();
    let mut fehlt = order.clone();
    fehlt.auszug.bestand.remove(&weitere);
    let mut falsch = order.clone();
    falsch.auszug.bestand.insert(weitere.clone(), 3);
    let mut extra = order.clone();
    extra
        .auszug
        .bestand
        .insert(vorbedingung(Isin::neu("DE0007236101"), "Weitere ISIN")?, 1);
    for abweichung in [fehlt, falsch, extra] {
        assert!(j.gleiche_echt_ab(&b, 1, abweichung).is_err());
        assert_eq!(j.bestaetigt(), vorher);
    }
    vorbedingung(
        j.gleiche_echt_ab(&b, 1, order.clone()),
        "Teilfüllung mit zweiter Position",
    )?;
    drop(j);
    let mut j = oeffnen(&pfad)?;
    order.zustand = KontoStatus::Verfallen;
    order.auszug.offene.clear();
    vorbedingung(j.gleiche_echt_ab(&b, 1, order), "Verfall")?;
    drop(j);
    let j = oeffnen(&pfad)?;
    let t = j.stand().toepfe().get(&TopfId::A).ok_or("Topf A")?;
    assert_eq!(
        (t.stueck(&weitere), t.stueck(&eunl()?), t.bargeld()),
        (2, 8, Cent(119_950))
    );
    Ok(())
}

#[test]
fn brokerkorrektur_nach_abschluss_sperrt_auch_nach_neustart() -> Result<(), String> {
    use depot_journal::{bereichshalt, konto::Brokerdeckung};
    for markiert in [true, false] {
        let (b, mut order, mut teil) = teilauftrag()?;
        let basis = b.daten().parent().ok_or("Basis")?;
        let pfad = b.daten().join("journal.txt");
        let mut j = oeffnen(&pfad)?;
        order.zustand = KontoStatus::Storniert;
        order.auszug.offene.clear();
        vorbedingung(j.gleiche_echt_ab(&b, 1, order.clone()), "Ende")?;
        let vorher = j.bestaetigt();
        vorbedingung(j.gleiche_echt_ab(&b, 1, order.clone()), "Wiederholung")?;
        let mut fremd = order.clone();
        fremd.referenz.push('x');
        fremd.korrektur = true;
        assert!(j.gleiche_echt_ab(&b, 1, fremd).is_err());
        let mut andere_id = order.clone();
        andere_id.broker_id = 4712;
        andere_id.korrektur = true;
        assert!(j.gleiche_echt_ab(&b, 1, andere_id).is_err());
        bereichshalt::pruefe(basis, b.daten())?;
        let mut korrektur = order.clone();
        if markiert {
            korrektur.korrektur = true;
        } else {
            teil.gebuehr = Some(Cent(60));
            korrektur.ausfuehrungen = vec![teil];
            korrektur.auszug.bargeld = Cent(119_940);
        }
        assert!(matches!(
            j.gleiche_echt_ab(&b, 1, korrektur),
            Err(JournalFehler::Halt(_))
        ));
        vorbedingung(
            j.gleiche_echt_ab(&b, 1, order.clone()),
            "Wiederholung hebt Halt nicht auf",
        )?;
        drop(j);
        let mut j = oeffnen(&pfad)?;
        assert_eq!(j.bestaetigt(), vorher);
        assert!(bereichshalt::ist_bereichshalt(basis, b.daten())?);
        bereichshalt::pruefe_gemeinsam(basis)?;
        let deckung = Brokerdeckung {
            auszug: &order.auszug,
            abgerechnet: None,
            nicht_verwendbar: Cent::NULL,
        };
        let start = Zeitpunkt::lies("2026-11-02T11:00:00Z").ok_or("Zeit")?;
        let bis = Zeitpunkt::lies("2026-11-02T11:00:15Z").ok_or("Frist")?;
        assert!(
            j.beginne_echtversand(&b, &verkauf_fuer(2, 1, eunl()?)?, 123, &deckung, start, bis)
                .is_err()
        );
        assert_eq!(j.bestaetigt(), vorher);
    }
    Ok(())
}

#[test]
fn lesender_echtvergleich_bindet_konto_bestand_und_abgeschlossene_fuellung() -> Result<(), String> {
    let (b, mut order, mut teil) = teilauftrag()?;
    let pfad = b.daten().join("journal.txt");
    let mut j = oeffnen(&pfad)?;
    let bestand = BTreeMap::from([(123, 8)]);
    let geld = Cent(119_950);
    assert!(!j.stand().echtbestand_passt(b.konto(), geld, &bestand));
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    vorbedingung(j.gleiche_echt_ab(&b, 1, order.clone()), "Abschluss")?;
    drop(j);
    let j = oeffnen(&pfad)?;
    let s = j.stand();
    let tag = teil.zeit.frankfurt_tag().ok_or("Tag")?;
    assert!(!s.echte_tagesbelege_vollstaendig(tag, &std::collections::BTreeSet::new()));
    assert!(s.echte_tagesbelege_vollstaendig(
        tag,
        &std::collections::BTreeSet::from([teil.id.as_str()])
    ));
    assert!(s.echte_tagesbelege_vollstaendig(
        tag.plus_tage(1).ok_or("Folgetag")?,
        &std::collections::BTreeSet::new()
    ));
    assert!(s.echtbestand_passt(b.konto(), geld, &bestand));
    assert!(!s.echtbestand_passt("U99999", geld, &bestand));
    assert!(!s.echtbestand_passt(b.konto(), Cent(119_951), &bestand));
    assert!(!s.echtbestand_passt(b.konto(), geld, &BTreeMap::from([(124, 8)])));
    assert!(!s.echtbestand_passt(b.konto(), geld, &BTreeMap::from([(123, 8), (124, 1)])));
    let passt = |t: &depot_journal::ibkr_auftrag::Ausfuehrungsnachweis, r, id| {
        s.echtfuellung_passt(b.konto(), &order.referenz, id, 123, r, t)
    };
    assert!(passt(&teil, Richtung::Verkauf, 4711));
    assert!(!passt(&teil, Richtung::Kauf, 4711));
    assert!(!passt(&teil, Richtung::Verkauf, 4712));
    teil.gebuehr = Some(Cent(51));
    assert!(!passt(&teil, Richtung::Verkauf, 4711));
    Ok(())
}

#[test]
fn offene_order_verdeckt_weder_gebuehrenkorrektur_noch_revision() -> Result<(), String> {
    let (b, mut order, mut teil) = teilauftrag()?;
    let mut j = oeffnen(&b.daten().join("journal.txt"))?;
    teil.id = "teil.1.01".into();
    order.ausfuehrungen = vec![teil.clone()];
    vorbedingung(j.gleiche_echt_ab(&b, 1, order.clone()), "Teilfüllung")?;
    let s = j.stand();
    assert!(s.offene_auftraege().next().is_some());
    let neu = |id: &str, broker| {
        s.echtfuellung_ausstehend(
            b.konto(),
            &order.referenz,
            broker,
            123,
            Richtung::Verkauf,
            id,
        )
    };
    assert!(neu("teil.2.01", 4711));
    assert!(!neu("teil.2.01", 4712));
    assert!(!neu("teil.1.02", 4711));
    teil.gebuehr = Some(Cent(51));
    assert!(!s.echtfuellung_passt(
        b.konto(),
        &order.referenz,
        4711,
        123,
        Richtung::Verkauf,
        &teil
    ));
    assert!(!neu(&teil.id, 4711));
    Ok(())
}

mod kurzfristschutz;

#[test]
fn erster_schreibfehler_verliert_keinen_halt() -> Result<(), String> {
    use depot_journal::bereichshalt;
    for name in ["not-halt", "not-halt-kontoverwechslung", "bereich.halt"] {
        let pfad = neuer_pfad()?;
        let dir = pfad.parent().ok_or("Basis")?;
        let tmp = dir.join(format!("{name}.tmp"));
        vorbedingung(fs::create_dir(&tmp), "Hindernis")?;
        match name {
            "not-halt" => assert!(bereichshalt::nothalt(dir).is_err()),
            "bereich.halt" => assert!(bereichshalt::setzen(dir).is_err()),
            _ => {
                assert!(bereichshalt::pruefe_gatewaykonten(dir, 4002, &["U61723".into()]).is_err());
            }
        }
        vorbedingung(fs::remove_dir(&tmp), "Hindernis entfernt")?;
        assert!(bereichshalt::pruefe(dir, dir).is_err());
        let alt = neuer_pfad()?;
        let basis = alt.parent().ok_or("Basis")?;
        vorbedingung(
            fs::write(basis.join(format!("{name}.tmp")), "halt-wird-gesetzt-v1\n"),
            "Abbruch",
        )?;
        assert!(bereichshalt::pruefe(basis, basis).is_err());
    }
    Ok(())
}

#[test]
fn provisionskorrektur_bleibt_trotz_haltdateifehler_gesperrt() -> Result<(), String> {
    let (b, mut order, mut teil) = teilauftrag()?;
    let pfad = b.daten().join("journal.txt");
    let mut j = oeffnen(&pfad)?;
    vorbedingung(j.gleiche_echt_ab(&b, 1, order.clone()), "Teil")?;
    let tmp = b.daten().join("bereich.halt.tmp");
    vorbedingung(fs::create_dir(&tmp), "Hindernis")?;
    let mut korrektur = order.clone();
    teil.gebuehr = Some(Cent(51));
    korrektur.ausfuehrungen = vec![teil];
    korrektur.auszug.bargeld = Cent(119_949);
    assert!(matches!(
        j.gleiche_echt_ab(&b, 1, korrektur),
        Err(JournalFehler::Halt(_))
    ));
    drop(j);
    vorbedingung(fs::remove_dir(tmp), "Hindernis entfernt")?;
    let mut neu = oeffnen(&pfad)?;
    order.zustand = KontoStatus::Storniert;
    order.auszug.offene.clear();
    vorbedingung(neu.gleiche_echt_ab(&b, 1, order), "Ende")?;
    assert_eq!(
        neu.stand().auftrag(1).ok_or("Auftrag")?.ausfuehrungen.len(),
        1
    );
    assert!(depot_journal::bereichshalt::ist_bereichshalt(
        b.daten().parent().ok_or("Basis")?,
        b.daten()
    )?);
    Ok(())
}
