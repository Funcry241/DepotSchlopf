//! Rein lokale Nebenrechnung. Keine Aufträge, keine Speicherung.
use super::{
    BTreeMap, Belege, Bilanz, Cent, Datum, Depot, Grenzen, Isin, Messung, Rundung, START, Stand,
    XETRA, kosten, offen,
};
use crate::{
    positionskauf::{Ausstiegsplan, Kursziel},
    schattenkandidaten::{self as sk, Kandidat, Phase},
};
use depot_journal::{KiZweck, ki_einstellungen::KiKontobereich};
use depot_kern::{
    Preis, TopfId, liste::papierorder_schluss, messlatte::ibkr::PAPIER_LANGFRIST as P,
};
use depot_regelwerk::langfrist::{self, Entscheidung, Lage};
use std::collections::BTreeSet;

#[derive(Default)]
struct Blick {
    ideen: Vec<Kandidat>,
    kosten: Option<Cent>,
}

fn blicke(stand: &Stand, von: Datum, bis: Datum) -> Option<BTreeMap<Datum, Option<Blick>>> {
    let ki = stand.ki();
    let phasen: BTreeSet<_> = sk::phasenbelege(stand)
        .into_iter()
        .filter(|p| p.phase == Phase::Erstmeinung)
        .map(|p| (p.tag, p.lauf, p.topf))
        .collect();
    let mut ideen = BTreeMap::new();
    for k in sk::kandidaten(stand)
        .into_iter()
        .filter(|k| k.phase == Phase::Erstmeinung)
    {
        if let Some(l) = k.lauf {
            ideen
                .entry((k.tag, l, k.topf))
                .or_insert_with(Vec::new)
                .push(k);
        }
    }
    let mut tage = BTreeMap::new();
    let mut laeufe = sk::beratungslaeufe(stand);
    laeufe.sort_by_key(|l| l.buchungen.start);
    for l in laeufe.into_iter().filter(|l| (von..=bis).contains(&l.tag)) {
        if tage.contains_key(&l.tag) {
            continue;
        }
        let mut auswahl = None;
        for nr in l.buchungen {
            let buch = ki.buchungen().get(nr)?;
            if buch.datum != l.tag || ki.buchungsbereich(nr) != Some(KiKontobereich::Papier) {
                continue;
            }
            if let Some((KiZweck::Erstmeinung, fertig)) = ki.buchungsbeleg(nr) {
                let topf = [TopfId::A, TopfId::B]
                    .into_iter()
                    .find(|t| t.berater() == buch.berater)?;
                auswahl = Some((topf, fertig.then_some(buch.reserviert)));
                break;
            }
        }
        let Some((topf, kosten)) = auswahl else {
            if phasen.iter().any(|(t, r, _)| (*t, *r) == (l.tag, l.lauf)) {
                return None;
            }
            continue;
        };
        let key = (l.tag, l.lauf, topf);
        if !phasen.contains(&key) {
            tage.insert(l.tag, None);
            continue;
        }
        tage.insert(
            l.tag,
            Some(Blick {
                ideen: ideen.remove(&key).unwrap_or_default(),
                kosten,
            }),
        );
    }
    Some(tage)
}

#[derive(Default)]
struct Zaehler {
    erst: u8,
    jahr: BTreeMap<u16, u8>,
    abgelehnt: usize,
}
impl Zaehler {
    fn frei(&self, tag: Datum) -> u8 {
        P.orders_je_jahr_max_ohne_erstkauf
            .saturating_sub(self.jahr.get(&tag.jahr()).copied().unwrap_or_default())
    }
    fn kauf(&mut self, tag: Datum, erst: bool, reserve: u8) -> bool {
        let start = erst && self.erst < P.erstkauforders_max;
        if self.frei(tag) < reserve.saturating_add(u8::from(!start)) {
            self.abgelehnt = self.abgelehnt.saturating_add(1);
            return false;
        }
        if start {
            self.erst = self.erst.saturating_add(1);
        } else {
            self.buche(tag);
        }
        true
    }
    fn buche(&mut self, tag: Datum) {
        let n = self.jahr.entry(tag.jahr()).or_default();
        *n = n.saturating_add(1);
    }
}

