//! Lokale Einstellungen für neue KI-Aufrufe. Ein vorhandener unlesbarer Stand sperrt neue Aufrufe.

use crate::bereich::{Bereich, Echt, echtkonto_gueltig};
use crate::datei::{datei_da, hex, kein_link_im_pfad, schreibe_atomar};
use crate::jahresrahmen::{JahresrahmenBeleg, KEIN_BELEG};
use crate::{Journal, JournalFehler, Stand};
use depot_kern::abdruck::sha256_hex;
use depot_kern::gemini::TAGESGRENZE;
use depot_kern::modelle::{
    BeraterEinstellung, Denktiefe, KiEinstellungen, MAX_BERATER_AUFRUFE, Modell, Modellwahl,
    NeuroEmpfaenger,
};
use depot_kern::{BeraterId, Cent, Datum};
use depot_ki::{KiGrenzen, Sperre};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const DATEI: &str = "ki-einstellungen.txt";
pub const MAX_NEURO_AUFRUFE: usize = 30;
const BUDGET_DATEI: &str = "ki-budget-freigabe.txt";
const BELEG_MAX: usize = 8192;
const BUDGET_MAX: u64 = 8448;
const REGISTER_MAX: usize = 64 * 1024;
pub(crate) const REGISTER_BELEG_MAX: usize = 2 * (REGISTER_MAX + 32 * 1024);

/// Kontobereich einer KI-Anfrage. Gemeinsame Seiten wählen keinen Bereich voraus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KiKontobereich {
    Papier,
    Echt,
}

impl KiKontobereich {
    pub(crate) fn pruefe_freigabe(self) -> Result<(), Sperre> {
        match self {
            Self::Papier => Ok(()),
            Self::Echt => Err(Sperre::Kassenbuch(
                "Echtgeld-KI braucht eine bestätigte Budgetaufteilung.".into(),
            )),
        }
    }
}

/// Monatliche Aufteilung des festgeschriebenen KI-Budgets je Berater.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KiBudgetAufteilung {
    papier: Cent,
    echt: Cent,
}

impl KiBudgetAufteilung {
    /// Nimmt nur eine vollständige Aufteilung mit nichtnegativen Beträgen an.
    pub fn neu(papier: Cent, echt: Cent) -> Option<Self> {
        let deckel = KiGrenzen::standard().kosten_je_monat();
        (papier >= Cent::NULL && echt >= Cent::NULL && papier.checked_add(echt)? <= deckel)
            .then_some(Self { papier, echt })
    }

    pub fn papier(self) -> Cent {
        self.papier
    }

    pub fn echt(self) -> Cent {
        self.echt
    }

    pub fn freier_rest(self) -> Cent {
        KiGrenzen::standard()
            .kosten_je_monat()
            .checked_sub(self.papier)
            .and_then(|rest| rest.checked_sub(self.echt))
            .unwrap_or_default()
    }
}

impl Default for KiBudgetAufteilung {
    fn default() -> Self {
        Self {
            papier: KiGrenzen::standard().kosten_je_monat(),
            echt: Cent::NULL,
        }
    }
}

/// Die zusammen gespeicherte Aufteilung für Dachs und Maus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KiBudgetPaket {
    pub dachs: KiBudgetAufteilung,
    pub maus: KiBudgetAufteilung,
}

impl KiBudgetPaket {
    pub fn fuer(self, wer: BeraterId) -> KiBudgetAufteilung {
        match wer {
            BeraterId::Dachs => self.dachs,
            BeraterId::Maus => self.maus,
        }
    }

    pub fn fuer_bereich(self, wer: BeraterId, bereich: KiKontobereich) -> Cent {
        let aufteilung = self.fuer(wer);
        match bereich {
            KiKontobereich::Papier => aufteilung.papier(),
            KiKontobereich::Echt => aufteilung.echt(),
        }
    }
}

