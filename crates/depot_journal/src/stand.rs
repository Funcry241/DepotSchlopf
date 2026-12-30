//! Was im Journal steht und was daraus folgt: Eintragsarten, ihr Textformat und der Stand, der
//! beim Oeffnen aus allen Eintraegen nachgerechnet wird.
//!
//! **Ein Zustandsraum (R20):** Jeder Eintrag wird gelesen und wieder geschrieben; nur wenn
//! dabei genau derselbe Text entsteht, gilt er. Anhaengen und Oeffnen gehen durch dieselbe
//! Pruefung. Was das Journal beim Anhaengen ablehnt, fuehrt in der Datei zu Halt.

use std::collections::{BTreeMap, BTreeSet};

use depot_kern::{Cent, Datum, Grenzen, Herkunft, Isin, Rundung, Topf, TopfId, Zeitpunkt};
use depot_kern::{ibkr_papier::kontonummer_gueltig, messlatte::ibkr::LANGFRIST};
use depot_regelwerk::{Anlass, GenehmigterAuftrag, Richtung};

use crate::auftrag::{AuftragsLage, Meldung, lies_meldung, meldung_text};

use crate::kapitalmassnahme::{Bewertungsschritt, GebuchteKapitalmassnahme, Kapitalmassnahme};
use crate::kasse::{KiStand, lies_bereichsbeleg};
use crate::ki_einstellungen::KiKontobereich;
use crate::konto::{Abrechnungen, papier_valuta};
use crate::kursbeleg::{KURSGRUNDLAGE, KursBeleg, kursbeleg_text, lies_kursbeleg};
use crate::nachrichtbeleg::{NachrichtBeleg, lies_nachrichtbeleg, nachrichtbeleg_text};
use crate::terminbeleg::{TerminBeleg, lies_terminbeleg, terminbeleg_text};

use crate::IbkrPapierGeldbewegung;
use crate::weltprognose::PrognoseBeleg;

mod ausstiegsreserve;
use ausstiegsreserve::Ausstiegsreserve;
pub(crate) use ausstiegsreserve::{AusstiegsreserveBeleg, ausstiegsabgleich_text};
mod handelsbudget;
use handelsbudget::Handelsbudget;
pub(crate) use handelsbudget::HandelskostenBeleg;
mod jahresorders;

// Historischer Wortlaut fuer Journale aus #48 und frueher.
const ALTE_NOTBREMSE: &str = "Notbremse aktiv: nur offene Verkaeufe weiter abgleichen";

const ALTE_VERLUSTSPERRE: &str = "Notbremse: 30 % Gesamtverlust erreicht. Neue Kaeufe gesperrt; Freigabe des Eigentuemers noetig";

/// Gespeicherter Zustand der Papier-Notbremse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PapierHalt {
    Notbremse,
    Gesamtverlust,
}

impl PapierHalt {
    pub(crate) fn kennung(self) -> &'static str {
        match self {
            Self::Notbremse => "notbremse",
            Self::Gesamtverlust => "gesamtverlust",
        }
    }

    pub fn meldung(self) -> String {
        match self {
            Self::Notbremse => "Notbremse aktiv: Schutzverkäufe laufen weiter".into(),
            Self::Gesamtverlust => {
                let bp = Grenzen::standard().papier_gesamtverlust_bp();
                let ganz = bp.div_euclid(100);
                let rest = bp.rem_euclid(100);
                let prozent = if rest == 0 {
                    ganz.to_string()
                } else {
                    format!("{ganz},{rest:02}")
                };
                format!(
                    "Notbremse: {prozent} % Gesamtverlust erreicht. Neue Käufe gesperrt; Freigabe des Eigentümers nötig"
                )
            }
        }
    }
}

/// Die Arten von Eintraegen. Ein Eintrag steht im Journal als `art;inhalt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// `datum;text`: was in der Welt passiert oder angekuendigt ist (R40).
    Beobachtung,
    /// `topf;bargeld;isin:stueck,…`: der ganze Stand eines Topfes im Papierdepot.
    Topf,
    TopfUmbuchung,
    /// `quelle;herkunft;abruf;roh;isin;preis;zeitpunkt`: ein Kurs von aussen, belegt bevor er
    /// verwendet wird (`kursbeleg`). Nur im Format 2; die Abrufe fallen nie zurueck.
    Kurs,
    /// `quelle;herkunft;abruf;roh;kennung;verlaesslichkeit;zeit;betroffen;titel`: ein Termin
    /// von aussen (`terminbeleg`, R39). Nur im Format 2; die Abrufe fallen nie zurueck.
    Termin,
    /// `quelle;abruf;roh;zeit;text`: eine Nachricht von aussen (`nachrichtbeleg`, R40). Nur im
    /// Format 2; die Abrufe fallen nie zurueck.
    Nachricht,
    /// `quelle;utc-sekunden`: Verwaltungsbeleg für RSS-Abrufpausen, kein Handel.
    RssAbruf,
    /// Fixierte, unabhaengige Prognose eines Beraters im Papiertag.
    Weltprognose,
    /// `datum;berater;isin;ereignis;zieltag;schluss;ergebnis`: Auflösung einer Prognose nach
    /// ihrem Horizont (`aufloesung`, #114). Folgt allein aus dem Stand; jede andere wird
    /// abgelehnt.
    Aufloesung,
    /// Wissensstand, Budget und Antworten einer Vorbereitung ohne Handel.
    Vorbereitung,
    /// `nr;topf;isin;richtung;stueck;limit;anlass`: ein genehmigter Auftrag, bevor er den
    /// Rechner verlaesst (R12, R24). Damit ist er reserviert (R37).
    /// Für Käufe mit Kostenbeleg enthält derselbe Eintrag die Ausstiegsreserve.
    Auftrag,
    /// Reservierung und begonnener Echtgeldversand mit stabiler Brokerreferenz.
    EchtVersand,
    /// Vollständiger, kontogebundener Ausführungsstand.
    EchtAbgleich,
    /// `nr;meldung`: der naechste Zustand eines Auftrags (R37, Kap. 10). Eine Ausfuehrung
    /// steht als `nr;ausfuehrung;stueck;kurs;gebuehr` und bucht sie im Topf.
    Zustand,
    /// `verkauf;kauf+kauf`: vollständiger und abgeglichener Ausstieg im Papiermodell.
    Ausstiegsabgleich,
    /// Versand und vollständiger Abgleich des einmaligen IBKR-Papier-Kaufs.
    IbkrPilot,
    IbkrVortag,
    /// `konto;gesamt-cent`: Broker-Startbestand und Anlage des festen Langfristtopfs.
    IbkrPapierStart,
    /// `konto;datum;cent;referenz`: externe EUR-Geldbewegung außerhalb des Handelsbudgets.
    IbkrPapierGeldbewegung,
    /// Ausführung eines Kaufs mit gleichzeitig belegtem Schutz-Stopp.
    Stopp,
    /// Bestätigter, wertneutraler Split einer Papierposition.
    Kapitalmassnahme,
    /// `berater;datum;zyklus;cent`: eine Buchung des KI-Kassenbuchs, geprueft nach den Regeln
    /// aus `depot_ki` (K13-02).
    Ki,
    KiAbrechnung,
    KiAufruf,
    NeuroErgebnis,
    /// Der Abdruck der KI-Grenzen, unter denen die folgenden Buchungen entstehen.
    KiGrenzen,
    /// Zusammen bestätigter Budgetbeleg und Eigentümerregister des gemeinsamen Kassenbuchs.
    KiBudget,
    /// Bestätigte Erhöhung eines Jahresrahmens und zugehöriger Registerübergang.
    Jahresrahmen,
    /// `datum;wer;text`: warum etwas geschieht oder nicht geschieht. `wer` ist ein Berater
    /// oder eine Stelle des Rahmens; die Kaufentscheidung begruenden die Berater selbst.
    Begruendung,
    Lehre,
    /// `2`: Umstellung eines Journals im Format 1 auf Format 2 (K16-02). Nur einmal, nur ohne
    /// angefangenen Tag; danach gelten Auftragszustaende und Deckung.
    Format,
    /// `datum;hoechststand;abdruck`: Der Tag ist vollstaendig belegt. `abdruck` bindet ihn an
    /// seine ganze Vorgeschichte (64 Hex-Zeichen). Ein Wiederanlauf setzt nur nach einem
    /// Abschluss fort; die Daten steigen streng.
    Abschluss,
    /// Handelstag fuer die Abrechnung nachfolgender Ausfuehrungen.
    Abrechnungstag,
    /// Tagesabschluss, der zugleich die Papier-Notbremse zuruecksetzt.
    NotbremseFreigabe,
    /// `datum;grundkennung`: typisierter Halt des Papierdepots.
    PapierHalt,
    /// `abschlussdatum;bargeld;einrichtung;dialog;zeitpunkt-utc`: Freigabe nach der Gesamtverlustsperre.
    PapierFreigabe,
    /// Handelstag und UTC-Wissensstichtag, vor der Entscheidung belegt.
    Wissensstichtag,
}

impl Art {
    pub fn name(self) -> &'static str {
        match self {
            Art::Beobachtung => "beobachtung",
            Art::Topf => "topf",
            Art::TopfUmbuchung => "topf-umbuchung",
            Art::Kurs => "kurs",
            Art::Termin => "termin",
            Art::Nachricht => "nachricht",
            Art::RssAbruf => "rss-abruf",
            Art::Weltprognose => "weltprognose",
            Art::Aufloesung => "prognose-aufloesung",
            Art::Vorbereitung => "vorbereitung",
            Art::Auftrag => "auftrag",
            Art::EchtAbgleich => "echt-abgleich",
            Art::EchtVersand => "echt-versand",
            Art::Zustand => "zustand",
            Art::Ausstiegsabgleich => "ausstiegsabgleich",
            Art::IbkrPilot => "ibkr-pilot",
            Art::IbkrVortag => "ibkr-vortag-unbelegt",
            Art::IbkrPapierStart => "ibkr-papier-start",
            Art::IbkrPapierGeldbewegung => "ibkr-papier-geldbewegung",
            Art::Stopp => "stopp",
            Art::Kapitalmassnahme => "kapitalmassnahme",
            Art::Ki => "ki",
            Art::KiAbrechnung => "ki-abrechnung",
            Art::KiAufruf => "ki-aufruf",
            Art::NeuroErgebnis => "neuro-ergebnis",
            Art::KiGrenzen => "ki-grenzen",
            Art::KiBudget => "ki-budget",
            Art::Jahresrahmen => "jahresrahmen",
            Art::Begruendung => "begruendung",
            Art::Lehre => "lehre",
            Art::Abschluss => "abschluss",
            Art::Format => "format",
            Art::Abrechnungstag => "abrechnungstag",
            Art::NotbremseFreigabe => "notbremse-freigabe",
            Art::PapierHalt => "papier-halt",
            Art::PapierFreigabe => "papier-freigabe",
            Art::Wissensstichtag => "wissensstichtag",
        }
    }

    fn aus_name(name: &str) -> Option<Art> {
        [
            Art::Beobachtung,
            Art::Topf,
            Art::TopfUmbuchung,
            Art::Kurs,
            Art::Termin,
            Art::Nachricht,
            Art::RssAbruf,
            Art::Weltprognose,
            Art::Aufloesung,
            Art::Vorbereitung,
            Art::Auftrag,
            Art::EchtVersand,
            Art::EchtAbgleich,
            Art::Zustand,
            Art::Ausstiegsabgleich,
            Art::IbkrPilot,
            Art::IbkrVortag,
            Art::IbkrPapierStart,
            Art::IbkrPapierGeldbewegung,
            Art::Stopp,
            Art::Kapitalmassnahme,
            Art::Ki,
            Art::KiAbrechnung,
            Art::KiAufruf,
            Art::NeuroErgebnis,
            Art::KiGrenzen,
            Art::KiBudget,
            Art::Jahresrahmen,
            Art::Begruendung,
            Art::Lehre,
            Art::Abschluss,
            Art::Abrechnungstag,
            Art::NotbremseFreigabe,
            Art::PapierHalt,
            Art::PapierFreigabe,
            Art::Wissensstichtag,
            Art::Format,
        ]
        .into_iter()
        .find(|a| a.name() == name)
    }
}

/// Ein belegter Auftrag. Aus dem Journal entsteht nie ein sendbarer `GenehmigterAuftrag` und
/// keine `AuftragsKennung`; die Nummer bleibt eine Zahl.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuftragsBeleg {
    pub nr: u64,
    pub topf: TopfId,
    pub isin: Isin,
    pub richtung: Richtung,
    pub stueck: u64,
    pub limit: Cent,
    pub anlass: Anlass,
    pub stopp_bp: Option<i64>,
    /// Tauschkauf (#311 H1b): rechnet den Erlös dieser Verkäufe desselben Schlusses ein und
    /// füllt nur nach ihnen.
    pub nach: Vec<u64>,
}

