//! Manuelle IBKR-Papierproben mit prüfbarer Transportschnittstelle.
//! Das Papierjournal belegt jeden Versuch mit dauerhafter Order-ID und Ausführungen.

mod beleg;
pub(crate) mod weg_v;
pub(crate) use beleg::{
    anwenden,
    echt::{Echtbeleg, anwenden as echt_anwenden},
};

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use depot_kern::ibkr_papier::kontonummer_gueltig;
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Boerse, Cent, Grenzen, Isin, Preis, Rundung, TopfId, Zeitpunkt};
use depot_regelwerk::papierprobe::kaufvolumen_passt;
use depot_regelwerk::{GenehmigterAuftrag, Richtung};
use sha2::{Digest, Sha256};

use crate::{
    Art, AuftragsBeleg, AuftragsZustand, Journal, JournalFehler, KontoStatus, Kontoauszug, Meldung,
    Stand,
};

use crate::bereich::{Bereich, BereichFehler, Papier};
use crate::jahresrahmen::papierrahmen_laden;
pub(crate) use beleg::Pilotstand;

static VERSUCH_NR: AtomicU64 = AtomicU64::new(0);
use beleg::{Abgleich, Eintrag, Versand};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Probe {
    Kauf,
    Storno,
    Fuellung,
}

impl Probe {
    fn nr(self) -> u64 {
        match self {
            Self::Kauf | Self::Storno => 1,
            Self::Fuellung => 2,
        }
    }
}

/// Angaben für genau ein Papierkonto und einen vom Broker aufgelösten Kontrakt.
#[derive(Clone, Debug)]
pub struct Vorpruefung {
    pub konto: String,
    pub papier: bool,
    pub waehrung: String,
    pub tarif: String,
    pub aktien_etf_rechte: bool,
    pub auszug: Kontoauszug,
    pub abgerechnet: Option<Cent>,
    pub verfuegbar: Option<Cent>,
    pub kontrakt: Kontrakt,
}

/// Belegte Vertrags- und Kursdaten für die Entscheidung vor dem Versand.
#[derive(Clone, Debug)]
pub struct Kontrakt {
    pub id: u64,
    pub isin: Isin,
    pub waehrung: String,
    pub routing: String,
    pub fortlaufender_handel: bool,
    pub letzter_kurs: Preis,
    pub vortagesschluss: Preis,
    pub geld: Preis,
    pub brief: Preis,
    pub abruf: Zeitpunkt,
}

impl Kontrakt {
    pub fn markt_passt(&self, jetzt: Zeitpunkt) -> bool {
        kurszeit_passt(self.abruf, jetzt)
            && self.brief_im_limitkorridor()
            && kursabstand_passt(
                self.letzter_kurs,
                self.vortagesschluss,
                Grenzen::standard().max_kurssprung_bp(),
            ) == Some(true)
            && kursspanne_passt(self.geld, self.brief) == Some(true)
    }

    /// Prüft nur bereits belegbare Widersprüche. Für die Freigabe bleibt
    /// der vollständige Marktbeleg mit allen Kursen erforderlich.
    pub fn teilkurse_passen(
        geld: Option<Preis>,
        brief: Option<Preis>,
        letzter: Option<Preis>,
        schluss: Option<Preis>,
    ) -> bool {
        geld.zip(brief)
            .is_none_or(|(g, b)| kursspanne_passt(g, b) == Some(true))
            && letzter
                .zip(brief)
                .is_none_or(|(k, b)| Self::brief_passt(k, b))
            && letzter.zip(schluss).is_none_or(|(k, s)| {
                kursabstand_passt(k, s, Grenzen::standard().max_kurssprung_bp()) == Some(true)
            })
    }

    /// Der Briefkurs liegt in der exakten Spanne und ist mit einem erlaubten Cent-Limit erreichbar.
    pub fn brief_im_limitkorridor(&self) -> bool {
        Self::brief_passt(self.letzter_kurs, self.brief)
    }

    fn brief_passt(letzter: Preis, brief: Preis) -> bool {
        let Some(maximum) =
            limitkorridor(letzter).and_then(|korridor| Preis::aus_cent(*korridor.end()))
        else {
            return false;
        };
        brief <= maximum
            && kursabstand_passt(brief, letzter, Grenzen::standard().limit_abstand_bp())
                == Some(true)
    }
}

/// Ein Euro-Tageslimit, das ausschließlich aus der versiegelten Genehmigung entsteht.
#[derive(Debug)]
pub struct EuroTageslimit<'a> {
    bereich: &'a Bereich<Papier>,
    kontrakt: u64,
    referenz: &'a str,
    versuch: Zeitpunkt,
    kurszeit: Zeitpunkt,
    genehmigung: &'a GenehmigterAuftrag,
}

impl EuroTageslimit<'_> {
    pub fn konto(&self) -> &str {
        self.bereich.konto()
    }

    pub fn kontrakt(&self) -> u64 {
        self.kontrakt
    }

    /// Für den Broker vorgesehene orderRef. Die Genehmigung trägt die lokale Journalnummer.
    pub fn referenz(&self) -> &str {
        self.referenz
    }

    /// Zeit des vor dem Versand dauerhaft bestätigten Journalversuchs.
    pub fn versuch(&self) -> Zeitpunkt {
        self.versuch
    }

    /// Prüft den Handelszeitraum und das Kursalter unmittelbar vor dem Brokeraufruf.
    pub fn versandzeit_passt(&self, jetzt: Zeitpunkt) -> bool {
        jetzt >= self.versuch && kurszeit_passt(self.kurszeit, jetzt)
    }

    pub fn genehmigung(&self) -> &GenehmigterAuftrag {
        self.genehmigung
    }
}

/// Identifikation für einen Abgleich, einschließlich bereits bekannter dauerhafter Broker-ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suche<'a> {
    pub konto: &'a str,
    /// Für den lokalen Kontoauszug, nachdem die Wire-Referenz geprüft wurde.
    pub nr: u64,
    pub referenz: &'a str,
    pub versuch: Zeitpunkt,
    pub broker_id: Option<u64>,
}

/// Der belegte Versandversuch hat noch keine dauerhafte Broker-ID.
pub const PILOTKENNUNG_FEHLT: &str = "Dauerhafte Broker-ID des Pilotauftrags ist nicht belegt.";

/// Im Journal bestätigte Identität einer IBKR-Papierorder.
#[derive(Clone, Copy, Debug)]
pub struct Pilotauftragskennung<'a> {
    pub nr: u64,
    pub referenz: &'a str,
    pub broker_id: u64,
    pub kontrakt: u64,
}

/// Daten des dauerhaften Versandversuchs für eine lesende Brokernachfrage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pilotabfrage {
    pub nr: u64,
    pub referenz: String,
    pub versuch: Zeitpunkt,
    pub broker_id: Option<u64>,
    pub kontrakt: u64,
    pub stueck: u64,
    pub limit: Cent,
}

/// Was das Journal zu einer einzelnen C2-Probe enthält. Der Journalbeleg allein
/// weist die Herkunft aus einem echten Gateway noch nicht nach.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Praxisprobe {
    #[default]
    Offen,
    Journalbeleg,
    StornoAusgefuehrt,
    FuellungNichtGefuellt,
    FuellungStornoLesendBelegt,
    FuellungVollstaendigLesendBelegt,
    FuellungAngehalten(Haltgrund),
}

impl Stand {
    fn letzter_ibkr_pilot(&self) -> Option<&Pilotstand> {
        self.ibkr_piloten
            .last_key_value()
            .filter(|(nr, _)| **nr > self.vortage)
            .map(|(_, pilot)| pilot)
    }

    /// Lokale Journalbelege für Storno- und Füllprobe des angegebenen Papierkontos.
    pub fn ibkr_praxisproben(&self, konto: &str) -> (Praxisprobe, Praxisprobe) {
        use Praxisprobe::{
            FuellungAngehalten, FuellungNichtGefuellt, FuellungStornoLesendBelegt,
            FuellungVollstaendigLesendBelegt, Journalbeleg, Offen, StornoAusgefuehrt,
        };

        let storno = match self.ibkr_piloten.get(&(self.vortage.saturating_add(1))) {
            Some(pilot) if pilot.versand.konto == konto && storno_belegt(self, pilot) => {
                Journalbeleg
            }
            Some(pilot)
                if pilot.versand.konto == konto
                    && pilot.halt == Some(Haltgrund::StornoprobeAusgefuehrt) =>
            {
                StornoAusgefuehrt
            }
            _ => Offen,
        };
        let Some(pilot) = self
            .ibkr_piloten
            .get(&(self.vortage.saturating_add(2)))
            .filter(|pilot| pilot.versand.konto == konto && pilot.versand.probe == Probe::Fuellung)
        else {
            return (storno, Offen);
        };
        let fuellung = if let Some(grund) = pilot.halt.or_else(|| pilot.fuellstorno_halt()) {
            match (grund, pilot.abgleich.as_ref().map(Abgleich::status)) {
                (Haltgrund::FuellprobeStornoUnbestaetigt, Some(KontoStatus::Storniert)) => {
                    FuellungStornoLesendBelegt
                }
                (Haltgrund::FuellprobeStornoUnbestaetigt, Some(KontoStatus::Gefuellt)) => {
                    FuellungVollstaendigLesendBelegt
                }
                _ => FuellungAngehalten(grund),
            }
        } else if storno == Journalbeleg
            && pilot.broker.is_some()
            && pilot.abgleich.is_some()
            && self
                .auftrag(self.vortage.saturating_add(2))
                .is_some_and(|lage| {
                    lage.zustand == AuftragsZustand::Gefuellt && !lage.ausfuehrungen.is_empty()
                })
        {
            Journalbeleg
        } else if pilot.storno_bestaetigt
            && pilot
                .abgleich
                .as_ref()
                .is_some_and(Abgleich::storno_ohne_fuellung)
            && self
                .auftrag(self.vortage.saturating_add(2))
                .is_some_and(|lage| lage.zustand == AuftragsZustand::Storniert)
        {
            FuellungNichtGefuellt
        } else {
            Offen
        };
        (storno, fuellung)
    }

