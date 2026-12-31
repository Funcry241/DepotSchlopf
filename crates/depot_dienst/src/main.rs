//! `depot_dienst` – startet den Dienst mit Oberflaeche auf http://127.0.0.1:47410/.
//!
//! Aufruf ueber `DepotSchlopf.cmd` (Doppelklick) oder den Autostart. Laeuft der Dienst schon,
//! oeffnet ein zweiter Start nur die Seite und endet. `--ohne-browser` oeffnet keine Seite.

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

use std::io::{ErrorKind, Write};
use std::net::{TcpListener, TcpStream};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

mod quellenschatten;
use depot_dienst::programmstand;
use depot_dienst::rueckfall::{self, NEUSTART};
use depot_dienst::waechter::start::melde;
use depot_dienst::werkbank::{Dienst, cargo_starter};
use depot_dienst::{
    System, Umwelt, behandle_am_desktop, finde_wurzel, http, jetzt, lagerechner, neues_token,
    oeffne_browser,
};

/// So viele Verbindungen werden hoechstens zugleich bedient; weitere werden geschlossen.
const VERBINDUNGEN_MAX: usize = 32;

fn bediene(
    d: &Arc<Dienst>,
    u: &Arc<dyn Umwelt>,
    mut strom: TcpStream,
    kanal: &http::ereignisse::Kanal,
    zugriffe: &RwLock<()>,
) {
    let _ = strom.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = strom.set_write_timeout(Some(Duration::from_secs(10)));
    let antwort = match http::lies_mit_profil(&mut strom) {
        Ok(anfrage) if anfrage.pfad == "/teil/ereignisse" => {
            return kanal.anmelden(&anfrage, strom);
        }
        Ok(anfrage) => match jetzt() {
            Some(t) => {
                // Ein bereits angenommener Schreibzugriff wird vollständig
                // behandelt, bevor das Tray den Dienst beenden darf.
                let _schreiben = (anfrage.methode == "POST").then(|| {
                    zugriffe
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                });
                let antwort = behandle_am_desktop(d, u, &anfrage, t);
                if anfrage.methode == "POST" && !antwort.starts_with(b"HTTP/1.1 403") {
                    kanal.wecken();
                }
                antwort
            }
            None => depot_dienst::seiten::Seitenbereich::aus_pfad(&anfrage.pfad)
                .fehler(500, "Uhr liefert keinen Zeitpunkt"),
        },
        Err((http::LeseFehler::Abgebrochen, _)) => return,
        Err((fehler, profil)) => {
            let (status, grund) = if fehler == http::LeseFehler::ZuGross {
                (413, "Anfrage zu groß")
            } else {
                (400, "Anfrage unlesbar")
            };
            profil.map_or_else(
                || http::antwort(status, "text/plain; charset=utf-8", grund.as_bytes()),
                |bereich| bereich.fehler(status, grund),
            )
        }
    };
    let _ = strom.write_all(&antwort);
    let _ = strom.flush();
}

fn starte_arbeiter(
    dienst: &Arc<Dienst>,
    zugriffe: Arc<RwLock<()>>,
    vorbereitung: Option<Arc<thread::JoinHandle<()>>>,
) {
    let d = Arc::clone(dienst);
    thread::spawn(move || arbeiter(&d, &zugriffe, vorbereitung.as_deref()));
    let d = Arc::clone(dienst);
    thread::spawn(move || depot_dienst::starte_neuroschlopf(&d));
}

/// Das Ende des Fadens schließt auch das Warten auf Cargo und die Bereinigung ein.
/// Bei jedem Takt erneut prüfen, ohne die Dienstsperre zu halten.
fn neustart_moeglich(bereit: bool, vorbereitung: Option<&thread::JoinHandle<()>>) -> bool {
    bereit && vorbereitung.is_none_or(thread::JoinHandle::is_finished)
}