/// Ein Tagesabschluss.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Abschluss {
    pub datum: Datum,
    /// Hoechststand des Depotwerts bis zu diesem Tag.
    pub hoechststand: Cent,
    /// Abdruck der Vorgeschichte bis zu diesem Tag: SHA-256 in Kleinbuchstaben-Hex. Wer ihn
    /// bildet, legt der Aufrufer fest; das Journal prueft nur die Form.
    pub abdruck: String,
}

/// Die am Abschluss belegten Bestände und der bis dahin aufgebaute Kursbestand.
#[derive(Debug)]
pub struct Schlussbeleg<'a> {
    pub abschluss: &'a Abschluss,
    pub toepfe: &'a BTreeMap<TopfId, Topf>,
    pub kurse: &'a [KursBeleg],
}

/// Format 1: Journale bis PR #15. Ein Auftrag darin ist mit seinem Ergebnis im naechsten Topf
/// gebucht und hat keine Zustaende.
pub const FORMAT_ALT: u8 = 1;
/// Format 2: Auftraege mit Zustandsmaschine und Deckung (R37).
pub const FORMAT: u8 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Wissensstand {
    zeit: Zeitpunkt,
    begruendungen: usize,
    kurse: usize,
    termine: usize,
    nachrichten: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct IbkrPapierUeberschuss {
    konto: String,
    aktuell: Cent,
    bewegungen: BTreeMap<String, IbkrPapierGeldbewegung>,
}

/// Der Stand, wie er aus dem Journal folgt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stand {
    topf_umbuchungen: BTreeMap<Datum, Cent>,
    format: u8,
    toepfe: BTreeMap<TopfId, Topf>,
    startgeld: BTreeMap<TopfId, Option<Cent>>,
    stopps: BTreeMap<(TopfId, Isin), Cent>,
    /// Mit noch nicht abgerechnetem Erlös gekaufte Werte und die Valuta, vor der ein
    /// freiwilliger Verkauf gesperrt ist (#311 H1a).
    valuta_sperren: BTreeMap<(TopfId, Isin), Datum>,
    auftraege: Vec<AuftragsLage>,
    pub(crate) vortage: u64,
    ausstiegsreserven: BTreeMap<u64, Ausstiegsreserve>,
    handelsbudget: Handelsbudget,
    pub(crate) echt_absichten: BTreeMap<u64, crate::echtversand::Versandabsicht>,
    pub(crate) echt_abgleiche: BTreeMap<u64, crate::ibkr_auftrag::Echtbeleg>,
    pub(crate) ibkr_piloten: BTreeMap<u64, crate::ibkr_auftrag::Pilotstand>,
    ibkr_papier_start: Option<(String, Cent)>,
    ibkr_papier_geldbewegungen: Option<IbkrPapierUeberschuss>,
    ausfuehrungsfolge: Vec<(usize, usize)>,
    kapitalmassnahmen: Vec<GebuchteKapitalmassnahme>,
    beobachtungen: Vec<(Datum, String)>,
    rss_abrufe: BTreeMap<String, Zeitpunkt>,
    kurse: Vec<KursBeleg>,
    termine: Vec<TerminBeleg>,
    nachrichten: Vec<NachrichtBeleg>,
    weltprognosen: Vec<PrognoseBeleg>,
    aufloesungen: Vec<crate::Aufloesung>,
    vorbereitungen: Vec<crate::Vorbereitung>,
    letzte_kennung: u64,
    ki: KiStand,
    pub(crate) ki_budget: Option<crate::ki_einstellungen::KiJournalBudget>,
    pub(crate) jahresrahmen: crate::jahresrahmen::JahresrahmenJournal,
    begruendungen: Vec<(Datum, String, String)>,
    lehren: Vec<(Datum, String, String)>,
    abschluss: Option<Abschluss>,
    historischer_hoechststand: Option<Cent>,
    papier_halt: Option<PapierHalt>,
    papier_verlustreferenz: Option<Cent>,
    papier_neustart: Option<Cent>,
    notbremse_freigabe: Option<Datum>,
    prueft_wiederanlauf: bool,
    seit_abschluss: usize,
    abrechnungstag: Option<Datum>,
    wissensstichtage: BTreeMap<Datum, Wissensstand>,
    abrechnungen: Abrechnungen,
    /// Je abgeschlossenem Tag die Toepfe zum Abschluss, aufsteigend (#118). Entsteht nur beim
    /// Lesen; das Journal schreibt dafuer nichts.
    tagesschluesse: Vec<(Datum, BTreeMap<TopfId, Topf>)>,
    schlussbelege: Vec<(Abschluss, usize)>,
}

pub(crate) fn papier_freigabe_text(tag: Datum, bargeld: Cent) -> String {
    format!("{tag};{};einrichtung;dialog", bargeld.0)
}

impl Stand {
    pub(crate) fn im_format(format: u8) -> Stand {
        Stand {
            format,
            ..Stand::default()
        }
    }

    /// Das Format, nach dem die Eintraege gelten: `FORMAT_ALT` oder `FORMAT`.
    pub fn format(&self) -> u8 {
        self.format
    }

    /// Letzter Abruf dieser Quelle, einschließlich exakt erkannter alter RSS-Vermerke.
    pub fn rss_abruf(&self, quelle: &str) -> Option<Zeitpunkt> {
        self.rss_abrufe.get(quelle).copied()
    }

    fn merke_rss_abruf(&mut self, a: crate::rss_abruf::RssAbruf) {
        self.rss_abrufe
            .entry(a.quelle)
            .and_modify(|t| *t = (*t).max(a.zeit))
            .or_insert(a.zeit);
    }

    /// Der zuletzt belegte Stand je Topf des Papierdepots.
    pub fn toepfe(&self) -> &BTreeMap<TopfId, Topf> {
        &self.toepfe
    }

    /// Bargeld bei der ersten Buchung des Topfs, sofern diese ohne Positionen war.
    pub fn startgeld_je_topf(&self, topf: TopfId) -> Option<Cent> {
        self.startgeld.get(&topf).copied().flatten()
    }

