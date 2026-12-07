//! Vorschau und abgesicherter Wechsel eines alten IBKR-Papierjournals.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use depot_kern::ibkr_papier::{
    ABGLEICH_FELDTRENNER, ABGLEICH_HALT, ABGLEICH_HALTGRUND, ABGLEICH_OK, kontonummer_gueltig,
};
use depot_kern::messlatte::ibkr::LANGFRIST;
use depot_kern::{Cent, Datum, TopfId};
use sha2::{Digest, Sha256};

use crate::bereich::{Bereich, Papier};
use crate::datei::{kein_link_im_pfad, schreibe_atomar, verzeichnis_sync};
use crate::{Art, Journal, Stand};

const JOURNAL: &str = "journal.txt";
const LESE_LIMIT: u64 = 4 * 1024 * 1024;
const EINSTELLUNGEN: [&str; 3] = [
    "kontrakte.txt",
    "abgleich-zeitplan.txt",
    "abgleich-zeitplan-start.txt",
];

#[derive(Debug)]
pub struct Angebot {
    pub gesamt: Cent,
    pub abdruck: String,
}

struct Pfade {
    aktiv: PathBuf,
    archiv: PathBuf,
    neu: PathBuf,
    wechsel: PathBuf,
    angebot: PathBuf,
}

impl Pfade {
    fn fuer_konto(daten: &Path, konto: &str) -> Self {
        let wurzel = daten.join("ibkr-papier");
        Self {
            aktiv: wurzel.join(konto),
            archiv: wurzel.join(format!("{konto}-altjournal")),
            neu: wurzel.join(format!("{konto}-neustart-vorbereitet")),
            wechsel: wurzel.join(format!("{konto}-neustart.txt")),
            angebot: wurzel.join(format!("{konto}-neustart-angebot.txt")),
        }
    }

    fn fuer(papier: &Bereich<Papier>) -> Self {
        Self::fuer_konto(papier.daten(), papier.konto())
    }
}

