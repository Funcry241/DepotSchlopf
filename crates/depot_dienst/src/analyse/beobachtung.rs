//! Rein lesende Tagesfolge aus dem bestätigten Papierjournal. Kein Wechsel wird ausgeführt.
mod rechnung;
pub(crate) mod schreiber;
use crate::bewaehrungstor::{
    Abschluss, Phase, Verfahren,
    folge::{Folge, Start},
};
use depot_journal::{Art, Stand};
use depot_kern::{Boerse, Cent, Datum};
use std::fmt::Write as _;

const WEGE: [(&str, Verfahren, &str); 4] = [
    (
        "S1",
        Verfahren::Quellen,
        "60 Rangtage, 200 Fälle, positiver Rangvorteil",
    ),
    ("S2", Verfahren::Urteil, "30 Fälle"),
    ("S3", Verfahren::Ausfuehrung, "40 Fälle"),
    ("S4", Verfahren::Lernteil, "60 Tage mit Fall"),
];

fn beginn(tag: Datum, verfahren: Verfahren, felder: &[&str]) -> Option<Start> {
    let ["Start", lauf, varianten, alt, neu, kapital, hash] = felder else {
        return None;
    };
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut regeln = [0; 32];
    for (byte, paar) in regeln.iter_mut().zip(hash.as_bytes().as_chunks::<2>().0) {
        *byte = u8::from_str_radix(std::str::from_utf8(paar).ok()?, 16).ok()?;
    }
    let varianten = varianten.parse().ok()?;
    if verfahren == Verfahren::Ausfuehrung && varianten < 40 {
        return None;
    }
    Some(Start {
        tag,
        verfahren,
        regeln,
        lauf: lauf.parse().ok()?,
        varianten,
        versionen: (alt.parse().ok()?, neu.parse().ok()?),
        kapital: Cent(kapital.parse().ok()?),
    })
}

fn paar(tag: Datum, felder: &[&str]) -> Option<Abschluss> {
    let ["Netto", alt, neu, n, rang] = felder else {
        return None;
    };
    let rang = if *rang == "-" {
        None
    } else {
        let (a, b) = rang.split_once(':')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    };
    Some(Abschluss {
        tag,
        alt: Cent(alt.parse().ok()?),
        neu: Cent(neu.parse().ok()?),
        faelle: n.parse().ok()?,
        rang,
    })
}

#[cfg(test)]
fn auswerten(
    eintraege: &[(Art, String)],
    bis: Datum,
    name: &str,
    verfahren: Verfahren,
) -> Result<String, &'static str> {
    befund(eintraege, bis, name, verfahren).map(|(text, _)| text)
}