    /// Der aktuelle Überschuss des Papierkontos außerhalb des Handelsbudgets.
    /// Ohne Eröffnungsbeleg und Geldbewegungen ist er null.
    pub fn ibkr_papier_ueberschuss(&self, konto: &str) -> Result<Cent, &'static str> {
        if !kontonummer_gueltig(konto) {
            return Err("Keine gültige Papierkontokennung");
        }
        if let Some(buch) = &self.ibkr_papier_geldbewegungen {
            return if buch.konto == konto {
                Ok(buch.aktuell)
            } else {
                Err("Journal an ein anderes Papierkonto gebunden")
            };
        }
        match &self.ibkr_papier_start {
            Some((gebunden, ueberschuss)) if gebunden == konto => Ok(*ueberschuss),
            Some(_) => Err("Journal an ein anderes Papierkonto gebunden"),
            None => Ok(Cent::NULL),
        }
    }

    /// Erwarteter Überschuss, mit dem der vollständige Abgleich durchgeführt werden kann.
    /// `None` bedeutet, dass derselbe Beleg schon mit demselben Betrag und Datum gebucht wurde.
    pub fn ibkr_papier_geldbewegung_vorschau(
        &self,
        konto: &str,
        bewegung: &IbkrPapierGeldbewegung,
    ) -> Result<Option<Cent>, &'static str> {
        if self.format != FORMAT || self.toepfe.len() != 1 || !self.toepfe.contains_key(&TopfId::A)
        {
            return Err("Das IBKR-Papierjournal braucht genau einen Langfristbereich.");
        }
        let aktuell = self.ibkr_papier_ueberschuss(konto)?;
        self.pilotauftragskennung(konto)?;
        if let Some(alt) = self
            .ibkr_papier_geldbewegungen
            .as_ref()
            .and_then(|buch| buch.bewegungen.get(bewegung.referenz()))
        {
            return if alt == bewegung {
                Ok(None)
            } else {
                Err("Diese IBKR-Belegreferenz ist mit anderen Angaben bereits gebucht.")
            };
        }
        let danach = aktuell
            .checked_add(bewegung.betrag())
            .ok_or("Der neue Papierüberschuss ist nicht darstellbar.")?;
        if danach < Cent::NULL {
            return Err("Die Auszahlung übersteigt den Betrag außerhalb des Handelsbudgets.");
        }
        Ok(Some(danach))
    }

    /// Externe, bereits im Papierjournal gebuchte Geldbewegungen.
    pub fn ibkr_papier_geldbewegungen(&self) -> impl Iterator<Item = &IbkrPapierGeldbewegung> {
        self.ibkr_papier_geldbewegungen
            .iter()
            .flat_map(|buch| buch.bewegungen.values())
    }

    pub(crate) fn hat_ibkr_papier_start(&self) -> bool {
        self.ibkr_papier_start.is_some()
    }

    /// Für dieses IBKR-Papierkonto bei der Eröffnung belegtes Langfrist-Startkapital.
    pub fn ibkr_papier_startkapital(&self, konto: &str) -> Option<Cent> {
        let (gebunden, _) = self.ibkr_papier_start.as_ref()?;
        if gebunden != konto {
            return None;
        }
        self.startgeld_je_topf(TopfId::A)
    }

    /// Schutz-Stopp aus der letzten belegten Kaufausführung dieser Position.
    pub fn stoppkurs(&self, topf: TopfId, isin: &Isin) -> Option<Cent> {
        self.stopps.get(&(topf, isin.clone())).copied()
    }

    pub(crate) fn ausfuehrungsstopp(&self, nr: u64, m: &Meldung) -> Result<Option<Cent>, String> {
        let Meldung::Ausfuehrung(a) = m else {
            return Ok(None);
        };
        let Some(lage) = self.auftrag(nr) else {
            return Ok(None);
        };
        let b = &lage.beleg;
        let Some(bp) = b.stopp_bp else {
            return Ok(None);
        };
        let kurs = a
            .kurs
            .anteil_bp_auf(depot_kern::BP_GANZ.checked_sub(bp).ok_or("Stoppabstand")?)
            .filter(|kurs| kurs.0 > 0)
            .ok_or("Stoppkurs nicht berechenbar")?;
        Ok(Some(kurs))
    }

    pub(crate) fn stoppmeldung(&self, nr: u64, m: &Meldung) -> Result<Option<String>, String> {
        let Some(kurs) = self.ausfuehrungsstopp(nr, m)? else {
            return Ok(None);
        };
        let b = &self.auftrag(nr).ok_or("Auftrag fehlt")?.beleg;
        Ok(Some(format!(
            "{};{};{};{}",
            topf_name(b.topf),
            b.isin,
            kurs.0,
            meldung_text(nr, m)
        )))
    }

    /// Die Werte, die irgendein Topf haelt. Ihre Kurse sind Pflicht (`waehle_tageswerte`).
    pub fn gehalten(&self) -> BTreeSet<Isin> {
        self.toepfe
            .values()
            .flat_map(|t| t.positionen().keys().cloned())
            .collect()
    }

    /// Alle Auftraege mit ihrem Zustand, in der Reihenfolge ihrer Kennungen.
    pub fn auftraege(&self) -> &[AuftragsLage] {
        &self.auftraege
    }

    /// Ausführungen in der Reihenfolge ihrer Buchung im Journal.
    pub fn ausfuehrungsfolge(&self) -> impl Iterator<Item = (&AuftragsBeleg, &crate::Ausfuehrung)> {
        self.ausfuehrungsfolge
            .iter()
            .filter_map(|(auftrag, ausfuehrung)| {
                let lage = self.auftraege.get(*auftrag)?;
                Some((&lage.beleg, lage.ausfuehrungen.get(*ausfuehrung)?))
            })
    }

    pub fn kapitalmassnahmen(&self) -> &[GebuchteKapitalmassnahme] {
        &self.kapitalmassnahmen
    }

    /// Ausführungen und Splits in der Reihenfolge ihrer Buchung.
    pub fn bewertungsfolge(&self) -> impl Iterator<Item = Bewertungsschritt<'_>> {
        let mut ausfuehrungen = self.ausfuehrungsfolge();
        let mut massnahmen = self.kapitalmassnahmen.iter().peekable();
        let mut ausgefuehrt = 0_usize;
        std::iter::from_fn(move || {
            if massnahmen
                .peek()
                .is_some_and(|m| m.ausfuehrungen_vorher == ausgefuehrt)
            {
                return massnahmen
                    .next()
                    .map(|m| Bewertungsschritt::Split(&m.massnahme));
            }
            let (auftrag, ausfuehrung) = ausfuehrungen.next()?;
            ausgefuehrt = ausgefuehrt.saturating_add(1);
            Some(Bewertungsschritt::Ausfuehrung(auftrag, ausfuehrung))
        })
    }

    pub(crate) fn pruefe_kapitalmassnahme(&self, m: &Kapitalmassnahme) -> Result<u64, String> {
        if self.format != FORMAT || self.seit_abschluss != 0 {
            return Err(
                "Split nur nach einem abgeschlossenen Papiertag im aktuellen Journalformat".into(),
            );
        }
        let xetra = Kapitalmassnahme::xetra(self, m.topf, &m.quelle).as_ref() == Some(m);
        if !xetra {
            let tiingo = self.nachrichten().iter().any(|beleg| {
                crate::kapitalmassnahme::tiingo_split(beleg).is_some()
                    && crate::splitverdacht::kennung(beleg) == m.quelle
                    && Kapitalmassnahme::tiingo(self, m.topf, beleg).as_ref() == Some(m)
            });
            if !tiingo {
                return Err("Split stimmt mit keinem geprüften Quellenbeleg überein".into());
            }
            if self.kapitalmassnahmen.iter().any(|b| {
                b.massnahme.topf == m.topf
                    && b.massnahme.isin == m.isin
                    && b.massnahme.wirksam > m.wirksam
            }) {
                return Err("Für diese Position ist bereits ein späterer Split gebucht".into());
            }
        }
        if !self.kurse().iter().any(|b| {
            b.isin() == &m.isin
                && b.kurs().handelstag() == m.wirksam
                && b.kurs().herkunft() == Herkunft::Quelle
        }) {
            return Err("Für den Splittag fehlt ein belegter Schlusskurs".into());
        }
        if self.kapitalmassnahmen.iter().any(|b| {
            b.massnahme.topf == m.topf
                && b.massnahme.isin == m.isin
                && b.massnahme.wirksam == m.wirksam
        }) {
            return Err("Split für diesen Topf und Kurstag ist bereits gebucht".into());
        }
        if self.offene_auftraege().any(|a| a.beleg.isin == m.isin) {
            return Err(
                "Vor der Umbuchung müssen offene Aufträge für den Wert beendet sein".into(),
            );
        }
        if self.ausfuehrungsfolge().any(|(a, f)| {
            a.topf == m.topf
                && a.isin == m.isin
                && f.kurszeit
                    .and_then(Zeitpunkt::frankfurt_tag)
                    .is_none_or(|tag| tag >= m.wirksam)
        }) {
            return Err("Für diese Position ist eine Ausführung am oder nach dem Splittag belegt oder ihre Zeit fehlt".into());
        }
        let vorher = self.toepfe.get(&m.topf).map_or(0, |t| t.stueck(&m.isin));
        m.faktor
            .stueck(vorher)
            .filter(|n| *n > 0)
            .ok_or_else(|| "Split ergibt keinen ganzzahligen, positiven Papierbestand".into())
    }

    fn belege_kapitalmassnahme(&mut self, text: &str) -> Result<(), String> {
        let m = Kapitalmassnahme::lies(text).ok_or("Kapitalmaßnahme unlesbar")?;
        kanonisch(&m.text(), text)?;
        let danach = self.pruefe_kapitalmassnahme(&m)?;
        let mut topf = self.toepfe.get(&m.topf).cloned().ok_or("Topf fehlt")?;
        let vorher_gesamt = self
            .toepfe
            .values()
            .try_fold(0_u64, |summe, t| summe.checked_add(t.stueck(&m.isin)))
            .ok_or("Papierbestand: Überlauf")?;
        let danach_gesamt = vorher_gesamt
            .checked_sub(topf.stueck(&m.isin))
            .and_then(|rest| rest.checked_add(danach))
            .ok_or("Papierbestand: Überlauf")?;
        let stoppschluessel = (m.topf, m.isin.clone());
        let stopp = self
            .stopps
            .get(&stoppschluessel)
            .map(|kurs| {
                m.faktor
                    .stopp(*kurs)
                    .ok_or("Schutz-Stopp nach dem Split unberechenbar")
            })
            .transpose()?;
        topf.setze_bestand(m.isin.clone(), danach);
        self.toepfe.insert(m.topf, topf);
        if let Some(stopp) = stopp {
            self.stopps.insert(stoppschluessel, stopp);
        }
        self.kapitalmassnahmen.push(GebuchteKapitalmassnahme {
            massnahme: m,
            vorher_gesamt,
            danach_gesamt,
            ausfuehrungen_vorher: self.ausfuehrungsfolge.len(),
        });
        Ok(())
    }

    /// Der Auftrag mit dieser Kennung.
    pub(crate) fn vortag_schliessen(&mut self, nr: u64) -> Result<(), String> {
        let lage = self
            .auftraege
            .last_mut()
            .filter(|l| {
                l.beleg.nr == nr
                    && l.ausfuehrungen.is_empty()
                    && matches!(
                        l.zustand,
                        crate::AuftragsZustand::Unbekannt | crate::AuftragsZustand::Gesendet
                    )
            })
            .ok_or("Kein ungeklärter Versand")?;
        // Nur die lokale Reservierung verwerfen. Der Versandbeleg bleibt unverändert.
        lage.zustand = crate::AuftragsZustand::Verworfen;
        self.vortage = nr;
        Ok(())
    }
    pub fn auftrag(&self, nr: u64) -> Option<&AuftragsLage> {
        self.auftraege.iter().find(|l| l.beleg.nr == nr)
    }

    /// Die Auftraege, die noch keinen Endzustand haben.
    pub fn offene_auftraege(&self) -> impl Iterator<Item = &AuftragsLage> {
        self.auftraege.iter().filter(|l| l.zustand.offen())
    }

    pub fn aufloesungen(&self) -> &[crate::Aufloesung] {
        &self.aufloesungen
    }

    /// Die Auflösungen, die jetzt fällig sind: Prognosen ohne Auflösung, deren Zieltag
    /// abgeschlossen ist. Jede folgt allein aus dem Stand. Es zählt der zuletzt belegte
    /// Schlusskurs aus einer Quelle genau am Zieltag.
    pub fn faellige_aufloesungen(&self) -> Vec<crate::Aufloesung> {
        let Some(abgeschlossen) = self.abschluss.as_ref().map(|a| a.datum) else {
            return Vec::new();
        };
        self.weltprognosen
            .iter()
            .filter(|p| !self.aufloesungen.iter().any(|a| a.zu(p)))
            .filter_map(|p| {
                let zieltag =
                    crate::aufloesung::zieltag(&p.prognose.isin, p.datum, p.prognose.handelstage)?;
                if zieltag > abgeschlossen {
                    return None;
                }
                let schluss = self
                    .kurse
                    .iter()
                    .rev()
                    .find(|k| {
                        k.isin() == &p.prognose.isin
                            && k.kurs().handelstag() == zieltag
                            && k.kurs().herkunft() == Herkunft::Quelle
                    })
                    .map(|k| k.kurs().preis());
                Some(crate::Aufloesung {
                    datum: p.datum,
                    berater: p.berater,
                    isin: p.prognose.isin.clone(),
                    ereignis_nr: p.prognose.ereignis_nr,
                    zieltag,
                    schluss,
                    ergebnis: crate::aufloesung::bewerte(p, schluss),
                })
            })
            .collect()
    }

    pub fn vorbereitungen(&self) -> &[crate::Vorbereitung] {
        &self.vorbereitungen
    }

    pub fn weltprognosen(&self) -> &[PrognoseBeleg] {
        &self.weltprognosen
    }

    pub fn beobachtungen(&self) -> &[(Datum, String)] {
        &self.beobachtungen
    }

    /// Alle belegten Kurse in der Reihenfolge des Journals.
    pub fn kurse(&self) -> &[KursBeleg] {
        &self.kurse
    }

    /// Alle belegten Termine in der Reihenfolge des Journals, auch alte Fassungen.
    pub fn termine(&self) -> &[TerminBeleg] {
        &self.termine
    }

    /// Je Kennung die juengste Fassung eines Termins.
    pub fn aktuelle_termine(&self) -> BTreeMap<&str, &TerminBeleg> {
        self.termine
            .iter()
            .map(|b| (b.termin().kennung(), b))
            .collect()
    }

    /// Die juengste Fassung des Termins mit dieser Kennung.
    pub fn termin(&self, kennung: &str) -> Option<&TerminBeleg> {
        self.termine
            .iter()
            .rev()
            .find(|b| b.termin().kennung() == kennung)
    }

    /// Alle belegten Nachrichten in der Reihenfolge des Journals.
    pub fn nachrichten(&self) -> &[NachrichtBeleg] {
        &self.nachrichten
    }

    /// Der letzte Abruf eines belegten Kurses, Termins oder einer Nachricht. Kein Abruf faellt
    /// dahinter zurueck.
    fn letzter_abruf(&self) -> Option<Zeitpunkt> {
        let k = self.kurse.last().map(KursBeleg::abruf);
        let t = self.termine.last().map(TerminBeleg::abruf);
        let n = self.nachrichten.last().map(NachrichtBeleg::abruf);
        k.max(t).max(n)
    }

    /// Das KI-Kassenbuch.
    pub fn ki(&self) -> &KiStand {
        &self.ki
    }

    /// Begruendungen: Datum, wer, Text.
    /// Vorzeichen positiv für Bargeldzugang bei Dachs.
    pub fn topf_umbuchungen(&self) -> &BTreeMap<Datum, Cent> {
        &self.topf_umbuchungen
    }

    pub fn lehren(&self) -> &[(Datum, String, String)] {
        &self.lehren
    }

    pub fn begruendungen(&self) -> &[(Datum, String, String)] {
        &self.begruendungen
    }

    /// Je abgeschlossenem Tag der Stand der Toepfe zum Abschluss, aufsteigend nach Datum. Ein
    /// angefangener Tag ohne Abschluss erscheint nicht.
    pub fn tagesschluesse(&self) -> &[(Datum, BTreeMap<TopfId, Topf>)] {
        &self.tagesschluesse
    }

    /// Der Abschluss und die bis zu seiner Journalzeile vorliegenden Kursbelege.
    pub fn schlussbeleg(&self, tag: Datum) -> Option<Schlussbeleg<'_>> {
        let index = self
            .tagesschluesse
            .binary_search_by_key(&tag, |(tag, _)| *tag)
            .ok()?;
        let (_, toepfe) = self.tagesschluesse.get(index)?;
        let (abschluss, kursanzahl) = self.schlussbelege.get(index)?;
        Some(Schlussbeleg {
            abschluss,
            toepfe,
            kurse: self.kurse.get(..*kursanzahl)?,
        })
    }

    /// Der letzte Tagesabschluss.
    pub fn abschluss(&self) -> Option<&Abschluss> {
        self.abschluss.as_ref()
    }

    /// Zahl der Eintraege seit dem letzten Abschluss, ohne Kurs-, Termin- und Nachrichtenbelege. Mehr als
    /// null heisst: Ein Tag ist angefangen und nicht abgeschlossen.
    pub fn seit_abschluss(&self) -> usize {
        self.seit_abschluss
    }

    /// Die groesste belegte Auftragskennung; 0, wenn es noch keine gibt.
    pub fn letzte_kennung(&self) -> u64 {
        self.letzte_kennung
    }

    pub fn historischer_hoechststand(&self) -> Option<Cent> {
        self.historischer_hoechststand
    }

    pub fn papier_halt(&self) -> Option<PapierHalt> {
        self.papier_halt
    }

    pub fn notbremse_aktiv(&self) -> bool {
        self.papier_halt.is_some()
    }

    pub fn papier_verlustsperre_aktiv(&self) -> bool {
        self.papier_halt == Some(PapierHalt::Gesamtverlust)
    }

    /// Prueft den belegten Gesamtverlust. Beim ersten Tag liefert der Lauf den Startwert.
    pub fn papier_gesamtverlust_erreicht(
        &self,
        wert: Cent,
        startwert: Option<Cent>,
    ) -> Option<bool> {
        let hoch = self
            .papier_verlustreferenz
            .or(self.historischer_hoechststand)
            .max(startwert)?;
        Some(Grenzen::standard().papier_gesamtverlust_erreicht(wert, hoch))
    }

    pub fn papier_waechterreferenz(&self) -> Option<Cent> {
        self.papier_neustart
            .or_else(|| self.abschluss.as_ref().map(|a| a.hoechststand))
    }

    /// Kandidat fuer eine ausdrueckliche Freigabe. Der Kontoabgleich folgt vor dem Schreiben.
    pub fn papier_freigabe_bargeld(&self) -> Option<Cent> {
        if self.papier_verlustsperre_aktiv()
            && self.seit_abschluss == 0
            && self.abschluss.is_some()
            && self.gehalten().is_empty()
            && self.offene_auftraege().next().is_none()
        {
            return self.papier_bargeld().filter(|c| *c > Cent::NULL);
        }
        None
    }

    pub fn prueft_wiederanlauf(&self) -> bool {
        self.prueft_wiederanlauf
    }

    pub(crate) fn papier_bargeld(&self) -> Option<Cent> {
        self.toepfe
            .values()
            .try_fold(Cent::NULL, |summe, topf| summe.checked_add(topf.bargeld()))
    }

    pub fn wissensstichtag(&self, tag: Datum) -> Option<Zeitpunkt> {
        Some(self.wissensstichtage.get(&tag)?.zeit)
    }

    /// Handelstage mit eigenem belegtem Wissensstichtag.
    pub fn tage_mit_wissensstichtag(&self) -> impl Iterator<Item = Datum> + '_ {
        self.wissensstichtage.keys().copied()
    }

    /// Journalbegründungen, die beim Schreiben des Wissensstichtags bereits vorlagen.
    pub fn begruendungen_bis_stichtag(&self, tag: Datum) -> Option<&[(Datum, String, String)]> {
        self.begruendungen
            .get(..self.wissensstichtage.get(&tag)?.begruendungen)
    }

    /// Nur die Quellenzeilen, die beim Schreiben des Wissensstichtags im Journal standen.
    /// Der Aufrufer schränkt zusätzlich über die Abrufzeit ein.
    pub fn kurse_bis_stichtag(&self, tag: Datum) -> Option<&[KursBeleg]> {
        self.kurse.get(..self.wissensstichtage.get(&tag)?.kurse)
    }

    pub fn termine_bis_stichtag(&self, tag: Datum) -> Option<&[TerminBeleg]> {
        self.termine.get(..self.wissensstichtage.get(&tag)?.termine)
    }

    pub fn nachrichten_bis_stichtag(&self, tag: Datum) -> Option<&[NachrichtBeleg]> {
        self.nachrichten
            .get(..self.wissensstichtage.get(&tag)?.nachrichten)
    }

    /// Die für den Papiertag ausdrücklich referenzierten Originalkurse.
    pub fn kursgrundlage(&self, tag: Datum) -> Option<Vec<&KursBeleg>> {
        let stichtag = self.wissensstichtag(tag)?;
        let kurse = self.kurse_bis_stichtag(tag)?;
        let mut belege = self
            .begruendungen
            .iter()
            .filter(|(datum, wer, _)| *datum == tag && wer == KURSGRUNDLAGE);
        let mut felder = belege.next()?.2.split_ascii_whitespace();
        if belege.next().is_some() || felder.next()? != "v1" {
            return None;
        }
        let mut isins = BTreeSet::new();
        felder
            .map(|feld| {
                let beleg = kurse.get(feld.parse::<usize>().ok()?)?;
                (beleg.abruf() <= stichtag
                    && beleg.kurs().herkunft() == Herkunft::Quelle
                    && isins.insert(beleg.isin()))
                .then_some(beleg)
            })
            .collect()
    }

    pub fn abrechnungstag(&self) -> Option<Datum> {
        self.abrechnungstag
    }

    pub fn abrechnungen(&self) -> &Abrechnungen {
        &self.abrechnungen
    }

    /// Werte dieses Topfes, die mit noch nicht abgerechnetem Verkaufserlös gekauft wurden und
    /// vor dieser Valuta nicht freiwillig verkauft werden dürfen (#311 H1a). Stopp, Notbremse
    /// und andere zwingende Ausstiege verkaufen trotzdem.
    pub fn vor_valuta(&self, topf: TopfId, tag: Datum) -> Vec<(Isin, Datum)> {
        self.valuta_sperren
            .iter()
            .filter(|((t, _), valuta)| *t == topf && **valuta > tag)
            .map(|((_, isin), valuta)| (isin.clone(), *valuta))
            .collect()
    }

    /// Ein Tauschkauf, dessen Verkauf ungefüllt endete, kann nicht mehr füllen (#311 H1b).
    pub fn tausch_unmoeglich(&self, l: &AuftragsLage) -> bool {
        l.beleg.nach.iter().any(|v| {
            self.auftrag(*v).is_none_or(|s| {
                !s.zustand.offen() && s.zustand != crate::auftrag::AuftragsZustand::Gefuellt
            })
        })
    }

    /// Schlechtester Erlös der offenen Verkäufe `nach`, an denen Tauschkäufe hängen: Limit mal
    /// offene Stück abzüglich der höchsten Gebühr, jeder Verkauf einmal (#311 H1b).
    pub fn tauscherloes(
        &self,
        nach: impl IntoIterator<Item = u64>,
        gebuehren: &depot_kern::Gebuehren,
    ) -> Option<Cent> {
        let nach: BTreeSet<u64> = nach.into_iter().collect();
        let mut summe = Cent::NULL;
        for v in nach {
            let Some(s) = self.auftrag(v) else {
                continue;
            };
            if s.beleg.richtung != Richtung::Verkauf || !s.zustand.offen() {
                continue;
            }
            let volumen = s.beleg.limit.mal_stueck(s.offen_stueck())?;
            let netto = volumen.checked_sub(gebuehren.fuer(volumen)?)?;
            summe = summe.checked_add(netto.max(Cent::NULL))?;
        }
        Some(summe)
    }

    /// Gefüllte Verkaufserlöse vor ihrer Valuta. Sie sind für Käufe schon frei (#311 H1a);
    /// was damit gekauft wird, sperrt `vor_valuta`.
    pub fn nicht_gutgeschrieben(&self, topf: TopfId) -> Option<Cent> {
        self.gesperrt(topf)
    }

    /// Nächster Valuta-Tag eines noch nicht freigegebenen Verkaufserlöses.
    pub fn naechste_valuta(&self, topf: TopfId) -> Option<Datum> {
        self.offene_valuta(topf).map(|(valuta, _)| *valuta).min()
    }

    pub(crate) fn gesperrt(&self, topf: TopfId) -> Option<Cent> {
        self.offene_valuta(topf)
            .try_fold(Cent::NULL, |summe, (_, netto)| summe.checked_add(*netto))
    }

    fn offene_valuta(&self, topf: TopfId) -> impl Iterator<Item = &(Datum, Cent)> {
        self.auftraege
            .iter()
            .filter(move |l| l.beleg.topf == topf)
            .filter_map(|l| self.abrechnungen.get(&l.beleg.nr))
            .filter(|(valuta, _)| self.abrechnungstag.is_none_or(|tag| *valuta > tag))
    }

    /// Wendet einen Eintrag an. Ein Fehler laesst den Stand unveraendert.
    pub(crate) fn anwenden(&mut self, art: Art, inhalt: &str) -> Result<(), String> {
        crate::ibkr_auftrag::pruefe_journalart(self, art, inhalt)?;
        match art {
            Art::Kapitalmassnahme => return self.belege_kapitalmassnahme(inhalt),
            Art::Beobachtung => {
                if self.belege_beobachtung(inhalt)? {
                    return Ok(());
                }
            }
            Art::Topf => {
                let t = lies_topf(inhalt).ok_or("Topf unlesbar")?;
                kanonisch(&topf_text(&t), inhalt)?;
                self.belege_topf(t)?;
            }
            // Belege von aussen beginnen keinen Tag: Der Sammler schreibt sie vor dem Papiertag
            // ins selbe Journal; sie fragen niemanden und reservieren nichts.
            Art::Kurs => return self.belege_kurs(inhalt),
            Art::Termin => return self.belege_termin(inhalt),
            Art::Nachricht => return self.belege_nachricht(inhalt),
            Art::RssAbruf => {
                let a =
                    crate::rss_abruf::RssAbruf::lies(inhalt).ok_or("RSS-Abrufvermerk unlesbar")?;
                self.merke_rss_abruf(a);
                return Ok(());
            }
            Art::Vorbereitung => {
                if self.seit_abschluss > 0 {
                    return Err("Vorbereitung während eines offenen Papiertags".into());
                }
                crate::vorbereitung::anwenden(&mut self.vorbereitungen, &mut self.ki, inhalt)?;
                return Ok(());
            }
            Art::Weltprognose => self.belege_weltprognose(inhalt)?,
            Art::Aufloesung => return self.loese_auf(inhalt),
            Art::TopfUmbuchung => self.buche_topfgeld(inhalt)?,
            Art::Auftrag | Art::EchtVersand => self.belege_auftragart(art, inhalt)?,
            Art::Zustand | Art::Stopp => self.belege_meldung(art, inhalt)?,
            Art::Ausstiegsabgleich => return self.belege_ausstiegsabgleich(inhalt),
            Art::EchtAbgleich => crate::ibkr_auftrag::echt_anwenden(self, inhalt)?,
            Art::IbkrVortag => crate::ibkr_auftrag::weg_v::anwenden(self, inhalt)?,
            Art::IbkrPilot => crate::ibkr_auftrag::anwenden(self, inhalt)?,
            Art::IbkrPapierStart => self.belege_ibkr_papier_start(inhalt)?,
            Art::IbkrPapierGeldbewegung => return self.belege_ibkr_papier_geldbewegung(inhalt),
            Art::KiBudget => return crate::ki_einstellungen::belege_register_budget(self, inhalt),
            Art::Jahresrahmen => return crate::jahresrahmen::anwenden(self, inhalt),
            Art::KiGrenzen => {
                let (inhalt, bereich) =
                    lies_bereichsbeleg(inhalt).ok_or("KI-Kontobereich unlesbar")?;
                self.ki.abdruck(inhalt)?;
                if bereich == KiKontobereich::Echt {
                    return Ok(());
                }
            }
            Art::Ki => {
                let (inhalt, bereich) =
                    lies_bereichsbeleg(inhalt).ok_or("KI-Kontobereich unlesbar")?;
                let wiederholung = inhalt.rsplit_once(";wiederholung;").map(|(_, nr)| nr);
                if let Some(nr) = wiederholung {
                    self.pruefe_ki_folgekontext(nr)?;
                }
                let zweck = self.ki.buche(inhalt, bereich)?;
                if bereich == KiKontobereich::Echt
                    || zweck.ohne_handelsbeginn()
                    || (wiederholung.is_some() && zweck == crate::KiZweck::Vorbereitung)
                {
                    return Ok(());
                }
            }
            Art::KiAufruf => return self.ki.belege_aufruf(inhalt),
            Art::NeuroErgebnis => return self.ki.belege_neuroergebnis(inhalt),
            Art::KiAbrechnung => {
                self.ki.rechne_ab(inhalt)?;
                return Ok(());
            }
            Art::Lehre => return self.belege_lehre(inhalt),
            Art::Begruendung => {
                let b = lies_begruendung(inhalt).ok_or("Begründung unlesbar")?;
                kanonisch(&begruendung_text(b.0, &b.1, &b.2), inhalt)?;
                self.lies_alten_papier_halt(b.0, &b.1, &b.2);
                self.begruendungen.push(b);
            }
            Art::Format => {
                self.stelle_format_um(inhalt)?;
                return Ok(());
            }
            Art::Abrechnungstag => self.beginne_abrechnung(inhalt)?,
            Art::NotbremseFreigabe => return self.belege_wiederanlauf(inhalt),
            Art::PapierHalt => self.belege_papier_halt(inhalt)?,
            Art::PapierFreigabe => return self.belege_papier_freigabe(inhalt),
            Art::Wissensstichtag => self.belege_wissensstichtag(inhalt)?,
            Art::Abschluss => {
                return self.schliesse_ab(inhalt);
            }
        }
        self.seit_abschluss = self.seit_abschluss.saturating_add(1);
        Ok(())
    }

    fn belege_topf(&mut self, topf: Topf) -> Result<(), String> {
        self.pruefe_deckung(&topf, None, None)?;
        self.startgeld
            .entry(topf.id())
            .or_insert_with(|| topf.positionen().is_empty().then(|| topf.bargeld()));
        self.stopps
            .retain(|(id, isin), _| *id != topf.id() || topf.stueck(isin) > 0);
        self.toepfe.insert(topf.id(), topf);
        Ok(())
    }

    fn belege_ibkr_papier_start(&mut self, inhalt: &str) -> Result<(), String> {
        if self.format != FORMAT || self.ibkr_papier_start.is_some() || !self.toepfe.is_empty() {
            return Err("IBKR-Papiereröffnung braucht ein neues, leeres Journal".into());
        }
        let (konto, gesamt) = inhalt
            .split_once(';')
            .ok_or("IBKR-Papiereröffnung unlesbar")?;
        let gesamt = gesamt
            .parse::<i64>()
            .map(Cent)
            .map_err(|_| "Gesamtbargeld unlesbar")?;
        kanonisch(&format!("{konto};{}", gesamt.0), inhalt)?;
        if !kontonummer_gueltig(konto) {
            return Err("Keine gültige Papierkontokennung".into());
        }
        let start = LANGFRIST.startkapital;
        let ueberschuss = gesamt
            .checked_sub(start)
            .filter(|wert| *wert >= Cent::NULL)
            .ok_or("Gesamtbargeld reicht nicht für das Langfrist-Startbudget")?;
        let topf = Topf::neu(TopfId::A, start).map_err(|_| "Langfristtopf unzulässig")?;
        self.belege_topf(topf)?;
        self.ibkr_papier_start = Some((konto.to_owned(), ueberschuss));
        Ok(())
    }

    fn belege_ibkr_papier_geldbewegung(&mut self, inhalt: &str) -> Result<(), String> {
        let (konto, bewegung) =
            IbkrPapierGeldbewegung::lies(inhalt).ok_or("IBKR-Papier-Geldbewegung unlesbar")?;
        kanonisch(&bewegung.text(konto), inhalt)?;
        let aktuell = self
            .ibkr_papier_geldbewegung_vorschau(konto, &bewegung)?
            .ok_or("Diese IBKR-Belegreferenz ist bereits gebucht.")?;
        let buch = self
            .ibkr_papier_geldbewegungen
            .get_or_insert_with(|| IbkrPapierUeberschuss {
                konto: konto.to_owned(),
                aktuell,
                bewegungen: BTreeMap::new(),
            });
        buch.aktuell = aktuell;
        buch.bewegungen
            .insert(bewegung.referenz().to_owned(), bewegung);
        Ok(())
    }

    fn pruefe_ki_folgekontext(&self, nr: &str) -> Result<(), String> {
        let nr = nr.parse::<usize>().map_err(|_| "KI-Erstbuchung unlesbar")?;
        let (zweck, _) = self.ki.buchungsbeleg(nr).ok_or("KI-Erstbuchung fehlt")?;
        match zweck {
            crate::KiZweck::Vorbereitung => {
                let b = self.ki.buchungen().get(nr).ok_or("KI-Erstbuchung fehlt")?;
                let offen = self.vorbereitungen().last().is_some_and(|p| {
                    p.zeit.datum() == Some(b.datum)
                        && p.reserviert.contains(&b.berater)
                        && !p.antworten.iter().any(|a| a.berater == b.berater)
                });
                if !offen {
                    return Err("Vorbereitung für KI-Wiederholung nicht offen".into());
                }
            }
            crate::KiZweck::Neurofrage if self.seit_abschluss != 0 => {
                return Err("Papierlauf für NeuroSchlopf-Wiederholung offen".into());
            }
            _ => {}
        }
        Ok(())
    }

    fn buche_topfgeld(&mut self, inhalt: &str) -> Result<(), String> {
        let (datum, nach_a) = inhalt.split_once(';').ok_or("Topfumbuchung unlesbar")?;
        let datum = Datum::lies(datum).ok_or("Datum der Topfumbuchung unlesbar")?;
        let nach_a = Cent(
            nach_a
                .parse()
                .map_err(|_| "Betrag der Topfumbuchung unlesbar")?,
        );
        kanonisch(&format!("{datum};{}", nach_a.0), inhalt)?;
        if nach_a == Cent::NULL
            || self.abrechnungstag != Some(datum)
            || self.papier_halt.is_some()
            || self.offene_auftraege().next().is_some()
            || self.topf_umbuchungen.contains_key(&datum)
            || self.abschluss.as_ref().is_some_and(|a| a.datum >= datum)
        {
            return Err("Topfumbuchung nicht zulässig".into());
        }
        let nach_b = Cent(nach_a.0.checked_neg().ok_or("Topfumbuchung Überlauf")?);
        let anwenden = |id, betrag| -> Result<Topf, String> {
            let alt = self.toepfe.get(&id).ok_or("Topf fehlt")?;
            let bar = alt
                .bargeld()
                .checked_add(betrag)
                .ok_or("Bargeld Überlauf")?;
            let mut neu = Topf::neu(id, bar).map_err(|e| format!("{e:?}"))?;
            for (isin, stueck) in alt.positionen() {
                neu.setze_bestand(isin.clone(), *stueck);
            }
            self.pruefe_deckung(&neu, None, None)?;
            Ok(neu)
        };
        let a = anwenden(TopfId::A, nach_a)?;
        let b = anwenden(TopfId::B, nach_b)?;
        self.toepfe.insert(TopfId::A, a);
        self.toepfe.insert(TopfId::B, b);
        self.topf_umbuchungen.insert(datum, nach_a);
        Ok(())
    }

    fn belege_lehre(&mut self, inhalt: &str) -> Result<(), String> {
        let (datum, wer, text) = lies_begruendung(inhalt).ok_or("Lehre unlesbar")?;
        kanonisch(&begruendung_text(datum, &wer, &text), inhalt)?;
        if datum.wochentag() != Some(6)
            || !matches!(wer.as_str(), "Dachs" | "Maus")
            || text.len() > 3_200
        {
            return Err("Lehre ungültig".into());
        }
        let versuch = self
            .lehren
            .iter()
            .rev()
            .find(|(tag, ki, _)| *tag == datum && ki == &wer);
        match (versuch, text.as_str()) {
            (None, "begonnen") => (),
            (Some((_, _, vorher)), _) if vorher == "begonnen" && text != "begonnen" => (),
            _ => return Err("Rückschau fehlt oder wurde schon protokolliert".into()),
        }
        self.lehren.push((datum, wer, text));
        Ok(())
    }

    fn belege_auftrag(&mut self, inhalt: &str) -> Result<(), String> {
        let (b, ausstiegsreserve, kosten) = lies_auftrag(inhalt).ok_or("Auftrag unlesbar")?;
        kanonisch(&auftrag_text(&b, ausstiegsreserve, kosten), inhalt)?;
        let nr = b.nr;
        if nr <= self.letzte_kennung {
            return Err(format!(
                "Auftragskennung {nr} nicht größer als die letzte ({})",
                self.letzte_kennung
            ));
        }
        if let Some(beleg) = ausstiegsreserve {
            self.pruefe_ausstiegsreservierung(&b, beleg)?;
        }
        if self.format == FORMAT_ALT {
            if kosten.is_some() {
                return Err("Handelsbudgetbeleg im Format 1".into());
            }
            // Format 1: Das Ergebnis steht im naechsten Topf; der Auftrag bindet nichts.
            self.letzte_kennung = nr;
            self.auftraege.push(AuftragsLage::alt(b));
            return Ok(());
        }
        let topf = self
            .toepfe
            .get(&b.topf)
            .ok_or_else(|| format!("Auftrag {nr}: Topf {:?} fehlt", b.topf))?;
        for v in &b.nach {
            let gueltig = self.auftrag(*v).is_some_and(|l| {
                l.beleg.topf == b.topf && l.beleg.richtung == Richtung::Verkauf && l.zustand.offen()
            });
            if !gueltig {
                return Err(format!(
                    "Auftrag {nr}: Tausch nach {v} ohne offenen Verkauf desselben Topfes"
                ));
            }
        }
        let neu = AuftragsLage::reserviert(b);
        self.pruefe_deckung(topf, Some(&neu), ausstiegsreserve)?;
        self.merke_kostenauftrag(&neu.beleg, kosten, ausstiegsreserve);
        if let Some(beleg) = ausstiegsreserve {
            self.ausstiegsreserven
                .insert(nr, Ausstiegsreserve::neu(beleg));
        }
        self.letzte_kennung = nr;
        self.auftraege.push(neu);
        Ok(())
    }

    fn belege_auftragart(&mut self, art: Art, inhalt: &str) -> Result<(), String> {
        if art == Art::Auftrag {
            return self.belege_auftrag(inhalt);
        }
        let (versuch, auftrag) = crate::echtversand::Versandabsicht::lesen(inhalt)
            .ok_or("Echtgeld-Versandabsicht unlesbar")?;
        let (beleg, _, _) = lies_auftrag(auftrag).ok_or("Echtgeld-Auftrag unlesbar")?;
        if self.format != FORMAT || beleg.nr != versuch.nr() || beleg.topf != TopfId::A {
            return Err("Echtgeld-Versandabsicht passt nicht zum Auftrag".into());
        }
        let mut stand = self.clone();
        stand.belege_auftrag(auftrag)?;
        stand.echt_absichten.insert(beleg.nr, versuch.clone());
        stand.melde(
            beleg.nr,
            &Meldung::GesendetAm(versuch.zeit(), versuch.frist()),
            None,
        )?;
        *self = stand;
        Ok(())
    }

    fn belege_meldung(&mut self, art: Art, inhalt: &str) -> Result<(), String> {
        let (meldung, stopp) = if art == Art::Stopp {
            let felder: Vec<_> = inhalt.splitn(4, ';').collect();
            let [_, _, kurs, meldung] = felder.as_slice() else {
                return Err("Stoppbeleg unlesbar".into());
            };
            (
                *meldung,
                Some(Cent(kurs.parse().map_err(|_| "Stoppkurs unlesbar")?)),
            )
        } else {
            (inhalt, None)
        };
        let (nr, m) = lies_meldung(meldung).ok_or("Zustand unlesbar")?;
        if self.echt_absichten.contains_key(&nr)
            && !matches!(m, Meldung::NichtGesendet | Meldung::Unbekannt)
        {
            return Err("Echtauftrag erfordert Brokerbeleg".into());
        }
        let soll = self.stoppmeldung(nr, &m)?;
        match (soll, stopp) {
            (Some(text), Some(_)) => kanonisch(&text, inhalt)?,
            (None, None) => kanonisch(&meldung_text(nr, &m), inhalt)?,
            _ => return Err("Stoppbeleg passt nicht zur Ausführung".into()),
        }
        self.melde(nr, &m, stopp)
    }

    fn stelle_format_um(&mut self, inhalt: &str) -> Result<(), String> {
        kanonisch(&FORMAT.to_string(), inhalt)?;
        if self.format != FORMAT_ALT {
            return Err(format!("Umstellung im Format {}", self.format));
        }
        if self.seit_abschluss > 0 {
            return Err("Umstellung nur ohne angefangenen Tag".into());
        }
        self.format = FORMAT;
        Ok(())
    }

    fn belege_beobachtung(&mut self, inhalt: &str) -> Result<bool, String> {
        let b = lies_beobachtung(inhalt).ok_or("Beobachtung unlesbar")?;
        kanonisch(&beobachtung_text(b.0, &b.1), inhalt)?;
        let rss = crate::rss_abruf::RssAbruf::aus_alt(b.0, &b.1);
        if let Some(a) = rss {
            self.merke_rss_abruf(a);
            Ok(true)
        } else {
            // Abrufbeobachtungen eröffnen keinen Papiertag. Nach einem Schutz-Halt
            // gilt das nur für genau eine Antwort auf eine offene Leseanfrage.
            let vom_sammler = depot_kern::tiingo::ist_rundungsbeobachtung(&b.1)
                || crate::schutzkurs::ist_nachtrag(self, &b);
            self.beobachtungen.push(b);
            Ok(vom_sammler)
        }
    }

    /// Eine Auflösung gilt nur, wenn sie genau so aus dem Stand folgt (#114).
    fn loese_auf(&mut self, inhalt: &str) -> Result<(), String> {
        let a = crate::Aufloesung::lies(inhalt).ok_or("Auflösung unlesbar")?;
        if !self.faellige_aufloesungen().contains(&a) {
            return Err(format!(
                "Auflösung passt nicht zu Prognose, Zieltag oder Schlusskurs: {inhalt}"
            ));
        }
        self.aufloesungen.push(a);
        Ok(())
    }

    // Am Morgen gibt es noch keinen Schluss des Entscheidungstags. Nur der vor der
    // Beratung ausgewählte Originalbeleg darf den Preis erklären. Die Kursgrundlage
    // begrenzt sowohl die Journalposition als auch die Abrufzeit am Wissensstichtag.
    fn morgenkurs_der_prognose(&self, b: &PrognoseBeleg, start: Zeitpunkt) -> bool {
        let isin = &b.prognose.isin;
        let Some(boerse) = depot_kern::liste::boerse_von(isin) else {
            return false;
        };
        let Some(tag) = boerse.bezugstag(b.datum) else {
            return false;
        };
        self.kursgrundlage(b.datum).is_some_and(|kurse| {
            kurse.into_iter().any(|k| {
                k.isin() == isin
                    && k.kurs().handelstag() == tag
                    && boerse.schluss(tag) == Some(k.kurs().zeitpunkt())
                    && k.kurs().preis() == b.ausgangskurs
                    && k.abruf().frankfurt_tag() == Some(b.datum)
                    && start
                        .sekunden_seit(k.abruf())
                        .is_some_and(|alter| alter <= Grenzen::standard().kurs_hoechstalter_s())
            })
        })
    }

    fn belege_weltprognose(&mut self, inhalt: &str) -> Result<(), String> {
        let b = PrognoseBeleg::lies(inhalt).ok_or("Weltprognose unlesbar")?;
        if self.abrechnungstag != Some(b.datum) {
            return Err(
                "Weltprognose: Prognosetag stimmt nicht mit dem Abrechnungstag überein".into(),
            );
        }
        if self.abschluss.as_ref().is_some_and(|a| a.datum >= b.datum) {
            return Err("Weltprognose: Prognosetag ist bereits abgeschlossen".into());
        }
        if self
            .weltprognosen
            .iter()
            .any(|alt| alt.datum == b.datum && alt.berater == b.berater)
        {
            return Err(
                "Weltprognose: Für diesen Berater und Tag liegt bereits ein Beleg vor".into(),
            );
        }
        if b.prognose
            .ereignis_nr
            .checked_sub(1)
            .and_then(|nr| {
                self.beobachtungen
                    .iter()
                    .filter(|(tag, _)| *tag == b.datum)
                    .nth(nr)
            })
            .is_none_or(|(_, e)| *e != b.ereignis)
        {
            return Err("Weltprognose: Ereignisnummer und Ereignistext passen nicht zum Journalbeleg des Prognosetags".into());
        }
        if let Some(start) = self
            .wissensstichtag(b.datum)
            .filter(|t| depot_kern::liste::morgenlauf(*t))
        {
            if !self.morgenkurs_der_prognose(&b, start) {
                return Err("Weltprognose: Der Ausgangspreis ist nicht durch den ausgewählten Bezugsschluss des Morgenlaufs belegt".into());
            }
        } else if !self.kurse.iter().any(|k| {
            k.isin() == &b.prognose.isin
                && k.kurs().handelstag() == b.datum
                && k.kurs().preis() == b.ausgangskurs
                && k.kurs().herkunft() == Herkunft::Quelle
        }) {
            return Err(
                "Weltprognose: Kein Quellenkurs mit diesem Ausgangspreis am Prognosetag belegt"
                    .into(),
            );
        }
        self.weltprognosen.push(b);
        Ok(())
    }

    fn schliesse_ab(&mut self, inhalt: &str) -> Result<(), String> {
        let a = lies_abschluss(inhalt).ok_or("Abschluss unlesbar")?;
        kanonisch(&abschluss_text(&a), inhalt)?;
        // Nur bestaetigte, zeitbelegte Papierorders duerfen in den naechsten Tag.
        if let Some(l) = self.offene_auftraege().find(|l| !ueber_nacht(l)) {
            return Err(format!(
                "Abschluss mit offenem Auftrag {} ({:?})",
                l.beleg.nr, l.zustand
            ));
        }
        if let Some(vorher) = &self.abschluss
            && a.datum <= vorher.datum
        {
            return Err(format!(
                "Abschluss {} nicht nach dem letzten ({})",
                datum_text(a.datum),
                datum_text(vorher.datum)
            ));
        }
        if let Some(tag) = self.abrechnungstag
            && a.datum != tag
        {
            return Err("Abschluss passt nicht zum Abrechnungstag".into());
        }
        self.historischer_hoechststand = self.historischer_hoechststand.max(Some(a.hoechststand));
        self.papier_verlustreferenz = self
            .papier_verlustreferenz
            .map(|hoch| hoch.max(a.hoechststand));
        self.papier_neustart = None;
        self.tagesschluesse.push((a.datum, self.toepfe.clone()));
        self.schlussbelege.push((a.clone(), self.kurse.len()));
        self.abschluss = Some(a);
        self.seit_abschluss = 0;
        Ok(())
    }

    fn lies_alten_papier_halt(&mut self, tag: Datum, wer: &str, text: &str) {
        if wer == "Waechter" {
            match text {
                ALTE_VERLUSTSPERRE => self.papier_halt = Some(PapierHalt::Gesamtverlust),
                ALTE_NOTBREMSE
                    if self.papier_halt.is_none()
                        && self
                            .notbremse_freigabe
                            .is_none_or(|freigabe| tag > freigabe) =>
                {
                    self.papier_halt = Some(PapierHalt::Notbremse);
                }
                _ => {}
            }
        }
    }

    fn belege_papier_halt(&mut self, inhalt: &str) -> Result<(), String> {
        let (tag, grund) = inhalt.split_once(';').ok_or("Papier-Halt unlesbar")?;
        let tag = Datum::lies(tag).ok_or("Tag des Papier-Halts unlesbar")?;
        let grund = match grund {
            "notbremse" => PapierHalt::Notbremse,
            "gesamtverlust" => PapierHalt::Gesamtverlust,
            _ => return Err("Grundkennung des Papier-Halts unbekannt".into()),
        };
        kanonisch(&format!("{tag};{}", grund.kennung()), inhalt)?;
        if self.abrechnungstag != Some(tag)
            || self.abschluss.as_ref().is_some_and(|a| a.datum >= tag)
            || !matches!(
                (self.papier_halt, grund),
                (None, _) | (Some(PapierHalt::Notbremse), PapierHalt::Gesamtverlust)
            )
        {
            return Err("Papier-Halt unzulässig".into());
        }
        self.papier_halt = Some(grund);
        self.begruendungen
            .push((tag, "Waechter".into(), grund.meldung()));
        Ok(())
    }

    fn belege_papier_freigabe(&mut self, inhalt: &str) -> Result<(), String> {
        let tag = self
            .abschluss
            .as_ref()
            .ok_or("Papierfreigabe ohne Abschluss")?
            .datum;
        let bargeld = self
            .papier_freigabe_bargeld()
            .ok_or("Papierfreigabe unzulässig")?;
        // Eine damals bestätigte Freigabe bleibt auch nach einem Regelwechsel lesbar.
        let basis = papier_freigabe_text(tag, bargeld);
        let zeit = inhalt
            .strip_prefix(&basis)
            .and_then(|rest| rest.strip_prefix(';'))
            .and_then(Zeitpunkt::lies)
            .ok_or("UTC-Zeit der Papierfreigabe fehlt oder ist unlesbar")?;
        kanonisch(&format!("{basis};{zeit}"), inhalt)?;
        if zeit.in_frankfurt().is_none_or(|(datum, ..)| datum < tag) {
            return Err("Papierfreigabe vor dem Abschlusstag".into());
        }
        self.papier_halt = None;
        self.papier_verlustreferenz = Some(bargeld);
        self.papier_neustart = Some(bargeld);
        self.notbremse_freigabe = Some(tag);
        self.prueft_wiederanlauf = false;
        self.begruendungen.push((tag, "Einrichtung, Dialog".into(), format!(
            "Papier-Gesamtverlustsperre in der Einrichtung freigegeben. Neue Verlustmessung ab {} Cent. Bestätigt am {zeit}.",
            bargeld.0
        )));
        Ok(())
    }

    fn belege_wiederanlauf(&mut self, inhalt: &str) -> Result<(), String> {
        let a = lies_abschluss(inhalt).ok_or("Notbremsenfreigabe unlesbar")?;
        if !self.prueft_wiederanlauf
            || !self.notbremse_aktiv()
            || self.abrechnungstag != Some(a.datum)
            || !self.gehalten().is_empty()
            || self.offene_auftraege().next().is_some()
            || self.papier_verlustsperre_aktiv()
            || self.papier_gesamtverlust_erreicht(a.hoechststand, None) != Some(false)
            || self.papier_bargeld() != Some(a.hoechststand)
        {
            return Err("Notbremsenfreigabe unzulässig".into());
        }
        self.schliesse_ab(inhalt)?;
        self.papier_halt = None;
        self.notbremse_freigabe = Some(a.datum);
        self.prueft_wiederanlauf = false;
        self.begruendungen.push((
            a.datum,
            "Waechter".into(),
            format!(
                "Notbremse automatisch aufgehoben: Konto abgeglichen und Kurse geprüft. Neuer Referenzwert {} Cent; normaler Betrieb ab dem nächsten Papiertag.",
                a.hoechststand.0
            ),
        ));
        Ok(())
    }

    fn belege_wissensstichtag(&mut self, inhalt: &str) -> Result<(), String> {
        let (tag, zeit) = inhalt.split_once(';').ok_or("Wissensstichtag unlesbar")?;
        let tag = Datum::lies(tag).ok_or("Tag des Wissensstichtags unlesbar")?;
        let zeit = Zeitpunkt::lies(zeit).ok_or("Zeit des Wissensstichtags unlesbar")?;
        kanonisch(&format!("{tag};{zeit}"), inhalt)?;
        if self.format != FORMAT
            || zeit.in_frankfurt().map(|(d, ..)| d) != Some(tag)
            || self.seit_abschluss != 0
            || self.abschluss.as_ref().is_some_and(|a| a.datum >= tag)
            || self.wissensstichtage.contains_key(&tag)
        {
            return Err("Wissensstichtag unzulässig".into());
        }
        self.wissensstichtage.insert(
            tag,
            Wissensstand {
                zeit,
                begruendungen: self.begruendungen.len(),
                kurse: self.kurse.len(),
                termine: self.termine.len(),
                nachrichten: self.nachrichten.len(),
            },
        );
        Ok(())
    }

    fn beginne_abrechnung(&mut self, inhalt: &str) -> Result<(), String> {
        let tag = Datum::lies(inhalt).ok_or("Abrechnungstag unlesbar")?;
        kanonisch(&tag.to_string(), inhalt)?;
        if self.format != FORMAT
            || self.offene_auftraege().any(|l| !ueber_nacht(l))
            || self.abschluss.as_ref().is_some_and(|a| tag <= a.datum)
            || self.abrechnungstag.is_some_and(|alt| {
                tag <= alt || self.abschluss.as_ref().is_none_or(|a| a.datum != alt)
            })
        {
            return Err("Abrechnungstag unzulässig".into());
        }
        self.prueft_wiederanlauf = self.notbremse_aktiv()
            && self.gehalten().is_empty()
            && self.offene_auftraege().next().is_none();
        if self.abrechnungstag.is_none() {
            self.ordne_undatierte_handelskosten_zu(tag);
        }
        self.abrechnungstag = Some(tag);
        Ok(())
    }

    /// Ein Kurs von aussen: nur im Format 2, Abrufe fallen nie zurueck.
    fn belege_kurs(&mut self, inhalt: &str) -> Result<(), String> {
        if self.format == FORMAT_ALT {
            return Err("Kurs im Format 1: vor dem ersten Kurs stelle_um".into());
        }
        let k = lies_kursbeleg(inhalt)?;
        kanonisch(&kursbeleg_text(&k), inhalt)?;
        if let Some(vorher) = self.letzter_abruf()
            && k.abruf() < vorher
        {
            return Err(format!(
                "Abruf {} vor dem letzten belegten ({vorher})",
                k.abruf()
            ));
        }
        self.kurse.push(k);
        Ok(())
    }

    /// Ein Termin von aussen.
    /// Nur im Format 2, Abrufe fallen nie zurueck, und ein Eintrag aendert den Termin seiner
    /// Kennung: Ein unveraenderter Termin steht nicht zweimal hintereinander im Journal.
    fn belege_termin(&mut self, inhalt: &str) -> Result<(), String> {
        if self.format == FORMAT_ALT {
            return Err("Termin im Format 1: vor dem ersten Termin stelle_um".into());
        }
        let t = lies_terminbeleg(inhalt)?;
        kanonisch(&terminbeleg_text(&t), inhalt)?;
        if let Some(vorher) = self.letzter_abruf()
            && t.abruf() < vorher
        {
            return Err(format!(
                "Abruf {} vor dem letzten belegten ({vorher})",
                t.abruf()
            ));
        }
        if self
            .termin(t.termin().kennung())
            .is_some_and(|alt| alt.termin() == t.termin())
        {
            return Err(format!(
                "Termin {} unverändert noch einmal belegt",
                t.termin().kennung()
            ));
        }
        self.termine.push(t);
        Ok(())
    }

    /// Eine Nachricht von aussen. Nur im Format 2, Abrufe fallen nie zurueck, und dieselbe
    /// Nachricht steht nicht zweimal im Journal.
    fn belege_nachricht(&mut self, inhalt: &str) -> Result<(), String> {
        if self.format == FORMAT_ALT {
            return Err("Nachricht im Format 1: vor der ersten Nachricht stelle_um".into());
        }
        let n = lies_nachrichtbeleg(inhalt)?;
        kanonisch(&nachrichtbeleg_text(&n), inhalt)?;
        if let Some(vorher) = self.letzter_abruf()
            && n.abruf() < vorher
        {
            return Err(format!(
                "Abruf {} vor dem letzten belegten ({vorher})",
                n.abruf()
            ));
        }
        if self.nachrichten.iter().any(|alt| alt.gleich(&n)) {
            return Err("Nachricht noch einmal belegt".into());
        }
        self.nachrichten.push(n);
        Ok(())
    }

    /// Wendet die Meldung zu einem Auftrag an: naechster Zustand und bei einer Ausfuehrung die
    /// Buchung im Topf. Ein Fehler laesst den Stand unveraendert.
    pub(crate) fn melde(
        &mut self,
        nr: u64,
        m: &Meldung,
        stopp: Option<Cent>,
    ) -> Result<(), String> {
        let gebuehrentag = match m {
            Meldung::Ausfuehrung(a) => a
                .kurszeit
                .and_then(Zeitpunkt::frankfurt_tag)
                .or(self.abrechnungstag),
            _ => None,
        };
        self.melde_mit_gebuehrentag(nr, m, stopp, gebuehrentag)
    }

    pub(crate) fn melde_mit_gebuehrentag(
        &mut self,
        nr: u64,
        m: &Meldung,
        stopp: Option<Cent>,
        gebuehrentag: Option<Datum>,
    ) -> Result<(), String> {
        let index = self
            .auftraege
            .iter()
            .position(|l| l.beleg.nr == nr)
            .ok_or_else(|| format!("Auftrag {nr} unbekannt"))?;
        let alt = self.auftraege.get(index).ok_or("Auftrag fehlt")?;
        if matches!(m, Meldung::Ausfuehrung(_))
            && alt.beleg.nach.iter().any(|v| {
                self.auftrag(*v).map(|l| l.zustand)
                    != Some(crate::auftrag::AuftragsZustand::Gefuellt)
            })
        {
            return Err(format!("Tauschkauf {nr} vor seinen Verkäufen ausgeführt"));
        }
        let echt = self.echt_absichten.contains_key(&nr);
        let neu = if echt && matches!(m, Meldung::Ausfuehrung(_)) {
            alt.nach_brokerbeleg(m)?
        } else {
            alt.nach(m)?
        };
        let topf = self
            .toepfe
            .get(&neu.beleg.topf)
            .ok_or_else(|| format!("Auftrag {nr}: Topf fehlt"))?;
        let sperre = match m {
            Meldung::Ausfuehrung(a) if neu.beleg.richtung == Richtung::Kauf => {
                self.valuta_sperre(topf, a)?
            }
            _ => None,
        };
        let (topf, erloes) = match m {
            // Echtgeld verwendet die abgerechneten Mittel des Brokers, keine Papier-Valuta.
            Meldung::Ausfuehrung(a) if echt => (buche(topf, &neu.beleg, a)?, None),
            Meldung::Ausfuehrung(a) => (buche(topf, &neu.beleg, a)?, self.neuer_erloes(&neu, a)?),
            _ => (topf.clone(), None),
        };
        self.pruefe_deckung(&topf, Some(&neu), None)?;
        if let Some((valuta, netto)) = erloes {
            let gesamt = self
                .abrechnungen
                .get(&nr)
                .map_or(Cent::NULL, |(_, n)| *n)
                .checked_add(netto)
                .ok_or("Verkaufserlös: Überlauf")?;
            self.abrechnungen.insert(nr, (valuta, gesamt));
        }
        if let Some(valuta) = sperre {
            let platz = self
                .valuta_sperren
                .entry((neu.beleg.topf, neu.beleg.isin.clone()))
                .or_insert(valuta);
            *platz = (*platz).max(valuta);
        }
        if let Meldung::Ausfuehrung(a) = m {
            self.ausfuehrungsfolge
                .push((index, alt.ausfuehrungen.len()));
            let beleg = &neu.beleg;
            if let Some(kurs) = stopp {
                self.stopps.insert((beleg.topf, beleg.isin.clone()), kurs);
            } else if beleg.richtung == Richtung::Kauf || topf.stueck(&beleg.isin) == 0 {
                self.stopps.remove(&(beleg.topf, beleg.isin.clone()));
            }
            self.buche_handelsgebuehr(beleg, a.gebuehr, gebuehrentag);
            self.fuehre_modell_ausstiegsreserven_fort(&neu, &topf);
        }
        if let Meldung::GesendetAm(zeit, _) = m {
            self.setze_versandjahr(nr, zeit.frankfurt_tag());
        }
        self.toepfe.insert(topf.id(), topf);
        if let Some(platz) = self.auftraege.get_mut(index) {
            *platz = neu;
        }
        Ok(())
    }

    /// Bezahlt ein Kauf mehr als das abgerechnete Bargeld, nutzt er noch nicht abgerechneten
    /// Erlös: Dann gilt die späteste offene Valuta als Sperre für freiwillige Verkäufe.
    fn valuta_sperre(
        &self,
        topf: &Topf,
        a: &crate::auftrag::Ausfuehrung,
    ) -> Result<Option<Datum>, String> {
        let kosten = a
            .kurs
            .mal_stueck(a.stueck)
            .and_then(|v| v.checked_add(a.gebuehr))
            .ok_or("Valuta: Überlauf")?;
        let abgerechnet = self
            .gesperrt(topf.id())
            .and_then(|g| topf.bargeld().checked_sub(g))
            .ok_or("Valuta: Überlauf")?;
        Ok((kosten > abgerechnet)
            .then(|| self.naechste_valuta_spaetest(topf.id()))
            .flatten())
    }

    fn naechste_valuta_spaetest(&self, topf: TopfId) -> Option<Datum> {
        self.offene_valuta(topf).map(|(valuta, _)| *valuta).max()
    }

    fn neuer_erloes(
        &self,
        lage: &AuftragsLage,
        aus: &crate::auftrag::Ausfuehrung,
    ) -> Result<Option<(Datum, Cent)>, String> {
        let beleg = &lage.beleg;
        let Some(tag) = self.abrechnungstag else {
            return if aus.kurszeit.is_some() {
                Err("Kurszeit ohne Abrechnungstag".into())
            } else {
                Ok(None)
            };
        };
        if self.abschluss.as_ref().is_some_and(|a| a.datum == tag) {
            return Err("Ausführung ohne offenen Abrechnungstag".into());
        }
        let mut ausfuehrungstag = tag;
        if let Some(zeit) = aus.kurszeit {
            let datum = zeit.datum().ok_or("Ausführungstag fehlt")?;
            let morgen = self
                .wissensstichtag(tag)
                .filter(|z| depot_kern::liste::morgenlauf(*z));
            let vorabend = morgen.is_some_and(|bis| {
                depot_kern::liste::boerse_von(&beleg.isin).and_then(|b| b.bezugstag(tag))
                    == Some(datum)
                    && zeit < bis
            });
            let rundung = match beleg.richtung {
                Richtung::Kauf => Rundung::Auf,
                Richtung::Verkauf => Rundung::Ab,
            };
            let stichtag = self.wissensstichtag(tag);
            let nachgeholt =
                datum < tag && !vorabend && lage.frist == Some(zeit) && stichtag.is_some();
            if (datum != tag && !vorabend && !nachgeholt)
                || !self.kurse.iter().any(|b| {
                    b.isin() == &beleg.isin
                        && b.kurs().herkunft() == Herkunft::Quelle
                        && b.kurs().zeitpunkt() == zeit
                        && (!(vorabend || nachgeholt)
                            || stichtag.is_some_and(|bis| b.abruf() <= bis))
                        && (b.kurs().preis().mal_stueck(1, rundung) == Some(aus.kurs)
                            || depot_kern::liste::boerse_von(&beleg.isin).is_some_and(|boerse| {
                                depot_kern::Grenzen::standard().papierkurs(
                                    boerse,
                                    b.kurs().preis(),
                                    rundung,
                                ) == Some(aus.kurs)
                            }))
                })
            {
                return Err("Kein passender Kursbeleg am Abrechnungstag".into());
            }
            ausfuehrungstag = datum;
        }
        if beleg.richtung != Richtung::Verkauf {
            return Ok(None);
        }
        let netto = aus
            .kurs
            .mal_stueck(aus.stueck)
            .and_then(|v| v.checked_sub(aus.gebuehr))
            .ok_or("Verkaufserlös: Überlauf")?;
        let valuta = papier_valuta(ausfuehrungstag).ok_or("Valuta ausserhalb des Kalenders")?;
        Ok((netto > Cent::NULL).then_some((valuta, netto)))
    }

    /// Deckung beim Schreiben und Wiederlesen. Das Bargeld trägt offene Käufe am
    /// Limit und ihre Ausstiegsreserven, der Bestand die offenen Verkäufe. Die
    /// Kaufgebühr prüft der Kontowächter zusätzlich vor der Reservierung.
    fn pruefe_deckung(
        &self,
        topf: &Topf,
        ersatz: Option<&AuftragsLage>,
        neue_reserve: Option<AusstiegsreserveBeleg>,
    ) -> Result<(), String> {
        let ersetzt = ersatz.map(|e| e.beleg.nr);
        let offene: Vec<&AuftragsLage> = self
            .auftraege
            .iter()
            .filter(|l| Some(l.beleg.nr) != ersetzt)
            .chain(ersatz)
            .filter(|l| l.beleg.topf == topf.id() && l.zustand.offen())
            .filter(|l| !self.tausch_unmoeglich(l))
            .collect();
        let mut kauf = Cent::NULL;
        let mut verkauf: BTreeMap<&Isin, u64> = BTreeMap::new();
        for l in &offene {
            let offen = l.offen_stueck();
            match l.beleg.richtung {
                Richtung::Kauf => {
                    kauf = l
                        .beleg
                        .limit
                        .mal_stueck(offen)
                        .and_then(|v| kauf.checked_add(v))
                        .ok_or("Deckung: Überlauf")?;
                }
                Richtung::Verkauf => {
                    let summe = verkauf.entry(&l.beleg.isin).or_insert(0);
                    *summe = summe.checked_add(offen).ok_or("Deckung: Überlauf")?;
                }
            }
        }
        // Ohne Kaufverpflichtung brauchen belegte Bargeldbewegungen keine Kaufdeckung.
        if kauf > Cent::NULL {
            // Gefüllte, noch nicht abgerechnete Erlöse decken Käufe (#311 H1a), Tauschkäufe dazu
            // die offenen Verkäufe, an denen sie hängen (#311 H1b).
            let nach = offene
                .iter()
                .filter(|l| l.beleg.richtung == Richtung::Kauf)
                .flat_map(|l| l.beleg.nach.iter().copied());
            let erloes = self
                .tauscherloes(nach, &Grenzen::standard().gebuehren())
                .ok_or("Deckung: Überlauf")?;
            // Zwingende Verkäufe dürfen die Ausstiegsreserve schon für Gebühren brauchen.
            // Sie bleibt trotzdem bis zum bestätigten Abgleich im Journal gebunden.
            let zwangsausgang = ersatz.is_some_and(|lage| {
                lage.beleg.richtung == Richtung::Verkauf && lage.beleg.anlass.zwingend()
            });
            let gebunden = if zwangsausgang {
                Cent::NULL
            } else {
                let neu = neue_reserve.map_or(Cent::NULL, AusstiegsreserveBeleg::betrag);
                self.gebundene_ausstiegsreserven(topf.id(), ersatz)
                    .and_then(|betrag| betrag.checked_add(neu))
                    .ok_or("Deckung: Überlauf")?
            };
            let frei = topf
                .bargeld()
                .checked_add(erloes)
                .and_then(|bargeld| bargeld.checked_sub(gebunden))
                .ok_or("Deckung: Überlauf")?;
            if kauf > frei {
                return Err(format!(
                    "Deckung: offene Käufe {} Cent über dem Bargeld {} Cent",
                    kauf.0, frei.0
                ));
            }
        }
        for (isin, stueck) in verkauf {
            if stueck > topf.stueck(isin) {
                return Err(format!(
                    "Deckung: {stueck} Stück {isin} im Verkauf, {} im Bestand",
                    topf.stueck(isin)
                ));
            }
        }
        Ok(())
    }
}

