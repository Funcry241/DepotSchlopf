//! Die Werkbank: was der Dienst gerade tut, was wartet und was zuletzt geschah.
//!
//! **Ein Hauptauftrag zur Zeit.** Optionale Gemini-Zuarbeit läuft unabhängig.
//! Jeder Auftrag läuft in einem eigenen Prozess im Projektordner. Der Dienst
//! selbst schreibt nie ins Journal. Das Lagebild liest nur ohne Hauptauftrag. Gemini liest
//! im Hintergrund einen bestätigten Journalausschnitt ohne Journalsperre.
//!
//! **Eindeutige Kennung:** Jeder Auftrag hat eine Kennung aus Startzeit und Nummer. Dieselbe Art
//! steht nie zweimal in der Warteschlange oder laeuft zugleich.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{BufReader, PipeReader, Write, pipe};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use depot_kern::{BeraterId, Boerse, Datum, Zeitpunkt};
use depot_lage::{Betrieb, BudgetStatus, Lagebild, SchluesselStand, TagStand, ortszeit};

use crate::aktualisierung::Ergebnis;
use crate::hinweis::Gedaechtnis;
use crate::update_angebot::{Automatik, Freigabe};
use crate::verlauf::ZeitstrahlVerlauf;
use crate::zeitplan::{AbrufAusgang, Erledigt, Zeitplan, faellig_mit_bestand};

/// Was ein Auftrag tut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Art {
    /// Journal einmal anlegen (`run.cmd kurse einrichten`).
    Einrichten,
    /// Alle Werte der Liste (von Hand).
    Kurse,
    /// Rein lesender Prüfabruf trotz Kurssperre, ohne Kurse oder Rohablage.
    Kursdiagnose,
    /// Nur die Werte einer Boerse, kurz nach ihrem Schluss (Zeitplan).
    KurseVon(Boerse),
    Termine,
    Nachrichten,
    /// Interner, nur lesender Abruf aus dem Analyse-Export.
    EstrIndex,
    IbkrPapier,
    IbkrEchtKontoart,
    IbkrEchtAbgleich,
    IbkrPapierproben,
    IbkrEchthandel,
    IbkrEchtWiederanlauf,
    IbkrKursprobe,
    IbkrHistorienprobe,
    IbkrJournal,
    IbkrAbgleich,
    IbkrNeustartVorschau,
    IbkrNeustart,
    IbkrGeldbewegung,
    /// Interner Auftrag für die optionale Nachrichtensortierung.
    Gemini,
    NeuroFrage,
    NeuroAbrechnung,
    LokaleKi,
    Vorbereiten,
    Wochenrueckschau,
    Simulation,
    Modelltest,
    Papier,
    Papierdiagnose,
    Sicherung,
    /// Dauerhafter Verlaufseintrag ohne gestarteten Prozess.
    PapierAusgelassen,
    /// Neue Staende auf `main` nennen (`run.cmd update pruefen`).
    UpdatePruefen,
    /// Neuen Stand pruefen und vorwaerts einspielen (`run.cmd update`).
    Update,
}

const ALLE_ARTEN: [Art; 28] = [
    Art::Einrichten,
    Art::Kurse,
    Art::Kursdiagnose,
    Art::KurseVon(Boerse::Xetra),
    Art::KurseVon(Boerse::Nyse),
    Art::Termine,
    Art::Nachrichten,
    Art::IbkrPapier,
    Art::IbkrEchtKontoart,
    Art::IbkrEchtAbgleich,
    Art::IbkrPapierproben,
    Art::IbkrEchthandel,
    Art::IbkrEchtWiederanlauf,
    Art::IbkrKursprobe,
    Art::IbkrHistorienprobe,
    Art::IbkrJournal,
    Art::IbkrAbgleich,
    Art::IbkrNeustartVorschau,
    Art::IbkrNeustart,
    Art::IbkrGeldbewegung,
    Art::Vorbereiten,
    Art::Wochenrueckschau,
    Art::Simulation,
    Art::Papier,
    Art::Papierdiagnose,
    Art::Sicherung,
    Art::UpdatePruefen,
    Art::Update,
];

impl Art {
    pub fn name(self) -> &'static str {
        match self {
            Art::Einrichten => "Journal einrichten",
            Art::Kurse => "Kurse abrufen",
            Art::Kursdiagnose => "Kurssperre sicher untersuchen",
            Art::KurseVon(Boerse::Xetra) => "Kurse Xetra abrufen",
            Art::KurseVon(Boerse::Nyse) => "Kurse US-Börsen abrufen",
            Art::Termine => "Termine abrufen",
            Art::Nachrichten => "Schlagzeilen abrufen",
            Art::EstrIndex => "€STR-Index abrufen",
            Art::IbkrPapier => "IBKR-Papierabruf testen",
            Art::IbkrEchtKontoart => "Echtgeld-Kontoart prüfen",
            Art::IbkrEchthandel => "EUNL im Echtgeldkonto prüfen und handeln",
            Art::IbkrEchtWiederanlauf => {
                "Echtauftrag abgleichen und bei Halt eigenen Kaufrest stornieren"
            }
            Art::IbkrPapierproben => "IBKR-Papierproben automatisch prüfen",
            Art::IbkrEchtAbgleich => "Echtgeld abgleichen",
            Art::IbkrKursprobe => "IBKR-Kursprobe",
            Art::IbkrHistorienprobe => "IBKR-Historienprobe",
            Art::IbkrJournal => "IBKR-Papierjournal einrichten",
            Art::IbkrAbgleich => "IBKR-Papierjournal abgleichen",
            Art::IbkrNeustartVorschau => "IBKR-Startbestand prüfen",
            Art::IbkrNeustart => "IBKR-Papierjournal neu einrichten",
            Art::IbkrGeldbewegung => "IBKR-Papiergeldbewegung prüfen",
            Art::Gemini => "Gemini-Zuarbeit",
            Art::NeuroFrage => "NeuroSchlopf fragt",
            Art::NeuroAbrechnung => "NeuroSchlopf-Aufruf abrechnen",
            Art::LokaleKi => "Lokale KI analysiert Papierbelege",
            Art::Vorbereiten => "Nächsten Handelstag vorbereiten",
            Art::Wochenrueckschau => "KI-Wochenrückschau",
            Art::Modelltest => "KI-Modelle prüfen",
            Art::Simulation => "KI-Simulation starten",
            Art::Papier => "Papiertag",
            Art::Papierdiagnose => "Papierhandel prüfen",
            Art::Sicherung => "Daten sichern",
            Art::PapierAusgelassen => "Papiertag ausgelassen: vor Börsenschluss nicht gestartet",
            Art::UpdatePruefen => "Nach Update suchen",
            Art::Update => "Update einspielen",
        }
    }

    /// Kurzname fuer Formulare.
    pub fn kurz(self) -> &'static str {
        match self {
            Art::Einrichten => "einrichten",
            Art::Kurse => "kurse",
            Art::Kursdiagnose => "kursdiagnose",
            Art::KurseVon(Boerse::Xetra) => "kurse_xetra",
            Art::KurseVon(Boerse::Nyse) => "kurse_nyse",
            Art::Termine => "termine",
            Art::Nachrichten => "nachrichten",
            Art::EstrIndex => "estr-index",
            Art::IbkrPapier => "ibkr_papier",
            Art::IbkrEchtKontoart => "ibkr_echt_kontoart",
            Art::IbkrEchthandel => "ibkr_echthandel",
            Art::IbkrEchtWiederanlauf => "ibkr_echt_wiederanlauf",
            Art::IbkrPapierproben => "ibkr_papierproben",
            Art::IbkrEchtAbgleich => "ibkr_echt_abgleich",
            Art::IbkrKursprobe => "ibkr_kursprobe",
            Art::IbkrHistorienprobe => "ibkr_historienprobe",
            Art::IbkrJournal => "ibkr_journal",
            Art::IbkrAbgleich => "ibkr_abgleich",
            Art::IbkrNeustartVorschau => "ibkr_neustart_vorschau",
            Art::IbkrNeustart => "ibkr_neustart",
            Art::IbkrGeldbewegung => "ibkr_geldbewegung",
            Art::Gemini => "gemini-vorlauf",
            Art::NeuroFrage => "neurofrage",
            Art::NeuroAbrechnung => "neurofrage-abrechnen",
            Art::LokaleKi => "lokale-ki",
            Art::Vorbereiten => "vorbereiten",
            Art::Wochenrueckschau => "wochenrueckschau",
            Art::Modelltest => "modelltest",
            Art::Simulation => "simulation",
            Art::Papier => "papier",
            Art::Papierdiagnose => "papierdiagnose",
            Art::Sicherung => "sicherung",
            Art::PapierAusgelassen => "papier_ausgelassen",
            Art::UpdatePruefen => "update_pruefen",
            Art::Update => "update",
        }
    }

    pub fn aus_kurz(k: &str) -> Option<Art> {
        ALLE_ARTEN.into_iter().find(|a| a.kurz() == k)
    }

    /// Argumente fuer `depotschlopf` (wie hinter `run.cmd`).
    pub fn argumente(self) -> &'static [&'static str] {
        match self {
            Art::Einrichten => &["kurse", "einrichten"],
            Art::Kurse => &["kurse"],
            Art::Kursdiagnose => &["kurse", "diagnose"],
            Art::KurseVon(Boerse::Xetra) => &["kurse", "xetra"],
            Art::KurseVon(Boerse::Nyse) => &["kurse", "nyse"],
            Art::Termine => &["termine"],
            Art::Nachrichten => &["nachrichten"],
            Art::EstrIndex => &["estr-index"],
            Art::IbkrPapier => &["ibkr", "papier", "pruefen"],
            Art::IbkrEchtKontoart => &["ibkr", "echt", "pruefen"],
            Art::IbkrEchthandel => &["ibkr", "echt", "automatik"],
            Art::IbkrEchtWiederanlauf => &["ibkr", "echt", "schutzabgleich"],
            Art::IbkrPapierproben => &["ibkr", "papier", "probe", "automatik"],
            Art::IbkrEchtAbgleich => &["ibkr", "echt", "abgleichen"],
            Art::IbkrKursprobe => &["ibkr", "papier", "kursprobe"],
            Art::IbkrHistorienprobe => &["ibkr", "papier", "historienprobe"],
            Art::IbkrJournal => &["ibkr", "journal-einrichten"],
            Art::IbkrAbgleich => &["ibkr", "abgleichen"],
            Art::IbkrNeustartVorschau => &["ibkr", "neustart-vorschau"],
            Art::IbkrNeustart => &["ibkr", "journal-neustart"],
            Art::IbkrGeldbewegung => &["ibkr", "geldbewegung"],
            Art::Gemini => &["gemini-vorlauf"],
            Art::NeuroFrage => &["neurofrage"],
            Art::NeuroAbrechnung => &["neurofrage-abrechnen"],
            Art::LokaleKi => &["lokale-ki"],
            Art::Vorbereiten => &["vorbereiten"],
            Art::Wochenrueckschau => &["wochenrueckschau"],
            Art::Modelltest => &["modelltest"],
            Art::Simulation => &["simulation"],
            Art::Papier => &["papier"],
            Art::Papierdiagnose => &["papierdiagnose"],
            Art::Sicherung => &["sichern"],
            Art::PapierAusgelassen => &["papier_ausgelassen"],
            Art::UpdatePruefen => &["update", "pruefen"],
            Art::Update => &["update"],
        }
    }
}

/// Wer den Auftrag gab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anlass {
    Hand,
    Zeitplan,
    Hintergrund,
    Dienststart,
}

/// Ob ein Auftrag aus einem frueheren Start des Dienstes stammt (`daten/dienst_verlauf.txt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frueher {
    /// Aus diesem Start.
    Nein,
    /// Vor dem Neustart beendet.
    Beendet,
    /// Lief, als der Dienst endete: unterbrochen.
    Unterbrochen,
}

/// Ein Auftrag mit Protokoll.
#[derive(Clone, Debug)]
pub struct Auftrag {
    pub nr: u64,
    /// Eindeutig ueber Neustarts: Startzeit in Sekunden und Nummer.
    pub kennung: String,
    pub art: Art,
    pub anlass: Anlass,
    pub start: Zeitpunkt,
    pub ende: Option<Zeitpunkt>,
    pub erfolg: Option<bool>,
    pub protokoll: Vec<String>,
    /// Die juengste Hinweiszeile des Laufs (`depot_kern::hinweis`): was los ist und ob der
    /// Mensch etwas tun muss. Die Oberflaeche zeigt sie gross.
    pub hinweis: Option<String>,
    pub frueher: Frueher,
    /// Grund eines beendeten Updates ohne Installationsversuch.
    pub update_pause: Option<UpdatePause>,
    pub kursbeleg: Option<crate::zeitplan::kursbeleg::Kursbeleg>,
}

impl Auftrag {
    fn prozessausgang(&self, code: Option<i32>) -> (depot_kern::kursbefund::Befund, AbrufAusgang) {
        if matches!(self.art, Art::KurseVon(_) | Art::Kurse) {
            crate::zeitplan::kursbeleg::ausgang(&self.protokoll, code)
        } else {
            (
                depot_kern::kursbefund::Befund::OhneBeleg,
                AbrufAusgang::aus_exitcode(code),
            )
        }
    }
}

/// Warum ein Update ohne Fehler beendet wurde, bevor die Installation begann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdatePause {
    FreigabeAbgelaufen,
    FreigabeAbgelehnt,
    StandGeaendert,
    FreigabeFehlt,
    Vertagt,
}

impl UpdatePause {
    fn aus_exitcode(code: Option<i32>) -> Option<Self> {
        // Abschlusscodes aus depot_lauf::update.
        match code {
            Some(10) => Some(Self::FreigabeAbgelaufen),
            Some(11) => Some(Self::FreigabeAbgelehnt),
            Some(12) => Some(Self::StandGeaendert),
            Some(13) => Some(Self::FreigabeFehlt),
            Some(14) => Some(Self::Vertagt),
            _ => None,
        }
    }

    pub(crate) fn ergebnis(self) -> (&'static str, &'static str) {
        match self {
            Self::FreigabeAbgelaufen => ("offen", "Freigabe abgelaufen"),
            Self::FreigabeAbgelehnt => ("leise", "Update abgelehnt"),
            Self::StandGeaendert => ("offen", "Update-Stand geändert"),
            Self::FreigabeFehlt => ("leise", "Freigabe fehlt noch"),
            Self::Vertagt => ("leise", "Update vertagt"),
        }
    }

    fn aus_abschlusszeile(zeile: &str) -> Option<Self> {
        let (_, text) = zeile.split_once("] ")?;
        [
            Self::FreigabeAbgelaufen,
            Self::FreigabeAbgelehnt,
            Self::StandGeaendert,
            Self::FreigabeFehlt,
            Self::Vertagt,
        ]
        .into_iter()
        .find(|pause| pause.ergebnis().1 == text)
    }
}

/// Das zuletzt gerechnete Lagebild.
#[derive(Clone, Debug)]
pub struct Lage {
    pub stand: Zeitpunkt,
    pub depot_version: u64,
    pub bild: Lagebild,
}

/// Ein nicht eingerichtetes Depot ist ein gültiger Stand. Ein offener oder
/// unlesbarer Vermerk dagegen liefert keine Bestätigung.
#[derive(Debug, PartialEq, Eq)]
enum Depotquelle {
    OhneJournal,
    Journal(u64, String),
}

impl Depotquelle {
    fn lesen(wurzel: &Path) -> Option<Self> {
        use depot_journal::Journal;
        let pfad = wurzel.join("daten/journal.txt");
        if !Journal::eingerichtet(&pfad).ok()? {
            return Some(Self::OhneJournal);
        }
        let (laenge, kette) = Journal::hintergrund_abdruck(&pfad).ok()?;
        Some(Self::Journal(laenge, kette))
    }
}

/// Hoechstens so viele Zeilen Protokoll je Auftrag, so viele Zeichen je Zeile.
pub const PROTOKOLL_ZEILEN: usize = 500;
pub const ZEILE_ZEICHEN: usize = 400;
/// So viele abgeschlossene Auftraege bleiben sichtbar.
pub const VERLAUF: usize = 20;
/// So viele Auftraege warten hoechstens.
pub const WARTEN_MAX: usize = 4;
/// So alt darf das Lagebild hoechstens werden, wenn nichts laeuft.
pub const LAGE_SEKUNDEN: i64 = 5;

/// Ein Auftrag in der Warteschlange. Ein Update trägt den bereits bestätigten Commit.
#[derive(Debug)]
pub struct WartenderAuftrag {
    _schutz: Option<fs::File>,
    pub art: Art,
    pub anlass: Anlass,
    zusatzargumente: Option<Vec<String>>,
    gemini_vorrang: bool,
    pub(crate) update_nr: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NeuroAbschnitt {
    Journal,
    Extern,
}

// Ein schon beim Start vorhandener Vermerk gehört zur eigenen Probezeit.
// Erst nach einem freien Takt kann ein Vermerk einen neuen Wechsel anzeigen.
#[derive(Debug, PartialEq, Eq)]
enum UpdateBeobachtung {
    Probe,
    Frei,
    Wechsel,
}

impl UpdateBeobachtung {
    fn frei(&mut self, offen: bool) -> bool {
        if !offen {
            *self = Self::Frei;
        } else if *self == Self::Frei {
            *self = Self::Wechsel;
        }
        !offen
    }
}

mod restschutz;
impl Zustand {
    fn handelsende(&mut self, a: &Auftrag, erfolg: bool) {
        // Nach einem eventuell gesendeten Kauf unmittelbar den Journalstand
        // prüfen. Die 900-Sekunden-Grenze für Neukäufe bleibt unverändert.
        if a.art == Art::IbkrEchtWiederanlauf {
            self.restschutz.beendet(a.ende.unwrap_or(a.start), erfolg);
        }
        if a.art == Art::IbkrEchthandel {
            self.restschutz.wecken();
            self.letzter_handelsblick = None;
        }
    }
    fn laufbeginn(&mut self, auftrag: Auftrag) {
        let art = auftrag.art;
        let jetzt = auftrag.start;
        if art == Art::IbkrEchtWiederanlauf {
            self.restschutz.gestartet(jetzt);
        }
        if art == Art::Gemini {
            self.gemini_laufend = Some(auftrag);
        } else {
            self.laufend = Some(auftrag);
        }
    }
}

/// Der veraenderliche Zustand.
#[derive(Debug)]
pub struct Zustand {
    pub naechste_nr: u64,
    pub(crate) ibkr_pruefung_ab_nr: u64,
    abgleich_wiederanlauf: Option<AbgleichWiederanlauf>,
    letzter_handelsblick: Option<Zeitpunkt>,
    restschutz: restschutz::Restschutz,
    pub(crate) echt_lesefenster: Option<Zeitpunkt>,
    pub laufend: Option<Auftrag>,
    gemini_laufend: Option<Auftrag>,
    /// Berater, deren Transportaufruf im laufenden Prozess noch auf eine Antwort wartet.
    pub(crate) berater_warten: BTreeSet<BeraterId>,
    pub(crate) letzter_einsatz: BTreeMap<BeraterId, Zeitpunkt>,
    neuro_abschnitt: Option<NeuroAbschnitt>,
    neuro_wer: Option<BeraterId>,
    pub(crate) neuro_fragenstand: Option<crate::neuroauftraege::Fragenvorschau>,
    pub warteschlange: VecDeque<WartenderAuftrag>,
    pub verlauf: VecDeque<Auftrag>,
    pub(crate) zeitstrahl_verlauf: ZeitstrahlVerlauf,
    pub zeitplan: Zeitplan,
    /// Warum der Zeitplan nicht gilt (unlesbare Datei); dann ist er aus.
    pub zeitplan_fehler: Option<String>,
    pub erledigt: Erledigt,
    /// Warum nicht feststeht, was heute schon lief (unlesbares `dienst_erledigt.txt`). Solange
    /// das gilt, startet der Zeitplan nichts, auch nicht nach neuem Speichern.
    pub erledigt_fehler: Option<String>,
    pub lage: Option<Lage>,
    pub lage_veraltet: bool,
    depotquelle: Option<Depotquelle>,
    /// Letzte Budgetauskunft für den Live-Ausblick, auch bei vorübergehend belegtem Journal.
    pub(crate) letztes_ki_budget: BTreeMap<BeraterId, (Datum, BudgetStatus)>,
    /// Ein Update ist eingespielt: Der Dienst endet, sobald nichts mehr laeuft oder wartet.
    pub neustart: bool,
    daten: PathBuf,
    update_beobachtung: UpdateBeobachtung,
    /// Stand des letzten Updates fuer die Seite; `true` heisst Fehler.
    pub update_meldung: Option<(bool, String)>,
    pub update_ergebnisse: Vec<crate::aktualisierung::Ergebnis>,
    update_angebot: Option<crate::update_angebot::Angebot>,
    pub(crate) updateautomatik: Automatik,
    letzte_updatesuche: Option<Zeitpunkt>,
    /// Woher die Programme kommen und ob der Stand fuer einen Start ohne Cargo gesichert ist;
    /// `true` heisst Fehler.
    pub programm_meldung: Option<(bool, String)>,
    /// Der frisch gebaute Dienst veröffentlicht noch den lokalen Beleg für die v2-Prüfung.
    pub programmstand_wird_gesichert: bool,
    /// Warum der Verlauf frueherer Starts nicht vollstaendig gezeigt wird.
    pub verlauf_hinweis: Option<String>,
    /// Der Verlauf liess sich zuletzt nicht schreiben; bis das wieder geht, startet nichts.
    pub verlauf_fehler: Option<String>,
    /// Ein Abschluss oder ausgefallener Papiertag ließ sich nicht vermerken.
    pub verlauf_vermerkfehler: Option<String>,
    /// Die Boersen der Liste (`depot_kern::liste::boersen`), je eine mit eigenem Kursabruf.
    pub boersen: Vec<Boerse>,
    protokolle: BTreeMap<u64, Laufprotokoll>,
}

#[derive(Debug)]
struct AbgleichWiederanlauf {
    abdruck: String,
    abruf_vorher: Option<Zeitpunkt>,
    gateway_fehlt: bool,
}

#[derive(Debug, Default)]
struct Laufprotokoll {
    letzte_ausgabe: Option<Zeitpunkt>,
    datei: Option<crate::protokoll::Datei>,
    fehler: Option<String>,
}

/// Warum ein Zeitplan nicht gespeichert wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ZeitplanAbgelehnt {
    /// Der gespeicherte Zeitplan hat sich seit dem Öffnen des Formulars geändert.
    StandGeaendert,
    /// Eine neue Version ist noch nicht bestätigt.
    UpdateOffen,
    /// Ein laufendes automatisches Update verwendet den bisherigen Plan.
    UpdateLaeuft,
    /// Einschalten erst, wenn die Einrichtung vollstaendig ist: was fehlt.
    Einrichtung(Vec<String>),
    /// Das Lagebild ist noch nicht berechnet; gleich noch einmal.
    LageFehlt,
    /// Datei nicht schreibbar; der alte Zeitplan gilt weiter.
    Datei(String),
}

