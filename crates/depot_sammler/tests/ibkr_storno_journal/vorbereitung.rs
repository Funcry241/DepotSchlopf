use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_journal::Journal;
use depot_journal::bereich::{Bereich, Papier};
use depot_journal::papierabgleich::{Papierabgleich, dienststart};
use depot_journal::programmbeleg::{PROGRAMME, Stand};
use depot_kern::ibkr_papier::{ABGLEICH_OK, KONTO_DATEI};
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{
    BeraterId, Cent, Datum, Grenzen, Herkunft, Instrument, InstrumentArt, Isin, Kurs, Kurse, Topf,
    TopfId, Universum, Vorschlag, Zeitpunkt,
};
use depot_regelwerk::{Eingabe, GenehmigterAuftrag, Kennungsvergabe, entscheide};

const BAUM: &str = "0123456789abcdef0123456789abcdef01234567";

#[derive(Debug)]
pub(super) struct Vorbereitung {
    pub(super) wurzel: PathBuf,
    pub(super) zeit: Zeitpunkt,
    pub(super) erster: GenehmigterAuftrag,
    pub(super) zweiter: GenehmigterAuftrag,
}

impl Vorbereitung {
    pub(super) fn neu(konto: &str) -> Result<Self, String> {
        static NR: AtomicU32 = AtomicU32::new(0);
        let datum = Datum::neu(2026, 12, 4).ok_or("Ungültiges Prüfdatum")?;
        let zeit = Zeitpunkt::frankfurt(datum, 10, 0, 0).ok_or("Ungültige Prüfzeit")?;
        let erster = genehmigung(zeit, 0, 10)?;
        let zweiter = genehmigung(zeit, 1, 20)?;
        let nr = NR.fetch_add(1, Ordering::Relaxed);
        let wurzel = std::env::temp_dir().join(format!(
            "depot-ibkr-c2-transport-{}-{nr}",
            std::process::id()
        ));
        vorbedingung(fs::create_dir(&wurzel))?;
        let test = Self {
            wurzel,
            zeit,
            erster,
            zweiter,
        };
        let daten = test.wurzel.join("daten");
        let journalordner = daten.join("ibkr-papier").join(konto);
        vorbedingung(fs::create_dir_all(&journalordner))?;
        programmbeleg(&daten)?;
        vorbedingung(fs::write(daten.join(KONTO_DATEI), konto))?;
        let journalpfad = journalordner.join("journal.txt");
        vorbedingung(Journal::einrichten(&journalpfad))?;
        let mut journal = vorbedingung(Journal::oeffnen(&journalpfad))?;
        vorbedingung(journal.eroeffne_ibkr_papier(konto, LANGFRIST.startkapital))?;
        let papier = vorbedingung(Bereich::<Papier>::laden(&daten))?;
        let mut abgleich = Papierabgleich::beginne(&papier, &mut journal, datum)?;
        vorbedingung(abgleich.journal().beobachte(datum, ABGLEICH_OK))?;
        abgleich.abschliessen()?;
        Ok(test)
    }
}

impl Drop for Vorbereitung {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.wurzel);
    }
}

fn vorbedingung<T, E: std::fmt::Debug>(ergebnis: Result<T, E>) -> Result<T, String> {
    ergebnis.map_err(|fehler| format!("{fehler:?}"))
}

fn programmbeleg(daten: &Path) -> Result<(), String> {
    static ABDRUCK: OnceLock<Result<String, String>> = OnceLock::new();
    let abdruck = ABDRUCK
        .get_or_init(|| {
            let bytes = vorbedingung(fs::read(vorbedingung(std::env::current_exe())?))?;
            Ok(depot_kern::abdruck::sha256_hex(&bytes))
        })
        .as_ref()
        .map_err(Clone::clone)?;
    dienststart(daten, &"1".repeat(64))?;
    let name = BAUM.get(..16).ok_or("Ungültiger Standzeiger")?;
    let ordner = daten.join("programm").join(name);
    vorbedingung(fs::create_dir_all(&ordner))?;
    let stand = Stand {
        baum: BAUM.into(),
        ordner,
        abdruecke: PROGRAMME
            .iter()
            .map(|name| (name.to_string(), abdruck.clone()))
            .collect(),
    };
    vorbedingung(fs::write(stand.ordner.join("stand.txt"), stand.als_text()))?;
    vorbedingung(fs::write(
        daten.join("programm/aktuell.txt"),
        format!("{name}\n"),
    ))?;
    vorbedingung(fs::write(
        daten.join("geprueft.txt"),
        format!("geprueft-v1;{BAUM}\n"),
    ))
}

fn genehmigung(
    zeit: Zeitpunkt,
    letzte_kennung: u64,
    limitabstand: i64,
) -> Result<GenehmigterAuftrag, String> {
    let isin = vorbedingung(Isin::neu("DE0007164600"))?;
    let universum = Universum::neu(vec![Instrument {
        isin: isin.clone(),
        name: "Prüfwert".into(),
        art: InstrumentArt::Aktie,
    }]);
    let topf = vorbedingung(Topf::neu(TopfId::A, LANGFRIST.startkapital))?;
    let datum = zeit.frankfurt_tag().ok_or("Prüfdatum fehlt")?;
    let kurs = vorbedingung(Kurs::neu(
        Cent(5_000),
        "EUR",
        datum,
        zeit,
        Herkunft::Simulation,
    ))?;
    let kurse = vorbedingung(Kurse::neu(zeit, vec![(isin.clone(), kurs)]))?;
    let vorschlag = Vorschlag {
        erwartung_bp: BTreeMap::new(),
        limit_bp: [(isin.clone(), limitabstand)].into_iter().collect(),
        stopp_bp: BTreeMap::new(),
        berater: BeraterId::Dachs,
        zielgewichte_bp: [(isin.clone(), 2_800)].into_iter().collect(),
        begruendung: [(isin, "Lokale C2-Transportprobe".into())]
            .into_iter()
            .collect(),
        belege: BTreeMap::new(),
        park: None,
    };
    let entscheidung = entscheide(
        &Eingabe {
            grenzen: &Grenzen::standard(),
            universum: &universum,
            topf: &topf,
            kurse: &kurse,
            vorschlag: Some(&vorschlag),
            halt: false,
            vor_valuta: &[],
        },
        &mut Kennungsvergabe::nach(letzte_kennung),
    );
    match entscheidung.kaeufe.as_slice() {
        [kauf] if entscheidung.verkaeufe.is_empty() => Ok(kauf.clone()),
        _ => Err(format!("Kein einzelner genehmigter Kauf: {entscheidung:?}")),
    }
}
