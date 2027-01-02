//! Nur Anzeigen. Keine Schätzung aus offenen Reservierungen oder fehlenden Kursen.
use crate::werkbank::Dienst;
use depot_journal::{
    Art, Stand,
    bereich::{Bereich, Echt},
    ki_einstellungen::{self, KiKontobereich},
};
use depot_kern::{BeraterId, Boerse, Cent, Datum, Zeitpunkt};
use depot_lage::{
    depotverlauf::{Tagespunkt, depotverlauf},
    schattenkandidaten::{Phase, beratungslaeufe, phasenbelege},
};
use std::{
    collections::BTreeSet,
    fmt::Write as _,
    sync::{Arc, PoisonError},
};

#[derive(Default)]
struct Lesesperren {
    papier: std::cell::Cell<bool>,
    echt: std::cell::Cell<bool>,
}

impl Lesesperren {
    // Beim Vergleich werden zwei Lesecaches ineinander gehalten. Erst nach
    // Rückgabe aus der äußeren Lesung die Anzeigesperre nehmen.
    fn vormerken(&self, d: &Dienst) -> bool {
        if self.papier.get() {
            crate::anzeige::pruefung::journal_belegt(d, false);
        }
        if self.echt.get() {
            crate::anzeige::pruefung::journal_belegt(d, true);
        }
        self.papier.get() || self.echt.get()
    }
}

pub(crate) fn journal<T>(
    d: &Dienst,
    echt: bool,
    f: impl FnOnce(&Stand, &[(Art, String)]) -> T,
) -> Option<T> {
    let belegt = Lesesperren::default();
    let wert = journal_mit_sperre(d, echt, &belegt, f);
    belegt.vormerken(d);
    wert
}

fn journal_mit_sperre<T>(
    d: &Dienst,
    echt: bool,
    belegt: &Lesesperren,
    f: impl FnOnce(&Stand, &[(Art, String)]) -> T,
) -> Option<T> {
    let daten = d.wurzel.join("daten");
    let (cache, pfad) = if echt {
        let bereich = Bereich::<Echt>::laden(&daten).ok()??;
        (&d.echt_lesecache, bereich.daten().join("journal.txt"))
    } else {
        (&d.depot_lesecache, daten.join("journal.txt"))
    };
    let mut leser = cache.lock().unwrap_or_else(PoisonError::into_inner);
    // Wie die Depotseite denselben bereits geprüften Papierstand verwenden.
    let limit = if echt { 32 * 1024 * 1024 } else { u64::MAX };
    let (stand, zeilen) = match leser.lese_anzeige(&pfad, limit) {
        Ok(daten) => daten,
        Err(depot_journal::JournalFehler::Belegt) => {
            if echt {
                belegt.echt.set(true);
            } else {
                belegt.papier.set(true);
            }
            return None;
        }
        Err(_) => return None,
    };
    Some(f(stand, zeilen))
}

#[derive(Default)]
struct Monat {
    ki: Option<Cent>,
    reserviert: Option<Cent>,
    budget: Option<Cent>,
    gebuehren: Option<Cent>,
    beschluesse: Option<usize>,
    mehrwert: Option<Cent>,
    mehrwert_vom: Option<Datum>,
}

fn monat(d: &Dienst, stand: &Stand, heute: Datum, echt: bool) -> Option<Monat> {
    let bereich = if echt {
        KiKontobereich::Echt
    } else {
        KiKontobereich::Papier
    };
    let budget = ki_einstellungen::budget_laden_mit_stand(&d.wurzel.join("daten"), stand)
        .ok()
        .and_then(|b| {
            b.paket
                .fuer_bereich(BeraterId::Dachs, bereich)
                .checked_add(b.paket.fuer_bereich(BeraterId::Maus, bereich))
        });
    let mut ki = Cent::NULL;
    let mut reserviert = Cent::NULL;
    let erster = Datum::neu(heute.jahr(), heute.monat(), 1)?;
    for (nr, b) in stand.ki().buchungen().iter().enumerate() {
        if !(erster..=heute).contains(&b.datum) || stand.ki().buchungsbereich(nr)? != bereich {
            continue;
        }
        if stand.ki().buchungsbeleg(nr)?.1 {
            ki = ki.checked_add(b.reserviert)?;
        } else {
            reserviert = reserviert.checked_add(b.reserviert)?;
        }
    }
    Some(Monat {
        ki: Some(ki),
        reserviert: Some(reserviert),
        budget,
        ..Monat::default()
    })
}

fn je_beschluss(kosten: Option<Cent>, anzahl: Option<usize>) -> Option<Cent> {
    let n = i64::try_from(anzahl?).ok()?;
    Some(Cent(
        kosten?.0.checked_add(n.checked_div(2)?)?.checked_div(n)?,
    ))
}

fn beschluesse(stand: &Stand, von: Datum, bis: Datum) -> usize {
    let laeufe: BTreeSet<_> = beratungslaeufe(stand)
        .into_iter()
        .filter(|l| (von..=bis).contains(&l.tag))
        .map(|l| (l.tag, l.lauf))
        .collect();
    phasenbelege(stand)
        .into_iter()
        .filter(|p| p.phase == Phase::Gemeinsam && laeufe.contains(&(p.tag, p.lauf)))
        .map(|p| (p.tag, p.lauf, p.topf))
        .collect::<BTreeSet<_>>()
        .len()
}

const KI_OFFEN: &str = "KI-Abrechnung steht aus.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hinweis {
    NettoVom(Datum, &'static str),
    VorKi(Datum),
}

struct Vergleich {
    letzter_stand: Option<Hinweis>,
    geld: Cent,
    bp: i64,
    rechnung: String,
}

