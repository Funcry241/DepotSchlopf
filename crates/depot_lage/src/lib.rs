//! DepotSchlopf – das Lagebild: was gerade gilt, was fuer den naechsten Papiertag fehlt, wie das
//! Papierdepot steht, wie viel KI-Budget uebrig ist und was Dachs und Maus begruendet haben.
//!
//! Reine Auswertung: kein Netz, keine Uhr, kein Schreiben. Der Aufrufer oeffnet das Journal und
//! nennt Uhrzeit und den Stand der Schluessel; das Lagebild rechnet daraus mit denselben
//! Funktionen, mit denen Papiertag und Kostenschutz entscheiden (`depot_sim::kurse_von_heute`,
//! `depot_sim::tageslage`, `depot_ki::pruefe`). Anzeige und Schutz sehen so denselben Stand
//! (D16). Grenzen und Budgets werden nur angezeigt; sie aendern sich nur ueber die Freigabe.
//! `mit_journal` und `mit_lesecache` lesen unter geteilter Sperre. Nur für die
//! Darstellung darf `mit_anzeigecache` bei einer Schreibsperre einen geprüften,
//! unveränderten Stand verwenden. Die Wiederherstellung bleibt dem Schreiber vorbehalten.

#![forbid(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

pub mod belegauswahl;
pub mod belegauswahl_neuro;
pub mod betrieb;
/// Das Anbieterprotokoll, fuer die Oberflaeche.
pub use depot_journal::{abrufkontingent, anbieter, gespraeche, kurssperre};
pub use depot_sim::ausfuehrung;
pub use depot_sim::blindpruefung;
pub use depot_sim::kernanlage;
pub use depot_sim::papiervergleich;
mod budget;
mod depot;
pub use depot_sim::schlopfmodell::kandidaten::{
    Fall as NeuroFragefall, neue_faelle as neuro_fragefaelle,
};
pub use depot_sim::schlopfmodell::{
    OffeneThese, Thesenpruefung, letzte_thesenpruefungen as schlopfmodell_thesenpruefungen,
    nachricht_wertnennungen, offene_thesen,
};
pub mod depotverlauf;
pub mod diagramm;
pub mod ereignisfolge;
pub mod handelsergebnis;
pub mod handelsvergleich;
pub mod html;
pub mod ki_kostenschaetzung;
pub mod leerlauf;
pub mod lernbilanz;
pub use depot_sim::{kandidatenschatten, schattenkandidaten};
pub mod messlatte;
pub mod reife;
pub mod relevanzmessung;
pub use depot_sim::rueckschau;
pub mod tage;
pub mod vergleich;
pub mod vetoschatten;
pub mod wiederanlauf;
mod zugang;

pub use betrieb::{AnbieterHinweis, Betrieb, SchluesselStand};
pub use budget::{BudgetStatus, KiBudget, ki_budget, ki_budget_mit_einstellung, mit_verbrauch};
pub use depot::{
    AuftragZeile, DepotLage, Position, Tagesergebnis, TopfLage, auftrag_zeile,
    letzter_tagesschluss, zustand_text,
};

pub use depot_sim::splitumbuchung::xetra_bestaetigen as xetra_split_bestaetigen;

/// Derselbe Depotstand wie in Live, aus dem bereits geprüften Journal.
pub fn depotstand(stand: &Stand, werte: &[Wert]) -> DepotLage {
    depot::depot_lage(stand, werte)
}
/// Summe der vor dem ersten Handel belegten Einlagen; bei unvollständigen Altständen gilt
/// je eingerichtetem Topf das reguläre Papier-Startgeld.
pub fn startgeld(stand: &Stand) -> Option<Cent> {
    let summe = stand.toepfe().keys().try_fold(Cent::NULL, |summe, id| {
        summe.checked_add(stand.startgeld_je_topf(*id)?)
    });
    summe.or_else(|| {
        depot_sim::papierlauf::START_JE_TOPF.mal_stueck(u64::try_from(stand.toepfe().len()).ok()?)
    })
}

pub use depot_sim::papierlauf::{
    PapierFreigabeAngebot, PapierFreigabeFehler, papier_freigabe_angebot, papier_freigeben,
    papier_mindesteinsatz,
};
pub use depot_sim::vorbereitung::tag_jetzt as vorbereitungstag;

/// Genau die für die Papier-Vorbereitung sichtbaren Quellen, ohne Beraterantworten.
pub fn vorbereitungsbelege(
    stand: &depot_journal::Stand,
    jetzt: Zeitpunkt,
) -> Option<(depot_kern::Datum, Vec<String>)> {
    let tag = vorbereitungstag(jetzt)?;
    if depot_kern::liste::handelstag(tag)
        || stand
            .vorbereitungen()
            .iter()
            .any(|v| v.zeit.frankfurt_tag() == Some(tag))
    {
        return None;
    }
    let fuer = depot_sim::vorbereitung::naechster_handelstag(tag)?;
    let belege = depot_sim::vorbereitung::sichtbare_ereignisse(&depot_sim::weltbelege_am(
        stand, fuer, jetzt,
    ));
    (!belege.is_empty()).then_some((fuer, belege))
}
pub use depot_sim::vorschau::{
    hoechstkosten as simulationskosten, hoechstkosten_fuer as simulationskosten_fuer,
    pruefe_budget as pruefe_simulationsbudget,
};
pub use tage::{KiBeitrag, TagErgebnis, TagStand};
pub use zugang::{
    DatenprobeFehler, PAPIERKONTO, anbieterprotokoll, ki_halt, mit_anzeigecache, mit_journal,
    mit_journal_und_eintraegen, mit_lesecache, sperrdateien, update_datenprobe,
};

use depot_journal::Stand;
use depot_journal::anbieter::{Eintrag, Wer};
use depot_kern::liste::{self, Wert, als_universum, beobachtungsliste};
use depot_kern::{BeraterId, Boerse, Cent, Datum, Grenzen, Zeitpunkt};
use depot_ki::KiGrenzen;
use depot_regelwerk::{waehle_morgenwerte, waehle_tageswerte};
use depot_sim::{LaufFehler, Tageslage, kurse_von_heute, morgenkurse, tageskurse, tageslage};
use std::fmt::Write as _;

