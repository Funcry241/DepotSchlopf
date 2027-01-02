//! Lokale Papierprognosen im bereits reservierten Zeitfenster.
mod ablage;
mod lernen;
mod register;
#[cfg(test)]
mod tests;

use std::fmt::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use depot_journal::{Journal, KiZweck, ki_einstellungen::KiKontobereich};
use depot_kern::{Datum, Zeitpunkt};
use depot_lage::{html::maskiere, zeit_text};

use super::speicher::{datei, ordner};
use ablage::Stand;
use lernen::{Fall, Tipp, fehler};

const MAX: u64 = 128_000;
const KOPF: &str = "v3 ";
const DATEI: &str = "musterstand.txt";

pub(super) fn offen(daten: &Path, s: &depot_journal::Stand, jetzt: Zeitpunkt) -> Option<usize> {
    let ki = s.ki();
    let anzahl = (0..ki.buchungen().len())
        .filter(|&nr| {
            ki.buchungsbeleg(nr) == Some((KiZweck::Simulation, true))
                && ki.buchungsbereich(nr) == Some(KiKontobereich::Papier)
        })
        .count();
    if anzahl == 0 {
        return None;
    }
    if let Ok(Some(text)) = datei(&ordner(daten).join(DATEI), MAX)
        && let Some((n, frist)) = text
            .strip_prefix(KOPF)
            .and_then(|t| t.lines().next())
            .and_then(|z| z.split_once(' '))
        && n.parse::<usize>().ok() == Some(anzahl)
        && (frist == "-"
            || Datum::lies(frist)
                .zip(jetzt.frankfurt_tag())
                .is_some_and(|(ziel, tag)| ziel > tag))
    {
        return None;
    }
    Some(anzahl)
}

/// Der technische Kopf ist bereits entfernt. Die erste Berichtszeile
/// enthält die Zeit der Neuberechnung, nur der Folgetext ist maßgeblich.
pub(super) fn ergebnisstand(bericht: &str) -> String {
    let ergebnis = bericht.split_once('\n').map_or(bericht, |(_, rest)| rest);
    depot_kern::abdruck::sha256_hex(ergebnis.as_bytes())
        .chars()
        .take(12)
        .collect()
}

#[test]
fn nur_ein_neues_ergebnis_aendert_den_stand() {
    let alt = ergebnisstand("Stand 10 Uhr · 4 Fälle\n3 Treffer");
    assert_eq!(alt.len(), 12);
    assert_eq!(alt, ergebnisstand("Stand 12 Uhr · 4 Fälle\n3 Treffer"));
    assert_ne!(alt, ergebnisstand("Stand 10 Uhr · 4 Fälle\n4 Treffer"));
}

pub(super) fn anzeigen(daten: &Path, html: &mut String) {
    let Ok(Some(text)) = datei(&ordner(daten).join(DATEI), MAX) else {
        return;
    };
    if let Some((_, bericht)) = text.split_once('\n') {
        let stand = ergebnisstand(bericht);
        let _ = write!(
            html,
            "<details id=\"lern-muster\"><summary data-fach=\"papier/muster\" data-stand=\"{stand}\">Langzeitlernen · Muster auf andere Werte übertragen</summary><p>Chance auf eine höhere Kursrendite als EUNL. Jede andere ISIN zählt mit ihrem jüngsten passenden Abschluss einmal. Mindestens drei Werte und zwei Starttage. Je ein zusätzlicher gedachter Erfolg und Misserfolg dämpfen kleine Stichproben. Zuerst zählt das gleiche Risiko mit gleichem Plan und Gegenplan. Reichen die Fälle nicht aus, zählt nur das Risiko. Die Risikogruppen stammen aus den ersten Papierthesen. Ein Branchenwechsel und eine Ursache sind damit nicht belegt. Keine Order.</p><pre>{}</pre></details>",
            maskiere(&depot_kern::geheimnis::maskiere(bericht))
        );
    }
}

/// Bei fehlenden Rohbelegen bleibt die Prüfung im nächsten Zeitfenster fällig.
pub(super) fn pruefen(
    daten: &Path,
    jetzt: Zeitpunkt,
    n: usize,
    stop: &AtomicBool,
) -> Result<bool, String> {
    let seit = Instant::now();
    let pfad = daten.join("journal.txt");
    let mut schritt = || {
        if stop.load(Ordering::Acquire) || seit.elapsed() >= Duration::from_secs(12) {
            return Err("Musterprüfung vertagt".to_owned());
        }
        Ok(())
    };
    let (b, bytes, marke) = Journal::pruefe_im_hintergrund(
        &pfad,
        32 * 1024 * 1024,
        &mut schritt,
        |s, e, bytes, marke, kontrolle| {
            let b = crate::neuroschlopf::langfrist::auswerten(daten, s, e, jetzt, None, kontrolle)?;
            Ok::<_, String>((b, bytes.to_vec(), marke))
        },
    )
    .map_err(|_| "Papierjournal nicht lesbar")??;
    schritt()?;
    if !Journal::hintergrund_abdruck(&pfad).is_ok_and(|m| m == marke) {
        return Err("Papierjournal wird aktualisiert".into());
    }
    let ordner = ordner(daten);
    let ort = ordner.join("muster");
    std::fs::create_dir_all(&ort).map_err(|e| e.to_string())?;
    let stand = Stand {
        zeit: jetzt,
        journal: &bytes,
    };
    let alle = lernen::faelle(&b);
    let tag = jetzt.frankfurt_tag().ok_or("Tag fehlt")?;
    let mut bericht = auswertung(&ort, &alle, &stand, &mut schritt)?;
    let (fest, fertig, abgewiesen) = register::erfassen(&ort, &b, &stand, &mut schritt)?;
    let _ = writeln!(
        bericht.text,
        "Papierthesen je Berater und Frist · vor Start gesichert {fest} · davon aufgelöst {fertig} · abgewiesen {abgewiesen}"
    );
    for f in alle.iter().filter(|f| f.ziel >= tag && f.besser.is_none()) {
        let termin = f.ziel.plus_tage(1);
        bericht.naechste = bericht.naechste.into_iter().chain(termin).min();
    }
    let _ = writeln!(
        bericht.text,
        "Fehlende Rohbelege · {} · verworfen · {}",
        b.ohne_rohbeleg, b.verworfen
    );
    if b.ohne_rohbeleg > 0 {
        bericht.naechste = Some(tag);
    }
    let frist = bericht
        .naechste
        .map_or_else(|| "-".into(), |z| z.to_string());
    let text = format!(
        "{KOPF}{n} {frist}\nStand {} · {} Fälle mit Horizont\n{}\n{}",
        zeit_text(jetzt),
        alle.len(),
        format_args!("{}\n{}", bericht.bilanz(), lernen::stand(&alle, tag)),
        bericht.text
    );
    schritt()?;
    crate::werkbank::schreibe_ganz(&ordner.join(DATEI), &text)?;
    Ok(b.ohne_rohbeleg > 0)
}

