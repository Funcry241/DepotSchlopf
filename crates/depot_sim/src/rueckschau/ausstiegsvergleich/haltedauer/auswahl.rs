//! B6.2/B6.3. Historische Xetra-Signale ohne Zugriff auf den nächsten Schluss.
use super::super::Schluss;
use super::{BP_GANZ, Cent, Datum, Historie, Isin, PLATZ, Verlauf};
use depot_kern::{Preis, dividenden::Buch};
use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;

#[cfg(test)]
mod tests;

const TREND: usize = 200;
const MAX_KURSE: usize = 251;

#[derive(Default)]
struct Spur {
    folge: VecDeque<Schluss>,
    roh: VecDeque<Preis>,
    summe: Preis,
}

impl Spur {
    fn anhaengen(
        &mut self,
        h: &Historie,
        id: &Isin,
        vorher: Option<Datum>,
        tag: Datum,
        zuschlag: Option<Preis>,
    ) {
        // Nur zusammenhängende Abschnitte. Bei einem Schnitt darf der neue
        // Schluss eine neue Reihe beginnen, der alte Abschnitt endet dort.
        if zuschlag.is_none() || vorher.is_none_or(|d| h.fenster(id, &[d, tag]).is_none()) {
            *self = Self::default();
        }
        if let Some(mut kurs) = h.kurse.get(id).and_then(|kurse| kurse.get(&tag)).copied() {
            let Some(summe) = zuschlag.and_then(|z| self.summe.checked_add(z)) else {
                *self = Self::default();
                return;
            };
            let Some(wert) = kurs.preis.checked_add(summe) else {
                *self = Self::default();
                return;
            };
            self.summe = summe;
            if self.folge.len() >= MAX_KURSE {
                self.folge.pop_front();
                self.roh.pop_front();
            }
            self.roh.push_back(kurs.preis);
            kurs.preis = wert;
            self.folge.push_back(kurs);
        }
    }

    fn signal(&mut self) -> Signal {
        let kurse = self.folge.make_contiguous();
        let rang = |von: usize, bis: usize| {
            let start = kurse.len().checked_sub(von.checked_add(1)?)?;
            let ende = kurse.len().checked_sub(bis)?;
            // Kurs plus aufgelaufene Ansprüche. Im Zähler fallen Ansprüche
            // vor dem Start heraus. Nenner ist der damalige unbereinigte Kurs.
            let fenster = kurse.get(start..ende)?;
            fenster
                .last()?
                .preis
                .checked_sub(fenster.first()?.preis)?
                .in_bp_von(*self.roh.get(start)?)
        };
        Signal {
            staerke: [rang(20, 0), rang(140, 20), rang(250, 20)],
            trend: trend(kurse),
        }
    }
}

fn trend(kurse: &[Schluss]) -> Option<bool> {
    let fenster = kurse.get(kurse.len().checked_sub(TREND)?..)?;
    let summe = fenster
        .iter()
        .try_fold(0i128, |s, k| s.checked_add(i128::from(k.preis.fein())))?;
    let heute = i128::from(fenster.last()?.preis.fein());
    Some(heute.checked_mul(i128::try_from(TREND).ok()?)? > summe)
}

#[derive(Clone)]
struct Signal {
    staerke: [Option<i64>; 3],
    trend: Option<bool>,
}

#[derive(Default)]
pub(super) struct Bericht {
    spuren: BTreeMap<Isin, Spur>,
    vorher: Option<Datum>,
    reihen: [Reihe; 3],
    offen: usize,
}

#[derive(Default)]
struct Reihe {
    ohne_rang: usize,
    luecken: usize,
    ohne_kauf: usize,
    erster: Option<Datum>,
    letzter: Option<Datum>,
    gegen_etf: Mittel,
    gegen_liste: Mittel,
    aktie: Filter,
    markt: Filter,
}

#[derive(Default)]
struct Mittel {
    n: usize,
    summe: [i128; 3],
}

impl Mittel {
    // Divisor 1 für den Einzelvergleich, Listengröße für den Mittelwert
    // aller unabhängigen Einzelkäufe mit jeweils demselben Platz.
    fn buche(&mut self, betrag: [Cent; 3], gegen: [i128; 3], divisor: i128) -> Option<()> {
        let mut neu = self.summe;
        for ((summe, wert), basis) in neu.iter_mut().zip(betrag).zip(gegen) {
            let differenz = i128::from(wert.0)
                .checked_mul(divisor)?
                .checked_sub(basis)?;
            *summe = summe.checked_add(differenz)?;
        }
        self.n = self.n.checked_add(1)?;
        self.summe = neu;
        Some(())
    }

    fn bp(&self, divisor: usize) -> Option<[i128; 3]> {
        let basis = i128::try_from(self.n.checked_mul(divisor)?)
            .ok()?
            .checked_mul(i128::from(PLATZ.0))?;
        let mut werte = self.summe;
        for wert in &mut werte {
            *wert = wert
                .checked_mul(i128::from(BP_GANZ))?
                .checked_div_euclid(basis)?;
        }
        Some(werte)
    }