/// Bucht eine Ausfuehrung im Topf: Bargeld und Bestand nie negativ.
fn ueber_nacht(l: &AuftragsLage) -> bool {
    use crate::auftrag::AuftragsZustand as Z;
    l.versand.is_some() && matches!(l.zustand, Z::Angenommen | Z::Teilgefuellt)
}

fn buche(topf: &Topf, b: &AuftragsBeleg, a: &crate::auftrag::Ausfuehrung) -> Result<Topf, String> {
    let volumen = a.kurs.mal_stueck(a.stueck).ok_or("Ausführung: Überlauf")?;
    let gehalten = topf.stueck(&b.isin);
    let (bargeld, stueck) = match b.richtung {
        Richtung::Kauf => (
            topf.bargeld()
                .checked_sub(volumen)
                .and_then(|g| g.checked_sub(a.gebuehr)),
            gehalten.checked_add(a.stueck),
        ),
        Richtung::Verkauf => (
            topf.bargeld()
                .checked_add(volumen)
                .and_then(|g| g.checked_sub(a.gebuehr)),
            gehalten.checked_sub(a.stueck),
        ),
    };
    let (Some(bargeld), Some(stueck)) = (bargeld, stueck) else {
        return Err(format!("Auftrag {}: Ausführung nicht buchbar", b.nr));
    };
    let mut neu = Topf::neu(topf.id(), bargeld)
        .map_err(|_| format!("Auftrag {}: Bargeld würde negativ", b.nr))?;
    for (isin, n) in topf.positionen() {
        neu.setze_bestand(isin.clone(), *n);
    }
    neu.setze_bestand(b.isin.clone(), stueck);
    Ok(neu)
}

