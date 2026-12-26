use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::{
    Art, AufrufErlaubnis, Journal, KiZweck, KursBeleg, NachrichtBeleg, Prognoserichtung,
    VorbereitungsAntwort, Weltprognose,
};
use depot_kern::liste::{als_universum, beobachtungsliste};
use depot_kern::{BeraterId, Cent, Datum, Universum, Vorschlag, Zeitpunkt};
use depot_sim::vorbereitung::{naechster_handelstag, vorbereiten};
use depot_sim::{Antwort, Berater, Lage, Urteil, tagnummer, weltbelege_am, weltlage_am};

static NR: AtomicU32 = AtomicU32::new(0);
fn datum(j: u16, maus: u8, t: u8) -> Result<Datum, String> {
    Datum::neu(j, maus, t).ok_or("Datum".into())
}
fn zeit(t: u8) -> Result<Zeitpunkt, String> {
    Zeitpunkt::frankfurt(datum(2026, 11, t)?, 12, 0, 0).ok_or("Zeit".into())
}
fn universum() -> Result<Universum, String> {
    Ok(als_universum(&beobachtungsliste()?))
}
struct Ort(PathBuf);
impl Ort {
    fn neu() -> Result<Self, String> {
        let n = NR.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("depot_vorbereitung_{}_{n}", std::process::id()));
        fs::create_dir(&p).map_err(|e| e.to_string())?;
        fs::create_dir(p.join("daten")).map_err(|e| e.to_string())?;
        Journal::einrichten(&p.join("daten/journal.txt")).map_err(|e| format!("{e:?}"))?;
        Ok(Self(p))
    }
    fn journal(&self) -> Result<Journal, String> {
        Journal::oeffnen(&self.0.join("daten/journal.txt")).map_err(|e| format!("{e:?}"))
    }
}
impl Drop for Ort {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
type Fragen = Rc<RefCell<Vec<(BeraterId, Vec<String>)>>>;
struct Modell {
    wer: BeraterId,
    fragen: Fragen,
    isin: depot_kern::Isin,
}
impl Berater for Modell {
    fn vorschlagen(&mut self, e: AufrufErlaubnis, l: &Lage<'_>) -> Antwort {
        assert_eq!(e.buchung().berater, self.wer);
        self.fragen
            .borrow_mut()
            .push((self.wer, l.ereignisse.to_vec()));
        Antwort {
            halten: std::collections::BTreeMap::new(),
            verwertbar: true,
            vorschlag: None,
            einschaetzung: format!("{:?}-Erstmeinung <script>", self.wer),
            prognose: Some(Weltprognose {
                isin: self.isin.clone(),
                richtung: Prognoserichtung::Steigt,
                handelstage: 3,
                ereignis_nr: 1,
                begruendung: "Konkrete Wirkung".into(),
                widerlegung: "Neue Gegenbelege beachten".into(),
            }),
        }
    }
    fn pruefen(&mut self, _: AufrufErlaubnis, _: &Lage<'_>, _: &Vorschlag) -> Urteil {
        Urteil {
            verwertbar: false,
            zustimmung: false,
            begruendung: "Keine Handelsprüfung in der Vorbereitung".into(),
            abgelehnt: None,
        }
    }
}
fn modelle() -> Result<(Modell, Modell, Fragen), String> {
    let fragen = Rc::new(RefCell::new(Vec::new()));
    let isin = depot_kern::Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
    Ok((
        Modell {
            wer: BeraterId::Dachs,
            fragen: fragen.clone(),
            isin: isin.clone(),
        },
        Modell {
            wer: BeraterId::Maus,
            fragen: fragen.clone(),
            isin,
        },
        fragen,
    ))
}
fn nachricht(j: &mut Journal, wann: Zeitpunkt, abruf: Zeitpunkt, text: &str) -> Result<(), String> {
    let b = NachrichtBeleg::neu("rss-test", abruf, b"rohe Quelle", wann, text)?;
    j.belege_nachricht(&b)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
}

/// Gegenprobe P40 (#312-4): Bezahlte Vorarbeit steht vor den Nachrichten des Tages. Die
/// Frage kürzt am Ende, die Hypothese kommt also auch bei vielen Nachrichten an.
#[test]
fn vorarbeit_vor_nachrichten() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let t = zeit(7)?;
    nachricht(&mut j, t, t, "Politisches Ereignis am Samstag")?;
    let (mut dachs, mut maus, _) = modelle()?;
    vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    let montag = datum(2026, 11, 9)?;
    let frueh = Zeitpunkt::frankfurt(montag, 8, 0, 0).ok_or("Zeit")?;
    for n in 0..40 {
        nachricht(
            &mut j,
            frueh,
            frueh,
            &format!("Montagsmeldung {n} {}", "x".repeat(700)),
        )?;
    }
    let lage = weltlage_am(j.stand(), montag, zeit(9)?);
    let hypothese = lage
        .iter()
        .position(|s| s.contains("Frühere KI-Hypothese"))
        .ok_or("Hypothese fehlt")?;
    let erste_meldung = lage
        .iter()
        .position(|s| s.contains("Montagsmeldung"))
        .ok_or("Meldung fehlt")?;
    assert!(hypothese < erste_meldung, "{lage:?}");
    assert!(
        lage.iter()
            .skip(erste_meldung)
            .all(|s| !s.contains("Hypothese"))
    );
    Ok(())
}