/// Ein Auftrag von Hand, der so kurz nach dem Ende desselben Auftrags kommt, gilt als
/// Doppelklick oder erneutes Absenden und wird nicht eingereiht.
pub const DOPPELT_SEKUNDEN: i64 = 30;

impl Zustand {
    fn vergib_nr(&mut self) -> u64 {
        let nr = self.naechste_nr;
        self.naechste_nr = nr.saturating_add(1);
        nr
    }

    pub(crate) fn abgleich_wartet_aufs_gateway(&self, abdruck: &str) -> bool {
        self.zeitplan.an
            && self
                .abgleich_wiederanlauf
                .as_ref()
                .is_some_and(|lauf| lauf.abdruck == abdruck && lauf.gateway_fehlt)
    }

    fn abgleich_wiederanlauf_beendet(&mut self, auftrag: &mut Auftrag, code: Option<i32>) {
        use depot_journal::ibkr_abruf::{EXIT_PORT_VERWEIGERT, EXIT_WIEDERANLAUF_GATEWAY};

        if auftrag.anlass == Anlass::Dienststart
            && let Some(lauf) = &mut self.abgleich_wiederanlauf
        {
            lauf.gateway_fehlt = code.is_some_and(|code| {
                code == i32::from(EXIT_PORT_VERWEIGERT)
                    || code == i32::from(EXIT_WIEDERANLAUF_GATEWAY)
            });
            if lauf.gateway_fehlt {
                auftrag.hinweis = Some(crate::ibkr_abgleich::GATEWAY_ANMELDUNG.into());
            }
        }
    }

    pub(crate) fn automatik_fehler(&self) -> Option<&str> {
        self.verlauf_fehler
            .as_deref()
            .or(self.erledigt_fehler.as_deref())
            .or(self.zeitplan_fehler.as_deref())
    }

    pub(crate) fn automatik_status(&self) -> &'static str {
        if self.automatik_fehler().is_some() {
            "angehalten"
        } else if self.zeitplan.an {
            "an"
        } else {
            "aus"
        }
    }

    /// Stand des Auftrags für die Bedienelemente.
    pub fn auftrag_stand(&self, art: Art) -> Option<&'static str> {
        if self.aktive_auftraege().any(|a| a.art == art) {
            Some("läuft …")
        } else if self.warteschlange.iter().any(|a| a.art == art) {
            Some("wartet …")
        } else {
            None
        }
    }

    pub(crate) fn vorbereitung_pruefen(&self, jetzt: Zeitpunkt) -> Result<(), &'static str> {
        let tag = depot_lage::vorbereitungstag(jetzt).ok_or("vorbereitung_uhrzeit")?;
        if crate::zeitplan::handelstag(tag) {
            return Err("vorbereitung_handelstag");
        }
        if self
            .lage
            .as_ref()
            .and_then(|l| l.bild.vorbereitung.as_ref())
            .is_some_and(|p| depot_lage::vorbereitungstag(p.zeit) == Some(tag))
        {
            return Err("vorbereitung_begonnen");
        }
        Ok(())
    }

    pub(crate) fn letzter_update_lauf(&self) -> Option<&Auftrag> {
        self.verlauf
            .iter()
            .find(|a| matches!(a.art, Art::Update | Art::UpdatePruefen))
    }

    pub(crate) fn neuro_wartet(&self) -> Option<BeraterId> {
        (self.neuro_abschnitt == Some(NeuroAbschnitt::Extern))
            .then_some(self.neuro_wer)
            .flatten()
    }

    pub(crate) fn letzte_ausgabe(&self, nr: u64) -> Option<Zeitpunkt> {
        self.protokolle.get(&nr)?.letzte_ausgabe
    }

    pub(crate) fn aktive_auftraege(&self) -> impl Iterator<Item = &Auftrag> {
        self.laufend.iter().chain(self.gemini_laufend.iter())
    }

    fn tray_ruhe(&self) -> Result<(), String> {
        if self.neustart {
            return Err("Ein Neustart steht an.".into());
        }
        if self.programmstand_wird_gesichert {
            return Err("Die Sicherung des Programmstands läuft.".into());
        }
        if self.neuro_abschnitt.is_some() {
            return Err("Ein Neuro-Arbeitsschritt läuft.".into());
        }
        if let Some(a) = self.aktive_auftraege().next() {
            return Err(format!("Auftrag Nr. {} läuft · {}.", a.nr, a.art.name()));
        }
        if let Some(a) = self.warteschlange.front() {
            return Err(format!(
                "In der Warteschlange der Werkbank steht „{}“.",
                a.art.name()
            ));
        }
        if !self.berater_warten.is_empty() {
            return Err("Die Warteschlange der Berater ist noch nicht leer.".into());
        }
        Ok(())
    }

    pub(crate) fn update_wartet_auf_ruhe(&self) -> bool {
        self.neuro_abschnitt.is_some()
            || self.aktive_auftraege().next().is_some()
            || !self.warteschlange.is_empty()
    }

    // Eine ausstehende Paketfreigabe bleibt auch während der Hintergrundsuche
    // sichtbar. Bereits freigegebene Angebote brauchen dabei keine neue Aufgabe.
    pub(crate) fn frei_oder_updatesuche(&self, freigabe: Freigabe) -> bool {
        let suche = |art, anlass| {
            art == Art::UpdatePruefen && (anlass == Anlass::Hand || freigabe != Freigabe::Erteilt)
        };
        self.neuro_abschnitt.is_none()
            && self.aktive_auftraege().all(|a| suche(a.art, a.anlass))
            && self.warteschlange.iter().all(|a| suche(a.art, a.anlass))
    }

    fn naechster_auftrag(&mut self, wurzel: &Path, jetzt: Zeitpunkt) -> Option<WartenderAuftrag> {
        if self.laufend.is_none()
            && let Some(i) = self.warteschlange.iter().position(|a| {
                a.art != Art::Gemini
                    && ((self.gemini_laufend.is_none() && self.neuro_abschnitt.is_none())
                        || !matches!(a.art, Art::Update | Art::Sicherung))
            })
        {
            // Nicht entnehmen und später verwerfen. Ein nachfolgender Handelsauftrag
            // darf den wartenden Leseabgleich auch nicht überholen.
            if self.programmstand_wird_gesichert
                && self.warteschlange.get(i)?.art == Art::IbkrEchtAbgleich
            {
                return None;
            }
            return self.warteschlange.remove(i);
        }
        if self.gemini_laufend.is_some()
            || self
                .laufend
                .as_ref()
                .is_some_and(|a| matches!(a.art, Art::Update | Art::Sicherung))
        {
            return None;
        }
        let i = self
            .warteschlange
            .iter()
            .position(|a| a.art == Art::Gemini)?;
        let a = self.warteschlange.remove(i)?;
        if a.gemini_vorrang
            && !matches!(self.laufend.as_ref().map(|l| l.art), Some(Art::KurseVon(_)))
        {
            // Der reguläre Auftrag hatte Vorrang. Den Verfall im KI-Verlauf belegen,
            // ohne einen Prozessstart, einen Anbieteraufruf oder Kosten vorzutäuschen.
            use depot_lage::gespraeche::{GEMINI_VORLAUF_VERFALLEN, Gespraech, anhaengen};
            let lauf = format!("{}-{}", jetzt.sekunden(), self.naechste_nr);
            self.naechste_nr = self.naechste_nr.saturating_add(1);
            let mut e = Gespraech::gemini_vorlauf(jetzt, &lauf);
            e.fehler = Some(GEMINI_VORLAUF_VERFALLEN.into());
            if anhaengen(&wurzel.join("daten"), &e).is_err() {
                self.verlauf_hinweis =
                    Some("Verfall des Gemini-Vorlaufs konnte nicht gespeichert werden.".into());
            }
            return None;
        }
        Some(a)
    }

    pub(crate) fn update_angebot(&self) -> Option<&crate::update_angebot::Angebot> {
        if self.neustart {
            return None;
        }
        self.update_angebot.as_ref()
    }

    /// Der Gesamtstatus: der des Lagebilds, ergaenzt um den Zeitplan des Dienstes. `None`,
    /// solange das Lagebild noch nicht berechnet ist.
    pub fn gesamtstatus(&self) -> Option<Betrieb> {
        let b = self.lage.as_ref()?.bild.betrieb.clone();
        let zeitplan_fehler = self
            .erledigt_fehler
            .as_ref()
            .or(self.zeitplan_fehler.as_ref())
            .map(|f| format!("Zeitplan: {f}. Datei prüfen oder löschen, dann Dienst neu starten."));
        Some(match (b, zeitplan_fehler) {
            (Betrieb::EingriffNoetig(mut g), Some(f)) => {
                g.push(f);
                Betrieb::EingriffNoetig(g)
            }
            (_, Some(f)) => Betrieb::EingriffNoetig(vec![f]),
            (Betrieb::Bereit, None) if !self.zeitplan.an => Betrieb::Pausiert(vec![
                "Zeitplan aus. Die Updateprüfung bleibt aktiv. Einschalten unter \
                 Einrichtung."
                    .into(),
            ]),
            // Ein KI-Netzfehler ändert nichts am abgeschalteten Zeitplan: weiter „Pausiert“,
            // der Fehler bleibt als Grund sichtbar. „Eingeschränkt“ selbst sperrt keinen Auftrag.
            (Betrieb::Eingeschraenkt(mut g), None) if !self.zeitplan.an => {
                g.insert(
                    0,
                    "Zeitplan aus. Die Updateprüfung bleibt aktiv. Einschalten unter \
                     Einrichtung."
                        .into(),
                );
                Betrieb::Pausiert(g)
            }
            (b, None) => b,
        })
    }

    pub(crate) fn simulation_belegt(&self) -> bool {
        self.neustart || self.laufend.is_some() || !self.warteschlange.is_empty()
    }

    /// Darf der Zeitplan jetzt eingeschaltet werden? Nur mit berechnetem Lagebild und ohne
    /// Eingriff (Maus: Betrieb erst nach vollstaendig gepruefter Einrichtung). Ein Zeitplan
    /// mit Lesefehler zaehlt hier nicht: Neu speichern ist gerade der Weg heraus.
    ///
    /// # Errors
    /// Warum nicht.
    pub fn einschalten_erlaubt(&self) -> Result<(), ZeitplanAbgelehnt> {
        if let Some(fehler) = &self.erledigt_fehler {
            return Err(ZeitplanAbgelehnt::Einrichtung(vec![format!(
                "Zeitplan angehalten: {fehler}. Datei prüfen, dann Dienst neu starten."
            )]));
        }
        let Some(l) = self.lage.as_ref().filter(|_| !self.lage_veraltet) else {
            return Err(ZeitplanAbgelehnt::LageFehlt);
        };
        // Ausdruecklich jede noetige Einstellung (Maus zu #32): jeder Schluessel hinterlegt und
        // nicht abgelehnt, dazu kein Eingriff. „Läuft ohne KI“ reicht nicht.
        let mut fehlt: Vec<String> = l
            .bild
            .schluessel
            .iter()
            .filter(|(_, st)| {
                !matches!(
                    st,
                    SchluesselStand::Hinterlegt | SchluesselStand::Geprueft(_)
                )
            })
            .map(|(w, st)| format!("{}: Schlüssel {}", w.anzeigename(), st.text()))
            .collect();
        if l.bild.schluessel.is_empty() {
            fehlt.push("Stand der Schlüssel unbekannt".into());
        }
        if let Betrieb::EingriffNoetig(g) = &l.bild.betrieb {
            fehlt.extend(g.iter().cloned());
        }
        if fehlt.is_empty() {
            Ok(())
        } else {
            Err(ZeitplanAbgelehnt::Einrichtung(fehlt))
        }
    }
}

/// Wie ein Auftrag gestartet wird. Im Betrieb `depotschlopf` ueber Cargo, in Tests ein
/// harmloser Befehl.
pub type Starter = Box<dyn Fn(Art, &Path) -> Command + Send + Sync>;

/// Rechnet das Lagebild; bekommt den Projektordner und die Uhr.
pub type Lagerechner = Box<dyn Fn(&Path, Zeitpunkt) -> Lagebild + Send + Sync>;

/// Zeigt einen Hinweis (Titel, Text). Im Betrieb `Umwelt::hinweis`, in Tests eine Attrappe.
pub type Melder = Box<dyn Fn(&str, &str) + Send + Sync>;

/// Der Dienst.
pub struct Dienst {
    pub wurzel: PathBuf,
    /// Zufallswert dieses Starts; jedes Formular muss ihn tragen.
    pub token: String,
    /// Kennung dieses Starts, nicht geheim. Die Seite laedt sich neu, wenn sie wechselt.
    pub start: String,
    /// Commit des laufenden Programms, einmal beim Dienststart ermittelt.
    pub version: Option<String>,
    pub(crate) installation: std::sync::OnceLock<crate::update_angebot::Installation>,
    pub zustand: Mutex<Zustand>,
    pub(crate) chronik_schluessel: Option<ring::hmac::Key>,
    pub(crate) anzeige: Mutex<crate::anzeige::Speicher>,
    pub(crate) anzeige_takt: Mutex<()>,
    pub(crate) anzeige_post: std::sync::atomic::AtomicU64,
    pub(crate) echt_lesecache: Mutex<depot_journal::Lesecache>,
    pub(crate) depot_lesecache: Mutex<depot_journal::Lesecache>,
    pub(crate) papierabgleich_lesecache: Mutex<depot_journal::Lesecache>,
    pub(crate) gespraechscache: crate::zeitstrahl_ki::Cache,
    pub(crate) gespraechstage: depot_journal::gespraeche::Anzeigecache,
    pub(crate) papierdialog: Mutex<()>,
    pub(crate) desktopdialog: Mutex<Option<crate::desktopdialog::Stand>>,
    pub(crate) hello_probe: Mutex<crate::hello::Probe>,
    pub(crate) fido2_probe: Mutex<crate::hello::Probe>,
    pub(crate) hello_budget: Mutex<crate::hello::BudgetFreigabe>,
    update_dialog: Mutex<Option<(String, Child)>>,
    pub(crate) neuro: Mutex<crate::neuroschlopf::Anzeige>,
    pub(crate) neuro_lauf: Mutex<()>,
    pub(crate) neuro_planung: Mutex<()>,
    pub(crate) tentakel: std::sync::Arc<crate::lokale_ki::tentakel::Steuerung>,
    pub(crate) lokale_ki: std::sync::Arc<Mutex<crate::lokale_ki::Anzeige>>,
    protokoll_schutz: Mutex<crate::protokoll::Schutz>,
    starter: std::sync::Arc<Starter>,
    lagerechner: Lagerechner,
    hinweise: Hinweise,
}

/// Windows-Hinweise des Dienstes (#122).
struct Hinweise {
    /// Welche Gründe für „Eingriff nötig“ schon gemeldet sind (`daten/hinweise.txt`).
    gedaechtnis: Mutex<crate::hinweis::Gedaechtnis>,
    /// Ohne Melder kommt kein Hinweis (Tests ohne Attrappe); das Gedächtnis wird trotzdem gepflegt.
    melder: Option<Melder>,
}

