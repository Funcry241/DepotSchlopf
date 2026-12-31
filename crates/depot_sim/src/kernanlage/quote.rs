//! Die Antworten bleiben bis nach beiden Urteilen getrennt.
use super::{EUNL, KERNANLAGE, LIMIT_BP, haltebestand};
use crate::lauf::{LaufFehler, Zyklus, journal};
use depot_journal::{Journal, Stand};
use depot_kern::{Boerse, Cent, Datum, Isin, Rundung, TopfId, Vorschlag};
use depot_regelwerk::{
    Eingabe, Entscheidung, Wiederholung,
    entscheidung::{PARK_MIN_TAGE, PARK_MIN_ZUKAUF, ist_gewicht_bp, papierkern},
};

const BELEG: &str = "EUNL-Quote";
const ZWEIT: &str = "EUNL-Zweitquote";
const PAUSE: &str = "EUNL-Pause";
type Stimme = (i64, String);
#[derive(Default)]
pub(crate) struct Wahl {
    pub eigene: Option<Stimme>,
    pub andere: Option<Stimme>,
}

fn letzte(s: &Stand, id: TopfId) -> Option<(Datum, &str)> {
    letzte_von(s, id, BELEG)
}

fn letzte_von<'a>(s: &'a Stand, id: TopfId, wer: &str) -> Option<(Datum, &'a str)> {
    let prefix = format!("{id:?} ");
    s.begruendungen().iter().rev().find_map(|(d, w, t)| {
        (w == wer)
            .then(|| t.strip_prefix(&prefix).map(|t| (*d, t)))
            .flatten()
            .filter(|(_, t)| !t.starts_with("offen"))
    })
}