/// Der Arbeiter: jede Sekunde ein Schritt; ein gestarteter Auftrag wird in eigenem Faden verfolgt.
/// Nach einem eingespielten Update endet der Dienst, sobald nichts mehr laeuft oder wartet, mit
/// `NEUSTART`; der Waechter startet dann den neuen Stand.
fn arbeiter(d: &Arc<Dienst>, zugriffe: &RwLock<()>, vorbereitung: Option<&thread::JoinHandle<()>>) {
    let mut gemeldet = false;
    loop {
        if let Some(t) = jetzt()
            && let Some((nr, kind)) = d.schritt_mit_startstatus(
                t,
                vorbereitung.is_none_or(thread::JoinHandle::is_finished),
            )
        {
            let d2 = Arc::clone(d);
            thread::spawn(move || d2.verfolge(nr, kind, jetzt));
        }
        let bereit = d.neustart_bereit();
        if neustart_moeglich(bereit, vorbereitung) {
            println!("[Dienst] Update eingespielt: Neustart.");
            // Die Seite soll den Hinweis noch einmal abholen koennen.
            thread::sleep(Duration::from_secs(3));
            std::process::exit(i32::from(NEUSTART));
        }
        if !bereit
            && neustart_moeglich(true, vorbereitung)
            && let Ok(_stillstand) = zugriffe.try_write()
        {
            d.bei_updatewechsel(|| {
                melde(
                    &d.wurzel,
                    "Manuelles Update eingespielt. Übergabe an den Wächter.",
                );
                std::process::exit(i32::from(NEUSTART));
            });
        }
        if bereit && !gemeldet {
            melde(
                &d.wurzel,
                "Neustart wartet auf die Vorbereitung und das Aufräumen.",
            );
            gemeldet = true;
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// Ein offenes Update gilt als bestaetigt, wenn dieser Dienst eine Weile laeuft.
fn bestaetigen(d: &Arc<Dienst>) -> Option<thread::JoinHandle<()>> {
    match d.startprobe() {
        Ok(None) => {}
        Ok(Some(o)) => {
            if let Ok(e) = depot_dienst::aktualisierung::vermerke(
                &d.wurzel,
                &o,
                depot_dienst::aktualisierung::Phase::Probe,
                "Neuer Dienst läuft zur Probe; Abschlussprüfung steht aus.",
                None,
            ) {
                let mut z = d.sperre();
                z.update_ergebnisse.retain(|alt| alt.neu != e.neu);
                z.update_ergebnisse.push(e);
            }
            d.sperre().update_meldung = Some((
                false,
                format!("Update auf {} läuft zur Probe.", rueckfall::kurz(&o.neu)),
            ));
            let d = Arc::clone(d);
            return Some(thread::spawn(move || {
                thread::sleep(rueckfall::BESTAETIGEN_NACH);
                let m = match rueckfall::bestaetige_mit_wiederholung(
                    &d.wurzel,
                    rueckfall::BESTAETIGUNG_WIEDERHOLEN_FUER,
                    rueckfall::BESTAETIGUNG_WIEDERHOLEN_ALLE,
                ) {
                    Ok(Some(_)) => {
                        melde(&d.wurzel, "Update bestätigt.");
                        None
                    }
                    Ok(None) => Some((false, "Kein Update offen.".into())),
                    Err(e) => {
                        melde(&d.wurzel, "Update konnte nicht bestätigt werden.");
                        eprintln!("[Update] {e}");
                        if let Ok(Some(o)) = rueckfall::offen(&d.wurzel) {
                            let _ = depot_dienst::aktualisierung::vermerke(
                                &d.wurzel,
                                &o,
                                depot_dienst::aktualisierung::Phase::Probe,
                                &e,
                                None,
                            );
                        }
                        Some((true, e))
                    }
                };
                let ergebnisse = depot_dienst::aktualisierung::laden(&d.wurzel);
                let mut z = d.sperre();
                if let Ok(e) = ergebnisse {
                    z.update_ergebnisse = e;
                }
                z.update_meldung = m;
            }));
        }
        Err(e) => d.sperre().update_meldung = Some((true, e)),
    }
    None
}

/// Woher dieses Programm kommt: aus dem gesicherten Stand, oder mit Cargo aus einem Baum.
enum Herkunft {
    Unbekannt,
    Stand,
    Gebaut(String),
}

/// Der Starter der Auftraege und was die Einrichtung dazu sagt. Aus dem gesicherten Stand nur,
/// wenn er hier noch einmal startklar ist; sonst ueber Cargo wie bisher.
fn starter_fuer(
    wurzel: &std::path::Path,
    h: &Herkunft,
) -> (
    depot_dienst::werkbank::Starter,
    (bool, String),
    Option<String>,
) {
    match h {
        Herkunft::Stand => match programmstand::startklar(wurzel) {
            Ok(s) => {
                let version = programmstand::commit_fuer_baum(wurzel, &s.baum);
                let meldung = programmstand::neustart_meldung(wurzel, version.as_deref(), &s.baum);
                (programmstand::starter(&s), meldung, version)
            }
            Err(e) => (
                cargo_starter(),
                (
                    true,
                    format!("Programmstand nicht verwendbar ({e}); Aufträge über Cargo."),
                ),
                None,
            ),
        },
        Herkunft::Gebaut(baum) => {
            let version = programmstand::commit_fuer_baum(wurzel, baum);
            let meldung = if version.is_some() {
                (false, "Mit Cargo gebaut. Läuft der Dienst gleich eine Weile, wird dieser Stand für den nächsten Start gesichert.".into())
            } else {
                programmstand::neustart_meldung(wurzel, None, baum)
            };
            (cargo_starter(), meldung, version)
        }
        Herkunft::Unbekannt => (
            cargo_starter(),
            (
                true,
                programmstand::fehlender_baunachweis(
                    std::env::var(programmstand::BAUGRUND).ok().as_deref(),
                ),
            ),
            None,
        ),
    }
}

/// Sichert nach `BESTAETIGEN_NACH` die gebauten Programme als Stand fuer den naechsten Start.
fn sichern(
    d: &Arc<Dienst>,
    baum: String,
    probe: Option<thread::JoinHandle<()>>,
) -> thread::JoinHandle<()> {
    // Noch vor dem Start des Arbeiters, einschließlich der Update-Probezeit.
    d.sperre().programmstand_wird_gesichert = true;
    let d = Arc::clone(d);
    thread::spawn(move || {
        thread::sleep(rueckfall::BESTAETIGEN_NACH);
        // Erst nach einer Probezeit: Ein offenes Update muss zuerst bestaetigt sein.
        thread::sleep(Duration::from_secs(2));
        // Die Datenprobe kann bei einem belegten Journal länger dauern. Kein Dienst-Lock beim Warten.
        let abgebrochen = probe.is_some_and(|lauf| lauf.join().is_err());
        let von = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf));
        let m = match von {
            _ if abgebrochen
                || rueckfall::offen_pfad(&d.wurzel)
                    .try_exists()
                    .unwrap_or(true) =>
            {
                (
                    true,
                    "Update noch nicht bestätigt; Programmstand nicht gesichert.".into(),
                )
            }
            None => (true, "Ort des Programms unbekannt; nicht gesichert.".into()),
            Some(von) => match programmstand::sichere(&d.wurzel, &baum, &von) {
                Ok(s) => programmstand::neustart_meldung(&d.wurzel, d.version.as_deref(), &s.baum),
                Err(e) => (
                    true,
                    format!(
                        "Programmstand nicht gesichert: {e}. Der nächste Start baut mit Cargo."
                    ),
                ),
            },
        };
        let mut z = d.sperre();
        z.programm_meldung = Some(m);
        // Auch bei einem Fehler bleibt der Leseabgleich möglich. Er prüft die Belege selbst.
        z.programmstand_wird_gesichert = false;
        drop(z);
        depot_dienst::waechter::modell_fuer_gesicherten_stand(&d.wurzel);
    })
}

fn main() -> ExitCode {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(std::ffi::OsStr::to_str)
    {
        Some("--quellenschatten") => quellenschatten::start(),
        Some("--neuro-pilot") => neuro_pilot(),
        Some("--neuro-textprobe") => neuro_textprobe(),
        _ => dienst_starten(),
    }
}

fn kontingente_aufraeumen(wurzel: &std::path::Path) {
    if let Some((heute, ..)) = jetzt().and_then(depot_kern::Zeitpunkt::in_frankfurt)
        && let Ok(abrufe) = depot_lage::abrufkontingent::Abrufe::sperren(&wurzel.join("daten"))
        && let Err(e) = abrufe.raeume_auf(heute)
    {
        eprintln!("[Dienst] Altes Alpha-Vantage-Kontingent konnte nicht aufgeräumt werden: {e}");
    }
    if let Some((heute, ..)) = jetzt().and_then(depot_kern::Zeitpunkt::in_frankfurt)
        && let Err(e) = depot_lage::gespraeche::raeume_gemini_auf(&wurzel.join("daten"), heute)
    {
        eprintln!("[Dienst] Altes Gemini-Kontingent konnte nicht aufgeräumt werden: {e}");
    }
}

fn startargumente(mut args: impl Iterator<Item = String>) -> Option<(bool, Herkunft)> {
    let mut ohne_browser = false;
    let mut herkunft = Herkunft::Unbekannt;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ohne-browser" => ohne_browser = true,
            "--stand" => herkunft = Herkunft::Stand,
            "--baum" => {
                let Some(b) = args.next() else {
                    eprintln!("[Dienst] FEHLER: --baum ohne Baum");
                    return None;
                };
                herkunft = Herkunft::Gebaut(b);
            }
            _ => {
                eprintln!(
                    "[Dienst] FEHLER: unbekannte Angabe {a:?}. Erlaubt: --ohne-browser, \
                     --stand, --baum <baum>"
                );
                return None;
            }
        }
    }
    Some((ohne_browser, herkunft))
}

