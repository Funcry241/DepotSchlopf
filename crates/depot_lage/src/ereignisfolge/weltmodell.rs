//! Ursprüngliche Weltprognosen im Papierjournal, unabhängig vom späteren Handelsvorschlag.
//! Eine Gegenposition braucht denselben Wert, Zeitrahmen und Ausgangspreis.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::ops::RangeInclusive;

use depot_journal::{PrognoseBeleg, Prognoserichtung, Stand, aufloesung::zieltag};
use depot_kern::{BeraterId, Datum, Isin, Preis, Zeitpunkt, liste::boerse_von};

use super::{Kurse, Zeitraum, abstand_bp};

const ZEIT: &str = "Weltprognosezeit";
const VERWORFEN: &str = "Prognose verworfen: Weltprognose: ";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bilanz {
    pub faelle: Vec<Fall>,
    pub verworfen: usize,
    pub kursfehler: usize,
    pub fehlender_quellenkurs: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Fall {
    pub tag: Datum,
    pub isin: Isin,
    pub ziel: Option<Datum>,
    pub thesen: Vec<These>,
}

impl Fall {
    pub fn vergleich(&self) -> &'static str {
        match self.thesen.as_slice() {
            [a, b] if a.beleg.ausgangskurs != b.beleg.ausgangskurs => "Andere Ausgangskurse",
            [a, b] if a.beleg.prognose.richtung == b.beleg.prognose.richtung => "Gleiche Richtung",
            [_, _] => "Gegenpositionen",
            _ => "Einzelthese",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct These {
    pub beleg: PrognoseBeleg,
    pub bekannt: Option<Zeitpunkt>,
    pub quelle: Option<String>,
    pub weitere_werte: Vec<Isin>,
    pub messung: Result<Messung, &'static str>,
}

impl These {
    pub fn wer(&self) -> &'static str {
        name(self.beleg.berater)
    }

    pub fn richtung(&self) -> &'static str {
        match self.beleg.prognose.richtung {
            Prognoserichtung::Steigt => "steigt",
            Prognoserichtung::Faellt => "fällt",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Messung {
    pub eroeffnung: Zeitpunkt,
    pub vorher_bp: i64,
    pub in_thesenrichtung_bp: i64,
    pub danach_bp: i64,
    pub anteil_danach_bp: Option<u32>,
    pub gegen_eunl_bp: Option<i64>,
    ab_bezug_richtig: bool,
    ab_eroeffnung_richtig: bool,
}

fn name(wer: BeraterId) -> &'static str {
    match wer {
        BeraterId::Dachs => "Dachs",
        BeraterId::Maus => "Maus",
    }
}

fn zeitbeleg(p: &PrognoseBeleg, zeiten: &[&str], wissen: Zeitpunkt) -> Option<Zeitpunkt> {
    let schluessel = format!(
        "v1 {} {} {} ",
        name(p.berater),
        p.prognose.isin,
        p.prognose.ereignis_nr
    );
    let mut passend = zeiten.iter().filter_map(|z| z.strip_prefix(&schluessel));
    let zeit = Zeitpunkt::lies(passend.next()?)?;
    (passend.next().is_none() && zeit >= wissen && zeit.frankfurt_tag() == Some(p.datum))
        .then_some(zeit)
}

// Eine Namensähnlichkeit oder eine heutige Suche nach demselben Titel reicht nicht.
// Nur der vollständige Beleg aus dem eingefrorenen Fragenbestand erhält eine Quelle.
fn quelle(s: &Stand, p: &PrognoseBeleg, wissen: Zeitpunkt) -> Option<String> {
    use depot_sim::papiertag::{nachricht_ohne_markierung, nachricht_text, termin_text};
    let nachricht = p.ereignis.starts_with("Nachricht ");
    let termin = p.ereignis.starts_with("Termin ");
    if !nachricht && !termin {
        return None;
    }
    let mut treffer = s
        .nachrichten_bis_stichtag(p.datum)?
        .iter()
        .filter(|n| {
            nachricht && n.abruf() <= wissen && n.zeit() <= wissen && p.ereignis.contains(n.text())
        })
        .filter(|n| {
            nachricht_ohne_markierung(n.zeit(), n.quelle(), n.text())
                .is_some_and(|wortlaut| p.ereignis.starts_with(&wortlaut))
        })
        .filter(|n| nachricht_text(n).as_ref() == Some(&p.ereignis))
        .map(depot_journal::NachrichtBeleg::quelle)
        .chain(
            s.termine_bis_stichtag(p.datum)?
                .iter()
                .filter(|t| {
                    termin
                        && t.abruf() <= wissen
                        && t.herkunft() == depot_kern::Herkunft::Quelle
                        && p.ereignis.contains(t.termin().titel())
                })
                .filter(|t| termin_text(t.termin()).as_ref() == Some(&p.ereignis))
                .map(depot_journal::TerminBeleg::quelle),
        );
    let erste = treffer.next()?;
    treffer.all(|q| q == erste).then(|| erste.to_owned())
}

fn anteil(vor: i64, nach: i64) -> Option<u32> {
    let (a, b) = (
        u128::from(vor.unsigned_abs()),
        u128::from(nach.unsigned_abs()),
    );
    u32::try_from(b.checked_mul(10_000)?.checked_div(a.checked_add(b)?)?).ok()
}

/// Es zählen dieselben vollständig messbaren Thesen für beide Startpunkte.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Quellenzahlen {
    pub insgesamt: usize,
    pub messbar: usize,
    pub ab_bezug: usize,
    pub ab_eroeffnung: usize,
}

impl Kurse<'_> {
    fn erste_eroeffnung(
        &self,
        isin: &Isin,
        ab: Zeitpunkt,
        ziel: Datum,
    ) -> Option<(Zeitpunkt, Preis)> {
        let start = ab.frankfurt_tag()?;
        if start > ziel {
            return None;
        }
        let boerse = boerse_von(isin)?;
        self.belege
            .get(isin)?
            .range(start..=ziel)
            .find_map(|(_, beleg)| {
                let (platz, zeit, preis) = beleg.einstieg(ab, self.jetzt)?;
                (platz == boerse).then_some((zeit, preis))
            })
    }

    pub(super) fn stoerung(&self, isin: &Isin, z: Zeitraum) -> bool {
        self.kapitalmassnahme(isin, z, None)
            || self.splitverdacht(isin, z, None)
            || self.dividenden.get(isin).is_some_and(|tage| {
                tage.range((
                    std::ops::Bound::Excluded(z.von),
                    std::ops::Bound::Included(z.bis),
                ))
                .next()
                .is_some()
            })
    }

    fn vergleich(&self, wert: (Preis, Preis), ab: Zeitpunkt, z: Zeitraum) -> Option<i64> {
        let etf = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin).ok()?;
        let (zeit, a) = self.erste_eroeffnung(&etf, ab, z.bis)?;
        if zeit.datum()? != z.von || self.stoerung(&etf, z) {
            return None;
        }
        let b = self.kurs(&etf, z.bis)?.kurs().preis();
        abstand_bp(wert.0, wert.1, a, b)
    }

    fn pruefe_these(
        &self,
        s: &Stand,
        p: &PrognoseBeleg,
        zeit: Option<Zeitpunkt>,
        ziel: Option<Datum>,
    ) -> Result<Messung, &'static str> {
        let isin = &p.prognose.isin;
        let boerse = boerse_von(isin).ok_or("Börse offen")?;
        let ziel = ziel.ok_or("Zieltag offen")?;
        let ab = zeit.ok_or("Zeitpunkt der Prognose fehlt")?;
        if boerse
            .schluss(ziel)
            .is_none_or(|schluss| schluss > self.jetzt)
        {
            return Err("Zieltag ausstehend");
        }
        let basis = s
            .kursgrundlage(p.datum)
            .and_then(|kurse| {
                kurse.into_iter().find(|k| {
                    k.isin() == isin
                        && k.kurs().preis() == p.ausgangskurs
                        && depot_sim::handelsvergleich::ist_quellen_schlusskurs(k)
                })
            })
            .ok_or("Bezugskurs offen")?;
        let von = basis.kurs().handelstag();
        if von > p.datum || self.stoerung(isin, Zeitraum { von, bis: ziel }) {
            return Err("Kursreihe unterbrochen");
        }
        let (eroeffnung, offen) = self
            .erste_eroeffnung(isin, ab, ziel)
            .ok_or("Erste Eröffnung fehlt")?;
        let start = eroeffnung.datum().ok_or("Eröffnungstag offen")?;
        let ende = self
            .kurs(isin, ziel)
            .ok_or("Zielschluss fehlt")?
            .kurs()
            .preis();
        let aufloesung = s
            .aufloesungen()
            .iter()
            .find(|a| a.zu(p))
            .ok_or("Journalauflösung ausstehend")?;
        if aufloesung.zieltag != ziel || aufloesung.schluss != Some(ende) {
            return Err("Zielschluss im Journal fehlt oder weicht ab");
        }
        let bewegung = |a: Preis, b: Preis| {
            b.checked_sub(a)
                .and_then(|d| d.in_bp_von(a))
                .ok_or("Rechnung offen")
        };
        let vorher_bp = bewegung(p.ausgangskurs, offen)?;
        let danach_bp = bewegung(offen, ende)?;
        Ok(Messung {
            eroeffnung,
            vorher_bp,
            danach_bp,
            in_thesenrichtung_bp: match p.prognose.richtung {
                Prognoserichtung::Steigt => danach_bp,
                Prognoserichtung::Faellt => danach_bp.checked_neg().ok_or("Rechnung offen")?,
            },
            anteil_danach_bp: anteil(vorher_bp, danach_bp),
            gegen_eunl_bp: self.vergleich(
                (offen, ende),
                ab,
                Zeitraum {
                    von: start,
                    bis: ziel,
                },
            ),
            ab_bezug_richtig: aufloesung.ergebnis
                == depot_journal::aufloesung::Ergebnis::Eingetroffen,
            ab_eroeffnung_richtig: match p.prognose.richtung {
                Prognoserichtung::Steigt => ende > offen,
                Prognoserichtung::Faellt => ende < offen,
            },
        })
    }
}