    fn ibkr_id_belegt(&self, nr: u64, id: u64) -> bool {
        self.ibkr_piloten.iter().any(|(andere_nr, pilot)| {
            *andere_nr != nr && pilot.broker.is_some_and(|(andere_id, _)| andere_id == id)
        })
    }

    /// Liefert die Pilotkennung für den lesenden Kontoabgleich. Ein ungeklärter
    /// Pilotversuch muss zuerst im Pilotablauf geklärt werden.
    pub fn pilotauftragskennung(
        &self,
        konto: &str,
    ) -> Result<Option<Pilotauftragskennung<'_>>, &'static str> {
        let Some(pilot) = self.letzter_ibkr_pilot() else {
            return Ok(None);
        };
        if pilot.versand.konto != konto {
            return Err("Pilotjournal gehört zu einem anderen Papierkonto.");
        }
        let Some((broker_id, _)) = pilot.broker else {
            return Err(PILOTKENNUNG_FEHLT);
        };
        let Some(abgleich) = pilot.abgleich.as_ref() else {
            return Err("Pilotauftrag muss vor dem Kontoabgleich geklärt werden.");
        };
        let halt_geklaert = match pilot.halt {
            None => pilot.fuellstorno_halt().is_none(),
            Some(grund) => {
                grund.fuellprobe_dauerhaft()
                    && matches!(
                        abgleich.status(),
                        KontoStatus::Storniert | KontoStatus::Gefuellt
                    )
            }
        };
        if !halt_geklaert {
            return Err("Pilotauftrag muss vor dem Kontoabgleich geklärt werden.");
        }
        Ok(Some(Pilotauftragskennung {
            nr: pilot.versand.nr,
            referenz: &pilot.versand.referenz,
            broker_id,
            kontrakt: pilot.versand.kontrakt,
        }))
    }

    /// Liest den aktuellen belegten Versuch, auch wenn seine Brokerantwort noch fehlt.
    /// Bei einer bloßen Reservierung gibt es keinen Versandversuch zum Nachfragen.
    pub fn pilotabfrage(&self, konto: &str) -> Result<Option<Pilotabfrage>, &'static str> {
        self.ibkr_papier_ueberschuss(konto)?;
        let Some(pilot) = self.letzter_ibkr_pilot() else {
            return Ok(None);
        };
        let versand = &pilot.versand;
        if versand.konto != konto {
            return Err("Pilotjournal gehört zu einem anderen Papierkonto.");
        }
        if versand.nr != self.letzte_kennung() {
            return Ok(None);
        }
        let beleg = &self.auftrag(versand.nr).ok_or("Pilotauftrag fehlt.")?.beleg;
        if versand.kontrakt == 0
            || beleg.richtung != Richtung::Kauf
            || beleg.stueck == 0
            || beleg.limit <= Cent::NULL
        {
            return Err("Pilotauftrag hat keinen gültigen Kaufbeleg.");
        }
        Ok(Some(Pilotabfrage {
            nr: versand.nr,
            referenz: versand.referenz.clone(),
            versuch: versand.zeit,
            broker_id: pilot.broker.map(|(id, _)| id),
            kontrakt: versand.kontrakt,
            stueck: beleg.stueck,
            limit: beleg.limit,
        }))
    }

    /// Sitzungskennung des eigenen Stornoversuchs der aktuellen Papierprobe.
    pub fn pilot_stornokennung(&self, konto: &str) -> Option<&StornoKennung> {
        let pilot = self.letzter_ibkr_pilot()?;
        (pilot.versand.nr == self.letzte_kennung() && pilot.versand.konto == konto)
            .then_some(pilot.storno_versuch.as_ref())
            .flatten()
    }

    /// Sitzungskennung eines im Journal belegten eigenen Stornos der Füllprobe.
    pub fn pilot_fuellstornokennung(&self, konto: &str) -> Option<&StornoKennung> {
        (self.letzter_ibkr_pilot()?.versand.probe == Probe::Fuellung)
            .then(|| self.pilot_stornokennung(konto))
            .flatten()
    }
}

/// Eine eindeutige Ausführung. Fehlende Provision bleibt offen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ausfuehrungsnachweis {
    pub id: String,
    pub platz: String,
    pub zeit: Zeitpunkt,
    pub stueck: u64,
    pub kurs: Cent,
    pub gebuehr: Option<Cent>,
}

/// Vollständige aktuelle Ordersicht, einschließlich vergangener Ausführungen der Order.
#[derive(Clone, Debug)]
pub struct Brokerorder {
    pub konto: String,
    pub kontrakt: u64,
    pub referenz: String,
    pub broker_id: u64,
    /// Ursprüngliche Anlagezeit beim Broker, nicht die Zeit des Abrufs.
    pub angelegt: Option<Zeitpunkt>,
    pub richtung: Richtung,
    pub stueck: u64,
    pub limit: Cent,
    pub orderart: String,
    pub gueltigkeit: String,
    pub waehrung: String,
    pub zustand: KontoStatus,
    /// Der Broker meldet eine Korrektur oder Stornierung einer Ausführung.
    pub korrektur: bool,
    pub ausfuehrungen: Vec<Ausfuehrungsnachweis>,
    pub auszug: Kontoauszug,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brokerausfall {
    KeineAntwort,
    Unvollstaendig,
    VortagesschlussFehlt,
    GeldOderBriefkursFehlt,
    BriefkursAusserhalbLimit,
    KeinStornolimitUnterGeldkurs,
    FuellprobeUngeklaert,
}

/// Lokale Grenzen direkt um die sekundengenaue Serverabfrage.
/// Die Rohzeit bleibt für die Prüfung auf Rücklauf verfügbar.
#[derive(Debug, Clone, Copy)]
pub struct Uhrprobe {
    pub vorher: Option<Zeitpunkt>,
    pub gateway: Zeitpunkt,
    pub nachher: Option<Zeitpunkt>,
}

impl Uhrprobe {
    pub fn messen(
        lokal: impl Fn() -> Option<Zeitpunkt>,
        server: impl FnOnce() -> Result<Zeitpunkt, Brokerausfall>,
    ) -> Result<Self, Brokerausfall> {
        let vorher = lokal();
        let gateway = server()?;
        Ok(Self {
            vorher,
            gateway,
            nachher: lokal(),
        })
    }

    /// Rücklauf und ein nachweislich späterer Beleg gehen einem Abriss vor.
    pub fn abschluss(
        self,
        beginn: Zeitpunkt,
        letzte: Option<Zeitpunkt>,
        verbunden: bool,
    ) -> Result<Zeitpunkt, Brokerausfall> {
        if self.gateway < beginn || letzte.is_some_and(|t| t > self.gateway) {
            return Err(Brokerausfall::Unvollstaendig);
        }
        let lokal = self.bestaetigt()?;
        if !verbunden || beginn.frankfurt_tag() != self.gateway.frankfurt_tag() {
            return Err(Brokerausfall::KeineAntwort);
        }
        Ok(lokal)
    }

    pub fn bestaetigt(self) -> Result<Zeitpunkt, Brokerausfall> {
        let von = self.vorher.ok_or(Brokerausfall::KeineAntwort)?;
        let bis = self.nachher.ok_or(Brokerausfall::KeineAntwort)?;
        let tag = von.frankfurt_tag().ok_or(Brokerausfall::KeineAntwort)?;
        if !(von..=bis).contains(&self.gateway) || bis.frankfurt_tag() != Some(tag) {
            return Err(Brokerausfall::KeineAntwort);
        }
        Ok(bis)
    }
}

/// Identität einer aktiven Order in ihrer ursprünglichen Papier-Sendesitzung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StornoKennung {
    pub konto: String,
    pub referenz: String,
    pub broker_id: u64,
    pub api_order_id: i32,
    pub client_id: i32,
}

