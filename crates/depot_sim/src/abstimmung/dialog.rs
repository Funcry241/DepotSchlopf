//! Zusatzbelege für die Abstimmung. Keine Freigabe und keine Änderung an den Vorschlägen.
use super::{AbstimmungsAntwort, AbstimmungsStand, LaufFehler, gleicher_handelsplan};
use crate::lauf::{TopfAntwort, Zyklus, begruende};
use crate::schattenkandidaten::{belegquelle, laufkennung};
use depot_journal::Journal;
use depot_kern::{Isin, TopfId, Vorschlag, json::Json};
use std::collections::BTreeSet;

pub(crate) const KENNUNG: &str = "Wertdialog";

#[derive(Debug, Default)]
pub struct Dialog {
    pub rueckblick: String,
    pub beitraege: Vec<Beitrag>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Beitrag {
    topf: TopfId,
    isin: Isin,
    these: String,
    nummern: Vec<usize>,
    widerlegung: String,
    kurz: i64,
    lang: i64,
}

impl Beitrag {
    pub fn texte(&self) -> [&str; 2] {
        [&self.these, &self.widerlegung]
    }
}

fn lies(zeile: &Json, sichtbar: &impl Fn(usize) -> bool) -> Option<Beitrag> {
    let [topf, isin, these, nr, gegen, fuenf, sechzig] = zeile.liste()? else {
        return None;
    };
    let text = |v: &Json| {
        let s = v.text()?.trim();
        (!s.is_empty() && s.chars().count() <= 96 && !s.chars().any(char::is_control))
            .then(|| s.to_owned())
    };
    let bp = |v: &Json| v.ganz().filter(|n| (-100_000..=100_000).contains(n));
    let mut nummern = Vec::new();
    for n in nr.liste()? {
        let n = usize::try_from(n.anzahl()?).ok()?;
        if n == 0 || !sichtbar(n) || nummern.contains(&n) || nummern.len() >= 5 {
            return None;
        }
        nummern.push(n);
    }
    Some(Beitrag {
        topf: match topf.text()? {
            "A" => TopfId::A,
            "B" => TopfId::B,
            _ => return None,
        },
        isin: Isin::neu(isin.text()?).ok()?,
        these: text(these)?,
        nummern,
        widerlegung: text(gegen)?,
        kurz: bp(fuenf)?,
        lang: bp(sechzig)?,
    })
}

pub fn lesen(text: &str, sichtbar: impl Fn(usize) -> bool) -> Vec<Beitrag> {
    let Ok(w) = depot_kern::json::erstes_objekt(text) else {
        return Vec::new();
    };
    if w.doppelte_felder() {
        return Vec::new();
    }
    let Some(zeilen) = w.feld("dialog").and_then(Json::liste) else {
        return Vec::new();
    };
    let mut gesehen = BTreeSet::new();
    let mut doppelt = BTreeSet::new();
    let mut aus = Vec::new();
    for b in zeilen.iter().filter_map(|z| lies(z, &sichtbar)) {
        let id = (b.topf, b.isin.clone());
        if gesehen.insert(id.clone()) {
            aus.push(b);
        } else {
            doppelt.insert(id);
        }
    }
    aus.retain(|b| !doppelt.contains(&(b.topf, b.isin.clone())));
    aus
}

pub(crate) fn werte(v: Option<&Vorschlag>) -> BTreeSet<Isin> {
    let Some(v) = v else { return BTreeSet::new() };
    v.zielgewichte_bp
        .keys()
        .chain(v.park.iter().map(|p| &p.isin))
        .cloned()
        .collect()
}

fn ausgabe(b: &Beitrag, j: &Journal, z: &Zyklus<'_>) -> String {
    let zeit = z
        .uhr
        .and_then(|u| u())
        .unwrap_or_else(|| z.tag.kurse.stand());
    let quellen = b
        .nummern
        .iter()
        .map(|nr| {
            let name = belegquelle(j.stand(), z.tag, *nr, zeit, j.stand().nachrichten())
                .unwrap_or("Quelle offen");
            format!("{nr} ({name})")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let belege = if quellen.is_empty() {
        "ohne Ereignis"
    } else {
        &quellen
    };
    format!(
        "These: {} · Belege: {belege} · Widerlegung: {} · Netto gegen EUNL 5/60: {}/{} bp",
        b.these, b.widerlegung, b.kurz, b.lang
    )
}

pub(crate) fn protokoll(
    j: &mut Journal,
    z: &Zyklus<'_>,
    eigen: TopfId,
    stand: &AbstimmungsStand,
    a: &AbstimmungsAntwort,
    beitraege: &[Beitrag],
) -> Result<(), LaufFehler> {
    if !a.eigene.verwertbar {
        return Ok(());
    }
    let fremd = match eigen {
        TopfId::A => TopfId::B,
        TopfId::B => TopfId::A,
    };
    let alt = stand.eigener_vorschlag.as_ref();
    let neu = a.eigene.vorschlag.as_ref();
    let mut aenderungen = werte(alt);
    aenderungen.extend(werte(neu));
    if let (Some(a), Some(b)) = (alt, neu) {
        aenderungen.retain(|i| {
            let park = |v: &Vorschlag| {
                v.park
                    .as_ref()
                    .filter(|p| &p.isin == i)
                    .map(|p| (p.reserve_bp, p.naechster_kauf_tage))
            };
            let plan = |v: &Vorschlag| {
                v.begruendung
                    .get(i)
                    .and_then(|g| crate::positionskauf::Ausstiegsplan::lies(g))
            };
            a.zielgewichte_bp.get(i) != b.zielgewichte_bp.get(i)
                || a.limit_bp.get(i) != b.limit_bp.get(i)
                || a.stopp_bp.get(i) != b.stopp_bp.get(i)
                || park(a) != park(b)
                || plan(a) != plan(b)
        });
    }
    let lauf = laufkennung(j.stand(), z.tag.datum).unwrap_or_default();
    for (topf, werte, art) in [
        (eigen, aenderungen, "Planwechsel"),
        (fremd, werte(stand.fremder_vorschlag.as_ref()), "Einwand"),
    ] {
        if topf == fremd && a.zustimmung_fremd {
            continue;
        }
        for isin in werte {
            let b = beitraege.iter().find(|b| b.topf == topf && b.isin == isin);
            let text = b.map_or_else(
                || "Beitragsform fehlt oder ist unvollständig".into(),
                |b| ausgabe(b, j, z),
            );
            begruende(
                j,
                z.tag,
                KENNUNG,
                &format!(
                    "v1 {lauf} {topf:?} {} {isin} {art} von {:?} · {text}",
                    stand.runde,
                    eigen.berater()
                ),
            )?;
        }
    }
    Ok(())
}

pub(crate) fn stand(
    j: &mut Journal,
    z: &Zyklus<'_>,
    runde: u32,
    topf: &TopfAntwort,
    stimmen: (&AbstimmungsAntwort, &AbstimmungsAntwort),
    alt: Option<&Vorschlag>,
) -> Result<(), LaufFehler> {
    let id = topf.topf.id();
    let neu = stimmen.0.eigene.vorschlag.as_ref();
    let peer = match id {
        TopfId::A => "Maus",
        TopfId::B => "Dachs",
    };
    let status = if neu.is_none() && alt.is_some() {
        "verworfen (Rückzug)".to_owned()
    } else if neu.is_none() {
        "kein Vorschlag".to_owned()
    } else if gleicher_handelsplan(neu, topf.vorschlag.as_ref()) {
        "übernommen".to_owned()
    } else if !super::gleiche_ziele(alt, neu) {
        format!("offen für {peer} nach Runde {runde}")
    } else if !stimmen.1.zustimmung_fremd {
        format!("verworfen (Veto von {peer})")
    } else {
        "verworfen (Regelwerk)".to_owned()
    };
    let lauf = laufkennung(j.stand(), z.tag.datum).unwrap_or_default();
    begruende(
        j,
        z.tag,
        KENNUNG,
        &format!("v1 {lauf} {id:?} {runde} - {:?}: {status}", id.berater()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn beitraege_nur_eindeutig_mit_sichtbaren_belegen() {
        let zeile = r#"["B","DE0007164600","Abbau",[1],"Gewinn steigt",-20,40]"#;
        let text = format!(r#"{{"dialog":[{zeile}]}}"#);
        assert_eq!(lesen(&text, |n| n == 1).len(), 1);
        assert!(lesen(&text, |_| false).is_empty());
        assert!(lesen(&text.replace("-20", "null"), |_| true).is_empty());
        assert!(lesen(&format!(r#"{{"dialog":[{zeile},{zeile}]}}"#), |_| true).is_empty());
        assert!(lesen(r#"{"bestaetigt":true}"#, |_| true).is_empty());
    }
}