/// Wie das Journal zu erreichen war.
#[derive(Clone, Copy, Debug)]
pub enum Zugang<'a> {
    /// Keine Spur eines Datenbestands: weder Journal noch Vermerk noch Papierkonto.
    NichtEingerichtet,
    /// Ein Lauf hat das Journal gerade offen.
    Belegt,
    /// Das Journal laesst sich nicht oeffnen; der Text sagt warum. Jeder Lauf haelt dann an.
    Fehler(&'a str),
    /// Geoeffnet und geprueft.
    Offen(&'a Stand),
}

/// Ob ein Schluessel in der Anmeldeinformationsverwaltung liegt. Der Schluessel selbst
/// erreicht das Lagebild nie.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hinterlegt {
    Ja,
    Nein,
    /// Hier nicht pruefbar, etwa ausserhalb von Windows.
    Unbekannt,
}

/// Was der Aufrufer von aussen beitraegt.
#[derive(Clone, Debug)]
pub struct Umgebung<'a> {
    /// Uhr des Rechners.
    pub jetzt: Zeitpunkt,
    pub journal: Zugang<'a>,
    /// Schluessel der Kursquelle (Alpha Vantage, Xetra).
    pub kursquelle: Hinterlegt,
    /// Schluessel der Kursquelle fuer die NYSE (Tiingo). Das Lagebild zeigt ihn nur, wenn die
    /// Liste einen Wert dieser Quelle hat.
    pub kursquelle_us: Hinterlegt,
    /// Schluessel je Berater; ohne Schluessel wird der Berater nicht gefragt.
    pub berater: [(BeraterId, Hinterlegt); 2],
    /// Liegengebliebene Sperrdateien unter `daten/` (abgebrochener frueherer Lauf).
    pub sperren: Vec<String>,
    /// Das Anbieterprotokoll (`daten/anbieter.txt`) und wie viele Zeilen unlesbar waren.
    pub anbieter: Vec<Eintrag>,
    pub anbieter_unlesbar: usize,
    /// Inhalt von `daten/ki.halt`, wenn die Datei liegt und lesbar ist.
    pub ki_halt: Option<String>,
}

/// Ampel eines Punktes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ampel {
    /// Erledigt oder bereit.
    Gut,
    /// Fehlt noch, ist aber normal und mit einem Schritt erledigt (etwa Kurse abrufen).
    Offen,
    /// Halt: Ein Mensch muss pruefen; kein Lauf geht weiter.
    Halt,
}

/// Was ein Punkt braucht, damit er gut wird. Die Oberflaeche macht daraus einen Knopf oder einen
/// Verweis auf die Einrichtung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Abhilfe {
    JournalEinrichten,
    SchluesselKursquelle,
    /// Schluessel der Kursquelle fuer die NYSE (Tiingo).
    SchluesselKursquelleUs,
    SchluesselBerater(BeraterId),
    /// Die Sperre des Kostenschutzes (`daten/ki.halt`) pruefen und gefuehrt aufheben.
    KostenschutzPruefen,
    /// Die Kurssperre (`daten/kurse.halt`) pruefen und gefuehrt aufheben.
    KurssperrePruefen,
    KurseAbrufen,
    TermineAbrufen,
    PapiertagStarten,
    Vorbereiten,
    /// Nur ein Mensch kann helfen: pruefen, was im Text steht.
    Pruefen,
    /// Abwarten, etwa bis ein laufender Schritt fertig ist oder das Budget wieder frei ist.
    Warten,
}

impl Abhilfe {
    /// Muss ein Mensch etwas einrichten oder pruefen, bevor der Betrieb vollstaendig ist?
    /// Nein nur fuer das, was Zeitplan oder Knopf ohnehin tun (Abrufe, Papiertag, Warten),
    /// und fuer die Schluessel der KIs: Ohne sie laeuft der Betrieb ohne KI weiter, das zeigt
    /// der Gesamtstatus eigens.
    pub fn braucht_menschen(self) -> bool {
        match self {
            Abhilfe::JournalEinrichten
            | Abhilfe::SchluesselKursquelle
            | Abhilfe::SchluesselKursquelleUs
            | Abhilfe::KostenschutzPruefen
            | Abhilfe::KurssperrePruefen
            | Abhilfe::Pruefen => true,
            Abhilfe::SchluesselBerater(_)
            | Abhilfe::KurseAbrufen
            | Abhilfe::TermineAbrufen
            | Abhilfe::Vorbereiten
            | Abhilfe::PapiertagStarten
            | Abhilfe::Warten => false,
        }
    }
}

/// Ein Punkt der Einrichtung oder Bereitschaft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Punkt {
    pub name: &'static str,
    pub ampel: Ampel,
    pub text: String,
    pub abhilfe: Option<Abhilfe>,
}

/// Eine Begruendung aus dem Journal: Vorschlag, Einwand, Veto oder Entscheidung des Rahmens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beitrag {
    pub datum: Datum,
    pub wer: String,
    pub text: String,
}

/// Eine festgeschriebene Grenze zur Anzeige. Sie gilt; aendern laesst sie sich nur ueber die
/// Grenzfreigabe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grenzwert {
    pub name: &'static str,
    pub wert: String,
}

/// Schaltzustand und heutige Aufrufe der kostenlosen Gemini-Zuarbeit.
#[derive(Clone, Copy, Debug)]
pub struct GeminiBudget {
    pub an: bool,
    pub aufrufe: Option<usize>,
    pub limit: Option<usize>,
}

impl GeminiBudget {
    pub fn kontingent_text(self) -> String {
        let anzahl = match (self.aufrufe, self.limit) {
            (Some(n), Some(limit)) => format!("{n} von {limit}"),
            (None, Some(limit)) => format!("unbekannt von {limit}"),
            (_, None) => return "Tageslimit unlesbar · Aufrufe pausiert".into(),
        };
        if self.an {
            format!("Aufrufe heute {anzahl} · 0 €")
        } else {
            format!("Aufrufe heute {anzahl} · Gratis-Projekt aus")
        }
    }
}