/// Der bestätigte Stand und sein Abdruck für Änderungen am selben Stand.
#[derive(Clone, PartialEq, Eq)]
pub struct KiBudgetStand {
    pub paket: KiBudgetPaket,
    pub abdruck: String,
    pub beleg: Option<String>,
    /// Lesbarer Registerstand der gemeinsamen Journalbuchung.
    pub register: Option<String>,
    /// Eine neuere Freigabe des Jahresrahmens kann das gemeinsame Register fortschreiben.
    pub jahresregister: Option<JahresrahmenBeleg>,
}

/// Kopfzeile des kanonischen Registers, das im gemeinsamen Journal gespeichert wird.
pub const KI_BUDGET_REGISTER_KOPF: &str = "e3-schluessel-v2";

impl KiBudgetStand {
    /// Abdruck der jüngsten Registerbuchung im gemeinsamen Journal.
    pub fn register_abdruck(&self) -> &str {
        self.jahresregister.as_ref().map_or_else(
            || {
                self.register
                    .as_ref()
                    .map_or(KEIN_BELEG, |_| self.abdruck.as_str())
            },
            |beleg| beleg.abdruck.as_str(),
        )
    }
}

impl fmt::Debug for KiBudgetStand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KiBudgetStand")
            .field("paket", &self.paket)
            .finish_non_exhaustive()
    }
}

/// Eine für den gegebenen Stand bestätigte Änderung der Budgetaufteilung.
#[derive(Clone, Copy)]
pub struct KiBudgetAenderung<'a> {
    pub konto: &'a str,
    pub tag: Datum,
    pub erwartet: &'a str,
    pub paket: KiBudgetPaket,
    pub beleg: &'a str,
}

impl fmt::Debug for KiBudgetAenderung<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KiBudgetAenderung")
            .field("tag", &self.tag)
            .field("paket", &self.paket)
            .finish_non_exhaustive()
    }
}

fn budget_pfad(daten: &Path) -> PathBuf {
    daten.join("echt").join(BUDGET_DATEI)
}

fn budget_unlesbar() -> Sperre {
    Sperre::Kassenbuch("Die KI-Budgetaufteilung ist nicht lesbar oder ungültig.".into())
}

pub(crate) fn budget_konto_pruefen(daten: &Path, konto: &str) -> Result<(), Sperre> {
    if Bereich::<Echt>::laden(daten)
        .ok()
        .flatten()
        .is_some_and(|bereich| bereich.konto() == konto)
    {
        Ok(())
    } else {
        Err(Sperre::Kassenbuch(
            "Die KI-Budgetaufteilung passt nicht zum eingerichteten Echtgeldkonto.".into(),
        ))
    }
}

fn gueltiger_beleg(beleg: &str) -> bool {
    !beleg.is_empty()
        && beleg.len() <= BELEG_MAX
        && beleg.len().is_multiple_of(2)
        && kleinhex(beleg)
}

pub(crate) fn kleinhex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn kleiner_hash(text: &str) -> bool {
    text.len() == 64 && kleinhex(text)
}

fn budget_text(konto: &str, paket: KiBudgetPaket, beleg: &str) -> String {
    format!(
        "ki-budget-freigabe=1\nkonto={konto}\ndachs={};{}\nmaus={};{}\nbeleg={beleg}\n",
        paket.dachs.papier().0,
        paket.dachs.echt().0,
        paket.maus.papier().0,
        paket.maus.echt().0,
    )
}

fn budget_inhalt(text: &str) -> Option<(&str, KiBudgetPaket, &str)> {
    fn aufteilung(text: &str) -> Option<KiBudgetAufteilung> {
        let (papier, echt) = text.split_once(';')?;
        KiBudgetAufteilung::neu(Cent(papier.parse().ok()?), Cent(echt.parse().ok()?))
    }

    let mut zeilen = text.lines();
    if zeilen.next()? != "ki-budget-freigabe=1" {
        return None;
    }
    let konto = zeilen.next()?.strip_prefix("konto=")?;
    let paket = KiBudgetPaket {
        dachs: aufteilung(zeilen.next()?.strip_prefix("dachs=")?)?,
        maus: aufteilung(zeilen.next()?.strip_prefix("maus=")?)?,
    };
    let beleg = zeilen.next()?.strip_prefix("beleg=")?;
    (gueltiger_beleg(beleg) && budget_text(konto, paket, beleg) == text)
        .then_some((konto, paket, beleg))
}

