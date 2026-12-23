//! Beobachtung des internen Papierdepots über den Wechsel der Vergleichsreihen hinweg.
use super::{ki_kosten::netto, prozent};
use depot_journal::{Art, Stand, ki_einstellungen::KiKontobereich};
use depot_kern::{Boerse, Cent, Datum, Zeitpunkt};
use depot_lage::{datum_text, depotverlauf::depotverlauf};

const TITEL: &str = "Papierdepot gegen EUNL seit Start der Messung v2";
const FEHLER: &str = "Kosten nicht berechenbar.";

pub(crate) fn zeile(
    stand: &Stand,
    zeilen: &[(Art, String)],
    archiv: Result<&str, &'static str>,
    jetzt: Zeitpunkt,
    ende: Option<Datum>,
) -> String {
    let fenster = fenster(archiv, jetzt, ende);
    let ergebnis = fenster.and_then(|(von, bis)| rechne(stand, zeilen, von, bis));
    match ergebnis {
        Ok(text) => format!("{TITEL} · {text}"),
        Err(_)
            if let Ok((von, bis)) = fenster
                && let Some(tag) = fehlender_abschluss(stand, von, bis) =>
        {
            format!("{TITEL} · offen · Abschluss vom {} fehlt.", datum_text(tag))
        }
        Err(e) => format!(
            "{TITEL} · offen · {}",
            e.trim().trim_start_matches("Nettovorsprung offen. ")
        ),
    }
}

fn fehlender_abschluss(stand: &Stand, mut tag: Datum, bis: Datum) -> Option<Datum> {
    while tag <= bis {
        if depot_kern::liste::handelstag(tag) && stand.schlussbeleg(tag).is_none() {
            return Some(tag);
        }
        tag = tag.plus_tage(1)?;
    }
    None
}

fn fenster(
    archiv: Result<&str, &'static str>,
    jetzt: Zeitpunkt,
    ende: Option<Datum>,
) -> Result<(Datum, Datum), &'static str> {
    // Erste reproduzierte Datenzeile, nie ein bloß angekündigter Start im Kopf.
    let von = archiv?
        .lines()
        .nth(2)
        .and_then(|s| s.split_once('\t'))
        .and_then(|(tag, _)| Datum::lies(tag))
        .ok_or("Erster belegter Abschluss der Messung v2 fehlt.")?;
    let heute = jetzt.frankfurt_tag().ok_or("Stichtag fehlt.")?;
    let grenze = ende.map_or(heute, |tag| tag.min(heute));
    let bis = if Boerse::Xetra.handelstag(grenze)
        && Boerse::Xetra
            .schluss(grenze)
            .is_some_and(|schluss| schluss <= jetzt)
    {
        grenze
    } else {
        Boerse::Xetra
            .bezugstag(grenze)
            .ok_or("Xetra-Stichtag fehlt.")?
    };
    if bis <= von {
        return Err("Zweiter Xetra-Abschluss fehlt.");
    }
    Ok((von, bis))
}

fn eckwerte(
    punkte: impl Iterator<Item = (Datum, Option<Cent>, bool)>,
    von: Datum,
    bis: Datum,
) -> Result<(Cent, Cent, u64), &'static str> {
    let (mut start, mut ende, mut tage) = (None, None, 0_u64);
    for (tag, wert, ersatz) in punkte {
        if tag == von || tag == bis {
            if ersatz {
                return Err("Ersatzkurs am Anfang oder Ende.");
            }
            if tag == von {
                start = wert;
            } else {
                ende = wert;
            }
        }
        if tag > von && tag <= bis && Boerse::Xetra.handelstag(tag) {
            tage = tage.checked_add(1).ok_or(FEHLER)?;
        }
    }
    Ok((
        start.ok_or("Startwert fehlt.")?,
        ende.ok_or("Letzter Xetra-Abschluss fehlt.")?,
        tage,
    ))
}

fn rechne(
    stand: &Stand,
    zeilen: &[(Art, String)],
    von: Datum,
    bis: Datum,
) -> Result<String, &'static str> {
    let liste = depot_kern::liste::beobachtungsliste().map_err(|_| "Beobachtungsliste fehlt.")?;
    let punkte = depotverlauf(stand, &liste);
    let (start, ende, tage) = eckwerte(
        punkte
            .iter()
            .map(|p| (p.tag, p.gesamt, !p.ersatz.is_empty())),
        von,
        bis,
    )?;
    let kosten = stand
        .ki()
        .kosten_im_bereich(zeilen, von, bis, Some(KiKontobereich::Papier))
        .ok_or("KI-Kosten nicht vollständig belegt.")?;
    if kosten.kapitalwechsel {
        return Err("Kapital im Zeitraum geändert.");
    }
    if kosten.offen_reserviert != Cent::NULL {
        return Err("KI-Abrechnung steht aus.");
    }
    let ki = kosten.abgerechnet;
    let (geld, bp, _) = netto::vergleich(stand, [(von, start), (bis, ende)], ki)?;
    let order = gebuehren(zeilen, von, bis).ok_or("Ordergebühren nicht vollständig belegt.")?;
    let quote = |betrag| jahresquote(betrag, start, tage).ok_or(FEHLER);
    Ok(format!(
        "{} bis {} · Start {start} · Nettoabstand {geld} ({}) · Ordergebühren {order} ({} p.a.) · KI-Kosten {ki} ({} p.a.) · Mit Anfangsbestand, abweichender Investitionsquote und freieren Papierregeln. Nur zur Beobachtung.",
        datum_text(von),
        datum_text(bis),
        prozent(Some(bp)),
        quote(order)?,
        quote(ki)?
    ))
}