/// Erkennt identische Ereignisbelege im selben Lauf. Sie können mehrere ISINs betreffen.
/// Auch später zurückgezogene Thesen bleiben an ihrem ursprünglichen Ziel messbar.
pub fn auswerten<E>(
    stand: &Stand,
    jetzt: Zeitpunkt,
    zeitraum: Option<&RangeInclusive<Datum>>,
    schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<Bilanz, E> {
    let mut bilanz = Bilanz::default();
    let heute = jetzt.frankfurt_tag();
    let enthalten = |tag: &Datum| {
        zeitraum.is_none_or(|z| z.contains(tag))
            && heute.is_some_and(|heute| *tag <= heute)
            && stand.wissensstichtag(*tag).is_none_or(|t| t <= jetzt)
    };
    let mut zeiten = BTreeMap::<Datum, Vec<&str>>::new();
    for (tag, wer, text) in stand.begruendungen() {
        schritt()?;
        if !matches!(wer.as_str(), ZEIT | "Dachs" | "Maus") || !enthalten(tag) {
            continue;
        }
        if wer == ZEIT {
            zeiten.entry(*tag).or_default().push(text);
        } else if let Some(grund) = text.strip_prefix(VERWORFEN) {
            bilanz.verworfen = bilanz.verworfen.saturating_add(1);
            if grund.starts_with("Kein Quellenkurs mit diesem Ausgangspreis")
                || grund.contains("Bezugsschluss des Morgenlaufs")
            {
                bilanz.kursfehler = bilanz.kursfehler.saturating_add(1);
                if grund.starts_with("Kein Quellenkurs mit diesem Ausgangspreis") {
                    bilanz.fehlender_quellenkurs = bilanz.fehlender_quellenkurs.saturating_add(1);
                }
            }
        }
    }
    let mut gruppen = BTreeMap::<_, Vec<_>>::new();
    let mut werte = BTreeMap::<_, BTreeSet<_>>::new();
    for p in stand.weltprognosen().iter().filter(|p| enthalten(&p.datum)) {
        schritt()?;
        let wissen = stand.wissensstichtag(p.datum);
        let bekannt = wissen.and_then(|t| zeitbeleg(p, zeiten.get(&p.datum)?, t));
        if bekannt.is_some_and(|zeit| zeit > jetzt) {
            continue;
        }
        gruppen
            .entry((p.datum, &p.prognose.isin, p.prognose.handelstage))
            .or_default()
            .push((p, bekannt));
        werte
            .entry((p.datum, &p.ereignis))
            .or_default()
            .insert(&p.prognose.isin);
    }
    if gruppen.is_empty() {
        return Ok(bilanz);
    }
    let kurse = Kurse::neu(stand, jetzt, schritt)?;
    for ((tag, isin, tage), gruppe) in gruppen.into_iter().rev() {
        let ziel = zieltag(isin, tag, tage);
        let mut thesen = Vec::new();
        for (p, bekannt) in gruppe {
            schritt()?;
            let weitere_werte = werte
                .get(&(tag, &p.ereignis))
                .into_iter()
                .flatten()
                .copied()
                .filter(|w| *w != isin)
                .cloned()
                .collect();
            thesen.push(These {
                beleg: p.clone(),
                bekannt,
                weitere_werte,
                quelle: stand.wissensstichtag(tag).and_then(|t| quelle(stand, p, t)),
                messung: kurse.pruefe_these(stand, p, bekannt, ziel),
            });
        }
        thesen.sort_by_key(|t| t.beleg.berater);
        bilanz.faelle.push(Fall {
            tag,
            isin: isin.clone(),
            ziel,
            thesen,
        });
    }
    Ok(bilanz)
}

impl Messung {
    pub fn befund(&self) -> &'static str {
        match (self.ab_bezug_richtig, self.ab_eroeffnung_richtig) {
            (true, true) => "Richtung auch ab Eröffnung bestätigt",
            (true, false) => "Treffer nur vom Bezugskurs aus",
            (false, true) => "Erst ab Eröffnung in Thesenrichtung",
            (false, false) => "Richtung verfehlt",
        }
    }

    pub fn anteil_text(&self) -> String {
        self.anteil_danach_bp.map_or_else(
            || "offen".into(),
            |bp| {
                format!(
                    "{},{} %",
                    bp.div_euclid(100),
                    bp.rem_euclid(100).div_euclid(10)
                )
            },
        )
    }

    pub fn vergleich_text(&self) -> String {
        self.gegen_eunl_bp
            .map_or_else(|| "offen".into(), |bp| format!("{bp:+} bp"))
    }
}