    fn zeile(&self, text: &mut String, art: &str, divisor: usize) {
        if let Some([kurz, mittel, lang]) = self.bp(divisor) {
            let _ = writeln!(
                text,
                "| {art} | {} | {kurz:+} | {mittel:+} | {lang:+} |",
                self.n
            );
        } else {
            let _ = writeln!(text, "| {art} | {} | offen | offen | offen |", self.n);
        }
    }
}

fn cent(werte: [Cent; 3]) -> [i128; 3] {
    werte.map(|c| i128::from(c.0))
}

#[derive(Default)]
struct Filter {
    wirkung: Mittel,
    gegen_etf: Mittel,
    ausgesetzt: usize,
}

impl Filter {
    fn buche(&mut self, signal: Option<bool>, wahl: [Cent; 3], etf: [Cent; 3]) -> Option<()> {
        let Some(kaufen) = signal else {
            return Some(());
        };
        let mit = if kaufen {
            wahl
        } else {
            self.ausgesetzt = self.ausgesetzt.checked_add(1)?;
            [Cent::NULL; 3]
        };
        self.wirkung.buche(mit, cent(wahl), 1)?;
        self.gegen_etf.buche(mit, cent(etf), 1)
    }
}

fn ergebnis(v: Verlauf) -> Option<[Cent; 3]> {
    match v {
        Verlauf::Fertig(werte) => Some(werte),
        Verlauf::KeinKauf => Some([Cent::NULL; 3]),
        Verlauf::Luecke | Verlauf::Offen => None,
    }
}

fn listenwert(wege: &[Verlauf]) -> Option<[i128; 3]> {
    let mut summe = [0i128; 3];
    for v in wege {
        for (s, c) in summe.iter_mut().zip(ergebnis(*v)?) {
            *s = s.checked_add(i128::from(c.0))?;
        }
    }
    Some(summe)
}

// Vollständige Rangliste, Gleichstand nach ISIN. Kein Nachrücken bei
// verfehltem Limit oder fehlendem Zukunftskurs des Spitzenwerts.
fn spitze(ids: &[Isin], daten: &[Signal], regel: usize) -> Option<usize> {
    let mut bester = None;
    for (nr, (id, d)) in ids.iter().zip(daten).enumerate() {
        let bp = (*d.staerke.get(regel)?)?;
        if bester.is_none_or(|(wert, isin, _)| bp > wert || (bp == wert && id < isin)) {
            bester = Some((bp, id, nr));
        }
    }
    bester.map(|(_, _, nr)| nr)
}

impl Bericht {
    pub(super) fn signale(
        &mut self,
        h: &Historie,
        tag: Datum,
        ids: &[Isin],
        etf: &Isin,
        buch: Option<&Buch>,
    ) -> Signale {
        let mut lies = |id: &Isin| {
            let spur = self.spuren.entry(id.clone()).or_default();
            let zuschlag = match buch {
                Some(b) if id != etf => b.0.get(id).and_then(|r| r.am(tag)),
                _ => Some(Preis::NULL),
            };
            spur.anhaengen(h, id, self.vorher, tag, zuschlag);
            spur.signal()
        };
        let daten = ids.iter().map(&mut lies).collect::<Vec<_>>();
        let markt = lies(etf).trend;
        self.vorher = Some(tag);
        Signale {
            wahl: [0, 1, 2].map(|r| spitze(ids, &daten, r)),
            daten,
            markt,
        }
    }

    pub(super) fn tag(
        &mut self,
        tag: Datum,
        signale: &Signale,
        wege: &[Verlauf],
        bezug: Verlauf,
    ) -> Option<()> {
        let liste = listenwert(wege);
        for (reihe, nr) in self.reihen.iter_mut().zip(signale.wahl) {
            let Some(nr) = nr else {
                reihe.ohne_rang = reihe.ohne_rang.checked_add(1)?;
                continue;
            };
            let weg = *wege.get(nr)?;
            let (Some(wahl), Some(etf)) = (ergebnis(weg), ergebnis(bezug)) else {
                reihe.luecken = reihe.luecken.checked_add(1)?;
                continue;
            };
            if weg == Verlauf::KeinKauf {
                reihe.ohne_kauf = reihe.ohne_kauf.checked_add(1)?;
            }
            reihe.erster.get_or_insert(tag);
            reihe.letzter = Some(tag);
            reihe.gegen_etf.buche(wahl, cent(etf), 1)?;
            if let Some(summe) = liste {
                reihe
                    .gegen_liste
                    .buche(wahl, summe, i128::try_from(wege.len()).ok()?)?;
            }
            reihe.aktie.buche(signale.daten.get(nr)?.trend, wahl, etf)?;
            reihe.markt.buche(signale.markt, wahl, etf)?;
        }
        Some(())
    }