/// Vorhandene Abrufbelege für die Ersteinrichtung, unabhängig vom Handelstag.
#[derive(Clone, Debug, Default)]
pub struct Datenbelege {
    pub kurse: Vec<Boerse>,
    pub termine: bool,
    pub nachrichten: bool,
}

impl Datenbelege {
    fn aus_journal(journal: Zugang<'_>) -> Self {
        let Zugang::Offen(s) = journal else {
            return Self::default();
        };
        let kurse = liste::boersen()
            .into_iter()
            .filter(|&boerse| {
                s.kurse()
                    .iter()
                    .rev()
                    .any(|k| liste::boerse_von(k.isin()) == Some(boerse))
            })
            .collect();
        Self {
            kurse,
            termine: !s.termine().is_empty(),
            nachrichten: !s.nachrichten().is_empty(),
        }
    }
}

/// Das ganze Lagebild.
#[derive(Clone, Debug)]
pub struct Lagebild {
    pub jetzt: Zeitpunkt,
    /// Gesamturteil fuer den naechsten Papiertag: die schlechteste Ampel der Punkte.
    pub gesamt: Ampel,
    /// Ein Satz: was als Naechstes geschieht oder fehlt.
    pub naechster_schritt: String,
    pub punkte: Vec<Punkt>,
    pub datenbelege: Datenbelege,
    pub budget: Vec<KiBudget>,
    pub gemini_budget: Option<GeminiBudget>,
    pub wiederanlauf: Option<wiederanlauf::Diagnose>,
    pub depot: Option<DepotLage>,
    /// Der bestätigte Journalstand bietet eine ausdrückliche Papierfreigabe an.
    pub papierfreigabe_offen: bool,
    pub(crate) ausstiegsplaene: Vec<(
        depot_kern::TopfId,
        depot_kern::Isin,
        depot_sim::Ausstiegsplan,
        u32,
    )>,
    /// Neueste zuerst.
    pub gespraech: Vec<Beitrag>,
    pub grenzen: Vec<Grenzwert>,
    /// Gesamtstatus: bereit, ohne KI, pausiert oder Eingriff noetig.
    pub betrieb: Betrieb,
    pub ki_kontakte: Vec<String>,
    /// Stand jedes Schluessels.
    pub schluessel: Vec<(Wer, SchluesselStand)>,
    /// Die letzten Handelstage seit dem ersten Papiertag, neueste zuerst.
    pub tage: Vec<TagErgebnis>,
    beratungsanlaesse: Vec<(depot_kern::TopfId, String)>,
    pub vorbereitung: Option<depot_journal::Vorbereitung>,
    pub(crate) fruehere_vorbereitung: Vec<FruehereVorbereitung>,
    /// Auswertung der aufgelösten Prognosen je Berater und gesamt (#114). Ein Hinweis, nie
    /// eine Regel.
    pub prognosen: Vec<(String, String)>,
    pub messlatte: Vec<messlatte::MesslatteTopf>,
}

/// Je Berater und gesamt: wie viele Prognosen eingetroffen sind, gegen „steigt immer“.
fn prognose_auswertung(s: &depot_journal::Stand) -> Vec<(String, String)> {
    let offen = s
        .weltprognosen()
        .iter()
        .filter(|p| !s.aufloesungen().iter().any(|a| a.zu(p)))
        .count();
    let mut aus: Vec<(String, String)> = [
        ("Dachs", Some(BeraterId::Dachs)),
        ("Maus", Some(BeraterId::Maus)),
        ("Gesamt", None),
    ]
    .into_iter()
    .filter_map(|(name, b)| {
        depot_journal::werte_aus(s.weltprognosen(), s.aufloesungen(), b)
            .map(|a| (name.to_string(), a.hinweis()))
    })
    .collect();
    if offen > 0 {
        aus.push((
            "Offen".into(),
            format!("{offen} Prognosen warten auf ihren Zieltag"),
        ));
    }
    aus
}

/// So viele Beitraege zeigt das Lagebild hoechstens.
pub const GESPRAECH_MAX: usize = 60;

/// `TT.MM.JJJJ`.
pub fn datum_text(d: Datum) -> String {
    format!("{:02}.{:02}.{}", d.tag(), d.monat(), d.jahr())
}

/// Ortszeit in Frankfurt: Tag, Stunde, Minute, Sekunde und Zone, wie der Kalender des Kerns sie
/// umrechnet. `None` fuer die doppelt vorkommende Stunde im Oktober.
pub fn ortszeit(z: Zeitpunkt) -> Option<(Datum, u8, u8, u8, &'static str)> {
    for (stunden, zone) in [(1_i64, "MEZ"), (2, "MESZ")] {
        let ort = stunden
            .checked_mul(3_600)
            .and_then(|s| z.sekunden().checked_add(s))
            .and_then(Zeitpunkt::aus_sekunden);
        if let Some(ort) = ort
            && let (Some(d), Some((h, m, s))) = (ort.datum(), ort.uhrzeit())
            && Zeitpunkt::frankfurt(d, h, m, s) == Some(z)
        {
            return Some((d, h, m, s, zone));
        }
    }
    None
}

/// Ortszeit in Frankfurt als Text; eine doppelt vorkommende Stunde steht in UTC.
pub fn zeit_text(z: Zeitpunkt) -> String {
    if let Some((d, h, m, _, zone)) = ortszeit(z) {
        return format!("{} {h:02}:{m:02} {zone}", datum_text(d));
    }
    match (z.datum(), z.uhrzeit()) {
        (Some(d), Some((h, m, _))) => format!("{} {h:02}:{m:02} UTC", datum_text(d)),
        _ => z.to_string(),
    }
}

fn halt_text(e: LaufFehler) -> String {
    match e {
        LaufFehler::Halt(t) | LaufFehler::SchutzUngewiss(t) => t,
    }
}