#[test]
fn zwei_unabhaengige_erstmeinungen_ohne_handelszustand_und_ohne_wiederholung() -> Result<(), String>
{
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let t = zeit(7)?;
    nachricht(&mut j, t, t, "Politisches Ereignis am Samstag")?;
    let (mut dachs, mut maus, fragen) = modelle()?;
    vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    assert_eq!(fragen.borrow().len(), 2);
    assert_eq!(
        fragen.borrow().first().map(|(_, e)| e),
        fragen.borrow().last().map(|(_, e)| e)
    );
    assert!(
        !fragen
            .borrow()
            .last()
            .is_some_and(|(_, e)| e.iter().any(|s| s.contains("Dachs-Erstmeinung")))
    );
    assert_eq!(j.stand().seit_abschluss(), 0);
    assert!(j.stand().toepfe().is_empty() && j.stand().auftraege().is_empty());
    assert!(j.stand().abrechnungstag().is_none());
    assert_eq!(j.stand().ki().buchungen().len(), 2);
    assert!(
        j.stand()
            .vorbereitungen()
            .last()
            .is_some_and(depot_journal::Vorbereitung::abgeschlossen)
    );
    let vorher = j.bestaetigt();
    drop(j);
    let mut j = ort.journal()?;
    vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    assert_eq!(vorher, j.bestaetigt());
    assert_eq!(fragen.borrow().len(), 2);
    let montag = datum(2026, 11, 9)?;
    assert!(
        weltlage_am(j.stand(), montag, zeit(9)?)
            .iter()
            .any(|s| s.contains("Frühere KI-Hypothese"))
    );
    assert!(
        !weltbelege_am(j.stand(), montag, zeit(9)?)
            .iter()
            .any(|s| s.contains("Erstmeinung"))
    );
    assert!(
        !weltlage_am(j.stand(), datum(2026, 11, 13)?, zeit(13)?)
            .iter()
            .any(|s| s.contains("Frühere KI-Hypothese")),
        "Hypothesen verfallen nach ihrem Horizont"
    );
    // Die reguläre Montagsreservierung folgt ohne Zyklus-Ruecksprung.
    assert!(
        j.reserviere(BeraterId::Dachs, montag, tagnummer(montag).ok_or("Zyklus")?)
            .is_ok()
    );
    Ok(())
}

#[test]
fn unterbrechung_nach_reservierung_fragt_nach_neustart_niemanden_nochmal() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let t = zeit(7)?;
    nachricht(&mut j, t, t, "Ereignis")?;
    let fuer = naechster_handelstag(t.datum().ok_or("Datum")?).ok_or("Handelstag")?;
    j.starte_vorbereitung(t, fuer, vec!["Nachricht Ereignis".into()])
        .map_err(|e| format!("{e:?}"))?;
    let _ = j
        .reserviere_vorbereitung(t, BeraterId::Dachs)
        .map_err(|e| format!("{e:?}"))?;
    let vorher = j.bestaetigt();
    drop(j);
    let mut j = ort.journal()?;
    let (mut dachs, mut maus, fragen) = modelle()?;
    vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    assert!(fragen.borrow().is_empty());
    assert_eq!(vorher, j.bestaetigt());
    assert_eq!(j.stand().ki().buchungen().len(), 1);
    assert_eq!(j.stand().seit_abschluss(), 0);
    assert!(
        j.stand()
            .vorbereitungen()
            .last()
            .is_some_and(|p| !p.abgeschlossen())
    );
    Ok(())
}

