//! Vier getrennte Papierdepots. Die Rechnung hat weder Zugriff auf einen Broker noch
//! Schreibzugriff auf das Journal. Nur der Dienst darf vollständige Tage anhängen.
use std::collections::BTreeMap;

use depot_journal::Stand;
use depot_kern::{
    Boerse, Cent, Datum, Grenzen, Isin, Preis, Rundung, Zeitpunkt, liste::boerse_von,
    messlatte::ibkr::LANGFRIST as P,
};
use depot_regelwerk::langfrist::{self, Entscheidung, Lage};

pub mod auswahl;
mod belege;
mod bestaetigung;
pub mod einzel;
pub mod messpaket;
use belege::Belege;

pub(crate) const GEWICHT: i64 = 3_333;
pub const START: Cent = depot_kern::messlatte::ibkr::PLAN_PAPIER.startkapital;
pub const ARCHIV_START: Cent = Cent(100_000);
pub const WECHSEL: &str = "Auftrag geändert · Papiervergleich mit 10.000 Euro (V3).";

/// Der erste Vermerk bleibt auch nach Neustarts maßgeblich.
pub fn auftragswechsel(stand: &Stand) -> Option<Datum> {
    stand.begruendungen().iter().find_map(|(tag, wer, text)| {
        (wer == "Papiertag" && text.ends_with(WECHSEL)).then_some(*tag)
    })
}

