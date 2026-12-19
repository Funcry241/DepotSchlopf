//! Der Papiertag: ein echter Handelstag mit Papiergeld.
//!
//! Gleicher Ablauf wie ein Tag der Simulation (`lauf`), aber mit den Schlusskursen, die der
//! Sammler von der freigegebenen Quelle geholt und im Journal belegt hat, und mit den belegten
//! Terminen als Ereignissen. Gehandelt wird nur auf dem Papierkonto; einen anderen Broker gibt
//! es nicht. Echtes Geld erreicht dieser Ablauf nie.
//!
//! **Kurse:** Nur Belege mit Herkunft `Quelle` zaehlen. Der Handelstag ist der juengste belegte
//! Tag; er muss der heutige sein, sonst Halt: Ein Tag wird nie mit Kursen eines anderen Tages
//! entschieden. Je Wert gilt der zuletzt belegte Kurs des Handelstags; der Vergleichskurs ist
//! der zuletzt belegte Kurs des juengsten Tages davor. Das Alter eines Kurses misst sich an
//! seinem eigenen Abruf, denn Werte verschiedener Boersen werden je kurz nach ihrem Schluss
//! abgerufen (Wolfgang, 05.11.2026). Geprueft wie im Sammler
//! (`waehle_tageswerte`): Pflicht sind nur die gehaltenen Werte. Ein Kandidat ohne gueltigen
//! Kurs ist heute nicht handelbar; er faellt aus dem Universum des Tages, und der Grund steht
//! unter `Auswahl` im Journal. Faellt die Pruefung eines gehaltenen Werts oder des Abrufs durch,
//! oder bleibt kein Wert handelbar, faellt der Zyklus aus, und niemand wird gefragt.
//!
//! **Einmal je Tag:** Vor allem anderen gleicht der Kontowaechter Journal und Papierkonto ab;
//! jede Abweichung ist Halt, auch fuer einen schon abgeschlossenen Tag (K23-02). Ist der
//! Handelstag danach schon abgeschlossen, geschieht nichts. Ein angefangener Tag haelt an wie in
//! der Simulation; niemand wird neu gefragt.
//!
//! **Ausführung:** Bestätigte Orders haben eine feste Schlusszeit. Der belegte Kurs genau
//! zu dieser Zeit wird am Limit geprüft und kann nach einem ausgefallenen Handelstag
//! nachgeholt werden. Ohne passenden Schlusskurs verfällt die Order, sobald ein späterer
//! verwendbarer Kurs vorliegt.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::{Journal, KursBeleg, NachrichtBeleg, PapierHalt, Stand};
use depot_kern::{
    Cent, Datum, Grenzen, Herkunft, Isin, Kurs, Kurse, Rundung, Topf, Universum, Zeitpunkt,
};
use depot_regelwerk::{waehle_morgenwerte, waehle_tageswerte};
use sha2::{Digest, Sha256};

use crate::lauf::{
    Beteiligte, LaufFehler, Modellreserve, Zyklus, depotwert, ein_tag, gleiche_papierkonto_ab,
    halt, journal, rechnung,
};
use crate::papier::Broker;
use crate::szenario::{Berater, Tag};

const FASSUNG: &str = "depot_sim-papiertag-v3";
const PAPIERTAG: &str = "Papiertag";
/// Unter diesem Namen stehen Kandidaten, die heute nicht handelbar sind.
pub const AUSWAHL: &str = "Auswahl";
/// Termine so viele Tage voraus gehen als Ereignisse an die Berater.
const TERMINE_VORAUS_TAGE: i64 = 30;
const SEKUNDEN_JE_TAG: i64 = 86_400;
/// Hoechstens so viele belegte Nachrichten gehen in die Lage, die neuesten. So bleibt die Frage
/// an die Berater unter ihrem Deckel.
pub const MAX_NACHRICHTEN_LAGE: usize = 30;

/// Wie der Papiertag ausging.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ausgang {
    /// Der Tag ist abgeschlossen.
    Abgeschlossen { datum: Datum, hoechststand: Cent },
    /// Der Handelstag war schon abgeschlossen; nichts geschah.
    SchonAbgeschlossen(Datum),
}

/// Die Kurse fuer einen Papiertag, aus den Belegen des Journals.
#[derive(Clone, Debug)]
pub struct Tageskurse {
    pub handelstag: Datum,
    pub heute: Kurse,
    pub vortag: Kurse,
}

fn tagesbeginn(d: Datum) -> Option<i64> {
    Zeitpunkt::neu(d, 0, 0, 0).map(Zeitpunkt::sekunden)
}

/// Nummer des Tages seit 1970: steigt von Tag zu Tag, wie der Kostenschutz es verlangt. Der
/// Papiertag fragt die Berater im Zyklus mit dieser Nummer; die Anzeige des KI-Budgets prueft
/// mit derselben.
pub fn tagnummer(d: Datum) -> Option<u32> {
    let s = tagesbeginn(d)?;
    u32::try_from(s.checked_div(SEKUNDEN_JE_TAG)?).ok()
}

/// Baut aus den Kursbelegen des Journals die Kurse des juengsten Handelstags und seines
/// Vortags, nur fuer Werte des Universums und nur mit Herkunft `Quelle`.
///
/// # Errors
/// `Halt`, wenn kein Kurs belegt ist oder die Kurse sich nicht zusammenfassen lassen.
pub fn tageskurse(stand: &Stand, universum: &Universum) -> Result<Tageskurse, LaufFehler> {
    tageskurse_bis(stand, universum, None)
}

