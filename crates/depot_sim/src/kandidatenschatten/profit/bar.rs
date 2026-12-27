//! P4. Zusätzliche Gegenprobe je leerer Erstmeinung auf dem vorab belegten Barbestand.
use super::*;
use depot_journal::konto::papier_valuta;
use depot_regelwerk::Richtung;

fn spielraum(stand: &Stand, fenster: &Fenster<'_, '_>, topf: TopfId, ziel: &Ziel) -> Option<Cent> {
    let tag = fenster.tag;
    let gestern = (1..=10)
        .filter_map(|n| tag.plus_tage(i64::from(n).checked_neg()?))
        .find(|t| depot_kern::liste::handelstag(*t))?;
    let depot = stand.schlussbeleg(gestern)?.toepfe.get(&topf)?;
    let grenzen = &fenster.markt.g;
    if depot.stueck(&ziel.isin) > 0 || depot.positionen().len() >= grenzen.max_werte() {
        return None;
    }
    let mut bar = depot.bargeld();
    // Noch nicht gutgeschriebene Erlöse und alte Kaufbindungen nicht ein zweites Mal verwenden.
    for a in stand.auftraege().iter().filter(|a| a.beleg.topf == topf) {
        if a.beleg.richtung == Richtung::Verkauf {
            for f in &a.ausfuehrungen {
                let t = f.kurszeit?.frankfurt_tag()?;
                if t <= gestern && papier_valuta(t)? > tag {
                    bar = bar.checked_sub(f.kurs.mal_stueck(f.stueck)?.checked_sub(f.gebuehr)?)?;
                }
            }
        } else if a
            .versand
            .is_some_and(|t| t.frankfurt_tag().is_some_and(|d| d <= tag))
            && a.frist
                .and_then(Zeitpunkt::frankfurt_tag)
                .is_none_or(|d| d >= tag)
        {
            bar = bar.checked_sub(kaufpreis(grenzen, a.beleg.limit, a.beleg.stueck)?)?;
        }
    }
    Some(bar.max(Cent::NULL))
}

pub(super) fn bericht(
    stand: &Stand,
    fenster: &Fenster<'_, '_>,
    auswahl: &Auswahl,
    text: &mut String,
) {
    let Some(ziel) = auswahl
        .varianten
        .get("Ein Platz")
        .and_then(|p| p.ziele.first())
    else {
        return;
    };
    for (name, topf) in [("Dachs", TopfId::A), ("Maus", TopfId::B)] {
        if !auswahl
            .varianten
            .get(name)
            .is_some_and(|p| p.ziele.is_empty())
        {
            continue;
        }
        let _ = write!(
            text,
            "- P4 · {name} · kein Ziel im Profil · {} · ",
            ziel.isin
        );
        let Some(bar) = spielraum(stand, fenster, topf, ziel) else {
            text.push_str("Vorbestand, Plätze oder Bindungen unklar.\n");
            continue;
        };
        let _ = write!(text, "Bargeld nach Abzügen {} Cent · ", bar.0);
        if bar < fenster.markt.g.min_order() {
            text.push_str("kein Spielraum.\n");
            continue;
        }
        let modell = Fenster {
            budget: bar,
            ..*fenster
        };
        let Some(e) = modell.rechne(std::slice::from_ref(ziel), 0, Cent::NULL) else {
            text.push_str("Vergleich offen.\n");
            continue;
        };
        if e.anzahl == 0 {
            text.push_str(if e.limit > 0 {
                "Limit verfehlt.\n"
            } else {
                "Einsatz zu klein.\n"
            });
            continue;
        }
        let konflikt = stand.auftraege().iter().find(|a| {
            a.beleg.topf == topf
                && a.beleg.richtung == Richtung::Kauf
                && a.versand
                    .and_then(Zeitpunkt::frankfurt_tag)
                    .is_some_and(|t| t > fenster.tag && t <= fenster.ende)
        });
        let _ = write!(text, "Modell isoliert {:+} Cent gegen Bar", e.netto);
        if let Some(a) = konflikt {
            let _ = write!(text, " · Übertrag offen wegen Folgekauf #{}", a.beleg.nr);
        }
        text.push('\n');
    }
}
