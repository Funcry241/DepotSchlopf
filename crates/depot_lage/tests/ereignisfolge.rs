use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use depot_journal::{Journal, KursBeleg, NachrichtBeleg, TerminBeleg};
use depot_kern::{Betroffen, Datum, Herkunft, Isin, Kurs, Preis, Termin, Verlaesslichkeit};
use depot_kern::{Zeitbezug, Zeitpunkt, liste, termin};
use depot_lage::ereignisfolge::{
    Abnormal, Bericht, BetaQuelle, DimsonStatus, Ereignisart, Ergebnis, Folge, Folgezeile, tabelle,
};

const NVDA: &str = "US67066G1040";
const SAP: &str = "DE0007164600";
const EUNL: &str = "IE00B4L5Y983";
const TAGESSCHAU: &str = "tagesschau";

type Test<T = ()> = Result<T, String>;

struct Ort(PathBuf);

impl Ort {
    fn neu() -> Test<Self> {
        static NUMMER: AtomicUsize = AtomicUsize::new(0);
        let nr = NUMMER.fetch_add(1, Ordering::Relaxed);
        let ordner = std::env::temp_dir().join(format!(
            "depot-lage-ereignisfolge-{}-{nr}",
            std::process::id()
        ));
        std::fs::create_dir(&ordner).map_err(|e| e.to_string())?;
        let ort = Self(ordner);
        Journal::einrichten(&ort.0.join("journal.txt")).map_err(|e| format!("{e:?}"))?;
        Ok(ort)
    }

    fn journal(&self) -> Test<Journal> {
        Journal::oeffnen(&self.0.join("journal.txt")).map_err(|e| format!("{e:?}"))
    }
}

impl Drop for Ort {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn datum(text: &str) -> Test<Datum> {
    Datum::lies(text).ok_or_else(|| format!("Testdatum {text}"))
}

fn zeit(text: &str) -> Test<Zeitpunkt> {
    Zeitpunkt::lies(text).ok_or_else(|| format!("Testzeitpunkt {text}"))
}

fn isin(text: &str) -> Test<Isin> {
    Isin::neu(text).map_err(|e| format!("{e:?}"))
}

fn schluss(kennung: &str, tag: Datum) -> Test<Zeitpunkt> {
    liste::boerse_von(&isin(kennung)?)
        .filter(|boerse| boerse.handelstag(tag))
        .and_then(|boerse| boerse.schluss(tag))
        .ok_or_else(|| format!("Börsenschluss {kennung} am {tag}"))
}

fn sekunde_danach(vorher: Zeitpunkt) -> Test<Zeitpunkt> {
    vorher
        .sekunden()
        .checked_add(1)
        .and_then(Zeitpunkt::aus_sekunden)
        .ok_or_else(|| "Abrufzeit".into())
}

fn kursbeleg(
    journal: &mut Journal,
    kennung: &str,
    tag: Datum,
    preis: &str,
    kurszeit: Zeitpunkt,
    abruf: Zeitpunkt,
    herkunft: Herkunft,
) -> Test {
    let preis = Preis::lies_euro(preis).ok_or("Testpreis")?;
    let kurs = Kurs::exakt(preis, "EUR", tag, kurszeit, herkunft).map_err(|e| format!("{e:?}"))?;
    let isin = isin(kennung)?;
    let quelle = if liste::boerse_von(&isin) == Some(depot_kern::Boerse::Nyse) {
        liste::QUELLE_US
    } else {
        liste::QUELLE
    };
    let beleg = KursBeleg::neu(quelle, abruf, b"Testkursantwort", isin, kurs)?;
    journal.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))
}

fn kurs(journal: &mut Journal, kennung: &str, tag: &str, preis: &str) -> Test {
    let tag = datum(tag)?;
    let kurszeit = schluss(kennung, tag)?;
    kursbeleg(
        journal,
        kennung,
        tag,
        preis,
        kurszeit,
        sekunde_danach(kurszeit)?,
        Herkunft::Quelle,
    )
}

fn meldung(
    journal: &mut Journal,
    quelle: &str,
    veroeffentlicht: &str,
    abruf: &str,
    text: &str,
) -> Test {
    let beleg = NachrichtBeleg::neu(
        quelle,
        zeit(abruf)?,
        text.as_bytes(),
        zeit(veroeffentlicht)?,
        text,
    )?;
    assert!(
        journal
            .belege_nachricht(&beleg)
            .map_err(|e| format!("{e:?}"))?,
        "{text}"
    );
    Ok(())
}

