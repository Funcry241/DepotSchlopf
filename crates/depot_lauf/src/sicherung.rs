//! Geprüfte Sicherung der freigegebenen Laufzeitdateien auf ein vorhandenes Ziel.

mod schutz;
#[cfg(test)]
mod schutztests;

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::updatedaten::{
    baum, journal_sperren_fuer, lies_sicherung, sichern_nach, sicherung_sperren,
};

#[cfg(test)]
static PROBEN: std::sync::Mutex<()> = std::sync::Mutex::new(());
const KOPF: &str = "sicherung-stand-v1";
const STANDDATEI: &str = "sicherung_stand.txt";
const JOURNAL_PAUSEN: usize = 8;
const JOURNAL_PAUSE: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Stand {
    auto_start: String,
    start: String,
    erfolg: String,
    dateien: String,
    gleicher_datentraeger: String,
    fehler: String,
    schreibabbrueche: u32,
}

impl Stand {
    fn lies(daten: &Path) -> Self {
        let Ok(text) = fs::read_to_string(daten.join(STANDDATEI)) else {
            return Self::default();
        };
        let mut zeilen = text.lines();
        if zeilen.next() != Some(KOPF) {
            return Self::default();
        }
        let mut stand = Self::default();
        for (name, wert) in zeilen.filter_map(|z| z.split_once('=')) {
            let feld = match name {
                "auto_start" => &mut stand.auto_start,
                "start" => &mut stand.start,
                "erfolg" => &mut stand.erfolg,
                "dateien" => &mut stand.dateien,
                "gleicher_datentraeger" => &mut stand.gleicher_datentraeger,
                "fehler" => &mut stand.fehler,
                "schreibabbrueche" => {
                    stand.schreibabbrueche = wert.parse().unwrap_or_default();
                    continue;
                }
                _ => continue,
            };
            wert.clone_into(feld);
        }
        stand
    }

    fn abbruch(&mut self, grund: &str) {
        self.schreibabbrueche = if grund == baum::AENDERUNG {
            self.schreibabbrueche.saturating_add(1)
        } else {
            0
        };
        self.fehler = if self.schreibabbrueche > 1 {
            format!(
                "{} Schreibabbrüche in Folge. {grund}",
                self.schreibabbrueche
            )
        } else {
            grund.lines().next().unwrap_or_default().into()
        };
    }

    fn schreibe(&self, daten: &Path, ergebnis: &str) -> Result<(), String> {
        let text = format!(
            "{KOPF}\nauto_start={}\nstart={}\nergebnis={ergebnis}\nerfolg={}\ndateien={}\ngleicher_datentraeger={}\nfehler={}\nschreibabbrueche={}\n",
            self.auto_start,
            self.start,
            self.erfolg,
            self.dateien,
            self.gleicher_datentraeger,
            self.fehler,
            self.schreibabbrueche,
        );
        let tmp = daten.join("sicherung_stand.txt.tmp");
        match fs::remove_file(&tmp) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Sicherungsstand: {e}")),
        }
        let mut ausgabe = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("Sicherungsstand: {e}"))?;
        ausgabe
            .write_all(text.as_bytes())
            .and_then(|()| ausgabe.sync_all())
            .map_err(|e| format!("Sicherungsstand: {e}"))?;
        drop(ausgabe);
        crate::dateiersatz::ersetze(tmp, daten.join(STANDDATEI))
            .map_err(|e| format!("Sicherungsstand: {e}"))
    }
}