impl Bilanz {
    pub fn quellen(&self) -> BTreeMap<(&str, &'static str, u8), Quellenzahlen> {
        let mut zeilen = BTreeMap::new();
        for t in self.faelle.iter().flat_map(|f| &f.thesen) {
            let quelle = t.quelle.as_deref().unwrap_or("nicht zugeordnet");
            let zeile = zeilen
                .entry((quelle, t.wer(), t.beleg.prognose.handelstage))
                .or_insert_with(Quellenzahlen::default);
            zeile.insgesamt = zeile.insgesamt.saturating_add(1);
            if let Ok(m) = &t.messung {
                zeile.messbar = zeile.messbar.saturating_add(1);
                zeile.ab_bezug = zeile
                    .ab_bezug
                    .saturating_add(usize::from(m.ab_bezug_richtig));
                zeile.ab_eroeffnung = zeile
                    .ab_eroeffnung
                    .saturating_add(usize::from(m.ab_eroeffnung_richtig));
            }
        }
        zeilen
    }

    pub fn zusammenfassung(&self) -> String {
        let insgesamt = self
            .faelle
            .iter()
            .map(|f| f.thesen.len())
            .fold(0_usize, usize::saturating_add);
        let messbar = self
            .faelle
            .iter()
            .flat_map(|f| &f.thesen)
            .filter(|t| t.messung.is_ok())
            .count();
        let faelle = self.faelle.len();
        let fall = if faelle == 1 { "Fall" } else { "Fälle" };
        let prognose = if insgesamt == 1 {
            "Prognose"
        } else {
            "Prognosen"
        };
        format!(
            "{faelle} {fall} · {insgesamt} {prognose} · {messbar} ab Eröffnung messbar · {} verworfen, davon {} wegen des Bezugskurses",
            self.verworfen, self.kursfehler
        )
    }
}