fn punkt(name: &'static str, ampel: Ampel, text: String, abhilfe: Option<Abhilfe>) -> Punkt {
    Punkt {
        name,
        ampel,
        text,
        abhilfe,
    }
}

fn journal_punkt(z: Zugang<'_>) -> Punkt {
    let name = "Journal";
    match z {
        Zugang::NichtEingerichtet => punkt(
            name,
            Ampel::Offen,
            "Noch nicht eingerichtet.".into(),
            Some(Abhilfe::JournalEinrichten),
        ),
        Zugang::Belegt => punkt(
            name,
            Ampel::Offen,
            "Ein Lauf hat das Journal gerade offen; das Lagebild folgt danach.".into(),
            Some(Abhilfe::Warten),
        ),
        Zugang::Fehler(t) => punkt(
            name,
            Ampel::Halt,
            format!("Nicht lesbar: {t}"),
            Some(Abhilfe::Pruefen),
        ),
        Zugang::Offen(s) => punkt(
            name,
            Ampel::Gut,
            format!(
                "Eingerichtet und geprüft, {} Kursbelege, {} Termine.",
                s.kurse().len(),
                s.aktuelle_termine().len()
            ),
            None,
        ),
    }
}

fn schluessel_punkt(name: &'static str, st: SchluesselStand, abhilfe: Abhilfe) -> Punkt {
    match st {
        SchluesselStand::Geprueft(_) | SchluesselStand::Hinterlegt => {
            punkt(name, Ampel::Gut, format!("Schlüssel {}.", st.text()), None)
        }
        SchluesselStand::Fehlt => {
            punkt(name, Ampel::Offen, "Schlüssel fehlt.".into(), Some(abhilfe))
        }
        SchluesselStand::Abgelehnt(_) => punkt(
            name,
            Ampel::Halt,
            format!(
                "Schlüssel {}: Die Quelle nimmt ihn nicht an. Bitte neu hinterlegen.",
                st.text()
            ),
            Some(abhilfe),
        ),
        SchluesselStand::Unbekannt => punkt(
            name,
            Ampel::Offen,
            "Hier nicht prüfbar (nur unter Windows).".into(),
            None,
        ),
    }
}

fn berater_name(b: BeraterId) -> &'static str {
    match b {
        BeraterId::Dachs => Wer::Dachs.anzeigename(),
        BeraterId::Maus => Wer::Maus.anzeigename(),
    }
}

fn berater_punkt(b: BeraterId, st: SchluesselStand, hinweis: Option<AnbieterHinweis>) -> Punkt {
    let name = berater_name(b);
    let abhilfe = Some(Abhilfe::SchluesselBerater(b));
    let mut p = match st {
        SchluesselStand::Geprueft(_) | SchluesselStand::Hinterlegt => {
            punkt(name, Ampel::Gut, format!("Schlüssel {}.", st.text()), None)
        }
        SchluesselStand::Fehlt => punkt(
            name,
            Ampel::Offen,
            "Nicht angebunden: wird nicht gefragt, der Papiertag läuft ohne ihn.".into(),
            abhilfe,
        ),
        SchluesselStand::Abgelehnt(_) => punkt(
            name,
            Ampel::Offen,
            format!(
                "Schlüssel {}: Der Anbieter nimmt ihn nicht an; der Papiertag läuft ohne ihn. \
                 Bitte neu hinterlegen.",
                st.text()
            ),
            abhilfe,
        ),
        SchluesselStand::Unbekannt => punkt(
            name,
            Ampel::Offen,
            "Hier nicht prüfbar (nur unter Windows).".into(),
            None,
        ),
    };
    if let Some(h) = hinweis {
        p.ampel = p.ampel.max(Ampel::Offen);
        p.text = format!("{} {}", p.text, h.text());
    }
    p
}

/// Kurse, Termine und Tageslage aus dem Journal, genau wie der Papiertag sie prueft.
fn tag_punkte(s: &Stand, heute: Datum, jetzt: Zeitpunkt, werte: &[Wert], punkte: &mut Vec<Punkt>) {
    if geschlossen(s, heute, punkte) {
        return;
    }
    let universum = als_universum(werte);
    let morgen = s.wissensstichtag(heute).unwrap_or(jetzt);
    let morgen = liste::morgenlauf(morgen).then_some(morgen);
    let kurse = if let Some(start) = morgen {
        morgenkurse(s, &universum, start)
    } else {
        kurse_von_heute(s, &universum, heute)
    };
    let kurse_heute = match kurse {
        Ok(k) => {
            let wahl = if let Some(start) = morgen {
                waehle_morgenwerte(
                    &Grenzen::standard(),
                    &universum,
                    &s.gehalten(),
                    start,
                    &k.heute,
                    &k.vortag,
                )
            } else {
                waehle_tageswerte(
                    &Grenzen::standard(),
                    &universum,
                    &s.gehalten(),
                    k.handelstag,
                    &k.heute,
                    &k.vortag,
                )
            };
            kurs_punkt(&k, &wahl, morgen.is_some(), punkte);
            true
        }
        Err(e) => {
            let text = match tageskurse(s, &universum) {
                Ok(k) => format!(
                    "Noch keine Kurse von heute ({}); jüngste belegte Kurse vom {}. Abruf nach \
                     17:35 Uhr.",
                    datum_text(heute),
                    datum_text(k.handelstag)
                ),
                Err(_) => halt_text(e),
            };
            punkte.push(punkt(
                "Schlusskurse",
                Ampel::Offen,
                text,
                Some(Abhilfe::KurseAbrufen),
            ));
            false
        }
    };
    let heute_ist = if kurse_heute {
        Heute::Kurse
    } else {
        Heute::OhneKurse
    };
    termin_und_tag(s, heute, &heute_ist, punkte);
}

