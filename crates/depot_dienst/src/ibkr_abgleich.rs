//! Einrichtung und Zeitplan für den lesenden Abgleich mit dem IBKR-Papierjournal.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_auftrag::Praxisprobe;
use depot_journal::{IbkrPapierGeldbewegung, Journal, JournalFehler, Stand};
use depot_kern::ibkr_papier::{
    ABGLEICH_AUSFUEHRUNGEN, ABGLEICH_FELDTRENNER, ABGLEICH_HALTGRUND, ABGLEICH_KONTOSTRUKTUR,
    MAX_AUSFUEHRUNGEN, ausfuehrungs_id_gueltig,
};
use depot_kern::{Boerse, Cent, Datum, TopfId, Zeitpunkt};

use crate::http::{feld, umleitung};
use crate::seiten::{auftrag_knopf, marke};
use crate::werkbank::{Anlass, Art, Dienst, Frueher, Zustand, lies_falls_da, schreibe_ganz};
use crate::zeitplan::{lies_uhrzeit, uhrzeit_text};

mod praxisproben;
pub(super) mod sperrgruende;
pub(super) use praxisproben::Probenstand;

pub(super) const JOURNAL_BELEGT: &str = "Papierjournal ist in Arbeit.";
pub(super) const JOURNAL_UNLESBAR: &str = "Papierjournal nicht lesbar.";
const ZEITPLAN: &str = "abgleich-zeitplan.txt";
const LETZTER_START: &str = "abgleich-zeitplan-start.txt";
const NACHLAUF: &str = "abgleich-nachlauf.txt";
const VORGABE: (u8, u8) = (18, 0);
const JOURNAL: &str = "journal.txt";
const LUECKENDATEN: usize = 5;
const ABWEICHUNG: &str = "Abweichung vom Papierjournal";
const ABWEICHUNG_LAUF: &str = "Abweichung vom IBKR-Papierjournal";
const BARGELD_ABWEICHUNG: &str = "Bargeld weicht vom Papierjournal ab";
const GELDBEWEGUNG_ABGLEICH: &str = "Geldbewegung konnte nicht im Journal gesichert werden";
const HALT_IM_PROTOKOLL: &str = "[IBKR-Papier] Halt: ";
const HALT_BELEGT: &str = "[IBKR-Papier] Abgleichhalt im Journal belegt.";
pub(crate) const GATEWAY_ANMELDUNG: &str = "Gateway-Anmeldung nötig";

fn kontopfad(d: &Dienst) -> Option<(String, PathBuf)> {
    let konto = crate::ibkr_papier::konto(d)?;
    let ordner = d.wurzel.join("daten/ibkr-papier").join(&konto);
    Some((konto, ordner))
}

#[derive(Clone, Copy)]
struct Plan {
    aktiv: bool,
    uhrzeit: (u8, u8),
}

impl Default for Plan {
    fn default() -> Self {
        Self {
            aktiv: false,
            uhrzeit: VORGABE,
        }
    }
}

fn zeitplan(ordner: &Path) -> Result<Plan, String> {
    let Some(text) = lies_falls_da(&ordner.join(ZEITPLAN))? else {
        return Ok(Plan::default());
    };
    let unlesbar = || "IBKR-Abgleichszeitplan unlesbar".to_owned();
    let (status, zeit) = text
        .strip_suffix('\n')
        .and_then(|t| t.split_once(';'))
        .ok_or_else(unlesbar)?;
    let aktiv = match status {
        "an" => true,
        "aus" => false,
        _ => return Err(unlesbar()),
    };
    let uhrzeit = lies_uhrzeit(zeit).ok_or_else(unlesbar)?;
    Ok(Plan { aktiv, uhrzeit })
}

#[derive(Default)]
struct Nachweis {
    tage: BTreeSet<Datum>,
    halttage: BTreeSet<Datum>,
    erster_tag: Option<Datum>,
    letzter: Option<(Datum, bool)>,
    letzter_erfolg: Option<Datum>,
    letzter_halt: Option<(Datum, Option<String>)>,
    kontostruktur: Option<(Datum, Option<String>)>,
    ausfuehrungstage: BTreeMap<Datum, (Zeitpunkt, usize)>,
    letzter_ausfuehrungsfehler: Option<(Datum, String)>,
    journalbargeld: Option<Cent>,
    ueberschuss: Cent,
    praxisproben: Option<(Praxisprobe, Praxisprobe)>,
    wiederanlauf_abdruck: Option<String>,
}

impl Nachweis {
    fn probenstand(&self) -> Probenstand {
        match self.praxisproben {
            Some((storno, fuellung)) => Probenstand::Gelesen(storno, fuellung),
            None => Probenstand::NichtPruefbar("Papierjournal fehlt."),
        }
    }

    fn eingerichtet(&self) -> bool {
        self.journalbargeld.is_some()
    }
}

fn im_ausfuehrungsfenster(tag: Datum, zeit: Zeitpunkt) -> bool {
    zeit.frankfurt_tag() == Some(tag)
        && Boerse::Xetra.handelstag(tag)
        && Boerse::Xetra
            .schluss(tag)
            .is_some_and(|schluss| zeit > schluss)
}

fn plan_vor_ausfuehrungsfenster(plan: Plan, jetzt: Zeitpunkt) -> bool {
    plan.aktiv
        && jetzt.frankfurt_tag().is_some_and(|tag| {
            Zeitpunkt::frankfurt(tag, plan.uhrzeit.0, plan.uhrzeit.1, 0)
                .zip(Boerse::Xetra.schluss(tag))
                .is_some_and(|(zeit, schluss)| zeit <= schluss)
        })
}

fn sicherer_grund(code: &str) -> Option<String> {
    let text = match code {
        "gateway" => "Gateway-Abruf fehlgeschlagen",
        "zeitfenster" => "Abrufzeit oder Gateway-Tagesgrenze ungeklärt",
        "daten" => "Broker-Daten fehlen oder sind ungültig",
        "zuordnung" => "Kontraktzuordnung fehlt oder ist ungültig",
        "abgleich" => ABWEICHUNG,
        "bargeld" => BARGELD_ABWEICHUNG,
        "geldbewegung" => GELDBEWEGUNG_ABGLEICH,
        _ => return None,
    };
    Some(text.to_owned())
}

fn struktur(text: &str) -> Option<String> {
    matches!(
        text,
        "Einzelkonto"
            | "Gemeinschaftskonto"
            | "Treuhandkonto"
            | "Organisationskonto"
            | "Partnerschaftskonto"
    )
    .then(|| text.to_owned())
}

fn ausfuehrungsnachweis(tag: Datum, text: &str) -> Option<(Zeitpunkt, usize)> {
    let mut felder = text.split(' ');
    let zeit = Zeitpunkt::lies(felder.next()?)?;
    if !im_ausfuehrungsfenster(tag, zeit) {
        return None;
    }
    let anzahl = felder.next()?.parse::<usize>().ok()?;
    if anzahl > MAX_AUSFUEHRUNGEN {
        return None;
    }
    let mut ids = BTreeSet::new();
    for id in felder {
        if ids.len() == anzahl || !ausfuehrungs_id_gueltig(id) || !ids.insert(id) {
            return None;
        }
    }
    (ids.len() == anzahl).then_some((zeit, anzahl))
}

impl Nachweis {
    fn beobachte(&mut self, tag: Datum, text: &str) {
        let Some(ok) = depot_journal::papierabgleich::ergebnis(text) else {
            return;
        };
        if Boerse::Xetra.handelstag(tag) {
            self.erster_tag = Some(self.erster_tag.map_or(tag, |erster| erster.min(tag)));
            if ok {
                self.tage.insert(tag);
            }
        }
        self.letzter = Some((tag, ok));
        if ok {
            self.letzter_erfolg = Some(tag);
        } else {
            self.halttage.insert(tag);
            self.letzter_halt = Some((tag, None));
        }
        for teil in text.split(ABGLEICH_FELDTRENNER).skip(1) {
            if let Some(text) = teil.strip_prefix(ABGLEICH_KONTOSTRUKTUR) {
                self.kontostruktur = Some((tag, struktur(text)));
            } else if let Some(text) = teil.strip_prefix(ABGLEICH_AUSFUEHRUNGEN) {
                if let Some(beleg) = ausfuehrungsnachweis(tag, text) {
                    self.ausfuehrungstage.insert(tag, beleg);
                } else if let Some(grund) = text.strip_prefix("fehlt ").and_then(sicherer_grund) {
                    self.letzter_ausfuehrungsfehler = Some((tag, grund));
                }
            } else if !ok && let Some(code) = teil.strip_prefix(ABGLEICH_HALTGRUND) {
                self.letzter_halt = Some((tag, sicherer_grund(code)));
            }
        }
    }

    fn letzte_abgleichluecke(&self, heute: Datum) -> Option<Datum> {
        // Heute kann der Abgleich noch eintreffen. Ein Halt hat einen eigenen Eintrag.
        let erster = self.erster_tag?;
        std::iter::successors(heute.plus_tage(-1), |tag| tag.plus_tage(-1))
            .take_while(|tag| *tag > erster)
            .find(|tag| {
                Boerse::Xetra.handelstag(*tag)
                    && !self.tage.contains(tag)
                    && !self.halttage.contains(tag)
            })
    }

    fn ausfuehrungsluecken(&self, jetzt: Zeitpunkt) -> (usize, Vec<Datum>) {
        let mut anzahl: usize = 0;
        let mut daten = VecDeque::new();
        let (Some(mut tag), Some(heute)) = (self.erster_tag, jetzt.frankfurt_tag()) else {
            return (anzahl, Vec::new());
        };
        while tag < heute || im_ausfuehrungsfenster(tag, jetzt) {
            if Boerse::Xetra.handelstag(tag) && !self.ausfuehrungstage.contains_key(&tag) {
                anzahl = anzahl.saturating_add(1);
                if daten.len() == LUECKENDATEN {
                    daten.pop_front();
                }
                daten.push_back(tag);
            }
            let Some(folgetag) = tag.plus_tage(1) else {
                break;
            };
            tag = folgetag;
        }
        (anzahl, daten.into())
    }
}

fn nachweis(ordner: &Path, konto: &str) -> Result<Nachweis, depot_journal::JournalFehler> {
    let pfad = ordner.join(JOURNAL);
    if !Journal::eingerichtet(&pfad)? {
        return Ok(Nachweis::default());
    }
    Journal::pruefe_lesend(&pfad, |stand| nachweis_aus_stand(stand, konto))?
}