impl Hinweise {
    fn laden(wurzel: &Path) -> Hinweise {
        Hinweise {
            gedaechtnis: Mutex::new(Gedaechtnis::laden(&hinweise_pfad(wurzel))),
            melder: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct LokaleKiStart {
    pub(crate) messung: std::sync::Arc<Mutex<crate::lokale_ki::Anzeige>>,
    pub(crate) tentakel: std::sync::Arc<crate::lokale_ki::tentakel::Steuerung>,
    pub(crate) p40: Option<String>,
    start: std::sync::Arc<Starter>,
    wurzel: std::path::PathBuf,
    pub(crate) pid: Option<u32>,
    pub(crate) version: Option<String>,
}

impl LokaleKiStart {
    pub(crate) fn starten(
        &self,
        modus: &str,
        argument: Option<&str>,
        pipe: bool,
    ) -> std::io::Result<Child> {
        let mut c = (self.start)(Art::LokaleKi, &self.wurzel);
        c.env("DEPOTSCHLOPF_OLLAMA_PORT", "11435")
            .env_remove("DEPOTSCHLOPF_OLLAMA_PID")
            .env_remove("DEPOTSCHLOPF_OLLAMA_VERSION");
        if let Some(pid) = self.pid {
            c.env("DEPOTSCHLOPF_OLLAMA_PID", pid.to_string());
        }
        if let Some(version) = &self.version {
            c.env("DEPOTSCHLOPF_OLLAMA_VERSION", version);
        }
        c.env_remove("DEPOTSCHLOPF_P40");
        if matches!(modus, "server" | "server-vier")
            && let Some(id) = &self.p40
        {
            c.env("DEPOTSCHLOPF_P40", id);
        }
        c.arg(modus)
            .args(argument)
            .stdout(Stdio::piped())
            .stderr(
                if matches!(
                    modus,
                    "laufzeit" | "modellholen" | "qwen4-download" | "qwen4-messung"
                ) {
                    Stdio::piped()
                } else {
                    Stdio::null()
                },
            )
            .stdin(if pipe { Stdio::piped() } else { Stdio::null() })
            .spawn()
    }
}

impl Dienst {
    pub(crate) fn lokale_ki_starter(&self) -> LokaleKiStart {
        LokaleKiStart {
            messung: std::sync::Arc::clone(&self.lokale_ki),
            tentakel: std::sync::Arc::clone(&self.tentakel),
            p40: None,
            start: std::sync::Arc::clone(&self.starter),
            wurzel: self.wurzel.clone(),
            pid: None,
            version: None,
        }
    }

    pub(crate) fn estr_index_abrufen(&self) -> Result<String, String> {
        let antwort = (self.starter)(Art::EstrIndex, &self.wurzel)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .map_err(|_| "Der EZB-Abruf konnte nicht gestartet werden.")?;
        if !antwort.status.success() {
            return Err("Der EZB-Abruf war vorübergehend nicht verfügbar.".into());
        }
        if antwort.stdout.len() > crate::http::ESTR_MAX {
            return Err("Die EZB-Antwort ist größer als 2 MiB.".into());
        }
        String::from_utf8(antwort.stdout)
            .map_err(|_| "Die EZB-Antwort ist nicht als UTF-8 lesbar.".into())
    }
}

impl std::fmt::Debug for Dienst {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dienst")
            .field("wurzel", &self.wurzel)
            .finish_non_exhaustive()
    }
}

/// Prozess und gemeinsamer Ausgabekanal für sein Laufprotokoll.
#[derive(Debug)]
pub struct Laufprozess {
    kind: Child,
    ausgabe: PipeReader,
    kurskanal: Option<String>,
}

impl Laufprozess {
    /// Wartet auf einen Prozess, dessen Ausgabe nicht verfolgt werden muss.
    pub fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
        drop(self.kind.stdin.take());
        std::io::copy(&mut self.ausgabe, &mut std::io::sink())?;
        self.kind.wait()
    }
}

// Deutsche Gateway-Anmeldezeiten nur für den IBKR-Kindprozess ergänzen.
// Die Zonenregeln bestimmen den Versatz am jeweiligen Tag.
fn gateway_zeitzonen(vorgabe: &str) -> String {
    let mut namen = vorgabe.to_owned();
    for zone in [
        "Mitteleuropäische Normalzeit",
        "Mitteleuropäische Sommerzeit",
    ] {
        if vorgabe.split(';').any(|paar| {
            paar.split_once('=')
                .is_some_and(|(name, ziel)| name.trim() == zone && !ziel.trim().is_empty())
        }) {
            continue;
        }
        if !namen.is_empty() && !namen.ends_with(';') {
            namen.push(';');
        }
        namen.push_str(zone);
        namen.push_str("=Europe/Berlin");
    }
    namen
}

fn kursprobe_umgebung(befehl: &mut Command) -> std::io::Result<()> {
    let temp = std::path::absolute(std::env::temp_dir())?;
    let ordner = temp.join(format!(
        "depotschlopf-kursprobe-{}-{}",
        std::process::id(),
        crate::neues_token()
    ));
    befehl
        .env("IBAPI_RAW_CAPTURE_DIR", ordner)
        .env_remove("IBAPI_RECORDING_DIR");
    Ok(())
}

/// Der Standardstarter: `cargo run --quiet -p depot_lauf -- <argumente>` im Projektordner.
pub fn cargo_starter() -> Starter {
    Box::new(|art: Art, wurzel: &Path| {
        if matches!(art, Art::NeuroFrage | Art::NeuroAbrechnung | Art::LokaleKi) {
            let ordner = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| wurzel.join("target/debug"));
            let programm = ordner.join(crate::programmstand::datei("depot_berater"));
            return crate::programmstand::programmbefehl(&programm, wurzel, art.argumente());
        }
        if matches!(
            art,
            Art::IbkrPapierproben | Art::IbkrEchthandel | Art::IbkrEchtWiederanlauf
        ) {
            let programm =
                depot_journal::programmbeleg::aktives_auftragsprogramm(&wurzel.join("daten"))
                    .unwrap_or_default();
            return crate::programmstand::programmbefehl(&programm, wurzel, art.argumente());
        }
        let mut c = Command::new("cargo");
        let (paket, argumente) = match art {
            Art::KurseVon(_)
            | Art::IbkrPapier
            | Art::IbkrEchtKontoart
            | Art::IbkrEchtAbgleich
            | Art::IbkrKursprobe
            | Art::IbkrHistorienprobe
            | Art::IbkrJournal
            | Art::IbkrAbgleich
            | Art::IbkrNeustartVorschau
            | Art::IbkrNeustart
            | Art::IbkrGeldbewegung
            | Art::EstrIndex => ("depot_sammler", art.argumente()),
            Art::Papier | Art::Modelltest | Art::Papierdiagnose => {
                ("depot_berater", art.argumente())
            }
            _ => ("depot_lauf", art.argumente()),
        };
        c.current_dir(wurzel)
            .args(["run", "--quiet", "-p", paket, "--"])
            .args(argumente);
        c
    })
}

fn zeitplan_pfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("zeitplan.txt")
}

fn lade_zeitplan(wurzel: &Path) -> (Zeitplan, Option<String>) {
    match lies_falls_da(&zeitplan_pfad(wurzel)) {
        Ok(Some(t)) => match Zeitplan::lies(&t) {
            Ok(z) => (z, None),
            Err(e) => (Zeitplan::default(), Some(e)),
        },
        Ok(None) => (Zeitplan::default(), None),
        Err(e) => (Zeitplan::default(), Some(e)),
    }
}

fn erledigt_pfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("dienst_erledigt.txt")
}

fn hinweise_pfad(wurzel: &Path) -> PathBuf {
    wurzel.join("daten").join("hinweise.txt")
}

/// Die Gründe, die einen Windows-Hinweis wert sind: jeder Grund für „Eingriff nötig“ im
/// Gesamtstatus, dazu der jüngste Handelstag, wenn er ausgefallen ist (einmal je Datum).
fn hinweis_gruende(z: &Zustand, jetzt: Zeitpunkt) -> Vec<String> {
    let mut g = match z.gesamtstatus() {
        Some(Betrieb::EingriffNoetig(g)) => g,
        _ => Vec::new(),
    };
    if let Some(warnung) = z.restwarnung() {
        g.push(warnung.into());
    }
    if let Some(tag) = ortszeit(jetzt).map(|(tag, ..)| tag)
        && z.verlauf.iter().any(|a| {
            a.art == Art::PapierAusgelassen && ortszeit(a.start).is_some_and(|(d, ..)| d == tag)
        })
    {
        g.push(format!(
            "Papiertag am {} ausgelassen: vor Börsenschluss nicht gestartet.",
            depot_lage::datum_text(tag)
        ));
        return g;
    }
    let juengster = z.lage.as_ref().and_then(|l| {
        l.bild
            .tage
            .iter()
            .find(|t| !matches!(t.stand, TagStand::Offen | TagStand::Geschlossen(_)))
    });
    if let Some(t) = juengster
        && matches!(t.stand, TagStand::Ausgefallen(_))
    {
        g.push(format!(
            "Papiertag am {} ausgefallen.",
            depot_lage::datum_text(t.datum)
        ));
    }
    g
}

/// Schreibt eine Datei ganz: erst Nebendatei, auf den Datentraeger, dann an ihren Platz.
///
/// # Errors
/// Jeder Schreibfehler.
pub fn schreibe_ganz(pfad: &Path, text: &str) -> Result<(), String> {
    schreibe_bytes(pfad, text.as_bytes())
}

pub(crate) fn schreibe_bytes(pfad: &Path, inhalt: &[u8]) -> Result<(), String> {
    if let Some(o) = pfad.parent() {
        fs::create_dir_all(o).map_err(|e| format!("{}: {e}", o.display()))?;
    }
    let neben = pfad.with_extension("neu");
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&neben)
        .and_then(|mut f| {
            f.write_all(inhalt)?;
            f.sync_all()
        })
        .map_err(|e| format!("{}: {e}", neben.display()))?;
    depot_journal::dateiersatz::ersetze(&neben, pfad)
        .map_err(|e| format!("{}: {e}", pfad.display()))
}

/// Liest eine Datei. `Ok(None)` nur, wenn sie fehlt; jeder andere Fehler ist ein Fehler.
///
/// # Errors
/// Die Datei ist da, laesst sich aber nicht lesen (Rechte, kein UTF-8, Geraetefehler).
pub fn lies_falls_da(pfad: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(pfad) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{} nicht lesbar: {e}", pfad.display())),
    }
}

fn kuerze(mut z: String) -> String {
    if z.chars().count() > ZEILE_ZEICHEN {
        z = z.chars().take(ZEILE_ZEICHEN).collect();
        z.push('…');
    }
    z
}

fn lade_protokoll(wurzel: &Path, a: &mut Auftrag, schutz: &crate::protokoll::Schutz) {
    if let Ok(text) = crate::protokoll::lesen(wurzel, &a.kennung) {
        if a.art == Art::Update && a.erfolg == Some(false) && a.frueher == Frueher::Beendet {
            a.update_pause = text
                .lines()
                .next_back()
                .and_then(UpdatePause::aus_abschlusszeile);
        }
        a.protokoll = text
            .lines()
            .rev()
            .take(PROTOKOLL_ZEILEN)
            .map(|z| kuerze(schutz.bereinige(z)))
            .collect();
        a.protokoll.reverse();
        if crate::protokoll::letzter_fehler(&a.protokoll).is_none()
            && let Some(fehler) = text
                .lines()
                .rev()
                .skip(PROTOKOLL_ZEILEN)
                .find(|zeile| crate::protokoll::ist_fehler(zeile))
        {
            a.protokoll.remove(0);
            a.protokoll.insert(0, kuerze(schutz.bereinige(fehler)));
        }
        if a.frueher == Frueher::Unterbrochen {
            if a.protokoll.len() >= PROTOKOLL_ZEILEN {
                a.protokoll.remove(0);
            }
            a.protokoll.push("Der Dienst endete während dieses Laufs. Das gespeicherte Protokoll ist unvollständig.".into());
        }
    }
}

fn letzte_updatesuche(verlauf: &VecDeque<Auftrag>) -> Option<Zeitpunkt> {
    verlauf
        .iter()
        .find(|a| a.art == Art::UpdatePruefen)
        .map(|a| a.start)
}

fn lade_verlauf(
    wurzel: &Path,
    protokoll_schutz: &crate::protokoll::Schutz,
) -> (VecDeque<Auftrag>, ZeitstrahlVerlauf, Option<String>) {
    let (mut verlauf, zeitstrahl_verlauf, verlauf_hinweis): (VecDeque<Auftrag>, _, _) =
        match crate::verlauf::laden_mit_zeitstrahl(wurzel) {
        Ok((g, zeitstrahl)) => (
            g.auftraege.into_iter().collect(),
            zeitstrahl,
            (g.unlesbar > 0).then(|| {
                format!(
                    "{} Zeilen in daten/dienst_verlauf.txt unlesbar. Der ursprüngliche Verlauf wurde vor der Bereinigung gesichert.",
                    g.unlesbar
                )
            }),
        ),
        Err(e) => (
            VecDeque::new(),
            ZeitstrahlVerlauf::default(),
            Some(format!("Verlauf früherer Starts: {e}")),
        ),
    };
    for a in &mut verlauf {
        lade_protokoll(wurzel, a, protokoll_schutz);
    }
    (verlauf, zeitstrahl_verlauf, verlauf_hinweis)
}

fn lade_erledigt(wurzel: &Path) -> (Erledigt, Option<String>) {
    let pfad = erledigt_pfad(wurzel);
    let (mut erledigt, mut fehler) = match lies_falls_da(&pfad) {
        Ok(Some(t)) => match Erledigt::lies(&t) {
            Ok(e) => (e, None),
            Err(e) => (Erledigt::default(), Some(e)),
        },
        Ok(None) => (Erledigt::default(), None),
        Err(e) => (Erledigt::default(), Some(e)),
    };
    let mut unterbrochen = false;
    for boerse in Boerse::ALLE {
        if erledigt
            .abruf(boerse)
            .is_some_and(|a| a.ausgang == AbrufAusgang::Laeuft)
        {
            erledigt.abruf_ende(boerse, AbrufAusgang::Abgebrochen);
            unterbrochen = true;
        }
    }
    if unterbrochen && let Err(e) = schreibe_ganz(&pfad, &erledigt.als_text()) {
        fehler = Some(e);
    }
    (erledigt, fehler)
}

impl Dienst {
    /// Laedt Zeitplan und Erledigt aus `daten/`. Ein unlesbarer Zeitplan schaltet den Zeitplan
    /// aus und wird gemeldet; nichts startet dann von selbst.
    pub fn neu(
        wurzel: PathBuf,
        token: String,
        starter: Starter,
        lagerechner: Lagerechner,
    ) -> Dienst {
        // Nur „Datei fehlt“ heisst Erststart mit Voreinstellung. Jeder andere Lesefehler und
        // jede fremde Form halten den Zeitplan an (K29-01): Eine ausgeschaltete Automatik darf
        // nicht wieder angehen, ein erledigter Abruf nicht noch einmal starten.
        let (zeitplan, zeitplan_fehler) = lade_zeitplan(&wurzel);
        let (erledigt, erledigt_fehler) = lade_erledigt(&wurzel);
        let zeitplan = Zeitplan {
            an: zeitplan.an && zeitplan_fehler.is_none() && erledigt_fehler.is_none(),
            ..zeitplan
        };
        let start: String = crate::neues_token().chars().take(16).collect();
        let protokoll_schutz = crate::protokoll::Schutz::laden();
        let (verlauf, zeitstrahl_verlauf, verlauf_hinweis) =
            lade_verlauf(&wurzel, &protokoll_schutz);
        let letzte_nr = verlauf.iter().map(|a| a.nr).max().unwrap_or_default();
        let naechste_nr = letzte_nr.saturating_add(1);
        let (update_ergebnisse, mut update_meldung) = match crate::aktualisierung::laden(&wurzel) {
            Ok(e) => {
                let m = e.last().and_then(Ergebnis::hinweis_im_betrieb);
                (e, m)
            }
            Err(e) => (Vec::new(), Some((true, e))),
        };
        if let Some(a) = verlauf.iter().find(|a| a.art == Art::Update)
            && a.erfolg == Some(true)
            && !update_ergebnisse.iter().any(|e| e.lauf == a.kennung)
        {
            update_meldung = Some((true, "Für das letzte Update liegt keine bestätigte Aktivierung vor. Details stehen im Update-Verlauf der Einrichtung.".into()));
        }
        let update_angebot = crate::update_angebot::Angebot::laden(&wurzel);
        let letzte_updatesuche = letzte_updatesuche(&verlauf);
        let daten = wurzel.join("daten");
        Dienst {
            lokale_ki: std::sync::Arc::new(Mutex::new(crate::lokale_ki::Anzeige::laden(&daten))),
            tentakel: crate::lokale_ki::tentakel::Steuerung::laden(&wurzel),
            hinweise: Hinweise::laden(&wurzel),
            chronik_schluessel: crate::analyse::chronik::schluessel(&wurzel),
            wurzel,
            token,
            start,
            version: None,
            installation: std::sync::OnceLock::new(),
            zustand: Mutex::new(Zustand {
                naechste_nr,
                ibkr_pruefung_ab_nr: naechste_nr,
                abgleich_wiederanlauf: None,
                letzter_handelsblick: None,
                restschutz: restschutz::Restschutz::default(),
                echt_lesefenster: None,
                laufend: None,
                gemini_laufend: None,
                berater_warten: BTreeSet::new(),
                letzter_einsatz: BTreeMap::new(),
                neuro_abschnitt: None,
                neuro_wer: None,
                neuro_fragenstand: None,
                warteschlange: VecDeque::new(),
                verlauf,
                zeitstrahl_verlauf,
                zeitplan,
                zeitplan_fehler,
                erledigt,
                erledigt_fehler,
                lage: None,
                lage_veraltet: true,
                depotquelle: None,
                letztes_ki_budget: BTreeMap::new(),
                neustart: false,
                daten,
                update_beobachtung: UpdateBeobachtung::Probe,
                update_meldung,
                update_ergebnisse,
                update_angebot,
                updateautomatik: Automatik::Aus,
                letzte_updatesuche,
                programm_meldung: None,
                programmstand_wird_gesichert: false,
                verlauf_hinweis,
                verlauf_fehler: None,
                verlauf_vermerkfehler: None,
                boersen: depot_kern::liste::boersen(),
                protokolle: BTreeMap::new(),
            }),
            anzeige: Mutex::default(),
            anzeige_takt: Mutex::default(),
            anzeige_post: std::sync::atomic::AtomicU64::default(),
            echt_lesecache: Mutex::default(),
            depot_lesecache: Mutex::default(),
            papierabgleich_lesecache: Mutex::default(),
            gespraechscache: crate::zeitstrahl_ki::Cache::default(),
            gespraechstage: depot_journal::gespraeche::Anzeigecache::default(),
            papierdialog: Mutex::new(()),
            desktopdialog: Mutex::new(None),
            hello_probe: Mutex::default(),
            fido2_probe: Mutex::default(),
            hello_budget: Mutex::default(),
            update_dialog: Mutex::new(None),
            neuro: Mutex::default(),
            neuro_lauf: Mutex::new(()),
            neuro_planung: Mutex::new(()),
            protokoll_schutz: Mutex::new(protokoll_schutz),
            starter: std::sync::Arc::new(starter),
            lagerechner,
        }
    }

    /// Mit Melder für Windows-Hinweise (`Umwelt::hinweis`).
    #[must_use]
    pub fn mit_melder(mut self, melder: Melder) -> Dienst {
        self.hinweise.melder = Some(melder);
        self
    }

    /// Gleicht die Gründe für „Eingriff nötig“ mit dem Gedächtnis ab und zeigt, wenn es so
    /// weit ist, einen Hinweis. Der Melder läuft außerhalb jeder Sperre.
    fn hinweise_pruefen(&self, jetzt: Zeitpunkt) {
        let (mut gruende, an) = {
            let z = self.sperre();
            (hinweis_gruende(&z, jetzt), z.zeitplan.hinweis.aktiv())
        };
        let daten = self.wurzel.join("daten");
        match depot_lage::kurssperre::lies(&daten) {
            Ok(Some(s)) => gruende.push(format!("Kurssperre aktiv ({}).", s.art.text())),
            Err(_) => gruende.push("Kurssperre aktiv: Datei unlesbar.".into()),
            Ok(None) => {
                if let Some(aufgehoben) = depot_lage::kurssperre::letzter_fehlalarm(&daten)
                    && ortszeit(aufgehoben).map(|(tag, ..)| tag)
                        == ortszeit(jetzt).map(|(tag, ..)| tag)
                {
                    gruende.push(format!(
                        "Kurssperre aufgehoben: Fehlalarm ({}).",
                        depot_lage::zeit_text(aufgehoben)
                    ));
                }
            }
        }
        let gruende: Vec<String> = gruende
            .iter()
            .map(|g| self.protokoll_bereinigen(g))
            .collect();
        let text = self
            .hinweise
            .gedaechtnis
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pruefe(&gruende, an, jetzt, &hinweise_pfad(&self.wurzel));
        if let (Some(text), Some(melder)) = (text, self.hinweise.melder.as_ref()) {
            melder(crate::hinweis::TITEL, &text);
        }
    }

    pub fn sperre(&self) -> MutexGuard<'_, Zustand> {
        self.zustand.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Die erste Prüfung gehört zum Start. Eine spätere Markierung darf
    /// der laufende Dienst keinesfalls selbst bestätigen.
    pub fn startprobe(&self) -> Result<Option<crate::rueckfall::Offen>, String> {
        let offen = crate::rueckfall::offen(&self.wurzel)?;
        if offen.is_none() {
            self.sperre().update_beobachtung = UpdateBeobachtung::Frei;
        }
        Ok(offen)
    }

    pub(crate) fn update_offen(&self) -> bool {
        crate::rueckfall::offen_pfad(&self.wurzel)
            .try_exists()
            .unwrap_or(true)
    }

    pub(crate) fn protokoll_schluessel_merken(&self, text: &str) {
        self.protokoll_schutz
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .merken(text);
    }

    pub(crate) fn protokoll_bereinigen(&self, text: &str) -> String {
        self.protokoll_schutz
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bereinige(text)
    }

    pub(crate) fn protokoll_datei_bereinigen(&self, text: &str) -> String {
        // Nur die Prüfsummen kopieren. Lange Dateien blockieren weder Live noch den Arbeiter.
        let schutz = self
            .protokoll_schutz
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        schutz.bereinige_zeilen(text)
    }

    fn protokoll_beginnen(&self, z: &mut Zustand, a: &Auftrag) {
        z.verlauf_fehler = None;
        z.verlauf_vermerkfehler = None;
        self.protokoll_schutz
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .auffrischen();
        let parallel = z
            .aktive_auftraege()
            .next()
            .map(|lauf| lauf.kennung.as_str());
        let datei = match crate::protokoll::Datei::neu(
            &self.wurzel,
            &a.kennung,
            self.version.as_deref(),
            a.start,
            a.art.name(),
            parallel,
        ) {
            Ok(log) => Some(log),
            Err(e) => {
                z.verlauf_hinweis = Some(format!("Diagnoseprotokoll nicht gespeichert. {e}"));
                None
            }
        };
        z.protokolle.insert(
            a.nr,
            Laufprotokoll {
                letzte_ausgabe: None,
                datei,
                fehler: None,
            },
        );
    }