impl StornoKennung {
    fn passt(&self, order: &Brokerorder, client: i32) -> bool {
        self.client_id == client && self.passt_zu(&order.konto, &order.referenz, order.broker_id)
    }

    fn passt_zu(&self, konto: &str, referenz: &str, broker_id: u64) -> bool {
        self.konto == konto
            && self.referenz == referenz
            && self.broker_id == broker_id
            && broker_id > 0
            && self.api_order_id > 0
            && self.client_id > 0
    }
}

/// Der eigene Stornoversuch wurde bereits im Journal synchronisiert.
#[derive(Debug)]
pub struct EigenerStornoversuch<'a> {
    kennung: &'a StornoKennung,
}

impl EigenerStornoversuch<'_> {
    pub fn kennung(&self) -> &StornoKennung {
        self.kennung
    }
}

/// Die Antwort auf den eigenen Stornoversuch, einschließlich vollständiger Ordersicht.
#[derive(Debug)]
pub struct StornoAntwort {
    pub kennung: StornoKennung,
    pub order: Brokerorder,
}

/// Die Füllprobe liefert entweder den vollständigen Abgleich oder das gebundene
/// Echo einer noch offenen Order. Letzteres erlaubt den Storno in derselben Sitzung.
#[derive(Debug)]
pub enum Fuellversuch {
    Abgleich(Box<Brokerorder>),
    Offen {
        kennung: StornoKennung,
        teilgefuellt: bool,
    },
}

/// Eine bestehende Transportsitzung. Ein Verbindungsverlust beendet den Versuch.
/// Wiederverbinden oder intern erneut senden ist mit dieser Berechtigung unzulässig.
pub trait Papiersender {
    /// Liest den tatsächlichen Peer-Port und alle vom Gateway gemeldeten Konten frisch.
    fn identitaet(&mut self) -> Result<(u16, Vec<String>), Brokerausfall>;
    fn sende(&mut self, order: &EuroTageslimit<'_>) -> Result<Brokerorder, Brokerausfall>;

    fn sende_fuellprobe(
        &mut self,
        order: &EuroTageslimit<'_>,
    ) -> Result<Fuellversuch, Brokerausfall> {
        self.sende(order).map(Box::new).map(Fuellversuch::Abgleich)
    }

    /// Bereits vollständig an den versiegelten Auftrag gebundenes Broker-Echo.
    /// Kann auch dann vorliegen, wenn der anschließende Konto- oder Ausführungsabruf scheitert.
    /// Eine bloße API-Order-ID oder ein unvollständiges Echo genügt nicht.
    fn belegtes_sendeecho(&self) -> Option<&StornoKennung> {
        None
    }

    /// Aktiver API-Client mit Unterstützung für den eigenen Einzelstorno in dieser Sitzung.
    fn storno_client(&self) -> Option<i32> {
        None
    }

    /// Eindeutige API-Kennung der gerade über diese Sitzung gesendeten offenen Order.
    fn storno_kennung(
        &mut self,
        _order: &Brokerorder,
    ) -> Result<Option<StornoKennung>, Brokerausfall> {
        Ok(None)
    }

    /// Ein Einzelstorno, ohne Wiederholung oder erneute Verbindung. Ein bloßer Orderstatus
    /// oder Hinweiscode belegt die Antwort auf diesen Versuch nicht.
    fn storniere(
        &mut self,
        _versuch: &EigenerStornoversuch<'_>,
    ) -> Result<Option<StornoAntwort>, Brokerausfall> {
        Err(Brokerausfall::Unvollstaendig)
    }
}

/// Nur ein geprüfter Auftrag kann übertragen werden. Fehlt ein vollständiger Beleg, bleibt der
/// Versuch ungeklärt. Der Abgleich hat keinen Schreibaufruf beim Broker.
pub trait Papierbroker {
    fn vorpruefung(&mut self, konto: &str, isin: &Isin) -> Result<Vorpruefung, Brokerausfall>;
    fn versandverbindung(&mut self) -> Result<&mut dyn Papiersender, Brokerausfall>;
    /// Eine eindeutige Sicht auf genau den gesuchten Versuch. Mehrdeutige oder unvollständige
    /// Ordersichten sind ein Fehler. Aus einem Fehlen folgt keine Ablehnung beim Broker.
    fn suche(&mut self, anfrage: &Suche<'_>) -> Result<Option<Brokerorder>, Brokerausfall>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Haltgrund {
    KeineAntwort,
    Unvollstaendig,
    KeinEindeutigerAuftrag,
    GebuehrAusstehend,
    Korrektur,
    Widerspruch,
    StornoprobeAusgefuehrt,
    FuellprobeTeilfuellung,
    FuellprobeStornoUnbestaetigt,
}

impl Haltgrund {
    fn endgueltig(self) -> bool {
        matches!(self, Self::Korrektur | Self::Widerspruch)
    }

    fn fuellprobe_dauerhaft(self) -> bool {
        matches!(
            self,
            Self::FuellprobeTeilfuellung | Self::FuellprobeStornoUnbestaetigt
        )
    }
}

#[derive(Debug)]
pub enum Pilotfehler {
    Vorpruefung(&'static str),
    Journal(JournalFehler),
    Bereich(BereichFehler),
    Bereichshalt(String),
    Halt(Haltgrund),
}

impl From<JournalFehler> for Pilotfehler {
    fn from(fehler: JournalFehler) -> Self {
        Self::Journal(fehler)
    }
}

/// Ein einzelner Papierkauf oder eine Stornoprobe mit genau einer anschließenden Füllprobe.
#[derive(Debug)]
pub struct Papierpilot {
    konto: String,
    daten: PathBuf,
    journal: Journal,
    _kontosperre: std::fs::File,
}

impl Papierpilot {
    pub fn oeffnen(wurzel: &Path, konto: &str) -> Result<Self, Pilotfehler> {
        if !kontonummer_gueltig(konto) {
            return Err(Pilotfehler::Vorpruefung("Keine gültige Papierkontokennung"));
        }
        let daten = wurzel.join("daten");
        let kontosperre = crate::ibkr_neustart::sperren_konto(&daten, konto)
            .map_err(Pilotfehler::Bereichshalt)?;
        let pfad = daten.join("ibkr-papier").join(konto).join("journal.txt");
        let journal = Journal::oeffnen(&pfad)?;
        journal
            .stand()
            .ibkr_papier_ueberschuss(konto)
            .map_err(Pilotfehler::Vorpruefung)?;
        if journal
            .stand()
            .ibkr_piloten
            .values()
            .any(|p| p.versand.konto != konto)
        {
            return Err(Pilotfehler::Vorpruefung(
                "Journal an ein anderes Papierkonto gebunden",
            ));
        }
        let mut pilot = Self {
            konto: konto.into(),
            daten,
            journal,
            _kontosperre: kontosperre,
        };
        // Ein Prozessabbruch nach dem Stornoversuch muss bereits vor einem
        // neuen Gateway-Abruf als Halt gelten, auch wenn das Gateway offline ist.
        if pilot
            .stand()
            .letzter_ibkr_pilot()
            .is_some_and(Pilotstand::fuellstorno_halt_offen)
        {
            let _sperre =
                crate::bereichshalt::sperren(&pilot.daten).map_err(Pilotfehler::Bereichshalt)?;
            let aktuell = Bereich::<Papier>::laden(&pilot.daten).map_err(Pilotfehler::Bereich)?;
            if aktuell.konto() != konto {
                return Err(Pilotfehler::Bereich(BereichFehler::FremdesKonto));
            }
            pilot.sichere_fuellstorno_halt_unter_sperre()?;
        }
        Ok(pilot)
    }

    pub fn stand(&self) -> &Stand {
        self.journal.stand()
    }

    pub fn starten(
        &mut self,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        jetzt: Zeitpunkt,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.starte_probe(Probe::Kauf, broker, genehmigung, || Some(jetzt))
    }

    /// Beginnt die erste manuelle C2-Papierprobe, bei der ein bestätigtes Storno erwartet wird.
    pub fn starte_stornoprobe(
        &mut self,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        jetzt: Zeitpunkt,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.starte_stornoprobe_mit_uhr(broker, genehmigung, || Some(jetzt))
    }

    /// Beginnt die Stornoprobe und liest die Uhr erneut nach der Gateway-Vorprüfung.
    pub fn starte_stornoprobe_mit_uhr(
        &mut self,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        uhr: impl FnMut() -> Option<Zeitpunkt>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.starte_probe(Probe::Storno, broker, genehmigung, uhr)
    }

    /// Beginnt die zweite manuelle C2-Papierprobe nach dem belegten Storno ohne Füllung.
    pub fn starte_fuellprobe(
        &mut self,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        jetzt: Zeitpunkt,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.starte_fuellprobe_mit_uhr(broker, genehmigung, || Some(jetzt))
    }

    /// Beginnt die Füllprobe und liest die Uhr erneut nach der Gateway-Vorprüfung.
    pub fn starte_fuellprobe_mit_uhr(
        &mut self,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        uhr: impl FnMut() -> Option<Zeitpunkt>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.starte_probe(Probe::Fuellung, broker, genehmigung, uhr)
    }

