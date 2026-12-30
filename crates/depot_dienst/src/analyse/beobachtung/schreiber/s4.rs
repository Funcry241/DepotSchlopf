//! Ein gemeinsamer S4-Rohbeleg. Keine unabhängigen Schreibzeitpunkte für die Arme.
mod bestand;
use super::{
    BRUCH, Boerse, Cent, Datum, Ergebnis, Zeitpunkt, binde, lieferung::Tag, lies, sha256_hex,
};
use bestand::Position;
use depot_kern::{Grenzen, Isin, Preis, Rundung, liste::boerse_von};

pub(super) const REGEL: &str = "S4-Xetra-v2|Schluss|Brief|Modellgebuehr|Vollinvest|Barstart|vor09";

pub(super) const FORT: &str = "S4-Xetra-v3|Schluss|Brief/Geld|Modellgebuehr|Vollinvest|HaltenBeiNull|ExBruttoOhneWiederanlage|vor09";

pub(super) fn regel(plan: &str) -> Ergebnis<&'static str> {
    let hash = plan.split_ascii_whitespace().next_back().ok_or(BRUCH)?;
    [REGEL, FORT]
        .into_iter()
        .find(|r| sha256_hex(r.as_bytes()) == hash)
        .ok_or("S4-Regelabdruck weicht ab")
}

pub(super) struct Paar {
    pub div: (Cent, Cent),
    regel: &'static str,
    alt: Option<Position>,
    neu: Option<Position>,
}
impl Paar {
    pub fn neu(plan: &str, aktiv: bool) -> Ergebnis<Self> {
        Ok(Self {
            div: (Cent::NULL, Cent::NULL),
            regel: if aktiv { regel(plan)? } else { REGEL },
            alt: None,
            neu: None,
        })
    }
    pub fn deckung(&self, alt: Cent, neu: Cent) -> Ergebnis<()> {
        if self.regel == FORT {
            for (pos, k) in [(&self.alt, alt), (&self.neu, neu)] {
                if let Some(p) = pos {
                    p.bar(k)?;
                }
            }
        }
        Ok(())
    }
    fn arm(
        &self,
        t: &Tag<'_>,
        wahl: &str,
        bis: Zeitpunkt,
        k: Cent,
        pos: Option<&Position>,
        belege: &mut bestand::Belege,
    ) -> Ergebnis<Arm> {
        if self.regel == FORT && wahl != "kein-kauf" && pos.is_none_or(|p| p.id != wahl) {
            bestand::pruefe(t, &Isin::neu(wahl).map_err(|_| BRUCH)?, bis)?;
        }
        match pos {
            Some(p) if self.regel == FORT => bestand::weiter(t, wahl, bis, k, p, belege),
            Some(_) => Err("S4-Bestand ohne Dividenden- und Splitnachweis"),
            None => kauf(t, wahl, bis, k, Cent::NULL),
        }
    }
}

pub(super) fn fenster(tag: Datum, zeit: Zeitpunkt) -> bool {
    let Some(d) = zeit.frankfurt_tag() else {
        return false;
    };
    if d == tag {
        return Boerse::Xetra.schluss(tag).is_some_and(|s| zeit >= s);
    }
    Boerse::Xetra.handelstag(d)
        && Boerse::Xetra.bezugstag(d) == Some(tag)
        && Zeitpunkt::frankfurt(d, 9, 0, 0).is_some_and(|s| zeit < s)
}

