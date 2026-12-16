use super::*;

fn zeit(test: &Testfall, s: i64) -> Result<Zeitpunkt, String> {
    test.zeit
        .sekunden()
        .checked_add(s)
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or("Zeit".into())
}

fn teilkauf(test: &Testfall) -> Result<Fake, String> {
    let mut fake = test.broker();
    let teil = test.ausfuehrung("KAUF.01", 3, 1, Some(Cent(100)))?;
    fake.schicken = Ok(test.antwort(KontoStatus::Offen, vec![teil.clone()])?);
    let mut pilot = test.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut fake, &test.genehmigung, test.zeit))?,
        Z::Teilgefuellt
    );
    fake.abgleichen = Ok(Some(test.antwort(KontoStatus::Storniert, vec![teil])?));
    assert_eq!(vorbedingung(pilot.abgleichen(&mut fake))?, Z::Storniert);
    pruefe_buchung(&pilot, test, Z::Storniert, 3, Cent(100))?;
    Ok(fake)
}

fn verkauf(test: &Testfall) -> Result<GenehmigterAuftrag, String> {
    let pilot = test.oeffnen()?;
    let tag = test.zeit.frankfurt_tag().ok_or("Tag")?;
    let kurs = vorbedingung(Kurs::neu(KURS, "EUR", tag, test.zeit, Herkunft::Simulation))?;
    let isin = test.genehmigung.auftrag().isin.clone();
    let kurse = vorbedingung(Kurse::neu(test.zeit, vec![(isin, kurs)]))?;
    let stand = pilot.stand();
    let topf = stand.toepfe().get(&TopfId::A).ok_or("Topf")?;
    let mut nr = Kennungsvergabe::nach(stand.letzte_kennung());
    let verkaufsauftrag =
        notbremse_auftraege(&Grenzen::standard(), topf, &kurse, &mut nr).ok_or("Verkauf")?;
    match verkaufsauftrag.as_slice() {
        [zeile] => Ok(zeile.clone()),
        _ => Err("Genau ein Verkauf".into()),
    }
}

fn antwort(
    test: &Testfall,
    verkaufsauftrag: &GenehmigterAuftrag,
    verkauft: u64,
    gebuehr: Cent,
) -> Result<Brokerorder, String> {
    let pilot = test.oeffnen()?;
    let zeile = verkaufsauftrag.auftrag();
    let nr = zeile.kennung.nr();
    let id = ID.checked_add(nr).ok_or("Order-ID")?;
    let offset = i64::try_from(nr)
        .ok()
        .and_then(|n| n.checked_mul(10))
        .ok_or("Zeit")?;
    let teil = test.ausfuehrung(&format!("VERKAUF{nr}.01"), verkauft, offset, Some(gebuehr))?;
    let rest = zeile.stueck.checked_sub(verkauft).ok_or("Menge")?;
    let status = if rest == 0 {
        KontoStatus::Gefuellt
    } else {
        KontoStatus::Storniert
    };
    let mut order = Testfall::antwort_fuer(verkaufsauftrag, id, status, vec![teil])?;
    order.angelegt = Some(zeit(test, offset.checked_sub(1).ok_or("Zeit")?)?);
    order.auszug.bestand.clear();
    if rest != 0 {
        order.auszug.bestand.insert(zeile.isin.clone(), rest);
    }
    let topf = pilot.stand().toepfe().get(&TopfId::A).ok_or("Topf")?;
    order.auszug.bargeld = topf
        .bargeld()
        .checked_add(KURS.mal_stueck(verkauft).ok_or("Wert")?)
        .and_then(|b| b.checked_sub(gebuehr))
        .ok_or("Saldo")?;
    Ok(order)
}

fn gleiche_ab(
    test: &Testfall,
    broker: &mut Fake,
    verkaufsauftrag: &GenehmigterAuftrag,
) -> Result<Z, String> {
    vorbedingung(test.oeffnen()?.gleiche_verkaufsabschluss_ab(
        broker,
        verkaufsauftrag,
        zeit(test, 60)?,
    ))
}

