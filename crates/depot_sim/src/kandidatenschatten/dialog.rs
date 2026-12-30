//! Auswertung nur abgeschlossener Beratungen, nie aus aktuellen Anbietertexten.
use super::{
    Datum, Isin, Phase, Stand, Thesenstand, Zeitpunkt, beratungslaeufe, markt, phasenbelege,
};
use crate::abstimmung::dialog::KENNUNG;
use depot_kern::TopfId;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

type Fall = (Datum, usize, TopfId, Isin);
type Phasen = BTreeMap<Phase, [Option<Ergebnis>; 2]>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ergebnis {
    ende: Datum,
    eunl: i64,
    bar: i64,
}

fn aufgeloest(stand: Option<Thesenstand>, bis: Datum) -> Option<Ergebnis> {
    if let Some(Thesenstand::Bewertet {
        bis: ende,
        netto_gegen_eunl_bp: eunl,
        netto_gegen_nichtkauf_bp: bar,
    }) = stand
        && ende <= bis
    {
        Some(Ergebnis { ende, eunl, bar })
    } else {
        None
    }
}

fn faelle(
    s: &Stand,
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
    ideen: Vec<super::Kandidat>,
) -> BTreeMap<Fall, Phasen> {
    let laeufe: BTreeSet<_> = beratungslaeufe(s)
        .into_iter()
        .map(|l| (l.tag, l.lauf))
        .collect();
    let belegt: BTreeSet<_> = phasenbelege(s)
        .into_iter()
        .map(|p| (p.tag, p.lauf, p.topf, p.phase))
        .collect();
    let mut aus = BTreeMap::<Fall, Phasen>::new();
    let markt = markt(s, bis, jetzt);
    for k in ideen {
        let Some(nr) = k.lauf else { continue };
        if !belegt.contains(&(k.tag, nr, k.topf, Phase::Runde(1)))
            || !(von..=bis).contains(&k.tag)
            || !laeufe.contains(&(k.tag, nr))
            || ![Phase::Erstmeinung, Phase::Gemeinsam]
                .iter()
                .all(|p| belegt.contains(&(k.tag, nr, k.topf, *p)))
        {
            continue;
        }
        let ergebnis = [5, 60].map(|n| aufgeloest(markt.rueckblick(&k, n), bis));
        let gruppe = aus.entry((k.tag, nr, k.topf, k.isin)).or_default();
        gruppe
            .entry(k.phase)
            .and_modify(|e| *e = [None, None])
            .or_insert(ergebnis);
    }
    aus
}

// Fehlende Kaufidee in einer belegten Phase bedeutet Nichtkauf.
// Ungeklärte Kurse, verschiedene Zeitfenster und verfehlte Limits bleiben offen.
fn paar(phasen: &Phasen) -> Option<(Ergebnis, Ergebnis)> {
    let wert = |p| phasen.get(&p).and_then(|[kurz, _]| *kurz);
    let bar = |e: Ergebnis| {
        Some(Ergebnis {
            ende: e.ende,
            bar: 0,
            eunl: e.eunl.checked_sub(e.bar)?,
        })
    };
    match (wert(Phase::Erstmeinung), wert(Phase::Gemeinsam)) {
        (Some(a), Some(b)) if a.ende == b.ende => Some((a, b)),
        (Some(a), None) if !phasen.contains_key(&Phase::Gemeinsam) => Some((a, bar(a)?)),
        (None, Some(b)) if !phasen.contains_key(&Phase::Erstmeinung) => Some((bar(b)?, b)),
        _ => None,
    }
}

fn ausgang(e: Option<Ergebnis>) -> String {
    e.map_or_else(
        || "offen".into(),
        |x| format!("{}: {}/{} bp", x.ende, x.eunl, x.bar),
    )
}

fn schluessel(tag: Datum, text: &str) -> Option<(Fall, u8)> {
    let mut felder = text.strip_prefix("v1 ")?.split_whitespace();
    let lauf = felder.next()?.parse().ok()?;
    let topf = match felder.next()? {
        "A" => TopfId::A,
        "B" => TopfId::B,
        _ => return None,
    };
    let runde = felder.next()?.parse().ok()?;
    let isin = Isin::neu(felder.next()?).ok()?;
    Some(((tag, lauf, topf, isin), runde))
}