fn schluss(t: &Tag<'_>, wahl: &str, bis: Zeitpunkt) -> Ergebnis<(Preis, String)> {
    let id = Isin::neu(wahl).map_err(|_| BRUCH)?;
    if boerse_von(&id) != Some(Boerse::Xetra) {
        return Err("S4 braucht einen Xetra-Wert");
    }
    let mut kurs = None;
    let mut beleg = None;
    // Auch nach der Bindung alle Belege auf Widerspruch prüfen. Ein späterer
    // gleicher Kurs darf den ursprünglichen Nachweis nicht ersetzen.
    for b in t.stand.kurse().iter().filter(|b| {
        b.isin() == &id
            && b.kurs().handelstag() == t.datum
            && depot_lage::handelsvergleich::ist_quellen_schlusskurs(b)
    }) {
        let p = b.kurs().preis();
        if kurs.is_some_and(|alt| alt != p) {
            return Err("S4-Schlusskurs widersprüchlich");
        }
        kurs = Some(p);
        if b.abruf() <= bis && beleg.is_none() {
            beleg = Some(format!(
                "{}|{}|{}|{}",
                b.quelle(),
                b.abruf(),
                b.roh(),
                p.fein()
            ));
        }
    }
    Ok((
        kurs.ok_or("S4-Schlusskurs fehlt")?,
        beleg.ok_or("S4-Abruf fehlt zum Stichtag")?,
    ))
}

struct Arm {
    beleg: String,
    bewegung: Cent,
    spread: Cent,
    gebuehr: Cent,
    position: Option<Position>,
}

impl Arm {
    fn daten(&self) -> String {
        format!(
            "{}:0:{}:{}:0:0:0:0",
            self.bewegung.0, self.spread.0, self.gebuehr.0
        )
    }
}
fn kauf(t: &Tag<'_>, wahl: &str, bis: Zeitpunkt, kapital: Cent, ertrag: Cent) -> Ergebnis<Arm> {
    if wahl == "kein-kauf" {
        return Ok(Arm {
            beleg: format!("Bar|{}", kapital.0),
            bewegung: Cent::NULL,
            spread: Cent::NULL,
            gebuehr: Cent::NULL,
            position: None,
        });
    }
    let (p, quelle) = schluss(t, wahl, bis)?;
    let grenzen = Grenzen::standard();
    let brief = grenzen
        .papierkurs(Boerse::Xetra, p, Rundung::Auf)
        .filter(|c| c.0 > 0)
        .ok_or(BRUCH)?;
    // Größte bezahlbare ganze Stückzahl einschließlich Modellgebühr.
    let mut unten = 0_u64;
    let mut oben =
        u64::try_from(kapital.0.checked_div(brief.0).ok_or(BRUCH)?).map_err(|_| BRUCH)?;
    while unten < oben {
        let n = unten
            .checked_add(oben.saturating_sub(unten).div_ceil(2))
            .ok_or(BRUCH)?;
        let kauf = brief.mal_stueck(n).ok_or(BRUCH)?;
        let kosten = grenzen.gebuehren().fuer(kauf).ok_or(BRUCH)?;
        if kauf.checked_add(kosten).is_some_and(|s| s <= kapital) {
            unten = n;
        } else {
            oben = n.saturating_sub(1);
        }
    }
    if unten == 0 {
        return Err("S4-Kauf nicht belegbar");
    }
    let kauf = brief.mal_stueck(unten).ok_or(BRUCH)?;
    let gebuehr = grenzen.gebuehren().fuer(kauf).ok_or(BRUCH)?;
    let wert = p.mal_stueck(unten, Rundung::Ab).ok_or(BRUCH)?;
    let spread = kauf.checked_sub(wert).filter(|c| c.0 >= 0).ok_or(BRUCH)?;
    Ok(Arm {
        beleg: format!(
            "{wahl}|{quelle}|{}|{unten}|{}|{}",
            kapital.0, kauf.0, wert.0
        ),
        bewegung: Cent::NULL,
        spread,
        gebuehr,
        position: Some(Position {
            id: wahl.to_owned(),
            anzahl: unten,
            wert,
            ertrag,
        }),
    })
}

