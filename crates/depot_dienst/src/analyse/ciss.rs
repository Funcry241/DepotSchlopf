//! Vorab festgelegte Papier-Gegenprobe. Ein Signal je Wissensstichtag, auch
//! wenn beide Töpfe entscheiden. Kein Zugriff aus der Order- oder KI-Logik.
use std::{collections::BTreeMap, fmt::Write as _, path::Path};

use super::Zeitraum;
use depot_journal::{Journal, NachrichtBeleg, Stand, aufloesung::zieltag};
use depot_kern::{
    Boerse, Cent, Datum, Grenzen, Isin, Preis, Rundung, Zeitpunkt, liste::papierorder_schluss,
    messlatte::ibkr::LANGFRIST,
};
use depot_lage::{datum_text, handelsvergleich::ist_quellen_schlusskurs, zeit_text};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug)]
struct Lage {
    abruf: Zeitpunkt,
    messung: Datum,
    euro: u8,
    usa: u8,
}

impl Lage {
    fn lies(b: &NachrichtBeleg) -> Option<Self> {
        let abruf = b.abruf();
        let heute = abruf.frankfurt_tag()?;
        let mut felder = b.text().split(' ');
        let version = felder.next()?;
        let messung = Datum::lies(felder.next()?)?;
        let euro = felder.next()?.parse().ok()?;
        let usa = felder.next()?.parse().ok()?;
        (b.quelle() == "ezb-ciss"
            && b.zeit() == abruf
            && version == "v1"
            && felder.next().is_none()
            && euro <= 60
            && usa <= 60
            && (heute.plus_tage(-5)?..heute).contains(&messung))
        .then_some(Self {
            abruf,
            messung,
            euro,
            usa,
        })
    }

    fn abwarten(self) -> bool {
        self.euro >= 48 && self.usa >= 48
    }

    fn text(self) -> String {
        let signal = if self.abwarten() {
            "Beide Regionen erhöht"
        } else {
            "Keine gemeinsame Warnung"
        };
        format!(
            "EZB New CISS vom {} · Abruf {} · Euroraum über {}/60, USA über {}/60 früheren Werten. {signal}.",
            datum_text(self.messung),
            zeit_text(self.abruf),
            self.euro,
            self.usa
        )
    }
}

#[derive(Default)]
pub(super) struct Archiv(BTreeMap<Datum, Lage>);

impl Archiv {
    pub(super) fn laden(daten: &Path, jetzt: Zeitpunkt) -> Self {
        let pfad = daten.join("papier/ezb-ciss.txt");
        Journal::pruefe_lesend_begrenzt(&pfad, 4 * 1024 * 1024, |stand| {
            let mut archiv = Self::default();
            for beleg in stand.nachrichten().iter().filter(|b| b.abruf() <= jetzt) {
                let lage = Lage::lies(beleg)?;
                if archiv.0.insert(lage.abruf.frankfurt_tag()?, lage).is_some() {
                    return None;
                }
            }
            Some(archiv)
        })
        .ok()
        .flatten()
        .unwrap_or_default()
    }

    // Die beiden Journale haben keine gemeinsame Sequenznummer. Bei sekundengleichen
    // Zeitstempeln lässt sich die Reihenfolge nicht belegen.
    fn vorher(&self, stichtag: Zeitpunkt) -> Option<Lage> {
        self.0
            .get(&stichtag.frankfurt_tag()?)
            .copied()
            .filter(|l| l.abruf < stichtag)
    }

    pub(super) fn zum_tag(&self, stand: &Stand, tag: Datum) -> String {
        stand
            .wissensstichtag(tag)
            .and_then(|t| self.vorher(t))
            .map_or_else(
                || "EZB New CISS · Kein rechtzeitiger Tagesstand belegt.".to_owned(),
                |lage| format!("Nur Papiervergleich · {}", lage.text()),
            )
    }