/// Kurse am belegten Stichtag. Fuer einen Tag ohne Papiertag dient der Tagesabschluss als
/// Obergrenze der Kursdiagnose. Fuer ein historisches Wiederabspielen gilt `papiertag_wiederabspielen`.
///
/// # Errors
/// `Halt`, wenn es fuer `tag` keine Kurse gab; sonst wie `tageskurse`.
pub fn tageskurse_am(
    stand: &Stand,
    universum: &Universum,
    tag: Datum,
) -> Result<Tageskurse, LaufFehler> {
    let ende = stand
        .wissensstichtag(tag)
        .or_else(|| Zeitpunkt::frankfurt(tag, 23, 59, 59))
        .ok_or_else(|| halt(format!("Kein Tagesende für den {}", datum_text(tag))))?;
    if stand
        .wissensstichtag(tag)
        .is_some_and(depot_kern::liste::morgenlauf)
    {
        return morgenkurse(stand, universum, ende);
    }
    let k = tageskurse_aus(
        stand
            .kurse_bis_stichtag(tag)
            .unwrap_or_else(|| stand.kurse()),
        universum,
        Some(ende),
    )?;
    if k.handelstag != tag {
        return Err(halt(format!(
            "Am {} lagen keine Schlusskurse dieses Tages vor",
            datum_text(tag)
        )));
    }
    Ok(k)
}

pub(crate) fn tageskurse_bis(
    stand: &Stand,
    universum: &Universum,
    bis: Option<Zeitpunkt>,
) -> Result<Tageskurse, LaufFehler> {
    tageskurse_aus(stand.kurse(), universum, bis)
}

fn tageskurse_aus(
    belege: &[KursBeleg],
    universum: &Universum,
    bis: Option<Zeitpunkt>,
) -> Result<Tageskurse, LaufFehler> {
    let isins: Vec<Isin> = universum.isins().into_iter().collect();
    let belege: Vec<&KursBeleg> = belege
        .iter()
        .filter(|b| b.kurs().herkunft() == Herkunft::Quelle && isins.contains(b.isin()))
        .filter(|b| bis.is_none_or(|bis| b.abruf() <= bis))
        .collect();
    let handelstag = belege
        .iter()
        .map(|b| b.kurs().handelstag())
        .max()
        .ok_or_else(|| halt("Keine Schlusskurse im Journal: zuerst run.cmd kurse"))?;
    // Je Wert der zuletzt belegte Kurs; die Belege stehen in der Reihenfolge ihres Abrufs.
    let mut heute: BTreeMap<&Isin, &KursBeleg> = BTreeMap::new();
    let mut vortag: BTreeMap<&Isin, &KursBeleg> = BTreeMap::new();
    for b in &belege {
        let tag = b.kurs().handelstag();
        if tag == handelstag {
            heute.insert(b.isin(), b);
        } else if vortag
            .get(b.isin())
            .is_none_or(|alt| alt.kurs().handelstag() <= tag)
        {
            vortag.insert(b.isin(), b);
        }
    }
    // Je Wert mit seinem eigenen Abruf: Das Alter misst sich daran (Abruf je Boerse).
    let kurse = |m: &BTreeMap<&Isin, &KursBeleg>| -> Result<Kurse, LaufFehler> {
        let stand = m
            .values()
            .map(|b| b.abruf())
            .max()
            .ok_or_else(|| halt("Kein Kurs für den Vergleich belegt"))?;
        let eintraege: Vec<(Isin, Kurs, Zeitpunkt)> = m
            .iter()
            .map(|(i, b)| ((*i).clone(), b.kurs().clone(), b.abruf()))
            .collect();
        Kurse::mit_abrufen(stand, eintraege).map_err(|e| halt(format!("Kurse: {e:?}")))
    };
    Ok(Tageskurse {
        handelstag,
        heute: kurse(&heute)?,
        vortag: kurse(&vortag)?,
    })
}

/// Kursstand zum Morgenlauf, mit einem eigenen Bezugstag je Börse.
///
/// # Errors
/// Starttag, Bezugskurse oder Vergleichskurse fehlen.
pub fn morgenkurse(
    stand: &Stand,
    universum: &Universum,
    wissen_bis: Zeitpunkt,
) -> Result<Tageskurse, LaufFehler> {
    let (start, ..) = wissen_bis
        .in_frankfurt()
        .ok_or_else(|| halt("Morgendatum fehlt"))?;
    let belege = stand
        .kurse_bis_stichtag(start)
        .filter(|_| stand.wissensstichtag(start) == Some(wissen_bis))
        .unwrap_or_else(|| stand.kurse());
    let erwartete: BTreeMap<_, _> = universum
        .instrumente()
        .iter()
        .filter_map(|w| {
            let tag = depot_kern::liste::boerse_von(&w.isin)?.bezugstag(start)?;
            Some((&w.isin, tag))
        })
        .collect();
    let mut bezug: BTreeMap<&Isin, &KursBeleg> = BTreeMap::new();
    let mut vergleich: BTreeMap<&Isin, &KursBeleg> = BTreeMap::new();
    for b in belege
        .iter()
        .filter(|b| b.abruf() <= wissen_bis && b.kurs().herkunft() == Herkunft::Quelle)
    {
        let tag = b.kurs().handelstag();
        let Some(erwartet) = erwartete.get(b.isin()) else {
            continue;
        };
        if tag <= *erwartet
            && bezug
                .get(b.isin())
                .is_none_or(|alt| alt.kurs().handelstag() <= tag)
        {
            bezug.insert(b.isin(), b);
        }
    }
    for b in belege
        .iter()
        .filter(|b| b.abruf() <= wissen_bis && b.kurs().herkunft() == Herkunft::Quelle)
    {
        let tag = b.kurs().handelstag();
        if bezug
            .get(b.isin())
            .is_some_and(|aktuell| tag < aktuell.kurs().handelstag())
            && vergleich
                .get(b.isin())
                .is_none_or(|alt| alt.kurs().handelstag() <= tag)
        {
            vergleich.insert(b.isin(), b);
        }
    }
    if bezug.is_empty() {
        return Err(halt("Keine belegten Schlusskurse für den Morgenlauf"));
    }
    let kurse = |belege: BTreeMap<&Isin, &KursBeleg>| {
        let zuletzt = belege
            .values()
            .map(|b| b.abruf())
            .max()
            .unwrap_or(wissen_bis);
        Kurse::mit_abrufen(
            zuletzt,
            belege
                .into_iter()
                .map(|(isin, b)| (isin.clone(), b.kurs().clone(), b.abruf()))
                .collect(),
        )
        .map_err(|e| halt(format!("Kurse: {e:?}")))
    };
    Ok(Tageskurse {
        handelstag: start,
        heute: kurse(bezug)?,
        vortag: kurse(vergleich)?,
    })
}

