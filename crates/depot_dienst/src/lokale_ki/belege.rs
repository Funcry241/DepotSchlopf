use std::collections::{BTreeMap, BTreeSet};

use depot_journal::Stand;
use depot_kern::json::{self, Json, zitiere};
use depot_kern::{Datum, Zeitpunkt, abdruck::sha256_hex};
use depot_lage::kandidatenschatten::{Auswahl, Thesenstand, kaufthesen_auswertung, positionen};

#[derive(Clone, Debug)]
pub(super) struct Beleg {
    pub id: String,
    pub tag: Datum,
    pub text: String,
    pub neuigkeit: Option<&'static str>,
}

pub(super) struct Ergebnis {
    pub bericht: String,
    pub merkmale: String,
}

fn beleg(tag: Datum, text: String, neuigkeit: Option<&'static str>) -> Beleg {
    let id = sha256_hex(format!("{tag}|{text}|{neuigkeit:?}").as_bytes());
    Beleg {
        id,
        tag,
        text,
        neuigkeit,
    }
}

fn belegte_nachrichten(stand: &Stand, jetzt: Zeitpunkt) -> Vec<Beleg> {
    let mut zuvor = BTreeMap::new();
    let mut aus = Vec::new();
    for n in stand
        .nachrichten()
        .iter()
        .filter(|n| n.abruf() <= jetzt && n.zeit() <= jetzt)
    {
        if !matches!(
            n.quelle(),
            "tagesschau" | "bbc-world" | "finanznachrichten-adhoc"
        ) {
            continue;
        }
        let Some(tag) = n.abruf().frankfurt_tag() else {
            continue;
        };
        let (titel, kennung) = n
            .text()
            .rsplit_once(" | ")
            .filter(|(_, l)| l.starts_with("https://"))
            .map_or((n.text(), None), |(titel, link)| (titel, Some(link)));
        let sauber = depot_kern::geheimnis::maskiere(titel);
        let titel = sauber
            .split_whitespace()
            .filter(|wort| !wort.contains("://"))
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(240)
            .collect::<String>();
        if titel.trim().is_empty() {
            continue;
        }
        // Ein neuer Zeitstempel allein liefert dem Modell keinen neuen Text.
        // Nur direkt aufeinanderfolgende Fassungen derselben Quelle und URL
        // zusammenfassen. A → B → A bleibt eine erneute Änderung.
        let stand = if let Some(link) = kennung {
            match zuvor.insert((n.quelle(), link), (tag, titel.clone())) {
                Some((alt_tag, alt)) if alt == titel && alt_tag == tag => continue,
                Some((_, alt)) if alt == titel => "wiederholt",
                Some(_) => "Wortlaut geändert",
                None => "erste belegte Fassung",
            }
        } else {
            "offen"
        };
        aus.push(beleg(
            tag,
            format!("{} · {} · {titel}", n.quelle(), n.zeit()),
            Some(stand),
        ));
    }
    aus
}

fn kaufstand(stand: Thesenstand) -> String {
    match stand {
        Thesenstand::PrognoseFehlt => "Prognose fehlt".into(),
        Thesenstand::Offen(_) => "offen".into(),
        Thesenstand::NichtBewertbar => "offen wegen Datenlücke".into(),
        Thesenstand::LimitVerfehlt => "Limit im Modell verfehlt".into(),
        Thesenstand::Bewertet {
            netto_gegen_nichtkauf_bp,
            netto_gegen_eunl_bp,
            ..
        } => format!(
            "{netto_gegen_nichtkauf_bp} bp gegenüber Nichtkauf, {netto_gegen_eunl_bp} bp gegenüber EUNL"
        ),
    }
}

fn positionsstand(stand: positionen::Positionsstand) -> String {
    match stand {
        positionen::Positionsstand::Bewertet { vorteil_bp, .. } => {
            format!("{vorteil_bp} bp Vorteil für die vorgeschlagene Variante")
        }
        positionen::Positionsstand::Offen(_) => "offen".into(),
        positionen::Positionsstand::NichtBewertbar => "offen wegen Datenlücke".into(),
    }
}

