use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::{Art, Konto, KontoOrder, Kontoauszug, KursBeleg};
use depot_kern::{Datum, Instrument, InstrumentArt, Kurs, Preis};
use depot_regelwerk::Anlass;

use super::*;
use crate::{Antwort, Drehbuch, Papierkonto, Stumm, Urteil};

static ZAEHLER: AtomicU32 = AtomicU32::new(0);

struct Ort(PathBuf);

impl Ort {
    fn neu() -> Result<Self, LaufFehler> {
        let nr = ZAEHLER.fetch_add(1, Ordering::SeqCst);
        let ordner =
            std::env::temp_dir().join(format!("depot-versanduhr-{}-{nr}", std::process::id()));
        std::fs::create_dir(&ordner).map_err(|e| halt(e.to_string()))?;
        Journal::einrichten(&ordner.join("journal.txt")).map_err(journal)?;
        Ok(Self(ordner))
    }

    fn journal(&self) -> Result<Journal, LaufFehler> {
        Journal::oeffnen(&self.pfad()).map_err(journal)
    }

    fn pfad(&self) -> PathBuf {
        self.0.join("journal.txt")
    }
}

impl Drop for Ort {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Uhrkonto<'a> {
    innen: Papierkonto,
    uhr: &'a Cell<Zeitpunkt>,
    nach_versand: Option<Zeitpunkt>,
    nach_abrechnung: Option<Zeitpunkt>,
    versuche: Vec<(Anlass, Zeitpunkt)>,
    snapshots: std::vec::IntoIter<Option<KursBeleg>>,
    abrufe: usize,
    unterbrechen: Cell<bool>,
}

impl Konto for Uhrkonto<'_> {
    fn auszug(&self) -> Kontoauszug {
        self.innen.auszug()
    }

    fn order(&self, nr: u64) -> Option<KontoOrder> {
        self.innen.order(nr)
    }
}

impl Broker for Uhrkonto<'_> {
    fn warte_auf_schutzkurs(&self, sekunden: u64) -> bool {
        assert_eq!(sekunden, 30);
        !self.unterbrechen.replace(false)
    }

    fn schutzkurs(&mut self, _: &Isin) -> Option<KursBeleg> {
        self.abrufe = self.abrufe.saturating_add(1);
        self.snapshots.next().flatten()
    }

    fn sende(&mut self, auftrag: &GenehmigterAuftrag) -> Sendeantwort {
        self.innen.sende(auftrag)
    }

    fn sende_am(&mut self, auftrag: &GenehmigterAuftrag, zeit: Zeitpunkt) -> Sendeantwort {
        self.versuche.push((auftrag.beleg().anlass, zeit));
        if let Some(zeit) = self.nach_versand {
            self.uhr.set(zeit);
        }
        self.innen.sende_am(auftrag, zeit)
    }

    fn markt(&mut self, kurse: &Kurse) {
        self.innen.markt(kurse);
    }

    fn markt_fuer(&mut self, kurse: &Kurse, nummern: &BTreeSet<u64>) {
        self.innen.markt_fuer(kurse, nummern);
    }

    fn verfalle(&mut self, nummern: &BTreeSet<u64>) {
        self.innen.verfalle(nummern);
    }

    fn rechne_ab(&mut self, tag: Datum) {
        self.innen.rechne_ab(tag);
        if let Some(zeit) = self.nach_abrechnung {
            self.uhr.set(zeit);
        }
    }
}

fn werte() -> Result<(Isin, Isin, Universum), LaufFehler> {
    let sap = Isin::neu("DE0007164600").map_err(|e| halt(format!("SAP: {e:?}")))?;
    let alv = Isin::neu("DE0008404005").map_err(|e| halt(format!("Allianz: {e:?}")))?;
    let werte = [("SAP", &sap), ("Allianz", &alv)]
        .into_iter()
        .map(|(name, isin)| Instrument {
            isin: isin.clone(),
            name: name.into(),
            art: InstrumentArt::Aktie,
        })
        .collect();
    Ok((sap, alv, Universum::neu(werte)))
}

fn vormittag(heute: Datum, minute: u8, sekunde: u8) -> Result<Zeitpunkt, LaufFehler> {
    Zeitpunkt::frankfurt(heute, 7, minute, sekunde).ok_or_else(|| halt("Morgenuhr"))
}

fn start() -> Result<[Topf; 2], LaufFehler> {
    Ok([
        Topf::neu(TopfId::A, Cent(500_000)).map_err(|e| halt(format!("Start A: {e:?}")))?,
        Topf::neu(TopfId::B, Cent(500_000)).map_err(|e| halt(format!("Start B: {e:?}")))?,
    ])
}

fn belege_schlusskurs(
    j: &mut Journal,
    datum: Datum,
    abruf: Zeitpunkt,
    isin: &Isin,
    cent: i64,
) -> Result<(), LaufFehler> {
    let schluss = depot_kern::Boerse::Xetra
        .schluss(datum)
        .ok_or_else(|| halt("Börsenschluss"))?;
    let preis = Preis::aus_cent(Cent(cent)).ok_or_else(|| halt("Preis"))?;
    let kurs = Kurs::exakt(preis, "EUR", datum, schluss, Herkunft::Quelle)
        .map_err(|e| halt(format!("Kurs: {e:?}")))?;
    let beleg = KursBeleg::neu("alphavantage", abruf, b"Probe", isin.clone(), kurs)
        .map_err(|e| halt(format!("Kursbeleg: {e:?}")))?;
    j.belege_kurs(&beleg).map_err(journal)
}

fn belege_morgenkurse(
    j: &mut Journal,
    heute: Datum,
    werte: [&Isin; 2],
    abruf: Zeitpunkt,
) -> Result<(), LaufFehler> {
    let boerse = depot_kern::Boerse::Xetra;
    let bezugstag = boerse.bezugstag(heute).ok_or_else(|| halt("Bezugstag"))?;
    let vortag = boerse
        .bezugstag(bezugstag)
        .ok_or_else(|| halt("Vergleichstag"))?;
    for datum in [vortag, bezugstag] {
        for isin in werte {
            belege_schlusskurs(j, datum, abruf, isin, 10_000)?;
        }
    }
    Ok(())
}

fn kaeufer(heute: Datum, wer: BeraterId, isin: &Isin) -> Drehbuch {
    let mut drehbuch = Drehbuch::default();
    drehbuch.antworten.insert(
        heute,
        Antwort {
            halten: BTreeMap::new(),
            prognose: None,
            verwertbar: true,
            einschaetzung: "Kauf geprüft".into(),
            vorschlag: Some(Vorschlag {
                erwartung_bp: BTreeMap::new(),
                limit_bp: BTreeMap::new(),
                stopp_bp: BTreeMap::new(),
                berater: wer,
                zielgewichte_bp: [(isin.clone(), 2_000)].into_iter().collect(),
                begruendung: [(isin.clone(), "Beobachtet".into())].into_iter().collect(),
                belege: BTreeMap::new(),
                park: None,
            }),
        },
    );
    drehbuch.urteile.insert(
        heute,
        Urteil {
            verwertbar: true,
            zustimmung: true,
            begruendung: "Einverstanden".into(),
            abgelehnt: None,
        },
    );
    drehbuch
}