fn nachweis_aus_stand(stand: &Stand, konto: &str) -> Result<Nachweis, JournalFehler> {
    let ueberschuss = stand
        .ibkr_papier_ueberschuss(konto)
        .map_err(|grund| JournalFehler::Abgelehnt(grund.into()))?;
    let mut n = Nachweis {
        journalbargeld: stand
            .toepfe()
            .get(&depot_kern::TopfId::A)
            .map(depot_kern::Topf::bargeld),
        ueberschuss,
        praxisproben: Some(stand.ibkr_praxisproben(konto)),
        ..Nachweis::default()
    };
    for (tag, text) in stand.beobachtungen() {
        n.beobachte(*tag, text);
    }
    Ok(n)
}

type Abschluss = (Datum, Option<SystemTime>);

fn anzeigenachweis(
    d: &Dienst,
    konto: &str,
    ordner: &Path,
) -> Result<(Nachweis, Option<Abschluss>), JournalFehler> {
    let pfad = ordner.join(JOURNAL);
    if !Journal::eingerichtet(&pfad)? {
        return Ok((Nachweis::default(), None));
    }
    let mut cache = d
        .papierabgleich_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (stand, _) = cache.lesen(&pfad, u64::MAX)?;
    let mut n = nachweis_aus_stand(stand, konto)?;
    let papier = Bereich::<Papier>::laden(&d.wurzel.join("daten"))
        .ok()
        .filter(|papier| papier.konto() == konto);
    n.wiederanlauf_abdruck = papier
        .as_ref()
        .filter(|_| zeitplan(ordner).is_ok_and(|plan| plan.aktiv))
        .and_then(|papier| depot_journal::papierabgleich::wiederanlauf_abdruck(papier).ok());
    let abschluss = papier
        .as_ref()
        .and_then(|papier| depot_journal::papierabgleich::aktueller_abschluss(papier, stand));
    Ok((n, abschluss))
}

#[derive(Debug)]
pub(crate) struct PapierdepotStand {
    pub(crate) bargeld: Option<Cent>,
    pub(super) kauf: depot_journal::papierkauf::Kaufstand,
}

impl PapierdepotStand {
    pub(super) fn ohne_journal(daten: &Path, jetzt: Zeitpunkt) -> Self {
        Self {
            bargeld: None,
            kauf: depot_journal::papierkauf::status(daten, None, jetzt, None),
        }
    }
}

pub(crate) fn papierdepot_stand(
    d: &Dienst,
    konto: &str,
    jetzt: Zeitpunkt,
) -> Result<PapierdepotStand, JournalFehler> {
    let daten = d.wurzel.join("daten");
    let pfad = daten.join("ibkr-papier").join(konto).join(JOURNAL);
    if !Journal::eingerichtet(&pfad)? {
        return Ok(PapierdepotStand::ohne_journal(&daten, jetzt));
    }
    let rahmen = jetzt.frankfurt_tag().and_then(|tag| {
        if depot_kern::ibkr_papier::kontonummer_gueltig(konto)
            && matches!(Journal::eingerichtet(&daten.join(JOURNAL)), Ok(true))
        {
            crate::anzeige::journal_lesend(d, |s| {
                s.jahresrahmen(
                    depot_journal::ki_einstellungen::KiKontobereich::Papier,
                    konto,
                    tag,
                )
            })
            .ok()
        } else {
            depot_journal::jahresrahmen::papierrahmen_laden(&daten, konto, tag).ok()
        }
    });
    let mut cache = d
        .papierabgleich_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (stand, _) = cache.lese_anzeige(&pfad, u64::MAX)?;
    stand
        .ibkr_papier_ueberschuss(konto)
        .map_err(|grund| JournalFehler::Abgelehnt(grund.into()))?;
    Ok(PapierdepotStand {
        bargeld: stand
            .toepfe()
            .get(&TopfId::A)
            .map(depot_kern::Topf::bargeld),
        kauf: depot_journal::papierkauf::status(&daten, Some(stand), jetzt, rahmen),
    })
}

pub(crate) fn papierprobe_faellig(d: &Dienst, jetzt: Zeitpunkt) -> Option<()> {
    probenbedingung(d, jetzt).ok().map(|_| ())
}

/// Dieselben lokalen Bedingungen für Zeitplan und Bericht. Kein Brokerzugriff.
pub(crate) fn probenbedingung(d: &Dienst, jetzt: Zeitpunkt) -> Result<&'static str, &'static str> {
    use depot_journal::ibkr_auftrag::Papierschritt;
    let daten = d.wurzel.join("daten");
    let papier = Bereich::<Papier>::laden(&daten)
        .map_err(|_| "Papierkonto nicht lesbar oder nicht zugeordnet")?;
    let ordner = daten.join("ibkr-papier").join(papier.konto());
    if !zeitplan(&ordner)
        .map_err(|_| "Papierabgleichsplan nicht lesbar")?
        .aktiv
    {
        return Err("Papierabgleichsplan aus");
    }
    depot_journal::ibkr_kontobestaetigung::lesen(&papier)
        .map_err(|_| "Papierkontobestätigung nicht lesbar")?
        .ok_or("Papierkontobestätigung fehlt")?;
    let mut cache = d
        .papierabgleich_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (stand, _) = cache
        .lesen(&ordner.join(JOURNAL), u64::MAX)
        .map_err(|_| "Papierjournal nicht lesbar")?;
    let naechster = match stand.papierschritt(papier.konto()) {
        Some(Papierschritt::NurLesen) => return Ok("nur lesender Wiederanlauf"),
        Some(Papierschritt::Storno) => "Storno",
        Some(Papierschritt::Fuellung) => "Füllung",
        None => return Err("Journal lässt keine weitere Probe zu"),
    };
    depot_journal::bereichshalt::pruefe(&daten, &daten)
        .map_err(|_| "Halt oder Haltstatus unklar")?;
    depot_journal::papierabgleich::aktueller_abschluss(&papier, stand)
        .ok_or("aktueller Abschlussabgleich fehlt")?;
    probenfenster(jetzt)?;
    Ok(naechster)
}

fn probenfenster(jetzt: Zeitpunkt) -> Result<(), &'static str> {
    let (tag, h, m, ..) = jetzt.in_frankfurt().ok_or("Ortszeit unklar")?;
    if !Boerse::Xetra.handelstag(tag) {
        return Err("kein Xetra-Handelstag");
    }
    if (h, m) < (9, 20) {
        return Err("vor 09:20 Uhr in Frankfurt");
    }
    if Boerse::Xetra
        .schluss(tag)
        .and_then(|t| t.sekunden_seit(jetzt))
        .is_none_or(|s| s < 600)
    {
        return Err("Probenfenster beendet oder Börsenschluss unklar");
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn probenfenster_nur_im_zulaessigen_zeitraum() -> Result<(), &'static str> {
    for (zeit, erlaubt) in [
        ("2026-12-21T08:19:59Z", false),
        ("2026-12-21T08:20:00Z", true),
        ("2026-12-21T16:25:00Z", true),
        ("2026-12-21T16:25:01Z", false),
        ("2026-12-21T17:24:51Z", false),
        ("2026-12-20T10:00:00Z", false),
    ] {
        assert_eq!(
            probenfenster(Zeitpunkt::lies(zeit).ok_or("Testzeit")?).is_ok(),
            erlaubt,
            "{zeit}"
        );
    }
    Ok(())
}

/// Liest die Grundlage eines nötigen Wiederanlaufs, ohne die Werkbank zu sperren.
/// Der letzte erfolgreiche Papierabruf dient nur als Signal für einen erneuten Versuch.
pub(crate) fn dienststart_noetig(d: &Dienst) -> Option<(String, Option<Zeitpunkt>)> {
    let daten = d.wurzel.join("daten");
    depot_journal::bereichshalt::pruefe(&daten, &daten).ok()?;
    let papier = Bereich::<Papier>::laden(&daten).ok()?;
    let konto = papier.konto();
    let ordner = daten.join("ibkr-papier").join(konto);
    if !zeitplan(&ordner).ok()?.aktiv {
        return None;
    }
    let abdruck = depot_journal::papierabgleich::wiederanlauf_abdruck(&papier).ok()?;
    let mut cache = d
        .papierabgleich_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (stand, _) = cache.lesen(&ordner.join(JOURNAL), u64::MAX).ok()?;
    if !stand.toepfe().contains_key(&depot_kern::TopfId::A)
        || stand.ibkr_papier_ueberschuss(konto).is_err()
        || depot_journal::papierabgleich::aktueller_abschluss(&papier, stand).is_some()
    {
        return None;
    }
    let abruf = depot_journal::ibkr_abruf::lesen(&d.wurzel, konto)
        .ok()
        .flatten()
        .filter(|abruf| !abruf.fehlgeschlagen)
        .and_then(|abruf| abruf.erfolg.map(|(zeit, _)| zeit));
    Some((abdruck, abruf))
}

/// Die Updatesperre benötigt auch bereits gestartete Termine. Der Blick auf
/// den Plan darf weder einen Start vermerken noch den Nachlauf verbrauchen.
#[derive(Default)]
pub(crate) struct Abgleichszeiten {
    pub termin: Option<(u8, u8)>,
    pub nachlauf: Option<Zeitpunkt>,
}

pub(crate) fn abgleichszeiten(d: &Dienst, tag: Datum) -> Result<Abgleichszeiten, String> {
    let Some((_, ordner)) = kontopfad(d) else {
        return Ok(Abgleichszeiten::default());
    };
    let plan = zeitplan(&ordner)?;
    if !plan.aktiv {
        return Ok(Abgleichszeiten::default());
    }
    let nachlauf = lies_falls_da(&ordner.join(NACHLAUF))?.and_then(|text| nachlauf_ab(tag, &text));
    Ok(Abgleichszeiten {
        termin: Some(plan.uhrzeit),
        nachlauf,
    })
}

/// Der im eigenen Abgleichszeitplan vorgesehene Termin; Lesen merkt keinen Start vor.
pub(crate) fn naechster_termin(d: &Dienst, heute: Datum) -> Option<(Datum, (u8, u8))> {
    let (_, ordner) = kontopfad(d)?;
    let plan = zeitplan(&ordner).ok()?;
    if !plan.aktiv || !Journal::eingerichtet(&ordner.join(JOURNAL)).ok()? {
        return None;
    }
    let letzter_start = lies_falls_da(&ordner.join(LETZTER_START)).ok()?;
    let letzter_start = match letzter_start.as_deref() {
        Some(text) => Some(Datum::lies(text.strip_suffix('\n')?)?),
        None => None,
    };
    let mut tag = heute;
    for _ in 0..8 {
        if Boerse::Xetra.handelstag(tag) && letzter_start.is_none_or(|letzter| letzter < tag) {
            return Some((tag, plan.uhrzeit));
        }
        tag = crate::zeitplan::tag_danach(tag)?;
    }
    None
}