fn terminbeleg(
    journal: &mut Journal,
    quelle: &str,
    kennung: &str,
    titel: &str,
    ereignis: Zeitbezug,
    wert: &str,
    abruf: &str,
) -> Test {
    let termin = Termin::neu(
        kennung,
        titel,
        ereignis,
        vec![Betroffen::Wert(isin(wert)?)],
        Verlaesslichkeit::Angekuendigt,
    )
    .map_err(|e| format!("{e:?}"))?;
    let beleg = TerminBeleg::neu(
        quelle,
        Herkunft::Quelle,
        zeit(abruf)?,
        titel.as_bytes(),
        termin,
    )?;
    journal
        .belege_termin(&beleg)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

fn bericht(journal: &Journal, jetzt: &str) -> Test<Bericht> {
    Ok(tabelle(
        journal.stand(),
        &liste::beobachtungsliste()?,
        zeit(jetzt)?,
    ))
}

fn folge(zeile: &Folgezeile, handelstage: u8) -> Test<&Folge> {
    zeile
        .folgen
        .iter()
        .find(|f| f.handelstage == handelstage)
        .ok_or_else(|| format!("Horizont {handelstage}"))
}

fn eine_zeile(bericht: &Bericht) -> Test<&Folgezeile> {
    assert_eq!(bericht.zeilen.len(), 1);
    bericht.zeilen.first().ok_or_else(|| "Ergebniszeile".into())
}

fn ueberschuss(folge: &Folge) -> Test<i64> {
    match &folge.ergebnis {
        Ergebnis::Aufgeloest(messung) => Ok(messung.ueberschuss_bp),
        _ => Err(format!(
            "Horizont {} ist nicht aufgelöst",
            folge.handelstage
        )),
    }
}

#[test]
fn nach_xetra_schluss_hat_nvidia_eigene_sitzungen_und_euro_renditen() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    kurs(&mut journal, NVDA, "2026-11-24", "80")?;
    kurs(&mut journal, EUNL, "2026-11-25", "100")?;
    meldung(
        &mut journal,
        "finanznachrichten-adhoc",
        "2026-11-25T18:00:00Z",
        "2026-11-25T18:00:00Z",
        "NVIDIA: Meldung aus dem Unternehmen",
    )?;
    let datum_vor_schluss = datum("2026-11-25")?;
    let intraday = zeit("2026-11-25T19:00:00Z")?;
    kursbeleg(
        &mut journal,
        NVDA,
        datum_vor_schluss,
        "999",
        intraday,
        sekunde_danach(intraday)?,
        Herkunft::Quelle,
    )?;
    kurs(&mut journal, NVDA, "2026-11-25", "100")?;
    kurs(&mut journal, EUNL, "2026-11-26", "120")?;
    kurs(&mut journal, EUNL, "2026-11-27", "126")?;
    kurs(&mut journal, NVDA, "2026-11-27", "110")?;
    kurs(&mut journal, EUNL, "2026-12-03", "121.20")?;
    kurs(&mut journal, NVDA, "2026-12-03", "95")?;
    kurs(&mut journal, NVDA, "2026-12-24", "130")?;

    let stichtag = "2026-12-24T20:00:00Z";
    let frueh = bericht(&journal, stichtag)?;
    let z = eine_zeile(&frueh)?;
    assert_eq!(z.art, Ereignisart::AdHoc);
    let tage: Vec<_> = z.folgen.iter().map(|f| f.handelstage).collect();
    assert_eq!(tage, (0..=20).collect::<Vec<_>>());
    let sofort = folge(z, 0)?;
    assert_eq!(
        (sofort.wert.von, sofort.wert.bis),
        (datum("2026-11-24")?, datum("2026-11-25")?)
    );
    assert_eq!(
        (sofort.eunl.von, sofort.eunl.bis),
        (datum("2026-11-25")?, datum("2026-11-26")?)
    );
    assert_eq!(ueberschuss(sofort)?, 500);
    assert_eq!(folge(z, 1)?.wert.bis, datum("2026-11-27")?);
    assert_eq!(ueberschuss(folge(z, 1)?)?, 500);
    assert_eq!(folge(z, 5)?.wert.bis, datum("2026-12-03")?);
    assert_eq!(ueberschuss(folge(z, 5)?)?, -600);
    let spaet = folge(z, 20)?;
    assert_eq!(spaet.wert.bis, datum("2026-12-24")?);
    assert_eq!(spaet.eunl.bis, datum("2026-12-28")?);
    assert!(matches!(spaet.ergebnis, Ergebnis::Ausstehend));

    kurs(&mut journal, EUNL, "2026-12-28", "132")?;
    let jetzt = "2026-12-29T20:00:00Z";
    let bis_heute = bericht(&journal, jetzt)?;
    let z = eine_zeile(&bis_heute)?;
    assert_eq!(ueberschuss(folge(z, 20)?)?, 2_000);
    assert!(z.vorfenster.paare < 40);
    assert_eq!(z.vorfenster.beta_millionstel, None);
    assert_eq!(z.vorfenster.sigma_millionstel, None);
    assert_eq!(z.vorfenster.beta_quelle, BetaQuelle::Einfach);
    assert_eq!(
        z.vorfenster.dimson_status,
        Some(DimsonStatus::ZuWenigTripel)
    );
    assert!(z.folgen.iter().all(|f| f.abnormal.is_none()));
    let tag = zeit(jetzt)?;
    let staende = |b: &Bericht| {
        b.quellenvergleich(tag)
            .into_iter()
            .map(|q| (q.handelstage, q.median_bp))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        staende(&frueh),
        [(1, Some(500)), (5, Some(600)), (20, None)]
    );
    assert_eq!(
        staende(&bis_heute),
        [(1, Some(500)), (5, Some(600)), (20, Some(2_000))]
    );
    pruefe_beobachtungsgewicht(z, tag)?;
    let quellen = bis_heute.quellen();
    let quelle = quellen.first().ok_or("Quellengruppe zur Ad-hoc-Meldung")?;
    assert_eq!(quelle.vorfenster_zu_kurz, 1);

    let alter_schluss = schluss(NVDA, datum_vor_schluss)?;
    kursbeleg(
        &mut journal,
        NVDA,
        datum_vor_schluss,
        "101",
        alter_schluss,
        zeit("2026-12-29T19:00:00Z")?,
        Herkunft::Quelle,
    )?;
    let mit_korrektur = bericht(&journal, jetzt)?;
    assert_eq!(bis_heute, mit_korrektur);
    assert_eq!(frueh, bericht(&journal, stichtag)?);
    Ok(())
}

#[test]
fn exakt_geschlossene_sitzung_startet_spaeter_und_kursluecke_bleibt_sichtbar() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    meldung(
        &mut journal,
        TAGESSCHAU,
        "2026-11-25T15:00:00Z",
        "2026-11-26T16:35:00Z",
        "SAP legt neuen Bericht vor",
    )?;
    kurs(&mut journal, SAP, "2026-11-27", "100")?;
    kurs(&mut journal, EUNL, "2026-11-27", "100")?;
    let montag = datum("2026-11-30")?;
    let intraday = zeit("2026-11-30T15:00:00Z")?;
    kursbeleg(
        &mut journal,
        SAP,
        montag,
        "120",
        intraday,
        sekunde_danach(intraday)?,
        Herkunft::Quelle,
    )?;
    let schluss_montag = schluss(SAP, montag)?;
    kursbeleg(
        &mut journal,
        SAP,
        montag,
        "125",
        schluss_montag,
        sekunde_danach(schluss_montag)?,
        Herkunft::Broker,
    )?;
    kurs(&mut journal, EUNL, "2026-11-30", "100")?;
    kurs(&mut journal, SAP, "2026-12-01", "130")?;

    let offen = bericht(&journal, "2026-11-30T16:34:59Z")?;
    let z = eine_zeile(&offen)?;
    assert_eq!(folge(z, 1)?.wert.von, datum("2026-11-27")?);
    assert!(matches!(folge(z, 1)?.ergebnis, Ergebnis::Ausstehend));

    let luecke = bericht(&journal, "2026-12-01T20:00:00Z")?;
    let fehlend = folge(eine_zeile(&luecke)?, 1)?;
    assert_eq!(fehlend.wert.bis, montag);
    assert!(matches!(&fehlend.ergebnis, Ergebnis::KursFehlt(stellen) if stellen.len() == 1));

    kursbeleg(
        &mut journal,
        SAP,
        montag,
        "105",
        schluss_montag,
        zeit("2026-12-02T09:00:00Z")?,
        Herkunft::Quelle,
    )?;
    let gefuellt = bericht(&journal, "2026-12-02T10:00:00Z")?;
    assert_eq!(ueberschuss(folge(eine_zeile(&gefuellt)?, 1)?)?, 500);
    Ok(())
}