#[test]
fn papiertag_prueft_jeden_freiwilligen_auftrag_an_der_abrufgrenze() -> Result<(), LaufFehler> {
    let datum = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let boerse = depot_kern::Boerse::Xetra;
    let bezugstag = boerse.bezugstag(datum).ok_or_else(|| halt("Bezugstag"))?;
    let vortag = boerse
        .bezugstag(bezugstag)
        .ok_or_else(|| halt("Vergleichstag"))?;
    pruefe_freiwillige_auftraege_an_der_grenze(
        datum,
        [vortag, bezugstag],
        vormittag(datum, 30, 0)?,
        None,
        vormittag(datum, 50, 0)?,
    )
}

#[test]
fn papiertag_abends_misst_die_versandfrist_ab_boersenschluss() -> Result<(), LaufFehler> {
    let datum = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let vortag = depot_kern::Boerse::Xetra
        .bezugstag(datum)
        .ok_or_else(|| halt("Vergleichstag"))?;
    let abruf = Zeitpunkt::frankfurt(datum, 17, 45, 0).ok_or_else(|| halt("Abendabruf"))?;
    let erneuter_abruf =
        Zeitpunkt::frankfurt(datum, 17, 54, 0).ok_or_else(|| halt("Erneuter Abendabruf"))?;
    let grenze = Zeitpunkt::frankfurt(datum, 17, 55, 0).ok_or_else(|| halt("Frischegrenze"))?;
    for zweiter_abruf in [None, Some(erneuter_abruf)] {
        pruefe_freiwillige_auftraege_an_der_grenze(
            datum,
            [vortag, datum],
            abruf,
            zweiter_abruf,
            grenze,
        )?;
    }
    Ok(())
}

fn pruefe_freiwillige_auftraege_an_der_grenze(
    datum: Datum,
    kurstage: [Datum; 2],
    abruf: Zeitpunkt,
    zweiter_abruf: Option<Zeitpunkt>,
    grenze: Zeitpunkt,
) -> Result<(), LaufFehler> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    let abgelaufen = Zeitpunkt::aus_sekunden(grenze.sekunden().saturating_add(1))
        .ok_or_else(|| halt("Ablaufzeit"))?;
    let uhr = Cell::new(grenze);
    for tag in kurstage {
        for isin in [&sap, &alv] {
            belege_schlusskurs(&mut j, tag, abruf, isin, 10_000)?;
        }
    }
    if let Some(zeit) = zweiter_abruf {
        for isin in [&sap, &alv] {
            belege_schlusskurs(&mut j, datum, zeit, isin, 10_000)?;
        }
    }
    let start = start()?;
    let mut konto = Uhrkonto {
        innen: Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?,
        uhr: &uhr,
        nach_versand: Some(abgelaufen),
        nach_abrechnung: None,
        versuche: Vec::new(),
        snapshots: Vec::new().into_iter(),
        unterbrechen: Cell::new(false),
        abrufe: 0,
    };
    let mut dachs = kaeufer(datum, BeraterId::Dachs, &sap);
    let mut maus = kaeufer(datum, BeraterId::Maus, &alv);
    let mut b = Beteiligte {
        dachs: &mut dachs,
        maus: &mut maus,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    crate::papiertag::papiertag_mit_uhr(
        &mut j,
        datum,
        &universum,
        &start,
        &mut b,
        Some(&|| Some(uhr.get())),
    )?;
    let kursgrundlage = j
        .stand()
        .kursgrundlage(datum)
        .ok_or_else(|| halt("Kursgrundlage fehlt"))?;
    assert_eq!(kursgrundlage.len(), 2);
    assert!(
        kursgrundlage
            .iter()
            .all(|beleg| beleg.abruf() == zweiter_abruf.unwrap_or(abruf))
    );
    assert_eq!(
        konto.versuche,
        [(Anlass::Umschichtung, grenze)],
        "Zweiter Abruf: {zweiter_abruf:?}"
    );
    assert_eq!(konto.abrufe, 0);
    assert_eq!(konto.innen.sendungen(), 1);
    assert_eq!(
        j.eintraege()
            .iter()
            .filter(|(art, _)| *art == Art::Auftrag)
            .count(),
        1
    );
    assert!(
        j.stand()
            .begruendungen()
            .iter()
            .any(|(_, wer, grund)| wer == AUFTRAGSSTELLE && grund.contains("Kurs abgelaufen"))
    );
    assert_eq!(j.stand().abschluss().map(|a| a.datum), Some(datum));
    Ok(())
}

fn ende_der_reservierung(j: &Journal) -> Result<u64, LaufFehler> {
    let eintraege = j.eintraege();
    let auftrag = eintraege
        .iter()
        .rposition(|(art, _)| *art == Art::Auftrag)
        .ok_or_else(|| halt("Reservierung im Kontrolllauf fehlt"))?;
    let bis_reservierung = eintraege
        .get(..=auftrag)
        .ok_or_else(|| halt("Reservierungsabschnitt im Kontrolllauf fehlt"))?
        .iter()
        .map(|(art, inhalt)| (*art, inhalt.as_str()))
        .collect::<Vec<_>>();
    let ende = u64::try_from(depot_journal::inhalt_fuer(&bis_reservierung).len())
        .map_err(|e| halt(e.to_string()))?;
    Ok(ende)
}

#[test]
fn papiertag_verwirft_waehrend_der_reservierung_abgelaufenen_auftrag() -> Result<(), LaufFehler> {
    let datum = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let frisch = vormittag(datum, 50, 0)?;
    let abgelaufen = vormittag(datum, 50, 1)?;

    let kontrollort = Ort::neu()?;
    let (kontrolljournal, kontrollkonto) =
        reservierungsprobe(&kontrollort, datum, &|| Some(frisch))?;
    assert_eq!(kontrollkonto.sendungen(), 1);
    let ende = ende_der_reservierung(&kontrolljournal)?;
    drop(kontrolljournal);

    let ort = Ort::neu()?;
    let pfad = ort.pfad();
    let uhr = || {
        // Der Vermerk wird nach jeder Buchung bestätigt und ist separat lesbar,
        // während das Journal selbst für Schreib- und Fremdlesezugriffe gesperrt ist.
        let (laenge, _) = Journal::hintergrund_abdruck(&pfad).ok()?;
        Some(if laenge >= ende { abgelaufen } else { frisch })
    };
    let (j, konto) = reservierungsprobe(&ort, datum, &uhr)?;
    assert_eq!(konto.sendungen(), 0);
    let mut auftraege = j.stand().auftraege().iter();
    let auftrag = auftraege.next().ok_or_else(|| halt("Reservierung fehlt"))?;
    assert_eq!(auftrag.zustand, AuftragsZustand::Verworfen);
    assert_eq!(auftrag.versand, None);
    assert!(auftraege.next().is_none());
    assert_eq!(
        depot_journal::verfuegbar(&Grenzen::standard(), j.stand(), TopfId::A),
        Some(Cent(500_000))
    );
    assert_eq!(j.stand().abschluss().map(|a| a.datum), Some(datum));
    Ok(())
}