fn datum_text(d: Datum) -> String {
    format!("{:02}.{:02}.{}", d.tag(), d.monat(), d.jahr())
}

/// Die zum Wissensstichtag bekannten Termine und Nachrichten eines Papiertags.
pub fn weltbelege_am(stand: &Stand, handelstag: Datum, wissen_bis: Zeitpunkt) -> Vec<String> {
    let mut aus = termine_am(stand, handelstag, wissen_bis);
    aus.extend(nachrichten(stand, handelstag, wissen_bis));
    aus
}

/// Wortlaut eines Termins in der Frage; die Veröffentlichung selbst ist nicht datiert.
pub fn termin_text(t: &depot_kern::Termin) -> Option<String> {
    Some(format!(
        "Termin {}: {} ({})",
        datum_text(t.zeit().tag()?),
        t.titel(),
        t.verlaesslichkeit().name()
    ))
}

fn termine_am(stand: &Stand, handelstag: Datum, wissen_bis: Zeitpunkt) -> Vec<String> {
    let Some(von) = tagesbeginn(handelstag) else {
        return Vec::new();
    };
    let bis = TERMINE_VORAUS_TAGE
        .checked_mul(SEKUNDEN_JE_TAG)
        .and_then(|d| von.checked_add(d));
    let termine: BTreeMap<_, _> = stand
        .termine_bis_stichtag(handelstag)
        .filter(|_| stand.wissensstichtag(handelstag) == Some(wissen_bis))
        .unwrap_or_else(|| stand.termine())
        .iter()
        .filter(|b| b.abruf() <= wissen_bis)
        .map(|b| (b.termin().kennung(), b))
        .collect();
    let mut aus: Vec<(Datum, String)> = termine
        .values()
        .filter_map(|b| {
            let t = b.termin();
            let tag = t.zeit().tag()?;
            let s = tagesbeginn(tag)?;
            (s >= von && bis.is_some_and(|bis| s <= bis)).then_some(())?;
            Some((tag, termin_text(t)?))
        })
        .collect();
    aus.sort();
    aus.into_iter().map(|(_, t)| t).collect()
}

/// Quellenbelege plus vorher fixierte Hypothesen; diese sind ausdruecklich keine Fakten.
///
/// Reihenfolge (#312-4, P40): Termine, Wochenlehren, frühere Hypothesen, dann Nachrichten. Die
/// Frage kürzt am Ende, wenn der Platz nicht reicht; bezahlte Vorarbeit kommt so immer an. Das
/// Journal vermerkt die Beobachtungen in derselben Reihenfolge, Ereignis- und Belegnummern
/// bleiben damit gleich.
pub fn weltlage_am(stand: &Stand, handelstag: Datum, wissen_bis: Zeitpunkt) -> Vec<String> {
    let mut aus = termine_am(stand, handelstag, wissen_bis);
    aus.extend(crate::wochenrueckschau::sichtbare_lehren(stand, handelstag));
    for p in stand
        .vorbereitungen()
        .iter()
        .filter(|p| p.zeit < wissen_bis && p.fuer <= handelstag)
        .rev()
    {
        let alter = (0..=64)
            .filter_map(|n| p.fuer.plus_tage(n))
            .take_while(|d| *d <= handelstag)
            .filter(|d| depot_kern::liste::handelstag(*d))
            .count();
        for a in p
            .antworten
            .iter()
            .filter(|a| a.verwertbar && a.zeit <= wissen_bis)
        {
            let gueltig = a.prognose.as_ref().map_or(p.fuer == handelstag, |w| {
                alter <= usize::from(w.handelstage)
            });
            if !gueltig {
                continue;
            }
            aus.push(format!(
                "Frühere KI-Hypothese {:?} für {} (kein Quellenbeleg, neu prüfen): {}",
                a.berater, p.fuer, a.text
            ));
            if let Some(w) = &a.prognose
                && let Some(e) = w
                    .ereignis_nr
                    .checked_sub(1)
                    .and_then(|n| p.ereignisse.get(n))
            {
                aus.push(format!("Frühere Hypothese {:?}: {} {:?}; Wirkung: {}; Widerlegung/Beobachtung: {}. Ursprünglicher Beleg: {}", a.berater, w.isin, w.richtung, w.begruendung, w.widerlegung, e));
            }
        }
    }
    aus.extend(nachrichten(stand, handelstag, wissen_bis));
    aus
}

/// Die belegten Nachrichten (R40), seit Beginn des vorherigen Handelstags bis zum Ende des
/// Handelstags (UTC): hoechstens `MAX_NACHRICHTEN_LAGE`, die neueste zuerst. Wird es dem
/// Berater zu viel, faellt so die aelteste weg.
fn nachrichten(stand: &Stand, handelstag: Datum, wissen_bis: Zeitpunkt) -> Vec<String> {
    nachrichtenbelege_am(stand, handelstag, wissen_bis)
        .into_iter()
        .filter_map(nachricht_text)
        .collect()
}

pub fn nachrichtenbelege_am(
    stand: &Stand,
    handelstag: Datum,
    wissen_bis: Zeitpunkt,
) -> Vec<&NachrichtBeleg> {
    nachrichtenbelege(stand, handelstag, wissen_bis, true)
}