#[derive(Default)]
struct Bericht {
    text: String,
    naechste: Option<Datum>,
    messbar: u64,
    fehler: u64,
    vergleich: u64,
    offen: usize,
    luecken: usize,
    enthaltung: usize,
}

impl Bericht {
    fn bilanz(&self) -> String {
        let mut text = format!(
            "Vorab festgehalten und messbar · {} · offen · {} · ohne ausreichendes Muster vor Start · {} · unklare Nachweise · {}",
            self.messbar, self.offen, self.enthaltung, self.luecken
        );
        if self.messbar > 0 {
            let _ = write!(
                text,
                "\nMittlerer quadratischer Fehler in Prozentpunkten zum Quadrat · Muster {} · Vergleich {} · kleiner ist besser.",
                self.fehler.checked_div(self.messbar).unwrap_or_default(),
                self.vergleich.checked_div(self.messbar).unwrap_or_default()
            );
        }
        text
    }

    fn zeige(&mut self, f: &Fall<'_>, zeit: Zeitpunkt, t: &Tipp, tag: Datum) {
        let ergebnis = if let Some(ja) = f.besser.filter(|_| f.ziel <= tag) {
            self.messbar = self.messbar.saturating_add(1);
            self.fehler = self.fehler.saturating_add(fehler(t.chance, ja));
            self.vergleich = self.vergleich.saturating_add(fehler(t.basis, ja));
            if ja {
                "besser als EUNL"
            } else {
                "EUNL nicht übertroffen"
            }
        } else {
            self.offen = self.offen.saturating_add(1);
            if f.ziel <= tag {
                "offen · Messung fehlt"
            } else {
                "offen · Frist läuft"
            }
        };
        if self.text.len() < 34_000 {
            let _ = writeln!(
                self.text,
                "\n{} · {} Monate · {} bis {} · Buchung {}\nFestgehalten {} · Muster {} % · Vergleich {} % · {ergebnis}\n{}",
                f.isin,
                f.monate,
                f.start,
                f.ziel,
                f.nr,
                zeit_text(zeit),
                t.chance,
                t.basis,
                t.grund
            );
        }
    }
}

fn auswertung(
    ort: &Path,
    alle: &[Fall<'_>],
    stand: &Stand<'_>,
    schritt: &mut dyn FnMut() -> Result<(), String>,
) -> Result<Bericht, String> {
    let tag = stand.zeit.frankfurt_tag().ok_or("Tag fehlt")?;
    let mut bericht = Bericht::default();
    for f in alle {
        schritt()?;
        let tipp = match ablage::lesen(ort, f, stand) {
            Ok(Some(t)) => Some(t),
            Err(_) => {
                bericht.luecken = bericht.luecken.saturating_add(1);
                continue;
            }
            Ok(None) if tag < f.start => {
                if let Some(t) = lernen::lernen(f, alle, tag) {
                    schritt()?;
                    let zeit = crate::jetzt()
                        .filter(|z| *z >= stand.zeit && z.frankfurt_tag() == Some(tag))
                        .ok_or("Wissenszeit geändert")?;
                    ablage::festhalten(
                        ort,
                        f,
                        &Stand {
                            zeit,
                            journal: stand.journal,
                        },
                        &t,
                    )?;
                    Some((zeit, t))
                } else {
                    bericht.enthaltung = bericht.enthaltung.saturating_add(1);
                    if bericht.text.len() < 34_000 {
                        let grund = match f.regel {
                            None => "uneinige Erstthesen",
                            Some(regel) if regel.risiko == "Sonstiges" => {
                                "keine eindeutige Risikogruppe"
                            }
                            Some(_) => "zu wenige andere Werte oder Starttage",
                        };
                        let _ = writeln!(
                            bericht.text,
                            "{} · {} Monate · Buchung {} · offen · {grund}",
                            f.isin, f.monate, f.nr
                        );
                    }
                    None
                }
            }
            Ok(None) => None,
        };
        if let Some((zeit, t)) = tipp {
            bericht.zeige(f, zeit, &t, tag);
            if f.besser.is_none() {
                let termin = if f.ziel > tag {
                    Some(f.ziel)
                } else {
                    tag.plus_tage(1)
                };
                bericht.naechste = bericht.naechste.into_iter().chain(termin).min();
            }
        }
    }
    Ok(bericht)
}