fn reservierungsprobe(
    ort: &Ort,
    datum: Datum,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Result<(Journal, Papierkonto), LaufFehler> {
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    belege_morgenkurse(&mut j, datum, [&sap, &alv], vormittag(datum, 30, 0)?)?;
    let start = start()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut dachs = kaeufer(datum, BeraterId::Dachs, &sap);
    let mut maus = kaeufer(datum, BeraterId::Maus, &alv);
    maus.antworten.clear();
    let mut b = Beteiligte {
        dachs: &mut dachs,
        maus: &mut maus,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    crate::papiertag::papiertag_mit_uhr(&mut j, datum, &universum, &start, &mut b, Some(uhr))?;
    Ok((j, konto))
}

#[test]
fn regulaerer_papiertag_fuehrt_modellreserve_bis_zum_verkaufsabgleich() -> Result<(), LaufFehler> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    let datum = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let abruf = vormittag(datum, 30, 0)?;
    let versandzeit = vormittag(datum, 50, 0)?;
    belege_morgenkurse(&mut j, datum, [&sap, &alv], abruf)?;
    let start = start()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut dachs = kaeufer(datum, BeraterId::Dachs, &sap);
    dachs
        .antworten
        .get_mut(&datum)
        .and_then(|a| a.vorschlag.as_mut())
        .ok_or_else(|| halt("Kaufvorschlag"))?
        .stopp_bp
        .insert(sap.clone(), 500);
    let mut maus = kaeufer(datum, BeraterId::Maus, &alv);
    maus.antworten.clear();
    let mut b = Beteiligte {
        dachs: &mut dachs,
        maus: &mut maus,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    let modelltag = |j: &mut Journal, tag, b: &mut Beteiligte<'_, '_, '_>| {
        let jetzt = vormittag(tag, 50, 0)?;
        crate::papiertag::papiertag_mit_modellreserve(j, tag, &universum, &start, b, &|| {
            Some(jetzt)
        })
    };
    modelltag(&mut j, datum, &mut b)?;
    let [kauf] = j.stand().auftraege() else {
        return Err(halt("Genau ein Kauf"));
    };
    let nr = kauf.beleg.nr;
    let volumen = kauf
        .beleg
        .limit
        .mal_stueck(kauf.beleg.stueck)
        .ok_or_else(|| halt("Kaufvolumen"))?;
    let betrag = Grenzen::standard()
        .gebuehren()
        .fuer(volumen)
        .ok_or_else(|| halt("Modellreserve"))?;
    assert_eq!(j.stand().ausstiegsreserve(nr), Some(betrag));
    drop(j);
    let mut j = ort.journal()?;
    assert_eq!(j.stand().ausstiegsreserve(nr), Some(betrag));

    let mut dachs = Stumm;
    let mut maus = Stumm;
    b.dachs = &mut dachs;
    b.maus = &mut maus;
    let dienstag = datum.plus_tage(1).ok_or_else(|| halt("Dienstag"))?;
    let mittwoch = datum.plus_tage(2).ok_or_else(|| halt("Mittwoch"))?;
    let donnerstag = datum.plus_tage(3).ok_or_else(|| halt("Donnerstag"))?;
    belege_morgenkurse(&mut j, dienstag, [&sap, &alv], vormittag(dienstag, 30, 0)?)?;
    modelltag(&mut j, dienstag, &mut b)?;
    assert_eq!(j.stand().stoppkurs(TopfId::A, &sap), Some(Cent(9_505)));
    assert_eq!(j.stand().ausstiegsreserve(nr), Some(betrag));

    let abruf = vormittag(mittwoch, 30, 0)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &sap, 9_400)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &alv, 10_000)?;
    modelltag(&mut j, mittwoch, &mut b)?;
    let verkauf = j
        .stand()
        .offene_auftraege()
        .find(|a| a.beleg.anlass == Anlass::Stopp)
        .ok_or_else(|| halt("Schutz-Stopp fehlt"))?
        .beleg
        .nr;
    assert_eq!(j.stand().ausstiegsreserve(nr), Some(betrag));

    let abruf = vormittag(donnerstag, 30, 0)?;
    belege_schlusskurs(&mut j, mittwoch, abruf, &sap, 9_400)?;
    belege_schlusskurs(&mut j, mittwoch, abruf, &alv, 10_000)?;
    modelltag(&mut j, donnerstag, &mut b)?;
    assert_eq!(konto.sendungen(), 2);
    assert_eq!(j.stand().ausstiegsreserve(nr), Some(Cent::NULL));
    let abgleich = format!("{verkauf};{nr}");
    assert!(
        j.eintraege()
            .iter()
            .any(|(art, text)| *art == Art::Ausstiegsabgleich && text == &abgleich)
    );
    drop(j);
    assert_eq!(
        ort.journal()?.stand().ausstiegsreserve(nr),
        Some(Cent::NULL)
    );

    let kontrolle = Ort::neu()?;
    let (journal, _) = reservierungsprobe(&kontrolle, datum, &|| Some(versandzeit))?;
    assert!(journal.stand().auftrag(nr).is_some());
    assert_eq!(journal.stand().ausstiegsreserve(nr), None);
    Ok(())
}

#[test]
fn notbremsverkauf_meldet_gebuehrenueberschreitung_einmal() -> Result<(), LaufFehler> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, _, _) = werte()?;
    let tag = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let zeit = vormittag(tag, 30, 0)?;
    let kurs = Kurs::neu(Cent(10_000), "EUR", tag, zeit, Herkunft::Simulation)
        .map_err(|e| halt(format!("Kurs: {e:?}")))?;
    let kurse =
        Kurse::neu(zeit, vec![(sap.clone(), kurs)]).map_err(|e| halt(format!("Kurse: {e:?}")))?;
    let mut topf =
        Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| halt(format!("Start A: {e:?}")))?;
    j.setze_topf(&topf).map_err(journal)?;
    topf.setze_bestand(sap, 820);
    let mut konto =
        Papierkonto::eroeffne(std::slice::from_ref(&topf)).ok_or_else(|| halt("Papierkonto"))?;
    j.setze_topf(&topf).map_err(journal)?;
    j.beginne_abrechnung(tag).map_err(journal)?;
    konto.rechne_ab(tag);
    let grenzen = Grenzen::standard();
    let auftraege = notbremse_auftraege(&grenzen, &topf, &kurse, &mut j.kennungsvergabe())
        .ok_or_else(|| halt("Notbremsverkauf"))?;
    let [auftrag] = auftraege.as_slice() else {
        return Err(halt("Genau ein Notbremsverkauf"));
    };
    j.reserviere_papiermodell_auftrag(&grenzen, TopfId::A, auftrag)
        .map_err(journal)?;
    j.melde(auftrag.auftrag().kennung.nr(), &Meldung::Gesendet)
        .map_err(journal)?;
    assert_eq!(konto.sende(auftrag), Sendeantwort::Angenommen);
    konto.markt(&kurse);

    for _ in 0..2 {
        assert!(
            gleiche_papierkonto_ab(&mut j, tag, &konto, Modellreserve::Belegen, &|| Some(zeit))?
                .is_empty()
        );
    }
    let meldungen: Vec<_> = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer == HANDELSBUDGET)
        .collect();
    assert_eq!(meldungen.len(), 2);
    assert!(meldungen.iter().all(|(datum, _, _)| *datum == tag));
    assert!(
        meldungen
            .iter()
            .any(|(_, _, meldung)| meldung.contains("4123 Cent über der Ausstiegsreserve"))
    );
    assert!(meldungen.iter().any(|(_, _, meldung)| {
        meldung == "Topf A: Gebührenbudget 2026 um 123 Cent überschritten. Freiwillige Aufträge sind für 2026 gesperrt."
    }));
    Ok(())
}

#[test]
fn befund_2_w4_ohne_frischkurs_halt_statt_altlimit() -> Result<(), LaufFehler> {
    schutzprobe(Schutzfall::Abgelaufen, &[])?;
    schutzprobe(Schutzfall::Abgelaufen, &[Some(1_201)])
}

#[test]
fn befund_2_w4_neuer_kurs_am_hoechstalter_genau_ein_versand() -> Result<(), LaufFehler> {
    schutzprobe(Schutzfall::Abgelaufen, &[Some(1_200)])
}