pub fn bericht(s: &Stand, von: Datum, bis: Datum) -> String {
    let mut zeilen = s
        .begruendungen()
        .iter()
        .filter(|(tag, wer, _)| wer == KENNUNG && (von..=bis).contains(tag))
        .peekable();
    if zeilen.peek().is_none() {
        return String::new();
    }
    let Some(zeit) = Zeitpunkt::frankfurt(bis, 23, 59, 59) else {
        return String::new();
    };
    let daten = faelle(s, von, bis, zeit, super::fallbuch::kandidaten(s));
    let mut text = String::from(
        "\n## Wertdialog je Topf\n\nJe Zeile Lauf, Topf, Runde, ISIN. Xetra-Kaufmodell nach Spread und Gebühren, ohne KI-Kosten. Ergebnisse in bp gegen EUNL / Nichtkauf. Fehlende Kaufdaten bleiben offen.\n\n",
    );
    for (tag, _, inhalt) in zeilen {
        let sicher = inhalt
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = write!(text, "    {tag} {sicher}");
        if let Some((id, runde)) = schluessel(*tag, inhalt) {
            let phase = if inhalt.split_whitespace().nth(5) == Some("Einwand") {
                if runde == 1 {
                    Phase::Erstmeinung
                } else {
                    Phase::Runde(runde.saturating_sub(1))
                }
            } else {
                Phase::Runde(runde)
            };
            let [kurz, lang] = daten
                .get(&id)
                .and_then(|p| p.get(&phase))
                .copied()
                .unwrap_or_default();
            let _ = write!(
                text,
                " · Ergebnis 5/60: {} | {}",
                ausgang(kurz),
                ausgang(lang)
            );
        }
        text.push('\n');
    }
    text.push_str("\n### L1 · Abstimmung vs. fixierte Erstmeinung (5 Handelstage)\n\n");
    for ((tag, lauf, topf, isin), phasen) in daten {
        if let Some((a, b)) = paar(&phasen) {
            let _ = writeln!(
                text,
                "- {tag} Lauf {lauf} Topf {topf:?} {isin} · Erst {} · gemeinsam {} · Differenz {} bp",
                ausgang(Some(a)),
                ausgang(Some(b)),
                b.eunl.saturating_sub(a.eunl)
            );
        } else {
            let _ = writeln!(
                text,
                "- {tag} Lauf {lauf} Topf {topf:?} {isin} · Vergleich offen"
            );
        }
    }
    text
}

pub(crate) fn rueckblick(
    s: &Stand,
    heute: Datum,
    zeit: Zeitpunkt,
    werte: &BTreeSet<Isin>,
) -> String {
    let (Some(von), Some(bis)) = (heute.plus_tage(-365), heute.plus_tage(-1)) else {
        return String::new();
    };
    if werte.is_empty() {
        return String::new();
    }
    let daten = faelle(s, von, bis, zeit, crate::schattenkandidaten::kandidaten(s));
    zusammenfassung(&daten, werte)
}

fn zusammenfassung(daten: &BTreeMap<Fall, Phasen>, werte: &BTreeSet<Isin>) -> String {
    let mut anzahl = BTreeMap::<&Isin, usize>::new();
    let mut bilanz = BTreeMap::<(TopfId, bool), (usize, i64)>::new();
    let mut zeilen = String::new();
    let mut tage = BTreeSet::new();
    let mut summe = 0_i64;
    for ((tag, _, topf, isin), p) in daten.iter().rev() {
        let Some((a, b)) = paar(p) else { continue };
        tage.insert(*tag);
        summe = summe.saturating_add(b.eunl.saturating_sub(a.eunl));
        if !p.contains_key(&Phase::Erstmeinung) {
            continue;
        }
        let uebernommen = p.contains_key(&Phase::Gemeinsam);
        let (n, netto) = bilanz.entry((*topf, uebernommen)).or_default();
        *n = n.saturating_add(1);
        *netto = netto.saturating_add(a.eunl);

        let count = anzahl.entry(isin).or_default();
        if werte.contains(isin) && *count < 3 && zeilen.len() < 150 {
            let _ = write!(zeilen, " {tag}/{topf:?}/{isin}:{}/{}", a.eunl, b.eunl);
            *count = count.saturating_add(1);
        }
    }
    if zeilen.is_empty() || (tage.len() >= 30 && summe < 0) {
        return String::new();
    }
    let mut aus = String::from("L1 Daten, 5T bp/EUNL, Erst/gemeinsam:");
    aus.push_str(&zeilen);
    for ((topf, ja), (n, netto)) in bilanz {
        let art = if ja { "übernommen" } else { "abgelehnt" };
        let _ = write!(aus, " {topf:?} {art} {n} Σ{netto}");
    }
    aus
}