#[test]
fn terminzeit_waehlt_die_sitzung_und_unschaerfe_geht_nicht_in_den_median() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let mittwoch = datum("2026-11-25")?;
    terminbeleg(
        &mut journal,
        termin::QUELLE_ERGEBNISSE,
        "nvidia-ergebnisse",
        &format!("NVIDIA Quartalsbericht{}", termin::NACH_BOERSENSCHLUSS),
        Zeitbezug::Tag(mittwoch),
        NVDA,
        "2026-11-24T15:00:00Z",
    )?;
    terminbeleg(
        &mut journal,
        "termine-ohne-uhr",
        "sap-termin",
        &format!("SAP Investorentag{}", termin::NACH_BOERSENSCHLUSS),
        Zeitbezug::Tag(mittwoch),
        SAP,
        "2026-11-24T16:00:00Z",
    )?;
    kurs(&mut journal, SAP, "2026-11-25", "100")?;
    kurs(&mut journal, EUNL, "2026-11-25", "100")?;
    terminbeleg(
        &mut journal,
        termin::QUELLE_ERGEBNISSE,
        "nvidia-ergebnisse",
        &format!(
            "NVIDIA Quartalsbericht verschoben{}",
            termin::NACH_BOERSENSCHLUSS
        ),
        Zeitbezug::Tag(datum("2026-12-03")?),
        NVDA,
        "2026-11-26T15:00:00Z",
    )?;
    kurs(&mut journal, SAP, "2026-12-02", "110")?;
    kurs(&mut journal, EUNL, "2026-12-02", "102")?;

    let b = bericht(&journal, "2026-12-04T22:00:00Z")?;
    assert_eq!(b.zeilen.len(), 2);
    let nvidia = b
        .zeilen
        .iter()
        .find(|z| z.isin.als_str() == NVDA)
        .ok_or("NVIDIA-Termin")?;
    assert_eq!(nvidia.art, Ereignisart::Termin);
    assert_eq!(nvidia.anker, sekunde_danach(schluss(NVDA, mittwoch)?)?);
    assert!(nvidia.termin_nachgeaendert);
    assert!(!nvidia.zeit_unscharf);
    assert_eq!(folge(nvidia, 0)?.wert.von, mittwoch);
    let nvidia_folge = folge(nvidia, 5)?;
    assert_eq!(nvidia_folge.wert.von, datum("2026-11-27")?);
    assert_eq!(nvidia_folge.eunl.von, datum("2026-11-26")?);

    let sap = b
        .zeilen
        .iter()
        .find(|z| z.isin.als_str() == SAP)
        .ok_or("SAP-Termin")?;
    assert!(sap.zeit_unscharf);
    assert_eq!(ueberschuss(folge(sap, 5)?)?, 800);
    let gruppe = b
        .quellen()
        .into_iter()
        .find(|q| q.quelle == "termine-ohne-uhr")
        .ok_or("Quellengruppe SAP")?;
    assert_eq!(gruppe.faellig, 0);
    assert_eq!(gruppe.median_bp, None);
    Ok(())
}

#[test]
fn gleichzeitiger_erstabruf_gibt_keiner_quelle_allein_den_median() -> Test {
    let mediane = |erste: &str, zweite: &str, zweiter_abruf: &str| -> Test<[Option<u64>; 2]> {
        let ort = Ort::neu()?;
        let mut journal = ort.journal()?;
        let zeit = "2026-11-25T10:00:00Z";
        let artikel = |quelle| match quelle {
            "tagesschau" => "SAP Quartalsbericht DE0007164600 | https://example.org/sap/bericht",
            _ => "SAP legt Quartalsbericht vor DE0007164600 | https://example.org/sap/bericht",
        };
        meldung(&mut journal, erste, zeit, zeit, artikel(erste))?;
        meldung(&mut journal, zweite, zeit, zweiter_abruf, artikel(zweite))?;
        for (isin, tag, preis) in [
            (SAP, "2026-11-25", "100"),
            (EUNL, "2026-11-25", "100"),
            (SAP, "2026-12-02", "107"),
            (EUNL, "2026-12-02", "100"),
        ] {
            kurs(&mut journal, isin, tag, preis)?;
        }
        let b = bericht(&journal, "2026-12-03T10:00:00Z")?;
        assert_eq!(b.zeilen.len(), 2);
        assert!(
            b.zeilen
                .iter()
                .all(|z| z.zuordnung.ueberlagert_ab.is_none())
        );
        let quellen = b.quellen();
        let median = |name| -> Test<Option<u64>> {
            let stand = quellen
                .iter()
                .find(|q| q.quelle == name)
                .ok_or("Quelle fehlt")?;
            assert_eq!((stand.aufgeloest, stand.faellig), (1, 1));
            Ok(stand.median_bp)
        };
        Ok([median(TAGESSCHAU)?, median("bbc-world")?])
    };
    let gleichzeitig = "2026-11-25T10:00:00Z";
    let danach = "2026-11-25T10:00:01Z";
    let erhalten = [
        mediane(TAGESSCHAU, "bbc-world", gleichzeitig)?,
        mediane("bbc-world", TAGESSCHAU, gleichzeitig)?,
        mediane(TAGESSCHAU, "bbc-world", danach)?,
    ];
    assert_eq!(erhalten, [[None, None], [None, None], [Some(700), None]]);
    Ok(())
}

#[test]
fn dokumentkennung_belegt_wiederholung_aber_gleiche_titel_belegen_keine() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let eins = "2026-11-25T10:00:00Z";
    let zwei = "2026-11-25T10:01:00Z";
    let drei = "2026-11-26T10:00:00Z";
    let vier = "2026-11-26T10:01:00Z";
    let fuenf = "2026-11-27T10:00:00Z";
    let sechs = "2026-11-27T10:01:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        eins,
        eins,
        "SAP meldet Quartalszahlen | https://example.org/sap/bericht",
    )?;
    meldung(
        &mut journal,
        "bbc-world",
        zwei,
        zwei,
        "SAP legt Quartalsbericht vor | https://example.org/sap/bericht",
    )?;
    meldung(
        &mut journal,
        TAGESSCHAU,
        drei,
        drei,
        "SAP im Überblick | https://example.org/sap/erstes-dokument",
    )?;
    meldung(
        &mut journal,
        "bbc-world",
        vier,
        vier,
        "SAP im Überblick | https://example.org/sap/zweites-dokument",
    )?;
    meldung(
        &mut journal,
        TAGESSCHAU,
        vier,
        vier,
        "Vorhersage für kommenden Winter",
    )?;
    meldung(
        &mut journal,
        TAGESSCHAU,
        fuenf,
        fuenf,
        "SAP ohne Dokumentkennung",
    )?;
    meldung(
        &mut journal,
        "bbc-world",
        sechs,
        sechs,
        "SAP ohne Dokumentkennung",
    )?;

    let b = bericht(&journal, "2026-11-27T11:00:00Z")?;
    assert_eq!(b.ohne_wert, 1);
    assert_eq!(b.zeilen.len(), 6);
    for (abruf, erstmeldung, nicht_trennbar) in [
        (eins, true, false),
        (zwei, false, false),
        (drei, true, true),
        (vier, true, true),
        (fuenf, true, true),
        (sechs, true, true),
    ] {
        let abruf = zeit(abruf)?;
        let z = b
            .zeilen
            .iter()
            .find(|z| z.abruf == abruf)
            .ok_or("Meldungszeile")?;
        assert_eq!(z.isin.als_str(), SAP);
        assert_eq!(z.zuordnung.erstmeldung, erstmeldung, "{abruf}");
        assert_eq!(z.zuordnung.nicht_trennbar, nicht_trennbar, "{abruf}");
    }
    Ok(())
}

#[test]
fn ex_tag_erkennt_das_sammlerformat_und_fruehere_belege() -> Test {
    let tag = datum("2026-11-25")?;
    let t = schluss(NVDA, tag)?;
    let erkenne = |betrag: &str| -> Test<Option<(Isin, Datum)>> {
        let text = format!("Tiingo: NVIDIA ({NVDA}) · Dividende {betrag} USD, ex {tag}");
        let beleg = NachrichtBeleg::neu(
            depot_kern::tiingo::QUELLE_KAPITAL,
            t,
            text.as_bytes(),
            t,
            &text,
        )?;
        Ok(depot_lage::ereignisfolge::ex_tag(&beleg))
    };
    for wert in ["0.99", "1234.56", "0.000001", "10"] {
        let betrag = Preis::lies_euro(wert).ok_or("Dividende")?.euro_text();
        assert_eq!(erkenne(&betrag)?, Some((isin(NVDA)?, tag)));
        assert_eq!(erkenne(wert)?, Some((isin(NVDA)?, tag)));
    }
    for falsch in ["0,00", "-0,99", "0,9,9", "1.23,00", "0"] {
        assert_eq!(erkenne(falsch)?, None);
    }
    Ok(())
}