    fn protokoll_beenden(&self, z: &mut Zustand, a: &mut Auftrag) {
        let Laufprotokoll { datei, fehler, .. } = z.protokolle.remove(&a.nr).unwrap_or_default();
        let schon_protokolliert = fehler.is_some();
        if let Some(fehler) = fehler
            && !a.protokoll.contains(&fehler)
        {
            if a.protokoll.len() >= PROTOKOLL_ZEILEN {
                a.protokoll.remove(0);
            }
            a.protokoll.insert(0, fehler);
        }
        if let Some(mut log) = datei {
            let zeit = a.ende.unwrap_or(a.start);
            // Fehler beim Start gelangen direkt in den Auftrag, Prozessausgaben schon beim Lesen in die Datei.
            if !schon_protokolliert
                && let Some(f) = crate::protokoll::letzter_fehler(&a.protokoll)
                && let Err(e) = log.zeile(zeit, &self.protokoll_bereinigen(f))
            {
                z.verlauf_hinweis = Some(e);
            }
            let ende = if let Some(pause) = a.update_pause {
                pause.ergebnis().1
            } else if a.erfolg == Some(true) {
                "Lauf erfolgreich beendet."
            } else if matches!(a.art, Art::Kurse | Art::KurseVon(_)) {
                "Lauf ohne verwendbare Kurse beendet."
            } else {
                "Lauf abgebrochen."
            };
            if let Err(e) = log.abschliessen(zeit, ende) {
                z.verlauf_hinweis = Some(e);
            }
        }
    }