// Die geprüften Journalzeilen zwischen denselben beiden Abschlüssen wie bei den
// KI-Kosten zählen. Der Kurszeitpunkt kann vor der Buchung liegen. Gebühren sind
// im Depotwert schon enthalten, hier werden sie nur getrennt ausgewiesen.
fn gebuehren(zeilen: &[(Art, String)], von: Datum, bis: Datum) -> Option<Cent> {
    let mut summe = Cent::NULL;
    let mut aktiv = false;
    for (art, text) in zeilen {
        if *art == Art::Abschluss {
            let tag = Datum::lies(text.split_once(';')?.0)?;
            if tag == bis {
                return aktiv.then_some(summe);
            }
            aktiv |= tag == von;
        } else if aktiv && matches!(art, Art::Zustand | Art::Stopp) {
            let mut teile = text.split(';');
            if *art == Art::Stopp {
                teile.nth(2)?;
            }
            if teile.nth(1)? == "ausfuehrung" {
                let gebuehr = Cent(teile.nth(2)?.parse().ok()?);
                if gebuehr < Cent::NULL {
                    return None;
                }
                summe = summe.checked_add(gebuehr)?;
            }
        }
    }
    None
}

fn jahresquote(kosten: Cent, start: Cent, tage: u64) -> Option<String> {
    let nenner = u128::try_from(start.0)
        .ok()?
        .checked_mul(u128::from(tage))?;
    let zaehler = u128::try_from(kosten.0).ok()?.checked_mul(2_500_000)?;
    let bp = zaehler
        .checked_add(nenner.checked_sub(1)?)?
        .checked_div(nenner)?;
    Some(prozent(Some(i64::try_from(bp).ok()?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_die_beiden_eckwerte_brauchen_echte_kurse() -> Result<(), String> {
        let von = Datum::lies("2026-12-18").ok_or("Tag")?;
        let mo = Datum::lies("2026-12-21").ok_or("Tag")?;
        let di = Datum::lies("2026-12-22").ok_or("Tag")?;
        let bis = Datum::lies("2026-12-23").ok_or("Tag")?;
        let punkte = [
            (von, Some(Cent(100)), false),
            (mo, Some(Cent(90)), true),
            (di, None, false),
            (bis, Some(Cent(110)), false),
        ];
        let werte = |a, b| eckwerte(punkte.into_iter(), a, b);
        assert_eq!(werte(von, bis), Ok((Cent(100), Cent(110), 3)));
        for (a, b) in [(von, mo), (von, di), (mo, bis), (di, bis)] {
            assert!(werte(a, b).is_err());
        }
        Ok(())
    }

    #[test]
    fn abschlussgrenzen_und_stoppmeldung() -> Result<(), String> {
        let von = Datum::lies("2026-12-18").ok_or("Tag")?;
        let bis = Datum::lies("2026-12-21").ok_or("Tag")?;
        let kauf = (Art::Zustand, "1;ausfuehrung;1;10000;150".to_string());
        let mut zeilen = vec![
            kauf.clone(),
            (Art::Abschluss, format!("{von};1000000;beleg")),
            (Art::Zustand, "2;angenommen".into()),
            kauf.clone(),
            (Art::Stopp, "A;Wert;9000;2;ausfuehrung;2;10000;175".into()),
        ];
        assert_eq!(gebuehren(&zeilen, von, bis), None);
        zeilen.push((Art::Abschluss, format!("{bis};1000000;beleg")));
        zeilen.push(kauf);
        assert_eq!(gebuehren(&zeilen, von, bis), Some(Cent(325)));
        Ok(())
    }

    #[test]
    fn kosten_je_startwert_und_verstrichenen_xetra_tagen() {
        let quote = |cent, tage| jahresquote(Cent(cent), Cent(1_000_000), tage);
        assert_eq!(quote(150, 1).as_deref(), Some("3,75 %"));
        assert_eq!(quote(1, 2).as_deref(), Some("0,02 %"));
        assert_eq!(quote(0, 0), None);
        assert_eq!(jahresquote(Cent(1), Cent::NULL, 2), None);
    }

    #[test]
    fn kein_ersatzstart_und_kein_blick_in_die_zukunft() -> Result<(), String> {
        let von = Datum::lies("2026-12-18").ok_or("Tag")?;
        let bis = Datum::lies("2026-12-21").ok_or("Tag")?;
        let heute = Datum::lies("2026-12-22").ok_or("Tag")?;
        let jetzt = Zeitpunkt::frankfurt(heute, 9, 0, 0).ok_or("Zeit")?;
        let archiv = Ok("Kopf\nSpalten\n2026-12-18\tWerte\n");
        assert_eq!(fenster(archiv, jetzt, None), Ok((von, bis)));
        assert!(fenster(archiv, jetzt, Some(von)).is_err());
        assert!(fenster(Ok("Kopf\nSpalten\n"), jetzt, None).is_err());
        assert!(fenster(Err("Bruch"), jetzt, None).is_err());
        Ok(())
    }
}