#[test]
fn befund_2_w4_ursprungskurs_an_der_grenze_ohne_zusatzabruf() -> Result<(), LaufFehler> {
    schutzprobe(Schutzfall::Frisch, &[])
}

#[test]
fn befund_2_w4_erst_nach_halt_verfuegbarer_kurs_loest_keinen_versand_aus() -> Result<(), LaufFehler>
{
    schutzprobe(Schutzfall::Abgelaufen, &[None, Some(900)])
}

#[test]
fn befund_2_w4_abbruch_vor_nachfrage_wiederholt_nur_die_leseanfrage() -> Result<(), LaufFehler> {
    schutzprobe(Schutzfall::Unterbrochen, &[None, Some(900)])
}

#[test]
fn befund_2_w4_gleiches_limit_braucht_trotzdem_einen_neuen_beleg() -> Result<(), LaufFehler> {
    schutzprobe(Schutzfall::GleichesLimit, &[Some(1_200)])?;
    schutzprobe(Schutzfall::NaechsterCent, &[Some(1_200)])
}

#[test]
fn befund_2_w4_tick_veraltet_nach_reservierung() -> Result<(), LaufFehler> {
    let ende = schutzlauf(Schutzfall::Abgelaufen, &[Some(1_200)])?
        .ok_or_else(|| halt("Referenzauftrag fehlt"))?;
    schutzprobe(
        Schutzfall::NachReservierung(ende),
        &[Some(1_200), Some(1_201)],
    )
}

#[derive(Clone, Copy)]
enum Schutzfall {
    Frisch,
    Abgelaufen,
    Unterbrochen,
    GleichesLimit,
    NaechsterCent,
    NachReservierung(u64),
}

impl Schutzfall {
    fn preis(self) -> Preis {
        Preis::aus_fein(match self {
            Self::GleichesLimit => 93_999_000,
            Self::NaechsterCent => 94_001_000,
            _ => 93_005_000,
        })
    }

    fn erwartet(self) -> Cent {
        match self {
            Self::Frisch | Self::GleichesLimit => Cent(9_306),
            Self::NaechsterCent => Cent(9_307),
            _ => Cent(9_208),
        }
    }
}

fn snapshot(
    preis: Preis,
    sap: &Isin,
    mittwoch: Datum,
    abgelaufen: Zeitpunkt,
    alter: Option<i64>,
) -> Result<Option<KursBeleg>, LaufFehler> {
    alter
        .map(|s| {
            let tick = abgelaufen
                .sekunden()
                .checked_sub(s)
                .and_then(Zeitpunkt::aus_sekunden)
                .ok_or_else(|| halt("Tickzeit"))?;
            let kurs = Kurs::exakt(preis, "EUR", mittwoch, tick, Herkunft::Broker)
                .map_err(|e| halt(format!("{e:?}")))?;
            KursBeleg::neu(
                "ibkr-verzoegert",
                abgelaufen,
                format!("68 {} 88 {tick}", preis.cent_text()).as_bytes(),
                sap.clone(),
                kurs,
            )
            .map_err(halt)
        })
        .transpose()
}

fn testkurse(
    fall: Schutzfall,
    sap: &Isin,
    tag: Datum,
    versand: Zeitpunkt,
    spaeter: Zeitpunkt,
    alter: &[Option<i64>],
) -> Result<std::vec::IntoIter<Option<KursBeleg>>, LaufFehler> {
    let veraltet = matches!(fall, Schutzfall::NachReservierung(_));
    let kurse = alter
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let abruf = if veraltet && i == 1 { spaeter } else { versand };
            snapshot(fall.preis(), sap, tag, abruf, s)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if veraltet {
        let [Some(erst), Some(zweit)] = kurse.as_slice() else {
            return Err(halt("Beide Abrufe müssen belegt sein"));
        };
        // Unveränderter Tick 88 trotz neuem Abruf. Nur die Uhr rückt um eine Sekunde vor.
        assert_eq!(erst.kurs(), zweit.kurs());
        assert_eq!(erst.roh(), zweit.roh());
        assert_eq!(
            erst.abruf().sekunden_seit(erst.kurs().zeitpunkt()),
            Some(1_200)
        );
        assert_eq!(
            zweit.abruf().sekunden_seit(zweit.kurs().zeitpunkt()),
            Some(1_201)
        );
    }
    Ok(kurse.into_iter())
}

fn pruefe_schutzhalt(
    j: &Journal,
    ort: &Ort,
    sap: &Isin,
    vorher: u64,
    fall: Schutzfall,
) -> Result<(), LaufFehler> {
    assert!(depot_journal::bereichshalt::ist_bereichshalt(&ort.0, &ort.0).map_err(halt)?);
    assert!(!ort.0.join("echt/bereich.halt").exists());
    if matches!(fall, Schutzfall::NachReservierung(_)) {
        let nr = vorher.checked_add(1).ok_or_else(|| halt("Kennung"))?;
        let a = j
            .stand()
            .auftrag(nr)
            .ok_or_else(|| halt("Reservierung fehlt"))?;
        assert_eq!(a.zustand, AuftragsZustand::Verworfen);
        assert_eq!(a.versand, None);
        assert_eq!(a.beleg.limit, fall.erwartet());
        assert_eq!(
            j.stand()
                .kurse()
                .iter()
                .filter(|b| b.quelle() == "ibkr-verzoegert" && b.isin() == sap)
                .count(),
            1
        );
    } else {
        assert_eq!(j.stand().letzte_kennung(), vorher);
    }
    let (freigaben, gruende): (Vec<_>, Vec<_>) = j
        .stand()
        .begruendungen()
        .iter()
        .filter(|(_, wer, _)| wer.starts_with("Schutzkurs"))
        .partition(|(_, _, text)| text.contains("neuer Kursbeleg"));
    assert_eq!(
        freigaben.len(),
        usize::from(matches!(fall, Schutzfall::NachReservierung(_)))
    );
    assert_eq!(gruende.len(), 1, "genau ein Journalgrund je Kursausfall");
    assert!(
        gruende
            .iter()
            .all(|(_, _, s)| s.contains("Schutz ungewiss") && s.contains(sap.als_str()))
    );
    let meldungen = ort
        .0
        .join("postausgang")
        .read_dir()
        .map_err(|e| halt(e.to_string()))?
        .flatten()
        .filter(|p| p.path().extension().is_some_and(|ext| ext == "json"))
        .count();
    assert_eq!(meldungen, 1);
    Ok(())
}

fn pruefe_stopp(
    j: &Journal,
    sap: &Isin,
    versand: Zeitpunkt,
    fall: Schutzfall,
) -> Result<(), LaufFehler> {
    let stopp = j
        .stand()
        .offene_auftraege()
        .find(|a| a.beleg.anlass == Anlass::Stopp)
        .ok_or_else(|| halt("Schutz-Stopp fehlt"))?;
    assert_eq!(stopp.versand, Some(versand));
    assert_eq!(stopp.beleg.limit, fall.erwartet());
    let mut kurse = j
        .stand()
        .kurse()
        .iter()
        .filter(|b| b.quelle() == "ibkr-verzoegert" && b.isin() == sap);
    if !matches!(fall, Schutzfall::Frisch) {
        let beleg = kurse.next().ok_or_else(|| halt("Neuer Kursbeleg fehlt"))?;
        assert_eq!(beleg.kurs().preis(), fall.preis());
        assert_eq!(versand.sekunden_seit(beleg.kurs().zeitpunkt()), Some(1_200));
        assert_eq!(beleg.abruf(), versand);
        assert!(j.stand().begruendungen().iter().any(|(_, wer, s)| {
            wer == "Schutzkurs"
                && s.contains(&format!("Auftrag {} ({sap})", stopp.beleg.nr))
                && s.contains(beleg.roh())
                && s.contains(&format!(
                    "Regelwerk {}",
                    Grenzen::standard().fingerabdruck()
                ))
                && s.contains(&format!(
                    "Verkaufslimit {} Cent um {versand} erneut genehmigt",
                    fall.erwartet().0
                ))
        }));
    }
    assert!(kurse.next().is_none());
    Ok(())
}

