//! Gemeinsame Firmenzuordnung für die Schlagzeilen und ihre Gegenprobe.
//! Die Auswertung nutzt ausschließlich den Originalbeleg, keine späteren Kursreaktionen.
use depot_kern::{Isin, liste::Wert};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grund {
    Kennung,
    NameUndKontext,
    Fachquelle,
    Instrumentenpfad,
}

#[derive(Debug, Default)]
pub struct Zuordnung {
    pub bestaetigt: BTreeMap<Isin, Grund>,
    pub unklar: BTreeSet<Isin>,
}

fn fachquelle(q: &str) -> bool {
    matches!(
        q,
        "finanznachrichten-adhoc"
            | depot_kern::quelle::QUELLE_SEC
            | depot_kern::liste::QUELLE
            | depot_kern::liste::QUELLE_US
    )
}

fn woerter(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect()
}

fn ticker(w: &Wert) -> &str {
    w.kuerzel.strip_suffix(".DEX").unwrap_or(&w.kuerzel)
}

fn kontext(w: &str) -> bool {
    matches!(
        w.to_lowercase().as_str(),
        "aktie"
            | "aktien"
            | "shares"
            | "stock"
            | "stocks"
            | "inc"
            | "ag"
            | "se"
            | "corp"
            | "plc"
            | "ceo"
            | "umsatz"
            | "revenue"
            | "earnings"
            | "quartal"
            | "quarter"
            | "prognose"
            | "guidance"
            | "kurs"
            | "kursziel"
            | "zahlen"
            | "gewinn"
            | "profit"
            | "bilanz"
            | "dividende"
            | "dividend"
            | "ergebnis"
            | "ergebnisse"
            | "absatz"
            | "vorstand"
            | "preise"
            | "rückruf"
            | "kartellverfahren"
            | "quartalszahlen"
            | "quartalsbericht"
            | "jahresprognose"
            | "umsatzprognose"
    )
}

fn pfad<'a>(quelle: &str, url: &'a str) -> Option<&'a str> {
    let (host, pfad) = url.strip_prefix("https://")?.split_once('/')?;
    if !matches!(
        (quelle, host),
        ("finanznachrichten-adhoc", "www.finanznachrichten.de")
            | ("tiingo", "www.tiingo.com")
            | ("alphavantage", "www.alphavantage.co")
    ) {
        return None;
    }
    let (art, id) = pfad.split_once('/')?;
    matches!(art, "quote" | "stock" | "aktie").then_some(id.split(['/', '?', '#']).next()?)
}

struct Treffer<'a> {
    von: usize,
    bis: usize,
    wert: &'a Wert,
    grund: Option<Grund>,
}

fn satz(aus: &mut Zuordnung, quelle: &str, text: &str, werte: &[Wert]) {
    let original = woerter(text);
    let mut rest = text;
    let anschluss: Vec<bool> = original
        .iter()
        .map(|wort| {
            let Some((luecke, weiter)) = rest.split_once(wort) else {
                return true;
            };
            rest = weiter;
            luecke.chars().all(char::is_whitespace)
        })
        .collect();
    let klein: Vec<_> = original.iter().map(|w| w.to_lowercase()).collect();
    let firma = original.iter().any(|w| kontext(w))
        || klein.windows(2).any(|p| {
            p == ["price", "target"]
                || p == ["ruft", "autos"]
                || p == ["senkt", "ziel"]
                || p == ["hebt", "ziel"]
        });
    let mut treffer = Vec::new();
    for wert in werte {
        // Bereits im Grundrang belegte Alternativnamen. Keine Ableitung aus Wortanfängen.
        let alias = match wert.isin.als_str() {
            "US02079K3059" => "Google",
            "DE0008430026" => "Munich Re",
            "DE0007100000" => "Mercedes",
            "US46625H1005" => "JP Morgan",
            _ => "",
        };
        for name in [wert.isin.als_str(), ticker(wert), &wert.name, alias] {
            if name.chars().count() < 3 {
                continue;
            }
            let muster = woerter(name);
            if muster.is_empty() {
                continue;
            }
            let kennung = name == wert.isin.als_str() || name == ticker(wert);
            let soll: Vec<_> = muster.iter().map(|w| w.to_lowercase()).collect();
            for (von, w) in klein
                .windows(muster.len())
                .enumerate()
                .filter(|(_, w)| *w == soll)
            {
                let bis = von.saturating_add(w.len());
                let Some(fund) = original.get(von..bis) else {
                    continue;
                };
                let grund = if kennung {
                    (fund == muster && !name.chars().any(char::is_lowercase))
                        .then_some(Grund::Kennung)
                } else if !fund
                    .first()
                    .is_some_and(|s| s.starts_with(char::is_uppercase))
                    || anschluss.get(bis) == Some(&true)
                        && original
                            .get(bis)
                            .is_some_and(|w| w.starts_with(char::is_uppercase) && !kontext(w))
                {
                    None
                } else if fachquelle(quelle) {
                    Some(Grund::Fachquelle)
                } else {
                    firma.then_some(Grund::NameUndKontext)
                };
                treffer.push(Treffer {
                    von,
                    bis,
                    wert,
                    grund,
                });
            }
        }
    }
    for t in &treffer {
        let kollision = treffer.iter().any(|u| {
            u.wert.isin != t.wert.isin
                && u.von < t.bis
                && t.von < u.bis
                && u.bis.saturating_sub(u.von) >= t.bis.saturating_sub(t.von)
        });
        if let Some(grund) = t.grund.filter(|_| !kollision) {
            aus.bestaetigt.entry(t.wert.isin.clone()).or_insert(grund);
        } else {
            aus.unklar.insert(t.wert.isin.clone());
        }
    }
}