    pub(super) fn heute(&self, tag: Datum) -> String {
        let aktuell = self.0.get(&tag).map_or_else(
            || "EZB New CISS · Heute kein bestätigter Abruf.".to_owned(),
            |lage| lage.text(),
        );
        format!("{aktuell} Der Analyse-Export prüft das Abwarten auf Papier. Keine Handelswirkung.")
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Ergebnis {
    Offen,
    KeinEinstieg,
    Netto(Cent),
}

// Die Stückzahl und das Limit stehen vor dem ersten erreichbaren Schluss fest.
// Kein Nachkaufen mit Kenntnis des Ausführungskurses.
fn modell(vorher: Preis, ein: Preis, aus: Option<Preis>) -> Option<Ergebnis> {
    let g = Grenzen::standard();
    let bp = depot_kern::BP_GANZ.checked_add(i64::from(LANGFRIST.kaufpuffer_bp))?;
    let limit = vorher.mal_bp(bp, Rundung::Ab)?;
    let frei = LANGFRIST
        .startkapital
        .checked_sub(LANGFRIST.gebuehrenpuffer)?
        .checked_sub(LANGFRIST.ordergebuehr_max)?;
    let stueck = Preis::aus_cent(limit)?.stueck_fuer(Preis::aus_cent(frei)?)?;
    let brief = g.papierkurs(Boerse::Xetra, ein, Rundung::Auf)?;
    if brief > limit || limit.mal_stueck(stueck)? < LANGFRIST.mindestorder {
        return Some(Ergebnis::KeinEinstieg);
    }
    let kauf = brief.mal_stueck(stueck)?;
    let verkauf = g
        .papierkurs(Boerse::Xetra, aus?, Rundung::Ab)?
        .mal_stueck(stueck)?;
    let kosten = kauf.checked_add(g.gebuehren().fuer(kauf)?)?;
    let erloes = verkauf.checked_sub(g.gebuehren().fuer(verkauf)?)?;
    Some(Ergebnis::Netto(erloes.checked_sub(kosten)?))
}

struct Markt {
    etf: Isin,
    // Die erste belegte Schlussnotierung bleibt auch nach einer Revision maßgeblich.
    kurse: BTreeMap<Datum, (Zeitpunkt, Option<Preis>)>,
}

impl Markt {
    fn am(stand: &Stand, jetzt: Zeitpunkt) -> Option<Self> {
        let etf = Isin::neu(LANGFRIST.etf_isin).ok()?;
        if depot_journal::splitverdacht::aktiv(stand, Some(jetzt)).contains_key(&etf) {
            return None;
        }
        let mut kurse = BTreeMap::new();
        for b in stand
            .kurse()
            .iter()
            .filter(|b| b.isin() == &etf && b.abruf() <= jetzt && ist_quellen_schlusskurs(b))
        {
            let zeile = kurse
                .entry(b.kurs().handelstag())
                .or_insert((b.abruf(), Some(b.kurs().preis())));
            if b.abruf() < zeile.0 {
                *zeile = (b.abruf(), Some(b.kurs().preis()));
            } else if b.abruf() == zeile.0 && zeile.1 != Some(b.kurs().preis()) {
                zeile.1 = None;
            }
        }
        Some(Self { etf, kurse })
    }

    fn fall(&self, stand: &Stand, stichtag: Zeitpunkt) -> Option<Ergebnis> {
        let von = papierorder_schluss(&self.etf, stichtag)?.frankfurt_tag()?;
        let bis = zieltag(&self.etf, von, 5)?;
        let bezug = Boerse::Xetra.bezugstag(von)?;
        let kurs = stand
            .kursgrundlage(stichtag.frankfurt_tag()?)?
            .into_iter()
            .find(|b| {
                b.isin() == &self.etf
                    && b.kurs().handelstag() == bezug
                    && ist_quellen_schlusskurs(b)
            })?;
        if stand
            .kapitalmassnahmen()
            .iter()
            .any(|b| b.massnahme.isin == self.etf && (bezug..=bis).contains(&b.massnahme.wirksam))
        {
            return None;
        }
        modell(
            kurs.kurs().preis(),
            self.kurse.get(&von)?.1?,
            self.kurse.get(&bis).and_then(|(_, p)| *p),
        )
    }
}

#[derive(Default)]
struct Bilanz {
    faelle: usize,
    offen: usize,
    kein_einstieg: usize,
    vermieden: Cent,
    entgangen: Cent,
}

impl Bilanz {
    fn erfasse(&mut self, ergebnis: &Ergebnis) -> Option<()> {
        match *ergebnis {
            Ergebnis::Offen => self.offen = self.offen.checked_add(1)?,
            Ergebnis::KeinEinstieg => self.kein_einstieg = self.kein_einstieg.checked_add(1)?,
            Ergebnis::Netto(netto) => {
                self.faelle = self.faelle.checked_add(1)?;
                if netto < Cent::NULL {
                    self.vermieden = self.vermieden.checked_sub(netto)?;
                } else {
                    self.entgangen = self.entgangen.checked_add(netto)?;
                }
            }
        }
        Some(())
    }

    fn zeile(&self, gruppe: &str) -> String {
        let mut text = format!(
            "{gruppe} · {} bewertet, {} ohne Einstieg, {} offen.",
            self.faelle, self.kein_einstieg, self.offen
        );
        if self.faelle > 0 {
            let _ = write!(
                text,
                " Durch Abwarten vermiedene Verluste {}, entgangene Gewinne {}.",
                self.vermieden, self.entgangen
            );
            if self.offen == 0
                && let Some(netto) = self.vermieden.checked_sub(self.entgangen)
                && let Ok(n) = i64::try_from(self.faelle)
                && let Some(mittel) = netto.0.checked_div_euclid(n)
            {
                let _ = write!(
                    text,
                    " Saldo der Einzelvergleiche {netto}. Abwarten brachte im Mittel {} je möglichem Einstieg.",
                    Cent(mittel)
                );
            }
        }
        text
    }
}

pub(super) fn bericht(daten: &Path, stand: &Stand, zeitraum: Zeitraum, jetzt: Zeitpunkt) -> String {
    let mut text = String::from("\n## Finanzmarktstress und Abwarten · Papiervergleich\n\n");
    let archiv = Archiv::laden(daten, jetzt);
    let markt = Markt::am(stand, jetzt);
    let mut hoch = Bilanz::default();
    let mut sonst = Bilanz::default();
    let mut fehlt = 0_usize;
    let mut zeilen = String::new();
    for tag in zeitraum.tage() {
        let Some(stichtag) = stand.wissensstichtag(tag).filter(|t| *t <= jetzt) else {
            continue;
        };
        let Some(lage) = archiv.vorher(stichtag) else {
            fehlt = fehlt.saturating_add(1);
            continue;
        };
        let ergebnis = markt
            .as_ref()
            .and_then(|m| m.fall(stand, stichtag))
            .unwrap_or(Ergebnis::Offen);
        let (gruppe, bilanz) = if lage.abwarten() {
            ("Abwarten", &mut hoch)
        } else {
            ("Vergleich", &mut sonst)
        };
        if bilanz.erfasse(&ergebnis).is_none() {
            text.push_str("Vergleich nicht berechenbar.\n");
            return text;
        }
        let wert = match ergebnis {
            Ergebnis::Offen => "offen".into(),
            Ergebnis::KeinEinstieg => "kein Einstieg".into(),
            Ergebnis::Netto(wert) => wert.to_string(),
        };
        let _ = writeln!(
            zeilen,
            "| {tag} | {} | {} | {} | {} | {gruppe} | {wert} |",
            lage.messung, lage.abruf, lage.euro, lage.usa
        );
    }
    let _ = writeln!(
        text,
        "Quelle EZB, New CISS. Eigene Auswertung je Papiertag. Tage ohne bestätigten Abruf vor dem Wissensstichtag · {fehlt}.\n"
    );
    if zeilen.is_empty() {
        text.push_str("Noch kein rechtzeitiger Tagesstand im Zeitraum.\n");
        return text;
    }
    text.push_str("Wie wäre Abwarten gegenüber einem EUNL-Kauf für fünf Xetra-Sitzungen ausgegangen? Im Test bleibt das Geld unverzinst, wenn in beiden Regionen mindestens 48 der 60 vorherigen Messwerte niedriger lagen. Die zweite Gruppe zeigt die gleiche Rechnung an den übrigen Tagen.\n\n");
    text.push_str("Je Stichtag 1.000 € mit ganzen Anteilen, Gebührenreserve und Kaufgrenze 1 % über dem zuvor belegten Schluss. Einstieg am ersten erreichbaren Schluss, Verkauf fünf Sitzungen später. Beide Seiten enthalten Modellspread und Gebühren. Die Fenster können sich überschneiden. Der Saldo ist kein Depotgewinn oder Nachweis eines Vorteils. Der Durchschnitt je möglichem Einstieg ist auf Cent abgerundet.\n\n");
    let _ = writeln!(
        text,
        "{}\n\n{}\n",
        hoch.zeile("Beide Regionen erhöht"),
        sonst.zeile("Übrige Tage")
    );
    text.push_str("| Papiertag | EZB-Stand | Abruf UTC | Euroraum über n/60 | USA über n/60 | Gruppe | EUNL netto gegen Bargeld |\n|---|---|---|---:|---:|---|---:|\n");
    text + &zeilen
}