/// Der Export enthält ausschließlich strukturierte Daten und feste Befunde. Die Texte der
/// einzelnen Berater bleiben in der geschützten Darstellung im lokalen Dienst.
pub fn bericht(s: &Stand, von: Datum, bis: Datum, jetzt: Zeitpunkt) -> String {
    let bilanz = auswerten(s, jetzt, Some(&(von..=bis)), &mut || {
        Ok::<(), std::convert::Infallible>(())
    })
    .unwrap_or_else(|nie| match nie {});
    let mut text = format!(
        "\n### Weltmodell im Papierbetrieb\n\n{}\n\n",
        bilanz.zusammenfassung()
    );
    if bilanz.faelle.is_empty() {
        return text;
    }
    text.push_str("Beide Trefferzahlen beziehen sich auf dieselben messbaren Prognosen. Bei Gleichstand zählt kein Treffer. Erfasst sind nur die ausgewählten Thesen, nicht alle Meldungen einer Quelle.\n\n| Quelle | Berater | Handelstage | Prognosen | Messbar | Richtig ab Bezug | Richtig ab Eröffnung |\n|---|---|---:|---:|---:|---:|---:|\n");
    for ((quelle, wer, tage), z) in bilanz.quellen() {
        let _ = writeln!(
            text,
            "| {quelle} | {wer} | {tage} | {} | {} | {} | {} |",
            z.insgesamt, z.messbar, z.ab_bezug, z.ab_eroeffnung
        );
    }
    text.push_str("\nPrognosen im Zeitraum, ausgewertet zum Exportzeitpunkt. Die Belegnummer gilt innerhalb des Prognosetags. „Vorher“ reicht vom Bezugsschluss bis zur ersten Eröffnung nach der Prognose. „Danach“ reicht bis zum ursprünglichen Zielschluss. Die Spalte in Thesenrichtung kehrt bei einer erwarteten Abwärtsbewegung das Vorzeichen von Danach um. Die Differenz zu EUNL verwendet die tatsächliche Kursrichtung. Alle Angaben sind Kursbewegungen ohne Kosten.\n\n");
    text.push_str("| Prognosetag | ISIN | Ziel | Vergleich | Berater | Quelle | Beleg | These | Abgabe belegt | Eröffnung | Vorher | Danach | In Thesenrichtung | Anteil danach | Gegen EUNL | Befund |\n|---|---|---|---|---|---|---:|---|---|---|---:|---:|---:|---:|---:|---|\n");
    for f in &bilanz.faelle {
        let ziel = f.ziel.map_or_else(|| "offen".into(), |t| t.to_string());
        for t in &f.thesen {
            let bekannt = t
                .bekannt
                .map_or_else(|| "offen".into(), |zeit| zeit.to_string());
            let _ = write!(
                text,
                "| {} | {} | {ziel} | {} | {} | {} | {} | {} (+{}) | {bekannt} | ",
                f.tag,
                f.isin,
                f.vergleich(),
                t.wer(),
                t.quelle.as_deref().unwrap_or("nicht zugeordnet"),
                t.beleg.prognose.ereignis_nr,
                t.richtung(),
                t.beleg.prognose.handelstage
            );
            match &t.messung {
                Err(grund) => {
                    let _ = writeln!(text, "– | – | – | – | – | – | {grund} |");
                }
                Ok(m) => {
                    let _ = writeln!(
                        text,
                        "{} | {:+} bp | {:+} bp | {:+} bp | {} | {} | {} |",
                        m.eroeffnung,
                        m.vorher_bp,
                        m.danach_bp,
                        m.in_thesenrichtung_bp,
                        m.anteil_text(),
                        m.vergleich_text(),
                        m.befund()
                    );
                }
            }
        }
    }
    text
}