#[test]
fn dividende_ohne_ex_tag_devisenkurs_bleibt_offen() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let abruf = "2026-11-23T12:00:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        abruf,
        abruf,
        "NVIDIA veröffentlicht neue Pläne",
    )?;
    kurs(&mut journal, EUNL, "2026-11-23", "100")?;
    kurs(&mut journal, NVDA, "2026-11-23", "100")?;
    kurs(&mut journal, EUNL, "2026-11-24", "101")?;
    kurs(&mut journal, NVDA, "2026-11-24", "103")?;
    kurs(&mut journal, NVDA, "2026-11-25", "90")?;
    meldung(
        &mut journal,
        depot_kern::tiingo::QUELLE_KAPITAL,
        "2026-11-25T21:00:00Z",
        "2026-11-25T21:00:01Z",
        "Tiingo: NVIDIA (US67066G1040) · Dividende 10 USD, ex 2026-11-25",
    )?;
    kurs(&mut journal, EUNL, "2026-11-30", "105")?;
    kurs(&mut journal, NVDA, "2026-12-01", "105")?;

    let b = bericht(&journal, "2026-12-01T22:00:00Z")?;
    let z = eine_zeile(&b)?;
    assert_eq!(ueberschuss(folge(z, 1)?)?, 200);
    assert!(matches!(folge(z, 5)?.ergebnis, Ergebnis::DividendeOffen));
    assert!(matches!(folge(z, 20)?.ergebnis, Ergebnis::Ausstehend));
    Ok(())
}

#[test]
fn normierung_kennt_nur_vor_dem_anker_belegte_renditepaare_mit_abstand() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let ankertag = datum("2026-11-24")?;
    let mut tage: Vec<_> = (-90..=-1)
        .rev()
        .filter_map(|abstand| ankertag.plus_tage(abstand))
        .filter(|&tag| depot_kern::Boerse::Xetra.handelstag(tag))
        .take(44)
        .collect();
    assert_eq!(tage.len(), 44);
    let puffertag = *tage.first().ok_or("Puffertag")?;
    tage.reverse();
    let kursluecke = *tage.get(10).ok_or("historische Kurslücke")?;
    for (nr, tag) in tage.into_iter().enumerate() {
        let preis = if nr.is_multiple_of(2) { "100" } else { "101" };
        if tag != kursluecke {
            let sap = if tag == puffertag { "1000" } else { preis };
            kurs(&mut journal, SAP, &tag.to_string(), sap)?;
        }
        kurs(&mut journal, EUNL, &tag.to_string(), preis)?;
    }
    let abruf = "2026-11-24T10:00:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        abruf,
        abruf,
        "SAP kündigt Termine an",
    )?;
    let vor_nachlieferung = bericht(&journal, "2026-11-24T10:30:00Z")?;
    let vor = eine_zeile(&vor_nachlieferung)?.vorfenster;
    // Nach dem Puffertag bleiben 43 Schlüsse. Die Kurslücke entfernt zwei Paare.
    assert_eq!(vor.paare, 40);
    assert_eq!(vor.beta_millionstel, Some(1_000_000));
    assert_eq!(vor.sigma_millionstel, Some(0));

    kursbeleg(
        &mut journal,
        SAP,
        kursluecke,
        "999",
        schluss(SAP, kursluecke)?,
        zeit("2026-11-24T11:00:00Z")?,
        Herkunft::Quelle,
    )?;
    kurs(&mut journal, SAP, "2026-11-24", "100")?;
    kurs(&mut journal, EUNL, "2026-11-24", "100")?;
    kurs(&mut journal, SAP, "2026-11-25", "105")?;
    kurs(&mut journal, EUNL, "2026-11-25", "105")?;

    let nach_nachlieferung = bericht(&journal, "2026-11-25T18:00:00Z")?;
    let zeile = eine_zeile(&nach_nachlieferung)?;
    assert_eq!(zeile.vorfenster, vor);
    let folgetag = folge(zeile, 1)?;
    assert_eq!(ueberschuss(folgetag)?, 0);
    assert_eq!(
        folgetag.abnormal,
        Some(Abnormal {
            ar_millionstel: 0,
            z_millionstel: None
        })
    );
    Ok(())
}

#[test]
fn neue_meldung_ab_tag_drei_ueberlagert_die_folge_wiederholung_nicht() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let erste_quelle = "finanznachrichten-adhoc";
    let start = "2026-11-16T10:00:00Z";
    meldung(
        &mut journal,
        erste_quelle,
        start,
        start,
        "SAP legt Zahlen vor | https://example.org/sap/zahlen",
    )?;
    kurs(&mut journal, SAP, "2026-11-16", "100")?;
    kurs(&mut journal, EUNL, "2026-11-16", "100")?;
    let wiederholung = "2026-11-17T10:00:00Z";
    meldung(
        &mut journal,
        "bbc-world",
        wiederholung,
        wiederholung,
        "SAP-Zahlen im Überblick | https://example.org/sap/zahlen",
    )?;
    let neuer_beleg = "2026-11-19T10:00:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        neuer_beleg,
        neuer_beleg,
        "SAP beruft neuen Vorstand | https://example.org/sap/vorstand",
    )?;
    kurs(&mut journal, SAP, "2026-11-23", "109")?;
    kurs(&mut journal, EUNL, "2026-11-23", "102")?;

    let b = bericht(&journal, "2026-11-23T18:00:00Z")?;
    let erste = b
        .zeilen
        .iter()
        .find(|z| z.quelle == erste_quelle)
        .ok_or("Erstmeldung")?;
    assert!(erste.zuordnung.erstmeldung);
    assert!(!erste.zuordnung.nicht_trennbar);
    assert_eq!(erste.zuordnung.ueberlagert_ab, Some(3));
    assert_eq!(ueberschuss(folge(erste, 5)?)?, 700);

    let wiederholung = b
        .zeilen
        .iter()
        .find(|z| z.quelle == "bbc-world")
        .ok_or("Wiederholung")?;
    assert!(!wiederholung.zuordnung.erstmeldung);
    let gruppe = b
        .quellen()
        .into_iter()
        .find(|g| g.quelle == erste_quelle)
        .ok_or("Quellengruppe")?;
    assert_eq!(gruppe.aufgeloest, 1);
    assert_eq!(gruppe.faellig, 1);
    assert_eq!(gruppe.zurechenbar, 0);
    assert_eq!(gruppe.median_bp, None);
    Ok(())
}

