//! Zum Beratungszeitpunkt erfasste Prognose relativ zum EUNL-Kurs.

use depot_kern::json::{self, Json};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kaufthese {
    pub netto_eunl_5_bp: Option<i64>,
    pub netto_eunl_60_bp: Option<i64>,
    pub chance_5_bp: Option<u16>,
    pub chance_60_bp: Option<u16>,
    pub ausloeser: String,
    pub widerlegung: String,
}

impl Kaufthese {
    pub fn lies(felder: &Json) -> Option<Self> {
        if felder.doppelte_felder() {
            return None;
        }
        let text = |feld| {
            let wert = felder.feld(feld)?.text()?.trim();
            (!wert.is_empty() && wert.chars().count() <= 220 && !wert.chars().any(char::is_control))
                .then(|| wert.to_owned())
        };
        let bp = |feld| {
            felder
                .feld(feld)?
                .ganz()
                .filter(|wert| (-100_000..=100_000).contains(wert))
        };
        let netto_eunl_5_bp = bp("netto_eunl_5_bp");
        let netto_eunl_60_bp = bp("netto_eunl_60_bp");
        if netto_eunl_5_bp.is_none() && netto_eunl_60_bp.is_none() {
            return None;
        }
        let chance = |feld| u16::try_from(bp(feld)?).ok().filter(|v| *v <= 10_000);
        Some(Self {
            chance_5_bp: netto_eunl_5_bp.and_then(|_| chance("chance_5_bp")),
            chance_60_bp: netto_eunl_60_bp.and_then(|_| chance("chance_60_bp")),
            netto_eunl_5_bp,
            netto_eunl_60_bp,
            ausloeser: text("ausloeser")?,
            widerlegung: text("widerlegung")?,
        })
    }

    pub(super) fn als_json(&self) -> String {
        let bp = |wert: Option<i64>| wert.map_or_else(|| "null".into(), |bp| bp.to_string());
        let zusatz = |name: &str, wert: Option<u16>| {
            wert.map_or_else(String::new, |v| format!(",\"{name}\":{v}"))
        };
        let kurz = zusatz("chance_5_bp", self.chance_5_bp);
        let lang = zusatz("chance_60_bp", self.chance_60_bp);
        format!(
            "{{\"netto_eunl_5_bp\":{},\"netto_eunl_60_bp\":{},\"ausloeser\":{},\"widerlegung\":{}{kurz}{lang}}}",
            bp(self.netto_eunl_5_bp),
            bp(self.netto_eunl_60_bp),
            json::zitiere(&self.ausloeser),
            json::zitiere(&self.widerlegung)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alte_thesen_bleiben_identisch_und_chancen_sind_optional() -> Result<(), String> {
        let alt =
            r#"{"netto_eunl_5_bp":-10,"netto_eunl_60_bp":null,"ausloeser":"A","widerlegung":"B"}"#;
        let lies = |text: &str| Kaufthese::lies(&json::lies(text).ok()?);
        assert_eq!(lies(alt).ok_or("Alt")?.als_json(), alt);
        for (zahl, erwartet) in [
            ("0", Some(0)),
            ("10000", Some(10000)),
            ("-1", None),
            ("10001", None),
            ("null", None),
        ] {
            let text = alt.replace(
                '}',
                &format!(",\"chance_5_bp\":{zahl},\"chance_60_bp\":5000}}"),
            );
            let these = lies(&text).ok_or("These")?;
            assert_eq!((these.chance_5_bp, these.chance_60_bp), (erwartet, None));
            assert_eq!(lies(&these.als_json()), Some(these));
        }
        Ok(())
    }
}