    fn starte_probe(
        &mut self,
        probe: Probe,
        broker: &mut impl Papierbroker,
        genehmigung: &GenehmigterAuftrag,
        mut uhr: impl FnMut() -> Option<Zeitpunkt>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let beginn = uhr().ok_or(Pilotfehler::Vorpruefung("Uhrzeit nicht verfügbar"))?;
        pruefe_start(self.stand(), probe, genehmigung, beginn)?;
        // Bestehende Journale ohne Eröffnung bleiben für den Abgleich lesbar.
        if !self.stand().hat_ibkr_papier_start() {
            return Err(Pilotfehler::Vorpruefung(
                "Der Eröffnungsbeleg für dieses Papierkonto fehlt im Journal",
            ));
        }
        self.pruefe_kaufumgebung()?;
        let bereich = Bereich::<Papier>::laden(&self.daten).map_err(Pilotfehler::Bereich)?;
        if bereich.konto() != self.konto {
            return Err(Pilotfehler::Bereich(BereichFehler::FremdesKonto));
        }
        let auftrag = genehmigung.auftrag();
        let nachweis = broker
            .vorpruefung(&self.konto, &auftrag.isin)
            .map_err(vorpruefungsfehler)?;
        let jetzt = uhr()
            .filter(|zeit| *zeit >= beginn)
            .ok_or(Pilotfehler::Vorpruefung(
                "Uhrzeit seit Beginn der Probe nicht eindeutig",
            ))?;
        pruefe_nachweis(self.stand(), &self.konto, genehmigung, &nachweis, jetzt).ok_or(
            Pilotfehler::Vorpruefung("Konto, Rechte, Kontrakt, Kurs oder Deckung nicht belegt"),
        )?;
        let sitzung = broker
            .versandverbindung()
            .map_err(|_| Pilotfehler::Vorpruefung("Aktuelle Gateway-Sitzung nicht belegt"))?;
        let storno_client = sitzung.storno_client().filter(|id| *id > 0);
        if probe == Probe::Storno && storno_client.is_none() {
            return Err(Pilotfehler::Vorpruefung(
                "Eigener Storno in dieser Sendesitzung nicht verfügbar",
            ));
        }
        self.pruefe_versand(&bereich, sitzung)?;
        let nr = auftrag.kennung.nr();
        let referenz = self.neue_referenz(nr, jetzt)?;
        let tag = jetzt
            .frankfurt_tag()
            .ok_or(Pilotfehler::Vorpruefung("Versandtag nicht belegt"))?;
        let rahmen = papierrahmen_laden(&self.daten, &self.konto, tag)?;
        self.journal
            .reserviere_ibkr_langfrist_kauf(&self.daten, genehmigung, tag, rahmen)?;
        // Bis zum Versandvermerk ist eine Ablehnung eindeutig und auch nach Absturz verwerfbar.
        if let Err(fehler) = self.pruefe_versand(&bereich, sitzung) {
            self.journal.melde(nr, &Meldung::Verworfen)?;
            return Err(fehler);
        }
        self.belege(&Eintrag::Versand(Versand {
            probe,
            nr,
            konto: self.konto.clone(),
            kontrakt: nachweis.kontrakt.id,
            referenz: referenz.clone(),
            zeit: jetzt,
        }))?;
        // Der Vermerk ist jetzt dauerhaft. Scheitert diese letzte Prüfung, darf nur der
        // lesende Wiederanlauf diesen Versuch klären. Der Auftrag wird keinesfalls erneut gesendet.
        let generation = crate::papierabgleich::fuer_versand_sperren(&self.daten)
            .map_err(|_| Pilotfehler::Vorpruefung(crate::papierabgleich::FEHLT))?;
        self.pruefe_versand(&bereich, sitzung)?;
        if !uhr().is_some_and(|zeit| {
            zeit >= jetzt
                && zeit.frankfurt_tag() == Some(tag)
                && kurszeit_passt(nachweis.kontrakt.abruf, zeit)
        }) {
            return self.halte(Haltgrund::Unvollstaendig);
        }
        self.pruefe_kaufumgebung()?;
        let siegel = EuroTageslimit {
            bereich: &bereich,
            kontrakt: nachweis.kontrakt.id,
            referenz: &referenz,
            versuch: jetzt,
            kurszeit: nachweis.kontrakt.abruf,
            genehmigung,
        };
        let zustand = match (probe, storno_client) {
            (Probe::Storno, Some(client)) => {
                let meldung = sitzung.sende(&siegel);
                if meldung.is_err() {
                    self.sichere_sendeecho(sitzung)?;
                }
                self.storno_in_sitzung(&bereich, sitzung, meldung, client)
            }
            (Probe::Fuellung, storno_client) => {
                self.fuellprobe_senden(sitzung, &siegel, storno_client)
            }
            _ => {
                let meldung = sitzung.sende(&siegel);
                drop(generation);
                if meldung.is_err() {
                    self.sichere_sendeecho(sitzung)?;
                }
                return self.verarbeite(meldung.map(Some));
            }
        };
        drop(generation);
        zustand
    }

    fn fuellprobe_senden(
        &mut self,
        sitzung: &mut dyn Papiersender,
        siegel: &EuroTageslimit<'_>,
        storno_client: Option<i32>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        match sitzung.sende_fuellprobe(siegel) {
            Ok(Fuellversuch::Offen {
                kennung,
                teilgefuellt,
            }) => self.fuellstorno_in_sitzung(
                siegel.bereich,
                sitzung,
                storno_client,
                kennung,
                teilgefuellt,
            ),
            Ok(Fuellversuch::Abgleich(order)) => self.verarbeite(Ok(Some(*order))),
            Err(Brokerausfall::FuellprobeUngeklaert) => {
                let grund = Haltgrund::FuellprobeStornoUnbestaetigt;
                // Der Bereichshalt hat Vorrang, auch wenn der Kennungsbeleg scheitert.
                let _sperre =
                    crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
                self.setze_fuellprobe_halt_unter_sperre(grund)?;
                self.sichere_sendeecho(sitzung)?;
                Err(Pilotfehler::Halt(grund))
            }
            Err(fehler) => {
                self.sichere_sendeecho(sitzung)?;
                self.verarbeite(Err(fehler))
            }
        }
    }

    fn sichere_sendeecho(&mut self, sitzung: &dyn Papiersender) -> Result<(), Pilotfehler> {
        let Some(kennung) = sitzung.belegtes_sendeecho() else {
            return Ok(());
        };
        let pilot = self.pilot()?;
        let nr = pilot.versand.nr;
        if !kennung.passt_zu(
            &pilot.versand.konto,
            &pilot.versand.referenz,
            kennung.broker_id,
        ) || sitzung.storno_client() != Some(kennung.client_id)
            || self.stand().ibkr_id_belegt(nr, kennung.broker_id)
        {
            // Keine Identität aus einem fremden oder widersprüchlichen Echo übernehmen.
            return self.halte(Haltgrund::Widerspruch).map(|_| ());
        }
        if let Some((id, _)) = pilot.broker {
            return if id == kennung.broker_id {
                Ok(())
            } else {
                self.halte(Haltgrund::Widerspruch).map(|_| ())
            };
        }
        // Nur die Kennung belegen. Ohne vollständigen Abgleich bleibt der Auftrag gesperrt.
        self.belege(&Eintrag::Kennung {
            nr,
            broker_id: kennung.broker_id,
            angelegt: None,
        })?;
        Ok(())
    }

    fn storno_in_sitzung(
        &mut self,
        bereich: &Bereich<Papier>,
        sitzung: &mut dyn Papiersender,
        meldung: Result<Brokerorder, Brokerausfall>,
        client: i32,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let zustand = self.verarbeite(meldung.clone().map(Some))?;
        if zustand != AuftragsZustand::Angenommen {
            return Ok(zustand);
        }
        let order = meldung.map_err(|fehler| Pilotfehler::Halt(brokerausfall(fehler)))?;
        let Some(kennung) = (match sitzung.storno_kennung(&order) {
            Ok(kennung) => kennung,
            Err(fehler) => return self.halte(brokerausfall(fehler)),
        }) else {
            return Ok(zustand);
        };
        if !kennung.passt(&order, client) {
            return self.halte(Haltgrund::Widerspruch);
        }
        self.pruefe_versand(bereich, sitzung)?;
        if sitzung.storno_client() != Some(client) {
            return self.halte(Haltgrund::Widerspruch);
        }
        let nr = self.pilot()?.versand.nr;
        self.belege(&Eintrag::StornoGesendet {
            nr,
            kennung: kennung.clone(),
            teilgefuellt: None,
        })?;
        let antwort = match storno_antwort(bereich, sitzung, client, &kennung) {
            Ok(antwort) => antwort,
            Err(grund) => return self.halte(grund),
        };
        // Eine Ausführung kann dem eigenen Storno zuvorkommen. Der Abgleich bucht sie
        // vollständig und meldet den Probenhalt, bevor eine Stornobestätigung möglich ist.
        let zustand = self.verarbeite(Ok(Some(antwort)))?;
        if zustand != AuftragsZustand::Storniert {
            return self.halte(Haltgrund::Unvollstaendig);
        }
        self.belege(&Eintrag::StornoBestaetigt { nr, kennung })?;
        Ok(zustand)
    }

