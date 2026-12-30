//! Paarweiser Vergleich mit identischem, vorab belegtem Budget pro Idee.
use super::*;
use crate::kandidatenschatten::fallbuch::kandidaten;
use crate::schattenkandidaten::{Kandidat, kaufquellen};

type Kursindex<'a> = BTreeMap<(&'a Isin, Datum), Vec<(usize, &'a depot_journal::KursBeleg)>>;

fn vorlauf(s: &Stand, k: &Kandidat, m: &Markt<'_>, index: &Kursindex<'_>) -> Option<i64> {
    let zeit = s.wissensstichtag(k.tag)?;
    let anzahl = s.kurse_bis_stichtag(k.tag)?.len();
    let boerse = boerse_von(&k.isin)?;
    if zeit > k.bereit_ab? {
        return None;
    }
    let mut tag = boerse.bezugstag(k.tag)?;
    let mut preise = Vec::new();
    for _ in 0..=5 {
        let schluss = boerse.schluss(tag)?;
        let (_, p) = index
            .get(&(&k.isin, tag))?
            .iter()
            .filter(|(nr, x)| {
                *nr < anzahl
                    && x.abruf() <= zeit
                    && schluss <= zeit
                    && x.kurs().zeitpunkt() == schluss
            })
            .max_by_key(|(_, x)| x.abruf())?;
        preise.push(p.kurs().preis());
        if preise.len() == 6 {
            break;
        }
        tag = boerse.bezugstag(tag)?;
    }
    if m.kapitalwechsel(&k.isin, tag, k.tag).is_some() {
        return None;
    }
    let basis = *preise.last()?;
    preise.first()?.checked_sub(basis)?.in_bp_von(basis)
}

fn gruppe(bp: Option<i64>) -> &'static str {
    match bp {
        Some(300..) => "ab +3 %",
        Some(_) => "unter +3 %",
        None => "Vorlauf offen",
    }
}

