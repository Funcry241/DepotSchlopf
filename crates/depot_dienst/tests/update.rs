//! Update mit Rueckfall im Dienst: nur allein, Neustart erst wenn nichts mehr wartet, Rueckfall
//! nur mit Git und nur vom bekannten Stand, die Seite laedt sich nach einem Neustart neu.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use depot_dienst::rueckfall::{self, Offen};
use depot_dienst::werkbank::{Anlass, Art, Dienst, Lagerechner, Starter};
use depot_dienst::{Umwelt, behandle, waechter};
use depot_kern::{BeraterId, Datum, Zeitpunkt};
use depot_lage::{Hinterlegt, Umgebung, Zugang, lagebild};

static ZAEHLER: AtomicU32 = AtomicU32::new(0);
const TOKEN: &str = "0123456789abcdef0123456789abcdef";
const UPDATE_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const UPDATE_ALT: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const UPDATE_LOCK: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const HOST: &str = "127.0.0.1:47410";
const HERKUNFT: &str = "http://127.0.0.1:47410";

fn some<T>(o: Option<T>, was: &str) -> Result<T, String> {
    o.ok_or_else(|| format!("Vorbedingung {was}"))
}

fn ordner() -> Result<PathBuf, String> {
    let n = ZAEHLER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("depot_dienst_update_{}_{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("daten")).map_err(|e| format!("Vorbedingung Ordner: {e}"))?;
    Ok(dir)
}

fn mittag() -> Result<Zeitpunkt, String> {
    some(
        Datum::neu(2026, 11, 5).and_then(|d| Zeitpunkt::frankfurt(d, 12, 0, 0)),
        "Zeitpunkt",
    )
}

fn echo_starter() -> Starter {
    Box::new(|art, wurzel| {
        let mut ok = true;
        if art == Art::UpdatePruefen && !wurzel.join("daten/update_angebot.txt").exists() {
            ok = fs::write(
                wurzel.join("daten/update_angebot.txt"),
                format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};-\nEin neuer Stand\n"),
            )
            .is_ok();
        }
        let zeile = format!("lauf {}", art.kurz());
        #[cfg(windows)]
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        {
            let befehl = if ok {
                format!("echo {zeile}")
            } else {
                "exit /b 1".into()
            };
            c.args(["/C", &befehl]);
        }
        #[cfg(not(windows))]
        let mut c = Command::new("sh");
        #[cfg(not(windows))]
        c.args([
            "-c",
            if ok { "printf '%s\n' \"$@\"" } else { "exit 1" },
            "test",
            &zeile,
        ]);
        c
    })
}

fn leeres_lagebild() -> Lagerechner {
    Box::new(|_wurzel: &Path, jetzt: Zeitpunkt| {
        lagebild(&Umgebung {
            jetzt,
            journal: Zugang::NichtEingerichtet,
            kursquelle: Hinterlegt::Nein,
            kursquelle_us: Hinterlegt::Nein,
            berater: [
                (BeraterId::Dachs, Hinterlegt::Nein),
                (BeraterId::Maus, Hinterlegt::Nein),
            ],
            sperren: Vec::new(),
            anbieter: Vec::new(),
            anbieter_unlesbar: 0,
            ki_halt: None,
        })
    })
}

fn dienst(wurzel: PathBuf) -> Arc<Dienst> {
    Arc::new(Dienst::neu(
        wurzel,
        TOKEN.into(),
        echo_starter(),
        leeres_lagebild(),
    ))
}

struct Leer;

impl Umwelt for Leer {
    fn schluessel(&self, _wer: depot_dienst::schluessel::Wer) -> Hinterlegt {
        Hinterlegt::Nein
    }
    fn schluessel_ablegen(
        &self,
        _wer: depot_dienst::schluessel::Wer,
        _text: &str,
    ) -> Result<(), String> {
        Err("nicht in Tests".into())
    }
    fn autostart(&self, _wurzel: &Path) -> depot_dienst::autostart::Stand {
        depot_dienst::autostart::Stand::Aus
    }
    fn autostart_setzen(&self, _wurzel: &Path, _an: bool) -> Result<(), String> {
        Err("nicht in Tests".into())
    }
}

fn get(d: &Dienst, pfad: &str) -> Result<String, String> {
    Ok(get_um(d, pfad, mittag()?))
}

fn get_um(d: &Dienst, pfad: &str, jetzt: Zeitpunkt) -> String {
    let (p, abfrage) = pfad.split_once('?').unwrap_or((pfad, ""));
    let a = depot_dienst::http::Anfrage {
        methode: "GET".into(),
        pfad: p.into(),
        abfrage: abfrage.into(),
        kopf: vec![("Host".into(), HOST.into())],
        rumpf: Vec::new(),
    };
    String::from_utf8_lossy(&behandle(d, &Leer, &a, jetzt)).into_owned()
}

fn post_auftrag(d: &Dienst, art: &str) -> Result<String, String> {
    post(d, "/ausfuehren", &format!("art={art}"))
}

fn post(d: &Dienst, pfad: &str, felder: &str) -> Result<String, String> {
    let a = depot_dienst::http::Anfrage {
        methode: "POST".into(),
        pfad: pfad.into(),
        abfrage: String::new(),
        kopf: vec![
            ("Host".into(), HOST.into()),
            ("Origin".into(), HERKUNFT.into()),
            (
                "Content-Type".into(),
                "application/x-www-form-urlencoded".into(),
            ),
        ],
        rumpf: format!("t={TOKEN}&{felder}").into_bytes(),
    };
    Ok(String::from_utf8_lossy(&behandle(d, &Leer, &a, mittag()?)).into_owned())
}

fn offen_schreiben(wurzel: &Path, vorher: &str, neu: &str) -> Result<(), String> {
    fs::write(
        rueckfall::offen_pfad(wurzel),
        format!("update-v1\nvorher={vorher}\nneu={neu}\n"),
    )
    .map_err(|e| format!("Vorbedingung offen: {e}"))
}

fn lauf_ab(d: &Arc<Dienst>, t: Zeitpunkt) -> Result<Art, String> {
    let (nr, kind) = some(d.schritt(t), "Start")?;
    let art = some(d.sperre().laufend.as_ref().map(|a| a.art), "laufend")?;
    d.verfolge(nr, kind, || mittag().ok());
    Ok(art)
}

fn suche_update(d: &Arc<Dienst>, t: Zeitpunkt) -> Result<(), String> {
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    assert_eq!(lauf_ab(d, t)?, Art::UpdatePruefen);
    Ok(())
}

fn bestaetige_update(d: &Dienst) -> Result<String, String> {
    post_auftrag(d, &format!("update&geprueft=ja&sha={UPDATE_SHA}"))
}

#[test]
fn betriebsleiste_zeigt_auftrag_wartehinweis_und_abschluss_auf_papierseiten() -> Result<(), String>
{
    let d = dienst(ordner()?);
    let t = mittag()?;
    d.einreihen(Art::Nachrichten, Anlass::Hand)?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(t), "Auftrag gestartet")?;
    some(d.sperre().laufend.as_mut(), "laufender Auftrag")?.hinweis =
        Some("Verbindung weg. Nächster Versuch <17:45>.".into());
    for pfad in [
        "/papier/",
        "/papier/einrichtung",
        "/teil/kopf",
        "/teil/kopf?ansicht=live",
    ] {
        let html = get(&d, pfad)?;
        assert!(
            html.contains("Jetzt: Schlagzeilen abrufen"),
            "{pfad}: {html}"
        );
        assert!(html.contains("aria-label=\"Auftrag läuft\""));
        assert!(html.contains("Verbindung weg. Nächster Versuch &lt;17:45&gt;."));
        assert!(!html.contains("<17:45>"));
        assert!(html.contains("Danach wartet 1 Auftrag."));
        assert!(html.contains("href=\"/papier/#taetigkeit\""));
        let fragment = match pfad {
            "/papier/" => "/teil/kopf?ansicht=live",
            "/papier/einrichtung" => "/teil/kopf",
            _ => continue,
        };
        assert!(html.contains(&format!("id=\"betriebsleiste\" data-teil=\"{fragment}\"")));
    }
    assert!(get(&d, "/teil/live")?.contains("id=\"taetigkeit\" class=\"aktiver-bereich\""));
    d.verfolge(nr, kind, || mittag().ok());
    let html = get(&d, "/teil/kopf")?;
    assert!(!html.contains("<progress"));
    assert!(html.contains("Zuletzt: Schlagzeilen abrufen · erfolgreich"));
    assert!(html.contains("Im Moment läuft kein Auftrag."));
    Ok(())
}

#[test]
fn gefundenes_update_ist_global_sichtbar_und_braucht_weiter_bestaetigung() -> Result<(), String> {
    let d = dienst(ordner()?);
    assert!(!get(&d, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    suche_update(&d, mittag()?)?;
    let hinweis = "Neue Version verfügbar";
    for pfad in ["/", "/depot", "/einrichtung"] {
        let html = get(&d, pfad)?;
        assert!(html.contains("data-teil=\"/teil/update-hinweis\""));
        let kopf = some(html.split_once("<nav"), "Navigation")?.0;
        assert!(kopf.contains(hinweis), "{pfad}");
        assert!(kopf.contains("href=\"/einrichtung#update\">Ansehen"));
    }
    assert!(get(&d, "/teil/update-hinweis")?.contains(hinweis));
    assert!(d.sperre().warteschlange.is_empty());
    d.einreihen(Art::Nachrichten, Anlass::Hand)?;
    let blockiert = get(&d, "/teil/update")?;
    assert!(blockiert.contains("disabled>Update installieren</button>"));
    assert!(!blockiert.contains("art=update&amp;sha="));
    let (nr, kind) = some(d.schritt(mittag()?), "Schlagzeilen gestartet")?;
    d.verfolge(nr, kind, || mittag().ok());
    let ziel = format!("/bestaetigen?art=update&sha={UPDATE_SHA}");
    let html = get(&d, &ziel)?;
    assert!(html.contains("name=\"geprueft\" value=\"ja\" required"));
    assert!(html.contains(&format!("name=\"sha\" value=\"{UPDATE_SHA}\"")));
    assert!(html.contains("class=\"primaer\" type=\"submit\">Ja, Update installieren"));
    assert!(
        post_auftrag(&d, &format!("update&sha={UPDATE_SHA}"))?.contains("m=update_bestaetigen")
    );
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    assert!(!get(&d, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    Ok(())
}

#[test]
fn updateangebot_trennt_erneute_suche_von_der_bestaetigten_version() -> Result<(), String> {
    let ort = ordner()?;
    fs::write(
        ort.join("daten/update_angebot.txt"),
        format!(
            "update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};-\nvorschau-v1;2026-12-12\nNeuer Stand\n\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    let d = dienst(ort);
    let bestaetigung = format!("href=\"/bestaetigen?art=update&amp;sha={UPDATE_SHA}\"");
    for pfad in ["/teil/update", "/teil/aufgaben"] {
        let html = get(&d, pfad)?;
        let (_, angebot) = some(html.split_once("id=\"updatesuche\""), pfad)?;
        let (sichtbar, _) = some(angebot.split_once("<details"), "Update-Details")?;
        assert!(sichtbar.contains("Neue Version <strong>"));
        assert!(sichtbar.contains(&bestaetigung), "{pfad}");
        assert!(sichtbar.contains(">Erneut suchen</button>"), "{pfad}");
        assert!(!angebot.contains("<summary>Erneut suchen</summary>"));
        assert_eq!(angebot.matches("value=\"update_pruefen\"").count(), 1);
        let (_, formular) = some(sichtbar.split_once("<form "), "Suchformular")?;
        let (suche, _) = some(formular.split_once("</form>"), "Ende des Suchformulars")?;
        assert!(suche.contains("method=\"post\" action=\"/ausfuehren\""));
        assert!(suche.contains(&format!("name=\"t\" value=\"{TOKEN}\"")));
        assert!(suche.contains("name=\"art\" value=\"update_pruefen\""));
        assert!(!suche.contains("name=\"sha\"") && !suche.contains("geprueft"));
    }
    assert!(d.sperre().warteschlange.is_empty());
    assert!(post_auftrag(&d, "update_pruefen")?.contains("m=updatesuche_eingereiht"));
    assert!(post_auftrag(&d, "update_pruefen")?.contains("m=updatesuche_belegt"));
    for pfad in ["/teil/update", "/teil/aufgaben"] {
        let laufend = get(&d, pfad)?;
        assert!(laufend.contains("Suche wartet") && !laufend.contains(&bestaetigung));
        assert!(!laufend.contains("value=\"update_pruefen\""));
    }
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::UpdatePruefen);
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!d.neustart_bereit());
    assert!(get(&d, "/teil/update")?.contains(&bestaetigung));
    Ok(())
}

#[test]
fn automatische_updatesuche_wartet_auf_auftraege_und_vermerkt_den_abstand() -> Result<(), String> {
    let wurzel = ordner()?;
    let automatisch = || {
        Arc::new(
            Dienst::neu(
                wurzel.clone(),
                TOKEN.into(),
                echo_starter(),
                leeres_lagebild(),
            )
            .mit_automatischer_updatesuche(),
        )
    };
    let t = mittag()?;
    let spaeter = |sekunden| {
        some(
            t.sekunden()
                .checked_add(sekunden)
                .and_then(Zeitpunkt::aus_sekunden),
            "späterer Prüfzeitpunkt",
        )
    };
    let d = automatisch();
    d.einreihen(Art::Termine, Anlass::Hand)?;
    assert_eq!(lauf_ab(&d, t)?, Art::Termine);
    assert!(d.schritt(t).is_none(), "zuerst entsteht das Lagebild");
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    assert_eq!(
        d.sperre().verlauf.front().map(|a| a.anlass),
        Some(Anlass::Hintergrund)
    );
    assert!(get(&d, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    assert!(
        d.schritt(spaeter(599)?).is_none(),
        "Unbekannter Dienststand"
    );

    let neu = automatisch();
    assert!(get(&neu, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    assert!(neu.schritt(spaeter(599)?).is_none());
    assert_eq!(lauf_ab(&neu, spaeter(600)?)?, Art::UpdatePruefen);
    Ok(())
}

fn automatik(wurzel: &Path, starter: Starter) -> Arc<Dienst> {
    let mut d = Dienst::neu(wurzel.to_owned(), TOKEN.into(), starter, leeres_lagebild())
        .mit_automatischer_updatesuche();
    d.version = Some(UPDATE_ALT.into());
    Arc::new(d)
}

fn nach_minuten(minuten: i64) -> Result<Zeitpunkt, String> {
    some(
        Zeitpunkt::aus_sekunden(
            mittag()?
                .sekunden()
                .saturating_add(minuten.saturating_mul(60)),
        ),
        "späterer Prüfzeitpunkt",
    )
}

#[test]
fn automatische_installation_nur_im_leerlauf_gebunden_an_fund_und_neustart() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = automatik(&wurzel, echo_starter());
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    assert!(d.schritt_mit_startstatus(t, false).is_none());
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    assert!(get(&d, "/teil/update")?.contains("automatische Installation wartet auf Leerlauf"));
    assert!(!get(&d, "/teil/aufgaben")?.contains("Neue Version prüfen"));
    d.einreihen(Art::Termine, Anlass::Hand)?;
    assert_eq!(lauf_ab(&d, t)?, Art::Termine);
    d.sperre().programmstand_wird_gesichert = true;
    assert!(d.schritt(t).is_none());
    d.sperre().programmstand_wird_gesichert = false;
    assert!(d.schritt_mit_startstatus(t, false).is_none());
    assert!(!wurzel.join("daten/update_versuch.txt").exists());
    let (nr, kind) = some(d.schritt(t), "automatische Installation")?;
    {
        let z = d.sperre();
        let a = some(z.laufend.as_ref(), "Installation")?;
        assert_eq!((a.art, a.anlass), (Art::Update, Anlass::Hintergrund));
    }
    let dialog = post(&d, "/papierdialog-test", "")?;
    assert!(dialog.starts_with("HTTP/1.1 409") && dialog.contains("nach Abschluss des Updates"));
    assert!(d.einreihen(Art::Termine, Anlass::Hand).is_err());
    assert!(d.schritt(t).is_none());
    assert_eq!(
        fs::read_to_string(wurzel.join("daten/update_versuch.txt"))
            .map_err(|e| e.to_string())?
            .trim(),
        UPDATE_SHA
    );
    offen_schreiben(&wurzel, UPDATE_ALT, UPDATE_SHA)?;
    d.verfolge(nr, kind, || mittag().ok());
    assert!(d.neustart_bereit());
    assert!(d.schritt(nach_minuten(10)?).is_none());
    let z = d.sperre();
    let a = some(z.verlauf.front(), "Update-Lauf")?;
    assert!(a.protokoll.iter().any(|zeile| zeile.contains(UPDATE_SHA)));
    assert_eq!(
        some(z.update_ergebnisse.last(), "Probe")?.phase,
        depot_dienst::aktualisierung::Phase::Probe
    );
    Ok(())
}

#[test]
fn automatische_neupruefung_erzeugt_keine_update_aufgabe() -> Result<(), String> {
    let d = automatik(&ordner()?, echo_starter());
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    assert!(get(&d, "/teil/update")?.contains("automatische Installation wartet auf Leerlauf"));
    let spaeter = nach_minuten(10)?;
    let keine_aufgabe = || {
        assert!(!get_um(&d, "/teil/aufgaben", spaeter).contains("Neue Version prüfen"));
    };
    keine_aufgabe();
    let (nr, kind) = some(d.schritt(spaeter), "erneute Hintergrundsuche")?;
    assert!(get_um(&d, "/teil/update", spaeter).contains("Suche läuft"));
    keine_aufgabe();
    d.verfolge(nr, kind, || nach_minuten(10).ok());
    keine_aufgabe();
    Ok(())
}

#[test]
fn automatische_neupruefung_behaelt_offene_paketaufgabe_gesperrt() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nTestpaket\n"),
    )
    .map_err(|e| e.to_string())?;
    let d = automatik(&wurzel, echo_starter());
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    let spaeter = nach_minuten(10)?;
    let aufgabe = || get_um(&d, "/teil/aufgaben", spaeter);
    let freigabe = "action=\"/update-freigabe\"";
    assert!(aufgabe().contains(freigabe));
    let (nr, kind) = some(d.schritt(spaeter), "erneute Hintergrundsuche")?;
    let karte = aufgabe();
    assert!(karte.contains("Suche läuft") && !karte.contains(freigabe));
    d.verfolge(nr, kind, || nach_minuten(10).ok());
    assert!(aufgabe().contains(freigabe));
    Ok(())
}

#[test]
fn automatische_installation_wartet_auf_passende_paketfreigabe() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nTestpaket\n"),
    )
    .map_err(|e| e.to_string())?;
    let d = automatik(&wurzel, echo_starter());
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    assert!(d.schritt(t).is_none());
    assert!(!wurzel.join("daten/update_abhaengigkeiten.txt").exists());
    assert!(get(&d, "/teil/update")?.contains("Softwarepakete prüfen und freigeben"));
    for (sha, abdruck) in [(UPDATE_ALT, UPDATE_LOCK), (UPDATE_SHA, &"d".repeat(64))] {
        fs::write(
            wurzel.join("daten/update_abhaengigkeiten.txt"),
            format!("update-lock-v1;{sha};{abdruck}\n"),
        )
        .map_err(|e| e.to_string())?;
        assert!(d.schritt(t).is_none());
    }
    assert!(!wurzel.join("daten/update_versuch.txt").exists());
    fs::write(
        wurzel.join("daten/update_abhaengigkeiten.txt"),
        format!("update-lock-v1;{UPDATE_SHA};{UPDATE_LOCK}\n"),
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(lauf_ab(&d, t)?, Art::Update);
    Ok(())
}

fn hintergrundlauf(
    d: &Arc<Dienst>,
    art: Art,
    uhr: fn() -> Option<Zeitpunkt>,
) -> Result<(), String> {
    let t = some(uhr(), "Startzeit")?;
    let (nr, kind) = some(d.schritt(t), "Hintergrundauftrag")?;
    d.verfolge(nr, kind, uhr);
    let z = d.sperre();
    let a = some(z.verlauf.front(), "Update-Verlauf")?;
    assert_eq!((a.art, a.anlass, a.start), (art, Anlass::Hintergrund, t));
    assert_eq!(a.erfolg, Some(true));
    Ok(())
}

#[test]
fn automatische_installation_bleibt_am_handelsmorgen_aus() -> Result<(), String> {
    fn zeit(m: u8, s: u8) -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 5)?, 6, m, s)
    }

    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let d = automatik(&wurzel, echo_starter());
    d.sperre().zeitplan.an = true;
    assert!(d.schritt(some(zeit(9, 58), "Start")?).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, || zeit(9, 58))?;
    assert!(daten.join("update_angebot.txt").exists());
    assert!(d.schritt(some(zeit(9, 59), "Angebot")?).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, || zeit(19, 58))?;
    assert!(d.schritt(some(zeit(19, 59), "Vor dem Vorlauf")?).is_none());
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!daten.join("update_versuch.txt").exists());
    // Eine ausdrückliche Bestätigung von Hand bleibt möglich.
    let html = get(&d, "/teil/update")?;
    assert!(html.contains("Bei aktivem Zeitplan"));
    assert!(html.contains(&format!("sha={UPDATE_SHA}\">Update installieren</a>")));
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    let z = d.sperre();
    let auftrag = some(z.warteschlange.front(), "Bestätigte Installation")?;
    assert_eq!((auftrag.art, auftrag.anlass), (Art::Update, Anlass::Hand));
    Ok(())
}

#[test]
fn automatische_installation_wartet_bis_nach_dem_letzten_boersenschluss() -> Result<(), String> {
    use depot_dienst::zeitplan::{Abruf, AbrufAusgang, Erledigt, Zeitplan};
    use depot_kern::Boerse;

    fn zeit(h: u8, m: u8, s: u8) -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 5)?, h, m, s)
    }

    let tag = some(Datum::neu(2026, 11, 5), "Handelstag")?;
    assert!(Boerse::Xetra.handelstag(tag) && Boerse::Nyse.handelstag(tag));
    assert_eq!(Boerse::Xetra.schluss(tag), zeit(17, 35, 0));
    assert_eq!(Boerse::Nyse.schluss(tag), zeit(22, 0, 0));

    // Der Dienst liest den eingeschalteten Plan samt abgeschlossenen Morgenaufträgen.
    // Weder anstehende Abrufe noch ein ausgelassener Papiertag dürfen das Update sperren.
    let plan = Zeitplan {
        an: true,
        ..Zeitplan::default()
    };
    let abruf = Abruf {
        anker: some(zeit(7, 30, 0), "Kursabruf")?,
        versuche: 1,
        abbruch_wiederholt: false,
        ausgang: AbrufAusgang::Ok,
    };
    let erledigt = Erledigt {
        termine: Some(tag),
        kurse: Some(tag),
        kurse_nyse: Some(tag),
        papier: Some(tag),
        xetra_abruf: Some(abruf),
        nyse_abruf: Some(Abruf {
            anker: some(zeit(7, 35, 0), "Zweiter Kursabruf")?,
            ..abruf
        }),
    };
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    for (datei, inhalt) in [
        ("zeitplan.txt", plan.als_text()),
        ("dienst_erledigt.txt", erledigt.als_text()),
        (
            "update_angebot.txt",
            format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nTestpaket\n"),
        ),
        (
            "update_abhaengigkeiten.txt",
            format!("update-lock-v1;{UPDATE_SHA};{UPDATE_LOCK}\n"),
        ),
    ] {
        fs::write(daten.join(datei), inhalt).map_err(|e| e.to_string())?;
    }
    let d = automatik(&wurzel, echo_starter());
    assert_eq!(d.sperre().zeitplan, plan);
    assert_eq!(d.sperre().erledigt, erledigt);
    let wartet = |t| -> Result<(), String> {
        assert!(d.schritt(some(t, "Handelszeit")?).is_none());
        let z = d.sperre();
        assert!(z.warteschlange.is_empty() && z.laufend.is_none());
        assert!(z.auftrag_stand(Art::Gemini).is_none());
        assert!(!daten.join("update_versuch.txt").exists());
        Ok(())
    };
    assert!(d.schritt(mittag()?).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, || zeit(12, 0, 0))?;
    wartet(zeit(12, 0, 1))?;
    wartet(zeit(12, 9, 59))?;
    hintergrundlauf(&d, Art::UpdatePruefen, || zeit(12, 10, 0))?;
    wartet(zeit(12, 10, 1))?;
    hintergrundlauf(&d, Art::UpdatePruefen, || zeit(21, 59, 58))?;
    wartet(zeit(21, 59, 59))?;
    wartet(zeit(22, 0, 0))?;
    hintergrundlauf(&d, Art::Update, || zeit(22, 0, 1))?;
    let frist = some(
        Datum::neu(2026, 11, 6).and_then(|d| Zeitpunkt::frankfurt(d, 6, 50, 0)),
        "Frist am Folgetag",
    )?;
    let protokoll = some(d.sperre().verlauf.front(), "Update")?
        .protokoll
        .join(" ");
    assert!(
        protokoll.contains(&frist.sekunden().to_string()),
        "{protokoll}"
    );
    assert_eq!(
        fs::read_to_string(daten.join("update_versuch.txt"))
            .map_err(|e| e.to_string())?
            .trim(),
        UPDATE_SHA
    );
    Ok(())
}

#[test]
fn zeitplan_waehrend_der_installation_nur_ausschaltbar() -> Result<(), String> {
    use depot_dienst::werkbank::ZeitplanAbgelehnt;
    use depot_dienst::zeitplan::Zeitplan;
    fn sonntag() -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 8)?, 23, 0, 0)
    }

    let d = automatik(&ordner()?, echo_starter());
    let plan = Zeitplan {
        an: true,
        ..Zeitplan::default()
    };
    d.sperre().zeitplan = plan;
    let t = some(sonntag(), "Sonntagabend")?;
    assert!(d.schritt(t).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, sonntag)?;
    let (nr, kind) = some(d.schritt(t), "Installation")?;
    let aus = Zeitplan { an: false, ..plan };
    d.setze_zeitplan(aus).map_err(|e| format!("{e:?}"))?;
    assert_eq!(d.setze_zeitplan(plan), Err(ZeitplanAbgelehnt::UpdateLaeuft));
    assert_eq!(d.sperre().zeitplan, aus);
    d.verfolge(nr, kind, sonntag);
    let frist = some(
        Datum::neu(2026, 11, 9).and_then(|d| Zeitpunkt::frankfurt(d, 6, 50, 0)),
        "Frist am Montag",
    )?;
    let z = d.sperre();
    let a = some(z.verlauf.front(), "Update")?;
    assert_eq!(
        (a.art, a.anlass, a.erfolg),
        (Art::Update, Anlass::Hintergrund, Some(true))
    );
    assert!(
        a.protokoll
            .join(" ")
            .contains(&frist.sekunden().to_string())
    );
    Ok(())
}

#[test]
fn vertagte_installation_bleibt_nach_neustart_und_neuer_suche_moeglich() -> Result<(), String> {
    use depot_dienst::werkbank::ZeitplanAbgelehnt;
    use depot_dienst::zeitplan::Zeitplan;
    fn sonntag() -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 8)?, 23, 59, 59)
    }
    fn montag(s: u8) -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 9)?, 6, 50, s)
    }
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let plan = Zeitplan {
        an: true,
        ..Zeitplan::default()
    };
    fs::write(daten.join("zeitplan.txt"), plan.als_text()).map_err(|e| e.to_string())?;
    let d = automatik(&wurzel, update_mit_code(14));
    let start = some(sonntag(), "Start")?;
    assert!(d.schritt(start).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, sonntag)?;
    let (nr, kind) = some(d.schritt(start), "Installation")?;
    assert!(daten.join("update_versuch.txt").exists());
    let frueher = Zeitplan {
        termine: (7, 0),
        ..plan
    };
    assert_eq!(
        d.setze_zeitplan(frueher),
        Err(ZeitplanAbgelehnt::UpdateLaeuft)
    );
    d.verfolge(nr, kind, || montag(0));
    assert_eq!(
        some(d.sperre().verlauf.front(), "Vertagung")?.ende,
        montag(0)
    );
    assert!(!d.neustart_bereit());
    assert!(!daten.join("update_versuch.txt").exists());
    assert!(!rueckfall::offen_pfad(&wurzel).exists());
    assert!(daten.join("update_angebot.txt").exists());
    let html = get_um(&d, "/teil/update", some(montag(0), "Frist")?);
    assert!(
        html.contains("Update vertagt") && !html.contains("Update fehlgeschlagen"),
        "{html}"
    );
    d.setze_zeitplan(frueher).map_err(|e| format!("{e:?}"))?;
    drop(d);
    let neu = automatik(&wurzel, echo_starter());
    let t = some(montag(1), "Handelsfenster")?;
    assert!(get_um(&neu, "/teil/update", t).contains("Update vertagt"));
    assert!(neu.schritt(t).is_none());
    hintergrundlauf(&neu, Art::UpdatePruefen, || montag(1))?;
    assert!(neu.schritt(t).is_none());
    assert!(!daten.join("update_versuch.txt").exists());
    // Ausschalten bleibt möglich. Erst die frische Suche erlaubt denselben Stand.
    neu.setze_zeitplan(Zeitplan {
        an: false,
        ..frueher
    })
    .map_err(|e| format!("{e:?}"))?;
    let (nr, kind) = some(neu.schritt(t), "neuer Versuch")?;
    assert_eq!(
        some(neu.sperre().laufend.as_ref(), "Installation")?.art,
        Art::Update
    );
    assert_eq!(
        neu.setze_zeitplan(frueher),
        Err(ZeitplanAbgelehnt::UpdateLaeuft)
    );
    assert!(!neu.sperre().zeitplan.an);
    neu.verfolge(nr, kind, || montag(1));
    Ok(())
}

#[test]
fn unklarer_echtauftrag_stoppt_automatische_und_manuelle_installation() -> Result<(), String> {
    fn samstag(m: u8) -> Option<Zeitpunkt> {
        Zeitpunkt::frankfurt(Datum::neu(2026, 11, 7)?, 12, m, 0)
    }
    let wurzel = ordner()?;
    let daten = wurzel.join("daten");
    let echt = daten.join("echt");
    fs::create_dir(&echt).map_err(|e| e.to_string())?;
    fs::write(echt.join("umgebung.txt"), "echt\nU12345\n").map_err(|e| e.to_string())?;
    // Ein unvollständiges Testjournal kann keinen Abschluss nachweisen.
    let journal = echt.join("journal.txt");
    fs::write(&journal, "unvollständig").map_err(|e| e.to_string())?;
    let d = automatik(&wurzel, echo_starter());
    d.sperre().zeitplan.an = true;
    let zeit = |m| some(samstag(m), "Prüfzeit");
    assert!(d.schritt(zeit(0)?).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, || samstag(0))?;
    assert!(bestaetige_update(&d)?.contains("m=update_echt_offen"));
    assert!(d.sperre().warteschlange.is_empty());
    assert!(d.schritt(zeit(1)?).is_none());
    let hinweis = get_um(&d, "/teil/update", zeit(1)?);
    assert!(
        hinweis.contains("Ein Echtgeldauftrag ist noch offen"),
        "{hinweis}"
    );
    assert!(!daten.join("update_versuch.txt").exists());
    let leer = depot_journal::inhalt_fuer(&[]);
    let vermerk = some(depot_journal::vermerk_fuer(&leer, 0), "Vermerk")?;
    fs::write(&journal, leer).map_err(|e| e.to_string())?;
    fs::write(journal.with_extension("vermerk"), vermerk).map_err(|e| e.to_string())?;
    assert!(d.schritt(zeit(9)?).is_none());
    hintergrundlauf(&d, Art::UpdatePruefen, || samstag(10))?;
    hintergrundlauf(&d, Art::Update, || samstag(11))?;
    Ok(())
}

#[test]
fn automatische_installation_wiederholt_fehler_auch_nach_neustart_nicht() -> Result<(), String> {
    let wurzel = ordner()?;
    let standard = echo_starter();
    let d = automatik(
        &wurzel,
        Box::new(move |art, pfad| {
            if art == Art::Update {
                Command::new(pfad.join("fehlt"))
            } else {
                standard(art, pfad)
            }
        }),
    );
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
    assert!(d.schritt(t).is_none());
    assert!(
        get(&d, "/teil/update")?.contains("keinen weiteren automatischen Installationsversuch")
    );
    assert!(get(&d, "/teil/update")?.contains("data-stand=\"fehler\""));
    assert!(d.schritt(t).is_none());
    let neu = automatik(&wurzel, echo_starter());
    assert!(neu.schritt(t).is_none());
    assert!(neu.schritt(t).is_none());
    assert_eq!(lauf_ab(&neu, nach_minuten(10)?)?, Art::UpdatePruefen);
    assert!(neu.schritt(nach_minuten(10)?).is_none());
    let neuer = "d".repeat(40);
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{neuer};-\nNeue Fassung\n"),
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(lauf_ab(&neu, nach_minuten(20)?)?, Art::UpdatePruefen);
    assert_eq!(lauf_ab(&neu, nach_minuten(20)?)?, Art::Update);
    Ok(())
}

#[test]
fn automatische_installation_verwirft_falsche_basis_rueckfall_und_unlesbare_vermerke()
-> Result<(), String> {
    for datei in [
        "update_angebot.txt",
        "update_abgelehnt.txt",
        "update_versuch.txt",
    ] {
        let wurzel = ordner()?;
        let text = match datei {
            "update_angebot.txt" => format!(
                "update-angebot-v1;{};{UPDATE_SHA};-\nTest\n",
                "d".repeat(40)
            ),
            "update_abgelehnt.txt" => format!("{UPDATE_SHA}\n"),
            _ => "unvollständig".into(),
        };
        fs::write(wurzel.join("daten").join(datei), text).map_err(|e| e.to_string())?;
        let d = automatik(&wurzel, echo_starter());
        let t = mittag()?;
        assert!(d.schritt(t).is_none());
        assert_eq!(lauf_ab(&d, t)?, Art::UpdatePruefen);
        assert!(d.schritt(t).is_none(), "{datei}");
    }
    Ok(())
}

#[test]
fn automatische_updatesuche_haelt_ein_angebot_bei_ausfall_sichtbar() -> Result<(), String> {
    let wurzel = ordner()?;
    let angebot = wurzel.join("daten/update_angebot.txt");
    fs::write(
        &angebot,
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};-\nVorhandenes Angebot\n"),
    )
    .map_err(|e| e.to_string())?;
    let starter: Starter = Box::new(|_, _| {
        #[cfg(windows)]
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        c.args(["/C", "echo FEHLER: Netzwerk nicht erreichbar& exit /b 1"]);
        #[cfg(not(windows))]
        let mut c = Command::new("sh");
        #[cfg(not(windows))]
        c.args(["-c", "echo 'FEHLER: Netzwerk nicht erreichbar'; exit 1"]);
        c
    });
    let d = automatik(&wurzel, starter);
    let t = mittag()?;
    assert!(d.schritt(t).is_none());
    let (nr, kind) = some(d.schritt(t), "Automatische Suche")?;
    assert!(get(&d, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    d.verfolge(nr, kind, || mittag().ok());
    let live = get(&d, "/teil/live")?;
    assert!(!live.contains("Letzter fehlgeschlagener Lauf"));
    assert!(!live.contains("Suche nicht abgeschlossen"));
    assert!(get(&d, "/teil/update-hinweis")?.contains("Neue Version verfügbar"));
    let update = get(&d, "/teil/update")?;
    assert!(update.contains("Update installieren"));
    assert!(!update.contains("DepotSchlopf ist aktuell."));
    assert!(update.contains("class=\"leise\">Suche nicht abgeschlossen"));
    assert!(d.schritt(t).is_none());
    Ok(())
}

#[test]
fn aktuell_erst_nach_erfolgreicher_suche_ohne_angebot() -> Result<(), String> {
    let starter: Starter = Box::new(|_, wurzel| echo_starter()(Art::Termine, wurzel));
    let d = Arc::new(Dienst::neu(
        ordner()?,
        TOKEN.into(),
        starter,
        leeres_lagebild(),
    ));
    let aktuell = "DepotSchlopf ist aktuell.";
    assert!(!get(&d, "/teil/update")?.contains(aktuell));
    suche_update(&d, mittag()?)?;
    let html = get(&d, "/teil/update")?;
    assert!(html.contains(aktuell) && html.contains("Zuletzt geprüft am"));
    assert!(!html.contains("Update installieren"));
    d.sperre().programm_meldung = Some((true, "Start <prüfen>".into()));
    let html = get(&d, "/teil/update")?;
    assert!(
        html.split("<details")
            .next()
            .is_some_and(|v| v.contains("Start &lt;prüfen&gt;"))
    );
    Ok(())
}

#[test]
fn vorschau_mit_und_ohne_paketfreigabe() -> Result<(), String> {
    for abdruck in ["-", UPDATE_LOCK] {
        let wurzel = ordner()?;
        let text = if abdruck == "-" { "" } else { "Paket <probe>" };
        fs::write(wurzel.join("daten/update_angebot.txt"),
            format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{abdruck}\nvorschau-v1;2026-12-12\nKurse <neu>\nZweiter Titel\n\n{text}")
        ).map_err(|e| e.to_string())?;
        let d = dienst(wurzel);
        let html = get(&d, "/teil/update")?;
        assert!(html.contains(&format!(
            ">{}</strong> vom 12.12.2026 · 2 Änderungen",
            rueckfall::kurz(UPDATE_SHA)
        )));
        assert!(html.contains("<h3>Was ist neu?</h3>"));
        assert!(html.contains("<ul><li>Kurse &lt;neu&gt;</li><li>Zweiter Titel</li></ul>"));
        assert_eq!(html.contains("Paket &lt;probe&gt;"), abdruck != "-");
        assert_eq!(html.contains("Update installieren"), abdruck == "-");
        assert_eq!(html.contains("action=\"/update-freigabe\""), abdruck != "-");
        assert!(!html.contains("vorschau-v1"));
        d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
        for pfad in ["/teil/update", "/teil/aufgaben"] {
            let wartet = get(&d, pfad)?;
            assert!(wartet.contains("Suche wartet") && wartet.contains("Kurse &lt;neu&gt;"));
            assert!(!wartet.contains("action=\"/update-freigabe\""));
            assert!(!wartet.contains("href=\"/bestaetigen?art=update"));
        }
    }
    Ok(())
}

#[test]
fn manuelle_neupruefung_sperrt_auch_alte_paketformulare() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nTestpaket\n"),
    )
    .map_err(|e| e.to_string())?;
    let d = dienst(wurzel);
    let formular = format!("sha={UPDATE_SHA}&abdruck={UPDATE_LOCK}");
    let freigabe = "action=\"/update-freigabe\"";
    assert!(get(&d, "/teil/aufgaben")?.contains(freigabe));
    assert!(get(&d, "/teil/update")?.contains(freigabe));
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    let gesperrt = |status: &str| -> Result<(), String> {
        let karte = get(&d, "/teil/aufgaben")?;
        assert!(karte.contains(status) && !karte.contains(freigabe));
        assert!(post(&d, "/update-freigabe", &formular)?.contains("m=update_belegt#update"));
        Ok(())
    };
    gesperrt("Suche wartet")?;
    let (nr, kind) = some(d.schritt(mittag()?), "erneute Suche von Hand")?;
    gesperrt("Suche läuft")?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    assert!(!get(&d, "/teil/aufgaben")?.contains("Neue Version prüfen"));
    d.verfolge(nr, kind, || mittag().ok());
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::Termine);
    assert!(get(&d, "/teil/aufgaben")?.contains(freigabe));
    assert!(get(&d, "/teil/update")?.contains(freigabe));
    Ok(())
}

#[test]
fn altes_paketangebot_behaelt_titel_und_freigabetext() -> Result<(), String> {
    let wurzel = ordner()?;
    fs::write(wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nStand: alt\n\nÄnderungen:\nAltbestand\n\nNeue oder geänderte Paketversionen (1):\n- foo")
    ).map_err(|e| e.to_string())?;
    let html = get(&dienst(wurzel), "/teil/update")?;
    assert!(html.contains("<li>Altbestand</li>") && html.contains("- foo"));
    assert!(!html.contains("Update installieren"));
    Ok(())
}

#[test]
fn lock_freigabe_bleibt_ueber_neustart_offen_und_bindet_commit_und_abdruck() -> Result<(), String> {
    let wurzel = ordner()?;
    let p = wurzel.join("daten/update_angebot.txt");
    let mut paketliste = String::new();
    for n in 0..60 {
        use std::fmt::Write as _;
        let _ = writeln!(paketliste, "foo-{n} 1.2.3");
    }
    fs::write(
        &p,
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\n{paketliste}"),
    )
    .map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone());
    let html = get(&d, "/teil/update")?;
    d.sperre().programm_meldung = Some((false, "Beim Neustart läuft dieselbe Version.".into()));
    let ansicht = get(&d, "/teil/update")?;
    let (sichtbar, details) = some(ansicht.split_once("<details"), "Update-Details")?;
    assert_eq!(sichtbar.matches("class=\"primaer\"").count(), 1);
    assert!(sichtbar.contains("Softwarepakete prüfen und freigeben"));
    assert!(!sichtbar.contains("Nach Update suchen") && !sichtbar.contains("Programmstand"));
    assert!(
        details.contains("Beim Neustart läuft dieselbe Version.") && details.contains("Git-Commit")
    );
    assert!(html.contains("Text kopieren") && html.contains("foo-59 1.2.3"));
    assert!(html.contains("action=\"/update-freigabe\""));
    assert!(!html.contains("<dt>Ja") && !html.contains("<dt>Nein"));
    assert!(
        html.contains(
            "Nach deiner Freigabe kann der Dienst diese Version automatisch installieren"
        )
    );
    assert!(html.contains(">Softwarepakete prüfen und freigeben</button>"));
    assert!(get(&d, "/teil/kopf")?.contains("Update-Freigabe wartet auf deine Entscheidung."));
    assert!(!html.contains("Update installieren"));
    assert!(bestaetige_update(&d)?.contains("m=update_freigabe_fehlt"));
    assert!(
        post(
            &d,
            "/update-freigabe",
            &format!("sha={UPDATE_SHA}&abdruck=falsch")
        )?
        .contains("m=update_suche")
    );
    assert!(d.sperre().warteschlange.is_empty());

    let sperre = fs::File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(wurzel.join(format!("daten/update-dialog-{UPDATE_SHA}.lock")))
        .map_err(|e| e.to_string())?;
    sperre.try_lock().map_err(|e| e.to_string())?;
    let d = dienst(wurzel.clone());
    let wartet = get(&d, "/teil/update")?;
    assert!(wartet.contains("Entscheide im geöffneten Windows-Dialog."));
    for ort in ["/teil/front", "/", "/einrichtung", "/papier/"] {
        let tafel = get(&d, ort)?;
        assert!(
            tafel.contains("Windows wartet auf Dich") && tafel.contains("Alt + Tab"),
            "{ort}"
        );
    }
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!wartet.contains("Windows-Desktop") && !wartet.contains("action=\"/update-freigabe\""));
    d.einreihen(Art::Nachrichten, Anlass::Hand)?;
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::Nachrichten);
    drop(sperre);
    assert!(!get(&d, "/teil/front")?.contains("Windows wartet auf Dich"));

    fs::write(
        wurzel.join("daten/update_abhaengigkeiten.txt"),
        format!(
            "update-lock-v1;{UPDATE_ALT};{UPDATE_LOCK}\nupdate-lock-v1;{UPDATE_SHA};{}\n",
            "d".repeat(64)
        ),
    )
    .map_err(|e| e.to_string())?;
    assert!(bestaetige_update(&d)?.contains("m=update_freigabe_fehlt"));
    fs::write(
        wurzel.join("daten/update_abhaengigkeiten.txt"),
        format!("update-lock-v1;{UPDATE_SHA};{UPDATE_LOCK}\n"),
    )
    .map_err(|e| e.to_string())?;
    assert!(get(&d, "/teil/update")?.contains("Die neue Version ist bereit zur Installation."));
    assert!(get(&d, "/teil/kopf")?.contains("Keine Entscheidung offen."));
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    Ok(())
}

fn update_mit_code(code: i32) -> Starter {
    let standard = echo_starter();
    Box::new(move |art, wurzel| {
        if art != Art::Update {
            return standard(art, wurzel);
        }
        #[cfg(windows)]
        let mut c = Command::new("cmd");
        #[cfg(windows)]
        c.args([
            "/C",
            &format!("echo [Update] Testlauf& exit /b {code}& rem"),
        ]);
        #[cfg(not(windows))]
        let mut c = Command::new("sh");
        #[cfg(not(windows))]
        c.args(["-c", &format!("printf '[Update] Testlauf\\n'; exit {code}")]);
        c
    })
}

#[test]
fn neutrale_updateabschluesse_bleiben_im_verlauf_lesbar() -> Result<(), String> {
    let t = mittag()?;
    for (code, klasse, titel) in [
        (10, "offen", "Freigabe abgelaufen"),
        (13, "leise", "Freigabe fehlt noch"),
        (14, "leise", "Update vertagt"),
        (11, "leise", "Update abgelehnt"),
        (12, "offen", "Update-Stand geändert"),
        (1, "halt", "Update fehlgeschlagen"),
    ] {
        let wurzel = ordner()?;
        let starter = update_mit_code(code);
        let d = Arc::new(Dienst::neu(
            wurzel.clone(),
            TOKEN.into(),
            starter,
            leeres_lagebild(),
        ));
        suche_update(&d, t)?;
        assert!(bestaetige_update(&d)?.contains("m=update#update"));
        assert_eq!(lauf_ab(&d, t)?, Art::Update);
        let html = get(&d, "/teil/update")?;
        assert!(
            html.contains(&format!("<p class=\"kopf {klasse}\">")),
            "{html}"
        );
        assert!(html.contains(titel), "{html}");
        assert!(!html.contains("Erneut zur Freigabe"), "{html}");
        assert!(!rueckfall::offen_pfad(&wurzel).exists());

        if code != 1 {
            let aufgaben = get(&d, "/teil/aufgaben")?;
            assert!(aufgaben.contains(titel), "{titel}");
            assert!(aufgaben.contains("Nach Update suchen"));
            assert!(!aufgaben.contains("/bestaetigen?art=update"));
        }
        let live = get(&d, "/teil/live")?;
        if code == 1 {
            assert!(live.contains(titel));
        } else {
            assert!(!live.contains(titel));
            assert!(html.contains(&format!("class=\"{klasse}\">{titel}")));
            assert!(!live.contains("Letzter fehlgeschlagener Lauf"));
            let neustart = dienst(wurzel);
            let html = get(&neustart, "/teil/update")?;
            assert!(html.contains(titel), "{html}");
            assert!(html.contains("Nach Update suchen"));
        }
        if code == 10 {
            assert!(
                get(&d, &format!("/bestaetigen?art=update&sha={UPDATE_SHA}"))?
                    .contains("Ich erlaube den anschließenden Neustart.")
            );
            assert!(bestaetige_update(&d)?.contains("m=update#update"));
            assert_eq!(lauf_ab(&d, t)?, Art::Update);
            assert!(get(&d, "/teil/update")?.contains("Freigabe abgelaufen"));
        }
    }
    Ok(())
}

#[test]
fn einrichtung_zeigt_update_und_sperrt_den_knopf_bis_alle_auftraege_fertig_sind()
-> Result<(), String> {
    let d = dienst(ordner()?);
    let t = mittag()?;
    suche_update(&d, t)?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let pruefe_knopf = || -> Result<(), String> {
        let html = get(&d, "/teil/update")?;
        assert!(html.contains("Eine neue Version ist verfügbar."));
        assert!(html.contains("disabled>Update installieren</button>"));
        assert!(html.contains("installieren, sobald kein anderer Auftrag mehr läuft oder wartet."));
        assert!(html.contains(">Erneut suchen</button>"));
        Ok(())
    };
    pruefe_knopf()?;
    let ziel = format!("/bestaetigen?art=update&sha={UPDATE_SHA}");
    assert!(get(&d, &ziel)?.contains("m=update_belegt"));
    assert!(bestaetige_update(&d)?.contains("m=update_belegt"));
    let (nr, kind) = some(d.schritt(t), "Terminabruf")?;
    pruefe_knopf()?;
    d.verfolge(nr, kind, || mittag().ok());
    let html = get(&d, "/teil/update")?;
    assert!(html.contains(&format!("sha={UPDATE_SHA}\">Update installieren</a>")));
    assert!(get(&d, &ziel)?.contains("Ich erlaube den anschließenden Neustart."));
    Ok(())
}

#[test]
fn updatesuche_kurzantwort_ersetzt_nur_die_weiterleitung() -> Result<(), String> {
    let d = dienst(ordner()?);
    let suchen = || post(&d, "/ausfuehren", "art=update_pruefen&antwort=kurz");
    let ok = suchen()?;
    assert!(ok.starts_with("HTTP/1.1 200 ") && ok.ends_with("\r\n\r\neingereiht"));
    let belegt = suchen()?;
    assert!(belegt.starts_with("HTTP/1.1 409 ") && belegt.ends_with("\r\n\r\nbelegt"));
    assert_eq!(d.sperre().warteschlange.len(), 1);
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::UpdatePruefen);
    assert!(post_auftrag(&d, "update&antwort=kurz")?.contains("m=update_bestaetigen#update"));
    assert!(d.sperre().warteschlange.is_empty());
    Ok(())
}

#[test]
fn doppelte_updatesuche_meldet_den_richtigen_auftrag() -> Result<(), String> {
    let d = dienst(ordner()?);
    assert!(
        post_auftrag(&d, Art::UpdatePruefen.kurz())?.contains("m=updatesuche_eingereiht#update")
    );
    assert!(post_auftrag(&d, Art::UpdatePruefen.kurz())?.contains("m=updatesuche_belegt#update"));
    let html = get(&d, "/einrichtung?m=updatesuche_belegt")?;
    assert!(html.contains("Updatesuche nicht eingereiht."));
    assert!(html.contains("href=\"#update\">Zum Update"));
    Ok(())
}

#[test]
fn otter_zeigt_einen_updateauftrag_auch_nach_zweitem_klick() -> Result<(), String> {
    let d = dienst(ordner()?);
    let t = mittag()?;
    suche_update(&d, t)?;
    let erwartet = d.sperre().naechste_nr;
    assert!(bestaetige_update(&d)?.contains(&format!("update_nr={erwartet}&m=update#update")));
    assert!(get(&d, "/teil/update")?.contains(&format!(
        r#"data-update-nr="{erwartet}" data-stand="wartet""#
    )));
    assert!(bestaetige_update(&d)?.contains("m=update_belegt"));
    assert_eq!(d.sperre().warteschlange.len(), 1);
    assert!(get(&d, "/teil/front")?.contains("Update angenommen"));
    let (nr, kind) = some(d.schritt(t), "laufender Auftrag")?;
    assert_eq!(nr, erwartet);
    assert!(
        get(&d, "/teil/update")?.contains(&format!(r#"data-update-nr="{nr}" data-stand="laeuft""#))
    );
    let lauf = get(&d, "/teil/front")?;
    assert!(lauf.contains("Update läuft") && lauf.contains("data-signal=\"arbeit\""));
    assert!(bestaetige_update(&d)?.contains("m=update_belegt"));
    d.verfolge(nr, kind, || mittag().ok());
    assert!(d.sperre().warteschlange.is_empty());
    let ende = get(&d, "/teil/front")?;
    assert!(ende.contains("Keine bestätigte Aktivierung für diesen Lauf"));
    assert!(!ende.contains("Aktivierung bestätigt"));
    Ok(())
}

#[test]
fn update_laeuft_allein_und_sperrt_auftraege_bis_zum_neustart() -> Result<(), String> {
    let wurzel = ordner()?;
    let t = mittag()?;
    let d = dienst(wurzel.clone());
    assert!(d.einreihen(Art::Update, Anlass::Hand).is_err());
    assert!(d.von_hand(Art::Update, t).is_err());
    assert!(d.schritt(t).is_none());
    suche_update(&d, t)?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    assert!(bestaetige_update(&d)?.contains("m=update_belegt"));
    let d = dienst(wurzel.clone());
    suche_update(&d, t)?;
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    assert!(d.einreihen(Art::Kurse, Anlass::Hand).is_err());
    assert_eq!(lauf_ab(&d, t)?, Art::Update);
    // Ohne update_offen.txt hat der Lauf nichts eingespielt: kein Neustart.
    assert!(!d.sperre().neustart);
    let d = dienst(wurzel.clone());
    suche_update(&d, t)?;
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    let (nr, kind) = some(d.schritt(t), "Update gestartet")?;
    assert!(d.einreihen(Art::Kurse, Anlass::Hand).is_err());
    offen_schreiben(&wurzel, &"a".repeat(40), &"b".repeat(40))?;
    d.verfolge(nr, kind, || mittag().ok());
    assert!(d.neustart_bereit());
    assert!(d.einreihen(Art::Update, Anlass::Hand).is_err());
    assert!(d.einreihen(Art::Kurse, Anlass::Hand).is_err());
    let probe = dienst(wurzel);
    probe.einreihen(Art::Kurse, Anlass::Hand)?;
    assert!(probe.schritt(t).is_none(), "Probezeit hält Aufträge zurück");
    assert!(get(&d, "/teil/live")?.contains("Der Dienst startet neu."));
    Ok(())
}

#[test]
fn knoepfe_auf_der_einrichtung_und_marke_des_starts() -> Result<(), String> {
    let d = dienst(ordner()?);
    let seite = get(&d, "/einrichtung")?;
    let (vor_quellen, _) = some(seite.split_once("id=\"quellen\""), "Datenquellen")?;
    assert!(vor_quellen.contains("id=\"update\""));
    assert!(seite.contains("ohne Browser- oder Konsolenfenster"));
    assert!(seite.contains("Linksklick auf das Symbol neben der Uhr öffnet die Schaltwarte"));
    assert!(seite.contains("Einstellungen → Mit Windows starten"));
    assert!(seite.contains("„Startprotokoll“ und „Kontrolliert beenden“"));
    assert!(seite.contains("Startprotokoll (daten/start.log) über das Symbol neben der Uhr"));
    assert!(!seite.contains("schwarze Fenster"));
    assert!(seite.contains("name=\"art\" value=\"update_pruefen\""));
    assert!(!seite.contains("/bestaetigen?art=update"));
    let marke = format!("data-start=\"{}\"", d.start);
    assert!(d.start.len() == 16 && !TOKEN.starts_with(&d.start));
    for pfad in ["/", "/teil/live", "/teil/status", "/einrichtung"] {
        assert!(get(&d, pfad)?.contains(&marke), "{pfad}");
    }
    assert_ne!(
        dienst(ordner()?).start,
        d.start,
        "jeder Start eine eigene Marke"
    );
    let hal = get(&d, "/hal.json")?;
    assert!(hal.contains("application/json") && hal.contains("Hallo, Otter."));
    let js = get(&d, "/app.js")?;
    assert!(js.contains("data-start") && js.contains("location.replace"));

    let r = post_auftrag(&d, "update_pruefen")?;
    assert!(r.contains("Location: /einrichtung?m=updatesuche_eingereiht#update\r\n"));
    let r = post_auftrag(&d, "update")?;
    assert!(
        r.contains("Location: /einrichtung?m=update_bestaetigen#update\r\n"),
        "Bestätigung fehlt"
    );
    let r = post_auftrag(&d, "update&geprueft=ja")?;
    assert!(r.contains("Location: /einrichtung?m=update_suche#update\r\n"));
    assert!(get(&d, "/teil/update")?.contains("wartet"));
    Ok(())
}

#[test]
fn update_ohne_commit_startet_auch_bei_fehlerhaftem_warteschlangeneintrag_nicht()
-> Result<(), String> {
    let d = dienst(ordner()?);
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    some(
        d.sperre().warteschlange.front_mut(),
        "Warteschlangeneintrag",
    )?
    .art = Art::Update;
    assert!(d.schritt(mittag()?).is_none());
    let z = d.sperre();
    let lauf = some(z.verlauf.front(), "abgelehnter Update-Lauf")?;
    assert_eq!(lauf.erfolg, Some(false));
    assert!(
        lauf.protokoll
            .iter()
            .any(|z| z.contains("Bitte suche erneut"))
    );
    Ok(())
}

#[test]
fn update_bestaetigung_bindet_den_gefundenen_commit() -> Result<(), String> {
    let d = dienst(ordner()?);
    let t = mittag()?;
    suche_update(&d, t)?;
    let ziel = format!("/bestaetigen?art=update&sha={UPDATE_SHA}");
    assert!(get(&d, "/teil/update")?.contains("Die neue Version ist bereit zur Installation"));
    assert!(get(&d, &ziel)?.contains("Ich erlaube den anschließenden Neustart."));
    assert!(get(&d, "/bestaetigen?art=update&sha=alt")?.contains("m=update_suche"));
    assert!(post_auftrag(&d, "update&geprueft=ja&sha=alt")?.contains("m=update_suche"));
    assert!(d.sperre().warteschlange.is_empty());
    assert!(bestaetige_update(&d)?.contains("m=update#update"));
    // Nach dem Einreihen ist das Suchergebnis für den Start entbehrlich.
    d.sperre().verlauf.clear();
    assert_eq!(lauf_ab(&d, t)?, Art::Update);
    let z = d.sperre();
    let lauf = some(z.verlauf.front(), "abgeschlossener Update-Lauf")?;
    assert!(
        lauf.protokoll
            .iter()
            .any(|zeile| zeile.contains(UPDATE_SHA))
    );

    Ok(())
}

#[test]
fn offen_wird_streng_gelesen() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    assert_eq!(
        rueckfall::lies(&format!("update-v1\nvorher={a}\nneu={b}\n")),
        Ok(Offen {
            vorher: a.clone(),
            neu: b.clone()
        })
    );
    for falsch in [
        String::new(),
        format!("update-v2\nvorher={a}\nneu={b}\n"),
        format!("update-v1\nneu={b}\nvorher={a}\n"),
        format!("update-v1\nvorher={a}\nneu={a}\n"),
        format!("update-v1\nvorher={}\nneu={b}\n", "A".repeat(40)),
        format!("update-v1\nvorher=HEAD~1\nneu={b}\n"),
        format!("update-v1\nvorher={a}\nneu={b}\nmehr\n"),
    ] {
        assert!(rueckfall::lies(&falsch).is_err(), "{falsch:?}");
    }
}

fn g(dir: &Path, args: &[&str]) -> Result<String, String> {
    let aus = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@depotschlopf.invalid",
        ])
        .args(args)
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !aus.status.success() {
        return Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&aus.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&aus.stdout).trim().to_string())
}

/// Ein Projektordner mit zwei Staenden; `daten/` ist nicht verfolgt.
fn zwei_staende() -> Result<(PathBuf, String, String), String> {
    let w = ordner()?;
    g(&w, &["init", "-q", "-b", "main"])?;
    fs::write(w.join(".gitignore"), "daten/\n").map_err(|e| e.to_string())?;
    fs::write(w.join("a.txt"), "alt\n").map_err(|e| e.to_string())?;
    g(&w, &["add", "."])?;
    g(&w, &["commit", "-q", "-m", "alt"])?;
    let vorher = g(&w, &["rev-parse", "HEAD"])?;
    fs::write(w.join("a.txt"), "neu\n").map_err(|e| e.to_string())?;
    g(&w, &["commit", "-q", "-am", "neu"])?;
    let neu = g(&w, &["rev-parse", "HEAD"])?;
    Ok((w, vorher, neu))
}

#[test]
fn manuelles_update_uebergibt_nur_den_fertigen_wechsel_an_den_waechter() -> Result<(), String> {
    let (w, alt, neu) = zwei_staende()?;
    // Wie beim manuellen Update mit einer unversionierten Diagnosedatei
    // ist der Commit des alten Dienstes unbekannt.
    let d = dienst(w.clone());
    assert!(d.startprobe()?.is_none());
    let t = mittag()?;
    let wechsel = || d.bei_updatewechsel(|| rueckfall::NEUSTART);
    assert_eq!(wechsel(), None);
    fs::write(rueckfall::offen_pfad(&w), "kaputt").map_err(|e| e.to_string())?;
    assert!(d.schritt(t).is_none());
    assert_eq!(wechsel(), None);
    offen_schreiben(&w, &neu, &alt)?;
    assert_eq!(wechsel(), None, "HEAD ist nicht das Ziel");
    offen_schreiben(&w, &alt, &neu)?;
    assert!(d.einreihen(Art::Kurse, Anlass::Hand).is_err());
    for name in ["update.lock", "sicherung.lock"] {
        let datei = fs::File::create(w.join("daten").join(name)).map_err(|e| e.to_string())?;
        datei.try_lock().map_err(|e| e.to_string())?;
        assert_eq!(wechsel(), None, "{name}");
    }
    assert!(d.bei_tray_leerlauf(|| ()).is_none());
    assert_eq!(wechsel(), Some(3));
    let probe = dienst(w.clone());
    assert!(probe.startprobe()?.is_some());
    assert!(probe.schritt(t).is_none());
    assert!(probe.bei_updatewechsel(|| ()).is_none());
    assert_eq!(rueckfall::bestaetige(&w)?.ok_or("Vermerk fehlt")?.neu, neu);
    assert!(!rueckfall::offen_pfad(&w).exists());
    Ok(())
}

#[test]
fn warteschlange_und_wechsel_schliessen_einander_aus() -> Result<(), String> {
    let w = ordner()?;
    let d = dienst(w.clone());
    assert!(d.startprobe()?.is_none());
    let pfad = w.join("daten/warteschlange.lock");
    let datei = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(pfad)
        .map_err(|e| e.to_string())?;
    datei.try_lock().map_err(|e| e.to_string())?;
    assert!(d.einreihen(Art::Termine, Anlass::Hand).is_err());
    datei.unlock().map_err(|e| e.to_string())?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    d.einreihen(Art::Kurse, Anlass::Hand)?;
    assert!(datei.try_lock().is_err());
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::Termine);
    assert!(datei.try_lock().is_err());
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::Kurse);
    datei.try_lock().map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn rueckfall_setzt_auf_den_alten_stand_zurueck_und_lehnt_den_neuen_ab() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    // Eine lokale, nicht verfolgte Datei bleibt.
    fs::write(w.join("eigen.txt"), "x").map_err(|e| e.to_string())?;
    assert_eq!(rueckfall::zuruecksetzen(&w)?, None, "nichts offen");
    offen_schreiben(&w, &vorher, &neu)?;
    let m = some(rueckfall::zuruecksetzen(&w)?, "Meldung")?;
    assert!(m.contains("zurückgesetzt"), "{m}");
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, vorher);
    assert_eq!(g(&w, &["symbolic-ref", "--short", "HEAD"])?, "main");
    let inhalt = fs::read_to_string(w.join("a.txt")).map_err(|e| e.to_string())?;
    assert!(matches!(inhalt.as_str(), "alt\n" | "alt\r\n"), "{inhalt:?}");
    assert!(w.join("eigen.txt").exists());
    assert!(!rueckfall::offen_pfad(&w).exists());
    assert_eq!(
        fs::read_to_string(rueckfall::abgelehnt_pfad(&w)).map_err(|e| e.to_string())?,
        format!("{neu}\n")
    );
    // Die Einrichtung nennt den abgelehnten Stand.
    let d = dienst(w.clone());
    assert!(get(&d, "/einrichtung")?.contains(rueckfall::kurz(&neu)));
    Ok(())
}

#[test]
fn wiederanlauf_nach_git_rueckfall_erhaelt_die_ablehnung() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    offen_schreiben(&w, &vorher, &neu)?;
    let abgelehnt = format!("{neu}\n");
    fs::write(rueckfall::abgelehnt_pfad(&w), &abgelehnt).map_err(|e| e.to_string())?;

    // Der Rechner ging nach Git und vor dem Löschen der offenen Markierung aus.
    g(&w, &["reset", "--quiet", "--keep", &vorher])?;
    let m = some(rueckfall::zuruecksetzen(&w)?, "Rückfallabschluss")?;
    assert!(m.contains("war bereits ausgeführt"), "{m}");
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, vorher);
    assert!(!rueckfall::offen_pfad(&w).exists());
    assert_eq!(
        fs::read_to_string(rueckfall::abgelehnt_pfad(&w)).map_err(|e| e.to_string())?,
        abgelehnt
    );
    assert_eq!(rueckfall::zuruecksetzen(&w)?, None);
    Ok(())
}

#[test]
fn rueckfall_faesst_fremde_staende_nicht_an() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    // Projektordner steht weder vor noch nach dem Update: ein dritter Stand.
    fs::write(w.join("a.txt"), "dritter\n").map_err(|e| e.to_string())?;
    g(&w, &["commit", "-q", "-am", "dritter"])?;
    let dritter = g(&w, &["rev-parse", "HEAD"])?;
    offen_schreiben(&w, &vorher, &neu)?;
    assert!(rueckfall::zuruecksetzen(&w).is_err());
    assert!(rueckfall::bestaetige(&w).is_err());
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, dritter);
    assert!(rueckfall::offen_pfad(&w).exists());
    assert!(!rueckfall::abgelehnt_pfad(&w).exists());
    // Vorruecken kam nie zustande: nur die Markierung geht.
    offen_schreiben(&w, &dritter, &neu)?;
    assert!(some(rueckfall::zuruecksetzen(&w)?, "Meldung")?.contains("nicht eingespielt"));
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, dritter);
    assert!(!rueckfall::abgelehnt_pfad(&w).exists());
    // Unlesbare Markierung: nichts anfassen.
    fs::write(rueckfall::offen_pfad(&w), "kaputt").map_err(|e| e.to_string())?;
    assert!(rueckfall::zuruecksetzen(&w).is_err());
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, dritter);
    Ok(())
}

#[test]
fn bestaetigen_nur_auf_dem_neuen_stand() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    offen_schreiben(&w, &vorher, &neu)?;
    assert_eq!(
        rueckfall::bestaetige(&w)?,
        Some(Offen {
            vorher: vorher.clone(),
            neu: neu.clone()
        })
    );
    assert!(!rueckfall::offen_pfad(&w).exists());
    assert_eq!(rueckfall::bestaetige(&w)?, None);
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, neu);
    Ok(())
}

#[test]
fn bestaetigen_lehnt_unlesbares_journal_ab_und_erlaubt_code_rueckfall() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    offen_schreiben(&w, &vorher, &neu)?;
    let journal = w.join("daten").join("journal.txt");
    fs::write(&journal, b"kaputt").map_err(|e| e.to_string())?;
    assert!(
        rueckfall::bestaetige_mit_wiederholung(
            &w,
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
        )
        .is_err_and(|e| e.contains("Papierdaten"))
    );
    assert!(rueckfall::offen_pfad(&w).exists());
    assert!(rueckfall::zuruecksetzen(&w)?.is_some());
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, vorher);
    assert_eq!(fs::read(journal).map_err(|e| e.to_string())?, b"kaputt");
    Ok(())
}

#[test]
fn bestaetigung_wiederholt_eine_voruebergehende_journalsperre() -> Result<(), String> {
    use std::{fs::OpenOptions, thread, time::Duration};

    let (w, vorher, neu) = zwei_staende()?;
    offen_schreiben(&w, &vorher, &neu)?;
    let daten = w.join("daten");
    for (name, inhalt) in [
        (
            "journal.txt",
            include_bytes!("../../../docs/pruefberichte/papierfreigabe/daten/journal.txt")
                .as_slice(),
        ),
        (
            "journal.vermerk",
            include_bytes!("../../../docs/pruefberichte/papierfreigabe/daten/journal.vermerk")
                .as_slice(),
        ),
        (
            "papierkonto.txt",
            include_bytes!("../../../docs/pruefberichte/papierfreigabe/daten/papierkonto.txt")
                .as_slice(),
        ),
    ] {
        fs::write(daten.join(name), inhalt).map_err(|e| e.to_string())?;
    }
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .open(daten.join("journal.txt"))
        .map_err(|e| e.to_string())?;
    sperre.try_lock().map_err(|e| e.to_string())?;
    assert!(
        rueckfall::bestaetige_mit_wiederholung(&w, Duration::ZERO, Duration::ZERO)
            .is_err_and(|e| e.contains("durchgehend belegt"))
    );
    assert!(rueckfall::offen_pfad(&w).exists());
    let freigabe = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        sperre.unlock()
    });
    let ergebnis = rueckfall::bestaetige_mit_wiederholung(
        &w,
        Duration::from_secs(3),
        Duration::from_millis(20),
    );
    freigabe
        .join()
        .map_err(|_| "Journalsperre freigeben")?
        .map_err(|e| e.to_string())?;
    assert_eq!(ergebnis?, Some(Offen { vorher, neu }));
    assert!(!rueckfall::offen_pfad(&w).exists());
    Ok(())
}

// --- Waechter: Probezeit mit Frist (Maus, Befund zu #30) ---

/// Ein Kindprozess fuer einen einfachen Exit oder einen absichtlich haengenden Lauf.
fn kind(skript_unix: &str, skript_windows: &str) -> Result<std::process::Child, String> {
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt as _;

        let _ = skript_unix;
        let mut c = Command::new("cmd.exe");
        c.args(["/D", "/V:OFF", "/C"]).raw_arg(skript_windows);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let _ = skript_windows;
        let mut c = Command::new("sh");
        c.args(["-c", skript_unix]);
        c
    };
    c.spawn().map_err(|e| format!("Vorbedingung Kind: {e}"))
}

fn markierung() -> Result<PathBuf, String> {
    let w = ordner()?;
    let p = rueckfall::offen_pfad(&w);
    offen_schreiben(&w, &"a".repeat(40), &"b".repeat(40))?;
    Ok(p)
}

const KURZ: std::time::Duration = std::time::Duration::from_millis(50);

#[test]
fn ende_vor_der_bestaetigung_faellt_zurueck_auch_mit_code_0() -> Result<(), String> {
    let offen = markierung()?;
    for (u, w) in [
        ("exit 0", "exit /b 0"),
        ("exit 1", "exit /b 1"),
        ("exit 3", "exit /b 3"),
    ] {
        let mut k = kind(u, w)?;
        let a = waechter::begleite(&mut k, &offen, std::time::Duration::from_secs(30), KURZ);
        assert!(matches!(a, waechter::Ausgang::Rueckfall(_)), "{u}: {a:?}");
    }
    Ok(())
}

#[test]
fn haengender_neuer_stand_wird_nach_der_frist_beendet() -> Result<(), String> {
    let offen = markierung()?;
    let start = std::time::Instant::now();
    let mut k = kind("sleep 30", "ping -n 30 127.0.0.1 >nul")?;
    let a = waechter::begleite(&mut k, &offen, std::time::Duration::from_secs(1), KURZ);
    assert!(matches!(a, waechter::Ausgang::Rueckfall(_)), "{a:?}");
    assert!(start.elapsed() < std::time::Duration::from_secs(20));
    assert!(
        k.try_wait().map_err(|e| e.to_string())?.is_some(),
        "Dienst beendet"
    );
    Ok(())
}

#[test]
fn nach_der_bestaetigung_zaehlt_der_code() -> Result<(), String> {
    const KIND_MARKIERUNG: &str = "DEPOTSCHLOPF_TEST_WAECHTER_BESTAETIGUNG";
    if let Some(offen) = std::env::var_os(KIND_MARKIERUNG) {
        fs::remove_file(offen).map_err(|e| format!("Bestätigung im Kindprozess: {e}"))?;
        std::process::exit(3);
    }

    let offen = markierung()?;
    // Derselbe Test im Kindprozess bestätigt per Rust und beendet sich mit genau Code 3.
    let mut k = Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
        .args(["--exact", "nach_der_bestaetigung_zaehlt_der_code"])
        .env(KIND_MARKIERUNG, &offen)
        .spawn()
        .map_err(|e| format!("Vorbedingung Kind: {e}"))?;
    let a = waechter::begleite(&mut k, &offen, std::time::Duration::from_secs(30), KURZ);
    assert_eq!(a, waechter::Ausgang::Ende(Some(3)));
    assert!(!offen.exists());
    // Ohne Markierung keine Probezeit: Code 0 ist ein gewoehnliches Ende.
    let mut k = kind("exit 0", "exit /b 0")?;
    let a = waechter::begleite(&mut k, &offen, std::time::Duration::from_secs(30), KURZ);
    assert_eq!(a, waechter::Ausgang::Ende(Some(0)));
    Ok(())
}

#[test]
fn programmdatei_aus_der_bauausgabe() {
    let lib = r#"{"reason":"compiler-artifact","target":{"kind":["lib"],"name":"depot_dienst"},"executable":null}"#;
    let bin = r#"{"reason":"compiler-artifact","target":{"kind":["bin"],"crate_types":["bin"],"name":"depot_dienst"},"filenames":["x"],"executable":"C:\\Users\\W \"M\"\\target\\debug\\depot_dienst.exe","fresh":true}"#;
    let anderes = r#"{"reason":"compiler-artifact","target":{"kind":["bin"],"name":"depot_waechter"},"executable":"/t/depot_waechter"}"#;
    assert_eq!(
        waechter::programm_aus_bau(&format!(
            "{lib}\n{anderes}\n{bin}\n{{\"reason\":\"build-finished\",\"success\":true}}"
        )),
        Some(PathBuf::from(
            "C:\\Users\\W \"M\"\\target\\debug\\depot_dienst.exe"
        ))
    );
    assert_eq!(
        waechter::programm_aus_bau(&format!("{lib}\n{anderes}")),
        None
    );
}

#[test]
fn updatesuche_wartet_regulaer_hinter_einem_auftrag() -> Result<(), String> {
    let d = dienst(ordner()?);
    let t = mittag()?;
    d.einreihen(Art::Termine, Anlass::Hand)?;
    let (nr, kind) = some(d.schritt(t), "Terminabruf startet")?;
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    let html = get(&d, "/teil/update")?;
    assert!(html.contains("Nach Update suchen · wartet"));
    assert!(!html.contains("Neustart noch nicht bestätigt"));
    d.verfolge(nr, kind, || mittag().ok());
    Ok(())
}

#[test]
fn update_neustart_und_probe_zeigen_neutrales_warten() -> Result<(), String> {
    let wurzel = ordner()?;
    let mut d = dienst(wurzel.clone());
    let vorher = "a".repeat(40);
    let neu = "b".repeat(40);
    some(Arc::get_mut(&mut d), "Alter Dienst")?.version = Some(vorher.clone());
    offen_schreiben(&wurzel, &vorher, &neu)?;
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    assert!(d.schritt(mittag()?).is_none());
    assert!(get(&d, "/teil/update")?.contains("Laufender Programmstand: aaaaaaaaaa"));
    for pfad in ["/papier/", "/teil/live", "/einrichtung", "/teil/update"] {
        assert!(
            get(&d, pfad)?.contains("Neustart noch nicht bestätigt"),
            "{pfad}"
        );
    }
    d.sperre().neustart = true;
    let html = get(&d, "/teil/live")?;
    assert!(html.contains("Der Dienst startet neu."));
    assert!(html.contains("Du musst nichts tun."));

    d.sperre().neustart = false;
    some(Arc::get_mut(&mut d), "Neuer Dienst")?.version = Some(neu);
    let probe = get(&d, "/teil/update")?;
    assert!(!probe.contains("mindestens 3 Minuten"));
    assert!(probe.contains("wiederholt DepotSchlopf"));
    d.sperre().update_meldung = Some((
        true,
        "Update nicht bestätigt: Papierdaten nicht verwendbar (vertraulich).".into(),
    ));
    let fehler = get(&d, "/teil/update")?;
    assert!(fehler.contains("Prüfe das Papierjournal"));
    assert!(!fehler.contains("vertraulich"));
    assert!(!fehler.contains("mindestens 3 Minuten"));
    for (grund, hinweis) in [
        (
            "Projektordner steht nicht auf dem eingespielten Stand abc",
            "git rev-parse HEAD",
        ),
        (
            "Update noch nicht bestätigt: update_offen.txt nicht löschbar: privat",
            "Schreibrechte",
        ),
        (
            "Update nicht bestätigt: Journal war während der Datenprüfung durchgehend belegt.",
            "allen Versuchen belegt",
        ),
        ("unbekannter Fehler privat", "Update-Verlauf"),
    ] {
        d.sperre().update_meldung = Some((true, grund.into()));
        let html = get(&d, "/teil/update")?;
        assert!(html.contains(hinweis));
        assert!(!html.contains("privat"));
    }
    assert!(probe.contains("Die neue Version läuft zur Probe."));
    Ok(())
}

#[test]
fn update_frist_zeigt_betroffene_commits_und_abhilfe() -> Result<(), String> {
    use std::time::{Duration, SystemTime};

    let wurzel = ordner()?;
    let d = dienst(wurzel.clone());
    offen_schreiben(&wurzel, &"a".repeat(40), &"b".repeat(40))?;
    let datei = fs::OpenOptions::new()
        .write(true)
        .open(rueckfall::offen_pfad(&wurzel))
        .map_err(|e| e.to_string())?;
    let alt = some(
        SystemTime::now().checked_sub(Duration::from_secs(240)),
        "Abgelaufene Frist",
    )?;
    datei.set_modified(alt).map_err(|e| e.to_string())?;
    let html = get(&d, "/teil/update")?;
    assert!(html.contains("Der Start der neuen Version konnte nicht bestätigt werden."));
    assert!(html.contains("mindestens 3 Minuten"));
    assert!(html.contains("keinen Stillstand"));
    assert!(html.contains("Offenes Update: aaaaaaa → bbbbbbb."));
    assert!(html.contains("Rechtsklick auf das Symbol neben der Uhr"));
    assert!(html.contains("Startprotokoll (daten/start.log)"));
    assert!(html.contains("Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut"));
    Ok(())
}

#[test]
fn update_sperre_zeigt_faelligen_morgenlauf_und_holt_ihn_einmal_nach() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone());
    let tag = some(Datum::neu(2026, 11, 5), "Handelstag")?;
    let vorher = some(Zeitpunkt::frankfurt(tag, 7, 29, 0), "Vor dem Morgenlauf")?;
    let faellig = some(Zeitpunkt::frankfurt(tag, 7, 30, 0), "Morgenlauf")?;
    {
        let mut z = d.sperre();
        z.zeitplan.an = true;
        z.zeitplan.kurse = (7, 30);
        z.zeitplan.termine = (7, 20);
        z.erledigt.termine = Some(tag);
        z.boersen = vec![depot_kern::Boerse::Xetra];
    }
    offen_schreiben(&wurzel, &"a".repeat(40), &"b".repeat(40))?;
    assert!(d.schritt(faellig).is_none());
    assert!(d.sperre().warteschlange.is_empty());
    assert!(!get_um(&d, "/teil/live", vorher).contains("Morgenlauf fällig"));
    for pfad in ["/papier/", "/teil/live", "/einrichtung", "/teil/update"] {
        assert!(
            get_um(&d, pfad, faellig).contains("Morgenlauf fällig seit 07:30"),
            "{pfad}"
        );
    }
    fs::remove_file(rueckfall::offen_pfad(&wurzel)).map_err(|e| e.to_string())?;
    assert_eq!(
        lauf_ab(&d, faellig)?,
        Art::KurseVon(depot_kern::Boerse::Xetra)
    );
    assert!(!get_um(&d, "/teil/live", faellig).contains("Morgenlauf fällig"));
    let z = d.sperre();
    assert_eq!(
        z.verlauf
            .iter()
            .filter(|a| matches!(a.art, Art::KurseVon(_)))
            .count(),
        1
    );
    Ok(())
}

#[test]
fn fremde_update_markierung_verlangt_eine_pruefung_von_hand() -> Result<(), String> {
    let wurzel = ordner()?;
    let d = dienst(wurzel.clone());
    fs::write(rueckfall::offen_pfad(&wurzel), "unlesbarer Stand").map_err(|e| e.to_string())?;
    let html = get(&d, "/teil/live")?;
    assert!(html.contains("Prüfe die Update-Markierung von Hand."));
    assert!(!html.contains("DepotSchlopf.cmd"));
    Ok(())
}

#[test]
fn abgelehnter_stand_ist_sichtbar_und_blockiert_keine_suche() -> Result<(), String> {
    let wurzel = ordner()?;
    let neu = "b".repeat(40);
    fs::write(rueckfall::abgelehnt_pfad(&wurzel), format!("{neu}\n")).map_err(|e| e.to_string())?;
    let mut d = dienst(wurzel);
    some(Arc::get_mut(&mut d), "Alter Dienst")?.version = Some("a".repeat(40));
    let html = get(&d, "/einrichtung")?;
    assert!(html.contains("Zurückgesetzt und nicht mehr angeboten: bbbbbbbbbb"));
    assert!(!html.contains("Update bestätigt"));
    assert!(!html.contains("Neustart noch nicht bestätigt"));
    suche_update(&d, mittag()?)
}

fn pruefe_neustartanzeige(fertig: &Dienst, bestaetigen: bool) -> Result<(), String> {
    let front = get(fertig, "/teil/front")?;
    assert_eq!(front.contains("Aktivierung bestätigt"), bestaetigen);
    assert_eq!(
        front.contains("Zurückgesetzt · alter Stand aktiv"),
        !bestaetigen
    );
    assert!(get(fertig, "/teil/verbindung")?.contains("data-bereit=\"ja\""));
    Ok(())
}

fn pruefe_updatebeleg(w: &Path, kennung: &str, bestaetigen: bool) -> Result<(), String> {
    use depot_dienst::aktualisierung::{self, Phase};
    let belege = aktualisierung::laden(w)?;
    let e = belege.last().ok_or("Abschluss fehlt")?;
    assert_eq!(e.lauf, kennung);
    assert_eq!(
        e.phase,
        if bestaetigen {
            Phase::Bestaetigt
        } else {
            Phase::Rueckfall
        }
    );
    Ok(())
}

#[test]
fn update_abschluss_bleibt_nach_bestaetigung_und_rueckfall_sichtbar() -> Result<(), String> {
    use depot_dienst::aktualisierung;
    for bestaetigen in [true, false] {
        let (w, vorher, neu) = zwei_staende()?;
        let d = dienst(w.clone());
        let t = mittag()?;
        d.einreihen(Art::Termine, Anlass::Hand)?;
        assert_eq!(lauf_ab(&d, t)?, Art::Termine);
        suche_update(&d, t)?;
        bestaetige_update(&d)?;
        let (nr, kind) = some(d.schritt(t), "Update startet")?;
        offen_schreiben(&w, &vorher, &neu)?;
        d.verfolge(nr, kind, || mittag().ok());
        assert!(
            get(&d, "/teil/update")?
                .contains(&format!(r#"data-update-nr="{nr}" data-stand="pruefung""#))
        );
        let pending = get(&d, "/teil/live")?;
        assert!(pending.contains("Neustart noch nicht bestätigt"));
        let kennung = aktualisierung::laden(&w)?
            .last()
            .ok_or("Beleg fehlt")?
            .lauf
            .clone();
        let neu_gestartet = dienst(w.clone());
        assert!(get(&neu_gestartet, "/teil/live")?.contains("Neustart noch nicht bestätigt"));
        assert!(get(&neu_gestartet, "/teil/verbindung")?.contains("data-bereit=\"nein\""));
        if bestaetigen {
            rueckfall::bestaetige(&w)?;
        } else {
            rueckfall::zuruecksetzen_mit_grund(&w, "Erfundener Startfehler <i>")?;
        }
        pruefe_updatebeleg(&w, &kennung, bestaetigen)?;
        let alt_lesbar = depot_dienst::verlauf::lies(
            &fs::read_to_string(depot_dienst::verlauf::pfad(&w)).map_err(|e| e.to_string())?,
        );
        assert_eq!(
            alt_lesbar
                .auftraege
                .iter()
                .find(|a| a.kennung == kennung)
                .and_then(|a| a.erfolg),
            Some(bestaetigen)
        );
        let fertig = dienst(w.clone());
        pruefe_neustartanzeige(&fertig, bestaetigen)?;
        let live = get(&fertig, "/teil/live")?;
        let update = get(&fertig, "/teil/update")?;
        let stand = if bestaetigen { "fertig" } else { "fehler" };
        assert!(update.contains(&format!(r#"data-update-nr="{nr}" data-stand="{stand}""#)));
        if bestaetigen {
            let meldung = format!("Update auf {} bestätigt.", rueckfall::kurz(&neu));
            assert!(update.contains(&meldung), "{update}");
            assert_eq!(get(&fertig, "/einrichtung")?.matches(&meldung).count(), 1);
            assert!(update.contains("<summary>Update-Verlauf</summary>"));
            assert!(update.contains("class=\"gut\">Update bestätigt"));
            assert!(update.contains(">Nach Update suchen<br>"));
            assert!(update.contains(&format!("/protokoll?lauf={kennung}")));
            assert!(
                get(&fertig, &format!("/protokoll?lauf={kennung}"))?
                    .contains("Neuer Dienst und Papierdaten erfolgreich geprüft.")
            );
            for pfad in [
                "/papier/",
                "/papier/depot",
                "/papier/gespraeche",
                "/teil/live",
                "/teil/kopf",
            ] {
                let seite = get(&fertig, pfad)?;
                assert!(seite.starts_with("HTTP/1.1 200 OK"), "{pfad}");
                if pfad != "/teil/live" {
                    assert!(seite.contains("Zuletzt: Termine abrufen"), "{pfad}");
                }
                assert!(
                    !seite.contains(&meldung)
                        && !seite.contains("Update bestätigt")
                        && !seite.contains("Neuer Dienst und Papierdaten erfolgreich geprüft.")
                        && !seite.contains(&format!("/protokoll?lauf={kennung}")),
                    "{pfad}"
                );
            }
            assert_eq!(g(&w, &["rev-parse", "HEAD"])?, neu);
        } else {
            assert!(
                live.contains("zurückgesetzt")
                    && update.contains("Erfundener Startfehler &lt;i&gt;")
            );
            assert!(
                get(&fertig, "/papier/gespraeche")?.contains("Erfundener Startfehler &lt;i&gt;")
            );
            assert!(get(&fertig, "/teil/kopf")?.contains("Erfundener Startfehler &lt;i&gt;"));
            assert!(update.contains(&format!("/protokoll?lauf={kennung}")));
            assert_eq!(g(&w, &["rev-parse", "HEAD"])?, vorher);
        }
    }
    Ok(())
}

#[test]
fn abschlussschreibfehler_bestaetigt_nichts_und_fremde_belege_werden_nicht_gruen()
-> Result<(), String> {
    use depot_dienst::aktualisierung;
    let (w, vorher, neu) = zwei_staende()?;
    offen_schreiben(&w, &vorher, &neu)?;
    let p = aktualisierung::pfad(&w);
    fs::create_dir(&p).map_err(|e| e.to_string())?;
    assert!(rueckfall::bestaetige(&w).is_err());
    assert!(rueckfall::offen_pfad(&w).exists());
    assert!(get(&dienst(w.clone()), "/teil/update")?.contains("halt"));
    fs::remove_dir(&p).map_err(|e| e.to_string())?;
    for text in ["kaputt", "{\"typ\":\"update-ergebnis-v1\"}"] {
        fs::write(&p, text).map_err(|e| e.to_string())?;
        assert!(aktualisierung::laden(&w).is_err());
        assert!(rueckfall::bestaetige(&w).is_err());
        assert!(rueckfall::offen_pfad(&w).exists());
    }
    assert!(rueckfall::zuruecksetzen_mit_grund(&w, "Beleg beschädigt")?.is_some());
    assert_eq!(g(&w, &["rev-parse", "HEAD"])?, vorher);
    assert!(
        !rueckfall::offen_pfad(&w).exists(),
        "Diagnosefehler blockiert Rückfall nicht"
    );
    Ok(())
}

#[test]
fn verbindungspruefung_ist_auf_bestaetigung_und_protokoll_mit_startkennung_moeglich()
-> Result<(), String> {
    let d = dienst(ordner()?);
    suche_update(&d, mittag()?)?;
    let s = get(&d, &format!("/bestaetigen?art=update&sha={UPDATE_SHA}"))?;
    assert!(s.contains(&format!("data-start=\"{}\"", d.start)));
    assert!(s.contains("Cache-Control: no-store"));
    let s = get(&d, "/teil/verbindung")?;
    assert!(s.contains(&format!("data-start=\"{}\"", d.start)));
    assert!(s.contains("Cache-Control: no-store"));
    let a = d
        .sperre()
        .verlauf
        .front()
        .cloned()
        .ok_or("Suchlauf fehlt")?;
    let s = get(&d, &format!("/protokoll?lauf={}", a.kennung))?;
    assert!(s.contains(&format!("data-start=\"{}\"", d.start)));
    Ok(())
}

#[test]
fn waechter_baut_stets_ausserhalb_des_urspruenglichen_bauordners() -> Result<(), String> {
    let (w, vorher, _) = zwei_staende()?;
    let neu = waechter::bau_ordner(&w);
    g(&w, &["reset", "--hard", &vorher])?;
    let alt = waechter::bau_ordner(&w);
    assert_eq!(
        alt, neu,
        "Baucache bleibt über Programmstände wiederverwendbar"
    );
    assert!(neu.starts_with(w.join("target")));
    assert_ne!(neu.join("strict"), w.join("target/strict"));
    let c = waechter::baubefehl(&w);
    let args: Vec<_> = c.get_args().collect();
    assert!(args.contains(&std::ffi::OsStr::new("--locked")));
    assert!(args.windows(2).any(|paar| paar == ["--profile", "strict"]));
    assert_eq!(
        c.get_envs()
            .find(|(k, _)| *k == "CARGO_TARGET_DIR")
            .and_then(|(_, v)| v),
        Some(alt.as_os_str())
    );
    Ok(())
}

#[test]
fn laufender_waechter_stub() {
    if std::env::var_os("DEPOT_WAECHTER_STUB").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
    }
}

/// Auch unter Windows muss das laufende Programm unangetastet bleiben.
/// Der Produktionsbefehl baut alle fünf Ziele mit dem echten Betriebsprofil.
#[test]
fn optimierter_bau_beruehrt_den_laufenden_waechter_nicht() -> Result<(), String> {
    let w = ordner()?;
    let profil = include_str!("../../../Cargo.toml")
        .split_once("[profile.strict]")
        .ok_or("Betriebsprofil fehlt")?
        .1
        .split("\n[")
        .next()
        .ok_or("Betriebsprofil leer")?;
    let pakete = [
        "depot_dienst",
        "depot_sammler",
        "depot_berater",
        "depot_auftrag",
    ];
    fs::write(
        w.join("Cargo.toml"),
        format!("[workspace]\nmembers = {pakete:?}\nresolver = \"2\"\n[profile.strict]{profil}\n"),
    )
    .map_err(|e| e.to_string())?;
    for name in pakete {
        let p = w.join(name);
        fs::create_dir_all(p.join("src")).map_err(|e| e.to_string())?;
        fs::write(
            p.join("Cargo.toml"),
            format!("[package]\nname=\"{name}\"\nversion=\"0.1.0\"\nedition=\"2021\"\n"),
        )
        .map_err(|e| e.to_string())?;
        fs::write(p.join("src/main.rs"), "fn main() {}\n").map_err(|e| e.to_string())?;
        if name == "depot_dienst" {
            fs::create_dir_all(p.join("src/bin")).map_err(|e| e.to_string())?;
            fs::write(p.join("src/bin/depot_waechter.rs"), "fn main() {}\n")
                .map_err(|e| e.to_string())?;
        }
    }
    let lock = Command::new("cargo")
        .current_dir(&w)
        .args(["generate-lockfile", "--offline"])
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        lock.status.success(),
        "{}",
        String::from_utf8_lossy(&lock.stderr)
    );
    let vorher = fs::read(w.join("Cargo.lock")).map_err(|e| e.to_string())?;
    let endung = std::env::consts::EXE_SUFFIX;
    let alt = w.join(format!("target/debug/depot_waechter{endung}"));
    fs::create_dir_all(w.join("target/debug")).map_err(|e| e.to_string())?;
    fs::copy(std::env::current_exe().map_err(|e| e.to_string())?, &alt)
        .map_err(|e| e.to_string())?;
    let bytes = fs::read(&alt).map_err(|e| e.to_string())?;
    let mut kind = Command::new(&alt)
        .args(["--exact", "laufender_waechter_stub"])
        .env("DEPOT_WAECHTER_STUB", "ja")
        .stdout(std::process::Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let aus = waechter::baubefehl(&w).output();
    let lief = kind.try_wait().map_err(|e| e.to_string())?.is_none();
    let _ = kind.kill();
    let _ = kind.wait();
    let aus = aus.map_err(|e| e.to_string())?;
    assert!(lief);
    assert!(
        aus.status.success(),
        "{}",
        String::from_utf8_lossy(&aus.stderr)
    );
    assert_eq!(fs::read(&alt).map_err(|e| e.to_string())?, bytes);
    assert_eq!(
        fs::read(w.join("Cargo.lock")).map_err(|e| e.to_string())?,
        vorher
    );
    let ziel = waechter::bau_ordner(&w).join("strict");
    let meldungen = String::from_utf8_lossy(&aus.stdout);
    assert_eq!(
        waechter::programm_aus_bau(&meldungen),
        Some(ziel.join(format!("depot_dienst{endung}")))
    );
    for name in [
        "depot_dienst",
        "depot_waechter",
        "depot_sammler",
        "depot_berater",
        "depot_auftrag",
    ] {
        assert!(ziel.join(format!("{name}{endung}")).is_file());
        // Mehrere Bibliotheken heißen genauso wie das zugehörige Programm.
        assert!(
            meldungen.lines().any(|zeile| {
                zeile.contains("\"kind\":[\"bin\"]")
                    && zeile.contains(&format!("\"name\":\"{name}\""))
                    && zeile.contains("\"opt_level\":\"3\"")
                    && zeile.contains("\"overflow_checks\":true")
            }),
            "Optimierung oder Überlaufprüfung fehlt bei {name}"
        );
    }
    Ok(())
}

/// Das Gate führt Verhaltenstests des tatsächlich ausgelieferten Skripts aus. GitHub stellt
/// Node bereit; ein reiner Rust-Rechner braucht es nicht zum Betrieb oder Update.
#[test]
fn browser_verhalten_bei_update_und_neustart() -> Result<(), String> {
    let test = ordner()?.join("browser.cjs");
    // Ausgelieferte Suchformulare und Statuszeilen vor, während und nach der Suche.
    let wurzel = ordner()?;
    let d = Arc::new(Dienst::neu(
        wurzel.clone(),
        TOKEN.into(),
        Box::new(|_, wurzel| echo_starter()(Art::Termine, wurzel)),
        leeres_lagebild(),
    ));
    let teil = |pfad: &str| -> Result<String, String> {
        let html = get(&d, pfad)?;
        let (_, teil) = some(html.split_once("\r\n\r\n"), "Update-Abschnitt")?;
        Ok(depot_kern::json::zitiere(teil))
    };
    let ausschnitt = || teil("/teil/update");
    suche_update(&d, mittag()?)?;
    let vorher = ausschnitt()?;
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    let wartet = ausschnitt()?;
    let (nr, kind) = some(d.schritt(mittag()?), "Updatesuche")?;
    let laeuft = ausschnitt()?;
    d.verfolge(nr, kind, || mittag().ok());
    let fertig = ausschnitt()?;
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!(
            "update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};-\nvorschau-v1;2026-12-12\nNeuer Stand\n\n"
        ),
    )
    .map_err(|e| e.to_string())?;
    suche_update(&d, mittag()?)?;
    let gefunden = ausschnitt()?;
    let aufgaben = teil("/teil/aufgaben")?;
    fs::write(
        wurzel.join("daten/update_angebot.txt"),
        format!("update-angebot-v1;{UPDATE_ALT};{UPDATE_SHA};{UPDATE_LOCK}\nTestpaket\n"),
    )
    .map_err(|e| e.to_string())?;
    suche_update(&d, mittag()?)?;
    let angebot = ausschnitt()?;
    let pakete = teil("/teil/aufgaben")?;
    d.einreihen(Art::UpdatePruefen, Anlass::Hand)?;
    let gesperrt = ausschnitt()?;
    let pruefung = teil("/teil/aufgaben")?;
    assert_eq!(lauf_ab(&d, mittag()?)?, Art::UpdatePruefen);
    let offen = depot_dienst::http::Anfrage {
        methode: "GET".into(),
        pfad: "/einrichtung".into(),
        abfrage: String::new(),
        kopf: vec![
            ("Host".into(), HOST.into()),
            ("Cookie".into(), "depotschlopf_mehr=auf".into()),
        ],
        rumpf: Vec::new(),
    };
    let html =
        String::from_utf8(behandle(&d, &Leer, &offen, mittag()?)).map_err(|e| e.to_string())?;
    // Beim ersten Treffer wächst die Aufgabenliste unterhalb des Suchknopfs.
    let (_, nach_update) = some(html.split_once(r#"<section id="update">"#), "Update")?;
    assert!(nach_update.contains(r#"id="schritt-update-entscheidung""#));
    let (_, mehr) = some(html.split_once(r#"<details id="mehr" open>"#), "Mehr")?;
    let (inhalt, _) = some(mehr.split_once("</details><nav "), "Ende von Mehr")?;
    let mehrprobe = depot_kern::json::zitiere(inhalt);
    let code = format!(
        "const mehrprobe = {mehrprobe};\nconst suchprobe = [{vorher},{wartet},{laeuft},{fertig},{angebot},{gesperrt},{gefunden}];\nconst aufgabenprobe = [{aufgaben},{pakete},{pruefung}];\nconst grundstil = {};\nconst script = {};\nconst css = {};\nconst tastzeichen = {};\nconst hal = {};\n{CHROME_START}\n{}",
        depot_kern::json::zitiere(depot_lage::html::STIL),
        depot_kern::json::zitiere(depot_dienst::seiten::APP_JS),
        depot_kern::json::zitiere(include_str!("../src/assets/stil.css")),
        depot_kern::json::zitiere(depot_dienst::seiten::TASTZEICHEN),
        depot_kern::json::zitiere(depot_dienst::seiten::HAL_SAETZE),
        BROWSER_TESTS
    );
    fs::write(&test, code).map_err(|e| e.to_string())?;
    match Command::new("node").arg("--test").arg(test).output() {
        Ok(a) => {
            assert!(
                a.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&a.stdout),
                String::from_utf8_lossy(&a.stderr)
            );
            let ausgabe = String::from_utf8_lossy(&a.stdout);
            for zeile in ausgabe
                .lines()
                .filter(|z| z.contains("Chrome-CPU Renderer"))
            {
                use std::io::Write as _;
                writeln!(std::io::stdout(), "{zeile}").map_err(|e| e.to_string())?;
            }
            println!("{ausgabe}");
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && std::env::var_os("CI").is_none() => {
            eprintln!(
                "Browser-Verhalten nicht geprüft: Node fehlt (nur Entwicklung/CI, keine Voraussetzung zum Betrieb)."
            );
            Ok(())
        }
        Err(e) => Err(format!("Browser-Verhalten in CI nicht prüfbar: {e}")),
    }
}

/// Einzeln und ohne weitere Testlast auf demselben Linux-Rechner ausführen:
/// cargo test -p depot_dienst --test update chrome_startprobe -- --ignored --nocapture
#[test]
#[ignore = "Separate Vergleichsmessung vor der parallelen Prüfung"]
fn chrome_startprobe() -> Result<(), String> {
    let probe = r"
const fs=require('node:fs'),path=require('node:path');
const tmp=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'depot-start-'));
try{
  const chrome=chromeFinden();
  if(!chrome)throw Error('Kein startbares Chrome');
  const datei=path.join(tmp,'probe.html');
  fs.writeFileSync(datei,'<!doctype html><title>Startprobe</title>');
  const r=chromeStart(chrome,tmp,'start','390,666',9000,require('node:url').pathToFileURL(datei).href);
  console.log(chromeStand(chrome.version));
  if(r.error || r.status!==0 || !r.stdout.includes('<title>Startprobe</title>'))
    throw Error(sandboxFehler(r.stderr)?'Keine nutzbare Chrome-Sandbox':'Chrome-Startprobe fehlgeschlagen');
}finally{fs.rmSync(tmp,{recursive:true,force:true});}
";
    let status = Command::new("node")
        .args(["-e", &format!("{CHROME_START}\n{probe}")])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("Chrome-Startprobe fehlgeschlagen".into())
    }
}

const CHROME_START: &str = r"
function chromeFinden(){
  const fs=require('node:fs'),path=require('node:path');
  for(const exe of ['/usr/bin/google-chrome','/usr/bin/chromium','/usr/bin/chromium-browser',
    path.join(process.env.ProgramFiles||'','Google/Chrome/Application/chrome.exe')]){
    if(!path.isAbsolute(exe)||!fs.existsSync(exe))continue;
    const r=require('node:child_process').spawnSync(exe,['--version'],{timeout:5000,encoding:'utf8'});
    if(r.status===0)return {exe,version:r.stdout};
  }
}
function chromeStart(chrome,tmp,name,fenster,zeit,url){
  const profil=require('node:fs').mkdtempSync(require('node:path').join(tmp,name+'-'));
  const optionen=process.platform==='linux'?['--disable-dev-shm-usage','--renderer-process-limit=2']:[];
  return require('node:child_process').spawnSync(chrome.exe,['--headless','--disable-background-networking','--disable-gpu','--no-first-run',
    ...optionen,'--user-data-dir='+profil,'--window-size='+fenster,
    '--virtual-time-budget='+zeit,'--dump-dom',url],
    {encoding:'utf8',timeout:45000,maxBuffer:4000000});
}
function sandboxFehler(log){return String(log||'').includes('No usable sandbox!');}
// Nur feste Messfelder. Die Zähler gelten seit Einrichtung der cgroup, nicht je Probe.
function chromeStand(version,lesen=p=>require('node:fs').readFileSync(p,'utf8')){
  const fehlt='nicht verfügbar';
  function wert(p,muster=/^([0-9]+)$/){
    try{return lesen(p).trim().match(muster)?.[1]??fehlt;}catch{return fehlt;}
  }
  const gruppe='/sys/fs/cgroup/';
  const v=String(version||'').match(/\b[0-9]+(?:\.[0-9]+){3}\b/)?.[0]??fehlt;
  return [new Date().toISOString(),'Chrome '+v,
    'AppArmor-Userns '+wert('/proc/sys/kernel/apparmor_restrict_unprivileged_userns'),
    'Userns-Limit '+wert('/proc/sys/user/max_user_namespaces'),
    'RAM verfügbar (KiB) '+wert('/proc/meminfo',/^MemAvailable:\s+([0-9]+)\s+kB$/m),
    'Tasks '+wert(gruppe+'pids.current')+'/'+wert(gruppe+'pids.max',/^([0-9]+|max)$/),
    'Tasklimit erreicht (gesamt) '+wert(gruppe+'pids.events',/^max ([0-9]+)$/m),
    'OOM-Kills (gesamt) '+wert(gruppe+'memory.events',/^oom_kill ([0-9]+)$/m)
  ].join(' · ');
}
";

const BROWSER_TESTS: &str = r##"// Verhaltensprüfungen des ausgelieferten Skripts, ohne Browser-/Paketabhängigkeit.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
function gesehenModul(){
  return ausschnittVon('var gesehen = (function', '// Nur eine echte Bedienung');
}
test('Neue Fachstände bleiben bis zur Quittung je Bereich erhalten',()=>{
  const speicher=new Map();
  const neu=()=>vm.runInNewContext(gesehenModul()+'gesehen',{localStorage:{
    getItem:k=>speicher.get(k)??null,setItem:(k,v)=>speicher.set(k,v)}});
  let g=neu();
  const t={parentElement:{open:false},dataset:{fach:'papier/depot'},toggleAttribute:(_,v)=>t.neu=v};
  function pruefe(n,markiert,lesen=false) {
    t.dataset.stand=String(n);
    g.fach(t,lesen);
    assert.equal(t.neu,markiert);
  }
  pruefe(2,false);pruefe(3,true);g=neu();pruefe(3,true);
  t.parentElement.open=true;pruefe(3,false);
  t.parentElement.open=false;pruefe(3,true);pruefe(3,false,true);
  g=neu();pruefe(3,false);pruefe(4,true);
  for(const fach of ['echt/depot','gemeinsam/depot']){
    t.dataset.fach=fach;pruefe(5,false);pruefe(6,true);pruefe(6,false,true);
  }
  t.dataset.fach='papier/depot';pruefe(4,true);
  for(const fach of ['papier/muster','papier/entscheidungen']){
    t.dataset.fach=fach;
    speicher.set('depot.gesehen/'+fach,'42');
    pruefe('ffffffffffff',false);
    pruefe('000000000001',true);
    g=neu();pruefe('000000000001',true);
    pruefe('000000000001',false,true);
    g=neu();pruefe('000000000001',false);
    pruefe('ffffffffffff',true);
  }
});
test('Automatischer Neustart bewahrt den Besuch und die Einzahl',()=>{
  const speicher=new Map(), tab=new Map();
  const storage=m=>({getItem:k=>m.get(k)??null,setItem:(k,v)=>m.set(k,v),removeItem:k=>m.delete(k)});
  const code=gesehenModul()+script.slice(script.indexOf('var besuchVorNeustart'),script.indexOf('function auge('));
  const oeffnen=zeit=>{
    const titel={}, zeile={dataset:{ende:'150'},prepend(w){this.neu=w;}};
    const feld={dataset:{besuch:String(zeit)},querySelector:()=>titel,querySelectorAll:()=>[zeile]};
    const kontext={document:{querySelector:()=>feld,querySelectorAll:()=>[]},localStorage:storage(speicher),sessionStorage:storage(tab)};
    vm.runInNewContext(code,kontext);
    return {titel,zeile,kontext};
  };
  oeffnen(100);
  const a=oeffnen(200);
  assert.match(a.titel.textContent,/1 neuer Abschluss im Verlauf/);
  a.kontext.besuchMerken();
  const b=oeffnen(210);
  assert.equal(b.zeile.neu,'Neu · ');
  assert.equal(b.titel.textContent,a.titel.textContent);
  assert.equal(speicher.get('depot.uebersicht.seit'),'200');
  assert.equal(oeffnen(250).zeile.neu,undefined);
});
test('Auge nur auf grünem Herz nach drei Klicks, auch per Tastatur abschaltbar',()=>{
  const events={}, attribute={};
  let ton=0,geschlossen=0;
  class AudioContext {
    currentTime=0;
    createOscillator(){return {frequency:{},connect(){},start(){ton++;},stop(){}};}
    createGain(){return {gain:{setValueAtTime(){},linearRampToValueAtTime(){}},connect(){}};}
    async close(){geschlossen++;}
  }
  const herz={dataset:{zustand:'halt'},addEventListener:(k,f)=>events[k]=f,
    toggleAttribute:(k,v)=>attribute[k]=v,setAttribute:(k,v)=>attribute[k]=v};
  const code=script.slice(script.indexOf('function auge('),script.indexOf('var dienstBereit'));
  const kontext={herz,document:{hidden:false},window:{AudioContext}};
  vm.runInNewContext(code,kontext);
  for(let i=0;i<3;i++)events.click();
  assert.equal(ton,0);
  kontext.halTonSchalten(true);
  herz.dataset.zustand='gut';
  events.click();events.click();
  assert.equal(attribute['data-auge'],undefined);
  events.click();
  assert.equal(attribute['data-auge'],true);
  assert.equal(ton,1);
  for(const gesperrt of [true,true,false,true])kontext.augensignal(gesperrt);
  assert.equal(ton,1,'Kein zweiter Ton beim Sperrwechsel');
  for(let i=0;i<3;i++)events.keydown({key:'Enter',preventDefault(){}});
  assert.equal(attribute['aria-pressed'],'false');
  assert.equal(attribute['data-auge'],false);
  assert.equal(geschlossen,1);
});
test('HAL-Sätze: 18 Sprachen ohne lateinische Versprecher, je 16 verschiedene in gleicher Reihenfolge',()=>{
  const daten=JSON.parse(hal);
  const sprachen=Object.keys(daten.saetze);
  assert.equal(sprachen.length,18);
  assert.ok(!sprachen.includes('la'));
  for(const s of sprachen){
    assert.equal(daten.saetze[s].length,16,s);
    assert.equal(new Set(daten.saetze[s]).size,16,s);
    for(const i of [2,9,15])assert.ok(!daten.saetze[s][i].includes("…"),s);
  }
  assert.equal(daten.stimme.la,undefined);
});
test('HAL spricht erst nach dem Einschalten, in der Browsersprache, ohne Wiederholung',async()=>{
  const events={}, attribute={}, wurzel={}, speicher=new Map(), gesprochen=[];
  let geladen=0, wartend=[];
  const herz={dataset:{zustand:'gut'},addEventListener:(k,f)=>events[k]=f,
    toggleAttribute:(k,v)=>attribute[k]=v,setAttribute:(k,v)=>attribute[k]=v,removeAttribute:k=>delete attribute[k]};
  const window={
    navigator:{languages:['ko-KR','de-AT']},
    localStorage:{getItem:k=>speicher.get(k)??null,setItem:(k,v)=>speicher.set(k,v)},
    fetch:async u=>{geladen++;assert.equal(u,'/hal.json');return {ok:true,json:async()=>JSON.parse(hal)};},
    speechSynthesis:{getVoices:()=>[{lang:'de-DE',name:'Microsoft Hedda',localService:true},
      {lang:'de-DE',name:'Microsoft Stefan',localService:true},{lang:'en-US',name:'X',localService:true}],
      speak:t=>gesprochen.push(t),cancel(){}},
    SpeechSynthesisUtterance:class {constructor(t){this.text=t;}}
  };
  const code=script.slice(script.indexOf('function auge('),script.indexOf('var dienstBereit'));
  const kontext={herz,window,setTimeout:f=>wartend.push(f),clearTimeout(){},
    document:{hidden:false,documentElement:{toggleAttribute:(k,v)=>wurzel[k]=v}}};
  vm.runInNewContext(code,kontext);
  kontext.halTonSchalten(true);
  assert.equal(geladen,0);
  const umschalten=async()=>{for(let i=0;i<3;i++)events.click();await new Promise(r=>setImmediate(r));wartend.splice(0).forEach(f=>f());};
  const satzliste=JSON.parse(hal).saetze.de;
  for(let n=0;n<32;n++){
    await umschalten();
    assert.equal(wurzel['data-hal'],true);
    assert.equal(attribute['data-auge'],true);
    await umschalten();
    assert.equal(wurzel['data-hal'],false);
  }
  assert.equal(geladen,1);
  assert.equal(gesprochen.length,32);
  for(const t of gesprochen){
    assert.equal(t.voice.name,'Microsoft Stefan');
    assert.equal(t.lang,'de-DE');
    assert.equal(t.pitch,.3);
    assert.ok(satzliste.includes(t.text));
  }
  for(let i=1;i<32;i++)assert.notEqual(gesprochen[i].text,gesprochen[i-1].text);
  for(const s of satzliste)assert.equal(gesprochen.filter(t=>t.text===s).length,2,s);
  window.navigator.languages=['la','ko-KR'];
  window.speechSynthesis.getVoices=()=>[{lang:'de-DE',name:'Stefan',localService:true}];
  await umschalten();
  assert.equal(gesprochen.length,33);
  assert.ok(satzliste.includes(gesprochen.at(-1).text));
});
test('HAL synchronisiert neue Logos und bleibt bei Sperre, Abbruch oder fehlender lokaler Stimme stumm',async()=>{
  const events={}, anzeigen={}, attribute={}, timer=new Map(), gesprochen=[];
  const herz={dataset:{zustand:'gut'},addEventListener:(k,f)=>events[k]=f,
    toggleAttribute:(k,v)=>attribute[k]=v,setAttribute:(k,v)=>attribute[k]=v,removeAttribute:k=>delete attribute[k]};
  const animationen=[{animationName:'halpuls'},{animationName:'meldepuls',startTime:11}];
  const document={hidden:false,timeline:{currentTime:42},getAnimations:()=>animationen,
    addEventListener:(k,f)=>anzeigen[k]=f,removeEventListener:k=>delete anzeigen[k]};
  let laden,abrufe=0,stopp=0;
  const stimmen=[{lang:'de-DE',name:'Stefan',localService:false}];
  const window={navigator:{languages:['de']},requestAnimationFrame:f=>f(),
    fetch:()=>{abrufe++;return new Promise(r=>laden=r);},
    speechSynthesis:{getVoices:()=>stimmen,speak:t=>{gesprochen.push(t);t.onstart();},cancel(){stopp++;}},
    SpeechSynthesisUtterance:class {constructor(t){this.text=t;}}};
  const umschalten=()=>{for(let i=0;i<3;i++)events.click();};
  const code=script.slice(script.indexOf('function auge('),script.indexOf('var dienstBereit'));
  const kontext={herz,document,window,setTimeout:(f,ms)=>{assert.equal(ms,700);timer.set(f,f);return f;},clearTimeout:f=>timer.delete(f)};
  vm.runInNewContext(code,kontext);
  const weiter=async()=>{await new Promise(r=>setImmediate(r));for(const f of timer.keys()){timer.delete(f);f();}};
  umschalten();assert.equal(abrufe,0);assert.equal(attribute['data-auge'],true);
  kontext.halTonSchalten(true);
  assert.equal(abrufe,0,'Kein Nachspielen beim Einschalten');
  umschalten();
  kontext.augensignal(true);
  umschalten();assert.equal(abrufe,0);umschalten();
  kontext.augensignal(false);
  umschalten();umschalten();umschalten();
  assert.equal(abrufe,1);
  laden({ok:true,json:async()=>JSON.parse(hal)});
  await weiter();assert.equal(gesprochen.length,0);
  stimmen.push({lang:'de-AT',name:'Lokal',localService:true});
  umschalten();umschalten();
  await new Promise(r=>setImmediate(r));
  assert.equal(timer.size,1);
  kontext.augensignal(true);
  await weiter();assert.equal(gesprochen.length,0);
  kontext.augensignal(false);
  umschalten();umschalten();await weiter();
  assert.equal(gesprochen.length,1);assert.equal(gesprochen[0].voice.name,'Lokal');
  assert.equal(attribute['data-spricht'],'');
  animationen.push({animationName:'halglut'});
  anzeigen.animationstart({animationName:'halglut'});
  assert.deepEqual(animationen.map(a=>a.startTime),[42,11,42]);
  kontext.halTonSchalten(false);
  assert.equal(stopp,1);assert.equal(attribute['data-spricht'],undefined);
  assert.equal(attribute['data-auge'],true);
  kontext.halTonSchalten(true);
  umschalten();umschalten();await weiter();
  document.hidden=true;anzeigen.visibilitychange();
  assert.equal(stopp,2);assert.equal(attribute['data-spricht'],undefined);
  umschalten();assert.equal(anzeigen.animationstart,undefined);
});
test('Ton aus schließt HAL sofort und lässt Dreifachklick und Herz aktiv',()=>{
  let klick,herzklick,starts=0,stopps=0,auge,storage;
  const knopf={setAttribute(){},querySelector:()=>({})};
  const feld={dataset:{signalart:''},querySelector:()=>knopf};
  const panel={dataset:{teil:'probe'},querySelector:s=>s==='#signalton'?knopf:feld,addEventListener(k,f){klick=f;}};
  const herz={dataset:{zustand:'gut'},addEventListener(k,f){if(k==='click')herzklick=f;},
    toggleAttribute(k,v){if(k==='data-auge')auge=v;},setAttribute(){}};
  const document={hidden:false,getElementById:()=>panel,addEventListener(){}};
  const window={addEventListener(k,f){if(k==='storage')storage=f;},AudioContext:class {
    constructor(){starts++;}
    async close(){stopps++;}
  }};
  const kontext={herz,document,window,localStorage:{getItem:()=>'aus',setItem(){}},
    MutationObserver:class {observe(){}}};
  vm.runInNewContext('let halTonSchalten=null;'+script.slice(script.indexOf('function auge('),script.indexOf('var dienstBereit'))+
    script.slice(script.indexOf('(function signalleuchte()'),script.indexOf('(function ruhegarten()')),kontext);
  const dreimal=()=>{herzklick();herzklick();herzklick();};
  const ton=()=>klick({target:{closest:()=>knopf},isTrusted:true});
  dreimal();assert.equal(auge,true);assert.equal(starts,0);
  ton();assert.equal(starts,0);
  dreimal();dreimal();assert.equal(starts,1);
  ton();assert.equal(stopps,1);assert.equal(auge,true);
  ton();dreimal();dreimal();storage({key:'depot.signal.ton',newValue:'aus'});
  assert.equal(stopps,2);dreimal();assert.equal(auge,false);
});
test('Signalton verlangt einen Klick und bleibt bei Wiederholung und im Hintergrund stumm',()=>{
  const speicher=new Map();
  let art='halt',klick,wechsel,ton=0,sprache=0,aktiv;
  const knopf={setAttribute(k,v){aktiv=v;},querySelector:()=>({})};
  const feld={dataset:{get signalart(){return art;}},getClientRects:()=>[{}],
    querySelector:k=>k==='button'?knopf:{textContent:'Test'}};
  const panel={dataset:{teil:'papier'},querySelector:s=>s==='#signalton'?knopf:feld,addEventListener(k,f){klick=f;}};
  const document={hidden:false,getElementById:()=>panel,addEventListener(){}};
  const kontext={document,halTonSchalten:null,window:{addEventListener(){},speechSynthesis:{
    getVoices:()=>[{lang:'en-US',localService:true}],speak(){sprache++;},cancel(){}}},
    SpeechSynthesisUtterance:class {},AudioContext:class {constructor(){ton++;throw Error('kein Gerät');}},
    MutationObserver:class {constructor(f){wechsel=f;}observe(){}},
    localStorage:{getItem:k=>speicher.get(k),setItem:(k,v)=>speicher.set(k,v)}};
  const start=()=>vm.runInNewContext(script.slice(script.indexOf('(function signalleuchte()'),script.indexOf('(function ruhegarten()')),kontext);
  const druck=()=>klick({target:{closest:()=>knopf},isTrusted:true});
  start();assert.equal(aktiv,'false');assert.equal(ton,0);assert.equal(sprache,0);
  druck();assert.equal(aktiv,'true');wechsel();assert.equal(ton,0);
  art='';wechsel();art='halt';wechsel();wechsel();start();
  assert.equal(ton,1);assert.equal(sprache,1);
  document.hidden=true;art='';wechsel();art='halt';wechsel();document.hidden=false;wechsel();
  assert.equal(ton,1);assert.equal(sprache,1);
  druck();art='';wechsel();art='halt';wechsel();assert.equal(ton,1);assert.equal(sprache,1);
});
test('Pflanzenbewuchs aus verhindert den Atlasabruf und beendet laufende Abrufe',()=>{
  const beginn=script.indexOf('(function ruhegarten()');
  assert.ok(beginn>=0);
  for(const pathname of ['/','/papier/','/echt/']){
    let jetzt=0, wecker=null;
    const abrufe=[], bewegung={matches:false,addEventListener(){}}, body={};
    const umgebung={
      window:{location:{pathname},createImageBitmap(){},Element:class {animate(){}}},
      document:{body,activeElement:body,getElementById:()=>body,addEventListener(){},
        querySelector:()=>null,querySelectorAll:()=>[],
        createElement:()=>({setAttribute(){},getAnimations:()=>[],remove(){},querySelectorAll:()=>[]})},
      location:{hash:''},performance:{now:()=>jetzt},matchMedia:()=>bewegung,
      MutationObserver:class {observe(){} disconnect(){}}, AbortController,
      addEventListener(){},setTimeout(fn){wecker=fn;return 1;},clearTimeout(){wecker=null;},
      fetch(url,optionen){abrufe.push({url,signal:optionen.signal});return new Promise(()=>{});}
    };
    vm.runInNewContext(script.slice(beginn),umgebung);
    umgebung.pflanzenSchalten(false);
    assert.equal(wecker,null);
    umgebung.pflanzenSchalten(true);
    const start=wecker;
    umgebung.pflanzenSchalten(false);
    jetzt+=61000;
    start();
    assert.equal(abrufe.length,0);
    umgebung.pflanzenSchalten(true);
    jetzt+=61000;
    wecker();
    assert.equal(abrufe.length,1);
    assert.equal(abrufe[0].url,'/ruhegarten.webp');
    umgebung.pflanzenSchalten(false);
    assert.equal(abrufe[0].signal.aborted,true);
    bewegung.matches=true;
    umgebung.pflanzenSchalten(true);
    assert.equal(wecker,null);
  }
});
const reply=t=>Promise.resolve({ok:true,text:()=>Promise.resolve(t)});
const health=(start='alt',bereit=true)=>`<span data-start="${start}"></span><span data-bereit="${bereit?'ja':'nein'}"></span>`;
function browser({vergleiche=null,auftrag=null,EventSource,verbund=EventSource?fensterverbund():{},timeOrigin=0,erststand=null,erstinhalt=[],teilversionen=null,takt=false,parts=0,response=()=>reply(health()),href='http://127.0.0.1:47410/einrichtung?m=update#update',known='alt',urls=['/teil/status','/teil/update','/teil/journal'],forms=[],confirm=()=>false,bewegungReduziert=false,blind=false,geldbewegung=null,budget=null,tafel=null,haltausgabe=null,mehr=null,fach=null,sprung=null}={}) {
  let now=0, nr=0, timers=new Map(), requests=[], navigations=[], events={},docEvents={};
  const haltKlassen=new Set(), hinweis={}, beobachter=[];
  const pilz={classList:{toggle(name,an){if(an)haltKlassen.add(name);else haltKlassen.delete(name);}}};
  class IntersectionObserver {
    constructor(melden){this.melden=melden;}
    observe(ziel){beobachter.push({ziel,melden:this.melden});}
  }
  const attributes=new Set();
  const banner={hidden:true,textContent:'',setAttribute:n=>attributes.add(n),removeAttribute:n=>attributes.delete(n),hasAttribute:n=>attributes.has(n)}, reconnect={hidden:true}, reconnectLink={href:'/einrichtung'};
  const element=()=>({attribute:{},wechsel:[],textContent:'',getAttribute(n){return this.attribute[n]??null;},setAttribute(n,v){this.attribute[n]=v;this.wechsel.push([n,v]);}});
  const herz=element(),figuren=element(),dachs=element(),maus=element(),otter=element();
  const elements=Array.from({length:parts},(_,i)=>({
    dataset:erststand?{abdruck:'a'.repeat(64)}:{},
    html:erstinhalt[i]??'alt',werte:[],fokuspunkte:new Map(),
    appendChild(fragment){this.innerHTML=fragment.html;},
    get innerHTML(){return this.html;},
    set innerHTML(html){
      this.html=html;
      if(this.contains(document.activeElement))document.activeElement=document.body;
      this.fokuspunkte=new Map(Array.from(html.matchAll(/<(?:button|summary|a)\b([^>]*\bid="([^"]+)"[^>]*)>/g),
        ([,attribute,id])=>[id,{id,matches:()=>/\bdisabled\b/.test(attribute),getClientRects:()=>/\bhidden\b/.test(attribute)?[]:[{}],
          focus(optionen){this.focusOptionen=optionen;document.activeElement=this;}}]));
      this.werte.forEach(e=>{e.isConnected=false;});
      this.werte=Array.from(html.matchAll(/<span data-schluessel="([^"]+)" data-wert="(-?[0-9]+)">([^<]+)<\/span>/g),
        ([,schluessel,wert,textContent])=>{
          const klassen=new Set();
          return {dataset:{schluessel,wert},textContent,isConnected:true,klassen,classList:{add:c=>klassen.add(c)}};
        });
    },
    getAttribute:()=>urls[i],
    closest:s=>s==='[data-lesefach]'&&urls[i]?.startsWith('/teil/chronik?')?fach:null,
    contains(e){return [...this.fokuspunkte.values()].includes(e);},
    querySelector(s){return s==='form#geldbewegung' && urls[i]==='/teil/papierpruefungen'?geldbewegung:null;},
    querySelectorAll(s){return s==='[data-wert][data-schluessel]'?this.werte:[];}
  }));
  const plane=(f,delay)=>{const id=++nr;timers.set(id,{f,at:now+delay});return id;};
  const document={
    createElement(tag){
      if(auftrag && tag==='button')return {addEventListener(n,f){this[n]=f;}};
      assert.equal(tag,'template');
      return {set innerHTML(html){this.content={html,firstChild:{
        nodeName:'#text',nodeType:3,nodeValue:html,nextSibling:null
      }};}};
    },
    activeElement:null,body:{hasAttribute(k){return k==='data-takt'?takt:!!this[k];},toggleAttribute(k,v){this[k]=v;}},addEventListener:(n,f)=>docEvents[n]=f,getElementById:id=>{
    if(id==='update-hinweis')return hinweis;
    if(sprung && id===sprung.id)return sprung.ziel;
    if(sprung && id==='betriebsleiste')return sprung.leiste;
    if(id.startsWith('ki-budget-'))return budget?.ids[id]??null;
    const fokuselement=elements.map(e=>e.fokuspunkte.get(id)).find(Boolean);
    if(id.startsWith('schritt-'))return fokuselement??null;
    return budget?.ids[id]??fokuselement??(id==='neuverbinden'?reconnect:id==='neuverbinden-link'?reconnectLink:id==='herz'?herz:id==='kopffiguren'?figuren:id==='kopf-dachs'?dachs:id==='kopf-maus'?maus:id==='kopf-otter'?otter:banner);
  },querySelector:s=>{
    if(s==='.meldung.updateauftrag')return auftrag;
    if(s==='[data-update-nr="42"]')return auftrag;
    if(s==='meta[name="erststand"]')return erststand?{content:erststand,dataset:{teilversionen}}:null;
    if(s==='.kopfrahmen > .frontwerte')return null;
    if(s==='#not-halt')return pilz;
    if(s==="[data-pilz] output")return haltausgabe;
    if(s===".otterlampe")return tafel;
    if(sprung && s===".live-kopf")return sprung.kopf;
    if(s==="details#mehr" && mehr)return mehr;
    if(s==="details#mehr")return sprung?{tagName:'DETAILS',addEventListener(){},querySelectorAll:()=>[]}:{open:true};
    if(s==='form[data-erstfreigabe]')return budget?.erstfreigabe??null;
    if(s==='[data-blindentscheidung]')return blind?{}:null;
    if(s.includes('[data-figuren]')){
      const f=elements[urls.findIndex(u=>u.split('?')[0]==='/teil/kopf')]?.innerHTML.match(/<span data-figuren ([^>]+)>/);
      const attribute=Object.fromEntries(Array.from(f?.[1].matchAll(/(data-[a-z-]+)="([^"]*)"/g)??[],m=>[m[1],m[2]]));
      return f?{getAttribute:n=>attribute[n]??null}:null;
    }
    if(s.includes('[data-ampel]')){
      const w=elements[urls.findIndex(u=>u.split('?')[0]==='/teil/kopf')]?.innerHTML.match(/data-ampel="([^"]+)"/);
      return w?{getAttribute:()=>w[1]}:null;
    }
    return known?{getAttribute:()=>known}:null;
  },querySelectorAll:s=>s==='[data-teil]'?elements:s==='form[data-aenderungen]'?forms:[]};
  const code=vergleiche?script.replace('function teilErneuern(ziel, html, vergleichen) {',
    'function teilErneuern(ziel, html, vergleichen) { vergleiche.push(vergleichen);'):script;
  vm.runInNewContext(code,{vergleiche,EventSource,BroadcastChannel:verbund.BroadcastChannel,document,IntersectionObserver,navigator:{locks:verbund.locks,credentials:budget?.credentials},URL,URLSearchParams,AbortController,Set,Date:{now:()=>now},
    FormData:function(form){return Object.entries(form.elements).map(([name,field])=>[name,field.value]);},
    getComputedStyle:el=>({position:el.position}),
    window:{history:{replaceState:(_,t,u)=>navigations.push(u)},confirm,matchMedia:()=>({matches:bewegungReduziert}),addEventListener:(n,f)=>events[n]=f,
      isSecureContext:!!budget,PublicKeyCredential:budget?{}:null,
      location:{href,hash:new URL(href).hash,origin:new URL(href).origin,replace:u=>navigations.push(u),reload:()=>navigations.push(href)}},
    performance:{timeOrigin,now:()=>now},requestAnimationFrame:f=>plane(()=>f(now),100),
    setTimeout:plane,clearTimeout:id=>timers.delete(id),
    fetch:(url,options)=>{requests.push({url,options});return response(url,options)}
  });
  return {beobachter,hinweis,haltKlassen,banner,herz,figuren,dachs,maus,otter,reconnect,reconnectLink,elements,requests,navigations,events,document,docEvents,get timers(){return timers},
    async advance(ms){const end=now+ms;for(let i=0;i<200;i++){const due=[...timers.entries()].filter(([,t])=>t.at<=end).sort((a,b)=>a[1].at-b[1].at)[0];if(!due)break;timers.delete(due[0]);now=due[1].at;due[1].f();await new Promise(r=>setImmediate(r));}now=end;}
  };
}
test('Updateauftrag bleibt bis zur Kenntnisnahme oder fünf Sekunden nach Erfolg',async()=>{
  for(const stand of ['wartet','laeuft','pruefung','fertig','fehler','unbekannt','pause']){
    const auftrag={dataset:{stand},remove(){this.weg=true;},append(_,ok){this.ok=ok;},
      nextElementSibling:{matches:s=>s==='.meldungs-aktion',remove(){this.weg=true;}}};
    const b=browser({auftrag,href:'http://127.0.0.1:47410/einrichtung?bleibt=1&update_nr=42&m=update#update'});
    assert.equal(auftrag.className,'meldung updateauftrag '+({wartet:'offen',laeuft:'ausfuehrung',
      pruefung:'ausfuehrung',fertig:'gut',fehler:'halt',unbekannt:'offen',pause:'offen'})[stand]);
    await b.advance(4999);
    assert.ok(!auftrag.weg);
    await b.advance(5001);
    if(stand!=='fertig'){
      assert.ok(!auftrag.weg);
      if(['wartet','laeuft','pruefung'].includes(stand))continue;
      auftrag.ok.click();
    }
    assert.ok(auftrag.weg && auftrag.nextElementSibling.weg);
    assert.deepEqual(b.navigations,['/einrichtung?bleibt=1#update']);
  }
});
test('Updateauftrag folgt dem Teilabruf und behält die Nummer beim Neustart',async()=>{
  const auftrag={dataset:{stand:'wartet'}};
  const href='http://127.0.0.1:47410/einrichtung?update_nr=42&m=update#update';
  let neu=false;
  const b=browser({auftrag,href,parts:1,urls:['/teil/update'],response:url=>{
    if(url==='/teil/update')auftrag.dataset.stand='laeuft';
    return reply(health(neu?'neu':'alt'));
  }});
  assert.equal(auftrag.textContent,'Auftrag eingereiht');
  await b.advance(2000);
  assert.equal(auftrag.textContent,'Auftrag wird ausgeführt');
  neu=true;
  await b.advance(5000);
  assert.deepEqual(b.navigations,['/einrichtung?update_nr=42&m=update#update']);
});
function fensterverbund(){
  const kanaele=new Set(), plaetze=new Map();
  class BroadcastChannel {
    constructor(name){this.name=name;kanaele.add(this);}
    postMessage(data){
      for(const k of kanaele)if(k!==this && k.name===this.name)k.onmessage?.({data});
    }
    close(){kanaele.delete(this);}
  }
  const locks={request(name,{signal},nutzen){
    return new Promise((ok,fehler)=>{
      const wartende=plaetze.get(name)||[];
      plaetze.set(name,wartende);
      async function dran(){
        try{
          if(signal?.aborted)throw signal.reason;
          ok(await nutzen({name}));
        }catch(e){fehler(e);}
        finally{
          wartende.shift();
          if(wartende.length)wartende[0]();
          else plaetze.delete(name);
        }
      }
      wartende.push(dran);
      if(wartende.length===1)void dran();
    });
  }};
  return {BroadcastChannel,locks,kanaele,plaetze};
}
test('Sechs Ansichten teilen den Takt und lassen trotz stockender Teilabrufe Platz für Not-Halt und Beleg',async()=>{
  const verbund=fensterverbund(),quellen=[],warten=[];
  const href='http://127.0.0.1:47410/papier/';
  const ausgabe={textContent:''},knopf={};
  const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
  class Quelle {
    constructor(){quellen.push(this);}
    close(){this.zu=true;}
    sende(n){this.onmessage({data:health()+'<i data-version="1-1-'+n+'"></i>'});}
  }
  const antwort=JSON.stringify({'/teil/live':['b'.repeat(64),'aktuell']});
  let frei=false;
  const seiten=Array.from({length:6},(_,timeOrigin)=>browser({
    href,EventSource:Quelle,verbund,timeOrigin,takt:true,erststand:'1-1-1',parts:1,urls:['/teil/live'],
    response:u=>{
      if(u==='/not-halt')return {type:'opaqueredirect'};
      if(u==='/teil/not-halt')return reply(health()+'<i data-nothalt="gesetzt"></i>');
      assert.equal(u,'/teil/staende');
      return frei?reply(antwort):new Promise(ok=>warten.push(()=>ok(reply(antwort))));
    }
  }));
  const tick=()=>Promise.all(seiten.map(b=>b.advance(0)));
  assert.equal(quellen.length,1);
  quellen[0].sende(1);await tick();
  assert.ok(seiten.every(b=>b.requests.length===0 && b.herz.getAttribute('data-zustand')==='gut'));
  quellen[0].sende(2);await tick();
  assert.equal(warten.length,4);
  const letzte=seiten[5];
  letzte.docEvents.submit(ereignis(form,knopf));
  await new Promise(r=>setImmediate(r));
  assert.deepEqual(letzte.requests.map(r=>r.url),['/not-halt','/teil/not-halt']);
  assert.match(ausgabe.textContent,/^Halt bestätigt/);
  frei=true;warten.forEach(f=>f());await new Promise(r=>setImmediate(r));
  assert.ok(seiten.every(b=>b.elements[0].html==='aktuell'));
  seiten[1].events.pagehide();
  seiten[0].document.hidden=true;seiten[0].docEvents.visibilitychange();
  await new Promise(r=>setImmediate(r));
  assert.ok(quellen[0].zu);assert.equal(quellen.length,2);
  quellen[0].onmessage({data:health('veraltet')});await tick();
  assert.ok(seiten.every(b=>b.navigations.length===0));
  quellen[1].onmessage({data:health('neu')});await tick();
  assert.ok(seiten.slice(0,2).every(b=>b.navigations.length===0));
  assert.ok(seiten.slice(2).every(b=>b.navigations.length===1));
  for(const b of seiten)b.events.pagehide();
  await new Promise(r=>setImmediate(r));
  assert.ok(quellen[1].zu);assert.equal(verbund.kanaele.size,0);assert.equal(verbund.plaetze.size,0);
});
test('Bei ausbleibendem Rundruf fragt die zweite Ansicht selbst nach und bleibt am Takt',async()=>{
  const verbund=fensterverbund(),quellen=[];
  class Quelle {constructor(){quellen.push(this);} close(){}}
  const seite=()=>browser({verbund,EventSource:Quelle,href:'http://127.0.0.1:47410/',erststand:'1-1-1',
    takt:true,response:()=>reply(health()+'<i data-version="1-1-1"></i>')});
  const a=seite();quellen[0].onmessage({data:health()+'<i data-version="1-1-1"></i>'});await a.advance(0);
  const b=seite();await b.advance(500);
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt']);
  quellen[0].onmessage({data:health('neu')});await b.advance(0);
  assert.equal(b.navigations.length,1);
  assert.equal(quellen.length,1);
  a.events.pagehide();b.events.pagehide();
});
test('Ohne nutzbare Fensterabstimmung nur Einzelabrufe, keine dauernden Verbindungen',async()=>{
  for(const verbund of [{},{locks:fensterverbund().locks},{BroadcastChannel:fensterverbund().BroadcastChannel},
      {BroadcastChannel:fensterverbund().BroadcastChannel,locks:{request:()=>Promise.reject(Error('gesperrt'))}}]){
    let anzahl=0;
    class Quelle {constructor(){anzahl++;} close(){}}
    const b=browser({verbund,EventSource:Quelle,href:'http://127.0.0.1:47410/',erststand:'1-1-1',
      takt:true,response:()=>reply(health()+'<i data-version="1-1-1"></i>')});
    await new Promise(r=>setImmediate(r));await b.advance(2000);
    assert.equal(anzahl,0);
    assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt','/teil/takt']);
    assert.equal(b.herz.getAttribute('data-zustand'),'gut');
    b.events.pagehide();
  }
});
test('Beim Seitenwechsel liefert der Kanal den ersten Takt ohne zusätzlichen Abruf',async()=>{
  for (const pfad of ['/','/einrichtung','/gespraeche','/depot','/papier/gespraeche','/papier/depot','/echt/depot']) {
    let kanal;
    class Quelle { constructor(){kanal=this;} close(){this.zu=true;} }
    const b=browser({href:'http://127.0.0.1:47410'+pfad,EventSource:Quelle,erststand:'1-1-1',takt:true});
    await b.advance(0);
    assert.ok(kanal);
    kanal.onmessage({data:health()+'<i data-version="1-1-1"></i>'});
    await b.advance(600);
    assert.equal(b.herz.getAttribute('data-zustand'),'gut');
    assert.equal(b.requests.length,0,pfad);
    b.events.pagehide();
    assert.ok(kanal.zu);
  }
});
test('Stummer, fehlender oder abgebrochener Erstkanal fällt auf einen einzelnen Takt zurück',async()=>{
  for (const art of ['stumm','fehlt','abbruch','fehler']) {
    let kanal;
    class Quelle {
      constructor(){if(art==='fehler')throw Error('kein Kanal');kanal=this;}
      close(){this.zu=true;}
    }
    const b=browser({href:'http://127.0.0.1:47410/depot',EventSource:art==='fehlt'?undefined:Quelle,
      erststand:'1-1-1',takt:true,response:()=>reply(health()+'<i data-version="1-1-1"></i>')});
    if (art==='abbruch')kanal.onerror();
    if (art==='stumm') {
      await b.advance(499);
      assert.equal(b.requests.length,0);
    }
    await b.advance(art==='stumm'?1:0);
    assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt'],art);
    assert.equal(b.herz.getAttribute('data-zustand'),'gut');
    if(kanal){
      assert.ok(kanal.zu);
      kanal.onmessage({data:health('veraltet')});
      await b.advance(500);
      assert.deepEqual(b.navigations,[]);
      assert.equal(b.requests.length,1);
    }
  }
});
test('Änderung während des Seitenaufbaus schon mit dem ersten Ereignis übernehmen',async()=>{
  let kanal;
  class Quelle { constructor(){kanal=this;} close(){} }
  const urls=['/teil/live','/teil/kopf','/teil/journal'];
  const b=browser({href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',
    takt:true,parts:3,urls,response:()=>reply(JSON.stringify({'/teil/journal':['b'.repeat(64),'neu']}))});
  kanal.onmessage({data:health()+'<i data-version="1-1-2"></i>'});
  await b.advance(0);
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/staende']);
  assert.deepEqual(b.elements.map(e=>e.html),['alt','alt','neu']);
  assert.equal(b.requests[0].options.headers['X-Teile'],urls.map(u=>u+':'+ 'a'.repeat(64)).join(','));
});
test('Erststand, echte Änderung und Wiederanschluss mit und ohne Versionslücke',async()=>{
  for(const [erst,weiter,soll] of [[7,9,[true,true]],[7,10,[true,false]],[6,9,[false,true]]]){
    let kanal,n=7;
    const vergleiche=[];
    class Quelle {constructor(){kanal=this;}close(){}}
    const takt=()=>health()+'<i data-version="1-1-1" data-teilversionen="live:'+n+'"></i>';
    const b=browser({vergleiche,href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',teilversionen:'live:'+erst,
      takt:true,parts:1,urls:['/teil/live'],response:u=>u==='/teil/takt'?reply(takt()):
        reply(JSON.stringify({'/teil/live':['b'.repeat(64),health()+'Wert '+n]}))});
    if(erst===7){
      kanal.onmessage({data:takt()});await b.advance(0);
      assert.deepEqual(vergleiche,[]);
    }
    n=8;kanal.onmessage({data:takt()});await b.advance(0);
    n=weiter;kanal.onerror();await b.advance(0);
    assert.deepEqual(vergleiche,soll);
  }
});
test('100 unveränderte Takte sparen Abrufe, eine Budgetänderung lädt nur Live',async()=>{
  let kanal;
  class Quelle {constructor(){kanal=this;}close(){}}
  const teile=n=>'live:'+n+',lage:3,instrumente?profil=papier:5';
  const urls=['/teil/live','/teil/lage?seite=papier','/teil/instrumente?profil=papier','/teil/kopf'];
  const b=browser({href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',
    teilversionen:teile('9007199254740992'),takt:true,parts:urls.length,urls,
    response:()=>reply(JSON.stringify({'/teil/live':['b'.repeat(64),health()+'Budgetpause']}))});
  const sende=async n=>{
    kanal.onmessage({data:health()+'<i data-version="1-1-1" data-teilversionen="'+teile(n)+'"></i>'});
    await b.advance(0);
  };
  for(let n=0;n<100;n++)await sende('9007199254740992');
  assert.equal(b.requests.length,0);
  await sende('9007199254740993');
  await sende('9007199254740993');
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/staende']);
  assert.equal(b.requests[0].options.headers['X-Teile'],'/teil/live:'+'a'.repeat(64));
  assert.equal(b.requests[0].options.headers['X-Teilstart'],'alt');
  assert.match(b.elements[0].html,/Budgetpause/);
});
test('Nur ein vorübergehend gesperrtes Instrument bei unveränderter Version nachlesen',async()=>{
  let kanal,gesperrt=true;
  class Quelle {constructor(){kanal=this;}close(){}}
  const papier='/teil/instrumente?profil=papier', echt='/teil/instrumente?profil=echt';
  const teile='instrumente?profil=papier:5,instrumente?profil=echt:2';
  const offen=health()+'<details class="vumeter"></details>';
  const pause=offen+'<!--INSTRUMENT-NACHLESEN-->', frei=offen+'<div class="zaehlwerk"></div>';
  const b=browser({href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',erstinhalt:[pause,offen],
    teilversionen:teile,takt:true,parts:2,urls:[papier,echt],
    response:()=>reply(JSON.stringify({[papier]:[(gesperrt?'a':'b').repeat(64),gesperrt?pause:frei]}))});
  const sende=async()=>{
    kanal.onmessage({data:health()+'<i data-version="1-1-1" data-teilversionen="'+teile+'"></i>'});
    await b.advance(0);
  };
  await sende();
  assert.equal(b.elements[0].dataset.lesepause,'');
  assert.equal(b.elements[0].dataset.ablesung,undefined);
  assert.equal(b.document.body['data-ungeklaert'],false);
  gesperrt=false;
  await sende();
  await sende();
  assert.deepEqual(b.requests.map(r=>r.options.headers['X-Teile']),[papier+':',papier+':']);
  assert.equal(b.elements[0].html,frei);
  assert.equal(b.elements[0].dataset.lesepause,undefined);
  assert.equal(b.elements[1].html,offen);
});
test('Quellwechsel während des Sammelabrufs lässt den Haltbeleg stehen und wird nachgelesen',async()=>{
  let wechsel=true;
  const ausgabe={textContent:'Halt bestätigt.'};
  const {b,mehr,quellen}=klappenprobe(url=>{
    if(url!=='/teil/staende')return reply(health());
    if(wechsel)return {ok:false,status:409,json:async()=>({wechsel:true})};
    return reply(JSON.stringify({
      '/teil/statuspanel?profil=papier':['b'.repeat(64),health()+'aktuell'],
      '/teil/klappe':['b'.repeat(64),health()+'aktuell']
    }));
  },ausgabe);
  quellen[0].sende(1);
  await b.advance(0);
  mehr.schalten(true);
  await b.advance(0);
  quellen[0].sende(2);
  await b.advance(0);
  assert.equal(b.document.body['data-ungeklaert'],false);
  assert.match(ausgabe.textContent,/^Halt bestätigt/);
  wechsel=false;
  quellen[0].sende(2);
  await b.advance(0);
  assert.match(b.elements[2].html,/aktuell/);
  assert.match(ausgabe.textContent,/^Halt bestätigt/);
});
for(const zeit of ['Mehr nach Bestätigung','Mehr während Beleg','Live im Takt'])for(const neustart of [true,false]){
  test('HTTP 409 · '+zeit+' · '+(neustart?'Dienstneustart':'Quellwechsel'),async()=>{
    const wartet=zeit==='Mehr während Beleg';
    const ausgabe={textContent:''},knopf={};
    const bestaetigt=()=>reply(health()+'<i data-nothalt="gesetzt"></i>');
    let belegen;
    const {b,mehr,quellen}=klappenprobe(url=>{
      if(url==='/not-halt')return {type:'opaqueredirect'};
      if(url==='/teil/not-halt')return wartet?new Promise(ok=>{belegen=ok;}):bestaetigt();
      if(url!=='/teil/staende')return reply(health());
      return new Response(neustart?'Dienst neu gestartet':'{"wechsel":true}',{
        status:409,headers:{'Content-Type':neustart?'text/plain; charset=utf-8':'application/json'}
      });
    },ausgabe);
    const weiter=()=>new Promise(ok=>setImmediate(ok));
    quellen[0].sende(1);
    await b.advance(0);
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    b.docEvents.submit(ereignis(form,knopf));
    await weiter();
    assert.match(ausgabe.textContent,wartet?/^Halt unbestätigt$/:/^Halt bestätigt/);
    if(zeit==='Live im Takt'){quellen[0].sende(2);}else{mehr.schalten(true);}
    await b.advance(0);
    await weiter();
    assert.equal(b.document.body['data-ungeklaert'],neustart);
    if(wartet){belegen(bestaetigt());await weiter();}
    assert.match(ausgabe.textContent,neustart?/^Halt unbestätigt$/:/^Halt bestätigt/);
    const abrufe=b.requests.filter(r=>r.url==='/teil/staende');
    assert.equal(abrufe.length,1);
    assert.equal(abrufe[0].options.headers['X-Teilstart'],'alt');
    assert.deepEqual(abrufe[0].options.headers['X-Teile'].split(',').map(p=>p.split(':')[0]),
      zeit==='Live im Takt'?['/teil/live']:['/teil/klappe','/teil/statuspanel?profil=papier']);
    assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
    assert.equal(b.requests.filter(r=>r.url==='/teil/not-halt').length,1);
  });
}
test('Teilversionen übergehen keine fällige Prüfung nach einer Lesepause',async()=>{
  let kanal;
  class Quelle {constructor(){kanal=this;}close(){}}
  const b=browser({href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',
    teilversionen:'live:7',takt:true,parts:1,urls:['/teil/live'],
    response:u=>u==='/teil/takt'?reply(health()+'<i data-version="1-1-1" data-teilversionen="live:7"></i>'):
      reply(JSON.stringify({'/teil/live':['a'.repeat(64),health()]}))});
  const sende=async()=>{
    kanal.onmessage({data:health()+'<i data-version="1-1-1" data-teilversionen="live:7"></i>'});
    await b.advance(0);
  };
  await sende();
  b.document.hidden=true;b.docEvents.visibilitychange();
  b.document.hidden=false;b.docEvents.visibilitychange();
  await b.advance(0);
  const anfrage=b.requests.find(r=>r.url==='/teil/staende');
  assert.equal(anfrage?.options.headers['X-Teile'],'/teil/live:');
});
test('Erststand spart Teilabrufe und beim nächsten Takt kommt nur die Änderung',async()=>{
  let kanal;
  class Quelle { constructor(){kanal=this;} close(){} }
  const urls=['/teil/live','/teil/kopf','/teil/journal'];
  const b=browser({EventSource:Quelle,erststand:'1-1-1',takt:true,parts:3,urls,response:u=>
    u==='/teil/takt'?reply(health()+'<i data-version="1-1-1"></i>'):
    reply(JSON.stringify({'/teil/journal':['b'.repeat(64),'neu']}))});
  await b.advance(0);
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt']);
  kanal.onmessage({data:health()+'<i data-version="1-1-2"></i>'});
  await b.advance(0);
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt','/teil/staende']);
  assert.deepEqual(b.elements.map(e=>e.html),['alt','alt','neu']);
  assert.equal(b.requests[1].options.headers['X-Teile'],urls.map(u=>u+':'+ 'a'.repeat(64)).join(','));
});
function kanalpaar(response,url='/teil/live') {
  const quellen=[];
  class Quelle {
    constructor(url){assert.equal(url,'/teil/ereignisse');quellen.push(this);}
    close(){this.zu=true;}
    sende(n){this.onmessage({data:health()+'<i data-version="1-1-'+n+'"></i>'});}
  }
  const b=browser({EventSource:Quelle,takt:true,parts:1,urls:[url],response:u=>
    u==='/teil/takt'?reply(health()+'<i data-version="1-1-1"></i>'):response()});
  return {b,quellen};
}
test('Papierdepot bestätigt erst den gemeldeten Stand und erholt sich beim gleichen Takt',async()=>{
  const url='/teil/depot?zeitraum=1m';
  const html=n=>'<span hidden data-depot-stand="'+n+'"></span>';
  let kanal,antwort='';
  class Quelle { constructor(){kanal=this;} close(){} }
  const b=browser({href:'http://127.0.0.1:47410/papier/depot',EventSource:Quelle,erststand:'1-1-1',
    takt:true,parts:1,urls:[url],response:()=>reply(antwort)});
  const feld=b.elements[0];
  feld.querySelector=s=>{
    const stand=/data-depot-stand="(\d+)"/.exec(feld.html)?.[1];
    return s==='[data-depot-stand]' && stand?{dataset:{depotStand:stand}}:null;
  };
  async function melden(n,betrieb=1){
    kanal.onmessage({data:health()+'<i data-version="1-1-'+betrieb+'" data-depot="'+n+'"></i>'});
    await b.advance(1000);
  }
  feld.innerHTML=html(1);
  await melden(1);
  assert.equal(b.requests.length,0);
  const ablesung=feld.dataset.ablesung;
  await melden(2,2);
  assert.equal(b.requests[0].url,url+'&stand=1');
  assert.equal(feld.innerHTML,html(1));
  assert.equal(feld.dataset.ablesung,ablesung);
  assert.equal(feld.dataset.lesepause,'');
  assert.equal(b.document.body['data-ungeklaert'],false);
  antwort=html(2);
  await melden(2,2);
  assert.equal(feld.innerHTML,html(2));
  assert.equal(feld.dataset.lesepause,undefined);
  assert.notEqual(feld.dataset.ablesung,ablesung);
  await melden(2,2);
  assert.equal(b.requests.length,2);
  // Die Depotversion kann wechseln, während die übrige Anzeige unverändert bleibt.
  await melden('',2);
  assert.equal(feld.dataset.lesepause,'');
  assert.equal(b.requests.length,2);
  antwort=html(3);
  await melden(3,2);
  assert.equal(feld.innerHTML,html(3));
  assert.equal(feld.dataset.lesepause,undefined);
  antwort=html(4);
  await melden(4,2);
  assert.equal(feld.innerHTML,html(4));
  await melden(5,2);
  assert.equal(feld.dataset.lesepause,'');
  assert.equal(feld.innerHTML,html(4));
  antwort=html(99)+html(5);
  await melden(5,2);
  assert.equal(feld.dataset.lesepause,'');
  assert.equal(feld.innerHTML,html(4));
  antwort=html(5);
  await melden(5,2);
  assert.equal(feld.innerHTML,html(5));
  assert.equal(feld.dataset.lesepause,undefined);
});
test('Papierdepot ohne bestätigten Erststand liest bereits beim ersten Ereignis nach',async()=>{
  let kanal;
  class Quelle { constructor(){kanal=this;} close(){} }
  const html='<span hidden data-depot-stand="7"></span>';
  const b=browser({href:'http://127.0.0.1:47410/papier/depot',EventSource:Quelle,erststand:'1-1-1',
    takt:true,parts:1,urls:['/teil/depot?zeitraum=1m'],response:()=>reply(html)});
  assert.equal(b.elements[0].dataset.ablesung,undefined);
  assert.equal(b.elements[0].dataset.lesepause,'');
  kanal.onmessage({data:health()+'<i data-version="1-1-1" data-depot="7"></i>'});
  await b.advance(0);
  assert.equal(b.elements[0].innerHTML,html);
  assert.equal(b.elements[0].dataset.lesepause,undefined);
});
test('TENTAKEL wechselt per Ereignis ohne Panelabruf und behält die offene Klappe',async()=>{
  const {b,quellen}=kanalpaar(()=>reply(health()),'/teil/statuspanel?profil=papier');
  await b.advance(0);
  const wert={},glas={},kurz={};
  const lampe={open:true,querySelector:s=>s==='.statuslampe-wert'?wert:null};
  const klein={querySelector:s=>s==='.glas'?glas:s==='span'?kurz:null};
  const id=b.document.getElementById,alle=b.document.querySelectorAll;
  b.document.getElementById=n=>n==='statuslampe-tentakel'?lampe:id(n);
  b.document.querySelectorAll=s=>s==='.tentakel'?[klein]:alle(s);
  const anzahl=b.requests.length;
  for(const [farbe,text,klasse] of [
    ['gut','Bereit','gut'],['grau','Zuletzt bereit','neutral'],
    ['bernstein','Wartet auf GPU','wartet'],['blau','Rechnet','blau'],
    ['rot','Auftrag ungeklärt','fehler'],['rot','Nicht verfügbar','fehler'],
    ['bernstein','Schließt ab','wartet'],['grau','Aus','neutral']]){
    quellen[0].onmessage({data:health()+'<i data-version="1-1-1" data-gpu="'+farbe+'|'+text+'"></i>'});
    await b.advance(0);
    assert.equal(lampe.className,'statuslampe statuslampe--'+klasse);
    assert.equal(wert.textContent,text);
    assert.equal(glas.className,'glas '+farbe);
    assert.equal(kurz.textContent,text);
    assert.equal(lampe.open,true);
    assert.equal(b.requests.length,anzahl);
  }
});
test('Ereignisse bündeln, alte Seiten verwerfen, bei Abbruch wieder abfragen',async()=>{
  let nr=0;
  const {b,quellen}=kanalpaar(()=>reply(health()+String(++nr)));
  await b.advance(0);
  const alt=quellen[0];
  alt.sende(1);
  await b.advance(0);
  assert.equal(nr,1);
  alt.sende(2);alt.sende(3);
  await b.advance(0);
  assert.equal(nr,2);
  assert.equal(b.requests.filter(r=>r.url==='/teil/takt').length,1);
  b.document.hidden=true;b.docEvents.visibilitychange();
  assert.ok(alt.zu);
  b.document.hidden=false;b.docEvents.visibilitychange();
  await b.advance(0);
  alt.sende(4);
  await b.advance(0);
  assert.equal(nr,3);
  quellen[1].onerror();
  await b.advance(0);
  assert.ok(quellen[1].zu);
  await b.advance(2000);
  assert.equal(b.requests.filter(r=>r.url==='/teil/takt').length,4);
});
test('Echtabgleich zeigt nach verspäteter Antwort den freigegebenen Knopf',async()=>{
  let nr=0,fertig;
  const frei=health()+'<button>Echtgeld abgleichen</button>';
  const {b,quellen}=kanalpaar(()=>++nr===2?new Promise(r=>{fertig=r;}):reply(frei),'/teil/echt-gateway');
  await b.advance(0);
  quellen[0].sende(2);
  await b.advance(0);
  quellen[0].sende(3);
  await b.advance(0);
  fertig(await reply(health()+'<button disabled>Echtgeld abgleichen · läuft …</button>'));
  await new Promise(r=>setImmediate(r));
  await b.advance(0);
  assert.equal(nr,3);
  assert.equal(b.elements[0].innerHTML,frei);
  assert.ok(b.requests.every(r=>!r.options.method||r.options.method==='GET'));
});
test('Während eines langsamen Abrufs folgt genau der jüngste Stand',async()=>{
  let nr=0,fertig;
  const {b,quellen}=kanalpaar(()=>++nr===2?new Promise(r=>{fertig=r;}):reply(health()+String(nr)));
  await b.advance(0);
  quellen[0].sende(2);
  await b.advance(0);
  quellen[0].sende(3);quellen[0].sende(4);
  await b.advance(0);
  assert.equal(nr,2);
  fertig(await reply(health()+'2'));
  await new Promise(r=>setImmediate(r));
  await b.advance(0);
  assert.equal(nr,3);
  quellen[0].sende(4);
  await b.advance(0);
  assert.equal(nr,3);
  await b.advance(3000);
  assert.equal(b.requests.filter(r=>r.url==='/teil/takt').length,2);
});
function formular(input={type:'time',value:'17:45',defaultValue:'17:45'}) {
  input.matches=s=>s===':autofill' && input.autofill===true;
  const status={textContent:''},classes=new Set(),knopfKlassen=new Set();
  const button={dataset:{},textContent:'Speichern',disabled:false,
    classList:{toggle:(c,an)=>an?knopfKlassen.add(c):knopfKlassen.delete(c)}};
  return {dataset:{},input,status,button,classes,knopfKlassen,
    querySelectorAll:()=>[input],querySelector:s=>s==='[data-speicherstand]'?status:button,
    classList:{toggle:(c,an)=>an?classes.add(c):classes.delete(c)}};
}
function ereignis(target,submitter){return {target,submitter,preventDefault(){this.verhindert=true;}};}
test('NOT-HALT bleibt beim Sprung zum Journal erreichbar und kehrt beim Hochscrollen zurück',()=>{
  const b=browser({takt:true,href:'http://127.0.0.1:47410/aufgaben#journal'});
  assert.equal(b.beobachter.length,1);
  const {ziel,melden}=b.beobachter[0];
  // Auf der kurzen Seite ragt der Hinweistext unter dem bereits verdeckten Taster noch ins Fenster.
  function stand(vorTafel,unterTaster){
    const bottom=ziel===b.hinweis?vorTafel:unterTaster;
    return {isIntersecting:bottom>=0,boundingClientRect:{bottom}};
  }
  const oben=stand(16,192.5), journal=stand(-173,3.5);
  melden([oben,journal]);
  assert.ok(b.haltKlassen.has('abgesetzt'));
  melden([journal,oben]);
  assert.ok(!b.haltKlassen.has('abgesetzt'));
  assert.equal(b.requests.length,0);
});
test('Aufgaben übernehmen keinen Serverstand über eine bearbeitete Eingabe',async()=>{
  const f=formular({type:'text',value:'',defaultValue:''});
  const b=browser({parts:1,urls:['/teil/aufgaben'],forms:[f],
    response:u=>reply(u==='/teil/aufgaben'?'neue Aufgaben':health())});
  const teil=b.elements[0];
  const query=teil.querySelectorAll.bind(teil);
  teil.querySelectorAll=s=>s==='form[data-aenderungen]'?[f]:query(s);
  teil.contains=e=>e===f.input;
  f.input.matches=s=>s.includes('input');
  b.document.activeElement=f.input;
  await b.advance(2000);
  assert.equal(teil.innerHTML,'alt');
  b.document.activeElement=null;
  f.input.value='U12345';
  f.input.closest=()=>f;
  b.docEvents.input({target:f.input});
  await b.advance(5000);
  assert.equal(teil.innerHTML,'alt');
  f.input.value='';
  await b.advance(5000);
  assert.equal(teil.innerHTML,'neue Aufgaben');
});
test('Papierprüfungen überschreiben beim Bearbeiten keine Geldbewegung',async()=>{
  const f=formular({type:'text',value:'',defaultValue:''});
  f.contains=e=>e===f.input;
  const b=browser({parts:1,urls:['/teil/papierpruefungen'],forms:[f],geldbewegung:f,
    response:u=>reply(u==='/teil/papierpruefungen'?'neuer Papierstand':health())});
  b.document.activeElement=f.input;
  await b.advance(2000);
  assert.equal(b.elements[0].innerHTML,'alt');
  f.input.value='125,00';
  b.docEvents.input({target:Object.assign(f.input,{closest:()=>f})});
  b.document.activeElement=null;
  await b.advance(2000);
  assert.equal(b.elements[0].innerHTML,'alt');
  f.input.value='';
  b.docEvents.input({target:f.input});
  await b.advance(2000);
  assert.equal(b.elements[0].innerHTML,'neuer Papierstand');
});
for(const [url,id] of [
  ['/teil/papierpruefungen','ibkr-abgleich-details-knopf'],
  ['/teil/quellen','quellen-manuell-knopf']
])test(url+' behält beim Aktualisieren den Fokus auf der Klappe',async()=>{
  const b=browser({parts:1,urls:[url],
    response:u=>reply(u===url?'<summary id="'+id+'">Stand neu</summary>':health())});
  b.elements[0].innerHTML='<summary id="'+id+'">Stand alt</summary>';
  const vorher=b.document.getElementById(id);
  b.document.activeElement=vorher;
  await b.advance(2000);
  const nachher=b.document.getElementById(id);
  assert.notEqual(nachher,vorher);
  assert.equal(b.document.activeElement,nachher);
  assert.equal(nachher.focusOptionen.preventScroll,true);
});
test('Papierprüfungen versetzen den Fokus nicht auf ein fehlendes oder blockiertes Ziel',async()=>{
  const id='papierabgleich-hilfe-knopf';
  for(const html of ['Stand neu','<button id="'+id+'" disabled>Warten</button>','<a id="'+id+'" hidden>Verdeckt</a>']){
    const b=browser({parts:1,urls:['/teil/papierpruefungen'],
      response:u=>reply(u==='/teil/papierpruefungen'?html:health())});
    b.elements[0].innerHTML='<button id="'+id+'">Stand alt</button>';
    b.document.activeElement=b.document.getElementById(id);
    await b.advance(2000);
    assert.equal(b.document.activeElement,b.document.body);
  }
});
test('Papierprüfungen lassen den Fokus außerhalb ihres Abschnitts',async()=>{
  const id='ibkr-abgleich-details-knopf';
  const b=browser({parts:1,urls:['/teil/papierpruefungen'],
    response:u=>reply(u==='/teil/papierpruefungen'?'<summary id="'+id+'">Stand neu</summary>':health())});
  const ausserhalb={id};
  b.document.activeElement=ausserhalb;
  await b.advance(2000);
  assert.equal(b.document.activeElement,ausserhalb);
  assert.equal(b.document.getElementById(id).focusOptionen,undefined);
});
for(const id of ['papier-ki-budget','grenzen','taetigkeit','zeitplan']){
  test('Sprungziel '+id+' beachtet die Betriebsleiste einmal nach dem Nachladen und lässt Eingaben in Ruhe',async()=>{
    for(const liveKopf of [true,false]){
      for(const art of [null,'wheel','keydown','pointerdown','touchstart']){
        const spruenge=[];
        let hoehe=175;
        const leiste={position:'sticky',getBoundingClientRect:()=>({height:hoehe})};
        const ziel={style:{},scrollIntoView(o){spruenge.push([o.block,this.style.scrollMarginTop]);}};
        const sprung={id,ziel,leiste,kopf:liveKopf?leiste:null};
        const b=browser({takt:true,sprung,href:'http://127.0.0.1:47410/papier/#'+id,
          response:()=>reply(health()+'<i data-version="1-1-1"></i>')});
        assert.deepEqual(spruenge,[['start','183px']]);
        hoehe=218.5;
        if(art)b.events[art]();
        await b.advance(0);
        await b.advance(2000);
        assert.deepEqual(spruenge,art?[['start','183px']]:[['start','183px'],['start','227px']]);
      }
    }
  });
}
test('Papiergeld behält den Tastaturfokus auf Budgethilfe und Links nur bei weiterhin vorhandenem Ziel',async()=>{
  for(const [tag,id] of [['summary','papier-ki-budget-erklaerung'],['a','papier-ki-budget-journal'],
    ['a','papier-ki-budget-grenzen'],['a','papier-depot-details']]){
    let version=0;
    const b=browser({takt:true,parts:1,urls:['/teil/live'],response:u=>{
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+(++version)+'"></i>');
      return reply(health()+(version===3?'':('<'+tag+' id="'+id+'">Stand '+version+'</'+tag+'>')));
    }});
    await b.advance(0);
    const alt=b.document.getElementById(id);
    b.document.activeElement=alt;
    await b.advance(2000);
    const neu=b.document.getElementById(id);
    assert.notEqual(neu,alt);
    assert.equal(b.document.activeElement,neu,id);
    assert.equal(neu.focusOptionen.preventScroll,true);
    await b.advance(2000);
    assert.equal(b.document.activeElement,b.document.body);
    const ausserhalb={id};
    b.document.activeElement=ausserhalb;
    await b.advance(2000);
    assert.equal(b.document.activeElement,ausserhalb);
  }
});
test('Ändern und Zurücksetzen zeigen genau den Speicherbedarf; Verlassen warnt',()=>{
  const f=formular(),b=browser({forms:[f]});
  assert.ok(!f.classes.has('ungespeichert'));
  f.input.value='18:05';b.docEvents.input({target:Object.assign(f.input,{closest:()=>f})});
  assert.match(f.status.textContent,/Noch nicht gespeichert/);
  assert.ok(f.classes.has('ungespeichert'));
  assert.equal(f.button.textContent,'Änderungen speichern');
  assert.ok(f.knopfKlassen.has('primaer'));
  const weg=ereignis();b.events.beforeunload(weg);assert.equal(weg.verhindert,true);
  f.input.value='17:45';b.docEvents.change({target:Object.assign(f.input,{closest:()=>f})});
  assert.ok(!f.classes.has('ungespeichert'));
  assert.equal(f.button.textContent,'Speichern');
  assert.ok(!f.knopfKlassen.has('primaer'));
  const bleibt=ereignis();b.events.beforeunload(bleibt);assert.ok(!bleibt.verhindert);
});
test('Zeitplan trennt Nur speichern und Einschalten auch während der Eingabe',()=>{
  const f=formular();
  f.id='zeitplan-formular';
  f.button.textContent='Nur speichern · Zeitplan bleibt aus';
  const b=browser({forms:[f]});
  for(const [wert,neu] of [['08:05',true],['17:45',false]]){
    f.input.value=wert;
    b.docEvents.input({target:Object.assign(f.input,{closest:()=>f})});
    assert.equal(f.button.textContent,'Nur speichern · Zeitplan bleibt aus');
    assert.equal(f.knopfKlassen.has('primaer'),neu);
    assert.equal(f.status.textContent,neu?'Noch nicht gespeichert.':'Keine Änderungen.');
  }
});
test('Ein automatisch gefülltes Feld allein blockiert keinen Seitenwechsel',()=>{
  const f=formular({type:'password',value:'automatisch',defaultValue:'',autofill:true});
  const b=browser({forms:[f]});
  b.docEvents.input({target:Object.assign(f.input,{closest:()=>f})});
  const weg=ereignis();b.events.beforeunload(weg);
  assert.ok(!weg.verhindert);
  assert.ok(!f.classes.has('ungespeichert'));
});
function kiFormular(){
  const formularKlassen=new Set(),knopfKlassen=new Set();
  const status={},kostenstand={},knopf={textContent:'KI-Einstellungen speichern',disabled:false,
    classList:{toggle:(c,an)=>an?knopfKlassen.add(c):knopfKlassen.delete(c)}};
  const limit=defaultValue=>({type:'number',value:defaultValue,defaultValue,validity:{valid:true}});
  const auswahl=value=>({type:'select-one',value,options:[{value,defaultSelected:true},{value:'andere'}]});
  const elements={'dachs-modell':auswahl('dachs'), 'maus-modell':auswahl('maus'), 'neuro-empfaenger':auswahl('aus'),
    'dachs-aufrufe':limit('1'),'maus-aufrufe':limit('1'),'gemini-aufrufe':limit('1'),'neuro-aufrufe':limit('1')};
  const werte=['0,05 €','1,50 €','18,25 €'], frei=['0 €','0 €','0 €'];
  const zeilen={};
  for(const wer of ['dachs','maus','gemini','neuro']){
    const basis={},unbekannt={},zellen=[{},{},{}];
    const tabellen={standard:[frei,werte,['0,10 €','3,00 €','36,50 €']],aus:[frei,frei],maus:[frei,werte],beide:[frei,null]};
    if(wer==='maus')tabellen.standard=[frei,null];
    if(wer==='gemini')tabellen.standard=[frei,frei,frei];
    zeilen[wer]={dataset:{kostenlimit:wer+'-aufrufe'},basis,unbekannt,zellen,
      getAttribute:a=>JSON.stringify(tabellen[a.replace('data-kosten-','')]),
      querySelector:s=>s==='[data-kostenbasis]'?basis:unbekannt,querySelectorAll:()=>zellen};
  }
  const f={dataset:{kiEinstellungen:''},action:'/ki-einstellungen',elements,zeilen,status,kostenstand,knopf,knopfKlassen,
    classList:{toggle:(c,an)=>an?formularKlassen.add(c):formularKlassen.delete(c)},
    querySelector:s=>s==='[data-speicherstand]'?status:s==='[data-kostenstand]'?kostenstand:knopf,
    querySelectorAll:s=>s==='[data-kostenlimit]'?Object.values(zeilen):Object.values(elements)};
  Object.values(elements).forEach(e=>{e.closest=()=>f;});
  return f;
}
test('Aufrufgrenzen, Modell und Empfänger ändern die Kostenvorschau sofort',()=>{
  const f=kiFormular(),b=browser({forms:[f]});
  const setze=(name,value)=>{const i=f.elements[name];i.value=value;b.docEvents.input({target:i});};
  const kosten=(wer)=>f.zeilen[wer].zellen.map(z=>z.textContent);
  assert.equal(f.zeilen.maus.unbekannt.hidden,false);
  assert.deepEqual(kosten('neuro'),['0 €','0 €','0 €']);
  setze('dachs-aufrufe','2');
  assert.deepEqual(kosten('dachs'),['0,10 €','3,00 €','36,50 €']);
  assert.equal(f.knopf.textContent,'Änderungen speichern');
  assert.ok(f.knopfKlassen.has('primaer'));
  assert.match(f.kostenstand.textContent,/Kostenvorschau für ungespeicherte/);
  setze('dachs-modell','andere');
  assert.equal(f.zeilen.dachs.unbekannt.hidden,false);
  assert.equal(f.zeilen.dachs.basis.hidden,true);
  setze('dachs-aufrufe','0');
  assert.deepEqual(kosten('dachs'),['0 €','0 €','0 €']);
  setze('neuro-empfaenger','maus');
  assert.deepEqual(kosten('neuro'),['0,05 €','1,50 €','18,25 €']);
  setze('neuro-empfaenger','beide');
  assert.equal(f.zeilen.neuro.unbekannt.hidden,false);
  setze('gemini-aufrufe','2');
  assert.deepEqual(kosten('gemini'),['0 €','0 €','0 €']);
  setze('dachs-aufrufe','1');setze('dachs-modell','dachs');setze('neuro-empfaenger','aus');setze('gemini-aufrufe','1');
  assert.equal(f.knopf.textContent,'KI-Einstellungen speichern');
  assert.ok(!f.knopfKlassen.has('primaer'));
  assert.match(f.kostenstand.textContent,/gespeicherte Einstellungen/);
});
test('Fehlgeschlagenes KI-Speichern behält den Entwurf und erlaubt die Wiederholung',async()=>{
  const f=kiFormular();let gelingt=false;
  const b=browser({forms:[f],response:url=>url!=='/ki-einstellungen'?reply(health()):Promise.resolve(gelingt
    ? {ok:true,redirected:true,url:'http://127.0.0.1:47410/einrichtung?m=ki_einstellungen_gespeichert'}
    : {ok:false,status:409})});
  const input=f.elements['dachs-aufrufe'];input.value='2';b.docEvents.input({target:input});
  const entwurf=ereignis(f,f.knopf);b.docEvents.submit(entwurf);
  assert.ok(entwurf.verhindert);
  assert.ok(f.knopf.disabled);
  await new Promise(r=>setImmediate(r));
  assert.ok(!f.knopf.disabled);
  assert.ok(f.knopfKlassen.has('primaer'));
  assert.equal(input.value,'2');
  assert.match(f.status.textContent,/Update läuft/);
  assert.equal(b.requests[0].options.body.get('dachs-aufrufe'),'2');
  gelingt=true;b.docEvents.submit(ereignis(f,f.knopf));
  await new Promise(r=>setImmediate(r));
  assert.deepEqual(b.navigations,['http://127.0.0.1:47410/einrichtung?m=ki_einstellungen_gespeichert#ki-einstellungen']);
});
const budgetElement=()=>({events:{},hidden:true,disabled:true,textContent:'',addEventListener(n,f){this.events[n]=f;}});
const budgetAuswahl=(value,verfahren)=>({...budgetElement(),value,
  get selectedOptions(){return this.value?[{dataset:{verfahren:verfahren[this.value]}}]:[];}});
function budgetFormular(schluessel,verfahren='windows-hello',kennung='11'){
  const element=budgetElement;
  const ids={'ki-budget-vorbereiten':element(),'ki-budget-bestaetigen':element(),
    'ki-budget-vorschlag':element(),'ki-budget-status':element()};
  if(schluessel){
    ids['ki-budget-freigabe']=budgetAuswahl(kennung,{'11':'windows-hello','22':'sicherheitsschluessel'});
  }else{
    ids['ki-budget-verfahren']={...element(),value:verfahren};
    ids['ki-budget-pin']=element();
  }
  const eingaben=schluessel?Object.entries({'dachs-papier':'13,00','dachs-echt':'5,50','maus-papier':'20,00','maus-echt':'0,00'})
    .map(([name,value])=>({name,value})):[];
  const zeilen=['dachs','maus'].map(wer=>({rest:{},querySelector(){return this.rest;},
    querySelectorAll:()=>eingaben.filter(e=>e.name.startsWith(wer))}));
  const f={...element(),dataset:{kiBudget:''},querySelectorAll:s=>s==='input'?eingaben:zeilen};
  ids['ki-budget']={dataset:{token:'lokaler-token',deckel:'2000',schluessel:String(schluessel)},querySelector:()=>f};
  const nachweis=(registrieren,optionen)=>({type:'public-key',
    authenticatorAttachment:verfahren==='windows-hello'?'platform':'cross-platform',
    rawId:registrieren?Uint8Array.of(17):optionen.allowCredentials[0].id,
    response:{clientDataJSON:Uint8Array.of(16),...(registrieren?{attestationObject:Uint8Array.of(18)}:
      {authenticatorData:Uint8Array.of(19),signature:Uint8Array.of(20)})}});
  const aufrufe=[];
  const credentials={
    create:async({publicKey})=>{aufrufe.push(publicKey);return nachweis(true,publicKey);},
    get:async({publicKey})=>{aufrufe.push(publicKey);return nachweis(false,publicKey);}
  };
  return {ids,f,eingaben,aufrufe,credentials,verfahren,kennung};
}
for(const fall of ['bestätigt','anderer Ursprung','abgebrochen','Windows Hello','falsche Kennung','falsche Anfrage']){
  test('Echtgeld-Erstfreigabe · '+fall,async()=>{
    const knopf=budgetElement(),status=budgetElement(),f={...budgetElement(),isConnected:true,
      elements:{t:{value:'lokaler-token'},freigabe:{value:'22'},bindung:{value:'stand'}},
      querySelector:s=>s==='button[type=submit]'?knopf:s==='[role=status]'?status:null};
    const budget={ids:{},erstfreigabe:f,credentials:{get:async({publicKey})=>{
      assert.equal(publicKey.userVerification,'required');
      assert.equal(publicKey.rpId,'localhost');
      assert.deepEqual([...publicKey.allowCredentials[0].id],[34]);
      if(fall==='abgebrochen')throw {name:'NotAllowedError'};
      return {type:'public-key',authenticatorAttachment:fall==='Windows Hello'?'platform':'cross-platform',
        rawId:Uint8Array.of(fall==='falsche Kennung'?17:34),
        response:{clientDataJSON:[1],authenticatorData:[2],signature:[3]}};
    }}};
    const href=fall==='anderer Ursprung'?'http://127.0.0.1:47410/aufgaben/erstfreigabe':'http://localhost:47410/aufgaben/erstfreigabe';
    const b=browser({budget,href,response:url=>url.endsWith('/anfrage')
      ?Promise.resolve({ok:true,json:async()=>({art:'bestaetigen',verfahren:'sicherheitsschluessel',
          challenge:'01'.repeat(32),kennung:fall==='falsche Anfrage'?'11':'22'})}):reply('Gespeichert.')});
    assert.equal(b.requests.length,0);
    if(fall==='anderer Ursprung'){
      assert.ok(knopf.disabled);
      assert.equal(f.events.submit,undefined);
      return;
    }
    assert.ok(!knopf.disabled);
    await Promise.all([f.events.submit(ereignis(f)),f.events.submit(ereignis(f))]);
    assert.equal(b.requests[0].url,'/echt/erstfreigabe/anfrage');
    assert.deepEqual(Object.fromEntries(b.requests[0].options.body),{t:'lokaler-token',freigabe:'22',bindung:'stand'});
    if(fall==='bestätigt'){
      assert.equal(b.requests.length,2);
      assert.equal(b.requests[1].url,'/echt/erstfreigabe/antwort');
      assert.deepEqual(Object.fromEntries(b.requests[1].options.body),
        {t:'lokaler-token',kennung:'22',clientdaten:'01',authentifikatordaten:'02',signatur:'03'});
      assert.deepEqual(b.navigations,[href]);
    }else{
      assert.equal(b.requests.length,1);
      assert.equal(b.navigations.length,0);
      assert.ok(!knopf.disabled && status.textContent);
    }
  });
}
function budgetBrowser(budget, registrieren){
  return browser({budget,href:'http://localhost:47410/echt/ki-budget',response:url=>url.endsWith('/anfrage')
    ? Promise.resolve({ok:true,json:async()=>({art:registrieren?'registrieren':'bestaetigen',verfahren:budget.verfahren,challenge:'22'.repeat(32),
      kennung:budget.kennung,meldung:'Dachs Papiergeld 13,00 €, Echtgeld 5,50 €'})}):reply('Gespeichert.')});
}
test('KI-Budget verlangt den sichtbaren Vorschlag und verwirft ihn beim Bearbeiten',async()=>{
  const budget=budgetFormular(true),b=budgetBrowser(budget,false);
  const {f,ids,eingaben,aufrufe}=budget;
  const bestaetigen=ids['ki-budget-bestaetigen'];
  assert.equal(b.requests.length,0);
  await f.events.submit(ereignis(f));
  assert.equal(b.requests.length,1);
  assert.deepEqual(Object.fromEntries(b.requests[0].options.body),{
    t:'lokaler-token','dachs-papier':'1300','dachs-echt':'550','maus-papier':'2000','maus-echt':'0',freigabe:'11'
  });
  assert.equal(aufrufe.length,0);
  assert.equal(ids['ki-budget-vorschlag'].hidden,false);
  assert.match(ids['ki-budget-vorschlag'].textContent,/Echtgeld 5,50 €/);
  eingaben[1].value='5,55';f.events.input();
  assert.equal(ids['ki-budget-vorschlag'].hidden,true);
  assert.equal(bestaetigen.disabled,true);
  await bestaetigen.events.click();
  assert.equal(b.requests.length,1);
  await f.events.submit(ereignis(f));
  await bestaetigen.events.click();
  assert.equal(b.requests.at(-1).url,'/echt/ki-budget/antwort');
  assert.equal(b.requests.at(-1).options.body.get('signatur'),'14');
  assert.equal(aufrufe[0].rpId,'localhost');
  assert.equal(aufrufe[0].userVerification,'required');
  assert.match(ids['ki-budget-status'].textContent,/gespeichert/);
});
test('Jeder aktive Schlüssel kann das KI-Budget allein bestätigen',async()=>{
  for(const [kennung,verfahren,byte,intern] of [['11','windows-hello',17,true],['22','sicherheitsschluessel',34,false]]){
    const budget=budgetFormular(true,verfahren,kennung),b=budgetBrowser(budget,false);
    await budget.f.events.submit(ereignis(budget.f));
    assert.equal(b.requests[0].options.body.get('freigabe'),kennung);
    await budget.ids['ki-budget-bestaetigen'].events.click();
    assert.equal(budget.aufrufe.length,1);
    assert.deepEqual(Array.from(budget.aufrufe[0].allowCredentials[0].id),[byte]);
    assert.equal(Boolean(budget.aufrufe[0].allowCredentials[0].transports),intern);
    assert.equal(b.requests.at(-1).options.body.get('kennung'),kennung);
  }
});
test('Eine Sicherheitsanfrage für einen anderen Budgetschlüssel öffnet keinen Dialog',async()=>{
  const budget=budgetFormular(true),b=budgetBrowser(budget,false);
  budget.kennung='22';
  await budget.f.events.submit(ereignis(budget.f));
  assert.equal(budget.ids['ki-budget-bestaetigen'].hidden,true);
  assert.equal(budget.aufrufe.length,0);
  assert.match(budget.ids['ki-budget-status'].textContent,/passt nicht zur Auswahl/);
});
test('KI-Budget richtet den Betriebsschlüssel erst nach ausdrücklicher Bestätigung ein',async()=>{
  for(const [verfahren,attachment] of [['windows-hello','platform'],['sicherheitsschluessel','cross-platform']]){
    const budget=budgetFormular(false,verfahren),b=budgetBrowser(budget,true);
    const {f,ids,aufrufe}=budget;
    assert.equal(b.requests.length,0);
    await f.events.submit(ereignis(f));
    assert.deepEqual(Object.fromEntries(b.requests[0].options.body),{t:'lokaler-token',verfahren});
    assert.equal(aufrufe.length,0);
    await ids['ki-budget-bestaetigen'].events.click();
    assert.equal(aufrufe[0].authenticatorSelection.authenticatorAttachment,attachment);
    assert.equal(aufrufe[0].authenticatorSelection.userVerification,'required');
    assert.equal(b.requests.at(-1).options.body.get('attestierung'),'12');
    assert.deepEqual(b.navigations,['http://localhost:47410/echt/ki-budget']);
  }
});
function schluesselverwaltung({bisher='',abbruchBei=null}={}){
  const budget=budgetFormular(true),ids=budget.ids;
  const prefix='ki-budget-schluessel-';
  for(const name of ['pin','vorbereiten','bestaetigen','abbrechen','vorschlag','status']){
    ids[prefix+name]=budgetElement();
  }
  const f=ids['ki-budget-schluesselformular']=budgetElement();
  ids[prefix+'verfahren']={...budgetElement(),value:'sicherheitsschluessel'};
  ids[prefix+'bisher']={...budgetElement(),value:bisher,required:Boolean(bisher)};
  ids[prefix+'freigabe']=budgetAuswahl('11',{'11':'windows-hello','22':'sicherheitsschluessel'});
  const credential=(publicKey,registrieren)=>{
    const rawId=registrieren?Uint8Array.of(51):publicKey.allowCredentials[0].id;
    budget.aufrufe.push({publicKey,registrieren});
    if(!registrieren&&rawId[0]===abbruchBei){
      throw Object.assign(new Error('Abbruch'),{name:'NotAllowedError'});
    }
    return {
      type:'public-key',rawId,
      authenticatorAttachment:rawId[0]===17?'platform':'cross-platform',
      response:{
        clientDataJSON:Uint8Array.of(16),
        ...(registrieren?{attestationObject:Uint8Array.of(18)}:
          {authenticatorData:Uint8Array.of(19),signature:Uint8Array.of(20)})
      }
    };
  };
  budget.credentials={
    create:async({publicKey})=>credential(publicKey,true),
    get:async({publicKey})=>credential(publicKey,false)
  };
  const antwort=wert=>Promise.resolve({ok:true,json:async()=>wert});
  const pfad='/echt/ki-budget/schluessel';
  const b=browser({budget,href:'http://localhost:47410/echt/ki-budget',response:url=>{
    if(url===pfad+'/anfrage')return antwort({art:'registrieren',verfahren:'sicherheitsschluessel',
      challenge:'11'.repeat(32),meldung:'Neuen Schlüssel registrieren.'});
    if(url===pfad+'/registrierung')return antwort({meldung:'Aktiven und neuen Schlüssel bestätigen.',
      freigabe:{art:'bestaetigen',verfahren:'windows-hello',kennung:'11',challenge:'22'.repeat(32)},
      besitz:{art:'bestaetigen',verfahren:'sicherheitsschluessel',kennung:'33',challenge:'33'.repeat(32)}});
    return reply('Schlüsseländerung gespeichert.');
  }});
  return {budget,b,f,knopf:ids[prefix+'bestaetigen'],status:ids[prefix+'status'],pfad};
}
test('Schlüsselverwaltung übermittelt erst nach getrennten Prüfungen beide Nachweise',async()=>{
  const {budget,b,f,knopf,status,pfad}=schluesselverwaltung();
  await f.events.submit(ereignis(f));
  assert.deepEqual(Object.fromEntries(b.requests[0].options.body),{
    t:'lokaler-token',bisher:'',freigabe:'11',verfahren:'sicherheitsschluessel'
  });
  assert.equal(knopf.textContent,'Neuen Schlüssel registrieren');
  assert.equal(budget.aufrufe.length,0);
  await knopf.events.click();
  assert.equal(b.requests[1].url,pfad+'/registrierung');
  assert.equal(b.requests[1].options.body.get('attestierung'),'12');
  assert.equal(knopf.textContent,'Mit aktivem Schlüssel freigeben');
  assert.equal(budget.aufrufe.length,1);
  await knopf.events.click();
  assert.equal(b.requests.length,2);
  assert.equal(knopf.textContent,'Besitz des neuen Schlüssels bestätigen');
  assert.equal(budget.aufrufe.length,2);
  await knopf.events.click();
  assert.equal(budget.aufrufe.length,3);
  assert.deepEqual(budget.aufrufe.map(x=>x.registrieren),[true,false,false]);
  assert.equal(budget.aufrufe[0].publicKey.authenticatorSelection.userVerification,'required');
  for(const {publicKey} of budget.aufrufe.slice(1))assert.equal(publicKey.userVerification,'required');
  assert.deepEqual(budget.aufrufe.slice(1).map(x=>x.publicKey.allowCredentials[0].id[0]),[17,51]);
  assert.equal(b.requests[2].url,pfad+'/antwort');
  assert.deepEqual(Object.fromEntries(b.requests[2].options.body),{
    t:'lokaler-token',
    'freigabe-clientdaten':'10','freigabe-kennung':'11','freigabe-authentifikatordaten':'13','freigabe-signatur':'14',
    'besitz-clientdaten':'10','besitz-kennung':'33','besitz-authentifikatordaten':'13','besitz-signatur':'14'
  });
  assert.match(status.textContent,/gespeichert/);
  assert.deepEqual(b.navigations,['http://localhost:47410/echt/ki-budget']);
});
test('Der zu ersetzende Schlüssel darf freigeben; abgebrochener Besitznachweis speichert nichts',async()=>{
  const {budget,b,f,knopf,status}=schluesselverwaltung({bisher:'11',abbruchBei:51});
  await f.events.submit(ereignis(f));
  assert.equal(b.requests[0].options.body.get('bisher'),'11');
  assert.equal(b.requests[0].options.body.get('freigabe'),'11');
  await knopf.events.click();
  await knopf.events.click();
  await knopf.events.click();
  assert.equal(budget.aufrufe.length,3);
  assert.equal(b.requests.length,2);
  assert.equal(knopf.disabled,true);
  assert.equal(knopf.hidden,true);
  assert.match(status.textContent,/abgebrochen/);
  assert.deepEqual(b.navigations,[]);
});
test('Gespeicherter Fehlerentwurf und ungültige Felder bleiben als unerledigt sichtbar',()=>{
  const f=formular();f.dataset.entwurf='ja';const b=browser({forms:[f]});
  assert.match(f.status.textContent,/Noch nicht gespeichert/);
  b.docEvents.invalid({target:Object.assign(f.input,{closest:()=>f})});
  assert.match(f.status.textContent,/markierte Feld/);
});
test('Eigenes Speichern nutzt den angeklickten Knopf; fremde Eingaben brauchen Entscheidung',async()=>{
  const f=formular(),g=formular();g.input.value='19:00';
  let zustimmen=false;const b=browser({forms:[f,g],confirm:()=>zustimmen});
  b.docEvents.input({target:Object.assign(g.input,{closest:()=>g})});
  const abbruch=ereignis(f,f.button);b.docEvents.submit(abbruch);
  assert.equal(abbruch.verhindert,true);assert.ok(!f.button.dataset.gesendet);
  zustimmen=true;
  const anderer={dataset:{},textContent:'Speichern und einschalten',disabled:false};
  const ok=ereignis(f,anderer);b.docEvents.submit(ok);await b.advance(0);
  assert.ok(!ok.verhindert);assert.equal(anderer.disabled,true);assert.equal(f.button.disabled,false);
  const verlassen=ereignis();b.events.beforeunload(verlassen);assert.ok(!verlassen.verhindert);
});
test('Ein ZIP-Download lässt den Exportknopf für den nächsten Export bedienbar',async()=>{
  const f=formular(),b=browser();
  f.dataset.download='';
  for (let i=0;i<2;i++) {
    const exportieren=ereignis(f,f.button);b.docEvents.submit(exportieren);
    await b.advance(0);
    assert.ok(!exportieren.verhindert);
    assert.equal(f.button.disabled,false);
    assert.equal(f.button.dataset.gesendet,undefined);
  }
});
test('Neustart verwirft ungespeicherte Zugangsdaten nicht automatisch',async()=>{
  const f=formular({type:'password',value:'nur-im-formular',defaultValue:''});
  const b=browser({forms:[f],response:()=>reply(health('neu'))});
  b.docEvents.input({target:Object.assign(f.input,{closest:()=>f})});await b.advance(0);
  assert.deepEqual(b.navigations,[]);assert.equal(b.reconnect.hidden,false);
  assert.equal(b.reconnectLink.href,'/einrichtung#update');
  assert.match(b.banner.textContent,/ungespeicherten Eingaben/);
  const speichern=ereignis(f,f.button);b.docEvents.submit(speichern);
  assert.equal(speichern.verhindert,true);
  assert.equal(f.input.value,'nur-im-formular');
  const weg=ereignis();b.events.beforeunload(weg);assert.equal(weg.verhindert,true);
  f.input.value='';await b.advance(2000);assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('NOT-HALT sendet einmal trotz offener Eingabe und wartet auf Dienstbeleg',async()=>{
  for (const wert of ['gesetzt','offen','frei','offline']) {
    const f=formular({type:'text',value:'Entwurf',defaultValue:''});
    const b=browser({forms:[f],confirm:()=>{throw Error('Rückfrage')},response:u=>{
      if(u==='/not-halt')return {type:'opaqueredirect'};
      if(wert==='offline')throw Error('offline');
      return reply(health()+'<i data-nothalt="'+wert+'"></i>');
    }});
    const ausgabe={},knopf={},form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const e=ereignis(form,knopf);
    b.docEvents.submit(e);b.docEvents.submit(e);
    assert.ok(e.verhindert);assert.equal(ausgabe.textContent,'Halt unbestätigt');
    await b.advance(0);assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
    assert.equal(ausgabe.textContent.startsWith('Halt bestätigt'),wert==='gesetzt');
    assert.equal(f.input.value,'Entwurf');assert.deepEqual(b.navigations,[]);
  }
});
function klappenprobe(response,haltausgabe){
  const teil=()=>({tagName:'DETAILS',open:false,addEventListener(n,f){this[n]=f;},
    schalten(auf){this.open=auf;this.toggle();}});
  const fach=teil(),mehr=teil(),quellen=[];
  mehr.querySelectorAll=s=>s==='[data-lesefach]'?[fach]:[];
  class Quelle {
    constructor(){quellen.push(this);}
    close(){this.zu=true;}
    sende(n){this.onmessage({data:health()+'<i data-version="1-1-'+n+'"></i>'});}
  }
  const urls=['/teil/live','/teil/klappe','/teil/statuspanel?profil=papier','/teil/chronik?profil=papier'];
  const b=browser({href:'http://127.0.0.1:47410/papier/',EventSource:Quelle,erststand:'1-1-1',
    takt:true,parts:urls.length,urls,mehr,fach,haltausgabe,response});
  return {b,mehr,fach,quellen};
}
for(const takt of ['gleicher Start','HTTP 503','Verbindungsfehler','fremder Start'])
test('Kanalverlust und Haltbeleg beim folgenden HTTP-Takt · '+takt,async()=>{
  for(const bestaetigt of [false,true]){
    let lesen;
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const {b,quellen}=klappenprobe(u=>{
      if(u==='/not-halt')return {type:'opaqueredirect'};
      if(u==='/teil/not-halt')return new Promise(ok=>{lesen=ok;});
      if(u==='/teil/staende')return reply('{}');
      assert.equal(u,'/teil/takt');
      if(takt==='HTTP 503')return {ok:false,status:503};
      if(takt==='Verbindungsfehler')throw Error('offline');
      return reply(health(takt==='fremder Start'?'neu':'alt')+'<i data-version="1-1-1"></i>');
    },ausgabe);
    quellen[0].sende(1);
    await b.advance(0);
    b.docEvents.submit(ereignis(form,knopf));
    const weiter=()=>new Promise(ok=>setImmediate(ok));
    await weiter();
    const beleg=()=>lesen(reply(health()+'<i data-nothalt="gesetzt"></i>'));
    if(bestaetigt){beleg();await weiter();}
    const vorher=ausgabe.textContent;
    assert.equal(vorher.startsWith('Halt bestätigt'),bestaetigt);
    quellen[0].onerror();
    assert.equal(b.document.body['data-ungeklaert'],false);
    assert.equal(ausgabe.textContent,vorher);
    await b.advance(0);
    const erwartet=takt==='gleicher Start'?vorher:'Halt unbestätigt';
    assert.equal(ausgabe.textContent,erwartet);
    if(!bestaetigt){beleg();await weiter();}
    assert.deepEqual(b.requests.map(r=>r.url).filter(u=>u!=='/teil/staende'),
      ['/not-halt','/teil/not-halt','/teil/takt']);
    assert.equal(b.document.body['data-ungeklaert'],takt!=='gleicher Start');
    assert.equal(ausgabe.textContent,erwartet);
  }
});
for(const zeit of ['zu','während POST','während Beleg','nach Bestätigung','echte Pause']){
  test('NOT-HALT und Mehr: '+zeit,async()=>{
    let posten,lesen;
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const {b,mehr,fach,quellen}=klappenprobe(u=>{
      if(u==='/not-halt')return new Promise(ok=>{posten=ok;});
      if(u==='/teil/not-halt')return new Promise(ok=>{lesen=ok;});
      return reply(u==='/teil/staende'?'{}':health());
    },ausgabe);
    quellen[0].sende(1);
    await b.advance(0);
    const oeffnen=async wann=>{
      if(zeit!==wann)return;
      mehr.schalten(true);
      await b.advance(0);
      fach.schalten(true);
      await b.advance(0);
    };
    b.docEvents.submit(ereignis(form,knopf));
    await oeffnen('während POST');
    posten({type:'opaqueredirect'});
    await new Promise(ok=>setImmediate(ok));
    await oeffnen('während Beleg');
    assert.equal(ausgabe.textContent,'Halt unbestätigt');
    assert.equal(typeof lesen,'function');
    const pause=zeit==='echte Pause';
    if(pause)b.events.pagehide();
    lesen(reply(health()+'<i data-nothalt="gesetzt"></i>'));
    await new Promise(ok=>setImmediate(ok));
    await oeffnen('nach Bestätigung');
    assert.match(ausgabe.textContent,pause?/^Halt unbestätigt$/:/^Halt bestätigt/);
    assert.equal(knopf.disabled,false);
    const belege=b.requests.filter(r=>r.url==='/teil/not-halt');
    assert.equal(belege.length,1);
    assert.equal(belege[0].options.signal.aborted,pause);
    assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
    assert.equal(b.document.body['data-ungeklaert'],pause);
    assert.equal(quellen.length,1);
    assert.equal(!!quellen[0].zu,pause);
    if(pause)return;
    assert.deepEqual(b.requests.filter(r=>!r.url.includes('not-halt')).map(r=>r.url),
      zeit==='zu'?[]:['/teil/staende','/teil/chronik?profil=papier']);
    if(zeit!=='zu')assert.deepEqual(b.requests.find(r=>r.url==='/teil/staende').options.headers['X-Teile']
      .split(',').map(p=>p.split(':')[0]),['/teil/klappe','/teil/statuspanel?profil=papier']);
  });
}
test('NOT-HALT verwirft die laufende Gegenprobe sofort bei einer Unterbrechung',async()=>{
  for(const art of ['Kanalfehler','Neustart','nicht bereit'])for(const zuerst of ['Beleg','Front']){
    let kanal,beleg,front;
    class Quelle { constructor(){kanal=this;} close(){} }
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const b=browser({href:'http://127.0.0.1:47410/papier/',takt:true,EventSource:Quelle,erststand:'1-1-1',
      parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
      if(u==='/not-halt')return {type:'opaqueredirect'};
      if(u==='/teil/not-halt')return new Promise(ok=>{beleg=ok;});
      assert.equal(u,'/teil/front');
      return new Promise(ok=>{front=ok;});
    }});
    const weiter=()=>new Promise(ok=>setImmediate(ok));
    b.docEvents.submit(ereignis(form,knopf));
    await weiter();
    kanal.onmessage({data:health()+'<i data-version="1-1-2"></i>'});
    await b.advance(0);
    const antwort=async sende=>{sende(reply(health()+'<i data-nothalt="gesetzt"></i>'));await weiter();};
    await antwort(zuerst==='Beleg'?beleg:front);
    assert.equal(ausgabe.textContent,'Halt unbestätigt');
    if(art==='Kanalfehler')kanal.onerror();
    else kanal.onmessage({data:art==='Neustart'?health('neu'):health('alt',false)});
    // Die zweite Antwort kann vor der Verarbeitung des neuen Takts eintreffen.
    await antwort(zuerst==='Beleg'?front:beleg);
    assert.equal(ausgabe.textContent,'Halt unbestätigt',art+' / '+zuerst);
    assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
  }
});
test('NOT-HALT behält die Bestätigung bei reinem Kanalverlust und verwirft sie bei fremder Chronik',async()=>{
  const ausgabe={textContent:'Halt bestätigt.'};
  const {b,mehr,fach,quellen}=klappenprobe(u=>{
    if(u==='/teil/staende')return reply('{}');
    return reply(u.startsWith('/teil/chronik?')?health('neu'):health()+'<i data-version="1-1-1"></i>');
  },ausgabe);
  quellen[0].sende(1);
  await b.advance(0);
  quellen[0].onerror();
  assert.equal(ausgabe.textContent,'Halt bestätigt.');
  assert.equal(b.document.body['data-ungeklaert'],false);
  await b.advance(0);
  assert.ok(b.requests.some(r=>r.url==='/teil/takt'));
  assert.equal(ausgabe.textContent,'Halt bestätigt.');
  mehr.schalten(true);
  await b.advance(0);
  fach.schalten(true);
  await new Promise(ok=>setImmediate(ok));
  assert.equal(ausgabe.textContent,'Halt unbestätigt');
  assert.equal(b.document.body['data-ungeklaert'],true);
});
test('Mehr teilt den Abruf mit dem Takt und verwirft verspätete Antworten nach Ausfall',async()=>{
  let antwort;
  const {b,mehr,fach,quellen}=klappenprobe(u=>u==='/teil/staende'?reply('{}'):new Promise(ok=>{antwort=ok;}));
  quellen[0].sende(1);
  await b.advance(0);
  mehr.schalten(true);
  fach.schalten(true);
  await new Promise(ok=>setImmediate(ok));
  quellen[0].sende(1);
  await b.advance(0);
  assert.equal(b.requests.length,2);
  antwort(reply('Erster Stand'));
  await new Promise(ok=>setImmediate(ok));
  assert.equal(b.elements[3].innerHTML,'Erster Stand');
  fach.schalten(false);
  quellen[0].sende(2);
  await b.advance(0);
  fach.schalten(true);
  quellen[0].onmessage({data:health('alt',false)});
  await b.advance(0);
  assert.equal(b.document.body['data-ungeklaert'],true);
  antwort(reply('Zu spät'));
  await new Promise(ok=>setImmediate(ok));
  assert.equal(b.elements[3].innerHTML,'Erster Stand');
});
test('Frische Front berichtigt die Haltbestätigung auch bei unverändertem Inhalt',async()=>{
  for(const vorher of ['gesetzt','frei','offen'])for(const aktuell of ['frei','offen']){
    let v=1,stand=vorher;
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const b=browser({takt:true,parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+v+'"></i>');
      if(u==='/not-halt')return {type:'opaqueredirect'};
      return reply(health()+'<i data-nothalt="'+(u==='/teil/not-halt'?'gesetzt':stand)+'"></i>');
    }});
    await b.advance(0);
    b.docEvents.submit(ereignis(form,knopf));
    await new Promise(r=>setImmediate(r));
    assert.match(ausgabe.textContent,/^Halt bestätigt/);
    if(vorher==='gesetzt'){
      await b.advance(2000);
      assert.match(ausgabe.textContent,/^Halt bestätigt/);
      v++;
    }
    stand=aktuell;
    await b.advance(2000);
    assert.equal(ausgabe.textContent,aktuell==='frei'?'':'Halt unbestätigt',vorher+' → '+aktuell);
    assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
  }
});
test('Leere oder mehrdeutige Front entwertet die Bestätigung und wiederholt bei gleicher Version',async()=>{
  const aktiv='<i data-nothalt="gesetzt"></i>';
  const gueltig=health()+aktiv;
  for(const kaputt of ['',aktiv,health('')+aktiv,health('fremd')+aktiv,health(),gueltig+health(),gueltig+health('neu'),
      health()+'<i data-nothalt="anders"></i>',gueltig+'<i data-nothalt="frei"></i>']){
    const ausgabe={textContent:'Halt bestätigt.'};
    let abrufe=0;
    const b=browser({takt:true,parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-1"></i>');
      return reply(++abrufe===1?kaputt:gueltig);
    }});
    await b.advance(0);
    assert.equal(b.document.body['data-ungeklaert'],true,kaputt);
    assert.equal(ausgabe.textContent,'Halt unbestätigt');
    assert.equal(b.elements[0].innerHTML,'alt');
    await b.advance(2000);
    assert.equal(b.document.body['data-ungeklaert'],false);
    assert.equal(b.elements[0].innerHTML,gueltig);
    await b.advance(2000);
    assert.equal(abrufe,2);
  }
});
for(const fall of ['beleg-spaet','front-spaet','post-spaet']){
  test('NOT-HALT berücksichtigt die Startreihenfolge der Abrufe: '+fall,async()=>{
    const postSpaet=fall==='post-spaet';
    for(const stand of (postSpaet?['abbruch','neustart','wechsel']:['gesetzt','frei','offen','fehler'])){
      let posten,lesen,front,takt=0;
      const ausgabe={textContent:''},knopf={};
      const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
      const b=browser({takt:true,parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
        if(u==='/not-halt')return postSpaet?new Promise(r=>{posten=r;}):{type:'opaqueredirect'};
        if(u==='/teil/not-halt')return new Promise(r=>{lesen=r;});
        if(u==='/teil/takt'){
          takt++;
          if(takt===2&&stand==='abbruch')throw Error('offline');
          const start=takt===2&&stand==='wechsel'?'neu':'alt';
          return reply(health(start,takt!==2||stand!=='neustart')+'<i data-version="1-1-'+takt+'"></i>');
        }
        if(takt===2)return new Promise(r=>{front=r;});
        return reply(health()+'<i data-nothalt="frei"></i>');
      }});
      const weiter=()=>new Promise(r=>setImmediate(r));
      await b.advance(0);
      b.docEvents.submit(ereignis(form,knopf));
      await weiter();
      await b.advance(2000);
      const antwort=()=>front(stand==='fehler'?{ok:false,status:503}:reply(health()+'<i data-nothalt="'+stand+'"></i>'));
      if(postSpaet){posten({type:'opaqueredirect'});await weiter();}
      else if(fall==='beleg-spaet'){antwort();await weiter();}
      if(!postSpaet)assert.equal(typeof lesen,'function');
      assert.doesNotMatch(ausgabe.textContent,/^Halt bestätigt/,stand);
      if(lesen){lesen(reply(health()+'<i data-nothalt="gesetzt"></i>'));await weiter();}
      if(fall==='front-spaet'){
        assert.doesNotMatch(ausgabe.textContent,/^Halt bestätigt/,stand);
        antwort();await weiter();
      }
      if(stand==='gesetzt')assert.match(ausgabe.textContent,/^Halt bestätigt/,stand);
      else assert.doesNotMatch(ausgabe.textContent,/^Halt bestätigt/,stand);
      if(!postSpaet)assert.equal(b.requests.filter(r=>r.url==='/teil/not-halt').length,1);
      assert.equal(knopf.disabled,false);
      assert.equal(b.requests.filter(r=>r.url==='/not-halt').length,1);
      if(stand==='fehler')assert.equal(b.document.body['data-ungeklaert'],true);
    }
  });
}
test('NOT-HALT verwirft den wartenden Beleg bei Pause, falscher Kennung oder neuer Betätigung',async()=>{
  for(const fall of ['Pause','Startwechsel','neuer Klick','fremder Beleg','doppelte Kennung']){
    let beleg,front,takt=0,sendungen=0;
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const gesetzt=start=>reply(health(start)+'<i data-nothalt="gesetzt"></i>');
    const b=browser({takt:true,parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
      if(u==='/not-halt')return ++sendungen===1?{type:'opaqueredirect'}:{ok:false,status:503};
      if(u==='/teil/not-halt')return new Promise(r=>{beleg=r;});
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+(++takt)+'"></i>');
      if(takt===2)return new Promise(r=>{front=r;});
      return reply(health()+'<i data-nothalt="frei"></i>');
    }});
    const weiter=()=>new Promise(r=>setImmediate(r));
    await b.advance(0);
    b.docEvents.submit(ereignis(form,knopf));
    await weiter();
    await b.advance(2000);
    beleg(fall==='doppelte Kennung'?reply(health()+health('neu')+'<i data-nothalt="gesetzt"></i>'):
      gesetzt(fall==='fremder Beleg'?'neu':'alt'));
    await weiter();
    assert.equal(ausgabe.textContent,'Halt unbestätigt');
    assert.equal(knopf.disabled,false);
    if(fall==='Pause')b.events.pagehide();
    if(fall==='neuer Klick')b.docEvents.submit(ereignis(form,knopf));
    front(gesetzt(fall==='Startwechsel'?'neu':'alt'));
    await weiter();
    assert.equal(ausgabe.textContent,'Halt unbestätigt',fall);
    assert.equal(sendungen,fall==='neuer Klick'?2:1,fall);
    assert.equal(b.requests.filter(r=>r.url==='/teil/not-halt').length,1);
  }
});
test('Eine schon laufende Frontanfrage lässt eine jüngere Haltbestätigung stehen',async()=>{
  for(const spaet of ['frei','offen','fehler']){
    let abschliessen;
    const ausgabe={textContent:''},knopf={};
    const form={dataset:{pilz:''},elements:{t:{value:'Probe'}},querySelector:k=>k==='button'?knopf:ausgabe};
    const b=browser({takt:true,parts:1,urls:['/teil/front'],haltausgabe:ausgabe,response:u=>{
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-1"></i>');
      if(u==='/not-halt')return {type:'opaqueredirect'};
      if(u==='/teil/front'&&!abschliessen)return new Promise(r=>{abschliessen=r;});
      return reply(health()+'<i data-nothalt="gesetzt"></i>');
    }});
    await b.advance(0);
    b.docEvents.submit(ereignis(form,knopf));
    await new Promise(r=>setImmediate(r));
    assert.match(ausgabe.textContent,/^Halt bestätigt/);
    abschliessen(spaet==='fehler'?{ok:false,status:409}:reply(health()+'<i data-nothalt="'+spaet+'"></i>'));
    await new Promise(r=>setImmediate(r));
    assert.match(ausgabe.textContent,/^Halt bestätigt/);
    assert.equal(b.elements[0].innerHTML,'alt');
    await b.advance(2000);
    assert.match(b.elements[0].innerHTML,/data-nothalt="gesetzt"/);
    assert.match(ausgabe.textContent,/^Halt bestätigt/);
  }
});
test('Wechselnde Lesefehler bleiben bis zur zweiten vollständigen Gegenprobe sichtbar',async()=>{
  let fehler=true, version=1, abrufe=0;
  const b=browser({takt:true,parts:1,urls:['/teil/front'],response:u=>{
    if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+version+'"></i>');
    abrufe++;
    return reply(fehler?'':health()+'<i data-nothalt="frei"></i>');
  }});
  await b.advance(0);
  assert.equal(b.document.body['data-ungeklaert'],true);
  fehler=false;await b.advance(2000);
  assert.equal(b.document.body['data-ungeklaert'],false);
  for(let i=0;i<3;i++){
    fehler=true;version++;await b.advance(2000);
    assert.equal(b.document.body['data-ungeklaert'],true);
    fehler=false;await b.advance(2000);
    assert.equal(b.document.body['data-ungeklaert'],true);
  }
  const vorher=abrufe;
  await b.advance(2000);
  assert.equal(abrufe,vorher+1);
  assert.equal(b.document.body['data-ungeklaert'],false);
  await b.advance(2000);
  assert.equal(abrufe,vorher+1);
});
test('Lagezeile übernimmt nur den übereinstimmenden Aufgabenstand und erholt sich',async()=>{
  const tafel={dataset:{aufgabenbild:'1',faellig:'0',luecke:'false'},querySelectorAll:()=>[]};
  let stand=0,pruefungen=0;
  const b=browser({takt:true,parts:3,known:null,tafel,urls:['/teil/aufgabenliste','/teil/lage?seite=papier','/teil/journal'],
    response:url=>url==='/teil/takt'?reply(health()+'<i data-version="1-1-'+stand+'"></i>'):
      reply('<a class="lage-papier" id="aufgaben-alle">Aufgaben</a>'+stand)});
  const link={textContent:'',dataset:{}},liste={dataset:{aufgabenbild:'2'}};
  const suche=b.document.querySelector;
  b.document.querySelector=s=>s==='.lagezeile a[href="/aufgaben"]'?link:suche(s);
  b.document.querySelectorAll=s=>{if(s!=='[data-aufgabenbild]')return [];pruefungen++;return [tafel,liste];};
  await b.advance(0);
  assert.equal(b.document.body['data-aufgabenwechsel'],true);
  assert.equal(link.textContent,'Daten werden aktualisiert');
  assert.equal(link.dataset.aufgabenstatus,'lesen');
  assert.equal(pruefungen,1);
  stand++;
  tafel.dataset.aufgabenbild='2';
  tafel.dataset.luecke='true';
  await b.advance(2000);
  assert.equal(b.document.body['data-aufgabenwechsel'],false);
  assert.match(link.textContent,/unvollständig/);
  assert.equal(link.dataset.aufgabenstatus,'fehler');
  stand++;tafel.dataset.aufgabenstatus='lesen';
  await b.advance(2000);
  assert.equal(link.textContent,'Daten werden aktualisiert');
  stand++;tafel.dataset.luecke='false';
  await b.advance(2000);
  assert.equal(link.textContent,'Für dich ist nichts offen');
  assert.equal(link.dataset.aufgabenstatus,'frei');
  stand++;tafel.dataset.faellig='1';
  await b.advance(2000);
  assert.equal(link.textContent,'1 Aufgabe für dich');
  assert.equal(link.dataset.aufgabenstatus,'frage');
  assert.equal(pruefungen,5);
  await b.advance(10000);
  assert.equal(pruefungen,5,'Kein erneutes Durchsuchen der Seite im Leerlauf');
});
test('Otter und Lagezeile wechseln gemeinsam, auch wenn nur die Aufgabenliste nachzieht',async()=>{
  const tafel={dataset:{aufgabenbild:'1',faellig:'0'},querySelectorAll:()=>[]};
  const liste={dataset:{aufgabenbild:'2'}},link={dataset:{}},feld={dataset:{}};
  const otter={closest:()=>feld,nextElementSibling:{}};
  let abrufe=0;
  const b=browser({takt:true,parts:2,known:null,tafel,urls:['/teil/aufgabenliste','/teil/kopf'],
    response:u=>u==='/teil/takt'?reply(health()+'<i data-version="1-1-1"></i>'):
      u==='/teil/kopf'?reply('<span data-figuren data-otter="ruht" data-otter-satz="Keine Entscheidung offen."></span>'):
      reply('<a id="aufgaben-alle">Aufgaben</a>'+(++abrufe))});
  b.figuren.querySelector=s=>s==='[data-tier="otter"]'?otter:null;
  const suche=b.document.querySelector;
  b.document.querySelector=s=>s==='.lagezeile a[href="/aufgaben"]'?link:suche(s);
  b.document.querySelectorAll=s=>s==='[data-aufgabenbild]'?[tafel,liste]:[];
  await b.advance(0);
  assert.equal(link.dataset.aufgabenstatus,'lesen');
  assert.equal(otter.textContent,'Wird geprüft');
  assert.equal(b.otter.textContent,'Der Aufgabenstand wird geprüft.');
  liste.dataset.aufgabenbild='1';
  await b.advance(2000);
  assert.equal(link.dataset.aufgabenstatus,'frei');
  assert.equal(otter.textContent,'Ruht');
  assert.equal(b.otter.textContent,'Keine Entscheidung offen.');
  assert.equal(b.requests.filter(r=>r.url==='/teil/kopf').length,1);
  assert.equal(abrufe,2);
});
test('Gemischte Aufgaben laden nur die betroffenen Teilansichten nach',async()=>{
  const tafel={dataset:{aufgabenbild:'1',faellig:'0'},querySelectorAll:()=>[]};
  const b=browser({takt:true,parts:2,known:null,tafel,urls:['/teil/aufgabenliste','/teil/journal'],
    response:u=>u==='/teil/takt'?reply(health()+'<i data-version="1-1-1"></i>'):reply('<a id="aufgaben-alle">Aufgaben</a>')});
  b.document.querySelectorAll=s=>s==='[data-aufgabenbild]'?[tafel,{dataset:{aufgabenbild:'2'}}]:[];
  await b.advance(2000);
  assert.equal(b.requests.filter(r=>r.url==='/teil/journal').length,1);
  assert.equal(b.requests.filter(r=>r.url==='/teil/aufgabenliste').length,2);
});
test('Aufgaben wechseln als Block, behalten den Fokus und verbergen veraltete Entwarnungen',async()=>{
  let v=1, fehler=false;
  const b=browser({takt:true,parts:1,urls:['/teil/aufgabenliste'],response:u=>{
    if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+v+'"></i>');
    if(fehler)throw Error('offline');
    return reply('<a id="aufgaben-alle">Deine Aufgaben</a>'+(
      v===1?'<a id="schritt-a">A</a><a id="schritt-b">B</a>':
      v===2?'<a id="schritt-b">B</a>':'Alles erledigt'));
  }});
  await b.advance(0);
  b.document.getElementById('schritt-b').focus();
  v=2;await b.advance(2000);
  assert.equal(b.document.getElementById('schritt-a'),null);
  assert.equal(b.document.activeElement.id,'schritt-b');
  v=3;await b.advance(2000);
  assert.equal(b.document.activeElement.id,'aufgaben-alle');
  assert.match(b.elements[0].innerHTML,/Alles erledigt/);
  v=4;fehler=true;await b.advance(2000);
  assert.equal(b.elements[0].hidden,true);
  assert.equal(b.document.body['data-ungeklaert'],false);
  fehler=false;await b.advance(2000);
  assert.equal(b.elements[0].hidden,false);
});
test('Takt prüft sofort, schont ruhende Teile und holt nach Rückkehr neu', async()=>{
  let v='1-1-1',offline=false;
  const b=browser({takt:true,href:'http://127.0.0.1:47410/papier/',parts:2,urls:['/teil/statuspanel?profil=papier','/teil/statuspanel?profil=echt'],
    response:u=>{if(offline)throw Error('offline');return reply(health()+'<i data-version="'+v+'"></i>');}});
  await b.advance(0);
  assert.equal(b.requests[0].url,'/teil/takt');
  assert.equal(b.requests.length,3);
  const stand=b.herz.wechsel.length;
  await b.advance(4000);assert.equal(b.requests.length,5);
  assert.equal(b.herz.wechsel.length,stand);
  v='2-1-2';await b.advance(2000);assert.equal(b.requests.length,7);
  assert.match(b.requests.at(-1).url,/papier/);
  b.document.hidden=true;b.docEvents.visibilitychange();await b.advance(61000);
  assert.equal(b.requests.length,7);
  b.document.hidden=false;b.docEvents.visibilitychange();await b.advance(0);
  assert.equal(b.requests.length,10);
  offline=true;await b.advance(2000);assert.equal(b.document.body['data-ungeklaert'],true);
  offline=false;await b.advance(5000);assert.equal(b.document.body['data-ungeklaert'],false);
});
test('auch Protokoll und Bestätigung ohne Live-Bereich prüfen die Verbindung',async()=>{
  for(const href of ['http://127.0.0.1:47410/protokoll?lauf=123-4#ende','http://127.0.0.1:47410/bestaetigen?art=update&sha=abc']){
    const b=browser({href,response:()=>reply(health('neu'))});await b.advance(0);
    assert.equal(b.requests[0].url,'/teil/status');
    const u=new URL(href);assert.deepEqual(b.navigations,[u.pathname+u.search+u.hash]);
  }
});
test('nur ein Neuladen, Anker und fachliche Parameter bleiben, flüchtige Meldung entfällt',async()=>{
  const b=browser({parts:3,response:u=>reply(u==='/teil/status'?health('neu'):health('neu'))});
  await b.advance(12000);assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('neuer Dienst in Probe wird erst nach Bestätigung geladen',async()=>{
  let bereit=false;const b=browser({parts:3,response:u=>reply(u==='/teil/status'?health('neu',bereit):health('neu'))});
  await b.advance(4000);assert.equal(b.navigations.length,0);assert.equal(b.banner.hidden,false);
  assert.ok(b.elements.every(e=>e.innerHTML==='alt'));
  assert.equal(b.banner.hasAttribute('data-update-wartet'),true);
  assert.match(b.banner.textContent,/nichts tun/);
  assert.equal(b.herz.attribute['data-zustand'],'offen');
  assert.equal(b.herz.attribute['aria-label'],'Dienststatus wird geprüft');
  await b.advance(174000);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),true);
  await b.advance(2000);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),false);
  assert.match(b.banner.textContent,/Rechtsklick auf das Symbol neben der Uhr/);
  assert.ok(b.banner.textContent.includes('Startprotokoll (daten/start.log)'));
  assert.ok(b.banner.textContent.includes('Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut'));
  assert.equal(b.herz.attribute['aria-label'],'Neustart noch nicht bestätigt');
  assert.deepEqual(b.navigations,[]);
  bereit=true;await b.advance(4000);assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('Abbruch beim bestätigten Update bleibt bis zur Frist neutral',async()=>{
  let offline=true;
  const b=browser({response:()=>offline?Promise.reject(Error('offline')):reply(health('neu'))});
  await b.advance(60000);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),true);
  assert.match(b.banner.textContent,/nichts tun/);
  await b.advance(121000);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),false);
  assert.ok(b.banner.textContent.includes('Startprotokoll (daten/start.log)'));
  assert.ok(b.banner.textContent.includes('Fehlt das Symbol auch im Überlauf, starte DepotSchlopf.cmd erneut'));
  offline=false;await b.advance(5000);
  assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('Nach einem beendeten Update bleibt ein späterer Abbruch eine normale Störung',async()=>{
  let offline=false;
  const b=browser({response:()=>offline?Promise.reject(Error('offline')):reply(health('alt')+'<span data-update-laeuft="nein"></span>')});
  await b.advance(0);
  assert.deepEqual(b.navigations,[]);
  offline=true;await b.advance(2000);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),false);
  assert.match(b.banner.textContent,/Verbindung zu DepotSchlopf unterbrochen/);
  assert.ok(b.banner.textContent.includes('Startprotokoll (daten/start.log) über das Symbol neben der Uhr'));
  assert.ok(!b.banner.textContent.includes('DepotSchlopf.cmd'));
});
function suchformular(teil,freigabe){
  const f=formular();
  Object.assign(f.button,{textContent:'Erneut suchen',setAttribute(){},removeAttribute(){}});
  f.matches=s=>s==='.updatesuche > form[action="/ausfuehren"]';
  f.closest=s=>s==='[data-teil]'?teil:{querySelector:()=>freigabe};
  f.elements={t:{value:'probe'},art:{value:'update_pruefen'}};
  return f;
}
test('Updatesuche gibt alte Aktionen weder nach einer Frist noch bei Lesefehlern frei',async()=>{
  for(const meldung of ['Suche eingereiht','Nicht eingereiht','Suche unbestätigt']){
    const b=browser({href:'http://127.0.0.1:47410/aufgaben#update-entscheidung',takt:true,
      parts:1,urls:['/teil/aufgaben'],response:url=>{
        if(url==='/teil/takt')return reply(health()+'<i data-version="1-1-1"></i>');
        if(url==='/ausfuehren'){
          if(meldung==='Suche eingereiht')return reply('eingereiht');
          if(meldung==='Nicht eingereiht')return {ok:false,status:409,text:async()=>'belegt'};
        }
        throw Error('offline');
      }});
    const freigabe={}, f=suchformular(b.elements[0],freigabe), k=f.button;
    const eins=ereignis(f,k),zwei=ereignis(f,k);
    b.docEvents.submit(eins);b.docEvents.submit(zwei);
    await b.advance(0);
    assert.ok(eins.verhindert && zwei.verhindert && freigabe.inert);
    assert.equal(k.textContent,meldung);
    await b.advance(6500);
    assert.ok(k.disabled && freigabe.inert);
    assert.ok(b.requests.some(r=>r.url==='/teil/aufgaben'));
    assert.equal(b.requests.filter(r=>r.url==='/ausfuehren').length,1);
    assert.deepEqual(b.navigations,[]);
  }
});
test('Ein später alter Abruf zählt nicht, ein neu gelesener identischer Stand zählt',async()=>{
  let alt, abrufe=0;
  const teil=health()+'<div class="updatefelder"></div>';
  const b=browser({takt:true,parts:1,urls:['/teil/update'],href:'http://127.0.0.1:47410/einrichtung',
    response:url=>{
      if(url==='/teil/takt')return reply(health()+'<i data-version="1-1-1"></i>');
      if(url==='/ausfuehren')return reply('eingereiht');
      if(++abrufe===1)return new Promise(resolve=>{alt=resolve;});
      return reply(abrufe===2?'<div class="updatefelder"></div>':teil);
    }});
  await b.advance(0);
  const ziel=b.elements[0], f=suchformular(ziel,{});
  b.docEvents.submit(ereignis(f,f.button));
  alt(await reply(teil+'veraltet'));await new Promise(r=>setImmediate(r));
  assert.equal(ziel.innerHTML,'alt');
  await b.advance(2000);assert.equal(ziel.innerHTML,'alt');
  await b.advance(2000);assert.equal(ziel.innerHTML,teil);
  ziel.html='lokal gesperrt';
  const neu=suchformular(ziel,{});
  b.docEvents.submit(ereignis(neu,neu.button));
  await new Promise(r=>setImmediate(r));await b.advance(2000);
  assert.equal(ziel.innerHTML,teil);
  assert.equal(b.requests.filter(r=>r.url==='/ausfuehren').length,2);
  await b.advance(4000);assert.equal(abrufe,4);
});
test('Ungültige Suchformulare verlassen die Seite nicht und senden keine Aktion',()=>{
  const b=browser();
  for(const extra of [{art:{value:'update'}},{geprueft:{value:'ja'}},{t:{value:''}}]){
    const f=suchformular({},{});Object.assign(f.elements,extra);
    const e=ereignis(f,f.button);b.docEvents.submit(e);
    assert.ok(e.verhindert);
  }
  assert.equal(b.requests.length,0);
});
test('Verbindungsabbruch während einer Updatesuche zeigt keine Update-Wartezeit',async()=>{
  const b=browser({
    href:'http://127.0.0.1:47410/einrichtung?m=updatesuche_eingereiht#update',
    response:()=>Promise.reject(Error('offline'))
  });
  await b.advance(0);
  assert.equal(b.banner.hasAttribute('data-update-wartet'),false);
  assert.match(b.banner.textContent,/Verbindung zu DepotSchlopf unterbrochen/);
});
test('Statusherz zeigt in allen Bereichen nur den Dienstzustand',async()=>{
  const liveKopf='/teil/kopf?ansicht=live';
  for(const pfad of ['/','/papier/','/echt/']){
    let offline=false;
    const b=browser({parts:pfad==='/papier/'?1:0,urls:[liveKopf],
      href:'http://127.0.0.1:47410'+pfad,response:url=>{
        if(offline)return Promise.reject(Error('offline'));
        return reply(url===liveKopf?'<span data-ampel="halt"></span>':health());
      }});
    await b.advance(2000);
    assert.equal(b.herz.attribute['data-zustand'],'gut',pfad);
    assert.equal(b.herz.attribute['aria-label'],'Dienst erreichbar',pfad);
    offline=true;await b.advance(2000);
    assert.equal(b.herz.attribute['data-zustand'],'halt',pfad);
    assert.equal(b.herz.attribute['aria-label'],'Verbindung unterbrochen',pfad);
    offline=false;await b.advance(5000);
    assert.equal(b.herz.attribute['data-zustand'],'gut',pfad);
  }
});
test('Ein Formular übermittelt auch mit zwei verschiedenen Tastern nur einmal',()=>{
  const b=browser(), f=formular();
  const a=ereignis(f,f.button), zweiter=ereignis(f,{dataset:{},textContent:'Nochmals'});
  b.docEvents.submit(a); b.docEvents.submit(zweiter);
  assert.ok(!a.verhindert);assert.equal(zweiter.verhindert,true);
});
test('Warnungen vor Rückfragen, danach laufende und beendete Aufträge',()=>{
  const blatt=(meldung,signal)=>({dataset:{meldung,signal},hidden:false});
  const liste=[blatt('lauf-alt','fertig'),blatt('lauf-update','arbeit'),blatt('lauf-pakete','frage'),blatt('echt-versand')];
  const tasten={},tafel={querySelectorAll:()=>liste,querySelector:()=>tasten};
  browser({tafel});
  for(const id of ['echt-versand','lauf-pakete','lauf-update','lauf-alt']){
    assert.deepEqual(liste.filter(e=>!e.hidden).map(e=>e.dataset.meldung),[id]);
    tasten.onclick({target:{closest:()=>({dataset:{richtung:1}})}});
  }
});
test('Aufgaben blättern und beim Takt die Auswahl oder eine neue Kontenwarnung zeigen',async()=>{
  const blatt=meldung=>({dataset:{meldung},hidden:false});
  let liste=['gateway','papierkonto','journal'].map(blatt), stand=0;
  const tasten={}, tafel={querySelectorAll:()=>liste,querySelector:()=>tasten};
  const b=browser({tafel,parts:1,urls:['/teil/front'],response:u=>reply(health()+(u==='/teil/front'?String(++stand):''))});
  const sichtbar=()=>liste.filter(a=>!a.hidden).map(a=>a.dataset.meldung);
  const druck=richtung=>tasten.onclick({target:{closest:()=>({dataset:{richtung}})}});
  assert.deepEqual(sichtbar(),['gateway']);
  druck(-1);
  assert.deepEqual(sichtbar(),['journal']);
  druck(1);
  druck(1);
  assert.deepEqual(sichtbar(),['papierkonto']);
  liste=['papierkonto','journal'].map(blatt);
  await b.advance(3000);
  assert.deepEqual(sichtbar(),['papierkonto']);
  liste=['journal'].map(blatt);
  await b.advance(3000);
  assert.deepEqual(sichtbar(),['journal']);
  liste=['gateway-konten','journal'].map(blatt);
  await b.advance(3000);
  assert.deepEqual(sichtbar(),['gateway-konten']);
  druck(1);
  liste=['echt-versand','journal'].map(blatt);
  await b.advance(3000);
  assert.deepEqual(sichtbar(),['echt-versand']);
  druck(1);
  await b.advance(3000);
  assert.deepEqual(sichtbar(),['journal']);
});
test('Echtstand und Aufgaben verbergen bei fehlendem Abruf die vorherige Entwarnung',async()=>{
  for (const url of ['/teil/aufgaben','/teil/echtstand','/teil/echt-gateway']) {
    let v=1;
    const b=browser({takt:true, parts:1, urls:[url], response:u=>{
      if(u==='/teil/takt')return reply(health()+'<i data-version="1-1-'+v+'"></i>');
      if(v===2)throw Error('offline');
      if(v===3)return reply('ohne Startkennung');
      return reply(health()+'Stand '+v);
    }});
    await b.advance(0);
    assert.ok(b.elements[0].innerHTML.includes('Stand 1'));
    for (v of [2,3,4]) {
      await b.advance(2000);
      assert.equal(b.document.body['data-ungeklaert'],v!==4);
    }
    assert.ok(b.elements[0].innerHTML.includes('Stand 4'));
  }
});
test('Statuslampen verwerfen unbestätigte Antworten und wiederholen den Abruf bei gleicher Version',async()=>{
  for(const [index,profil] of ['papier','echt','gemeinsam'].entries()){
    const url='/teil/statuspanel?profil='+profil;
    const ids=profil==='gemeinsam'?['papier','echt','nothalt','tentakel']:['broker','abgleich','halt','kaeufe','freigabe','tentakel'];
    const panel=wert=>'<div class="statuspanel-lampen">'+ids.map(id=>
      '<div class="statuspanel-gruppe"><details id="statuslampe-'+id+'" class="statuslampe statuslampe--wartet">'+
      '<summary id="statuslampe-'+id+'-schalter"><span class="statuslampe-wert">'+wert+'</span></summary>'+
      '<div class="statuslampe-details"></div></details></div>').join('')+'</div>';
    const stand=wert=>'<span hidden data-start="alt"></span>'+panel(wert);
    const fehler={leer:'',ohne:panel('Ohne Kennung'),unbesetzt:health('')+panel('Leer'),
      fremd:health('fremd')+panel('Fremd'),konflikt:null};
    // Fehler sowohl beim ersten Öffnen als auch nach einer bestätigten Anzeige.
    for(const [fall,antwort] of Object.entries(fehler))for(const fehlerBei of [1,2]){
      const probe=profil+' / '+fall+' / Abruf '+fehlerBei;
      const version=[1,1,1];
      let abrufe=0;
      const b=browser({takt:true,parts:1,urls:[url],response:u=>{
        if(u==='/teil/takt')return reply(health()+'<i data-version="'+version.join('-')+'"></i>');
        abrufe++;
        if(abrufe===fehlerBei)return antwort===null?Promise.resolve({ok:false,status:409}):reply(antwort);
        return reply(stand(abrufe<fehlerBei?'Bisher':'Neu'));
      }});
      const zuvor=b.elements[0].innerHTML;
      if(fehlerBei===2){
        await b.advance(0);
        assert.equal(b.elements[0].innerHTML,stand('Bisher'),probe);
        version[index]++;
      }
      await b.advance(fehlerBei===1?0:2000);
      assert.equal(b.document.body['data-ungeklaert'],true,probe);
      assert.equal(b.elements[0].innerHTML,fehlerBei===1?zuvor:stand('Bisher'),probe);
      await b.advance(2000);
      assert.equal(b.document.body['data-ungeklaert'],false,probe);
      assert.equal(b.elements[0].innerHTML,stand('Neu'),probe);
      assert.equal(abrufe,fehlerBei+1,probe);
      await b.advance(2000);
      assert.equal(abrufe,fehlerBei+1,probe);
    }
  }
});
test('Kopffiguren wechseln unabhängig und nur bei einer Statusänderung',async()=>{
  let denkt='dachs', freigabe='dran', durchlauf=0;
  const b=browser({parts:1,urls:['/teil/kopf'],bewegungReduziert:true,response:u=>reply(health()+(u==='/teil/kopf'?
    `<span data-figuren data-denkt="${denkt}" data-otter="${freigabe}" data-dachs="Anfrage läuft · Papiertag" data-maus="Keine Änderung." data-otter-satz="Update-Freigabe wartet auf deine Entscheidung." data-dachs-titel="Dachs"></span>${++durchlauf}`:''))});
  await b.advance(2000);
  assert.equal(b.figuren.attribute['data-denkt'],'dachs');
  assert.equal(b.figuren.attribute['data-otter'],'dran');
  assert.equal(b.dachs.textContent,'Anfrage läuft · Papiertag');
  assert.equal(b.dachs.attribute.title,'Dachs');
  assert.equal(b.otter.textContent,'Update-Freigabe wartet auf deine Entscheidung.');
  await b.advance(3000);
  assert.deepEqual(b.figuren.wechsel,[['data-denkt','dachs'],['data-otter','dran']]);
  denkt='beide';await b.advance(2000);
  assert.equal(b.figuren.attribute['data-denkt'],'beide');
  denkt='maus';await b.advance(2000);
  assert.equal(b.figuren.attribute['data-denkt'],'maus');
  denkt='niemand';freigabe='ruht';await b.advance(2000);
  assert.equal(b.figuren.attribute['data-denkt'],'niemand');
  assert.equal(b.figuren.attribute['data-otter'],'ruht');
});
test('Otter bleibt bei einer offenen Blindfrage auch nach der Kopfaktualisierung wach',async()=>{
  const b=browser({parts:1,urls:['/teil/kopf'],blind:true,response:u=>reply(health()+(u==='/teil/kopf'?
    '<span data-figuren data-denkt="niemand" data-otter="ruht" data-otter-satz="Keine Entscheidung offen."></span>':''))});
  await b.advance(4000);
  assert.equal(b.figuren.attribute['data-otter'],'dran');
  assert.equal(b.otter.textContent,'Eine Blindbewertung wartet auf dein Urteil.');
});
function ausschnittVon(beginn, ende) {
  const von=script.indexOf(beginn), bis=script.indexOf(ende,von);
  assert.ok(von>=0 && bis>von);
  return script.slice(von,bis);
}
test('Kontaktalter und Sicherung teilen nur bei Sichtbarkeit einen Zeitgeber',()=>{
  let ms=1000000000, id=0, meldung;
  const timer=new Map(), feld=(zeitart,zeit)=>({dataset:{zeitart,zeit},textContent:'–'});
  const start=ms/1000, kontakt=feld('alter',String(start-59)), frist=feld('rest',String(start+30));
  const luecken=[undefined,'','kein Datum',String(start+1)].map(t=>feld('alter',t));
  const document={hidden:false,querySelectorAll:s=>s==='[data-zeitart]'?[kontakt,frist,...luecken]:[]};
  const uhr={document,Date:{now:()=>ms},pausiert:false,neuladen:false,
    setTimeout(f,delay){timer.set(++id,{f,delay});assert.equal(timer.size,1);return id;},
    clearTimeout(n){timer.delete(n);},
    IntersectionObserver:class {
      constructor(f){meldung=(sichtbar)=>f(document.querySelectorAll('[data-zeitart]').map(target=>
        ({target,isIntersecting:sichtbar.includes(target)})));}
      observe(){} disconnect(){}
    }};
  const weiter=sekunden=>{
    const [n,{f}]=timer.entries().next().value;
    timer.delete(n);ms+=sekunden*1000;f();
  };
  const wartezeit=()=>timer.values().next().value?.delay;
  vm.runInNewContext(ausschnittVon('function textSetzen(', 'function kostenvorschau(')+
    ausschnittVon('var timer = new Set()', '// HTTP/1.1'),uhr);
  uhr.zeitfelderEinlesen();
  assert.equal(timer.size,0);
  meldung(luecken);
  assert.ok(luecken.every(f=>f.textContent==='–'));
  assert.equal(timer.size,0);
  meldung([kontakt,frist]);
  assert.equal(kontakt.textContent,'gerade eben');
  assert.equal(frist.textContent,'Erneut sichern in 30 Sekunden.');
  assert.equal(wartezeit(),1000);
  weiter(1);
  assert.equal(kontakt.textContent,'vor 1 min');
  weiter(28);
  assert.equal(frist.textContent,'Erneut sichern in 1 Sekunde.');
  weiter(1);
  assert.equal(frist.textContent,'–');
  assert.equal(wartezeit(),31000);
  meldung([]);
  assert.equal(timer.size,0);
  const alt=meldung;
  uhr.zeitfelderEinlesen();
  alt([kontakt]);
  assert.equal(timer.size,0);
  document.hidden=true;
  meldung([kontakt]);
  assert.equal(timer.size,0);
  document.hidden=false;
  for(const [alter,text] of [[180,'vor 3 min'],[3600,'vor 1 h'],[86400,'vor 1 Tag'],[172800,'vor 2 Tagen']]){
    ms=(start-59+alter)*1000;
    meldung([kontakt]);
    assert.equal(kontakt.textContent,text);
  }
  meldung([frist]);
  assert.equal(timer.size,0);
  uhr.IntersectionObserver=undefined;
  let zu=true;
  kontakt.closest=()=>zu;
  document.querySelectorAll=()=>[kontakt];
  uhr.zeitfelderEinlesen();
  assert.equal(timer.size,0);
  zu=false;
  uhr.zeitfelderEinlesen();
  assert.equal(wartezeit(),86400000);
  uhr.pausiert=true;
  uhr.zeitenAnzeigen();
  assert.equal(timer.size,0);
});
test('Lage und Kopf teilen den Abruf, gleicher Stand erzeugt keine neue Anfrage',async()=>{
  let kanal;
  class Quelle {constructor(){kanal=this;} close(){}}
  const lage='/teil/lage?seite=papier', kopf='/teil/kopf';
  const inhalt='<a class="lage-papier">Bestand</a>', hash='b'.repeat(64);
  let runde=0;
  const b=browser({takt:true,EventSource:Quelle,erststand:'1-1-1',parts:2,urls:[lage,kopf],
    response:u=>u==='/teil/takt'?reply(health()+'<i data-version="1-1-1"></i>'):
      reply(JSON.stringify(++runde===1?{[lage]:[hash,inhalt]}:{}))});
  await b.advance(0);
  for(const n of [2,2,3]){
    kanal.onmessage({data:health()+'<i data-version="1-1-'+n+'"></i>'});
    await b.advance(0);
  }
  assert.deepEqual(b.requests.map(r=>r.url),['/teil/takt','/teil/staende','/teil/staende']);
  assert.ok(b.requests[2].options.headers['X-Teile'].includes(lage+':'+hash));
  assert.equal(b.elements[0].html,inhalt);
  assert.equal(b.elements[1].html,'alt');
});
test('Sammelabruf bleibt auch mit Lagezeile auf zwölf Felder begrenzt',async()=>{
  const header=[];
  const ctx={lade:async(_,h)=>{header.push(h);return '{}';}};
  vm.runInNewContext(ausschnittVon('var sammlung = null;', 'var teile = Array.from'),ctx);
  await Promise.all(Array.from({length:13},(_,i)=>ctx.sammle('/teil/'+i,'')));
  assert.deepEqual(header.map(h=>h.split(',').length),[12,1]);
  assert.equal(new Set(header.join(',').split(',')).size,13);
});
test('Zuletzt gültige Werte nur bei Lücken und einmal je Bereich suchen',()=>{
  const ctx={document:{createElement:()=>({})}};
  vm.runInNewContext(gesehenModul()+ausschnittVon('function messwerteBehalten(', 'function teilErneuern('),ctx);
  let lesen=0;
  const dt=(textContent,wert)=>({textContent,nextElementSibling:{textContent:wert,dataset:{},matches:()=>false,append(){}}});
  const alt={dataset:{ablesung:'10:00'},querySelector:s=>s==='#blick-papier .depotwerte'?
    {querySelectorAll:()=>{lesen++;return [dt('A','11'),dt('A','22'),dt('B','33')];}}:null};
  const werte=[dt('A','123'),dt('B','456')];
  const neu={querySelectorAll:()=>[],querySelector:s=>s==='#blick-papier .depotwerte'?
    {querySelectorAll:()=>werte}:null};
  ctx.messwerteBehalten(alt,neu);
  assert.equal(lesen,0);
  werte[0].nextElementSibling.textContent='OFFEN';
  werte[1].nextElementSibling.textContent='–';
  ctx.messwerteBehalten(alt,neu);
  assert.equal(lesen,1);
  assert.deepEqual(werte.map(x=>x.nextElementSibling.textContent),['11','33']);
  assert.equal(werte[0].nextElementSibling.dataset.fruehererWert,'10:00');
});
test('Mehrere gleichzeitige Kopfänderungen werden gemeinsam gezeichnet',async()=>{
  const folge=[];
  const ctx={kopfGeplant:false,aufgabenAktualisieren:()=>folge.push('Aufgaben'),
    kopfaussagen:()=>folge.push('Kopf'),pausiert:false,neuladen:false};
  vm.runInNewContext(ausschnittVon('function kopfVormerken()', '  if (!kopfGeplant)'),ctx);
  ctx.kopfVormerken();ctx.kopfVormerken();await Promise.resolve();
  assert.deepEqual(folge,['Aufgaben','Kopf']);
  ctx.kopfVormerken();ctx.pausiert=true;await Promise.resolve();
  assert.deepEqual(folge,['Aufgaben','Kopf']);
});
test('Nur echte Wertwechsel markieren, Kurstabellen und Warnungen ausnehmen',()=>{
  let zeit=0, abrufe=0, timer=0, reduziert=false;
  const ctx={document:{hidden:false},performance:{now:()=>zeit},fetch:()=>abrufe++,
    matchMedia:()=>({matches:reduziert}),setTimeout:()=>++timer};
  vm.runInNewContext(ausschnittVon('function passt(', 'function teilErneuern('),ctx);
  const feld=(roh,art='')=>({dataset:{schluessel:'papier/gesamt',roh},closest:s=>art && s.includes(art)});
  const alt=feld('1');
  for(const art of ['table','.halt','.warnung','[data-nothalt]','#technischer-laufabschluss','.aufgabenbefund']){
    const neu=feld('2');
    ctx.aenderung(feld('1',art),neu);
    assert.equal(neu.dataset.wechsel,undefined);
  }
  for(let i=0;i<100;i++){
    const neu=feld(String(10+i));
    ctx.aenderung(feld('1','table'),neu);
    assert.equal(neu.dataset.wechsel,undefined);
    zeit+=590;
  }
  const ohne=feld('2');
  ctx.aenderung({dataset:{wert:'papier/gesamt',roh:'1'}},ohne);
  assert.equal(ohne.dataset.wechsel,undefined);
  assert.equal(ctx.wertFolgt(undefined,'t1'),false);
  assert.equal(ctx.wertFolgt('t1',undefined),false);
  assert.equal(ctx.wertFolgt('t9007199254740992','t9007199254740993'),true);
  reduziert=true;
  const neu=feld('5');
  neu.dataset.tagesdelta='-150';
  ctx.aenderung(alt,neu);
  assert.equal(neu.dataset.wechsel,'fest');
  assert.match(neu.dataset.differenz,/↓ 1,50 € zum Vortag/);
  assert.equal(timer,1);
  assert.equal(abrufe,0);
});
test('Gleiche Teilbäume brauchen keinen Schlüsselvergleich',()=>{
  const umgebung={};
  vm.runInNewContext(ausschnittVon('function passt(', 'function teilErneuern('),umgebung);
  const alt={isEqualNode:()=>true,get dataset(){throw Error('unnötiger Zugriff');}};
  umgebung.angleichen({firstChild:alt},{firstChild:{}});
});
test('Mehrere neue Zeilen erhalten die bisherige Zeile und kommen blockweise an',()=>{
  const umgebung={document:{createDocumentFragment:()=>({zeilen:[],appendChild(k){this.zeilen.push(k);}})}};
  vm.runInNewContext(ausschnittVon('function passt(', 'function teilErneuern('),umgebung);
  function liste(nummern) {
    return nummern.reduceRight((nextSibling,nr)=>({
      nodeName:'LI',nodeType:1,dataset:{nr},nextSibling,
      isEqualNode(k){return k.dataset.nr===nr;},remove(){entfernt.push(nr);}
    }),null);
  }
  const erhalten=liste(['3','4']), entfernt=[], bloecke=[];
  const ziel={firstChild:erhalten,
    insertBefore(block,anker){assert.equal(anker,erhalten);bloecke.push(block.zeilen.map(k=>k.dataset.nr));},
    appendChild(block){bloecke.push(block.zeilen.map(k=>k.dataset.nr));}};
  umgebung.angleichen(ziel,{firstChild:liste(['1','2','3','4','5','6'])});
  assert.deepEqual(bloecke,[['1','2'],['5','6']]);
  ziel.firstChild=liste(['1','2','3','4']);
  umgebung.angleichen(ziel,{firstChild:liste(['3','4'])});
  assert.deepEqual(entfernt,['1','2']);
});
test('Konsolen lesen vor dem Scrollen und lassen geschlossene und passende Stände in Ruhe',()=>{
  const umgebung={}, folge=[];
  vm.runInNewContext(ausschnittVon('function konsolePosition(', 'konsolenSetzen(document')+
    ausschnittVon('function konsolenSetzen(', 'if (typeof IntersectionObserver'),umgebung);
  const klappen=[0,1,2,3].map(id=>({id,open:id!==0,querySelector(){
    folge.push('lesen'+id);
    return {scrollHeight:120,clientHeight:20,get scrollTop(){return id===2?100:0;},
      set scrollTop(y){folge.push([id,y]);}};
  }}));
  umgebung.konsolenSetzen(klappen,new Map([[3,{position:{unten:false,scrollTop:17}}]]));
  assert.deepEqual(folge,['lesen1','lesen2','lesen3',[1,100],[3,17]]);
});
test('Regen lässt unsichtbare Spuren aus und behält angeschnittene Tropfen',()=>{
  const startpunkte=[];
  const pinsel={createLinearGradient(x,y){startpunkte.push(y);return {addColorStop(){}};},
    beginPath(){},moveTo(){},lineTo(){},stroke(){}};
  const umgebung={document:{createElement:()=>({style:{},getContext:()=>pinsel,append(){},animate(){}})}};
  vm.runInNewContext(ausschnittVon('function regenlage(', 'function regenblende('),umgebung);
  for(const nah of [false,true]){
    for(const wert of [.1,.99]){
      startpunkte.length=0;
      let ziehungen=0;
      umgebung.regenlage({fenster:{append(){}},breite:110,hoehe:146},.85,nah,()=>{ziehungen++;return wert;});
      assert.equal(ziehungen,5*(nah?21:18));
      assert.equal(startpunkte.some(y=>y<0),wert===.99);
      assert.ok(startpunkte.some(y=>y>=0));
    }
  }
});
test('Eine Textänderung behält den vorhandenen Knoten',async()=>{
  let html='vorher';
  const b=browser({parts:1,urls:['/teil/live'],response:u=>reply(u==='/teil/live'?html:health())});
  await b.advance(2000);
  const teil=b.elements[0];
  const text={nodeName:'#text',nodeType:3,nodeValue:html,nextSibling:null,
    isEqualNode(anderer){return this.nodeValue===anderer.nodeValue;}};
  teil.firstChild=text;
  html='nachher';
  await b.advance(2000);
  assert.equal(teil.firstChild,text);
  assert.equal(text.nodeValue,'nachher');
});
function geldbetrag(wert, text) {
  return `<span data-schluessel="saldo" data-wert="${wert}">${text}</span>`;
}
test('Geldwechsel zeigt den genauen Servertext sofort und ohne Zwischenwerte',async()=>{
  let html=geldbetrag(1234,'12,34 €');
  const b=browser({parts:1,urls:['/teil/live'],response:u=>reply(u==='/teil/live'?html:health())});
  await b.advance(2000);
  assert.equal(b.elements[0].werte[0].klassen.size,0);
  html=geldbetrag(2534,'25,34 €');
  await b.advance(2000);
  const wert=b.elements[0].werte[0];
  assert.equal(wert.klassen.size,0);
  assert.equal(wert.textContent,'25,34 €');
  await b.advance(300);
  assert.equal(wert.textContent,'25,34 €');
  await b.advance(300);
  assert.equal(wert.textContent,'25,34 €');
});
test('Reduzierte Bewegung zeigt sofort den Servertext, Wiederverbindung überspringt den Hinweis',async()=>{
  let html=geldbetrag(1234,'12,34 €'),offline=false;
  const b=browser({parts:1,urls:['/teil/live'],bewegungReduziert:true,
    response:u=>offline?Promise.reject(Error('offline')):reply(u==='/teil/live'?html:health())});
  await b.advance(2000);
  html=geldbetrag(-100,'-1,00 €');
  await b.advance(2000);
  assert.equal(b.elements[0].werte[0].textContent,'-1,00 €');
  assert.equal(b.elements[0].werte[0].klassen.size,0);
  offline=true;await b.advance(2000);
  html=geldbetrag(1234,'12,34 €');
  offline=false;await b.advance(5000);
  assert.equal(b.elements[0].werte[0].textContent,'12,34 €');
  assert.equal(b.elements[0].werte[0].klassen.size,0);
});
test('abgewiesene Verbindung erholt sich und erkennt auch den Rückfall',async()=>{
  let offline=true;const b=browser({href:'http://127.0.0.1:47410/einrichtung#update',response:()=>offline?Promise.reject(Error('offline')):reply(health('rueckfall'))});
  await b.advance(0);assert.equal(b.banner.hidden,false);assert.equal(b.navigations.length,0);
  offline=false;await b.advance(5000);assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('auch hängender Abruf und hängender Antwortkörper werden abgebrochen und erneut versucht',async()=>{
  for(const body of [false,true]){
    let haengt=true;
    const b=browser({href:'http://127.0.0.1:47410/einrichtung#update',response:(_,o)=>{
      if(!haengt)return reply(health());
      const pending=new Promise((_,reject)=>o.signal.addEventListener('abort',()=>reject(Error('aborted'))));
      return body?Promise.resolve({ok:true,text:()=>pending}):pending;
    }});
    await b.advance(5000);assert.equal(b.banner.hidden,false);assert.equal(b.requests[0].options.signal.aborted,true);
    haengt=false;await b.advance(5000);assert.equal(b.banner.hidden,true);assert.ok(b.requests.length>=2);
  }
});
test('Zurück aus dem Seitenspeicher startet genau einen neuen Prüfzyklus',async()=>{
  const b=browser({parts:1});await b.advance(0);b.events.pagehide();
  const vorher=b.requests.length;await b.advance(20000);assert.equal(b.requests.length,vorher);
  b.events.pageshow({persisted:true});await b.advance(2000);
  assert.equal(b.requests.length,vorher+3); // Gesundheit sofort und nach 2s, Teil nach 2s.
});
test('Teilaktualisierung läuft weiter und alle Abrufe umgehen den Cache',async()=>{
  const b=browser({parts:2,response:u=>reply(u==='/teil/status'?health():'aktuell')});
  const detail={id:'log',open:true};b.elements[0].querySelectorAll=()=>[detail];
  await b.advance(2000);assert.equal(b.elements[1].innerHTML,'aktuell');
  assert.ok(b.requests.every(r=>r.options.cache==='no-store'&&r.options.credentials==='same-origin'&&r.options.signal));
});

test('Update-Hinweis erscheint ohne Seitenneuladung',async()=>{
  let inhalt=health();
  const b=browser({parts:1,urls:['/teil/update-hinweis'],response:u=>reply(u==='/teil/update-hinweis'?inhalt:health())});
  await b.advance(2000);assert.doesNotMatch(b.elements[0].innerHTML,/Neue Version verfügbar/);
  inhalt=health()+'Neue Version verfügbar';
  await b.advance(2000);assert.match(b.elements[0].innerHTML,/Neue Version verfügbar/);
  assert.deepEqual(b.navigations,[]);
  assert.ok(b.requests.some(r=>r.url==='/teil/update-hinweis'));
});

test('Rückfall auf älteren Dienst ohne Bereitschaftsmarker wird erkannt',async()=>{
  const b=browser({response:()=>reply('<span data-start="alter-rueckfall"></span>')});
  await b.advance(0);assert.deepEqual(b.navigations,['/einrichtung#update']);
});
test('Taster und Aktionen haben Kontrast, Ruhezustand und Systemfarben',()=>{
  function licht(farbe){
    const c=farbe.match(/../g).map(h=>parseInt(h,16)/255).map(v=>v<=0.04045?v/12.92:((v+0.055)/1.055)**2.4);
    return c[0]*0.2126+c[1]*0.7152+c[2]*0.0722;
  }
  for(const [hell,dunkel] of [['d1a13e','251c07'],['fff4d9','384541'],['fff5dc','76000b']]){
    assert.ok(css.includes('#'+hell)||tastzeichen.includes('#'+hell));
    assert.ok(css.includes('#'+dunkel)||tastzeichen.includes('#'+dunkel));
    assert.ok((licht(hell)+0.05)/(licht(dunkel)+0.05)>=4.5);
  }
  assert.match(css,/@media [(]forced-colors:active[)][^{]*[{][^@]*ButtonText/);
  assert.match(css,/@media [(]prefers-reduced-motion:no-preference[)][^{]*[{]\s*#not-halt .druck/);
  assert.match(tastzeichen,/fill="url\(#nh-glas\)"/);
  assert.match(tastzeichen,/stroke="#76000b"[\s\S]*stroke="#fff5dc"/);
  assert.doesNotMatch(tastzeichen,/<(?:script|image|animate|filter)|href=/i);
  assert.doesNotMatch(css,/#not-halt[^{]*[{][^}]*animation\s*:/);
});
test('Taktlicht trennt Zyklus, aktiven Lauf und einmalige Nachglut ohne Timer',()=>{
  let ende;
  const kontext={document:{hidden:false,addEventListener(art,f){assert.equal(art,'animationend');ende=f;}}};
  vm.runInNewContext(script.slice(script.indexOf('var letzterAbschluss;'),script.indexOf('function meldetafel(')),kontext);
  const dataset={faellig:'0',luecke:'false',taktlicht:'zyklus',abschluss:'4'};
  const feld={dataset},licht=(gesperrt=false)=>{kontext.taktlicht(feld,gesperrt);return dataset.licht;};
  assert.equal(licht(),'zyklus');
  dataset.taktlicht='lauf';assert.equal(licht(),'lauf');
  dataset.taktlicht='zyklus';dataset.abschluss='5';assert.equal(licht(),'impuls');
  ende({animationName:'nachglut',target:{closest:()=>feld}});
  assert.equal(licht(),'zyklus');
  dataset.abschluss='6';assert.equal(licht(),'impuls');
  assert.equal(licht(true),undefined);
  assert.equal(licht(),'zyklus');
  dataset.faellig='1';assert.equal(licht(),undefined);
  dataset.faellig='0';dataset.luecke='true';assert.equal(licht(),undefined);
  dataset.luecke='false';dataset.abschluss='7';kontext.document.hidden=true;assert.equal(licht(),'zyklus');
  kontext.document.hidden=false;kontext.matchMedia=()=>({matches:true});dataset.abschluss='8';assert.equal(licht(),'zyklus');
});
test('Firefox hält Mehr, Lagezeile und Suchknopf bei 1257 und 1392 Pixeln ruhig',async t=>{
  // Optional wie Chrome, ohne Installation oder Kontakt zu einem laufenden Dienst.
  let modul;
  try { modul=require.resolve('playwright',{paths:[process.cwd()]}); }
  catch { t.skip('Kein lokales Playwright');return; }
  const {firefox}=require(modul);
  if(!require('node:fs').existsSync(firefox.executablePath())){t.skip('Kein lokaler Firefox für Playwright');return;}
  const ff=await firefox.launch();
  try{
    for(const width of [1257,1392]){
      const seite=await ff.newPage({viewport:{width,height:790}});
      const fehler=[];
      seite.on('pageerror',e=>fehler.push(e.message));
      // Vor dem ersten Aufruf mit Cookie ist der alte Wert nur im Browser bekannt.
      await seite.route('**/alt',route=>route.fulfill({contentType:'text/html',body:
        '<body data-takt><div id="getrennt" hidden></div><details id="mehr"><summary>Mehr</summary>Probe</details>'}));
      await seite.goto('http://probe.invalid/alt');
      await seite.evaluate(()=>{
        localStorage.setItem('bedienklappe','auf');
        window.EventSource=undefined;
        window.fetch=async()=>new Response('<i data-start="test" data-version="1-1-1"></i>');
      });
      await seite.addScriptTag({content:script});
      assert.deepEqual(await seite.evaluate(()=>[document.querySelector('#mehr').open,document.cookie]),
        [false,'depotschlopf_mehr=auf']);
      await seite.route('**/*',route=>route.fulfill({contentType:'text/html; charset=utf-8',body:
        `<!doctype html><meta charset="utf-8"><meta name="erststand" content="1-1-1">
        <style>${grundstil}\n${css}</style><body data-takt><div id="getrennt" hidden></div>
        <main><details id="mehr" open>${mehrprobe}</details><aside class="lagezeile">Lage</aside>
        <div id="teil"><div style="height:130vh"></div><section id="update"><h2>Update</h2>
        <div data-teil="/teil/update">${suchprobe[0]}</div></section><div style="height:150vh"></div></div></main>`}));
      await seite.goto('http://probe.invalid/einrichtung');
      await seite.evaluate(staende=>{
        window.EventSource=undefined;
        window.phase=0;window.post=0;window.takte=0;window.abrufe=[];
        const start=document.querySelector('[data-start]').dataset.start;
        const kopf=Object.fromEntries(Array.from(document.querySelectorAll('#mehr [data-teil]'),
          e=>[e.dataset.teil,['a'.repeat(64),e.innerHTML]]));
        window.fetch=async (url,opt)=>{
          if(url==='/ausfuehren'){
            window.post++;
            if(window.phase===4)return new Response('belegt',{status:409});
            if(window.phase===5)await new Promise(ok=>window.annehmen=ok);
            return new Response('eingereiht');
          }
          if(url==='/teil/takt'){
            window.takte++;
            return new Response('<i data-start="'+start+'" data-version="1-1-'+(1+window.phase)+'"></i>');
          }
          if(url==='/teil/update'){
            if(window.phase===5){
              await new Promise(ok=>window.alt=ok);
              return new Response(staende[4].replace('Testpaket','Veraltetes Paket'));
            }
            return new Response(staende[window.phase===6?5:window.phase]);
          }
          window.abrufe.push(url);
          if(url==='/teil/staende')return new Response(JSON.stringify(kopf));
          throw Error('Unerwarteter Abruf '+url);
        };
        window.ort=()=>{
          const y=s=>document.querySelector(s).getBoundingClientRect().top;
          const r=document.querySelector('.updatesuche button').getBoundingClientRect();
          return [scrollY,y('.lagezeile'),y('#teil'),r.x,r.y,r.width,r.height,y('#update-verlauf')];
        };
      },suchprobe);
      const anfang=await seite.evaluate(()=>window.ort());
      await seite.addScriptTag({content:script});
      await seite.waitForFunction(()=>window.takte>0);
      assert.deepEqual(await seite.evaluate(()=>window.abrufe),[]);
      assert.deepEqual(await seite.evaluate(()=>window.ort()),anfang);
      const vorher=await seite.evaluate(()=>{
        document.querySelector('.updatesuche button').scrollIntoView({block:'center'});
        return window.ort();
      });
      await seite.locator('.updatesuche button').click();
      for(const [phase,text] of ['eingereiht','wartet','läuft','Nach Update suchen'].entries()){
        await seite.evaluate(n=>window.phase=n,phase);
        await seite.waitForFunction(w=>document.querySelector('.updatesuche button')?.textContent.includes(w),text,{timeout:10000});
        const nachher=await seite.evaluate(()=>window.ort());
        assert.ok(nachher.every((v,i)=>Math.abs(v-vorher[i])<=1),width+' px, '+text+': '+vorher+' → '+nachher);
      }
      assert.equal(await seite.evaluate(()=>window.post),1);
      // Ein neues Angebot darf unterhalb der Suche Platz beanspruchen.
      // Der Suchknopf bleibt stehen, die Freigabe rückt nie unter den Zeiger.
      await seite.evaluate(()=>window.phase=4);
      const freigabe=seite.locator('form[action="/update-freigabe"]');
      await freigabe.waitFor({timeout:8000});
      const angebot=await seite.evaluate(()=>window.ort());
      assert.ok(angebot.slice(0,-1).every((v,i)=>Math.abs(v-vorher[i])<=1),width+' px Angebot: '+vorher+' → '+angebot);
      // Bei Ablehnung können Versionsnummer und HTML gleich bleiben.
      // Die nächste bestätigte Antwort muss trotzdem wieder bedienbar machen.
      await seite.locator('.updatesuche button').click();
      await seite.waitForFunction(()=>!document.querySelector('.updatesuche button')?.disabled,null,{timeout:8000});
      assert.equal(await freigabe.evaluate(f=>f.inert),false);
      assert.equal(await seite.evaluate(()=>window.post),2);
      // Der Leseabruf beginnt vor dem Tastendruck und antwortet erst danach.
      await seite.evaluate(()=>window.phase=5);
      await seite.waitForFunction(()=>!!window.alt,null,{timeout:8000});
      await seite.locator('.updatesuche button').press('Enter');
      await seite.waitForFunction(()=>!!window.annehmen,null,{timeout:3000});
      await seite.evaluate(async()=>{
        window.alt();
        await new Promise(ok=>requestAnimationFrame(()=>requestAnimationFrame(ok)));
      });
      assert.equal(await freigabe.evaluate(f=>f.inert),true);
      assert.equal(await seite.evaluate(()=>document.activeElement.id),'updatesuche');
      assert.equal(await seite.locator('.updatesuche button').isDisabled(),true);
      assert.equal(await seite.evaluate(()=>document.body.textContent.includes('Veraltetes Paket')),false);
      await seite.evaluate(()=>{window.phase=6;window.annehmen();});
      await seite.waitForFunction(()=>document.querySelector('#updatesuche')?.textContent.includes('wartet'),null,{timeout:8000});
      assert.equal(await freigabe.count(),0);
      assert.equal(await seite.evaluate(()=>window.post),3);
      assert.equal(await seite.evaluate(()=>document.activeElement.id),'updatesuche');
      const gesperrt=await seite.evaluate(()=>window.ort());
      assert.ok(gesperrt.every((v,i)=>Math.abs(v-angebot[i])<=1),width+' px Sperre: '+angebot+' → '+gesperrt);
      await seite.locator('#mehr > summary').click();
      await seite.waitForFunction(()=>!document.cookie && localStorage.getItem('bedienklappe')==='zu',null,{timeout:3000});
      assert.equal(seite.url(),'http://probe.invalid/einrichtung');
      assert.deepEqual(fehler,[]);
      await seite.close();
    }
  }finally{await ff.close();}
});
// Rust fängt die Node-Ausgabe bei grünen Tests ab. Nur feste Prüfnamen und
// Fehlerklassen in die GitHub-Zusammenfassung übernehmen, keine Prozessausgabe.
function chromeZweitstart(ziel,name,sandbox,melde){
  if(!ziel)return;
  const probe=/^(?:suche[0-9]+|licht[0-9]+|profil(?:[0-9]+|-(?:bestaetigen|abschluss|neustart)))$/.test(name)?name:'Layout';
  const grund=sandbox?'SIGABRT, keine nutzbare Sandbox':'SIGABRT';
  try{
    require('node:fs').appendFileSync(ziel,
      '\n- **Chrome erst im zweiten Versuch gestartet** · '+probe+' · erster Start abgebrochen ('+grund+').\n');
  }catch{melde('Chrome-Zweitstart konnte nicht in die GitHub-Zusammenfassung geschrieben werden.');}
}
function chromeAusgabe(starte,melde,linux,diagnose,zweitstart){
  let sandbox=false;
  for(let versuch=1;versuch<=2;versuch++){
    const r=starte(versuch);
    if(!r.error && r.status===0){
      if(versuch===2)zweitstart?.(sandbox);
      return r.stdout;
    }
    // Die Ursache steht meist vor dem Stacktrace. Ein DOM, eine Zeitüberschreitung
    // oder ein regulärer Fehlercode dürfen niemals durch Wiederholen grün werden.
    const log=String(r.stderr||'');
    let hinweis;
    if(linux && sandboxFehler(log)){
      sandbox=true;
      hinweis='Keine nutzbare Chrome-Sandbox (No usable sandbox!). Layoutprüfung nicht gestartet.';
      try{hinweis+=' '+diagnose();}catch{hinweis+=' Diagnose nicht verfügbar.';}
    }
    const grund='Chrome '+versuch+' Status '+r.status+' Signal '+r.signal+' '+(hinweis?'':r.error||'')+'\n'+
      (hinweis??(log.length>5000?log.slice(0,3500)+'\n…\n'+log.slice(-1500):log));
    if(!linux || versuch!==1 || r.error || r.status!==null || r.signal!=='SIGABRT' || r.stdout)
      assert.fail(grund);
    melde(grund);
  }
}
test('Chrome wiederholt nur einen Linux-Abbruch ohne DOM und ohne Prozessfehler',()=>{
  const abbruch={status:null,signal:'SIGABRT',stdout:'',stderr:'Abbruch'};
  const ok={status:0,stdout:'DOM'};
  const meldungen=[];
  assert.equal(chromeAusgabe(n=>n===1?abbruch:ok,m=>meldungen.push(m),true),'DOM');
  assert.equal(meldungen.length,1);
  assert.match(meldungen[0],/SIGABRT/);
  for(const [r,linux] of [[abbruch,false],[{...abbruch,stdout:'Teil'},true],
    [{...abbruch,error:Error('Timeout')},true],[{...abbruch,signal:'SIGSEGV'},true],
    [{status:1},true]]){
    assert.throws(()=>chromeAusgabe(n=>n===1?r:ok,()=>{},linux),/Chrome 1/);
  }
  assert.throws(()=>chromeAusgabe(()=>abbruch,()=>{},true),/Chrome 2/);
});
test('GitHub zeigt nur echte Chrome-Zweitstarts und behält bisherige Hinweise',()=>{
  const fs=require('node:fs'),path=require('node:path');
  const tmp=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'chrome-bericht-'));
  try{
    const ziel=path.join(tmp,'bericht.md');
    fs.writeFileSync(ziel,'Vorhanden\n');
    const abbruch={status:null,signal:'SIGABRT',stderr:'No usable sandbox! privat',stdout:''};
    const ok={status:0,stdout:'DOM'};
    const pruefe=starte=>chromeAusgabe(starte,()=>{},true,()=> 'privat',
      sandbox=>chromeZweitstart(ziel,'suche390',sandbox,assert.fail));
    assert.equal(pruefe(()=>ok),'DOM');
    assert.throws(()=>pruefe(()=>abbruch),/Chrome 2/);
    assert.equal(fs.readFileSync(ziel,'utf8'),'Vorhanden\n');
    assert.equal(pruefe(n=>n===1?abbruch:ok),'DOM');
    const text=fs.readFileSync(ziel,'utf8');
    assert.ok(text.startsWith('Vorhanden\n'));
    assert.equal(text.match(/zweiten Versuch/g)?.length,1);
    assert.match(text,/suche390.*SIGABRT.*Sandbox/);
    assert.doesNotMatch(text,/privat/);
    chromeZweitstart(ziel,'privat',false,assert.fail);
    assert.match(fs.readFileSync(ziel,'utf8').trim().split('\n').pop(),/Layout.*\(SIGABRT\)/);
    const hinweise=[];
    chromeZweitstart(tmp,'suche390',false,m=>hinweise.push(m));
    assert.equal(hinweise.length,1);
  }finally{fs.rmSync(tmp,{recursive:true,force:true});}
});
test('Chrome trennt fehlende Messwerte von null und schützt fremde Inhalte',()=>{
  const text=chromeStand('Chrome 151.0.2.3 privat',p=>{
    if(p.endsWith('pids.max'))return 'max\n';
    if(p.endsWith('pids.current'))return '13';
    if(p.endsWith('pids.events'))return 'max 0\n';
    if(p.endsWith('memory.events'))return 'oom 4\noom_kill 2\n';
    if(p.endsWith('meminfo'))return 'privat\nMemAvailable:  123 kB\n';
    if(p.endsWith('max_user_namespaces'))return 'privat';
    throw Error('privat');
  });
  for(const wert of ['Chrome 151.0.2.3','Tasks 13/max','(gesamt) 0','OOM-Kills (gesamt) 2',
    'RAM verfügbar (KiB) 123','Userns-Limit nicht verfügbar','AppArmor-Userns nicht verfügbar'])
    assert.ok(text.includes(wert),wert);
  assert.ok(!text.includes('privat'));
});
test('Sandboxfehler bleibt trotz Diagnosefehler rot und ohne Rohdaten',()=>{
  const meldungen=[];
  const start=()=>({status:null,signal:'SIGABRT',stderr:'No usable sandbox! privat',stdout:''});
  assert.throws(()=>chromeAusgabe(()=>({...start(),error:Error('privat')}),()=>{},true,()=> 'Messwert 0'),
    e=>e.message.includes('Messwert 0') && !e.message.includes('privat'));
  assert.throws(()=>chromeAusgabe(start,m=>meldungen.push(m),true,()=>{throw Error('privat');}),
    e=>e.message.includes('Chrome 2') && e.message.includes('Keine nutzbare Chrome-Sandbox')
       && e.message.includes('Diagnose nicht verfügbar') && !e.message.includes('privat'));
  assert.equal(meldungen.length,1);
  assert.match(meldungen[0],/Chrome 1.*SIGABRT/);
  assert.ok(!meldungen[0].includes('privat'));
});
test('Chrome · CPU für Wertwechsel bleibt unter zwei Prozent eines Kerns',async t=>{
  if(process.platform!=='linux'){t.skip('Linux-Messung');return;}
  const chrome=chromeFinden();
  if(!chrome){assert.ok(!process.env.GITHUB_ACTIONS,'Chrome fehlt');t.skip('Kein lokales Chrome');return;}
  const fs=require('node:fs'),path=require('node:path');
  const tmp=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'depot-cpu-'));
  // Nur die lokale Testseite, keine offene Debugging-Schnittstelle. Echte Uhr,
  // inklusive Style, Layout und Animation des Renderers, ohne Browserstart.
  const kind=require('node:child_process').spawn(chrome.exe,['--headless','--disable-gpu',
    '--disable-dev-shm-usage','--disable-background-networking','--no-first-run',
    '--user-data-dir='+tmp,'--remote-debugging-pipe','about:blank'],
    {stdio:['ignore','ignore','ignore','pipe','pipe']});
  let nr=0,puffer='';
  const offen=new Map();
  kind.stdio[4].setEncoding('utf8').on('data',s=>{
    const nachrichten=(puffer+s).split('\0');
    puffer=nachrichten.pop();
    for(const text of nachrichten){
      const m=JSON.parse(text);
      if(m.id)offen.get(m.id)?.(m);
    }
  });
  const senden=(method,params={},sessionId)=>new Promise((ok,fehler)=>{
    const id=++nr;
    const uhr=setTimeout(()=>{offen.delete(id);fehler(Error('Zeitüberschreitung '+method));},15000);
    offen.set(id,m=>{
      clearTimeout(uhr);offen.delete(id);
      if(m.error || m.result?.exceptionDetails)fehler(Error('Chrome-Fehler '+method));
      else ok(m.result);
    });
    kind.stdio[3].write(JSON.stringify({id,method,params,sessionId})+'\0');
  });
  const ende=new Promise(ok=>kind.once('close',ok));
  try{
    const {targetId}=await senden('Target.createTarget',{url:'about:blank'});
    const {sessionId}=await senden('Target.attachToTarget',{targetId,flatten:true});
    const cdp=(m,p)=>senden(m,p,sessionId);
    const js=async expression=>(await cdp('Runtime.evaluate',{expression,returnByValue:true})).result.value;
    const hz=Number(require('node:child_process').execFileSync('getconf',['CLK_TCK'],{encoding:'utf8'}));
    assert.ok(Number.isSafeInteger(hz) && hz>0,'Ungültige Linux-Taktfrequenz');
    await js(`document.head.innerHTML='<style></style>';
      document.head.firstChild.textContent=${JSON.stringify(css)};
      document.body.innerHTML='<main><div id="probe"></div></main>';
      ${ausschnittVon('function passt(alt, neu)', 'function lesemarke(')}
      document.addEventListener('animationend',animationFertig);
      function stand(n){
        const ziel=document.getElementById('probe');
        teilErneuern(ziel,Array.from({length:100},(_,i)=>{
          const wert=i===0?n:i;
          return '<span data-schluessel="feld-'+i+'" data-roh="'+wert+'">'+wert+' € </span>';
        }).join(''),true);
        if(!ziel.getBoundingClientRect().height)throw Error('Unsichtbare Messfläche');
        return ziel.querySelectorAll('[data-wechsel]').length;
      }
      stand(1);`);
    const pause=ms=>new Promise(ok=>setTimeout(ok,ms));
    // Chromium liefert nicht in jedem Build ProcessTime. Für sämtliche Renderer
    // dieser Testinstanz Benutzer- und Systemzeit direkt vom Linux-Kernel lesen.
    async function messen(){
      const {processInfo}=await senden('SystemInfo.getProcessInfo');
      const werte=new Map();
      for(const {id,type} of processInfo){
        if(type!=='renderer')continue;
        assert.ok(Number.isSafeInteger(id) && id>0);
        const stat=fs.readFileSync('/proc/'+id+'/stat','utf8');
        // Nach dem geklammerten Namen beginnt Feld 3. utime und stime sind 14 und 15.
        const felder=stat.slice(stat.lastIndexOf(')')+2).trim().split(/\s+/);
        const ticks=Number(felder[11])+Number(felder[12]);
        assert.ok(Number.isSafeInteger(ticks) && ticks>=0);
        werte.set(id,ticks);
      }
      assert.ok(werte.size>0,'Kein Chrome-Renderer gemessen');
      return {zeit:process.hrtime.bigint(),werte};
    }
    await pause(2000);
    assert.equal(await js('document.visibilityState'),'visible');
    const a=await messen();
    for(let i=0;i<5;i++){
      assert.equal(await js('stand('+(i<2?1:2)+')'),i===2?1:0);
      await pause(2000);
    }
    const b=await messen();
    const sek=Number(b.zeit-a.zeit)/1e9;
    assert.deepEqual([...a.werte.keys()].sort(),[...b.werte.keys()].sort(),'Rendererwechsel während Messung');
    let ticks=0;
    for(const [id,wert] of b.werte){
      assert.ok(wert>=a.werte.get(id));
      ticks+=wert-a.werte.get(id);
    }
    const cpu=ticks/hz;
    assert.ok(sek>=9.9 && cpu>0,'Messzeit '+sek+' s, CPU-Takte '+ticks+' bei '+hz+' Hz');
    const prozent=100*cpu/sek;
    const zeile='Chrome-CPU Renderer '+prozent.toFixed(3)+' % eines Kerns ('+cpu.toFixed(4)+' s / '+sek.toFixed(3)+' s), 100 Felder, 5 Aktualisierungen, 1 Wechsel';
    t.diagnostic(zeile);
    if(process.env.GITHUB_STEP_SUMMARY)fs.appendFileSync(process.env.GITHUB_STEP_SUMMARY,zeile+'\n');
    assert.ok(prozent<2,zeile);
  }finally{
    kind.kill();await ende;
    fs.rmSync(tmp,{recursive:true,force:true,maxRetries:3});
  }
});
test('Schaltwarte hält die Positionen bei Text- und Verbindungswechseln in Chrome',t=>{
  const fs=require('node:fs'),path=require('node:path');
  const chrome=chromeFinden();
  if(!chrome){
    assert.ok(!(process.env.GITHUB_ACTIONS && process.platform==='linux'),'Chrome auf Linux-CI fehlt');
    t.skip('Kein lokales Chrome');return;
  }
  const tmp=fs.mkdtempSync(path.join(require('node:os').tmpdir(),'depot-layout-'));
  function pruefeChrome(name,fenster,zeit,url){
    const linux=process.platform==='linux';
    return chromeAusgabe(()=>chromeStart(chrome,tmp,name,fenster,zeit,url),
      meldung=>t.diagnostic(name+' '+meldung),linux,()=>chromeStand(chrome.version),
      sandbox=>chromeZweitstart(process.env.GITHUB_STEP_SUMMARY,name,sandbox,m=>t.diagnostic(m)));
  }
  try{
    const datei=path.join(tmp,'probe.html');
    fs.writeFileSync(datei,`<!doctype html><html lang="de"><head><meta charset="utf-8">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'">
    <style>${css}</style></head><body data-takt>
    <div id="getrennt" class="banner" hidden></div><main>
    <header class="seitenkopf"><div class="kopfrahmen">
    <div class="nav-kopf">DepotSchlopf</div><div class="gemeinsam-kopf">Gemeinsam</div>
    <div class="frontwerte" data-teil="/teil/front"><div class="betriebspaar" data-start="probe" data-nothalt="frei">Papiergeld</div><div class="otterlampe" data-angebot="probe" data-aufgabenbild="1" data-faellig="0" data-luecke="false"><button type="button" class="otter-verlauf">Verlauf</button>
    <div class="meldungen"><a href="/einrichtung#update" data-meldung="lauf-pakete" data-signal="frage"><b>Windows wartet auf Dich</b><span>Prüfe die Pakete</span><small>Anleitung öffnen ›</small></a></div>
    <ol class="otter-historie" hidden><li>Abgleich abgeschlossen</li></ol></div></div>
    <section id="not-halt"><form data-pilz><button type="submit"><span>${tastzeichen}</span>NOT-HALT</button><small>Beide Bereiche</small><output></output></form></section>
    <div class="instrumente" data-teil="/teil/instrumente?profil=papier"><i hidden data-start="probe"></i><details class="vumeter" id="weltvergleich"><summary><svg viewBox="0 0 200 200"><path class="nadel" d="M10 10L50 90"/></svg><b>3,00 €</b></summary></details><div class="zaehlwerk"><dl><div><dt>Gebühren</dt><dd><b>12,00 €</b></dd></div></dl></div></div>
    </div><nav><a href='#ende'>Einrichtung</a></nav></header>
    <aside class="lagezeile" data-teil="/teil/lage?seite=beide"><a class="lage-papier" href="/papier/depot"><span>Depotwert</span><strong>120,00 €</strong><small>Heute</small></a><p><span>Papiergeld seit Start −145,42 € · Echtgeld seit Start 0,00 €</span><a href="/aufgaben">Für dich ist nichts offen</a></p></aside>
    <div id="hauptseite" data-teil="/teil/gemeinsam"><i hidden data-start="probe"></i><div class="uebersicht"><div class="betriebszeile">Aktuell</div><section id="offene-aufgaben">Aufgaben</section></div></div>
    <div class="aufgabenliste"><div data-teil="/teil/aufgabenliste"><h3 id="aufgaben-alle">Deine Aufgaben</h3><div data-aufgabenbild="1" class="aufgabenbefund"><p class="erledigt">Alles erledigt</p></div></div><p class="lesefehler">Verbindung wird geprüft</p></div>
    <div data-teil="/teil/echt-gateway"><i hidden data-start="probe"></i><button id="konto">Echtkonto prüfen</button></div>
    <button id="ende">Weitere Einstellungen</button></main>
    <script>
    window.EventSource=undefined;
    const messpunkte=()=>['#not-halt button','nav a','.nadel','.lagezeile a','#konto','#ende'].flatMap(s=>{
      const r=document.querySelector(s).getBoundingClientRect();return [r.x,r.y,r.width,r.height];
    });
    const ersterAufbau=messpunkte();
    const teile=new Map(Array.from(document.querySelectorAll('[data-teil]'),el=>[el.dataset.teil,el.innerHTML]));
    let phase=0;
    window.fetch=async url=>{
      if(phase===3 || (phase===1 && url.includes('instrumente')) || (phase===2 && url.includes('aufgabenliste')))throw Error('lokale Probe');
      if(url==='/teil/aufgabenliste' && phase===1){
        return {ok:true,text:async()=>teile.get(url).replace('data-aufgabenbild="1"','data-aufgabenbild="2"')};
      }
      if(url==='/teil/front' && phase>=2 && phase<5){
        const stand=phase===2?['echt-versand','halt','Versand ungeklärt']:['lauf-installation','arbeit','Update läuft'];
        return {ok:true,text:async()=>teile.get(url).replace('lauf-pakete',stand[0]).replace('data-signal="frage"','data-signal="'+stand[1]+'"').replace('Windows wartet auf Dich',stand[2])};
      }
      if(phase===5 && url.includes('/teil/instrumente?')){
        return {ok:true,text:async()=>'<i hidden data-start="probe"></i><details class="vumeter"><summary>Vergleichsdaten werden geprüft.</summary></details>'};
      }
      if(phase===5 && url.includes('/teil/lage?'))return {ok:true,text:async()=>teile.get(url).replace('120,00 €','–')};
      const html=url==='/teil/takt'?'<i data-start="probe" data-version="1-1-'+phase+'"></i>':teile.get(url);
      return {ok:true,text:async()=>html};
    };
    </script><script>${script}</script>
    <script>
    // Teste die Textwechsel auch direkt an der Umbruchgrenze, ohne Abruf oder Wartezeit.
    function lageStabil(){
      const knopf=document.querySelector('#not-halt button'),hebel=knopf.querySelector('svg');
      if(!hebel || hebel.getAttribute('aria-hidden')!=='true' || knopf.type!=='submit'){
        document.title='Tastzeichen fehlt';return false;
      }
      const pilz=knopf.closest('section');
      for(const klein of [false,true]){
        pilz.classList.toggle('abgesetzt',klein);
        const r=knopf.getBoundingClientRect(),symbol=hebel.getBoundingClientRect();
        const punkt=document.elementFromPoint(r.left+r.width/2,r.top+r.height/2);
        if(r.width<(klein?78:108) || r.height<(klein?76:100) || symbol.width!==(klein?52:72) ||
            !knopf.contains(punkt) || knopf.getAnimations({subtree:true}).some(a=>a.effect.getTiming().iterations===Infinity)){
          document.title='Not-Halt-Fläche '+[klein,r.width,r.height,symbol.width];return false;
        }
      }
      pilz.classList.remove('abgesetzt');
      const aufgabe=document.querySelector('.lagezeile p a');
      if(aufgabe.getAttribute('href')!=='/aufgaben' || aufgabe.getBoundingClientRect().height<44 ||
          getComputedStyle(aufgabe).textDecorationLine!=='none' ||
          getComputedStyle(document.querySelector('.otter-verlauf')).textDecorationLine!=='none'){
        document.title='Aufgabentaste';return false;
      }
      const lage=document.querySelector('.lagezeile'),link=lage.querySelector('p a');
      const p=link.parentElement,original=link.textContent;
      const hinweis=p.querySelector('span'),vorher=hinweis.textContent;
      hinweis.textContent='Einrichtung';
      lage.style.width='1356px';
      const mitte=e=>{const r=e.getBoundingClientRect();return r.top+r.height/2;};
      if(Math.abs(mitte(hinweis)-mitte(link))>1 || link.getBoundingClientRect().left-hinweis.getBoundingClientRect().right<6){
        document.title='Einrichtung und Aufgabentaste versetzt';return false;
      }
      hinweis.textContent=vorher;
      const y=()=>document.querySelector('.betriebszeile').getBoundingClientRect().top;
      const offen='Papiergeld seit Start noch offen · Echtgeld seit Start noch offen';
      const kachel=lage.querySelector(':scope > a');
      const weitere=[kachel.cloneNode(true),kachel.cloneNode(true)];
      p.before(...weitere);
      for(const breite of [320,390,480,576,610,660,740,800,910,960,1024,1440]){
        lage.style.width=breite+'px';
        const rechts=weitere[1].getBoundingClientRect();
        const taste=link.getBoundingClientRect();
        const spalte=rechts.width>taste.width+1?weitere[0].getBoundingClientRect():rechts;
        if(Math.abs(spalte.left-taste.left)>1 || Math.abs(spalte.right-taste.right)>1){
          document.title='Aufgabentaste außerhalb des Rasters bei '+breite+' px';return false;
        }
      }
      weitere.forEach(e=>e.remove());
      for(const breite of [320,390,480,576,610,660,740,800,910,960,1024,1440]){
        lage.style.width=breite+'px';
        link.textContent=original;
        const start=y();
        hinweis.textContent=offen;
        if(Math.abs(y()-start)>1){document.title='Bilanz springt bei '+breite+' px';return false;}
        hinweis.textContent=vorher;
        for(const text of ['Daten werden aktualisiert','Offene Aufgaben ansehen','Aufgaben unvollständig · prüfen','1 Aufgabe für dich','12 Aufgaben für dich',original]){
          link.textContent=text;
          if(Math.abs(y()-start)>1 || p.scrollWidth>p.clientWidth+1 ||
             (breite===1440 && (p.clientWidth<1400 || link.getBoundingClientRect().top-p.getBoundingClientRect().top>2))){
            document.title='Lagezeile springt bei '+breite+' px · '+text;
            return false;
          }
        }
      }
      // Breite Schrift auch ohne installierte Windows-Schriften nachstellen.
      hinweis.style.letterSpacing='0.2em';
      for(const breite of [320,610,660]){
        lage.style.width=breite+'px';
        const start=y();
        hinweis.textContent=offen;
        if(Math.abs(y()-start)>1 || hinweis.scrollWidth>hinweis.clientWidth+1){
          document.title='Breite Bilanz springt bei '+breite+' px um '+(y()-start)+' px';return false;
        }
        hinweis.textContent=vorher;
      }
      hinweis.style.removeProperty('letter-spacing');
      lage.style.removeProperty('width');
      return true;
    }
    // Die Testfelder liegen außerhalb des sichtbaren Bereichs, nehmen aber
    // am Layout teil. Gemessen wird jeweils der nächste Bedienpunkt.
    function aufgabenStabil(feld){
      for(const rahmen of ['<div class="aufgabenliste"><div data-teil="/teil/aufgabenliste">','<div class="uebersicht"><section id="offene-aufgaben">']){
        feld.innerHTML=rahmen+'<h3>Deine Aufgaben (0)</h3><div class="aufgabenbefund" tabindex="0"></div>'+
          (rahmen.includes('section')?'</section>':'</div>')+'</div><button>Nach Update suchen</button>';
        const status=feld.querySelector('.aufgabenbefund'),titel=feld.querySelector('h3');
        const messen=()=>feld.lastElementChild.getBoundingClientRect().top;
        const gut='<p class="erledigt">Alles erledigt</p>';
        const luecke='<div class="aufgabenalt">Stand wird geprüft · Letzter vollständiger Stand vom 20.12.2026 · 0 offene Aufgaben</div>'+
          '<div class="offen" role="status"><strong>Einzelne Aufgaben nicht lesbar</strong><ul>'+
          '<li>Papiergeld · Das gemeinsame Journal ist gerade belegt. Der Jahresrahmen wird beim nächsten Abruf geprüft.</li>'+
          '<li>Echtgeld · Prüfe KI-Budget und Freigabeschlüssel in der Einrichtung.</li></ul></div>';
        status.innerHTML=gut;
        const start=messen();
        for(const text of [luecke,gut,luecke,gut]){
          titel.textContent=text===gut?'Deine Aufgaben (0)':'Deine Aufgaben';
          status.innerHTML=text;
          if(Math.abs(messen()-start)>1 || feld.scrollWidth>feld.clientWidth+1 ||
             (status.scrollHeight>status.clientHeight+1 && getComputedStyle(status).overflowY!=='auto')){
            document.title='Aufgabenwechsel bei '+feld.style.width;return false;
          }
        }
      }
      return true;
    }
    function updatekarteSichtbar(feld){
      let oben;
      for(const html of ${JSON.stringify(aufgabenprobe)}){
        feld.innerHTML='<div data-teil="/teil/aufgaben">'+html+'</div>';
        const gruppe=feld.querySelector('.aufgabengruppe'), karte=feld.querySelector('#update-entscheidung');
        if(!karte?.open || gruppe.nextElementSibling!==karte || feld.querySelectorAll('#update-entscheidung').length!==1){
          document.title='Genau ein Update unter der Aufgabenliste erwartet';return false;
        }
        const suche=karte.querySelector('.updatesuche button'), neu=karte.querySelector('.neuerungen');
        const aktion=karte.querySelector('.aktionszeile a, form[action="/update-freigabe"] button, button.primaer:disabled');
        const titel=neu.querySelector('li');
        if(titel)titel.textContent='Langer Änderungstitel mit mehreren Zeilen zur Prüfung des Umbruchs. '.repeat(3);
        const r=karte.getBoundingClientRect(), s=suche.getBoundingClientRect(), n=neu.getBoundingClientRect();
        oben ??= s.top;
        const jederzeit=feld.querySelector('#aufgaben-jederzeit'), y=jederzeit.getBoundingClientRect().top;
        gruppe.replaceChildren();
        if(!aktion || Math.abs(s.top-oben)>1 || Math.abs(suche.getBoundingClientRect().top-oben)>1 ||
           Math.abs(jederzeit.getBoundingClientRect().top-y)>1 || karte.scrollHeight>karte.clientHeight+1 ||
           karte.scrollWidth>karte.clientWidth+1 || feld.scrollWidth>feld.clientWidth+1 ||
           [suche,aktion,neu].some(el=>{
             const b=el.getBoundingClientRect();
             return !b.height || b.top<r.top || b.bottom>r.bottom || b.left<r.left || b.right>r.right;
           }) || (feld.clientWidth>=1024 && n.left<s.right) ||
           (feld.clientWidth<=740 && n.top<aktion.getBoundingClientRect().bottom)){
          document.title='Updatekarte verdeckt oder verschoben bei '+feld.style.width;return false;
        }
      }
      return true;
    }
    function aufgabenseiteStabil(feld){
      const namen=['Papierhandel','Echt-Gateway · 4001','Cash-Konto',
        'Technische Abnahme','Persönliche Freigabe','Echtgeldhandel'];
      const ampeln=namen.map(name=>'<a href="/aufgaben"><span class="glas"></span><strong>'+name+
        '</strong><span>Prüfung offen</span></a>').join('');
      feld.innerHTML='<div data-teil="/teil/aufgaben"><div data-aufgabenbild="1"><section>'+
        '<p><a href="/einrichtung">Zurück zur Einrichtung</a></p><h2>Deine Aufgaben</h2>'+
        '<div class="echtweg"><h3>Weg zum Echtgeld</h3><div class="echtfelder">'+ampeln+'</div><p></p></div>'+
        '<div class="aufgabenbefund" tabindex="0"></div><div class="aufgabengruppe" tabindex="0"></div>'+
        '<details id="aufgaben-jederzeit"><summary>Jederzeit</summary></details></section></div></div>'+
        '<button type="button">Weiter</button>';
      const hinweis=feld.querySelector('.echtweg>p'),befund=feld.querySelector('.aufgabenbefund');
      const gruppe=feld.querySelector('.aufgabengruppe'),jederzeit=feld.querySelector('summary');
      const messen=()=>[befund,gruppe,jederzeit,feld.lastElementChild].map(el=>el.getBoundingClientRect().top);
      const karte='<details class="aufgabe"><summary>IB Gateway anmelden · Papiergeld · Erledigt</summary></details>';
      const offen='<details class="aufgabe" open><summary>Gateway prüfen · Nötig</summary>'+
        '<p>Bitte die Einstellungen und die Verbindung zum Gateway prüfen.</p><button>Öffnen</button></details>';
      const fehler='<div class="aufgabenalt">Stand wird geprüft · Letzter vollständiger Stand vom 20.12.2026 17:31 MEZ · 0 offene Aufgaben</div>'+
        '<div class="offen" role="status"><strong>Einzelne Aufgaben nicht lesbar</strong><ul>'+
        '<li>Papiergeld · Das gemeinsame Journal ist gerade belegt. Der Jahresrahmen wird beim nächsten Abruf geprüft.</li>'+
        '<li>Echtgeld · Prüfe KI-Budget und Freigabeschlüssel in der Einrichtung.</li>'+
        '<li>Anbieterprotokoll · Prüfe die Einträge in anbieter.txt.</li></ul></div>';
      let start;
      for(const [text,status,karten] of [
        ['Bereit','Du musst gerade nichts tun.',karte],
        ['Papierproben oder anschließender Papierabgleich noch offen.',fehler,''],
        ['Nachweise und weitere Schritte prüfen. '.repeat(12),'Offene Aufgaben zuerst',offen.repeat(9)],
        ['Bereit','Du musst gerade nichts tun.',karte]]){
        hinweis.textContent=text;befund.innerHTML=status;gruppe.innerHTML=karten;
        if(status===fehler && feld.clientWidth===1440 &&
           (befund.scrollHeight>befund.clientHeight || befund.scrollTop!==0 ||
            befund.querySelector('li:last-child').getBoundingClientRect().bottom>befund.getBoundingClientRect().bottom+1)){
          document.title='Aufgabenhinweis bei 1440 px verdeckt';return false;
        }
        if(feld.clientWidth===1440 && (gruppe.clientHeight>180 || befund.clientHeight>90)){
          document.title='Aufgaben zu hoch';return false;
        }
        const punkte=messen();
        if(!start)start=punkte;
        if(punkte.some((y,i)=>Math.abs(y-start[i])>1) || feld.scrollWidth>feld.clientWidth+1 ||
           [hinweis,befund,gruppe].some(el=>el.scrollHeight>el.clientHeight+1 && getComputedStyle(el).overflowY!=='auto')){
          document.title='Aufgabenseite springt bei '+feld.style.width;return false;
        }
        if(gruppe.querySelector('button')){
          for(const el of [gruppe,hinweis]){
            el.scrollTop=el.scrollHeight;
            if(el.scrollTop<1 || el.scrollTop+el.clientHeight<el.scrollHeight-1){
              document.title='Inhalt nicht erreichbar';return false;
            }
          }
        }
      }
      return true;
    }
    function instrumenteStabil(feld){
      const namen=['Broker','Abgleich','Halt','Käufe','Freigabe','TENTAKEL'];
      feld.innerHTML='<section class="statuspanel"><div class="signal" data-signalart=""><button>Signalton</button></div>'+
        '<div class="statuspanel-lampen">'+namen.map(name=>'<div class="statuspanel-gruppe"><details class="statuslampe" id="statuslampe-'+name.toLowerCase()+'">'+
          '<summary><span class="statuslampe-name">'+name+'</span><span class="statuslampe-wert">Bereit</span></summary></details></div>').join('')+
        '</div></section><button>Weiter</button>';
      const lampen=feld.querySelectorAll('.statuslampe');
      const messen=()=>feld.lastElementChild.getBoundingClientRect().top;
      const start=messen();
      for(const wert of ['Zuletzt bereit','Wartet auf GPU','Auftrag ungeklärt','Bereit']){
        lampen[5].querySelector('.statuslampe-wert').textContent=wert;
        if(Math.abs(messen()-start)>1 || feld.scrollWidth>feld.clientWidth+1 ||
          (feld.clientWidth>=1200 && lampen[0].offsetTop!==lampen[5].offsetTop)){
          document.title='TENTAKEL bei '+feld.style.width;return false;
        }
      }
      return true;
    }
    var generation=0;
    ${gesehenModul()}
    ${ausschnittVon('function passt(alt, neu)', 'function lesemarke(')}
    function monatswerteStabil(feld){
      const zahl=gross=>'<b data-walzen="Mehrwert"><span><span>'+(gross?'−<i>1</i>.</span><span>':'')+
        '<i>0</i><i>1</i><i>2</i>,<i>3</i><i>4</i> €</span></span></b>';
      const monat=(luecke,gross,zeit)=>'<div class="instrumente" style="--rand:0px;--teilbreite:25%">'+
        '<details class="vumeter"><summary>Vergleich</summary></details><div class="zaehlwerk">'+
        '<small class="monatskopf"><span>Monat · '+zeit+'</span></small><dl>'+
        ['KI gebucht','Ordergebühren','KI-Budget','Reserviert','Mehrwert','KI je Beschluss'].map(name=>
          '<div><dt>'+name+'</dt><dd>'+(name!=='Mehrwert'?zahl(false):luecke?'<b>OFFEN</b>':
            zahl(gross)+'<small class="messdatum">Stand 17.12.2026</small>')+'</dd></div>').join('')+
        '</dl><div class="monatsinfo">'+(luecke?'<strong>KI-Budget ausgeschöpft</strong>':'')+
        '<div class="monatshinweise" tabindex="0">'+(luecke?'<small>Reserviert · Kein offener KI-Betrag aus diesem Monat.</small>'.repeat(6):'')+
        '<small>13 abgeschlossene Beschlüsse</small></div></div></div></div><button>Weiter</button>';
      feld.dataset.ablesung='27.12.2026, 12:34:56';
      feld.innerHTML=monat(false,false,'12/2026');
      const messen=()=>feld.lastElementChild.getBoundingClientRect().top;
      const start=messen();
      for(const [luecke,gross] of [[true,false],[true,false],[false,true],[false,false]]){
        teilErneuern(feld,monat(luecke,gross,'12/2026'));
        const datum=feld.querySelector('dd .messdatum'),hinweise=feld.querySelector('.monatshinweise');
        if(Math.abs(messen()-start)>1 || feld.querySelectorAll('dd .messdatum').length!==1 ||
          datum.textContent!=='Stand 17.12.2026'+(luecke?' · Gelesen 27.12.2026, 12:34:56':'') ||
          datum.getBoundingClientRect().top<datum.parentElement.getBoundingClientRect().bottom-1 ||
          Array.from(feld.querySelectorAll('[data-walzen]>span')).some(e=>e.scrollWidth>e.clientWidth+1)){
          document.title='Walzen oder Datum bei '+feld.style.width;return false;
        }
        hinweise.scrollTop=hinweise.scrollHeight;
        if(hinweise.scrollTop+hinweise.clientHeight<hinweise.scrollHeight-1){
          document.title='Monatshinweise nicht erreichbar';return false;
        }
      }
      teilErneuern(feld,monat(true,false,'01/2027'));
      if(feld.querySelector('dd .messdatum')){document.title='Wert aus dem Vormonat';return false;}
      return true;
    }
    function depotwerteStabil(feld){
      const depot=ok=>'<div class="uebersicht"><section id="blick-echt" class="depotblick echt">'+
        '<div class="messwerte"><div><p class="quelle">Handelsbudget ohne Reserve'+
        (ok?'<br><small>Echtjournal · kein offener Auftrag</small>':'')+'</p><dl class="depotwerte">'+
        ['Depotwert','Bargeld','Gewinn/Verlust seit Start'].map((name,i)=>'<div><dt>'+name+'</dt><dd>'+
          (ok?['1.000,00 €','987,65 €','−12,35 € (−1,23 %)'][i]:'OFFEN')+'</dd></div>').join('')+
        (ok?'<div><dt>Ergebnis am 27.12.2026</dt><dd>−123,45 €</dd></div>':'')+
        '</dl><p class="leise">'+(ok?'Nur Bargeld · kein Kurs erforderlich':'Depotstand nicht verfügbar')+
        '</p><p class="letzter-auftrag">Letzter Auftrag</p></div></div></section></div>';
      feld.dataset.ablesung='27.12.2026, 12:34:56';
      feld.innerHTML=depot(true);
      const messen=()=>feld.querySelector('.letzter-auftrag').getBoundingClientRect().top;
      const start=messen();
      for(const ok of [false,false,true]){
        teilErneuern(feld,depot(ok));
        const daten=feld.querySelectorAll('.depotwerte .messdatum');
        const sprung=messen()-start;
        const ueberlappt=Array.from(daten).some(d=>
          d.getBoundingClientRect().top<d.parentElement.getBoundingClientRect().bottom-1);
        if(Math.abs(sprung)>1 || daten.length!==(ok?0:3) || ueberlappt){
          document.title='Depotwerte bei '+feld.style.width+' · Sprung '+sprung+
            ' px · Datumsfelder '+daten.length+' · Überlappung '+ueberlappt;return false;
        }
      }
      return true;
    }
    function anzeigenStabil(){
      const probe=document.createElement('div');
      document.querySelector('main').append(probe);
      const html=(wert,text)=>'<span data-schluessel="test" data-roh="'+wert+'" data-tagesdelta="100">'+text+'</span><button>Weiter</button>';
      probe.innerHTML=html(1,'1,00');
      const position=()=>probe.lastElementChild.getBoundingClientRect().top;
      const start=position();
      function wechsel(alt,neu,wert,text){
        teilErneuern(probe,html(wert,text),wertFolgt(alt,neu));
        if(Math.abs(position()-start)>=4)return -1;
        return probe.querySelectorAll('[data-wechsel]').length;
      }
      if(wechsel('t1','t1',1,'1,00') || wechsel('t1','t2',2,'2,00')!==1 ||
         !probe.querySelector('[data-differenz]') || wechsel('t2','t4',3,'3,00') ||
         wechsel('t4','t5',4,'4,00')!==1 || wechsel('t5',undefined,5,'5,00')){
        document.title='Wertwechsel oder Layoutsprung';return false;
      }
      probe.remove();
      const feld=document.createElement('div');
      feld.style.cssText='position:fixed;left:0;top:0;visibility:hidden;pointer-events:none;container-type:inline-size';
      feld.dataset.teil='/teil/probe';
      document.querySelector('main').append(feld);
      const faelle=[
        ['Betrieb','<div class="uebersicht"><div class="betriebszeile"><p data-text></p><p class="datenquelle">Datenbasis · Datenstand verfügbar</p></div></div>',
         'Aktuell · Bereit','Aktuell · DepotSchlopf wartet auf den nächsten Abruf der Börsentermine am 21.12.2026 um 07:20 Uhr.'],
        ['Termin','<div class="uebersicht"><p class="ereignistermin" data-text></p></div>',
         'Termin offen','Nächster Börsentermin · Montag, 21.12.2026 um 09:00 Uhr'],
        ['Konto','<div class="uebersicht"><p class="bereichsgrund" data-text></p></div>',
         'Abgleich erfolgreich','Papierproben oder anschließender Papierabgleich noch offen.'],
        ['Auftrag','<div class="messwerte"><div><p class="letzter-auftrag"><strong>Letzter Auftrag</strong><span data-text></span></p></div></div>',
         'Kein Auftrag','Kauf · 2 × iShares Core MSCI World UCITS ETF · liegt beim Papiermakler'],
        ['Instrument','<details class="vumeter"><summary><b data-text></b><small>Vergleich mit EUNL</small></summary></details>',
         '0,00 %','Stand 17.12.2026 · Die Abschlussreihe ist lückenhaft.'],
        ['Gateway','<div class="gatewaypaar"><div><small data-text></small></div></div>',
         'Bereit','Verbindung wird geprüft.'],
        ['Aufgaben','<div class="aufgabenliste"><div data-teil="/teil/aufgabenliste"><p data-text></p></div></div>',
         'Keine Aufgabe','Die Anzeige hat sich während des Lesens geändert.'],
        ['Otter','<div class="otterlampe"><i></i><div class="meldungen"><a data-text></a></div></div>',
         'Keine fällige Aufgabe','Einzelne Aufgaben nicht lesbar'],
        ['Statuslampe','<div class="statuspanel"><details class="statuslampe"><summary><span class="statuslampe-wert" data-text></span></summary></details></div>',
         'Bereit','Daten werden geprüft'],
        ['Live','<div data-teil="/teil/live"><p data-taetigkeit data-text></p></div>',
         'Bereit','Papiergeld · Abgleich wird vorbereitet'],
        ['Status','<p data-heute data-text></p>','Bereit','Heute · Der nächste Abgleich steht noch aus.']
      ];
      try{
        for(const breite of [320,390,480,576,740,1024,1440]){
          feld.style.width=breite+'px';
          if(!monatswerteStabil(feld) || !depotwerteStabil(feld))return false;
          if(!aufgabenStabil(feld) || !aufgabenseiteStabil(feld) || !updatekarteSichtbar(feld) || !instrumenteStabil(feld))return false;
          for(const [name,html,kurz,lang] of faelle){
            feld.innerHTML=html+'<button type="button">Weiter</button>';
            const text=feld.querySelector('[data-text]');
            const messen=wert=>{
              text.textContent=wert;
              return feld.lastElementChild.getBoundingClientRect().top;
            };
            const start=messen(kurz);
            if(Math.abs(messen(lang)-start)>1 || feld.scrollWidth>feld.clientWidth+1 ||
               (text.clientHeight>0 && text.scrollHeight>text.clientHeight+1) ||
               Math.abs(messen(kurz)-start)>1){
              document.title='Sprung '+name+' bei '+breite+' px';return false;
            }
          }
        }
        feld.style.width='390px';
        feld.innerHTML='<div id="update-hinweis" data-teil="/teil/update-hinweis"></div><button>Weiter</button>';
        const position=()=>feld.lastElementChild.getBoundingClientRect().top;
        const leer=position();
        feld.firstChild.innerHTML='<p class="update-angebot">Neue Version verfügbar · <a>Ansehen</a></p>';
        if(Math.abs(position()-leer)>1){document.title='Update verschiebt Kopf';return false;}
        feld.innerHTML='<p>Anzeige</p><ol><li>Eintrag</li></ol><div class="anleitung"><p>Hilfe</p></div>';
        if(getComputedStyle(feld.firstChild).maxInlineSize!=='none' ||
           getComputedStyle(feld.querySelector('li')).maxInlineSize!=='none' ||
           getComputedStyle(feld.querySelector('.anleitung p')).maxInlineSize==='none'){
          document.title='Lesebreite falsch';return false;
        }
        return true;
      }finally{feld.remove();}
    }
    const ort=()=>['#not-halt button','nav a','.nadel','.zaehlwerk dd','.lagezeile a','#konto','#ende'].flatMap(s=>{
      const r=document.querySelector(s).getBoundingClientRect();return [r.x,r.y,r.width,r.height];
    });
    let ausgang;
    function messen(n){
      if(n===1 || n===4){
        const gemischt=document.body.hasAttribute('data-aufgabenwechsel');
        const offen=document.querySelector('.lagezeile p a').textContent.includes('Daten werden aktualisiert');
        const gruen=getComputedStyle(document.querySelector('.aufgabenbefund .erledigt')).display!=='none';
        if(gemischt!==(n===1) || offen!==gemischt || gruen===gemischt){
          document.title='Uneinheitliche Aufgaben '+n;return;
        }
      }
      const platte=document.querySelector('.otter-karte');
      if(!platte || platte.hidden!==(n!==0 && n!==2 && n!==5)){document.title='Rückfrage '+n;return;}
      if(!platte.hidden){
        const halt=document.querySelector('#not-halt button'),r=halt.getBoundingClientRect();
        const karte=platte.getBoundingClientRect();
        if(n===0){
          const ziel=platte.querySelector('a');
          if(!ziel || ziel.getAttribute('href')===null || ziel.getBoundingClientRect().height<44 ||
              getComputedStyle(ziel).textDecorationLine!=='none' || !parseFloat(getComputedStyle(ziel).borderLeftWidth)){
            document.title='Update-Taste fehlt';return;
          }
        }
        if(karte.height<40 || (karte.top<r.bottom && karte.bottom>r.top) ||
           platte.querySelector('form') || (n===2 && !platte.textContent.includes('Versand ungeklärt'))){
          document.title='Platte oder Not-Halt '+n;return;
        }
        platte.lastElementChild.click();
        if(!platte.hidden){document.title='Später';return;}
      }
      if(n===4){
        document.querySelector('.otter-verlauf').click();
        if(!platte.textContent.includes('Abgleich abgeschlossen') || !platte.textContent.includes('Update läuft')){
          document.title='Verlauf fehlt';return;
        }
        platte.lastElementChild.click();
      }
      if(n===0){
        const rand=document.querySelector('.meldungen').getBoundingClientRect();
        const link=document.querySelector('.meldungen small').getBoundingClientRect();
        if(link.left-rand.left<3 || rand.right-link.right<3 || rand.bottom-link.bottom<3){
          document.title='Rahmen der Anleitung abgeschnitten';return;
        }
        const platte=document.querySelector('.instrumente').getBoundingClientRect();
        const oben=document.querySelector('.vumeter').getBoundingClientRect().top-platte.top;
        const unten=platte.bottom-document.querySelector('.zaehlwerk').getBoundingClientRect().bottom;
        if(Math.abs(oben-unten)>1){document.title='Instrumente nicht mittig';return;}
      }
      const xy=ort();
      if(!n)ausgang=xy;
      if(!document.querySelector('.instrumente').dataset.ablesung || !document.querySelector('.anzeigerahmen')){document.title='Skript fehlt';return;}
      const diff=xy.findIndex((x,i)=>Math.abs(x-ausgang[i])>1);
      const unklar=document.body.hasAttribute('data-ungeklaert');
      const sichtbar=s=>getComputedStyle(document.querySelector(s)).visibility==='visible';
      if(diff>=0 || unklar!==(n===3) || sichtbar('#konto')===unklar || !sichtbar('.nadel') ||
         !sichtbar('#not-halt button') || document.querySelector('.instrumente').hasAttribute('data-lesepause')!==(n===1 || n===5) ||
         !!document.querySelector('.aufgabenliste [hidden]')!==(n===2 || n===3)){
        document.title='Fehler '+[n,diff,xy[diff],ausgang[diff],unklar,sichtbar('#konto'),sichtbar('.nadel'),sichtbar('#not-halt button'),document.querySelector('.instrumente').hasAttribute('data-lesepause'),!!document.querySelector('.aufgabenliste [hidden]')];return;
      }
      if(n===5 && (!document.querySelector('.instrumente .zaehlwerk').textContent.includes('12,00 €') ||
          !document.querySelector('.instrumente .vumeter').textContent.includes('3,00 €'))){
        document.title='Unvollständige Instrumente übernommen';return;
      }
      if(n===5 || n===6){
        const wert=document.querySelector('.lagezeile strong');
        if(document.querySelector('.lagezeile .messdatum') || wert.dataset.fruehererWert!==undefined ||
           wert.textContent!==(n===5?'–':'120,00 €')){
          document.title=n===5?'Fehlender Depotwert ersetzt':'Aktueller Depotwert fehlt';return;
        }
        if(n===6){document.title='Stabil';return;}
      }
      phase++;
      setTimeout(()=>messen(phase),phase===4?5000:2000);
    }
    if(messpunkte().some((wert,i)=>Math.abs(wert-ersterAufbau[i])>1)){
      document.title='Sprung beim ersten Aufbau';
    }else if(lageStabil() && anzeigenStabil())setTimeout(()=>messen(0),100);
    </script></body></html>`);
    const sprung=path.join(tmp,'sprung.html');
    fs.writeFileSync(sprung,`<!doctype html><meta charset="utf-8"><title>Start</title>
    <style>${css}</style><div hidden id="getrennt"></div><main>
    <header><div class="kopfrahmen"><h1 class="nav-marke"><a href="/">DepotSchlopf</a></h1></div></header>
    <div id="teil"><section><h2><a href="/echt/">Echtgeld</a></h2></section></div>
    <a href='#probe'>Zum Ziel</a><a href='#fehlt'>Fehlt</a><a href='#not-halt'>Halt</a>
    <a href='#sec-kontakt'>Kontakt</a>
    <details class="gespraechsliste" open><summary>Gespräche</summary><aside>
      <a href="#gespraech-0">Erstes</a><a href="#gespraech-1">Zweites</a>
    </aside></details>
    <div class="unterhaltungen"><div class="ki-lauf" id="gespraech-0">Eins</div>
      <div class="ki-lauf" id="gespraech-1">Zwei</div></div>
    <details id="sec-kontakt"><summary>SEC: Kontakt eintragen</summary><p>Optional</p>
    <form><label for="sec-kontakt-wert">Name und E-Mail für SEC-Abrufe</label>
    <input id="sec-kontakt-wert" type="password"><button>Kontakt speichern</button></form></details>
    <section id="not-halt">Halt</section><div style="height:150vh"></div>
    <details><summary>Test</summary><section id="probe"><h2>Ziel</h2><button>Bedienung</button></section></details>
    <section id="taetigkeit"><h2>Tätigkeit</h2></section><div style="height:90vh"></div></main>
    <script>
    window.fetch=()=>new Promise(()=>{});window.EventSource=undefined;
    sessionStorage.setItem('sprungseite','ja');
    // Auch ohne LayoutShift API. Den Größenwechsel unabhängig von der virtuellen Chrome-Uhr auslösen.
    window.PerformanceObserver=undefined;
    let messung;
    window.ResizeObserver=class{constructor(f){this.f=f} observe(el){if(el.matches('.kopfrahmen'))messung=this.f}
      unobserve(){} disconnect(){}};
    window.requestAnimationFrame=f=>setTimeout(f,16);
    </script><script>${script}</script><script>
    for(const tier of ['maus','dachs']){
      const figur=document.createElement('div');
      figur.className='kopffigur '+tier;
      figur.innerHTML='<span class="glas"></span>';
      document.body.append(figur);
      const puls=()=>getComputedStyle(figur.firstChild,'::after').animationName;
      figur.dataset.licht='an';
      const bewegt=matchMedia('(prefers-reduced-motion:no-preference) and (forced-colors:none)').matches;
      if(puls()!==(bewegt?'meldepuls':'none'))throw Error(document.title=tier+' Arbeitslicht');
      figur.dataset.licht='aus';
      if(puls()!=='none')throw Error(document.title=tier+' Ruhezustand');
      figur.remove();
    }
    const titel=document.querySelector('main > div#teil h2');
    if(titel.querySelector(".sprungknopf") || !titel.hasAttribute('data-ziel') || document.activeElement!==titel ||
      document.querySelector('header [data-ziel],header .sprungknopf'))throw Error(document.title='Markenlogo');
    const ziel=document.getElementById('probe'),links=document.querySelectorAll('main>a');
    links[0].click();
    const r=ziel.getBoundingClientRect();
    if(!ziel.parentElement.open || r.top<0 || r.bottom>innerHeight || document.activeElement!==ziel ||
      !ziel.hasAttribute('data-ziel') || !ziel.querySelector('.sprungknopf') ||
      !document.querySelector('.sprunglicht'))throw Error(document.title='Sprung');
    const licht=document.querySelector('.sprunglicht');
    function pruefeRand(){
      const z=ziel.getBoundingClientRect(), l=licht.getBoundingClientRect(), stil=getComputedStyle(licht);
      const abstand=[z.top-l.top,l.right-z.right,l.bottom-z.bottom,z.left-l.left];
      const platz=[z.top,document.documentElement.clientWidth-z.right,innerHeight-z.bottom,z.left];
      const innen=[stil.paddingTop,stil.paddingRight,stil.paddingBottom,stil.paddingLeft];
      if(parseFloat(getComputedStyle(ziel).outlineOffset)<0 ||
         platz.some((px,i)=>Math.abs(abstand[i]-Math.min(6,px))>.1 ||
           parseFloat(innen[i])>Math.max(0,abstand[i]-2)+.1)){
        throw Error(document.title='Rahmen verdeckt Inhalt');
      }
    }
    pruefeRand();
    ziel.style.cssText='position:fixed;inset:0 auto auto 0;width:50%;margin:0';
    window.dispatchEvent(new Event('resize'));
    pruefeRand();
    ziel.style.cssText='';
    window.dispatchEvent(new Event('wheel'));
    if(document.querySelector('[data-ziel]'))throw Error(document.title='Abbruch');
    links[3].click();
    const sec=document.querySelector('#sec-kontakt');
    const eingabe=sec.querySelector('input').getBoundingClientRect(), speichern=sec.querySelector('button').getBoundingClientRect();
    if(!sec.open || !sec.hasAttribute('data-ziel') || sec.querySelector('.sprungknopf') ||
       Math.abs(eingabe.height-speichern.height)>1 || sec.scrollWidth>sec.clientWidth+1 ||
       sec.getBoundingClientRect().bottom-Math.max(eingabe.bottom,speichern.bottom)<6)
      throw Error(document.title='Kontaktformular');
    links[2].click();
    if(document.querySelector('[data-ziel]'))throw Error(document.title='Halt');
    links[1].click();
    const kopf=document.querySelector('.kopfrahmen');
    kopf.style.paddingBottom='100px';kopf.textContent='Privater Testinhalt';messung();
    window.requestAnimationFrame(()=>{
      kopf.style.paddingBottom='78px';messung();
    });
    setTimeout(()=>{
      const fach=document.getElementById('zappel-schreiber');
      fach.open=true;
      fach.dispatchEvent(new Event('toggle'));
      const zeilen=fach.querySelector('pre').textContent;
      if(!zeilen.includes('.kopfrahmen') || zeilen.includes('Privater'))throw Error(document.title='Messung');
      if(!zeilen.includes('Δh -22') || !zeilen.includes(' ms · .kopfrahmen'))
        throw Error(document.title='Schneller Rücksprung');
      const kopie=Array.from(fach.querySelectorAll('button')).find(b=>b.textContent==='Zappel-Analyse kopieren');
      let kopiert;
      Object.defineProperty(navigator,'clipboard',{value:{writeText:t=>{kopiert=t}}});
      kopie.click();
      if(!kopiert?.endsWith(zeilen) || kopiert.includes('Privater'))throw Error(document.title='Zappel-Kopie');
      fach.querySelector('button').click();
      if(fach.querySelector('pre').textContent.includes('.kopfrahmen'))throw Error(document.title='Löschen');
      if(document.querySelector('.sprungfehler')?.textContent!=='Ziel nicht gefunden')throw Error(document.title='Fehlendes Ziel');
      const [eins,zwei]=document.querySelectorAll('.gespraechsliste a');
      const sichtbar=link=>document.querySelector(link.hash).getClientRects().length>0;
      if(!sichtbar(eins)||sichtbar(zwei)||!eins.hasAttribute('aria-current'))throw Error(document.title='Erstes Gespräch');
      window.addEventListener('hashchange',()=>{
        if(!sichtbar(eins)&&sichtbar(zwei)&&!eins.hasAttribute('aria-current')&&
           zwei.getAttribute('aria-current')==='location')document.title='Geprüft';
      },{once:true});
      zwei.click();
    },1750);
    </script>`);
    // Beim Suchen bleibt auch eine nur teilweise sichtbare Einrichtung an Ort und Stelle.
    const suche=path.join(tmp,'suche.html');
    fs.writeFileSync(suche,`<!doctype html><meta charset="utf-8"><title>Start</title>
      <style>${grundstil}\n${css}</style><body data-takt><div id="getrennt" hidden></div>
      <main><div style="height:130vh"></div><section id="update"><h2>Update</h2>
      <div data-teil="/teil/update">${suchprobe[0]}</div></section>
      <div style="height:150vh"></div></main><script>
      const staende=${JSON.stringify([...suchprobe.slice(0,4),suchprobe[6]])}, start=document.querySelector('[data-start]').dataset.start;
      let phase=0, gesendet=0;
      window.EventSource=undefined;
      window.fetch=async (url,opt)=>{
        if(url==='/ausfuehren'){
          if(opt.method!=='POST' || opt.body.get('art')!=='update_pruefen' || !opt.body.get('t') ||
             opt.body.get('antwort')!=='kurz' || opt.body.has('geprueft')) throw Error('Formular');
          gesendet++;
          return new Response('eingereiht');
        }
        return new Response(url==='/teil/takt'?'<i data-start="'+start+'" data-version="1-1-'+phase+'"></i>':staende[phase]);
      };
      </script><script>${script}</script><script>
      const taste=()=>document.querySelector('.updatesuche button');
      const ort=()=>{const r=taste().getBoundingClientRect();return [scrollY,r.x,r.y,r.width,r.height,
        document.querySelector('#update-verlauf').getBoundingClientRect().top];};
      setTimeout(()=>{
        taste().scrollIntoView({block:'center'});
        const vorher=ort(), url=location.href;
        const pruefe=text=>{
          const nachher=ort();
          if(phase===4)nachher.pop(); // Die neuen Details stehen unter der Suchzeile.
          if(gesendet!==1 || location.href!==url || !taste().textContent.includes(text) ||
              nachher.some((v,i)=>Math.abs(v-vorher[i])>1))throw Error(document.title='Sprung bei '+text);
        };
        taste().click();taste().click();
        setTimeout(()=>{pruefe('eingereiht');phase=1;},100);
        setTimeout(()=>{pruefe('wartet');phase=2;},2100);
        setTimeout(()=>{pruefe('läuft');phase=3;},4100);
        setTimeout(()=>{pruefe('Nach Update suchen');phase=4;},6100);
        setTimeout(()=>{pruefe('Erneut suchen');if(phase===4 && !taste().disabled)document.title='Geprüft';},8100);
      },200);
      </script>`);
    for(const breite of [390,1344]){
      const dom=pruefeChrome('suche'+breite,breite+',666',9000,require('node:url').pathToFileURL(suche).href);
      assert.equal(dom.match(/<title>([^<]*)<[/]title>/)?.[1],'Geprüft',breite+' px Updatesuche');
    }
    // Die ausgelieferte Navigation im kleinen Fenster, ohne Dienst und ohne Auftragsversand.
    for(const fall of ['bestaetigen','abschluss','neustart']){
      const probe=path.join(tmp,fall+'.html');
      const ziel=require('node:url').pathToFileURL(probe);
      if(fall!=='bestaetigen')ziel.hash='update';
      if(fall==='abschluss')ziel.search='?m=update&update_nr=42';
      fs.writeFileSync(probe,`<!doctype html><meta charset="utf-8"><title>Start</title>
      <style>${css}body{margin:0}section{padding:10px}</style>
      <div hidden id="getrennt"></div><main><header style="height:110vh"></header>
      ${fall==='bestaetigen'?`<section><form action="/ausfuehren" method="post">
        <input type="hidden" name="art" value="update"><label><input type="checkbox" required>Neustart</label>
        <div class="aktionszeile"><button>Ja, Update installieren</button></div></form></section>`:
        `<section role="status" class="meldung updateauftrag"></section>
        <p class="meldungs-aktion"><a href="#verlauf">Auftrag und Ergebnis ansehen</a></p>
        <div id="teil"><section style="height:45vh"></section>
        <section id="update"><h2>Update</h2><div data-teil="/teil/update">
        <i hidden data-update-nr="42" data-stand="fertig"></i>
        <button>Nach Update suchen</button></div></section></div>`}
      <div style="height:150vh"></div></main><script>
      window.fetch=()=>new Promise(()=>{});window.EventSource=undefined;
      const fall='${fall}';
      if(fall==='neustart')history.replaceState({updateOben:-80,probe:1},'');
      </script><script>${script}</script><script>
      window.addEventListener('pageshow',()=>{
        const rect=s=>document.querySelector(s).getBoundingClientRect();
        const sichtbar=s=>rect(s).top>=0 && rect(s).bottom<=innerHeight+1;
        if(fall==='neustart'){
          if(Math.abs(rect('#update').top+80)<=1 && history.state.probe===1 &&
             !('updateOben' in history.state))document.title='Geprüft';
        }else if(fall==='bestaetigen'){
          if(sichtbar('label') && sichtbar('button') && !document.querySelector('input[type=checkbox]').checked)
            document.title='Geprüft';
        }else if(sichtbar('#update .updateauftrag') && sichtbar('button')){
          const vorher=rect('button').top, y=scrollY;
          setTimeout(()=>{
            if(!document.querySelector('.updateauftrag,.meldungs-aktion') &&
              Math.abs(rect('button').top-vorher)<=1 && Math.abs(scrollY-y)<=1)document.title='Geprüft';
          },5100);
        }
      });
      </script>`);
      const dom=pruefeChrome('profil-'+fall,'390,540',fall==='abschluss'?5500:500,ziel.href);
      assert.equal(dom.match(/<title>([^<]*)<[/]title>/)?.[1],'Geprüft','Update: '+fall);
    }
    for(const breite of [600,1280]){
      const dom=pruefeChrome('licht'+breite,breite+',960',2400,require('node:url').pathToFileURL(sprung).href);
      assert.equal(dom.match(/<title>([^<]*)<[/]title>/)?.[1],'Geprüft',breite+' px Sprungziel');
    }
    for(const breite of [390,1440]){
      const dom=pruefeChrome('profil'+breite,breite+',960',17500,require('node:url').pathToFileURL(datei).href);
      assert.equal(dom.match(/<title>([^<]*)<[/]title>/)?.[1],'Stabil',breite+' px: '+dom.match(/<title>[^<]*/)?.[0]);
    }
  }finally{fs.rmSync(tmp,{recursive:true,force:true,maxRetries:3});}
});
"##;

/// Die Probe startet in einem eigenen Prozess mit privaten temporären Dateien. Auch
/// bei einem echten laufenden Wächter darf sie dessen Sperre und Port nicht übernehmen.
fn doppelstart_kind(temp: &Path) -> Result<Command, String> {
    let mut kind = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    kind.args([
        "--exact",
        "gegenprobe_doppelstart_bei_portluecke_beruehrt_update_nicht",
        "--nocapture",
    ])
    .env("TEMP", temp)
    .env("TMP", temp)
    .env("TMPDIR", temp)
    .env(
        "GIT_CONFIG_GLOBAL",
        if cfg!(windows) { "NUL" } else { "/dev/null" },
    )
    .env("GIT_CONFIG_NOSYSTEM", "1");
    Ok(kind)
}

#[test]
fn doppelstart_probe_laesst_eine_bestehende_waechtersperre_unveraendert() -> Result<(), String> {
    use std::fs::OpenOptions;
    let temp = ordner()?;
    let pfad = temp.join("depotschlopf-waechter-47410.lock");
    fs::write(&pfad, "bestehender Wächter").map_err(|e| e.to_string())?;
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pfad)
        .map_err(|e| e.to_string())?;
    sperre.try_lock().map_err(|e| e.to_string())?;
    let aus = doppelstart_kind(&temp)?
        .output()
        .map_err(|e| e.to_string())?;
    assert!(
        aus.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&aus.stdout),
        String::from_utf8_lossy(&aus.stderr)
    );
    let zweite = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&pfad)
        .map_err(|e| e.to_string())?;
    assert!(matches!(
        zweite.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    drop(sperre);
    assert_eq!(
        fs::read_to_string(&pfad).map_err(|e| e.to_string())?,
        "bestehender Wächter"
    );
    Ok(())
}

/// Ein zweiter Start bei freiem Dienst-Port darf während eines Updates weder neu bauen noch
/// den ersten Wächter zurücksetzen. Die Prozesssperre gilt auch für andere Projektkopien.
#[test]
fn gegenprobe_doppelstart_bei_portluecke_beruehrt_update_nicht() -> Result<(), String> {
    use std::fs::OpenOptions;
    if std::env::var_os("DEPOT_DOPPELSTART_KIND").is_none() {
        let temp = ordner()?;
        let aus = doppelstart_kind(&temp)?
            .env("DEPOT_DOPPELSTART_KIND", "ja")
            .output()
            .map_err(|e| e.to_string())?;
        assert!(
            aus.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&aus.stdout),
            String::from_utf8_lossy(&aus.stderr)
        );
        return Ok(());
    }
    let (w, vorher, neu) = zwei_staende()?;
    fs::create_dir_all(w.join("kodex")).map_err(|e| e.to_string())?;
    fs::write(
        w.join("kodex/festschreibung.txt"),
        "Wurzelmarker der Gegenprobe",
    )
    .map_err(|e| e.to_string())?;
    offen_schreiben(&w, &vorher, &neu)?;
    let pfad = std::env::temp_dir().join("depotschlopf-waechter-47410.lock");
    let sperre = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&pfad)
        .map_err(|e| e.to_string())?;
    sperre.try_lock().map_err(|e| e.to_string())?;
    // Die gesperrte zweite Instanz muss vor jedem Portzugriff aussteigen. Ein echter
    // Dienst darf Port 47410 während dieser Probe weiterhin belegen.
    let aus = Command::new(env!("CARGO_BIN_EXE_depot_waechter"))
        .arg("--ohne-browser")
        .current_dir(&w)
        .output()
        .map_err(|e| e.to_string())?;
    assert_eq!(
        g(&w, &["rev-parse", "HEAD"])?,
        neu,
        "zweiter Start hat trotz laufendem Wächter zurückgesetzt: {}",
        String::from_utf8_lossy(&aus.stderr)
    );
    assert!(rueckfall::offen_pfad(&w).exists());
    assert!(!rueckfall::abgelehnt_pfad(&w).exists());
    assert!(
        aus.status.success(),
        "{}",
        String::from_utf8_lossy(&aus.stderr)
    );
    assert!(String::from_utf8_lossy(&aus.stdout).contains("startet bereits"));
    assert!(waechter::prozess_sperre()?.is_none());
    // Andere parallel laufende Tests können gerade einen Kindprozess erzeugen. Ein
    // geerbter Deskriptor hält den Lock bis exec kurz weiter; auf tatsächliche Freigabe warten.
    let uebernehmen = || -> Result<fs::File, String> {
        for _ in 0..100 {
            if let Some(f) = waechter::prozess_sperre()? {
                return Ok(f);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("Sperre blieb nach Prozessende belegt".into())
    };
    drop(sperre);
    let wieder = uebernehmen()?;
    assert!(waechter::prozess_sperre()?.is_none());
    drop(wieder);
    drop(uebernehmen()?);
    Ok(())
}

#[test]
fn gegenprobe_lange_abschlussgruende_bleiben_wieder_lesbar() -> Result<(), String> {
    use depot_dienst::aktualisierung::{self, Phase};
    let w = ordner()?;
    let grund = "\u{0001}".repeat(2048);
    for n in 0..25 {
        let o = Offen {
            vorher: "f".repeat(40),
            neu: format!("{n:040x}"),
        };
        aktualisierung::vermerke(&w, &o, Phase::Probe, &grund, None)?;
        let alle = aktualisierung::laden(&w)?;
        assert!(alle.len() <= 20);
        assert_eq!(alle.last().map(|e| e.neu.as_str()), Some(o.neu.as_str()));
        assert!(
            aktualisierung::pfad(&w)
                .metadata()
                .map_err(|e| e.to_string())?
                .len()
                <= 128 * 1024
        );
    }
    Ok(())
}

#[test]
fn gegenprobe_volles_diagnoseprotokoll_blockiert_bestaetigung_nicht() -> Result<(), String> {
    let (w, vorher, neu) = zwei_staende()?;
    let d = dienst(w.clone());
    let t = mittag()?;
    suche_update(&d, t)?;
    bestaetige_update(&d)?;
    let (nr, kind) = some(d.schritt(t), "Update startet")?;
    offen_schreiben(&w, &vorher, &neu)?;
    d.verfolge(nr, kind, || mittag().ok());
    let kennung = depot_dienst::aktualisierung::laden(&w)?
        .last()
        .ok_or("Beleg fehlt")?
        .lauf
        .clone();
    let p = w.join("daten/protokolle").join(format!("{kennung}.log"));
    let log = fs::OpenOptions::new()
        .write(true)
        .open(p)
        .map_err(|e| e.to_string())?;
    log.set_len(depot_dienst::protokoll::DATEI_MAX)
        .map_err(|e| e.to_string())?;
    drop(log);
    assert!(
        rueckfall::bestaetige(&w)?.is_some(),
        "volles Diagnoseprotokoll ist kein Fehler der neuen Version oder der Papierdaten"
    );
    assert!(!rueckfall::offen_pfad(&w).exists());
    assert_eq!(
        depot_dienst::aktualisierung::laden(&w)?
            .last()
            .map(|e| e.phase),
        Some(depot_dienst::aktualisierung::Phase::Bestaetigt)
    );
    Ok(())
}

#[test]
fn neuerungen_auch_ohne_angebot_sichtbar() -> Result<(), String> {
    let d = dienst(ordner()?);
    let html = get(&d, "/teil/update")?;
    assert!(html.contains("<h3>Was ist neu?</h3><p>In dieser Installation</p>"));
    assert!(!html.contains("Update installieren"));
    Ok(())
}

#[test]
fn installation_zeigt_nur_die_bestaetigte_spannweite() -> Result<(), String> {
    use depot_dienst::aktualisierung::{self, Phase};
    let (w, vorher, _) = zwei_staende()?;
    g(
        &w,
        &["commit", "--allow-empty", "-qm", "Glas <hell> & klar"],
    )?;
    let neu = g(&w, &["rev-parse", "HEAD"])?;
    let o = Offen {
        vorher,
        neu: neu.clone(),
    };
    let beleg = aktualisierung::vermerke(&w, &o, Phase::Bestaetigt, "ok", None)?;
    // HEAD kann nach dem Dienststart bereits weiter sein.
    g(
        &w,
        &["commit", "--allow-empty", "-qm", "Noch nicht installiert"],
    )?;
    let mut d = dienst(w);
    some(Arc::get_mut(&mut d), "Dienst")?.version = Some(neu.clone());
    for pfad in ["/einrichtung", "/teil/update"] {
        let html = get(&d, pfad)?;
        assert!(html.contains(&format!(
            "Version <strong>{}</strong> · bestätigt am {}",
            rueckfall::kurz(&neu),
            depot_lage::zeit_text(beleg.zeit)
        )));
        assert!(html.contains("<li>Glas &lt;hell&gt; &amp; klar</li><li>neu</li>"));
        assert!(!html.contains("<li>alt</li>") && !html.contains("Noch nicht installiert"));
    }
    Ok(())
}

#[test]
fn installation_verwechselt_probe_und_rueckfall_nicht_mit_erfolg() -> Result<(), String> {
    use depot_dienst::aktualisierung::{self, Phase};
    let (w, vorher, neu) = zwei_staende()?;
    let o = Offen {
        vorher,
        neu: neu.clone(),
    };
    for phase in [Phase::Probe, Phase::Rueckfall] {
        aktualisierung::vermerke(&w, &o, phase, "Test", None)?;
        let mut d = dienst(w.clone());
        some(Arc::get_mut(&mut d), "Dienst")?.version = Some(neu.clone());
        let html = get(&d, "/teil/update")?;
        assert!(!html.contains("<li>neu</li>") && !html.contains("· bestätigt am"));
    }
    Ok(())
}

#[test]
fn ohne_updatebeleg_nur_laufender_commit_mit_commitdatum() -> Result<(), String> {
    let (w, _, neu) = zwei_staende()?;
    let mut d = dienst(w);
    some(Arc::get_mut(&mut d), "Dienst")?.version = Some(neu);
    let html = get(&d, "/teil/update")?;
    assert!(html.contains("· Commit vom ") && html.contains("<li>neu</li>"));
    assert!(!html.contains("<li>alt</li>") && !html.contains("· bestätigt am"));
    Ok(())
}

#[test]
fn fehlende_git_historie_behaelt_datum_und_version() -> Result<(), String> {
    use depot_dienst::aktualisierung::{self, Phase};
    let w = ordner()?;
    let o = Offen {
        vorher: UPDATE_ALT.into(),
        neu: UPDATE_SHA.into(),
    };
    let beleg = aktualisierung::vermerke(&w, &o, Phase::Bestaetigt, "ok", None)?;
    let mut d = dienst(w);
    some(Arc::get_mut(&mut d), "Dienst")?.version = Some(o.neu);
    let html = get(&d, "/teil/update")?;
    assert!(html.contains(&depot_lage::zeit_text(beleg.zeit)));
    assert!(html.contains(rueckfall::kurz(UPDATE_SHA)));
    assert!(html.contains("keine bestätigten Änderungstitel"));
    Ok(())
}