// Bei Echt liegt der lokale Beleg für genau diesen Vergleich nach der
// Gegenprüfung schon vor. Bei Papier erst nach der Kurslückenprüfung lesen.
enum Kostenbeleg<'a> {
    Echt(depot_journal::KiKostenfenster),
    Papier(&'a [(Art, String)]),
    PapierVorKi(&'a [(Art, String)]),
}

fn vergleich(
    stand: &Stand,
    werte: &[Tagespunkt],
    von: Datum,
    bis: Datum,
    beleg: Kostenbeleg<'_>,
) -> Result<Vergleich, &'static str> {
    if von >= bis {
        return Err("Zweiter Abschluss fehlt.");
    }
    if werte
        .iter()
        .any(|w| (von..=bis).contains(&w.tag) && (w.gesamt.is_none() || !w.ersatz.is_empty()))
    {
        return Err("Lücken oder Ersatzkurse im Depotverlauf.");
    }
    let wert = |tag| werte.iter().find(|w| w.tag == tag)?.gesamt;
    let start = wert(von).ok_or("Startwert fehlt.")?;
    let ende = wert(bis).ok_or("Letzter Xetra-Abschluss fehlt.")?;
    let vor_ki = matches!(beleg, Kostenbeleg::PapierVorKi(_));
    let kosten = match beleg {
        Kostenbeleg::Echt(lokal) => lokal,
        Kostenbeleg::Papier(zeilen) | Kostenbeleg::PapierVorKi(zeilen) => stand
            .ki()
            .kosten_im_bereich(zeilen, von, bis, Some(KiKontobereich::Papier))
            .ok_or("KI-Kosten nicht vollständig belegt.")?,
    };
    if kosten.kapitalwechsel {
        return Err("Kapital im Zeitraum geändert.");
    }
    if vor_ki && kosten.offen_reserviert != Cent::NULL {
        // Reiner Kursvergleich. Keine Schätzung oder Buchung der offenen Kosten.
        let (geld, bp, etf) =
            super::ki_kosten::netto::vergleich(stand, [(von, start), (bis, ende)], Cent::NULL)?;
        return Ok(Vergleich {
            geld,
            bp,
            letzter_stand: Some(Hinweis::VorKi(bis)),
            rechnung: format!(
                "{} bis {} · Start {start} · Depot {ende} − ETF mit Restgeld {etf} = {geld} vor KI-Kosten. Der Nettowert ist offen.",
                depot_lage::datum_text(von),
                depot_lage::datum_text(bis)
            ),
        });
    }
    if kosten.offen_reserviert != Cent::NULL {
        return Err(KI_OFFEN);
    }
    let ki = kosten.abgerechnet;
    let (geld, bp, etf) =
        super::ki_kosten::netto::vergleich(stand, [(von, start), (bis, ende)], ki)?;
    let rechnung = format!(
        "{} bis {} · Start {start} · Depot {ende} − KI-Kosten {ki} − ETF mit Restgeld {etf} = {geld}",
        depot_lage::datum_text(von),
        depot_lage::datum_text(bis)
    );
    Ok(Vergleich {
        geld,
        bp,
        rechnung,
        letzter_stand: None,
    })
}

// Nur das Instrument darf zurückblicken. Jeder Kandidat durchläuft
// dieselben Prüfungen ab demselben Start wie der aktuelle Abschluss.
#[derive(Debug)]
struct Fehlstand {
    aktuell: &'static str,
    vorher: Vec<(Datum, &'static str)>,
}

impl Fehlstand {
    fn neu(aktuell: &'static str) -> Self {
        Self {
            aktuell,
            vorher: Vec::new(),
        }
    }

    fn hinweis(&self) -> String {
        let mut text = String::from("Kein früherer Messwert belegbar.");
        for (tag, ursache) in &self.vorher {
            let _ = write!(
                text,
                " {} · {}",
                depot_lage::datum_text(*tag),
                grund(ursache)
            );
        }
        text
    }
}

fn seit_start(
    von: Datum,
    ende: Datum,
    tage: impl DoubleEndedIterator<Item = Datum>,
    rechne: impl Fn(Datum, Datum) -> Result<Vergleich, &'static str>,
) -> Result<Vergleich, Fehlstand> {
    let mut fehler = match rechne(von, ende) {
        Ok(wert) => return Ok(wert),
        Err(ursache) => Fehlstand::neu(ursache),
    };
    for tag in tage.rev().filter(|&t| von < t && t < ende) {
        match rechne(von, tag) {
            Ok(mut wert) => {
                wert.letzter_stand = Some(Hinweis::NettoVom(tag, fehler.aktuell));
                return Ok(wert);
            }
            Err(ursache) => {
                // Bei wiederholten Fehlern nur den jüngsten Beleg je Ursache anzeigen.
                if !fehler.vorher.iter().any(|&(_, g)| g == ursache) {
                    fehler.vorher.push((tag, ursache));
                }
            }
        }
    }
    Err(fehler)
}

fn papieranzeige(
    netto: Result<Vergleich, Fehlstand>,
    echt: bool,
    vor_ki: impl FnOnce() -> Result<Vergleich, &'static str>,
) -> Result<Vergleich, Fehlstand> {
    let Err(mut fehler) = netto else {
        return netto;
    };
    if !echt && fehler.aktuell == KI_OFFEN {
        match vor_ki() {
            Ok(wert) => return Ok(wert),
            Err(grund) => fehler.aktuell = grund,
        }
    }
    Err(fehler)
}

fn anzeigestand(v: &Vergleich, heute: Datum, ende: Datum) -> Option<Hinweis> {
    v.letzter_stand.or_else(|| {
        (!Boerse::Xetra.handelstag(heute)).then_some(Hinweis::NettoVom(ende, "Xetra geschlossen."))
    })
}

fn stichtag(tag: Datum, jetzt: Zeitpunkt) -> Option<Datum> {
    if Boerse::Xetra.handelstag(tag) && Boerse::Xetra.schluss(tag)? <= jetzt {
        Some(tag)
    } else {
        Boerse::Xetra.bezugstag(tag)
    }
}

pub(crate) struct Messung {
    papier_rendite: Option<(i64, Option<Datum>)>,
    wert: Result<(Cent, i64), &'static str>,
    letzter_stand: Option<Hinweis>,
    details: String,
    zaehlwerk: String,
}

impl Messung {
    pub(crate) fn kreiswert(&self) -> (String, String, String) {
        let Ok((_, bp)) = self.wert else {
            return ("0".into(), "–".into(), "–".into());
        };
        let stand = match self.letzter_stand {
            Some(Hinweis::VorKi(t)) => {
                return (
                    "0".into(),
                    "–".into(),
                    format!("Stand {} · vor KI-Kosten", depot_lage::datum_text(t)),
                );
            }
            Some(Hinweis::NettoVom(t, _)) => format!("Stand {}", depot_lage::datum_text(t)),
            None => String::new(),
        };
        (
            ausschlag(bp),
            super::prozent(Some(bp)).trim_end_matches(" %").to_owned(),
            stand,
        )
    }

    pub(crate) fn offen(grund: &'static str) -> Self {
        Self {
            papier_rendite: None,
            wert: Err(grund),
            letzter_stand: None,
            details: String::new(),
            zaehlwerk: String::new(),
        }
    }

    fn vergleich(&self, praefix: &str, kurz: Option<&crate::depotseite::Kurz>) -> String {
        if let Err(grund) = self.wert
            && let Some((bp, tag)) = kurz.and_then(|k| k.rendite).or(self.papier_rendite)
        {
            return format!(
                "{}{}</details>",
                depotzeiger(praefix, bp, tag, grund),
                self.details
            );
        }
        format!(
            "{}{}</details>",
            zeiger(self.wert, praefix, self.letzter_stand),
            self.details
        )
    }

