//! P1 liest ausschließlich den abgeschlossenen Teil der v3-Messung.
use super::{Belege, Depot, Messung, START, Steuerbeleg, Wert, XETRA, belege};
use depot_journal::Stand;
use depot_kern::{Cent, Datum, Grenzen, Isin, Rundung, Zeitpunkt, liste::boerse_von};
use std::collections::BTreeMap;

mod echtprofil;
mod ideen;
pub use ideen::{Tafel, Zeile};
pub(super) mod plan;

fn prozent(bp: i128) -> String {
    let z = bp.unsigned_abs();
    let vor = if bp < 0 { "−" } else { "" };
    format!("{vor}{},{:02} %", z / 100, z % 100)
}

fn kosten(c: Cent, n: usize) -> Option<String> {
    let teiler = i128::from(START.0).checked_mul(i128::try_from(n).ok()?)?;
    let zaehler = i128::from(c.0).checked_mul(2_500_000)?;
    let bp = zaehler
        .checked_add(teiler.checked_sub(1)?)?
        .checked_div(teiler)?;
    Some(format!("{c} · {} p.a.", prozent(bp)))
}

#[derive(Default)]
struct Bilanz {
    bestand: BTreeMap<Isin, (Datum, u64)>,
    kauf: usize,
    verkauf: usize,
    tage: usize,
    gebuehr: Cent,
    spread: Cent,
}

impl Bilanz {
    fn buchen(&mut self, markt: &Belege, beleg: &Steuerbeleg) -> Option<Cent> {
        let (tag, id, anzahl, kauf) = match beleg {
            Steuerbeleg::Fondsschluss(..) => return Some(Cent::NULL),
            Steuerbeleg::Kauf(tag, id, anzahl, ..) => {
                let vorher = self.bestand.get(id).map_or(0, |p| p.1);
                self.bestand
                    .insert(id.clone(), (*tag, vorher.checked_add(*anzahl)?));
                self.kauf = self.kauf.checked_add(1)?;
                (*tag, id, *anzahl, true)
            }
            Steuerbeleg::Verkauf(tag, id, _) => {
                let (mut ab, anzahl) = self.bestand.remove(id)?;
                while ab < *tag {
                    ab = ab.plus_tage(1)?;
                    if XETRA.handelstag(ab) {
                        self.tage = self.tage.checked_add(1)?;
                    }
                }
                self.verkauf = self.verkauf.checked_add(1)?;
                (*tag, id, anzahl, false)
            }
        };
        let kurs = markt.schluss(id, tag).ok()?;
        let grenzen = Grenzen::standard();
        let preis = grenzen.papierkurs(
            boerse_von(id)?,
            kurs,
            if kauf { Rundung::Auf } else { Rundung::Ab },
        )?;
        let volumen = preis.mal_stueck(anzahl)?;
        let geb = grenzen.gebuehren().fuer(volumen)?;
        self.gebuehr = self.gebuehr.checked_add(geb)?;
        let (spread, delta) = match beleg {
            Steuerbeleg::Kauf(_, _, _, betrag, gebucht)
                if *betrag == volumen && *gebucht == geb =>
            {
                (
                    volumen.checked_sub(kurs.mal_stueck(anzahl, Rundung::Auf)?)?,
                    Cent::NULL.checked_sub(betrag.checked_add(*gebucht)?)?,
                )
            }
            Steuerbeleg::Verkauf(_, _, betrag) if *betrag == volumen.checked_sub(geb)? => (
                kurs.mal_stueck(anzahl, Rundung::Ab)?.checked_sub(volumen)?,
                *betrag,
            ),
            _ => return None,
        };
        self.spread = self.spread.checked_add(spread)?;
        Some(delta)
    }

    fn tag(&mut self, markt: &Belege, w: &Wert, bar: Cent) -> Option<()> {
        let rest = w
            .steuerbelege
            .iter()
            .try_fold(bar, |c, b| c.checked_add(self.buchen(markt, b)?))?;
        (rest == w.bar && self.gebuehr == w.gebuehren).then_some(())
    }

    fn summe(&self) -> Option<Cent> {
        self.gebuehr.checked_add(self.spread)
    }

    fn zeile(&self, n: usize) -> Option<String> {
        let dauer = if self.verkauf == 0 {
            "offen".into()
        } else {
            let d = self.tage.checked_mul(10)?.checked_div(self.verkauf)?;
            format!("{},{} Xetra-Tage", d / 10, d % 10)
        };
        Some(format!(
            "{} Käufe · {} Verkäufe · Ø Haltedauer {dauer} · Gebühren und Spread {}",
            self.kauf,
            self.verkauf,
            kosten(self.summe()?, n)?
        ))
    }
}

