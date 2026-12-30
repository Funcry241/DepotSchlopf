//! Kursreaktionen aus dem bestätigten Papierjournal. Beide Märkte starten am ersten
//! erreichbaren eigenen Schluss. Die Beobachtung um den Abruf herum hat ein eigenes Fenster.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::fmt;
use std::ops::Bound::{Excluded, Included, Unbounded};

use depot_journal::{KursBeleg, NachrichtBeleg, Stand, TerminBeleg, aufloesung::zieltag};
use depot_kern::liste::{Wert, boerse_von, papierorder_schluss};
use depot_kern::termin::{NACH_BOERSENSCHLUSS, QUELLE_ERGEBNISSE, VOR_BOERSENBEGINN};
use depot_kern::{BP_GANZ, Betroffen, Boerse, Datum, Herkunft, Isin, Preis, Zeitbezug, Zeitpunkt};
use depot_sim::handelsvergleich::ist_quellen_schlusskurs;

mod bezug;
mod gegenprobe;
mod gewicht;
pub mod langfrist;
pub mod quellenrang;
pub mod weltmodell;
pub use gegenprobe::{Fehlervergleich, Gegenprobe, pruefe_spaeter};
mod normierung;

pub const HORIZONTE: [u8; 21] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
];
pub const MIN_VORFENSTER: usize = 40;
const MAX_VORFENSTER: usize = 60;
const FUENF: u8 = 5;
const ZWEI_PROZENTPUNKTE: u64 = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Ereignisart {
    Termin,
    AdHoc,
    Meldung,
}

impl Ereignisart {
    pub fn kennung(self) -> &'static str {
        match self {
            Self::Termin => "termin",
            Self::AdHoc => "ad_hoc",
            Self::Meldung => "meldung",
        }
    }
}