#[test]
fn siemens_energy_ist_kein_bezug_auf_die_siemens_ag() -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let energy = "2026-11-24T10:00:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        energy,
        energy,
        "Siemens Energy baut in Berlin",
    )?;
    let ag = "2026-11-24T10:01:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        ag,
        ag,
        "Siemens AG legt neue Zahlen vor",
    )?;

    let b = bericht(&journal, "2026-11-24T12:00:00Z")?;
    assert_eq!(b.ohne_wert, 1);
    assert_eq!(
        b.namensanschluss_unklar,
        [(TAGESSCHAU.to_owned(), zeit(energy)?)]
    );
    let z = eine_zeile(&b)?;
    assert_eq!(z.abruf, zeit(ag)?);
    assert_eq!(z.isin.als_str(), "DE0007236101");
    Ok(())
}

fn pruefe_beobachtungsgewicht(original: &Folgezeile, tag: Zeitpunkt) -> Test {
    let mut b = Bericht::default();
    for (quelle, z) in [
        ("a", -100_000),
        ("b", 500_000),
        ("a", 200_000),
        ("b", 600_000),
        ("a", 8_000_000),
    ] {
        let mut zeile = original.clone();
        zeile.quelle = quelle.into();
        zeile.zuordnung.nicht_trennbar = z == 8_000_000;
        let f = zeile
            .folgen
            .iter_mut()
            .find(|f| f.handelstage == 5)
            .ok_or("Tag 5")?;
        f.abnormal = Some(Abnormal {
            ar_millionstel: 0,
            z_millionstel: Some(z),
        });
        b.zeilen.push(zeile);
    }
    let gruppen = b.quellenvergleich(tag);
    assert_eq!(gruppen.len(), 6);
    for q in &gruppen {
        if q.handelstage == 5 {
            assert_eq!(q.normierte_faelle, 2);
            let gewicht = q.gewicht_millionstel.ok_or("Gewicht")?;
            if q.quelle == "a" {
                assert!((150_001..350_000).contains(&gewicht));
            } else {
                assert!((350_001..550_000).contains(&gewicht));
            }
        } else {
            assert_eq!(q.gewicht_millionstel, None);
        }
    }
    b.zeilen.reverse();
    assert_eq!(gruppen, b.quellenvergleich(tag));
    Ok(())
}

const PROGNOSEZEIT: &str = "2026-11-06T17:00:00Z";

fn weltmodell_freitag(ort: &Ort, zeiten: &[&str], zweiter_wert: &str) -> Test<Journal> {
    use depot_journal::{PrognoseBeleg, Prognoserichtung, Weltprognose};
    use depot_kern::{BeraterId, Cent, Kurse};

    let mut j = ort.journal()?;
    let tag = datum("2026-11-06")?;
    let z = zeit("2026-11-06T14:00:00Z")?;
    let n = NachrichtBeleg::neu("testquelle", z, b"Test", z, "SAP meldet neue Aufträge")?;
    j.belege_nachricht(&n).map_err(|e| format!("{e:?}"))?;
    let ereignis = depot_sim::papiertag::nachricht_text(&n).ok_or("Nachricht fehlt")?;
    if zweiter_wert != SAP {
        kurs(&mut j, zweiter_wert, "2026-11-06", "100")?;
    }
    kurs(&mut j, SAP, "2026-11-06", "100")?;
    let basis = j.stand().kurse().last().ok_or("Kurs")?;
    let start = basis.abruf();
    let ausgangskurs = basis.kurs().preis();
    let auswahl = Kurse::neu(
        start,
        j.stand()
            .kurse()
            .iter()
            .map(|k| (k.isin().clone(), k.kurs().clone()))
            .collect(),
    )
    .map_err(|e| format!("{e:?}"))?;
    j.belege_wissensstichtag(tag, start)
        .map_err(|e| format!("{e:?}"))?;
    j.belege_kursgrundlage(tag, &auswahl)
        .map_err(|e| format!("{e:?}"))?;
    j.beginne_abrechnung(tag).map_err(|e| format!("{e:?}"))?;
    j.beobachte(tag, &ereignis).map_err(|e| format!("{e:?}"))?;
    for (berater, richtung, wert) in [
        (BeraterId::Maus, Prognoserichtung::Faellt, SAP),
        (BeraterId::Dachs, Prognoserichtung::Steigt, zweiter_wert),
    ] {
        j.belege_weltprognose(&PrognoseBeleg {
            datum: tag,
            berater,
            ausgangskurs,
            ereignis: ereignis.clone(),
            prognose: Weltprognose {
                isin: isin(wert)?,
                richtung,
                handelstage: 1,
                ereignis_nr: 1,
                begruendung: "Synthetische These".into(),
                widerlegung: "Testkriterium".into(),
            },
        })
        .map_err(|e| format!("{e:?}"))?;
        for zeit in zeiten {
            j.begruende(
                tag,
                "Weltprognosezeit",
                &format!("v1 {berater:?} {wert} 1 {zeit}"),
            )
            .map_err(|e| format!("{e:?}"))?;
        }
    }
    j.schliesse_ab(tag, Cent(100_000), &"a".repeat(64))
        .map_err(|e| format!("{e:?}"))?;
    Ok(j)
}

fn weltmodell_montag(j: &mut Journal, eroeffnung: Option<&str>, mit_etf: bool) -> Test {
    use depot_kern::{Cent, Devisen};
    let tag = datum("2026-11-09")?;
    for (wert, open, schlusskurs) in [(SAP, eroeffnung, "110"), (EUNL, Some("100"), "105")] {
        if wert == EUNL && !mit_etf {
            continue;
        }
        let zeit = schluss(wert, tag)?;
        let kurs = Kurs::exakt(
            Preis::lies_euro(schlusskurs).ok_or("Preis")?,
            "EUR",
            tag,
            zeit,
            Herkunft::Quelle,
        )
        .map_err(|e| format!("{e:?}"))?;
        let mut b = KursBeleg::neu(
            liste::QUELLE,
            sekunde_danach(zeit)?,
            b"Synthetischer Kurs",
            isin(wert)?,
            kurs,
        )?;
        if let Some(preis) = open {
            b = b
                .mit_eroeffnung(
                    Preis::lies_euro(preis).ok_or("Eröffnungspreis")?,
                    &Devisen::keine(),
                )
                .ok_or("Eröffnung")?;
        }
        j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
    }
    j.beginne_abrechnung(tag).map_err(|e| format!("{e:?}"))?;
    j.schliesse_ab(tag, Cent(100_000), &"b".repeat(64))
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(j.loese_prognosen_auf().map_err(|e| format!("{e:?}"))?, 2);
    Ok(())
}