    /// Nach dem Windows-Dialog die Freigabe bei ruhender Werkbank belegen.
    pub(crate) fn papier_freigeben(&self, gesehen: &str, bestaetigt_am: Zeitpunkt) -> &'static str {
        let mut z = self.sperre();
        if z.laufend.is_some() || !z.warteschlange.is_empty() || self.update_offen() {
            return "papierfreigabe_belegt";
        }
        match depot_lage::papier_freigeben(&self.wurzel, gesehen, bestaetigt_am) {
            Ok(()) => {
                z.lage_veraltet = true;
                if let Some(lage) = &mut z.lage {
                    lage.bild.papierfreigabe_offen = false;
                }
                "papierfreigabe_ok"
            }
            Err(depot_lage::PapierFreigabeFehler::Geaendert) => "papierfreigabe_geaendert",
            Err(depot_lage::PapierFreigabeFehler::Belegt) => "papierfreigabe_belegt",
            Err(depot_lage::PapierFreigabeFehler::Abgelehnt(grund)) => {
                eprintln!("[Papierfreigabe] {grund}");
                "papierfreigabe_fehler"
            }
        }
    }

    /// Reiht einen Auftrag ein.
    ///
    /// # Errors
    /// Dieselbe Art laeuft oder wartet schon, oder die Warteschlange ist voll.
    pub fn einreihen(&self, art: Art, anlass: Anlass) -> Result<(), &'static str> {
        let mut z = self.sperre();
        einreihen(&mut z, art, anlass, None)
    }

    /// Reiht einen Auftrag von Hand ein. Wie `einreihen`, dazu: Derselbe Auftrag, der vor
    /// weniger als `DOPPELT_SEKUNDEN` endete, wird nicht noch einmal eingereiht (Doppelklick,
    /// erneutes Absenden).
    ///
    /// # Errors
    /// Wie `einreihen`, oder gerade erst erledigt.
    pub fn von_hand(&self, art: Art, jetzt: Zeitpunkt) -> Result<(), &'static str> {
        if art == Art::Vorbereiten && self.update_offen() {
            return Err("vorbereitung_update");
        }
        let mut z = self.sperre();
        if art == Art::Vorbereiten {
            z.vorbereitung_pruefen(jetzt)?;
        }
        von_hand_einreihen(&mut z, art, jetzt)
    }

    pub(crate) fn echtprofil_wechseln(&self, stand: String) -> Result<(), &'static str> {
        if self.update_offen() {
            return Err("Erst das Update abschließen.");
        }
        einreihen(
            &mut self.sperre(),
            Art::IbkrEchtAbgleich,
            Anlass::Hand,
            Some(vec!["profil".into(), "10000".into(), stand]),
        )
    }

    pub(crate) fn ibkr_neustart(&self, abdruck: &str) -> Result<(), &'static str> {
        einreihen(
            &mut self.sperre(),
            Art::IbkrNeustart,
            Anlass::Hand,
            Some(vec![abdruck.to_owned()]),
        )
    }

    pub(crate) fn ibkr_geldbewegung(
        &self,
        kontoabdruck: &str,
        bewegung: &depot_journal::IbkrPapierGeldbewegung,
    ) -> Result<(), &'static str> {
        let mut z = self.sperre();
        let konto = crate::ibkr_papier::konto(self).ok_or("Das Papierkonto fehlt.")?;
        if crate::ibkr_abgleich::kontoabdruck(self, &konto) != kontoabdruck {
            return Err("Das Papierkonto hat sich geändert. Öffne die Einrichtung erneut.");
        }
        einreihen(
            &mut z,
            Art::IbkrGeldbewegung,
            Anlass::Hand,
            Some(vec![
                konto,
                bewegung.tag().to_string(),
                bewegung.betrag().0.to_string(),
                bewegung.referenz().to_owned(),
            ]),
        )
    }

    pub(crate) fn simulationsangebot(&self, jetzt: Zeitpunkt) -> Result<depot_kern::Cent, String> {
        let daten = self.wurzel.join("daten");
        let datum = jetzt.frankfurt_tag().ok_or("Kein Frankfurter Datum")?;
        let e = depot_journal::ki_einstellungen::lesen(&daten)?;
        let kosten = depot_lage::simulationskosten_fuer(e.dachs.auswahl, e.maus.auswahl)
            .ok_or("Die maximalen KI-Kosten lassen sich nicht berechnen.")?;
        depot_journal::Journal::pruefe_lesend(&daten.join("journal.txt"), |stand| {
            if stand.seit_abschluss() != 0 {
                return Err("Papiertag unterbrochen. Zuerst den Journalstand klären.".into());
            }
            depot_lage::pruefe_simulationsbudget(
                stand.ki(),
                datum,
                [e.dachs.auswahl, e.maus.auswahl],
            )
        })
        .map_err(|e| format!("Das Journal ist für die Budgetprüfung nicht verfügbar ({e:?})."))??;
        Ok(kosten)
    }

    pub(crate) fn modelltest_von_hand(
        &self,
        jetzt: Zeitpunkt,
        id: &str,
    ) -> Result<(), &'static str> {
        let mut z = self.sperre();
        if z.simulation_belegt()
            || self.update_offen()
            || wartezeit_nach_lauf(&z, Art::Modelltest, jetzt).is_some()
        {
            return Err(
                "Modelltest noch nicht möglich. Warte den aktuellen Lauf oder das Update ab.",
            );
        }
        einreihen(
            &mut z,
            Art::Modelltest,
            Anlass::Hand,
            Some(vec![id.to_owned()]),
        )
    }

    pub(crate) fn simulation_von_hand(
        &self,
        jetzt: Zeitpunkt,
        bestaetigter_betrag: Option<i64>,
    ) -> Result<(), String> {
        let mut z = self.sperre();
        if z.simulation_belegt() || self.update_offen() {
            return Err("simulation_belegt".into());
        }
        let kosten = self.simulationsangebot(jetzt)?;
        if bestaetigter_betrag != Some(kosten.0) {
            return Err(
                "Der bestätigte Betrag fehlt oder hat sich geändert. Öffne die Simulation erneut."
                    .into(),
            );
        }
        von_hand_einreihen(&mut z, Art::Simulation, jetzt).map_err(str::to_owned)
    }

    pub(crate) fn sicherung_einstellen(
        &self,
        ziel: &str,
        starten: bool,
        jetzt: Zeitpunkt,
        bisheriges_ziel: Option<&str>,
    ) -> Result<(), (u16, String)> {
        let ziel = ziel.trim();
        if starten && ziel.is_empty() {
            return Err((
                400,
                "Wähle zuerst ein Laufwerk oder einen Zielordner.".into(),
            ));
        }
        let mut z = self.sperre();
        let gespeichert = crate::sicherung::ziel_lesen(&self.wurzel);
        if let Some(bisher) = bisheriges_ziel
            && gespeichert.as_deref() != Ok(bisher)
        {
            return Err((
                409,
                "Das Sicherungsziel hat sich inzwischen geändert oder ist nicht lesbar. Öffne die Ordnerwahl erneut.".into(),
            ));
        }
        let geaendert = gespeichert.unwrap_or_default() != ziel;
        if geaendert
            && (z.laufend.iter().any(|a| a.art == Art::Sicherung)
                || z.warteschlange.iter().any(|a| a.art == Art::Sicherung))
        {
            return Err((
                409,
                "Eine Sicherung läuft oder wartet bereits. Versuche es nach dem Lauf erneut."
                    .into(),
            ));
        }
        if starten {
            von_hand_einreihen(&mut z, Art::Sicherung, jetzt).map_err(|grund| {
                (
                    409,
                    format!("Sicherung konnte nicht gestartet werden: {grund}."),
                )
            })?;
        }
        if geaendert && let Err(fehler) = crate::sicherung::setze_ziel(&self.wurzel, ziel) {
            if starten {
                z.warteschlange.pop_back();
            }
            return Err((400, fehler));
        }
        Ok(())
    }

    pub(crate) fn update_freigabe(&self, z: &Zustand) -> crate::update_angebot::Freigabe {
        let Some(angebot) = z
            .update_angebot()
            .filter(|a| a.passt(self.version.as_deref()))
        else {
            return Freigabe::Offen;
        };
        let stand = angebot.freigabe(&self.wurzel);
        let Ok(mut prozess) = self.update_dialog.lock() else {
            return Freigabe::Fehler;
        };
        if let Some((sha, kind)) = prozess.as_mut()
            && sha == &angebot.neu
            && stand == Freigabe::Offen
        {
            return match kind.try_wait() {
                Ok(None) => Freigabe::Wartet,
                Ok(Some(status)) if status.success() => Freigabe::Offen,
                _ => Freigabe::Fehler,
            };
        }
        if let Some((_, kind)) = prozess.as_mut() {
            let _ = kind.try_wait();
        }
        stand
    }

    pub(crate) fn update_dialog_starten(
        &self,
        sha: &str,
        abdruck: &str,
    ) -> Result<(), &'static str> {
        let z = self.sperre();
        let angebot = z
            .update_angebot()
            .filter(|a| {
                a.passt(self.version.as_deref())
                    && a.neu == sha
                    && a.abdruck.as_deref() == Some(abdruck)
            })
            .ok_or("update_suche")?;
        // Auch ein altes Formular aus einem zweiten Tab darf während der Suche
        // keinen Dialog für das bisherige Angebot öffnen.
        if self.update_offen()
            || z.auftrag_stand(Art::Update).is_some()
            || z.auftrag_stand(Art::UpdatePruefen).is_some()
        {
            return Err("update_belegt");
        }
        if matches!(
            self.update_freigabe(&z),
            Freigabe::Erteilt | Freigabe::Wartet
        ) {
            return Ok(());
        }
        let mut prozess = self
            .update_dialog
            .lock()
            .map_err(|_| "update_dialog_fehler")?;
        if let Some((_, kind)) = prozess.as_mut()
            && matches!(kind.try_wait(), Ok(None))
        {
            return Err("update_dialog_belegt");
        }
        let kind = (self.starter)(Art::Update, &self.wurzel)
            .args(["freigabe", angebot.alt.as_str(), sha, abdruck])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|_| "update_dialog_fehler")?;
        *prozess = Some((sha.into(), kind));
        Ok(())
    }

    pub(crate) fn update_von_hand(&self, sha: &str) -> Result<u64, &'static str> {
        let mut z = self.sperre();
        if z.update_angebot()
            .is_none_or(|angebot| angebot.neu != sha || !angebot.passt(self.version.as_deref()))
        {
            return Err("update_suche");
        }
        if self.update_freigabe(&z) != crate::update_angebot::Freigabe::Erteilt {
            return Err("update_freigabe_fehlt");
        }
        if z.update_wartet_auf_ruhe() || z.programmstand_wird_gesichert {
            return Err("update_belegt");
        }
        if !self.handelsauftraege_abgeschlossen() {
            return Err("update_echt_offen");
        }
        let nr = z.naechste_nr;
        einreihen(
            &mut z,
            Art::Update,
            Anlass::Hand,
            Some(vec![sha.to_owned()]),
        )
        .map_err(|_| "update_belegt")?;
        Ok(nr)
    }

    /// Speichert und aktiviert einen neuen Zeitplan. Einschalten (aus wird an) geht nur, wenn
    /// `Zustand::einschalten_erlaubt`; Ausschalten und Aendern eines laufenden Zeitplans immer.
    ///
    /// # Errors
    /// Einschalten nicht erlaubt, oder die Datei laesst sich nicht schreiben; dann gilt der alte
    /// weiter.
    pub fn setze_zeitplan(&self, plan: Zeitplan) -> Result<(), ZeitplanAbgelehnt> {
        self.aendere_zeitplan(|_| Ok(plan))
    }

    pub(crate) fn aendere_zeitplan(
        &self,
        aenderung: impl FnOnce(Zeitplan) -> Result<Zeitplan, ZeitplanAbgelehnt>,
    ) -> Result<(), ZeitplanAbgelehnt> {
        let mut z = self.sperre();
        let plan = aenderung(z.zeitplan)?;
        // Die mitgegebene Frist bleibt bis zum Abschluss gültig. Ausschalten
        // ist jederzeit möglich, Einschalten oder Vorziehen erst danach.
        if plan.an
            && plan != z.zeitplan
            && z.laufend
                .as_ref()
                .is_some_and(|a| a.art == Art::Update && a.anlass == Anlass::Hintergrund)
        {
            return Err(ZeitplanAbgelehnt::UpdateLaeuft);
        }
        if plan.vorbereitung.aktiv()
            && plan.vorbereitung != z.zeitplan.vorbereitung
            && self.update_offen()
        {
            return Err(ZeitplanAbgelehnt::UpdateOffen);
        }
        if plan.an && !z.zeitplan.an {
            z.einschalten_erlaubt()?;
        }
        schreibe_ganz(&zeitplan_pfad(&self.wurzel), &plan.als_text())
            .map_err(ZeitplanAbgelehnt::Datei)?;
        if !plan.an {
            z.warteschlange
                .retain(|a| !matches!(a.anlass, Anlass::Zeitplan | Anlass::Dienststart));
        }
        z.zeitplan = plan;
        z.zeitplan_fehler = None;
        Ok(())
    }

    /// Hintergrundsuche und Installation einer passenden, freigegebenen Version.
    #[must_use]
    pub fn mit_automatischer_updatesuche(mut self) -> Self {
        self.zustand
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .updateautomatik = Automatik::Suchen;
        self
    }

    fn updatesuche_einreihen(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        const ABSTAND_SEKUNDEN: i64 = 10 * 60;
        if z.updateautomatik == Automatik::Aus
            || z.lage.is_none()
            || z.update_wartet_auf_ruhe()
            || z.neustart
            || z.programmstand_wird_gesichert
            || z.verlauf_fehler.is_some()
            || z.verlauf_vermerkfehler.is_some()
        {
            return;
        }
        let faellig = z
            .letzte_updatesuche
            .and_then(|letzte| jetzt.sekunden_seit(letzte))
            .is_none_or(|sekunden| sekunden >= ABSTAND_SEKUNDEN);
        if !faellig && z.updateautomatik != Automatik::Bereit {
            return;
        }
        // Der Arbeiter hält die Werkbank. Keine andere Sperre abwarten.
        // Insbesondere nicht zwischen Modellstart und Auftragsbeginn treten.
        if !self.lokale_ki.try_lock().is_ok_and(|a| !a.aktiv())
            || self.neuro_lauf.try_lock().is_err()
            || crate::desktopdialog::leerlauf(self).is_none()
            || self.papierdialog.try_lock().is_err()
            || !self.update_dialog.try_lock().is_ok_and(|mut dialog| {
                dialog
                    .as_mut()
                    .is_none_or(|(_, kind)| matches!(kind.try_wait(), Ok(Some(_))))
            })
        {
            return;
        }
        if faellig {
            let _ = einreihen(z, Art::UpdatePruefen, Anlass::Hintergrund, None);
            return;
        }
        // Nur die automatische Installation sperren. Während des Handels
        // weiter suchen, ohne das Angebot als Installationsversuch zu zählen.
        if z.automatik_fehler().is_some() {
            return;
        }
        let Some(angebot) = z
            .update_angebot()
            .filter(|a| Some(&a.alt) == self.version.as_ref())
        else {
            return;
        };
        if self.update_freigabe(z) == Freigabe::Erteilt {
            let mut argumente = vec![angebot.neu.clone()];
            if z.zeitplan.an {
                let Some(frist) = self.installationsfrist(z, jetzt) else {
                    return;
                };
                argumente.extend(["--vor".into(), frist.sekunden().to_string()]);
            }
            // Zwischen zwei Wiederanläufen kann die Werkbank bereits wieder
            // frei sein, obwohl der Brokerauftrag noch nicht abgeschlossen ist.
            // Nur unmittelbar vor dem Einspielen lesen. Bei Unklarheit erst
            // nach der nächsten Suche erneut prüfen, nicht bei jedem Schritt.
            if !self.handelsauftraege_abgeschlossen() {
                z.updateautomatik = Automatik::HandelsauftragOffen;
                return;
            }
            let _ = einreihen(z, Art::Update, Anlass::Hintergrund, Some(argumente));
        }
    }

    fn handelsauftraege_abgeschlossen(&self) -> bool {
        use depot_journal::bereich::{Bereich, Echt};
        match Bereich::<Echt>::laden(&self.wurzel.join("daten")) {
            Ok(None) => true,
            Ok(Some(bereich)) => depot_journal::echtversand::offene_absichten(&bereich)
                .is_ok_and(|offen| offen.is_empty()),
            Err(_) => false,
        }
    }

    fn installationsfrist(&self, z: &Zustand, jetzt: Zeitpunkt) -> Option<Zeitpunkt> {
        let abgleich = crate::ibkr_abgleich::abgleichszeiten(self, jetzt.frankfurt_tag()?).ok()?;
        crate::zeitplan::installationsfrist(&z.zeitplan, &z.boersen, jetzt, &abgleich)
    }

    fn update_start_vermerken(
        &self,
        z: &mut Zustand,
        a: &WartenderAuftrag,
        jetzt: Zeitpunkt,
    ) -> Option<()> {
        if a.art == Art::UpdatePruefen {
            z.letzte_updatesuche = Some(jetzt);
            if z.updateautomatik != Automatik::Aus {
                z.updateautomatik = Automatik::Suchen;
            }
        }
        if a.art == Art::Update && z.updateautomatik != Automatik::Aus {
            let sha = a.zusatzargumente.as_ref().and_then(|args| args.first());
            z.updateautomatik = sha.map_or(Automatik::Unklar, |neu| {
                Automatik::merke_versuch(&self.wurzel, neu)
            });
            if a.anlass == Anlass::Hintergrund && z.updateautomatik != Automatik::Versucht {
                z.update_meldung = Some((
                    true,
                    "Automatisches Update nicht gestartet. Der Installationsversuch konnte nicht gespeichert werden.".into(),
                ));
                return None;
            }
        }
        Some(())
    }

    fn update_angebot_erneuern(&self, z: &mut Zustand, a: &Auftrag) {
        if !matches!(a.art, Art::Update | Art::UpdatePruefen) {
            return;
        }
        if a.art == Art::Update && a.erfolg == Some(true) {
            z.update_angebot = None;
            return;
        }
        if a.update_pause == Some(UpdatePause::Vertagt)
            && a.anlass == Anlass::Hintergrund
            && z.updateautomatik == Automatik::Versucht
            && let Some(angebot) = z.update_angebot()
        {
            z.updateautomatik = Automatik::vertagen(&self.wurzel, &angebot.neu);
        }
        z.update_angebot = crate::update_angebot::Angebot::laden(&self.wurzel);
        if z.updateautomatik != Automatik::Aus
            && a.art == Art::UpdatePruefen
            && a.anlass == Anlass::Hintergrund
            && a.erfolg == Some(true)
            && let Some(angebot) = z
                .update_angebot()
                .filter(|a| Some(&a.alt) == self.version.as_ref())
        {
            z.updateautomatik = Automatik::nach_suche(&self.wurzel, &angebot.neu);
        }
    }

    /// Ein Schritt des Arbeiters: Zeitplan pruefen, dann den naechsten Auftrag starten, sonst das
    /// Lagebild auffrischen. Gibt einen gestarteten Prozess zurueck; `verfolge` liest ihn aus.
    /// Nur der eine Arbeiter ruft `schritt`: So startet kein Auftrag, waehrend das Lagebild liest.
    pub fn schritt(&self, jetzt: Zeitpunkt) -> Option<(u64, Laufprozess)> {
        self.schritt_mit_startstatus(jetzt, true)
    }

    /// Die optionale Modellvorbereitung kann noch bauen und aufräumen.
    /// Bis zu ihrem Ende laufen die Fachaufträge ohne automatische Updates.
    pub fn schritt_mit_startstatus(
        &self,
        jetzt: Zeitpunkt,
        vorbereitet: bool,
    ) -> Option<(u64, Laufprozess)> {
        let mut z = self.sperre();
        z.update_beobachtung
            .frei(self.update_offen())
            .then_some(())?;
        self.resttakt(&mut z, jetzt);
        self.vermerke_ausgelassen(&mut z, jetzt);
        let schutz = self.zeitplaene_pruefen(&mut z, jetzt, vorbereitet);
        if z.neuro_abschnitt == Some(NeuroAbschnitt::Journal) {
            return None;
        }
        if let Some(wartend) = schutz.or_else(|| z.naechster_auftrag(&self.wurzel, jetzt)) {
            if !self.start_erlaubt(&z, wartend.art, wartend.anlass, jetzt) {
                return None;
            }
            self.update_start_vermerken(&mut z, &wartend, jetzt)?;
            let WartenderAuftrag {
                _schutz,
                art,
                anlass,
                zusatzargumente,
                gemini_vorrang,
                update_nr,
            } = wartend;
            let nr = update_nr.unwrap_or_else(|| z.vergib_nr());
            let mut auftrag = Auftrag {
                nr,
                kennung: format!("{}-{nr}", jetzt.sekunden()),
                art,
                anlass,
                start: jetzt,
                ende: None,
                erfolg: None,
                protokoll: Vec::new(),
                hinweis: None,
                frueher: Frueher::Nein,
                update_pause: None,
                kursbeleg: None,
            };
            // Erst dauerhaft vermerken, dann starten (Maus zu #32): Ein Lauf, der nicht im
            // Verlauf steht, startet nicht, und die Oberflaeche zeigt den Grund.
            if let Err(e) =
                crate::verlauf::vermerke(&self.wurzel, &crate::verlauf::start_zeile(&auftrag))
            {
                auftrag
                    .protokoll
                    .push(format!("Nicht gestartet: Verlauf nicht schreibbar ({e})."));
                auftrag.ende = Some(jetzt);
                auftrag.erfolg = Some(false);
                z.verlauf_fehler = Some(format!(
                    "Verlauf nicht schreibbar ({e}). Aufträge starten erst wieder, wenn \
                     daten/dienst_verlauf.txt geschrieben werden kann."
                ));
                ablegen(&mut z, auftrag);
                return None;
            }
            self.protokoll_beginnen(&mut z, &auftrag);
            if anlass == Anlass::Zeitplan
                && matches!(art, Art::Termine | Art::KurseVon(_) | Art::Papier)
                && let Err(e) = self.zeitplan_start_vermerken(&mut z, art, jetzt)
            {
                auftrag.protokoll.push(format!("Nicht gestartet: {e}"));
                auftrag.ende = Some(jetzt);
                auftrag.erfolg = Some(false);
                self.protokoll_beenden(&mut z, &mut auftrag);
                ende_vermerken(&self.wurzel, &mut z, &auftrag);
                ablegen(&mut z, auftrag);
                return None;
            }
            match self.starte_auftrag(
                art,
                zusatzargumente.as_deref().unwrap_or_default(),
                &auftrag.kennung,
                gemini_vorrang,
                anlass,
            ) {
                Ok(kind) => {
                    z.laufbeginn(auftrag);
                    return Some((nr, kind));
                }
                Err(e) => {
                    self.startfehler_vermerken(&mut z, auftrag, jetzt, &e);
                }
            }
            return None;
        }
        let noetig = z.laufend.is_none() && {
            let frisch = z.lage.as_ref().is_some_and(|l| {
                jetzt
                    .sekunden_seit(l.stand)
                    .is_some_and(|s| s < LAGE_SEKUNDEN)
            });
            !frisch || z.lage_veraltet
        };
        drop(z);
        if noetig {
            // Ohne Sperre rechnen: Die Oberflaeche bleibt bedienbar. Ein Auftrag startet nur hier
            // im Arbeiter, also nicht, solange das Lagebild das Journal liest.
            self.lagebild_erneuern(jetzt);
            self.hinweise_pruefen(jetzt);
        }
        None
    }

    pub(crate) fn neuro_starten(
        &self,
        datei: &Path,
        wer: BeraterId,
        abrechnen: bool,
    ) -> std::io::Result<Option<Laufprozess>> {
        let mut z = self.sperre();
        if self.update_offen() || z.neustart || z.update_wartet_auf_ruhe() {
            return Ok(None);
        }
        let art = if abrechnen {
            Art::NeuroAbrechnung
        } else {
            Art::NeuroFrage
        };
        let (ausgabe, schreiber) = pipe()?;
        let kind = (self.starter)(art, &self.wurzel)
            .arg(datei)
            .stdin(Stdio::null())
            .stdout(schreiber.try_clone()?)
            .stderr(schreiber)
            .spawn()?;
        z.neuro_abschnitt = Some(NeuroAbschnitt::Journal);
        z.neuro_wer = (!abrechnen).then_some(wer);
        Ok(Some(Laufprozess {
            kind,
            ausgabe,
            kurskanal: None,
        }))
    }

    pub(crate) fn neuro_wartet(&self) -> Option<BeraterId> {
        self.sperre().neuro_wartet()
    }

    pub(crate) fn neuro_verfolgen(
        &self,
        lauf: Laufprozess,
        abbrechfrist: std::time::Duration,
    ) -> (Option<i32>, bool) {
        let Laufprozess {
            mut kind, ausgabe, ..
        } = lauf;
        let ergebnis = std::thread::scope(|faden| {
            let (sender, signal) = std::sync::mpsc::sync_channel(1);
            faden.spawn(move || {
                crate::protokoll::zeilen(BufReader::new(ausgabe), |zeile| {
                    if zeile == "NeuroSchlopf: Reservierung abgeschlossen" {
                        let _ = sender.try_send(());
                    }
                });
            });
            let reserviert = match signal.recv_timeout(abbrechfrist) {
                Ok(()) => {
                    let mut z = self.sperre();
                    z.neuro_abschnitt = Some(NeuroAbschnitt::Extern);
                    if let (Some(wer), Some(zeit)) = (z.neuro_wer, crate::jetzt()) {
                        z.letzter_einsatz.insert(wer, zeit);
                    }
                    true
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    let _ = kind.kill();
                    false
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => false,
            };
            (
                kind.wait().ok().and_then(|status| status.code()),
                reserviert,
            )
        });
        let mut z = self.sperre();
        z.neuro_abschnitt = None;
        z.neuro_wer = None;
        z.lage_veraltet = true;
        ergebnis
    }

    /// Auch ein externer Schreiber kann das Journal zwischen zwei Lagebildern
    /// ändern. Vor der Dienstsperre nur den Vermerk prüfen, nie den Lesecache.
    pub(crate) fn depot_version(&self) -> Option<u64> {
        let quelle = Depotquelle::lesen(&self.wurzel)?;
        let z = self.sperre();
        if z.lage_veraltet || z.laufend.is_some() || z.depotquelle.as_ref() != Some(&quelle) {
            return None;
        }
        z.lage.as_ref().map(|lage| lage.depot_version)
    }

    fn lagebild_erneuern(&self, jetzt: Zeitpunkt) {
        let vorher = Depotquelle::lesen(&self.wurzel);
        let bild = (self.lagerechner)(&self.wurzel, jetzt);
        // Die Depotseite zeigt auch Orders außerhalb der 20 jüngsten im Lagebild.
        // Bei einer Buchung während der Rechnung erst den nächsten Stand bestätigen.
        let quelle = vorher.filter(|q| {
            (*q == Depotquelle::OhneJournal || bild.depot.is_some())
                && Depotquelle::lesen(&self.wurzel).as_ref() == Some(q)
        });
        let mut z = self.sperre();
        if let Some(tag) = jetzt.frankfurt_tag() {
            z.letztes_ki_budget.extend(
                bild.budget
                    .iter()
                    .map(|budget| (budget.berater, (tag, budget.status.clone()))),
            );
        }
        // Kursalter und Rückblick können auch ohne Buchung wechseln.
        let zeitraum = |zeit: Zeitpunkt| {
            zeit.frankfurt_tag()
                .map(|tag| (tag, crate::analyse::letzter_boersenschluss(zeit, tag)))
        };
        let depot_version = z.lage.as_ref().map_or(1, |alt| {
            if z.depotquelle == quelle
                && alt.bild.depot == bild.depot
                && zeitraum(alt.stand) == zeitraum(jetzt)
            {
                alt.depot_version
            } else {
                alt.depot_version.saturating_add(1)
            }
        });
        z.depotquelle = quelle;
        z.lage = Some(Lage {
            stand: jetzt,
            depot_version,
            bild,
        });
        z.lage_veraltet = false;
    }

    fn startfehler_vermerken(
        &self,
        z: &mut Zustand,
        mut auftrag: Auftrag,
        jetzt: Zeitpunkt,
        fehler: &std::io::Error,
    ) {
        if auftrag.art == Art::IbkrEchtWiederanlauf {
            z.restschutz.startfehler(jetzt);
        }
        auftrag
            .protokoll
            .push(format!("Start fehlgeschlagen: {fehler}"));
        auftrag.ende = Some(jetzt);
        auftrag.erfolg = Some(false);
        self.kursausgang_vermerken(
            z,
            &mut auftrag,
            AbrufAusgang::Fehler,
            depot_kern::kursbefund::Befund::Start,
        );
        self.protokoll_beenden(z, &mut auftrag);
        ende_vermerken(&self.wurzel, z, &auftrag);
        ablegen(z, auftrag);
    }

    fn starte_auftrag(
        &self,
        art: Art,
        zusatzargumente: &[String],
        kennung: &str,
        gemini_vorrang: bool,
        anlass: Anlass,
    ) -> std::io::Result<Laufprozess> {
        if art == Art::Update
            && zusatzargumente
                .first()
                .is_none_or(|sha| !crate::rueckfall::ist_commit(sha))
        {
            return Err(std::io::Error::other(
                "Kein bestätigter Commit. Bitte suche erneut nach einem Update.",
            ));
        }
        let (ausgabe, schreiber) = pipe()?;
        let mut befehl = (self.starter)(art, &self.wurzel);
        if art.argumente().first() == Some(&"ibkr") {
            const NAME: &str = "IBAPI_TIMEZONE_ALIASES";
            let vorgabe = std::env::var_os(NAME).unwrap_or_default();
            if let Some(text) = vorgabe.to_str() {
                befehl.env(NAME, gateway_zeitzonen(text));
            }
        }
        if art == Art::IbkrKursprobe {
            kursprobe_umgebung(&mut befehl)?;
        }
        if anlass == Anlass::Hintergrund {
            befehl.envs([
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GCM_INTERACTIVE", "Never"),
                ("GIT_HTTP_LOW_SPEED_LIMIT", "1"),
                ("GIT_HTTP_LOW_SPEED_TIME", "15"),
            ]);
        }
        let kurskanal = (art == Art::Papier)
            .then(depot_journal::schutzkurs::kanal)
            .transpose()?;
        if let Some(token) = &kurskanal {
            befehl.env(depot_journal::schutzkurs::KANAL, token);
        }
        let kind = befehl
            .args(zusatzargumente)
            .args(
                (matches!(art, Art::Sicherung | Art::Papier) && anlass == Anlass::Zeitplan)
                    .then_some("--auto"),
            )
            .args(gemini_vorrang.then_some("papiertag"))
            .env(depot_lage::gespraeche::LAUF_ENV, kennung)
            .stdin(if kurskanal.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(schreiber.try_clone()?)
            .stderr(schreiber)
            .spawn()?;
        Ok(Laufprozess {
            kind,
            ausgabe,
            kurskanal,
        })
    }

    fn vermerke_ausgelassen(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        let Some((tag, h, m, ..)) = ortszeit(jetzt) else {
            return;
        };
        if !z.zeitplan.an
            || !z.zeitplan.papier_danach
            || z.erledigt_fehler.is_some()
            || z.erledigt.papier == Some(tag)
            || !crate::zeitplan::morgen_abgelaufen(&z.zeitplan, tag, (h, m), &z.boersen)
            || z.laufend.iter().chain(z.verlauf.iter()).any(|a| {
                matches!(a.art, Art::Papier | Art::PapierAusgelassen)
                    && ortszeit(a.start).is_some_and(|(d, ..)| d == tag)
            })
        {
            return;
        }
        let nr = z.naechste_nr;
        let a = Auftrag {
            nr,
            kennung: format!("{}-{nr}", jetzt.sekunden()),
            art: Art::PapierAusgelassen,
            anlass: Anlass::Zeitplan,
            start: jetzt,
            ende: Some(jetzt),
            erfolg: Some(false),
            protokoll: Vec::new(),
            hinweis: None,
            frueher: Frueher::Nein,
            update_pause: None,
            kursbeleg: None,
        };
        if let Err(e) = crate::verlauf::vermerke(&self.wurzel, &crate::verlauf::ende_zeile(&a)) {
            z.verlauf_vermerkfehler = Some(format!("Ausgelassenen Papiertag nicht vermerkt: {e}"));
            return;
        }
        z.naechste_nr = nr.saturating_add(1);
        ablegen(z, a);
        z.lage_veraltet = true;
        // Der Verlauf schützt auch dann vor Wiederholungen, wenn diese zweite Datei ausfällt.
        let _ = self.zeitplan_start_vermerken(z, Art::Papier, jetzt);
    }

    fn ibkr_zeitplan_pruefen(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        if !z.zeitplan.an
            || z.automatik_fehler().is_some()
            || z.verlauf_vermerkfehler.is_some()
            || z.laufend.is_some()
            || !z.warteschlange.is_empty()
            || z.neustart
        {
            return;
        }
        let abend = crate::ibkr_abgleich::zum_zeitplan_faellig(self, jetzt);
        if let Some((abdruck, abruf)) = crate::ibkr_abgleich::dienststart_noetig(self) {
            let vorher = z
                .abgleich_wiederanlauf
                .as_ref()
                .filter(|lauf| lauf.abdruck == abdruck);
            let angemeldet = vorher.is_some_and(|lauf| {
                lauf.gateway_fehlt && abruf.is_some() && abruf > lauf.abruf_vorher
            });
            if (vorher.is_none() || angemeldet || abend)
                && einreihen(
                    z,
                    Art::IbkrAbgleich,
                    Anlass::Dienststart,
                    Some(vec!["dienststart".into(), abdruck.clone()]),
                )
                .is_ok()
            {
                z.abgleich_wiederanlauf = Some(AbgleichWiederanlauf {
                    abdruck,
                    abruf_vorher: abruf,
                    gateway_fehlt: false,
                });
            }
        } else if abend {
            let _ = einreihen(z, Art::IbkrAbgleich, Anlass::Zeitplan, None);
        }
        if z.warteschlange.is_empty()
            && z.verlauf
                .iter()
                .find(|a| a.art == Art::IbkrPapierproben)
                .is_none_or(|a| {
                    a.ende
                        .and_then(|e| jetzt.sekunden_seit(e))
                        .is_some_and(|s| s >= 1200)
                })
            && crate::ibkr_abgleich::papierprobe_faellig(self, jetzt).is_some()
        {
            let _ = einreihen(z, Art::IbkrPapierproben, Anlass::Zeitplan, None);
        }
    }

    fn echt_leseplan(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        if !z.zeitplan.an
            || z.automatik_fehler().is_some()
            || z.verlauf_vermerkfehler.is_some()
            || z.neustart
            || z.laufend.is_some()
            || !z.warteschlange.is_empty()
        {
            return;
        }
        if !echtabgleich_faellig(z.echt_lesefenster, jetzt) {
            return;
        }
        let start = z.echt_lesefenster.is_none();
        z.echt_lesefenster = Some(jetzt);
        if self.echt_lesen_erlaubt() {
            let anlass = if start {
                Anlass::Dienststart
            } else {
                Anlass::Zeitplan
            };
            let _ = einreihen(z, Art::IbkrEchtAbgleich, anlass, None);
        }
    }

    fn start_erlaubt(&self, z: &Zustand, art: Art, anlass: Anlass, jetzt: Zeitpunkt) -> bool {
        if anlass == Anlass::Zeitplan && !zeitplan_auftrag_erlaubt(&self.wurzel, z, art, jetzt) {
            return false;
        }
        if matches!(art, Art::IbkrEchthandel | Art::IbkrEchtWiederanlauf) {
            return anlass == Anlass::Zeitplan
                && z.automatik_fehler().is_none()
                && self.handelsart(jetzt) == Some(art);
        }
        if art == Art::IbkrPapierproben {
            return anlass == Anlass::Zeitplan
                && z.automatik_fehler().is_none()
                && crate::ibkr_abgleich::papierprobe_faellig(self, jetzt).is_some();
        }
        if art == Art::IbkrEchtAbgleich && matches!(anlass, Anlass::Dienststart | Anlass::Zeitplan)
        {
            return z.zeitplan.an && z.automatik_fehler().is_none() && self.echt_lesen_erlaubt();
        }
        true
    }

    fn handelsart(&self, jetzt: Zeitpunkt) -> Option<Art> {
        use depot_journal::{
            bereich::{Bereich, Echt},
            echtversand::offene_absichten,
        };
        let b = Bereich::<Echt>::laden(&self.wurzel.join("daten")).ok()??;
        if !b.leseautomatik().ok()? {
            return None;
        }
        if !offene_absichten(&b).ok()?.is_empty() {
            return Some(Art::IbkrEchtWiederanlauf);
        }
        let (tag, h, m, ..) = jetzt.in_frankfurt()?;
        if !Boerse::Xetra.handelstag(tag)
            || (h, m) < (9, 20)
            || Boerse::Xetra.schluss(tag)?.sekunden_seit(jetzt)? < 600
        {
            return None;
        }
        crate::hello::handelsbereit(self, jetzt).then_some(Art::IbkrEchthandel)
    }

    fn handelsplan(&self, z: &mut Zustand, jetzt: Zeitpunkt) -> Option<WartenderAuftrag> {
        if z.restschutz.warten(jetzt) {
            return None;
        }
        Self::plane_handelsblick(z, jetzt, || self.handelsart(jetzt))
    }

    fn plane_handelsblick(
        z: &mut Zustand,
        jetzt: Zeitpunkt,
        art: impl FnOnce() -> Option<Art>,
    ) -> Option<WartenderAuftrag> {
        if !z.zeitplan.an
            || z.neustart
            || z.laufend.is_some()
            || z.neuro_abschnitt == Some(NeuroAbschnitt::Journal)
            || z.programmstand_wird_gesichert
            || z.warteschlange
                .iter()
                .any(|a| matches!(a.art, Art::Update | Art::IbkrEchtWiederanlauf))
            || z.automatik_fehler().is_some()
            || z.verlauf_vermerkfehler.is_some()
            || z.letzter_handelsblick
                .and_then(|t| jetzt.sekunden_seit(t))
                .is_some_and(|s| s < 60)
        {
            return None;
        }
        z.letzter_handelsblick = Some(jetzt);
        let art = art()?;
        if art == Art::IbkrEchtWiederanlauf {
            // Der freie Arbeiter übernimmt den Schutzlauf direkt. Selbst
            // bei vier Wartenden bleibt die ganze Schlange unverändert.
            // start_erlaubt prüft die aktuelle Berechtigung vor dem Start.
            return Some(WartenderAuftrag {
                _schutz: None,
                update_nr: None,
                art,
                anlass: Anlass::Zeitplan,
                zusatzargumente: None,
                gemini_vorrang: false,
            });
        }
        if !z.warteschlange.is_empty() {
            z.letzter_handelsblick = None;
            return None;
        }
        if art == Art::IbkrEchthandel
            && z.verlauf
                .iter()
                .find(|a| a.art == art)
                .and_then(|a| a.ende)
                .and_then(|ende| jetzt.sekunden_seit(ende))
                .is_some_and(|s| s < 900)
        {
            return None;
        }
        let _ = einreihen(z, art, Anlass::Zeitplan, None);
        None
    }

    fn echt_lesen_erlaubt(&self) -> bool {
        use depot_journal::bereich::{Bereich, Echt};
        let Ok(Some(b)) = Bereich::<Echt>::laden(&self.wurzel.join("daten")) else {
            return false;
        };
        b.leseautomatik() == Ok(true)
    }

    fn zeitplaene_pruefen(
        &self,
        z: &mut Zustand,
        jetzt: Zeitpunkt,
        vorbereitet: bool,
    ) -> Option<WartenderAuftrag> {
        self.zeitplan_pruefen(z, jetzt);
        self.ibkr_zeitplan_pruefen(z, jetzt);
        self.echt_leseplan(z, jetzt);
        if let Some(schutz) = self.handelsplan(z, jetzt) {
            return Some(schutz);
        }
        self.gemini_wiederholung_einreihen(z, jetzt);
        if vorbereitet {
            self.updatesuche_einreihen(z, jetzt);
        }
        None
    }

    fn gemini_wiederholung_einreihen(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        let daten = self.wurzel.join("daten");
        if !z.zeitplan.an || !depot_lage::gespraeche::gemini_aktiv(&daten) {
            return;
        }
        let Some(w) = jetzt
            .frankfurt_tag()
            .and_then(|tag| depot_lage::gespraeche::gemini_wiederholung(&daten, tag))
        else {
            return;
        };
        if jetzt >= w.faellig
            && !z
                .verlauf
                .iter()
                .any(|a| a.art == Art::Gemini && a.start >= w.faellig)
        {
            let _ = einreihen(z, Art::Gemini, Anlass::Zeitplan, None);
        }
    }

    fn zeitplan_pruefen(&self, z: &mut Zustand, jetzt: Zeitpunkt) {
        if z.neustart || z.erledigt_fehler.is_some() {
            return;
        }
        let Some((tag, h, m, _, _)) = ortszeit(jetzt) else {
            return;
        };
        if z.laufend.is_none()
            && z.warteschlange.is_empty()
            && !crate::sicherung::ziel(&self.wurzel).is_empty()
            && !z.verlauf.iter().any(|a| {
                a.art == Art::Sicherung
                    && a.anlass == Anlass::Zeitplan
                    && a.start.in_frankfurt().is_some_and(|(d, ..)| d == tag)
            })
            && {
                let stand = crate::sicherung::lies(&self.wurzel);
                stand.auto_faellig(
                    jetzt,
                    crate::sicherung::nachholen(&self.wurzel, &stand, jetzt),
                )
            }
        {
            let _ = einreihen(z, Art::Sicherung, Anlass::Zeitplan, None);
            return;
        }
        if tag.wochentag() == Some(6)
            && h >= 23
            && z.zeitplan.an
            && z.laufend.is_none()
            && z.warteschlange.is_empty()
            && z.verlauf_fehler.is_none()
            && z.verlauf_vermerkfehler.is_none()
            && !z
                .verlauf
                .iter()
                .any(|a| a.art == Art::Wochenrueckschau && a.start.frankfurt_tag() == Some(tag))
        {
            let _ = einreihen(z, Art::Wochenrueckschau, Anlass::Zeitplan, None);
            return;
        }
        if gemini_vorlauf_offen(z, tag, (h, m))
            && z.erledigt.termine == Some(tag)
            && z.laufend.is_none()
            // Der zweite Abruf kann bereits während des ersten in die Warteschlange gelangen.
            && z.warteschlange.iter().all(|a| a.anlass == Anlass::Zeitplan && matches!(a.art, Art::KurseVon(_)))
            && depot_lage::gespraeche::gemini_aktiv(&self.wurzel.join("daten"))
            && einreihen(z, Art::Gemini, Anlass::Zeitplan, None).is_ok()
            && let Some(a) = z.warteschlange.back_mut()
        {
            a.gemini_vorrang = true;
        }
        let Some(art) = zeitplan_faellig(z, tag, (h, m)) else {
            if z.laufend.is_none()
                && z.warteschlange.is_empty()
                && vorbereitung_faellig(&self.wurzel, z, jetzt)
            {
                let _ = einreihen(z, Art::Vorbereiten, Anlass::Zeitplan, None);
                return;
            }
            // Auch am Wochenende Weltgeschehen lesen, aber nur bei bewusst eingeschaltetem
            // Zeitplan. Keine Kurse, keine KI, kein Papiertag durch diesen Auftrag.
            if z.zeitplan.an
                && z.zeitplan.nachrichten_an
                && z.laufend.is_none()
                && z.warteschlange.is_empty()
                && z.verlauf_fehler.is_none()
                && z.verlauf_vermerkfehler.is_none()
                && z.zeitplan_fehler.is_none()
                && (8..23).contains(&h)
                && z.verlauf
                    .iter()
                    .filter(|a| a.art == Art::Nachrichten)
                    // Die Sperre je Feed beginnt erst beim Netzversuch, nach dem
                    // Auftragsstart. Ab Laufende sind alle drei Fristen abgedeckt.
                    .all(|a| {
                        jetzt
                            .sekunden_seit(a.ende.unwrap_or(a.start).max(a.start))
                            .is_some_and(|s| s >= 5_400)
                    })
            {
                let _ = einreihen(z, Art::Nachrichten, Anlass::Zeitplan, None);
            }
            return;
        };
        let _ = einreihen(z, art, Anlass::Zeitplan, None);
    }

    fn schutzkurs(&self, isin: &str) -> Option<Vec<u8>> {
        let mut cmd = (self.starter)(Art::IbkrKursprobe, &self.wurzel);
        kursprobe_umgebung(&mut cmd).ok()?;
        let kind = cmd
            .args(["--schutz", isin])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        depot_journal::schutzkurs::ergebnis(kind)
    }

    fn auftragsausgabe(
        &self,
        nr: u64,
        ausgabe: PipeReader,
        mut kanal: Option<(String, std::process::ChildStdin)>,
        uhr: fn() -> Option<Zeitpunkt>,
    ) -> Option<Result<(), &'static str>> {
        let art = self
            .sperre()
            .laufend
            .as_ref()
            .filter(|a| a.nr == nr)
            .map(|a| a.art);
        let leser = BufReader::new(ausgabe);
        if art == Some(Art::IbkrHistorienprobe) {
            crate::protokoll::zeilen(leser, |t| {
                if let Some(zeile) = crate::ibkr_papier::historie::meldung(&t) {
                    self.protokolliere(nr, &zeile, uhr());
                }
            });
            return None;
        }
        if art == Some(Art::IbkrKursprobe) {
            return crate::ibkr_papier::kursprobe_antwort(leser);
        }
        crate::protokoll::zeilen(leser, |t| {
            if let Some((token, eingabe)) = &mut kanal {
                match depot_journal::schutzkurs::beantworte(&t, token, eingabe, |isin| {
                    self.schutzkurs(isin)
                }) {
                    Ok(true) => return,
                    Err(_) => {
                        kanal = None;
                        self.protokolliere(nr, "Schutzkurs konnte nicht übergeben werden.", uhr());
                        return;
                    }
                    Ok(false) => {}
                }
            }
            self.protokolliere(nr, &t, uhr());
        });
        None
    }

    /// Liest Ausgabe und Ende eines gestarteten Auftrags ins Protokoll. Blockiert bis zum Ende.
    pub fn verfolge(self: &Arc<Self>, nr: u64, lauf: Laufprozess, uhr: fn() -> Option<Zeitpunkt>) {
        let Laufprozess {
            mut kind,
            ausgabe,
            kurskanal,
        } = lauf;
        let kanal = kurskanal.zip(kind.stdin.take());
        let kursprobe_antwort = self.auftragsausgabe(nr, ausgabe, kanal, uhr);
        let code = kind.wait().ok().and_then(|s| s.code());
        let gateway_meldung = crate::ib_gateway_start::prozessabschluss(self, nr, code, uhr);
        let mut z = self.sperre();
        let platz = if z.gemini_laufend.as_ref().is_some_and(|a| a.nr == nr) {
            &mut z.gemini_laufend
        } else {
            &mut z.laufend
        };
        if platz.as_ref().is_none_or(|a| a.nr != nr) {
            return;
        }
        let Some(mut a) = platz.take() else {
            return;
        };
        if a.art != Art::Gemini {
            z.berater_warten.clear();
        }
        z.abgleich_wiederanlauf_beendet(&mut a, code);
        if gateway_meldung.is_err() {
            a.protokoll.push("Der Gateway-Status oder die zugehörige Handy-Nachricht konnte nicht gespeichert werden.".into());
        }
        let (befund, ausgang) = a.prozessausgang(code);
        let mut erfolg = ausgang == AbrufAusgang::Ok;
        if a.art == Art::IbkrKursprobe {
            erfolg &= kursprobe_antwort == Some(Ok(()));
            a.hinweis = kursprobe_antwort.and_then(Result::err).map(str::to_owned);
        }
        a.ende = uhr();
        a.erfolg = Some(erfolg);
        if a.art == Art::Update {
            a.update_pause = UpdatePause::aus_exitcode(code);
        }
        let ende = a.ende;
        z.handelsende(&a, erfolg);
        if a.art == Art::IbkrPapierproben && erfolg && z.zeitplan.an {
            let _ = einreihen(&mut z, Art::IbkrAbgleich, Anlass::Zeitplan, None);
        }
        let nachrichten_lauf = (erfolg && a.art == Art::Nachrichten).then_some(a.anlass);
        self.kursausgang_vermerken(&mut z, &mut a, ausgang, befund);
        let eingespielt =
            erfolg && a.art == Art::Update && crate::rueckfall::offen_pfad(&self.wurzel).exists();
        if eingespielt && let Ok(Some(o)) = crate::rueckfall::offen(&self.wurzel) {
            match crate::aktualisierung::vermerke(
                &self.wurzel,
                &o,
                crate::aktualisierung::Phase::Probe,
                "Einspielen beendet; Bestätigung des neuen Dienstes steht aus.",
                Some(&a.kennung),
            ) {
                Ok(e) => {
                    z.update_ergebnisse.retain(|alt| alt.neu != e.neu);
                    z.update_ergebnisse.push(e);
                }
                Err(e) => z.verlauf_hinweis = Some(e),
            }
        }
        if a.art == Art::Update && !eingespielt {
            z.update_meldung = if a.update_pause.is_some() {
                None
            } else if erfolg {
                Some((
                    false,
                    "Keine neue Version eingespielt. Dein bisheriger Stand läuft weiter.".into(),
                ))
            } else {
                Some((
                    true,
                    "Update fehlgeschlagen. Dein bisheriger Stand läuft weiter. Details stehen im Protokoll.".into(),
                ))
            };
        }
        self.update_angebot_erneuern(&mut z, &a);
        self.protokoll_beenden(&mut z, &mut a);
        ende_vermerken(&self.wurzel, &mut z, &a);
        ablegen(&mut z, a);
        z.lage_veraltet = true;
        if eingespielt {
            z.neustart = true;
            z.update_meldung = Some((false, "Update eingespielt. Der Dienst startet neu.".into()));
        }
        // Folgt jetzt der Papiertag, steht er gleich in der Warteschlange.
        if let Some(jetzt) = ende {
            self.zeitplan_pruefen(&mut z, jetzt);
        }
        if let Some(anlass) = nachrichten_lauf
            && !self.update_offen()
            && depot_lage::gespraeche::gemini_aktiv(&self.wurzel.join("daten"))
        {
            let _ = einreihen(&mut z, Art::Gemini, anlass, None);
        }
    }

    /// Vermerkt den Beginn dauerhaft vor dem Prozessstart. Wartende Aufträge bleiben fällig.
    fn zeitplan_start_vermerken(
        &self,
        z: &mut Zustand,
        art: Art,
        jetzt: Zeitpunkt,
    ) -> Result<(), String> {
        let (tag, ..) = ortszeit(jetzt).ok_or("Uhr liefert keinen Tag")?;
        let mut neu = z.erledigt;
        if let Art::KurseVon(b) = art {
            neu.abruf_start(b, tag, jetzt);
        } else {
            neu.setze(art, tag);
        }
        match schreibe_ganz(&erledigt_pfad(&self.wurzel), &neu.als_text()) {
            Ok(()) => {
                z.erledigt = neu;
                Ok(())
            }
            Err(e) => {
                z.zeitplan.an = false;
                z.zeitplan_fehler = Some(format!("Zeitplan angehalten: {e}"));
                Err(format!("daten/dienst_erledigt.txt nicht schreibbar ({e})"))
            }
        }
    }

    fn kursausgang_vermerken(
        &self,
        z: &mut Zustand,
        a: &mut Auftrag,
        ausgang: AbrufAusgang,
        befund: depot_kern::kursbefund::Befund,
    ) {
        if !matches!(a.art, Art::KurseVon(_) | Art::Kurse) {
            return;
        }
        let mut abruf = None;
        if let Art::KurseVon(boerse) = a.art
            && a.anlass == Anlass::Zeitplan
            && z.erledigt_fehler.is_none()
        {
            let mut neu = z.erledigt;
            neu.abruf_ende(boerse, ausgang);
            abruf = neu.abruf(boerse);
            match schreibe_ganz(&erledigt_pfad(&self.wurzel), &neu.als_text()) {
                Ok(()) => z.erledigt = neu,
                Err(e) => {
                    z.zeitplan.an = false;
                    z.erledigt_fehler = Some(format!("Zeitplan angehalten: {e}"));
                }
            }
        }
        let schluss = a
            .start
            .frankfurt_tag()
            .and_then(|d| depot_kern::liste::erster_schluss(d, &z.boersen));
        let beleg = crate::zeitplan::kursbeleg::Kursbeleg::neu(
            befund,
            abruf,
            schluss,
            a.ende,
            z.erledigt_fehler.is_some(),
        );
        a.kursbeleg = Some(beleg);
        if ausgang != AbrufAusgang::Ok && a.hinweis.is_none() {
            a.hinweis = Some(beleg.text());
        }
    }

    /// Darf der Dienst fuer das Update jetzt enden? Nur wenn eins eingespielt ist und nichts
    /// laeuft oder wartet: Kein eingereihter Lauf geht verloren.
    pub fn neustart_bereit(&self) -> bool {
        let z = self.sperre();
        z.neustart && !z.update_wartet_auf_ruhe()
    }

    /// Führt den Beenden-Wunsch aus dem Infobereich nur im Leerlauf aus.
    /// Alle Sperren bleiben bis einschließlich des Aufrufs erhalten. Der Aufrufer
    /// schützt parallel den HTTP-Zugang und die Startvorbereitung. Die Funktion
    /// `beenden` darf selbst keine Dienstsperren anfordern.
    pub fn bei_tray_leerlauf<R>(&self, beenden: impl FnOnce() -> R) -> Option<R> {
        self.tray_pruefung(beenden).ok()
    }

    /// Meldet den ersten Hinderungsgrund unter denselben Sperren wie beim Beenden.
    pub fn tray_pruefung<R>(&self, beenden: impl FnOnce() -> R) -> Result<R, String> {
        self.bei_leerlauf(false, beenden)
    }

    /// Die Kommandozeile hat keinen Werkbank-Auftrag, der den Neustart meldet.
    /// Der Aufrufer hält wie beim Tray die Schreibzugriffe bis zum Ende an.
    pub fn bei_updatewechsel<R>(&self, beenden: impl FnOnce() -> R) -> Option<R> {
        if self.zustand.try_lock().ok()?.update_beobachtung != UpdateBeobachtung::Wechsel {
            return None;
        }
        self.bei_leerlauf(true, beenden).ok()
    }

    fn bei_leerlauf<R>(&self, wechsel: bool, beenden: impl FnOnce() -> R) -> Result<R, String> {
        // Hintergrundarbeiten nehmen einzelne Sperren in anderer Reihenfolge.
        // Bei belegter oder vergifteter Sperre sofort ablehnen.
        let z = self
            .zustand
            .try_lock()
            .map_err(|_| "Die Werkbank ist gesperrt oder nicht prüfbar.")?;
        z.tray_ruhe()?;
        let _planung = self
            .neuro_planung
            .try_lock()
            .map_err(|_| "Sperre für Neuro-Planung nicht verfügbar.")?;
        let _vergleich = self
            .neuro_lauf
            .try_lock()
            .map_err(|_| "Sperre für Neuro-Vergleich nicht verfügbar.")?;
        let neuro = self
            .neuro
            .try_lock()
            .map_err(|_| "Sperre für Neuro-Zustand nicht verfügbar.")?;
        let lokal = self
            .lokale_ki
            .try_lock()
            .map_err(|_| "Sperre für lokale KI nicht verfügbar.")?;
        if neuro.aktiv() {
            return Err("Eine Neuro-Analyse läuft.".into());
        }
        if lokal.aktiv() {
            return Err("Eine lokale KI-Analyse läuft.".into());
        }
        let _desktop = crate::desktopdialog::leerlauf(self)
            .ok_or("Bitte den Desktopdialog prüfen. Er ist offen oder gesperrt.")?;
        let _papier = self
            .papierdialog
            .try_lock()
            .map_err(|_| "Sperre für Papierdialog nicht verfügbar.")?;
        let _hello = self
            .hello_probe
            .try_lock()
            .map_err(|_| "Sperre für Windows-Hello-Prüfung nicht verfügbar.")?;
        let _fido = self
            .fido2_probe
            .try_lock()
            .map_err(|_| "Sperre für FIDO2-Prüfung nicht verfügbar.")?;
        let _budget = self
            .hello_budget
            .try_lock()
            .map_err(|_| "Sperre für Windows-Hello-Budget nicht verfügbar.")?;
        let mut dialog = self
            .update_dialog
            .try_lock()
            .map_err(|_| "Sperre für Update-Dialog nicht verfügbar.")?;
        if let Some((_, kind)) = dialog.as_mut() {
            kind.try_wait()
                .map_err(|_| "Der Update-Dialog ist nicht prüfbar.")?
                .ok_or("Der Update-Dialog ist offen. Bitte dort antworten.")?;
        }
        // Dieselbe Reihenfolge wie beim Einspielen über die Kommandozeile.
        // Die offene Probe erst unter der Update-Sperre ausschließen.
        let daten = self.wurzel.join("daten");
        if !fs::symlink_metadata(&daten)
            .map_err(|_| "Der Datenordner ist nicht zugänglich.")?
            .is_dir()
        {
            return Err("Der Datenordner ist kein regulärer Ordner.".into());
        }
        let _update = tray_dateisperre(&daten.join("update.lock"))
            .ok_or("Dateisperre update.lock nicht verfügbar. Bitte die Datei bestehen lassen.")?;
        let _sicherung = tray_dateisperre(&daten.join("sicherung.lock")).ok_or(
            "Dateisperre sicherung.lock nicht verfügbar. Bitte die Datei bestehen lassen.",
        )?;
        if wechsel {
            // Der Vermerk liegt bereits vor dem Fast-forward. Erst nach Freigabe
            // beider Sperren und auf dem richtigen Ziel an den Wächter übergeben.
            let offen = crate::rueckfall::offen(&self.wurzel)
                .ok()
                .flatten()
                .ok_or("Update-Beleg fehlt.")?;
            if self.version.as_ref().is_some_and(|v| v != &offen.vorher)
                || crate::rueckfall::kopf(&self.wurzel).map_err(|_| "Git-Stand fehlt.")?
                    != offen.neu
            {
                return Err("Update-Ziel stimmt nicht überein.".into());
            }
        } else if self.update_offen() {
            return Err(
                "Die Update-Probe ist offen oder nicht prüfbar. Bitte den Update-Stand prüfen."
                    .into(),
            );
        }
        self.tentakel
            .bei_leerlauf(beenden)
            .ok_or_else(|| "Die GPU-Anbindung arbeitet noch oder ist gesperrt.".into())
    }

    fn protokolliere(&self, nr: u64, zeile: &str, zeit: Option<Zeitpunkt>) {
        let maskiert = depot_kern::geheimnis::maskiere(zeile);
        let zeile = self.protokoll_bereinigen(&maskiert);
        let leck = zeile == "[Ausgabe mit Zugangsdaten entfernt.]";
        let mut z = self.sperre();
        let a = if z.gemini_laufend.as_ref().is_some_and(|a| a.nr == nr) {
            &mut z.gemini_laufend
        } else {
            &mut z.laufend
        };
        let Some(a) = a.as_mut().filter(|a| a.nr == nr) else {
            return;
        };
        if matches!(
            a.art,
            Art::Papier
                | Art::Vorbereiten
                | Art::Simulation
                | Art::Modelltest
                | Art::Wochenrueckschau
        ) && let Some((wer, wartet)) = depot_kern::hinweis::lies_berater_anfrage(&zeile)
        {
            if let Some(t) = zeit {
                z.letzter_einsatz.insert(wer, t);
            }
            if wartet {
                z.berater_warten.insert(wer);
            } else {
                z.berater_warten.remove(&wer);
            }
            return;
        }
        let ausgabe = zeit.filter(|t| *t >= a.start);
        let zeit = zeit.unwrap_or(a.start);
        if let Some(h) = depot_kern::hinweis::lies(&zeile) {
            a.hinweis = Some(kuerze(h.to_string()));
        }
        if a.protokoll.len() >= PROTOKOLL_ZEILEN {
            a.protokoll.remove(0);
        }
        a.protokoll.push(kuerze(zeile.clone()));
        if leck {
            z.verlauf_hinweis = Some("Ein Lauf hat Zugangsdaten ausgegeben, Zeile entfernt. Bitte das Diagnoseprotokoll zur Prüfung öffnen.".into());
        }
        if let Some(log) = z.protokolle.get_mut(&nr) {
            log.letzte_ausgabe = ausgabe;
            if crate::protokoll::letzter_fehler(std::slice::from_ref(&zeile)).is_some() {
                log.fehler = Some(kuerze(zeile.clone()));
            }
            if let Some(datei) = log.datei.as_mut()
                && let Err(e) = datei.zeile(zeit, &zeile)
            {
                log.datei = None;
                z.verlauf_hinweis = Some(e);
            }
        }
    }
}

