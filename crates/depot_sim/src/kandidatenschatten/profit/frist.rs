//! P3. Isolierter Vergleich. Nie einen zeitgleichen Folgekauf doppelt finanzieren.
use super::*;
use depot_journal::konto::papier_valuta;
use depot_regelwerk::{Anlass, Richtung};

struct Los {
    tag: Datum,
    stueck: u64,
    stopp: Option<Cent>,
    einsatz: Cent,
}

fn spaeter(
    marktstand: &Markt<'_>,
    isin: &Isin,
    tag: Datum,
    los: &Los,
    netto: Cent,
) -> Option<(Datum, Cent, Cent)> {
    let boerse = boerse_von(isin)?;
    let mut vor = tag;
    let mut tief = Cent::NULL;
    for abstand in 1..=5 {
        let datum = zieltag(isin, tag, abstand)?;
        if marktstand.kapitalwechsel(isin, los.tag, datum).is_some()
            || boerse.schluss(datum)? > marktstand.jetzt
        {
            return None;
        }
        let referenz = marktstand.kurs(isin, vor)?;
        let geld = marktstand
            .g
            .papierkurs(boerse, marktstand.kurs(isin, datum)?, Rundung::Ab)?;
        let delta = erloes(&marktstand.g, geld, los.stueck)?.checked_sub(netto)?;
        tief = tief.min(delta);
        if abstand == 5 || referenz <= Preis::aus_cent(los.stopp?)? {
            let limit = referenz.mal_bp(
                10_000_i64.checked_sub(marktstand.g.limit_abstand_bp())?,
                Rundung::Ab,
            )?;
            if geld < limit {
                return None;
            }
            return Some((datum, delta, tief));
        }
        vor = datum;
    }
    None
}

fn vergleich(
    stand: &Stand,
    marktstand: &Markt<'_>,
    beleg: &depot_journal::AuftragsBeleg,
    tag: Datum,
    los: &Los,
    netto: Cent,
) -> Option<String> {
    let (ab, delta, tief) = spaeter(marktstand, &beleg.isin, tag, los, netto)?;
    let frei = papier_valuta(ab)?;
    let ende = zieltag(&beleg.isin, tag, 20)?;
    let konflikt = stand.auftraege().iter().find(|auswahl| {
        auswahl.beleg.topf == beleg.topf
            && auswahl.beleg.richtung == Richtung::Kauf
            && (auswahl.beleg.nach.contains(&beleg.nr)
                || auswahl
                    .versand
                    .and_then(Zeitpunkt::frankfurt_tag)
                    .is_some_and(|datum| datum >= tag && datum < frei)
                || auswahl.ausfuehrungen.iter().any(|fuellung| {
                    fuellung
                        .kurszeit
                        .and_then(Zeitpunkt::frankfurt_tag)
                        .is_some_and(|datum| datum >= tag && datum < frei)
                }))
    });
    let status = if let Some(auswahl) = konflikt {
        format!("offen · mögliche Kapitalbindung bei #{}", auswahl.beleg.nr)
    } else if boerse_von(&beleg.isin)?.schluss(ende)? > marktstand.jetzt {
        "offen · Frist läuft".into()
    } else {
        format!("{:+} Cent gegen sofortigen Verkauf bei Barhaltung", delta.0)
    };
    let folge = super::folge::probe(
        stand,
        marktstand,
        beleg,
        (tag, netto),
        (ab, netto.checked_add(delta)?),
        ende,
    )
    .unwrap_or_else(|| "Folgekaufprobe offen".into());
    Some(format!(
        "Verkauf {ab} · frei {frei} · Tief {:+} · 5T {:+} Cent · 20T {status} · {folge}",
        tief.0, delta.0
    ))
}