fn pruefe_nachfrage(j: &Journal, erholt: bool) {
    assert_eq!(j.stand().seit_abschluss(), 0);
    assert!(depot_journal::schutzkurs::ausstehend(j.stand()).is_none());
    assert_eq!(
        erholt,
        j.stand()
            .beobachtungen()
            .iter()
            .any(|(_, s)| s.contains("Neuer Kurs verfügbar"))
    );
}

fn schutzbestand(
    j: &mut Journal,
    universum: &Universum,
    sap: &Isin,
    alv: &Isin,
    start: &[Topf],
    dienstag: Datum,
) -> Result<Papierkonto, LaufFehler> {
    let montag = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Montag"))?;
    let mut innen = Papierkonto::eroeffne(start).ok_or_else(|| halt("Papierkonto"))?;
    let mut dachs = kaeufer(montag, BeraterId::Dachs, sap);
    dachs
        .antworten
        .get_mut(&montag)
        .and_then(|a| a.vorschlag.as_mut())
        .ok_or_else(|| halt("Kaufvorschlag"))?
        .stopp_bp
        .insert(sap.clone(), 500);
    let mut maus = kaeufer(montag, BeraterId::Maus, alv);
    maus.antworten.clear();
    belege_morgenkurse(j, montag, [sap, alv], vormittag(montag, 30, 0)?)?;
    crate::papiertag(
        j, montag, universum, start, &mut dachs, &mut maus, &mut innen,
    )?;
    belege_morgenkurse(j, dienstag, [sap, alv], vormittag(dienstag, 30, 0)?)?;
    crate::papiertag(
        j, dienstag, universum, start, &mut Stumm, &mut Stumm, &mut innen,
    )?;
    assert_eq!(j.stand().stoppkurs(TopfId::A, sap), Some(Cent(9_505)));

    Ok(innen)
}

fn schutzprobe(fall: Schutzfall, alter: &[Option<i64>]) -> Result<(), LaufFehler> {
    schutzlauf(fall, alter).map(|_| ())
}

fn schutzlauf(fall: Schutzfall, alter: &[Option<i64>]) -> Result<Option<u64>, LaufFehler> {
    let veraltet = !matches!(fall, Schutzfall::Frisch);
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    let dienstag = Datum::neu(2026, 11, 17).ok_or_else(|| halt("Dienstag"))?;
    let mittwoch = Datum::neu(2026, 11, 18).ok_or_else(|| halt("Mittwoch"))?;
    let start = start()?;
    let innen = schutzbestand(&mut j, &universum, &sap, &alv, &start, dienstag)?;
    let abruf = vormittag(mittwoch, 30, 0)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &sap, 9_400)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &alv, 10_000)?;
    let uhr = Cell::new(vormittag(mittwoch, 50, 0)?);
    let versand = vormittag(mittwoch, 50, u8::from(veraltet))?;
    let spaeter = vormittag(mittwoch, 50, 2)?;
    let mut konto = Uhrkonto {
        innen,
        uhr: &uhr,
        nach_versand: None,
        nach_abrechnung: Some(versand),
        versuche: Vec::new(),
        unterbrechen: Cell::new(matches!(fall, Schutzfall::Unterbrochen)),
        snapshots: testkurse(fall, &sap, mittwoch, versand, spaeter, alter)?,
        abrufe: 0,
    };
    let mut b = Beteiligte {
        dachs: &mut Stumm,
        maus: &mut Stumm,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    let versanduhr = || {
        if let Schutzfall::NachReservierung(ende) = fall
            && Journal::hintergrund_abdruck(&ort.pfad()).ok()?.0 >= ende
        {
            return Some(spaeter);
        }
        Some(uhr.get())
    };
    let tag = |j: &mut Journal, b: &mut Beteiligte<'_, '_, '_>| {
        crate::papiertag::papiertag_mit_uhr(j, mittwoch, &universum, &start, b, Some(&versanduhr))
    };
    let vorher = j.stand().letzte_kennung();
    let senden = !veraltet
        || (alter.first() == Some(&Some(1_200))
            && !matches!(fall, Schutzfall::NachReservierung(_)));
    let aus = tag(&mut j, &mut b);
    if senden {
        aus?;
        pruefe_stopp(&j, &sap, versand, fall)?;
    } else {
        assert!(
            matches!(aus, Err(LaufFehler::Halt(ref text)) if text.contains("Schutz ungewiss")),
            "{aus:?}"
        );
        if matches!(fall, Schutzfall::Unterbrochen) {
            assert_eq!(j.stand().seit_abschluss(), 0);
            drop(j);
            j = ort.journal()?;
            assert_eq!(
                depot_journal::schutzkurs::ausstehend(j.stand()),
                Some((mittwoch, sap.clone(), versand))
            );
            schutzkurs::wiederhole(&mut j, b.konto, &|| Some(uhr.get()))?;
        }
        pruefe_schutzhalt(&j, &ort, &sap, vorher, fall)?;
        pruefe_nachfrage(&j, matches!(alter, [None, Some(900)]));
    }
    let ende = senden.then(|| ende_der_reservierung(&j)).transpose()?;
    drop(j);
    let bytes = || std::fs::read(ort.pfad()).map_err(|e| halt(e.to_string()));
    let roh = bytes()?;
    let mut j = ort.journal()?;
    schutzkurs::wiederhole(&mut j, b.konto, &|| Some(uhr.get()))?;
    assert!(
        matches!(tag(&mut j, &mut b)?, crate::papiertag::Ausgang::SchonAbgeschlossen(d) if d == mittwoch)
    );
    drop(j);
    assert_eq!(bytes()?, roh);
    if senden {
        assert_eq!(konto.versuche, [(Anlass::Stopp, versand)]);
        assert_eq!(konto.abrufe, usize::from(veraltet));
    } else {
        assert!(konto.versuche.is_empty());
        assert_eq!(konto.abrufe, 2);
    }
    Ok(ende)
}

fn lernvorschlaege(
    tag: Datum,
    sap: &Isin,
    alv: &Isin,
    kaufen: bool,
    parallel: bool,
) -> Result<(Drehbuch, Drehbuch), LaufFehler> {
    let mut dachs = kaeufer(tag, BeraterId::Dachs, sap);
    let mut maus = kaeufer(tag, BeraterId::Maus, alv);
    if parallel {
        // Zweite Gelegenheit derselben Gruppe zur selben Zeit. Eine zweite
        // Abweichung würde später aus der Gegenprobe herausfallen.
        let zweites_ziel = maus
            .antworten
            .get_mut(&tag)
            .and_then(|a| a.vorschlag.as_mut())
            .ok_or_else(|| halt("Zweites Ziel"))?;
        zweites_ziel
            .begruendung
            .insert(alv.clone(), "[Kursbewegung] Parallel".into());
    } else {
        maus.antworten.clear();
    }
    let v = dachs
        .antworten
        .get_mut(&tag)
        .and_then(|a| a.vorschlag.as_mut())
        .ok_or_else(|| halt("Vorschlag"))?;
    if kaufen {
        v.begruendung.insert(
            sap.clone(),
            "[Kursbewegung] [Ausstieg +800bp 1] Lernprobe".into(),
        );
        v.stopp_bp.insert(sap.clone(), 500);
    } else {
        v.zielgewichte_bp.insert(sap.clone(), 0);
    }
    Ok((dachs, maus))
}