#[test]
fn weltmodell_unterscheidet_fruehen_sprung_gegenposition_und_markt() -> Test {
    use depot_lage::ereignisfolge::weltmodell::{auswerten, bericht};
    let ort = Ort::neu()?;
    let mut j = weltmodell_freitag(&ort, &[PROGNOSEZEIT], SAP)?;
    weltmodell_montag(&mut j, Some("125"), true)?;
    drop(j);
    let j = ort.journal()?;
    let s = j.stand();
    let jetzt = zeit("2026-11-09T19:00:00Z")?;
    let b = auswerten(s, jetzt, None, &mut || Ok::<(), String>(()))?;
    let [fall] = b.faelle.as_slice() else {
        return Err("Genau ein Szenario erwartet".into());
    };
    assert_eq!(fall.vergleich(), "Gegenpositionen");
    let finde = |wer: &str| {
        fall.thesen
            .iter()
            .find(|t| t.wer() == wer)
            .ok_or("These fehlt")
    };
    let dachs = finde("Dachs")?;
    assert_eq!(dachs.quelle.as_deref(), Some("testquelle"));
    let m = dachs.messung.as_ref().map_err(|e| (*e).to_owned())?;
    assert_eq!(
        (m.vorher_bp, m.danach_bp, m.gegen_eunl_bp),
        (2500, -1200, Some(-1700))
    );
    assert_eq!(m.anteil_danach_bp, Some(3243));
    assert_eq!(m.befund(), "Treffer nur vom Bezugskurs aus");
    let maus = finde("Maus")?
        .messung
        .as_ref()
        .map_err(|e| (*e).to_owned())?;
    assert_eq!(maus.in_thesenrichtung_bp, 1200);
    assert_eq!(maus.befund(), "Erst ab Eröffnung in Thesenrichtung");
    let fr = datum("2026-11-06")?;
    let mo = datum("2026-11-09")?;
    let export = bericht(s, fr, fr, jetzt);
    assert!(export.contains("-1700 bp"));
    assert!(export.contains("| testquelle | Dachs | 1 | 1 | 1 | 1 | 0 |"));
    assert!(export.contains("| testquelle | Maus | 1 | 1 | 1 | 0 | 1 |"));
    assert!(export.contains("| Dachs | testquelle | 1 | steigt (+1) |"));
    for zeile in export.lines().filter(|z| z.starts_with("| 2026-")) {
        assert_eq!(zeile.matches('|').count(), 17);
    }
    assert!(!export.contains("Synthetische These"));
    assert!(!export.contains("Testkriterium"));
    assert!(!bericht(s, mo, mo, jetzt).contains("-1700 bp"));
    let frueh = bericht(s, fr, fr, zeit("2026-11-09T08:00:00Z")?);
    assert!(frueh.contains("Zieltag ausstehend"));
    assert!(!frueh.contains("-1700 bp"));
    Ok(())
}

#[test]
fn weltmodell_fehlende_zeit_oder_eroeffnung_bleibt_offen() -> Test {
    use depot_lage::ereignisfolge::weltmodell::auswerten;
    let keine_zeit = "Zeitpunkt der Prognose fehlt";
    for (zeiten, preis, erwartet) in [
        (vec![], Some("100"), keine_zeit),
        (vec![PROGNOSEZEIT, PROGNOSEZEIT], Some("100"), keine_zeit),
        (vec!["2026-11-06T13:00:00Z"], Some("100"), keine_zeit),
        (vec![PROGNOSEZEIT], None, "Erste Eröffnung fehlt"),
    ] {
        let ort = Ort::neu()?;
        let mut j = weltmodell_freitag(&ort, &zeiten, SAP)?;
        weltmodell_montag(&mut j, preis, true)?;
        let b = auswerten(j.stand(), zeit("2026-11-09T19:00:00Z")?, None, &mut || {
            Ok::<(), String>(())
        })?;
        let f = b.faelle.first().ok_or("Fall fehlt")?;
        assert_eq!(f.thesen.len(), 2);
        assert!(f.thesen.iter().all(|t| t.messung == Err(erwartet)));
        assert!(b.quellen().values().all(|z| z.insgesamt == 1
            && z.messbar == 0
            && z.ab_bezug == 0
            && z.ab_eroeffnung == 0));
    }
    Ok(())
}

#[test]
fn weltmodell_bewegung_erst_nach_eroeffnung_auch_ohne_etf_messbar() -> Test {
    use depot_lage::ereignisfolge::weltmodell::auswerten;
    let ort = Ort::neu()?;
    let mut j = weltmodell_freitag(&ort, &[PROGNOSEZEIT], SAP)?;
    weltmodell_montag(&mut j, Some("100"), false)?;
    let jetzt = zeit("2026-11-09T19:00:00Z")?;
    let b = auswerten(j.stand(), jetzt, None, &mut || Ok::<(), String>(()))?;
    let t = b
        .faelle
        .first()
        .and_then(|f| f.thesen.first())
        .ok_or("These fehlt")?;
    let m = t.messung.as_ref().map_err(|e| (*e).to_owned())?;
    assert_eq!(
        (m.vorher_bp, m.danach_bp, m.anteil_danach_bp),
        (0, 1000, Some(10_000))
    );
    assert_eq!(m.gegen_eunl_bp, None);
    assert_eq!(
        auswerten(j.stand(), jetzt, None, &mut || Err("Stopp")),
        Err("Stopp")
    );
    Ok(())
}

#[test]
fn weltmodell_gleicher_beleg_mit_zwei_werten_ist_keine_gegenposition() -> Test {
    use depot_lage::ereignisfolge::weltmodell::auswerten;
    let ort = Ort::neu()?;
    let j = weltmodell_freitag(&ort, &[PROGNOSEZEIT], EUNL)?;
    let aus = |zeitpunkt| auswerten(j.stand(), zeitpunkt, None, &mut || Ok::<(), String>(()));
    assert!(aus(zeit("2026-11-06T16:59:59Z")?)?.faelle.is_empty());
    let b = aus(zeit(PROGNOSEZEIT)?)?;
    assert_eq!(b.faelle.len(), 2);
    for f in b.faelle {
        assert_eq!(f.vergleich(), "Einzelthese");
        let t = f.thesen.first().ok_or("These fehlt")?;
        let andere = if f.isin == isin(SAP)? { EUNL } else { SAP };
        assert_eq!(t.weitere_werte, [isin(andere)?]);
    }
    Ok(())
}

#[test]
fn weltmodell_zaehlt_verwerfungen_ohne_erfundene_treffer() -> Test {
    use depot_lage::ereignisfolge::weltmodell::auswerten;
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let tag = datum("2026-11-06")?;
    j.beginne_abrechnung(tag).map_err(|e| format!("{e:?}"))?;
    for (wer, grund) in [
        (
            "Dachs",
            "Kein Quellenkurs mit diesem Ausgangspreis am Prognosetag belegt",
        ),
        (
            "Maus",
            "Der Ausgangspreis ist nicht durch den ausgewählten Bezugsschluss des Morgenlaufs belegt",
        ),
        (
            "Dachs",
            "Ereignisnummer und Ereignistext passen nicht zum Journalbeleg des Prognosetags",
        ),
        (
            "Prüfung",
            "Kein Quellenkurs mit diesem Ausgangspreis am Prognosetag belegt",
        ),
    ] {
        j.begruende(
            tag,
            wer,
            &format!("Prognose verworfen: Weltprognose: {grund}"),
        )
        .map_err(|e| format!("{e:?}"))?;
    }
    let b = auswerten(j.stand(), zeit(PROGNOSEZEIT)?, None, &mut || {
        Ok::<(), String>(())
    })?;
    assert_eq!((b.verworfen, b.kursfehler), (3, 2));
    assert!(b.faelle.is_empty() && b.quellen().is_empty());
    Ok(())
}

mod langfrist {
    use std::collections::BTreeMap;