/// Nachrichten für die Anlasserkennung und Gemini. SEC-Meldungen sind reine Zusatzbelege
/// der Hauptfrage und zählen hier auch bei der Vorauswahl und bei den Deckeln nicht mit.
pub fn nachrichtenbelege_ohne_sec_am(
    stand: &Stand,
    handelstag: Datum,
    wissen_bis: Zeitpunkt,
) -> Vec<&NachrichtBeleg> {
    nachrichtenbelege(stand, handelstag, wissen_bis, false)
}

fn nachrichtenbelege(
    stand: &Stand,
    handelstag: Datum,
    wissen_bis: Zeitpunkt,
    mit_sec: bool,
) -> Vec<&NachrichtBeleg> {
    let aus = kandidaten(stand, handelstag, wissen_bis, mit_sec);
    let werte = depot_kern::liste::beobachtungsliste().unwrap_or_default();
    let bestand = stand.gehalten();
    let mut sortiert: Vec<_> = aus
        .into_iter()
        .map(|n| {
            (
                crate::nachrichtenbezug::bezug(n.text(), &werte).rang(&bestand),
                n,
            )
        })
        .collect();
    sortiert.sort_by_key(|(rang, _)| *rang);
    let mut priorisiert = 0_usize;
    let mut auswahl: Vec<_> = sortiert
        .into_iter()
        .filter_map(|(rang, n)| {
            if rang == 3 {
                return Some(n);
            }
            priorisiert = priorisiert.saturating_add(1);
            (priorisiert <= 20).then_some(n)
        })
        .take(MAX_NACHRICHTEN_LAGE)
        .collect();
    if mit_sec
        && stand.wissensstichtag(handelstag) == Some(wissen_bis)
        && let Some(bericht) = crate::kandidatenschatten::quellengewinn::am(stand, handelstag)
    {
        crate::kandidatenschatten::quellengewinn::ordne(&mut auswahl, &bestand, &werte, &bericht);
    }
    auswahl
}

/// Belegte Schlagzeilenbezüge je Aktie im Frankfurter Abrufzeitraum.
pub fn schlagzeilen_abdeckung(
    stand: &Stand,
    erster_tag: Datum,
    letzter_tag: Datum,
    wissen_bis: Zeitpunkt,
) -> Result<(BTreeSet<Isin>, usize), String> {
    let mut werte = depot_kern::liste::beobachtungsliste()?;
    werte.retain(|w| !depot_kern::liste::ETF_ISIN.contains(&w.isin.als_str()));
    let zeitraum = erster_tag..=letzter_tag;
    let abgedeckt = stand
        .nachrichten()
        .iter()
        .filter(|n| {
            n.abruf() <= wissen_bis
                && n.abruf()
                    .frankfurt_tag()
                    .is_some_and(|d| zeitraum.contains(&d))
                && !depot_kern::quelle::kapitalmeldung(n.quelle())
                && n.quelle() != depot_journal::splitverdacht::ENTWARNUNG
        })
        .flat_map(|n| {
            let titel = n
                .text()
                .rsplit_once(" | https://")
                .map_or(n.text(), |(titel, _)| titel);
            crate::nachrichtenbezug::bezug(titel, &werte).werte
        })
        .map(|w| w.isin.clone())
        .collect();
    Ok((abgedeckt, werte.len()))
}

pub fn nachricht_text(n: &NachrichtBeleg) -> Option<String> {
    nachricht_anzeige(n.zeit(), n.quelle(), n.text())
}

pub fn nachricht_anzeige(zeit: Zeitpunkt, quelle: &str, text: &str) -> Option<String> {
    let werte = depot_kern::liste::beobachtungsliste().unwrap_or_default();
    let markierung = crate::nachrichtenbezug::bezug(text, &werte).markierung();
    Some(format!(
        "{}{markierung}",
        nachricht_ohne_markierung(zeit, quelle, text)?
    ))
}

/// Unveränderlicher Quellenwortlaut einschließlich Zeit und Quelle, vor der veränderlichen Wertezuordnung.
pub fn nachricht_ohne_markierung(zeit: Zeitpunkt, quelle: &str, text: &str) -> Option<String> {
    let (h, m, _) = zeit.uhrzeit()?;
    let d = zeit.datum()?;
    Some(format!(
        "Nachricht {} {h:02}:{m:02} UTC ({quelle}): {text}",
        datum_text(d)
    ))
}

fn feld(h: &mut Sha256, text: &str) {
    h.update(text.len().to_string().as_bytes());
    h.update(b":");
    h.update(text.as_bytes());
    h.update(b";");
}

/// Abdruck des Tages: haengt am Abdruck des letzten Abschlusses und an allen Kursen und
/// Ereignissen, mit denen entschieden wird.
fn abdruck(vorher: Option<&str>, tag: &Tag, vortag: &Kurse, wissen_bis: Zeitpunkt) -> String {
    let mut h = Sha256::new();
    feld(&mut h, FASSUNG);
    feld(&mut h, vorher.unwrap_or("anfang"));
    feld(&mut h, &datum_text(tag.datum));
    feld(&mut h, &wissen_bis.to_string());
    for k in [&tag.kurse, vortag] {
        feld(&mut h, &k.stand().sekunden().to_string());
        for (isin, kurs) in k.alle() {
            feld(&mut h, isin.als_str());
            feld(&mut h, &kurs.preis().cent_text());
            feld(&mut h, &kurs.zeitpunkt().sekunden().to_string());
        }
        feld(&mut h, "ende-kurse");
    }
    for e in &tag.ereignisse {
        feld(&mut h, e);
    }
    h.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Die Kurse eines Papiertags: die belegten Schlusskurse, nur wenn ihr Handelstag `heute` ist.
///
/// # Errors
/// `Halt` ohne Kurse von heute; sonst wie `tageskurse`.
pub fn kurse_von_heute(
    stand: &Stand,
    universum: &Universum,
    heute: Datum,
) -> Result<Tageskurse, LaufFehler> {
    pruefe_kurstag(tageskurse(stand, universum)?, heute)
}

fn pruefe_kurstag(k: Tageskurse, heute: Datum) -> Result<Tageskurse, LaufFehler> {
    if k.handelstag != heute {
        return Err(halt(format!(
            "Die neuesten Schlusskurse sind vom {}, heute ist der {}: Ein Tag wird nur mit \
             seinen eigenen Kursen entschieden. Für den Morgenlauf zuerst Kurse im Morgenfenster abrufen",
            datum_text(k.handelstag),
            datum_text(heute)
        )));
    }
    Ok(k)
}

/// Wo das Journal zu einem Handelstag steht, ohne Konto und ohne etwas zu schreiben.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tageslage {
    /// Der Tag kann beginnen.
    Offen,
    /// Notbremse: Nur bereits offene Verkaeufe koennen ausgefuehrt werden.
    NurSchutzverkaeufe,
    /// Schutzverkaeufe sind erledigt; der Papiertag kann den Wiederanlauf pruefen.
    WartetAufWiederanlauf,
    /// Der Tag ist schon abgeschlossen.
    Abgeschlossen(Datum),
}