/// Liest die freigegebene Aufteilung aus dem bestätigten gemeinsamen Journalstand.
/// Bis zur ersten Registerbuchung bleibt die alte Freigabedatei lesbar.
pub fn budget_laden(daten: &Path) -> Result<KiBudgetStand, Sperre> {
    let pfad = daten.join("journal.txt");
    if Journal::eingerichtet(&pfad).map_err(|fehler| budget_journalfehler(&fehler))? {
        return Journal::pruefe_lesend(&pfad, |stand| budget_laden_mit_stand(daten, stand))
            .map_err(|fehler| budget_journalfehler(&fehler))?;
    }
    altes_budget_laden(daten)
}

fn budget_journalfehler(fehler: &JournalFehler) -> Sperre {
    match fehler {
        JournalFehler::Belegt => {
            Sperre::Kassenbuch("Das gemeinsame KI-Kassenbuch ist gerade belegt.".into())
        }
        _ => budget_unlesbar(),
    }
}

pub(crate) fn budget_laden_mit_stand(daten: &Path, stand: &Stand) -> Result<KiBudgetStand, Sperre> {
    let mut budget = if let Some(budget) = &stand.ki_budget {
        budget_konto_pruefen(daten, &budget.konto)?;
        budget.stand.clone()
    } else {
        altes_budget_laden(daten)?
    };
    if let Some(register) = stand.jahresrahmen.letzter_registerbeleg() {
        budget.jahresregister = Some(register.clone());
    }
    Ok(budget)
}