fn reihe(m: &Messung, b: &Belege, wert: fn(&super::Tag) -> &Wert) -> Option<Bilanz> {
    let mut bar = START;
    let mut a = Bilanz::default();
    for t in &m.tage {
        let w = wert(t);
        a.tag(b, w, bar)?;
        bar = w.bar;
    }
    Some(a)
}

fn offen(s: Option<String>) -> String {
    s.unwrap_or_else(|| "offen".into())
}

pub fn zeilen(stand: &Stand, messung: &Messung, jetzt: Zeitpunkt) -> Vec<String> {
    mit_tafel(stand, messung, jetzt).0
}

pub fn mit_tafel(stand: &Stand, messung: &Messung, jetzt: Zeitpunkt) -> (Vec<String>, Tafel) {
    let mut tafel = Tafel::default();
    let Some(t) = messung.tage.last() else {
        return (vec!["Kosten, Ideen und R2-E · offen".into()], tafel);
    };
    let markt = Belege::preisstand(stand, messung.start, jetzt);
    let anzahl = messung.tage.len();
    let forschung = reihe(messung, &markt, |t| &t.forschung);
    let rang = t
        .rang_vollstaendig
        .then(|| reihe(messung, &markt, |t| &t.mechanisch))
        .flatten();
    let halten = reihe(messung, &markt, |t| &t.halten);
    let ki = super::papierkosten(stand, messung.start, t.tag).filter(|c| *c == t.ki);
    let vor = |v: &Wert, bilanz: Option<Bilanz>| {
        let brutto = t
            .forschung
            .netto
            .checked_add(ki?)?
            .checked_add(forschung.as_ref()?.summe()?)?;
        Some(
            brutto
                .checked_sub(v.netto.checked_add(bilanz?.summe()?)?)?
                .to_string(),
        )
    };
    let mut zeilen = vec![
        format!(
            "Bis {} · {anzahl} Xetra-Tage · Hochrechnung auf 250 Tage",
            t.tag
        ),
        format!(
            "R2 · {} · KI {}",
            offen(forschung.as_ref().and_then(|v| v.zeile(anzahl))),
            offen(ki.and_then(|c| kosten(c, anzahl)))
        ),
        format!(
            "R3 · {}",
            offen(rang.as_ref().and_then(|v| v.zeile(anzahl)))
        ),
        format!(
            "Vorsprung vor Kosten · R2 gegen R0 {} · gegen R3 {}",
            offen(vor(&t.halten, halten)),
            offen(vor(&t.mechanisch, rang))
        ),
    ];
    zeilen.extend(
        ideen::bilanz(stand, messung, &markt, &mut tafel)
            .unwrap_or_else(|| vec!["Ideen-Bilanz · offen".into()]),
    );
    zeilen.push(format!(
        "R2-E · Echtprofil-Takt · {}",
        offen(echtprofil::messen(stand, messung, &markt))
    ));
    (zeilen, tafel)
}

#[test]
fn belegte_kosten_und_luecken() -> Result<(), String> {
    use depot_kern::Preis;
    let id = Isin::neu("DE0005557508").map_err(|e| format!("{e:?}"))?;
    let tag = Datum::neu(2026, 12, 18).ok_or("Tag")?;
    let ende = tag.plus_tage(3).ok_or("Ende")?;
    let mut markt = Belege::default();
    let mut depot = Depot::default();
    let mut bilanz = Bilanz::default();
    for t in [tag, ende] {
        markt
            .preise
            .insert((t, id.clone()), Preis::aus_cent(Cent(10000)).ok_or("Kurs")?);
    }
    depot
        .kaufe(tag, &id, Cent(10005), 3, 1, None)
        .ok_or("Kauf")?;
    let kauf = depot.bewerten(&markt, tag, Cent::NULL)?;
    bilanz.tag(&markt, &kauf, START).ok_or("Einstieg")?;
    depot.ausstiege(&markt, ende, "R2", &mut Vec::new())?;
    let verkauf = depot.bewerten(&markt, ende, Cent::NULL)?;
    bilanz.tag(&markt, &verkauf, kauf.bar).ok_or("Ende")?;
    assert_eq!((bilanz.kauf, bilanz.verkauf, bilanz.tage), (1, 1, 1));
    assert_eq!((bilanz.gebuehr, bilanz.spread), (Cent(300), Cent(30)));
    assert_eq!(
        kosten(bilanz.summe().ok_or("Kosten")?, 2).as_deref(),
        Some("3,30 € · 4,13 % p.a.")
    );
    let mut fehlt = kauf.clone();
    fehlt.steuerbelege.clear();
    assert!(Bilanz::default().tag(&markt, &fehlt, START).is_none());
    assert!(
        Bilanz::default()
            .tag(&Belege::default(), &kauf, START)
            .is_none()
    );
    Ok(())
}