    use super::*;
    use depot_journal::{KiAufruf, KiAufrufErgebnis, KiZweck};
    use depot_kern::{BeraterId, Devisen, abdruck::sha256_hex, json::zitiere};
    use depot_lage::ereignisfolge::langfrist::{Bilanz, auswerten};

    const SZENARIO: &str = r#"{"isin":"DE0007164600","ereignis_nr":1,"risiko":"Nachfrage","eingepreist":"stabile Marge","basis":"Aufträge stützen Gewinn","gegenfall":"Gewinn sinkt mit den Aufträgen","signal":"Auftragseingang nächstes Quartal","widerlegung":"Auftragsrückgang über 10 %","plan":"prüfen","dann":"meiden","chance3":80,"chance6":25}"#;

    #[derive(Default)]
    struct Archiv(BTreeMap<String, String>);

    impl Archiv {
        fn eintragen(&mut self, roh: String) -> String {
            let hash = sha256_hex(roh.as_bytes());
            self.0.insert(hash.clone(), roh);
            hash
        }

        fn frage(&mut self, j: &mut Journal, wer: BeraterId, lauf: &str, liste: &str) -> Test {
            let tag = datum("2026-11-06")?;
            let e = j
                .reserviere_fuer(
                    wer,
                    tag,
                    depot_sim::papiertag::tagnummer(tag).ok_or("Tag")?,
                    KiZweck::Simulation,
                )
                .map_err(|e| format!("{e:?}"))?;
            let system = format!(
                "Simulation\n{}{}",
                depot_sim::vorschau::LANGFRIST_V1,
                sha256_hex(lauf.as_bytes())
            );
            let vorlage = sha256_hex(system.as_bytes());
            let system = zitiere(&system);
            let f = zitiere(
                "Datum: 2026-11-09\n- SAP (DE0007164600, Aktie): 100,00 EUR\n- Nvidia (US67066G1040, Aktie): 200,00 EUR\nBelegte Termine und Nachrichten:\n- Ereignis 1: Quartalszahlen\n",
            );
            let rest = zitiere("\nTopflage:\nPlan");
            let a = zitiere(&format!(
                r#"{{"einschaetzung":"abwarten","ziele":null,"langfrist":[{liste}]}}"#
            ));
            let (anbieter, frage, antwort) = match wer {
                BeraterId::Maus => (
                    "openai",
                    format!(
                        r#"{{"instructions":{system},"input":[{{"role":"user","content":[{{"type":"input_text","text":{f}}},{{"type":"input_text","text":{rest}}}]}}]}}"#
                    ),
                    format!(
                        r#"{{"status":"completed","output":[{{"type":"message","content":[{{"type":"output_text","text":{a}}}]}}]}}"#
                    ),
                ),
                BeraterId::Dachs => (
                    "anthropic",
                    format!(
                        r#"{{"system":{system},"messages":[{{"role":"user","content":[{{"type":"text","text":{f}}},{{"type":"text","text":{rest}}}]}}]}}"#
                    ),
                    format!(
                        r#"{{"stop_reason":"end_turn","content":[{{"type":"text","text":{a}}}]}}"#
                    ),
                ),
            };
            let aufruf = KiAufruf {
                nr: e.buchungsnummer(),
                anbieter: anbieter.into(),
                modell: "Test".into(),
                vorlage,
                frage: Some(self.eintragen(frage)),
                antwort: Some(self.eintragen(antwort)),
                token_ein: Some(100),
                token_aus: Some(100),
                ergebnis: KiAufrufErgebnis::Beantwortet,
            };
            j.belege_ki_aufruf(&aufruf).map_err(|e| format!("{e:?}"))?;
            j.rechne_ki_ab(&e.abrechnung(100, 100).ok_or("Abrechnung")?)
                .map_err(|e| format!("{e:?}"))
        }

        fn bilanz(&self, j: &Journal, stand: &str) -> Test<Bilanz> {
            auswerten(
                j.stand(),
                j.eintraege(),
                zeit(stand)?,
                None,
                |hash| self.0.get(hash).cloned(),
                &mut || Ok(()),
            )
        }
    }

    fn start(j: &mut Journal, stunde: u8, mit_open: bool) -> Test {
        let tag = datum("2026-11-09")?;
        j.belege_wissensstichtag(tag, Zeitpunkt::frankfurt(tag, stunde, 0, 0).ok_or("Zeit")?)
            .map_err(|e| format!("{e:?}"))?;
        for id in [SAP, EUNL] {
            let zeit = schluss(id, tag)?;
            let p = Preis::lies_euro("100").ok_or("Preis")?;
            let k =
                Kurs::exakt(p, "EUR", tag, zeit, Herkunft::Quelle).map_err(|e| format!("{e:?}"))?;
            let mut b =
                KursBeleg::neu(liste::QUELLE, sekunde_danach(zeit)?, b"Probe", isin(id)?, k)?;
            if mit_open || id == EUNL {
                b = b.mit_eroeffnung(p, &Devisen::keine()).ok_or("Eröffnung")?;
            }
            j.belege_kurs(&b).map_err(|e| format!("{e:?}"))?;
        }
        Ok(())
    }

    #[test]
    fn langfrist_getrennte_chancen_aus_beiden_erstmeinungen_mit_gemeinsamem_risiko() -> Test {
        let ort = Ort::neu()?;
        let mut j = ort.journal()?;
        let mut roh = Archiv::default();
        roh.frage(&mut j, BeraterId::Maus, "A", SZENARIO)?;
        roh.frage(
            &mut j,
            BeraterId::Dachs,
            "A",
            &format!(
                "{},{}",
                SZENARIO.replace(":80", ":30"),
                SZENARIO.replace(SAP, NVDA)
            ),
        )?;
        start(&mut j, 8, true)?;
        for (tag, aktie, markt) in [("2027-02-09", "110.001", "110"), ("2027-05-10", "90", "90")] {
            kurs(&mut j, SAP, tag, aktie)?;
            kurs(&mut j, EUNL, tag, markt)?;
        }
        drop(j);
        let j = ort.journal()?;
        let frueh = roh.bilanz(&j, "2027-02-09T15:00:00Z")?;
        assert_eq!(frueh.mittel(BeraterId::Dachs, 3), (0, None));
        let drei = roh.bilanz(&j, "2027-02-10T12:00:00Z")?;
        assert_eq!(drei.mittel(BeraterId::Maus, 3), (1, Some(400)));
        assert_eq!(drei.mittel(BeraterId::Dachs, 3), (1, Some(4900)));
        assert_eq!(drei.mittel(BeraterId::Maus, 6), (0, None));
        let b = roh.bilanz(&j, "2027-05-10T19:00:00Z")?;
        let [lauf] = b.laeufe.as_slice() else {
            return Err(format!("{b:?}"));
        };
        assert_eq!(lauf.risiken().get("Nachfrage").ok_or("Risiko")?.len(), 2);
        let [maus, _, nvda] = lauf.thesen.as_slice() else {
            return Err("Thesen".into());
        };
        assert_eq!(maus.start, datum("2026-11-09")?);
        assert_eq!(maus.szenario.anlass, "Quartalszahlen");
        let [kurz, lang] = &maus.fristen;
        assert_eq!(kurz.ziel, datum("2027-02-09")?);
        assert_eq!(lang.ziel, datum("2027-05-10")?);
        assert!(
            kurz.ergebnis
                .as_ref()
                .is_ok_and(|m| m.besser && m.abstand_bp == 0)
        );
        assert!(
            lang.ergebnis
                .as_ref()
                .is_ok_and(|m| !m.besser && m.brier == 625)
        );
        assert!(nvda.fristen.iter().all(|f| f.ergebnis.is_err()));
        Ok(())
    }