fn pruefe_offene_lernbilanz(j: &Journal, von: Datum, verzicht: Datum) -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::selbstlernen::lernbilanz;
    let bilanz = lernbilanz(j.stand(), von, verzicht).ok_or_else(|| halt("Lernbilanz"))?;
    assert_eq!(bilanz.gegenprobe.bewertet, 12);
    assert!(bilanz.gegenprobe.netto() > Some(Cent::NULL));
    assert_eq!(bilanz.ausgelassen.offen, 1);
    assert_eq!(bilanz.ausgelassen.netto(), None);
    Ok(())
}

fn pruefe_lernbilanz(
    j: &Journal,
    von: Datum,
    verzicht: Datum,
    tag: Datum,
) -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::selbstlernen::lernbilanz;
    let bilanz = lernbilanz(j.stand(), von, tag).ok_or_else(|| halt("Bilanz nach Neustart"))?;
    assert_eq!(bilanz.gegenprobe.bewertet, 12);
    assert_eq!(bilanz.ausgelassen.bewertet, 1);
    assert_eq!(bilanz.ausgelassen.vermieden, Cent::NULL);
    assert!(bilanz.ausgelassen.entgangen > Cent::NULL);
    assert!(bilanz.ausgelassen.netto().is_some_and(|c| c < Cent::NULL));
    pruefe_offene_lernbilanz(j, von, verzicht)?;
    let neu = lernbilanz(j.stand(), verzicht, tag).ok_or_else(|| halt("Ausschnitt"))?;
    assert_eq!(neu.gegenprobe.bewertet, 0);
    assert_eq!(neu.ausgelassen, bilanz.ausgelassen);
    Ok(())
}

/// 8 Lernfenster und 12 vorab protokollierte Gegenproben. Bei unverändertem
/// Kurs verliert jeder Kauf seine Kosten. Ein Kurssprung dreht das Ergebnis.
#[test]
fn papierlernen_wechselt_erst_nach_beleg_und_faellt_zurueck() -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::selbstlernen::BELEG;
    let ort = Ort::neu()?;
    let (sap, alv, universum) = werte()?;
    let start = start()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut j = ort.journal()?;
    let mut tag = Datum::neu(2026, 6, 1).ok_or_else(|| halt("Start"))?;
    let von = tag;
    let mut verzicht = tag;
    for runde in 0..22 {
        for kaufen in [true, false] {
            let abruf = vormittag(tag, 30, 0)?;
            let zeit = vormittag(tag, 45, 0)?;
            if runde == 21 && kaufen {
                let von = depot_kern::Boerse::Xetra
                    .bezugstag(tag)
                    .ok_or_else(|| halt("Bezug"))?;
                belege_schlusskurs(&mut j, von, abruf, &sap, 10_400)?;
                belege_schlusskurs(&mut j, von, abruf, &alv, 10_000)?;
            } else {
                belege_morgenkurse(&mut j, tag, [&sap, &alv], abruf)?;
            }
            let (mut dachs, mut maus) =
                lernvorschlaege(tag, &sap, &alv, kaufen, runde == 20 && kaufen)?;
            let vorher = konto.sendungen();
            let mut b = Beteiligte {
                dachs: &mut dachs,
                maus: &mut maus,
                konto: &mut konto,
                mindesteinsatz_bp: 0,
                anlass_pruefen: false,
            };
            crate::papiertag::papiertag_mit_modellreserve(
                &mut j,
                tag,
                &universum,
                &start,
                &mut b,
                &|| Some(zeit),
            )?;
            let meldungen: Vec<_> = j
                .stand()
                .begruendungen()
                .iter()
                .filter(|(d, wer, _)| *d == tag && wer == BELEG)
                .collect();
            if kaufen {
                let [(_, _, beleg)] = meldungen.as_slice() else {
                    return Err(halt(format!("Runde {runde} am {tag}: {meldungen:?}")));
                };
                let soll = match runde {
                    8..=19 => " Schatten ",
                    20 => " Auslassen ",
                    _ => " Kauf ",
                };
                assert!(beleg.contains(soll), "Runde {runde}: {beleg}");
                let order = j
                    .stand()
                    .auftraege()
                    .iter()
                    .rfind(|a| a.beleg.isin == sap)
                    .ok_or_else(|| halt("Kauf fehlt"))?;
                if runde == 20 {
                    verzicht = tag;
                    pruefe_offene_lernbilanz(&j, von, tag)?;
                    assert_eq!(konto.sendungen(), vorher.saturating_add(1));
                    assert_eq!(order.zustand, AuftragsZustand::Verworfen);
                    assert_eq!(order.versand, None);
                    assert_eq!(j.stand().ausstiegsreserve(order.beleg.nr), Some(Cent::NULL));
                    let praefix = format!("{} ", order.beleg.nr);
                    assert!(!j.stand().begruendungen().iter().any(|(d, wer, text)| {
                        *d == tag
                            && wer == crate::positionskauf::KAUFTHESE
                            && text.starts_with(&praefix)
                    }));
                    let offen: Vec<_> = j
                        .stand()
                        .offene_auftraege()
                        .map(|a| &a.beleg.isin)
                        .collect();
                    assert_eq!(offen, [&alv]);
                } else {
                    assert_eq!(konto.sendungen(), vorher.saturating_add(1));
                }
            } else {
                assert!(meldungen.is_empty());
            }
            if runde == 21 {
                return pruefe_lernbilanz(&j, von, verzicht, tag);
            }
            tag =
                depot_journal::aufloesung::zieltag(&sap, tag, 1).ok_or_else(|| halt("Folgetag"))?;
        }
        if runde == 19 || runde == 20 {
            drop(j);
            j = ort.journal()?;
        }
    }
    Err(halt("Rückfall fehlt"))
}

#[test]
fn papierlernen_braucht_eindeutig_zitierte_quellen() -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::selbstlernen::BELEG;
    let (sap, alv, universum) = werte()?;
    let tag = Datum::neu(2026, 11, 24).ok_or_else(|| halt("Tag"))?;
    let abruf = vormittag(tag, 30, 0)?;
    let entscheidung = vormittag(tag, 45, 0)?;
    for (nummern, erwartet) in [
        (vec![1, 2], Some("Quelle/test-a")),
        (vec![3], Some("Quelle/test-b")),
        (vec![1, 3], None),
        (vec![1, 4], None),
    ] {
        let ort = Ort::neu()?;
        let mut j = ort.journal()?;
        belege_morgenkurse(&mut j, tag, [&sap, &alv], abruf)?;
        for (quelle, text) in [
            ("test-a", "SAP A"),
            ("test-a", "SAP B"),
            ("test-b", "SAP C"),
        ] {
            let beleg =
                depot_journal::NachrichtBeleg::neu(quelle, abruf, text.as_bytes(), abruf, text)
                    .map_err(halt)?;
            j.belege_nachricht(&beleg).map_err(journal)?;
        }
        let start = start()?;
        let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
        let (mut dachs, mut maus) = lernvorschlaege(tag, &sap, &alv, true, false)?;
        dachs
            .antworten
            .get_mut(&tag)
            .and_then(|a| a.vorschlag.as_mut())
            .ok_or_else(|| halt("Vorschlag"))?
            .belege
            .insert(sap.clone(), nummern);
        crate::papiertag::papiertag_mit_modellreserve(
            &mut j,
            tag,
            &universum,
            &start,
            &mut Beteiligte {
                dachs: &mut dachs,
                maus: &mut maus,
                konto: &mut konto,
                mindesteinsatz_bp: 0,
                anlass_pruefen: false,
            },
            &|| Some(entscheidung),
        )?;
        let gruppe = j
            .stand()
            .begruendungen()
            .iter()
            .find(|(_, wer, _)| wer == BELEG)
            .and_then(|(_, _, text)| text.split_ascii_whitespace().nth(2));
        assert_eq!(gruppe, erwartet);
        assert_eq!(konto.sendungen(), 1);
    }
    Ok(())
}