fn zielordner(wurzel: &Path, ziel: &Path) -> Result<(PathBuf, bool), String> {
    if !ziel.is_absolute() {
        return Err("Zielordner muss ein absoluter Pfad sein".into());
    }
    let meta = match fs::symlink_metadata(ziel) {
        Ok(m) if m.is_dir() && !baum::link(&m) => m,
        Ok(_) => return Err("Zielordner ist kein reguläres Verzeichnis".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => return Err("Zielordner fehlt".into()),
        Err(e) => return Err(format!("Zielordner: {e}")),
    };
    let ziel = fs::canonicalize(ziel).map_err(|e| format!("Zielordner: {e}"))?;
    let wurzel = fs::canonicalize(wurzel).map_err(|e| format!("Projektordner: {e}"))?;
    if ziel.starts_with(&wurzel) {
        return Err("Zielordner liegt im Projekt".into());
    }
    #[cfg(unix)]
    let gleich = {
        use std::os::unix::fs::MetadataExt as _;
        fs::metadata(&wurzel)
            .map_err(|e| format!("Projektordner: {e}"))?
            .dev()
            == meta.dev()
    };
    #[cfg(not(unix))]
    let gleich = {
        let _ = meta;
        wurzel.components().next() == ziel.components().next()
    };
    Ok((ziel, gleich))
}

pub(crate) fn sichern(wurzel: &Path, auto: bool) -> Result<(), String> {
    let mut pausen = 0..JOURNAL_PAUSEN;
    sichern_mit_warten(wurzel, auto, || {
        if pausen.next().is_none() {
            return false;
        }
        std::thread::sleep(JOURNAL_PAUSE);
        true
    })
}

fn sichern_mit_warten(
    wurzel: &Path,
    auto: bool,
    warten: impl FnMut() -> bool,
) -> Result<(), String> {
    let daten = wurzel.join("daten");
    let sperre = sicherung_sperren(&daten, "Sicherung oder Update läuft gerade")?;
    let ergebnis = sichere_mit_sperre(wurzel, &daten, auto, warten);
    let _ = sperre.unlock();
    ergebnis
}

fn sichere_mit_sperre(
    wurzel: &Path,
    daten: &Path,
    auto: bool,
    warten: impl FnMut() -> bool,
) -> Result<(), String> {
    let zeit = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("Zeit der Sicherung: {e}"))?
        .as_secs()
        .to_string();
    let mut stand = Stand::lies(daten);
    let anlass = if auto { "auto" } else { "hand" };
    if auto {
        stand.auto_start.clone_from(&zeit);
    }
    stand.start = format!("{zeit};{anlass}");
    stand.fehler.clear();
    stand.schreibe(daten, "laeuft")?;
    let ergebnis = (|| -> Result<_, String> {
        let text = fs::read_to_string(daten.join("sicherung_ziel.txt"))
            .map_err(|e| format!("Sicherungsziel: {e}"))?;
        let text = text.trim_end_matches(['\r', '\n']);
        if text.is_empty() || text.contains(['\r', '\n', '\0']) {
            return Err("Sicherungsziel fehlt oder ist ungültig".into());
        }
        let (ziel, gleich) = zielordner(wurzel, Path::new(text))?;
        let commit = crate::abbild::git_text(wurzel, &["rev-parse", "HEAD"])?;
        let journal = journal_sperren_fuer(daten, "Sicherung", warten)?;
        let mut fehlt = Vec::new();
        let mut inhalt = crate::updatedaten::sicherungsdaten(daten, Some(&mut fehlt))?;
        if inhalt.is_empty() {
            return Err("Keine Laufzeitdaten für die Sicherung vorhanden".into());
        }
        drop(journal);
        let erwartet = baum::schutzabdruck(&inhalt);
        schutz::verriegeln(&mut inhalt)?;
        let anzahl = inhalt.keys().filter(|k| !k.ends_with('/')).count();
        let teil = (!fehlt.is_empty()).then(|| format!("Ausgelassen: {}", fehlt.join(", ")));
        let ordner = if let Some(text) = &teil {
            if !inhalt.contains_key("journal.txt") || !inhalt.contains_key("journal.vermerk") {
                return Err("Teilsicherung abgebrochen. Hauptjournal oder Vermerk fehlt.".into());
            }
            inhalt.insert(baum::TEIL.into(), text.as_bytes().to_vec());
            "DepotSchlopf-Teil"
        } else {
            "DepotSchlopf"
        };
        inhalt.insert(baum::PRUEFSUMME.into(), baum::abdruck(&inhalt));
        let name = sichern_nach(&ziel.join(ordner), &inhalt, &commit, 30, |kopie| {
            schutz::vor_veroeffentlichung(daten, kopie, &inhalt, &erwartet)
        })?;
        Ok((name, anzahl, gleich, teil))
    })();
    match ergebnis {
        Ok((name, dateien, gleich, teil)) => {
            stand.schreibabbrueche = 0;
            if let Some(text) = teil {
                stand.fehler = format!("{dateien} Dateien in DepotSchlopf-Teil/{name}. {text}");
                stand.schreibe(daten, "teil")?;
                return Err(format!("Nur Teilsicherung. {}", stand.fehler));
            }
            stand.erfolg = zeit;
            stand.dateien = dateien.to_string();
            stand.gleicher_datentraeger = if gleich { "ja" } else { "nein" }.into();
            stand.schreibe(daten, "ok")?;
            println!("Geprüfte Sicherung: {dateien} Dateien in {name}");
            if gleich {
                println!("Gleicher Datenträger: schützt nicht vor Plattenausfall");
            }
            Ok(())
        }
        Err(e) => {
            stand.abbruch(&e);
            stand.schreibe(daten, "fehler")?;
            Err(e)
        }
    }
}

pub fn lauf(wurzel: &Path, optionen: &[String]) -> ExitCode {
    let auto = match optionen {
        [] => false,
        [option] if option == "--auto" => true,
        _ => {
            eprintln!("Aufruf: run.cmd sichern");
            return ExitCode::FAILURE;
        }
    };
    match sichern(wurzel, auto) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[Sicherung] {e}");
            ExitCode::FAILURE
        }
    }
}