#[test]
fn erschoepftes_monatsbudget_verhindert_auch_vorbereitungsaufrufe() -> Result<(), String> {
    let ort = Ort::neu()?;
    let inhalt = depot_journal::inhalt_fuer(&[
        (Art::KiGrenzen, &"0".repeat(64)),
        (Art::Ki, "Dachs;2026-11-01;1;2000"),
        (Art::Ki, "Maus;2026-11-01;1;2000"),
    ]);
    fs::write(ort.0.join("daten/journal.txt"), &inhalt).map_err(|e| e.to_string())?;
    fs::write(
        ort.0.join("daten/journal.vermerk"),
        depot_journal::vermerk_fuer(&inhalt, 0).ok_or("Vermerk")?,
    )
    .map_err(|e| e.to_string())?;
    let mut j = ort.journal()?;
    j.schliesse_ab(datum(2026, 11, 23)?, Cent(500_000), &"a".repeat(64))
        .map_err(|e| format!("{e:?}"))?;
    let t = zeit(28)?;
    nachricht(&mut j, t, t, "Neues Ereignis")?;
    let vorher = j.stand().ki().buchungen().len();
    let (mut dachs, mut maus, fragen) = modelle()?;
    vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    assert!(fragen.borrow().is_empty());
    assert_eq!(j.stand().ki().buchungen().len(), vorher);
    let p = j.stand().vorbereitungen().last().ok_or("Vorbereitung")?;
    assert_eq!(p.antworten.len(), 2);
    assert!(
        p.antworten
            .iter()
            .all(|a| !a.gefragt && a.text.contains("Kostenschutz"))
    );
    Ok(())
}

#[test]
fn samstag_und_boersenfeiertag_bleiben_bekannt_aber_spaeterer_abruf_nicht() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let freitag = Zeitpunkt::neu(datum(2026, 4, 3)?, 12, 0, 0).ok_or("Zeit")?;
    let samstag = Zeitpunkt::neu(datum(2026, 4, 4)?, 12, 0, 0).ok_or("Zeit")?;
    let montag = Zeitpunkt::neu(datum(2026, 4, 6)?, 12, 0, 0).ok_or("Zeit")?;
    nachricht(&mut j, freitag, samstag, "Ereignis am Karfreitag")?;
    nachricht(&mut j, samstag, samstag, "Ereignis am Samstag")?;
    nachricht(&mut j, freitag, montag, "Erst am Montag bekannt geworden")?;
    let aus = weltbelege_am(j.stand(), datum(2026, 4, 6)?, samstag);
    assert!(aus.iter().any(|s| s.contains("Karfreitag")));
    assert!(aus.iter().any(|s| s.contains("Samstag")));
    assert!(!aus.iter().any(|s| s.contains("Erst am Montag")));
    Ok(())
}

#[test]
fn journal_lehnt_umwege_doppelte_reservierung_und_falsche_mitwirkung_ab() -> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let t = zeit(7)?;
    assert!(
        j.anhaengen(Art::Vorbereitung, "gefälschte Buchung")
            .is_err()
    );
    assert!(
        j.starte_vorbereitung(zeit(6)?, datum(2026, 11, 9)?, vec!["Ereignis".into()])
            .is_err()
    );
    j.starte_vorbereitung(t, datum(2026, 11, 9)?, vec!["Ereignis".into()])
        .map_err(|e| format!("{e:?}"))?;
    assert!(j.reserviere_vorbereitung(t, BeraterId::Dachs).is_ok());
    assert!(j.reserviere_vorbereitung(t, BeraterId::Dachs).is_err());
    assert!(
        j.belege_vorbereitungsantwort(
            t,
            VorbereitungsAntwort {
                zeit: t,
                berater: BeraterId::Maus,
                gefragt: true,
                verwertbar: true,
                text: "erfunden".into(),
                prognose: None
            }
        )
        .is_err()
    );
    assert_eq!(j.stand().ki().buchungen().len(), 1);
    let vorher = j.bestaetigt();
    drop(j);
    let j = ort.journal()?;
    assert_eq!(vorher, j.bestaetigt());
    Ok(())
}

#[test]
fn journalsperre_ueber_eine_sekunde_beim_start_wird_ohne_neue_reservierung_abgewartet()
-> Result<(), String> {
    let ort = Ort::neu()?;
    let mut j = ort.journal()?;
    let t = zeit(7)?;
    nachricht(&mut j, t, t, "Ereignis")?;
    let freigabe = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1300));
        drop(j);
    });
    let (mut dachs, mut maus, fragen) = modelle()?;
    depot_sim::vorbereitung::lauf(&ort.0, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
    freigabe.join().map_err(|_| "Freigabe-Thread")?;
    assert_eq!(fragen.borrow().len(), 2);
    assert_eq!(ort.journal()?.stand().ki().buchungen().len(), 2);
    Ok(())
}

