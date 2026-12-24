//! B0 zählt ausgeführte Papierverkäufe. Der Fristauftrag allein verrät kein KI-Votum.
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use depot_journal::{Art, AuftragsLage, Stand, aufloesung::zieltag};
use depot_kern::{Datum, Herkunft, Isin, TopfId, Zeitpunkt, liste::boerse_von};
use depot_lage::ausfuehrung::{Anlass, Richtung};

use super::Zeitraum;

pub(crate) mod schatten;

const FRIST: &str = "Frist · Votum unklar";
const KI: &str = "Frist · KI-Ziel null";
const FEHLT: &str = "Frist · ohne Verlängerung und ohne Nullziel";
const HORIZONTE: [u8; 3] = [5, 20, 60];

fn topf(id: TopfId) -> &'static str {
    match id {
        TopfId::A => "Topf A",
        TopfId::B => "Topf B",
    }
}

fn grund(anlass: Anlass, frist: Option<&'static str>) -> &'static str {
    match anlass {
        Anlass::FristOhneBegruendung => frist.unwrap_or(FRIST),
        Anlass::Stopp => "Stopp",
        Anlass::Notbremse => "Notbremse",
        Anlass::Umschichtung => "Umschichtung",
        Anlass::Abbau => "Abbau",
        Anlass::AusstiegPositivliste => "Positivliste verlassen",
    }
}

fn notiz(text: &str) -> Option<(Datum, &str, &str)> {
    let mut teile = text.splitn(3, ';');
    Some((Datum::lies(teile.next()?)?, teile.next()?, teile.next()?))
}

// Nur die Ziele vor dem Fristschatten desselben Beratungslaufs zählen.
// Das Fehlen des ganzen Schattens ist kein Beweis für ein unterlassenes Votum.
fn votum(lauf: &[(Art, String)], id: TopfId, isin: &Isin) -> &'static str {
    let t = topf(id);
    let wer = match id {
        TopfId::A => "Dachs",
        TopfId::B => "Maus",
    };
    let ziel = format!("{t}: {isin} 0 bp:");
    let prefix = format!("{t} · Frist ");
    let mut null = false;
    let mut befund = None;
    for (_, autor, text) in lauf
        .iter()
        .filter(|(art, _)| *art == Art::Begruendung)
        .filter_map(|(_, text)| notiz(text))
    {
        if autor == wer && text.starts_with(&ziel) {
            null = true;
        }
        if autor == "Fristschatten"
            && let Some((werte, _)) = text
                .strip_prefix(&prefix)
                .and_then(|s| s.split_once(" · frei "))
            && werte.split(", ").any(|wert| wert == isin.als_str())
        {
            if befund.is_some() {
                return FRIST;
            }
            befund = Some(if null { KI } else { FEHLT });
        }
    }
    befund.unwrap_or(FRIST)
}

fn fristgruende(
    eintraege: &[(Art, String)],
    auftraege: &BTreeMap<u64, (TopfId, &Isin)>,
) -> BTreeMap<u64, &'static str> {
    let mut gruende = BTreeMap::new();
    let mut beginn = None;
    let mut lauf = None;
    for (index, (art, text)) in eintraege.iter().enumerate() {
        match art {
            Art::Abrechnungstag | Art::Abschluss => {
                beginn = None;
                lauf = None;
            }
            Art::Begruendung => {
                if let Some((tag, "Schattenberatung", beleg)) = notiz(text) {
                    lauf = None;
                    let mut felder = beleg.split_whitespace();
                    let alt = beginn.take();
                    if let (Some("v1"), Some(phase), Some(nr), Some(_), None) = (
                        felder.next(),
                        felder.next(),
                        felder.next(),
                        felder.next(),
                        felder.next(),
                    ) {
                        if phase == "Beginn" {
                            beginn = Some((tag, nr, index));
                        } else if phase == "Ende"
                            && let Some((datum, id, start)) = alt
                            && (tag, nr) == (datum, id)
                        {
                            lauf = eintraege.get(start..index);
                        }
                    }
                }
            }
            Art::Auftrag => {
                if let Some(lauf) = lauf
                    && let Some(nr) = text.split(';').next().and_then(|s| s.parse().ok())
                    && let Some(&(id, isin)) = auftraege.get(&nr)
                {
                    gruende.insert(nr, votum(lauf, id, isin));
                }
            }
            _ => {}
        }
    }
    gruende
}