pub(crate) fn altes_budget_laden(daten: &Path) -> Result<KiBudgetStand, Sperre> {
    let pfad = budget_pfad(daten);
    kein_link_im_pfad(&pfad).map_err(|_| budget_unlesbar())?;
    if !datei_da(&pfad).map_err(|_| budget_unlesbar())? {
        return Ok(KiBudgetStand {
            paket: KiBudgetPaket::default(),
            abdruck: sha256_hex(b"ki-budget-freigabe=leer\n"),
            beleg: None,
            register: None,
            jahresregister: None,
        });
    }
    let mut text = String::new();
    std::fs::File::open(&pfad)
        .and_then(|datei| datei.take(BUDGET_MAX).read_to_string(&mut text))
        .map_err(|_| budget_unlesbar())?;
    let (konto, paket, beleg) = budget_inhalt(&text).ok_or_else(budget_unlesbar)?;
    budget_konto_pruefen(daten, konto)?;
    Ok(KiBudgetStand {
        paket,
        abdruck: sha256_hex(text.as_bytes()),
        beleg: Some(beleg.into()),
        register: None,
        jahresregister: None,
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct KiJournalBudget {
    konto: String,
    tag: Datum,
    stand: KiBudgetStand,
}

impl fmt::Debug for KiJournalBudget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KiJournalBudget")
            .field("tag", &self.tag)
            .field("stand", &self.stand)
            .finish_non_exhaustive()
    }
}

pub(crate) fn registerkopf_passt(register: &str, konto: &str) -> bool {
    if register.len() > REGISTER_MAX
        || !register.ends_with('\n')
        || !register.bytes().all(|b| b == b'\n' || b.is_ascii_graphic())
    {
        return false;
    }
    let mut zeilen = register.lines();
    zeilen.next() == Some(KI_BUDGET_REGISTER_KOPF)
        && zeilen.next().and_then(|zeile| zeile.strip_prefix("konto=")) == Some(konto)
        && zeilen
            .next()
            .and_then(|zeile| zeile.strip_prefix("generation="))
            .is_some_and(|text| {
                text.parse::<u64>()
                    .is_ok_and(|nr| nr > 0 && nr.to_string() == text)
            })
        && zeilen.next().is_some_and(|zeile| !zeile.is_empty())
        && zeilen.all(|zeile| !zeile.is_empty())
}

pub(crate) fn register_aus_hex(text: &str) -> Option<String> {
    let (paare, rest) = text.as_bytes().as_chunks::<2>();
    if !rest.is_empty() || paare.len() > REGISTER_MAX || !kleinhex(text) {
        return None;
    }
    let bytes = paare
        .iter()
        .map(|paar| u8::from_str_radix(std::str::from_utf8(paar).ok()?, 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(bytes).ok()
}

pub(crate) fn budget_register_text(
    a: KiBudgetAenderung<'_>,
    register: &str,
) -> Result<String, Sperre> {
    if !echtkonto_gueltig(a.konto)
        || a.erwartet.len() != 64
        || !kleinhex(a.erwartet)
        || a.beleg.is_empty()
        || a.beleg.len() > REGISTER_BELEG_MAX
        || !a.beleg.len().is_multiple_of(2)
        || !kleinhex(a.beleg)
        || !registerkopf_passt(register, a.konto)
    {
        return Err(budget_unlesbar());
    }
    Ok(format!(
        "v2;{};{};{};{};{};{};{};{};{}",
        a.erwartet,
        a.konto,
        a.tag,
        a.paket.dachs.papier().0,
        a.paket.dachs.echt().0,
        a.paket.maus.papier().0,
        a.paket.maus.echt().0,
        hex(register.as_bytes()),
        a.beleg,
    ))
}

fn lies_register_budget(text: &str) -> Option<(&str, KiJournalBudget)> {
    let mut felder = text.split(';');
    if felder.next()? != "v2" {
        return None;
    }
    let erwartet = felder.next()?;
    let konto = felder.next()?;
    let tag = Datum::lies(felder.next()?)?;
    let mut aufteilung = || {
        KiBudgetAufteilung::neu(
            Cent(felder.next()?.parse().ok()?),
            Cent(felder.next()?.parse().ok()?),
        )
    };
    let paket = KiBudgetPaket {
        dachs: aufteilung()?,
        maus: aufteilung()?,
    };
    let register = register_aus_hex(felder.next()?)?;
    let beleg = felder.next()?;
    let aenderung = KiBudgetAenderung {
        konto,
        tag,
        erwartet,
        paket,
        beleg,
    };
    if felder.next().is_some() || budget_register_text(aenderung, &register).ok()? != text {
        return None;
    }
    Some((
        erwartet,
        KiJournalBudget {
            konto: konto.into(),
            tag,
            stand: KiBudgetStand {
                paket,
                abdruck: sha256_hex(text.as_bytes()),
                beleg: Some(beleg.into()),
                register: Some(register),
                jahresregister: None,
            },
        },
    ))
}

impl KiJournalBudget {
    pub(crate) fn register_konto(&self) -> &str {
        &self.konto
    }

    pub(crate) fn register_abdruck(&self) -> &str {
        self.stand.register_abdruck()
    }
}

pub(crate) fn belege_register_budget(stand: &mut Stand, text: &str) -> Result<(), String> {
    let (erwartet, neu) =
        lies_register_budget(text).ok_or("Ungültiger KI-Budgetbeleg mit Register")?;
    if stand.ki_budget.as_ref().is_some_and(|alt| {
        alt.stand.abdruck != erwartet || alt.konto != neu.konto || alt.tag > neu.tag
    }) || stand
        .jahresrahmen
        .letzter_registerbeleg()
        .is_some_and(|alt| alt.register_konto != neu.konto)
    {
        return Err("KI-Budgetbeleg passt nicht zum bisherigen Journalstand".into());
    }
    pruefe_budgetdeckung(stand, neu.tag, neu.stand.paket).map_err(|grund| format!("{grund:?}"))?;
    stand.ki_budget = Some(neu);
    stand.jahresrahmen.register_aus_ki_budget();
    Ok(())
}

pub(crate) fn pruefe_budgetdeckung(
    stand: &Stand,
    tag: Datum,
    paket: KiBudgetPaket,
) -> Result<(), Sperre> {
    let ki = stand.ki();
    if ki.buchungen().iter().any(|b| b.datum > tag) {
        return Err(Sperre::UhrRueckwaerts);
    }
    for wer in [BeraterId::Dachs, BeraterId::Maus] {
        for bereich in [KiKontobereich::Papier, KiKontobereich::Echt] {
            if ki.bereich_monatskosten(wer, tag, bereich)? > paket.fuer_bereich(wer, bereich) {
                return Err(Sperre::Kassenbuch(
                    "Die Aufteilung muss die Ausgaben und Reservierungen dieses Monats decken."
                        .into(),
                ));
            }
        }
    }
    Ok(())
}

/// Der Aufrufer hält die Sperren des gemeinsamen Journals und der Kontoeinrichtung.
pub(crate) fn budget_schreiben(
    daten: &Path,
    konto: &str,
    paket: KiBudgetPaket,
    beleg: &str,
) -> Result<(), Sperre> {
    budget_konto_pruefen(daten, konto)?;
    if !gueltiger_beleg(beleg) {
        return Err(budget_unlesbar());
    }
    let pfad = budget_pfad(daten);
    kein_link_im_pfad(&pfad).map_err(|_| budget_unlesbar())?;
    datei_da(&pfad).map_err(|_| budget_unlesbar())?;
    schreibe_atomar(&pfad, budget_text(konto, paket, beleg).as_bytes()).map_err(|_| {
        Sperre::Kassenbuch("Die KI-Budgetaufteilung konnte nicht gespeichert werden.".into())
    })
}

/// Das wirksame Echtgeldprofil vor der persönlichen Freigabe.
pub fn echt_profil() -> KiEinstellungen {
    let pausiert = |wer| BeraterEinstellung {
        max_aufrufe: 0,
        ..BeraterEinstellung::standard(wer)
    };
    KiEinstellungen {
        dachs: pausiert(BeraterId::Dachs),
        maus: pausiert(BeraterId::Maus),
        gemini: 0,
        neuroschlopf: 0,
        neuro_empfaenger: NeuroEmpfaenger::Aus,
    }
}

pub fn pfad(daten: &Path) -> PathBuf {
    daten.join(DATEI)
}

pub fn tagesgrenze(text: &str, maximum: usize) -> Option<usize> {
    let zahl = text.parse().ok()?;
    (zahl <= maximum).then_some(zahl)
}

pub fn profil(wer: BeraterId, wahl: &str, aufrufe: &str) -> Option<BeraterEinstellung> {
    let (modell, tiefe) = wahl.split_once(':')?;
    Some(BeraterEinstellung {
        auswahl: Modellwahl::neu(wer, Modell::lies(modell)?, Denktiefe::lies(tiefe)?)?,
        max_aufrufe: tagesgrenze(aufrufe, MAX_BERATER_AUFRUFE)?,
    })
}

fn lies(text: &str) -> Option<KiEinstellungen> {
    let mut zeilen = text.lines();
    let mit_empfaenger = match zeilen.next()? {
        "ki-einstellungen=1" => false,
        "ki-einstellungen=2" => true,
        _ => return None,
    };
    let dachs = zeilen.next()?.strip_prefix("dachs=")?.split_once(';')?;
    let maus = zeilen.next()?.strip_prefix("maus=")?.split_once(';')?;
    let gemini = zeilen.next()?.strip_prefix("gemini=")?;
    let neuro = zeilen.next()?.strip_prefix("neuroschlopf=")?;
    let neuro_empfaenger = if mit_empfaenger {
        NeuroEmpfaenger::lies(zeilen.next()?.strip_prefix("neuro-empfaenger=")?)?
    } else {
        NeuroEmpfaenger::Aus
    };
    if zeilen.next().is_some() {
        return None;
    }
    Some(KiEinstellungen {
        dachs: profil(BeraterId::Dachs, dachs.0, dachs.1)?,
        maus: profil(BeraterId::Maus, maus.0, maus.1)?,
        gemini: tagesgrenze(gemini, TAGESGRENZE)?,
        neuroschlopf: tagesgrenze(neuro, MAX_NEURO_AUFRUFE)?,
        neuro_empfaenger,
    })
}

pub fn als_text(e: KiEinstellungen) -> String {
    let profil = |p: BeraterEinstellung| {
        format!(
            "{}:{};{}",
            p.auswahl.modell().kennung(),
            p.auswahl.denktiefe().kennung(),
            p.max_aufrufe
        )
    };
    format!(
        "ki-einstellungen=2\ndachs={}\nmaus={}\ngemini={}\nneuroschlopf={}\nneuro-empfaenger={}\n",
        profil(e.dachs),
        profil(e.maus),
        e.gemini,
        e.neuroschlopf,
        e.neuro_empfaenger.kennung()
    )
}

/// Liest das Papiergeldprofil im bisherigen Format. Fehlt die Datei, gelten die bisherigen
/// Voreinstellungen.
///
/// # Errors
/// Die gespeicherte Datei lässt sich nicht lesen oder enthält ungültige Einstellungen.
pub fn lesen(daten: &Path) -> Result<KiEinstellungen, String> {
    match std::fs::read_to_string(pfad(daten)) {
        Ok(text) => lies(&text).ok_or_else(|| "KI-Einstellungen ungültig".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(KiEinstellungen::default()),
        Err(_) => Err("KI-Einstellungen nicht lesbar".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echtprofil_beginnt_ohne_budget_und_externe_aufrufe() {
        let e = echt_profil();
        assert_eq!(e.dachs.max_aufrufe, 0);
        assert_eq!(e.maus.max_aufrufe, 0);
        assert_eq!(e.gemini, 0);
        assert_eq!(e.neuroschlopf, 0);
        assert!(e.neuro_berater().is_empty());
        let budget = KiBudgetAufteilung::default();
        assert_eq!(budget.papier(), KiGrenzen::standard().kosten_je_monat());
        assert_eq!(budget.echt(), Cent::NULL);
        assert_eq!(budget.freier_rest(), Cent::NULL);
    }

    #[test]
    fn echtbudget_erhoehen_braucht_freien_rest_oder_passenden_papierbetrag() -> Result<(), String> {
        let standard = KiBudgetAufteilung::default();
        assert_eq!(KiBudgetAufteilung::neu(standard.papier(), Cent(1)), None);
        assert_eq!(KiBudgetAufteilung::neu(Cent(-1), Cent::NULL), None);
        assert_eq!(KiBudgetAufteilung::neu(Cent::NULL, Cent(-1)), None);
        assert_eq!(KiBudgetAufteilung::neu(Cent(i64::MAX), Cent(1)), None);
        let budget = KiBudgetAufteilung::neu(Cent(1_499), Cent(500)).ok_or("Aufteilung")?;
        assert_eq!(budget.papier(), Cent(1_499));
        assert_eq!(budget.echt(), Cent(500));
        assert_eq!(budget.freier_rest(), Cent(1));
        assert!(KiBudgetAufteilung::neu(budget.papier(), Cent(501)).is_some());
        assert_eq!(KiBudgetAufteilung::neu(budget.papier(), Cent(502)), None);
        Ok(())
    }

    #[test]
    fn budget_und_beleg_werden_gemeinsam_und_kontogebunden_gelesen() -> Result<(), String> {
        let daten = std::env::temp_dir().join(format!("depot-ki-budget-{}", std::process::id()));
        let fehler = |grund: Sperre| format!("{grund:?}");
        let vorher = budget_laden(&daten).map_err(fehler)?;
        assert_eq!(vorher.paket, KiBudgetPaket::default());
        assert!(vorher.beleg.is_none());
        let konto = "U12345";
        let paket = KiBudgetPaket {
            dachs: KiBudgetAufteilung::neu(Cent(1300), Cent(450)).ok_or("Aufteilung")?,
            maus: KiBudgetAufteilung::neu(Cent(250), Cent(950)).ok_or("Aufteilung")?,
        };
        assert!(budget_schreiben(&daten, konto, paket, "013a").is_err());
        Bereich::<Echt>::einrichten(&daten, konto).map_err(|e| e.to_string())?;
        assert!(budget_schreiben(&daten, konto, paket, "013A").is_err());
        budget_schreiben(&daten, konto, paket, "013a").map_err(fehler)?;
        let nachher = budget_laden(&daten).map_err(fehler)?;
        assert_eq!(nachher.beleg.as_deref(), Some("013a"));
        assert_eq!(nachher.paket, paket);
        assert_ne!(vorher.abdruck, nachher.abdruck);
        assert_eq!(
            paket.fuer_bereich(BeraterId::Maus, KiKontobereich::Echt),
            Cent(950)
        );
        assert!(budget_schreiben(&daten, "U23456", paket, "013a").is_err());
        std::fs::write(budget_pfad(&daten), budget_text("U23456", paket, "013a"))
            .map_err(|e| e.to_string())?;
        assert!(budget_laden(&daten).is_err());
        std::fs::remove_dir_all(daten).map_err(|e| e.to_string())
    }

    #[test]
    fn alter_stand_behaelt_das_limit_und_schaltet_externe_fragen_aus() -> Result<(), String> {
        let alt = "ki-einstellungen=1\ndachs=claude-sonnet-5-5:medium;3\nmaus=gpt-6.2-sol:medium;10\ngemini=2\nneuroschlopf=6\n";
        let gespeichert = lies(alt).ok_or("Alte KI-Einstellungen fehlen")?;
        assert_eq!(gespeichert.neuroschlopf, 6);
        assert_eq!(gespeichert.neuro_empfaenger, NeuroEmpfaenger::Aus);
        assert!(gespeichert.neuro_berater().is_empty());
        assert_eq!(lies(&als_text(gespeichert)), Some(gespeichert));
        Ok(())
    }

    #[test]
    fn neue_auswahl_laesst_sich_lesen_und_zaehlt_je_empfaenger() {
        let standard = KiEinstellungen::default();
        assert_eq!(standard.neuroschlopf, 8);
        for (wahl, berater) in [
            (NeuroEmpfaenger::Aus, [].as_slice()),
            (NeuroEmpfaenger::Maus, &[BeraterId::Maus]),
            (NeuroEmpfaenger::Dachs, &[BeraterId::Dachs]),
            (NeuroEmpfaenger::Beide, &[BeraterId::Maus, BeraterId::Dachs]),
        ] {
            let gespeichert = KiEinstellungen {
                neuro_empfaenger: wahl,
                ..standard
            };
            let text = als_text(gespeichert);
            assert_eq!(lies(&text), Some(gespeichert));
            assert_eq!(gespeichert.neuro_berater(), berater);
        }
        let pausiert = KiEinstellungen {
            neuroschlopf: 0,
            neuro_empfaenger: NeuroEmpfaenger::Beide,
            ..standard
        };
        assert!(pausiert.neuro_berater().is_empty());
        assert_eq!(lies(&als_text(pausiert)), Some(pausiert));
        assert!(lies(&als_text(pausiert).replace("=beide", "=gemini")).is_none());
    }
}