fn kurs_sperrpunkt(
    k: &depot_sim::Tageskurse,
    gesperrt: &[depot_regelwerk::DatenFehler],
    mut text: String,
) -> Punkt {
    let werte = beobachtungsliste().unwrap_or_default();
    let gruende: Vec<_> = gesperrt
        .iter()
        .filter_map(|befund| {
            let isin = befund.isin()?;
            let grund = format!("{befund:?}");
            Some(format!(
                "{}: {}",
                depot::name(&werte, isin.als_str()),
                tage::befunde_text(std::iter::once(grund.as_str())).join("; ")
            ))
        })
        .collect();
    let _ = write!(
        text,
        " Gehaltener Wert gesperrt: {}. Keine freiwilligen Aufträge im betroffenen Topf.",
        gruende.join("; ")
    );
    let ohne_vergleich = gesperrt
        .iter()
        .filter_map(depot_regelwerk::DatenFehler::isin)
        .any(|isin| k.vortag.eintrag(isin).is_none());
    if ohne_vergleich {
        text.push_str(" Ohne Vergleichskurs ist das Depot nicht bewertbar.");
        punkt(
            "Schlusskurse",
            Ampel::Halt,
            text,
            Some(Abhilfe::KurseAbrufen),
        )
    } else {
        punkt("Schlusskurse", Ampel::Offen, text, None)
    }
}

fn kurs_punkt(
    k: &depot_sim::Tageskurse,
    wahl: &depot_regelwerk::Tageswerte,
    morgen: bool,
    punkte: &mut Vec<Punkt>,
) {
    // Faellt der Zyklus aus, zaehlen auch die Gruende der ausgelassenen Kandidaten:
    // Ohne sie hiesse es nur „kein Wert mit gültigem Kurs“.
    let befunde: Vec<_> = if wahl.fehler.is_empty() {
        Vec::new()
    } else {
        wahl.fehler
            .iter()
            .chain(&wahl.ausgelassen)
            .filter(|b| **b != depot_regelwerk::DatenFehler::KeinWertHandelbar)
            .cloned()
            .collect()
    };
    if wahl.fehler.is_empty() {
        let mut text = if morgen {
            let tage: std::collections::BTreeSet<_> = wahl
                .universum
                .instrumente()
                .iter()
                .filter(|w| !wahl.gesperrt.iter().any(|f| f.isin() == Some(&w.isin)))
                .filter_map(|w| k.heute.eintrag(&w.isin).map(depot_kern::Kurs::handelstag))
                .collect();
            let tage: Vec<_> = tage.into_iter().map(datum_text).collect();
            format!(
                "Bezugstag: {} · Abruf {}.",
                tage.join(", "),
                zeit_text(k.heute.stand())
            )
        } else {
            format!(
                "Vom {} belegt und geprüft, Abruf {}.",
                datum_text(k.handelstag),
                zeit_text(k.heute.stand())
            )
        };
        if !wahl.ausgelassen.is_empty() {
            let roh: Vec<String> = wahl.ausgelassen.iter().map(|b| format!("{b:?}")).collect();
            let _ = write!(
                text,
                " Heute nicht handelbar, der Papiertag läuft ohne sie: {}.",
                tage::befunde_text(roh.iter().map(String::as_str)).join("; ")
            );
        }
        if !wahl.gesperrt.is_empty() {
            punkte.push(kurs_sperrpunkt(k, &wahl.gesperrt, text));
            return;
        }
        punkte.push(punkt("Schlusskurse", Ampel::Gut, text, None));
    } else {
        let roh: Vec<String> = befunde.iter().map(|b| format!("{b:?}")).collect();
        // Zu alte Kurse heilt kein neuer Abruf am selben Abend: Er laege noch spaeter.
        let nur_zu_alt = befunde
            .iter()
            .all(|b| matches!(b, depot_regelwerk::DatenFehler::KursZuAlt(_)));
        let (rat, abhilfe) = if morgen && nur_zu_alt {
            (
                " Ein neuer Abruf im Morgenfenster kann helfen.",
                Some(Abhilfe::KurseAbrufen),
            )
        } else if nur_zu_alt {
            (
                " Ein neuer Abruf hilft heute nicht, er läge noch später. Morgen \
                 rechtzeitig nach 17:35 abrufen (Zeitplan an, Rechner wach).",
                None,
            )
        } else {
            ("", Some(Abhilfe::KurseAbrufen))
        };
        punkte.push(punkt(
            "Schlusskurse",
            Ampel::Offen,
            format!(
                "Vom {} belegt, Abruf {}. Die Prüfung meldet: {}. Der Papiertag liefe \
                 ohne Fragen an die Berater und ohne Handel.{rat}",
                datum_text(k.handelstag),
                zeit_text(k.heute.stand()),
                tage::befunde_text(roh.iter().map(String::as_str)).join("; ")
            ),
            abhilfe,
        ));
    }
}

/// Handelt heute keine Boerse der Liste, sagen Schlusskurse und Papiertag das, und es wird
/// nichts verlangt. `true` in diesem Fall.
fn geschlossen(s: &Stand, heute: Datum, punkte: &mut Vec<Punkt>) -> bool {
    if liste::handelstag(heute) {
        return false;
    }
    let grund = liste::feiertag(heute).unwrap_or_else(|| "Wochenende".into());
    punkte.push(punkt(
        "Schlusskurse",
        Ampel::Gut,
        format!("Heute handelt keine Börse der Liste ({grund}): kein Abruf nötig."),
        None,
    ));
    termin_und_tag(s, heute, &Heute::Geschlossen(grund), punkte);
    true
}

/// Was heute fuer den Papiertag vorliegt.
enum Heute {
    Kurse,
    OhneKurse,
    /// Keine Boerse der Liste handelt, mit Grund.
    Geschlossen(String),
}