#[test]
fn befund_3_p3_teilverkauf_vollverkauf_und_neustart_ohne_doppelbuchung() -> Result<(), String> {
    let test = Testfall::mit_papierkonto()?;
    let mut broker = teilkauf(&test)?;
    let verkaufsauftrag = verkauf(&test)?;
    broker.abgleichen = Ok(Some(antwort(&test, &verkaufsauftrag, 1, Cent(100))?));
    assert_eq!(
        gleiche_ab(&test, &mut broker, &verkaufsauftrag)?,
        Z::Storniert
    );
    let nach_teil = test.journaldateien()?;
    assert_eq!(
        gleiche_ab(&test, &mut broker, &verkaufsauftrag)?,
        Z::Storniert
    );
    assert_eq!(nach_teil, test.journaldateien()?);
    let pilot = test.oeffnen()?;
    assert_eq!(
        pilot.stand().ausstiegsreserve(1),
        Some(LANGFRIST.ordergebuehr_max)
    );
    assert_eq!(pilot.stand().auftrag(2).ok_or("Verkauf")?.gefuellt(), 1);
    drop(pilot);

    let rest = verkauf(&test)?;
    assert_eq!(rest.auftrag().stueck, 2);
    broker.abgleichen = Err(Brokerausfall::KeineAntwort);
    assert!(gleiche_ab(&test, &mut broker, &rest).is_err());
    assert_eq!(test.journaldateien()?, nach_teil);
    let order = antwort(&test, &rest, 2, Cent(75))?;
    broker.abgleichen = Ok(Some(order.clone()));
    assert_eq!(gleiche_ab(&test, &mut broker, &rest)?, Z::Gefuellt);
    let fertig = test.journaldateien()?;
    assert_eq!(gleiche_ab(&test, &mut broker, &rest)?, Z::Gefuellt);
    let mut korrektur = order;
    korrektur.broker_id = 50;
    broker.abgleichen = Ok(Some(korrektur));
    assert!(gleiche_ab(&test, &mut broker, &rest).is_err());
    assert_eq!(fertig, test.journaldateien()?);
    let pilot = test.oeffnen()?;
    let stand = pilot.stand();
    let topf = stand.toepfe().get(&TopfId::A).ok_or("Topf")?;
    assert_eq!(topf.stueck(&rest.auftrag().isin), 0);
    assert_eq!(topf.bargeld(), Cent(99_725));
    assert_eq!(stand.ausstiegsreserve(1), Some(Cent::NULL));
    assert_eq!(stand.offene_auftraege().count(), 0);
    assert_eq!(stand.auftrag(3).ok_or("Verkauf")?.ausfuehrungen.len(), 1);
    assert_eq!((broker.sendungen, broker.stornos), (1, 0));
    Ok(())
}

#[test]
fn befund_3_p3_unpassende_belege_lassen_reserve_und_journal_unveraendert() -> Result<(), String> {
    let test = Testfall::mit_papierkonto()?;
    let mut broker = teilkauf(&test)?;
    let verkaufsauftrag = verkauf(&test)?;
    let vorher = test.journaldateien()?;
    for fall in 0..18 {
        let mut order = antwort(&test, &verkaufsauftrag, 3, Cent(100))?;
        let zeile = order.ausfuehrungen.first_mut().ok_or("Ausführung")?;
        match fall {
            0 => order.konto = "DU99999".into(),
            1 => order.kontrakt = 99,
            2 => order.referenz = broker.referenz.clone(),
            3 => order.broker_id = ID,
            4 => order.angelegt = None,
            5 => order.richtung = depot_regelwerk::Richtung::Kauf,
            6 => order.stueck = 4,
            7 => order.limit = Cent(1),
            8 => order.auszug.bargeld = Cent(100_000),
            9 => {
                order
                    .auszug
                    .bestand
                    .insert(verkaufsauftrag.auftrag().isin.clone(), 1);
            }
            10 => order.ausfuehrungen.clear(),
            11 => zeile.gebuehr = None,
            12 => zeile.id = "KAUF.01".into(),
            13 => zeile.id = "KAUF.02".into(),
            14 => zeile.zeit = zeit(&test, 61)?,
            15 => order.korrektur = true,
            16 => order.zustand = KontoStatus::Offen,
            _ => order.ausfuehrungen.extend(order.ausfuehrungen.clone()),
        }
        broker.abgleichen = Ok(Some(order));
        assert!(
            gleiche_ab(&test, &mut broker, &verkaufsauftrag).is_err(),
            "Fall {fall}"
        );
        assert_eq!(vorher, test.journaldateien()?, "Fall {fall}");
        assert_eq!(
            test.oeffnen()?.stand().ausstiegsreserve(1),
            Some(LANGFRIST.ordergebuehr_max)
        );
    }
    assert_eq!((broker.sendungen, broker.stornos), (1, 0));
    Ok(())
}