impl fmt::Display for Ereignisart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Termin => "Termin",
            Self::AdHoc => "Ad-hoc",
            Self::Meldung => "Meldung",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zeitraum {
    pub von: Datum,
    pub bis: Datum,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kursstelle {
    WertStart,
    WertZiel,
    EunlStart,
    EunlZiel,
}

impl Kursstelle {
    pub fn text(self) -> &'static str {
        match self {
            Self::WertStart => "Bezugsschluss des Werts fehlt",
            Self::WertZiel => "Zielschluss des Werts fehlt",
            Self::EunlStart => "Bezugsschluss von EUNL fehlt",
            Self::EunlZiel => "Zielschluss von EUNL fehlt",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Messung {
    pub wert_bp: i64,
    pub eunl_bp: i64,
    pub ueberschuss_bp: i64,
    /// Ab dieser Abrufzeit lagen die Kurs- und Dividendenbelege vor.
    pub belegt_ab: Zeitpunkt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ergebnis {
    Ausstehend,
    KursFehlt(Vec<Kursstelle>),
    Kapitalmassnahme,
    DividendeOffen,
    Splitverdacht,
    NichtBerechenbar,
    Aufgeloest(Messung),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BetaQuelle {
    Einfach,
    Dimson,
}

impl BetaQuelle {
    pub fn kennung(self) -> &'static str {
        match self {
            Self::Einfach => "einfach",
            Self::Dimson => "dimson",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DimsonStatus {
    Geschaetzt,
    ZuWenigTripel,
    Kollinear,
    NichtBerechenbar,
}

impl DimsonStatus {
    pub fn kennung(self) -> &'static str {
        match self {
            Self::Geschaetzt => "geschaetzt",
            Self::ZuWenigTripel => "zu_wenig_tripel",
            Self::Kollinear => "kollinear",
            Self::NichtBerechenbar => "nicht_berechenbar",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vorfenster {
    pub paare: usize,
    pub beta_millionstel: Option<i64>,
    pub sigma_millionstel: Option<i64>,
    pub dimson_paare: Option<usize>,
    pub dimson_beta_millionstel: Option<i64>,
    pub beta_quelle: BetaQuelle,
    pub dimson_status: Option<DimsonStatus>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abnormal {
    /// Kursrendite nach Abzug der mit Beta gewichteten EUNL-Rendite, in Millionsteln.
    pub ar_millionstel: i64,
    /// Abnormaler Überschuss in Einheiten der täglichen Streuung, in Millionsteln.
    pub z_millionstel: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folge {
    pub handelstage: u8,
    pub wert: Zeitraum,
    pub eunl: Zeitraum,
    pub ergebnis: Ergebnis,
    pub abnormal: Option<Abnormal>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zuordnung {
    pub erstmeldung: bool,
    pub nicht_trennbar: bool,
    /// Ab dieser Sitzung liegt eine weitere bekannte Meldung im Messfenster.
    pub ueberlagert_ab: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folgezeile {
    pub quelle: String,
    pub art: Ereignisart,
    pub isin: Isin,
    pub abruf: Zeitpunkt,
    /// Bei Terminfenstern ist dies die Zeitgrenze für die Messung.
    pub anker: Zeitpunkt,
    /// Einschließlich ausgelassener Belege, ab eins je Journalart.
    pub beleg: usize,
    pub zeit_unscharf: bool,
    pub zuordnung: Zuordnung,
    pub termin_nachgeaendert: bool,
    pub dividende_unbelegt: bool,
    pub vorfenster: Vorfenster,
    pub folgen: [Folge; HORIZONTE.len()],
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bericht {
    pub ohne_wert: usize,
    pub nicht_datierbar: usize,
    /// Quelle und Abrufzeit je Meldung mit mindestens einem unklaren Namensanschluss.
    pub namensanschluss_unklar: Vec<(String, Zeitpunkt)>,
    pub zeilen: Vec<Folgezeile>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Quellenstand {
    pub handelstage: u8,
    pub quelle: String,
    pub art: Ereignisart,
    pub gesamt_faellig: usize,
    pub zurechenbar: usize,
    pub faellig: usize,
    pub aufgeloest: usize,
    pub artmittel_millionstel: Option<u64>,
    pub gewicht_millionstel: Option<u64>,
    pub normierte_faelle: usize,
    pub median_bp: Option<u64>,
    pub median_z_millionstel: Option<u64>,
    pub vorfenster_zu_kurz: usize,
    pub streuung_null: usize,
    pub normierung_offen: usize,
    pub ueber_200_bp: usize,
    pub einzeln_auswertbar: usize,
    pub nicht_zurechenbar: usize,
    pub kapitalmassnahme: usize,
    pub splitverdacht: usize,
    pub zeit_unscharf: usize,
    pub wiederholt: usize,
    pub kollision: usize,
    pub ueberlagert: usize,
}

impl Quellenstand {
    fn neu(zeile: &Folgezeile, handelstage: u8) -> Self {
        Self {
            handelstage,
            quelle: zeile.quelle.clone(),
            art: zeile.art,
            gesamt_faellig: 0,
            zurechenbar: 0,
            faellig: 0,
            aufgeloest: 0,
            artmittel_millionstel: None,
            gewicht_millionstel: None,
            normierte_faelle: 0,
            median_bp: None,
            median_z_millionstel: None,
            vorfenster_zu_kurz: 0,
            streuung_null: 0,
            normierung_offen: 0,
            ueber_200_bp: 0,
            einzeln_auswertbar: 0,
            nicht_zurechenbar: 0,
            kapitalmassnahme: 0,
            splitverdacht: 0,
            zeit_unscharf: 0,
            wiederholt: 0,
            kollision: 0,
            ueberlagert: 0,
        }
    }

    fn zaehle(&mut self, zeile: &Folgezeile, folge: &Folge) -> Option<(u64, Option<u64>)> {
        let ergebnis = &folge.ergebnis;
        if *ergebnis == Ergebnis::Ausstehend {
            return None;
        }
        let zeit_unscharf = zeile.zeit_unscharf;
        let ueberlagert = zeile
            .zuordnung
            .ueberlagert_ab
            .is_some_and(|ab| ab <= folge.handelstage);
        let zurechenbar = zeile.zuordnung.erstmeldung
            && !zeile.zuordnung.nicht_trennbar
            && !ueberlagert
            && !zeit_unscharf;
        self.gesamt_faellig = self.gesamt_faellig.saturating_add(1);
        self.zurechenbar = self.zurechenbar.saturating_add(usize::from(zurechenbar));
        self.nicht_zurechenbar = self.gesamt_faellig.saturating_sub(self.zurechenbar);
        self.zeit_unscharf = self
            .zeit_unscharf
            .saturating_add(usize::from(zeit_unscharf));
        self.wiederholt = self
            .wiederholt
            .saturating_add(usize::from(!zeile.zuordnung.erstmeldung));
        self.kollision = self
            .kollision
            .saturating_add(usize::from(zeile.zuordnung.nicht_trennbar));
        if *ergebnis == Ergebnis::Kapitalmassnahme {
            self.kapitalmassnahme = self.kapitalmassnahme.saturating_add(1);
        }
        if *ergebnis == Ergebnis::Splitverdacht {
            self.splitverdacht = self.splitverdacht.saturating_add(1);
        }
        if zeit_unscharf {
            return None;
        }
        match ergebnis {
            Ergebnis::KursFehlt(_) => {
                self.faellig = self.faellig.saturating_add(1);
                None
            }
            Ergebnis::Aufgeloest(messung) => {
                self.faellig = self.faellig.saturating_add(1);
                self.aufgeloest = self.aufgeloest.saturating_add(1);
                if !zurechenbar {
                    return None;
                }
                let z = folge
                    .abnormal
                    .and_then(|a| a.z_millionstel)
                    .map(i64::unsigned_abs);
                if z.is_none() {
                    if zeile.vorfenster.paare < MIN_VORFENSTER {
                        self.vorfenster_zu_kurz = self.vorfenster_zu_kurz.saturating_add(1);
                    } else if zeile.vorfenster.sigma_millionstel == Some(0) {
                        self.streuung_null = self.streuung_null.saturating_add(1);
                    } else {
                        self.normierung_offen = self.normierung_offen.saturating_add(1);
                    }
                }
                Some((messung.ueberschuss_bp.unsigned_abs(), z))
            }
            _ => None,
        }
    }
}

impl Bericht {
    pub fn quellen(&self) -> Vec<Quellenstand> {
        self.quellen_am(FUENF, &BTreeMap::new())
    }

    /// Die Zuordnung wird für jedes Fenster getrennt geprüft.
    pub fn quellenvergleich(&self, stichtag: Zeitpunkt) -> Vec<Quellenstand> {
        let kalender = self
            .zeilen
            .iter()
            .filter_map(|z| z.anker.frankfurt_tag())
            .min()
            .zip(stichtag.frankfurt_tag())
            .map_or_else(BTreeMap::new, |(von, bis)| gewicht::kalender(bis, von));
        [1, FUENF, 20]
            .into_iter()
            .flat_map(|tage| self.quellen_am(tage, &kalender))
            .collect()
    }

    fn quellen_am(&self, tage: u8, kalender: &BTreeMap<Datum, u128>) -> Vec<Quellenstand> {
        let mut gruppen =
            BTreeMap::<_, (Quellenstand, Vec<u64>, Vec<u64>, Option<gewicht::Probe>)>::new();
        for zeile in &self.zeilen {
            let Some(folge) = zeile.folgen.iter().find(|f| f.handelstage == tage) else {
                continue;
            };
            let (gruppe, reaktionen, normiert, probe) = gruppen
                .entry((zeile.quelle.as_str(), zeile.art))
                .or_insert_with(|| {
                    (
                        Quellenstand::neu(zeile, tage),
                        Vec::new(),
                        Vec::new(),
                        Some(gewicht::Probe::default()),
                    )
                });
            if let Some((betrag, z)) = gruppe.zaehle(zeile, folge) {
                reaktionen.push(betrag);
                normiert.extend(z);
                if let Some((x, anteil)) =
                    z.zip(zeile.anker.frankfurt_tag().and_then(|d| kalender.get(&d)))
                {
                    *probe = probe.and_then(|p| p.fall(x, *anteil));
                }
            }
        }
        let mut aus: Vec<_> = gruppen
            .into_values()
            .map(|(mut stand, mut reaktionen, mut normiert, probe)| {
                reaktionen.sort_unstable();
                normiert.sort_unstable();
                stand.einzeln_auswertbar = reaktionen.len();
                stand.ueber_200_bp = reaktionen
                    .iter()
                    .filter(|&&bp| bp >= ZWEI_PROZENTPUNKTE)
                    .count();
                stand.median_bp = median(&reaktionen);
                stand.median_z_millionstel = median(&normiert);
                stand.normierte_faelle = normiert.len();
                (stand, probe)
            })
            .collect();
        gewicht::schaetze(&mut aus);
        aus.into_iter().map(|(stand, _)| stand).collect()
    }
}

fn median(sortiert: &[u64]) -> Option<u64> {
    let mitte = sortiert.len().checked_div(2)?;
    let rechts = *sortiert.get(mitte)?;
    if sortiert.len().is_multiple_of(2) {
        Some(rechts.midpoint(*sortiert.get(mitte.checked_sub(1)?)?))
    } else {
        Some(rechts)
    }
}

struct Ereignis<'a> {
    quelle: &'a str,
    art: Ereignisart,
    beleg: usize,
    abruf: Zeitpunkt,
    anker: Zeitpunkt,
    zeit_unscharf: bool,
    artikel: Option<&'a str>,
    termin_nachgeaendert: bool,
}

impl Ereignis<'_> {
    fn zeile(
        &self,
        isin: Isin,
        vorfenster: Vorfenster,
        folgen: [Folge; HORIZONTE.len()],
    ) -> Folgezeile {
        let dividende_unbelegt = boerse_von(&isin) == Some(Boerse::Xetra);
        Folgezeile {
            quelle: self.quelle.to_owned(),
            art: self.art,
            isin,
            abruf: self.abruf,
            anker: self.anker,
            beleg: self.beleg,
            zeit_unscharf: self.zeit_unscharf,
            zuordnung: Zuordnung {
                erstmeldung: true,
                nicht_trennbar: false,
                ueberlagert_ab: None,
            },
            termin_nachgeaendert: self.termin_nachgeaendert,
            dividende_unbelegt,
            vorfenster,
            folgen,
        }
    }
}

fn titel_und_artikel(text: &str) -> (&str, Option<&str>) {
    text.rsplit_once(" | ")
        .map_or((text, None), |(titel, artikel)| {
            let link = artikel
                .strip_prefix("https://")
                .filter(|rest| !rest.is_empty() && !rest.chars().any(char::is_whitespace))
                .map(|_| artikel);
            (titel, link)
        })
}

fn terminzeit(beleg: &TerminBeleg) -> Option<(Zeitpunkt, bool)> {
    let termin = beleg.termin();
    match termin.zeit() {
        Zeitbezug::Zeitpunkt(zeit) => Some((zeit, false)),
        Zeitbezug::Tag(tag) => {
            if beleg.quelle() == QUELLE_ERGEBNISSE {
                if termin.titel().ends_with(NACH_BOERSENSCHLUSS) {
                    let schluss = Boerse::Nyse.schluss(tag)?;
                    // Die Grenze liegt nach der Auktion. Der Schluss zählt zu Ü0 als Vorkurs.
                    return Some((
                        Zeitpunkt::aus_sekunden(schluss.sekunden().checked_add(1)?)?,
                        false,
                    ));
                }
                if termin.titel().ends_with(VOR_BOERSENBEGINN) {
                    return Some((Zeitpunkt::new_york(tag, 0, 0, 0)?, false));
                }
            }
            Some((Zeitpunkt::neu(tag, 0, 0, 0)?, true))
        }
    }
}

struct Terminstand<'a> {
    beleg: &'a TerminBeleg,
    nummer: usize,
    ereigniszeit: Zeitpunkt,
    zeit_unscharf: bool,
    nachgeaendert: bool,
}

fn terminbasis<'a, E>(
    stand: &'a Stand,
    jetzt: Zeitpunkt,
    schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<BTreeMap<&'a str, Terminstand<'a>>, E> {
    let mut termine = BTreeMap::<_, Terminstand<'_>>::new();
    for (index, beleg) in stand.termine().iter().enumerate() {
        schritt()?;
        if beleg.abruf() > jetzt || beleg.herkunft() != Herkunft::Quelle {
            continue;
        }
        let Some((ereigniszeit, zeit_unscharf)) = terminzeit(beleg) else {
            continue;
        };
        let kennung = beleg.termin().kennung();
        if let Some(alt) = termine.get_mut(kennung)
            && beleg.abruf() >= alt.ereigniszeit
        {
            alt.nachgeaendert = true;
            continue;
        }
        termine.insert(
            kennung,
            Terminstand {
                beleg,
                nummer: index.saturating_add(1),
                ereigniszeit,
                zeit_unscharf,
                nachgeaendert: false,
            },
        );
    }
    Ok(termine)
}

/// Bekannter Dividendenstichtag aus einem strukturierten Kapitalbeleg.
/// Der Stichtag allein belegt keine Gutschrift auf dem Konto.
pub fn ex_tag(beleg: &NachrichtBeleg) -> Option<(Isin, Datum)> {
    dividende(beleg).map(|(isin, tag, _)| (isin, tag))
}

fn dividende(beleg: &NachrichtBeleg) -> Option<(Isin, Datum, Preis)> {
    if beleg.quelle() != depot_kern::tiingo::QUELLE_KAPITAL {
        return None;
    }
    let (wert, zusatz) = beleg
        .text()
        .strip_prefix("Tiingo: ")?
        .rsplit_once(") · Dividende ")?;
    let (_, isin) = wert.rsplit_once(" (")?;
    let (betrag, tag) = zusatz.split_once(" USD, ex ")?;
    let tag = Datum::lies(tag)?;
    // Der Sammler schreibt euro_text() mit Dezimalkomma. Ältere Belege mit
    // Dezimalpunkt bleiben lesbar. Die Rückformatierung prüft die Gruppierung.
    let preis = if betrag.contains(',') {
        let p = Preis::lies_euro(&betrag.replace('.', "").replace(',', "."))?;
        if p.euro_text() != betrag {
            return None;
        }
        p
    } else {
        Preis::lies_euro(betrag)?
    };
    if beleg.zeit().datum() != Some(tag) || preis.fein() <= 0 {
        return None;
    }
    Some((Isin::neu(isin).ok()?, tag, preis))
}

type Ausschuettungen = BTreeMap<Isin, BTreeMap<Datum, Vec<(Zeitpunkt, Option<Preis>)>>>;

struct Kurse<'a> {
    dividenden: Ausschuettungen,
    belege: BTreeMap<&'a Isin, BTreeMap<Datum, &'a KursBeleg>>,
    kapitaltage: BTreeMap<Isin, BTreeMap<Datum, Option<Zeitpunkt>>>,
    splitverdachte: BTreeMap<Isin, (Datum, Zeitpunkt)>,
    jetzt: Zeitpunkt,
}

impl<'a> Kurse<'a> {
    fn neu<E>(
        stand: &'a Stand,
        jetzt: Zeitpunkt,
        schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
    ) -> Result<Self, E> {
        let mut belege = BTreeMap::<_, BTreeMap<_, _>>::new();
        let mut wechsel = BTreeMap::new();
        for beleg in stand.kurse().iter().take_while(|b| b.abruf() <= jetzt) {
            schritt()?;
            if ist_quellen_schlusskurs(beleg) {
                if let Some(rate) = beleg.usd_je_eur() {
                    wechsel
                        .entry((beleg.isin(), beleg.kurs().handelstag(), beleg.roh()))
                        .or_insert((beleg.abruf(), rate));
                }
                // Behalte den ersten belegten Schluss auch dann, wenn später Korrekturen eintreffen.
                belege
                    .entry(beleg.isin())
                    .or_default()
                    .entry(beleg.kurs().handelstag())
                    .or_insert(beleg);
            }
        }
        let mut dividenden = Ausschuettungen::new();
        let mut kapitaltage = BTreeMap::<_, BTreeMap<_, Option<Zeitpunkt>>>::new();
        for b in stand.kapitalmassnahmen() {
            schritt()?;
            let massnahme = &b.massnahme;
            if jetzt.datum().is_some_and(|tag| massnahme.wirksam <= tag) {
                kapitaltage
                    .entry(massnahme.isin.clone())
                    .or_default()
                    .insert(massnahme.wirksam, None);
            }
        }
        for b in stand
            .nachrichten()
            .iter()
            .take_while(|b| b.abruf() <= jetzt)
        {
            schritt()?;
            if let Some((isin, tag)) = depot_journal::kapitalmassnahme::tiingo_split(b) {
                let bekannt = kapitaltage.entry(isin).or_default().entry(tag).or_default();
                if bekannt.is_none_or(|vorher| b.abruf() < vorher) {
                    *bekannt = Some(b.abruf());
                }
            } else if let Some((isin, tag, usd)) = dividende(b) {
                // Nur der belegte Ex-Tag derselben Rohantwort, nie ein späterer Tageskurs.
                let fx = wechsel.get(&(&isin, tag, b.roh())).filter(|(zeit, _)| {
                    *zeit <= b.abruf() && Boerse::Nyse.schluss(tag) == Some(b.zeit())
                });
                let euro =
                    fx.and_then(|(_, rate)| depot_kern::Devisen::mit_referenzkurs(usd, *rate));
                let ab = b.abruf();
                dividenden
                    .entry(isin)
                    .or_default()
                    .entry(tag)
                    .or_default()
                    .push((ab, euro));
            }
        }
        let splitverdachte = depot_journal::splitverdacht::aktiv(stand, Some(jetzt))
            .into_iter()
            .filter_map(|(isin, b)| Some((isin, (b.zeit().datum()?, b.abruf()))))
            .collect();
        Ok(Self {
            dividenden,
            belege,
            kapitaltage,
            splitverdachte,
            jetzt,
        })
    }

    fn kurs(&self, isin: &Isin, tag: Datum) -> Option<&KursBeleg> {
        self.belege.get(isin)?.get(&tag).copied()
    }

    fn kapitalmassnahme(&self, isin: &Isin, z: Zeitraum, vor: Option<Zeitpunkt>) -> bool {
        self.kapitaltage.get(isin).is_some_and(|tage| {
            tage.range((Excluded(z.von), Included(z.bis)))
                .any(|(_, bekannt)| vor.is_none_or(|anker| bekannt.is_some_and(|b| b < anker)))
        })
    }

    fn splitverdacht(&self, isin: &Isin, z: Zeitraum, vor: Option<Zeitpunkt>) -> bool {
        self.splitverdachte.get(isin).is_some_and(|&(tag, abruf)| {
            tag > z.von && tag <= z.bis && vor.is_none_or(|anker| abruf < anker)
        })
    }

    // Brutto je Aktie ohne Wiederanlage. Am Startschluss ist der Abschlag bereits im Preis.
    fn endwert(
        &self,
        isin: &Isin,
        z: Zeitraum,
        vor: Option<Zeitpunkt>,
    ) -> Option<(Preis, Zeitpunkt)> {
        let ende = self.kurs(isin, z.bis)?;
        let mut wert = ende.kurs().preis();
        let mut ab = ende.abruf();
        if let Some(tage) = self.dividenden.get(isin) {
            for (_, belege) in tage.range((Excluded(z.von), Included(z.bis))) {
                let mut einmal = None;
                for &(zeit, betrag) in belege {
                    if vor.is_some_and(|t| zeit >= t) {
                        continue;
                    }
                    let euro = betrag?;
                    if einmal.is_some_and(|p| p != euro) {
                        return None;
                    }
                    if einmal.is_none() {
                        einmal = Some(euro);
                        ab = ab.max(zeit);
                    }
                }
                if let Some(euro) = einmal {
                    wert = wert.checked_add(euro)?;
                }
            }
        }
        Some((wert, ab))
    }

    fn vor_rendite(&self, isin: &Isin, z: Zeitraum, anker: Zeitpunkt) -> Option<i64> {
        if self.kapitalmassnahme(isin, z, Some(anker)) || self.splitverdacht(isin, z, Some(anker)) {
            return None;
        }
        let start = self.kurs(isin, z.von)?;
        let ende = self.kurs(isin, z.bis)?;
        if start.abruf() >= anker || ende.abruf() >= anker {
            return None;
        }
        normierung::rendite(start.kurs().preis(), self.endwert(isin, z, Some(anker))?.0)
    }

    fn vorfenster(&self, wert: &Isin, eunl: &Isin, anker: Zeitpunkt) -> Vorfenster {
        let dimson = boerse_von(wert) == Some(Boerse::Nyse);
        let mut paare = Vec::new();
        let mut tripel = Vec::new();
        if let Some(((w, e), tag)) = boerse_von(wert).zip(boerse_von(eunl)).zip(anker.datum()) {
            let gemeinsam = |tag| w.handelstag(tag) && e.handelstag(tag);
            let letzter = std::iter::successors(Some(tag), |d| d.plus_tage(-1)).find(|&d| {
                gemeinsam(d)
                    && [w, e]
                        .into_iter()
                        .all(|b| b.schluss(d).is_some_and(|schluss| schluss < anker))
            });
            let davor = |d: Datum| {
                std::iter::successors(d.plus_tage(-1), |d| d.plus_tage(-1)).find(|&d| gemeinsam(d))
            };
            // Die jüngste gemeinsame Sitzung bleibt als Abstand vor dem Ereignis frei.
            let mut bis = letzter.and_then(davor);
            let mut eunl_folgetag = None;
            for _ in 0..MAX_VORFENSTER {
                let Some(ziel) = bis else { break };
                let Some(von) = davor(ziel) else { break };
                let z = Zeitraum { von, bis: ziel };
                let markt = self.vor_rendite(eunl, z, anker);
                if let Some((x, y)) = self.vor_rendite(wert, z, anker).zip(markt) {
                    paare.push((x, y));
                    if dimson && let Some(vorlauf) = eunl_folgetag {
                        tripel.push((x, y, vorlauf));
                    }
                }
                // Ein fehlender Marktwert unterbricht auch den Vorlauf der nächsten Paarung.
                eunl_folgetag = markt;
                bis = Some(von);
            }
        }
        let vor = normierung::schaetze(&paare);
        let dimson_schaetzung = dimson.then(|| normierung::dimson(&tripel));
        let dimson_beta_millionstel = dimson_schaetzung.and_then(Result::ok);
        let dimson_status = dimson_schaetzung.map(|s| match s {
            Ok(_) => DimsonStatus::Geschaetzt,
            Err(normierung::DimsonFehler::ZuWenigTripel) => DimsonStatus::ZuWenigTripel,
            Err(normierung::DimsonFehler::Kollinear) => DimsonStatus::Kollinear,
            Err(normierung::DimsonFehler::NichtBerechenbar) => DimsonStatus::NichtBerechenbar,
        });
        let (beta_quelle, sigma_millionstel) = dimson_beta_millionstel
            .map_or((BetaQuelle::Einfach, vor.sigma_millionstel), |b| {
                (BetaQuelle::Dimson, normierung::streuung(&paare, b))
            });
        Vorfenster {
            paare: vor.paare,
            beta_millionstel: vor.beta_millionstel,
            sigma_millionstel,
            dimson_paare: dimson.then_some(tripel.len()),
            dimson_beta_millionstel,
            beta_quelle,
            dimson_status,
        }
    }

    fn ergebnis(
        &self,
        wert: &Isin,
        w: Zeitraum,
        eunl: &Isin,
        e: Zeitraum,
        vor: normierung::Schaetzung,
        handelstage: u8,
    ) -> (Ergebnis, Option<Abnormal>) {
        let spaeter = [(wert, w.bis), (eunl, e.bis)]
            .into_iter()
            .any(|(isin, tag)| {
                boerse_von(isin)
                    .and_then(|b| b.schluss(tag))
                    .is_some_and(|schluss| schluss > self.jetzt)
            });
        if spaeter {
            return (Ergebnis::Ausstehend, None);
        }
        if self.kapitalmassnahme(wert, w, None) || self.kapitalmassnahme(eunl, e, None) {
            return (Ergebnis::Kapitalmassnahme, None);
        }
        if self.splitverdacht(wert, w, None) || self.splitverdacht(eunl, e, None) {
            return (Ergebnis::Splitverdacht, None);
        }
        let kurse = [
            self.kurs(wert, w.von),
            self.kurs(wert, w.bis),
            self.kurs(eunl, e.von),
            self.kurs(eunl, e.bis),
        ];
        let [Some(w0), Some(_), Some(e0), Some(_)] = kurse else {
            return (
                Ergebnis::KursFehlt(
                    [
                        Kursstelle::WertStart,
                        Kursstelle::WertZiel,
                        Kursstelle::EunlStart,
                        Kursstelle::EunlZiel,
                    ]
                    .into_iter()
                    .zip(kurse)
                    .filter_map(|(stelle, kurs)| kurs.is_none().then_some(stelle))
                    .collect(),
                ),
                None,
            );
        };
        let Some((w1, e1)) = self.endwert(wert, w, None).zip(self.endwert(eunl, e, None)) else {
            return (Ergebnis::DividendeOffen, None);
        };
        let ergebnis =
            messung(w0, w1, e0, e1).map_or(Ergebnis::NichtBerechenbar, Ergebnis::Aufgeloest);
        let normiert = normierung::rendite(w0.kurs().preis(), w1.0)
            .zip(normierung::rendite(e0.kurs().preis(), e1.0))
            .and_then(|(w, e)| {
                let (ar, z_millionstel) = normierung::abnormal(vor, w, e, handelstage);
                ar.map(|ar_millionstel| Abnormal {
                    ar_millionstel,
                    z_millionstel,
                })
            });
        (ergebnis, normiert)
    }

    fn folgen(
        &self,
        wert: &Isin,
        eunl: &Isin,
        anker: Zeitpunkt,
    ) -> Option<(Vorfenster, [Folge; HORIZONTE.len()])> {
        let wert_start = papierorder_schluss(wert, anker)?.datum()?;
        let eunl_start = papierorder_schluss(eunl, anker)?.datum()?;
        let vorfenster = self.vorfenster(wert, eunl, anker);
        let vor = normierung::Schaetzung {
            paare: vorfenster.paare,
            beta_millionstel: vorfenster
                .dimson_beta_millionstel
                .or(vorfenster.beta_millionstel),
            sigma_millionstel: vorfenster.sigma_millionstel,
        };
        let mut folgen = Vec::with_capacity(HORIZONTE.len());
        for handelstage in HORIZONTE {
            let w = fenster(wert, anker, wert_start, handelstage)?;
            let e = fenster(eunl, anker, eunl_start, handelstage)?;
            let (ergebnis, abnormal) = self.ergebnis(wert, w, eunl, e, vor, handelstage);
            folgen.push(Folge {
                handelstage,
                wert: w,
                eunl: e,
                ergebnis,
                abnormal,
            });
        }
        Some((vorfenster, folgen.try_into().ok()?))
    }
}

fn fenster(isin: &Isin, anker: Zeitpunkt, start: Datum, tage: u8) -> Option<Zeitraum> {
    if tage != 0 {
        return Some(Zeitraum {
            von: start,
            bis: zieltag(isin, start, tage)?,
        });
    }
    let boerse = boerse_von(isin)?;
    let tag = anker.datum()?;
    let von = if boerse.handelstag(tag) && boerse.schluss(tag)? < anker {
        tag
    } else {
        boerse.bezugstag(tag)?
    };
    Some(Zeitraum { von, bis: start })
}

fn messung(
    w0: &KursBeleg,
    w1: (Preis, Zeitpunkt),
    e0: &KursBeleg,
    e1: (Preis, Zeitpunkt),
) -> Option<Messung> {
    let [a, b, c, d] = [w0.kurs().preis(), w1.0, e0.kurs().preis(), e1.0];
    Some(Messung {
        wert_bp: b.checked_sub(a)?.in_bp_von(a)?,
        eunl_bp: d.checked_sub(c)?.in_bp_von(c)?,
        ueberschuss_bp: abstand_bp(a, b, c, d)?,
        belegt_ab: w0.abruf().max(w1.1).max(e0.abruf()).max(e1.1),
    })
}

fn abstand_bp(a: Preis, b: Preis, c: Preis, d: Preis) -> Option<i64> {
    let [a, b, c, d] = [a, b, c, d].map(|preis| i128::from(preis.fein()));
    let b = b.checked_mul(i128::from(BP_GANZ))?;
    let d = d.checked_mul(i128::from(BP_GANZ))?;
    let ganz = b.checked_div(a)?.checked_sub(d.checked_div(c)?)?;
    // Vergleiche die Bruchteile separat. So wird erst der Abstand gerundet, ohne
    // das Produkt zweier Preise nochmals mit der Basispunktskala zu multiplizieren.
    let rest = b
        .checked_rem(a)?
        .checked_mul(c)?
        .cmp(&d.checked_rem(c)?.checked_mul(a)?);
    let bp = match (ganz.cmp(&0), rest) {
        (Ordering::Greater, Ordering::Less) => ganz.checked_sub(1)?,
        (Ordering::Less, Ordering::Greater) => ganz.checked_add(1)?,
        _ => ganz,
    };
    i64::try_from(bp).ok()
}

struct Tabelle<'a> {
    kurse: Kurse<'a>,
    eunl: Isin,
    ohne_wert: usize,
    nicht_datierbar: usize,
    namensanschluss_unklar: Vec<(String, Zeitpunkt)>,
    zeilen: Vec<(Option<&'a str>, Folgezeile)>,
}

impl<'a> Tabelle<'a> {
    fn zufuegen(&mut self, ereignis: &Ereignis<'a>, bezug: Vec<Isin>) {
        if bezug.is_empty() {
            self.ohne_wert = self.ohne_wert.saturating_add(1);
        }
        for isin in bezug {
            if let Some((vorfenster, folgen)) = self.kurse.folgen(&isin, &self.eunl, ereignis.anker)
            {
                self.zeilen
                    .push((ereignis.artikel, ereignis.zeile(isin, vorfenster, folgen)));
            } else {
                self.nicht_datierbar = self.nicht_datierbar.saturating_add(1);
            }
        }
    }

    fn fertig(mut self) -> Bericht {
        // Gleiche Abrufsekunden bleiben in Journalreihenfolge sichtbar.
        self.zeilen.sort_by(|(_, a), (_, b)| {
            (a.abruf, a.beleg, a.art, &a.isin).cmp(&(b.abruf, b.beleg, b.art, &b.isin))
        });
        let mut erste = BTreeMap::new();
        let mut fenster = BTreeMap::<Isin, BTreeMap<Datum, usize>>::new();
        for (link, zeile) in &mut self.zeilen {
            // Für die Überlagerung zählt jedes Dokument nur einmal.
            zeile.zuordnung.erstmeldung =
                link.is_none_or(|url| match erste.entry((zeile.isin.clone(), url)) {
                    std::collections::btree_map::Entry::Vacant(e) => {
                        e.insert((zeile.abruf, zeile.quelle.clone(), false));
                        true
                    }
                    std::collections::btree_map::Entry::Occupied(mut e) => {
                        let (erster, quelle, geteilt) = e.get_mut();
                        *geteilt |= *erster == zeile.abruf && *quelle != zeile.quelle;
                        false
                    }
                });
            if zeile.zuordnung.erstmeldung
                && zeile.anker <= self.kurse.jetzt
                && let Some(schluss) = bezugstag(zeile)
            {
                let zaehler = fenster
                    .entry(zeile.isin.clone())
                    .or_default()
                    .entry(schluss)
                    .or_default();
                *zaehler = zaehler.saturating_add(1);
            }
        }
        let mut gleichzeitige_quellen = BTreeSet::new();
        let zeilen = self
            .zeilen
            .into_iter()
            .map(|(link, mut z)| {
                if let Some((tage, start)) = fenster.get(&z.isin).zip(bezugstag(&z)) {
                    z.zuordnung.nicht_trennbar = tage.get(&start).is_some_and(|&n| n > 1);
                    z.zuordnung.ueberlagert_ab = if z.zuordnung.nicht_trennbar {
                        Some(0)
                    } else {
                        tage.range((Excluded(start), Unbounded)).next().and_then(
                            |(&naechster, _)| {
                                z.folgen
                                    .iter()
                                    .find(|f| f.wert.bis >= naechster)
                                    .map(|f| f.handelstage)
                            },
                        )
                    };
                }
                if let Some(url) = link
                    && erste
                        .get(&(z.isin.clone(), url))
                        .is_some_and(|(t, _, geteilt)| *geteilt && *t == z.abruf)
                {
                    z.zuordnung.erstmeldung =
                        gleichzeitige_quellen.insert((z.isin.clone(), url, z.quelle.clone()));
                    z.zuordnung.nicht_trennbar = true;
                }
                z
            })
            .collect();
        Bericht {
            ohne_wert: self.ohne_wert,
            nicht_datierbar: self.nicht_datierbar,
            namensanschluss_unklar: self.namensanschluss_unklar,
            zeilen,
        }
    }
}

fn bezugstag(z: &Folgezeile) -> Option<Datum> {
    z.folgen
        .iter()
        .find(|f| f.handelstage == FUENF)
        .map(|f| f.wert.von)
}

/// Berechnet die Ereignisfolgen aus dem Journal bis zum gegebenen Wissensstand.
pub fn tabelle(stand: &Stand, werte: &[Wert], jetzt: Zeitpunkt) -> Bericht {
    tabelle_mit_schritt(stand, werte, jetzt, &mut || Ok::<(), Infallible>(()))
        .unwrap_or_else(|unmoeglich| match unmoeglich {})
}

/// Dieselbe Rechnung mit Kontrollpunkten für den lokalen Hintergrundlauf.
///
/// # Errors
/// Gibt einen vom Aufrufer gemeldeten Abbruch zurück.
pub fn tabelle_mit_schritt<E>(
    stand: &Stand,
    werte: &[Wert],
    jetzt: Zeitpunkt,
    schritt: &mut (impl FnMut() -> Result<(), E> + ?Sized),
) -> Result<Bericht, E> {
    let Ok(eunl) = Isin::neu(depot_kern::messlatte::ibkr::LANGFRIST.etf_isin) else {
        return Ok(Bericht::default());
    };
    let mut tabelle = Tabelle {
        kurse: Kurse::neu(stand, jetzt, schritt)?,
        eunl,
        ohne_wert: 0,
        nicht_datierbar: 0,
        namensanschluss_unklar: Vec::new(),
        zeilen: Vec::new(),
    };
    for (index, beleg) in stand
        .nachrichten()
        .iter()
        .enumerate()
        .take_while(|(_, b)| b.abruf() <= jetzt)
    {
        schritt()?;
        let quelle = beleg.quelle();
        if depot_kern::quelle::kapitalmeldung(quelle)
            || quelle == depot_journal::splitverdacht::ENTWARNUNG
        {
            continue;
        }
        let (titel, artikel) = titel_und_artikel(beleg.text());
        let ereignis = Ereignis {
            quelle,
            art: if quelle == "finanznachrichten-adhoc" {
                Ereignisart::AdHoc
            } else {
                Ereignisart::Meldung
            },
            beleg: index.saturating_add(1),
            abruf: beleg.abruf(),
            anker: beleg.abruf(),
            zeit_unscharf: false,
            artikel,
            termin_nachgeaendert: false,
        };
        let (bezug, namensanschluss_unklar) = bezug::genannte_werte(titel, werte);
        if namensanschluss_unklar {
            tabelle
                .namensanschluss_unklar
                .push((quelle.to_owned(), beleg.abruf()));
        }
        tabelle.zufuegen(&ereignis, bezug);
    }
    for t in terminbasis(stand, jetzt, schritt)?.into_values() {
        schritt()?;
        let ereignis = Ereignis {
            quelle: t.beleg.quelle(),
            art: Ereignisart::Termin,
            beleg: t.nummer,
            abruf: t.beleg.abruf(),
            anker: t.beleg.abruf().max(t.ereigniszeit),
            zeit_unscharf: t.zeit_unscharf,
            artikel: None,
            termin_nachgeaendert: t.nachgeaendert,
        };
        let bezug = t
            .beleg
            .termin()
            .betroffen()
            .iter()
            .filter_map(|b| match b {
                Betroffen::Wert(isin) if werte.iter().any(|wert| &wert.isin == isin) => {
                    Some(isin.clone())
                }
                _ => None,
            })
            .collect();
        tabelle.zufuegen(&ereignis, bezug);
    }
    schritt()?;
    Ok(tabelle.fertig())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abstand_rundet_erst_nach_dem_abzug_zur_null() {
        let preis = Preis::aus_fein;
        assert_eq!(
            abstand_bp(preis(10_000), preis(10_001), preis(19_999), preis(20_000)),
            Some(0)
        );
        assert_eq!(
            abstand_bp(preis(19_999), preis(20_000), preis(10_000), preis(10_001)),
            Some(0)
        );
        assert_eq!(
            abstand_bp(
                preis(i64::MAX),
                preis(i64::MAX),
                preis(i64::MAX),
                preis(i64::MAX)
            ),
            Some(0)
        );
    }
}