#[test]
fn rueckblick_der_ki_bleibt_wie_vor_dem_fallbuch() -> Result<(), String> {
    use depot_journal::{Journal, KursBeleg};
    use depot_kern::{Boerse, Cent, Grenzen, Herkunft, Kurs};
    let lauf = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let ort = std::env::temp_dir().join(format!("dialog-e1-{}-{lauf}", std::process::id()));
    std::fs::create_dir(&ort).map_err(|e| e.to_string())?;
    let probe = (|| {
        let pfad = ort.join("journal.txt");
        let fehler = |e| format!("{e:?}");
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let tag = Datum::neu(2026, 10, 19).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let etf = Isin::neu("IE00B4L5Y983").map_err(|e| format!("{e:?}"))?;
        let bereit = Zeitpunkt::frankfurt(tag, 8, 0, 0).ok_or("Zeit")?.sekunden();
        let heute = tag.plus_tage(20).ok_or("Datum")?;
        let zeit = Zeitpunkt::frankfurt(heute, 12, 0, 0).ok_or("Uhr")?;
        let betrag = Cent(101_000);
        let geb = Grenzen::standard()
            .gebuehren()
            .fuer(betrag)
            .ok_or("Gebühr")?;
        let bp =
            crate::kostenhuerde::gesamt_bp(betrag, geb, Some(Boerse::Xetra)).ok_or("Kosten")?;
        for n in 0..=7 {
            let datum = depot_journal::aufloesung::zieltag(&isin, tag, n).ok_or("Tag")?;
            let ab = Boerse::Xetra.schluss(datum).ok_or("Schluss")?;
            for id in [&isin, &etf] {
                let kurs = Kurs::neu(Cent(10_000), "EUR", datum, ab, Herkunft::Quelle)
                    .map_err(|e| format!("{e:?}"))?;
                j.belege_kurs(&KursBeleg::neu("test", ab, b"Kurs", id.clone(), kurs)?)
                    .map_err(fehler)?;
            }
        }
        let idee =
            |phase: &str| format!("v3 1 A {phase} {isin} 3500 10 10100 - - - {bereit} 200 {bp}");
        let frage =
            |j: &Journal| rueckblick(j.stand(), heute, zeit, &BTreeSet::from([isin.clone()]));
        j.begruende(tag, "Schattenberatung", "v1 Beginn 1 0")
            .map_err(fehler)?;
        for phase in ["Erstmeinung", "Runde-1", "Gemeinsam"] {
            j.begruende(tag, "Schattenphase", &format!("v1 1 A {phase}"))
                .map_err(fehler)?;
        }
        j.begruende(tag, "Schattenkandidat", &idee("Erstmeinung"))
            .map_err(fehler)?;
        for gewicht in [3500, 3600] {
            j.begruende(
                tag,
                "Schattenkandidat",
                &idee("Runde-1").replace("3500", &gewicht.to_string()),
            )
            .map_err(fehler)?;
        }
        j.begruende(tag, "Schattenberatung", "v1 Ende 1 0")
            .map_err(fehler)?;
        assert_eq!(
            frage(&j),
            "L1 Daten, 5T bp/EUNL, Erst/gemeinsam: 2026-10-19/A/DE0007164600:-39/0 A abgelehnt 1 Σ-39",
            "Widerspruch"
        );
        j.begruende(tag, "Schattenkandidat", &idee("Gemeinsam"))
            .map_err(fehler)?;
        assert_eq!(
            frage(&j),
            "L1 Daten, 5T bp/EUNL, Erst/gemeinsam: 2026-10-19/A/DE0007164600:-39/-39 A übernommen 1 Σ-39",
            "Nachtrag"
        );
        j.begruende(tag, "Schattenberatung", "v1 Beginn 1 0")
            .map_err(fehler)?;
        assert_eq!(
            frage(&j),
            "L1 Daten, 5T bp/EUNL, Erst/gemeinsam: 2026-10-19/A/DE0007164600:-39/-39 A übernommen 1 Σ-39",
            "Doppelbeginn"
        );
        Ok(())
    })();
    std::fs::remove_dir_all(ort).map_err(|e| e.to_string())?;
    probe
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fehlender_kauf_ist_nicht_fehlender_kurs() -> Result<(), String> {
        let ende = Datum::neu(2026, 1, 20).ok_or("Tag")?;
        let e = Ergebnis {
            ende,
            eunl: 80,
            bar: 100,
        };
        let mut p = BTreeMap::from([(Phase::Erstmeinung, [Some(e), None])]);
        assert_eq!(paar(&p).map(|(_, b)| b.eunl), Some(-20));
        p.insert(Phase::Gemeinsam, [None, None]);
        assert_eq!(paar(&p), None);
        let t = Thesenstand::Bewertet {
            bis: ende,
            netto_gegen_eunl_bp: 80,
            netto_gegen_nichtkauf_bp: 100,
        };
        assert_eq!(
            aufgeloest(Some(t), ende.plus_tage(-1).ok_or("Vortag")?),
            None
        );
        assert_eq!(aufgeloest(Some(t), ende), Some(e));
        Ok(())
    }

    #[test]
    fn rueckblick_nur_zum_wert_und_bei_tragfaehiger_bilanz() -> Result<(), String> {
        let ende = Datum::neu(2026, 6, 1).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let werte = BTreeSet::from([isin.clone()]);
        let e = Ergebnis {
            ende,
            eunl: 80,
            bar: 100,
        };
        let p = BTreeMap::from([(Phase::Erstmeinung, [Some(e), None])]);
        let mut daten = BTreeMap::new();
        for n in -29..=-1 {
            daten.insert(
                (ende.plus_tage(n).ok_or("Tag")?, 1, TopfId::A, isin.clone()),
                p.clone(),
            );
        }
        assert!(zusammenfassung(&daten, &BTreeSet::new()).is_empty());
        let text = zusammenfassung(&daten, &werte);
        assert_eq!(text.matches("DE0007164600").count(), 3);
        assert!(text.contains("A abgelehnt 29"));
        daten.insert((ende.plus_tage(-30).ok_or("Tag")?, 1, TopfId::A, isin), p);
        assert!(zusammenfassung(&daten, &werte).is_empty());
        Ok(())
    }
}