fn kanonisch(neu: &str, alt: &str) -> Result<(), String> {
    if neu == alt {
        Ok(())
    } else {
        Err(format!("nicht in kanonischer Form: `{alt}` statt `{neu}`"))
    }
}

/// Trennt `art;inhalt`.
pub(crate) fn trenne(zeile: &str) -> Option<(Art, &str)> {
    let (name, inhalt) = zeile.split_once(';')?;
    Some((Art::aus_name(name)?, inhalt))
}

pub(crate) fn datum_text(d: Datum) -> String {
    format!("{:04}-{:02}-{:02}", d.jahr(), d.monat(), d.tag())
}

pub(crate) fn lies_datum(text: &str) -> Option<Datum> {
    let mut teile = text.split('-');
    let jahr = teile.next()?.parse().ok()?;
    let monat = teile.next()?.parse().ok()?;
    let tag = teile.next()?.parse().ok()?;
    if teile.next().is_some() {
        return None;
    }
    Datum::neu(jahr, monat, tag)
}

pub(crate) fn beobachtung_text(d: Datum, text: &str) -> String {
    format!("{};{text}", datum_text(d))
}

fn lies_beobachtung(inhalt: &str) -> Option<(Datum, String)> {
    let (datum, text) = inhalt.split_once(';')?;
    if text.trim().is_empty() {
        return None;
    }
    Some((lies_datum(datum)?, text.to_string()))
}

