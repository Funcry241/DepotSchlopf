use std::cell::Cell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::{Art, Konto, KontoOrder, Kontoauszug, KursBeleg};
use depot_kern::{Datum, Instrument, InstrumentArt, Kurs, Preis};
use depot_regelwerk::Anlass;
use sha2::{Digest, Sha256};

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

#[test]
fn papiertag_verwirft_waehrend_der_reservierung_abgelaufenen_auftrag() -> Result<(), LaufFehler> {
    let datum = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Handelstag"))?;
    let frisch = vormittag(datum, 50, 0)?;
    let abgelaufen = vormittag(datum, 50, 1)?;

    let kontrollort = Ort::neu()?;
    let (kontrolljournal, kontrollkonto) =
        reservierungsprobe(&kontrollort, datum, &|| Some(frisch))?;
    assert_eq!(kontrollkonto.sendungen(), 1);
    let eintraege = kontrolljournal.eintraege();
    let auftrag = eintraege
        .iter()
        .position(|(art, _)| *art == Art::Auftrag)
        .ok_or_else(|| halt("Reservierung im Kontrolllauf fehlt"))?;
    let bis_reservierung = eintraege
        .get(..=auftrag)
        .ok_or_else(|| halt("Reservierungsabschnitt im Kontrolllauf fehlt"))?
        .iter()
        .map(|(art, inhalt)| (*art, inhalt.as_str()))
        .collect::<Vec<_>>();
    let ende = u64::try_from(depot_journal::inhalt_fuer(&bis_reservierung).len())
        .map_err(|e| halt(e.to_string()))?;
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
        assert!(gleiche_papierkonto_ab(&mut j, tag, &konto, Modellreserve::Belegen)?.is_empty());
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
fn papiertag_schutzstopp_entspricht_hauptzweig_bei_abgelaufenem_kurs() -> Result<(), LaufFehler> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let (sap, alv, universum) = werte()?;
    let montag = Datum::neu(2026, 11, 16).ok_or_else(|| halt("Montag"))?;
    let dienstag = Datum::neu(2026, 11, 17).ok_or_else(|| halt("Dienstag"))?;
    let mittwoch = Datum::neu(2026, 11, 18).ok_or_else(|| halt("Mittwoch"))?;
    let start = start()?;
    let mut innen = Papierkonto::eroeffne(&start).ok_or_else(|| halt("Papierkonto"))?;
    let mut dachs = kaeufer(montag, BeraterId::Dachs, &sap);
    dachs
        .antworten
        .get_mut(&montag)
        .and_then(|a| a.vorschlag.as_mut())
        .ok_or_else(|| halt("Kaufvorschlag"))?
        .stopp_bp
        .insert(sap.clone(), 500);
    let mut maus = kaeufer(montag, BeraterId::Maus, &alv);
    maus.antworten.clear();
    belege_morgenkurse(&mut j, montag, [&sap, &alv], vormittag(montag, 30, 0)?)?;
    crate::papiertag(
        &mut j, montag, &universum, &start, &mut dachs, &mut maus, &mut innen,
    )?;
    belege_morgenkurse(&mut j, dienstag, [&sap, &alv], vormittag(dienstag, 30, 0)?)?;
    crate::papiertag(
        &mut j, dienstag, &universum, &start, &mut Stumm, &mut Stumm, &mut innen,
    )?;
    assert_eq!(j.stand().stoppkurs(TopfId::A, &sap), Some(Cent(9_505)));

    let abruf = vormittag(mittwoch, 30, 0)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &sap, 9_400)?;
    belege_schlusskurs(&mut j, dienstag, abruf, &alv, 10_000)?;
    let uhr = Cell::new(vormittag(mittwoch, 50, 0)?);
    let abgelaufen = vormittag(mittwoch, 50, 1)?;
    let mut konto = Uhrkonto {
        innen,
        uhr: &uhr,
        nach_versand: None,
        nach_abrechnung: Some(abgelaufen),
        versuche: Vec::new(),
    };
    let mut b = Beteiligte {
        dachs: &mut Stumm,
        maus: &mut Stumm,
        konto: &mut konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    crate::papiertag::papiertag_mit_uhr(
        &mut j,
        mittwoch,
        &universum,
        &start,
        &mut b,
        Some(&|| Some(uhr.get())),
    )?;
    assert_eq!(konto.versuche, [(Anlass::Stopp, abgelaufen)]);
    let stopp = j
        .stand()
        .offene_auftraege()
        .find(|a| a.beleg.anlass == Anlass::Stopp)
        .ok_or_else(|| halt("Schutz-Stopp fehlt"))?;
    assert_eq!(stopp.versand, Some(abgelaufen));
    assert_eq!(stopp.beleg.limit, Cent(9_118));
    // Rohjournal desselben Ablaufs auf main vor der Änderung (fe18637).
    drop(j);
    let roh = std::fs::read(ort.pfad()).map_err(|e| halt(e.to_string()))?;
    assert_eq!(
        format!("{:x}", Sha256::digest(roh)),
        "2ad1f0595809bfcad6326998e08563ce445798cb1dc420b913b5d999dfc7a96d"
    );
    Ok(())
}