fn frist(plan: Option<Ausstiegsplan>) -> u16 {
    plan.map_or(60, |p| p.handelstage.max(20))
}
fn erlaubt(id: &Isin) -> bool {
    P.aktien_isins.contains(&id.als_str())
}

#[derive(Default)]
struct Schatten {
    depot: Depot,
    bilanz: Bilanz,
    orders: Zaehler,
    ziele: BTreeMap<Isin, Cent>,
    plan: BTreeMap<Datum, Vec<Kandidat>>,
    fremd: usize,
    blick: usize,
}

impl Schatten {
    fn ausstieg(&mut self, b: &Belege, tag: Datum, etf: &Isin) -> Option<bool> {
        let d = &mut self.depot;
        let kern = d.positionen.remove(etf);
        let vorher = d.positionen.len();
        let anlass = d.positionen.values().any(|p| p.ausstieg || p.rest <= 1);
        d.ausstiege(b, tag, "R2-E", &mut Vec::new()).ok()?;
        for _ in d.positionen.len()..vorher {
            if self.orders.frei(tag) == 0 {
                return None;
            }
            self.orders.buche(tag);
        }
        self.ziele.retain(|i, _| d.positionen.contains_key(i));
        for (id, ziel) in &self.ziele {
            if b.schluss(id, tag).ok()? >= Preis::aus_cent(*ziel)? {
                d.positionen.get_mut(id)?.ausstieg = true;
            }
        }
        if let Some(p) = kern {
            d.positionen.insert(etf.clone(), p);
        }
        Some(anlass)
    }

    fn kern(&mut self, b: &Belege, tag: Datum, id: &Isin) -> Option<bool> {
        let d = &mut self.depot;
        let kurs = b.schluss(id, tag).ok()?;
        let g = Grenzen::standard();
        let geld = g.papierkurs(XETRA, kurs, Rundung::Ab)?;
        let brief = g.papierkurs(XETRA, kurs, Rundung::Auf)?;
        let bestand = d.positionen.get(id).map_or(0, |p| p.stueck);
        let aktien = aktienwert(d, b, tag)?;
        let lage = Lage {
            geld,
            brief,
            bestand,
            bargeld: d.bar.checked_add(aktien)?,
            frei: d.frei(tag)?,
            tagesstart: d.vortag,
            hochstand: d.hoch,
            letzte_kennung: 0,
        };
        let max = START
            .min(d.vortag)
            .anteil_bp_ab(i64::from(P.etf_anteil_max_bp))?;
        let n = match langfrist::entscheide(&lage)? {
            Entscheidung::Halt => return Some(false),
            Entscheidung::Halten => return Some(true),
            Entscheidung::Auftrag(a) => a.auftrag().stueck,
        };
        let platz = max.checked_sub(brief.mal_stueck(bestand)?)?.max(Cent::NULL);
        let n = n.min(u64::try_from(platz.0.checked_div(brief.0)?).ok()?);
        let reserve = u8::try_from(d.positionen.len())
            .ok()?
            .saturating_sub(u8::from(bestand > 0));
        if (bestand > 0 || d.positionen.len() < usize::from(P.positionen_max))
            && brief.mal_stueck(n)? >= P.mindestorder
            && self.orders.kauf(tag, self.bilanz.kauf == 0, reserve)
        {
            d.kaufe(tag, id, brief, n, 0, None)?;
        }
        Some(true)
    }

