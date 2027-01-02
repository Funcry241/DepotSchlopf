//! `depot_dienst` – der Dienst mit lokaler Weboberflaeche.
//!
//! Er lauscht nur auf 127.0.0.1 (Kodex `NETZ_LOKAL`, Wolfgang 05.11.2026 „Ja, nur 127.0.0.1“),
//! zeigt live, was DepotSchlopf tut, und trennt gemeinsame und kontobezogene Einstellungen. Er
//! startet Arbeiten als eigene Laeufe. Einzige Ausnahme ist die vor Ort bestaetigte Papierfreigabe.
//!
//! Schutz gegen fremde Webseiten: siehe `http`. Jede Anfrage braucht den eigenen Host; jede
//! aendernde Anfrage (POST) die eigene Herkunft und den Zufallswert dieses Dienststarts.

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

pub mod aktualisierung;
mod analyse;
mod anzeige;
mod aufgaben;
pub mod ausschaltplan;
pub mod autostart;
mod belegpruefung;
mod belegurteile;
mod bereichsweb;
mod betriebskopf;
pub mod bewaehrungstor;
mod depotseite;
mod desktopdialog;
mod echtstand;
mod front;
mod gemeinsam;
mod gemini;
mod gespraeche;
mod hello;
pub use hello::erstfreigabe;
pub mod hinweis;
pub mod http;
mod ib_gateway_start;
mod ibkr_abgleich;
mod ibkr_papier;
mod ki_ausblick;
mod ki_einstellungen;
pub mod kostenschutz;
pub mod lernvergleich;
mod lokale_ki;
mod neuro2026;
mod neuroauftraege;
mod neurodaten;
mod neuromodell;
pub use neuromodell::{neuro_pilot, neuro_textprobe, neuro_textprobe_ki};
mod neuroschlopf;
mod otter;
mod papierdialog;
mod papiervergleich;
pub use papierdialog::DialogErgebnis;
pub mod kreislauf;
mod lagezeile;
pub mod programmstand;
pub mod protokoll;
mod prueftag;
mod quellenbelege;
pub mod rueckfall;
mod ruhegarten;
pub mod schluessel;
mod schmuck;
mod sec_kontakt;
pub mod seiten;
mod sicherung;
mod splitverdacht;
mod statuspanel;
mod teilstand;
mod update_angebot;
pub mod verlauf;
pub mod waechter;
pub mod werkbank;
pub mod zeitplan;
mod zeitstrahl_ki;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use depot_kern::{BeraterId, Zeitpunkt};
use depot_lage::betrieb::schluessel_stand;
use depot_lage::{
    Hinterlegt, Umgebung, anbieter, anbieterprotokoll, grenzwerte, ki_halt,
    lagebild_mit_ki_einstellungen, ortszeit, sperrdateien,
};

use crate::http::{Anfrage, antwort, feld, formular, gleich, herkunft_erlaubt, host_erlaubt};
use crate::schluessel::Wer;
use crate::seiten::Seitenbereich;
use crate::werkbank::{Art, Dienst, Lagerechner};
use crate::zeitplan::{Zeitplan, lies_uhrzeit};

/// Was der Dienst ausserhalb des Projektordners anfasst: Schluesselspeicher und Autostart.
/// Im Betrieb `System`, in Tests eine Attrappe.
pub trait Umwelt: Send + Sync {
    fn schluessel(&self, wer: Wer) -> Hinterlegt;
    /// # Errors
    /// Ungueltig oder abgelehnt; die Meldung nennt den Schluessel nie.
    fn schluessel_ablegen(&self, wer: Wer, text: &str) -> Result<(), String>;
    fn autostart(&self, wurzel: &Path) -> autostart::Stand;
    /// Verlangt eine Bestaetigung ausserhalb der lokalen Webseite.
    fn papierfreigabe_bestaetigen(
        &self,
        _angebot: &depot_lage::PapierFreigabeAngebot,
    ) -> Option<Zeitpunkt> {
        None
    }
    /// Verlangt eine Bestätigung am Desktop für die manuelle Aufhebung.
    fn sperre_bestaetigen(&self, _sperre: Sperre) -> Option<Zeitpunkt> {
        None
    }

    /// Bestätigung des angezeigten Haltgrunds für den Papierbereich am Windows-Desktop.
    fn papierhalt_bestaetigen(&self, _grund: &str) -> Option<Zeitpunkt> {
        None
    }

    fn papierdialog_testen(&self) -> DialogErgebnis {
        DialogErgebnis::NichtVerfuegbar
    }

    /// # Errors
    /// Der native Ordnerdialog ist nicht verfügbar oder konnte nicht geöffnet werden.
    fn sicherungsziel_waehlen(&self) -> Result<Option<String>, String> {
        Err("Der Ordnerdialog ist nur unter Windows verfügbar.".into())
    }

    /// # Errors
    /// Der native Dateidialog ist nicht verfügbar.
    fn gatewayprogramm_waehlen(&self) -> Result<Option<String>, String> {
        Err("Der Gateway-Dateidialog benötigt den Windows-Desktop.".into())
    }

    /// # Errors
    /// Die gewählte Anwendung fehlt, ist ungeeignet oder lässt sich nicht starten.
    fn gatewayprogramm_starten(&self, _pfad: &str) -> Result<(), String> {
        Err("Der Gateway-Start benötigt den Windows-Desktop.".into())
    }

    /// Zeigt einen Windows-Hinweis und wartet nicht darauf. Ab Werk: nichts.
    fn hinweis(&self, _titel: &str, _text: &str) {}

    /// # Errors
    /// Ordner oder Pfad ungeeignet, Schreibfehler.
    fn autostart_setzen(&self, wurzel: &Path, an: bool) -> Result<(), String>;
}

/// Die echte Umwelt: Windows-Anmeldeinformationsverwaltung und Autostart-Ordner.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

impl Umwelt for System {
    fn schluessel(&self, wer: Wer) -> Hinterlegt {
        schluessel::status(wer)
    }

    fn schluessel_ablegen(&self, wer: Wer, text: &str) -> Result<(), String> {
        schluessel::ablegen(wer, text)
    }

    fn autostart(&self, wurzel: &Path) -> autostart::Stand {
        autostart::stand(wurzel)
    }

    fn papierfreigabe_bestaetigen(
        &self,
        angebot: &depot_lage::PapierFreigabeAngebot,
    ) -> Option<Zeitpunkt> {
        if papierdialog::bestaetigen(angebot) {
            jetzt()
        } else {
            None
        }
    }

    fn sperre_bestaetigen(&self, sperre: Sperre) -> Option<Zeitpunkt> {
        papierdialog::sperre_bestaetigen(sperre)
            .then(jetzt)
            .flatten()
    }

    fn papierhalt_bestaetigen(&self, grund: &str) -> Option<Zeitpunkt> {
        (papierdialog::zeige(&bereichsweb::dialogtext(grund)) == DialogErgebnis::Ja)
            .then(jetzt)
            .flatten()
    }

    fn papierdialog_testen(&self) -> DialogErgebnis {
        papierdialog::testen()
    }

    #[cfg(windows)]
    fn sicherungsziel_waehlen(&self) -> Result<Option<String>, String> {
        papierdialog::sicherungsziel_waehlen()
    }

    #[cfg(windows)]
    fn gatewayprogramm_waehlen(&self) -> Result<Option<String>, String> {
        ib_gateway_start::windows::waehlen()
    }

    #[cfg(windows)]
    fn gatewayprogramm_starten(&self, pfad: &str) -> Result<(), String> {
        ib_gateway_start::windows::starten(pfad)
    }

    fn hinweis(&self, titel: &str, text: &str) {
        hinweis::zeige(titel, text);
    }

    fn autostart_setzen(&self, wurzel: &Path, an: bool) -> Result<(), String> {
        if an {
            autostart::einrichten(wurzel)
        } else {
            autostart::entfernen(wurzel)
        }
    }
}