    #[test]
    fn langfrist_ohne_zeit_oder_eroeffnung_kein_ausweichen_auf_folgetage() -> Test {
        for (stunde, open, grund) in [
            (9, true, "Zeitbeleg vor der Eröffnung fehlt"),
            (8, false, "Eröffnung der Aktie fehlt"),
            (8, true, "Zielschluss fehlt"),
        ] {
            let ort = Ort::neu()?;
            let mut j = ort.journal()?;
            let mut roh = Archiv::default();
            roh.frage(&mut j, BeraterId::Maus, "A", SZENARIO)?;
            start(&mut j, stunde, open)?;
            kurs(&mut j, SAP, "2027-02-10", "190")?;
            kurs(&mut j, EUNL, "2027-02-10", "100")?;
            let b = roh.bilanz(&j, "2027-02-11T12:00:00Z")?;
            let f = b
                .laeufe
                .first()
                .and_then(|l| l.thesen.first())
                .and_then(|t| t.fristen.first())
                .ok_or("Frist")?;
            assert_eq!(f.ergebnis, Err(grund));
        }
        Ok(())
    }

    #[test]
    fn langfrist_fehlende_oder_mehrdeutige_belege_bleiben_ausserhalb_der_bilanz() -> Test {
        for falsch in [
            SZENARIO.replace(":80", ":101"),
            SZENARIO.replace(":80", r#":80,"chance3":0"#),
            SZENARIO.replace("nr\":1", "nr\":2"),
            SZENARIO.replace("meiden", "prüfen"),
            SZENARIO.replace(SAP, EUNL),
            format!("{SZENARIO},{SZENARIO}"),
        ] {
            let ort = Ort::neu()?;
            let mut j = ort.journal()?;
            let mut roh = Archiv::default();
            roh.frage(&mut j, BeraterId::Dachs, "A", &falsch)?;
            let b = roh.bilanz(&j, "2026-11-08T12:00:00Z")?;
            assert!(b.laeufe.is_empty());
            assert_eq!(b.verworfen, 1);
            roh.0.clear();
            assert_eq!(roh.bilanz(&j, "2026-11-08T12:00:00Z")?.ohne_rohbeleg, 1);
        }
        Ok(())
    }

    #[test]
    fn langfrist_laeufe_am_selben_tag_nicht_vermischen_und_erstantwort_bewahren() -> Test {
        let ort = Ort::neu()?;
        let mut j = ort.journal()?;
        let mut roh = Archiv::default();
        roh.frage(&mut j, BeraterId::Maus, "A", SZENARIO)?;
        roh.frage(
            &mut j,
            BeraterId::Maus,
            "A",
            &SZENARIO.replace(":80", ":20"),
        )?;
        roh.frage(&mut j, BeraterId::Dachs, "B", SZENARIO)?;
        let b = roh.bilanz(&j, "2026-11-08T12:00:00Z")?;
        assert_eq!(b.verworfen, 1);
        assert_eq!(b.laeufe.len(), 2);
        assert!(
            b.laeufe
                .iter()
                .all(|l| l.thesen.len() == 1 && l.thesen.iter().all(|t| t.szenario.chance3 == 80))
        );
        let tag = datum("2026-11-07")?;
        let gefiltert = auswerten(
            j.stand(),
            j.eintraege(),
            zeit("2026-11-08T12:00:00Z")?,
            Some(tag..=tag),
            |_| None,
            &mut || Ok::<_, String>(()),
        )?;
        assert_eq!(gefiltert, Bilanz::default());
        Ok(())
    }
}

#[test]
fn dividende_ex_tag_in_euro_und_split_bleibt_gesperrt() -> Test {
    dividende_mit_referenz(true)?;
    dividende_mit_referenz(false)
}

fn dividende_mit_referenz(mit_open: bool) -> Test {
    let ort = Ort::neu()?;
    let mut journal = ort.journal()?;
    let abruf = "2026-11-23T12:00:00Z";
    meldung(
        &mut journal,
        TAGESSCHAU,
        abruf,
        abruf,
        "NVIDIA veröffentlicht neue Pläne",
    )?;
    for id in [EUNL, NVDA] {
        kurs(&mut journal, id, "2026-11-23", "100")?;
    }
    kurs(&mut journal, EUNL, "2026-11-24", "100")?;
    let tag = datum("2026-11-24")?;
    let zeitpunkt = schluss(NVDA, tag)?;
    let preis = Preis::lies_euro("92").ok_or("Schluss")?;
    let schlusskurs = Kurs::exakt(preis, "EUR", tag, zeitpunkt, Herkunft::Quelle)
        .map_err(|e| format!("{e:?}"))?;
    let text = "Tiingo: NVIDIA (US67066G1040) · Dividende 10 USD, ex 2026-11-24";
    let fx = depot_kern::Devisen::lies_ezb(r#"<gesmes:Envelope xmlns:gesmes="x" xmlns="y"><Cube><Cube time="2026-11-24"><Cube currency="USD" rate="1.25"/></Cube></Cube></gesmes:Envelope>"#).map_err(|e|format!("{e:?}"))?;
    let beleg = KursBeleg::neu(
        liste::QUELLE_US,
        zeitpunkt,
        text.as_bytes(),
        isin(NVDA)?,
        schlusskurs,
    )?;
    let beleg = if mit_open {
        beleg.mit_eroeffnung(preis, &fx).ok_or("Eröffnung")?
    } else {
        beleg.mit_ezb_ohne_eroeffnung(&fx)
    };
    journal.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
    let bekannt = "2026-11-25T06:00:00Z";
    meldung(
        &mut journal,
        depot_kern::tiingo::QUELLE_KAPITAL,
        "2026-11-24T21:00:00Z",
        bekannt,
        text,
    )?;
    let vorher = bericht(&journal, "2026-11-24T22:00:00Z")?;
    assert_eq!(ueberschuss(folge(eine_zeile(&vorher)?, 1)?)?, -800);
    let danach = bericht(&journal, bekannt)?;
    let f = folge(eine_zeile(&danach)?, 1)?;
    assert_eq!(ueberschuss(f)?, 0);
    assert!(matches!(&f.ergebnis,Ergebnis::Aufgeloest(m) if m.belegt_ab==zeit(bekannt)?));
    meldung(
        &mut journal,
        depot_kern::tiingo::QUELLE_KAPITAL,
        "2026-11-24T21:00:00Z",
        "2026-11-25T06:01:00Z",
        "Tiingo: NVIDIA (US67066G1040) · Split-Faktor 2 am 2026-11-24",
    )?;
    let split = bericht(&journal, "2026-11-25T06:02:00Z")?;
    assert!(matches!(
        folge(eine_zeile(&split)?, 1)?.ergebnis,
        Ergebnis::Kapitalmassnahme
    ));
    Ok(())
}