    pub(crate) fn uebersicht(
        &self,
        bereich: &str,
        kurz: Option<&crate::depotseite::Kurz>,
    ) -> String {
        let vergleich = self.vergleich(&format!("{bereich}-"), kurz);
        let monat = if self.zaehlwerk.is_empty() {
            String::new()
        } else {
            format!(
                r#"<details class="monatswerte" id="{bereich}-monat"><summary id="{bereich}-kosten">Kosten und Monatswerte</summary>{}</details>"#,
                self.zaehlwerk
            )
        };
        format!(r#"<div class="vergleich">{vergleich}{monat}</div>"#)
    }
}

fn monatsgebuehren(s: &Stand, erster: Datum, heute: Datum) -> Option<Cent> {
    s.auftraege()
        .iter()
        .flat_map(|a| &a.ausfuehrungen)
        .try_fold(Cent::NULL, |summe, a| {
            let tag = a.kurszeit?.frankfurt_tag()?;
            if (erster..=heute).contains(&tag) {
                summe.checked_add(a.gebuehr)
            } else {
                Some(summe)
            }
        })
}

fn monatsvergleich(
    kosten: &mut Monat,
    heute: Datum,
    seit: Datum,
    ende: Datum,
    tage: impl DoubleEndedIterator<Item = Datum>,
    rechne: impl Fn(Datum, Datum) -> Result<Vergleich, &'static str>,
) -> Option<&'static str> {
    // Gleicher Monatsanker, keine Anzeige aus dem Vormonat.
    let im_monat = |tag: &Datum| tag.jahr() == heute.jahr() && tag.monat() == heute.monat();
    let monat = seit_start(seit, ende, tage.filter(im_monat), rechne);
    match monat {
        Ok(v) => {
            kosten.mehrwert = Some(v.geld);
            if let Some(Hinweis::NettoVom(tag, ursache)) = anzeigestand(&v, heute, ende) {
                kosten.mehrwert_vom = Some(tag);
                return Some(ursache);
            }
            None
        }
        Err(fehler) => Some(fehler.aktuell),
    }
}

fn anfangskosten(d: &Dienst, echt: bool, heute: Datum, belegt: &Lesesperren) -> Monat {
    if !echt {
        return Monat::default();
    }
    journal_mit_sperre(d, false, belegt, |s, _| monat(d, s, heute, true))
        .flatten()
        .unwrap_or_default()
}

fn lesefehler(gelesen: bool, echt: bool) -> &'static str {
    if gelesen {
        "Depotverlauf noch nicht auswertbar."
    } else if echt {
        "Echtjournal nicht lesbar. Ersten erfolgreichen Abgleich prüfen."
    } else {
        "Internes Papierjournal nicht lesbar. Der IBKR-Abruf ist separat."
    }
}