    fn fuellstorno_in_sitzung(
        &mut self,
        bereich: &Bereich<Papier>,
        sitzung: &mut dyn Papiersender,
        client: Option<i32>,
        kennung: StornoKennung,
        teilgefuellt: bool,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let offen = Haltgrund::FuellprobeStornoUnbestaetigt;
        let pilot = self.pilot()?;
        let nr = pilot.versand.nr;
        let Some(client) = client.filter(|client| *client == kennung.client_id) else {
            return self.fuellprobe_halt(offen);
        };
        if !kennung.passt_zu(
            &pilot.versand.konto,
            &pilot.versand.referenz,
            kennung.broker_id,
        ) || self.stand().ibkr_id_belegt(nr, kennung.broker_id)
            || self.pruefe_versand(bereich, sitzung).is_err()
            || sitzung.storno_client() != Some(client)
        {
            return self.fuellprobe_halt(offen);
        }
        self.fuellstorno_belegen(&Eintrag::Kennung {
            nr,
            broker_id: kennung.broker_id,
            angelegt: None,
        })?;
        self.fuellstorno_belegen(&Eintrag::StornoGesendet {
            nr,
            kennung: kennung.clone(),
            teilgefuellt: Some(teilgefuellt),
        })?;
        let antwort = match storno_antwort(bereich, sitzung, client, &kennung) {
            Ok(antwort)
                if matches!(
                    antwort.zustand,
                    KontoStatus::Storniert | KontoStatus::Gefuellt
                ) && (!teilgefuellt || !antwort.ausfuehrungen.is_empty()) =>
            {
                antwort
            }
            _ => return self.fuellprobe_halt(offen),
        };
        if teilgefuellt
            || antwort.zustand == KontoStatus::Storniert && !antwort.ausfuehrungen.is_empty()
        {
            self.setze_fuellprobe_bereichshalt()?;
        }
        let zustand = match self.verarbeite(Ok(Some(antwort))) {
            Ok(zustand) => zustand,
            Err(Pilotfehler::Halt(grund)) if !grund.endgueltig() => {
                return self.fuellprobe_halt(offen);
            }
            Err(fehler) => {
                self.setze_fuellprobe_bereichshalt()?;
                return Err(fehler);
            }
        };
        self.fuellstorno_belegen(&Eintrag::FuellstornoAntwort { nr, kennung })?;
        if let Some(grund) = self.pilot()?.fuellstorno_halt() {
            return self.fuellprobe_halt(grund);
        }
        Ok(zustand)
    }

    fn fuellstorno_belegen(&mut self, eintrag: &Eintrag) -> Result<(), Pilotfehler> {
        if let Err(fehler) = self.belege(eintrag) {
            self.setze_fuellprobe_bereichshalt()?;
            return Err(fehler.into());
        }
        Ok(())
    }

    fn setze_fuellprobe_bereichshalt(&self) -> Result<(), Pilotfehler> {
        let _sperre =
            crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
        crate::bereichshalt::setze_unter_sperre(&self.daten).map_err(Pilotfehler::Bereichshalt)
    }

    fn fuellprobe_halt(&mut self, grund: Haltgrund) -> Result<AuftragsZustand, Pilotfehler> {
        let _sperre =
            crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
        self.setze_fuellprobe_halt_unter_sperre(grund)?;
        Err(Pilotfehler::Halt(grund))
    }