/// Prueft, ob ein Papiertag fuer `handelstag` beginnen kann. Der Papiertag selbst prueft genau
/// so, nach dem Abgleich mit dem Konto; die Anzeige zeigt damit dieselben Gruende.
///
/// # Errors
/// `Halt`, wenn der letzte Abschluss nach dem Handelstag liegt oder ein Tag angefangen ist.
pub fn tageslage(stand: &Stand, handelstag: Datum) -> Result<Tageslage, LaufFehler> {
    if let Some(a) = stand.abschluss() {
        if a.datum == handelstag {
            if stand.papier_verlustsperre_aktiv() {
                return Err(halt(PapierHalt::Gesamtverlust.meldung()));
            }
            if stand.notbremse_aktiv() {
                return Err(halt("Notbremse aktiv; keine neuen Aufträge"));
            }
            return Ok(Tageslage::Abgeschlossen(a.datum));
        }
        if a.datum > handelstag {
            return Err(halt(format!(
                "Letzter Abschluss am {} liegt nach dem Handelstag {}",
                datum_text(a.datum),
                datum_text(handelstag)
            )));
        }
    }
    if stand.seit_abschluss() > 0 {
        return Err(halt(format!(
            "{} Einträge nach dem letzten Abschluss: ein Tag ist angefangen und nicht \
             abgeschlossen. Halt bis zur Prüfung; niemand wird neu gefragt",
            stand.seit_abschluss()
        )));
    }
    if stand.notbremse_aktiv() {
        if stand.offene_auftraege().next().is_none() && stand.gehalten().is_empty() {
            if stand.papier_verlustsperre_aktiv() {
                return Err(halt(PapierHalt::Gesamtverlust.meldung()));
            }
            return Ok(Tageslage::WartetAufWiederanlauf);
        }
        return Ok(Tageslage::NurSchutzverkaeufe);
    }
    Ok(Tageslage::Offen)
}

/// Rekonstruiert die Quellenlage eines Papiertags zum damals belegten Stichtag, ohne
/// Kontobewegung oder Beratung. Bei aelteren Tagen ohne Stichtag liefert der Aufruf Halt.
pub fn papiertag_wiederabspielen(
    stand: &Stand,
    universum: &Universum,
    tag: Datum,
) -> Result<Tag, LaufFehler> {
    let wissen_bis = stand
        .wissensstichtag(tag)
        .ok_or_else(|| halt(format!("Kein belegter Wissensstichtag für {tag}")))?;
    let kurse = kurse_zum_start(stand, universum, tag, wissen_bis)?;
    let ereignisse = crate::zahlenreaktion::ereignisse(
        stand,
        &kurse.heute,
        wissen_bis,
        weltlage_am(stand, tag, wissen_bis),
    );
    Ok(Tag {
        datum: tag,
        kurse: kurse.heute,
        ereignisse,
    })
}

/// Ein Papiertag. `heute` ist das Datum der Uhr; `start` sind die Toepfe, mit denen ein neues
/// Papierdepot beginnt. `konto` ist das Papierkonto, das unabhaengig vom Journal weiterlebt.
///
/// # Errors
/// `Halt` ohne Kurse von heute, bei einem angefangenen Tag, bei jeder Abweichung zum Konto,
/// bei einem Befund des Waechters und bei jedem Fehler des Journals.
pub fn papiertag(
    j: &mut Journal,
    heute: Datum,
    universum: &Universum,
    start: &[Topf],
    dachs: &mut dyn Berater,
    maus: &mut dyn Berater,
    konto: &mut dyn Broker,
) -> Result<Ausgang, LaufFehler> {
    let mut beteiligte = Beteiligte {
        dachs,
        maus,
        konto,
        mindesteinsatz_bp: 0,
        anlass_pruefen: false,
    };
    papiertag_mit_uhr(j, heute, universum, start, &mut beteiligte, None)
}

fn belegte_lage(
    stand: &Stand,
    universum: &Universum,
    heute: Datum,
    uhr: Option<&dyn Fn() -> Option<Zeitpunkt>>,
) -> Result<(Tageskurse, Zeitpunkt), LaufFehler> {
    let jetzt = match uhr {
        Some(uhr) => uhr().ok_or_else(|| halt("Keine verlässliche Zeit für den Wissensstand"))?,
        // Ein neuer Papiertag ohne reale Uhr dient Szenarien. Seine simulierte Uhr steht
        // beim letzten an diesem Tag bezeugten Abruf.
        None => {
            letzter_abruf_am(stand, heute).ok_or_else(|| halt("Keine Abrufe für den Papiertag"))?
        }
    };
    let wissen_bis = stand.wissensstichtag(heute).unwrap_or(jetzt);
    if wissen_bis > jetzt {
        return Err(halt("Wissensstichtag liegt nach der aktuellen Uhrzeit"));
    }
    let kurse = kurse_zum_start(stand, universum, heute, wissen_bis)?;
    Ok((kurse, wissen_bis))
}

