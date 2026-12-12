//! Allgemeine Sperren und Geldgrenzen für einen freiwilligen IBKR-Papierkauf.

use std::path::Path;

use crate::ki_einstellungen::KiKontobereich;

use depot_kern::{Datum, TopfId, Zeitpunkt};
use depot_regelwerk::{Anlass, GenehmigterAuftrag, Richtung};

use crate::Stand;
use crate::jahresrahmen::Jahresrahmen;
use crate::stand::{AusstiegsreserveBeleg, HandelskostenBeleg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sperrart {
    Bereichshalt,
    Journalhalt,
    Kurssperre,
    KiHalt,
    Gebuehrenbudget,
    Orderzahl,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kaufsperre {
    pub art: Sperrart,
    pub grund: String,
}

impl Kaufsperre {
    fn neu(art: Sperrart, grund: impl Into<String>) -> Self {
        Self {
            art,
            grund: grund.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kaufstatus {
    /// Für einen konkreten Kauf folgen eigene Prüfungen, etwa der Deckung.
    KeineAllgemeineSperre,
    Gesperrt(Kaufsperre),
    Ungeprueft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Jahresrest {
    pub gebuehren: i128,
    pub orders: u64,
}

impl Jahresrest {
    pub fn ausgeschoepft(self) -> bool {
        self.gebuehren <= 0 || self.orders == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kaufstand {
    pub status: Kaufstatus,
    pub jahresrest: Option<Jahresrest>,
}

const GEBUEHREN_AUSGESCHOEPFT: &str = "Das Jahresbudget für Handelsgebühren ist ausgeschöpft.";

fn dateisperre(daten: &Path, marker: &str) -> Result<bool, crate::JournalFehler> {
    let pfad = daten.join(marker);
    crate::datei::kein_link_im_pfad(&pfad).and_then(|()| crate::datei::datei_da(&pfad))
}

pub(crate) fn umgebung(daten: &Path, stand: Option<&Stand>) -> Result<(), Kaufsperre> {
    crate::bereichshalt::pruefe(daten, daten)
        .map_err(|grund| Kaufsperre::neu(Sperrart::Bereichshalt, grund))?;
    match dateisperre(daten, "HALT") {
        Ok(true) => {
            return Err(Kaufsperre::neu(
                Sperrart::Bereichshalt,
                "HALT-Datei vorhanden",
            ));
        }
        Err(_) => {
            return Err(Kaufsperre::neu(
                Sperrart::Bereichshalt,
                "Die HALT-Datei ist nicht prüfbar.",
            ));
        }
        Ok(false) => {}
    }
    if stand.and_then(|s| {
        s.beobachtungen()
            .iter()
            .rev()
            .find_map(|(_, text)| crate::papierabgleich::ergebnis(text))
    }) == Some(false)
    {
        return Err(Kaufsperre::neu(
            Sperrart::Journalhalt,
            "Papier-Abgleich: Halt",
        ));
    }
    match crate::kurssperre::lies(daten) {
        Ok(Some(s)) => {
            return Err(Kaufsperre::neu(
                Sperrart::Kurssperre,
                format!("Kurssperre aktiv. {}", s.grund),
            ));
        }
        Err(_) => {
            return Err(Kaufsperre::neu(
                Sperrart::Kurssperre,
                "Kurssperre: Datei unlesbar",
            ));
        }
        Ok(None) => {}
    }
    match dateisperre(daten, "ki.halt") {
        Ok(true) => Err(Kaufsperre::neu(
            Sperrart::KiHalt,
            "Der Kostenschutz hat die KI angehalten.",
        )),
        Err(_) => Err(Kaufsperre::neu(
            Sperrart::KiHalt,
            "Die KI-Kostensperre ist nicht prüfbar.",
        )),
        Ok(false) => Ok(()),
    }
}

fn jahresrest(stand: &Stand, tag: Datum, rahmen: Jahresrahmen) -> Option<Jahresrest> {
    Some(Jahresrest {
        gebuehren: stand.handelsbudget_rest_mit_rahmen(TopfId::A, tag, rahmen),
        orders: stand.langfrist_orders_rest_mit_rahmen(tag, rahmen)?,
    })
}

fn beurteile(
    daten: &Path,
    stand: Option<&Stand>,
    tag: Option<Datum>,
    rahmen: Option<Jahresrahmen>,
    genauer_gebuehrenbedarf: impl FnOnce() -> Result<(), String>,
) -> Kaufstand {
    let beleg = stand.zip(tag).zip(rahmen);
    let rest = beleg.and_then(|((stand, tag), rahmen)| jahresrest(stand, tag, rahmen));
    let status = if let Err(sperre) = umgebung(daten, stand) {
        Kaufstatus::Gesperrt(sperre)
    } else if let Some((rest, ((stand, tag), rahmen))) = rest.zip(beleg) {
        let sperre = if rest.gebuehren <= 0 {
            Some(Kaufsperre::neu(
                Sperrart::Gebuehrenbudget,
                GEBUEHREN_AUSGESCHOEPFT,
            ))
        } else if let Err(grund) = genauer_gebuehrenbedarf() {
            Some(Kaufsperre::neu(Sperrart::Gebuehrenbudget, grund))
        } else if rest.orders == 0
            && let Err(grund) = stand.pruefe_langfrist_orderzahl(
                KiKontobereich::Papier,
                Richtung::Kauf,
                Anlass::Umschichtung,
                tag,
                rahmen,
            )
        {
            Some(Kaufsperre::neu(Sperrart::Orderzahl, grund))
        } else {
            None
        };
        sperre.map_or(Kaufstatus::KeineAllgemeineSperre, Kaufstatus::Gesperrt)
    } else {
        Kaufstatus::Ungeprueft
    };
    Kaufstand {
        status,
        jahresrest: rest,
    }
}

/// Lesende Auskunft über allgemein belegte Sperren. Ein positiver Rest ist kein
/// Freigabebeleg für einen konkreten Auftrag.
pub fn status(
    daten: &Path,
    stand: Option<&Stand>,
    jetzt: Zeitpunkt,
    rahmen: Option<Jahresrahmen>,
) -> Kaufstand {
    beurteile(daten, stand, jetzt.frankfurt_tag(), rahmen, || Ok(()))
}

pub(crate) fn vor_reservierung(
    daten: &Path,
    stand: &Stand,
    tag: Datum,
    auftrag: &GenehmigterAuftrag,
    kosten: HandelskostenBeleg,
    reserve: AusstiegsreserveBeleg,
    rahmen: Jahresrahmen,
) -> Result<(), String> {
    match beurteile(daten, Some(stand), Some(tag), Some(rahmen), || {
        stand.pruefe_handelsbudget(TopfId::A, auftrag, kosten, Some(reserve), Some(rahmen))
    })
    .status
    {
        Kaufstatus::KeineAllgemeineSperre => Ok(()),
        Kaufstatus::Gesperrt(sperre) => Err(sperre.grund),
        Kaufstatus::Ungeprueft => {
            Err("Jahresorderrahmen: IBKR-Langfristprofil nicht belegt".into())
        }
    }
}