pub(crate) fn wartezeit_nach_lauf(z: &Zustand, art: Art, jetzt: Zeitpunkt) -> Option<i64> {
    z.verlauf
        .iter()
        .filter(|a| a.art == art && a.frueher == Frueher::Nein)
        .filter_map(|a| jetzt.sekunden_seit(a.ende?))
        .filter(|&sekunden| sekunden < DOPPELT_SEKUNDEN)
        .min()
        .map(|sekunden| DOPPELT_SEKUNDEN.saturating_sub(sekunden))
}

fn von_hand_einreihen(z: &mut Zustand, art: Art, jetzt: Zeitpunkt) -> Result<(), &'static str> {
    if wartezeit_nach_lauf(z, art, jetzt).is_some() {
        return Err("gerade erst erledigt");
    }
    einreihen(z, art, Anlass::Hand, None)
}

fn einreihen(
    z: &mut Zustand,
    art: Art,
    anlass: Anlass,
    zusatzargumente: Option<Vec<String>>,
) -> Result<(), &'static str> {
    if art == Art::PapierAusgelassen {
        return Err("Verlaufseintrag ist kein Auftrag");
    }
    if art == Art::Update && zusatzargumente.is_none() {
        return Err("Kein bestätigter Commit. Bitte suche erneut nach einem Update.");
    }
    if art == Art::IbkrNeustart && zusatzargumente.is_none() {
        return Err("Bestätige zuerst den Startbestand.");
    }
    if art == Art::IbkrGeldbewegung && zusatzargumente.is_none() {
        return Err("Trage zuerst den IBKR-Beleg der Geldbewegung ein.");
    }
    if art == Art::Modelltest && zusatzargumente.is_none() {
        return Err("Bestätige zuerst die Kosten des Modelltests.");
    }
    if matches!(art, Art::Simulation | Art::Modelltest) && z.simulation_belegt() {
        return Err("simulation_belegt");
    }
    // Kein Auftrag darf zwischen dem Vorrücken und der Datenprüfung des neuen Dienstes laufen.
    if z.neustart
        || z.laufend.as_ref().is_some_and(|a| a.art == Art::Update)
        || z.warteschlange.iter().any(|a| a.art == Art::Update)
    {
        return Err("Update läuft, wartet oder startet den Dienst neu");
    }
    if art == Art::Update && z.update_wartet_auf_ruhe() {
        return Err("Update nur, wenn nichts läuft oder wartet");
    }
    if z.aktive_auftraege().any(|a| a.art == art) || z.warteschlange.iter().any(|a| a.art == art) {
        return Err("läuft schon oder wartet schon");
    }
    if z.warteschlange.len() >= WARTEN_MAX {
        return Err("zu viele wartende Aufträge");
    }
    // Unter der gemeinsamen Sperre erneut prüfen: Der externe Updater nimmt
    // sie exklusiv, bevor er den Vermerk schreibt. Die Entnahme gibt sie frei.
    let schutz =
        sperrdatei(&z.daten.join("warteschlange.lock")).ok_or("Warteschlange nicht absicherbar")?;
    schutz
        .try_lock_shared()
        .map_err(|_| "Versionswechsel läuft")?;
    if z.update_beobachtung != UpdateBeobachtung::Probe
        && z.daten
            .join("update_offen.txt")
            .try_exists()
            .unwrap_or(true)
    {
        return Err("Update wartet auf Bestätigung");
    }
    // Nur das Update bekommt seine Nummer schon bei Annahme. Der Browser
    // verfolgt damit denselben Auftrag über Warteschlange und Neustart hinweg.
    let update_nr = (art == Art::Update).then(|| z.vergib_nr());
    z.warteschlange.push_back(WartenderAuftrag {
        _schutz: Some(schutz),
        update_nr,
        art,
        anlass,
        zusatzargumente,
        gemini_vorrang: false,
    });
    Ok(())
}

