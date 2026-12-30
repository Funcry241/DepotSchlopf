//! Lesende Profitabilitätsanalyse auf abgeschlossenen Papierberatungen.
pub(super) mod auswahl;
mod bar;
mod depot;
mod folge;
mod frist;
mod ideen;
mod nutzen;
mod probe;
use super::{
    BTreeMap, BTreeSet, Boerse, Cent, Datum, Herkunft, Isin, Markt, Phase, Preis, Rundung, Stand,
    VERGLEICH_ISIN, Zeitpunkt, beratungslaeufe, boerse_von, erloes, kaufpreis, markt, marktphase,
    modell_stueck, phasenbelege, qwen,
};
use auswahl::{Auswahl, Urteile};
use depot::{Ergebnis, Fenster, Ziel};
use depot_journal::aufloesung::zieltag;
use depot_kern::TopfId;
use marktphase::Marktphase;
use std::fmt::Write as _;

type Ergebnisse = BTreeMap<&'static str, Ergebnis>;
type Phasen = BTreeMap<(i64, Marktphase, &'static str), Vec<i64>>;

fn vorzeichen(v: Option<i64>) -> String {
    v.map_or_else(|| "offen".into(), |x| format!("{x:+}"))
}

fn referenz(fenster: &Fenster<'_, '_>, auswahl: &Auswahl, ergebnis: &Ergebnis) -> Option<i64> {
    if ergebnis.einsatz == 0 {
        return Some(0);
    }
    let mut ziel = auswahl.varianten.get("EUNL")?.ziele.first()?.clone();
    ziel.anteil = ergebnis
        .einsatz
        .checked_mul(10_000)?
        .checked_div(fenster.budget.0)?;
    let reihe = fenster.rechne(&[ziel], 0, Cent::NULL)?;
    (reihe.anzahl > 0).then_some(reihe.netto)
}

fn tabelle(fenster: &Fenster<'_, '_>, auswahl: &Auswahl, werte: &Ergebnisse, text: &mut String) {
    let _ = writeln!(
        text,
        "\n**{} EUR** · alle Ergebnisse in Cent, 5T und 20T nach Verkauf, Δ zur Referenz am Tag 20.\n\n| Variante | 5T | 20T | Δ EUNL | Δ ähnliche Quote | Investiert | KI | Gebühren | Umsatz | Tief ab Hoch | Erholung T | Käufe / Limit / zu klein |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|",
        fenster.budget.0.saturating_div(100)
    );
    for (name, p) in &auswahl.varianten {
        let Some(ergebnis) = werte.get(name) else {
            let grund = if p.kosten.is_none() {
                "KI-Kosten offen"
            } else {
                "Kurs, Frist oder Kapitalmaßnahme offen"
            };
            let _ = writeln!(text, "| {name} | {grund} |");
            continue;
        };
        let etf = werte
            .get("EUNL")
            .filter(|etf| etf.anzahl > 0)
            .and_then(|reihe| ergebnis.netto.checked_sub(reihe.netto));
        let quote = if *name == "EUNL" {
            Some(0)
        } else {
            referenz(fenster, auswahl, ergebnis).and_then(|reihe| ergebnis.netto.checked_sub(reihe))
        };
        let dauer = ergebnis
            .erholung
            .map_or_else(|| "offen".into(), |datum| datum.to_string());
        let _ = writeln!(
            text,
            "| {name} | {} | {:+} | {} | {} | {} | {} | {} | {} | {} | {dauer} | {} / {} / {} |",
            vorzeichen(ergebnis.pfad.get(5).copied()),
            ergebnis.netto,
            vorzeichen(etf),
            vorzeichen(quote),
            ergebnis.einsatz,
            p.kosten.unwrap_or(Cent::NULL).0,
            ergebnis.gebuehr,
            ergebnis.umsatz,
            ergebnis.rueckgang,
            ergebnis.anzahl,
            ergebnis.limit,
            ergebnis.klein
        );
    }
    text.push('\n');
    for (name, basis) in [
        ("Gemeinsam", "Dachs"),
        ("Gemeinsam", "Maus"),
        ("Gemeinsam", "Stärke"),
        ("Mit Qwen", "Gemeinsam"),
        ("Neuro rückblickend", "Grundrang rückblickend"),
        ("Mit Meldung", "Stärke"),
        ("Risikogewicht", "Stärke"),
        ("Gemeinsam +1", "Gemeinsam"),
        ("Gemeinsam +3", "Gemeinsam"),
        ("Gemeinsam +5", "Gemeinsam"),
    ] {
        if let Some((x, y)) = werte.get(name).zip(werte.get(basis)) {
            let _ = writeln!(
                text,
                "- {name} gegen {basis} · {:+} Cent",
                x.netto.saturating_sub(y.netto)
            );
        }
    }
    if auswahl
        .varianten
        .get("Gemeinsam")
        .is_some_and(|p| p.ziele.is_empty())
        && let Some(x) = werte.get("Ein Platz")
    {
        let _ = writeln!(
            text,
            "- P4 · Bei leerem Aktienprofil statt Bar ein Platz im stärksten Titel · {:+} Cent. Positive Werte sind entgangene Erträge, negative vermiedene Verluste.",
            x.netto
        );
    }
}

fn abrechnen(fenster: &Fenster<'_, '_>, auswahl: &Auswahl) -> Ergebnisse {
    auswahl
        .varianten
        .iter()
        .filter_map(|(&name, p)| Some((name, fenster.rechne(&p.ziele, p.verzug, p.kosten?)?)))
        .collect()
}

fn phasentext(phasen: &Phasen, text: &mut String) {
    text.push_str("\n### P8 · EUNL-Marktphase vor der Entscheidung\n\nMittlerer Vorsprung gegen EUNL in Cent bei ausgeführtem ETF-Modellkauf. Überlappende Fenster, keine unabhängigen Versuche. Fehlende Stressdaten werden nicht als Entwarnung gewertet.\n\n");
    if phasen.is_empty() {
        text.push_str("Noch kein vollständiges Vergleichspaar.\n");
    }
    for ((betrag, phase, name), reihe) in phasen {
        let _ = writeln!(
            text,
            "- {betrag} EUR · {phase:?} · {name} · {} Tage · {} Cent",
            reihe.len(),
            vorzeichen(super::entscheidungen::mittel(reihe))
        );
    }
}

/// Pro Tag und Titel jeweils mindestens ein Wertbezug unter den ersten drei.
pub type Rangprobe = BTreeMap<(Datum, Isin), (bool, bool)>;

fn rechtzeitig(
    ab: Zeitpunkt,
    urteil: Zeitpunkt,
    schluss: Option<Zeitpunkt>,
    jetzt: Zeitpunkt,
) -> bool {
    urteil >= ab && urteil <= jetzt && schluss.is_some_and(|t| urteil < t)
}
fn urteile(
    marktstand: &Markt<'_>,
    stand: &Stand,
    lesen: impl Fn(&qwen::Fall) -> Option<(Zeitpunkt, bool)>,
) -> Urteile {
    let mut antworten = Urteile::default();
    qwen::ideen(
        stand,
        marktstand,
        &mut Vec::new(),
        |kandidat, fenster| {
            if kandidat.phase == Phase::Gemeinsam
                && let Some((nr, ab)) = kandidat.lauf.zip(kandidat.bereit_ab)
                && let Some((datum, werte)) = lesen(fenster)
                && rechtzeitig(ab, datum, fenster.schluss, marktstand.jetzt)
            {
                antworten.qwen.insert(
                    (kandidat.tag, nr, kandidat.topf, kandidat.isin.clone()),
                    werte,
                );
            }
        },
        true,
    );
    antworten
}

fn tage(
    stand: &Stand,
    marktstand: &Markt<'_>,
    von: Datum,
    bis: Datum,
    etf: &Isin,
    urteile_map: &Urteile,
    text: &mut String,
) {
    let mut phasen = Phasen::new();
    let mut nutzen = nutzen::Bilanz::default();
    let mut probe = probe::Probe::default();
    let wechsel = crate::papiervergleich::auftragswechsel(stand);
    let verlauf = marktphase::Verlauf::neu(stand, marktstand.jetzt);
    let mut laeufe = BTreeMap::new();
    for lauf in beratungslaeufe(stand) {
        laeufe.entry(lauf.tag).or_insert(lauf);
    }
    let mut tage = 0usize;
    for (tag, lauf) in laeufe {
        if !Boerse::Xetra.handelstag(tag) || tag > marktstand.bis {
            continue;
        }
        let aktiv = wechsel.is_some_and(|ab| tag >= ab) && probe.faellig(tag);
        let anzeigen = (von..=bis).contains(&tag);
        if !anzeigen && !aktiv {
            continue;
        }
        let Some(start) = zieltag(etf, tag, 1) else {
            continue;
        };
        let Some(ende) = zieltag(etf, start, 20) else {
            continue;
        };
        let phase = verlauf
            .as_ref()
            .and_then(|v| v.am(tag))
            .unwrap_or(Marktphase::Unbekannt);
        if anzeigen {
            tage = tage.saturating_add(1);
            let _ = writeln!(
                text,
                "\n#### {tag} · Lauf {} · {phase:?} · {start} bis {ende}",
                lauf.lauf
            );
        }
        let reif = Boerse::Xetra
            .schluss(ende)
            .is_some_and(|ziel| ziel <= marktstand.jetzt);
        let Some(auswahl) = auswahl::plane(stand, marktstand, &lauf, etf, urteile_map) else {
            if anzeigen {
                text.push_str("\nWissensstand offen.\n");
            }
            if aktiv && reif {
                probe.merke(ende, None);
            }
            continue;
        };
        if anzeigen {
            plantext(text, &auswahl);
            if !reif {
                text.push_str("\n20T noch offen.\n");
            }
        }
        if !reif {
            continue;
        }
        for euro in [1000_i64, 10_000] {
            if !anzeigen && euro == 1000 {
                continue;
            }
            let fenster = Fenster {
                tag,
                markt: marktstand,
                etf,
                start,
                ende,
                budget: Cent(euro.saturating_mul(100)),
            };
            let werte = abrechnen(&fenster, &auswahl);
            if aktiv && euro == 10_000 {
                probe.merke(ende, Some(&werte));
            }
            if anzeigen {
                nutzen.merke(stand, &lauf, urteile_map, euro, &werte);
                tabelle(&fenster, &auswahl, &werte, text);
                if euro == 1000 {
                    bar::bericht(stand, &fenster, &auswahl, text);
                }
                if let Some(reihe) = werte.get("EUNL").filter(|etf| etf.anzahl > 0) {
                    for (&name, ergebnis) in &werte {
                        if name != "EUNL" {
                            phasen
                                .entry((euro, phase, name))
                                .or_default()
                                .push(ergebnis.netto.saturating_sub(reihe.netto));
                        }
                    }
                }
            }
        }
    }
    if tage == 0 {
        text.push_str("\nKein abgeschlossener Xetra-Beratungslauf im Zeitraum.\n");
    }
    nutzen.bericht(text);
    phasentext(&phasen, text);
    probe.bericht(text);
}

/// Der Aufrufer liefert ausschließlich bereits gespeicherte Blindurteile.
pub fn bericht(
    stand: &Stand,
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
    neuro: Rangprobe,
    lesen: impl Fn(&qwen::Fall) -> Option<(Zeitpunkt, bool)>,
) -> String {
    bericht_mit_sortierung(stand, BTreeMap::new(), von, bis, jetzt, neuro, lesen)
}

/// Sortierung je eindeutig belegter Erstfrage. Fehlende Zuordnungen bleiben offen.
pub fn bericht_mit_sortierung(
    stand: &Stand,
    sortierung: BTreeMap<usize, bool>,
    von: Datum,
    bis: Datum,
    jetzt: Zeitpunkt,
    neuro: Rangprobe,
    lesen: impl Fn(&qwen::Fall) -> Option<(Zeitpunkt, bool)>,
) -> String {
    let mut text = String::from("\n## Profitabilität P1 bis P10 · reine Papierforschung\n");
    let marktstand = markt(stand, bis, jetzt);
    frist::bericht(stand, &marktstand, von, bis, &mut text);
    ideen::bericht(stand, &marktstand, von, bis, &mut text);
    text.push_str("\n### P4, P7, P2 · Kapital, Warten und Einstieg\n\nJe Tag ein eigenständiges Modell, keine Addition über Tage. Erster abgeschlossener Lauf. Zehn Xetra-Aktien, feste Plätze mit ganzen Stücken und Restgeld. Kauf am Folgeschluss, Verzögerungen mit gleichem Endtermin. Limit verfehlt bedeutet Barhaltung. Die Quotenreferenz verwendet EUNL mit ähnlichem Einsatz ab dem ersten Einstiegstermin.\n\n### P1, P5, P6, P9 · Auswahl und Kosten\n\nErstmeinungen und gemeinsame Ziele im selben Profil. Festes Halten über 20 Handelstage. Stärke und Gegenbewegung wählen drei Titel nach 20 Tagen. Meldungen filtern die drei stärksten Titel nach bestätigtem Firmenbezug. Dienstkosten für Gemini, lokaler Strom, Steuern und Dividenden sind nicht enthalten. Modellspread im Preis. KI-Kosten nur für gebuchte Beratung im Lauf. Fehlende Varianten sind offen. Keine Renditeprognose.\n");
    let mut urteile_map = urteile(&marktstand, stand, lesen);
    urteile_map.neuro = neuro;
    urteile_map.sortierung = sortierung;
    text.push_str("Neuro2026 ist rein rückblickend. Vergleich der ersten drei Belege mit Wertbezug je Rangliste bei gleicher Auswahl. Kein zeitgerechtes Signal.\n");
    if let Ok(etf) = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin) {
        tage(stand, &marktstand, von, bis, &etf, &urteile_map, &mut text);
    }
    text
}

fn plantext(text: &mut String, auswahl: &Auswahl) {
    let _ = writeln!(text, "\nPlan{}\n", auswahl.notiz);
    for (name, p) in &auswahl.varianten {
        if p.verzug == 0 && !p.ziele.is_empty() {
            let _ = write!(text, "- {name}");
            for ziel in &p.ziele {
                let _ = write!(
                    text,
                    " · {} {} bp bis {} Cent",
                    ziel.isin, ziel.anteil, ziel.limit.0
                );
            }
            text.push('\n');
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod journaltest;