#[test]
fn befund_2_a02_abbruch_beim_wiederanlauf_nutzt_die_laufuhr() -> Result<(), LaufFehler> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    let tag = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let abruf = vormittag(tag, 30, 0)?;
    let jetzt = vormittag(tag, 50, 0)?;
    let start = start()?;
    for topf in &start {
        j.setze_topf(topf).map_err(journal)?;
    }
    belege_morgenkurse(&mut j, tag, [&sap, &alv], abruf)?;
    let kurs = Kurs::neu(Cent(10_000), "EUR", tag, abruf, Herkunft::Simulation)
        .map_err(|e| halt(format!("{e:?}")))?;
    let kurse = Kurse::neu(abruf, vec![(sap.clone(), kurs)]).map_err(|e| halt(format!("{e:?}")))?;
    let mut vorschlag = kaeufer(tag, BeraterId::Dachs, &sap)
        .antworten
        .remove(&tag)
        .and_then(|a| a.vorschlag)
        .ok_or_else(|| halt("Kaufvorschlag"))?;
    vorschlag.stopp_bp.insert(sap, 500);
    let grenzen = Grenzen::standard();
    let [topf, _] = &start;
    let entscheidung = depot_regelwerk::entscheide(
        &Eingabe {
            grenzen: &grenzen,
            universum: &universum,
            topf,
            kurse: &kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut j.kennungsvergabe(),
    );
    let [kauf] = entscheidung.kaeufe.as_slice() else {
        return Err(halt("Kauf fehlt"));
    };
    let nr = kauf.auftrag().kennung.nr();
    j.reserviere_papiermodell_auftrag(&grenzen, TopfId::A, kauf)
        .map_err(journal)?;
    for m in [
        Meldung::Gesendet,
        Meldung::Angenommen,
        Meldung::Ausfuehrung(depot_journal::Ausfuehrung {
            stueck: 3,
            kurs: Cent(10_000),
            gebuehr: Cent(100),
            kurszeit: None,
        }),
    ] {
        j.melde(nr, &m).map_err(journal)?;
    }
    drop(j);

    // Nach dem Neustart fehlt die offene Order im Papierkonto.
    let mut j = ort.journal()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut b = Beteiligte {
        dachs: &mut Stumm,
        maus: &mut Stumm,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    let lauf = crate::papiertag::papiertag_mit_modellreserve(
        &mut j,
        tag,
        &universum,
        &start,
        &mut b,
        &|| Some(jetzt),
    );
    assert!(
        matches!(lauf, Err(LaufFehler::Halt(ref text)) if text.contains("OrderFehlt")),
        "{lauf:?}"
    );
    assert_eq!(konto.sendungen(), 0);
    drop(j);
    let j = ort.journal()?;
    assert_eq!(
        j.stand().beobachtungen().last(),
        Some(&(tag, format!("R35 {nr} {jetzt} {jetzt} 3 ungewiss")))
    );
    Ok(())
}

struct MitAbrechnung(Drehbuch, Option<depot_journal::KiAbrechnung>);

impl crate::Berater for MitAbrechnung {
    fn quellenvoten(&mut self) -> crate::kandidatenschatten::quellengewinn::votum::Voten {
        use crate::kandidatenschatten::quellengewinn::votum::Wahl;
        self.0
            .antworten
            .values()
            .filter_map(|a| a.vorschlag.as_ref())
            .flat_map(|v| &v.belege)
            .map(|(isin, nummern)| {
                let wahlen = nummern
                    .iter()
                    .copied()
                    .take(2)
                    .zip([Wahl::Bar, Wahl::Gleich])
                    .collect();
                (isin.clone(), wahlen)
            })
            .collect()
    }

    fn vorschlagen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        lage: &crate::Lage<'_>,
    ) -> Antwort {
        self.1 = e.abrechnung(100, 25);
        self.0.vorschlagen(e, lage)
    }

    fn pruefen(
        &mut self,
        e: depot_journal::AufrufErlaubnis,
        lage: &crate::Lage<'_>,
        v: &Vorschlag,
    ) -> Urteil {
        self.1 = e.abrechnung(100, 25);
        self.0.pruefen(e, lage, v)
    }

    fn abrechnung(&mut self) -> Option<depot_journal::KiAbrechnung> {
        self.1.take()
    }
}

fn pruefe_quellenvergleich(
    stand: &depot_journal::Stand,
    tag: Datum,
    bericht: &crate::kandidatenschatten::quellengewinn::Bericht,
    ertrag: Cent,
) -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::quellengewinn::vergleich;
    let v = vergleich::am(stand, tag, bericht).ok_or_else(|| halt("Vergleich fehlt"))?;
    let a = v
        .quellen
        .get("test-a")
        .and_then(|zeile| zeile.last())
        .ok_or_else(|| halt("A"))?;
    let b = v
        .quellen
        .get("test-b")
        .and_then(|zeile| zeile.last())
        .ok_or_else(|| halt("B"))?;
    // Drei Zitate, ein Kauf. B ist der erste Beleg, ohne B hätte die KI
    // ausdrücklich verzichtet. Ohne A hätte sie dasselbe gekauft.
    assert!(v.referenz.iter().all(|p| p.faelle == 1));
    assert_eq!(a.regel.beitrag(), Some(Cent::NULL));
    assert_eq!(b.regel.beitrag(), Some(Cent::NULL));
    assert_eq!(a.vorab.beitrag(), Some(Cent::NULL), "{v:?}");
    assert_eq!(b.vorab.beitrag(), Some(ertrag));
    assert!(b.vorab.ohne < Cent::NULL);
    assert_eq!(b.vorab.mit, a.regel.mit);
    Ok(())
}