fn trend(s: &Stand, z: &Zyklus<'_>, isin: &Isin) -> String {
    let kurse = &z.tag.kurse;
    let mut tage = std::collections::BTreeMap::new();
    for b in s.kurse().iter().filter(|b| {
        b.isin() == isin
            && b.abruf() <= kurse.stand()
            && crate::handelsvergleich::ist_quellen_schlusskurs(b)
    }) {
        tage.insert(b.kurs().handelstag(), b.kurs().preis());
    }
    let reihe = kurse
        .eintrag(isin)
        .map(|k| {
            std::iter::successors(Some(k.handelstag()), |d| Boerse::Xetra.bezugstag(*d))
                .take(201)
                .map_while(|d| tage.get(&d).copied())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let bp = |p| kurse.kurs(isin)?.in_bp_von(p)?.checked_sub(10_000);
    let text = |v: Option<i64>| v.map_or_else(|| "offen".into(), |x| x.to_string());
    format!(
        "20T {}, 200T {}, Abstand zum Hoch der letzten {} Schlüsse {}",
        text(reihe.get(20).copied().and_then(bp)),
        text(reihe.get(200).copied().and_then(bp)),
        reihe.len(),
        text(reihe.iter().max().copied().and_then(bp))
    )
}

pub(crate) fn frage(s: &Stand, z: &Zyklus<'_>, id: TopfId, zweit: bool) -> Option<String> {
    let isin = Isin::neu(EUNL).ok()?;
    let t = s.toepfe().get(&id)?;
    let kurse = &z.tag.kurse;
    let ist = ist_gewicht_bp(t, kurse, &isin)?;
    // Die Zweitmeinung sieht nur ihre eigene frühere Quote, nie Wahl und Grund der Topf-KI.
    let vorher = if zweit {
        letzte_von(s, id, ZWEIT)
    } else {
        letzte(s, id)
    }
    .map_or_else(|| "keine".into(), |(d, grund)| format!("{d} {grund}"));
    // Ein belegter Nachteil ist ein Hinweis an beide KIs, keine feste Quote (Otter 31.12.).
    let nachteil = rueckfall(s, id).map_or_else(String::new, |bp| {
        format!(" Beleg: Eine feste Quote von {bp} bp lag nach Kosten mit e ≥ 20 vor eurer Wahl. Ob ihr daraus etwas ändert, entscheidet ihr.")
    });
    let g = z.grenzen;
    let gesamt = s.toepfe().values().try_fold(Cent::NULL, |a, t| {
        a.checked_add(t.wert_gerundet(kurse, Rundung::Ab)?)
    })?;
    let abstand = |basis: Option<Cent>, grenze: i64| {
        basis
            .and_then(|b| {
                gesamt
                    .in_bp_von(b)?
                    .checked_sub(10_000_i64.checked_sub(grenze)?)
            })
            .map_or_else(|| "offen".into(), |v| v.to_string())
    };
    let gestern = s.toepfe().values().try_fold(Cent::NULL, |a, t| {
        a.checked_add(t.wert_gerundet(z.vortag, Rundung::Ab)?)
    });
    let halt = abstand(gestern, g.tagesverlust_bp());
    let bremse = abstand(s.abschluss().map(|a| a.hoechststand), g.notbremse_bp());
    let kosten = g
        .gebuehren()
        .fuer(PARK_MIN_ZUKAUF)?
        .checked_add(PARK_MIN_ZUKAUF.anteil_bp_auf(g.spread_bp(Boerse::Xetra))?)?;
    let rolle = if zweit {
        "Gib zuerst unabhängig deine Quote an, erst dann dein Urteil über den Vorschlag."
    } else {
        "Wähle die Quote deines Topfs selbst."
    };
    let trend = trend(s, z, &isin);
    Some(format!(
        r#"
Nur Papier-Topf {id:?}. {rolle} Pflichtfeld zuerst im selben JSON: "eunl_quote":{{"ziel_bp":0,"begruendung":"Anlass | Gegenzeichen"}}. Ganze 0 bis 10000 bp gedeckt nach Kosten, Grund höchstens 300 Zeichen. Nur dieses Feld bestimmt EUNL, keine EUNL-Ziele oder EUNL-Parkwünsche. Die 40-%-Grenze gilt hier nicht für die Kernquote. Bargeld wird gegen EUNL gemessen. Satelliten passen neben deine EUNL-Quote. Willst du mehr, senke die Quote. Ein EUNL-Zukauf lässt sich nicht an EUNL messen. Ist {ist} bp, deine letzte Quote {vorher}.{nachteil} In bp: {trend}, Abstand des Gesamtdepots zur Notbremse {bremse}, zum Tageshalt {halt}. Wechsel je 1.000 € etwa {kosten} inkl. Spread, mindestens 5 Handelstage Abstand."#
    ))
}

fn ziel(ist: i64, eigen: i64, zweit: Option<i64>) -> i64 {
    if eigen <= ist {
        eigen
    } else {
        zweit.map_or(ist, |z| z.min(eigen).max(ist))
    }
}

pub(crate) fn buche(
    j: &mut Journal,
    z: &Zyklus<'_>,
    id: TopfId,
    wahl: Wahl,
) -> Result<(), LaufFehler> {
    let tag = z.tag.datum;
    if aktiv(j.stand(), id)
        && let Ok(isin) = Isin::neu(EUNL)
        && rueckfall(j.stand(), id).is_none()
    {
        let tage = super::schatten::reihe(j.stand(), id, &isin, tag);
        if let Some((datum, bp)) =
            super::schatten::bericht(&mut String::new(), j.stand(), id, &isin, tag, &tage)
        {
            j.begruende(
                tag,
                "EUNL-Rückfall",
                &format!("{id:?} {bp} e ≥ 20 am {datum}. Hinweis an beide KIs, keine feste Quote"),
            )
            .map_err(journal)?;
        }
    }
    // Auch vor der ersten gültigen Quote: Gefragt, aber keine gültige Antwort heißt Bestand
    // halten, kein Rückfall auf die alte 30-%-Kernlogik (Leitmaus #2600).
    let Some((bp, grund)) = wahl.eigene.filter(|(bp, _)| (0..=10_000).contains(bp)) else {
        j.begruende(tag, PAUSE, &format!("{id:?} keine gültige neue Quote"))
            .map_err(journal)?;
        return Ok(());
    };
    let andere = wahl
        .andere
        .filter(|(bp, _)| (0..=10_000).contains(bp))
        .map_or_else(|| "offen".into(), |(b, g)| format!("{b} {g}"));
    j.begruende(tag, BELEG, &format!("{id:?} {bp} {grund}"))
        .map_err(journal)?;
    j.begruende(tag, ZWEIT, &format!("{id:?} {andere}"))
        .map_err(journal)
}

pub(crate) fn grund(s: &Stand, id: TopfId, d: Datum) -> Option<String> {
    let (_, t) = letzte(s, id).filter(|(tag, _)| *tag == d)?;
    Some(t.split_once(' ')?.1.to_owned())
}

fn frei(s: &Stand, id: TopfId, d: Datum) -> bool {
    let Some(grenze) = std::iter::successors(Some(d), |tag| Boerse::Xetra.bezugstag(*tag))
        .nth(usize::try_from(PARK_MIN_TAGE).unwrap_or(5))
    else {
        return false;
    };
    !s.auftraege().iter().any(|a| {
        a.beleg.topf == id
            && a.beleg.isin.als_str() == EUNL
            && a.versand
                .is_some_and(|t| t.frankfurt_tag().is_none_or(|tag| tag > grenze))
    })
}

pub(crate) fn aktiv(s: &Stand, id: TopfId) -> bool {
    letzte(s, id).is_some()
}

fn rueckfall(s: &Stand, id: TopfId) -> Option<i64> {
    let prefix = format!("{id:?} ");
    s.begruendungen()
        .iter()
        .find_map(|(_, w, t)| {
            if w != "EUNL-Rückfall" {
                return None;
            }
            t.strip_prefix(&prefix)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .filter(|bp| matches!(bp, 0 | 3000 | 9000))
}

fn wahl(s: &Stand, id: TopfId, d: Datum, ist: i64) -> Option<i64> {
    let anfang = format!("{id:?} ");
    let (_, _, t) =
        s.begruendungen().iter().rev().find(|(tag, w, t)| {
            *tag == d && (w == BELEG || w == PAUSE) && t.starts_with(&anfang)
        })?;
    let t = t.strip_prefix(&anfang)?;
    let eigen = t.split_whitespace().next()?.parse().ok()?;
    let prefix = format!("{id:?} ");
    let zweit = s
        .begruendungen()
        .iter()
        .rev()
        .find_map(|(tag, w, t)| {
            if *tag != d || w != ZWEIT {
                return None;
            }
            t.strip_prefix(&prefix)?.split_whitespace().next()
        })
        .and_then(|b| b.parse().ok());
    Some(ziel(ist, eigen, zweit))
}

fn kuerze_satelliten(
    ziele: &mut std::collections::BTreeMap<Isin, i64>,
    kern: &Isin,
    andere: i64,
    ziel: i64,
) -> Option<()> {
    let platz = 10_000_i64.checked_sub(ziel)?;
    // Eigenständig ungültige Vorschläge bleiben der Prüfung im Regelwerk überlassen.
    if andere > platz && andere <= 10_000 && ziele.values().all(|bp| *bp >= 0) {
        for (i, bp) in ziele {
            if i != kern {
                *bp = bp.checked_mul(platz)?.checked_div(andere)?;
            }
        }
    }
    Some(())
}

pub(crate) fn plan(
    j: &Journal,
    e: &Eingabe<'_>,
    d: Datum,
    budget: Cent,
    tausch: bool,
    erlaubt: bool,
    (ersatzkauf, wiederholung): (bool, Option<&Wiederholung>),
) -> Option<(Entscheidung, Option<Vorschlag>, Isin)> {
    let id = e.topf.id();
    let isin = Isin::neu(EUNL).ok()?;
    let ist = ist_gewicht_bp(e.topf, e.kurse, &isin)?;
    let mut v = e.vorschlag.cloned().unwrap_or_else(|| haltebestand(e));
    if v.park.as_ref().is_some_and(|p| p.isin == isin) {
        v.park = None;
    }
    let gewaehlt = wahl(j.stand(), id, d, ist);
    let mut ziel = gewaehlt.unwrap_or(ist);
    let andere = v
        .zielgewichte_bp
        .iter()
        .filter(|(i, _)| **i != isin)
        .try_fold(0_i64, |sum, (_, bp)| sum.checked_add(*bp))?;
    let rest = 10_000_i64.checked_sub(andere)?.max(0);
    if ziel > ist {
        ziel = ziel.min(rest).max(ist);
    }
    let soll = e.topf.wert_exakt(e.kurse)?.mal_bp(ziel, Rundung::Ab)?;
    let vorhanden = e
        .kurse
        .kurs(&isin)?
        .mal_stueck(e.topf.stueck(&isin), Rundung::Ab)?;
    let abstand = soll.checked_sub(vorhanden)?.abs()?;
    if !erlaubt || abstand < PARK_MIN_ZUKAUF || !frei(j.stand(), id, d) {
        ziel = ist;
    }
    // Erst nach allen Haltegründen steht fest, wie viel Platz wirklich bleibt.
    kuerze_satelliten(&mut v.zielgewichte_bp, &isin, andere, ziel)?;
    v.zielgewichte_bp.insert(isin.clone(), ziel);
    v.limit_bp.insert(isin.clone(), LIMIT_BP);
    v.stopp_bp.remove(&isin);
    v.begruendung.insert(isin.clone(), KERNANLAGE.into());
    let eingabe = Eingabe {
        vorschlag: Some(&v),
        ..*e
    };
    let kern = |tausch| {
        papierkern(
            &eingabe,
            &mut j.kennungsvergabe(),
            budget,
            tausch,
            ersatzkauf,
            wiederholung,
        )
    };
    let mut plan = kern(tausch);
    if tausch && !crate::lauf::gleicher_schluss(&plan) {
        plan = kern(false);
    }
    Some((plan, Some(v), isin))
}

#[test]
fn richtung_bleibt_sache_der_topf_ki() {
    assert_eq!(ziel(3000, 9000, Some(7000)), 7000);
    assert_eq!(ziel(3000, 9000, None), 3000);
    assert_eq!(ziel(3000, 9000, Some(0)), 3000);
    assert_eq!(ziel(9000, 0, None), 0);
}

/// Dachs zu #905 E2: Ein belegter Nachteil (e ≥ 20) setzt keine feste Quote. Die KIs
/// entscheiden weiter selbst (Otter 31.12.2026: keine starre Regel).
#[test]
fn belegter_nachteil_setzt_keine_feste_quote() -> Result<(), String> {
    let fehler = |e| format!("{e:?}");
    let ordner = std::env::temp_dir().join(format!("depot-eunl-nachteil-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&ordner);
    std::fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    let ergebnis = (|| {
        let pfad = ordner.join("journal.txt");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let d = Datum::neu(2026, 12, 31).ok_or("Datum")?;
        j.begruende(d, "EUNL-Rückfall", "A 0 e ≥ 20 am 2026-12-30")
            .map_err(fehler)?;
        j.begruende(d, BELEG, "A 9000 Trend | Rückgang")
            .map_err(fehler)?;
        j.begruende(d, ZWEIT, "A 7000 Trend | Rückgang")
            .map_err(fehler)?;
        assert_eq!(rueckfall(j.stand(), TopfId::A), Some(0));
        assert_eq!(wahl(j.stand(), TopfId::A, d, 3000), Some(7000));
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&ordner);
    ergebnis
}

#[test]
fn satelliten_anteilig_abrunden_oder_unveraendert_lassen() -> Result<(), String> {
    let isin = |s: &str| Isin::neu(s).map_err(|e| format!("{e:?}"));
    let (kern, a, b) = (isin(EUNL)?, isin("DE0007164600")?, isin("DE0008404005")?);
    let vorher = std::collections::BTreeMap::from([(a.clone(), 2000), (b.clone(), 1000)]);
    let mut ziele = vorher.clone();
    kuerze_satelliten(&mut ziele, &kern, 3000, 7000).ok_or("Passend")?;
    assert_eq!(ziele, vorher);
    kuerze_satelliten(&mut ziele, &kern, 3000, 9000).ok_or("Kürzung")?;
    assert_eq!(ziele.get(&a), Some(&666));
    assert_eq!(ziele.get(&b), Some(&333));
    Ok(())
}