fn fehler(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn gepruefter_pfad(pfad: &Path) -> Result<(), String> {
    kein_link_im_pfad(pfad).map_err(fehler)
}

fn vorhanden(pfad: &Path) -> Result<bool, String> {
    gepruefter_pfad(pfad)?;
    pfad.try_exists().map_err(fehler)
}

pub const WECHSEL_BELEGT: &str = "Papierjournal gerade belegt. Bitte erneut bestätigen.";

fn umbenennung_blockiert(fehler: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    matches!(
        fehler.kind(),
        ErrorKind::PermissionDenied | ErrorKind::WouldBlock
    ) || (cfg!(windows) && matches!(fehler.raw_os_error(), Some(32 | 33)))
}

fn mit_wiederholung(
    mut versuch: impl FnMut() -> std::io::Result<()>,
    mut pause: impl FnMut(),
) -> Result<(), String> {
    for _ in 0..5 {
        match versuch() {
            Err(e) if umbenennung_blockiert(&e) => pause(),
            ergebnis => return ergebnis.map_err(fehler),
        }
    }
    versuch().map_err(|e| {
        if umbenennung_blockiert(&e) {
            WECHSEL_BELEGT.to_owned()
        } else {
            fehler(e)
        }
    })
}

fn umbenennen(quelle: &Path, ziel: &Path) -> Result<(), String> {
    mit_wiederholung(
        || fs::rename(quelle, ziel),
        || std::thread::sleep(std::time::Duration::from_millis(100)),
    )
}

fn schliesse_wechsel_ab(p: &Pfade) -> Result<(), String> {
    if !vorhanden(&p.wechsel)? {
        return Ok(());
    }
    if !vorhanden(&p.aktiv)? {
        gepruefter_pfad(&p.archiv)?;
        umbenennen(&p.archiv, &p.aktiv)?;
        verzeichnis_sync(&p.aktiv)?;
    }
    Journal::pruefe_lesend(&p.aktiv.join(JOURNAL), |_| ()).map_err(fehler)?;
    fs::remove_file(&p.wechsel).map_err(fehler)?;
    verzeichnis_sync(&p.wechsel)
}

/// Serialisiert die IBKR-Papierjournal-Zugriffe und stellt einen vor dem Umschalten
/// abgebrochenen Wechsel wieder her. Der Lock liegt außerhalb des bewegten Ordners.
pub(crate) fn sperren_konto(daten: &Path, konto: &str) -> Result<File, String> {
    if !kontonummer_gueltig(konto) {
        return Err("Papierkontonummer ungültig.".into());
    }
    let p = Pfade::fuer_konto(daten, konto);
    let ordner = daten.join("ibkr-papier");
    gepruefter_pfad(&ordner)?;
    fs::create_dir_all(&ordner).map_err(fehler)?;
    let sperrpfad = ordner.join(format!("{konto}.lock"));
    gepruefter_pfad(&sperrpfad)?;
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(sperrpfad)
        .map_err(fehler)?;
    sperre
        .try_lock()
        .map_err(|e| format!("Papierjournal belegt: {e:?}"))?;
    schliesse_wechsel_ab(&p)?;
    Ok(sperre)
}

pub fn sperren(papier: &Bereich<Papier>) -> Result<File, String> {
    sperren_konto(papier.daten(), papier.konto())
}

fn halt(stand: &Stand, eintraege: &[(Art, String)]) -> Result<(Datum, String), String> {
    if stand.toepfe().len() != 1
        || !stand
            .toepfe()
            .get(&TopfId::A)
            .is_some_and(|t| t.bargeld() == LANGFRIST.startkapital && t.positionen().is_empty())
        || eintraege
            .iter()
            .filter(|(art, _)| *art == Art::Topf)
            .count()
            != 1
        || eintraege
            .iter()
            .any(|(art, _)| !matches!(art, Art::Format | Art::Topf | Art::Beobachtung))
    {
        return Err("Für dieses Papierjournal ist kein Neustart vorgesehen.".into());
    }
    stand
        .beobachtungen()
        .iter()
        .rev()
        .find(|(_, text)| text.starts_with(ABGLEICH_HALT) || text.starts_with(ABGLEICH_OK))
        .filter(|(_, text)| {
            text.starts_with(ABGLEICH_HALT)
                && text.split(ABGLEICH_FELDTRENNER).any(|feld| {
                    matches!(
                        feld.strip_prefix(ABGLEICH_HALTGRUND),
                        Some("abgleich" | "bargeld")
                    )
                })
        })
        .cloned()
        .ok_or_else(|| "Eine Abweichung im alten Papierjournal ist nicht belegt.".into())
}

pub fn moeglich(daten: &Path, konto: &str) -> bool {
    if !kontonummer_gueltig(konto) {
        return false;
    }
    let p = Pfade::fuer_konto(daten, konto);
    Journal::pruefe_lesend_mit_eintraegen(
        &p.aktiv.join(JOURNAL),
        LESE_LIMIT,
        |stand, eintraege, _| halt(stand, eintraege),
    )
    .is_ok_and(|r| r.is_ok())
}

fn pruefe(papier: &Bereich<Papier>, gesamt: Cent) -> Result<(Angebot, (Datum, String)), String> {
    let p = Pfade::fuer(papier);
    if gesamt <= LANGFRIST.startkapital || vorhanden(&p.archiv)? {
        return Err("Ein neuer Eröffnungsbestand für dieses Altjournal ist nicht möglich.".into());
    }
    Journal::pruefe_lesend_mit_eintraegen(
        &p.aktiv.join(JOURNAL),
        LESE_LIMIT,
        |stand, eintraege, original| {
            let halt = halt(stand, eintraege)?;
            let abdruck = format!(
                "{:x}",
                Sha256::digest(format!("{};{};{original}", papier.konto(), gesamt.0))
            );
            Ok((Angebot { gesamt, abdruck }, halt))
        },
    )
    .map_err(fehler)?
}

pub fn vorschau(papier: &Bereich<Papier>, gesamt: Cent) -> Result<(), String> {
    let (a, _) = pruefe(papier, gesamt)?;
    let pfad = Pfade::fuer(papier).angebot;
    gepruefter_pfad(&pfad)?;
    schreibe_atomar(&pfad, format!("{};{}\n", a.abdruck, a.gesamt.0).as_bytes())
}

pub fn angebot(daten: &Path, konto: &str) -> Option<Angebot> {
    if !kontonummer_gueltig(konto) {
        return None;
    }
    let pfad = Pfade::fuer_konto(daten, konto).angebot;
    gepruefter_pfad(&pfad).ok()?;
    let text = fs::read_to_string(pfad).ok()?;
    let (abdruck, gesamt) = text.strip_suffix('\n')?.split_once(';')?;
    if abdruck.len() != 64 || !abdruck.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(Angebot {
        gesamt: Cent(gesamt.parse().ok()?),
        abdruck: abdruck.to_owned(),
    })
}

fn vorbereiten(
    p: &Pfade,
    halt: &(Datum, String),
    eroeffne: impl FnOnce(&mut Journal) -> Result<(), String>,
) -> Result<(), String> {
    gepruefter_pfad(&p.neu)?;
    if vorhanden(&p.neu)? {
        umbenennen(
            &p.neu,
            &p.neu
                .with_extension(format!("fehlversuch-{}", std::process::id())),
        )?;
    }
    fs::create_dir(&p.neu).map_err(fehler)?;
    for name in EINSTELLUNGEN {
        let quelle = p.aktiv.join(name);
        if vorhanden(&quelle)? {
            schreibe_atomar(&p.neu.join(name), &fs::read(quelle).map_err(fehler)?)?;
        }
    }
    let pfad = p.neu.join(JOURNAL);
    Journal::einrichten(&pfad).map_err(fehler)?;
    let mut neu = Journal::oeffnen(&pfad).map_err(fehler)?;
    eroeffne(&mut neu)?;
    neu.beobachte(halt.0, &halt.1).map_err(fehler)
}

/// Aufruf mit gehaltenem Kontolock und frisch gelesenem Gateway-Bestand.
pub fn neu_einrichten(
    papier: &Bereich<Papier>,
    gesamt: Cent,
    bestaetigt: &str,
    eroeffne: impl FnOnce(&mut Journal) -> Result<(), String>,
) -> Result<(), String> {
    let p = Pfade::fuer(papier);
    let (aktuell, halt) = pruefe(papier, gesamt)?;
    if aktuell.abdruck != bestaetigt
        || angebot(papier.daten(), papier.konto()).is_none_or(|a| a.abdruck != bestaetigt)
    {
        return Err("Konto oder Journal hat sich geändert. Prüfe den Bestand erneut.".into());
    }
    vorbereiten(&p, &halt, eroeffne)?;
    let _generation = crate::papierabgleich::generation_sperren(papier.daten())?;
    crate::papierabgleich::nach_halt_entwerten(papier.daten(), bestaetigt)?;
    schreibe_atomar(&p.wechsel, b"Papierjournalwechsel vorbereitet.\n")?;
    umbenennen(&p.aktiv, &p.archiv)?;
    verzeichnis_sync(&p.archiv)?;
    if let Err(grund) = umbenennen(&p.neu, &p.aktiv) {
        schliesse_wechsel_ab(&p)?;
        return Err(grund);
    }
    verzeichnis_sync(&p.aktiv)?;
    schliesse_wechsel_ab(&p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Topf;

    const KONTO: &str = "DU760523";
    const GESAMT: Cent = Cent(198_759);

    fn alt(daten: &Path) -> Result<(Pfade, Datum), String> {
        fs::create_dir_all(daten).map_err(fehler)?;
        fs::write(daten.join("ibkr-papierkonto.txt"), format!("{KONTO}\n")).map_err(fehler)?;
        let p = Pfade::fuer_konto(daten, KONTO);
        fs::create_dir_all(&p.aktiv).map_err(fehler)?;
        let pfad = p.aktiv.join(JOURNAL);
        Journal::einrichten(&pfad).map_err(fehler)?;
        let mut j = Journal::oeffnen(&pfad).map_err(fehler)?;
        let topf = Topf::neu(TopfId::A, LANGFRIST.startkapital).map_err(fehler)?;
        j.setze_topf(&topf).map_err(fehler)?;
        let datum = Datum::neu(2026, 12, 7).ok_or("Datum")?;
        j.beobachte(
            datum,
            &format!("{ABGLEICH_HALT}{ABGLEICH_FELDTRENNER}{ABGLEICH_HALTGRUND}abgleich"),
        )
        .map_err(fehler)?;
        Ok((p, datum))
    }

    fn aufraeumen(
        daten: &Path,
        pruefe: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<(), String> {
        let ausgang = pruefe(daten);
        fs::remove_dir_all(daten).map_err(fehler)?;
        ausgang
    }

    #[test]
    fn bestaetigter_neustart_archiviert_altjournal_und_entwertet_abgleich() -> Result<(), String> {
        let daten = std::env::temp_dir().join(format!("ibkr-neustart-{}", std::process::id()));
        aufraeumen(&daten, |daten| {
            let (p, datum) = alt(daten)?;
            let papier = Bereich::<Papier>::laden(daten).map_err(fehler)?;
            let _sperre = sperren(&papier)?;
            assert!(sperren(&papier).is_err());
            let alt = fs::read(p.aktiv.join(JOURNAL)).map_err(fehler)?;
            fs::write(p.aktiv.join("abgleich-zeitplan.txt"), "an;18:00\n").map_err(fehler)?;
            vorschau(&papier, GESAMT)?;
            let a = angebot(daten, KONTO).ok_or("Vorschau")?;
            let eroeffne = |j: &mut Journal| j.eroeffne_ibkr_papier(KONTO, GESAMT).map_err(fehler);
            assert!(neu_einrichten(&papier, Cent(198_760), &a.abdruck, eroeffne).is_err());
            assert!(!vorhanden(&p.archiv)?);
            neu_einrichten(&papier, GESAMT, &a.abdruck, eroeffne)?;
            assert!(neu_einrichten(&papier, GESAMT, &a.abdruck, eroeffne).is_err());
            assert_eq!(fs::read(p.archiv.join(JOURNAL)).map_err(fehler)?, alt);
            assert_eq!(
                fs::read_to_string(p.aktiv.join("abgleich-zeitplan.txt")).map_err(fehler)?,
                "an;18:00\n"
            );
            let mut j = Journal::oeffnen(&p.aktiv.join(JOURNAL)).map_err(fehler)?;
            assert_eq!(
                j.stand()
                    .ibkr_papier_ueberschuss(KONTO)
                    .map_err(str::to_owned)?,
                Cent(98_759)
            );
            assert!(
                j.stand()
                    .beobachtungen()
                    .iter()
                    .any(|(tag, text)| *tag == datum && text.starts_with(ABGLEICH_HALT))
            );
            assert!(!crate::papierabgleich::frisch(&papier, &mut j));
            Ok(())
        })
    }

    #[test]
    fn umbenennung_wiederholt_nur_kurzfristige_zugriffsfehler() {
        use std::{cell::Cell, io::ErrorKind};

        let pausen = Cell::new(0_u8);
        let pause = || pausen.set(pausen.get().saturating_add(1));
        let belegt = || Err(std::io::Error::from(ErrorKind::PermissionDenied));
        assert_eq!(
            mit_wiederholung(|| if pausen.get() < 2 { belegt() } else { Ok(()) }, pause),
            Ok(())
        );
        assert_eq!(pausen.get(), 2);

        pausen.set(0);
        assert_eq!(
            mit_wiederholung(belegt, pause),
            Err(WECHSEL_BELEGT.to_owned())
        );
        assert_eq!(pausen.get(), 5);
        pausen.set(0);
        assert!(
            mit_wiederholung(|| Err(std::io::Error::from(ErrorKind::NotFound)), pause).is_err()
        );
        assert_eq!(pausen.get(), 0);
    }

    #[test]
    fn abbruch_zwischen_den_umbenennungen_stellt_altjournal_wieder_her() -> Result<(), String> {
        let daten =
            std::env::temp_dir().join(format!("ibkr-neustart-abbruch-{}", std::process::id()));
        aufraeumen(&daten, |daten| {
            let (p, _) = alt(daten)?;
            let alt = fs::read(p.aktiv.join(JOURNAL)).map_err(fehler)?;
            schreibe_atomar(&p.wechsel, b"Wechsel\n")?;
            fs::rename(&p.aktiv, &p.archiv).map_err(fehler)?;
            let _sperre = sperren_konto(daten, KONTO)?;
            assert_eq!(fs::read(p.aktiv.join(JOURNAL)).map_err(fehler)?, alt);
            assert!(!vorhanden(&p.archiv)?);
            assert!(!vorhanden(&p.wechsel)?);
            Ok(())
        })
    }
}