    fn setze_fuellprobe_halt_unter_sperre(&mut self, grund: Haltgrund) -> Result<(), Pilotfehler> {
        crate::bereichshalt::setze_unter_sperre(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
        let pilot = self.pilot()?;
        if !pilot.halt.is_some_and(Haltgrund::fuellprobe_dauerhaft) {
            self.belege(&Eintrag::Halt {
                nr: pilot.versand.nr,
                grund,
            })?;
        }
        Ok(())
    }

    fn sichere_fuellstorno_halt_unter_sperre(&mut self) -> Result<(), Pilotfehler> {
        let pilot = self.pilot()?;
        if pilot.fuellstorno_halt_offen()
            && let Some(grund) = pilot.fuellstorno_halt()
        {
            self.setze_fuellprobe_halt_unter_sperre(grund)?;
        }
        Ok(())
    }

    fn pruefe_kaufumgebung(&self) -> Result<(), Pilotfehler> {
        use crate::papierkauf::Sperrart;
        crate::papierkauf::umgebung(&self.daten, Some(self.stand())).map_err(|sperre| {
            if sperre.art == Sperrart::Bereichshalt {
                Pilotfehler::Bereichshalt(sperre.grund)
            } else {
                Pilotfehler::Journal(JournalFehler::Abgelehnt(sperre.grund))
            }
        })
    }

    fn pruefe_halt(&self) -> Result<(), Pilotfehler> {
        if crate::datei::datei_da(&self.daten.join("HALT"))? {
            return Err(Pilotfehler::Vorpruefung("HALT-Datei vorhanden"));
        }
        crate::bereichshalt::pruefe(&self.daten, &self.daten).map_err(Pilotfehler::Bereichshalt)
    }

    fn pruefe_versand(
        &mut self,
        bereich: &Bereich<Papier>,
        sitzung: &mut dyn Papiersender,
    ) -> Result<(), Pilotfehler> {
        let (port, konten) = sitzung.identitaet().map_err(|_| {
            Pilotfehler::Vorpruefung("Identität der aktuellen Gateway-Sitzung fehlt")
        })?;
        crate::bereichshalt::pruefe_gatewaykonten(&self.daten, port, &konten)
            .map_err(Pilotfehler::Bereichshalt)?;
        let [konto] = konten.as_slice() else {
            return Err(Pilotfehler::Bereich(BereichFehler::Gateway));
        };
        self.pruefe_halt()?;
        if !crate::papierabgleich::frisch(bereich, &mut self.journal) {
            return Err(Pilotfehler::Vorpruefung(crate::papierabgleich::FEHLT));
        }
        let baum = crate::programmbeleg::laufender_auftragsbaum(&self.daten)
            .map_err(|_| Pilotfehler::Bereich(BereichFehler::Programmstand))?;
        bereich
            .pruefe_versand(port, konto, &baum)
            .map_err(Pilotfehler::Bereich)
    }

    /// Der Wiederanlauf sendet nie. Eine Reservierung ohne Versandversuch wird verworfen.
    pub fn abgleichen(
        &mut self,
        broker: &mut impl Papierbroker,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let stand = self.stand();
        let Some(pilot) = stand
            .letzter_ibkr_pilot()
            .filter(|p| p.versand.nr == stand.letzte_kennung())
        else {
            return self.beende_vor_versand();
        };
        if let Some(grund) = pilot.halt.filter(|grund| grund.endgueltig()) {
            return Err(Pilotfehler::Halt(grund));
        }
        if pilot.fuellstorno_halt_offen() {
            let _sperre =
                crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
            self.sichere_fuellstorno_halt_unter_sperre()?;
        }
        let pilot = self.pilot()?;
        let antwort = broker.suche(&Suche {
            konto: &self.konto,
            nr: pilot.versand.nr,
            referenz: &pilot.versand.referenz,
            versuch: pilot.versand.zeit,
            broker_id: pilot.broker.map(|(id, _)| id),
        });
        self.verarbeite(antwort)
    }

    /// Verwirft eine Pilotreservierung ohne dauerhaft belegten Versandversuch.
    /// Sobald es einen Versandvermerk gibt, ist ausschließlich ein lesender
    /// Brokerabgleich des Versuchs zulässig.
    pub fn verwerfe_unversendete_reservierung(&mut self) -> Result<AuftragsZustand, Pilotfehler> {
        let stand = self.stand();
        if stand
            .letzter_ibkr_pilot()
            .is_some_and(|pilot| pilot.versand.nr == stand.letzte_kennung())
        {
            return Err(Pilotfehler::Vorpruefung(
                "Der Versandversuch ist bereits belegt. Nur lesend abgleichen.",
            ));
        }
        self.beende_vor_versand()
    }

    /// Übernimmt die vollständige Sicht auf einen bereits belegten Papier-Versandversuch.
    /// Der Aufrufer hat Order, Ausführungen und Gebühren frisch am selben Gateway gelesen.
    pub fn bestaetige_wiederanlauf(
        &mut self,
        bereich: &Bereich<Papier>,
        order: Brokerorder,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.uebernehme_wiederanlauf(bereich, order, None)
    }

    /// Übernimmt einen separat geprüften terminalen Brokerbeleg zum eigenen Stornoversuch.
    /// Der Abruf muss Konto, Orderreferenz, dauerhafte ID und abgeschlossene Ordersicht binden.
    pub fn bestaetige_storno_wiederanlauf(
        &mut self,
        bereich: &Bereich<Papier>,
        order: Brokerorder,
        kennung: &StornoKennung,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        self.uebernehme_wiederanlauf(bereich, order, Some(kennung))
    }

    fn uebernehme_wiederanlauf(
        &mut self,
        bereich: &Bereich<Papier>,
        order: Brokerorder,
        eigener_storno: Option<&StornoKennung>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let _sperre =
            crate::bereichshalt::sperren(&self.daten).map_err(Pilotfehler::Bereichshalt)?;
        let aktuell = Bereich::<Papier>::laden(&self.daten).map_err(Pilotfehler::Bereich)?;
        if &aktuell != bereich || aktuell.konto() != self.konto {
            return Err(Pilotfehler::Bereich(BereichFehler::FremdesKonto));
        }
        let pilot = self.pilot()?;
        let nr = pilot.versand.nr;
        if nr != self.stand().letzte_kennung() || pilot.versand.konto != self.konto {
            return Err(Pilotfehler::Vorpruefung(
                "Der aktuelle Versandversuch fehlt.",
            ));
        }
        if let Some(grund) = pilot.halt.filter(|grund| grund.endgueltig()) {
            return Err(Pilotfehler::Halt(grund));
        }
        self.sichere_fuellstorno_halt_unter_sperre()?;
        let stand = self.stand();
        let pilot = self.pilot()?;
        let soll = &stand
            .auftrag(nr)
            .ok_or(Pilotfehler::Halt(Haltgrund::Widerspruch))?
            .beleg;
        if !antwort_passt(stand, pilot, soll, &order) {
            return Err(Pilotfehler::Halt(Haltgrund::Widerspruch));
        }
        if eigener_storno.is_some_and(|kennung| {
            pilot.storno_versuch.as_ref() != Some(kennung)
                || !matches!(
                    order.zustand,
                    KontoStatus::Storniert | KontoStatus::Gefuellt
                )
        }) {
            return Err(Pilotfehler::Halt(Haltgrund::Widerspruch));
        }
        let belegbar = match order.zustand {
            KontoStatus::Offen | KontoStatus::Gefuellt => true,
            KontoStatus::Storniert => {
                eigener_storno.is_some() || pilot.fuellstorno_teilweise.is_some()
            }
            _ => false,
        };
        if !belegbar {
            return Err(Pilotfehler::Vorpruefung(
                "Der Wiederanlauf benötigt eine offene, ausgeführte oder nachweislich selbst stornierte Order.",
            ));
        }
        let kennung = pilot.broker.is_none().then(|| {
            Eintrag::Kennung {
                nr,
                broker_id: order.broker_id,
                angelegt: order.angelegt,
            }
            .text()
        });
        let abgleich = Abgleich::neu(nr, &soll.isin, order).map_err(Pilotfehler::Halt)?;
        if pilot
            .abgleich
            .as_ref()
            .is_some_and(|alt| abgleich.korrigiert(alt))
        {
            return Err(Pilotfehler::Halt(Haltgrund::Korrektur));
        }
        let probenhalt = pilot.halt_nach_abgleich(&abgleich);
        let storno = eigener_storno.and_then(|kennung| {
            (pilot.versand.probe == Probe::Storno
                && !pilot.storno_bestaetigt
                && probenhalt.is_none()
                && abgleich.storno_ohne_fuellung())
            .then(|| {
                Eintrag::StornoBestaetigt {
                    nr,
                    kennung: kennung.clone(),
                }
                .text()
            })
        });
        let abgleich = (pilot.abgleich.as_ref() != Some(&abgleich) || pilot.halt != probenhalt)
            .then(|| Eintrag::Abgleich(abgleich).text());
        let eintraege = [kennung.as_deref(), abgleich.as_deref(), storno.as_deref()];

        // Auch die Kennung erst nach vollständig geprüfter Buchung bestätigen.
        let mut pruefstand = stand.clone();
        for eintrag in eintraege.into_iter().flatten() {
            pruefstand
                .anwenden(Art::IbkrPilot, eintrag)
                .map_err(|_| Pilotfehler::Halt(Haltgrund::Widerspruch))?;
        }
        let zustand = pruefstand
            .auftrag(nr)
            .ok_or(Pilotfehler::Halt(Haltgrund::Widerspruch))?
            .zustand;
        for eintrag in eintraege.into_iter().flatten() {
            self.journal.schreibe_ibkr_pilot(eintrag)?;
        }
        abgleichergebnis(zustand, probenhalt)
    }

    fn beende_vor_versand(&mut self) -> Result<AuftragsZustand, Pilotfehler> {
        use AuftragsZustand::{Reserviert, Verworfen};
        let stand = self.stand();
        let kein_auftrag = Pilotfehler::Vorpruefung("Keine Pilotreservierung zum Wiederanlauf");
        let Some(lage) = stand.auftraege().last() else {
            return Err(kein_auftrag);
        };
        let nr = lage.beleg.nr;
        let probe_bereit = match nr.saturating_sub(stand.vortage) {
            1 => stand.letzter_ibkr_pilot().is_none(),
            2 => stornoprobe_zustand_belegt(stand),
            _ => false,
        };
        if !ausgangskonto(stand)
            || !probe_bereit
            || lage.beleg.topf != TopfId::A
            || lage.beleg.richtung != Richtung::Kauf
            || !matches!(lage.zustand, Reserviert | Verworfen)
        {
            return Err(kein_auftrag);
        }
        if lage.zustand == Reserviert {
            self.journal.melde(nr, &Meldung::Verworfen)?;
        }
        Ok(Verworfen)
    }

    fn neue_referenz(&self, nr: u64, jetzt: Zeitpunkt) -> Result<String, Pilotfehler> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Pilotfehler::Vorpruefung("Zeit für orderRef nicht verfügbar"))?
            .as_nanos();
        let (_, journalhash) = self.journal.bestaetigt();
        let pid = std::process::id();
        let versuch = VERSUCH_NR.fetch_add(1, Ordering::Relaxed);
        let basis = format!(
            "{};{journalhash};{nr};{jetzt};{nanos};{pid};{versuch}",
            self.konto
        );
        let hash = Sha256::digest(basis.as_bytes());
        let kuerzel = hash
            .get(..12)
            .ok_or(Pilotfehler::Vorpruefung("orderRef nicht berechenbar"))?;
        Ok(format!("c1-{}", crate::datei::hex(kuerzel)))
    }

    fn pilot(&self) -> Result<&Pilotstand, Pilotfehler> {
        self.stand()
            .letzter_ibkr_pilot()
            .ok_or(Pilotfehler::Vorpruefung(
                "Kein belegter Versandversuch. Kein Versand beim Wiederanlauf.",
            ))
    }

    fn belege(&mut self, eintrag: &Eintrag) -> Result<(), JournalFehler> {
        self.journal.schreibe_ibkr_pilot(&eintrag.text())
    }

    fn halte(&mut self, grund: Haltgrund) -> Result<AuftragsZustand, Pilotfehler> {
        let pilot = self.pilot()?;
        let grund = pilot
            .halt
            .filter(|alt| alt.fuellprobe_dauerhaft() && !grund.endgueltig())
            .unwrap_or(grund);
        if pilot.halt != Some(grund) {
            self.belege(&Eintrag::Halt {
                nr: pilot.versand.nr,
                grund,
            })?;
        }
        Err(Pilotfehler::Halt(grund))
    }