fn verlaengerung(text: &str) -> bool {
    let Some((t, rest)) = text.split_once(" hält ") else {
        return false;
    };
    matches!(t, "Topf A" | "Topf B")
        && rest
            .split_once(" weiter: ")
            .is_some_and(|(isin, grund)| Isin::neu(isin).is_ok() && !grund.trim().is_empty())
}

type Kurse<'a> = BTreeSet<(&'a Isin, Zeitpunkt)>;

fn fenster(
    isin: &Isin,
    tag: Option<Datum>,
    tage: u8,
    jetzt: Zeitpunkt,
    kurse: &Kurse<'_>,
) -> &'static str {
    let Some(schluss) = tag
        .and_then(|d| zieltag(isin, d, tage))
        .and_then(|d| boerse_von(isin)?.schluss(d))
    else {
        return "Lücke";
    };
    if schluss > jetzt {
        "offen"
    } else if kurse.contains(&(isin, schluss)) {
        "belegt"
    } else {
        "Lücke"
    }
}

fn datum(a: &AuftragsLage) -> Option<(Datum, bool)> {
    let mut tage = a.ausfuehrungen.iter().map(|f| f.kurszeit?.frankfurt_tag());
    let erster = tage.next()??;
    tage.try_fold((erster, true), |(letzter, gleich), tag| {
        let tag = tag?;
        Some((letzter.max(tag), gleich && erster == tag))
    })
}

fn zuordnung(stand: &Stand, eintraege: &[(Art, String)]) -> BTreeMap<u64, &'static str> {
    let auftraege = stand
        .auftraege()
        .iter()
        .filter(|a| a.beleg.anlass == Anlass::FristOhneBegruendung && !a.ausfuehrungen.is_empty())
        .map(|a| (a.beleg.nr, (a.beleg.topf, &a.beleg.isin)))
        .collect();
    fristgruende(eintraege, &auftraege)
}

pub(super) fn bericht(
    stand: &Stand,
    eintraege: &[(Art, String)],
    zeit: Zeitraum,
    jetzt: Zeitpunkt,
) -> String {
    let fristen = zuordnung(stand, eintraege);
    let kurse = stand
        .kurse()
        .iter()
        .filter(|b| b.abruf() <= jetzt && b.kurs().herkunft() == Herkunft::Quelle)
        .map(|b| (b.isin(), b.kurs().zeitpunkt()))
        .collect();
    let weiter = stand
        .begruendungen()
        .iter()
        .filter(|(d, wer, text)| {
            (zeit.von..=zeit.bis).contains(d) && wer == "Haltefrist" && verlaengerung(text)
        })
        .count();
    zaehle(stand.auftraege(), &fristen, weiter, zeit, jetzt, &kurse)
        + &schatten::papierbericht(stand, eintraege, &fristen, zeit, jetzt)
}