fn werte(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> Option<Messung> {
    let Some(heute) = jetzt.frankfurt_tag() else {
        return Some(Messung::offen("Uhrzeit ungeklärt"));
    };
    let daten = d.wurzel.join("daten");
    if echt && matches!(Bereich::<Echt>::laden(&daten), Ok(None)) {
        return Some(Messung::offen("Noch kein Echtkonto zugeordnet"));
    }
    let belegt = Lesesperren::default();
    let mut papier_rendite = None;
    let mut kosten = anfangskosten(d, echt, heute, &belegt);
    let mut papier = String::new();
    let mut gelesen = false;
    let wert = journal_mit_sperre(d, echt, &belegt, |s, zeilen| {
        gelesen = true;
        if !echt {
            kosten = monat(d, s, heute, false).unwrap_or_default();
            papier = crate::papiervergleich::html(&daten, s, zeilen, jetzt);
        }
        let erster = Datum::neu(heute.jahr(), heute.monat(), 1)?;
        kosten.gebuehren = monatsgebuehren(s, erster, heute);
        kosten.beschluesse = Some(beschluesse(s, erster, heute));
        let liste = depot_kern::liste::beobachtungsliste().ok()?;
        let punkte = depotverlauf(s, &liste);
        let ende = stichtag(heute, jetzt)?;
        let anfang = punkte.first().map(|punkt| punkt.tag);
        let seit = Boerse::Xetra.bezugstag(erster)?;
        // Echt-Abschlüsse können erst mit einem deckungsgleichen Kostenbeleg
        // verglichen werden. Keine Papierkosten, kein geschätzter Nullwert.
        let rechne = |von, ende| {
            let beleg = if echt {
                let bereich = KiKontobereich::Echt;
                #[cfg(test)]
                spaet::haken(d);
                let gemeinsam = journal_mit_sperre(d, false, &belegt, |k, z| {
                    k.ki().kosten_im_bereich(z, von, ende, Some(bereich))
                })
                .flatten()
                .ok_or("Gemeinsamer KI-Kostenbeleg fehlt.")?;
                let lokal = s
                    .ki()
                    .kosten_im_bereich(zeilen, von, ende, Some(bereich))
                    .ok_or("Echtgeld-Kostenbeleg fehlt.")?;
                if gemeinsam.abgerechnet != lokal.abgerechnet
                    || gemeinsam.offen_reserviert != lokal.offen_reserviert
                {
                    return Err("Echtgeld-Kosten noch nicht abgeglichen.");
                }
                Kostenbeleg::Echt(lokal)
            } else {
                Kostenbeleg::Papier(zeilen)
            };
            vergleich(s, &punkte, von, ende, beleg)
        };
        let tage = punkte.iter().map(|p| p.tag);
        let monatsgrund = monatsvergleich(&mut kosten, heute, seit, ende, tage.clone(), rechne);
        let gesamt = anfang
            .ok_or_else(|| Fehlstand::neu("Erster Depotabschluss fehlt."))
            .and_then(|von| {
                let netto = seit_start(von, ende, tage, rechne);
                papieranzeige(netto, echt, || {
                    vergleich(s, &punkte, von, ende, Kostenbeleg::PapierVorKi(zeilen))
                })
            });
        if !echt && gesamt.is_err() && !s.toepfe().is_empty() {
            papier_rendite = crate::depotseite::rendite(
                &depot_lage::depotstand(s, &liste),
                depot_lage::startgeld(s),
            );
        }
        let letzter_stand = gesamt
            .as_ref()
            .ok()
            .and_then(|v| anzeigestand(v, heute, ende));
        Some((gesamt, monatsgrund, letzter_stand))
    })
    .flatten()
    .unwrap_or((
        Err(Fehlstand::neu(lesefehler(gelesen, echt))),
        Some("Monatsdaten fehlen."),
        None,
    ));
    if belegt.vormerken(d) {
        return None;
    }
    let (gesamt, monatsgrund, letzter_stand) = wert;
    let wert = gesamt
        .as_ref()
        .map(|v| (v.geld, v.bp))
        .map_err(|g| g.aktuell);
    let mut html = vergleichstext(d, heute, jetzt, echt, &gesamt);
    html.push_str(&papier);
    let mut zaehlwerk = String::new();
    zaehler(&mut zaehlwerk, &kosten, heute, monatsgrund, echt);
    Some(Messung {
        papier_rendite,
        letzter_stand,
        wert,
        details: html,
        zaehlwerk,
    })
}

fn vergleichstext(
    d: &Dienst,
    heute: Datum,
    jetzt: Zeitpunkt,
    echt: bool,
    gesamt: &Result<Vergleich, Fehlstand>,
) -> String {
    let fehler = match gesamt {
        Ok(v) => return format!("<p>{}</p>", v.rechnung),
        Err(fehler) => fehler,
    };
    let mut html = format!("<p>{}</p>", depot_lage::html::maskiere(&fehler.hinweis()));
    if !echt
        && let Some((tag, (h, m))) = crate::ibkr_abgleich::naechster_termin(d, heute)
        && Zeitpunkt::frankfurt(tag, h, m, 0).is_some_and(|t| t > jetzt)
    {
        let _ = write!(
            html,
            r#"<p class="termin">Papierabgleich geplant · {} um {h:02}:{m:02} Uhr (Frankfurt)</p>"#,
            depot_lage::datum_text(tag)
        );
    }
    html
}

fn grund(text: &str) -> String {
    text.trim()
        .trim_start_matches("Nettovorsprung offen. ")
        .replace("EUNL", "MSCI-World")
}

fn ausschlag(bp: i64) -> String {
    let grad = bp.unsigned_abs().min(1000).saturating_mul(5);
    let vorzeichen = if bp < 0 { "-" } else { "" };
    format!("{vorzeichen}{}.{:02}", grad / 100, grad % 100)
}

// Eigene Skala nur für die bestätigte Rendite aus derselben Depotkarte.
fn depotzeiger(praefix: &str, bp: i64, tag: Option<Datum>, fehlt: &str) -> String {
    let mut s = format!(
        r#"<details class="vumeter" id="{praefix}weltvergleich"><summary id="{praefix}weltvergleich-schalter">"#
    );
    rundinstrument(&mut s, &ausschlag(bp), false, true);
    let datum = tag.map_or_else(
        || "Nur Bargeld".to_owned(),
        |t| format!("Kurse vom {}", depot_lage::datum_text(t)),
    );
    let grenze = if bp.unsigned_abs() > 1000 {
        " · Überlauf"
    } else {
        ""
    };
    let _ = write!(
        s,
        r#"<b>Depot {}{grenze}<br>{datum}<br><span class="glas bernstein" aria-hidden="true"></span>EUNL offen</b><small>Vergleich mit EUNL</small></summary><p>Die Nadel zeigt die eigene Depotrendite seit Start in Prozent. Vergleich mit EUNL offen · {}</p>"#,
        depot_lage::html::prozent(bp),
        depot_lage::html::maskiere(&grund(fehlt))
    );
    s
}

fn zeiger(
    wert: Result<(Cent, i64), &str>,
    praefix: &str,
    letzter_stand: Option<Hinweis>,
) -> String {
    let (winkel, anzeige) = wert.map_or_else(
        |fehlt| {
            (
                "-64".to_owned(),
                format!(
                    r#"<span class="glas bernstein" aria-hidden="true"></span>OFFEN · {}"#,
                    depot_lage::html::maskiere(&grund(fehlt))
                ),
            )
        },
        |(betrag, bp)| {
            let ueberlauf = if bp.unsigned_abs() > 1000 {
                " · Überlauf"
            } else {
                ""
            };
            (
                ausschlag(bp),
                format!(
                    "{betrag} · {} Pp.{ueberlauf}",
                    super::prozent(Some(bp)).trim_end_matches(" %")
                ),
            )
        },
    );
    let kosten = if matches!(letzter_stand, Some(Hinweis::VorKi(_))) {
        "vor"
    } else {
        "nach"
    };
    let anzeige = if let (Ok(_), Some(hinweis)) = (wert, letzter_stand) {
        let (titel, tag, ursache) = match hinweis {
            Hinweis::NettoVom(tag, grund) => ("", tag, grund),
            Hinweis::VorKi(tag) => ("Vor KI-Kosten<br>", tag, KI_OFFEN),
        };
        format!(
            r#"{titel}{anzeige}<br><span class="glas blau" aria-hidden="true"></span>Stand {}<br>{}"#,
            depot_lage::datum_text(tag),
            depot_lage::html::maskiere(&grund(ursache))
        )
    } else {
        anzeige
    };
    let mut s = format!(
        r#"<details class="vumeter" id="{praefix}weltvergleich"><summary id="{praefix}weltvergleich-schalter">"#
    );
    rundinstrument(&mut s, &winkel, wert.is_err(), false);
    let _ = write!(
        s,
        "<b>{anzeige}</b><small>Vergleich mit EUNL</small></summary><p>iShares Core MSCI World UCITS ETF · EUNL · IE00B4L5Y983</p><p>Gleicher Startbetrag, ganze ETF-Anteile und Restgeld. Die Ordergebühren stecken bereits im Depotwert. Die Differenz {kosten} KI-Kosten geteilt durch den Startbetrag ergibt den Abstand der Renditen. Minus bedeutet Rückstand.</p>"
    );
    s
}

fn rundinstrument(s: &mut String, winkel: &str, offen: bool, depot: bool) {
    let (titel, einheit, oben, unten) = if depot {
        (
            "Depotrendite seit Start in Prozent",
            "%",
            "DEPOT",
            "SEIT START",
        )
    } else {
        (
            "MSCI World · Mehrwert seit Start in Prozentpunkten",
            "Pp.",
            "EUNL",
            "MSCI WORLD",
        )
    };
    let werkzeichen = crate::front::WERKZEICHEN;
    // Teilstriche und Nadel drehen sich um denselben Lagerpunkt (100, 108).
    let _ = write!(
        s,
        r##"<svg viewBox="0 0 200 200" role="img" aria-label="{titel}">
<circle cx="100" cy="100" r="98" fill="#f3f0dd" stroke="#958f78" stroke-width="3"/>
<circle cx="100" cy="100" r="95" fill="none" stroke="#c7c4b1" stroke-width="1"/>
<g fill="#151a17" text-anchor="middle" font-weight="600" font-size="13">
<text x="37.2" y="55.3" transform="rotate(-50 37.2 55.3)">−10</text>
<text x="65.3" y="33.7" transform="rotate(-25 65.3 33.7)">−5</text>
<text x="100" y="26">0</text>
<text x="134.7" y="33.7" transform="rotate(25 134.7 33.7)">+5</text>
<text x="162.8" y="55.3" transform="rotate(50 162.8 55.3)">+10</text>
<text x="150" y="112" font-size="13">{einheit}</text>
<text x="100" y="148" font-size="17" letter-spacing="2">{oben}</text>
<text x="100" y="163" font-size="11" letter-spacing="1.5">{unten}</text></g>
<g fill="none" stroke="#303630">
<path d="M34 142H62M138 142H166"/>
<g class="logo-zeichen" transform="translate(38 97) scale(0.24)" color="#303630">{werkzeichen}</g>
<path d="M56 71A57.5 57.5 0 0 1 144 71" stroke="#888e88" stroke-width="7"/>
<path d="M56 71A57.5 57.5 0 0 1 144 71" stroke="#d7dad3" stroke-width="3"/>
<path d="M50.2 66.2A65 65 0 0 1 149.8 66.2" stroke-width="1.3"/>"##,
    );
    for grad in (-50_i32..=50).step_by(5) {
        let (ende, breite) = if grad.rem_euclid(25) == 0 {
            (30, 2)
        } else {
            (36, 1)
        };
        let _ = write!(
            s,
            r#"<path d="M100 43V{ende}" stroke-width="{breite}" transform="rotate({grad} 100 108)"/>"#
        );
    }
    s.push_str("</g>");
    // Die Teilaktualisierung erkennt die Ruhestellung am Marker.
    if depot {
        s.push_str(r#"<g class="depotrendite"></g>"#);
    }
    if offen {
        s.push_str(r#"<g class="aus"><title>Kein belegter Messwert</title></g>"#);
    }
    let _ = write!(
        s,
        r##"<path class="nadel" d="M99.4 30H100.6L101 87L102.5 99V119H105V128H95V119H97.5V99L99 87Z" fill="#101312" style="transform:rotate({winkel}deg)"/>
<circle cx="100" cy="108" r="10.5" fill="#242621" stroke="#111410" stroke-width="1.5"/>
<circle cx="100" cy="108" r="7.5" fill="none" stroke="#626055"/>
<circle cx="100" cy="108" r="4" fill="#b9a36e" stroke="#201e19"/>
<path d="M19 93A83 83 0 0 1 138 28" fill="none" stroke="#fff" stroke-width="9" opacity=".06"/></svg>"##
    );
}

fn budgethinweis(m: &Monat) -> Option<&'static str> {
    let budget = i128::from(m.budget?.0);
    let gebunden = i128::from(m.ki?.checked_add(m.reserviert?)?.0);
    if budget <= 0 {
        return Some("Kein KI-Budget eingerichtet");
    }
    if gebunden >= budget {
        return Some("KI-Budget ausgeschöpft");
    }
    (gebunden.checked_mul(5)? >= budget.checked_mul(4)?)
        .then_some("Mindestens 80 % des KI-Budgets gebunden")
}

fn walzen(html: &mut String, name: &str, wert: Option<Cent>) {
    let Some(betrag) = wert else {
        html.push_str("<b>OFFEN</b>");
        return;
    };
    // Mindestens fünf Stellen, auch bei Beträgen über 999,99 € nichts abschneiden.
    // Cent liefert Vorzeichen, Gruppierung und Nachkommastellen auch für i64::MIN.
    let text = betrag.to_string();
    let _ = write!(
        html,
        r#"<b role="img" aria-label="{text}" data-walzen="{name}"><span aria-hidden="true"><span>"#
    );
    let zahl = text.trim_end_matches(" €");
    if let Some(rest) = zahl.strip_prefix('-') {
        html.push('−');
        ziffern(html, rest);
    } else {
        ziffern(html, zahl);
    }
    html.push_str(" €</span></span></b>");
}

fn ziffern(html: &mut String, zahl: &str) {
    let stellen = zahl.chars().filter(char::is_ascii_digit).count();
    for _ in stellen..5 {
        html.push_str("<i>0</i>");
    }
    for z in zahl.chars() {
        if z.is_ascii_digit() {
            let _ = write!(html, "<i>{z}</i>");
        } else if z == '.' {
            // Im schmalen Monatsfach nur nach einer Tausendergruppe umbrechen.
            html.push_str(".</span><span>");
        } else {
            html.push(z);
        }
    }
}

fn zaehler(html: &mut String, m: &Monat, heute: Datum, monatsgrund: Option<&str>, echt: bool) {
    let _ = write!(
        html,
        r#"<div class="zaehlwerk"><small class="monatskopf"><span>Monat · {:02}/{}</span> <span>KI-Buchungen und offene Beträge nach Reservierungstag · Ordergebühren nach Ausführungstag</span></small><dl>"#,
        heute.monat(),
        heute.jahr()
    );
    for (name, wert) in [
        ("KI gebucht", m.ki),
        ("Ordergebühren", m.gebuehren),
        ("KI-Budget", m.budget),
        ("Reserviert", m.reserviert),
        ("Mehrwert", m.mehrwert),
        ("KI je Beschluss", je_beschluss(m.ki, m.beschluesse)),
    ] {
        let profil = if echt { "echt" } else { "papier" };
        if let Some(cent) = wert {
            let _ = write!(
                html,
                r#"<div><dt>{name}</dt><dd data-schluessel="{profil}/monat/{heute_jahr}-{monat:02}/{name}" data-roh="{}">"#,
                cent.0,
                heute_jahr = heute.jahr(),
                monat = heute.monat()
            );
        } else {
            let _ = write!(html, "<div><dt>{name}</dt><dd>");
        }
        walzen(html, name, wert);
        if name == "Mehrwert"
            && let Some(tag) = m.mehrwert_vom
        {
            let _ = write!(
                html,
                r#"<small class="messdatum">Stand {}</small>"#,
                depot_lage::datum_text(tag)
            );
        }
        html.push_str("</dd></div>");
    }
    // Eine Budgetwarnung bleibt auch beim Blättern durch die Hinweise sichtbar.
    html.push_str(r#"</dl><div class="monatsinfo">"#);
    if let Some(hinweis) = budgethinweis(m) {
        let _ = write!(html, "<strong>{hinweis}</strong>");
    }
    html.push_str(r#"<div class="monatshinweise" role="group" aria-label="Hinweise zu den Monatswerten" tabindex="0">"#);
    if m.ki == Some(Cent::NULL) {
        html.push_str("<small>KI gebucht · Bisher keine Kosten für Reservierungen dieses Monats verbucht.</small>");
    }
    if m.reserviert == Some(Cent::NULL) {
        html.push_str("<small>Reserviert · Kein offener KI-Betrag aus diesem Monat.</small>");
    }
    if m.gebuehren.is_none() {
        html.push_str(
            "<small>Ordergebühren offen · Depotjournal oder Ausführungszeit fehlt.</small>",
        );
    }
    match m.beschluesse {
        None => html.push_str("<small>KI je Beschluss offen · Zahl der Beschlüsse fehlt.</small>"),
        Some(0) => html.push_str("<small>KI je Beschluss offen · Diesen Monat noch kein abgeschlossener Beschluss.</small>"),
        Some(_) if m.ki.is_none() => html.push_str("<small>KI je Beschluss offen · KI-Buchungen fehlen.</small>"),
        Some(_) => {}
    }
    if let Some(n) = m.beschluesse {
        let _ = write!(
            html,
            "<small>{n} abgeschlossene Beschlüsse · Monatsvergleich mit dem MSCI World.</small>"
        );
    }
    if let Some(fehlt) = monatsgrund {
        let _ = write!(
            html,
            "<small>Monatsvergleich · {}</small>",
            depot_lage::html::maskiere(&grund(fehlt))
        );
    }
    html.push_str("</div></div></div>");
}

pub(crate) fn html(d: &Dienst, jetzt: Zeitpunkt, abfrage: &str) -> String {
    let echt = match abfrage {
        "profil=echt" => true,
        "profil=papier" => false,
        _ => return "Bereich ungeklärt".into(),
    };
    let m = messung(d, jetzt, echt);
    let kurz = if m.wert.is_ok() {
        None
    } else if echt {
        crate::echtstand::lesen(d, jetzt).kurz.clone()
    } else {
        None
    };
    format!(
        "{}{}{}",
        crate::seiten::marke(&d.start),
        m.vergleich("", kurz.as_ref()),
        m.zaehlwerk
    )
}

pub(crate) fn messung(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> Arc<Messung> {
    crate::anzeige::lesbarer_baustein(
        d,
        jetzt,
        if echt {
            crate::anzeige::Baustein::InstrumenteEcht
        } else {
            crate::anzeige::Baustein::InstrumentePapier
        },
        if echt {
            |s| &mut s.echt.instrumente
        } else {
            |s| &mut s.papier.instrumente
        },
        true,
        || werte(d, jetzt, echt).map(Arc::new),
    )
    .unwrap_or_else(|| {
        Arc::new(Messung {
            // Das Ende einer Lesesperre ändert keine Nutzdaten und damit keine Teilversion.
            details: "<!--INSTRUMENT-NACHLESEN-->".into(),
            ..Messung::offen("Vergleichsdaten werden geprüft.")
        })
    })
}

#[cfg(test)]
mod spaet;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sperre_liefert_keinen_ersatzmonat_und_bleibt_nicht_im_speicher() -> Result<(), String> {
        use depot_journal::Journal;
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        std::fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let text = html(&d, jetzt, "profil=papier");
        assert!(!text.contains("zaehlwerk") && !text.contains("Monatsdaten fehlen"));
        assert!(text.contains("<!--INSTRUMENT-NACHLESEN-->"));
        let teil = crate::anzeige::Baustein::InstrumentePapier;
        let version = crate::anzeige::lesen(&d, jetzt).version_fuer(teil);
        drop(sperre);
        let frei = html(&d, jetzt, "profil=papier");
        assert_eq!(crate::anzeige::lesen(&d, jetzt).version_fuer(teil), version);
        assert!(frei.contains("zaehlwerk") && !frei.contains("<!--INSTRUMENT-NACHLESEN-->"));
        let vorher = messung(&d, jetzt, false);
        assert!(Arc::ptr_eq(&vorher, &messung(&d, jetzt, false)));
        let spaeter = Zeitpunkt::lies("2026-12-21T11:21:00Z").ok_or("Zeit")?;
        assert!(!Arc::ptr_eq(&vorher, &messung(&d, spaeter, false)));
        let leer = html(&d, spaeter, "profil=echt");
        assert!(!leer.contains("zaehlwerk") && !leer.contains("<!--INSTRUMENT-NACHLESEN-->"));
        let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        assert!(journal(&d, false, |_, _| ()).is_some());
        drop(sperre);
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn kostenbeleg_des_echtvergleichs_bleibt_massgeblich() -> Result<(), String> {
        use depot_journal::{Journal, KiKostenfenster, KursBeleg};
        use depot_kern::{Herkunft, Isin, Kurs, Topf, TopfId, messlatte::ibkr::LANGFRIST};

        let wurzel = std::env::temp_dir().join(crate::neues_token());
        std::fs::create_dir(&wurzel).map_err(|e| e.to_string())?;
        let pfad = wurzel.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let start = Cent(100_000);
        let topf = Topf::neu(TopfId::A, start).map_err(|e| format!("{e:?}"))?;
        j.setze_topf(&topf).map_err(fehler)?;
        let von = Datum::neu(2026, 12, 21).ok_or("Start")?;
        let bis = von.plus_tage(1).ok_or("Ende")?;
        for tag in [von, bis] {
            let schluss = Boerse::Xetra.schluss(tag).ok_or("Schluss")?;
            let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
            let kurs = Kurs::neu(Cent(12_000), "EUR", tag, schluss, Herkunft::Quelle)
                .map_err(|e| format!("{e:?}"))?;
            let beleg = KursBeleg::neu("alphavantage", schluss, b"Probe", isin, kurs)?;
            j.belege_kurs(&beleg).map_err(fehler)?;
            j.schliesse_ab(tag, start, &"a".repeat(64))
                .map_err(fehler)?;
        }
        let liste = depot_kern::liste::beobachtungsliste().map_err(|e| format!("{e:?}"))?;
        let punkte = depotverlauf(j.stand(), &liste);
        let probe = |kapitalwechsel, offen_reserviert| {
            let beleg = Kostenbeleg::Echt(KiKostenfenster {
                kapitalwechsel,
                abgerechnet: Cent(35),
                offen_reserviert,
            });
            vergleich(j.stand(), &punkte, von, bis, beleg)
        };
        assert_eq!(probe(false, Cent::NULL)?.geld, Cent(-35));
        assert_eq!(probe(false, Cent(1)).err(), Some(KI_OFFEN));
        assert_eq!(
            probe(true, Cent(1)).err(),
            Some("Kapital im Zeitraum geändert.")
        );
        drop(j);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn historischer_mehrwert_hat_datum_und_ursache() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 17).ok_or("Tag")?;
        let monat = Monat {
            budget: Some(Cent(100)),
            ki: Some(Cent(90)),
            reserviert: Some(Cent::NULL),
            mehrwert: Some(Cent(1234)),
            mehrwert_vom: Some(tag),
            ..Monat::default()
        };
        let mut html = String::new();
        zaehler(&mut html, &monat, tag, Some("Abschluss fehlt."), false);
        assert!(html.contains("Stand 17.12.2026"));
        assert!(html.contains("Monatsvergleich · Abschluss fehlt."));
        assert!(html.contains("12,34 €"));
        let (vorher, hinweise) = html
            .split_once(r#"<div class="monatshinweise""#)
            .ok_or("Hinweise")?;
        assert!(vorher.contains("<strong>Mindestens 80 % des KI-Budgets gebunden</strong>"));
        assert!(hinweise.contains("Reserviert · Kein offener KI-Betrag"));
        Ok(())
    }

    #[test]
    fn monatsanzeige_unterscheidet_reservierungs_und_ausfuehrungstag() -> Result<(), String> {
        let mut html = String::new();
        let erster = Datum::neu(2026, 4, 1).ok_or("Monatsanfang")?;
        zaehler(&mut html, &Monat::default(), erster, None, false);
        assert!(html.contains("<span>Monat · 04/2026</span>"));
        assert!(html.contains("KI-Buchungen und offene Beträge nach Reservierungstag"));
        assert_eq!(html.matches("<div><dt>").count(), 6);
        assert_eq!(html.matches("</dt><dd><b>OFFEN</b></dd></div>").count(), 6);
        assert!(!html.contains("data-walzen"));
        assert!(html.contains("Ordergebühren nach Ausführungstag"));
        Ok(())
    }

    #[test]
    fn walzen_bewahren_betrag_und_vorzeichen_und_lassen_fehlende_werte_offen() {
        let mut ausgabe = String::new();
        walzen(&mut ausgabe, "Kosten", None);
        assert_eq!(ausgabe, "<b>OFFEN</b>");
        for (wert, anzeige) in [
            (0, "000,00 €"),
            (3, "000,03 €"),
            (-457, "−004,57 €"),
            (123_456, "1.234,56 €"),
            (i64::MIN, "−92.233.720.368.547.758,08 €"),
        ] {
            ausgabe.clear();
            walzen(&mut ausgabe, "Kosten", Some(Cent(wert)));
            assert!(ausgabe.contains(&format!(r#"role="img" aria-label="{}""#, Cent(wert))));
            assert_eq!(
                ausgabe.matches(".</span><span>").count(),
                anzeige.matches('.').count()
            );
            assert!(
                ausgabe
                    .replace("<i>", "")
                    .replace("</i>", "")
                    .replace("</span><span>", "")
                    .contains(anzeige)
            );
        }
    }

    #[test]
    fn budget_mit_reservierung() {
        let mut m = Monat {
            budget: Some(Cent(100)),
            ki: Some(Cent(79)),
            reserviert: Some(Cent(0)),
            ..Monat::default()
        };
        assert_eq!(budgethinweis(&m), None);
        m.reserviert = Some(Cent(1));
        assert!(budgethinweis(&m).is_some_and(|s| s.contains("80 %")));
        m.reserviert = Some(Cent(21));
        assert!(budgethinweis(&m).is_some_and(|s| s.contains("ausgeschöpft")));
    }
    #[test]
    fn monatswechsel_am_wochenende_und_heute_vor_schluss() -> Result<(), String> {
        let sonntag = Datum::neu(2026, 3, 1).ok_or("Sonntag")?;
        let freitag = Datum::neu(2026, 2, 27);
        let montag = sonntag.plus_tage(1).ok_or("Montag")?;
        assert_eq!(Boerse::Xetra.bezugstag(sonntag), freitag);
        assert_eq!(
            stichtag(montag, Zeitpunkt::frankfurt(montag, 9, 0, 0).ok_or("Zeit")?),
            freitag
        );
        assert_eq!(
            stichtag(montag, Boerse::Xetra.schluss(montag).ok_or("Schluss")?),
            Some(montag)
        );
        Ok(())
    }
    #[test]
    fn nur_papier_ohne_netto_darf_den_kursvergleich_zeigen() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 18).ok_or("Freitag")?;
        let kurs = || {
            Ok(Vergleich {
                geld: Cent(125),
                bp: 25,
                letzter_stand: Some(Hinweis::VorKi(tag)),
                rechnung: String::new(),
            })
        };
        let v = papieranzeige(Err(Fehlstand::neu(KI_OFFEN)), false, kurs).map_err(|f| f.aktuell)?;
        let html = zeiger(Ok((v.geld, v.bp)), "papier-", v.letzter_stand);
        let anzeige = html.split_once("</summary>").ok_or("Anzeige")?.0;
        assert!(anzeige.contains("Vor KI-Kosten") && anzeige.contains("Stand 18.12.2026"));
        assert!(anzeige.contains(KI_OFFEN) && anzeige.contains("rotate(1.25deg)"));
        assert!(!anzeige.contains(">AUS</text>") && !html.contains("nach KI-Kosten"));
        assert_eq!(
            papieranzeige(Err(Fehlstand::neu(KI_OFFEN)), true, kurs)
                .err()
                .map(|f| f.aktuell),
            Some(KI_OFFEN)
        );
        assert_eq!(
            papieranzeige(Err(Fehlstand::neu("Kurs fehlt")), false, kurs)
                .err()
                .map(|f| f.aktuell),
            Some("Kurs fehlt")
        );
        assert_eq!(
            papieranzeige(Err(Fehlstand::neu(KI_OFFEN)), false, || Err("ETF fehlt"))
                .err()
                .map(|f| f.aktuell),
            Some("ETF fehlt")
        );
        let mut netto = kurs()?;
        netto.letzter_stand = Some(Hinweis::NettoVom(tag, KI_OFFEN));
        assert_eq!(
            papieranzeige(Ok(netto), false, kurs)
                .map_err(|f| f.aktuell)?
                .letzter_stand,
            Some(Hinweis::NettoVom(tag, KI_OFFEN))
        );
        Ok(())
    }

    #[test]
    fn letzter_belegter_vergleich_bei_fehlenden_daten() -> Result<(), String> {
        let start = Datum::neu(2026, 12, 14).ok_or("Start")?;
        let alt = Datum::neu(2026, 12, 15).ok_or("Alt")?;
        let letzter = Datum::neu(2026, 12, 16).ok_or("Stand")?;
        let luecke = Datum::neu(2026, 12, 17).ok_or("Lücke")?;
        let ende = Datum::neu(2026, 12, 18).ok_or("Ende")?;
        let tage = [start, alt, letzter, luecke, ende];
        let belegt = || Vergleich {
            geld: Cent(-253),
            bp: -253,
            rechnung: String::new(),
            letzter_stand: None,
        };
        let mut monat = Monat::default();
        let grund = monatsvergleich(
            &mut monat,
            ende,
            start,
            ende,
            tage.into_iter(),
            |von, bis| {
                assert_eq!(von, start);
                if bis > letzter {
                    Err("Kurs fehlt")
                } else {
                    Ok(belegt())
                }
            },
        );
        assert_eq!(grund, Some("Kurs fehlt"));
        assert_eq!(monat.mehrwert_vom, Some(letzter));
        assert_eq!(monat.mehrwert, Some(Cent(-253)));
        let v = seit_start(start, ende, tage.into_iter(), |von, bis| {
            assert_eq!(von, start);
            if bis == ende {
                Err(KI_OFFEN)
            } else if bis == luecke {
                Err("Kurs fehlt")
            } else {
                Ok(belegt())
            }
        })
        .map_err(|e| e.aktuell)?;
        assert_eq!(v.letzter_stand, Some(Hinweis::NettoVom(letzter, KI_OFFEN)));
        let html = zeiger(Ok((v.geld, v.bp)), "papier-", v.letzter_stand);
        let anzeige = html.split_once("</summary>").ok_or("Anzeige")?.0;
        assert!(anzeige.contains("Stand 16.12.2026") && anzeige.contains(KI_OFFEN));
        assert!(anzeige.contains("rotate(-12.65deg)") && !anzeige.contains(">AUS</text>"));
        let aktuell = seit_start(start, ende, tage.into_iter(), |_, bis| {
            assert_eq!(bis, ende);
            Ok(belegt())
        })
        .map_err(|e| e.aktuell)?;
        assert_eq!(aktuell.letzter_stand, None);
        for grund in [
            KI_OFFEN,
            "Kurs fehlt",
            "Echtgeld-Kosten noch nicht abgeglichen.",
        ] {
            let frueher = seit_start(start, ende, tage.into_iter(), |von, bis| {
                assert_eq!(von, start);
                if bis == ende {
                    Err(grund)
                } else {
                    Ok(belegt())
                }
            })
            .map_err(|e| e.aktuell)?;
            let anzeige = zeiger(
                Ok((frueher.geld, frueher.bp)),
                "echt-",
                frueher.letzter_stand,
            );
            assert!(anzeige.contains("Stand 17.12.2026") && anzeige.contains(grund));
            assert!(anzeige.contains("glas blau") && !anzeige.contains(r#"class="aus""#));
            let fehlt = seit_start(start, ende, tage.into_iter(), |_, bis| {
                assert!(bis > start);
                Err(grund)
            });
            let fehler = fehlt.err().ok_or("Fehler erwartet")?;
            assert_eq!(fehler.aktuell, grund);
            assert_eq!(fehler.vorher, [(luecke, grund)]);
        }
        Ok(())
    }

    #[test]
    fn samstag_zeigt_freitagswert_oder_erklaert_den_rueckblick() -> Result<(), String> {
        let start = Datum::neu(2026, 12, 14).ok_or("Start")?;
        let freitag = Datum::neu(2026, 12, 18).ok_or("Freitag")?;
        let samstag = freitag.plus_tage(1).ok_or("Samstag")?;
        let jetzt = Zeitpunkt::frankfurt(samstag, 18, 55, 0).ok_or("Zeit")?;
        assert_eq!(stichtag(samstag, jetzt), Some(freitag));
        let wert = Vergleich {
            geld: Cent(5),
            bp: 3,
            rechnung: String::new(),
            letzter_stand: None,
        };
        let html = zeiger(
            Ok((wert.geld, wert.bp)),
            "papier-",
            anzeigestand(&wert, samstag, freitag),
        );
        assert!(html.contains("Stand 18.12.2026") && html.contains("rotate(0.15deg)"));
        assert!(html.contains("Xetra geschlossen.") && !html.contains(KI_OFFEN));
        assert_eq!(anzeigestand(&wert, freitag, freitag), None);
        let tage = (0..=4).filter_map(|n| start.plus_tage(n));
        let fehler = seit_start(start, freitag, tage, |_, tag| {
            if tag == freitag {
                Err(KI_OFFEN)
            } else if tag == start.plus_tage(1).ok_or("Datum")? {
                Err("Startkurs fehlt.")
            } else {
                Err("Schlusskurs fehlt.")
            }
        })
        .err()
        .ok_or("Fehler erwartet")?;
        assert_eq!(fehler.aktuell, KI_OFFEN);
        let text = fehler.hinweis();
        assert!(text.contains("17.12.2026 · Schlusskurs fehlt."));
        assert!(text.contains("15.12.2026 · Startkurs fehlt."));
        assert_eq!(text.matches("Schlusskurs fehlt.").count(), 1);
        Ok(())
    }

    #[test]
    fn werkzeichen_bleibt_unabhaengig_vom_messwert() {
        let zeichen = crate::front::WERKZEICHEN;
        assert!(zeichen.contains("rotate(19.98 50 53)"));
        assert_eq!(crate::front::LOGO.matches(zeichen).count(), 1);
        for (depot, winkel) in [(true, "-25"), (false, "40")] {
            let mut html = String::new();
            rundinstrument(&mut html, winkel, false, depot);
            assert_eq!(html.matches(zeichen).count(), 1);
            assert_eq!(html.matches("class=\"nadel\"").count(), 1);
            assert!(html.contains(&format!("rotate({winkel}deg)")));
        }
    }

    #[test]
    fn depotzeiger_hat_eigene_skala_und_bleibt_vom_etf_getrennt() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 17).ok_or("Tag")?;
        let mut m = Messung::offen("Lücke");
        let mut karte = crate::depotseite::Kurz::default();
        assert!(m.vergleich("", Some(&karte)).contains("rotate(-64deg)"));
        karte.rendite = Some((-146, Some(tag)));
        let papier = m.uebersicht("papier", Some(&karte));
        for text in [
            "rotate(-7.30deg)",
            ">DEPOT<",
            ">%<",
            "17.12.2026",
            "EUNL offen",
            "Lücke",
        ] {
            assert!(papier.contains(text), "{text}");
        }
        assert!(!papier.contains(">Pp.<"));
        karte.rendite = Some((0, None));
        let echt = m.vergleich("", Some(&karte));
        assert!(echt.contains("Nur Bargeld") && echt.contains("rotate(0.00deg)"));
        m.wert = Ok((Cent(1), 100));
        let etf = m.vergleich("", Some(&karte));
        assert!(etf.contains("rotate(5.00deg)") && etf.contains(">EUNL<"));
        assert!(!etf.contains("depotrendite"));
        Ok(())
    }

    #[test]
    fn kein_quotient_ohne_beschluss_und_offene_werte_bleiben_ausserhalb_der_skala() {
        assert_eq!(je_beschluss(Some(Cent(20)), Some(0)), None);
        assert_eq!(je_beschluss(Some(Cent(15)), Some(2)), Some(Cent(8)));
        let ruhe = zeiger(Err("Schlusskurs fehlt."), "", None);
        assert!(ruhe.contains("Schlusskurs fehlt.") && ruhe.contains("rotate(-64deg)"));
        assert!(ruhe.contains("OFFEN") && ruhe.contains("bernstein"));
        assert!(ruhe.contains("MSCI WORLD") && ruhe.contains("EUNL"));
        assert!(!ruhe.contains(">AUS</text>") && ruhe.contains(r#"class="aus""#));
        assert_eq!(ruhe.matches(" 100 108)").count(), 21);
        assert_eq!(ruhe.matches("M100 43V30").count(), 5);
        let null = zeiger(Ok((Cent::NULL, 0)), "", None);
        assert!(null.contains("rotate(0.00deg)") && !null.contains(">AUS</text>"));
        assert!(zeiger(Ok((Cent(1), -253)), "", None).contains("rotate(-12.65deg)"));
        assert!(zeiger(Ok((Cent(1), -253)), "", None).contains("-2,53 Pp."));
        assert!(!zeiger(Ok((Cent::NULL, 0)), "", None).contains("OFFEN"));
        for bp in [-1500, 1500] {
            assert!(zeiger(Ok((Cent(1), bp)), "", None).contains("Überlauf"));
        }
    }
}