pub(crate) fn begruendung_text(d: Datum, wer: &str, text: &str) -> String {
    format!("{};{wer};{text}", datum_text(d))
}

fn lies_begruendung(inhalt: &str) -> Option<(Datum, String, String)> {
    let mut teile = inhalt.splitn(3, ';');
    let (datum, wer, text) = (teile.next()?, teile.next()?, teile.next()?);
    if wer.trim().is_empty() || wer.trim() != wer || text.trim().is_empty() {
        return None;
    }
    Some((lies_datum(datum)?, wer.to_string(), text.to_string()))
}

pub(crate) fn abschluss_text(a: &Abschluss) -> String {
    format!("{};{};{}", datum_text(a.datum), a.hoechststand.0, a.abdruck)
}

pub(crate) fn lies_abschluss(inhalt: &str) -> Option<Abschluss> {
    let teile: Vec<&str> = inhalt.split(';').collect();
    let [datum, hoch, abdruck] = teile.as_slice() else {
        return None;
    };
    let hoch = Cent(hoch.parse().ok()?);
    (hoch.0 > 0).then_some(())?;
    let form = abdruck.len() == 64
        && abdruck
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    form.then_some(())?;
    Some(Abschluss {
        datum: lies_datum(datum)?,
        hoechststand: hoch,
        abdruck: (*abdruck).to_string(),
    })
}