/// Das Lagebild fuer den Dienst: dieselbe Rechnung wie `run.cmd lage`, dazu der Stand der
/// Schluessel und Knoepfe, die Auftraege einreihen.
pub fn lagerechner(umwelt: std::sync::Arc<dyn Umwelt>) -> Lagerechner {
    let lesecache = std::sync::Mutex::new(depot_journal::Lesecache::default());
    let vergleich = std::sync::Mutex::new(papiervergleich::Schreiber::default());
    let paare = std::sync::Mutex::new(analyse::beobachtung::schreiber::Schreiber::default());
    Box::new(move |wurzel: &Path, jetzt: Zeitpunkt| {
        let daten = wurzel.join("daten");
        let sperren = sperrdateien(&daten);
        let (anbieter, anbieter_unlesbar) = anbieterprotokoll(&daten);
        let mut cache = lesecache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut bild = depot_lage::mit_lesecache(&daten, &mut cache, |journal, eintraege| {
            let einstellungen = depot_journal::ki_einstellungen::lesen(&daten);
            let mut bild = lagebild_mit_ki_einstellungen(
                &Umgebung {
                    jetzt,
                    journal,
                    kursquelle: umwelt.schluessel(Wer::Kursquelle),
                    kursquelle_us: umwelt.schluessel(Wer::KursquelleUs),
                    berater: [
                        (
                            BeraterId::Dachs,
                            umwelt.schluessel(Wer::Berater(BeraterId::Dachs)),
                        ),
                        (
                            BeraterId::Maus,
                            umwelt.schluessel(Wer::Berater(BeraterId::Maus)),
                        ),
                    ],
                    sperren,
                    anbieter,
                    anbieter_unlesbar,
                    ki_halt: ki_halt(&daten),
                },
                einstellungen.as_ref().copied().map_err(String::as_str),
            );
            if let depot_lage::Zugang::Offen(stand) = journal {
                vergleich
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .aktualisiere(&daten, stand, eintraege.len(), jetzt);
                paare
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .aktualisiere(&daten, stand, eintraege, jetzt);
                bild.wiederanlauf =
                    depot_lage::wiederanlauf::Diagnose::lies(&daten, stand, eintraege);
            }
            bild
        });
        drop(cache);
        bild.gemini_budget = Some(gemini::budget(&daten, heute(jetzt)));
        bild
    })
}

/// Der Projektordner: der erste Ordner ab dem aktuellen, der `kodex/festschreibung.txt` hat.
pub fn finde_wurzel() -> Option<std::path::PathBuf> {
    let start = std::env::current_dir().ok()?;
    start
        .ancestors()
        .find(|d| d.join("kodex").join("festschreibung.txt").is_file())
        .map(Path::to_path_buf)
}

/// Oeffnet die Seite im Standardbrowser (nur unter Windows) und nennt die Adresse.
pub fn oeffne_browser() {
    let adresse = format!("http://127.0.0.1:{}/", http::PORT);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", &adresse])
            .spawn();
    }
    println!("[Dienst] Oberfläche: {adresse}");
}

/// Aktuelle UTC-Zeit des Dienstes.
pub fn jetzt() -> Option<Zeitpunkt> {
    let s = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Zeitpunkt::aus_sekunden(i64::try_from(s).ok()?)
}

fn heute(jetzt: Zeitpunkt) -> Option<depot_kern::Datum> {
    ortszeit(jetzt).map(|(d, ..)| d)
}

const HTML: &str = "text/html; charset=utf-8";

/// Aufruf im einzigen Hintergrundfaden für die optionale lokale Auswertung.
pub fn starte_neuroschlopf(d: &std::sync::Arc<Dienst>) {
    let externes = std::sync::Arc::clone(d);
    std::thread::spawn(move || neuroauftraege::arbeite(&externes));
    let lokal = std::sync::Arc::clone(d);
    std::thread::spawn(move || lokale_ki::arbeite(&lokal));
    neuroschlopf::arbeite(d);
}

fn updatefrist_abgelaufen(geaendert: Option<std::time::SystemTime>) -> bool {
    geaendert
        .and_then(|zeit| zeit.elapsed().ok())
        .is_some_and(|dauer| dauer.as_secs() >= 180)
}

fn update_sperre(d: &Dienst, z: &werkbank::Zustand) -> Option<seiten::UpdateSperre> {
    use seiten::UpdateSperre;

    if !d.update_offen() {
        return None;
    }
    let offen = match rueckfall::offen(&d.wurzel) {
        Ok(Some(offen)) => offen,
        Ok(None) if !d.update_offen() => return None,
        Ok(None) | Err(_) => return Some(UpdateSperre::NichtPruefbar),
    };
    let geaendert = rueckfall::offen_pfad(&d.wurzel)
        .metadata()
        .and_then(|datei| datei.modified())
        .ok();
    if updatefrist_abgelaufen(geaendert) {
        return Some(UpdateSperre::BestaetigungFehlgeschlagen((offen, true)));
    }
    if z.neustart || z.laufend.as_ref().is_some_and(|a| a.art == Art::Update) {
        Some(UpdateSperre::Neustart)
    } else if z.update_meldung.as_ref().is_some_and(|(fehler, _)| *fehler) {
        Some(UpdateSperre::BestaetigungFehlgeschlagen((offen, false)))
    } else if d.version.as_deref() == Some(offen.neu.as_str()) {
        Some(UpdateSperre::Probe)
    } else {
        Some(UpdateSperre::Unbestaetigt)
    }
}