/// Termine und Tageslage.
fn termin_und_tag(s: &Stand, heute: Datum, kurse_heute: &Heute, punkte: &mut Vec<Punkt>) {
    let termine = s.aktuelle_termine();
    let letzter = termine.values().map(|t| t.abruf()).max();
    punkte.push(match letzter {
        Some(z) => punkt(
            "Termine",
            Ampel::Gut,
            format!(
                "{} Termine belegt, zuletzt abgerufen {}.",
                termine.len(),
                zeit_text(z)
            ),
            None,
        ),
        None => punkt(
            "Termine",
            Ampel::Offen,
            "Noch keine Termine belegt.".into(),
            Some(Abhilfe::TermineAbrufen),
        ),
    });
    punkte.push(match (tageslage(s, heute), kurse_heute) {
        (Ok(Tageslage::WartetAufWiederanlauf), _) => punkt(
            "Papiertag",
            Ampel::Halt,
            "Notbremse aktiv. Der nächste Papiertag prüft den automatischen Wiederanlauf.".into(),
            None,
        ),
        (Ok(Tageslage::NurSchutzverkaeufe), _) => punkt(
            "Papiertag",
            Ampel::Halt,
            "Notbremse aktiv. Schutzverkäufe für den verbleibenden Bestand laufen weiter.".into(),
            Some(Abhilfe::Pruefen),
        ),
        (Ok(Tageslage::Abgeschlossen(d)), _) => punkt(
            "Papiertag",
            Ampel::Gut,
            format!("Der Papiertag {} ist abgeschlossen.", datum_text(d)),
            None,
        ),
        (Ok(Tageslage::Offen), Heute::Geschlossen(g)) => punkt(
            "Papiertag",
            Ampel::Gut,
            format!("Heute kein Papiertag: Börse geschlossen ({g})."),
            None,
        ),
        (Ok(Tageslage::Offen), Heute::Kurse) => punkt(
            "Papiertag",
            Ampel::Offen,
            format!(
                "Der Papiertag {} kann laufen. Der Kontowächter gleicht beim Start mit dem \
                 Papierkonto ab.",
                datum_text(heute)
            ),
            Some(Abhilfe::PapiertagStarten),
        ),
        (Ok(Tageslage::Offen), Heute::OhneKurse) => punkt(
            "Papiertag",
            Ampel::Offen,
            "Wartet auf die Kurse von heute.".into(),
            Some(Abhilfe::Warten),
        ),
        (Err(e), _) => punkt(
            "Papiertag",
            Ampel::Halt,
            halt_text(e),
            Some(Abhilfe::Pruefen),
        ),
    });
}

fn budget_punkt(b: &KiBudget) -> Option<Punkt> {
    match &b.status {
        BudgetStatus::Gesperrt(t) => Some(punkt(
            berater_name(b.berater),
            Ampel::Halt,
            format!("KI-Kassenbuch gesperrt: {t}"),
            Some(Abhilfe::Pruefen),
        )),
        _ => None,
    }
}

fn naechster_schritt(punkte: &[Punkt]) -> String {
    if let Some(p) = punkte.iter().find(|p| p.ampel == Ampel::Halt) {
        return format!("Halt – {}: {}", p.name, p.text);
    }
    let erster = |a: Abhilfe| punkte.iter().find(|p| p.abhilfe == Some(a));
    for a in [
        Abhilfe::JournalEinrichten,
        Abhilfe::SchluesselKursquelle,
        Abhilfe::SchluesselKursquelleUs,
        Abhilfe::KurseAbrufen,
        Abhilfe::PapiertagStarten,
        Abhilfe::Warten,
    ] {
        if let Some(p) = erster(a) {
            return format!("{}: {}", p.name, p.text);
        }
    }
    "Alles erledigt. Der nächste Papiertag folgt nach dem Abruf der Kurse.".into()
}

fn bp(wert: i64) -> String {
    let ganz = wert.checked_div(100).unwrap_or(0);
    let rest = wert.checked_rem(100).unwrap_or(0).unsigned_abs();
    if rest == 0 {
        format!("{ganz} %")
    } else {
        format!("{ganz},{rest:02} %")
    }
}

/// Die festgeschriebenen Grenzen und KI-Budgets zur Anzeige.
pub fn grenzwerte() -> Vec<Grenzwert> {
    let g = Grenzen::standard();
    let k = KiGrenzen::standard();
    let w = |name, wert| Grenzwert { name, wert };
    vec![
        w("Höchstanteil je Wert", bp(g.max_anteil_bp())),
        w("Höchstens Werte je Topf", g.max_werte().to_string()),
        w("Orders je Topf und Tag", g.max_orders_je_topf().to_string()),
        w("Mindestorder", budget::euro(g.min_order())),
        w("Umschlag je Tag höchstens", bp(g.max_umschlag_bp())),
        w("Halt bei Tagesverlust", bp(g.tagesverlust_bp())),
        w("Notbremse unter Höchststand", bp(g.notbremse_bp())),
        w(
            "Papier-Sperre bei Gesamtverlust",
            bp(g.papier_gesamtverlust_bp()),
        ),
        w(
            "Kurshöchstalter",
            format!("{} Minuten", g.kurs_hoechstalter_s() / 60),
        ),
        w("Maximaler Kurssprung", bp(g.max_kurssprung_bp())),
        w("Maximaler Limitabstand", bp(g.limit_abstand_bp())),
        w(
            "Papiergebühr je Order",
            format!(
                "{} vom Volumen, mindestens {}, plus {} Börsengebühr",
                bp(g.gebuehren().prozent_bp()),
                g.gebuehren().minimum(),
                g.gebuehren().boersengebuehr()
            ),
        ),
        w(
            "Gemini-Aufrufe je Tag",
            depot_kern::gemini::TAGESGRENZE.to_string(),
        ),
        w(
            "ETFs",
            if g.etf_freigegeben() {
                "freigegeben".into()
            } else {
                "gesperrt".into()
            },
        ),
        w(
            "KI-Aufrufe je KI und Tag",
            k.aufrufe_je_zyklus()
                .saturating_mul(k.zyklen_je_tag())
                .to_string(),
        ),
        w(
            "KI-Aufrufe je KI und Monat",
            k.aufrufe_je_monat().to_string(),
        ),
        w(
            "KI-Kosten je KI und Monat",
            budget::euro(k.kosten_je_monat()),
        ),
        w("KI-Kosten je KI und Jahr", budget::euro(k.kosten_je_jahr())),
    ]
}

/// Ein Berater mit Schluesselstand und letztem Hinweis des Anbieters.
type BeraterLage = (BeraterId, SchluesselStand, Option<AnbieterHinweis>);