fn mit_probekopie(
    quelle: &Path,
    pruefe: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if !quelle
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(depot_export::sicherung::sicherungsname)
    {
        return Err(
            "Wähle einen fertigen Sicherungsordner mit einem Namen, der mit utc- beginnt.".into(),
        );
    }
    let mut stand = lies_sicherung(quelle)?;
    if !stand.contains_key("journal.txt") || !stand.contains_key("journal.vermerk") {
        return Err("Sicherung unvollständig: Journal oder Bestätigungsvermerk fehlt.".into());
    }
    let teil = baum::teilhinweis(quelle, &mut stand)?;
    baum::pruefen(quelle, &stand)?;
    stand.remove(baum::TEIL);
    let probe = crate::updatedaten::Probe::neu(&std::env::temp_dir())?;
    crate::updatedaten::kopiere(&stand, &probe.0)?;
    schutz::pruefen(&probe.0, &stand)?;
    baum::bereiche_pruefen(&probe.0, &stand)?;
    if stand.contains_key(baum::SPERRE) {
        println!(
            "[Sicherungsprobe] Echt bleibt gesperrt. Offene Orders im Gateway prüfen. Vollabgleich, Meldungen, Programmstand und neue Freigabe erforderlich."
        );
    }
    pruefe(&probe.0)?;
    println!(
        "[Sicherungsprobe] Nach einer Rücksicherung vor dem ersten Echtversand das Echt-Budget und den Jahresrahmen erneut bestätigen. Die Probe erteilt keine Freigabe."
    );
    if let Some(text) = teil {
        return Err(format!(
            "Teilsicherung in Kopie geprüft, keine vollständige Wiederherstellung. {text}"
        ));
    }
    println!(
        "[Sicherungsprobe] {} Dateien übernommen. Journal und Papierkonto erfolgreich geprüft.",
        stand.keys().filter(|k| !k.ends_with('/')).count()
    );
    for (datei, titel) in [
        ("zeitplan.txt", "Zeitplan"),
        ("dienst_erledigt.txt", "Bereits erledigte Läufe"),
    ] {
        let stand = if stand.contains_key(datei) {
            "in der Kopie enthalten"
        } else {
            "fehlt in der Sicherung"
        };
        println!("[Sicherungsprobe] {titel}: {stand}.");
    }
    if stand.contains_key("zeitplan.txt") && !stand.contains_key("dienst_erledigt.txt") {
        println!(
            "[Sicherungsprobe] Prüfe vor dem Einschalten des Zeitplans, welche Läufe seit der Sicherung bereits erfolgt sind."
        );
    }
    Ok(())
}