pub(super) fn offen(stand: &Stand, jetzt: Zeitpunkt, erledigt: &BTreeSet<String>) -> Vec<Beleg> {
    let mut aus = belegte_nachrichten(stand, jetzt);
    if let Some((von, bis)) = stand
        .tage_mit_wissensstichtag()
        .min()
        .zip(jetzt.frankfurt_tag())
    {
        for z in kaufthesen_auswertung(stand, von, bis, jetzt) {
            let k = z.kandidat;
            let auswahl = match z.auswahl {
                Auswahl::Unbelegt => "Auswahl unbelegt",
                Auswahl::NichtUebernommen => "nicht übernommen",
                Auswahl::GemeinsamerKaufkandidat => "im gemeinsamen Vorschlag",
            };
            aus.push(beleg(
                k.tag,
                format!(
                    "Kaufidee {} · {auswahl} · Modell nach 5 Tagen {} · nach 60 Tagen {}",
                    k.isin,
                    kaufstand(z.kurz),
                    kaufstand(z.lang),
                ),
                None,
            ));
        }
        for z in positionen::auswertung(stand, von, bis, jetzt) {
            let richtung = match z.these.richtung {
                positionen::Richtung::Halten => "Halten",
                positionen::Richtung::Verkaufen => "Komplettverkauf",
            };
            aus.push(beleg(
                z.these.tag,
                format!(
                    "{richtung} {} · Modell nach 5 Tagen {} · nach 60 Tagen {}",
                    z.these.isin,
                    positionsstand(z.kurz),
                    positionsstand(z.lang)
                ),
                None,
            ));
        }
    }
    let mut gesehen = BTreeSet::new();
    aus.retain(|b| !erledigt.contains(&b.id) && gesehen.insert(b.id.clone()));
    // Aktuelle Belege stehen vor dem historischen Rückstand.
    aus.sort_by_key(|b| std::cmp::Reverse(b.tag));
    mische_rueckstand(aus)
}

// Auch im Sparbetrieb (drei Belege) kommt die älteste offene Meldung zum Zug.
fn mische_rueckstand(aus: Vec<Beleg>) -> Vec<Beleg> {
    if aus.len() <= super::JE_PAKET {
        return aus;
    }
    let mut rest = aus.into_iter();
    let mut folge = Vec::with_capacity(rest.len());
    while let Some(neu) = rest.next() {
        folge.push(neu);
        if let Some(alt) = rest.next_back() {
            folge.push(alt);
        }
        folge.extend(rest.by_ref().take(super::JE_PAKET.saturating_sub(2)));
    }
    folge
}

