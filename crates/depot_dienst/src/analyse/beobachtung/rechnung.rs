//! Xetra-Tageswerte im Schatten. Keine Rückrechnung aus einer anderen Strategie.
use super::{Abschluss, Cent, Datum, Stand, Verfahren};
use depot_journal::ki_einstellungen::KiKontobereich;
use std::collections::BTreeSet;

pub(super) fn papierkosten(stand: &Stand, nach: Datum, tag: Datum) -> Option<Cent> {
    let kasse = stand.ki();
    let mut kosten = Cent::NULL;
    for (nr, b) in kasse.buchungen().iter().enumerate() {
        if b.datum > nach && b.datum <= tag && kasse.buchungsbereich(nr)? == KiKontobereich::Papier
        {
            // Abgerechnet: Istbetrag. Sonst bleibt der reservierte Höchstbetrag stehen.
            kosten = kosten.checked_add(b.reserviert)?;
        }
    }
    Some(kosten)
}

fn betrag(text: &str) -> Option<Cent> {
    let wert = Cent(text.parse().ok()?);
    (wert >= Cent::NULL).then_some(wert)
}

fn arm(vorher: Cent, ki: Cent, text: &str) -> Option<Cent> {
    let felder: Vec<_> = text.split(':').collect();
    let [
        bestand,
        ausgefuehrt,
        spread,
        gebuehr,
        weitere,
        zusatz_ki,
        verpasst,
        entgangen,
    ] = felder.as_slice()
    else {
        return None;
    };
    // Die entgangene Rendite ist nur ein Beleg. Eine ausgebliebene Füllung lässt
    // das Geld auf diesem Arm liegen. Nur der gefüllte Arm trägt die Kursbewegung.
    let anzahl = verpasst.parse::<u32>().ok()?;
    let differenz = entgangen.parse::<i64>().ok()?;
    if anzahl == 0 && differenz != 0 {
        return None;
    }
    let mut wert = vorher
        .checked_add(Cent(bestand.parse().ok()?))?
        .checked_add(Cent(ausgefuehrt.parse().ok()?))?
        .checked_sub(ki)?;
    for feld in [spread, gebuehr, weitere, zusatz_ki] {
        wert = wert.checked_sub(betrag(feld)?)?;
    }
    (wert > Cent::NULL).then_some(wert)
}

pub(super) fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}

pub(super) fn abschluss(
    tag: Datum,
    art: Verfahren,
    vorher: (Cent, Cent),
    ki: Cent,
    daten: &str,
    faelle: &mut BTreeSet<String>,
) -> Option<Abschluss> {
    let felder: Vec<_> = daten.split_ascii_whitespace().collect();
    let [quelle, ids, rang, alt, neu] = felder.as_slice() else {
        return None;
    };
    if !hash(quelle) {
        return None;
    }
    let mut zahl = 0_u32;
    if *ids != "-" {
        for id in ids.split(',') {
            if !hash(id) || !faelle.insert(id.to_owned()) {
                return None;
            }
            zahl = zahl.checked_add(1)?;
        }
    }
    let rang = match (art, zahl, *rang) {
        (Verfahren::Quellen, 0, "-") => None,
        (Verfahren::Quellen, 1.., paar) => {
            let (a, b) = paar.split_once(':')?;
            let werte = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
            if werte.0 > 1_000_000 || werte.1 > 1_000_000 {
                return None;
            }
            Some(werte)
        }
        (Verfahren::Quellen, _, _) => return None,
        (_, _, "-") => None,
        _ => return None,
    };
    Some(Abschluss {
        tag,
        alt: arm(vorher.0, ki, alt)?,
        neu: arm(vorher.1, ki, neu)?,
        faelle: zahl,
        rang,
    })
}