/// Eine Meldung kann mehrere Firmen betreffen. Ein Namensrest darf keinen zweiten Treffer erzeugen.
pub fn zuordnung(quelle: &str, text: &str, werte: &[Wert]) -> Zuordnung {
    // Hinter dem Trenner stehen Metadaten. Nur ein geprüfter Instrumentenpfad
    // darf dort einen Bezug begründen. Eigene Anzeigemarken sind keine Belege.
    let text = text.split(" [betrifft: ").next().unwrap_or(text);
    let text = text.strip_suffix(" [Makro]").unwrap_or(text);
    let (titel, url) = text.split_once(" | ").unwrap_or((text, ""));
    let titel = titel.replace(['\n', '\r'], "; ");
    let titel = titel
        .split_whitespace()
        .map(|w| if w.contains("://") { ";" } else { w })
        .collect::<Vec<_>>()
        .join(" ");
    let mut aus = Zuordnung::default();
    for teil in titel.split(['.', '!', '?', ';', '\n']) {
        satz(&mut aus, quelle, teil, werte);
    }
    if !url.chars().any(char::is_whitespace)
        && let Some(id) = pfad(quelle, url)
    {
        for w in werte
            .iter()
            .filter(|w| id == w.isin.als_str() || id.len() >= 3 && id == ticker(w))
        {
            aus.bestaetigt
                .entry(w.isin.clone())
                .or_insert(Grund::Instrumentenpfad);
        }
    }
    aus.unklar.retain(|i| !aus.bestaetigt.contains_key(i));
    aus
}

/// Frühere Wortsuche ausschließlich für den Parallelvergleich auf demselben Beleg.
pub fn bisher(text: &str, werte: &[Wert]) -> BTreeSet<Isin> {
    let klein = text.to_lowercase();
    let suche = crate::nachrichtenbezug::Wortsuche::neu(&klein);
    werte
        .iter()
        .filter(|w| suche.wert(w))
        .map(|w| w.isin.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_und_satzgrenzen_behalten() -> Result<(), String> {
        let werte = depot_kern::liste::beobachtungsliste()?;
        let ist = |text| zuordnung("bbc-world", text, &werte).bestaetigt;
        for text in [
            "Guardian of the Amazon",
            "amazon hebt Prognose",
            "Sie meldet Umsatz",
            "Siemens Energy hebt Prognose",
            "Amazon Web Services",
            "Amazon Web Services hebt Prognose",
            "NVIDIA veröffentlicht neue Pläne",
            "Amazon. Andere Firma meldet Umsatz",
            "Amazon\nAndere Firma meldet Umsatz",
            "Text | https://example.org/quote/AMZN",
            "Text [betrifft: Amazon]",
            "Nachricht ohne Wertbezug | SAP",
            "Text | https://example.org/quote/AMZN [betrifft: Amazon]",
        ] {
            assert!(ist(text).is_empty(), "{text}");
        }
        for text in [
            "Amazon hebt Prognose",
            "Guardian of the Amazon. AMZN steigt",
            "SIE meldet Umsatz",
            "DE0007236101",
            "Aktie von Siemens",
        ] {
            assert_eq!(ist(text).len(), 1, "{text}");
        }
        assert_eq!(
            zuordnung("finanznachrichten-adhoc", "Amazon", &werte)
                .bestaetigt
                .len(),
            1
        );
        assert!(
            zuordnung("tiingo", "Text | https://www.tiingo.com/news/AMZN", &werte)
                .bestaetigt
                .is_empty()
        );
        assert_eq!(
            zuordnung("tiingo", "Text | https://www.tiingo.com/stock/AMZN", &werte)
                .bestaetigt
                .len(),
            1
        );
        assert_eq!(
            zuordnung(
                "tiingo",
                "Text | https://www.tiingo.com/stock/AMZN [betrifft: Amazon]",
                &werte
            )
            .bestaetigt,
            zuordnung("tiingo", "Text | https://www.tiingo.com/stock/AMZN", &werte).bestaetigt
        );
        Ok(())
    }
    #[test]
    fn laengster_name_nur_an_derselben_stelle() -> Result<(), String> {
        use depot_kern::Boerse::Xetra;
        let w = depot_kern::liste::pruefe_liste(&[
            ("DE0007236101", Xetra, "SIE.DEX", "Siemens"),
            ("DE000ENER6Y0", Xetra, "ENR.DEX", "Siemens Energy"),
        ])?;
        let treffer = |text| zuordnung("allgemein", text, &w).bestaetigt;
        let nur = treffer("Siemens Energy hebt Prognose");
        assert_eq!(nur.len(), 1);
        assert!(nur.keys().any(|i| i.als_str() == "DE000ENER6Y0"));
        assert_eq!(
            treffer("Siemens Energy hebt Prognose. Siemens AG bestätigt").len(),
            2
        );
        Ok(())
    }
}