pub(super) fn eingabe(belege: &[Beleg]) -> String {
    let werte = depot_kern::liste::beobachtungsliste().unwrap_or_default();
    let isins = werte
        .iter()
        .map(|w| zitiere(w.isin.als_str()))
        .collect::<Vec<_>>()
        .join(",");
    let belege = belege
        .iter()
        .enumerate()
        .map(|(i, b)| {
            format!(
                "{{\"nr\":{},\"typ\":\"{}\",\"tag\":{},\"text\":{}}}",
                i.saturating_add(1),
                if b.neuigkeit.is_some() {
                    "meldung"
                } else {
                    "entscheidung"
                },
                zitiere(&b.tag.to_string()),
                zitiere(&b.text),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!("{{\"erlaubte_isins\":[{isins}],\"belege\":[{belege}]}}")
}

fn berichtsnummer(wert: &Json, belege: &[Beleg]) -> Option<usize> {
    let nr = usize::try_from(wert.anzahl()?).ok()?;
    belege.get(nr.checked_sub(1)?)?;
    Some(nr)
}

/// Baut aus validierten Ergebnissen einen lokalen, menschenlesbaren Bericht.
pub(super) fn ergebnis(text: &str, belege: &[Beleg]) -> Option<Ergebnis> {
    let j = json::lies(text).ok()?;
    let analyse = j.feld("analyse")?.liste()?;
    let meldungen = j.feld("meldungen")?.liste()?;
    if j.doppelte_felder()
        || analyse.len() > 3
        || (analyse.is_empty() && belege.iter().any(|b| b.neuigkeit.is_none()))
    {
        return None;
    }
    let mut aus = Vec::new();
    for a in analyse {
        let text = a.feld("aussage")?.text()?.trim();
        let nummern = a.feld("belege")?.liste()?;
        if a.doppelte_felder()
            || text.is_empty()
            || text.chars().count() > 600
            || nummern.is_empty()
            || nummern.len() > belege.len()
        {
            return None;
        }
        let nummern = nummern
            .iter()
            .map(|n| berichtsnummer(n, belege).map(|nr| nr.to_string()))
            .collect::<Option<Vec<_>>>()?;
        aus.push(format!(
            "Belege {} · {}",
            nummern.join(", "),
            depot_kern::geheimnis::maskiere(text)
        ));
    }
    let mut gesehen = BTreeSet::new();
    let werte = depot_kern::liste::beobachtungsliste().ok()?;
    let mut merkmale = Vec::new();
    for m in meldungen {
        let nr = berichtsnummer(m.feld("nr")?, belege)?;
        let beleg = belege.get(nr.checked_sub(1)?)?;
        let neu = beleg.neuigkeit?;
        let art = m.feld("art")?.text()?;
        let richtung = m.feld("richtung")?.text()?;
        if m.doppelte_felder()
            || !gesehen.insert(nr)
            || !matches!(art, "unternehmen" | "makro" | "markt" | "sonstiges")
            || !matches!(richtung, "positiv" | "negativ" | "neutral" | "offen")
        {
            return None;
        }
        let isin = match m.feld("isin")? {
            Json::Null => None,
            feld => Some(
                feld.text()
                    .filter(|isin| werte.iter().any(|w| w.isin.als_str() == *isin))?,
            ),
        };
        let wert = isin.unwrap_or("kein eindeutiger Wert");
        aus.push(format!(
            "Meldung {nr} · {art} · {wert} · {richtung} · {neu}"
        ));
        let isin = isin.map_or_else(|| "null".into(), zitiere);
        merkmale.push(format!(
            "{{\"nr\":{nr},\"kennung\":{},\"art\":{},\"isin\":{isin},\"richtung\":{},\"neuigkeit\":{}}}",
            zitiere(&beleg.id), zitiere(art), zitiere(richtung), zitiere(neu),
        ));
    }
    (gesehen.len() == belege.iter().filter(|b| b.neuigkeit.is_some()).count()).then(|| Ergebnis {
        bericht: aus.join("\n"),
        merkmale: merkmale.join(","),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rueckstand_kommt_auch_im_ersten_kleinen_paket_zum_zug() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let folge = mische_rueckstand((0..23).map(|i| beleg(tag, i.to_string(), None)).collect());
        let nummer = |i: usize| folge.get(i).map(|b| b.text.as_str());
        assert_eq!(nummer(0), Some("0"));
        assert_eq!(nummer(1), Some("22"));
        assert_eq!(nummer(11), Some("21"));
        assert_eq!(
            folge.iter().map(|b| &b.id).collect::<BTreeSet<_>>().len(),
            23
        );
        Ok(())
    }

    #[test]
    fn antwort_braucht_passende_belegnummern_und_zugelassene_isin() -> Result<(), String> {
        let tag = Datum::neu(2026, 12, 11).ok_or("Tag")?;
        let belege = [
            beleg(tag, "Kaufidee im Papierlauf".into(), None),
            beleg(tag, "Eine Meldung".into(), Some("offen")),
        ];
        let ok = r#"{"analyse":[{"aussage":"Simuliertes Ergebnis","belege":[1]}],
            "meldungen":[{"nr":2,"art":"unternehmen","isin":"DE0007164600","richtung":"offen"}]}"#;
        assert!(ergebnis(ok, &belege).is_some());
        assert!(ergebnis(&ok.replace("[1]", "[3]"), &belege).is_none());
        assert!(ergebnis(&ok.replace("\"nr\":2", "\"nr\":1"), &belege).is_none());
        assert!(ergebnis(&ok.replace("DE0007164600", "ZZ0000000000"), &belege).is_none());
        Ok(())
    }
}