const RECHNUNG: &str = "Rechnung nicht belegbar";
const XETRA: Boerse = Boerse::Xetra;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Steuerbeleg {
    Kauf(Datum, Isin, u64, Cent, Cent),
    Verkauf(Datum, Isin, Cent),
    Fondsschluss(Isin, Cent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wert {
    /// Nur zur nachgelagerten Schätzung, einschließlich reiner US-Handelstage.
    pub steuerbelege: Vec<Steuerbeleg>,
    pub netto: Cent,
    /// Zusatzinformation zur Anzeige, weder Buchung noch Eingang des Haupttests.
    /// Bei einer geschlossenen Börse gibt es keinen ausführbaren Schluss für den Tag.
    pub nach_verkauf: Option<Cent>,
    pub bar: Cent,
    pub gebuehren: Cent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub tag: Datum,
    pub halten: Wert,
    pub regel: Wert,
    pub forschung: Wert,
    pub mechanisch: Wert,
    pub ki: Cent,
    pub gruende: Vec<String>,
    pub rang_vollstaendig: bool,
}

#[derive(Debug)]
pub struct Messung {
    pub start: Datum,
    pub tage: Vec<Tag>,
    /// Die erste Lücke stoppt die ganze Reihe. Kein Überspringen und kein Ersatzkurs.
    pub offen: Option<(Datum, String)>,
}

#[derive(Debug)]
struct Kauf {
    reihe: &'static str,
    isin: Isin,
    limit: Cent,
    gewicht: i64,
    dauer: u16,
    verlaengert: bool,
    stopp: Option<i64>,
}

#[derive(Debug)]
struct Position {
    stueck: u64,
    rest: u16,
    stopp: Option<Cent>,
    ausstieg: bool,
}

#[derive(Debug)]
struct Depot {
    steuerbelege: Vec<Steuerbeleg>,
    bar: Cent,
    gebuehren: Cent,
    positionen: BTreeMap<Isin, Position>,
    gutschriften: Vec<(Datum, Cent)>,
    vortag: Cent,
    hoch: Cent,
}

impl Default for Depot {
    fn default() -> Self {
        Self {
            steuerbelege: Vec::new(),
            bar: START,
            gebuehren: Cent::NULL,
            positionen: BTreeMap::new(),
            gutschriften: Vec::new(),
            vortag: START,
            hoch: START,
        }
    }
}

impl Depot {
    fn frei(&self, tag: Datum) -> Option<Cent> {
        self.gutschriften
            .iter()
            .filter(|(ab, _)| *ab > tag)
            .try_fold(self.bar, |geld, (_, wert)| geld.checked_sub(*wert))
    }

    fn verkaufswert(&self, markt: &Belege, tag: Datum, ki: Cent) -> Option<Cent> {
        let g = Grenzen::standard();
        self.positionen
            .iter()
            .try_fold(self.bar.checked_sub(ki)?, |bar, (isin, p)| {
                let platz = boerse_von(isin)?;
                if !platz.handelstag(tag) {
                    return None;
                }
                let preis = markt.schluss(isin, tag).ok()?;
                let geld = g.papierkurs(platz, preis, Rundung::Ab)?;
                let volumen = geld.mal_stueck(p.stueck)?;
                bar.checked_add(volumen.checked_sub(g.gebuehren().fuer(volumen)?)?)
            })
    }

    fn bewerten(&mut self, markt: &Belege, tag: Datum, ki: Cent) -> Result<Wert, String> {
        let mut wert = self.bar;
        for (isin, p) in &self.positionen {
            let kurs = markt.bewertung(isin, tag)?;
            if depot_kern::liste::ETF_ISIN.contains(&isin.als_str())
                && let Some(cent) = kurs.mal_stueck(1, Rundung::Ab)
            {
                self.steuerbelege
                    .push(Steuerbeleg::Fondsschluss(isin.clone(), cent));
            }
            let volumen = kurs.mal_stueck(p.stueck, Rundung::Ab).ok_or(RECHNUNG)?;
            wert = wert.checked_add(volumen).ok_or(RECHNUNG)?;
        }
        self.vortag = wert;
        self.hoch = self.hoch.max(wert);
        Ok(Wert {
            steuerbelege: std::mem::take(&mut self.steuerbelege),
            netto: wert.checked_sub(ki).ok_or(RECHNUNG)?,
            nach_verkauf: self.verkaufswert(markt, tag, ki),
            bar: self.bar,
            gebuehren: self.gebuehren,
        })
    }

    fn kaufe(
        &mut self,
        tag: Datum,
        isin: &Isin,
        brief: Cent,
        n: u64,
        dauer: u16,
        stopp: Option<i64>,
    ) -> Option<()> {
        let wert = brief.mal_stueck(n)?;
        let gebuehr = Grenzen::standard().gebuehren().fuer(wert)?;
        self.bar = self
            .bar
            .checked_sub(wert)?
            .checked_sub(gebuehr)
            .filter(|b| *b >= Cent::NULL)?;
        self.gebuehren = self.gebuehren.checked_add(gebuehr)?;
        let bisher = self.positionen.get(isin).map_or(0, |p| p.stueck);
        let stopp = match stopp {
            Some(bp) => Some(brief.checked_sub(brief.anteil_bp_auf(bp)?)?),
            None => None,
        };
        self.steuerbelege
            .push(Steuerbeleg::Kauf(tag, isin.clone(), n, wert, gebuehr));
        self.positionen.insert(
            isin.clone(),
            Position {
                stueck: bisher.checked_add(n)?,
                rest: dauer,
                stopp,
                ausstieg: false,
            },
        );
        Some(())
    }

    fn ausstiege(
        &mut self,
        markt: &Belege,
        tag: Datum,
        name: &str,
        gruende: &mut Vec<String>,
    ) -> Result<(), String> {
        self.gutschriften.retain(|(ab, _)| *ab > tag);
        let mut verkauft = Vec::new();
        for (isin, p) in &mut self.positionen {
            let platz = boerse_von(isin).ok_or(RECHNUNG)?;
            if !platz.handelstag(tag) {
                continue;
            }
            let preis = markt.schluss(isin, tag)?;
            let geld = Grenzen::standard()
                .papierkurs(platz, preis, Rundung::Ab)
                .ok_or(RECHNUNG)?;
            p.rest = p.rest.saturating_sub(1);
            // Ein am Schluss ausgelöster Stopp ist erst am nächsten Schluss ausführbar.
            if !p.ausstieg && p.rest > 0 {
                p.ausstieg = p.stopp.is_some_and(|s| geld <= s);
                continue;
            }
            let wert = geld.mal_stueck(p.stueck).ok_or(RECHNUNG)?;
            let gebuehr = Grenzen::standard().gebuehren().fuer(wert).ok_or(RECHNUNG)?;
            let erloes = wert.checked_sub(gebuehr).ok_or(RECHNUNG)?;
            self.gebuehren = self.gebuehren.checked_add(gebuehr).ok_or(RECHNUNG)?;
            self.bar = self.bar.checked_add(erloes).ok_or(RECHNUNG)?;
            self.steuerbelege
                .push(Steuerbeleg::Verkauf(tag, isin.clone(), erloes));
            self.gutschriften.push((
                depot_journal::konto::papier_valuta(tag).ok_or(RECHNUNG)?,
                erloes,
            ));
            let grund = if p.ausstieg { "Stopp" } else { "Frist" };
            gruende.push(format!("{name} {isin} {grund} −{} zu {geld}", p.stueck));
            verkauft.push(isin.clone());
        }
        for isin in verkauft {
            self.positionen.remove(&isin);
        }
        Ok(())
    }

    fn vorschlag(&mut self, markt: &Belege, tag: Datum, k: &Kauf) -> Result<String, String> {
        let g = Grenzen::standard();
        if self.positionen.contains_key(&k.isin) {
            return Ok("bereits gehalten".into());
        }
        if self.positionen.len() >= 3 {
            return Ok("drei Positionen belegt".into());
        }
        let ziel = self.vortag.anteil_bp_ab(k.gewicht).ok_or(RECHNUNG)?;
        let frei = self.frei(tag).ok_or(RECHNUNG)?;
        let n = crate::schattenkandidaten::modell_stueck(
            &g,
            Preis::aus_cent(ziel).ok_or(RECHNUNG)?,
            frei,
            k.limit,
        )
        .ok_or(RECHNUNG)?;
        if n == 0 {
            return Ok("Stückelung, Mindestorder oder Deckung".into());
        }
        let boerse = boerse_von(&k.isin).ok_or(RECHNUNG)?;
        let kurs = markt.schluss(&k.isin, tag)?;
        let brief = g.papierkurs(boerse, kurs, Rundung::Auf).ok_or(RECHNUNG)?;
        if brief > k.limit {
            return Ok("Limit verfehlt".into());
        }
        if brief.mal_stueck(n).ok_or(RECHNUNG)? < g.min_order() {
            return Ok("unter Papier-Mindestorder".into());
        }
        self.kaufe(tag, &k.isin, brief, n, k.dauer, k.stopp)
            .ok_or(RECHNUNG)?;
        Ok(format!("+{n} zu {brief}"))
    }
}

#[derive(Default)]
struct Versuch {
    archiv: bool,
    halten: Depot,
    regel: Depot,
    forschung: Depot,
    mechanisch: Depot,
    ki: Cent,
    gruende: Vec<String>,
    rang_fehlt: bool,
}

fn regelstueck(regel: &Depot, etf: &Isin, geld: Cent, brief: Cent) -> Option<(u64, &'static str)> {
    let lage = Lage {
        geld,
        brief,
        bestand: regel.positionen.get(etf).map_or(0, |p| p.stueck),
        bargeld: regel.bar,
        frei: regel.bar,
        tagesstart: regel.vortag,
        hochstand: regel.hoch,
        letzte_kennung: 0,
    };
    Some(match langfrist::entscheide(&lage)? {
        Entscheidung::Halt => (0, "Halt"),
        Entscheidung::Halten => (0, "Halten"),
        Entscheidung::Auftrag(a) => (a.auftrag().stueck, "Kauf"),
    })
}

impl Versuch {
    fn alt() -> Self {
        let depot = || Depot {
            bar: ARCHIV_START,
            vortag: ARCHIV_START,
            hoch: ARCHIV_START,
            ..Depot::default()
        };
        Self {
            archiv: true,
            halten: depot(),
            regel: depot(),
            forschung: depot(),
            mechanisch: depot(),
            ..Self::default()
        }
    }

    fn etf(&mut self, tag: Datum, preis: Preis) -> Option<()> {
        let etf = Isin::neu(P.etf_isin).ok()?;
        let g = Grenzen::standard();
        let geld = g.papierkurs(XETRA, preis, Rundung::Ab)?;
        let brief = g.papierkurs(XETRA, preis, Rundung::Auf)?;
        if self.halten.positionen.is_empty() {
            let einsatz = self.halten.bar;
            let mut n = u64::try_from(einsatz.0.checked_div(brief.0)?).ok()?;
            while n > 0 {
                let v = brief.mal_stueck(n)?;
                if v.checked_add(g.gebuehren().fuer(v)?)? <= einsatz {
                    break;
                }
                n = n.checked_sub(1)?;
            }
            if n == 0 {
                return None;
            }
            self.halten.kaufe(tag, &etf, brief, n, 0, None)?;
            self.gruende.push(format!("R0 EUNL +{n} zu {brief}"));
        }
        let (n, grund) = if self.archiv {
            regelstueck(&self.regel, &etf, geld, brief)?
        } else {
            messpaket::plan::regel(&self.regel, &etf, geld, brief)?
        };
        if n > 0 {
            self.regel.kaufe(tag, &etf, brief, n, 0, None)?;
            self.gruende.push(format!("R1 EUNL +{n} zu {brief}"));
        } else {
            self.gruende.push(format!("R1 {grund}"));
        }
        Some(())
    }

    fn tag(&mut self, markt: &Belege, tag: Datum) -> Result<Option<Tag>, String> {
        self.ki = self.ki.checked_add(markt.kosten(tag)?).ok_or(RECHNUNG)?;
        if !self.archiv {
            for k in markt.kaeufe.get(&tag).into_iter().flatten() {
                if k.reihe == "R2" {
                    self.forschung.bestaetige(k);
                } else {
                    self.mechanisch.bestaetige(k);
                }
            }
        }
        self.forschung
            .ausstiege(markt, tag, "R2", &mut self.gruende)?;
        self.mechanisch
            .ausstiege(markt, tag, "R3", &mut self.gruende)?;
        self.rang_fehlt |= markt.ohne_rang.contains(&tag);
        if let Some(gruende) = markt.gruende.get(&tag) {
            self.gruende.extend(gruende.iter().cloned());
        }
        for k in markt.kaeufe.get(&tag).into_iter().flatten() {
            let depot = if k.reihe == "R2" {
                &mut self.forschung
            } else {
                &mut self.mechanisch
            };
            let grund = if self.archiv {
                depot.vorschlag(markt, tag, k)?
            } else {
                depot.vorschlag_v3(markt, tag, k)?
            };
            self.gruende.push(format!("{} {} {grund}", k.reihe, k.isin));
        }
        if !XETRA.handelstag(tag) {
            return Ok(None);
        }
        let etf = Isin::neu(P.etf_isin).map_err(|_| RECHNUNG)?;
        self.etf(tag, markt.schluss(&etf, tag)?).ok_or(RECHNUNG)?;
        Ok(Some(Tag {
            tag,
            halten: self.halten.bewerten(markt, tag, Cent::NULL)?,
            regel: self.regel.bewerten(markt, tag, Cent::NULL)?,
            forschung: self.forschung.bewerten(markt, tag, self.ki)?,
            mechanisch: self.mechanisch.bewerten(markt, tag, Cent::NULL)?,
            ki: self.ki,
            rang_vollstaendig: !self.rang_fehlt,
            gruende: std::mem::take(&mut self.gruende),
        }))
    }
}

/// Vollständige Wiederholung ab dem einmal festgelegten Start. Der letzte
/// verfügbare Handelsschluss einer am Stichtag geschlossenen Börse bleibt gültig.
pub fn messen(stand: &Stand, start: Datum, jetzt: Zeitpunkt) -> Messung {
    rechnen(stand, start, jetzt, Versuch::default())
}

/// Nur zum Belegabgleich geschlossener v1/v2-Dateien. Kein zweites Urteil.
pub fn archiv_messen(stand: &Stand, start: Datum, jetzt: Zeitpunkt) -> Messung {
    rechnen(stand, start, jetzt, Versuch::alt())
}

fn rechnen(stand: &Stand, start: Datum, jetzt: Zeitpunkt, mut versuch: Versuch) -> Messung {
    let mut aus = Messung {
        start,
        tage: Vec::new(),
        offen: None,
    };
    let Some(heute) = jetzt.frankfurt_tag() else {
        return aus;
    };
    let markt = Belege::fuer_versuch(stand, start, jetzt, versuch.archiv);
    let boersen = depot_kern::liste::boersen();
    let mut tag = start;
    while tag <= heute {
        if tag == heute
            && depot_kern::liste::erster_schluss(tag, &boersen).is_none_or(|t| t > jetzt)
        {
            break;
        }
        // Auch reine US-Handelstage können Bestände und Kosten der nächsten
        // Xetra-Zeile ändern. Der Zeitplan verlangt für jeden Handelstag einen Abschluss.
        if boersen.iter().any(|b| b.handelstag(tag)) && stand.schlussbeleg(tag).is_none() {
            aus.offen = Some((tag, "Papierabschluss steht aus".into()));
            break;
        }
        match versuch.tag(&markt, tag) {
            Ok(Some(zeile)) => aus.tage.push(zeile),
            Ok(None) => (),
            Err(grund) => {
                aus.offen = Some((tag, grund));
                break;
            }
        }
        let Some(folge) = tag.plus_tage(1) else {
            break;
        };
        tag = folge;
    }
    aus
}

/// Abgerechnete Papierkosten beider Berater, wie bei R2. Der laufende
/// Beratungstag mit seinen offenen Reservierungen bleibt außerhalb.
pub(crate) fn papierkosten(stand: &Stand, von: Datum, bis: Datum) -> Option<Cent> {
    let mut markt = Belege::default();
    markt.kosten_erfassen(stand, von, None);
    markt
        .kosten
        .range(von..=bis)
        .try_fold(Cent::NULL, |summe, (_, betrag)| {
            summe.checked_add((*betrag)?)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn datum(t: u8) -> Result<Datum, String> {
        Datum::neu(2026, 12, t).ok_or_else(|| "Datum".into())
    }

    fn isin(s: &str) -> Result<Isin, String> {
        Isin::neu(s).map_err(|e| format!("{e:?}"))
    }

    fn preis(c: i64) -> Result<Preis, String> {
        Preis::aus_cent(Cent(c)).ok_or_else(|| "Preis".into())
    }

    #[test]
    fn erstfrage_und_r2_belasten_dieselben_papierkosten() -> Result<(), String> {
        use depot_journal::{Journal, KiZweck};
        use depot_kern::BeraterId;
        let ort = std::env::temp_dir().join(format!("depot-r2-kosten-{}", std::process::id()));
        std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
        let pfad = ort.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let tag = datum(17)?;
        let jetzt = Zeitpunkt::frankfurt(tag, 23, 0, 0).ok_or("Zeit")?;
        let mut soll = Cent::NULL;
        for (wer, zweck) in [
            (BeraterId::Maus, KiZweck::Erstmeinung),
            (BeraterId::Dachs, KiZweck::Erstmeinung),
            (BeraterId::Dachs, KiZweck::Simulation),
        ] {
            let r = j
                .reserviere_fuer(wer, tag, 1, zweck)
                .map_err(|e| format!("{e:?}"))?
                .abrechnung(110, 40)
                .ok_or("Abrechnung")?;
            if zweck != KiZweck::Simulation {
                assert_eq!(papierkosten(j.stand(), tag, tag), None);
                soll = soll.checked_add(r.kosten()).ok_or(RECHNUNG)?;
            }
            j.rechne_ki_ab(&r).map_err(fehler)?;
        }
        let markt = Belege::fuer_versuch(j.stand(), tag, jetzt, false);
        assert_eq!(markt.kosten(tag)?, soll);
        assert_eq!(papierkosten(j.stand(), tag, tag), Some(soll));
        assert_eq!(
            papierkosten(j.stand(), datum(16)?, datum(16)?),
            Some(Cent::NULL)
        );
        drop(j);
        std::fs::remove_dir_all(ort).map_err(|e| e.to_string())
    }

    #[test]
    fn positives_buchergebnis_kann_nach_modellverkauf_negativ_sein() -> Result<(), String> {
        let mut depot = Depot::default();
        let mut markt = Belege::default();
        let tag = datum(14)?;
        let sap = isin("DE0007164600")?;
        let ki = Cent(10);
        assert_eq!(depot.verkaufswert(&markt, tag, ki), START.checked_sub(ki));
        depot
            .kaufe(tag, &sap, Cent(10_000), 3, 5, None)
            .ok_or(RECHNUNG)?;
        assert_eq!(depot.verkaufswert(&markt, tag, ki), None);
        markt.preise.insert((tag, sap.clone()), preis(10_080)?);
        let wert = depot.bewerten(&markt, tag, ki)?;
        // 3 × 100,80 € gegen 3 × 100 € Kauf, einmal Kaufgebühr und 10 Cent KI.
        assert_eq!(wert.netto, Cent(1_000_080));
        // 3 × 100,74 € Geldkurs, zusätzlich einmal 1,50 € Verkaufsgebühr.
        assert_eq!(wert.nach_verkauf, Some(Cent(999_912)));
        assert_eq!((wert.bar, wert.gebuehren), (Cent(969_850), Cent(150)));
        assert_eq!(depot.positionen.get(&sap).map(|p| p.stueck), Some(3));
        assert_eq!(depot.vortag, Cent(1_000_090));
        Ok(())
    }

    #[test]
    fn kein_verkauf_zum_alten_kurs_einer_geschlossenen_boerse() -> Result<(), String> {
        let mut d = Depot::default();
        let mut markt = Belege::default();
        let wert = isin("US0231351067")?;
        let feiertag = Datum::neu(2026, 11, 26).ok_or(RECHNUNG)?;
        assert!(!Boerse::Nyse.handelstag(feiertag) && XETRA.handelstag(feiertag));
        d.kaufe(feiertag, &wert, Cent(10_000), 1, 5, None)
            .ok_or(RECHNUNG)?;
        markt.preise.insert(
            (feiertag.plus_tage(-1).ok_or(RECHNUNG)?, wert),
            preis(10_200)?,
        );
        let w = d.bewerten(&markt, feiertag, Cent::NULL)?;
        assert_eq!(w.netto, Cent(1_000_050));
        assert_eq!(w.nach_verkauf, None);
        Ok(())
    }

    #[test]
    fn regel_nimmt_acht_ohne_zweite_barquote_und_nur_eine_gebuehr() -> Result<(), String> {
        let etf = isin(P.etf_isin)?;
        let mut v = Versuch::alt();
        assert_eq!(
            regelstueck(&v.regel, &etf, Cent(11_990), Cent(12_000)),
            Some((8, "Kauf"))
        );
        v.etf(datum(14)?, preis(12_000)?).ok_or(RECHNUNG)?;
        v.etf(datum(14)?, preis(12_500)?).ok_or(RECHNUNG)?;
        for depot in [&v.halten, &v.regel] {
            assert_eq!(depot.positionen.get(&etf).map(|p| p.stueck), Some(8));
            assert_eq!(depot.gebuehren, Cent(150));
            assert_eq!(depot.bar, Cent(3_802));
        }
        let mut eng = Versuch::alt();
        eng.etf(datum(14)?, preis(9_800)?).ok_or(RECHNUNG)?;
        assert_eq!(eng.halten.positionen.get(&etf).map(|p| p.stueck), Some(10));
        assert_eq!(eng.regel.positionen.get(&etf).map(|p| p.stueck), Some(9));
        Ok(())
    }

    fn kauf(reihe: &'static str, isin: &Isin) -> Kauf {
        Kauf {
            reihe,
            isin: isin.clone(),
            limit: Cent(10_100),
            gewicht: 3_333,
            dauer: 2,
            verlaengert: true,
            stopp: None,
        }
    }

    #[test]
    fn gleiche_entscheidung_unterscheidet_sich_nur_durch_ki_und_valuta_bindet_erloes()
    -> Result<(), String> {
        let mut markt = Belege::default();
        let etf = isin(P.etf_isin)?;
        let sap = isin("DE0007164600")?;
        let mut v = Versuch::default();
        let tag = datum(14)?;
        markt.kosten.insert(tag, Some(Cent(34)));
        markt
            .kaeufe
            .insert(tag, vec![kauf("R2", &sap), kauf("R3", &sap)]);
        for d in 14..=16 {
            let t = datum(d)?;
            for i in [&etf, &sap] {
                markt.preise.insert((t, i.clone()), preis(10_000)?);
            }
            let z = v.tag(&markt, t)?.ok_or("Tag")?;
            assert_eq!(
                z.forschung.netto.checked_add(z.ki),
                Some(z.mechanisch.netto)
            );
            assert_eq!(z.ki, Cent(34));
            assert_eq!(z.forschung.bar, z.mechanisch.bar);
            assert_eq!(
                z.forschung.gebuehren,
                if d == 16 { Cent(381) } else { Cent(191) }
            );
        }
        assert_eq!(v.forschung.bar, Cent(999_289));
        assert_eq!(v.forschung.frei(datum(17)?), Some(Cent(669_644)));
        assert_eq!(v.forschung.frei(datum(18)?), Some(v.forschung.bar));
        Ok(())
    }

    #[test]
    fn fehlender_ausfuehrungskurs_ist_keine_ablehnung_und_kein_ersatzkurs() -> Result<(), String> {
        let mut markt = Belege::default();
        let sap = isin("DE0007164600")?;
        let tag = datum(15)?;
        markt
            .preise
            .insert((datum(14)?, sap.clone()), preis(10_000)?);
        let k = kauf("R2", &sap);
        let mut depot = Depot::default();
        assert!(depot.vorschlag(&markt, tag, &k).is_err());
        markt.preise.insert((tag, sap), preis(10_200)?);
        assert_eq!(depot.vorschlag(&markt, tag, &k)?, "Limit verfehlt");
        assert_eq!(depot.bar, START);
        markt.kosten.insert(tag, None);
        assert!(markt.kosten(tag).is_err());
        Ok(())
    }
}