/// Schließen und die Annahme eines Schreibauftrags schließen sich aus.
/// Der Dienst selbst entscheidet, ohne neue HTTP-Funktion und ohne Kill.
#[cfg(any(windows, test))]
fn tray_ende(
    zugriffe: &RwLock<()>,
    vorbereitung: Option<&thread::JoinHandle<()>>,
    pruefen: impl FnOnce() -> Result<String, String>,
) -> String {
    if !neustart_moeglich(true, vorbereitung) {
        return "Der Programmstand wird noch vorbereitet.".into();
    }
    let Ok(_stillstand) = zugriffe.try_write() else {
        return "Der Schreibzugang ist gesperrt. Bitte laufende Eingaben abschließen.".into();
    };
    pruefen().unwrap_or_else(std::convert::identity)
}

#[cfg(windows)]
fn symbol(
    d: &Arc<Dienst>,
    vorbereitung: Option<Arc<thread::JoinHandle<()>>>,
    zugriffe: Arc<RwLock<()>>,
) {
    let wurzel = d.wurzel.clone();
    if let Err(grund) = depot_dienst::autostart::vorbereiten(&wurzel) {
        melde(
            &wurzel,
            "Autostart unverändert. Bitte unter Einrichtung prüfen.",
        );
        eprintln!("[Dienst] Autostart: {grund}");
    }
    if depot_dienst::autostart::handstart(&wurzel).is_err() {
        melde(&wurzel, "Der Starter unter daten ist nicht verfügbar.");
    }
    let dienst = Arc::clone(d);
    depot_dienst::hinweis::tray::starten(wurzel, move || {
        tray_ende(&zugriffe, vorbereitung.as_deref(), || {
            dienst.tray_pruefung(|| {
                melde(
                    &dienst.wurzel,
                    "Kontrolliert über das Windows-Symbol beendet.",
                );
                std::process::exit(0)
            })
        })
    });
}