#[test]
fn rss_abrufe_aus_altem_und_neuem_sammler_blockieren_die_vorbereitung_nicht() -> Result<(), String>
{
    for alt in [true, false] {
        let ort = Ort::neu()?;
        let t = zeit(8)?;
        let tag = t.datum().ok_or("Datum")?;
        {
            let mut j = ort.journal()?;
            if alt {
                j.beobachte(tag, &format!("rss-abruf: tagesschau;{}", t.sekunden()))
                    .map_err(|e| format!("{e:?}"))?;
            } else {
                j.belege_rss_abruf("tagesschau", t)
                    .map_err(|e| format!("{e:?}"))?;
            }
            nachricht(&mut j, t, t, "Erfundenes politisches Ereignis am Sonntag")?;
        }
        let mut j = ort.journal()?;
        let (mut dachs, mut maus, fragen) = modelle()?;
        vorbereiten(&mut j, t, &universum()?, &mut dachs, &mut maus, || Some(t))?;
        assert_eq!(fragen.borrow().len(), 2);
        assert!(
            j.stand()
                .vorbereitungen()
                .last()
                .is_some_and(depot_journal::Vorbereitung::abgeschlossen)
        );
        assert_eq!(j.stand().seit_abschluss(), 0);
        assert!(j.stand().toepfe().is_empty() && j.stand().auftraege().is_empty());
    }
    Ok(())
}

#[test]
fn offenes_update_verhindert_vorbereitung_ohne_journalaenderung() -> Result<(), String> {
    let ort = Ort::neu()?;
    let pfad = ort.0.join("daten/journal.txt");
    let vorher = fs::read(&pfad).map_err(|e| e.to_string())?;
    fs::write(ort.0.join("daten/update_offen.txt"), "Probe").map_err(|e| e.to_string())?;
    let (mut dachs, mut maus, fragen) = modelle()?;
    let t = zeit(8)?;
    let e =
        depot_sim::vorbereitung::lauf(&ort.0, t, &universum()?, &mut dachs, &mut maus, || Some(t));
    assert!(e.is_err_and(|e| e.contains("Update")));
    assert!(fragen.borrow().is_empty());
    assert_eq!(fs::read(pfad).map_err(|e| e.to_string())?, vorher);
    Ok(())
}

struct VorschauModell {
    wer: BeraterId,
    gesehen: Vec<String>,
    kurstag: Option<Datum>,
    ausfall: bool,
    schlopfmodell: Option<String>,
}

impl Berater for VorschauModell {
    fn setze_schlopfmodell(&mut self, modell: Option<depot_sim::schlopfmodell::Beratung>) {
        self.schlopfmodell = modell.map(|m| m.frage());
    }

    fn vorschlagen(&mut self, e: AufrufErlaubnis, l: &Lage<'_>) -> Antwort {
        assert_eq!(e.buchung().berater, self.wer);
        self.gesehen = l.ereignisse.to_vec();
        self.kurstag = l.kurse.alle().next().map(|(_, kurs)| kurs.handelstag());
        Antwort {
            halten: std::collections::BTreeMap::new(),
            prognose: None,
            verwertbar: !self.ausfall,
            einschaetzung: if self.ausfall {
                "Anbieter nicht erreichbar"
            } else {
                "Bargeld behalten"
            }
            .into(),
            vorschlag: (!self.ausfall).then(|| Vorschlag {
                erwartung_bp: std::collections::BTreeMap::new(),
                berater: self.wer,
                zielgewichte_bp: std::collections::BTreeMap::new(),
                begruendung: std::collections::BTreeMap::new(),
                limit_bp: std::collections::BTreeMap::new(),
                stopp_bp: std::collections::BTreeMap::new(),
                belege: std::collections::BTreeMap::new(),
                park: None,
            }),
        }
    }

    fn pruefen(&mut self, _: AufrufErlaubnis, _: &Lage<'_>, _: &Vorschlag) -> Urteil {
        Urteil {
            verwertbar: false,
            zustimmung: false,
            begruendung: "Unerwartete Zweitmeinung".into(),
            abgelehnt: None,
        }
    }

    fn kann_abstimmen(&self) -> bool {
        true
    }
}