pub fn probe(wurzel: &Path, optionen: &[String]) -> ExitCode {
    let [quelle] = optionen else {
        eprintln!("Aufruf: run.cmd sicherungsprobe <Sicherungsordner>");
        return ExitCode::FAILURE;
    };
    let ergebnis = mit_probekopie(Path::new(quelle), |daten| {
        let pfad = daten
            .to_str()
            .ok_or("Pfad der Probekopie ist nicht lesbar.")?;
        let aus = crate::programm(
            wurzel,
            "depot_lage",
            &["--update-datenprobe".into(), pfad.into()],
        );
        if aus == ExitCode::SUCCESS {
            Ok(())
        } else {
            Err("Datenprüfung fehlgeschlagen. Details stehen über dieser Meldung.".into())
        }
    });
    match ergebnis {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("[Sicherungsprobe] {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NR: AtomicUsize = AtomicUsize::new(0);
    pub(super) struct Ort(pub(super) PathBuf);

    impl Ort {
        pub(super) fn neu() -> Result<Self, String> {
            let ort = Self(std::env::temp_dir().join(format!(
                "depot-sicherung-{}-{}",
                std::process::id(),
                NR.fetch_add(1, Ordering::Relaxed)
            )));
            fs::create_dir_all(ort.0.join("projekt/daten")).map_err(|e| e.to_string())?;
            fs::create_dir(ort.0.join("ziel")).map_err(|e| e.to_string())?;
            let projekt = ort.0.join("projekt");
            crate::abbild::git_text(&projekt, &["init", "-q"])?;
            crate::abbild::git_text(
                &projekt,
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    "Sicherungsprobe",
                ],
            )?;
            fs::write(
                projekt.join("daten/sicherung_ziel.txt"),
                ort.0.join("ziel").display().to_string(),
            )
            .map_err(|e| e.to_string())?;
            fs::write(projekt.join("daten/journal.txt"), b"Journal").map_err(|e| e.to_string())?;
            Ok(ort)
        }

        pub(super) fn projekt(&self) -> PathBuf {
            self.0.join("projekt")
        }
    }

    impl Drop for Ort {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn sichert_und_prueft() -> Result<(), String> {
        let ort = Ort::neu()?;
        fs::write(ort.projekt().join("daten/papierkonto.txt"), b"Papier")
            .map_err(|e| e.to_string())?;
        fs::write(ort.projekt().join("daten/nicht_freigegeben.txt"), b"Privat")
            .map_err(|e| e.to_string())?;
        sichern(&ort.projekt(), false)?;
        let mut kopien =
            fs::read_dir(ort.0.join("ziel/DepotSchlopf")).map_err(|e| e.to_string())?;
        let kopie = kopien
            .next()
            .ok_or("Keine Sicherung")?
            .map_err(|e| e.to_string())?
            .path();
        assert!(kopien.next().is_none());
        for datei in ["journal.txt", "papierkonto.txt"] {
            assert_eq!(
                fs::read(kopie.join(datei)).map_err(|e| e.to_string())?,
                fs::read(ort.projekt().join("daten").join(datei)).map_err(|e| e.to_string())?
            );
        }
        assert_eq!(fs::read_dir(kopie).map_err(|e| e.to_string())?.count(), 3);
        Ok(())
    }

    #[test]
    fn prueft_aus_einer_isolierten_kopie_ohne_sicherungsquelle_zu_aendern() -> Result<(), String> {
        let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        let inhalt: [(&str, &[u8]); 14] = [
            ("journal.txt", b"Journal"),
            ("journal.vermerk", b"Vermerk"),
            ("papierkonto.txt", b"Papierkonto"),
            ("zeitplan.txt", b"Zeitplan"),
            ("dienst_erledigt.txt", b"erledigt-v4"),
            ("neuroschlopf.txt", b"aus\n"),
            ("neuro2026-beobachtung.json", b"{}"),
            ("schlopfmodell.json", b"{}"),
            ("echt/register.bin", &[0, 255, 42]),
            ("gespraeche/2026-12-28.jsonl", b"{}\n"),
            ("lokale-ki/muster/these-7/ergebnis.txt", b"Vorhersage"),
            ("lokale-ki/paket-1.json", b"{}"),
            ("roh/ki/vorlage/beleg.txt", b"Original"),
            ("ibkr-papier/probe/beleg.txt", b"Nachweis"),
        ];
        for (datei, bytes) in inhalt {
            fs::create_dir_all(daten.join(datei).parent().ok_or("Pfad")?)
                .map_err(|e| e.to_string())?;
            fs::write(daten.join(datei), bytes).map_err(|e| e.to_string())?;
        }
        depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::einrichten(
            &daten, "U61723",
        )
        .map_err(|e| e.to_string())?;
        depot_journal::Journal::einrichten(&daten.join("echt/journal.txt"))
            .map_err(|e| format!("{e:?}"))?;
        fs::write(daten.join("roh/privat"), b"Privat").map_err(|e| e.to_string())?;
        let mut original = lies_sicherung(&daten)?;
        schutz::verriegeln(&mut original)?;
        assert!(
            !crate::updatedaten::lesen(&daten)?
                .keys()
                .any(|k| k.contains('/'))
        );
        sichern(&ort.projekt(), false)?;
        let quelle = fs::read_dir(ort.0.join("ziel/DepotSchlopf"))
            .map_err(|e| e.to_string())?
            .next()
            .ok_or("Sicherung fehlt")?
            .map_err(|e| e.to_string())?
            .path();
        let mut kopie = None;
        mit_probekopie(&quelle, |pfad| {
            assert_ne!(pfad, quelle);
            assert_eq!(lies_sicherung(pfad)?, original);
            assert!(!pfad.join("roh/privat").exists());
            assert!(!pfad.join(baum::PRUEFSUMME).exists());
            for (datei, bytes) in inhalt {
                assert_eq!(
                    fs::read(pfad.join(datei)).map_err(|e| e.to_string())?,
                    bytes
                );
            }
            fs::remove_file(pfad.join("echt/register.bin")).map_err(|e| e.to_string())?;
            fs::write(pfad.join("papierkonto.txt"), b"Probe").map_err(|e| e.to_string())?;
            kopie = Some(pfad.to_path_buf());
            Ok(())
        })?;
        assert!(kopie.is_some_and(|pfad| !pfad.exists()));
        for (datei, bytes) in inhalt {
            assert_eq!(
                fs::read(quelle.join(datei)).map_err(|e| e.to_string())?,
                bytes
            );
            assert_eq!(
                fs::read(daten.join(datei)).map_err(|e| e.to_string())?,
                bytes
            );
        }
        assert_eq!(lies_sicherung(&quelle)?, original);
        let muster = quelle.join("lokale-ki/muster/these-7/ergebnis.txt");
        fs::write(&muster, b"Manipuliert").map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&quelle, |_| Ok(())).is_err());
        fs::remove_file(muster).map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&quelle, |_| Ok(())).is_err());
        fs::remove_file(quelle.join(baum::PRUEFSUMME)).map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&quelle, |_| Ok(())).is_err());
        fs::remove_file(quelle.join("journal.vermerk")).map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&quelle, |_| Ok(())).is_err());
        Ok(())
    }

    #[test]
    fn sperrt_auch_das_echtjournal_und_begrenzt_grosse_dateien() -> Result<(), String> {
        let ort = Ort::neu()?;
        let echt = ort.projekt().join("daten/echt");
        fs::create_dir(&echt).map_err(|e| e.to_string())?;
        let journal = fs::File::create(echt.join("journal.txt")).map_err(|e| e.to_string())?;
        journal.lock().map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err());
        journal.unlock().map_err(|e| e.to_string())?;
        drop(journal);
        fs::File::create(echt.join("gross"))
            .and_then(|f| f.set_len(128 * 1024 * 1024 + 1))
            .map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err_and(|e| e.contains("Größengrenze")));
        assert!(!ort.0.join("ziel/DepotSchlopf").exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn keine_verknuepfungen_in_quelle_oder_ziel() -> Result<(), String> {
        use std::os::unix::fs::symlink;
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        let ziel = ort.0.join("ziel");
        fs::create_dir(daten.join("lokale-ki")).map_err(|e| e.to_string())?;
        symlink(&ziel, daten.join("lokale-ki/muster")).map_err(|e| e.to_string())?;
        assert!(lies_sicherung(&daten).is_err());
        let stand =
            crate::updatedaten::Datenstand::from([("lokale-ki/muster/ausbruch".into(), vec![1])]);
        assert!(crate::updatedaten::kopiere(&stand, &daten).is_err());
        assert!(!ziel.join("ausbruch").exists());
        fs::remove_file(daten.join("lokale-ki/muster")).map_err(|e| e.to_string())?;
        fs::hard_link(daten.join("journal.txt"), daten.join("lokale-ki/link"))
            .map_err(|e| e.to_string())?;
        assert!(lies_sicherung(&daten).is_err());
        Ok(())
    }

    #[test]
    fn sicherung_wartet_bis_zur_freigabe_des_journals() -> Result<(), String> {
        let ort = Ort::neu()?;
        let projekt = ort.projekt();
        let journal = projekt.join("daten/journal.txt");
        let datei = OpenOptions::new()
            .read(true)
            .write(true)
            .open(journal)
            .map_err(|e| e.to_string())?;
        datei.lock().map_err(|e| e.to_string())?;
        let mut datei = Some(datei);
        let ziel = ort.0.join("ziel/DepotSchlopf");
        sichern_mit_warten(&projekt, false, || {
            assert!(
                !ziel.exists(),
                "Vor der Freigabe darf nichts kopiert werden"
            );
            datei.take().is_some_and(|datei| {
                // Parallele Tests können den Dateideskriptor bis zum exec erben.
                datei.unlock().is_ok()
            })
        })?;
        assert!(
            datei.is_none(),
            "Das Journal war beim ersten Versuch belegt"
        );
        assert!(ziel.is_dir());
        Ok(())
    }

    #[test]
    fn sicherung_bricht_bei_belegt_bleibendem_journal_ohne_kopie_ab() -> Result<(), String> {
        let ort = Ort::neu()?;
        let projekt = ort.projekt();
        let journal = projekt.join("daten/journal.txt");
        let datei = OpenOptions::new()
            .read(true)
            .write(true)
            .open(journal)
            .map_err(|e| e.to_string())?;
        datei.lock().map_err(|e| e.to_string())?;
        let mut pausen = 0..JOURNAL_PAUSEN;
        let fehler = sichern_mit_warten(&projekt, false, || pausen.next().is_some())
            .err()
            .ok_or("Das belegte Journal muss die Sicherung verhindern")?;
        assert!(fehler.contains("Journal für die Sicherung belegt"));
        assert_eq!(pausen.len(), 0);
        assert!(!ort.0.join("ziel/DepotSchlopf").exists());
        assert_eq!(Stand::lies(&projekt.join("daten")).fehler, fehler);
        Ok(())
    }

    #[test]
    fn ziel_fehlt() -> Result<(), String> {
        let ort = Ort::neu()?;
        let ziel = ort.0.join("ziel");
        fs::remove_dir(&ziel).map_err(|e| e.to_string())?;
        assert_eq!(
            sichern(&ort.projekt(), false),
            Err("Zielordner fehlt".into())
        );
        assert!(!ziel.exists());
        Ok(())
    }

    #[test]
    fn ziel_ist_datei() -> Result<(), String> {
        let ort = Ort::neu()?;
        let ziel = ort.0.join("ziel");
        fs::remove_dir(&ziel).map_err(|e| e.to_string())?;
        fs::write(&ziel, b"Datei").map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err());
        assert!(ziel.is_file());
        Ok(())
    }

    #[test]
    fn ziel_im_projekt() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        fs::write(
            daten.join("sicherung_ziel.txt"),
            daten.display().to_string(),
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(
            sichern(&ort.projekt(), false),
            Err("Zielordner liegt im Projekt".into())
        );
        assert!(!daten.join("DepotSchlopf").exists());
        Ok(())
    }

    #[test]
    fn behaelt_30() -> Result<(), String> {
        let ort = Ort::neu()?;
        for _ in 0..32 {
            sichern(&ort.projekt(), false)?;
        }
        assert_eq!(
            fs::read_dir(ort.0.join("ziel/DepotSchlopf"))
                .map_err(|e| e.to_string())?
                .count(),
            30
        );
        Ok(())
    }

    #[test]
    fn aufraeumen_nur_eigene_tmp() -> Result<(), String> {
        let ort = Ort::neu()?;
        let ziel = ort.0.join("ziel/DepotSchlopf");
        let eigen = ziel.join(format!("utc-{:020}-{:09}_{}.tmp", 1, 0, "a".repeat(40)));
        let fremd = ziel.join("fremd.tmp");
        fs::create_dir_all(&eigen)
            .and_then(|()| fs::create_dir(&fremd))
            .map_err(|e| e.to_string())?;
        sichern(&ort.projekt(), false)?;
        assert!(!eigen.exists());
        assert!(fremd.is_dir());
        Ok(())
    }

    #[test]
    fn journal_gesperrt() -> Result<(), String> {
        let ort = Ort::neu()?;
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(ort.projekt().join("daten/journal.txt"))
            .map_err(|e| e.to_string())?;
        f.try_lock().map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err_and(|e| e.contains("belegt")));
        assert!(!ort.0.join("ziel/DepotSchlopf").exists());
        Ok(())
    }

    #[test]
    fn zwei_sicherungen_gleichzeitig() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        let sperre = sicherung_sperren(&daten, "Sicherung belegt")?;
        let stand = daten.join(STANDDATEI);
        fs::write(&stand, "unverändert".as_bytes()).map_err(|e| e.to_string())?;
        assert_eq!(
            sichern(&ort.projekt(), false),
            Err("Sicherung oder Update läuft gerade".into())
        );
        assert_eq!(
            fs::read(&stand).map_err(|e| e.to_string())?,
            "unverändert".as_bytes()
        );
        sperre.unlock().map_err(|e| e.to_string())?;
        drop(sperre);
        sichern(&ort.projekt(), false)
    }

    #[test]
    fn sicherung_schreibt_keine_sperre_datei() -> Result<(), String> {
        let ort = Ort::neu()?;
        sichern(&ort.projekt(), false)?;
        fs::remove_dir_all(ort.0.join("ziel")).map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err());
        assert!(
            fs::read_dir(ort.projekt().join("daten"))
                .map_err(|e| e.to_string())?
                .all(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().ends_with(".sperre")))
        );
        Ok(())
    }
}