pub(super) fn paar(
    t: &Tag<'_>,
    jetzt: Option<Zeitpunkt>,
    plan: &super::abend::Plan,
    bestand: &mut Paar,
) -> Ergebnis<String> {
    let tag = t.datum;
    let datei = |ende: &str| t.pfad.join(format!("{tag}.{ende}"));
    for ende in ["alt", "neu", "in"] {
        if datei(ende).try_exists().map_err(|_| BRUCH)? {
            return Err("S4-Einzelbeleg statt gemeinsamem Abschluss");
        }
    }
    let fix = t.bindung(jetzt, Some(plan))?;
    let fall = fix.split_ascii_whitespace().next_back().ok_or(BRUCH)?;
    let roh = datei("roh");
    let vorhanden = roh.try_exists().map_err(|_| BRUCH)?;
    let bis = if vorhanden {
        lies(&roh)?
            .split_once(' ')
            .and_then(|(z, _)| Zeitpunkt::lies(z))
            .ok_or(BRUCH)?
    } else {
        if datei("netto").try_exists().map_err(|_| BRUCH)? {
            return Err(BRUCH);
        }
        jetzt.ok_or(BRUCH)?
    };
    if !fenster(tag, bis) || jetzt.is_some_and(|z| z < bis) {
        return Err(BRUCH);
    }
    let mut belege = bestand::Belege::default();
    let arm = |wahl: Option<&str>,
               kapital: Cent,
               pos: Option<&Position>,
               belege: &mut bestand::Belege| {
        if let Some(w) = wahl {
            return bestand.arm(t, w, bis, kapital, pos, belege);
        }
        // Ausfall ohne Handelsentscheidung. Nur unveränderte Stücke bewerten.
        match pos {
            Some(p) if bestand.regel == FORT => bestand::weiter(t, &p.id, bis, kapital, p, belege),
            Some(_) => Err("S4-Bestand ohne Dividenden- und Splitnachweis"),
            None => Ok(Arm {
                beleg: format!("Ausfall|Bar|{}", kapital.0),
                bewegung: Cent::NULL,
                spread: Cent::NULL,
                gebuehr: Cent::NULL,
                position: None,
            }),
        }
    };
    let (links, rechts, fall) = match plan {
        super::abend::Plan::Vergleich(alt, neu) => (Some(alt.as_str()), Some(neu.as_str()), fall),
        super::abend::Plan::Ausfall(_) => (None, None, "-"),
    };
    let a = arm(links, t.kapital.0, bestand.alt.as_ref(), &mut belege)?;
    let b = arm(rechts, t.kapital.1, bestand.neu.as_ref(), &mut belege)?;
    let (links, rechts) = (a.daten(), b.daten());
    let regel = bestand.regel;
    let hash = sha256_hex(
        format!(
            "{regel}|{fix}|{bis}|{}|{}|{}|{}",
            a.beleg, links, b.beleg, rechts
        )
        .as_bytes(),
    );
    let zeile = format!("{bis} {}{hash} {fall} - {} {}", t.kopf, links, rechts);
    // create_new + vollständiger Sollvergleich. Bei Abbruch keine Teilzeile
    // ergänzen. Ein Leser rekonstruiert beide Seiten zum gespeicherten Zeitpunkt.
    if !vorhanden && !belege.originale.is_empty() {
        let ordner = t.pfad.ancestors().nth(3).ok_or(BRUCH)?;
        let name = format!("papier/bewaehrung/S4/{tag}.roh");
        depot_journal::lernstand::binde(ordner, &name, tag, &zeile, &belege.originale)
            .map_err(|_| BRUCH)?;
    }
    binde(&roh, &zeile, !vorhanden && belege.originale.is_empty())?;
    if matches!(plan, super::abend::Plan::Ausfall(_)) {
        let div = |vor: &Option<Position>, nach: &Option<Position>| match (vor, nach) {
            (Some(alt), Some(neu)) => neu.ertrag.checked_sub(alt.ertrag).ok_or(BRUCH),
            (None, None) => Ok(Cent::NULL),
            _ => Err(BRUCH),
        };
        bestand.div = (
            div(&bestand.alt, &a.position)?,
            div(&bestand.neu, &b.position)?,
        );
    }
    bestand.alt = a.position;
    bestand.neu = b.position;
    Ok(zeile)
}
