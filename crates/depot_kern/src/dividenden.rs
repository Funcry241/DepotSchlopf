//! Nur historische Xetra-Auswertung. Keine Buchung im Depot oder im Journal.
use crate::{
    Boerse, Cent, Datum, Isin, Preis, Rundung, Zeitpunkt, json, liste::Wert,
    messlatte::ibkr::PLAN_PAPIER,
};
use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Included};

pub fn aktien() -> Option<Vec<Wert>> {
    let liste = crate::liste::beobachtungsliste().ok()?;
    PLAN_PAPIER
        .aktien_isins
        .iter()
        .map(|isin| {
            liste
                .iter()
                .find(|w| {
                    w.isin.als_str() == *isin
                        && w.boerse == Boerse::Xetra
                        && w.kuerzel.strip_suffix(".DEX").is_some()
                })
                .cloned()
        })
        .collect()
}

#[derive(Default, Debug)]
pub struct Buch(pub BTreeMap<Isin, Reihe>);

#[derive(Debug)]
pub struct Reihe {
    pub abruf: Zeitpunkt,
    bis: Datum,
    posten: BTreeMap<Datum, (Preis, Option<Datum>)>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Anspruch {
    pub bezahlt: Cent,
    pub ausstehend: Cent,
}

impl Reihe {
    // DIVIDENDS liefert Beträge in der Notierungswährung. Ausschließlich
    // unsere EUR-Xetra-Symbole, nie die gleichnamigen US-Hinterlegungsscheine.
    pub fn lesen(w: &Wert, abruf: Zeitpunkt, roh: &str) -> Option<Self> {
        if w.boerse != Boerse::Xetra
            || w.kuerzel.strip_suffix(".DEX").is_none()
            || roh.len() > 262_144
        {
            return None;
        }
        let j = json::lies(roh).ok()?;
        if j.doppelte_felder()
            || j.feld("symbol")?.text()? != w.kuerzel
            || ["Information", "Note", "Error Message"]
                .iter()
                .any(|k| j.feld(k).is_some())
        {
            return None;
        }
        let bis = abruf.frankfurt_tag()?;
        let mut posten = BTreeMap::new();
        for p in j.feld("data")?.liste()? {
            if p.doppelte_felder() {
                return None;
            }
            let ex = Datum::lies(p.feld("ex_dividend_date")?.text()?)?;
            if ex.jahr() < 2015 || ex > bis {
                continue;
            }
            if !Boerse::Xetra.handelstag(ex)
                || [p.feld("currency"), j.feld("currency")]
                    .into_iter()
                    .flatten()
                    .any(|v| v.text() != Some("EUR"))
            {
                return None;
            }
            let betrag = Preis::lies_euro(p.feld("amount")?.text()?)?;
            let zahlung = match p.feld("payment_date") {
                None | Some(json::Json::Null) => None,
                Some(j) => match j.text()? {
                    "None" | "" | "null" => None,
                    s => Some(Datum::lies(s)?),
                },
            };
            if betrag <= Preis::NULL
                || zahlung.is_some_and(|tag| tag < ex)
                || posten.insert(ex, (betrag, zahlung)).is_some()
            {
                return None;
            }
        }
        (!posten.is_empty()).then_some(Self { abruf, bis, posten })
    }

    pub fn beginn(&self) -> Option<Datum> {
        self.posten.keys().next().copied()
    }

    // Keine Nullrendite für abgeschnittene Vorgeschichte oder vollständig
    // fehlende Kalenderjahre. Auch echte Ausfalljahre bleiben dann offen.
    pub fn gedeckt(&self, von: Datum, bis: Datum) -> bool {
        if von > bis || bis > self.bis || self.beginn().is_none_or(|d| d > von) {
            return false;
        }
        (von.jahr()..=bis.jahr())
            .all(|jahr| jahr == self.bis.jahr() || self.posten.keys().any(|d| d.jahr() == jahr))
    }

