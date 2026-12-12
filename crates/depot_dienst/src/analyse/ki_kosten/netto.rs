//! Vergleich zum Schlusswert. Keine fiktive Veräußerung auf einer der beiden Seiten.
use super::{Cent, Datum, Stand, geld, prozent};
use depot_kern::{Boerse, Grenzen, Preis, Rundung, Zeitpunkt, messlatte::ibkr::LANGFRIST};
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
    let frei = start.checked_sub(LANGFRIST.ordergebuehr_max)?;
    let preis = Grenzen::standard().papierkurs(Boerse::Xetra, kauf, Rundung::Auf)?;
    let stueck = Preis::aus_cent(preis)?.stueck_fuer(Preis::aus_cent(frei)?)?;
    if stueck == 0 {
        return None;
    }
    frei.checked_sub(preis.mal_stueck(stueck)?)?
        .checked_add(ende.mal_stueck(stueck, Rundung::Ab)?)
}

fn differenz(start: Cent, ende: Cent, ki: Cent, etf: Cent) -> Option<(Cent, i64)> {
    if ki < Cent::NULL || start <= Cent::NULL {
        return None;
    }
    let vorsprung = ende.checked_sub(ki)?.checked_sub(etf)?;
    Some((vorsprung, rendite_bp(start, start.checked_add(vorsprung)?)?))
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
    let Some(basis) = stand.schlussbeleg(von) else {
        text.push_str("Nettovorsprung offen. Anfangsabschluss fehlt.\n");
        return;
    };
    if stand
        .tagesschluesse()
        .iter()
        .any(|(tag, toepfe)| *tag > von && *tag <= bis && !toepfe.keys().eq(basis.toepfe.keys()))
    {
        text.push_str("Nettovorsprung offen. Die Zusammensetzung der Töpfe hat sich geändert.\n");
        return;
    }
    let Some(etf) = kurs(stand, von)
        .zip(kurs(stand, bis))
        .and_then(|(a, b)| halten(start, a, b))
    else {
        text.push_str("Nettovorsprung offen. Für den Vergleich fehlen belegte EUNL-Schlusskurse oder das Startgeld reicht nicht für ein Stück.\n");
        return;
    };
    let Some((euro, bp)) = differenz(start, ende, ki, etf) else {
        text.push_str("Nettovorsprung nicht berechenbar.\n");
        return;
    };
    let _ = writeln!(
        text,
        "**Nettovorsprung nach gebuchten Kosten gegenüber EUNL · {} ({} des Startwerts)**\n\nGleicher Startwert {}. Papierdepot nach KI-Kosten {}. EUNL mit Restbargeld {}. Beide Seiten zum Schlusskurs vor Steuern, ohne fiktiven Verkauf. Im Papierdepot stecken bereits die gebuchten Handelskosten. EUNL berücksichtigt beim Einstieg den Modellspread und die IBKR-Höchstgebühr. Diese Rechnung setzt unverändertes Anlagekapital voraus.",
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
    fn gleicher_schlusskurs_zieht_nur_den_einstieg_ab() -> Result<(), String> {
        let preis = Preis::aus_cent(Cent(12_000)).ok_or("Kurs")?;
        assert_eq!(halten(Cent(100_000), preis, preis), Some(Cent(99_734)));
        assert_eq!(halten(Cent(200_000), preis, preis), Some(Cent(199_686)));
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
