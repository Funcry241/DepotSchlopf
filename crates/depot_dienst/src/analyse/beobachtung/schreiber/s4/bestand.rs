//! Getrennte Bestände aus der verifizierten Tageskette. Keine zweite Zustandsdatei.
use super::{
    Arm, BRUCH, Boerse, Cent, Ergebnis, Grenzen, Isin, Rundung, Tag, Zeitpunkt, kauf, schluss,
    sha256_hex,
};
use crate::analyse::{dividenden::name, textdatei};
use depot_kern::dividenden::{Reihe, aktien};

pub(super) struct Position {
    pub id: String,
    pub anzahl: u64,
    pub wert: Cent,
    // Bruttoansprüche zählen zum Ergebnis, auch nach Titelwechsel nie zum Kaufbudget.
    pub ertrag: Cent,
}

impl Position {
    pub(super) fn bar(&self, kapital: Cent) -> Ergebnis<Cent> {
        kapital
            .checked_sub(self.wert)
            .and_then(|b| b.checked_sub(self.ertrag))
            .filter(|b| b.0 >= 0)
            .ok_or("S4-Barbestand nach Kosten ungedeckt")
    }
}

pub(super) fn pruefe(t: &Tag<'_>, id: &Isin, bis: Zeitpunkt) -> Ergebnis<()> {
    if t.stand
        .kapitalmassnahmen()
        .iter()
        .any(|b| &b.massnahme.isin == id && b.massnahme.wirksam == t.datum)
        || depot_journal::splitverdacht::aktiv(t.stand, Some(bis)).contains_key(id)
        || t.stand.nachrichten().iter().any(|b| {
            b.zeit().frankfurt_tag() == Some(t.datum)
                && ((b.quelle() == depot_kern::quelle::QUELLE_XETRA_SPLITVERDACHT
                    && b.text().contains(&format!("({id})")))
                    || depot_journal::kapitalmassnahme::tiingo_split(b)
                        .is_some_and(|(i, d)| &i == id && d == t.datum))
        })
    {
        return Err("S4-Kapitalmaßnahme oder Splitverdacht");
    }
    Ok(())
}

const OFFEN: &str = "S4-Dividendenbeleg offen";

#[derive(Default)]
pub(super) struct Belege {
    werte: std::collections::BTreeMap<Isin, (depot_kern::Preis, String)>,
    pub originale: Vec<(String, depot_kern::Datum, String)>,
}

fn dividende(
    t: &Tag<'_>,
    id: &Isin,
    bis: Zeitpunkt,
    originale: &mut Vec<(String, depot_kern::Datum, String)>,
) -> Ergebnis<(depot_kern::Preis, String)> {
    let ordner = t.pfad.ancestors().nth(3).ok_or(BRUCH)?;
    let vor = Boerse::Xetra.bezugstag(t.datum).ok_or(BRUCH)?;
    let ende = Boerse::Xetra.schluss(t.datum).ok_or(BRUCH)?;
    let wert = aktien()
        .and_then(|v| v.into_iter().find(|w| &w.isin == id))
        .ok_or(OFFEN)?;
    let mut zahlung = None;
    let mut belege = Vec::new();
    for datei in std::fs::read_dir(ordner).map_err(|_| OFFEN)? {
        let datei = datei.map_err(|_| OFFEN)?;
        let Some((isin, ab)) = datei.file_name().to_str().and_then(name) else {
            continue;
        };
        if &isin != id || ab < ende || ab > bis {
            continue;
        }
        let pfad = format!("b64-{isin}-{}.json", ab.sekunden());
        if datei.file_name() != std::ffi::OsStr::new(&pfad) {
            return Err(OFFEN);
        }
        let text = textdatei(&datei.path())?.ok_or(OFFEN)?;
        let reihe = Reihe::lesen(&wert, ab, &text).ok_or(OFFEN)?;
        if !reihe.gedeckt(vor, t.datum) {
            return Err(OFFEN);
        }
        let je = reihe.am(t.datum).ok_or(OFFEN)?;
        if zahlung.is_some_and(|p| p != je) {
            return Err("S4-Dividende widersprüchlich");
        }
        zahlung = Some(je);
        belege.push(format!("{ab}:{}", sha256_hex(text.as_bytes())));
        originale.push((pfad, t.datum, text));
    }
    belege.sort_unstable();
    let betrag = zahlung.ok_or(OFFEN)?;
    Ok((betrag, sha256_hex(belege.join("|").as_bytes())))
}

pub(super) fn weiter(
    t: &Tag<'_>,
    wahl: &str,
    bis: Zeitpunkt,
    kapital: Cent,
    alt: &Position,
    belege: &mut Belege,
) -> Ergebnis<Arm> {
    let id = Isin::neu(&alt.id).map_err(|_| BRUCH)?;
    pruefe(t, &id, bis)?;
    let (p, quelle) = schluss(t, &alt.id, bis)?;
    // Ein einziger Datensatz pro ISIN und Stichtag, auch bei parallelem Abruf.
    let (je, beleg) = match belege.werte.entry(id.clone()) {
        std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
        std::collections::btree_map::Entry::Vacant(e) => {
            e.insert(dividende(t, &id, bis, &mut belege.originale)?)
        }
    };
    let div = je.mal_stueck(alt.anzahl, Rundung::Ab).ok_or(BRUCH)?;
    let wert = p.mal_stueck(alt.anzahl, Rundung::Ab).ok_or(BRUCH)?;
    let ertrag = alt.ertrag.checked_add(div).ok_or(BRUCH)?;
    let bewegung = wert
        .checked_sub(alt.wert)
        .and_then(|b| b.checked_add(div))
        .ok_or(BRUCH)?;
    let vorher = format!(
        "{id}|{}|{}|{quelle}|{beleg}|{}|{}|{}|{}",
        alt.anzahl, alt.wert.0, wert.0, div.0, ertrag.0, kapital.0
    );
    let bar = alt.bar(kapital)?;
    if wahl == alt.id || wahl == "kein-kauf" {
        return Ok(Arm {
            beleg: format!("{vorher}|Halten|{wahl}"),
            bewegung,
            spread: Cent::NULL,
            gebuehr: Cent::NULL,
            position: Some(Position {
                id: alt.id.clone(),
                anzahl: alt.anzahl,
                wert,
                ertrag,
            }),
        });
    }
    let grenzen = Grenzen::standard();
    let verkauf = grenzen
        .papierkurs(Boerse::Xetra, p, Rundung::Ab)
        .and_then(|c| c.mal_stueck(alt.anzahl))
        .filter(|v| v.0 > 0)
        .ok_or(BRUCH)?;
    let kosten = grenzen.gebuehren().fuer(verkauf).ok_or(BRUCH)?;
    let frei = bar
        .checked_add(verkauf)
        .and_then(|c| c.checked_sub(kosten))
        .ok_or(BRUCH)?;
    let mut arm = kauf(t, wahl, bis, frei, ertrag)?;
    arm.beleg = format!("{vorher}|Verkauf|{}|{}|{}", verkauf.0, kosten.0, arm.beleg);
    arm.bewegung = bewegung;
    arm.spread = wert
        .checked_sub(verkauf)
        .filter(|v| v.0 >= 0)
        .and_then(|s| s.checked_add(arm.spread))
        .ok_or(BRUCH)?;
    arm.gebuehr = arm.gebuehr.checked_add(kosten).ok_or(BRUCH)?;
    Ok(arm)
}