/// Punkte zu Schluesseln und Anbietern; dazu der Stand je Schluessel und je Berater.
fn schluessel_punkte(
    u: &Umgebung<'_>,
    punkte: &mut Vec<Punkt>,
) -> (Vec<(Wer, SchluesselStand)>, Vec<BeraterLage>) {
    let kursquelle = betrieb::schluessel_stand(u.kursquelle, &u.anbieter, Wer::Kursquelle);
    let mut schluessel = vec![(Wer::Kursquelle, kursquelle)];
    punkte.push(schluessel_punkt(
        Wer::Kursquelle.anzeigename(),
        kursquelle,
        Abhilfe::SchluesselKursquelle,
    ));
    let braucht_us = beobachtungsliste().is_ok_and(|l| {
        l.iter()
            .any(|w| liste::quelle(w.boerse) == liste::QUELLE_US)
    });
    if braucht_us {
        let st = betrieb::schluessel_stand(u.kursquelle_us, &u.anbieter, Wer::Tiingo);
        schluessel.push((Wer::Tiingo, st));
        punkte.push(schluessel_punkt(
            Wer::Tiingo.anzeigename(),
            st,
            Abhilfe::SchluesselKursquelleUs,
        ));
    }
    let mut hinweise = Vec::new();
    for (b, h) in u.berater {
        let wer = betrieb::wer_fuer(b);
        let st = betrieb::schluessel_stand(h, &u.anbieter, wer);
        let hinweis = betrieb::anbieter_hinweis(&u.anbieter, wer, u.jetzt);
        schluessel.push((wer, st));
        hinweise.push((b, st, hinweis));
        punkte.push(berater_punkt(b, st, hinweis));
    }
    if u.anbieter_unlesbar > 0 {
        punkte.push(punkt(
            "Anbieterprotokoll",
            Ampel::Offen,
            format!(
                "{} Zeilen in daten/anbieter.txt unlesbar; sie zählen in der Anzeige nicht. \
                 Der Kostenschutz hängt nicht daran.",
                u.anbieter_unlesbar
            ),
            None,
        ));
    }
    (schluessel, hinweise)
}