/// Vermerkt das Ende; ein Schreibfehler steht sofort unter Taetigkeit.
fn ende_vermerken(wurzel: &Path, z: &mut Zustand, a: &Auftrag) {
    if let Err(e) = crate::verlauf::vermerke(wurzel, &crate::verlauf::ende_zeile(a)) {
        z.verlauf_vermerkfehler = Some(format!(
            "Ende von {} nicht im Verlauf vermerkt ({e}); nach einem Neustart erschiene der Lauf \
             als unterbrochen.",
            a.kennung
        ));
    }
}

fn ablegen(z: &mut Zustand, a: Auftrag) {
    z.zeitstrahl_verlauf.merke(&a);
    z.verlauf.push_front(a);
    z.verlauf.truncate(VERLAUF);
}

/// Wo der Tag nach einem Neustart des Dienstes steht (Maus 05.11.2026): was passiert ist, ob
/// DepotSchlopf selbst weitermacht und ob der Mensch etwas tun muss. `None`, wenn heute kein
/// Neustart den Ablauf beruehrt hat. `true` heisst: Der Mensch muss hinsehen.
pub fn nach_neustart(z: &Zustand, tag: Datum) -> Option<(bool, String)> {
    let heute = |a: &Auftrag| ortszeit(a.start).is_some_and(|o| o.0 == tag);
    let kurse = |a: Art| matches!(a, Art::Kurse | Art::KurseVon(_));
    let frueher = |art: &dyn Fn(Art) -> bool, wie: Frueher| {
        z.verlauf
            .iter()
            .any(|a| a.frueher == wie && art(a.art) && heute(a))
    };
    let dieser_start = |art: &dyn Fn(Art) -> bool| {
        z.laufend
            .iter()
            .chain(z.verlauf.iter())
            .any(|a| a.frueher == Frueher::Nein && art(a.art) && heute(a))
    };
    let papier = |a: Art| a == Art::Papier;
    // Ein Papiertag des Zeitplans aus diesem Start, laufend, wartend oder beendet.
    let papier_jetzt = z
        .laufend
        .iter()
        .chain(z.verlauf.iter())
        .find(|a| a.frueher == Frueher::Nein && a.art == Art::Papier && heute(a))
        .filter(|a| a.anlass == Anlass::Zeitplan)
        .map(|a| if a.ende.is_none() { None } else { a.erfolg })
        .or_else(|| {
            (z.boersen.iter().any(|b| z.erledigt.erfolgreich(*b, tag))
                && z.warteschlange
                    .iter()
                    .any(|a| a.art == Art::Papier && a.anlass == Anlass::Zeitplan))
            .then_some(None)
        });
    let kurse_vorher = frueher(&kurse, Frueher::Beendet) || frueher(&kurse, Frueher::Unterbrochen);
    if let Some(ausgang) = papier_jetzt {
        if dieser_start(&kurse) || !kurse_vorher {
            return None;
        }
        return Some(match ausgang {
            None => (
                false,
                "Nach dem Neustart holt DepotSchlopf den Papiertag mit den Kursen von heute \
                 nach. Du musst nichts tun."
                    .into(),
            ),
            Some(true) => (
                false,
                "Nach dem Neustart hat DepotSchlopf den Papiertag mit den Kursen von heute \
                 nachgeholt. Du musst nichts tun."
                    .into(),
            ),
            Some(false) => (
                true,
                "Nach dem Neustart wollte DepotSchlopf den Papiertag nachholen, er hielt an. \
                 Den Grund zeigt sein Protokoll im Verlauf."
                    .into(),
            ),
        });
    }
    if frueher(&papier, Frueher::Unterbrochen) && !dieser_start(&papier) {
        return Some((
            true,
            "Der Papiertag lief schon, als DepotSchlopf endete (etwa bei einem Neustart von \
             Windows). Der heutige Schutz bleibt: Er startet heute nicht noch einmal von selbst, \
             und ein angefangener Tag hält jeden weiteren Papiertag an, bis du ihn geprüft hast. \
             Was zu tun ist, steht im Lagebild unter „Papiertag“."
                .into(),
        ));
    }
    let unterbrochen: Vec<_> = z
        .boersen
        .iter()
        .filter_map(|&b| {
            let art = |art| art == Art::KurseVon(b);
            let abgebrochen = z.erledigt.kurse_von(b) == Some(tag)
                && z.erledigt
                    .abruf(b)
                    .is_some_and(|a| a.ausgang == AbrufAusgang::Abgebrochen);
            (abgebrochen && frueher(&art, Frueher::Unterbrochen) && !dieser_start(&art)).then(
                || {
                    format!(
                        "{}-Abruf unterbrochen.",
                        if b == Boerse::Xetra { "Xetra" } else { "NYSE" }
                    )
                },
            )
        })
        .collect();
    if !unterbrochen.is_empty() {
        return Some((
            false,
            format!(
                "{} Der Zeitplan prüft, ob ein weiterer Versuch möglich ist.",
                unterbrochen.join(" ")
            ),
        ));
    }
    None
}

fn rss_zeitplan_an(z: &Zustand, jetzt: Zeitpunkt) -> bool {
    z.zeitplan.an
        && z.zeitplan.nachrichten_an
        && ortszeit(jetzt).is_some_and(|(_, h, ..)| (8..23).contains(&h))
}

pub(crate) fn vorbereitung_offen(z: &Zustand, tag: Datum) -> bool {
    z.zeitplan.an
        && z.zeitplan.nachrichten_an
        && z.zeitplan.vorbereitung.aktiv()
        && !crate::zeitplan::handelstag(tag)
        && z.erledigt_fehler.is_none()
        && z.zeitplan_fehler.is_none()
        && z.verlauf_fehler.is_none()
        && z.verlauf_vermerkfehler.is_none()
        && !z
            .verlauf
            .iter()
            .any(|a| a.art == Art::Vorbereiten && ortszeit(a.start).is_some_and(|(t, ..)| t == tag))
}

fn vorbereitung_faellig(wurzel: &Path, z: &Zustand, jetzt: Zeitpunkt) -> bool {
    z.zeitplan.vorbereitung == crate::zeitplan::VorbereitungsPlan::An
        && vorbereitungsfenster(z, jetzt)
        && crate::lokale_ki::nicht_begonnen(wurzel, jetzt)
}

pub(crate) fn vorbereitungsfenster(z: &Zustand, jetzt: Zeitpunkt) -> bool {
    let Some((tag, ..)) = ortszeit(jetzt) else {
        return false;
    };
    rss_zeitplan_an(z, jetzt)
        && vorbereitung_offen(z, tag)
        && z.verlauf.iter().any(|a| {
            a.art == Art::Nachrichten
                && a.erfolg == Some(true)
                && a.ende.is_some_and(|ende| {
                    ortszeit(ende).is_some_and(|(t, ..)| t == tag)
                        && jetzt.sekunden_seit(ende).is_some_and(|s| s < 5_400)
                })
        })
}

pub(crate) fn gemini_vorlauf_offen(z: &Zustand, tag: Datum, zeit: (u8, u8)) -> bool {
    z.zeitplan.an
        && z.zeitplan.papier_danach
        && z.erledigt.papier != Some(tag)
        && z.erledigt_fehler.is_none()
        && z.verlauf_fehler.is_none()
        && z.verlauf_vermerkfehler.is_none()
        && z.zeitplan_fehler.is_none()
        && crate::zeitplan::gemini_zeitfenster(&z.zeitplan, tag, zeit, &z.boersen)
        && matches!(zeitplan_faellig(z, tag, zeit), Some(Art::KurseVon(_)))
        && z.verlauf.iter().any(|a| {
            matches!(a.art, Art::KurseVon(_))
                && a.anlass == Anlass::Zeitplan
                && a.start.frankfurt_tag() == Some(tag)
                && a.erfolg == Some(true)
                && a.protokoll
                    .iter()
                    .any(|zeile| zeile == depot_kern::hinweis::NACHRICHTENSTAND)
        })
        && !z
            .verlauf
            .iter()
            .any(|a| a.art == Art::Gemini && a.start.frankfurt_tag() == Some(tag))
}

fn bestandsboersen(depot: &depot_lage::DepotLage) -> Vec<Boerse> {
    depot
        .toepfe
        .iter()
        .flat_map(|t| &t.positionen)
        .filter_map(|p| depot_kern::Isin::neu(&p.isin).ok())
        .filter_map(|isin| depot_kern::liste::boerse_von(&isin))
        .collect()
}

pub(crate) fn papier_kurse_moeglich(z: &Zustand, tag: Datum) -> bool {
    let abrufe = crate::zeitplan::abrufe_fuer(&z.zeitplan, tag, &z.boersen);
    let depot = z.lage.as_ref().and_then(|l| l.bild.depot.as_ref());
    let bestand = depot.map(bestandsboersen);
    let pflicht = bestand.as_deref().unwrap_or(&z.boersen);
    let schluss = depot_kern::liste::erster_schluss(tag, &z.boersen);
    let kurs_moeglich = |b| {
        z.erledigt.erfolgreich(b, tag)
            || (abrufe.iter().any(|(boerse, _)| *boerse == b)
                && (z.erledigt.kurse_von(b) != Some(tag)
                    || z.auftrag_stand(Art::KurseVon(b)).is_some()
                    || z.erledigt
                        .abruf(b)
                        .zip(schluss)
                        .is_some_and(|(abruf, schluss)| abruf.wiederholung(schluss).is_some())))
    };
    abrufe.iter().any(|(b, _)| kurs_moeglich(*b)) && pflicht.iter().copied().all(kurs_moeglich)
}

fn zeitplan_faellig(z: &Zustand, tag: Datum, zeit: (u8, u8)) -> Option<Art> {
    let depot = z.lage.as_ref().and_then(|l| l.bild.depot.as_ref());
    let bestand = depot.map(bestandsboersen);
    let pflicht = bestand.as_deref().unwrap_or(&z.boersen);
    let art = faellig_mit_bestand(&z.zeitplan, &z.erledigt, tag, zeit, &z.boersen, pflicht)?;
    if art == Art::Papier && depot.is_some_and(|d| d.letzter_abschluss.is_some_and(|d| d >= tag)) {
        return None;
    }
    Some(art)
}

/// Ein Start im jeweiligen Fenster zählt bereits als Abgleich. Nach dem
/// Wochenende ist der Freitagsbeleg beim ersten Handelslauf zu alt.
fn echtabgleich_faellig(letzter: Option<Zeitpunkt>, jetzt: Zeitpunkt) -> bool {
    let Some(tag) = jetzt.frankfurt_tag() else {
        return false;
    };
    let Some(letzter) = letzter else {
        return true;
    };
    if !Boerse::Xetra.handelstag(tag) {
        return false;
    }
    let Some(schluss) = Boerse::Xetra.schluss(tag) else {
        return false;
    };
    if jetzt > schluss {
        return letzter <= schluss;
    }
    Zeitpunkt::frankfurt(tag, 9, 20, 0).is_some_and(|beginn| letzter < beginn && beginn <= jetzt)
}

fn zeitplan_auftrag_erlaubt(wurzel: &Path, z: &Zustand, art: Art, jetzt: Zeitpunkt) -> bool {
    if !z.zeitplan.an || z.erledigt_fehler.is_some() || z.zeitplan_fehler.is_some() {
        return false;
    }
    match art {
        Art::Termine | Art::KurseVon(_) | Art::Papier => ortszeit(jetzt)
            .is_some_and(|(tag, h, m, _, _)| zeitplan_faellig(z, tag, (h, m)) == Some(art)),
        Art::Nachrichten => rss_zeitplan_an(z, jetzt),
        Art::Gemini
        | Art::Sicherung
        | Art::IbkrAbgleich
        | Art::IbkrPapierproben
        | Art::IbkrEchthandel
        | Art::IbkrEchtWiederanlauf
        | Art::IbkrEchtAbgleich => true,
        Art::Vorbereiten => vorbereitung_faellig(wurzel, z, jetzt),
        _ => false,
    }
}

/// Auch vor dem ersten externen Lauf die Sperrdatei reservieren. Eine
/// vorhandene Datei allein ist kein Zeichen für einen laufenden Auftrag.
fn tray_dateisperre(pfad: &Path) -> Option<fs::File> {
    let datei = sperrdatei(pfad)?;
    datei.try_lock().ok()?;
    Some(datei)
}