fn auswahl(
    k: &Kandidat,
    wahl: Option<Zeitpunkt>,
    jetzt: Zeitpunkt,
    uebernommen: bool,
) -> &'static str {
    let Some((ab, zeit)) = k.bereit_ab.zip(wahl) else {
        return "Zeit offen";
    };
    let schluss = depot_kern::liste::papierorder_schluss(&k.isin, ab);
    if zeit < ab || zeit > jetzt || schluss.is_none() {
        "Zeit offen"
    } else if schluss.is_some_and(|t| zeit >= t) {
        "zu spät"
    } else if uebernommen {
        "angenommen"
    } else {
        "verworfen"
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ausgang {
    Kauf(i64),
    Limit,
    ZuKlein,
}

fn probe(m: &Markt<'_>, k: &Kandidat) -> Option<[Ausgang; 3]> {
    let b = boerse_von(&k.isin)?;
    let start = depot_kern::liste::papierorder_schluss(&k.isin, k.bereit_ab?)?;
    let tag = start.frankfurt_tag()?;
    if tag < k.tag || start > m.jetzt {
        return None;
    }
    let bis = zieltag(&k.isin, tag, 5)?;
    if b.schluss(bis)? > m.jetzt
        || m.kapitalwechsel(&k.isin, b.bezugstag(k.tag)?, bis)
            .is_some()
    {
        return None;
    }
    let alt = k.limit?;
    let budget = kaufpreis(&m.g, alt, k.stueck.filter(|n| *n > 0)?)?;
    let kauf = m.g.papierkurs(b, m.kurs(&k.isin, tag)?, Rundung::Auf)?;
    let aus = m.g.papierkurs(b, m.kurs(&k.isin, bis)?, Rundung::Ab)?;
    let variante = |faktor| {
        let limit = alt.anteil_bp_ab(faktor)?;
        let n = modell_stueck(&m.g, Preis::aus_cent(budget)?, budget, limit)?;
        if n == 0 {
            return Some(Ausgang::ZuKlein);
        }
        if kauf > limit {
            return Some(Ausgang::Limit);
        }
        if kauf.mal_stueck(n)? < m.g.min_order() {
            return Some(Ausgang::ZuKlein);
        }
        let einsatz = kaufpreis(&m.g, kauf, n)?;
        if einsatz > budget {
            return None;
        }
        let netto = erloes(&m.g, aus, n)?.checked_sub(einsatz)?;
        Some(Ausgang::Kauf(netto.in_bp_von(budget)?))
    };
    Some([variante(9950)?, variante(10000)?, variante(10050)?])
}

#[derive(Default)]
struct Variante {
    kauf: usize,
    limit: usize,
    klein: usize,
    summe: i128,
}

#[derive(Default)]
struct Bilanz {
    offen: usize,
    ohne_stuecke: usize,
    faelle: i128,
    varianten: [Variante; 3],
}

impl Bilanz {
    fn merke(&mut self, werte: Option<[Ausgang; 3]>, ohne_stuecke: bool) {
        if ohne_stuecke {
            self.ohne_stuecke = self.ohne_stuecke.saturating_add(1);
            return;
        }
        let Some(werte) = werte else {
            self.offen = self.offen.saturating_add(1);
            return;
        };
        self.faelle = self.faelle.saturating_add(1);
        for (v, wert) in self.varianten.iter_mut().zip(werte) {
            match wert {
                Ausgang::Kauf(bp) => {
                    v.kauf = v.kauf.saturating_add(1);
                    v.summe = v.summe.saturating_add(i128::from(bp));
                }
                Ausgang::Limit => v.limit = v.limit.saturating_add(1),
                Ausgang::ZuKlein => v.klein = v.klein.saturating_add(1),
            }
        }
    }
}

type Gruppen = BTreeMap<(TopfId, &'static str, &'static str, &'static str), Bilanz>;

pub(super) fn bericht(s: &Stand, m: &Markt<'_>, von: Datum, bis: Datum, text: &mut String) {
    let laeufe: BTreeSet<_> = beratungslaeufe(s)
        .into_iter()
        .map(|l| (l.tag, l.lauf))
        .collect();
    let phasen: BTreeSet<_> = phasenbelege(s)
        .into_iter()
        .map(|p| (p.tag, p.lauf, p.topf, p.phase))
        .collect();
    let alle = kandidaten(s);
    let zeiten = crate::schattenkandidaten::wahlzeiten(s, &alle);
    let mut kurse = Kursindex::new();
    for (nr, x) in s.kurse().iter().enumerate() {
        if x.kurs().herkunft() == Herkunft::Quelle {
            kurse
                .entry((x.isin(), x.kurs().handelstag()))
                .or_default()
                .push((nr, x));
        }
    }
    let ziele: BTreeSet<_> = alle
        .iter()
        .filter(|k| k.phase == Phase::Gemeinsam)
        .map(|k| (k.tag, k.lauf, k.topf, &k.isin))
        .collect();
    let quellen = kaufquellen(s);
    let wirkung = super::super::quellengewinn::votum::wirkung(s);
    let mut gruppen = Gruppen::new();
    for k in alle
        .iter()
        .filter(|k| k.phase == Phase::Erstmeinung && (von..=bis).contains(&k.tag))
    {
        let Some(nr) = k.lauf else { continue };
        if !laeufe.contains(&(k.tag, nr))
            || !phasen.contains(&(k.tag, nr, k.topf, k.phase))
            || k.bereit_ab.is_some_and(|t| t > m.jetzt)
        {
            continue;
        }
        let zeit = zeiten.get(&(k.tag, nr, k.topf)).copied().flatten();
        let kenntnis = s
            .wissensstichtag(k.tag)
            .zip(k.bereit_ab)
            .is_some_and(|(t, ab)| t <= ab);
        let auswahl = if !kenntnis || !phasen.contains(&(k.tag, nr, k.topf, Phase::Gemeinsam)) {
            "offen"
        } else {
            auswahl(
                k,
                zeit,
                m.jetzt,
                ziele.contains(&(k.tag, k.lauf, k.topf, &k.isin)),
            )
        };
        let key = (k.tag, nr, k.topf, k.isin.clone());
        let quelle = wirkung.get(&key).copied().unwrap_or_else(|| {
            if quellen.contains_key(&key) {
                "nur zitiert"
            } else {
                "unbelegt"
            }
        });
        let werte = if kenntnis { probe(m, k) } else { None };
        for (art, wert) in [
            ("Alle", "Ideen"),
            ("Vorlauf", gruppe(vorlauf(s, k, m, &kurse))),
            ("Meldung", quelle),
        ] {
            gruppen
                .entry((k.topf, auswahl, art, wert))
                .or_default()
                .merke(werte, k.stueck == Some(0));
        }
    }
    tabelle(text, gruppen);
}

fn tabelle(text: &mut String, gruppen: Gruppen) {
    text.push_str("\n### Kaufideen · Auswahl, Anstieg und Nachrichten\n\nEine Erstidee je Topf, Lauf und Wert. „Angenommen“ und „verworfen“ verlangen eine gemeinsame Entscheidung ab der Erstidee vor ihrem ersten möglichen Börsenschluss. „Zu spät“ und „Zeit offen“ werden getrennt ausgewiesen. Die Auswahl betrifft das gemeinsame Kaufziel. Tatsächliche Orders können abweichen. Vorlauf über fünf Börsentage vor der Beratung. Die Grenze von +3 % ist eine Auswertungsannahme. Untergruppen nicht addieren.\n\n„Ohne Quelle bar“ kennzeichnet eine Erstidee, die laut Berater beim Wegfall mindestens einer zitierten Quelle entfiele. „Gleich“ verlangt diese Gegenprobe für sämtliche Belege. Zitate allein belegen keinen Einfluss.\n\nJe Variante Ø Nettorendite in bp · Käufe / Limit verfehlt / Budget zu klein oder Mindestvolumen unterschritten. Grundlage ist das ursprüngliche Limitbudget einschließlich Kaufgebühr. Nicht investiertes Geld bleibt bar. Ganze Stücke, Modellspread und Gebühren, Verkauf nach fünf Börsentagen, ohne KI-Kosten. Nur vollständige Dreiervergleiche zählen zum Mittel. Erstideen mit null Stück haben kein belegtes Vergleichsbudget. Die Limitänderungen gelten nur für diese Modellrechnung.\n\n| Topf | Auswahl | Gruppe | Vollständig | Offen | Ohne Stücke | −0,5 % | Original | +0,5 % |\n|---|---|---|---:|---:|---:|---:|---:|---:|\n");
    for ((topf, a, art, g), b) in gruppen {
        let _ = write!(
            text,
            "| {topf:?} | {a} | {art} {g} | {} | {} | {} |",
            b.faelle, b.offen, b.ohne_stuecke
        );
        for v in b.varianten {
            let mittel = v
                .summe
                .checked_div(b.faelle)
                .and_then(|x| i64::try_from(x).ok());
            let _ = write!(
                text,
                " {} · {}/{}/{} |",
                vorzeichen(mittel),
                v.kauf,
                v.limit,
                v.klein
            );
        }
        text.push('\n');
    }
}

#[test]
fn fehlende_abrechnung_und_fehlendes_budget_sind_keine_nullrendite() {
    let mut b = Bilanz::default();
    b.merke(None, false);
    b.merke(None, true);
    assert_eq!((b.faelle, b.offen, b.ohne_stuecke), (0, 1, 1));
    b.merke(
        Some([Ausgang::Limit, Ausgang::Kauf(100), Ausgang::ZuKlein]),
        false,
    );
    let [eng, original, weit] = b.varianten;
    assert_eq!(
        (eng.limit, original.kauf, original.summe, weit.klein),
        (1, 1, 100, 1)
    );
    assert_ne!(gruppe(Some(299)), gruppe(Some(300)));
    assert_ne!(gruppe(None), gruppe(Some(0)));
}

#[test]
fn nur_weiteres_limit_fuellt_und_bleibt_im_budget() -> Result<(), String> {
    let (isin, tag, start, ende, jetzt) = super::tests::basis()?;
    let stand = Stand::default();
    let mut m = markt(&stand, ende, jetzt);
    super::tests::fuelle(
        &mut m,
        &isin,
        start,
        [10010, 10011, 10020, 10030, 10040, 11000].into_iter(),
    )?;
    let mut k = Kandidat {
        tag,
        lauf: Some(1),
        topf: TopfId::A,
        phase: Phase::Erstmeinung,
        isin: isin.clone(),
        ziel_bp: 3500,
        stueck: Some(6),
        limit: Some(Cent(10000)),
        stopp_bp: None,
        plan: None,
        bereit_ab: Boerse::Xetra.schluss(tag),
        kaufkalkulation: None,
    };
    let ab = k.bereit_ab.ok_or("Erstidee")?;
    let schluss = Boerse::Xetra.schluss(start).ok_or("Schluss")?;
    assert_eq!(auswahl(&k, Some(ab), jetzt, false), "verworfen");
    assert_eq!(auswahl(&k, Some(schluss), jetzt, true), "zu spät");
    assert_eq!(auswahl(&k, Some(schluss), jetzt, false), "zu spät");
    assert_eq!(auswahl(&k, None, jetzt, false), "Zeit offen");
    assert_eq!(auswahl(&k, Some(jetzt), ab, true), "Zeit offen");
    // 5 Stück zu 100,16 statt 6 zu 100, Verkauf zu 109,94 abzüglich 3 EUR Gebühren.
    let erwartet = Cent(4590).in_bp_von(Cent(60150)).ok_or("Rendite")?;
    assert_eq!(
        probe(&m, &k),
        Some([Ausgang::Limit, Ausgang::Limit, Ausgang::Kauf(erwartet)])
    );
    k.stueck = Some(1);
    // Das engere Limit unterschreitet die Mindestgröße, das weitere überschreitet das Budget.
    assert_eq!(
        probe(&m, &k),
        Some([Ausgang::ZuKlein, Ausgang::Limit, Ausgang::ZuKlein])
    );
    super::tests::fuelle(&mut m, &isin, start, std::iter::once(9900))?;
    assert_eq!(probe(&m, &k), Some([Ausgang::ZuKlein; 3]));
    m.kapitaltage.entry(isin.clone()).or_default().insert(start);
    assert_eq!(probe(&m, &k), None);
    Ok(())
}