// Nur ein heutiger Planstart darf einen Nachlauf auslösen. Alte Startvermerke
// ohne Uhrzeit sowie beschädigte oder verbrauchte Vermerke bleiben gesperrt.
fn nachlauf_ab(tag: Datum, text: &str) -> Option<Zeitpunkt> {
    let start = Zeitpunkt::aus_sekunden(text.strip_suffix('\n')?.parse().ok()?)?;
    if start.frankfurt_tag()? != tag || !Boerse::Xetra.handelstag(tag) {
        return None;
    }
    let basis = start.max(Boerse::Xetra.schluss(tag)?);
    let ab = Zeitpunkt::aus_sekunden(basis.sekunden().checked_add(900)?)?;
    (ab.frankfurt_tag()? == tag).then_some(ab)
}

fn nachlauf_einmal(ordner: &Path, tag: Datum, jetzt: Zeitpunkt, journal: &Nachweis) -> bool {
    let pfad = ordner.join(NACHLAUF);
    let Ok(Some(text)) = lies_falls_da(&pfad) else {
        return false;
    };
    if !journal.eingerichtet()
        || jetzt.frankfurt_tag() != Some(tag)
        || nachlauf_ab(tag, &text).is_none_or(|ab| jetzt < ab)
    {
        return false;
    }
    // Der Dienst hält die Auftragssperre. Vor dem Einreihen dauerhaft verbrauchen.
    schreibe_ganz(&pfad, "erledigt\n").is_ok() && !journal.ausfuehrungstage.contains_key(&tag)
}

pub(crate) fn zum_zeitplan_faellig(d: &Dienst, jetzt: Zeitpunkt) -> bool {
    let Some((tag, stunde, minute, ..)) = jetzt.in_frankfurt() else {
        return false;
    };
    if !Boerse::Xetra.handelstag(tag) {
        return false;
    }
    let Some((konto, ordner)) = kontopfad(d) else {
        return false;
    };
    if !zeitplan(&ordner).is_ok_and(|u| u.aktiv && (stunde, minute) >= u.uhrzeit) {
        return false;
    }
    let vermerk = ordner.join(LETZTER_START);
    let heute = format!("{tag}\n");
    let Ok(alt) = lies_falls_da(&vermerk) else {
        return false;
    };
    if alt.as_ref() == Some(&heute) {
        let Ok(Some(text)) = lies_falls_da(&ordner.join(NACHLAUF)) else {
            return false;
        };
        let daten = d.wurzel.join("daten");
        if nachlauf_ab(tag, &text).is_none_or(|ab| jetzt < ab)
            || depot_journal::bereichshalt::pruefe(&daten, &daten).is_err()
        {
            return false;
        }
        return nachweis(&ordner, &konto).is_ok_and(|j| nachlauf_einmal(&ordner, tag, jetzt, &j));
    }
    if alt.is_some_and(|text| {
        text.strip_suffix('\n')
            .and_then(Datum::lies)
            .is_none_or(|t| t >= tag)
    }) {
        return false;
    }
    let Ok(journal) = nachweis(&ordner, &konto) else {
        return false;
    };
    let schon_belegt = journal.tage.contains(&tag)
        && (!im_ausfuehrungsfenster(tag, jetzt) || journal.ausfuehrungstage.contains_key(&tag));
    if !journal.eingerichtet() || schreibe_ganz(&vermerk, &heute).is_err() {
        return false;
    }
    let _ = schreibe_ganz(&ordner.join(NACHLAUF), &format!("{}\n", jetzt.sekunden()));
    !schon_belegt
}

fn zurueck(meldung: &str) -> Vec<u8> {
    umleitung(&format!(
        "/papier/einrichtung?ibkrabgleich={meldung}#ibkr-abgleich"
    ))
}

pub(crate) fn speichern(d: &Dienst, felder: &[(String, String)], jetzt: Zeitpunkt) -> Vec<u8> {
    let vorher = feld(felder, "vorher");
    let rueckmeldung = |meldung| {
        if vorher.is_some() {
            umleitung(&format!(
                "/papier/einrichtung?ibkrabgleich={meldung}#ibkr-abgleichszeitplan"
            ))
        } else {
            zurueck(meldung)
        }
    };
    let z = d.sperre();
    let Some((konto, ordner)) = kontopfad(d) else {
        return rueckmeldung("konto");
    };
    if d.update_offen() || z.neustart || z.auftrag_stand(Art::Update).is_some() {
        return rueckmeldung("belegt");
    }
    let (aktiv, zeit) = if let Some(vorher) = vorher {
        if !z.zeitplan.an
            || feld(felder, "kontoabdruck") != Some(kontoabdruck(d, &konto).as_str())
            || !zeitplan(&ordner).is_ok_and(|plan| {
                uhrzeit_text(plan.uhrzeit) == vorher && plan_vor_ausfuehrungsfenster(plan, jetzt)
            })
        {
            return rueckmeldung("geaendert");
        }
        (true, VORGABE)
    } else {
        let Some(zeit) = feld(felder, "uhrzeit").and_then(lies_uhrzeit) else {
            return rueckmeldung("uhrzeit");
        };
        (feld(felder, "aktiv") == Some("ja"), zeit)
    };
    if aktiv && !nachweis(&ordner, &konto).is_ok_and(|n| n.eingerichtet()) {
        return rueckmeldung("journal");
    }
    let status = if aktiv { "an" } else { "aus" };
    let text = format!("{status};{}\n", uhrzeit_text(zeit));
    match schreibe_ganz(&ordner.join(ZEITPLAN), &text) {
        Ok(()) => rueckmeldung("gespeichert"),
        Err(_) => rueckmeldung("schreibfehler"),
    }
}

pub(crate) fn starten(d: &Dienst, art: Art, jetzt: Zeitpunkt) -> Vec<u8> {
    let Some((konto, ordner)) = kontopfad(d) else {
        return zurueck("konto");
    };
    if art == Art::IbkrAbgleich && !nachweis(&ordner, &konto).is_ok_and(|n| n.eingerichtet()) {
        return zurueck("journal");
    }
    if d.update_offen() || d.von_hand(art, jetzt).is_err() {
        return zurueck("belegt");
    }
    zurueck("eingereiht")
}

fn nachweise_anzeigen(s: &mut String, n: &Nachweis, jetzt: Zeitpunkt) {
    use depot_lage::{datum_text, html::maskiere};

    match n.letzter_erfolg {
        Some(tag) => {
            let _ = write!(
                s,
                "<p>Letzter erfolgreicher Journalabgleich am {}.</p>",
                datum_text(tag)
            );
        }
        None => s.push_str("<p>Noch kein erfolgreicher Journalabgleich belegt.</p>"),
    }
    if let Some((tag, grund)) = &n.letzter_halt {
        let grund = grund.as_deref().unwrap_or("Grund nicht protokolliert");
        let _ = write!(
            s,
            "<p>Letzter Halt am {} · {}.</p>",
            datum_text(*tag),
            maskiere(grund)
        );
    }

    s.push_str("<h4>IBKR-Ausführungen</h4>");
    let letzter_abruf = n
        .ausfuehrungstage
        .last_key_value()
        .and_then(|(&tag, &(zeit, anzahl))| {
            let (_, stunde, minute, sekunde, _) = zeit.in_frankfurt()?;
            Some((tag, stunde, minute, sekunde, anzahl))
        });
    match letzter_abruf {
        Some((tag, stunde, minute, sekunde, anzahl)) => {
            let einheit = if anzahl == 1 {
                "sichtbare Ausführungsmeldung"
            } else {
                "sichtbare Ausführungsmeldungen"
            };
            let _ = write!(
                s,
                "<p>Letzter belegter Ausführungsabruf für diesen API-Client am {} · \
                 Stand {stunde:02}:{minute:02}:{sekunde:02} Uhr (Frankfurter Zeit) · {anzahl} {einheit}.</p>",
                datum_text(tag)
            );
        }
        None => {
            s.push_str("<p>Ausführungsabruf nach Xetra-Schluss nicht belegt.</p>");
        }
    }
    let (luecken, letzte_luecken) = n.ausfuehrungsluecken(jetzt);
    if luecken > 0 {
        let gezeigt = letzte_luecken.len();
        let tage = letzte_luecken
            .into_iter()
            .map(datum_text)
            .collect::<Vec<_>>()
            .join(", ");
        let einheit = if luecken == 1 {
            "Xetra-Handelstag"
        } else {
            "Xetra-Handelstage"
        };
        let zusatz = if luecken > gezeigt {
            format!(" · letzte {gezeigt}")
        } else {
            String::new()
        };
        let _ = write!(
            s,
            "<p>Fehlender Ausführungsabruf · {luecken} {einheit}{zusatz} ({tage}). Frühere Lücken bleiben sichtbar und sperren allein keine Echtgeldfreigabe.</p>"
        );
    }
    if let Some((tag, grund)) = &n.letzter_ausfuehrungsfehler {
        let _ = write!(
            s,
            "<p>Letzter offener Ausführungsnachweis am {} · {}.</p>",
            datum_text(*tag),
            maskiere(grund)
        );
    }
    s.push_str("<p>Abdeckung des gesamten IBKR-Kontos · nicht belegt.</p>");

    s.push_str("<h4>IBKR-Konto und weitere Nachweise</h4>");
    if let Some((tag, struktur)) = &n.kontostruktur {
        let struktur = struktur.as_deref().unwrap_or("nicht belegt");
        let _ = write!(
            s,
            "<p>Kontostruktur laut IBKR · {} · Abruf am {}.</p>",
            maskiere(struktur),
            datum_text(*tag)
        );
    } else {
        s.push_str("<p>Kontostruktur laut IBKR · nicht belegt.</p>");
    }
    s.push_str(
        "<h4>Weitere Kontonachweise</h4><ul>\
         <li>Handelsrechte</li><li>Kommissionen und Kostenquote</li><li>Valuta der Buchungen</li>\
         <li>Teilfüllungen, Korrekturen und Wiederanlauf beim Orderversand</li>\
         </ul>",
    );
}