pub(super) fn bericht(
    stand: &Stand,
    marktstand: &Markt<'_>,
    von: Datum,
    bis: Datum,
    text: &mut String,
) {
    text.push_str("\n### P3 · Frist fünf Börsentage verlängern\n\nJe Verkauf in Cent. Netto nach Gebühren. Nur eindeutige Einzelkäufe mit vollständigem Verkauf. Schutzstopp zum nächsten Schluss, bei Limitlücke offen. 20T ist der Haupttermin. Folgekäufe bis Valuta sperren das Urteil.\n\n");
    let mut lose = BTreeMap::new();
    let mut zahl = 0usize;
    let mut gesehen = std::collections::BTreeSet::new();
    for (beleg, fuellung) in stand.ausfuehrungsfolge() {
        let Some(a) = stand.auftrag(beleg.nr) else {
            continue;
        };
        let key = (beleg.topf, &beleg.isin);
        if !gesehen.insert(beleg.nr) {
            continue;
        }
        let Some((tag, gleich)) = super::super::fallbuch::datum(a) else {
            lose.insert(key, None);
            continue;
        };
        if tag > bis {
            continue;
        }
        let wert = super::super::fallbuch::ausgefuehrt(a, tag).filter(|_| {
            gleich
                && !a.zustand.offen()
                && a.ausfuehrungen
                    .iter()
                    .all(|f| f.kurszeit.is_some_and(|t| t <= marktstand.jetzt))
        });
        if beleg.richtung == Richtung::Kauf {
            let stopp = beleg
                .stopp_bp
                .filter(|_| a.ausfuehrungen.iter().all(|f| f.kurs == fuellung.kurs))
                .and_then(|bp| fuellung.kurs.anteil_bp_auf(10_000_i64.checked_sub(bp)?));
            let los = wert.map(|v| Los {
                tag,
                stueck: v.stueck,
                stopp,
                einsatz: v.netto,
            });
            lose.entry(key)
                .and_modify(|lauf| *lauf = None)
                .or_insert(los);
            continue;
        }
        let los = lose.remove(&key).flatten().filter(|lauf| {
            wert.as_ref().is_some_and(|v| lauf.stueck == v.stueck)
                && tag >= lauf.tag
                && marktstand
                    .kapitalwechsel(&beleg.isin, lauf.tag, tag)
                    .is_none()
        });
        if los.is_none() {
            lose.insert(key, None);
        }
        if tag < von {
            continue;
        }
        zahl = zahl.saturating_add(1);
        let _ = write!(
            text,
            "- {tag} #{} {} {:?} · ",
            beleg.nr, beleg.isin, beleg.anlass
        );
        if let Some((lauf, netto)) = los.zip(wert.map(|v| v.netto)) {
            let _ = write!(
                text,
                "realisiert {:+} Cent",
                netto.0.saturating_sub(lauf.einsatz.0)
            );
            let v = super::super::verkauf::Verkauf {
                tag,
                isin: beleg.isin.clone(),
                stueck: lauf.stueck,
                netto,
            };
            for abstand in [5, 20, 60] {
                let werte = match super::super::verkauf::fenster(marktstand, &v, abstand) {
                    Some(super::super::verkauf::Fenster::Fertig { bar, .. }) => {
                        format!("{:+}", bar.0)
                    }
                    _ => "offen".into(),
                };
                let _ = write!(text, " · Bar gegen Halten {abstand}T {werte}");
            }
            if beleg.anlass == Anlass::FristOhneBegruendung {
                let probe = vergleich(stand, marktstand, beleg, tag, &lauf, netto)
                    .unwrap_or_else(|| "offen · Stopp, Kurs, Frist oder Limit".into());
                let _ = write!(text, " · Fristprobe {probe}");
            }
        } else {
            text.push_str("offen · Einstand oder Stückzahl nicht eindeutig");
        }
        text.push('\n');
    }
    if zahl == 0 {
        text.push_str("Kein belegter Verkauf im Zeitraum.\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopp_am_naechsten_schluss_und_limitluecke() -> Result<(), String> {
        let (isin, tag, start, ende, jetzt) = super::super::tests::basis()?;
        let stand = Stand::default();
        let mut m = markt(&stand, ende, jetzt);
        super::super::tests::fuelle(
            &mut m,
            &isin,
            tag,
            [10_000, 9_500, 9_510, 9_800, 10_100, 11_000].into_iter(),
        )?;
        let mut los = Los {
            tag,
            stueck: 10,
            stopp: Some(Cent(9_600)),
            einsatz: Cent(100_000),
        };
        let probe =
            |markt: &Markt<'_>, position: &Los| spaeter(markt, &isin, tag, position, Cent(99_800));
        let (verkauf, delta, tief) = probe(&m, &los).ok_or("Stopp")?;
        assert_eq!(Some(verkauf), zieltag(&isin, start, 1));
        assert_eq!(delta, Cent(-4_900));
        assert_eq!(tief, Cent(-5_000));
        los.stopp = Some(Cent(9_000));
        assert_eq!(probe(&m, &los).map(|p| p.0), zieltag(&isin, tag, 5));
        los.stopp = None;
        assert!(probe(&m, &los).is_none());
        los.stopp = Some(Cent(9_600));
        super::super::tests::fuelle(&mut m, &isin, verkauf, std::iter::once(8_500))?;
        assert!(probe(&m, &los).is_none());
        Ok(())
    }
}
