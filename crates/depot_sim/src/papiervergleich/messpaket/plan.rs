//! Separate Rückrechnung mit neuem Kapital. Kein Schreibzugriff, kein Auftragsobjekt.
use super::super::Versuch;
use super::{
    Belege, Bilanz, Cent, Datum, Depot, Grenzen, Isin, Messung, Rundung, Stand, XETRA, Zeitpunkt,
    echtprofil, kosten_ab, offen,
};
use depot_kern::messlatte::ibkr::{PLAN_ECHT as E, PLAN_PAPIER as P};
use depot_regelwerk::langfrist::Lage;

pub(super) const KAPITAL: Cent = P.startkapital;

pub(super) fn depot() -> Depot {
    Depot {
        bar: KAPITAL,
        vortag: KAPITAL,
        hoch: KAPITAL,
        ..Depot::default()
    }
}

fn gebuehr(wert: Cent) -> Option<Cent> {
    Grenzen::standard().gebuehren().fuer(wert)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Kern {
    Halt,
    Stueck(u64),
}

// Nur im Papiermodell. Pro Schluss höchstens ein neuer Kernkauf.
// Jede weitere Entscheidung verwendet den dann aktuellen Bestand und Kurs.
pub(super) fn papierkern(l: &Lage, ziel: Cent) -> Option<Kern> {
    let wert = l.bargeld.checked_add(l.geld.mal_stueck(l.bestand)?)?;
    for (basis, bp) in [
        (l.tagesstart, P.schutz.halt_tagesverlust_bp),
        (l.hochstand, P.schutz.notbremse_hochstand_bp),
    ] {
        if wert <= basis.checked_sub(basis.anteil_bp_auf(i64::from(bp))?)? {
            return Some(Kern::Halt);
        }
    }
    let rest = ziel.checked_sub(l.brief.mal_stueck(l.bestand)?)?;
    let budget = l
        .frei
        .checked_sub(P.gebuehrenpuffer)?
        .min(rest)
        .checked_sub(P.ordergebuehr_max)?;
    let min = P
        .mindestorder
        .max(KAPITAL.anteil_bp_auf(i64::from(P.umschichtung_min_bp))?);
    if budget < min {
        return Some(Kern::Stueck(0));
    }
    let mut oben = u64::try_from(budget.0.checked_div(l.brief.0)?).ok()?;
    let mut unten = 0u64;
    while unten < oben {
        let n = unten.checked_add(oben.checked_sub(unten)?.div_ceil(2))?;
        if gebuehr(l.brief.mal_stueck(n)?)? <= P.ordergebuehr_max {
            unten = n;
        } else {
            oben = n.checked_sub(1)?;
        }
    }
    Some(Kern::Stueck(if l.brief.mal_stueck(unten)? >= min {
        unten
    } else {
        0
    }))
}

fn erstkauf(brief: Cent) -> Option<(u64, Cent, Cent, bool)> {
    if brief <= Cent::NULL {
        return None;
    }
    let ziel = E
        .startkapital
        .anteil_bp_ab(i64::from(E.etf_anteil_max_bp))?;
    let bar = E.startkapital.checked_sub(E.gebuehrenpuffer)?;
    let budget = ziel.min(bar).checked_sub(E.ordergebuehr_max)?;
    let n = u64::try_from(budget.0.checked_div(brief.0)?).ok()?;
    let wert = brief.mal_stueck(n)?;
    let geb = gebuehr(wert)?;
    let schwelle = E.mindestorder.max(
        E.startkapital
            .anteil_bp_auf(i64::from(E.umschichtung_min_bp))?,
    );
    Some((
        n,
        wert,
        geb,
        wert >= schwelle
            && geb <= E.ordergebuehr_max
            && geb <= wert.anteil_bp_ab(i64::from(E.gebuehrenquote_max_bp))?,
    ))
}

fn echt(brief: Cent) -> Option<String> {
    let ziel = E
        .startkapital
        .anteil_bp_ab(i64::from(E.etf_anteil_max_bp))?;
    let (n, wert, geb, passt) = erstkauf(brief)?;
    let status = if !passt && geb <= E.ordergebuehr_max {
        "unter Mindestgröße"
    } else if geb > E.ordergebuehr_max {
        "Gebührengrenze überschritten"
    } else {
        "weitere Prüfungen offen"
    };
    Some(format!(
        "Echtprofil inaktiv · nur EUNL · Ziel bis {ziel} · Modell zum letzten Papierschluss {n} Stück für {wert} · Gebühr {geb}, Grenze {} · {status} · keine Handelsfreigabe",
        E.ordergebuehr_max
    ))
}

fn basis(m: &Messung, b: &Belege, id: &Isin) -> Option<Cent> {
    let anfang = m.tage.first()?.tag;
    let kurs = b.schluss(id, anfang).ok()?;
    let brief = Grenzen::standard().papierkurs(XETRA, kurs, Rundung::Auf)?;
    let mut n = u64::try_from(KAPITAL.0.checked_div(brief.0)?).ok()?;
    while n > 0 {
        let v = brief.mal_stueck(n)?;
        if v.checked_add(gebuehr(v)?)? <= KAPITAL {
            break;
        }
        n = n.checked_sub(1)?;
    }
    if n == 0 {
        return None;
    }
    let mut etf = depot();
    etf.kaufe(anfang, id, brief, n, 0, None)?;
    Some(etf.bewerten(b, m.tage.last()?.tag, Cent::NULL).ok()?.netto)
}

struct Rechnung {
    kosten: Bilanz,
    bar: Cent,
}

impl Rechnung {
    fn tag(&mut self, d: &mut Depot, b: &Belege, t: Datum, ki: Cent) -> Option<()> {
        let wert = d.bewerten(b, t, ki).ok()?;
        let vorher = self.bar;
        self.kosten.tag(b, &wert, vorher)?;
        self.bar = wert.bar;
        Some(())
    }
}

fn auswahl(messung: &Messung, markt: &Belege, r0: Cent) -> Option<String> {
    let mut versuch = Versuch {
        forschung: depot(),
        mechanisch: depot(),
        ..Versuch::default()
    };
    let mut datum = messung.start;
    let mut forschung = Rechnung {
        kosten: Bilanz::default(),
        bar: KAPITAL,
    };
    let mut rang = Rechnung {
        kosten: Bilanz::default(),
        bar: KAPITAL,
    };
    for tag in &messung.tage {
        while datum <= tag.tag {
            versuch.auswahl(markt, datum).ok()?;
            datum = datum.plus_tage(1)?;
        }
        if versuch.ki != tag.ki {
            return None;
        }
        forschung.tag(&mut versuch.forschung, markt, tag.tag, versuch.ki)?;
        rang.tag(&mut versuch.mechanisch, markt, tag.tag, Cent::NULL)?;
    }
    let anzahl = messung.tage.len();
    let r2 = versuch.forschung.vortag.checked_sub(versuch.ki)?;
    let r3 = if versuch.rang_fehlt {
        "offen".into()
    } else {
        format!(
            "{} · Handel {}",
            versuch.mechanisch.vortag,
            kosten_ab(rang.kosten.summe()?, anzahl, KAPITAL)?
        )
    };
    Some(format!(
        "R2 {r2} · {} gegen R0 · Handel {} · KI {} · R3 {r3}",
        r2.checked_sub(r0)?,
        kosten_ab(forschung.kosten.summe()?, anzahl, KAPITAL)?,
        kosten_ab(versuch.ki, anzahl, KAPITAL)?
    ))
}

// Modell des Erstkaufs ohne Aufteilung. Eine zu teure Order wird nicht ausgeführt.
fn regel(m: &Messung, b: &Belege, id: &Isin) -> Option<String> {
    let mut d = depot();
    let mut gesperrt = 0usize;
    for t in &m.tage {
        let brief =
            Grenzen::standard().papierkurs(XETRA, b.schluss(id, t.tag).ok()?, Rundung::Auf)?;
        if d.positionen.is_empty() {
            let (n, _, _, passt) = erstkauf(brief)?;
            if passt {
                d.kaufe(t.tag, id, brief, n, 0, None)?;
            } else {
                gesperrt = gesperrt.checked_add(1)?;
            }
        }
        d.bewerten(b, t.tag, Cent::NULL).ok()?;
    }
    Some(format!(
        "EUNL-Erstkauf ohne Aufteilung · Modellwert {} · an {gesperrt} Tagen außerhalb der Grenzen",
        d.vortag
    ))
}

fn vergleich(stand: &Stand, m: &Messung, jetzt: Zeitpunkt) -> Option<Vec<String>> {
    let ende = m.tage.last()?.tag;
    let b = Belege::neu(stand, m.start, jetzt);
    let id = Isin::neu(E.etf_isin).ok()?;
    let kurs = b.schluss(&id, ende).ok()?;
    let brief = Grenzen::standard().papierkurs(XETRA, kurs, Rundung::Auf)?;
    let r0 = basis(m, &b, &id)?;
    Some(vec![
        format!(
            "Plan mit {KAPITAL} · rückgerechnet ab {} bis {} · R0 EUNL halten {r0} · ohne Urteil",
            m.start,
            m.tage.last()?.tag
        ),
        format!("R1 · {}", offen(regel(m, &b, &id))),
        offen(auswahl(m, &b, r0)),
        format!(
            "R2-E Papier · {}",
            offen(echtprofil::planwert(stand, m, &b, r0))
        ),
        echt(brief)?,
    ])
}

pub fn zeilen(stand: &Stand, m: &Messung, jetzt: Zeitpunkt) -> Vec<String> {
    vergleich(stand, m, jetzt).unwrap_or_else(|| vec![format!("Plan mit {KAPITAL} · offen")])
}

#[test]
fn erstkauf_und_papierkern_bleiben_getrennt() -> Result<(), String> {
    let brief = Cent(10_000);
    assert_eq!(erstkauf(brief), Some((96, Cent(960_000), Cent(505), false)));
    assert_eq!(gebuehr(Cent(386_000)), Some(Cent(218)));
    assert_eq!(gebuehr(Cent(386_001)), Some(Cent(219)));
    assert_eq!(erstkauf(Cent::NULL), None);
    let mut l = Lage {
        geld: brief,
        brief,
        bestand: 0,
        bargeld: KAPITAL,
        frei: KAPITAL,
        tagesstart: KAPITAL,
        hochstand: KAPITAL,
        letzte_kennung: 0,
    };
    assert_eq!(papierkern(&l, Cent(600_000)), Some(Kern::Stueck(38)));
    l.bargeld = Cent(950_000);
    l.frei = l.bargeld;
    assert_eq!(papierkern(&l, Cent(600_000)), Some(Kern::Halt));
    let id = Isin::neu(E.etf_isin).map_err(|e| format!("{e:?}"))?;
    assert!(!depot_regelwerk::echtkauf_passt(&id, brief, 38));
    assert_eq!(
        kosten_ab(Cent(4400), 250, KAPITAL).as_deref(),
        Some("44,00 € · 0,44 % p.a.")
    );
    Ok(())
}