fn kurse_zum_start(
    stand: &Stand,
    universum: &Universum,
    tag: Datum,
    wissen_bis: Zeitpunkt,
) -> Result<Tageskurse, LaufFehler> {
    if depot_kern::liste::morgenlauf(wissen_bis) {
        return pruefe_kurstag(morgenkurse(stand, universum, wissen_bis)?, tag);
    }
    let belege = stand
        .kurse_bis_stichtag(tag)
        .unwrap_or_else(|| stand.kurse());
    pruefe_kurstag(tageskurse_aus(belege, universum, Some(wissen_bis))?, tag)
}

fn letzter_abruf_am(stand: &Stand, tag: Datum) -> Option<Zeitpunkt> {
    stand
        .kurse()
        .iter()
        .map(KursBeleg::abruf)
        .chain(
            stand
                .termine()
                .iter()
                .map(depot_journal::TerminBeleg::abruf),
        )
        .chain(stand.nachrichten().iter().map(NachrichtBeleg::abruf))
        .filter(|zeit| zeit.in_frankfurt().is_some_and(|(d, ..)| d == tag))
        .max()
}

/// Papiertag mit einer Uhr fuer den Zeitpunkt des Versands.
fn tagesauswahl(
    stand: &Stand,
    grenzen: &Grenzen,
    universum: &Universum,
    k: &Tageskurse,
    wissen_bis: Zeitpunkt,
    split: &BTreeMap<Isin, &NachrichtBeleg>,
) -> Result<depot_regelwerk::Tageswerte, LaufFehler> {
    let morgens = depot_kern::liste::morgenlauf(wissen_bis);
    if morgens && !depot_kern::liste::handelstag(k.handelstag) {
        return Err(halt("Morgenlauf nur an einem Börsentag"));
    }
    let mut wahl = if morgens {
        waehle_morgenwerte(
            grenzen,
            universum,
            &stand.gehalten(),
            wissen_bis,
            &k.heute,
            &k.vortag,
        )
    } else {
        waehle_tageswerte(
            grenzen,
            universum,
            &stand.gehalten(),
            k.handelstag,
            &k.heute,
            &k.vortag,
        )
    };
    if !split.is_empty() {
        let betrifft_split = |f: &depot_regelwerk::DatenFehler| {
            f.isin().is_some_and(|isin| split.contains_key(isin))
        };
        wahl.fehler.retain(|f| !betrifft_split(f));
        wahl.gesperrt.retain(|f| !betrifft_split(f));
        wahl.ausgelassen.retain(|f| !betrifft_split(f));
        wahl.universum = Universum::neu(
            wahl.universum
                .instrumente()
                .iter()
                .filter(|i| !split.contains_key(&i.isin))
                .cloned()
                .collect(),
        );
    }
    if morgens && !wahl.fehler.is_empty() {
        return Err(halt(format!(
            "Morgenlauf: Abruf unbrauchbar: {:?}; ausgelassen: {:?}",
            wahl.fehler, wahl.ausgelassen
        )));
    }
    Ok(wahl)
}

/// Bewertung zum Vergleichskurs für gesperrte Positionen. Ein solcher Kurs dient
/// allein der Bewertung, niemals dem Versand oder der Ausführung von Aufträgen.
///
/// # Errors
/// Ein gesperrter Wert hat keinen Vergleichskurs, oder die Kurse sind widersprüchlich.
pub fn bewertungskurse(
    heute: &Kurse,
    vortag: &Kurse,
    gesperrt: &BTreeSet<Isin>,
) -> Result<Kurse, LaufFehler> {
    let mut kurse: Vec<_> = heute
        .alle()
        .filter(|(isin, _)| !gesperrt.contains(*isin))
        .filter_map(|(isin, kurs)| Some((isin.clone(), kurs.clone(), heute.abruf(isin)?)))
        .collect();
    for isin in gesperrt {
        let (kurs, abruf) = vortag
            .eintrag(isin)
            .zip(vortag.abruf(isin))
            .ok_or_else(|| {
                halt(format!(
                    "{isin}: heute gesperrt und ohne Vergleichskurs; Depot nicht bewertbar"
                ))
            })?;
        kurse.push((isin.clone(), kurs.clone(), abruf));
    }
    Kurse::mit_abrufen(heute.stand(), kurse).map_err(|e| halt(format!("Bewertungskurse: {e:?}")))
}

/// Journalpräfix für die beim Tagesabschluss verwendete Ersatzbewertung.
pub const ERSATZKURS: &str = "heute gesperrt: ";

fn handelskurse(heute: &Kurse, gesperrt: &BTreeSet<Isin>) -> Result<Option<Kurse>, LaufFehler> {
    if gesperrt.is_empty() {
        return Ok(None);
    }
    let eintraege = heute
        .alle()
        .filter(|(isin, _)| !gesperrt.contains(*isin))
        .filter_map(|(isin, kurs)| Some((isin.clone(), kurs.clone(), heute.abruf(isin)?)))
        .collect();
    Kurse::mit_abrufen(heute.stand(), eintraege)
        .map(Some)
        .map_err(|e| halt(format!("Handelskurse: {e:?}")))
}

fn splitbewertung(
    stand: &Stand,
    grenzen: &Grenzen,
    universum: &Universum,
    kurse: &Tageskurse,
    wissen_bis: Zeitpunkt,
) -> Result<(depot_regelwerk::Tageswerte, BTreeSet<Isin>, Kurse), LaufFehler> {
    let split = depot_journal::splitverdacht::aktiv(stand, Some(wissen_bis));
    let wahl = tagesauswahl(stand, grenzen, universum, kurse, wissen_bis, &split)?;
    let gehalten = stand.gehalten();
    let gesperrt = wahl
        .gesperrt
        .iter()
        .filter_map(depot_regelwerk::DatenFehler::isin)
        .cloned()
        .chain(split.keys().filter(|i| gehalten.contains(*i)).cloned())
        .collect();
    let vortag = if split.is_empty() {
        kurse.vortag.clone()
    } else {
        depot_journal::splitverdacht::ersetze_kurse(stand, &kurse.vortag, &split, &gehalten)
            .map_err(|e| halt(format!("Split-Bewertung: {e:?}")))?
    };
    Ok((wahl, gesperrt, vortag))
}