pub(crate) fn topf_name(t: TopfId) -> &'static str {
    match t {
        TopfId::A => "A",
        TopfId::B => "B",
    }
}

pub(crate) fn lies_topf_name(t: &str) -> Option<TopfId> {
    match t {
        "A" => Some(TopfId::A),
        "B" => Some(TopfId::B),
        _ => None,
    }
}

pub(crate) fn topf_text(t: &Topf) -> String {
    let positionen: Vec<String> = t
        .positionen()
        .iter()
        .map(|(isin, stueck)| format!("{isin}:{stueck}"))
        .collect();
    format!(
        "{};{};{}",
        topf_name(t.id()),
        t.bargeld().0,
        positionen.join(",")
    )
}

fn lies_topf(inhalt: &str) -> Option<Topf> {
    let teile: Vec<&str> = inhalt.split(';').collect();
    let [id, bargeld, positionen] = teile.as_slice() else {
        return None;
    };
    let mut topf = Topf::neu(lies_topf_name(id)?, Cent(bargeld.parse().ok()?)).ok()?;
    if !positionen.is_empty() {
        for p in positionen.split(',') {
            let (isin, stueck) = p.split_once(':')?;
            let isin = Isin::neu(isin).ok()?;
            let stueck: u64 = stueck.parse().ok()?;
            // Null wuerde still entfernt, doppelt still ueberschrieben: beides ist unlesbar.
            if stueck == 0 || topf.stueck(&isin) != 0 {
                return None;
            }
            topf.setze_bestand(isin, stueck);
        }
    }
    Some(topf)
}