    pub(super) fn offen(&mut self) {
        self.offen = self.offen.saturating_add(1);
    }
}

pub(super) struct Signale {
    wahl: [Option<usize>; 3],
    daten: Vec<Signal>,
    markt: Option<bool>,
}

impl Signale {
    // Alle Gattungen werden schon vor dem Eintritt beobachtet. Erst für
    // den Kauf wird exakt die an diesem Tag gültige Teilmenge gereiht.
    pub(super) fn teilmenge(&self, alle: &[Isin], aktiv: &[Isin]) -> Option<Self> {
        let daten = aktiv
            .iter()
            .map(|id| self.daten.get(alle.binary_search(id).ok()?).cloned())
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            wahl: [0, 1, 2].map(|r| spitze(aktiv, &daten, r)),
            daten,
            markt: self.markt,
        })
    }

    pub(super) fn hat_rang(&self) -> bool {
        self.wahl.iter().any(Option::is_some)
    }
}

impl Bericht {
    pub(super) fn schreiben(&self, text: &mut String, anzahl: usize, mit: bool) {
        if mit {
            text.push_str("\n### Momentum und Trend mit Dividenden\n\nRang nach Kursänderung plus Ansprüchen im jeweiligen Fenster. Trend am Kurs zuzüglich aufgelaufener Ansprüche. Unveränderte Kaufpreise, Kosten und Fristen. Nur vollständig belegte Ranglisten, kein Nachrücken.\n");
        } else {
            text.push_str("\n## Momentum-Auswahl und Trendfilter\n\nJe Xetra-Tag gewinnt der höchste Kurszuwachs bis zum Vorabend oder zum angegebenen Abstand davor. Gleichstand in Basispunkten entscheidet die kleinere ISIN. Alle zehn heutigen Papieraktien müssen für den Rang vorliegen. Diese feste Liste kann das Ergebnis verzerren.\n\nWie im Fristvergleich je 3.000 € mit Limit, Gebühren und Spread. Ausgebliebene Käufe bleiben in bar, auch bei EUNL. Kein Nachrücken. Aktien ohne Dividenden gegen den thesaurierenden EUNL. Die Liste ist das Mittel aller zehn Einzelversuche an vollständig belegten Tagen.\n\nJeder Filter erlaubt den Kauf nur über dem eigenen Durchschnitt der letzten 200 Schlüsse einschließlich Vorabend. Sonst bleibt der Platz in bar. Wirkung gegen dieselbe Auswahl ohne Filter nur an Tagen mit bekanntem Signal.\n\nMittlerer Vorsprung in Basispunkten je Platz nach 5, 20 und 60 Xetra-Tagen. Schwerpunkt 20 Tage. Überlappende Fenster ohne Wiederanlage und ohne Depoturteil.\n");
        }
        self.tabellen(text, anzahl);
    }
    pub(super) fn hat_ergebnis(&self) -> bool {
        self.reihen.iter().any(|r| r.gegen_etf.n > 0)
    }
    pub(super) fn tabellen(&self, text: &mut String, anzahl: usize) {
        let _ = writeln!(
            text,
            "Noch keine 60 Folgetage für {} Einstiege.",
            self.offen
        );
        for (titel, r) in [
            "20 Tage",
            "120 Tage mit 20 Tagen Abstand",
            "12−1 · vom 250. bis zum 20. Tag vor dem Signal",
        ]
        .into_iter()
        .zip(&self.reihen)
        {
            let _ = writeln!(text, "\n### {titel}\n");
            if let Some((von, bis)) = r.erster.zip(r.letzter) {
                let _ = writeln!(text, "Einstiege von {von} bis {bis}.");
            }
            let _ = writeln!(
                text,
                "{} ohne Rang · {} mit Datenlücke oder Kursbruch nach der Wahl · {} ohne Aktienkauf. Kauf ausgesetzt an {} Tagen wegen Aktie und {} wegen EUNL.\n",
                r.ohne_rang, r.luecken, r.ohne_kauf, r.aktie.ausgesetzt, r.markt.ausgesetzt
            );
            text.push_str("| Vergleich | Einstiegstage | 5 Tage | 20 Tage | 60 Tage |\n|---|---:|---:|---:|---:|\n");
            r.gegen_etf.zeile(text, "Auswahl gegen EUNL", 1);
            r.gegen_liste.zeile(text, "Auswahl gegen Liste", anzahl);
            for (f, wirkung, bezug) in [
                (
                    &r.aktie,
                    "Wirkung des Aktienfilters",
                    "Mit Aktienfilter gegen EUNL",
                ),
                (
                    &r.markt,
                    "Wirkung des EUNL-Filters",
                    "Mit EUNL-Filter gegen EUNL",
                ),
            ] {
                f.wirkung.zeile(text, wirkung, 1);
                f.gegen_etf.zeile(text, bezug, 1);
            }
        }
    }
}