fn belege_kursauswahl(
    j: &mut Journal,
    datum: Datum,
    wahl: &depot_regelwerk::Tageswerte,
    gesperrt: &BTreeSet<Isin>,
) -> Result<(), LaufFehler> {
    for f in &wahl.ausgelassen {
        j.begruende(datum, AUSWAHL, &format!("heute nicht handelbar: {f:?}"))
            .map_err(journal)?;
    }
    for fehler in &wahl.gesperrt {
        if let Some(isin) = fehler.isin() {
            j.begruende(datum, AUSWAHL, &format!("{ERSATZKURS}{isin} · {fehler:?}"))
                .map_err(journal)?;
        }
    }
    for isin in gesperrt {
        if !wahl.gesperrt.iter().any(|f| f.isin() == Some(isin)) {
            j.begruende(
                datum,
                AUSWAHL,
                &format!("{ERSATZKURS}{isin} · Xetra-Splitverdacht"),
            )
            .map_err(journal)?;
        }
    }
    Ok(())
}

pub(crate) fn papiertag_mit_uhr(
    j: &mut Journal,
    heute: Datum,
    universum: &Universum,
    start: &[Topf],
    beteiligte: &mut Beteiligte<'_, '_, '_>,
    uhr: Option<&dyn Fn() -> Option<Zeitpunkt>>,
) -> Result<Ausgang, LaufFehler> {
    fuehre_papiertag_aus(
        j,
        heute,
        universum,
        start,
        beteiligte,
        uhr,
        Modellreserve::Aus,
    )
}

pub(crate) fn papiertag_mit_modellreserve(
    j: &mut Journal,
    heute: Datum,
    universum: &Universum,
    start: &[Topf],
    beteiligte: &mut Beteiligte<'_, '_, '_>,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Result<Ausgang, LaufFehler> {
    fuehre_papiertag_aus(
        j,
        heute,
        universum,
        start,
        beteiligte,
        Some(uhr),
        Modellreserve::Belegen,
    )
}

fn schutzabschluss(
    j: &mut Journal,
    z: &Zyklus<'_>,
    hoch: Cent,
    ausgang: Result<Cent, LaufFehler>,
    konto: &mut dyn Broker,
) -> Result<Cent, LaufFehler> {
    match ausgang {
        Err(LaufFehler::SchutzUngewiss(text)) => {
            // Der Bereich bleibt angehalten. Den abgebrochenen Tag nicht erneut beraten,
            // seine bisherigen Buchungen und Verlustgrenzen auch beim Neustart erhalten.
            let wert = depotwert(j.stand().toepfe().values(), z.bewertung, Rundung::Auf)
                .ok_or_else(|| rechnung("Depotwert beim Schutz-Halt"))?;
            let stand = if z.gesperrt.is_empty() {
                hoch.max(wert)
            } else {
                hoch
            };
            j.schliesse_ab(z.tag.datum, stand, z.abdruck)
                .map_err(journal)?;
            if let Some(uhr) = z.uhr {
                crate::lauf::schutzkurs::wiederhole(j, konto, uhr)?;
            }
            Err(halt(text))
        }
        ergebnis => ergebnis,
    }
}