    fn aktie(&mut self, markt: &Belege, tag: Datum, idee: &Kandidat) -> Option<()> {
        let depot = &mut self.depot;
        if !erlaubt(&idee.isin)
            || depot.positionen.contains_key(&idee.isin)
            || depot.positionen.len() >= usize::from(P.positionen_max)
        {
            return Some(());
        }
        let grenzen = Grenzen::standard();
        let limit = idee.limit.filter(|l| *l > Cent::NULL)?;
        let kurs = markt.schluss(&idee.isin, tag).ok()?;
        let brief = grenzen.papierkurs(XETRA, kurs, Rundung::Auf)?;
        if brief > limit {
            return Some(());
        }
        let max = START
            .min(depot.vortag)
            .anteil_bp_ab(i64::from(P.aktienanteil_max_bp))?;
        let rest = max.checked_sub(aktienwert(depot, markt, tag)?)?;
        let frei = depot.frei(tag)?.checked_sub(P.gebuehrenpuffer)?;
        if frei < P.mindestorder || rest < P.mindestorder {
            return Some(());
        }
        let anzahl = sk::modell_stueck(&grenzen, Preis::aus_cent(rest)?, frei, limit)?;
        let volumen = brief.mal_stueck(anzahl)?;
        if volumen < P.mindestorder || grenzen.gebuehren().fuer(volumen)? > P.ordergebuehr_max {
            return Some(());
        }
        let reserve = u8::try_from(depot.positionen.keys().filter(|i| erlaubt(i)).count())
            .ok()?
            .checked_add(1)?;
        if !self.orders.kauf(tag, self.bilanz.kauf == 0, reserve) {
            return Some(());
        }
        depot.kaufe(
            tag,
            &idee.isin,
            brief,
            anzahl,
            frist(idee.plan),
            Some(idee.stopp_bp.unwrap_or(grenzen.stopp_min_bp())),
        )?;
        if let Some(p) = idee.plan {
            let ziel = match p.kursziel {
                Kursziel::Absolut(c) => c,
                Kursziel::GewinnBp(bp) => brief.checked_add(brief.anteil_bp_auf(bp)?)?,
            };
            self.ziele.insert(idee.isin.clone(), ziel);
        }
        Some(())
    }

    fn vormerken(&mut self, tag: Datum, blick: Blick) -> Option<()> {
        self.blick = self.blick.checked_add(1)?;
        for k in blick.ideen {
            if !erlaubt(&k.isin) {
                self.fremd = self.fremd.checked_add(1)?;
                continue;
            }
            let ab = k.bereit_ab.filter(|z| z.frankfurt_tag() == Some(tag))?;
            let datum = papierorder_schluss(&k.isin, ab)?.frankfurt_tag()?;
            self.plan.entry(datum).or_default().push(k);
        }
        Some(())
    }
}

fn aktienwert(d: &Depot, b: &Belege, tag: Datum) -> Option<Cent> {
    d.positionen
        .iter()
        .filter(|(id, _)| erlaubt(id))
        .try_fold(Cent::NULL, |summe, (id, p)| {
            summe.checked_add(
                b.schluss(id, tag)
                    .ok()?
                    .mal_stueck(p.stueck, Rundung::Auf)?,
            )
        })
}

fn variante(abstand: Cent, handel: Cent, ki: Cent, n: usize) -> Option<String> {
    let netto = abstand.checked_sub(ki)?;
    Some(format!(
        "{netto} gegen R0 · KI {ki} · Kosten {}",
        kosten(handel.checked_add(ki)?, n)?
    ))
}