    fn verarbeite(
        &mut self,
        antwort: Result<Option<Brokerorder>, Brokerausfall>,
    ) -> Result<AuftragsZustand, Pilotfehler> {
        let order = match antwort {
            Ok(Some(order)) => order,
            Ok(None) => return self.halte(Haltgrund::KeinEindeutigerAuftrag),
            Err(fehler) => return self.halte(brokerausfall(fehler)),
        };
        let pilot = self.pilot()?;
        let nr = pilot.versand.nr;
        let lage = self
            .stand()
            .auftrag(nr)
            .ok_or(Pilotfehler::Halt(Haltgrund::Widerspruch))?;
        let soll = &lage.beleg;
        if !antwort_passt(self.stand(), pilot, soll, &order) {
            return self.halte(Haltgrund::Widerspruch);
        }
        let isin = soll.isin.clone();
        if pilot.broker.is_none() {
            self.belege(&Eintrag::Kennung {
                nr,
                broker_id: order.broker_id,
                angelegt: order.angelegt,
            })?;
        }
        let abgleich = match Abgleich::neu(nr, &isin, order) {
            Ok(abgleich) => abgleich,
            Err(grund) => return self.halte(grund),
        };
        let pilot = self.pilot()?;
        if pilot
            .abgleich
            .as_ref()
            .is_some_and(|alt| abgleich.korrigiert(alt))
        {
            return self.halte(Haltgrund::Korrektur);
        }
        if pilot.abgleich.as_ref() != Some(&abgleich)
            || pilot.halt != pilot.halt_nach_abgleich(&abgleich)
        {
            match self.belege(&Eintrag::Abgleich(abgleich)) {
                Ok(()) => {}
                Err(JournalFehler::Abgelehnt(_)) => return self.halte(Haltgrund::Widerspruch),
                Err(andere) => return Err(andere.into()),
            }
        }
        let zustand = self
            .stand()
            .auftrag(nr)
            .map(|lage| lage.zustand)
            .ok_or(Pilotfehler::Halt(Haltgrund::Widerspruch))?;
        abgleichergebnis(zustand, self.pilot()?.halt)
    }
}

fn storno_antwort(
    bereich: &Bereich<Papier>,
    sitzung: &mut dyn Papiersender,
    client: i32,
    kennung: &StornoKennung,
) -> Result<Brokerorder, Haltgrund> {
    let StornoAntwort {
        kennung: identitaet,
        order,
    } = sitzung
        .storniere(&EigenerStornoversuch { kennung })
        .map_err(brokerausfall)?
        .ok_or(Haltgrund::Unvollstaendig)?;
    if identitaet != *kennung || !kennung.passt(&order, client) {
        return Err(Haltgrund::Widerspruch);
    }
    let (port, konten) = sitzung.identitaet().map_err(brokerausfall)?;
    if port != bereich.port()
        || !matches!(konten.as_slice(), [konto] if konto == bereich.konto())
        || sitzung.storno_client() != Some(client)
    {
        return Err(Haltgrund::Widerspruch);
    }
    Ok(order)
}

fn abgleichergebnis(
    zustand: AuftragsZustand,
    halt: Option<Haltgrund>,
) -> Result<AuftragsZustand, Pilotfehler> {
    match halt {
        Some(grund)
            if !(grund.fuellprobe_dauerhaft()
                && matches!(
                    zustand,
                    AuftragsZustand::Storniert | AuftragsZustand::Gefuellt
                )) =>
        {
            Err(Pilotfehler::Halt(grund))
        }
        _ => Ok(zustand),
    }
}

fn antwort_passt(
    stand: &Stand,
    pilot: &Pilotstand,
    soll: &AuftragsBeleg,
    order: &Brokerorder,
) -> bool {
    let versand = &pilot.versand;
    order.konto == versand.konto
        && order.kontrakt == versand.kontrakt
        && order.referenz == versand.referenz
        && order.stueck == soll.stueck
        && order.limit == soll.limit
        && order.richtung == soll.richtung
        && order.orderart == "LMT"
        && order.gueltigkeit == "DAY"
        && order.waehrung == LANGFRIST.waehrung
        && order.broker_id != 0
        && !stand.ibkr_id_belegt(versand.nr, order.broker_id)
        && order.angelegt.is_none_or(|zeit| versand.zeit_passt(zeit))
        && pilot.broker.is_none_or(|(id, zeit)| {
            id == order.broker_id && zeit.zip(order.angelegt).is_none_or(|(alt, neu)| alt == neu)
        })
}

pub(crate) fn pruefe_journalart(stand: &Stand, art: Art, inhalt: &str) -> Result<(), String> {
    if stand.ibkr_piloten.is_empty() && !stand.hat_ibkr_papier_start() {
        return Ok(());
    }
    let gesperrt = match art {
        Art::EchtAbgleich
        | Art::EchtVersand
        | Art::Stopp
        | Art::Ausstiegsabgleich
        | Art::Topf
        | Art::TopfUmbuchung
        | Art::Kapitalmassnahme
        | Art::Abrechnungstag
        | Art::Abschluss
        | Art::NotbremseFreigabe
        | Art::PapierFreigabe
        | Art::Jahresrahmen => true,
        Art::Auftrag => !match stand.letzte_kennung().saturating_sub(stand.vortage) {
            0 => {
                stand.letzter_ibkr_pilot().is_none()
                    && inhalt.starts_with(&format!("{};", stand.vortage.saturating_add(1)))
            }
            1 => {
                stornoprobe_zustand_belegt(stand)
                    && inhalt.starts_with(&format!("{};", stand.vortage.saturating_add(2)))
            }
            _ => false,
        },
        // Nach einem Abbruch vor dem Versandbeleg darf der Wiederanlauf die Reservierung lösen.
        Art::Zustand => !match stand.letzte_kennung().saturating_sub(stand.vortage) {
            1 => {
                stand.letzter_ibkr_pilot().is_none()
                    && inhalt == format!("{};verworfen", stand.vortage.saturating_add(1))
            }
            2 => {
                stornoprobe_zustand_belegt(stand)
                    && inhalt == format!("{};verworfen", stand.vortage.saturating_add(2))
            }
            _ => false,
        },
        _ => false,
    };
    if gesperrt {
        return Err("IBKR-Pilotkonto: Handelsstand nur über Pilotbelege".into());
    }
    Ok(())
}

fn brokerausfall(fehler: Brokerausfall) -> Haltgrund {
    match fehler {
        Brokerausfall::KeineAntwort => Haltgrund::KeineAntwort,
        Brokerausfall::Unvollstaendig
        | Brokerausfall::VortagesschlussFehlt
        | Brokerausfall::GeldOderBriefkursFehlt
        | Brokerausfall::BriefkursAusserhalbLimit
        | Brokerausfall::KeinStornolimitUnterGeldkurs => Haltgrund::Unvollstaendig,
        Brokerausfall::FuellprobeUngeklaert => Haltgrund::FuellprobeStornoUnbestaetigt,
    }
}

fn vorpruefungsfehler(fehler: Brokerausfall) -> Pilotfehler {
    Pilotfehler::Vorpruefung(match fehler {
        Brokerausfall::VortagesschlussFehlt => "Vortagesschluss fehlt im verzögerten Kurs.",
        Brokerausfall::GeldOderBriefkursFehlt => "Geld- oder Briefkurs fehlt im verzögerten Kurs.",
        Brokerausfall::BriefkursAusserhalbLimit => {
            "Briefkurs außerhalb des erlaubten Limitbereichs. Später erneut versuchen."
        }
        Brokerausfall::KeinStornolimitUnterGeldkurs => {
            "Kein zulässiges Storno-Limit unter dem Geldkurs. Später erneut versuchen."
        }
        _ => "Broker-Vorprüfung fehlt",
    })
}

fn stornoprobe_zustand_belegt(stand: &Stand) -> bool {
    stand
        .letzter_ibkr_pilot()
        .is_some_and(|pilot| stornozustand_belegt(stand, pilot))
}

fn storno_belegt(stand: &Stand, pilot: &Pilotstand) -> bool {
    pilot.storno_bestaetigt && stornozustand_belegt(stand, pilot)
}

/// Für das Lesen früherer Journalzeilen bleibt der alte Stornozustand zulässig.
fn stornozustand_belegt(stand: &Stand, pilot: &Pilotstand) -> bool {
    pilot.versand.probe == Probe::Storno
        && pilot.broker.is_some()
        && pilot.halt.is_none()
        && pilot
            .abgleich
            .as_ref()
            .is_some_and(Abgleich::storno_ohne_fuellung)
        && stand
            .auftrag(stand.vortage.saturating_add(1))
            .is_some_and(|lage| lage.zustand == AuftragsZustand::Storniert)
}

fn zweites_volumen_passt(stand: &Stand, limit: Cent, stueck: u64) -> bool {
    stand
        .auftrag(stand.vortage.saturating_add(1))
        .and_then(|lage| lage.beleg.limit.mal_stueck(lage.beleg.stueck))
        .zip(limit.mal_stueck(stueck))
        .is_some_and(|(erstes, zweites)| zweites <= erstes)
}

fn pruefe_start(
    stand: &Stand,
    probe: Probe,
    genehmigung: &GenehmigterAuftrag,
    jetzt: Zeitpunkt,
) -> Result<(), Pilotfehler> {
    let auftrag = genehmigung.auftrag();
    let bereit = match probe {
        Probe::Kauf | Probe::Storno => {
            stand.letzte_kennung() == stand.vortage
                && (stand.vortage == 0 || probe == Probe::Storno)
        }
        Probe::Fuellung => {
            stand.letzte_kennung() == stand.vortage.saturating_add(1)
                && stand
                    .letzter_ibkr_pilot()
                    .is_some_and(|p| storno_belegt(stand, p) && jetzt >= p.versand.zeit)
                && zweites_volumen_passt(stand, auftrag.limit, auftrag.stueck)
        }
    };
    if !ausgangskonto(stand) || !bereit {
        return Err(Pilotfehler::Vorpruefung(
            "Das Langfrist-Papierjournal erlaubt diese Probe nicht",
        ));
    }
    if auftrag.kennung.nr() != stand.vortage.saturating_add(probe.nr())
        || auftrag.richtung != Richtung::Kauf
        || (probe == Probe::Kauf && genehmigung.ist_papierprobe())
        || genehmigung.beleg().anlass.zwingend()
        || genehmigung.stopp_bp().is_some()
        || !genehmigung.nach().is_empty()
    {
        return Err(Pilotfehler::Vorpruefung(
            "Nur der freiwillige Langfrist-Kauf mit passender Journalnummer ist zulässig",
        ));
    }
    Ok(())
}

fn ausgangskonto(stand: &Stand) -> bool {
    stand.format() == crate::FORMAT
        && stand.papier_halt().is_none()
        && stand.abrechnungstag().is_none()
        && stand.abschluss().is_none()
        && stand.toepfe().len() == 1
        && stand.startgeld_je_topf(TopfId::A) == Some(LANGFRIST.startkapital)
        && stand
            .toepfe()
            .get(&TopfId::A)
            .is_some_and(|t| t.bargeld() == LANGFRIST.startkapital && t.positionen().is_empty())
}

fn waehrend_xetra(zeit: Zeitpunkt) -> Option<()> {
    let tag = zeit.frankfurt_tag()?;
    let beginn = Zeitpunkt::frankfurt(tag, 9, 0, 0)?;
    (Boerse::Xetra.handelstag(tag) && zeit >= beginn && zeit < Boerse::Xetra.schluss(tag)?)
        .then_some(())
}

fn kurszeit_passt(abruf: Zeitpunkt, jetzt: Zeitpunkt) -> bool {
    waehrend_xetra(jetzt).is_some()
        && jetzt
            .sekunden_seit(abruf)
            .is_some_and(|alter| (0..=Grenzen::standard().kurs_hoechstalter_s()).contains(&alter))
}

fn pruefe_nachweis(
    stand: &Stand,
    konto: &str,
    genehmigung: &GenehmigterAuftrag,
    n: &Vorpruefung,
    jetzt: Zeitpunkt,
) -> Option<()> {
    let k = &n.kontrakt;
    let a = genehmigung.auftrag();
    let ueberschuss = stand.ibkr_papier_ueberschuss(konto).ok()?;
    let journalbargeld = stand.toepfe().get(&TopfId::A)?.bargeld();
    let erwartetes_gesamtbargeld = journalbargeld.checked_add(ueberschuss)?;
    crate::konto::Brokerdeckung {
        auszug: &n.auszug,
        abgerechnet: n.abgerechnet,
        nicht_verwendbar: ueberschuss,
    }
    .pruefe(stand, a)?;
    let verfuegbar = journalbargeld.min(n.verfuegbar?.checked_sub(ueberschuss)?);
    let auszug = &n.auszug;
    let limitkorridor = limitkorridor(k.letzter_kurs)?;
    let plus_puffer = kaufvolumen_passt(&a.isin, a.limit, a.stueck)?;
    let bedarf = plus_puffer
        .checked_add(LANGFRIST.ordergebuehr_max)?
        .checked_add(LANGFRIST.gebuehrenpuffer)?;
    let sprung_passt = kursabstand_passt(
        k.letzter_kurs,
        k.vortagesschluss,
        Grenzen::standard().max_kurssprung_bp(),
    )?;
    let spread_passt = kursspanne_passt(k.geld, k.brief)?;
    (n.konto == konto
        && n.papier
        && n.waehrung == LANGFRIST.waehrung
        && n.tarif == LANGFRIST.tarif
        && n.aktien_etf_rechte
        && auszug.bargeld == erwartetes_gesamtbargeld
        && verfuegbar >= bedarf
        && auszug.bestand.is_empty()
        && auszug.offene.is_empty()
        && auszug.fremde_waehrungen.is_empty()
        && k.id > 0
        && k.isin == a.isin
        && k.waehrung == LANGFRIST.waehrung
        && k.routing == LANGFRIST.routing
        && k.fortlaufender_handel
        && kurszeit_passt(k.abruf, jetzt)
        && sprung_passt
        && spread_passt
        && limitkorridor.contains(&a.limit))
    .then_some(())
}

fn kursspanne_passt(geld: Preis, brief: Preis) -> Option<bool> {
    let geld = i128::from(geld.fein());
    let brief = i128::from(brief.fein());
    // Kap. 18: maximal 50 Basispunkte der Mitte aus Geld- und Briefkurs.
    let spread = brief.checked_sub(geld)?.checked_mul(20_000)?;
    let grenze = brief.checked_add(geld)?.checked_mul(50)?;
    Some(geld > 0 && geld <= brief && spread <= grenze)
}

fn kursabstand_passt(kurs: Preis, bezug: Preis, max_bp: i64) -> Option<bool> {
    let kurs = i128::from(kurs.fein());
    let bezug = i128::from(bezug.fein());
    let abstand = kurs.checked_sub(bezug)?.checked_abs()?;
    let abstand_skaliert = abstand.checked_mul(i128::from(depot_kern::BP_GANZ))?;
    let grenze = bezug.checked_mul(i128::from(max_bp))?;
    Some(kurs > 0 && bezug > 0 && abstand_skaliert <= grenze)
}

/// Zulässiger Cent-Korridor um den belegten letzten Kurs.
pub fn limitkorridor(letzter_kurs: Preis) -> Option<std::ops::RangeInclusive<Cent>> {
    let abstand = Grenzen::standard().limit_abstand_bp();
    let min = letzter_kurs.mal_bp(depot_kern::BP_GANZ.checked_sub(abstand)?, Rundung::Auf)?;
    let max = letzter_kurs.mal_bp(depot_kern::BP_GANZ.checked_add(abstand)?, Rundung::Ab)?;
    (letzter_kurs > Preis::NULL && min <= max).then_some(min..=max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn papierprobe_rundet_nur_den_zulaessigen_cent_korridor_nach_innen() {
        assert_eq!(
            limitkorridor(Preis::aus_fein(49_925_000)),
            Some(Cent(4_943)..=Cent(5_042))
        );
        assert_eq!(limitkorridor(Preis::NULL), None);
        assert_eq!(limitkorridor(Preis::aus_fein(1)), None);
    }

    #[test]
    fn fehlendes_stornolimit_wird_in_der_vorpruefung_erklaert() {
        let fehler = Brokerausfall::KeinStornolimitUnterGeldkurs;
        assert!(matches!(
            vorpruefungsfehler(fehler),
            Pilotfehler::Vorpruefung(
                "Kein zulässiges Storno-Limit unter dem Geldkurs. Später erneut versuchen."
            )
        ));
        assert_eq!(brokerausfall(fehler), Haltgrund::Unvollstaendig);
    }

    #[test]
    fn kursgrenzen_erkennen_abstand_unterhalb_eines_cents() {
        let geld = Preis::aus_fein(99_750_000);
        assert_eq!(
            kursspanne_passt(geld, Preis::aus_fein(100_250_000)),
            Some(true)
        );
        assert_eq!(
            kursspanne_passt(geld, Preis::aus_fein(100_250_001)),
            Some(false)
        );

        let bezug = Preis::aus_fein(100_000_000);
        let max_bp = Grenzen::standard().max_kurssprung_bp();
        for (kurs, passt) in [
            (115_000_000, true),
            (115_000_001, false),
            (85_000_000, true),
            (84_999_999, false),
        ] {
            assert_eq!(
                kursabstand_passt(Preis::aus_fein(kurs), bezug, max_bp),
                Some(passt)
            );
        }
    }

    #[test]
    fn aktiengrenze_rechnet_den_kaufpuffer_mit() -> Result<(), String> {
        let isin = Isin::neu("DE0007164600").map_err(|e| format!("{e:?}"))?;
        assert_eq!(
            kaufvolumen_passt(&isin, Cent(29_702), 1),
            Some(Cent(30_000))
        );
        assert_eq!(kaufvolumen_passt(&isin, Cent(29_703), 1), None);
        Ok(())
    }
}

/// Genau ein nächster Schritt aus dem gesperrten Journal, unabhängig vom Dienstverlauf.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Papierschritt {
    Storno,
    Fuellung,
    NurLesen,
}

impl Stand {
    pub fn papierschritt(&self, konto: &str) -> Option<Papierschritt> {
        if let Some(lage) = self.offene_auftraege().next() {
            if lage.zustand == AuftragsZustand::Reserviert
                && matches!(lage.beleg.nr.saturating_sub(self.vortage), 1 | 2)
                && ausgangskonto(self)
            {
                return Some(Papierschritt::NurLesen);
            }
            return self
                .pilotabfrage(konto)
                .ok()
                .flatten()
                .map(|_| Papierschritt::NurLesen);
        }
        if !ausgangskonto(self) {
            return None;
        }
        match (
            self.letzte_kennung().checked_sub(self.vortage)?,
            self.ibkr_praxisproben(konto),
        ) {
            (0, (Praxisprobe::Offen, Praxisprobe::Offen))
                if self.letzter_ibkr_pilot().is_none() =>
            {
                Some(Papierschritt::Storno)
            }
            (1, (Praxisprobe::Journalbeleg, Praxisprobe::Offen)) => Some(Papierschritt::Fuellung),
            _ => None,
        }
    }
}