fn zaehle(
    orders: &[AuftragsLage],
    fristen: &BTreeMap<u64, &'static str>,
    weiter: usize,
    zeit: Zeitraum,
    jetzt: Zeitpunkt,
    kurse: &Kurse<'_>,
) -> String {
    let mut tage = BTreeSet::new();
    let mut gruende = BTreeMap::<_, usize>::new();
    let mut summen = HORIZONTE.map(|_| (0_usize, 0_usize, 0_usize));
    let mut zeilen = Vec::new();
    let mut ohne = 0_usize;
    let mut teil = 0_usize;
    for a in orders
        .iter()
        .filter(|a| a.beleg.richtung == Richtung::Verkauf && !a.ausfuehrungen.is_empty())
    {
        if a.zustand.offen() {
            teil = teil.saturating_add(1);
            continue;
        }
        let Some((tag, eindeutig)) = datum(a) else {
            ohne = ohne.saturating_add(1);
            continue;
        };
        if !(zeit.von..=zeit.bis).contains(&tag) {
            continue;
        }
        tage.insert(tag);
        let b = &a.beleg;
        let art = grund(b.anlass, fristen.get(&b.nr).copied());
        let n = gruende.entry(art).or_default();
        *n = n.saturating_add(1);
        let mut zeile = format!("| {tag} | {} | {} | {art} |", topf(b.topf), b.isin);
        for (h, (belegt, offen, fehlt)) in HORIZONTE.into_iter().zip(&mut summen) {
            let status = fenster(&b.isin, eindeutig.then_some(tag), h, jetzt, kurse);
            match status {
                "belegt" => *belegt = belegt.saturating_add(1),
                "offen" => *offen = offen.saturating_add(1),
                _ => *fehlt = fehlt.saturating_add(1),
            }
            let _ = write!(zeile, " {status} |");
        }
        if eindeutig {
            zeile.push_str(" – |");
        } else {
            zeile.push_str(" mehrere Ausführungstage |");
        }
        zeilen.push((tag, zeile));
    }
    let mut aus = format!(
        "\n## B0 · Verkäufe im Papierdepot\n\nAbgeschlossene Verkaufsorders im Zeitraum: {} · Verkaufstage: {} · Verlängerungen: {weiter}.\n\nJe Order zählt die letzte Ausführung einmal. Gesamtes Journal · Offene Teilverkäufe: {teil} · Abgeschlossene Verkäufe mit unvollständiger Kurszeit: {ohne}.\n\n",
        zeilen.len(),
        tage.len()
    );
    for (art, n) in gruende {
        let _ = writeln!(aus, "- {art}: {n}");
    }
    aus.push_str("\nBei Fristverkäufen zählt das Ziel aus derselben Beratung. Die Fenster zeigen, ob der Schlusskurs des verkauften Werts für den jeweiligen Zieltag beim Export vorliegt. Mehrtägige Ausführungen zählen als Lücke.\n\n| Handelstage danach | Belegt | Offen | Lücke |\n|---|---|---|---|\n");
    for (h, (b, o, f)) in HORIZONTE.into_iter().zip(summen) {
        let _ = writeln!(aus, "| {h} | {b} | {o} | {f} |");
    }
    if !zeilen.is_empty() {
        aus.push_str("\n| Verkaufstag | Topf | ISIN | Auslöser | +5 | +20 | +60 | Hinweis |\n|---|---|---|---|---|---|---|---|\n");
        zeilen.sort();
        for (_, zeile) in zeilen {
            let _ = writeln!(aus, "{zeile}");
        }
    }
    aus
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_journal::{AuftragsBeleg, AuftragsZustand, Ausfuehrung};
    use depot_kern::Cent;

    #[test]
    fn fristverkauf_hat_genau_einen_grund() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let notiz = |s: &str| (Art::Begruendung, format!("2030-01-11;{s}"));
        let ziel = notiz("Dachs;Topf A: DE0007164600 0 bp: verkaufen");
        let frist =
            notiz("Fristschatten;Topf A · Frist DE0007164600 · frei 100 Cent · kein Kaufvorschlag");
        let lauf = [ziel, frist];
        assert_eq!(votum(&lauf, TopfId::A, &isin), KI);
        assert_eq!(votum(&lauf, TopfId::B, &isin), FRIST);
        assert_eq!(
            votum(lauf.get(1..).ok_or("Frist")?, TopfId::A, &isin),
            FEHLT
        );
        assert_eq!(grund(Anlass::FristOhneBegruendung, None), FRIST);
        assert_eq!(grund(Anlass::Notbremse, Some(KI)), "Notbremse");
        assert_eq!(grund(Anlass::Umschichtung, Some(KI)), "Umschichtung");
        assert!(verlaengerung("Topf A hält DE0007164600 weiter: Gewinn"));
        assert!(!verlaengerung("Topf A hält DE0007164600 weiter: "));
        Ok(())
    }

    #[test]
    fn beratung_endet_vor_der_order_und_gilt_nur_bis_zum_naechsten_lauf() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let notiz = |s: &str| (Art::Begruendung, format!("2030-01-11;{s}"));
        let frist =
            notiz("Fristschatten;Topf A · Frist DE0007164600 · frei 100 Cent · kein Kaufvorschlag");
        let eintraege = [
            notiz("Schattenberatung;v1 Beginn 1 0"),
            notiz("Dachs;Topf A: DE0007164600 0 bp: verkaufen"),
            frist.clone(),
            notiz("Schattenberatung;v1 Ende 1 1"),
            (Art::Auftrag, "1;A".into()),
            notiz("Schattenberatung;v1 Beginn 2 1"),
            frist,
            notiz("Schattenberatung;v1 Ende 2 2"),
            (Art::Auftrag, "2;A".into()),
            (Art::Abschluss, String::new()),
            (Art::Auftrag, "3;A".into()),
        ];
        let auftraege = (1..=3).map(|nr| (nr, (TopfId::A, &isin))).collect();
        assert_eq!(
            fristgruende(&eintraege, &auftraege),
            BTreeMap::from([(1, KI), (2, FEHLT)])
        );
        Ok(())
    }

    #[test]
    fn letzte_fuellung_zaehlt_einmal_und_nur_im_zeitraum() -> Result<(), String> {
        let tag = Datum::neu(2030, 1, 11).ok_or("Tag")?;
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        let schluss = |d| boerse_von(&isin)?.schluss(d);
        let zeit = Zeitraum { von: tag, bis: tag };
        let jetzt = schluss(zieltag(&isin, tag, 5).ok_or("Ziel")?).ok_or("Schluss")?;
        let fuellung = Ausfuehrung {
            stueck: 1,
            kurs: Cent(500),
            gebuehr: Cent(1),
            kurszeit: schluss(tag),
        };
        let a = AuftragsLage {
            beleg: AuftragsBeleg {
                nr: 1,
                topf: TopfId::A,
                isin: isin.clone(),
                richtung: Richtung::Verkauf,
                stueck: 2,
                limit: Cent(500),
                anlass: Anlass::Stopp,
                stopp_bp: None,
                nach: vec![],
            },
            zustand: AuftragsZustand::Gefuellt,
            ausfuehrungen: vec![fuellung; 2],
            versand: None,
            frist: None,
        };
        let mut b = a.clone();
        b.beleg.nr = 2;
        b.ausfuehrungen.pop();
        b.zustand = AuftragsZustand::Storniert;
        let mut teil = b.clone();
        teil.zustand = AuftragsZustand::Teilgefuellt;
        let mut fehlt = b.clone();
        fehlt.ausfuehrungen.first_mut().ok_or("Füllung")?.kurszeit = None;
        let mut alt = b.clone();
        alt.ausfuehrungen.first_mut().ok_or("Füllung")?.kurszeit =
            schluss(tag.plus_tage(-1).ok_or("Vortag")?);
        let mut kauf = b.clone();
        kauf.beleg.richtung = Richtung::Kauf;
        let aus = zaehle(
            &[a, b, teil, fehlt, alt, kauf],
            &BTreeMap::new(),
            1,
            zeit,
            jetzt,
            &Kurse::from([(&isin, jetzt)]),
        );
        assert!(aus.contains("Verkaufsorders im Zeitraum: 2 · Verkaufstage: 1"));
        assert!(aus.contains(
            "Offene Teilverkäufe: 1 · Abgeschlossene Verkäufe mit unvollständiger Kurszeit: 1"
        ));
        assert!(aus.contains("- Stopp: 2"));
        assert!(aus.contains("| 5 | 2 | 0 | 0 |"));
        assert!(aus.contains("| 20 | 0 | 2 | 0 |"));
        assert!(aus.contains("| 60 | 0 | 2 | 0 |"));
        assert_eq!(fenster(&isin, Some(tag), 5, jetzt, &Kurse::new()), "Lücke");
        assert_eq!(fenster(&isin, None, 60, jetzt, &Kurse::new()), "Lücke");
        Ok(())
    }
}