#[cfg(test)]
mod status_tests {
    use super::tests::Ort;
    use super::*;

    #[test]
    fn hand_am_selben_tag() -> Result<(), String> {
        let ort = Ort::neu()?;
        let wurzel = ort.projekt();
        let ziel = ort.0.join("ziel");
        let daten = wurzel.join("daten");
        fs::remove_dir(&ziel).map_err(|e| e.to_string())?;
        assert!(sichern(&wurzel, true).is_err());
        let auto_start = Stand::lies(&daten).auto_start;
        assert!(!auto_start.is_empty());
        fs::create_dir(&ziel).map_err(|e| e.to_string())?;
        sichern(&wurzel, false)?;
        let stand = Stand::lies(&daten);
        assert_eq!(stand.auto_start, auto_start);
        assert!(stand.start.ends_with(";hand"));
        assert!(!stand.erfolg.is_empty());
        Ok(())
    }

    #[test]
    fn stand_enthaelt_start_und_erfolg() -> Result<(), String> {
        let ort = Ort::neu()?;
        let wurzel = ort.projekt();
        sichern(&wurzel, true)?;
        let daten = wurzel.join("daten");
        let stand = Stand::lies(&daten);
        assert!(stand.start.ends_with(";auto"));
        assert_eq!(stand.erfolg, stand.auto_start);
        let text = fs::read_to_string(daten.join(STANDDATEI)).map_err(|e| e.to_string())?;
        assert!(text.lines().any(|z| z == "ergebnis=ok"));
        assert_eq!(stand.dateien, "1");
        #[cfg(windows)]
        assert_eq!(stand.gleicher_datentraeger, "ja");
        Ok(())
    }