fn befund(
    eintraege: &[(Art, String)],
    bis: Datum,
    name: &str,
    verfahren: Verfahren,
) -> Result<(String, Phase), &'static str> {
    let quelle = format!("Bewaehrung-{name}");
    let mut start = None;
    let mut serie = None;
    let mut tage = 0_usize;
    let mut letzter = None;
    let mut wechsel = String::new();
    let mut phase = Phase::Schatten;
    let mut zahl = 0_u64;
    let mut vorgemerkt = None;
    for (art, wert) in eintraege {
        if *art == Art::Begruendung {
            let mut teile = wert.splitn(3, ';');
            let datum = teile.next().and_then(Datum::lies);
            if teile.next() != Some(quelle.as_str()) {
                continue;
            }
            let tag = datum.ok_or("Datum fehlt")?;
            if tag > bis {
                continue;
            }
            if phase == Phase::Zurueck || vorgemerkt.is_some() || letzter.is_some_and(|d| tag <= d)
            {
                return Err("doppelter oder verspäteter Beleg");
            }
            vorgemerkt = Some((tag, teile.next().ok_or("Beleg fehlt")?));
        }
        if *art != Art::Abschluss {
            continue;
        }
        let tag = wert
            .split(';')
            .next()
            .and_then(Datum::lies)
            .ok_or("Abschlusstag fehlt")?;
        if tag > bis {
            break;
        }
        letzter = Some(tag);
        if !Boerse::Xetra.handelstag(tag) {
            continue;
        }
        let Some((datum, zeile)) = vorgemerkt.take() else {
            if start.is_some() && phase != Phase::Zurueck {
                return Err("Tagespaar fehlt");
            }
            continue;
        };
        if datum != tag {
            return Err("falscher Abschlusstag");
        }
        let (daten, abdruck) = zeile.rsplit_once(' ').ok_or("Abdruck fehlt")?;
        let felder: Vec<_> = daten.split_whitespace().collect();
        if start.is_none() {
            let plan = beginn(tag, verfahren, &felder).ok_or("Startdaten fehlen")?;
            serie = Some(Folge::fortsetzen(plan, &[], abdruck)?);
            start = Some(plan);
            continue;
        }
        let beleg = paar(tag, &felder).ok_or("Nettopaar ungültig")?;
        let folge = serie.as_mut().ok_or("Start fehlt")?;
        if let Some(w) = folge.buche(beleg)? {
            phase = w.phase;
            let art = if phase == Phase::Zurueck {
                "Rückfall"
            } else {
                "Schwelle erreicht"
            };
            let _ = write!(wechsel, " · {art} am {tag}");
        }
        if folge.abdruck() != abdruck {
            return Err("Tagesabdruck abweichend");
        }
        zahl = zahl
            .checked_add(u64::from(beleg.faelle))
            .ok_or("Fallzahl zu groß")?;
        tage = tage.saturating_add(1);
    }
    if vorgemerkt.is_some() {
        return Err("Tagesabschluss ausstehend");
    }
    let plan = start.ok_or("kein belegter Start")?;
    let folge = serie.ok_or("Start fehlt")?;
    let marke = u64::from(plan.varianten).saturating_mul(20);
    Ok((
        format!(
            "Lauf {} · {} → {} · {} Tagespaare · {zahl} Fälle · e-Schwelle {marke}{wechsel} · {}",
            plan.lauf,
            plan.versionen.0,
            plan.versionen.1,
            tage,
            folge.reichweite()
        ),
        phase,
    ))
}

/// Nur die bestätigte Phase hervorheben. Keine Entscheidung aus Ausgabetext ableiten.
pub(crate) fn lernstand(
    daten: &std::path::Path,
    stand: &Stand,
    eintraege: &[(Art, String)],
    bis: Datum,
) -> String {
    let mut html = String::new();
    for (name, verfahren, _) in WEGE {
        let titel = match verfahren {
            Verfahren::Quellen => "Quellenrang",
            Verfahren::Urteil => "Urteile",
            Verfahren::Ausfuehrung => "Ausführung",
            Verfahren::Lernteil => "Lerntextvergleich",
        };
        match schreiber::mit_phase(daten, stand, eintraege, bis, name, verfahren) {
            Ok((_, Phase::Uebernommen)) => {
                let _ = write!(
                    html,
                    "<p><strong>{titel} · Bewährungsschwelle im Papiervergleich erreicht</strong> · Keine Umschaltung.</p>"
                );
            }
            Ok((_, Phase::Zurueck)) => {
                let _ = write!(html, "<p>{titel} · Rückfall im Papiervergleich.</p>");
            }
            Ok((_, Phase::Schatten)) | Err("kein belegter Start") => {}
            Err(grund) => {
                let _ = write!(
                    html,
                    "<p>{titel} · Prüfung offen · {}</p>",
                    depot_lage::html::maskiere(grund)
                );
            }
        }
    }
    html
}

pub(crate) fn bericht(
    daten: &std::path::Path,
    stand: &Stand,
    eintraege: &[(Art, String)],
    bis: Datum,
) -> String {
    let anzahl = depot_lage::kandidatenschatten::fallbuch::beratungswahlen(stand, bis);
    let mut text = format!(
        "\n## R10 · Beobachtung bis {bis}\n\n{anzahl} eindeutige Beratungswahlen aus R08 seit Journalbeginn. Nur belegte tägliche Nettopaare zählen. Keine Freigabe, keine Umschaltung. Rückfallprobe ab dem zehnten Folgetag bei Gegenbeleg.\n\n"
    );
    for (name, verfahren, minimum) in WEGE {
        let befund = schreiber::lesen(daten, stand, eintraege, bis, name, verfahren)
            .unwrap_or_else(|grund| format!("offen · {grund}"));
        let _ = writeln!(text, "- {name} · {minimum} · {befund}");
    }
    text
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod paarprobe;