fn pruefe_ruecksicherung(wurzel: &std::path::Path) -> bool {
    use depot_journal::bereich::{Bereich, Echt};
    let offen = Bereich::<Echt>::ruecksicherung_offen(&wurzel.join("daten")) != Ok(false);
    if offen {
        eprintln!(
            "[Dienst] Echtgeld nach Rücksicherung oder unklarem Status gesperrt. Offene Orders im Gateway prüfen."
        );
    }
    offen
}

fn startmeldung(ruecksicherung: bool, meldung: (bool, String)) -> (bool, String) {
    if ruecksicherung {
        (
            true,
            format!(
                "Echtgeld gesperrt. Rücksicherung und offene Orders im Gateway prüfen. {}",
                meldung.1
            ),
        )
    } else {
        meldung
    }
}

fn dienst_starten() -> ExitCode {
    let Some((ohne_browser, herkunft)) = startargumente(std::env::args().skip(1)) else {
        return ExitCode::FAILURE;
    };
    let Some(wurzel) = finde_wurzel() else {
        eprintln!("[Dienst] FEHLER: Projektordner nicht gefunden. DepotSchlopf.cmd dort starten.");
        return ExitCode::FAILURE;
    };
    let ruecksicherung = pruefe_ruecksicherung(&wurzel);
    if matches!(herkunft, Herkunft::Stand) {
        depot_dienst::waechter::offene_cpu_probe(&wurzel);
    }
    melde(&wurzel, "Öffne die lokale Schaltwarte.");
    let lauscher = match TcpListener::bind((::std::net::Ipv4Addr::LOCALHOST, http::PORT)) {
        Ok(l) => l,
        Err(e) if e.kind() == ErrorKind::AddrInUse => {
            println!("[Dienst] Läuft schon.");
            if !ohne_browser {
                oeffne_browser();
            }
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            melde(&wurzel, "Lokaler Port nicht verfügbar.");
            eprintln!(
                "[Dienst] FEHLER: 127.0.0.1:{} nicht belegbar: {e}",
                http::PORT
            );
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) =
        depot_journal::papierabgleich::dienststart(&wurzel.join("daten"), &neues_token())
    {
        melde(&wurzel, "Startgeneration für den Abgleich nicht gesichert.");
        eprintln!("[Dienst] Startgeneration für den Kontoabgleich nicht gesichert: {e}");
        return ExitCode::FAILURE;
    }
    depot_dienst::gespraeche_beim_start(&wurzel);
    let token = neues_token();
    let umwelt: Arc<dyn Umwelt> = Arc::new(System);
    kontingente_aufraeumen(&wurzel);
    let (starter, meldung, version) = starter_fuer(&wurzel, &herkunft);
    let melder = {
        let u = Arc::clone(&umwelt);
        Box::new(move |titel: &str, text: &str| u.hinweis(titel, text))
    };
    let mut dienst = Dienst::neu(wurzel, token, starter, lagerechner(Arc::clone(&umwelt)))
        .mit_melder(melder)
        .mit_automatischer_updatesuche();
    dienst.version = version;
    let dienst = Arc::new(dienst);
    dienst.sperre().programm_meldung = Some(startmeldung(ruecksicherung, meldung));
    let probe = bestaetigen(&dienst);
    melde(&dienst.wurzel, "Schaltwarte bereit.");
    let vorbereitung = match herkunft {
        Herkunft::Gebaut(baum) => Some(sichern(&dienst, baum, probe)),
        Herkunft::Stand => {
            let d = Arc::clone(&dienst);
            Some(thread::spawn(move || {
                depot_dienst::waechter::modell_fuer_gesicherten_stand(&d.wurzel);
            }))
        }
        Herkunft::Unbekannt => None,
    };
    let zugriffe = Arc::new(RwLock::new(()));
    let vorbereitung = vorbereitung.map(Arc::new);
    #[cfg(windows)]
    if std::env::var_os("DEPOTSCHLOPF_TRAY").as_deref() == Some(std::ffi::OsStr::new("1")) {
        symbol(&dienst, vorbereitung.clone(), Arc::clone(&zugriffe));
    }
    starte_arbeiter(&dienst, Arc::clone(&zugriffe), vorbereitung);
    println!("[Dienst] Bereit. Schaltwarte auf http://127.0.0.1:47410/");
    if !ohne_browser {
        oeffne_browser();
    }
    let kanal = http::ereignisse::Kanal::starten(Arc::clone(&dienst), Arc::clone(&umwelt));
    let offen = Arc::new(AtomicUsize::new(0));
    for verbindung in lauscher.incoming() {
        let Ok(s) = verbindung else {
            continue;
        };
        if offen.fetch_add(1, Ordering::SeqCst) >= VERBINDUNGEN_MAX {
            offen.fetch_sub(1, Ordering::SeqCst);
            drop(s);
            continue;
        }
        let (d, u, o) = (Arc::clone(&dienst), Arc::clone(&umwelt), Arc::clone(&offen));
        let meldungen = kanal.clone();
        let sperre = Arc::clone(&zugriffe);
        thread::spawn(move || {
            bediene(&d, &u, s, &meldungen, &sperre);
            o.fetch_sub(1, Ordering::SeqCst);
        });
    }
    ExitCode::SUCCESS
}

fn neuro_pilot() -> ExitCode {
    let mut argumente = std::env::args_os().skip(2);
    let termine = [argumente.next(), argumente.next(), argumente.next()];
    let [Some(von), Some(train_bis), Some(bis)] = termine.map(|a| {
        a.as_deref()
            .and_then(|s| s.to_str())
            .and_then(depot_kern::Datum::lies)
    }) else {
        eprintln!("Aufruf: depot_dienst --neuro-pilot VON TRAIN_BIS BIS [AUSTAUSCHORDNER]");
        return ExitCode::FAILURE;
    };
    let austauschordner = argumente.next().map(std::path::PathBuf::from);
    if argumente.next().is_some() {
        eprintln!("Zu viele Angaben für --neuro-pilot.");
        return ExitCode::FAILURE;
    }
    let Some(wurzel) = finde_wurzel() else {
        eprintln!("Projektordner für den Neuro2026-Beobachtungslauf nicht gefunden.");
        return ExitCode::FAILURE;
    };
    match depot_dienst::neuro_pilot(
        &wurzel.join("daten"),
        von,
        train_bis,
        bis,
        austauschordner.as_deref(),
    ) {
        Ok(status) => {
            println!("{status}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("Neuro2026-Beobachtungslauf: {e}");
            ExitCode::FAILURE
        }
    }
}

fn neuro_textprobe() -> ExitCode {
    const AUFRUF: &str =
        "Aufruf: depot_dienst --neuro-textprobe VON BIS AUSTAUSCHORDNER [--ki-urteile]";
    let mut args = std::env::args_os().skip(2);
    let termine = [args.next(), args.next()];
    let [Some(von), Some(bis)] = termine.map(|a| {
        a.as_deref()
            .and_then(std::ffi::OsStr::to_str)
            .and_then(depot_kern::Datum::lies)
    }) else {
        eprintln!("{AUFRUF}");
        return ExitCode::FAILURE;
    };
    let Some(ordner) = args.next().map(std::path::PathBuf::from) else {
        eprintln!("{AUFRUF}");
        return ExitCode::FAILURE;
    };
    let probe = match args.next().as_deref() {
        None => depot_dienst::neuro_textprobe,
        Some(a) if a == "--ki-urteile" => depot_dienst::neuro_textprobe_ki,
        _ => {
            eprintln!("{AUFRUF}");
            return ExitCode::FAILURE;
        }
    };
    if args.next().is_some() || !ordner.is_dir() {
        eprintln!("Gib genau einen vorhandenen lokalen Austauschordner an.");
        return ExitCode::FAILURE;
    }
    let Some(wurzel) = finde_wurzel() else {
        eprintln!("Projektordner für die NeuroSchlopf-Textprobe nicht gefunden.");
        return ExitCode::FAILURE;
    };
    match probe(&wurzel.join("daten"), von, bis, &ordner) {
        Ok(status) => {
            println!("{status}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("NeuroSchlopf-Textprobe: {e}");
            ExitCode::FAILURE
        }
    }
}

#[test]
fn neustart_wartet_auch_auf_das_aufraeumen() -> std::io::Result<()> {
    use std::sync::mpsc::channel;
    let (weiter, schritt) = channel();
    let (phase, stand) = channel();
    let bau = thread::spawn(move || {
        for name in ["Bau", "Aufräumen"] {
            if phase.send(name).is_err() || schritt.recv().is_err() {
                return;
            }
        }
    });
    for name in ["Bau", "Aufräumen"] {
        assert_eq!(stand.recv().map_err(std::io::Error::other)?, name);
        assert!(!neustart_moeglich(true, Some(&bau)));
        weiter.send(()).map_err(std::io::Error::other)?;
    }
    let bis = std::time::Instant::now();
    while !bau.is_finished() && bis.elapsed() < Duration::from_secs(5) {
        thread::yield_now();
    }
    assert!(neustart_moeglich(true, Some(&bau)));
    assert!(!neustart_moeglich(false, Some(&bau)));
    assert!(neustart_moeglich(true, None));
    bau.join()
        .map_err(|_| std::io::Error::other("Baufaden abgebrochen"))
}

#[test]
fn tray_beenden_und_schreiben_sind_gegenseitig_gesperrt() -> Result<(), &'static str> {
    let tor = RwLock::new(());
    let aktiv = tor.read().map_err(|_| "Lesesperre")?;
    assert!(tray_ende(&tor, None, || Ok("ENDE".into())).contains("Schreibzugang"));
    drop(aktiv);
    assert_eq!(tray_ende(&tor, None, || Err("Dialog".into())), "Dialog");
    assert_eq!(
        tray_ende(&tor, None, || {
            assert!(tor.try_read().is_err());
            Ok("ENDE".into())
        }),
        "ENDE"
    );
    let (los, warte) = std::sync::mpsc::channel();
    let bau = thread::spawn(move || {
        let _ = warte.recv();
    });
    assert_eq!(
        tray_ende(&tor, Some(&bau), || Ok("ENDE".into())),
        "Der Programmstand wird noch vorbereitet."
    );
    los.send(()).map_err(|_| "Vorbereitung")?;
    bau.join().map_err(|_| "Baufaden")
}

#[test]
fn r05_startmeldung_beachtet_die_ruecksicherung() -> std::io::Result<()> {
    let ort = std::env::temp_dir().join(format!("r05-dienst-{}", std::process::id()));
    std::fs::create_dir(&ort)?;
    let echt = ort.join("daten/echt");
    std::fs::create_dir_all(&echt)?;
    let meldung = || startmeldung(pruefe_ruecksicherung(&ort), (false, "Bereit".into()));
    assert_eq!(meldung(), (false, "Bereit".into()));
    std::fs::write(echt.join("ruecksicherung.halt"), "Probe")?;
    let (warnung, text) = meldung();
    assert!(warnung && text.contains("Echtgeld gesperrt"));
    std::fs::remove_dir_all(ort)
}
