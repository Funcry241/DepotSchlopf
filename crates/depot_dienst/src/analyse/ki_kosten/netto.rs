//! Vergleich zum Schlusswert. Keine fiktive Veräußerung auf einer der beiden Seiten.
use super::{Cent, Datum, Stand, geld, prozent};
use depot_kern::{Boerse, Preis, Rundung, Zeitpunkt, messlatte::ibkr::LANGFRIST};
use depot_lage::vergleich::rendite_bp;
use std::fmt::Write as _;

fn kurs(stand: &Stand, tag: Datum) -> Option<Preis> {
    let ende = Zeitpunkt::frankfurt(tag, 23, 59, 59)?;
    let schluss = Boerse::Xetra.schluss(tag)?;
    stand
        .schlussbeleg(tag)?
        .kurse
        .iter()
        .rev()
        .find(|k| {
            k.isin().als_str() == LANGFRIST.etf_isin
                && depot_lage::handelsvergleich::ist_quellen_schlusskurs(k)
                && k.kurs().handelstag() == tag
                && k.abruf() >= schluss
                && k.abruf() <= ende
        })
        .map(|k| k.kurs().preis())
}

fn halten(start: Cent, kauf: Preis, ende: Preis) -> Option<Cent> {
    let stueck = kauf.stueck_fuer(Preis::aus_cent(start)?)?;
    if stueck == 0 {
        return None;
    }
    start
        .checked_sub(kauf.mal_stueck(stueck, Rundung::Ab)?)?
        .checked_add(ende.mal_stueck(stueck, Rundung::Ab)?)
}

fn differenz(start: Cent, ende: Cent, ki: Cent, etf: Cent) -> Option<(Cent, i64)> {
    if ki < Cent::NULL || start <= Cent::NULL {
        return None;
    }
    let vorsprung = ende.checked_sub(ki)?.checked_sub(etf)?;
    Some((vorsprung, rendite_bp(start, start.checked_add(vorsprung)?)?))
}

/// Eine gemeinsame Rechnung für Bericht und Instrument. Die Ordergebühren sind
/// bereits in den beiden Depotwerten enthalten.
pub(in crate::analyse) fn vergleich(
    stand: &Stand,
    fenster: [(Datum, Cent); 2],
    ki: Cent,
) -> Result<(Cent, i64, Cent), &'static str> {
    let [(von, start), (bis, ende)] = fenster;
    if von >= bis {
        return Err("Zwei verschiedene Abschlüsse fehlen.");
    }
    let Some(basis) = stand.schlussbeleg(von) else {
        return Err("Nettovorsprung offen. Anfangsabschluss fehlt.\n");
    };
    let mut tag = von;
    while tag < bis {
        let Some(folge) = tag.plus_tage(1) else {
            return Err("Der Handelstag fehlt.");
        };
        tag = folge;
        if depot_kern::liste::handelstag(tag) && stand.schlussbeleg(tag).is_none() {
            return Err("Nettovorsprung offen. Die Abschlussreihe ist lückenhaft.\n");
        }
    }
    if stand
        .tagesschluesse()
        .iter()
        .any(|(tag, toepfe)| *tag > von && *tag <= bis && !toepfe.keys().eq(basis.toepfe.keys()))
    {
        return Err("Nettovorsprung offen. Die Zusammensetzung der Töpfe hat sich geändert.\n");
    }
    let kauf =
        kurs(stand, von).ok_or("Nettovorsprung offen. Der EUNL-Schlusskurs zum Start fehlt.\n")?;
    let schluss =
        kurs(stand, bis).ok_or("Nettovorsprung offen. Der letzte EUNL-Schlusskurs fehlt.\n")?;
    let etf = halten(start, kauf, schluss).ok_or(
        "Nettovorsprung offen. Ein ganzer ETF-Anteil ist mit dem Startwert nicht berechenbar.\n",
    )?;
    let Some((euro, bp)) = differenz(start, ende, ki, etf) else {
        return Err("Nettovorsprung nicht berechenbar.\n");
    };
    Ok((euro, bp, etf))
}

pub(super) fn bericht(
    text: &mut String,
    stand: &Stand,
    fenster: [(Datum, Cent); 2],
    ki: Cent,
    reserviert: Cent,
) {
    let [(von, start), (bis, ende)] = fenster;
    let _ = writeln!(text, "\n### Papierdepot gegen EUNL · {von} bis {bis}\n");
    if reserviert != Cent::NULL {
        let _ = writeln!(
            text,
            "Nettovorsprung offen. Noch reservierte KI-Kosten bis {}.",
            geld(Some(reserviert))
        );
        return;
    }
    let (euro, bp, etf) = match vergleich(stand, fenster, ki) {
        Ok(werte) => werte,
        Err(grund) => {
            text.push_str(grund);
            return;
        }
    };
    let _ = writeln!(
        text,
        "**Nettovorsprung nach gebuchten Kosten gegenüber EUNL · {} ({} des Startwerts)**\n\nGleicher Startwert {}. Papierdepot nach KI-Kosten {}. EUNL mit Restbargeld {}. Beide Seiten zum Schlusskurs vor Steuern, ohne fiktiven Verkauf. Im Papierdepot stecken bereits die gebuchten Handelskosten. Beide Bestände starten zum Schlusskurs ohne fiktive Einstiegskosten.",
        geld(Some(euro)),
        prozent(Some(bp)),
        geld(Some(start)),
        geld(ende.checked_sub(ki)),
        geld(Some(etf))
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gleicher_schlusskurs_erhaelt_das_startgeld() -> Result<(), String> {
        let preis = Preis::aus_cent(Cent(12_000)).ok_or("Kurs")?;
        assert_eq!(halten(Cent(100_000), preis, preis), Some(Cent(100_000)));
        assert_eq!(halten(Cent(200_000), preis, preis), Some(Cent(200_000)));
        assert_eq!(halten(Cent(10_000), preis, preis), None);
        Ok(())
    }
    #[test]
    fn ki_kosten_koennen_einen_vorsprung_aufzehren() {
        let rechne = |ki| differenz(Cent(100_000), Cent(101_000), Cent(ki), Cent(100_500));
        assert_eq!(rechne(0), Some((Cent(500), 50)));
        assert_eq!(rechne(500), Some((Cent(0), 0)));
        assert_eq!(rechne(600), Some((Cent(-100), -10)));
        assert_eq!(rechne(-1), None);
    }
}