/// Auch bei abgeschlossenem Tag offene Aufträge vor jeder Beratung abgleichen (K23-02).
fn pruefe_wiederanlauf(
    j: &mut Journal,
    tag: Datum,
    konto: &dyn Broker,
    reserve: Modellreserve,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Result<(), LaufFehler> {
    let abweichungen = gleiche_papierkonto_ab(j, tag, konto, reserve, uhr)?;
    if !abweichungen.is_empty() {
        return Err(halt(format!(
            "Kontowächter: {abweichungen:?}. Halt bis zur Prüfung; niemand wird gefragt, \
             nichts gesendet"
        )));
    }
    Ok(())
}

fn beratungsereignisse(
    j: &mut Journal,
    k: &Tageskurse,
    wissen_bis: Zeitpunkt,
) -> Result<Vec<String>, LaufFehler> {
    crate::kandidatenschatten::quellengewinn::festhalten(j, k.handelstag)?;
    Ok(crate::zahlenreaktion::ereignisse(
        j.stand(),
        &k.heute,
        wissen_bis,
        weltlage_am(j.stand(), k.handelstag, wissen_bis),
    ))
}

fn fuehre_papiertag_aus(
    j: &mut Journal,
    heute: Datum,
    universum: &Universum,
    start: &[Topf],
    beteiligte: &mut Beteiligte<'_, '_, '_>,
    uhr: Option<&dyn Fn() -> Option<Zeitpunkt>>,
    ausstiegsreserve: Modellreserve,
) -> Result<Ausgang, LaufFehler> {
    let (mut k, wissen_bis) = belegte_lage(j.stand(), universum, heute, uhr)?;
    crate::splitumbuchung::wiederanlauf(j, beteiligte.konto, wissen_bis).map_err(halt)?;
    crate::splitumbuchung::tiingo_umbuchen(j, beteiligte.konto, &k.heute, wissen_bis)
        .map_err(halt)?;
    crate::splitumbuchung::pruefe_kursbasis(j.stand(), &k.heute).map_err(halt)?;
    k.vortag = crate::splitumbuchung::vergleichskurse(j.stand(), &k.vortag).map_err(halt)?;
    let stand = k.heute.stand();
    let belegte_zeit = || match uhr {
        Some(uhr) => uhr().filter(|zeit| *zeit >= wissen_bis),
        None => Some(stand),
    };
    let neu = j.stand().toepfe().is_empty();
    if !neu {
        pruefe_wiederanlauf(
            j,
            k.handelstag,
            &*beteiligte.konto,
            ausstiegsreserve,
            &belegte_zeit,
        )?;
    }
    if let Tageslage::Abgeschlossen(d) = tageslage(j.stand(), k.handelstag)? {
        return Ok(Ausgang::SchonAbgeschlossen(d));
    }
    let grenzen = Grenzen::standard();
    let (wahl, gesperrt, vortag) = splitbewertung(j.stand(), &grenzen, universum, &k, wissen_bis)?;
    let bewertung = bewertungskurse(&k.heute, &vortag, &gesperrt)?;
    let handelbar = handelskurse(&k.heute, &gesperrt)?;
    let letzter = j.stand().abschluss().cloned();
    j.stelle_um().map_err(journal)?;
    j.belege_wissensstichtag(heute, wissen_bis)
        .map_err(journal)?;
    // Fällige Prognosen werden vor jeder neuen Frage aufgelöst (#114), damit ihr Ergebnis
    // im Lagebild dieses Tages steht.
    j.loese_prognosen_auf().map_err(journal)?;
    let hoch = if neu {
        for t in start {
            j.setze_topf(t).map_err(journal)?;
        }
        depotwert(start.iter(), &k.vortag, Rundung::Auf).ok_or_else(|| rechnung("Startwert"))?
    } else {
        j.stand()
            .papier_waechterreferenz()
            .ok_or_else(|| halt("Töpfe ohne Abschluss im Journal"))?
    };
    let ereignisse = beratungsereignisse(j, &k, wissen_bis)?;
    let tag = Tag {
        datum: k.handelstag,
        kurse: k.heute,
        ereignisse,
    };
    let wechsel = if crate::papiervergleich::auftragswechsel(j.stand()).is_none() {
        format!(" {}", crate::papiervergleich::WECHSEL)
    } else {
        String::new()
    };
    j.begruende(
        tag.datum,
        PAPIERTAG,
        &format!(
            "Papiergeld; Ausführung erst zu einem geprüften Schlusskurs nach Versand. Weltmodell: Wissensstand {wissen_bis}.{wechsel}"
        ),
    )
    .map_err(journal)?;
    belege_kursauswahl(j, tag.datum, &wahl, &gesperrt)?;
    let ab = abdruck(
        letzter.as_ref().map(|a| a.abdruck.as_str()),
        &tag,
        &k.vortag,
        wissen_bis,
    );
    let tag = match handelbar {
        Some(kurse) => Tag { kurse, ..tag },
        None => tag,
    };
    j.belege_kursgrundlage(tag.datum, &tag.kurse)
        .map_err(journal)?;
    if let Some(uhr) = uhr {
        crate::aufwaertsdruck_beleg::belege(j, tag.datum, wissen_bis, uhr)?;
    }
    let nr = tagnummer(tag.datum).ok_or_else(|| rechnung("Tagnummer"))?;
    let z = Zyklus {
        ausstiegsreserve,
        anlass_pruefen: beteiligte.anlass_pruefen,
        grenzen: &grenzen,
        universum: &wahl.universum,
        tag: &tag,
        vortag: &vortag,
        nr,
        abdruck: &ab,
        uhr: Some(&belegte_zeit),
        pruefe_versandfrische: uhr.is_some(),
        vollstaendige_kurse: wahl.ausgelassen.is_empty() && gesperrt.is_empty(),
        gesperrt: &gesperrt,
        bewertung: &bewertung,
    };
    let ausgang = ein_tag(j, &z, hoch, &wahl.fehler, beteiligte);
    let hoechststand = schutzabschluss(j, &z, hoch, ausgang, beteiligte.konto)?;
    Ok(Ausgang::Abgeschlossen {
        datum: tag.datum,
        hoechststand,
    })
}

pub mod replay;

fn kandidaten(
    stand: &Stand,
    handelstag: Datum,
    wissen_bis: Zeitpunkt,
    mit_sec: bool,
) -> Vec<&NachrichtBeleg> {
    let Some(beginn) = tagesbeginn(handelstag) else {
        return Vec::new();
    };
    // Seit dem vorigen echten Handelstag: Samstag und Feiertage duerfen nicht am Montag
    // verschwinden. Veroeffentlichung UND Abruf bleiben am Wissensstichtag begrenzt.
    let von = (1..=31)
        .filter_map(|n: i64| n.checked_neg().and_then(|n| handelstag.plus_tage(n)))
        .find(|d| depot_kern::liste::handelstag(*d))
        .and_then(tagesbeginn);
    let bis = beginn.checked_add(SEKUNDEN_JE_TAG);
    let mut aus: Vec<&NachrichtBeleg> = stand
        .nachrichten_bis_stichtag(handelstag)
        .filter(|_| stand.wissensstichtag(handelstag) == Some(wissen_bis))
        .unwrap_or_else(|| stand.nachrichten())
        .iter()
        .filter(|n| {
            n.abruf() <= wissen_bis
                && (mit_sec || n.quelle() != depot_kern::quelle::QUELLE_SEC)
                && !depot_kern::quelle::kapitalmeldung(n.quelle())
                && n.quelle() != depot_journal::splitverdacht::ENTWARNUNG
        })
        .filter(|n| {
            let s = n.zeit().sekunden();
            von.is_some_and(|von| s >= von) && bis.is_some_and(|bis| s < bis)
        })
        .collect();
    // Ein korrigierter Titel ersetzt nur ältere, am Stichtag bereits bekannte Fassungen.
    aus.sort_by_key(|n| std::cmp::Reverse(n.abruf()));
    let mut urls = BTreeSet::new();
    aus.retain(|n| {
        n.text()
            .rsplit_once(" | ")
            .map(|(_, url)| url)
            .filter(|url| url.starts_with("https://") && !url.chars().any(char::is_whitespace))
            .is_none_or(|url| urls.insert(url))
    });
    aus.sort_by(|a, b| b.zeit().cmp(&a.zeit()).then_with(|| a.text().cmp(b.text())));
    aus
}