    // Nur bereits eingetretene Ex-Tage. Eine spätere Ausschüttung darf
    // ein älteres Signal weder ermöglichen noch ändern.
    pub fn am(&self, tag: Datum) -> Option<Preis> {
        let (&letzter, &(betrag, _)) = self.posten.range(..=tag).next_back()?;
        if tag > self.bis || tag.jahr().saturating_sub(letzter.jahr()) > 1 {
            return None;
        }
        Some(if letzter == tag { betrag } else { Preis::NULL })
    }

    // Beim Schlusskauf am Ex-Tag kein Anspruch, beim Schlussverkauf bleibt
    // er erhalten. Ein unbekannter Zahltag gibt nie verfügbares Geld frei.
    pub fn anspruch(&self, kauf: Datum, ende: Datum, anzahl: u64) -> Option<Anspruch> {
        if !self.gedeckt(kauf, ende) {
            return None;
        }
        let mut wert = Anspruch::default();
        for (betrag, zahlung) in self
            .posten
            .range((Excluded(kauf), Included(ende)))
            .map(|(_, p)| p)
        {
            let topf = if zahlung.is_some_and(|d| d <= ende) {
                &mut wert.bezahlt
            } else {
                &mut wert.ausstehend
            };
            *topf = topf.checked_add(betrag.mal_stueck(anzahl, Rundung::Ab)?)?;
        }
        Some(wert)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const EINS: &str =
        r#"{"ex_dividend_date":"2020-05-04","amount":"2.125","payment_date":"2020-05-07"}"#;
    const ZWEI: &str = r#"{"ex_dividend_date":"2020-05-06","amount":"1","payment_date":null}"#;
    fn tag(t: u8) -> Result<Datum, String> {
        Datum::neu(2020, 5, t).ok_or("Tag".into())
    }
    fn lies(posten: &str) -> Option<Reihe> {
        let w = aktien()?.into_iter().next()?;
        let zeit = Zeitpunkt::neu(Datum::neu(2020, 5, 12)?, 18, 0, 0)?;
        Reihe::lesen(
            &w,
            zeit,
            &format!(r#"{{"symbol":"{}","data":[{posten}]}}"#, w.kuerzel),
        )
    }
    #[test]
    fn ex_tag_inklusive_verkauf_aber_ohne_kauftag() -> Result<(), String> {
        let r = lies(&format!("{ZWEI},{EINS}")).ok_or("Reihe")?;
        assert_eq!(
            r.anspruch(tag(4)?, tag(6)?, 3),
            Some(Anspruch {
                bezahlt: Cent::NULL,
                ausstehend: Cent(300)
            })
        );
        assert_eq!(
            r.anspruch(tag(4)?, tag(8)?, 3),
            Some(Anspruch {
                bezahlt: Cent::NULL,
                ausstehend: Cent(300)
            })
        );
        assert_eq!(r.anspruch(tag(6)?, tag(8)?, 3), Some(Anspruch::default()));
        assert!(r.anspruch(tag(1)?, tag(8)?, 3).is_none());
        assert!(r.anspruch(tag(6)?, tag(13)?, 3).is_none());
        Ok(())
    }
    #[test]
    fn forderung_wechselt_einmal_am_zahltag() -> Result<(), String> {
        let r = lies(&format!(
            "{},{}",
            EINS.replace("05-04", "05-06"),
            ZWEI.replace("05-06", "05-04")
        ))
        .ok_or("Reihe")?;
        assert_eq!(
            r.anspruch(tag(4)?, tag(6)?, 3),
            Some(Anspruch {
                bezahlt: Cent::NULL,
                ausstehend: Cent(637)
            })
        );
        assert_eq!(
            r.anspruch(tag(4)?, tag(7)?, 3),
            Some(Anspruch {
                bezahlt: Cent(637),
                ausstehend: Cent::NULL
            })
        );
        Ok(())
    }
    #[test]
    fn kein_ersatz_durch_null_bei_fehlern() {
        for p in [
            String::new(),
            format!("{EINS},{EINS}"),
            EINS.replace("2.125", "-1"),
            EINS.replace("05-07", "05-01"),
            EINS.replace("05-04", "05-14"),
            EINS.replace('{', r#"{"currency":"USD","#),
        ] {
            assert!(lies(&p).is_none());
        }
    }
}