pub(super) fn messen(stand: &Stand, m: &Messung, b: &Belege) -> Option<String> {
    let ende = m.tage.last()?;
    let mut tage = blicke(stand, m.start, ende.tag)?;
    let etf = Isin::neu(P.etf_isin).ok()?;
    let mut s = Schatten::default();
    let mut wochen = BTreeSet::new();
    let mut monate = BTreeSet::new();
    let mut ki = Some(Cent::NULL);
    let mut bar = START;
    let mut ab = m.start;
    for t in &m.tage {
        let tag = t.tag;
        let anlass = s.ausstieg(b, tag, &etf)?;
        while ab <= tag {
            monate.insert((ab.jahr(), ab.monat()));
            if let Some(blick) = tage.remove(&ab) {
                let montag = ab.plus_tage(1i64.checked_sub(i64::from(ab.wochentag()?))?)?;
                if wochen.insert(montag) || (ab == tag && anlass) {
                    let blick = blick?;
                    ki = ki.and_then(|c| c.checked_add(blick.kosten?));
                    s.vormerken(ab, blick)?;
                }
            }
            ab = ab.plus_tage(1)?;
        }
        if s.kern(b, tag, &etf)? {
            for k in s.plan.remove(&tag).unwrap_or_default() {
                s.aktie(b, tag, &k)?;
            }
        }
        let wert = s.depot.bewerten(b, tag, Cent::NULL).ok()?;
        s.bilanz.tag(b, &wert, bar)?;
        bar = wert.bar;
    }
    let budget = P
        .ki_budget_monat_gemeinsam
        .mal_stueck(u64::try_from(monate.len()).ok()?)?;
    let abstand = s.depot.vortag.checked_sub(ende.halten.netto)?;
    let rechnung = |c| variante(abstand, s.bilanz.summe()?, c, m.tage.len());
    let orders = s.bilanz.kauf.checked_add(s.bilanz.verkauf)?;
    Some(format!(
        "Orders {orders} · Erstmeinungen {} · nicht im Echtprofil {} · Orderbudget blockiert {} · gebucht {} · Monatsbudget {}",
        s.blick,
        s.fremd,
        s.orders.abgelehnt,
        offen(ki.and_then(rechnung)),
        rechnung(budget)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn budget_und_erstkauf() -> Result<(), String> {
        let d = Datum::neu(2026, 12, 18).ok_or("Datum")?;
        let mut z = Zaehler::default();
        for _ in 0..3 {
            assert!(z.kauf(d, true, 0));
        }
        for _ in 0..24 {
            assert!(z.kauf(d, false, 0));
        }
        assert!(!z.kauf(d, false, 0));
        assert_eq!(z.abgelehnt, 1);
        assert!(z.kauf(d.plus_tage(30).ok_or("Tag")?, false, 1));
        Ok(())
    }

    #[test]
    fn aktienfilter_frist_und_kosten() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 18).ok_or("Datum")?;
        let id = Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?;
        let mut k = Kandidat {
            tag,
            lauf: Some(1),
            topf: TopfId::A,
            phase: Phase::Erstmeinung,
            isin: id.clone(),
            ziel_bp: 1000,
            stueck: Some(3),
            limit: Some(Cent(3000)),
            stopp_bp: None,
            plan: None,
            bereit_ab: depot_kern::Zeitpunkt::frankfurt(tag, 12, 0, 0),
            kaufkalkulation: None,
        };
        let mut s = Schatten::default();
        let mut b = Belege::default();
        b.preise.insert(
            (tag, id.clone()),
            Preis::aus_cent(Cent(2990)).ok_or("Kurs")?,
        );
        s.aktie(&b, tag, &k).ok_or("Kauf")?;
        assert_eq!(s.depot.positionen.get(&id).map(|p| p.rest), Some(60));
        k.isin = Isin::neu("US0378331005").map_err(|e| format!("{e:?}"))?;
        s.vormerken(
            tag,
            Blick {
                ideen: vec![k],
                kosten: Some(Cent(1)),
            },
        )
        .ok_or("Plan")?;
        assert!(s.plan.is_empty());
        assert_eq!(s.fremd, 1);
        assert_eq!(
            frist(Some(Ausstiegsplan {
                kursziel: Kursziel::GewinnBp(100),
                handelstage: 5
            })),
            20
        );
        let netto = |ki| variante(Cent(500), Cent(200), Cent(ki), 250).unwrap_or_default();
        assert_eq!(
            netto(10),
            "4,90 € gegen R0 · KI 0,10 € · Kosten 2,10 € · 0,21 % p.a."
        );
        assert_eq!(
            netto(150),
            "3,50 € gegen R0 · KI 1,50 € · Kosten 3,50 € · 0,35 % p.a."
        );
        Ok(())
    }
}
