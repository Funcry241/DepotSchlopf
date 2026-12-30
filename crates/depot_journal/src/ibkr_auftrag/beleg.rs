pub(crate) mod echt;
mod verkauf;

use std::collections::{BTreeMap, BTreeSet};

use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Cent, Isin, TopfId, Zeitpunkt};
use depot_regelwerk::Richtung;

use super::{
    Brokerorder, Haltgrund, Probe, StornoKennung, ausgangskonto, kaufvolumen_passt,
    stornoprobe_zustand_belegt, stornozustand_belegt, waehrend_xetra, zweites_volumen_passt,
};
use crate::{AuftragsZustand as Z, Ausfuehrung, KontoStatus, Meldung, Stand};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Versand {
    pub(super) probe: Probe,
    pub nr: u64,
    pub konto: String,
    pub kontrakt: u64,
    pub referenz: String,
    pub zeit: Zeitpunkt,
}

impl Versand {
    pub(super) fn zeit_passt(&self, zeit: Zeitpunkt) -> bool {
        zeit >= self.zeit && zeit.frankfurt_tag() == self.zeit.frankfurt_tag()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pilotstand {
    pub(super) versand: Versand,
    pub(super) broker: Option<(u64, Option<Zeitpunkt>)>,
    pub(super) abgleich: Option<Abgleich>,
    verkaeufe: BTreeMap<u64, verkauf::Abschluss>,
    pub(super) halt: Option<Haltgrund>,
    pub(super) storno_versuch: Option<StornoKennung>,
    pub(super) storno_bestaetigt: bool,
    pub(super) fuellstorno_teilweise: Option<bool>,
}

impl Pilotstand {
    pub(crate) fn versandjahr(&self) -> Option<u16> {
        Some(self.versand.zeit.frankfurt_tag()?.jahr())
    }

    /// Erkennt auch einen Abbruch zwischen dem dauerhaft belegten Storno und dem Haltbeleg.
    pub(super) fn fuellstorno_halt(&self) -> Option<Haltgrund> {
        let teilgefuellt = self.fuellstorno_teilweise?;
        if !self.storno_bestaetigt {
            return Some(Haltgrund::FuellprobeStornoUnbestaetigt);
        }
        (teilgefuellt
            || self
                .abgleich
                .as_ref()
                .is_some_and(|a| a.status == KontoStatus::Storniert && !a.ausfuehrungen.is_empty()))
        .then_some(Haltgrund::FuellprobeTeilfuellung)
    }

    pub(super) fn fuellstorno_halt_offen(&self) -> bool {
        self.fuellstorno_halt().is_some()
            && !self
                .halt
                .is_some_and(|grund| grund.fuellprobe_dauerhaft() || grund.endgueltig())
    }

    pub(super) fn halt_nach_abgleich(&self, abgleich: &Abgleich) -> Option<Haltgrund> {
        self.halt
            .filter(|grund| grund.fuellprobe_dauerhaft())
            .or_else(|| abgleich.probenhalt(self.versand.probe))
    }

    fn bestaetige_fuellstorno(&mut self, kennung: &StornoKennung) -> Result<(), String> {
        if self.storno_bestaetigt
            || self.halt.is_some()
            || self.storno_versuch.as_ref() != Some(kennung)
            || !self.fuellstorno_teilweise.is_some_and(|teilgefuellt| {
                self.abgleich
                    .as_ref()
                    .is_some_and(|a| a.terminale_fuellstorno_antwort(teilgefuellt))
            })
        {
            return Err("Eigener Füllstorno oder vollständiger terminaler Abgleich fehlt".into());
        }
        self.storno_bestaetigt = true;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Ausfuehrungsbeleg {
    platz: String,
    zeit: Zeitpunkt,
    stueck: u64,
    kurs: Cent,
    gebuehr: Cent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Abgleich {
    nr: u64,
    broker_id: u64,
    status: KontoStatus,
    bargeld: Cent,
    bestand: u64,
    ausfuehrungen: BTreeMap<String, Ausfuehrungsbeleg>,
}

impl Abgleich {
    pub(super) fn storno_ohne_fuellung(&self) -> bool {
        self.status == KontoStatus::Storniert && self.ausfuehrungen.is_empty()
    }

    pub(super) fn status(&self) -> KontoStatus {
        self.status
    }

    fn terminale_fuellstorno_antwort(&self, teilgefuellt: bool) -> bool {
        match self.status {
            KontoStatus::Gefuellt => true,
            KontoStatus::Storniert => !teilgefuellt || !self.ausfuehrungen.is_empty(),
            _ => false,
        }
    }

    pub(super) fn probenhalt(&self, probe: Probe) -> Option<Haltgrund> {
        (probe == Probe::Storno && !self.ausfuehrungen.is_empty())
            .then_some(Haltgrund::StornoprobeAusgefuehrt)
    }

    pub(super) fn neu(nr: u64, isin: &Isin, order: Brokerorder) -> Result<Self, Haltgrund> {
        let auszug = order.auszug;
        let offen = order.zustand == KontoStatus::Offen;
        let ids = order
            .ausfuehrungen
            .iter()
            .map(|a| a.id.as_str())
            .collect::<BTreeSet<_>>();
        if order.korrektur || korrektur_ids(ids) {
            return Err(Haltgrund::Korrektur);
        }
        if !auszug.fremde_waehrungen.is_empty()
            || auszug.bestand.keys().any(|wert| wert != isin)
            || auszug.offene.len() != usize::from(offen)
            || offen && !auszug.offene.contains(&nr)
        {
            return Err(Haltgrund::Widerspruch);
        }
        let mut ausfuehrungen = BTreeMap::new();
        for a in order.ausfuehrungen {
            let beleg = Ausfuehrungsbeleg {
                platz: a.platz,
                zeit: a.zeit,
                stueck: a.stueck,
                kurs: a.kurs,
                gebuehr: a.gebuehr.ok_or(Haltgrund::GebuehrAusstehend)?,
            };
            if !kennung(&a.id)
                || !kennung(&beleg.platz)
                || ausfuehrungen
                    .insert(a.id, beleg.clone())
                    .is_some_and(|alt| alt != beleg)
            {
                return Err(Haltgrund::Widerspruch);
            }
        }
        Ok(Self {
            nr,
            broker_id: order.broker_id,
            status: order.zustand,
            bargeld: auszug.bargeld,
            bestand: auszug.bestand.get(isin).copied().unwrap_or(0),
            ausfuehrungen,
        })
    }

    pub(super) fn korrigiert(&self, vorher: &Self) -> bool {
        vorher
            .ausfuehrungen
            .iter()
            .any(|(id, beleg)| self.ausfuehrungen.get(id) != Some(beleg))
    }

    fn anwenden(&self, stand: &mut Stand, pilot: &Pilotstand) -> Result<(), String> {
        let (_, angelegt) = pilot
            .broker
            .filter(|(id, _)| *id == self.broker_id)
            .ok_or("Brokeridentität abweichend")?;
        let nr = self.nr;
        let lage = stand.auftrag(nr).ok_or("Pilotauftrag fehlt")?;
        let mut zustand = lage.zustand;
        let isin = lage.beleg.isin.clone();
        let sollmenge = lage.beleg.stueck;
        let alte_belege = pilot
            .abgleich
            .as_ref()
            .map(|abgleich| &abgleich.ausfuehrungen);
        if pilot
            .abgleich
            .as_ref()
            .is_some_and(|alt| self.korrigiert(alt))
            || korrektur_ids(self.ausfuehrungen.keys().map(String::as_str))
        {
            return Err("Eine gebuchte Ausführung fehlt oder wurde korrigiert".into());
        }
        let stueck = self
            .ausfuehrungen
            .values()
            .try_fold(0_u64, |summe, beleg| summe.checked_add(beleg.stueck))
            .ok_or("Ausführungsmenge: Überlauf")?;
        let gebuehren = self
            .ausfuehrungen
            .values()
            .try_fold(Cent::NULL, |summe, beleg| summe.checked_add(beleg.gebuehr))
            .ok_or("Provision: Überlauf")?;
        let ziel = zielzustand(self.status, stueck, sollmenge)?;
        if self.bestand != stueck || gebuehren > LANGFRIST.ordergebuehr_max {
            return Err("Bestand oder Gebühren weichen ab".into());
        }
        if !zustand.offen() && zustand != ziel {
            return Err("Broker meldet einen abweichenden Endzustand".into());
        }
        let mut neue: Vec<_> = self
            .ausfuehrungen
            .iter()
            .filter(|(id, _)| alte_belege.is_none_or(|alt| !alt.contains_key(*id)))
            .collect();
        neue.sort_by_key(|(id, beleg)| (beleg.zeit, *id));
        if matches!(zustand, Z::Gesendet | Z::Unbekannt) && ziel != Z::Abgelehnt {
            stand.melde(nr, &Meldung::Angenommen, None)?;
        }
        for (_, beleg) in neue {
            if angelegt.is_some_and(|zeit| beleg.zeit < zeit)
                || !pilot.versand.zeit_passt(beleg.zeit)
            {
                return Err("Ausführung außerhalb der belegten Zeitfolge".into());
            }
            // Die tatsächliche Ausführungszeit steht in dieser Zeile. Die simulierte
            // Schlusskurszeit und eine modellierte Valuta wären hier falsche Belege.
            stand.melde_mit_gebuehrentag(
                nr,
                &Meldung::Ausfuehrung(Ausfuehrung {
                    stueck: beleg.stueck,
                    kurs: beleg.kurs,
                    gebuehr: beleg.gebuehr,
                    kurszeit: None,
                }),
                None,
                beleg.zeit.frankfurt_tag(),
            )?;
        }
        zustand = stand.auftrag(nr).ok_or("Pilotauftrag fehlt")?.zustand;
        if zustand != ziel {
            let meldung = match ziel {
                Z::Abgelehnt => Meldung::Abgelehnt,
                Z::Storniert => Meldung::Storniert,
                Z::Verfallen => Meldung::Verfallen,
                _ => return Err("Auftragszustand widerspricht den Ausführungen".into()),
            };
            stand.melde(nr, &meldung, None)?;
        }
        let topf = stand
            .toepfe()
            .get(&TopfId::A)
            .ok_or("Langfristtopf fehlt")?;
        let ueberschuss = stand.ibkr_papier_ueberschuss(&pilot.versand.konto)?;
        if topf.bargeld().checked_add(ueberschuss) != Some(self.bargeld)
            || topf.stueck(&isin) != self.bestand
        {
            return Err("Kontostand weicht nach dem Abgleich ab".into());
        }
        Ok(())
    }
}

fn zielzustand(status: KontoStatus, gefuellt: u64, soll: u64) -> Result<Z, String> {
    match status {
        KontoStatus::Offen if gefuellt == 0 => Ok(Z::Angenommen),
        KontoStatus::Offen if gefuellt < soll => Ok(Z::Teilgefuellt),
        KontoStatus::Gefuellt if gefuellt == soll => Ok(Z::Gefuellt),
        KontoStatus::Abgelehnt if gefuellt == 0 => Ok(Z::Abgelehnt),
        KontoStatus::Storniert if gefuellt < soll => Ok(Z::Storniert),
        KontoStatus::Verfallen if gefuellt < soll => Ok(Z::Verfallen),
        _ => Err("Menge und Brokerstatus widersprechen sich".into()),
    }
}

pub(super) enum Eintrag {
    Versand(Versand),
    Kennung {
        nr: u64,
        broker_id: u64,
        angelegt: Option<Zeitpunkt>,
    },
    Halt {
        nr: u64,
        grund: Haltgrund,
    },
    StornoGesendet {
        nr: u64,
        kennung: StornoKennung,
        teilgefuellt: Option<bool>,
    },
    StornoBestaetigt {
        nr: u64,
        kennung: StornoKennung,
    },
    FuellstornoAntwort {
        nr: u64,
        kennung: StornoKennung,
    },
    Abgleich(Abgleich),
}

impl Eintrag {
    pub(super) fn text(&self) -> String {
        match self {
            Self::Versand(v) => format!(
                "{};{};{};{};{};{}",
                v.probe.text(),
                v.nr,
                v.konto,
                v.kontrakt,
                v.referenz,
                v.zeit
            ),
            Self::Kennung {
                nr,
                broker_id,
                angelegt,
            } => {
                let zeit = angelegt.map(|zeit| zeit.to_string()).unwrap_or_default();
                format!("kennung;{nr};{broker_id};{zeit}")
            }
            Self::Halt { nr, grund } => format!("halt;{nr};{}", grund.text()),
            Self::StornoGesendet { nr, kennung, .. }
            | Self::StornoBestaetigt { nr, kennung }
            | Self::FuellstornoAntwort { nr, kennung } => {
                let art = match self {
                    Self::StornoGesendet {
                        teilgefuellt: None, ..
                    } => "storno-gesendet",
                    Self::StornoGesendet {
                        teilgefuellt: Some(false),
                        ..
                    } => "storno-gesendet-offen",
                    Self::StornoGesendet {
                        teilgefuellt: Some(true),
                        ..
                    } => "storno-gesendet-teilgefuellt",
                    Self::StornoBestaetigt { .. } => "storno-bestaetigt",
                    _ => "fuellstorno-antwort",
                };
                format!(
                    "{art};{nr};{};{};{};{};{}",
                    kennung.konto,
                    kennung.referenz,
                    kennung.broker_id,
                    kennung.api_order_id,
                    kennung.client_id,
                )
            }
            Self::Abgleich(a) => {
                let ausfuehrungen = a
                    .ausfuehrungen
                    .iter()
                    .map(|(id, b)| {
                        format!(
                            "{id},{},{},{},{},{}",
                            b.platz, b.zeit, b.stueck, b.kurs.0, b.gebuehr.0,
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("|");
                format!(
                    "abgleich;{};{};{};{};{};{ausfuehrungen}",
                    a.nr,
                    a.broker_id,
                    status_text(a.status),
                    a.bargeld.0,
                    a.bestand
                )
            }
        }
    }

    fn lies(text: &str) -> Option<Self> {
        let teile: Vec<_> = text.split(';').collect();
        match teile.as_slice() {
            [
                art @ ("versuch" | "stornoversuch" | "fuellversuch"),
                nr,
                konto,
                kontrakt,
                referenz,
                zeit,
            ] => Some(Self::Versand(Versand {
                probe: Probe::lies(art)?,
                nr: nr.parse().ok()?,
                konto: (*konto).into(),
                kontrakt: kontrakt.parse().ok()?,
                referenz: (*referenz).into(),
                zeit: Zeitpunkt::lies(zeit)?,
            })),
            ["kennung", nr, broker_id, angelegt] => Some(Self::Kennung {
                nr: nr.parse().ok()?,
                broker_id: broker_id.parse().ok()?,
                angelegt: if angelegt.is_empty() {
                    None
                } else {
                    Some(Zeitpunkt::lies(angelegt)?)
                },
            }),
            ["halt", nr, grund] => Some(Self::Halt {
                nr: nr.parse().ok()?,
                grund: Haltgrund::lies(grund)?,
            }),
            [
                art @ ("storno-gesendet"
                | "storno-gesendet-offen"
                | "storno-gesendet-teilgefuellt"
                | "storno-bestaetigt"
                | "fuellstorno-antwort"),
                nr,
                konto,
                referenz,
                broker_id,
                api_order_id,
                client_id,
            ] => {
                let nr = nr.parse().ok()?;
                let kennung = StornoKennung {
                    konto: (*konto).into(),
                    referenz: (*referenz).into(),
                    broker_id: broker_id.parse().ok()?,
                    api_order_id: api_order_id.parse().ok()?,
                    client_id: client_id.parse().ok()?,
                };
                Some(match *art {
                    "storno-gesendet" => Self::StornoGesendet {
                        nr,
                        kennung,
                        teilgefuellt: None,
                    },
                    "storno-gesendet-offen" | "storno-gesendet-teilgefuellt" => {
                        Self::StornoGesendet {
                            nr,
                            kennung,
                            teilgefuellt: Some(*art == "storno-gesendet-teilgefuellt"),
                        }
                    }
                    "storno-bestaetigt" => Self::StornoBestaetigt { nr, kennung },
                    _ => Self::FuellstornoAntwort { nr, kennung },
                })
            }
            ["abgleich", nr, id, status, bargeld, bestand, ausfuehrungen] => {
                let aus = ausfuehrungen
                    .split('|')
                    .filter(|a| !a.is_empty())
                    .map(lies_ausfuehrung)
                    .collect::<Option<_>>()?;
                Some(Self::Abgleich(Abgleich {
                    nr: nr.parse().ok()?,
                    broker_id: id.parse().ok()?,
                    status: lies_status(status)?,
                    bargeld: Cent(bargeld.parse().ok()?),
                    bestand: bestand.parse().ok()?,
                    ausfuehrungen: aus,
                }))
            }
            _ => None,
        }
    }

    fn nr(&self) -> u64 {
        match self {
            Self::Versand(v) => v.nr,
            Self::Kennung { nr, .. }
            | Self::Halt { nr, .. }
            | Self::StornoGesendet { nr, .. }
            | Self::StornoBestaetigt { nr, .. }
            | Self::FuellstornoAntwort { nr, .. } => *nr,
            Self::Abgleich(a) => a.nr,
        }
    }
}

fn kennung(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 80
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

fn lies_ausfuehrung(text: &str) -> Option<(String, Ausfuehrungsbeleg)> {
    let teile: Vec<_> = text.split(',').collect();
    let [id, platz, zeit, stueck, kurs, gebuehr] = teile.as_slice() else {
        return None;
    };
    (kennung(id) && kennung(platz)).then_some(())?;
    Some((
        (*id).into(),
        Ausfuehrungsbeleg {
            platz: (*platz).into(),
            zeit: Zeitpunkt::lies(zeit)?,
            stueck: stueck.parse().ok()?,
            kurs: Cent(kurs.parse().ok()?),
            gebuehr: Cent(gebuehr.parse().ok()?),
        },
    ))
}

// Bei Korrekturen unterscheidet sich die ExecId nur nach dem letzten Punkt.
// https://ibkrcampus.com/docs/tws-api/ref/execution
fn korrektur_ids<'a>(ids: impl IntoIterator<Item = &'a str>) -> bool {
    let mut basis = BTreeSet::new();
    ids.into_iter().any(|id| {
        id.rsplit_once('.').is_some_and(|(stamm, revision)| {
            !revision.is_empty()
                && revision.bytes().all(|b| b.is_ascii_digit())
                && !basis.insert(stamm)
        })
    })
}

impl Haltgrund {
    fn text(self) -> &'static str {
        match self {
            Self::KeineAntwort => "keine-antwort",
            Self::Unvollstaendig => "unvollstaendig",
            Self::KeinEindeutigerAuftrag => "kein-auftrag",
            Self::GebuehrAusstehend => "gebuehr-ausstehend",
            Self::Korrektur => "korrektur",
            Self::Widerspruch => "widerspruch",
            Self::StornoprobeAusgefuehrt => "stornoprobe-ausgefuehrt",
            Self::FuellprobeTeilfuellung => "fuellprobe-teilfuellung",
            Self::FuellprobeStornoUnbestaetigt => "fuellprobe-storno-unbestaetigt",
        }
    }

    fn lies(text: &str) -> Option<Self> {
        [
            Self::KeineAntwort,
            Self::Unvollstaendig,
            Self::KeinEindeutigerAuftrag,
            Self::GebuehrAusstehend,
            Self::Korrektur,
            Self::Widerspruch,
            Self::StornoprobeAusgefuehrt,
            Self::FuellprobeTeilfuellung,
            Self::FuellprobeStornoUnbestaetigt,
        ]
        .into_iter()
        .find(|grund| grund.text() == text)
    }
}

impl Probe {
    fn text(self) -> &'static str {
        match self {
            Self::Kauf => "versuch",
            Self::Storno => "stornoversuch",
            Self::Fuellung => "fuellversuch",
        }
    }

    fn lies(text: &str) -> Option<Self> {
        [Self::Kauf, Self::Storno, Self::Fuellung]
            .into_iter()
            .find(|probe| probe.text() == text)
    }
}

fn status_text(status: KontoStatus) -> &'static str {
    match status {
        KontoStatus::Offen => "offen",
        KontoStatus::Gefuellt => "gefuellt",
        KontoStatus::Abgelehnt => "abgelehnt",
        KontoStatus::Storniert => "storniert",
        KontoStatus::Verfallen => "verfallen",
    }
}

fn lies_status(text: &str) -> Option<KontoStatus> {
    [
        KontoStatus::Offen,
        KontoStatus::Gefuellt,
        KontoStatus::Abgelehnt,
        KontoStatus::Storniert,
        KontoStatus::Verfallen,
    ]
    .into_iter()
    .find(|status| status_text(*status) == text)
}

fn belege_versand(stand: &mut Stand, versand: Versand) -> Result<(), String> {
    let nr = versand.nr;
    let lage = stand.auftrag(nr).ok_or("Pilotauftrag fehlt")?;
    stand.ibkr_papier_ueberschuss(&versand.konto)?;
    let bereit = match versand.probe {
        Probe::Kauf => stand.ibkr_piloten.is_empty(),
        Probe::Storno => stand.letzter_ibkr_pilot().is_none(),
        Probe::Fuellung => {
            stornoprobe_zustand_belegt(stand)
                && zweites_volumen_passt(stand, lage.beleg.limit, lage.beleg.stueck)
        }
    };
    if !bereit
        || !ausgangskonto(stand)
        || u64::try_from(stand.auftraege().len()).ok() != Some(nr)
        || nr != stand.vortage.saturating_add(versand.probe.nr())
        || stand.ibkr_piloten.values().any(|pilot| {
            pilot.versand.konto != versand.konto
                || pilot.versand.referenz == versand.referenz
                || versand.zeit < pilot.versand.zeit
        })
        || lage.zustand != Z::Reserviert
        || lage.beleg.topf != TopfId::A
        || lage.beleg.richtung != Richtung::Kauf
        || lage.beleg.anlass.zwingend()
        || lage.beleg.stopp_bp.is_some()
        || !lage.beleg.nach.is_empty()
        || versand.kontrakt == 0
        || !versand.referenz.strip_prefix("c1-").is_some_and(|hash| {
            hash.len() == 24
                && hash
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        })
        || waehrend_xetra(versand.zeit).is_none()
        || kaufvolumen_passt(&lage.beleg.isin, lage.beleg.limit, lage.beleg.stueck).is_none()
    {
        return Err("IBKR-Versuch passt nicht zur belegten Langfrist-Papierprobe".into());
    }
    stand.melde(nr, &Meldung::Gesendet, None)?;
    stand.setze_versandjahr(nr, versand.zeit.frankfurt_tag());
    stand.ibkr_piloten.insert(
        nr,
        Pilotstand {
            versand,
            broker: None,
            abgleich: None,
            verkaeufe: BTreeMap::new(),
            halt: None,
            storno_versuch: None,
            storno_bestaetigt: false,
            fuellstorno_teilweise: None,
        },
    );
    Ok(())
}

pub(crate) fn anwenden(stand: &mut Stand, text: &str) -> Result<(), String> {
    if let Some(inhalt) = text.strip_prefix("verkaufsabschluss;") {
        return verkauf::anwenden(stand, inhalt);
    }
    if stand
        .letzter_ibkr_pilot()
        .is_some_and(|p| !p.verkaeufe.is_empty())
    {
        return Err("Pilotkauf nach Verkaufsabschluss nicht mehr veränderbar".into());
    }
    kaufeintrag_anwenden(stand, text)
}

fn kaufeintrag_anwenden(stand: &mut Stand, text: &str) -> Result<(), String> {
    let eintrag = Eintrag::lies(text)
        .filter(|e| e.text() == text)
        .ok_or("IBKR-Pilotbeleg unlesbar oder nicht kanonisch")?;
    let nr = eintrag.nr();
    if let Eintrag::Versand(versand) = eintrag {
        return belege_versand(stand, versand);
    }
    let lage = stand.auftrag(nr).ok_or("Pilotauftrag fehlt")?;
    let mut pilot = stand
        .letzter_ibkr_pilot()
        .filter(|p| p.versand.nr == nr)
        .cloned()
        .ok_or("IBKR-Versuch fehlt")?;
    if pilot.halt.is_some_and(Haltgrund::endgueltig) {
        return Err("IBKR-Pilot bleibt endgültig angehalten".into());
    }
    match eintrag {
        Eintrag::Versand(_) => return Err("IBKR-Versuch bereits belegt".into()),
        Eintrag::Kennung {
            broker_id,
            angelegt,
            ..
        } => {
            if broker_id == 0
                || pilot.broker.is_some()
                || stand.ibkr_id_belegt(nr, broker_id)
                || angelegt.is_some_and(|zeit| !pilot.versand.zeit_passt(zeit))
            {
                return Err(
                    "Broker-ID oder ursprüngliche Anlagezeit passt nicht zum Versuch".into(),
                );
            }
            pilot.broker = Some((broker_id, angelegt));
        }
        Eintrag::Halt { grund, .. } => {
            if pilot.halt == Some(grund)
                || grund.fuellprobe_dauerhaft() && pilot.versand.probe != Probe::Fuellung
                || pilot.halt.is_some_and(Haltgrund::fuellprobe_dauerhaft) && !grund.endgueltig()
            {
                return Err("IBKR-Halt bereits belegt oder für diese Probe unzulässig".into());
            }
            if lage.zustand == Z::Gesendet {
                stand.melde(nr, &Meldung::Unbekannt, None)?;
            }
            pilot.halt = Some(grund);
        }
        Eintrag::StornoGesendet {
            kennung,
            teilgefuellt,
            ..
        } => {
            let bereit = match teilgefuellt {
                None => pilot.versand.probe == Probe::Storno && lage.zustand == Z::Angenommen,
                Some(_) => pilot.versand.probe == Probe::Fuellung && lage.zustand == Z::Gesendet,
            };
            if !bereit
                || pilot.halt.is_some()
                || pilot.storno_versuch.is_some()
                || !pilot.broker.is_some_and(|(id, _)| {
                    kennung.passt_zu(&pilot.versand.konto, &pilot.versand.referenz, id)
                })
            {
                return Err("Eigener Stornoversuch passt nicht zur offenen Papierorder".into());
            }
            pilot.storno_versuch = Some(kennung);
            pilot.fuellstorno_teilweise = teilgefuellt;
        }
        Eintrag::StornoBestaetigt { kennung, .. } => {
            if pilot.storno_bestaetigt
                || pilot.storno_versuch.as_ref() != Some(&kennung)
                || !stornozustand_belegt(stand, &pilot)
            {
                return Err("Eigener Storno oder Abgleich ohne Füllung fehlt".into());
            }
            pilot.storno_bestaetigt = true;
        }
        Eintrag::FuellstornoAntwort { kennung, .. } => {
            pilot.bestaetige_fuellstorno(&kennung)?;
        }
        Eintrag::Abgleich(abgleich) => {
            let probenhalt = pilot.halt_nach_abgleich(&abgleich);
            if pilot.abgleich.as_ref() == Some(&abgleich) && pilot.halt == probenhalt {
                return Err("IBKR-Abgleich bereits belegt".into());
            }
            // Mehrere Ausführungen und der Kontostand müssen als Einheit stimmen.
            let mut probe = stand.clone();
            abgleich.anwenden(&mut probe, &pilot)?;
            *stand = probe;
            pilot.abgleich = Some(abgleich);
            pilot.halt = probenhalt;
        }
    }
    stand.ibkr_piloten.insert(nr, pilot);
    Ok(())
}