fn richtung_name(r: Richtung) -> &'static str {
    match r {
        Richtung::Kauf => "Kauf",
        Richtung::Verkauf => "Verkauf",
    }
}

fn anlass_name(a: Anlass) -> &'static str {
    match a {
        Anlass::Umschichtung => "Umschichtung",
        Anlass::AusstiegPositivliste => "AusstiegPositivliste",
        Anlass::Abbau => "Abbau",
        Anlass::Notbremse => "Notbremse",
        Anlass::Stopp => "Stopp",
        Anlass::FristOhneBegruendung => "FristOhneBegruendung",
    }
}

pub(crate) fn beleg_text(
    topf: TopfId,
    g: &GenehmigterAuftrag,
    ausstiegsreserve: Option<AusstiegsreserveBeleg>,
    kosten: Option<HandelskostenBeleg>,
) -> String {
    let a = g.auftrag();
    auftrag_text(
        &AuftragsBeleg {
            nr: a.kennung.nr(),
            topf,
            isin: a.isin.clone(),
            richtung: a.richtung,
            stueck: a.stueck,
            limit: a.limit,
            anlass: g.beleg().anlass,
            stopp_bp: g.stopp_bp(),
            nach: g.nach().to_vec(),
        },
        ausstiegsreserve,
        kosten,
    )
}

fn auftrag_text(
    b: &AuftragsBeleg,
    ausstiegsreserve: Option<AusstiegsreserveBeleg>,
    kosten: Option<HandelskostenBeleg>,
) -> String {
    let text = format!(
        "{};{};{};{};{};{};{}",
        b.nr,
        topf_name(b.topf),
        b.isin,
        richtung_name(b.richtung),
        b.stueck,
        b.limit.0,
        anlass_name(b.anlass)
    );
    let text = if let Some(bp) = b.stopp_bp {
        format!("{text};{bp}")
    } else {
        text
    };
    let text = if b.nach.is_empty() {
        text
    } else {
        let nach: Vec<String> = b.nach.iter().map(u64::to_string).collect();
        format!("{text};nach={}", nach.join("+"))
    };
    let text = if let Some(kosten) = kosten {
        format!("{text};{}", kosten.feld())
    } else {
        text
    };
    match ausstiegsreserve {
        Some(beleg) => format!("{text};{}", beleg.feld()),
        None => text,
    }
}

/// `nach=3+4`: aufsteigende, verschiedene Kennungen.
fn lies_nach(t: &str) -> Option<Vec<u64>> {
    let liste = t.strip_prefix("nach=")?;
    let nach: Vec<u64> = liste
        .split('+')
        .map(|n| n.parse().ok())
        .collect::<Option<_>>()?;
    (!nach.is_empty() && nach.windows(2).all(|w| w.first() < w.get(1))).then_some(nach)
}

pub(crate) fn lies_auftrag(
    inhalt: &str,
) -> Option<(
    AuftragsBeleg,
    Option<AusstiegsreserveBeleg>,
    Option<HandelskostenBeleg>,
)> {
    let (inhalt, ausstiegsreserve) = AusstiegsreserveBeleg::letztes_feld(inhalt)?;
    let (inhalt, kosten) = HandelskostenBeleg::letztes_feld(inhalt)?;
    let teile: Vec<&str> = inhalt.split(';').collect();
    let [nr, topf, isin, richtung, stueck, limit, anlass, rest @ ..] = teile.as_slice() else {
        return None;
    };
    let richtung = [Richtung::Kauf, Richtung::Verkauf]
        .into_iter()
        .find(|r| richtung_name(*r) == *richtung)?;
    let anlass = [
        Anlass::Umschichtung,
        Anlass::AusstiegPositivliste,
        Anlass::Abbau,
        Anlass::Notbremse,
        Anlass::Stopp,
        Anlass::FristOhneBegruendung,
    ]
    .into_iter()
    .find(|a| anlass_name(*a) == *anlass)?;
    let stueck: u64 = stueck.parse().ok()?;
    let limit = Cent(limit.parse().ok()?);
    if stueck == 0 || limit.0 <= 0 {
        return None;
    }
    let (rest, nach) = match rest {
        [vorne @ .., letzt] if letzt.starts_with("nach=") && richtung == Richtung::Kauf => {
            (vorne, lies_nach(letzt)?)
        }
        _ => (rest, Vec::new()),
    };
    let stopp_bp = match rest {
        [] => None,
        [bp] if richtung == Richtung::Kauf => {
            let bp: i64 = bp.parse().ok()?;
            (1..depot_kern::BP_GANZ).contains(&bp).then_some(bp)?.into()
        }
        _ => return None,
    };
    if matches!(anlass, Anlass::Stopp | Anlass::FristOhneBegruendung)
        && richtung != Richtung::Verkauf
    {
        return None;
    }
    Some((
        AuftragsBeleg {
            nr: nr.parse().ok()?,
            topf: lies_topf_name(topf)?,
            isin: Isin::neu(isin).ok()?,
            richtung,
            stueck,
            limit,
            anlass,
            stopp_bp,
            nach,
        },
        ausstiegsreserve,
        kosten,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papierfreigabe_verlangt_zeit_ab_abschlusstag_in_frankfurt() -> Result<(), String> {
        let tag = Datum::lies("2026-11-04").ok_or("Abschlusstag")?;
        let bargeld = Cent(1_000_000);
        let topf = Topf::neu(TopfId::A, bargeld).map_err(|e| format!("{e:?}"))?;
        let mut stand = Stand {
            toepfe: BTreeMap::from([(TopfId::A, topf)]),
            abschluss: Some(Abschluss {
                datum: tag,
                hoechststand: Cent(1_500_000),
                abdruck: "a".repeat(64),
            }),
            papier_halt: Some(PapierHalt::Gesamtverlust),
            ..Stand::default()
        };
        let basis = papier_freigabe_text(tag, bargeld);
        assert!(stand.belege_papier_freigabe(&basis).is_err());
        assert!(
            stand
                .belege_papier_freigabe(&format!("{basis};2026-11-03T22:59:59Z"))
                .is_err()
        );
        assert!(stand.papier_verlustsperre_aktiv());
        stand.anwenden(
            Art::PapierFreigabe,
            &format!("{basis};2026-11-03T23:00:00Z"),
        )?;
        assert_eq!(stand.papier_waechterreferenz(), Some(bargeld));
        assert!(
            stand
                .anwenden(
                    Art::PapierFreigabe,
                    &format!("{basis};2026-11-03T23:00:00Z")
                )
                .is_err()
        );
        assert!(!stand.papier_verlustsperre_aktiv());
        Ok(())
    }
}
