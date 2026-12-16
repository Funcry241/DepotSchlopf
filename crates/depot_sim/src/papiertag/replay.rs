//! Offline-Gegenprobe. Labels und gemessene Tokens werden erst nach der Auswahl benutzt.
use super::{
    Datum, MAX_NACHRICHTEN_LAGE, NachrichtBeleg, Stand, Zeitpunkt, kandidaten, nachrichtenbelege_am,
};
use depot_kern::messlatte::ibkr::PAPIER_LANGFRIST as LANGFRIST;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy)]
pub struct Verbrauch {
    pub eingabe: u64,
    pub ausgabe: u64,
}

#[derive(Default, Debug)]
pub struct Referenz {
    /// Dokumentkennungen der tatsächlich zitierten bzw. später marktrelevanten Meldungen.
    pub zitiert: BTreeSet<String>,
    pub markt: BTreeSet<String>,
    /// Gemessene Zähler für Original und Schattenlauf. Keine Schätzung aus Zeichen.
    pub token: Option<(Verbrauch, Verbrauch)>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Treffer {
    pub gesamt: usize,
    pub bisher: usize,
    pub schatten: usize,
}
impl Treffer {
    pub fn recall_bp(&self) -> Option<usize> {
        self.schatten.checked_mul(10_000)?.checked_div(self.gesamt)
    }
}

#[derive(Debug)]
pub struct Bericht {
    pub tag: Datum,
    pub bisher: Vec<String>,
    pub schatten: Vec<String>,
    pub ki: Treffer,
    pub markt: Treffer,
    pub verloren: BTreeMap<String, Vec<String>>,
    pub token: Option<(Verbrauch, Verbrauch)>,
}
impl Bericht {
    pub fn ersparnis_bp(&self) -> Option<i64> {
        let (a, b) = self.token?;
        let gesamt = |v: Verbrauch| i128::from(v.eingabe).checked_add(i128::from(v.ausgabe));
        let alt = gesamt(a)?;
        i64::try_from(
            alt.checked_sub(gesamt(b)?)?
                .checked_mul(10_000)?
                .checked_div(alt)?,
        )
        .ok()
    }
}

pub fn kennung(n: &NachrichtBeleg) -> String {
    depot_kern::abdruck::sha256_hex(
        format!("{}\n{}\n{}", n.quelle(), n.zeit(), n.text()).as_bytes(),
    )
}

fn auswahl(mut liste: Vec<&NachrichtBeleg>, k: usize) -> Vec<&NachrichtBeleg> {
    let werte = depot_kern::liste::beobachtungsliste().unwrap_or_default();
    liste.sort_by_cached_key(|n| {
        let bezug = crate::nachrichtenbezug::bezug(n.quelle(), n.text(), &werte);
        let echt = bezug.werte.iter().any(|w| {
            let id = w.isin.als_str();
            LANGFRIST.aktien_isins.contains(&id) || id == LANGFRIST.etf_isin
        });
        (
            !echt,
            n.quelle() != depot_kern::quelle::QUELLE_SEC,
            !bezug.makro,
            std::cmp::Reverse(n.zeit()),
            kennung(n),
        )
    });
    let mut titel = BTreeSet::new();
    liste
        .into_iter()
        .filter(|n| {
            let text = n
                .text()
                .rsplit_once(" | ")
                .filter(|(_, u)| u.starts_with("https://"))
                .map_or(n.text(), |(t, _)| t);
            titel.insert(
                text.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .to_lowercase(),
            )
        })
        .take(k.min(MAX_NACHRICHTEN_LAGE))
        .collect()
}

/// Nur mit dem damals verfügbaren Journalstand aufrufen. Die Bestände bestimmen die Basisauswahl.
pub fn vergleiche(
    stand: &Stand,
    tag: Datum,
    bis: Zeitpunkt,
    k: usize,
    r: &Referenz,
) -> Option<Bericht> {
    if stand.wissensstichtag(tag) != Some(bis) {
        return None;
    }
    let alt = nachrichtenbelege_am(stand, tag, bis);
    let neu = auswahl(kandidaten(stand, tag, bis, true), k);
    let bisher: Vec<_> = alt.iter().map(|n| kennung(n)).collect();
    let schatten: Vec<_> = neu.iter().map(|n| kennung(n)).collect();
    let zaehle = |menge: &BTreeSet<String>| Treffer {
        gesamt: menge.len(),
        bisher: menge.iter().filter(|id| bisher.contains(id)).count(),
        schatten: menge.iter().filter(|id| schatten.contains(id)).count(),
    };
    let mut verloren = BTreeMap::<String, Vec<String>>::new();
    for (n, id) in alt.iter().zip(&bisher) {
        if !schatten.contains(id) && (r.zitiert.contains(id) || r.markt.contains(id)) {
            verloren
                .entry(n.quelle().into())
                .or_default()
                .push(id.clone());
        }
    }
    Some(Bericht {
        tag,
        ki: zaehle(&r.zitiert),
        markt: zaehle(&r.markt),
        verloren,
        bisher,
        schatten,
        token: r.token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_und_recall_brauchen_einen_nenner() -> Result<(), String> {
        let mut b = Bericht {
            tag: Datum::neu(2026, 11, 2).ok_or("Tag")?,
            bisher: vec![],
            schatten: vec![],
            ki: Treffer {
                gesamt: 20,
                bisher: 20,
                schatten: 19,
            },
            markt: Treffer::default(),
            verloren: BTreeMap::new(),
            token: None,
        };
        assert_eq!(b.ki.recall_bp(), Some(9500));
        assert_eq!(b.markt.recall_bp(), None);
        assert_eq!(b.ersparnis_bp(), None);
        let alt = Verbrauch {
            eingabe: 900,
            ausgabe: 100,
        };
        let neu = Verbrauch {
            eingabe: 500,
            ausgabe: 200,
        };
        b.token = Some((alt, neu));
        assert_eq!(b.ersparnis_bp(), Some(3000));
        b.token = Some((neu, alt));
        assert_eq!(b.ersparnis_bp(), Some(-4285));
        Ok(())
    }

    #[test]
    fn doppelte_vor_der_grenze_entfernen() -> Result<(), String> {
        let t = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
        let liste = (0..31)
            .map(|i: usize| {
                let text = if i == 30 {
                    "Siemens meldet Gewinn".into()
                } else {
                    format!("Meldung {} | https://example.org/{i}", i.saturating_sub(5))
                };
                NachrichtBeleg::neu("test", t, b"x", t, &text)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let neu = auswahl(liste.iter().collect(), 30);
        assert_eq!(neu.len(), 26);
        assert!(neu.first().is_some_and(|n| n.text().contains("Siemens")));
        assert_eq!(Treffer::default().recall_bp(), None);
        Ok(())
    }
}