#[test]
fn quellengewinn_vom_originalbeleg_bis_zum_neustart() -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::quellengewinn;
    let ort = Ort::neu()?;
    let (sap, alv, universum) = werte()?;
    let start = start()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut j = ort.journal()?;
    let von = Datum::neu(2026, 6, 1).ok_or_else(|| halt("Start"))?;
    let mut tag = von;
    for i in 0..5 {
        let abruf = vormittag(tag, 30, 0)?;
        let zeit = vormittag(tag, 45, 0)?;
        belege_morgenkurse(&mut j, tag, [&sap, &alv], abruf)?;
        let (mut dachs, maus) = lernvorschlaege(tag, &sap, &alv, i == 0, false)?;
        if i == 0 {
            for (q, text) in [
                ("test-a", "SAP meldet Gewinn"),
                ("test-a", "SAP meldet Umsatz"),
                ("test-b", "SAP hebt Prognose"),
            ] {
                let beleg =
                    depot_journal::NachrichtBeleg::neu(q, abruf, text.as_bytes(), abruf, text)
                        .map_err(halt)?;
                j.belege_nachricht(&beleg).map_err(journal)?;
            }
            dachs
                .antworten
                .get_mut(&tag)
                .and_then(|a| a.vorschlag.as_mut())
                .ok_or_else(|| halt("Vorschlag"))?
                .belege
                .insert(sap.clone(), vec![1, 2, 3]);
        }
        crate::papiertag::papiertag_mit_modellreserve(
            &mut j,
            tag,
            &universum,
            &start,
            &mut Beteiligte {
                dachs: &mut MitAbrechnung(dachs, None),
                maus: &mut MitAbrechnung(maus, None),
                konto: &mut konto,
                mindesteinsatz_bp: 0,
                anlass_pruefen: false,
            },
            &|| Some(zeit),
        )?;
        let bericht = quellengewinn::am(j.stand(), tag).ok_or_else(|| halt("Quellenbilanz"))?;
        if i == 0 {
            assert_eq!(bericht.quellen.len(), 2);
            assert!(bericht.quellen.values().all(|b| b.gesamt.faelle == 0));
        } else if i == 4 {
            drop(j);
            j = ort.journal()?;
            assert_eq!(quellengewinn::am(j.stand(), tag), Some(bericht));
            let stand = j.stand();
            let damals = quellengewinn::am(stand, von).ok_or_else(|| halt("Alter Rang"))?;
            assert!(damals.quellen.values().all(|b| b.gesamt.faelle == 0));
            let heute = quellengewinn::am(stand, tag).ok_or_else(|| halt("Neuer Rang"))?;
            let a = heute
                .quellen
                .get("test-a")
                .ok_or_else(|| halt("Quelle A"))?;
            let b = heute
                .quellen
                .get("test-b")
                .ok_or_else(|| halt("Quelle B"))?;
            assert_eq!((a.gesamt.faelle, b.gesamt.faelle), (1, 1), "{heute:?}");
            assert_eq!(a.gewicht_bp, 0);
            assert!(a.ki > Cent::NULL);
            let mut bestand = crate::einstand::Einstand::default();
            let mut netto = Cent::NULL;
            for (auftrag, fill) in stand.ausfuehrungsfolge() {
                let gewinn = bestand
                    .buche(auftrag.richtung, fill)
                    .ok_or_else(|| halt("Ausführung"))?;
                netto = netto.checked_add(gewinn).ok_or_else(|| halt("Summe"))?;
            }
            assert_eq!(bestand.stueck, 0);
            assert!(netto < Cent::NULL);
            pruefe_quellenvergleich(stand, tag, &heute, netto)?;
            assert!(
                quellengewinn::vergleich::am(stand, von, &damals)
                    .is_some_and(|p| p.quellen.is_empty())
            );
            assert_eq!(
                a.gesamt.netto.checked_add(b.gesamt.netto),
                netto.checked_sub(a.ki).and_then(|n| n.checked_sub(b.ki))
            );
            assert!(a.gesamt.netto.0.abs_diff(b.gesamt.netto.0) <= 1);
            assert!(a.modell.first().is_some_and(|s| s.faelle == 1));
            return Ok(());
        }
        tag = depot_journal::aufloesung::zieltag(&sap, tag, 1).ok_or_else(|| halt("Folgetag"))?;
    }
    Err(halt("Auswertung fehlt"))
}

/// Ohne Rang kommt A zuerst. Bei unveränderten Kursen bleiben achtmal
/// die Kosten als Verlust. Die nächste echte Papierfrage muss B vorziehen.
#[test]
fn quellengewinn_veraendert_die_belegte_folgende_frage() -> Result<(), LaufFehler> {
    use crate::kandidatenschatten::quellengewinn;
    use crate::papiertag::{nachrichtenbelege_am, nachrichtenbelege_ohne_sec_am};
    let ort = Ort::neu()?;
    let (sap, alv, universum) = werte()?;
    let start = start()?;
    let mut konto = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut j = ort.journal()?;
    let mut tag = Datum::neu(2026, 6, 1).ok_or_else(|| halt("Start"))?;
    for i in 0..=17 {
        let abruf = vormittag(tag, 30, 0)?;
        let zeit = vormittag(tag, 45, 0)?;
        belege_morgenkurse(&mut j, tag, [&sap, &alv], abruf)?;
        let kaufen = i < 16 && i % 2 == 0;
        let (mut dachs, maus) = lernvorschlaege(tag, &sap, &alv, kaufen, false)?;
        if kaufen || i == 17 {
            for (q, text) in [
                ("test-a", "SAP meldet Gewinn"),
                ("test-b", "SAP meldet Umsatz"),
            ] {
                let beleg =
                    depot_journal::NachrichtBeleg::neu(q, abruf, text.as_bytes(), abruf, text)
                        .map_err(halt)?;
                j.belege_nachricht(&beleg).map_err(journal)?;
            }
        }
        if kaufen {
            dachs
                .antworten
                .get_mut(&tag)
                .and_then(|a| a.vorschlag.as_mut())
                .ok_or_else(|| halt("Vorschlag"))?
                .belege
                .insert(sap.clone(), vec![1]);
        }
        crate::papiertag::papiertag_mit_modellreserve(
            &mut j,
            tag,
            &universum,
            &start,
            &mut Beteiligte {
                dachs: &mut MitAbrechnung(dachs, None),
                maus: &mut MitAbrechnung(maus, None),
                konto: &mut konto,
                mindesteinsatz_bp: 0,
                anlass_pruefen: false,
            },
            &|| Some(zeit),
        )?;
        let bericht = quellengewinn::am(j.stand(), tag).ok_or_else(|| halt("Quellenbilanz"))?;
        let a = bericht.quellen.get("test-a").ok_or_else(|| halt("A"))?;
        if i < 16 {
            assert_eq!(a.gewicht_bp, 0);
        } else if i == 17 {
            assert_eq!(a.bloecke, 8, "{bericht:?}");
            assert!(a.gewicht_bp < 0);
            drop(j);
            j = ort.journal()?;
            let stand = j.stand();
            let probe = quellengewinn::vergleich::am(stand, tag, &bericht)
                .ok_or_else(|| halt("Vergleich"))?;
            let a = probe
                .quellen
                .get("test-a")
                .and_then(|z| z.first())
                .ok_or_else(|| halt("Quelle A"))?;
            assert_eq!(a.regel.bar, 8);
            assert_eq!(a.regel, a.vorab);
            assert!(a.regel.beitrag().is_some_and(|betrag| betrag < Cent::NULL));
            assert!(!probe.quellen.contains_key("test-b"));
            let vorher = nachrichtenbelege_ohne_sec_am(stand, tag, zeit);
            let nachher = nachrichtenbelege_am(stand, tag, zeit);
            assert_eq!(vorher.first().map(|n| n.quelle()), Some("test-a"));
            assert_eq!(nachher.first().map(|n| n.quelle()), Some("test-b"));
            let fragen = crate::belegrang::eindeutige_frageliste(stand, tag).map_err(halt)?;
            assert!(
                fragen.first().is_some_and(|s| s.contains("(test-b)")),
                "{fragen:?}"
            );
            return Ok(());
        }
        tag = depot_journal::aufloesung::zieltag(&sap, tag, 1).ok_or_else(|| halt("Folgetag"))?;
    }
    Err(halt("Folgefrage fehlt"))
}