#[test]
fn wochenend_vorschau_bucht_nur_kosten_und_fragt_bei_bargeld_nicht_weiter() -> Result<(), String> {
    use depot_kern::{Herkunft, Kurs};
    use depot_sim::vorschau::lauf;

    for ausfall in [false, true] {
        let ort = Ort::neu()?;
        let mut j = ort.journal()?;
        let sonntag = zeit(15)?;
        let isin = depot_kern::Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let freitag = datum(2026, 11, 13)?;
        for tag in [12, 13] {
            let handelstag = datum(2026, 11, tag)?;
            let schluss = Zeitpunkt::frankfurt(handelstag, 17, 35, 0).ok_or("Schluss")?;
            let abruf = Zeitpunkt::frankfurt(handelstag, 17, 41, 0).ok_or("Abruf")?;
            let k = Kurs::neu(Cent(12_300), "EUR", handelstag, schluss, Herkunft::Quelle)
                .map_err(|e| format!("{e:?}"))?;
            let beleg = KursBeleg::neu("alphavantage", abruf, b"Kurs", isin.clone(), k)?;
            j.belege_kurs(&beleg).map_err(|e| format!("{e:?}"))?;
        }
        if !ausfall {
            for id in [depot_kern::TopfId::A, depot_kern::TopfId::B] {
                let topf =
                    depot_kern::Topf::neu(id, Cent(500_000)).map_err(|e| format!("{e:?}"))?;
                j.setze_topf(&topf).map_err(|e| format!("{e:?}"))?;
            }
            let abdruck = j.bestaetigt().1;
            j.schliesse_ab(freitag, Cent(1_000_000), &abdruck)
                .map_err(|e| format!("{e:?}"))?;
        }
        let depot_vorher = j.stand().toepfe().clone();
        nachricht(&mut j, sonntag, sonntag, "Neues Ereignis am Sonntag")?;
        let beleg = u64::try_from(j.eintraege().len())
            .map_err(|e| e.to_string())?
            .saturating_add(1);
        let (bytes, hash) = j.bestaetigt();
        let daten = ort.0.join("daten");
        fs::write(daten.join("neuroschlopf.txt"), "an\n").map_err(|e| e.to_string())?;
        fs::write(daten.join("schlopfmodell.json"), format!("{{\"version\":1,\"beratungsstand\":{},\"journal\":{{\"bytes\":{bytes},\"hash\":\"{hash}\"}},\"quellen\":[{beleg}]}}", sonntag.sekunden())).map_err(|e| e.to_string())?;
        let spaeter = zeit(16)?;
        nachricht(&mut j, spaeter, spaeter, "Nach dem Start veröffentlicht")?;
        drop(j);
        let mut dachs = VorschauModell {
            wer: BeraterId::Dachs,
            gesehen: Vec::new(),
            kurstag: None,
            ausfall: false,
            schlopfmodell: None,
        };
        let mut maus = VorschauModell {
            wer: BeraterId::Maus,
            gesehen: Vec::new(),
            kurstag: None,
            ausfall,
            schlopfmodell: None,
        };
        assert_eq!(
            lauf(&ort.0, sonntag, &universum()?, &mut dachs, &mut maus).is_err(),
            ausfall
        );
        assert_eq!(dachs.kurstag, Some(freitag));
        assert_eq!(maus.kurstag, Some(freitag));
        assert_eq!(dachs.gesehen, maus.gesehen);
        assert_eq!(dachs.schlopfmodell, maus.schlopfmodell);
        assert!(
            dachs
                .schlopfmodell
                .as_deref()
                .is_some_and(|m| m.contains("Neues Ereignis am Sonntag"))
        );
        assert!(
            maus.gesehen
                .iter()
                .any(|e| e.contains("Neues Ereignis am Sonntag"))
        );
        assert!(maus.gesehen.iter().all(|e| !e.contains("Nach dem Start")));
        let j = ort.journal()?;
        assert_eq!(j.stand().seit_abschluss(), 0);
        assert_eq!(j.stand().toepfe(), &depot_vorher);
        assert!(j.stand().auftraege().is_empty());
        assert_eq!(
            j.stand().abschluss().map(|a| a.datum),
            (!ausfall).then_some(freitag)
        );
        assert!(!ort.0.join("daten/papierkonto.txt").exists());
        assert_eq!(j.stand().ki().buchungen().len(), 2);
        for (nr, b) in j.stand().ki().buchungen().iter().enumerate() {
            assert_eq!(b.datum, datum(2026, 11, 15)?);
            assert_eq!(
                j.stand().ki().buchungsbeleg(nr),
                Some((KiZweck::Simulation, false))
            );
        }
        let montag = datum(2026, 11, 16)?;
        j.pruefe_ki(
            BeraterId::Dachs,
            montag,
            tagnummer(montag).ok_or("Zyklus")?,
            KiZweck::Erstmeinung,
        )
        .map_err(|e| format!("Montagsreserve: {e:?}"))?;
    }
    Ok(())
}