fn sperrdatei(pfad: &Path) -> Option<fs::File> {
    match fs::symlink_metadata(pfad) {
        Ok(m) if m.is_file() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(pfad)
        .ok()
}

#[cfg(test)]
mod tray_tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    const KIND: &str = "werkbank::tray_tests::dialogkind";
    const WARTEN: &str = "DEPOTSCHLOPF_TEST_TRAY_DIALOG";

    // Ein echtes Kind bleibt bis zur Freigabe offen, auch wenn der Rechner
    // gerade langsam ist. Das Schließen der Pipe beendet es ohne Zeitannahmen.
    #[test]
    fn dialogkind() -> std::io::Result<()> {
        if std::env::var_os(WARTEN).is_some() {
            std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink())?;
        }
        Ok(())
    }

    fn dienst() -> Result<Arc<Dienst>, String> {
        let wurzel = std::env::temp_dir().join(format!("depot-tray-{}", crate::neues_token()));
        fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let programm = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(Arc::new(Dienst::neu(
            wurzel,
            String::new(),
            Box::new(move |_, _| {
                let mut kind = Command::new(&programm);
                kind.args(["--exact", KIND]).env_remove(WARTEN);
                kind
            }),
            crate::lagerechner(Arc::new(crate::System)),
        )))
    }

    #[test]
    fn offener_rest_hat_vorrang_ohne_neukauf_oder_uebergehen_der_abschaltung() -> Result<(), String>
    {
        let d = dienst()?;
        let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
        let mut z = d.sperre();
        z.zeitplan.an = false;
        einreihen(&mut z, Art::IbkrEchtAbgleich, Anlass::Dienststart, None)?;
        let schutz = || Some(Art::IbkrEchtWiederanlauf);
        assert!(Dienst::plane_handelsblick(&mut z, t, schutz).is_none());
        z.zeitplan.an = true;
        z.programmstand_wird_gesichert = true;
        assert!(Dienst::plane_handelsblick(&mut z, t, schutz).is_none());
        z.programmstand_wird_gesichert = false;
        assert!(Dienst::plane_handelsblick(&mut z, t, || Some(Art::IbkrEchthandel)).is_none());
        assert_eq!(z.warteschlange.len(), 1);
        let auftrag = Dienst::plane_handelsblick(&mut z, t, schutz).ok_or("Schutzlauf")?;
        assert_eq!(auftrag.art, Art::IbkrEchtWiederanlauf);
        assert!(Dienst::plane_handelsblick(&mut z, t, schutz).is_none());
        z.zeitplan.an = false;
        assert!(!d.start_erlaubt(&z, auftrag.art, auftrag.anlass, t));
        assert_eq!(
            z.warteschlange.pop_front().map(|a| a.art),
            Some(Art::IbkrEchtAbgleich)
        );
        drop(z);
        fertig(&d)
    }

    #[test]
    fn volle_schlange_bleibt_beim_sofortigen_restschutz_unveraendert() -> Result<(), String> {
        let d = dienst()?;
        let t = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
        let mut z = d.sperre();
        z.zeitplan.an = true;
        let warten = [
            Art::IbkrEchtAbgleich,
            Art::Nachrichten,
            Art::Papier,
            Art::Termine,
        ];
        for art in warten {
            einreihen(&mut z, art, Anlass::Hand, None)?;
        }
        assert_eq!(z.warteschlange.len(), WARTEN_MAX);
        let schutz = || Some(Art::IbkrEchtWiederanlauf);
        z.neuro_abschnitt = Some(NeuroAbschnitt::Journal);
        assert!(Dienst::plane_handelsblick(&mut z, t, schutz).is_none());
        z.neuro_abschnitt = None;
        let naechster = Dienst::plane_handelsblick(&mut z, t, schutz)
            .or_else(|| z.naechster_auftrag(&d.wurzel, t))
            .ok_or("Schutzlauf")?;
        assert_eq!(naechster.art, Art::IbkrEchtWiederanlauf);
        assert_eq!(naechster.anlass, Anlass::Zeitplan);
        assert!(z.warteschlange.iter().map(|a| a.art).eq(warten));
        for art in warten {
            assert_eq!(z.naechster_auftrag(&d.wurzel, t).map(|a| a.art), Some(art));
        }
        drop(z);
        fertig(&d)
    }

    #[test]
    fn ausgabe_gehoert_nur_zum_lauf() -> Result<(), String> {
        let d = dienst()?;
        let t = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Startzeit")?;
        let danach = Zeitpunkt::aus_sekunden(1_800_000_240).ok_or("Ausgabezeit")?;
        d.einreihen(Art::Sicherung, Anlass::Hand)?;
        let (nr, kind) = d.schritt(t).ok_or("Auftrag fehlt")?;
        assert_eq!(d.sperre().letzte_ausgabe(nr), None);
        d.protokolliere(nr, "Schritt", Some(danach));
        assert_eq!(d.sperre().letzte_ausgabe(nr), Some(danach));
        d.protokolliere(nr, "Zeit fehlt", None);
        assert_eq!(d.sperre().letzte_ausgabe(nr), None);
        d.verfolge(nr, kind, || Zeitpunkt::aus_sekunden(1_800_000_240));
        assert_eq!(d.sperre().letzte_ausgabe(nr), None);
        fertig(&d)
    }

    fn belegt(d: &Dienst) {
        let mut aufgerufen = false;
        assert!(d.bei_tray_leerlauf(|| aufgerufen = true).is_none());
        assert!(!aufgerufen);
    }

    fn fertig(d: &Dienst) -> Result<(), String> {
        assert_eq!(d.bei_tray_leerlauf(|| 42), Some(42));
        fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn pruefung_sicherung_und_neustart_haben_vorrang() -> Result<(), String> {
        let d = dienst()?;
        d.sperre().programmstand_wird_gesichert = true;
        belegt(&d);
        d.sperre().programmstand_wird_gesichert = false;
        d.sperre().neustart = true;
        assert!(d.neustart_bereit());
        belegt(&d);
        d.sperre().neustart = false;
        let offen = crate::rueckfall::offen_pfad(&d.wurzel);
        fs::write(&offen, "noch unbestätigt").map_err(|e| e.to_string())?;
        belegt(&d);
        fs::remove_file(offen).map_err(|e| e.to_string())?;
        for datei in ["update.lock", "sicherung.lock"] {
            let pfad = d.wurzel.join("daten").join(datei);
            let sperre = tray_dateisperre(&pfad).ok_or("Dateisperre fehlt")?;
            belegt(&d);
            assert!(d.tray_pruefung(|| ()).is_err_and(|e| e.contains(datei)));
            drop(sperre);
            assert_eq!(
                d.bei_tray_leerlauf(|| tray_dateisperre(&pfad).is_none()),
                Some(true)
            );
        }
        fertig(&d)
    }

    #[test]
    fn wartende_und_laufende_auftraege_samt_gemini_sperren_das_ende() -> Result<(), String> {
        let d = dienst()?;
        let uhr = || Zeitpunkt::aus_sekunden(1_800_000_000);
        let t = uhr().ok_or("Zeitpunkt")?;
        for art in [Art::Sicherung, Art::Gemini, Art::UpdatePruefen] {
            d.einreihen(art, Anlass::Hand)?;
            belegt(&d);
            assert!(
                d.tray_pruefung(|| ())
                    .is_err_and(|e| e.contains("Warteschlange") && e.contains(art.name()))
            );
            let (nr, kind) = d.schritt(t).ok_or("Auftrag nicht gestartet")?;
            belegt(&d);
            assert!(
                d.tray_pruefung(|| ())
                    .is_err_and(|e| e.contains(&format!("Nr. {nr} ")) && e.contains(art.name()))
            );
            d.verfolge(nr, kind, uhr);
        }
        for abschnitt in [NeuroAbschnitt::Journal, NeuroAbschnitt::Extern] {
            d.sperre().neuro_abschnitt = Some(abschnitt);
            belegt(&d);
        }
        d.sperre().neuro_abschnitt = None;
        fertig(&d)
    }

    #[test]
    fn laufende_hintergrundarbeit_und_gesperrte_dialoge_geben_keinen_leerlauf() -> Result<(), String>
    {
        let d = dienst()?;
        for sperre in [&d.neuro_planung, &d.neuro_lauf, &d.papierdialog] {
            let _belegt = sperre.lock().map_err(|e| e.to_string())?;
            belegt(&d);
        }
        {
            let _lokal = d.lokale_ki.lock().map_err(|e| e.to_string())?;
            belegt(&d);
        }
        {
            let _desktop = d.desktopdialog.lock().map_err(|e| e.to_string())?;
            belegt(&d);
        }
        {
            let _hello = d.hello_budget.lock().map_err(|e| e.to_string())?;
            belegt(&d);
        }
        d.tentakel
            .bei_leerlauf(|| belegt(&d))
            .ok_or("TENTAKEL belegt")?;
        fertig(&d)
    }

    #[test]
    fn windows_dialog_verhindert_das_ende_bis_zum_prozessabschluss() -> Result<(), String> {
        let d = dienst()?;
        let kind = (d.starter)(Art::Update, &d.wurzel)
            .env(WARTEN, "ja")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        *d.update_dialog.lock().map_err(|e| e.to_string())? = Some(("test".into(), kind));
        belegt(&d);
        {
            let mut dialog = d.update_dialog.lock().map_err(|e| e.to_string())?;
            let (_, kind) = dialog.as_mut().ok_or("Dialog fehlt")?;
            assert!(kind.wait().map_err(|e| e.to_string())?.success());
        }
        fertig(&d)
    }

    #[test]
    fn waehrend_des_beendens_kann_kein_auftrag_eintreten() -> Result<(), String> {
        let d = dienst()?;
        let (start, los) = mpsc::channel();
        let (meldung, stand) = mpsc::channel();
        let neben = Arc::clone(&d);
        let frist = Duration::from_secs(10);
        let arbeiter = std::thread::spawn(move || {
            los.recv_timeout(frist).map_err(|_| "Start fehlt")?;
            let gesperrt = neben.zustand.try_lock().is_err()
                && neben.neuro_planung.try_lock().is_err()
                && neben.neuro_lauf.try_lock().is_err()
                && neben.lokale_ki.try_lock().is_err()
                && neben.desktopdialog.try_lock().is_err()
                && neben.papierdialog.try_lock().is_err()
                && neben.update_dialog.try_lock().is_err()
                && neben.tentakel.bei_leerlauf(|| ()).is_none();
            meldung.send(gesperrt).map_err(|_| "Empfänger fehlt")?;
            neben.einreihen(Art::Termine, Anlass::Hand)
        });
        let status = d.bei_tray_leerlauf(|| {
            start.send(()).map_err(|_| "Start nicht möglich")?;
            stand.recv_timeout(frist).map_err(|_| "Keine Antwort")
        });
        arbeiter.join().map_err(|_| "Nebenfaden abgebrochen")??;
        assert_eq!(status, Some(Ok(true)));
        belegt(&d);
        fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn vergiftete_werkbank_gilt_nicht_als_frei() -> Result<(), String> {
        let d = dienst()?;
        std::thread::scope(|s| {
            let abbruch = s.spawn(|| {
                let _sperre = d.sperre();
                std::panic::resume_unwind(Box::new("Testabbruch"));
            });
            assert!(abbruch.join().is_err());
        });
        assert!(d.zustand.is_poisoned());
        belegt(&d);
        fs::remove_dir_all(&d.wurzel).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod lesefenster_tests {
    use super::*;

    #[test]
    fn nach_dem_wochenende_einmal_vor_dem_handel_und_einmal_nach_schluss() -> Result<(), String> {
        let zeit = |tag, h, m| {
            Datum::neu(2026, 12, tag)
                .and_then(|d| Zeitpunkt::frankfurt(d, h, m, 0))
                .ok_or("Zeit")
        };
        let freitag = zeit(11, 18, 0)?;
        let montag = zeit(14, 9, 20)?;
        let abend = zeit(14, 18, 0)?;
        assert!(echtabgleich_faellig(None, freitag));
        assert!(!echtabgleich_faellig(Some(freitag), zeit(13, 10, 0)?));
        assert!(!echtabgleich_faellig(Some(freitag), zeit(14, 9, 19)?));
        assert!(echtabgleich_faellig(Some(freitag), montag));
        assert!(!echtabgleich_faellig(Some(montag), zeit(14, 16, 0)?));
        assert!(echtabgleich_faellig(Some(montag), abend));
        assert!(!echtabgleich_faellig(Some(abend), zeit(14, 19, 0)?));
        assert!(!echtabgleich_faellig(Some(abend), montag));
        Ok(())
    }
}

#[cfg(test)]
mod kursprobe_tests {
    use super::*;

    #[test]
    fn gateway_ergaenzt_beide_deutschen_zeiten_genau_einmal() {
        let beide = gateway_zeitzonen("");
        assert_eq!(
            beide,
            "Mitteleuropäische Normalzeit=Europe/Berlin;Mitteleuropäische Sommerzeit=Europe/Berlin"
        );
        assert_eq!(gateway_zeitzonen(&beide), beide);
    }

    #[test]
    fn gateway_bewahrt_eigene_zuordnungen() {
        let alt = "Eigene Zone=Europe/Rome; Mitteleuropäische Normalzeit = Europe/Vienna;";
        assert_eq!(
            gateway_zeitzonen(alt),
            format!("{alt}Mitteleuropäische Sommerzeit=Europe/Berlin")
        );
    }

    #[test]
    fn kursprobe_gibt_nur_dem_kind_einen_frischen_temp_aufnahmepfad() -> std::io::Result<()> {
        let erfasse = || -> std::io::Result<PathBuf> {
            let mut befehl = Command::new("depot_sammler");
            befehl
                .env("IBAPI_RAW_CAPTURE_DIR", "fremd")
                .env("IBAPI_RECORDING_DIR", "fremd");
            kursprobe_umgebung(&mut befehl)?;
            let mut env = befehl.get_envs();
            assert!(env.any(|(name, wert)| name == "IBAPI_RECORDING_DIR" && wert.is_none()));
            let pfad = befehl
                .get_envs()
                .find_map(|(name, wert)| {
                    (name == "IBAPI_RAW_CAPTURE_DIR").then_some(wert).flatten()
                })
                .ok_or(std::io::ErrorKind::NotFound)?;
            Ok(PathBuf::from(pfad))
        };
        let erster = erfasse()?;
        let temp = std::path::absolute(std::env::temp_dir())?;
        assert_eq!(erster.parent(), Some(temp.as_path()));
        assert!(
            erster
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|name| { name.starts_with("depotschlopf-kursprobe-") })
        );
        assert!(!erster.exists());
        assert_ne!(erster, erfasse()?);
        Ok(())
    }
}

#[cfg(test)]
mod beraterstatus_tests {
    use super::*;

    #[test]
    fn anfragen_besitzen_einen_eigenen_lebenszyklus_im_aktiven_lauf() -> Result<(), String> {
        let wurzel =
            std::env::temp_dir().join(format!("depot_beraterstatus_{}", std::process::id()));
        fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let starter: Starter = Box::new(|_, _| {
            #[cfg(windows)]
            let mut befehl = Command::new("cmd");
            #[cfg(windows)]
            befehl.args(["/C", "exit /B 3"]);
            #[cfg(not(windows))]
            let mut befehl = Command::new("sh");
            #[cfg(not(windows))]
            befehl.args(["-c", "exit 3"]);
            befehl
        });
        let dienst = Arc::new(Dienst::neu(
            wurzel.clone(),
            String::new(),
            starter,
            crate::lagerechner(Arc::new(crate::System)),
        ));
        let uhr = || Zeitpunkt::aus_sekunden(1_800_000_000);
        let zeit = uhr().ok_or("Ungültige Uhrzeit")?;
        dienst.einreihen(Art::Papier, Anlass::Hand)?;
        let (nr, kind) = dienst.schritt(zeit).ok_or("Kein Auftrag gestartet")?;
        let prufe = |erwartet| {
            let kopf = crate::betriebsleiste(&dienst, zeit);
            assert!(kopf.contains(&format!("data-denkt=\"{erwartet}\"")));
        };
        prufe("niemand");
        dienst.einreihen(Art::Gemini, Anlass::Hand)?;
        let (gemini_nr, gemini_kind) = dienst.schritt(zeit).ok_or("Gemini nicht gestartet")?;
        prufe("helfer");
        let signal = |id, wer, wartet| {
            dienst.protokolliere(
                id,
                depot_kern::hinweis::berater_anfrage(wer, wartet),
                Some(zeit),
            );
        };
        signal(gemini_nr, BeraterId::Dachs, true);
        prufe("helfer");
        signal(nr, BeraterId::Dachs, true);
        prufe("dachs");
        signal(nr, BeraterId::Maus, true);
        prufe("beide");
        signal(nr, BeraterId::Dachs, false);
        prufe("maus");
        dienst.verfolge(gemini_nr, gemini_kind, uhr);
        prufe("maus");
        dienst.verfolge(nr, kind, uhr);
        prufe("niemand");
        assert!(dienst.sperre().berater_warten.is_empty());
        fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
        Ok(())
    }
}

#[cfg(test)]
mod neuro_vorrang_tests {
    use super::*;

    const FREIGABE_DATEI: &str = "neuro-antwort-fertig";

    const FREIGABE_ENV: &str = "DEPOTSCHLOPF_TEST_NEURO_FREIGABE";

    // Derselbe Testprozess als Kind statt PowerShell bzw. sh. Die Leerzeile
    // trennt das Signal vom Testnamen, den libtest ohne Zeilenende ausgibt.
    #[test]
    fn auftragskind() -> std::io::Result<()> {
        let Some(pfad) = std::env::var_os(FREIGABE_ENV) else {
            return Ok(());
        };
        let freigabe = Path::new(&pfad);
        let mut ausgabe = std::io::stdout().lock();
        writeln!(ausgabe, "\nNeuroSchlopf: Reservierung abgeschlossen")?;
        ausgabe.flush()?;
        drop(ausgabe);
        let start = std::time::Instant::now();
        while !freigabe.try_exists()? {
            if start.elapsed() >= std::time::Duration::from_secs(45) {
                return Err(std::io::Error::other("Freigabe der Neuro-Antwort fehlt"));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Ok(())
    }

    fn starter(programm: &Path, art: Art, wurzel: &Path) -> Command {
        let mut befehl = Command::new(programm);
        befehl.args([
            "--exact",
            "werkbank::neuro_vorrang_tests::auftragskind",
            "--nocapture",
        ]);
        if art == Art::NeuroFrage {
            befehl.env(FREIGABE_ENV, wurzel.join(FREIGABE_DATEI));
        } else {
            befehl.env_remove(FREIGABE_ENV);
        }
        befehl
    }

    #[test]
    fn papiertag_startet_waehrend_neuro_auf_die_antwort_wartet() -> Result<(), String> {
        use std::time::{Duration, Instant};

        let wurzel =
            std::env::temp_dir().join(format!("depot-neuro-vorrang-{}", crate::neues_token()));
        fs::create_dir_all(wurzel.join("daten")).map_err(|e| e.to_string())?;
        let programm = std::env::current_exe().map_err(|e| e.to_string())?;
        let d = Arc::new(Dienst::neu(
            wurzel.clone(),
            String::new(),
            Box::new(move |art, ort| starter(&programm, art, ort)),
            crate::lagerechner(Arc::new(crate::System)),
        ));
        let jetzt = Zeitpunkt::lies("2026-11-20T07:00:00Z").ok_or("Uhrzeit")?;
        let neuro = d
            .neuro_starten(&wurzel.join("probe.json"), BeraterId::Maus, false)
            .map_err(|e| e.to_string())?
            .ok_or("NeuroSchlopf startet nicht")?;
        d.einreihen(Art::Papier, Anlass::Hand)?;
        assert!(d.schritt(jetzt).is_none());
        let verfolge = Arc::clone(&d);
        let startfrist = Duration::from_secs(10);
        let warten = std::thread::spawn(move || verfolge.neuro_verfolgen(neuro, startfrist));
        let warte_seit = Instant::now();
        while d.neuro_wartet().is_none() && warte_seit.elapsed() < startfrist {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(d.neuro_wartet(), Some(BeraterId::Maus));
        assert!(crate::betriebsleiste(&d, jetzt).contains("data-denkt=\"maus\""));
        let live_waehrend_der_frage = crate::live_inhalt(&d, jetzt);
        let (nr, papier) = d
            .schritt(jetzt)
            .ok_or("Papiertag wartet auf NeuroSchlopf")?;
        let zeit = || Zeitpunkt::lies("2026-11-20T07:00:01Z");
        d.verfolge(nr, papier, zeit);
        let maus_wartet = d.neuro_wartet();
        let papier_fertig = d
            .sperre()
            .verlauf
            .front()
            .is_some_and(|a| a.nr == nr && a.erfolg == Some(true));
        fs::write(wurzel.join(FREIGABE_DATEI), b"").map_err(|e| e.to_string())?;
        assert_eq!(
            warten
                .join()
                .map_err(|_| "NeuroSchlopf-Faden abgebrochen")?,
            (Some(0), true)
        );
        assert!(papier_fertig);
        assert_eq!(maus_wartet, Some(BeraterId::Maus));
        assert!(d.neuro_wartet().is_none());
        assert!(live_waehrend_der_frage.contains("Wartet auf die Antwort von Maus."));
        assert!(
            live_waehrend_der_frage.contains(
                "Beantwortet eine Frage von NeuroSchlopf. Danach vorgemerkt · Papiertag."
            )
        );
        assert!(!crate::live_inhalt(&d, jetzt).contains("Wartet auf die Antwort von Maus."));
        fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// Nur das beim Dienstbau gebundene Programm im privaten Modellordner oder neben dem Dienst.
/// Der Windows-Aufseher beendet seine Prozessgruppe beim Schließen des Job-Handles.
pub(crate) fn modellschritt(
    ort: &Path,
    op: &str,
    erlaubt: impl Fn() -> bool,
) -> Result<(), String> {
    let sha = crate::waechter::neuro::bindung().ok_or("Modellprogramm fehlt")?;
    if !cfg!(windows) || !matches!(op, "train" | "rank") || !erlaubt() {
        return Err("Modelllauf gesperrt".into());
    }
    let exe = match crate::waechter::neuro::programm(sha) {
        Some(p) => p,
        None => std::env::current_exe()
            .map_err(|e| e.to_string())?
            .with_file_name("depot-neuro-worker.exe"),
    };
    let mut optionen = OpenOptions::new();
    optionen.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        optionen.share_mode(1);
    }
    let datei = optionen.open(&exe).map_err(|e| e.to_string())?;
    if !fs::symlink_metadata(&exe).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024 * 1024)
        || depot_kern::abdruck::sha256_hex(&fs::read(&exe).map_err(|e| e.to_string())?) != sha
    {
        return Err("Modellprogramm nicht bestätigt".into());
    }
    let eingabe =
        fs::File::open(ort.join(format!("{op}-eingabe.json"))).map_err(|e| e.to_string())?;
    if !eingabe.metadata().is_ok_and(|m| m.len() <= 1_048_576) || !erlaubt() {
        return Err("Modelleingabe gesperrt".into());
    }
    let ausgabe =
        fs::File::create_new(ort.join(format!("{op}-antwort.json"))).map_err(|e| e.to_string())?;
    let mut befehl = crate::programmstand::programmbefehl(&exe, ort, &["supervise", op]);
    befehl
        .env_clear()
        .env("DEPOT_NEURO_GRUPPENZEIT", "1")
        .env(
            "SystemRoot",
            std::env::var_os("SystemRoot").ok_or("Windows-Ordner fehlt")?,
        )
        .arg(ort.join("modell"))
        .stdin(eingabe)
        .stdout(ausgabe)
        .stderr(Stdio::null());
    let kind = befehl.spawn().map_err(|e| e.to_string())?;
    drop(datei);
    modell_ueberwachen(kind, erlaubt)
}

fn modell_ueberwachen(mut kind: Child, erlaubt: impl Fn() -> bool) -> Result<(), String> {
    while erlaubt() {
        match kind.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => return Err("Modellprozess fehlgeschlagen".into()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => break,
        }
    }
    kind.kill().map_err(|e| e.to_string())?;
    kind.wait().map_err(|e| e.to_string())?;
    Err("Modellprozess angehalten".into())
}

#[cfg(test)]
mod modelltests {
    use super::*;
    #[test]
    fn aufseher_stoppt_bei_aus() -> Result<(), String> {
        if std::env::var_os("DEPOT_TEST_AUFSEHER").is_some() {
            std::thread::sleep(std::time::Duration::from_secs(8));
            return Ok(());
        }
        let mut befehl = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
        let kind = befehl
            .args(["--exact", "werkbank::modelltests::aufseher_stoppt_bei_aus"])
            .env("DEPOT_TEST_AUFSEHER", "1")
            .spawn()
            .map_err(|e| e.to_string())?;
        assert_eq!(
            modell_ueberwachen(kind, || false),
            Err("Modellprozess angehalten".into())
        );
        Ok(())
    }
}