#[test]
fn befund_3_p3_ausstieg_nach_ausgefuehrter_stornoprobe_hebt_halt_nicht_auf() -> Result<(), String> {
    let test = Testfall::mit_papierkonto()?;
    let mut broker = test.broker();
    let teil = test.ausfuehrung("P3.01", 1, 1, Some(Cent(100)))?;
    broker.stelle_storno_bereit(
        &test.genehmigung,
        Ok(Some(test.antwort(KontoStatus::Storniert, vec![teil])?)),
    )?;
    assert!(matches!(
        test.oeffnen()?
            .starte_stornoprobe(&mut broker, &test.genehmigung, test.zeit),
        Err(Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt))
    ));
    let verkaufsauftrag = verkauf(&test)?;
    broker.abgleichen = Ok(Some(antwort(&test, &verkaufsauftrag, 1, Cent(50))?));
    assert_eq!(
        gleiche_ab(&test, &mut broker, &verkaufsauftrag)?,
        Z::Gefuellt
    );
    let pilot = test.oeffnen()?;
    assert_eq!(pilot.stand().ausstiegsreserve(1), Some(Cent::NULL));
    assert_eq!(
        pilot.stand().ibkr_praxisproben(KONTO).0,
        Praxisprobe::StornoAusgefuehrt
    );
    assert!(pilot.stand().pilotauftragskennung(KONTO).is_err());
    assert_eq!((broker.sendungen, broker.stornos), (1, 1));
    Ok(())
}

#[test]
fn befund_3_p3_gefuellter_kauf_mehrkosten_erst_im_verkaufsjahr() -> Result<(), String> {
    let test = Testfall::mit_papierkonto()?;
    let mut broker = test.broker();
    let menge = test.genehmigung.auftrag().stueck;
    let voll = test.ausfuehrung("KAUF.01", menge, 1, Some(Cent(75)))?;
    broker.schicken = Ok(test.antwort(KontoStatus::Gefuellt, vec![voll])?);
    let mut pilot = test.oeffnen()?;
    assert_eq!(
        vorbedingung(pilot.starten(&mut broker, &test.genehmigung, test.zeit))?,
        Z::Gefuellt
    );
    let reserve = LANGFRIST.ordergebuehr_max;
    assert_eq!(pilot.stand().ausstiegsreserve(1), Some(reserve));
    assert!(pilot.stand().offene_auftraege().next().is_none());
    let alt = test.zeit.frankfurt_tag().ok_or("Tag")?;
    let neu = Datum::neu(2027, 1, 5).ok_or("Folgejahr")?;
    let vorher = |p: &Papierpilot, d| p.stand().handelsbudget_rest(TopfId::A, d);
    let budget = vorher(&pilot, alt);
    let folgebudget = vorher(&pilot, neu);
    drop(pilot);

    let verkaufsauftrag = verkauf(&test)?;
    broker.abgleichen = Ok(Some(antwort(&test, &verkaufsauftrag, 1, reserve)?));
    assert_eq!(
        gleiche_ab(&test, &mut broker, &verkaufsauftrag)?,
        Z::Storniert
    );
    assert_eq!(test.oeffnen()?.stand().ausstiegsreserve(1), Some(reserve));
    let rest = verkauf(&test)?;
    let mut order = antwort(&test, &rest, rest.auftrag().stueck, Cent(75))?;
    order.angelegt = Zeitpunkt::frankfurt(neu, 11, 0, 0);
    order.ausfuehrungen.first_mut().ok_or("Ausführung")?.zeit =
        Zeitpunkt::frankfurt(neu, 11, 0, 1).ok_or("Zeit")?;
    broker.abgleichen = Ok(Some(order));
    let jetzt = Zeitpunkt::frankfurt(neu, 11, 0, 2).ok_or("Abruf")?;
    for _ in 0..2 {
        let mut p = test.oeffnen()?;
        assert_eq!(
            vorbedingung(p.gleiche_verkaufsabschluss_ab(&mut broker, &rest, jetzt))?,
            Z::Gefuellt
        );
        assert_eq!(p.stand().ausstiegsreserve(1), Some(Cent::NULL));
        assert_eq!(vorher(&p, alt), budget);
        assert_eq!(Some(vorher(&p, neu)), folgebudget.checked_sub(75));
        assert_eq!(p.stand().ausstiegsmehrkosten(3), 75);
    }
    assert_eq!((broker.sendungen, broker.stornos), (1, 0));
    Ok(())
}