fn mit_live_angaben<T>(
    d: &Dienst,
    jetzt: Zeitpunkt,
    anzeigen: impl FnOnce(&werkbank::Zustand, &seiten::LiveAngaben<'_>) -> T,
) -> T {
    let tag = heute(jetzt);
    let ki = zeitstrahl_ki::Aufrufe::lesen(&d.gespraechscache, &d.wurzel.join("daten"), tag);
    let ausblick = ki_ausblick::Ausblick::lesen(d, tag, ki.gemini_aktiv);
    let abgleich = tag.and_then(|tag| ibkr_abgleich::naechster_termin(d, tag));
    let protokolle = protokoll::vorhandene(&d.wurzel);
    let z = d.sperre();
    let sperre = update_sperre(d, &z);
    anzeigen(
        &z,
        &seiten::LiveAngaben {
            ki: &ki,
            update_sperre: sperre.as_ref(),
            ausblick: Some(&ausblick),
            abgleich,
            protokolle: &protokolle,
        },
    )
}

fn live_inhalt(d: &Dienst, jetzt: Zeitpunkt) -> String {
    live_mit_termin(d, jetzt).0
}

type Abgleichtermin = Option<(depot_kern::Datum, (u8, u8))>;

// Beim Aufbau der Papierseite gilt derselbe Termin für Zeitstrahl und Betriebsleiste.
fn live_mit_termin(d: &Dienst, jetzt: Zeitpunkt) -> (String, Abgleichtermin) {
    let (mut html, termin) = mit_live_angaben(d, jetzt, |z, live| {
        let mut html = seiten::live_mit_ki(&d.token, &d.start, z, jetzt, live);
        if sicherung::ziel(&d.wurzel).is_empty() {
            html.push_str("<p class=\"leise\">Sicherung: aus</p>");
        } else {
            html.push_str(&sicherungsstand(d, z, jetzt));
        }
        (html, live.abgleich)
    });
    html.push_str(&neuroschlopf::live(d));
    html.push_str(&bereichsweb::papierhalt(d, jetzt));
    (html, termin)
}

fn sicherungsstand(d: &Dienst, z: &werkbank::Zustand, jetzt: Zeitpunkt) -> String {
    let laeuft = z.laufend.as_ref().is_some_and(|a| a.art == Art::Sicherung);
    let stand = sicherung::lies(&d.wurzel);
    stand.html(jetzt, laeuft || stand.laeuft(&d.wurzel))
}

fn sicherungsinfo(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let z = d.sperre();
    let wartet = z.warteschlange.iter().any(|a| a.art == Art::Sicherung);
    let laeuft = z.laufend.as_ref().is_some_and(|a| a.art == Art::Sicherung);
    let stand = sicherung::lies(&d.wurzel);
    let laeuft = laeuft || stand.laeuft(&d.wurzel);
    let status = if wartet {
        "<p>Sicherung wartet auf den Start.</p>".into()
    } else {
        stand.html(jetzt, laeuft)
    };
    let start = if wartet || laeuft {
        sicherung::Start::Belegt
    } else if let Some(rest) = werkbank::wartezeit_nach_lauf(&z, Art::Sicherung, jetzt) {
        sicherung::Start::WartenBis(jetzt.sekunden().saturating_add(rest))
    } else {
        sicherung::Start::Bereit
    };
    drop(z);
    let ziel = sicherung::ziel(&d.wurzel);
    sicherung::abschnitt(&ziel, &status, start)
}

fn profilkopf(d: &Dienst) -> seiten::Profilkopf {
    seiten::Profilkopf::neu(
        seiten::Betriebsprofil::Papiergeld,
        ibkr_papier::konto(d).as_deref(),
    )
}

fn update_entscheidung_offen(
    d: &Dienst,
    z: &werkbank::Zustand,
    sperre: Option<&seiten::UpdateSperre>,
) -> bool {
    sperre.is_none()
        && z.update_angebot()
            .is_some_and(|angebot| angebot.passt(d.version.as_deref()) && angebot.abdruck.is_some())
        && matches!(
            d.update_freigabe(z),
            update_angebot::Freigabe::Offen | update_angebot::Freigabe::Wartet
        )
}

fn betriebsleiste(d: &Dienst, jetzt: Zeitpunkt) -> String {
    betriebsleiste_mit_zeitstrahl(d, jetzt, false)
}

fn betriebsleiste_mit_zeitstrahl(
    d: &Dienst,
    jetzt: Zeitpunkt,
    zeitstrahl_sichtbar: bool,
) -> String {
    let termin = heute(jetzt).and_then(|tag| ibkr_abgleich::naechster_termin(d, tag));
    betriebsleiste_mit_termin(d, jetzt, zeitstrahl_sichtbar, termin)
}

fn betriebsleiste_mit_termin(
    d: &Dienst,
    jetzt: Zeitpunkt,
    zeitstrahl_sichtbar: bool,
    abgleich: Abgleichtermin,
) -> String {
    let tag = heute(jetzt);
    let daten = d.wurzel.join("daten");
    let anmeldung = ib_gateway_start::anmeldung(d, jetzt);
    let nachrichten = depot_journal::postausgang::staut_sich(&daten);
    let papierabgleich = ibkr_abgleich::anzeigestand(d);
    let kurssperre = seiten::kurssperre_status(&d.wurzel.join("daten"), tag);
    let z = d.sperre();
    let sperre = update_sperre(d, &z);
    let update_freigabe_offen = update_entscheidung_offen(d, &z, sperre.as_ref());
    seiten::betriebsleiste_mit_kurssperre(
        &d.start,
        &z,
        tag,
        kurssperre.as_deref(),
        sperre.as_ref(),
        update_freigabe_offen,
        &betriebskopf::Kopf::aus(
            anmeldung,
            papierabgleich,
            nachrichten.ok(),
            abgleich,
            jetzt.in_frankfurt().map(|(_, h, m, ..)| (h, m)),
            zeitstrahl_sichtbar,
        ),
    )
}

fn update_leiste(d: &Dienst) -> String {
    let z = d.sperre();
    seiten::update_leiste(
        &d.start,
        &z,
        d.version.as_deref(),
        update_sperre(d, &z).is_some(),
    )
}

fn live_seite(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> Vec<u8> {
    let export = analyse::LINK;
    let (live, termin) = live_mit_termin(d, jetzt);
    let hash = depot_kern::abdruck::sha256_hex(live.as_bytes());
    let inhalt =
        format!("{export}<div data-abdruck=\"{hash}\" data-teil=\"/teil/live\">{live}</div>");
    // Alte Weiterleitungen liefern keinen aktuellen Auftragsstatus.
    let abfrage = if a.abfrage == "m=auftrag" {
        ""
    } else {
        &a.abfrage
    };
    let s = seiten::live_rahmen(
        seiten::meldung(abfrage),
        &inhalt,
        d.version.as_deref(),
        (
            profilkopf(d),
            &betriebsleiste_mit_termin(d, jetzt, true, termin),
            &update_leiste(d),
        ),
        seiten::meldungs_aktion(abfrage),
    );
    antwort(200, HTML, s.as_bytes())
}

fn papierzusatz(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> String {
    let mut html = mindesteinsatz_formular(d);
    html.push_str(&splitverdacht::formular(d));
    html.push_str(&ibkr_papier::einrichtung(
        d,
        &a.abfrage,
        ibkr_papier::gespeichert(d),
        jetzt,
    ));
    html
}

fn gemeinsamer_zusatz(
    d: &Dienst,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    tag: Option<depot_kern::Datum>,
    gemini_stand: depot_lage::SchluesselStand,
) -> String {
    use std::fmt::Write as _;
    let mut html = gemini::einrichtung(d, gemini_stand, tag, &a.abfrage);
    html.push_str(&aufgaben::app_einrichtung(d));
    html.push_str(&d.tentakel.formular(&d.token));
    let _ = write!(
        html,
        r#"<section id="qwen4"><h2>Lokale KI · Modellwahl und Vergleich</h2><div data-teil="/teil/qwen4">{}</div><h3 id="ki-betrieb">Betriebsweise und Lerntextvergleich</h3>{}</section>"#,
        lokale_ki::einrichtung(d),
        lokale_ki::betriebseinstellungen(d)
    );
    html.push_str(&sicherung::formular(
        &d.token,
        &sicherung::ziel(&d.wurzel),
        &sicherungsinfo(d, jetzt),
    ));
    html.push_str(&analyse::massstab::einrichtung(d));
    html
}

fn abgelehnte_updates(d: &Dienst) -> Result<Vec<String>, String> {
    werkbank::lies_falls_da(&rueckfall::abgelehnt_pfad(&d.wurzel)).map(|t| {
        t.unwrap_or_default()
            .lines()
            .map(|z| rueckfall::kurz(z.trim()).to_string())
            .filter(|z| !z.is_empty())
            .collect()
    })
}

fn einrichtungsseite(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    tag: Option<depot_kern::Datum>,
) -> Vec<u8> {
    let papier = a.pfad.starts_with("/papier/");
    // Erst ausserhalb der Sperre nachsehen, was gespeichert ist.
    let datei = werkbank::lies_falls_da(&d.wurzel.join("daten").join("zeitplan.txt"));
    // Die Schlüsselzeilen gehören nur zur gemeinsamen Einrichtung.
    // Auf der Papierseite benötigt der Seitenkopf seinen eigenen Aufgabenstand.
    let (schluessel, zusatz) = if papier {
        (Vec::new(), papierzusatz(d, a, jetzt))
    } else {
        let (protokoll, _) = anbieterprotokoll(&d.wurzel.join("daten"));
        let schluessel = schluessel::ALLE
            .into_iter()
            .map(|w| {
                (
                    w,
                    schluessel_stand(u.schluessel(w), &protokoll, w.protokoll()),
                )
            })
            .collect();
        let gemini_schluessel = u.schluessel(Wer::Gemini);
        let gemini_stand = if gemini_schluessel == Hinterlegt::Unbekannt {
            depot_lage::SchluesselStand::Unbekannt
        } else {
            schluessel_stand(gemini_schluessel, &protokoll, Wer::Gemini.protokoll())
        };
        (
            schluessel,
            gemeinsamer_zusatz(d, a, jetzt, tag, gemini_stand),
        )
    };
    let gespeichert = seiten::Einrichtung {
        schluessel,
        ki_halt: werkbank::lies_falls_da(&kostenschutz::pfad(&d.wurzel)),
        kurse_halt: werkbank::lies_falls_da(&kostenschutz::kurse_pfad(&d.wurzel)),
        papier_freigabe: if papier {
            anzeige::papierangebot(d)
        } else {
            None
        },
        alpha_kontingent: depot_lage::abrufkontingent::stand(&d.wurzel.join("daten"), jetzt).ok(),
        zeitplan_gespeichert: None,
        ki_einstellungen: if papier {
            ki_einstellungen::einrichtung(d, tag)
        } else {
            String::new()
        },
        pflanzen: ruhegarten::formular(d),
        quellenbelege: if papier {
            String::new()
        } else {
            quellenbelege::anzeige(d, jetzt)
        },
        sec_kontakt: sec_kontakt::formular(d, &a.abfrage),
        entwurf: formular(a.abfrage.as_bytes())
            .map(|f| seiten::Entwurf::aus_formular(&f))
            .unwrap_or_default(),
        autostart: u.autostart(&d.wurzel),
        ibkr_einstiegslink: if papier {
            ibkr_papier::einstiegslink(d)
        } else {
            String::new()
        },
        wurzel: d.wurzel.display().to_string(),
        grenzen: grenzwerte(),
        abgelehnt: abgelehnte_updates(d),
    };
    let aufgaben = (!papier).then(|| aufgaben::uebersicht(d, u, jetzt));
    let installation = aufgaben.as_ref().and_then(|_| d.installation());
    let zustand = d.sperre();
    let gespeichert = seiten::Einrichtung {
        zeitplan_gespeichert: match datei {
            Ok(Some(t)) => Some(t == zustand.zeitplan.als_text()),
            Ok(None) => None,
            Err(_) => Some(false),
        },
        ..gespeichert
    };
    let inhalt = if let Some(aufgaben) = aufgaben {
        let sperre = update_sperre(d, &zustand);
        let update = seiten::UpdateAnzeige {
            installation,
            sperre: sperre.as_ref(),
            version: d.version.as_deref(),
            jetzt: Some(jetzt),
            freigabe: d.update_freigabe(&zustand),
        };
        seiten::gemeinsame_einrichtung(
            &d.token,
            &d.start,
            &zustand,
            &gespeichert,
            &zusatz,
            update,
            &aufgaben,
        )
    } else {
        seiten::einrichtung(&d.token, &d.start, &zustand, tag, &gespeichert, &zusatz)
    };
    drop(zustand);
    antwort(
        200,
        HTML,
        einrichtungsrahmen(d, a, jetzt, papier, &inhalt).as_bytes(),
    )
}

fn einrichtungsrahmen(
    d: &Dienst,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    papier: bool,
    inhalt: &str,
) -> String {
    let meldung = gemini::seiten_meldung(&a.abfrage);
    let hilfe = seiten::meldungs_aktion(&a.abfrage);
    if papier {
        seiten::rahmen(
            "/papier/einrichtung",
            None,
            meldung,
            inhalt,
            d.version.as_deref(),
            (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
            hilfe,
        )
    } else {
        seiten::gemeinsamer_rahmen(
            "/einrichtung",
            meldung,
            inhalt,
            d.version.as_deref(),
            &update_leiste(d),
            hilfe,
        )
    }
}

fn depot_seite(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt, teil: bool) -> Vec<u8> {
    use depot_lage::depotverlauf::Zeitraum;
    let abfrage = formular(a.abfrage.as_bytes()).unwrap_or_default();
    let zeitraum = Zeitraum::aus_abfrage(feld(&abfrage, "zeitraum").unwrap_or_default());
    let version = d.depot_version();
    if teil
        && (version.is_none() || feld(&abfrage, "stand").and_then(|s| s.parse().ok()) == version)
    {
        return antwort(200, HTML, b"");
    }
    let (mut inhalt, lesbar) = depotseite::inhalt(d, jetzt, zeitraum);
    if let Some(version) = version.filter(|v| lesbar && d.depot_version() == Some(*v)) {
        use std::fmt::Write as _;
        let _ = write!(
            inhalt,
            "<span hidden data-depot-stand=\"{version}\"></span>"
        );
    } else if teil {
        return antwort(200, HTML, b"");
    }
    if teil {
        return antwort(200, HTML, inhalt.as_bytes());
    }
    let url = format!("/teil/depot?zeitraum={}", zeitraum.als_abfrage());
    let inhalt = format!(
        "<div data-teil=\"/teil/ibkr-depot\">{}</div><div data-teil=\"{url}\">{inhalt}</div>",
        ibkr_papier::depot(d, jetzt),
    );
    let html = seiten::rahmen(
        "/depot",
        None,
        None,
        &inhalt,
        d.version.as_deref(),
        (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
        seiten::meldungs_aktion(&a.abfrage),
    );
    antwort(200, HTML, html.as_bytes())
}

fn hal_antwort() -> Vec<u8> {
    antwort(
        200,
        "application/json; charset=utf-8",
        seiten::HAL_SAETZE.as_bytes(),
    )
}

fn get(d: &Dienst, u: &dyn Umwelt, a: &Anfrage, jetzt: Zeitpunkt, pfad: &str) -> Vec<u8> {
    let tag = heute(jetzt);
    match pfad {
        "/" => live_seite(d, a, jetzt),
        "/depot" | "/teil/depot" => depot_seite(d, a, jetzt, pfad == "/teil/depot"),
        "/gespraeche" => gespraechsseite(d, a, jetzt),
        "/neuroschlopf/belegpruefung" => belegpruefung::get(d, jetzt, &a.abfrage),
        "/neuroschlopf" => {
            let ki =
                zeitstrahl_ki::Aufrufe::lesen(&d.gespraechscache, &d.wurzel.join("daten"), tag);
            neuroschlopf::seite(d, &ki, jetzt, &a.abfrage)
        }
        "/neuroschlopf/lernlauf" => neuro2026::seite(d, jetzt),
        "/neuroschlopf/lernlauf.json" => neuro2026::daten(),
        "/gespraeche/rohtext" => gespraechsrohtext(d, a),
        "/export" => seiten::fehler(405, "Verwende das Analyse-Exportformular."),
        "/teil/verbindung" | "/teil/status" => verbindungsstatus(d, tag),
        "/teil/sicherung" => antwort(200, HTML, sicherungsinfo(d, jetzt).as_bytes()),
        "/teil/ibkr-abgleich" => antwort(200, HTML, ibkr_abgleich::status(d, jetzt).as_bytes()),
        "/teil/ibkr-depot" => antwort(200, HTML, ibkr_papier::depot(d, jetzt).as_bytes()),
        "/teil/ibkr-einstiegslink" => antwort(200, HTML, ibkr_papier::einstiegslink(d).as_bytes()),
        "/teil/ibkr-papier" => antwort(200, HTML, ibkr_papier::status(d).as_bytes()),
        "/teil/ibkr-kursprobe" => antwort(200, HTML, ibkr_papier::kursprobe_status(d).as_bytes()),
        "/teil/papierpruefungen" => {
            antwort(200, HTML, ibkr_papier::pruefungen(d, jetzt).as_bytes())
        }
        "/teil/papierdiagnose" => antwort(
            200,
            HTML,
            seiten::papierdiagnose_teil(&d.token, &d.sperre()).as_bytes(),
        ),
        "/teil/live" => antwort(200, HTML, live_inhalt(d, jetzt).as_bytes()),
        "/teil/qwen4" => antwort(200, HTML, lokale_ki::einrichtung(d).as_bytes()),
        "/teil/neuroschlopf-lokal" => antwort(200, HTML, lokale_ki::inhalt(d, jetzt).as_bytes()),
        "/teil/neuroschlopf-aktivitaet" => {
            antwort(200, HTML, neuroschlopf::aktivitaetsfragment(d).as_bytes())
        }
        // Bereits offene Seiten räumen den früheren Abschnitt beim nächsten Abruf aus.
        "/teil/erste-schritte" => antwort(200, HTML, seiten::marke(&d.start).as_bytes()),
        "/teil/journal" => antwort(
            200,
            HTML,
            seiten::journal_teil(&d.token, &d.start, &d.sperre()).as_bytes(),
        ),
        "/teil/quellen" => antwort(
            200,
            HTML,
            seiten::quellen_teil(
                &d.token,
                &d.start,
                &d.sperre(),
                depot_lage::abrufkontingent::stand(&d.wurzel.join("daten"), jetzt).ok(),
                tag,
            )
            .as_bytes(),
        ),
        "/teil/kopf" => antwort(
            200,
            HTML,
            betriebsleiste_mit_zeitstrahl(d, jetzt, a.abfrage == "ansicht=live").as_bytes(),
        ),
        "/teil/update-hinweis" => antwort(200, HTML, update_leiste(d).as_bytes()),
        "/teil/update" => {
            let installation = d.installation();
            let z = d.sperre();
            let sperre = update_sperre(d, &z);
            let update = seiten::UpdateAnzeige {
                installation,
                sperre: sperre.as_ref(),
                version: d.version.as_deref(),
                jetzt: Some(jetzt),
                freigabe: d.update_freigabe(&z),
            };
            antwort(
                200,
                HTML,
                seiten::update_aktionen(&d.token, &d.start, &z, update).as_bytes(),
            )
        }
        "/desktop-dialog" | "/teil/desktop-dialog" => {
            desktopdialog_seite(d, a, jetzt, pfad == "/desktop-dialog")
        }
        "/bestaetigen" => auftrag_bestaetigen(d, a, jetzt),
        "/protokoll" | "/protokoll.txt" => protokoll_lesen(d, a, jetzt, pfad == "/protokoll.txt"),
        "/einrichtung" => einrichtungsseite(d, u, a, jetzt, tag),
        "/ruhegarten.webp" => ruhegarten::atlas_antwort(),
        "/hal.json" => hal_antwort(),
        "/app.js" => {
            // Rust-Quelltext normalisierte im früheren Literal CRLF bereits beim Einlesen.
            // Der ausgelieferte Text bleibt auch aus einem Windows-Checkout bytegleich.
            let skript = seiten::APP_JS;
            if skript.as_bytes().contains(&b'\r') {
                antwort(
                    200,
                    "text/javascript; charset=utf-8",
                    skript.replace("\r\n", "\n").as_bytes(),
                )
            } else {
                antwort(200, "text/javascript; charset=utf-8", skript.as_bytes())
            }
        }
        _ => Seitenbereich::aus_pfad(&a.pfad).fehler(404, "Nicht gefunden"),
    }
}

/// Räumt alte lokale Gesprächsprotokolle beim Start des Dienstes auf.
pub fn gespraeche_beim_start(wurzel: &std::path::Path) {
    gespraeche::beim_start(wurzel);
}

fn gespraechsseite(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> Vec<u8> {
    let heute = heute(jetzt);
    let abfrage = formular(a.abfrage.as_bytes()).unwrap_or_default();
    let mut inhalt = String::from(analyse::LINK);
    inhalt.push_str(&gespraeche::inhalt(
        d,
        heute,
        feld(&abfrage, "tag").unwrap_or_default(),
        feld(&abfrage, "wer").unwrap_or_default(),
        feld(&abfrage, "lauf").unwrap_or_default(),
    ));
    let seite = seiten::rahmen(
        "/gespraeche",
        None,
        None,
        &inhalt,
        d.version.as_deref(),
        (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
        ("", ""),
    );
    antwort(200, HTML, seite.as_bytes())
}

fn gespraechsrohtext(d: &Dienst, a: &Anfrage) -> Vec<u8> {
    let abfrage = formular(a.abfrage.as_bytes()).unwrap_or_default();
    let nr = feld(&abfrage, "nr").and_then(|nr| nr.parse().ok());
    let art = feld(&abfrage, "art").unwrap_or_default();
    match nr.and_then(|nr| gespraeche::rohtext(&d.wurzel.join("daten"), nr, art)) {
        Some(bytes) => antwort(200, "text/plain; charset=utf-8", &bytes),
        None => seiten::fehler(404, "Der belegte Rohtext ist nicht verfügbar."),
    }
}

/// Der bereits vor diesen Korrekturen vorhandene Statuspfad bleibt der Herzschlag.
fn verbindungsstatus(d: &Dienst, tag: Option<depot_kern::Datum>) -> Vec<u8> {
    let bereit = !d.update_offen();
    let zustand = d.sperre();
    let update_laueft = zustand.auftrag_stand(Art::Update).is_some() || zustand.neustart;
    let text = format!(
        "{}<span hidden data-bereit=\"{}\" data-update-laeuft=\"{}\"></span>",
        seiten::status(&d.token, &d.start, &zustand, tag),
        if bereit { "ja" } else { "nein" },
        if update_laueft { "ja" } else { "nein" },
    );
    antwort(200, HTML, text.as_bytes())
}

fn protokoll_lesen(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt, rohtext: bool) -> Vec<u8> {
    let formular = formular(a.abfrage.as_bytes()).unwrap_or_default();
    let Some(kennung) = feld(&formular, "lauf").filter(|k| protokoll::gueltige_kennung(k)) else {
        return seiten::fehler(400, "Wähle ein Protokoll unter Papiergeld aus.");
    };
    match protokoll::lesen(&d.wurzel, kennung) {
        Ok(text) => {
            let text = d.protokoll_datei_bereinigen(&text);
            if rohtext {
                return antwort(200, "text/plain; charset=utf-8", text.as_bytes());
            }
            let inhalt = format!(
                "{}{}",
                seiten::marke(&d.start),
                seiten::protokoll_seite(kennung, &text)
            );
            let html = seiten::rahmen(
                "/",
                None,
                None,
                &inhalt,
                d.version.as_deref(),
                (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
                seiten::meldungs_aktion(&a.abfrage),
            );
            antwort(200, HTML, html.as_bytes())
        }
        Err(_) => seiten::fehler(
            404,
            "Dieses Protokoll ist nicht verfügbar. Ältere Läufe oder Läufe vor Einführung der Protokolldateien haben keine vollständige Datei. Unter Papiergeld steht der noch bekannte Verlauf.",
        ),
    }
}

fn zeitplan_aus_formular(f: &[(String, String)]) -> Option<Zeitplan> {
    let haken = |n: &str| match feld(f, n) {
        None => Some(false),
        Some("ja") => Some(true),
        Some(_) => None,
    };
    Some(Zeitplan {
        an: false,
        termine: lies_uhrzeit(feld(f, "termine")?)?,
        kurse: lies_uhrzeit(feld(f, "kurse")?)?,
        papier_danach: haken("papier_danach")?,
        nachrichten_an: haken("nachrichten_an")?,
        vorbereitung: match (haken("vorbereitung_an")?, feld(f, "vorbereitung_art")) {
            (false, None | Some("lokal" | "extern")) => zeitplan::VorbereitungsPlan::Aus,
            (true, Some("lokal")) => zeitplan::VorbereitungsPlan::Lokal,
            (true, Some("extern")) => zeitplan::VorbereitungsPlan::An,
            _ => return None,
        },
        hinweis: zeitplan::HinweisPlan::aus_bool(haken("hinweis_an")?),
    })
}

fn desktopdialog_seite(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt, ganze_seite: bool) -> Vec<u8> {
    let id = a
        .abfrage
        .strip_prefix("id=")
        .filter(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        .unwrap_or_default();
    let inhalt = desktopdialog::inhalt(d, id);
    let seite = if ganze_seite {
        seiten::rahmen(
            "/einrichtung",
            None,
            None,
            &format!(
                "<section><h2>Windows-Dialog</h2><div data-teil=\"/teil/desktop-dialog?id={id}\">{inhalt}</div></section>"
            ),
            d.version.as_deref(),
            (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
            ("", ""),
        )
    } else {
        inhalt
    };
    antwort(200, HTML, seite.as_bytes())
}

fn ist_formular(a: &Anfrage) -> bool {
    a.kopf("content-type")
        .and_then(|typ| typ.split(';').next())
        .is_some_and(|t| {
            t.trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
}

fn geprueftes_formular(
    d: &Dienst,
    a: &Anfrage,
) -> Result<Vec<(String, String)>, (u16, &'static str)> {
    if !herkunft_erlaubt(a.kopf("origin")) {
        return Err((403, "Abgelehnt: fremde Herkunft"));
    }
    if !ist_formular(a) {
        return Err((400, "Abgelehnt: nur Formulare"));
    }
    let f = formular(&a.rumpf).ok_or((400, "Abgelehnt: Formular unlesbar"))?;
    if !feld(&f, "t").is_some_and(|token| gleich(token, &d.token)) {
        return Err((
            403,
            "Diese Seite ist veraltet. Öffne die Übersicht oder die Einrichtung erneut und wiederhole die Aktion.",
        ));
    }
    Ok(f)
}

fn post(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    hintergrund: Option<desktopdialog::Umgebung<'_>>,
    pfad: &str,
) -> Vec<u8> {
    let f = match geprueftes_formular(d, a) {
        Ok(f) => f,
        Err((status, grund)) => return Seitenbereich::aus_pfad(&a.pfad).fehler(status, grund),
    };
    if pfad == "/halt-aufheben" && a.pfad != "/papier/halt-aufheben" {
        return seiten::fehler(404, "Öffne den Papierbereich, um einen Halt aufzuheben.");
    }
    if matches!(pfad, "/ib-gateway/waehlen" | "/ib-gateway/starten") && f.len() != 1 {
        return seiten::fehler(400, "Wähle das Programm am Windows-Desktop.");
    }
    if let Some(antwort) = desktopdialog::post(d, u, hintergrund, pfad, &f, jetzt) {
        return antwort;
    }
    match pfad {
        "/halt" | "/not-halt" => bereichsweb::papier_anhalten(d, &a.pfad),
        "/aufgaben/ntfy-app" => aufgaben::app_bestaetigen(d, jetzt),
        "/ausfuehren" => auftrag_einreihen(d, &f, jetzt),
        "/update-freigabe" => update_freigabe_starten(d, &f),
        "/export" => analyse::exportieren(d, u, jetzt, &f),
        "/gemini" => gemini::speichern(d, &f),
        "/pflanzenbewuchs" => ruhegarten::speichern(d, &f),
        "/sec-kontakt" => sec_kontakt::speichern(d, &f),
        "/modelltest" if a.pfad == "/papier/modelltest" => {
            ki_einstellungen::modelltest_starten(d, &f, jetzt)
        }
        "/ki-einstellungen" => ki_einstellungen::speichern(d, &f),
        "/ibkr-abgleich" => ibkr_abgleich::speichern(d, &f, jetzt),
        "/ibkr-papierjournal-neustart" => ibkr_abgleich::neustart_bestaetigen(d, &f),
        "/ibkr-papier-geldbewegung" => ibkr_abgleich::geldbewegung_bestaetigen(d, &f, jetzt),
        "/ib-gateway/fenster" if f.len() == 2 => {
            ib_gateway_start::fenster(d, feld(&f, "bereich"), jetzt)
        }
        "/ib-gateway/starten" => ib_gateway_start::starten(d, u, jetzt),
        "/ibkr-papier" => ibkr_papier::speichern(
            d,
            feld(&f, "konto").unwrap_or_default(),
            feld(&f, "ziel") == Some("aufgaben"),
        ),
        "/ibkr-papier/kontobestaetigung" => ibkr_papier::kontobestaetigung_speichern(d, &f, jetzt),
        "/neuroschlopf" => neuroschlopf::speichern(d, &f),
        "/neuroschlopf/belegpruefung" => belegpruefung::speichern(d, &f, jetzt),
        "/schluessel" => schluessel_speichern(d, u, &f, jetzt),
        "/zeitplan" => zeitplan_aendern(d, &f),
        "/mindesteinsatz" => {
            let Some(bp) = feld(&f, "bp")
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|bp| *bp <= 10_000)
            else {
                return seiten::fehler(400, "Mindesteinsatz: 0 bis 10000 Basispunkte eingeben.");
            };
            let _zustand = d.sperre();
            match werkbank::schreibe_ganz(
                &d.wurzel.join("daten/mindesteinsatz.txt"),
                &format!("{bp}\n"),
            ) {
                Ok(()) => http::umleitung("/papier/einrichtung#mindesteinsatz"),
                Err(_) => seiten::fehler(409, "Mindesteinsatz konnte nicht gespeichert werden."),
            }
        }
        "/sicherung-ziel" => sicherung_einstellen(d, &f, jetzt),
        "/splitverdacht" => splitverdacht::aktion(d, &f, jetzt),
        "/autostart" => {
            let an = match feld(&f, "an") {
                Some("an") => true,
                Some("aus") => false,
                _ => return seiten::gemeinsamer_fehler(400, "Abgelehnt: an oder aus erwartet"),
            };
            if !an && feld(&f, "geprueft") != Some("ja") {
                return http::umleitung("/einrichtung?m=autostart_bestaetigen#autostart");
            }
            let _z = d.sperre();
            match u.autostart_setzen(&d.wurzel, an) {
                Ok(()) if an => http::umleitung("/einrichtung?m=autostart_an#autostart"),
                Ok(()) => http::umleitung("/einrichtung?m=autostart_aus#autostart"),
                Err(_) => http::umleitung("/einrichtung?m=autostart_fehler#autostart"),
            }
        }
        _ => Seitenbereich::aus_pfad(&a.pfad).fehler(404, "Nicht gefunden"),
    }
}

fn auftrag_bestaetigen(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> Vec<u8> {
    let f = formular(a.abfrage.as_bytes()).unwrap_or_default();
    let (art, sha, ziel) = match feld(&f, "art").and_then(Art::aus_kurz) {
        Some(Art::Papier) => (Art::Papier, None, "/papier/"),
        Some(Art::Simulation) => {
            if d.sperre().simulation_belegt() {
                return http::umleitung("/neuroschlopf?m=simulation_belegt#ki-simulation");
            }
            (Art::Simulation, None, "/papier/")
        }
        Some(Art::Vorbereiten) => {
            if d.update_offen() {
                return http::umleitung("/papier/?m=vorbereitung_update#vorbereitung");
            }
            if let Err(m) = d.sperre().vorbereitung_pruefen(jetzt) {
                return http::umleitung(&format!("/papier/?m={m}#vorbereitung"));
            }
            (Art::Vorbereiten, None, "/papier/")
        }
        Some(Art::Update) => {
            let z = d.sperre();
            let Some(angebot) = z.update_angebot().filter(|angebot| {
                angebot.passt(d.version.as_deref()) && feld(&f, "sha") == Some(angebot.neu.as_str())
            }) else {
                return http::umleitung("/einrichtung?m=update_suche#update");
            };
            if z.update_wartet_auf_ruhe() {
                return http::umleitung("/einrichtung?m=update_belegt#update");
            }
            if d.update_freigabe(&z) != update_angebot::Freigabe::Erteilt {
                return http::umleitung("/einrichtung?m=update_freigabe_fehlt#update");
            }
            (Art::Update, Some(angebot.neu.clone()), "/einrichtung")
        }
        _ => return seiten::fehler(404, "Diese Aktion gibt es nicht."),
    };
    let simulationskosten = (art == Art::Simulation).then(|| d.simulationsangebot(jetzt));
    let inhalt = format!(
        "{}{}",
        seiten::marke(&d.start),
        seiten::auftrag_bestaetigen(
            &d.token,
            art,
            sha.as_deref(),
            simulationskosten.as_ref().map_or(Err(""), |kosten| {
                kosten.as_ref().copied().map_err(String::as_str)
            }),
        )
    );
    let hilfe = seiten::meldungs_aktion(&a.abfrage);
    let seite = if art == Art::Update {
        seiten::gemeinsamer_rahmen(
            ziel,
            None,
            &inhalt,
            d.version.as_deref(),
            &update_leiste(d),
            hilfe,
        )
    } else {
        seiten::rahmen(
            ziel,
            None,
            None,
            &inhalt,
            d.version.as_deref(),
            (profilkopf(d), &betriebsleiste(d, jetzt), &update_leiste(d)),
            hilfe,
        )
    };
    antwort(200, HTML, seite.as_bytes())
}

fn mindesteinsatz_formular(d: &Dienst) -> String {
    let mindesteinsatz = depot_lage::papier_mindesteinsatz(&d.wurzel.join("daten"))
        .map(|bp| format!("{bp}"))
        .unwrap_or_default();
    format!(
        r#"<section id="mindesteinsatz"><h2>Papier-Mindesteinsatz</h2>
          <form method="post" action="/mindesteinsatz" data-aenderungen><input type="hidden" name="t" value="{}">
          <label>Mindesteinsatz in Basispunkten <input type="number" name="bp" min="0" max="10000" value="{mindesteinsatz}" required></label>
          <button type="submit" data-speichern-hervorheben>Speichern</button></form><p>3.000 bp entsprechen 30 %. Darunter ist eine Begründung erforderlich.</p></section>"#,
        depot_lage::html::maskiere(&d.token)
    )
}

fn sicherung_einstellen(d: &Dienst, f: &[(String, String)], jetzt: Zeitpunkt) -> Vec<u8> {
    let aktion = feld(f, "aktion").unwrap_or("speichern");
    let (ziel, ort) = match aktion {
        "speichern" | "starten" => {
            let Some(ziel) = feld(f, "ziel") else {
                return seiten::gemeinsamer_fehler(400, "Sicherungsziel fehlt");
            };
            let ort = match (aktion, ziel.trim().is_empty()) {
                ("starten", _) => "/einrichtung#sicherung",
                (_, true) => "/einrichtung?m=sicherung_aus#sicherung",
                _ => "/einrichtung?m=sicherung_ziel#sicherung",
            };
            (ziel.to_owned(), ort)
        }
        _ => return seiten::gemeinsamer_fehler(400, "Unbekannte Sicherungsaktion"),
    };
    match d.sicherung_einstellen(&ziel, aktion == "starten", jetzt, None) {
        Ok(()) => http::umleitung(ort),
        Err((code, fehler)) => seiten::gemeinsamer_fehler(code, &fehler),
    }
}

fn vorbereitung_starten(d: &Dienst, jetzt: Zeitpunkt) -> Vec<u8> {
    let m = match d.von_hand(Art::Vorbereiten, jetzt) {
        Ok(()) => return http::umleitung("/papier/#taetigkeit"),
        Err(m) if m.starts_with("vorbereitung_") => m,
        Err(_) => "auftrag_belegt",
    };
    http::umleitung(&format!("/papier/?m={m}#vorbereitung"))
}

fn auftrag_einreihen(d: &Dienst, f: &[(String, String)], jetzt: Zeitpunkt) -> Vec<u8> {
    let Some(art) = feld(f, "art").and_then(Art::aus_kurz) else {
        return seiten::fehler(400, "Diese Aktion gibt es nicht.");
    };
    let bestaetigt = feld(f, "geprueft") == Some("ja");
    let ort = match art {
        Art::Vorbereiten if d.update_offen() => "/papier/?m=vorbereitung_update",
        Art::Vorbereiten if !bestaetigt => "/papier/?m=vorbereitung_bestaetigen",
        Art::Vorbereiten => return vorbereitung_starten(d, jetzt),
        Art::Simulation => {
            let m = if bestaetigt {
                let betrag = feld(f, "simulationskosten").and_then(|s| s.parse().ok());
                match d.simulation_von_hand(jetzt, betrag) {
                    Ok(()) => return http::umleitung("/papier/#taetigkeit"),
                    Err(grund) if grund == "simulation_belegt" => "simulation_belegt",
                    Err(grund) if grund == "gerade erst erledigt" => "auftrag_belegt",
                    Err(grund) => return seiten::fehler(409, &grund),
                }
            } else {
                "simulation_bestaetigen"
            };
            return http::umleitung(&format!("/neuroschlopf?m={m}#ki-simulation"));
        }
        Art::Papier if !bestaetigt => "/papier/?m=papier_bestaetigen",
        Art::Papierdiagnose => {
            if let Err(e) = std::fs::create_dir_all(d.wurzel.join("daten")) {
                return seiten::fehler(500, &format!("Dienstprotokoll nicht möglich: {e}"));
            }
            if d.von_hand(art, jetzt).is_ok() {
                "/papier/einrichtung#papierdiagnose"
            } else {
                "/papier/einrichtung?m=auftrag_belegt#papierdiagnose"
            }
        }
        Art::Update if !bestaetigt => "/einrichtung?m=update_bestaetigen#update",
        Art::Update => {
            let sha = feld(f, "sha").unwrap_or_default();
            let meldung = match d.update_von_hand(sha) {
                Ok(nr) => format!("update_nr={nr}&m=update"),
                Err(grund) => format!("m={grund}"),
            };
            return http::umleitung(&format!("/einrichtung?{meldung}#update"));
        }
        Art::Sicherung => {
            if d.von_hand(art, jetzt).is_ok() {
                "/einrichtung?m=auftrag#sicherung"
            } else {
                "/einrichtung?m=auftrag_belegt#sicherung"
            }
        }
        Art::UpdatePruefen => match (d.von_hand(art, jetzt).is_ok(), feld(f, "antwort")) {
            (true, Some("kurz")) => return http::text(200, "eingereiht"),
            (false, Some("kurz")) => return http::text(409, "belegt"),
            (true, _) => "/einrichtung?m=updatesuche_eingereiht#update",
            (false, _) => "/einrichtung?m=updatesuche_belegt#update",
        },
        Art::IbkrPapier => return ibkr_papier::testen(d),
        Art::IbkrEchthandel | Art::IbkrEchtWiederanlauf | Art::IbkrPapierproben => {
            return seiten::fehler(400, "Nur im internen Zeitplan.");
        }
        Art::IbkrEchtKontoart | Art::IbkrEchtAbgleich => {
            return bereichsweb::echt_pruefen(d, f, jetzt, art);
        }
        Art::IbkrHistorienprobe => return ibkr_papier::historie::starten(d, jetzt, f.len()),
        Art::IbkrKursprobe if f.len() == 2 => return ibkr_papier::kursprobe_starten(d),
        Art::IbkrKursprobe => return seiten::fehler(400, "Die Kursprobe erwartet keine Eingaben."),
        Art::IbkrNeustartVorschau if d.update_offen() || d.von_hand(art, jetzt).is_err() => {
            "/papier/einrichtung?ibkrabgleich=belegt#papierabgleich-hilfe"
        }
        Art::IbkrNeustartVorschau => "/papier/einrichtung#papierabgleich-hilfe",
        Art::IbkrNeustart => return seiten::fehler(400, "Bestätige zuerst den Startbestand."),
        Art::IbkrGeldbewegung => {
            return seiten::fehler(400, "Trage zuerst den IBKR-Beleg der Geldbewegung ein.");
        }
        Art::IbkrJournal | Art::IbkrAbgleich => return ibkr_abgleich::starten(d, art, jetzt),
        Art::Einrichten if feld(f, "ziel") == Some("aufgaben") => {
            if d.von_hand(art, jetzt).is_ok() {
                "/aufgaben?m=auftrag"
            } else {
                "/aufgaben?m=auftrag_belegt"
            }
        }
        Art::Einrichten if feld(f, "ziel") == Some("einrichtung") => {
            if d.von_hand(art, jetzt).is_ok() {
                "/papier/einrichtung?m=auftrag#journal"
            } else {
                "/papier/einrichtung?m=auftrag_belegt#journal"
            }
        }
        _ => {
            if d.von_hand(art, jetzt).is_ok() {
                "/papier/#taetigkeit"
            } else {
                "/papier/?m=auftrag_belegt"
            }
        }
    };
    http::umleitung(ort)
}

fn schluessel_speichern(
    d: &Dienst,
    u: &dyn Umwelt,
    f: &[(String, String)],
    jetzt: Zeitpunkt,
) -> Vec<u8> {
    let (Some(wer), Some(wert)) = (feld(f, "wer").and_then(Wer::aus_kurz), feld(f, "wert")) else {
        return seiten::gemeinsamer_fehler(
            400,
            "Schlüssel unbekannt. Wähle den Anbieter erneut in der Einrichtung.",
        );
    };
    let (seite, ziel) = if feld(f, "ziel") == Some("aufgaben") {
        ("/aufgaben", "")
    } else if wer == Wer::Gemini {
        ("/einrichtung", "&wer=gemini#zusatz")
    } else {
        ("/einrichtung", "#schluessel")
    };
    if wer.pruefe(wert).is_err() {
        return http::umleitung(&format!("{seite}?m=schluessel_ungueltig{ziel}"));
    }
    if u.schluessel_ablegen(wer, wert).is_err() {
        return http::umleitung(&format!("{seite}?m=schluessel_fehler{ziel}"));
    }
    d.protokoll_schluessel_merken(wert.trim());
    if wer == Wer::Gemini && u.schluessel(wer) != Hinterlegt::Ja {
        return http::umleitung(&format!("{seite}?m=schluessel_fehler{ziel}"));
    }
    // Der neue Schlüssel ist hinterlegt, bis ein Aufruf ihn bestätigt.
    let neu = anbieter::Eintrag::neu(jetzt, wer.protokoll(), anbieter::Ergebnis::Neu, None);
    let datei = d.wurzel.join("daten").join(anbieter::DATEI);
    let meldung = if anbieter::anhaengen(&datei, &neu).is_ok() {
        "schluessel"
    } else {
        "schluessel_protokoll"
    };
    d.sperre().lage_veraltet = true;
    http::umleitung(&format!("{seite}?m={meldung}{ziel}"))
}

fn update_freigabe_starten(d: &Dienst, f: &[(String, String)]) -> Vec<u8> {
    let sha = feld(f, "sha").unwrap_or_default();
    let abdruck = feld(f, "abdruck").unwrap_or_default();
    let meldung = d
        .update_dialog_starten(sha, abdruck)
        .err()
        .unwrap_or("update_dialog");
    http::umleitung(&format!("/einrichtung?m={meldung}#update"))
}

fn zeitplan_aendern(d: &Dienst, f: &[(String, String)]) -> Vec<u8> {
    // Auch die Aktion und die Haken müssen eindeutig sein. Bei Widerspruch
    // keinen Entwurf mit einer willkürlich ausgewählten Auswertung anbieten.
    let mut namen = std::collections::BTreeSet::new();
    if f.iter().any(|(name, _)| !namen.insert(name)) {
        return http::umleitung("/papier/einrichtung?m=zeitplan_ungueltig#zeitplan");
    }
    let (meldung, entwurf, ergebnis) = match feld(f, "aktion") {
        Some(aktion @ ("speichern" | "speichern_an")) => {
            let entwurf = seiten::Entwurf::aus_formular(f).als_abfrage();
            if feld(f, "vorbereitung_an") == Some("ja") && feld(f, "nachrichten_an").is_none() {
                return http::umleitung(&format!(
                    "/papier/einrichtung?m=vorbereitung_quellen{entwurf}#zeitplan"
                ));
            }
            let Some(plan) = zeitplan_aus_formular(f) else {
                return http::umleitung(&format!(
                    "/papier/einrichtung?m=zeitplan_ungueltig{entwurf}#zeitplan"
                ));
            };
            if !zeitplan::morgenplan(&plan) {
                return http::umleitung(&format!(
                    "/papier/einrichtung?m=zeitplan_kursfenster{entwurf}#zeitplan"
                ));
            }
            (
                if aktion == "speichern_an" {
                    "zeitplan_gespeichert_an"
                } else {
                    "zeitplan"
                },
                entwurf,
                d.aendere_zeitplan(|alt| {
                    if feld(f, "planstand").is_some_and(|gesehen| gesehen != alt.abdruck()) {
                        return Err(werkbank::ZeitplanAbgelehnt::StandGeaendert);
                    }
                    Ok(Zeitplan {
                        an: aktion == "speichern_an" || alt.an,
                        ..plan
                    })
                }),
            )
        }
        Some(aktion @ ("an" | "aus")) => {
            let an = aktion == "an";
            (
                if an { "zeitplan_an" } else { "zeitplan_aus" },
                String::new(),
                d.aendere_zeitplan(|alt| Ok(Zeitplan { an, ..alt })),
            )
        }
        _ => return http::umleitung("/papier/einrichtung?m=zeitplan_neu_laden#zeitplan"),
    };
    let fehler = match ergebnis {
        Ok(()) => {
            if feld(f, "ziel") == Some("aufgaben") {
                return http::umleitung(&format!("/aufgaben?m={meldung}"));
            }
            return http::umleitung(&format!("/papier/einrichtung?m={meldung}#zeitplan"));
        }
        Err(werkbank::ZeitplanAbgelehnt::StandGeaendert) => "zeitplan_stand_geaendert",
        Err(werkbank::ZeitplanAbgelehnt::Einrichtung(_)) => "zeitplan_einrichtung",
        Err(werkbank::ZeitplanAbgelehnt::UpdateLaeuft) => "zeitplan_update",
        Err(werkbank::ZeitplanAbgelehnt::UpdateOffen) => "vorbereitung_update",
        Err(werkbank::ZeitplanAbgelehnt::LageFehlt) => "zeitplan_lage",
        Err(werkbank::ZeitplanAbgelehnt::Datei(_)) => "zeitplan_fehler",
    };
    http::umleitung(&format!("/papier/einrichtung?m={fehler}{entwurf}#zeitplan"))
}

/// Welche Sperrdatei ein Formular aufhebt.
#[derive(Clone, Copy, Debug)]
pub enum Sperre {
    Kostenschutz,
    Kurse,
}

/// Beantwortet eine gelesene Anfrage. Erst der Host, dann je nach Methode.
pub fn behandle(d: &Dienst, u: &dyn Umwelt, a: &Anfrage, jetzt: Zeitpunkt) -> Vec<u8> {
    ausliefern(d, u, a, jetzt, None)
}

/// Antwortet sofort auf Aufrufe eines Windows-Dialogs. Dessen Ergebnis wird separat angezeigt.
pub fn behandle_am_desktop(
    d: &std::sync::Arc<Dienst>,
    u: &std::sync::Arc<dyn Umwelt>,
    a: &Anfrage,
    jetzt: Zeitpunkt,
) -> Vec<u8> {
    let seit = std::time::Instant::now();
    http::gemessen(ausliefern(d, u.as_ref(), a, jetzt, Some((d, u))), seit)
}

fn ausliefern(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    hintergrund: Option<desktopdialog::Umgebung<'_>>,
) -> Vec<u8> {
    // Vor dem Aufbau lesen. Jede Änderung während des Aufbaus löst einen neuen Abruf aus.
    let stand = (a.methode == "GET"
        && host_erlaubt(a.kopf("host"))
        && !a.pfad.contains("/teil/")
        && !a.pfad.contains('.'))
    .then(|| {
        anzeige::vor_abruf(d, u, jetzt);
        anzeige::version(d, jetzt)
    });
    let roh = anzeige::pruefung::anfrage(a, || behandle_anfrage(d, u, a, jetzt, hintergrund));
    if a.methode == "POST" && !roh.starts_with(b"HTTP/1.1 403") {
        anzeige::pruefung::nach_post(d);
    }
    let mehr_offen = stand.is_some()
        && a.kopf("cookie").is_some_and(|werte| {
            werte
                .split(';')
                .any(|wert| wert.trim() == "depotschlopf_mehr=auf")
        });
    front::einsetzen(d, u, jetzt, roh, stand.as_ref(), mehr_offen)
}

fn behandle_anfrage(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &Anfrage,
    jetzt: Zeitpunkt,
    hintergrund: Option<desktopdialog::Umgebung<'_>>,
) -> Vec<u8> {
    let seitenbereich = Seitenbereich::aus_pfad(&a.pfad);
    if !host_erlaubt(a.kopf("host")) {
        return seitenbereich.fehler(403, "Abgelehnt: fremder Host");
    }
    if a.methode == "GET"
        && let Some(datei) = seiten::datei(&a.pfad)
    {
        return datei;
    }
    if let Some(antwort) = hello::erst_post(d, a, jetzt) {
        return antwort;
    }
    if let Some(antwort) = hello::behandle_jahresrahmen(d, a, jetzt) {
        return antwort;
    }
    if matches!(
        seiten::Betriebsprofil::aus_pfad(&a.pfad),
        seiten::Betriebsprofil::Echtgeld
    ) {
        if let Some(antwort) = hello::behandle(d, a) {
            return antwort;
        }
        return bereichsweb::echt(d, a, jetzt);
    }
    let pfad = http::papierpfad(&a.pfad);
    match a.methode.as_str() {
        "GET" => gemeinsam::get(d, u, a, jetzt)
            .or_else(|| front::get(d, u, a, jetzt, pfad))
            .or_else(|| aufgaben::get(d, u, jetzt, pfad, &a.abfrage))
            .unwrap_or_else(|| get(d, u, a, jetzt, pfad)),
        "POST" if pfad == http::ESTR_IMPORT => analyse::massstab::importieren(d, a),
        "POST" if matches!(pfad, "/neuroschlopf/lokal" | "/aufgaben/lokale-ki") => {
            lokale_ki::route(d, a, jetzt, pfad == "/aufgaben/lokale-ki")
        }
        "POST" => post(d, u, a, jetzt, hintergrund, pfad),
        _ => seitenbereich.fehler(405, "Nur GET und POST"),
    }
}

/// Ein Zufallswert fuer diesen Dienststart, als Hex. Quelle ist `RandomState`: Die Standard-
/// bibliothek saet ihn mit 128 Bit aus dem Zufall des Betriebssystems.
pub fn neues_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::fmt::Write as _;
    use std::hash::BuildHasher;

    let mut t = String::with_capacity(64);
    for i in 0_u8..4 {
        let w = RandomState::new().hash_one((i, std::process::id()));
        let _ = write!(t, "{w:016x}");
    }
    t
}