fn weg_zum_echtgeld(
    s: &mut String,
    proben: Probenstand,
    verlauf: Option<(&Nachweis, Zeitpunkt)>,
    abnahme: Option<bool>,
) {
    s.push_str("<section id=\"echtgeld-nachweise\"><h4>Weg zum Echtgeld</h4>");
    proben.kurz(s);
    s.push_str(
        "<details id=\"ibkr-abgleich-details\"><summary id=\"ibkr-abgleich-details-knopf\">Details zum Papierabgleich</summary>\
         <h4>Offene Schritte</h4><dl>",
    );
    proben.schritte(s);
    s.push_str(r#"<dt id="papierpraxis">Praxis im Papierhandel</dt><dd>Fünf aufeinanderfolgende Xetra-Handelstage ohne Halt sind gesondert nachzuweisen. Ein Tagesabgleich allein belegt diese Reihe nicht.</dd>"#);
    let technisch = if abnahme.is_some() {
        "Belegt"
    } else {
        "Ausstehend"
    };
    let persoenlich = if abnahme == Some(true) {
        "Gültig"
    } else {
        "Ausstehend"
    };
    let _ = write!(
        s,
        "<dt>Technische Abnahme</dt><dd>{technisch}</dd>\
         <dt>Deine Echtgeldfreigabe</dt><dd>{persoenlich}</dd></dl>\
         <p><a href=\"/aufgaben/erstfreigabe\">Nachweise und Erstfreigabe</a> · <a href=\"/aufgaben#echtgeld-ki-budget\">Echtgeld-KI-Budget</a></p>",
    );
    if let Some((n, jetzt)) = verlauf
        && n.eingerichtet()
    {
        nachweisdetails(n, jetzt, s);
    }
    s.push_str("</details></section>");
}

#[test]
fn papierziele_liegen_in_den_nachweisen() {
    let html =
        proben_details_fuer_test(Probenstand::Gelesen(Praxisprobe::Offen, Praxisprobe::Offen));
    for id in ["ibkr-abgleich-details", "papierpraxis"] {
        assert_eq!(html.matches(&format!(r#"id="{id}""#)).count(), 1);
    }
}

#[cfg(test)]
pub(super) fn proben_details_fuer_test(proben: Probenstand) -> String {
    let mut html = String::new();
    weg_zum_echtgeld(&mut html, proben, None, None);
    html
}

pub(crate) fn status(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let (aktion, hilfe, nachweise) = pruefungsstand(d, jetzt);
    format!("{aktion}{hilfe}{nachweise}")
}

fn abgleichhilfe(abweichung: bool, aktion: &str, geoeffnet: bool, titel: &str) -> String {
    let schritt = if abweichung {
        "Prüfe bei unklarer Ursache die Kontoaktivität seit dem letzten erfolgreichen Abgleich im IBKR Client Portal."
    } else {
        "Bei einem Verbindungsfehler melde dich im IB Gateway für Papiergeld an. Starte dann den Abgleich erneut."
    };
    let offen = if geoeffnet { " open" } else { "" };
    format!(
        "<details id=\"papierabgleich-hilfe\" class=\"papierabgleich-hilfe\"{offen}>\
         <summary id=\"papierabgleich-hilfe-knopf\">{titel}</summary>\
         <div id=\"papierabgleich-hilfe-inhalt\" tabindex=\"-1\"><p>{schritt}</p>{aktion}</div></details>"
    )
}

pub(crate) fn kontoabdruck(d: &Dienst, konto: &str) -> String {
    depot_kern::abdruck::sha256_hex(format!("{};{konto}", d.token).as_bytes())
}

fn geldbewegung_formular(d: &Dienst, z: &crate::werkbank::Zustand, konto: &str) -> String {
    if z.auftrag_stand(Art::IbkrGeldbewegung).is_some()
        || z.neustart
        || z.auftrag_stand(Art::Update).is_some()
    {
        return auftrag_knopf(
            &d.token,
            z,
            Art::IbkrGeldbewegung,
            "Geldbewegung prüfen",
            false,
        );
    }
    format!(
        "<form id=\"geldbewegung\" method=\"post\" action=\"/ibkr-papier-geldbewegung\" data-aenderungen>\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"kontoabdruck\" value=\"{}\">\
         <div class=\"formularfelder\">\
         <label>Datum <input name=\"datum\" type=\"date\" required></label>\
         <label>Art <select name=\"richtung\" required><option value=\"\">Wählen</option>\
         <option value=\"ein\">Einzahlung</option><option value=\"aus\">Auszahlung</option></select></label>\
         <label>Betrag in EUR <input name=\"betrag\" inputmode=\"decimal\" placeholder=\"125,00\" required></label>\
         <label>IBKR-Belegreferenz <input name=\"referenz\" autocomplete=\"off\" maxlength=\"128\" required></label>\
         </div><button type=\"submit\">Prüfen und übernehmen</button></form>",
        depot_lage::html::maskiere(&d.token),
        kontoabdruck(d, konto),
    )
}

fn euro_betrag(text: &str) -> Option<Cent> {
    let text = text.trim();
    let (euro, bruch) = if let Some((gruppen, bruch)) = text.split_once(',') {
        let mut gruppen = gruppen.split('.');
        let erste = gruppen.next()?;
        let mut euro = erste.to_owned();
        if erste.is_empty() || (gruppen.clone().next().is_some() && erste.len() > 3) {
            return None;
        }
        for gruppe in gruppen {
            if gruppe.len() != 3 {
                return None;
            }
            euro.push_str(gruppe);
        }
        (euro, Some(bruch))
    } else if let Some((euro, bruch)) = text.split_once('.') {
        (euro.to_owned(), Some(bruch))
    } else {
        (text.to_owned(), None)
    };
    if euro.is_empty() || !euro.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let cent = match bruch {
        None => 0,
        Some(bruch) if bruch.len() <= 2 && bruch.bytes().all(|b| b.is_ascii_digit()) => {
            let cent = bruch.parse::<i64>().ok()?;
            if bruch.len() == 1 {
                cent.checked_mul(10)?
            } else {
                cent
            }
        }
        Some(_) => return None,
    };
    Cent::euro(euro.parse().ok()?)?
        .checked_add(Cent(cent))
        .filter(|betrag| *betrag > Cent::NULL)
}

pub(crate) fn geldbewegung_bestaetigen(
    d: &Dienst,
    felder: &[(String, String)],
    jetzt: Zeitpunkt,
) -> Vec<u8> {
    let fehler = crate::seiten::fehler;
    let Some(tag) = feld(felder, "datum")
        .and_then(Datum::lies)
        .filter(|tag| jetzt.frankfurt_tag().is_some_and(|heute| *tag <= heute))
    else {
        return fehler(400, "Trage das Datum vom IBKR-Beleg ein.");
    };
    let Some(betrag) = feld(felder, "betrag").and_then(euro_betrag) else {
        return fehler(
            400,
            "Trage den positiven EUR-Betrag mit höchstens zwei Nachkommastellen ein.",
        );
    };
    let betrag = match feld(felder, "richtung") {
        Some("ein") => betrag,
        Some("aus") => {
            let Some(betrag) = Cent::NULL.checked_sub(betrag) else {
                return fehler(400, "Der EUR-Betrag ist zu groß.");
            };
            betrag
        }
        _ => return fehler(400, "Wähle Einzahlung oder Auszahlung."),
    };
    let Ok(bewegung) =
        IbkrPapierGeldbewegung::neu(tag, betrag, feld(felder, "referenz").unwrap_or_default())
    else {
        return fehler(400, "Prüfe die IBKR-Belegreferenz.");
    };
    if d.update_offen() {
        return fehler(409, "Warte, bis das Update beendet ist.");
    }
    match d.ibkr_geldbewegung(feld(felder, "kontoabdruck").unwrap_or_default(), &bewegung) {
        Ok(()) => umleitung("/papier/einrichtung#papierabgleich-hilfe"),
        Err(grund) => fehler(409, grund),
    }
}

fn neustart_aktion(d: &Dienst, z: &crate::werkbank::Zustand, konto: &str) -> String {
    use depot_journal::ibkr_neustart;
    use depot_kern::messlatte::ibkr::LANGFRIST;
    use depot_lage::html::maskiere;
    let daten = d.wurzel.join("daten");
    if !ibkr_neustart::moeglich(&daten, konto) {
        return String::new();
    }
    if let Some(art) = [Art::IbkrNeustart, Art::IbkrNeustartVorschau]
        .into_iter()
        .find(|&art| z.auftrag_stand(art).is_some())
    {
        return auftrag_knopf(&d.token, z, art, art.name(), false);
    }
    let mut rueckmeldung = String::new();
    if let Some(letzter) = z.verlauf.iter().find(|a| {
        matches!(a.art, Art::IbkrNeustart | Art::IbkrNeustartVorschau)
            && a.nr >= z.ibkr_pruefung_ab_nr
    }) && letzter.erfolg == Some(false)
    {
        if letzter.art == Art::IbkrNeustart
            && letzter
                .protokoll
                .iter()
                .any(|zeile| zeile.ends_with(ibkr_neustart::WECHSEL_BELEGT))
        {
            rueckmeldung = format!(
                "<p class=\"offen\" role=\"status\">{}</p>",
                ibkr_neustart::WECHSEL_BELEGT
            );
        } else {
            return format!(
                "<p class=\"offen\">Bestand oder Journal konnte nicht bestätigt werden. <a href=\"/protokoll?lauf={}\">Ergebnis ansehen</a></p>{}",
                maskiere(&letzter.kennung),
                auftrag_knopf(
                    &d.token,
                    z,
                    Art::IbkrNeustartVorschau,
                    "Bestand erneut prüfen",
                    false
                )
            );
        }
    }
    let Some(a) = ibkr_neustart::angebot(&daten, konto) else {
        return auftrag_knopf(
            &d.token,
            z,
            Art::IbkrNeustartVorschau,
            "Bestand prüfen",
            false,
        );
    };
    format!(
        "{rueckmeldung}<p>Geprüfter IBKR-Bestand: {}. Handelsbudget: {}.</p>\
         <p>DepotSchlopf archiviert das alte Papierjournal. Danach ist ein neuer Abgleich nötig.</p>\
         <form method=\"post\" action=\"/ibkr-papierjournal-neustart\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"abdruck\" value=\"{}\">\
         <button id=\"papierabgleich-neustart-bestaetigen\" type=\"submit\">Papierjournal neu einrichten</button></form>",
        a.gesamt,
        LANGFRIST.startkapital,
        maskiere(&d.token),
        maskiere(&a.abdruck)
    )
}

pub(crate) fn neustart_bestaetigen(d: &Dienst, felder: &[(String, String)]) -> Vec<u8> {
    let abdruck = feld(felder, "abdruck").unwrap_or_default();
    let daten = d.wurzel.join("daten");
    let angebot = crate::ibkr_papier::konto(d)
        .and_then(|konto| depot_journal::ibkr_neustart::angebot(&daten, &konto));
    if angebot.is_none_or(|a| a.abdruck != abdruck) {
        return crate::seiten::fehler(409, "Prüfe den Papierbestand erneut.");
    }
    if d.update_offen() || d.ibkr_neustart(abdruck).is_err() {
        return zurueck("belegt");
    }
    umleitung("/papier/einrichtung#papierabgleich-hilfe")
}

fn haltaktionen(
    d: &Dienst,
    z: &crate::werkbank::Zustand,
    konto: &str,
    journalgrund: Option<&str>,
    grund: &str,
    geldbewegung_laeuft: bool,
) -> (bool, String) {
    let bargeld = bargeldabweichung(journalgrund, grund);
    let abweichung =
        bargeld || journalgrund == Some(ABWEICHUNG) || grund.starts_with(ABWEICHUNG_LAUF);
    let mut hilfe = if abweichung && !geldbewegung_laeuft {
        neustart_aktion(d, z, konto)
    } else {
        String::new()
    };
    if bargeld
        || journalgrund == Some(GELDBEWEGUNG_ABGLEICH)
        || geldbewegung_laeuft
        || !hilfe.is_empty()
    {
        let formular = geldbewegung_formular(d, z, konto);
        if hilfe.is_empty() {
            hilfe = formular;
        } else {
            let _ = write!(
                hilfe,
                "<details id=\"geldbewegung-alternative\" class=\"alternative-geldbewegung\">\
                 <summary>Stattdessen Geldbewegung eintragen</summary>\
                 <p>Wenn du die Storno- und Füllprobe brauchst, richte zuerst das Papierjournal neu ein.</p>\
                 {formular}</details>"
            );
        }
    }
    (abweichung, hilfe)
}

fn bargeldabweichung(journalgrund: Option<&str>, grund: &str) -> bool {
    journalgrund == Some(BARGELD_ABWEICHUNG)
        || (grund.starts_with("Abweichung vom IBKR-Papierjournal: [Bargeld {")
            && !grund.contains("},"))
}

pub(crate) fn geldbewegung_aufgabe(d: &Dienst) -> Option<String> {
    let befund = Abgleichbefund::lesen(d);
    let konto = befund.konto.as_deref()?;
    let journalgrund = befund
        .journal
        .as_ref()
        .ok()?
        .0
        .letzter_halt
        .as_ref()
        .and_then(|(_, grund)| grund.as_deref());
    let z = d.sperre();
    let (stand, fehler) = befund.anzeigen(&z);
    if !matches!(
        stand,
        Anzeigenstand::Journalhalt | Anzeigenstand::Fehlgeschlagen
    ) || z.auftrag_stand(Art::IbkrGeldbewegung).is_some()
    {
        return None;
    }
    let grund = fehler
        .and_then(|a| {
            a.protokoll
                .iter()
                .rev()
                .find_map(|zeile| zeile.strip_prefix(HALT_IM_PROTOKOLL))
        })
        .unwrap_or_default();
    bargeldabweichung(journalgrund, grund).then(|| geldbewegung_formular(d, &z, konto))
}

fn geldbewegungsfehler(a: &crate::werkbank::Auftrag) -> &'static str {
    let grund = a
        .protokoll
        .iter()
        .rev()
        .find_map(|zeile| zeile.strip_prefix(HALT_IM_PROTOKOLL));
    match grund {
        Some("Die Auszahlung übersteigt den Betrag außerhalb des Handelsbudgets.") => {
            "Die Auszahlung übersteigt den Papierüberschuss. Über das Handelsbudget entscheidest du gesondert."
        }
        Some("Diese IBKR-Belegreferenz ist mit anderen Angaben bereits gebucht.") => {
            "Diese Belegreferenz ist mit anderen Angaben bereits gebucht. Vergleiche Datum und Betrag mit deinem IBKR-Beleg."
        }
        Some("Der Abgleich konnte nicht im Journal belegt werden.") => {
            "Der Abgleichbeleg fehlt. Wiederhole die Prüfung mit denselben Angaben."
        }
        _ => "Die Prüfung der Geldbewegung wurde nicht abgeschlossen.",
    }
}

pub(crate) fn abgleichlauf(a: &crate::werkbank::Auftrag) -> bool {
    a.art == Art::IbkrAbgleich
        || (a.art == Art::IbkrGeldbewegung
            && (a.erfolg == Some(true) || a.protokoll.iter().any(|zeile| zeile == HALT_BELEGT)))
}

fn kurzstatus(klasse: &str, meldung: &str, aktion: &str) -> String {
    format!(
        "<div class=\"aktionszeile papier-abgleich-zeile\"><span class=\"{klasse}\" role=\"status\">{}</span>{aktion}</div>",
        depot_lage::html::maskiere(meldung)
    )
}

fn geldfehler_hinweis(a: &crate::werkbank::Auftrag) -> String {
    format!(
        "<p>{} <a href=\"/protokoll?lauf={}\">Ergebnis ansehen</a></p>",
        geldbewegungsfehler(a),
        depot_lage::html::maskiere(&a.kennung)
    )
}

fn halt_kurzstatus(z: &Zustand, klasse: &str, mut meldung: String, link: &str) -> String {
    if let Some(stand) = z.auftrag_stand(Art::IbkrAbgleich) {
        let _ = write!(meldung, " · Abgleich {stand}");
    }
    let link = format!(
        r##"<a class="aktion" id="papierabgleich-hilfe-link" href="#papierabgleich-hilfe-inhalt">{link}</a>"##
    );
    kurzstatus(klasse, &meldung, &link)
}

fn abgleichfehler<'a>(
    z: &'a Zustand,
    n: &Nachweis,
    abschluss: Option<Abschluss>,
) -> Option<&'a crate::werkbank::Auftrag> {
    z.verlauf
        .iter()
        .find(|a| abgleichlauf(a) && a.nr >= z.ibkr_pruefung_ab_nr)
        .filter(|a| {
            a.erfolg == Some(false)
                && !(a.anlass == Anlass::Dienststart
                    && a.hinweis.as_deref() == Some(GATEWAY_ANMELDUNG))
                && n.letzter.is_none_or(|(tag, ok)| {
                    !ok || a.start.frankfurt_tag().is_some_and(|datum| datum >= tag)
                })
                && !abschluss.is_some_and(|(_, zeit)| {
                    a.frueher != Frueher::Nein
                        || zeit
                            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                            .is_some_and(|t| {
                                u64::try_from(a.ende.unwrap_or(a.start).sekunden())
                                    .is_ok_and(|ende| t.as_secs() > ende)
                            })
                })
        })
}

#[derive(Default)]
pub(crate) enum Anzeigenstand {
    #[default]
    KeinAbgleich,
    KontoFehltNachHalt,
    JournalBelegt,
    JournalUnlesbar,
    Bereichshalt(String),
    Journalhalt,
    GatewayAnmeldung,
    Fehlgeschlagen,
    Laeuft,
    Vorgemerkt,
    Noetig,
    Erfolgreich(Datum),
}

type Zustandsmeldung = (&'static str, String, (&'static str, &'static str));

impl Anzeigenstand {
    pub(crate) fn eingriff(&self) -> bool {
        matches!(
            self,
            Self::KontoFehltNachHalt
                | Self::JournalUnlesbar
                | Self::Bereichshalt(_)
                | Self::Journalhalt
                | Self::GatewayAnmeldung
                | Self::Fehlgeschlagen
                | Self::Noetig
        )
    }

    pub(crate) fn meldung(&self) -> Option<Zustandsmeldung> {
        let abgleich = "/papier/einrichtung#ibkr-abgleich";
        let (klasse, meldung, ziel, aktion) = match self {
            Self::KeinAbgleich => return None,
            Self::KontoFehltNachHalt => (
                "offen",
                "Papierabgleich nötig.".into(),
                "/papier/einrichtung#ibkr-papier",
                "Papierkonto einrichten",
            ),
            Self::JournalBelegt => ("leise", JOURNAL_BELEGT.into(), abgleich, "Abgleich ansehen"),
            Self::JournalUnlesbar => (
                "offen",
                JOURNAL_UNLESBAR.into(),
                abgleich,
                "Abgleich prüfen",
            ),
            Self::Bereichshalt(grund) => (
                "halt",
                grund.clone(),
                "/papier/#bereichshalt",
                "Prüfe den Halt",
            ),
            Self::Journalhalt => (
                "halt",
                "Papier-Abgleich: Halt".into(),
                abgleich,
                "Halt beheben",
            ),
            Self::GatewayAnmeldung => (
                "offen",
                GATEWAY_ANMELDUNG.into(),
                "/papier/einrichtung#ibkr-papier",
                "Papierabruf testen",
            ),
            Self::Fehlgeschlagen => (
                "offen",
                "Papierabgleich fehlgeschlagen.".into(),
                abgleich,
                "Abgleich prüfen",
            ),
            Self::Vorgemerkt => (
                "leise",
                "Papierabgleich vorgemerkt.".into(),
                abgleich,
                "Abgleich ansehen",
            ),
            Self::Laeuft => (
                "leise",
                "Papierabgleich läuft.".into(),
                abgleich,
                "Abgleich ansehen",
            ),
            Self::Noetig => (
                "offen",
                "Papierabgleich nötig.".into(),
                abgleich,
                "Jetzt abgleichen",
            ),
            Self::Erfolgreich(tag) => (
                "gut",
                format!("Abgleich erfolgreich · {}", depot_lage::datum_text(*tag)),
                abgleich,
                "Abgleich ansehen",
            ),
        };
        Some((klasse, meldung, (ziel, aktion)))
    }
}

fn stand_aus_nachweis(
    z: &Zustand,
    n: &Nachweis,
    abschluss: Option<Abschluss>,
    fehler: Option<&crate::werkbank::Auftrag>,
) -> Anzeigenstand {
    if !n.eingerichtet() {
        Anzeigenstand::KeinAbgleich
    } else if n.letzter.is_some_and(|(_, ok)| !ok) {
        Anzeigenstand::Journalhalt
    } else if z.auftrag_stand(Art::IbkrAbgleich).is_some()
        || z.auftrag_stand(Art::IbkrGeldbewegung).is_some()
    {
        if z.aktive_auftraege()
            .any(|a| matches!(a.art, Art::IbkrAbgleich | Art::IbkrGeldbewegung))
        {
            Anzeigenstand::Laeuft
        } else {
            Anzeigenstand::Vorgemerkt
        }
    } else if abschluss.is_none()
        && n.wiederanlauf_abdruck
            .as_deref()
            .is_some_and(|abdruck| z.abgleich_wartet_aufs_gateway(abdruck))
    {
        Anzeigenstand::GatewayAnmeldung
    } else if fehler.is_some() {
        Anzeigenstand::Fehlgeschlagen
    } else if let Some((tag, _)) = abschluss {
        Anzeigenstand::Erfolgreich(tag)
    } else {
        Anzeigenstand::Noetig
    }
}

struct Abgleichbefund {
    halt: Option<String>,
    konto: Option<String>,
    journal: Result<(Nachweis, Option<Abschluss>), JournalFehler>,
    abgleich_nach_halt: bool,
}

fn journalfehler(fehler: &JournalFehler) -> Anzeigenstand {
    match fehler {
        JournalFehler::Belegt => Anzeigenstand::JournalBelegt,
        _ => Anzeigenstand::JournalUnlesbar,
    }
}

impl Abgleichbefund {
    fn lesen(d: &Dienst) -> Self {
        let daten = d.wurzel.join("daten");
        let halt = depot_journal::bereichshalt::pruefe(&daten, &daten).err();
        let (konto, journal, abgleich_nach_halt) = match kontopfad(d) {
            Some((konto, ordner)) => {
                let journal = anzeigenachweis(d, &konto, &ordner);
                (Some(konto), journal, false)
            }
            None => (
                None,
                Ok((Nachweis::default(), None)),
                depot_journal::papierabgleich::nach_halt_noetig(&daten),
            ),
        };
        Self {
            halt,
            konto,
            journal,
            abgleich_nach_halt,
        }
    }

    fn probenstand(&self) -> Probenstand {
        match (&self.konto, &self.journal) {
            (None, _) => Probenstand::NichtPruefbar("Papierkonto fehlt."),
            (_, Err(JournalFehler::Belegt)) => Probenstand::NichtPruefbar(JOURNAL_BELEGT),
            (_, Err(_)) => Probenstand::NichtPruefbar(JOURNAL_UNLESBAR),
            (_, Ok((n, _))) => n.probenstand(),
        }
    }

    fn anzeigen<'a>(
        &self,
        z: &'a Zustand,
    ) -> (Anzeigenstand, Option<&'a crate::werkbank::Auftrag>) {
        if let Some(grund) = &self.halt {
            return (Anzeigenstand::Bereichshalt(grund.clone()), None);
        }
        if self.konto.is_none() {
            let stand = if self.abgleich_nach_halt {
                Anzeigenstand::KontoFehltNachHalt
            } else {
                Anzeigenstand::KeinAbgleich
            };
            return (stand, None);
        }
        let (nachweis, abschluss) = match &self.journal {
            Ok(nachweis) => nachweis,
            Err(fehler) => return (journalfehler(fehler), None),
        };
        let fehler = abgleichfehler(z, nachweis, *abschluss);
        (stand_aus_nachweis(z, nachweis, *abschluss, fehler), fehler)
    }
}

pub(super) fn anzeigestand(d: &Dienst) -> Anzeigenstand {
    let befund = Abgleichbefund::lesen(d);
    befund.anzeigen(&d.sperre()).0
}

pub(super) fn papierhinweise(d: &Dienst, frei: bool) -> ((&'static str, String), String) {
    let befund = Abgleichbefund::lesen(d);
    let letzter = befund
        .journal
        .as_ref()
        .ok()
        .and_then(|(n, _)| n.letzter_erfolg);
    let stand = befund.anzeigen(&d.sperre()).0;
    let proben = befund.probenstand();
    (
        papierhinweis(&stand, proben, letzter),
        sperrgruende::links(&stand, proben, frei),
    )
}

fn papierhinweis(
    stand: &Anzeigenstand,
    proben: Probenstand,
    letzter: Option<Datum>,
) -> (&'static str, String) {
    use Anzeigenstand as A;
    let probe = proben.anzeige();
    let (farbe, text) = match stand {
        A::Journalhalt | A::Bereichshalt(_) => ("rot", "Papier-Halt"),
        A::JournalUnlesbar => ("rot", "Journal unlesbar"),
        A::Fehlgeschlagen => ("rot", "Abgleich gescheitert"),
        _ if probe.angehalten() => ("rot", probe.wert),
        A::GatewayAnmeldung => ("bernstein", "Gateway anmelden"),
        A::JournalBelegt => ("blau", "Journal belegt"),
        A::Vorgemerkt => ("blau", "Abgleich vorgemerkt"),
        A::Laeuft => ("lauf", "Abgleich läuft"),
        A::KeinAbgleich => ("aus", "Kein Papierabgleich"),
        A::Erfolgreich(_)
            if matches!(
                proben,
                Probenstand::Gelesen(Praxisprobe::Offen, _)
                    | Probenstand::Gelesen(_, Praxisprobe::Offen)
            ) && !probe.grund.is_empty() =>
        {
            ("bernstein", probe.grund)
        }
        A::Erfolgreich(_) => ("bernstein", "Nachweise prüfen"),
        A::Noetig if letzter.is_some() => ("bernstein", "Neuer Abgleich nötig"),
        _ => ("bernstein", "Abgleich nötig"),
    };
    (
        farbe,
        letzter.map_or_else(
            || text.into(),
            |tag| {
                format!(
                    "{} · Abgleich vom {}",
                    text.trim_end_matches('.'),
                    depot_lage::datum_text(tag)
                )
            },
        ),
    )
}

pub(super) fn panelstand(d: &Dienst) -> (Anzeigenstand, Probenstand) {
    let befund = Abgleichbefund::lesen(d);
    (befund.anzeigen(&d.sperre()).0, befund.probenstand())
}

fn abgleichergebnis(
    d: &Dienst,
    z: &Zustand,
    n: &Nachweis,
    konto: &str,
    anzeigenstand: &Anzeigenstand,
    fehler: Option<&crate::werkbank::Auftrag>,
) -> (String, String) {
    use depot_lage::html::maskiere;
    let (klasse, mut meldung, (ziel, link)) =
        anzeigenstand
            .meldung()
            .unwrap_or(("leise", "Papierabgleich nötig.".into(), ("", "")));
    if matches!(anzeigenstand, Anzeigenstand::GatewayAnmeldung) {
        let link = format!("<a class=\"aktion\" href=\"{ziel}\">{link}</a>");
        return (kurzstatus(klasse, &meldung, &link), String::new());
    }
    let letzter_eingriff = z.verlauf.iter().find(|a| {
        matches!(
            a.art,
            Art::IbkrAbgleich | Art::IbkrNeustart | Art::IbkrGeldbewegung
        ) && a.nr >= z.ibkr_pruefung_ab_nr
    });
    let knopf = auftrag_knopf(&d.token, z, Art::IbkrAbgleich, "Jetzt abgleichen", false);
    if matches!(anzeigenstand, Anzeigenstand::Noetig)
        && letzter_eingriff.is_some_and(|a| a.art == Art::IbkrNeustart && a.erfolg == Some(true))
    {
        meldung.insert_str(0, "Papierjournal neu eingerichtet. ");
    }
    let geldbewegung_laeuft = z.auftrag_stand(Art::IbkrGeldbewegung).is_some();
    let geldbewegung = letzter_eingriff.filter(|a| a.art == Art::IbkrGeldbewegung);
    let geldfehler = geldbewegung.filter(|a| a.erfolg == Some(false));
    let journalgrund = n.letzter_halt.as_ref().and_then(|(_, g)| g.as_deref());
    let hilfstitel = match anzeigenstand {
        Anzeigenstand::Journalhalt => {
            meldung = format!(
                "Halt · {}",
                journalgrund.unwrap_or("Grund nicht protokolliert")
            );
            Some(("So behebst du den Halt", link))
        }
        Anzeigenstand::Fehlgeschlagen => Some(("Abgleich prüfen", link)),
        Anzeigenstand::Laeuft | Anzeigenstand::Vorgemerkt if geldbewegung_laeuft => {
            meldung = if z.aktive_auftraege().any(|a| a.art == Art::IbkrGeldbewegung) {
                "Geldbewegung wird geprüft"
            } else {
                "Geldbewegung vorgemerkt"
            }
            .into();
            Some(("Prüfung der Geldbewegung", "Prüfung ansehen"))
        }
        _ => None,
    };
    if let Some((titel, link)) = hilfstitel {
        let grund = fehler
            .and_then(|a| {
                a.protokoll
                    .iter()
                    .rev()
                    .find_map(|zeile| zeile.strip_prefix(HALT_IM_PROTOKOLL))
            })
            .or(journalgrund)
            .unwrap_or("Grund nicht protokolliert");
        let (abweichung, mut hilfe) =
            haltaktionen(d, z, konto, journalgrund, grund, geldbewegung_laeuft);
        if let Some(a) = geldfehler {
            hilfe.push_str(&geldfehler_hinweis(a));
        }
        if let Some(a) = fehler.filter(|a| geldfehler.is_none_or(|g| g.nr != a.nr)) {
            let _ = write!(
                hilfe,
                "<p><a href=\"/protokoll?lauf={}\">Abgleichprotokoll öffnen</a></p>",
                maskiere(&a.kennung)
            );
        }
        hilfe.push_str(&knopf);
        return (
            halt_kurzstatus(z, klasse, meldung, link),
            abgleichhilfe(
                abweichung,
                &hilfe,
                geldbewegung_laeuft || geldfehler.is_some(),
                titel,
            ),
        );
    }
    if matches!(anzeigenstand, Anzeigenstand::Erfolgreich(_))
        && geldbewegung.is_some_and(|a| a.erfolg == Some(true))
    {
        meldung.insert_str(0, "Geldbewegung übernommen. ");
    }
    let mut aktion = kurzstatus(klasse, &meldung, &knopf);
    if let Some(a) = geldfehler {
        aktion.push_str(&geldfehler_hinweis(a));
    }
    (aktion, String::new())
}

pub(crate) fn pruefungsstand(d: &Dienst, jetzt: Zeitpunkt) -> (String, String, String) {
    let befund = Abgleichbefund::lesen(d);
    let konto = befund.konto.as_deref();
    let journal = befund.journal.as_ref();
    let mut s = marke(&d.start);
    let status = crate::echtstand::lesen(d, jetzt).status;
    weg_zum_echtgeld(
        &mut s,
        befund.probenstand(),
        journal.ok().map(|(n, _)| (n, jetzt)),
        status
            .technik_belegt
            .then_some(status.freigabe == crate::echtstand::Freigabe::Gueltig),
    );

    let z = d.sperre();
    let (stand, fehler) = befund.anzeigen(&z);
    let (klasse, meldung, (ziel, link)) =
        stand
            .meldung()
            .unwrap_or(("leise", "Papierkonto fehlt.".into(), ("", "")));
    let aktion = match (konto, journal) {
        (_, _) if matches!(stand, Anzeigenstand::Bereichshalt(_)) => {
            kurzstatus(klasse, &meldung, &format!("<a href=\"{ziel}\">{link}</a>"))
        }
        (None, _) => kurzstatus(
            klasse,
            &meldung,
            "<a href=\"/papier/einrichtung#ibkr-papierkonto\">Erst Papierkonto speichern</a>",
        ),
        (_, Err(_)) => kurzstatus(klasse, &meldung, ""),
        (Some(_), Ok((n, _))) if !n.eingerichtet() => auftrag_knopf(
            &d.token,
            &z,
            Art::IbkrJournal,
            Art::IbkrJournal.name(),
            false,
        ),
        (Some(konto), Ok((n, _))) => {
            let (aktion, hilfe) = abgleichergebnis(d, &z, n, konto, &stand, fehler);
            return (aktion, hilfe, s);
        }
    };
    (aktion, String::new(), s)
}

fn nachweisdetails(n: &Nachweis, jetzt: Zeitpunkt, s: &mut String) {
    s.push_str("<h4>Verlauf</h4>");
    if n.ueberschuss > Cent::NULL {
        let _ = write!(
            s,
            "<p>Papierüberschuss außerhalb des Handelsbudgets · {}.</p>",
            n.ueberschuss
        );
    }
    if let Some(tag) = jetzt
        .frankfurt_tag()
        .and_then(|heute| n.letzte_abgleichluecke(heute))
    {
        let _ = write!(
            s,
            "<p>Fehlender Journalabgleich am {}.</p>",
            depot_lage::datum_text(tag)
        );
    }
    nachweise_anzeigen(s, n, jetzt);
}

fn zeitplanhinweis(d: &Dienst, konto: &str, plan: Plan, jetzt: Zeitpunkt) -> String {
    if !plan.aktiv {
        return String::new();
    }
    if !d.sperre().zeitplan.an {
        return kurzstatus(
            "offen",
            "Der DepotSchlopf-Zeitplan ist aus.",
            "<a href=\"/papier/einrichtung#zeitplan\">Zeitplan einschalten</a>",
        );
    }
    if !plan_vor_ausfuehrungsfenster(plan, jetzt) {
        return String::new();
    }
    let formular = format!(
        "<form class=\"knopf\" method=\"post\" action=\"/ibkr-abgleich\">\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"vorher\" value=\"{}\">\
         <input type=\"hidden\" name=\"kontoabdruck\" value=\"{}\">\
         <button type=\"submit\">Abgleich auf 18:00 Uhr stellen</button></form>",
        depot_lage::html::maskiere(&d.token),
        uhrzeit_text(plan.uhrzeit),
        kontoabdruck(d, konto),
    );
    kurzstatus(
        "offen",
        "Papiergeld · Um diese Uhrzeit fehlen möglicherweise noch Ausführungen. Wähle 18:00 Uhr für den Abgleich nach Börsenschluss. Die Taste speichert die Änderung sofort.",
        &formular,
    )
}

pub(crate) fn einrichtung(d: &Dienst, felder: &[(String, String)], jetzt: Zeitpunkt) -> String {
    let Some((konto, ordner)) = kontopfad(d) else {
        return String::new();
    };
    let plan = zeitplan(&ordner);
    let werte = plan.as_ref().copied().unwrap_or_default();
    let uhrzeit = uhrzeit_text(werte.uhrzeit);
    let haken = if werte.aktiv { " checked" } else { "" };
    let meldung = match feld(felder, "ibkrabgleich") {
        Some("gespeichert") => "Einstellung zum IBKR-Abgleich gespeichert.",
        Some("eingereiht") => "Auftrag eingereiht. Der Stand erscheint hier.",
        Some("uhrzeit") => "Gib eine gültige Uhrzeit ein.",
        Some("journal") => "Richte zuerst das separate IBKR-Papierjournal ein.",
        Some("konto") => "Speichere zuerst die Papierkontonummer.",
        Some("geaendert") => "Der Zeitplan hat sich geändert. Prüfe die aktuelle Einstellung.",
        Some("belegt") => "Warte, bis der laufende Auftrag beendet ist, und versuche es erneut.",
        Some("schreibfehler") => "Die Einstellung konnte lokal nicht gespeichert werden.",
        _ if plan.is_err() => {
            "Die Einstellung ist unlesbar. Speichere den gewünschten Zustand erneut."
        }
        _ => "",
    };
    let meldung = if meldung.is_empty() {
        String::new()
    } else {
        format!("<p role=\"status\">{meldung}</p>")
    };
    let mut hinweis = zeitplanhinweis(d, &konto, werte, jetzt);
    if werte.aktiv
        && d.sperre().zeitplan.an
        && let Some(tag) = jetzt.frankfurt_tag()
        && lies_falls_da(&ordner.join(LETZTER_START)).ok().flatten() == Some(format!("{tag}\n"))
        && let Ok(n) = nachweis(&ordner, &konto)
        && !n.ausfuehrungstage.contains_key(&tag)
    {
        if let Some((_, h, m, sek, _)) = lies_falls_da(&ordner.join(NACHLAUF))
            .ok()
            .flatten()
            .and_then(|text| nachlauf_ab(tag, &text))
            .and_then(Zeitpunkt::in_frankfurt)
        {
            let _ = write!(
                hinweis,
                "<p>Heutiger Ausführungsnachweis offen. Ein weiterer Papierabruf ist frühestens um {h:02}:{m:02}:{sek:02} Uhr (Frankfurt) vorgesehen. Papier-Gateway angemeldet lassen.</p>"
            );
        } else {
            hinweis.push_str("<p>Heute kein weiterer automatischer Nachlauf vorgesehen. Prüfe Tätigkeit und Papier-Gateway.</p>");
        }
    }
    format!(
        "<section id=\"ibkr-abgleichszeitplan\"><h3>IBKR-Abgleichszeitplan</h3>{meldung}{hinweis}<details id=\"abgleich-zeitwahl\"><summary>Eigene Uhrzeit wählen · {uhrzeit} Uhr</summary>\
         <form method=\"post\" action=\"/ibkr-abgleich\" data-aenderungen><input type=\"hidden\" name=\"t\" value=\"{}\">\
         <label><input type=\"checkbox\" name=\"aktiv\" value=\"ja\"{haken}> Automatisch an Xetra-Handelstagen abgleichen</label>\
         <label>Uhrzeit (Frankfurter Zeit) <input type=\"time\" name=\"uhrzeit\" value=\"{uhrzeit}\" required></label>\
         <button type=\"submit\" data-speichern-hervorheben>Abgleichszeitplan speichern</button></form></details></section>",
        depot_lage::html::maskiere(&d.token),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::ibkr_papier::{ABGLEICH_HALT, ABGLEICH_OK};

    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Ort(PathBuf);

    impl Ort {
        fn neu() -> Result<Self, String> {
            static NR: AtomicUsize = AtomicUsize::new(0);
            let nr = NR.fetch_add(1, Ordering::Relaxed);
            let pfad = std::env::temp_dir()
                .join(format!("depot-ibkr-abgleich-{}-{nr}", std::process::id()));
            fs::create_dir(&pfad).map_err(|e| e.to_string())?;
            Ok(Self(pfad))
        }
    }

    impl Drop for Ort {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn zeit(text: &str) -> Result<Zeitpunkt, String> {
        Zeitpunkt::lies(text).ok_or_else(|| format!("Testzeit unlesbar: {text}"))
    }

    fn tag(text: &str) -> Result<Datum, String> {
        Datum::lies(text).ok_or_else(|| format!("Testdatum unlesbar: {text}"))
    }

    #[test]
    fn papierlicht_unterscheidet_alt_teilbeleg_warteschlange_und_halt() -> Result<(), String> {
        use Anzeigenstand as A;
        let t = tag("2026-12-18")?;
        let offen = Probenstand::Gelesen(Praxisprobe::Journalbeleg, Praxisprobe::Offen);
        let hinweis = |stand| papierhinweis(&stand, offen, Some(t));
        assert_eq!(
            hinweis(A::Erfolgreich(t)),
            (
                "bernstein",
                "Die Füllprobe steht aus · Abgleich vom 18.12.2026".to_owned()
            )
        );
        assert!(hinweis(A::Noetig).1.contains("Neuer Abgleich nötig"));
        assert!(
            !papierhinweis(&A::KeinAbgleich, offen, None)
                .1
                .contains("vom")
        );
        for (stand, farbe) in [
            (A::Vorgemerkt, "blau"),
            (A::Laeuft, "lauf"),
            (A::Journalhalt, "rot"),
            (A::Fehlgeschlagen, "rot"),
        ] {
            assert_eq!(hinweis(stand).0, farbe);
        }
        Ok(())
    }

    #[test]
    fn nachlauf_beachtet_verkuerzten_schluss_und_tagesgrenze() -> Result<(), String> {
        let kurz = tag("2026-12-30")?;
        let vermerk = |t: Zeitpunkt| format!("{}\n", t.sekunden());
        assert_eq!(
            nachlauf_ab(kurz, &vermerk(zeit("2026-12-30T08:00:00Z")?)),
            Some(zeit("2026-12-30T13:20:00Z")?)
        );
        assert_eq!(
            nachlauf_ab(kurz, &vermerk(zeit("2026-12-30T22:51:00Z")?)),
            None
        );
        assert_eq!(nachlauf_ab(kurz, "kaputt"), None);
        Ok(())
    }

    #[test]
    fn nachlauf_mit_abstand_ohne_doppelstart_und_ohne_rueckdatierung() -> Result<(), String> {
        let ort = Ort::neu()?;
        let tag = tag("2026-12-18")?;
        let pfad = ort.0.join(NACHLAUF);
        let start = zeit("2026-12-18T17:00:00Z")?;
        let ab = zeit("2026-12-18T17:15:00Z")?;
        let text = format!("{}\n", start.sekunden());
        let mut j = Nachweis {
            journalbargeld: Some(Cent::NULL),
            ..Nachweis::default()
        };
        for belegt in [false, true] {
            if belegt {
                j.ausfuehrungstage.insert(tag, (start, 0));
            }
            fs::write(&pfad, &text).map_err(|e| e.to_string())?;
            assert!(!nachlauf_einmal(&ort.0, tag, start, &j));
            assert!(!nachlauf_einmal(
                &ort.0,
                tag,
                zeit("2026-12-19T10:00:00Z")?,
                &j
            ));
            assert_eq!(nachlauf_einmal(&ort.0, tag, ab, &j), !belegt);
            assert!(!nachlauf_einmal(&ort.0, tag, ab, &j));
        }
        Ok(())
    }

    #[test]
    fn journalbelege_ersetzen_weder_gateway_praxis_noch_die_abnahme() -> Result<(), String> {
        let jetzt = zeit("2026-12-10T17:00:00Z")?;
        let n = Nachweis {
            praxisproben: Some((Praxisprobe::Journalbeleg, Praxisprobe::Journalbeleg)),
            ..Nachweis::default()
        };
        let mut html = String::new();
        weg_zum_echtgeld(&mut html, n.probenstand(), Some((&n, jetzt)), None);
        assert!(!html.contains("Praxistage"));
        assert_eq!(html.matches("Gateway-Praxis unbestätigt").count(), 2);
        assert!(html.contains("<dt>Technische Abnahme</dt><dd>Ausstehend</dd>"));
        assert!(html.contains("<dt>Deine Echtgeldfreigabe</dt><dd>Ausstehend</dd>"));
        assert!(!html.contains("class=\"gut\""));

        html.clear();
        let n = Nachweis {
            praxisproben: Some((Praxisprobe::StornoAusgefuehrt, Praxisprobe::Offen)),
            ..Nachweis::default()
        };
        weg_zum_echtgeld(&mut html, n.probenstand(), Some((&n, jetzt)), None);
        assert!(html.contains("class=\"halt\">Halt · Stornoprobe wurde ausgeführt"));
        assert!(html.contains("<dt>Füllprobe</dt><dd>Ausstehend</dd>"));

        html.clear();
        let n = Nachweis {
            praxisproben: Some((
                Praxisprobe::Journalbeleg,
                Praxisprobe::FuellungNichtGefuellt,
            )),
            ..Nachweis::default()
        };
        weg_zum_echtgeld(&mut html, n.probenstand(), Some((&n, jetzt)), None);
        assert!(html.contains(
            "<dt>Füllprobe</dt><dd>Nicht gefüllt. Storno belegt. Prüfe den Probenbeleg.</dd>"
        ));
        assert!(!html.contains("class=\"halt\""));
        Ok(())
    }

    #[test]
    fn fuellprobenhalt_zeigt_den_journalgrund_beim_richtigen_schritt() -> Result<(), String> {
        use depot_journal::ibkr_auftrag::Haltgrund;
        let jetzt = zeit("2026-12-10T17:00:00Z")?;
        for (probe, meldung) in [
            (
                Praxisprobe::FuellungAngehalten(Haltgrund::KeineAntwort),
                "Der Broker hat nicht geantwortet. Prüfe den Status der Probe im IB Gateway für Papiergeld.",
            ),
            (
                Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeTeilfuellung),
                "Eine Teilfüllung wurde gemeldet. Starte den lesenden Wiederanlauf.",
            ),
            (
                Praxisprobe::FuellungAngehalten(Haltgrund::FuellprobeStornoUnbestaetigt),
                "Die Stornobestätigung fehlt. Die Restorder ist möglicherweise offen. Prüfe sie im IBKR Client Portal.",
            ),
            (
                Praxisprobe::FuellungStornoLesendBelegt,
                "Storno ohne Sitzungsbestätigung, später lesend als storniert belegt. Prüfe den Probenbeleg.",
            ),
            (
                Praxisprobe::FuellungVollstaendigLesendBelegt,
                "Vollfüllung und Gebühren im lesenden Wiederanlauf belegt. Prüfe den Probenbeleg.",
            ),
        ] {
            let n = Nachweis {
                praxisproben: Some((Praxisprobe::Journalbeleg, probe)),
                ..Nachweis::default()
            };
            let mut html = String::new();
            weg_zum_echtgeld(&mut html, n.probenstand(), Some((&n, jetzt)), None);
            let (kurz, details) = html.split_once("<details ").ok_or("Details fehlen")?;
            assert!(kurz.contains("<strong class=\"halt\">Halt · Füllprobe angehalten</strong>"));
            assert!(kurz.contains(meldung));
            assert!(!details.contains("Füllprobe angehalten"));
            assert!(details.contains(
                "<dt>Stornoprobe</dt><dd>Journalbeleg vorhanden · Gateway-Praxis unbestätigt</dd>"
            ));
        }
        Ok(())
    }

    #[test]
    fn ein_wochenendhalt_bleibt_im_verlauf_und_ist_keine_abgleichluecke() -> Result<(), String> {
        let mut n = Nachweis::default();
        let freitag = tag("2026-12-11")?;
        let samstag = tag("2026-12-12")?;
        let montag = tag("2026-12-14")?;
        n.beobachte(freitag, ABGLEICH_OK);
        n.beobachte(samstag, ABGLEICH_HALT);
        n.beobachte(montag, ABGLEICH_OK);
        assert_eq!(n.letzter_halt, Some((samstag, None)));
        assert_eq!(n.letzte_abgleichluecke(tag("2026-12-15")?), None);
        n.beobachte(tag("2026-12-15")?, ABGLEICH_HALT);
        assert_eq!(n.letzte_abgleichluecke(tag("2026-12-16")?), None);
        Ok(())
    }

    #[test]
    fn journal_behaelt_halt_und_nullabruf_nach_neuem_lesevorgang() -> Result<(), String> {
        let ort = Ort::neu()?;
        let pfad = ort.0.join(JOURNAL);
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let montag = tag("2026-12-07")?;
        let dienstag = tag("2026-12-08")?;
        let mittwoch = tag("2026-12-09")?;
        let donnerstag = tag("2026-12-10")?;
        {
            let mut j = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
            for (tag, text) in [
                (montag, format!("{ABGLEICH_OK}. Alter Saldenbericht")),
                (
                    dienstag,
                    [
                        ABGLEICH_OK.to_owned(),
                        format!("{ABGLEICH_KONTOSTRUKTUR}Partnerschaftskonto"),
                        format!("{ABGLEICH_AUSFUEHRUNGEN}2026-12-08T17:00:00Z 0"),
                    ]
                    .join(ABGLEICH_FELDTRENNER),
                ),
                (
                    mittwoch,
                    format!(
                        "{ABGLEICH_OK}{ABGLEICH_FELDTRENNER}{ABGLEICH_AUSFUEHRUNGEN}fehlt daten"
                    ),
                ),
                (
                    donnerstag,
                    format!("{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}gateway"),
                ),
            ] {
                j.beobachte(tag, &text).map_err(|e| format!("{e:?}"))?;
            }
        }
        let n = nachweis(&ort.0, "DU12345").map_err(|e| format!("{e:?}"))?;
        assert_eq!(n.tage, BTreeSet::from([montag, dienstag, mittwoch]));
        assert_eq!(n.letzter_erfolg, Some(mittwoch));
        assert_eq!(
            n.letzter_halt,
            Some((donnerstag, sicherer_grund("gateway")))
        );
        assert_eq!(
            n.ausfuehrungstage,
            BTreeMap::from([(dienstag, (zeit("2026-12-08T17:00:00Z")?, 0))])
        );
        assert_eq!(
            n.letzter_ausfuehrungsfehler,
            sicherer_grund("daten").map(|g| (mittwoch, g))
        );
        assert_eq!(
            n.kontostruktur,
            Some((dienstag, Some("Partnerschaftskonto".to_owned())))
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-10T16:30:00Z")?),
            (2, vec![montag, mittwoch])
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-10T16:36:00Z")?),
            (3, vec![montag, mittwoch, donnerstag])
        );
        assert_eq!(
            n.ausfuehrungsluecken(zeit("2026-12-13T19:00:00Z")?),
            (4, vec![montag, mittwoch, donnerstag, tag("2026-12-11")?])
        );
        Ok(())
    }

    #[test]
    fn nur_eindeutige_ids_im_xetra_fenster_belegen_ausfuehrungen() -> Result<(), String> {
        let normal = tag("2026-12-29")?;
        let kurz = tag("2026-12-30")?;
        let feiertag = tag("2026-12-31")?;
        for (tag, nachweis) in [
            (normal, "2026-12-29T16:35:00Z 0"),
            (normal, "2026-12-29T23:00:00Z 0"),
            (normal, "2026-12-29T17:00:00Z 2 id1 id1"),
            (normal, "2026-12-29T17:00:00Z 1 -id"),
            (normal, "2026-12-29T17:00:00Z 2 id1"),
            (normal, "2026-12-29T17:00:00Z 129"),
            (kurz, "2026-12-30T13:05:00Z 0"),
            (feiertag, "2026-12-31T19:00:00Z 0"),
        ] {
            assert_eq!(ausfuehrungsnachweis(tag, nachweis), None, "{nachweis}");
        }
        assert_eq!(
            ausfuehrungsnachweis(kurz, "2026-12-30T13:06:00Z 2 123.x-5_6 789.3"),
            Some((zeit("2026-12-30T13:06:00Z")?, 2))
        );
        Ok(())
    }

    #[test]
    fn speichert_keine_fremden_haltgruende_oder_kontostrukturen_im_nachweis() -> Result<(), String>
    {
        let tag = tag("2026-12-07")?;
        let mut n = Nachweis::default();
        let text = [
            ABGLEICH_HALT.to_owned(),
            format!("{ABGLEICH_HALTGRUND}Broker meldet DU12345"),
            format!("{ABGLEICH_KONTOSTRUKTUR}<script>"),
            format!("{ABGLEICH_AUSFUEHRUNGEN}fehlt <script>"),
        ]
        .join(ABGLEICH_FELDTRENNER);
        n.beobachte(tag, &text);
        assert_eq!(n.letzter_halt, Some((tag, None)));
        assert_eq!(n.kontostruktur, Some((tag, None)));
        assert_eq!(n.letzter_ausfuehrungsfehler, None);
        Ok(())
    }

    #[test]
    fn aktive_fruehplaene_warnen_am_tatsaechlichen_xetra_schluss() -> Result<(), String> {
        let normal = zeit("2026-12-29T17:00:00Z")?;
        let kurz = zeit("2026-12-30T17:00:00Z")?;
        let plan = Plan {
            aktiv: true,
            uhrzeit: (15, 0),
        };
        assert!(plan_vor_ausfuehrungsfenster(plan, normal));
        assert!(!plan_vor_ausfuehrungsfenster(plan, kurz));
        assert_eq!(Plan::default().uhrzeit, (18, 0));
        assert!(!plan_vor_ausfuehrungsfenster(
            Plan {
                aktiv: true,
                ..Plan::default()
            },
            normal
        ));
        Ok(())
    }
}