    #[test]
    fn fehlversuche_behalten_letzten_erfolg() -> Result<(), String> {
        let ort = Ort::neu()?;
        let wurzel = ort.projekt();
        let daten = wurzel.join("daten");
        sichern(&wurzel, false)?;
        let erfolg = Stand::lies(&daten).erfolg;
        fs::remove_dir_all(ort.0.join("ziel")).map_err(|e| e.to_string())?;
        for _ in 0..3 {
            assert!(sichern(&wurzel, false).is_err());
            let stand = Stand::lies(&daten);
            assert_eq!(stand.erfolg, erfolg);
            assert_eq!(stand.fehler, "Zielordner fehlt");
        }
        Ok(())
    }

    #[test]
    fn sichert_bekannte_dateien() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        for datei in [
            "kurse.halt",
            "gemini.txt",
            "ki-einstellungen.txt",
            "anbieter.txt",
            "zeitplan.txt",
            "neuro2026-belegurteile.tsv",
            "neuro2026-belegurteile.neu",
            "neuro2026-belegurteile.lock",
            "sec_kontakt.txt",
            "update_abhaengigkeiten.txt",
            "fremd.txt",
        ] {
            fs::write(daten.join(datei), b"Probe").map_err(|e| e.to_string())?;
        }
        let inhalt = lies_sicherung(&daten)?;
        assert_eq!(
            inhalt.keys().map(String::as_str).collect::<Vec<_>>(),
            [
                "anbieter.txt",
                "gemini.txt",
                "journal.txt",
                "ki-einstellungen.txt",
                "kurse.halt",
                "neuro2026-belegurteile.tsv",
                "zeitplan.txt"
            ]
        );
        assert_eq!(crate::updatedaten::lesen(&daten)?.len(), 1);
        Ok(())
    }

    #[test]
    fn schreibt_nur_stand() -> Result<(), String> {
        let ort = Ort::neu()?;
        let wurzel = ort.projekt();
        let daten = wurzel.join("daten");
        sicherung_sperren(&daten, "Belegt")?
            .unlock()
            .map_err(|e| e.to_string())?;
        let snapshot = || -> Result<std::collections::BTreeMap<_, _>, String> {
            fs::read_dir(&daten)
                .map_err(|e| e.to_string())?
                .filter_map(|e| {
                    let e = match e {
                        Ok(e) => e,
                        Err(e) => return Some(Err(e.to_string())),
                    };
                    (e.file_name() != STANDDATEI).then(|| {
                        fs::read(e.path())
                            .map(|inhalt| (e.file_name(), inhalt))
                            .map_err(|e| e.to_string())
                    })
                })
                .collect()
        };
        let vorher = snapshot()?;
        sichern(&wurzel, false)?;
        assert_eq!(snapshot()?, vorher);
        Ok(())
    }

    #[test]
    fn ziel_ist_symlink() -> Result<(), String> {
        let ort = Ort::neu()?;
        let ziel = ort.0.join("ziel");
        let link = ort.0.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&ziel, &link).map_err(|e| e.to_string())?;
        #[cfg(windows)]
        if let Err(e) = std::os::windows::fs::symlink_dir(&ziel, &link) {
            if e.kind() == ErrorKind::PermissionDenied || e.raw_os_error() == Some(1314) {
                eprintln!("Symlink-Test: Windows erlaubt das Anlegen nicht ({e})");
                return Ok(());
            }
            return Err(e.to_string());
        }
        assert!(zielordner(&ort.projekt(), &link).is_err());
        Ok(())
    }

    #[test]
    fn teilsicherung_bewahrt_kern_und_letzten_vollstand() -> Result<(), String> {
        let _schutz = PROBEN.lock().map_err(|e| e.to_string())?;
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        for name in ["echt", "gespraeche", "lokale-ki"] {
            fs::create_dir(daten.join(name)).map_err(|e| e.to_string())?;
        }
        depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::einrichten(
            &daten, "U61723",
        )
        .map_err(|e| e.to_string())?;
        depot_journal::Journal::einrichten(&daten.join("echt/journal.txt"))
            .map_err(|e| format!("{e:?}"))?;
        for name in [
            "journal.vermerk",
            "papierkonto.txt",
            "gespraeche/klein",
            "lokale-ki/beleg",
        ] {
            fs::write(daten.join(name), name).map_err(|e| e.to_string())?;
        }
        sichern(&ort.projekt(), false)?;
        let erfolg = Stand::lies(&daten).erfolg;
        let kopie = |name: &str| -> Result<PathBuf, String> {
            Ok(fs::read_dir(ort.0.join("ziel").join(name))
                .map_err(|e| e.to_string())?
                .next()
                .ok_or("Kopie fehlt")?
                .map_err(|e| e.to_string())?
                .path())
        };
        let voll = kopie("DepotSchlopf")?;
        fs::write(daten.join("journal.txt"), b"Neu").map_err(|e| e.to_string())?;
        fs::File::create(daten.join("gespraeche/gross"))
            .and_then(|f| f.set_len(128 * 1024 * 1024 + 1))
            .map_err(|e| e.to_string())?;
        assert!(sichern(&ort.projekt(), false).is_err_and(|e| e.contains("gespraeche/")));
        assert_eq!(Stand::lies(&daten).erfolg, erfolg);
        assert!(
            fs::read_to_string(daten.join(STANDDATEI))
                .map_err(|e| e.to_string())?
                .contains("ergebnis=teil")
        );
        assert_eq!(
            fs::read(voll.join("journal.txt")).map_err(|e| e.to_string())?,
            b"Journal"
        );
        let teil = kopie("DepotSchlopf-Teil")?;
        let ergebnis = mit_probekopie(&teil, |probe| {
            assert!(!probe.join("gespraeche").exists() && !probe.join(baum::TEIL).exists());
            for name in [
                "journal.txt",
                "journal.vermerk",
                "papierkonto.txt",
                "echt/journal.txt",
                "echt/journal.vermerk",
                "lokale-ki/beleg",
            ] {
                assert_eq!(
                    fs::read(probe.join(name)).map_err(|e| e.to_string())?,
                    fs::read(daten.join(name)).map_err(|e| e.to_string())?
                );
            }
            Ok(())
        });
        assert!(ergebnis.is_err_and(|e| e.contains("Teilsicherung in Kopie geprüft")));
        fs::write(teil.join(baum::TEIL), "anders").map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&teil, |_| Ok(())).is_err_and(|e| e.contains("Gesamtprüfsumme")));
        fs::remove_file(teil.join(baum::TEIL)).map_err(|e| e.to_string())?;
        assert!(mit_probekopie(&teil, |_| Ok(())).is_err_and(|e| e.contains("Auslassungsbeleg")));
        Ok(())
    }

    #[test]
    fn wiederholte_schreibabbrueche_bleiben_sichtbar() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        for _ in 0..2 {
            let mut stand = Stand::lies(&daten);
            stand.abbruch(baum::AENDERUNG);
            stand.schreibe(&daten, "fehler")?;
        }
        assert!(
            fs::read_to_string(daten.join(STANDDATEI))
                .map_err(|e| e.to_string())?
                .contains("2 Schreibabbrüche in Folge")
        );
        sichern(&ort.projekt(), false)?;
        assert_eq!(Stand::lies(&daten).schreibabbrueche, 0);
        Ok(())
    }

    #[test]
    fn schreibende_zusaetze_lassen_kern_und_vollstand_unberuehrt() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        for name in [
            "journal.vermerk",
            "papierkonto.txt",
            "echt/register",
            "gespraeche/alt",
            "gespraeche/anhang",
            "lokale-ki/paket/wechsel",
            "roh/ki/ruhig",
        ] {
            let p = daten.join(name);
            fs::create_dir_all(p.parent().ok_or("Pfad")?).map_err(|e| e.to_string())?;
            fs::write(&p, name).map_err(|e| e.to_string())?;
        }
        depot_journal::bereich::Bereich::<depot_journal::bereich::Echt>::einrichten(
            &daten, "U61723",
        )
        .map_err(|e| e.to_string())?;
        depot_journal::Journal::einrichten(&daten.join("echt/journal.txt"))
            .map_err(|e| format!("{e:?}"))?;
        sichern(&ort.projekt(), false)?;
        let erfolg = Stand::lies(&daten).erfolg;
        fs::write(daten.join("journal.txt"), b"Neu").map_err(|e| e.to_string())?;
        baum::VOR_LESEN.with(|f| {
            f.set(|p| {
                if p.ends_with("anhang") {
                    assert!(fs::write(p, b"veraendert").is_ok());
                } else if p.ends_with("wechsel") {
                    assert!(fs::remove_file(p).is_ok());
                }
            });
        });
        let ergebnis = sichern(&ort.projekt(), false);
        baum::VOR_LESEN.with(|f| f.set(|_| {}));
        assert!(ergebnis.is_err_and(|e| e.contains("Nur Teilsicherung")));
        let stand = fs::read_to_string(daten.join(STANDDATEI)).map_err(|e| e.to_string())?;
        assert!(stand.contains("ergebnis=teil"));
        assert_eq!(Stand::lies(&daten).erfolg, erfolg);
        let ordner = |name: &str| -> Result<PathBuf, String> {
            Ok(fs::read_dir(ort.0.join("ziel").join(name))
                .map_err(|e| e.to_string())?
                .next()
                .ok_or("Kopie fehlt")?
                .map_err(|e| e.to_string())?
                .path())
        };
        let teil = ordner("DepotSchlopf-Teil")?;
        let voll = ordner("DepotSchlopf")?;
        let hinweis = fs::read_to_string(teil.join(baum::TEIL)).map_err(|e| e.to_string())?;
        assert!(stand.contains(&hinweis));
        for name in ["gespraeche", "lokale-ki"] {
            assert!(hinweis.contains(&format!("{name}/ (während der Sicherung verändert)")));
            assert!(!teil.join(name).exists() && voll.join(name).exists());
        }
        for name in [
            "journal.txt",
            "journal.vermerk",
            "papierkonto.txt",
            "echt/register",
            "roh/ki/ruhig",
        ] {
            assert_eq!(
                fs::read(teil.join(name)).map_err(|e| e.to_string())?,
                fs::read(daten.join(name)).map_err(|e| e.to_string())?
            );
        }
        assert_eq!(
            fs::read(voll.join("journal.txt")).map_err(|e| e.to_string())?,
            b"Journal"
        );
        sichern(&ort.projekt(), false)
    }

    #[test]
    fn kern_und_probe_bleiben_bei_aenderung_streng() -> Result<(), String> {
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        fs::write(daten.join("papierkonto.txt"), b"vorher").map_err(|e| e.to_string())?;
        fs::create_dir(daten.join("gespraeche")).map_err(|e| e.to_string())?;
        fs::write(daten.join("gespraeche/aktiv"), b"alt").map_err(|e| e.to_string())?;
        baum::VOR_LESEN.with(|f| {
            f.set(|p| {
                if p.ends_with("aktiv") {
                    assert!(fs::remove_file(p).is_ok());
                }
            });
        });
        assert!(lies_sicherung(&daten).is_err_and(|e| e == baum::AENDERUNG));
        baum::VOR_LESEN.with(|f| {
            f.set(|p| {
                if p.ends_with("papierkonto.txt") {
                    assert!(fs::write(p, b"neu").is_ok());
                }
            });
        });
        let ergebnis = sichern(&ort.projekt(), false);
        baum::VOR_LESEN.with(|f| f.set(|_| {}));
        assert!(ergebnis.is_err_and(|e| e == baum::AENDERUNG));
        assert!(!ort.0.join("ziel/DepotSchlopf-Teil").exists());
        assert!(!ort.0.join("ziel/DepotSchlopf").exists());
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_exklusive_datei_laesst_nur_den_zusatz_aus() -> Result<(), String> {
        use std::os::windows::fs::OpenOptionsExt as _;
        let ort = Ort::neu()?;
        let daten = ort.projekt().join("daten");
        fs::write(daten.join("journal.vermerk"), b"Vermerk").map_err(|e| e.to_string())?;
        fs::create_dir(daten.join("lokale-ki")).map_err(|e| e.to_string())?;
        let pfad = daten.join("lokale-ki/aktiv");
        fs::write(&pfad, b"Paket").map_err(|e| e.to_string())?;
        let sperre = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(pfad)
            .map_err(|e| e.to_string())?;
        let ergebnis = sichern(&ort.projekt(), false);
        drop(sperre);
        assert!(ergebnis.is_err_and(|e| e.contains("Nur Teilsicherung")
            && e.contains("lokale-ki/")
            && e.contains("gesperrt")));
        sichern(&ort.projekt(), false)
    }
}

#[cfg(test)]
mod papier_tests;