/// Je Sperrdatei im Datenordner ein Punkt.
fn sperr_punkte(u: &Umgebung<'_>, punkte: &mut Vec<Punkt>) {
    for s in &u.sperren {
        if s == "ki.halt" {
            punkte.push(kostenschutz_punkt(u.ki_halt.as_deref()));
            continue;
        }
        if s == depot_journal::kurssperre::KURSSPERRE {
            punkte.push(punkt(
                "Kurssperre",
                Ampel::Halt,
                format!(
                    "daten/{s} liegt: Ein Kursabruf endete aus Sicherheitsgründen (die Quelle gab \
                     den Schlüssel zurück). Kein Abruf und kein Papiertag, auch nicht von Hand, \
                     bis ein Mensch den Schlüssel geprüft und die Sperre in der Einrichtung \
                     aufgehoben hat."
                ),
                Some(Abhilfe::KurssperrePruefen),
            ));
            continue;
        }
        punkte.push(punkt(
            "Sperrdatei",
            Ampel::Halt,
            format!(
                "daten/{s} liegt: Ein Lauf hat angehalten oder ist abgebrochen. KI-Aufrufe bleiben \
                 gesperrt, bis ein Mensch geprüft und die Datei gelöscht hat."
            ),
            Some(Abhilfe::Pruefen),
        ));
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FruehereVorbereitung {
    fuer: Datum,
    antwort: depot_journal::VorbereitungsAntwort,
    beleg: Option<String>,
}

fn fruehere_einschaetzungen(
    letzte: &depot_journal::Vorbereitung,
    fruehere: &[depot_journal::Vorbereitung],
) -> Vec<FruehereVorbereitung> {
    let mut aus = Vec::new();
    for wer in [BeraterId::Dachs, BeraterId::Maus] {
        if letzte
            .antworten
            .iter()
            .any(|a| a.berater == wer && a.verwertbar)
        {
            continue;
        }
        if let Some((p, a)) = fruehere.iter().rev().find_map(|p| {
            p.antworten
                .iter()
                .find(|a| a.berater == wer && a.verwertbar)
                .map(|a| (p, a))
        }) {
            let beleg = a
                .prognose
                .as_ref()
                .and_then(|w| w.ereignis_nr.checked_sub(1))
                .and_then(|n| p.ereignisse.get(n))
                .cloned();
            aus.push(FruehereVorbereitung {
                fuer: p.fuer,
                antwort: a.clone(),
                beleg,
            });
        }
    }
    aus
}

fn beratungsanlass_am(stand: &Stand, heute: Datum) -> Vec<(depot_kern::TopfId, String)> {
    use depot_kern::TopfId;
    use depot_sim::anlass::{ANLASS, RUHETAG};
    [TopfId::A, TopfId::B]
        .into_iter()
        .filter_map(|id| {
            let prefix = format!("Topf {id:?}: ");
            let anlass = stand
                .begruendungen()
                .iter()
                .rev()
                .filter(|(datum, wer, _)| *datum == heute && wer == "Simulation")
                .filter_map(|(_, _, text)| text.strip_prefix(&prefix))
                .find(|text| *text == RUHETAG || text.starts_with(ANLASS))?;
            Some((id, anlass.to_owned()))
        })
        .collect()
}

fn ausstiegsplaene(
    journal: Zugang<'_>,
    heute: Option<Datum>,
) -> Vec<(
    depot_kern::TopfId,
    depot_kern::Isin,
    depot_sim::Ausstiegsplan,
    u32,
)> {
    if let (Zugang::Offen(stand), Some(heute)) = (journal, heute) {
        depot::faellige_ausstiegsplaene(stand, heute)
    } else {
        Vec::new()
    }
}

fn beraterbudgets(
    ki: &depot_journal::KiStand,
    anbieter: &[depot_journal::anbieter::Eintrag],
    heute: Datum,
    ki_einstellungen: Result<depot_kern::modelle::KiEinstellungen, &str>,
) -> Vec<KiBudget> {
    [BeraterId::Dachs, BeraterId::Maus]
        .into_iter()
        .map(|b| {
            let einstellung = ki_einstellungen.map(|e| match b {
                BeraterId::Dachs => e.dachs,
                BeraterId::Maus => e.maus,
            });
            mit_verbrauch(
                ki_budget_mit_einstellung(ki, b, heute, einstellung),
                anbieter,
                heute,
            )
        })
        .collect()
}

/// Rechnet das Lagebild.
pub fn lagebild(u: &Umgebung<'_>) -> Lagebild {
    lagebild_mit_ki_einstellungen(u, Ok(depot_kern::modelle::KiEinstellungen::default()))
}

pub fn lagebild_mit_ki_einstellungen(
    u: &Umgebung<'_>,
    ki_einstellungen: Result<depot_kern::modelle::KiEinstellungen, &str>,
) -> Lagebild {
    let mut punkte = vec![journal_punkt(u.journal)];
    sperr_punkte(u, &mut punkte);
    let (schluessel, hinweise) = schluessel_punkte(u, &mut punkte);
    let heute = u.jetzt.frankfurt_tag();
    let werte = beobachtungsliste();
    let mut budget = Vec::new();
    let mut depot_lage = None;
    let mut gespraech = Vec::new();
    let mut beratungsanlaesse = Vec::new();
    let mut tage = Vec::new();
    let mut vorbereitung = None;
    let mut fruehere_vorbereitung = Vec::new();
    let mut prognosen = Vec::new();
    let mut messlatte = Vec::new();
    match (u.journal, heute, &werte) {
        (Zugang::Offen(s), Some(heute), Ok(werte)) => {
            prognosen = prognose_auswertung(s);
            if let Some((letzte, fruehere)) = s.vorbereitungen().split_last() {
                fruehere_vorbereitung = fruehere_einschaetzungen(letzte, fruehere);
                vorbereitung = Some(letzte.clone());
            }
            tag_punkte(s, heute, u.jetzt, werte, &mut punkte);
            budget = beraterbudgets(s.ki(), &u.anbieter, heute, ki_einstellungen);
            punkte.extend(budget.iter().filter_map(budget_punkt));
            let depot = depot::depot_lage(s, werte);
            if let Some(vergleich) = &depot.vergleich {
                messlatte = messlatte::auswerten(s, werte, vergleich, &u.anbieter, heute);
            }
            depot_lage = Some(depot);
            tage = tage::tage(s, &als_universum(werte), &u.anbieter, heute);
            beratungsanlaesse = beratungsanlass_am(s, heute);
            gespraech = letzte_beitraege(s);
        }
        (_, None, _) => punkte.push(punkt(
            "Uhr",
            Ampel::Halt,
            "Die Uhr des Rechners liefert kein Datum.".into(),
            Some(Abhilfe::Pruefen),
        )),
        (_, _, Err(e)) => punkte.push(punkt(
            "Beobachtungsliste",
            Ampel::Halt,
            e.clone(),
            Some(Abhilfe::Pruefen),
        )),
        _ => {}
    }
    let gesamt = punkte.iter().map(|p| p.ampel).max().unwrap_or(Ampel::Gut);
    // Eingriff: jeder Halt und jede offene Voraussetzung, die nur ein Mensch erfuellen kann
    // (Maus zu #31: kein „vollständig bereit“ ohne Journal).
    let halt = punkte
        .iter()
        .filter(|p| {
            p.ampel == Ampel::Halt
                || (p.ampel == Ampel::Offen && p.abhilfe.is_some_and(Abhilfe::braucht_menschen))
        })
        .map(|p| format!("{}: {}", p.name, p.text))
        .collect();
    let kis: Vec<betrieb::KiLage> = hinweise
        .into_iter()
        .map(|(b, st, hinweis)| betrieb::KiLage {
            name: berater_name(b),
            schluessel: st,
            hinweis,
            budget: betrieb::budget_status(&budget, b),
        })
        .collect();
    let (betrieb, ki_kontakte) =
        betrieb::mit_kontakten(betrieb::betrieb(halt, &kis), &u.anbieter, &u.berater);
    Lagebild {
        jetzt: u.jetzt,
        gesamt,
        naechster_schritt: naechster_schritt(&punkte),
        punkte,
        datenbelege: Datenbelege::aus_journal(u.journal),
        budget,
        gemini_budget: None,
        wiederanlauf: None,
        depot: depot_lage,
        papierfreigabe_offen: matches!(u.journal, Zugang::Offen(s)
            if s.papier_freigabe_bargeld().is_some() && s.historischer_hoechststand().is_some()),
        ausstiegsplaene: ausstiegsplaene(u.journal, heute),
        gespraech,
        beratungsanlaesse,
        grenzen: grenzwerte(),
        betrieb,
        ki_kontakte,
        schluessel,
        tage,
        vorbereitung,
        fruehere_vorbereitung,
        prognosen,
        messlatte,
    }
}

fn letzte_beitraege(s: &Stand) -> Vec<Beitrag> {
    s.begruendungen()
        .iter()
        .rev()
        .take(GESPRAECH_MAX)
        .map(|(datum, wer, text)| Beitrag {
            datum: *datum,
            wer: wer.clone(),
            text: text.clone(),
        })
        .collect()
}

/// Die Sperre des Kostenschutzes: Halt mit dem Grund aus der Datei.
fn kostenschutz_punkt(inhalt: Option<&str>) -> Punkt {
    let grund = inhalt
        .and_then(|t| t.lines().next())
        .map_or_else(|| "Grund nicht lesbar".to_string(), str::to_string);
    punkt(
        "KI-Kostenschutz",
        Ampel::Halt,
        format!(
            "Beide KIs gesperrt: {grund}. Unter Einrichtung prüfen und die Sperre aufheben; \
             die Kostenprüfung gilt danach weiter für jeden Aufruf."
        ),
        Some(Abhilfe::KostenschutzPruefen),
    )
}

pub use depot_sim::schatten;

pub use depot_sim::topfgewichtung;
