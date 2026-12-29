//! Die Webseite bleibt bedienbar, während Windows auf die Entscheidung wartet.

use std::fmt::Write as _;
use std::sync::Arc;

use depot_kern::Zeitpunkt;

use crate::http::{self, feld};
use crate::seiten;
use crate::werkbank::{self, Dienst};
use crate::{DialogErgebnis, Sperre, Umwelt, kostenschutz};

pub(crate) struct Stand {
    kennung: String,
    anker: &'static str,
    antwort: Option<Antwort>,
}

impl Stand {
    pub(crate) fn anzeigestand(&self) -> (&str, &str, bool) {
        (&self.kennung, self.anker, self.antwort.is_some())
    }
}

pub(crate) fn leerlauf(d: &Dienst) -> Option<std::sync::MutexGuard<'_, Option<Stand>>> {
    let stand = d.desktopdialog.try_lock().ok()?;
    stand
        .as_ref()
        .is_none_or(|s| s.antwort.is_some())
        .then_some(stand)
}

pub(crate) fn offen(d: &Dienst, anker: &str) -> bool {
    d.desktopdialog
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|s| s.anker == anker && s.antwort.is_none())
}

/// Nur die offene Rückfrage melden. Die Dialogkennung bleibt auf der Ursprungsseite.
pub(crate) fn wartet(d: &Dienst) -> bool {
    d.desktopdialog
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|s| s.antwort.is_none())
}

enum Antwort {
    Meldung(String),
    Fehler(u16, String),
}

fn einrichtungsseite(anker: &str) -> &'static str {
    match anker {
        "papierfreigabe" => "/aufgaben",
        "ibkr-papier" | "papierdialog-test" => "/papier/einrichtung",
        _ => "/einrichtung",
    }
}

impl Antwort {
    fn meldung(code: &str) -> Self {
        Self::Meldung(code.into())
    }

    fn direkt(&self, anker: &str) -> Vec<u8> {
        match self {
            Self::Meldung(code) if code == "sicherung_dialog_abgebrochen" => {
                http::umleitung("/einrichtung#sicherung")
            }
            Self::Meldung(code) if anker == "bereichshalt" => {
                http::umleitung(&format!("/papier/?m={code}#bereichshalt"))
            }
            Self::Meldung(code) => {
                http::umleitung(&format!("{}?m={code}#{anker}", einrichtungsseite(anker)))
            }
            Self::Fehler(code, text) if anker == "bereichshalt" => seiten::haltfehler(*code, text),
            Self::Fehler(code, text) => seiten::fehler(*code, text),
        }
    }
}

enum Auftrag {
    Papier(String),
    Papierhalt(String),
    Sperre(Sperre, String),
    Ordner(String),
    Gatewayprogramm,
    Test,
}

impl Auftrag {
    fn anker(&self) -> &'static str {
        match self {
            Self::Papier(_) => "papierfreigabe",
            Self::Papierhalt(_) => "bereichshalt",
            Self::Sperre(sperre, _) => sperre.anker(),
            Self::Ordner(_) => "sicherung",
            Self::Gatewayprogramm => "ibkr-papier",
            Self::Test => "papierdialog-test",
        }
    }

    fn ausfuehren(self, d: &Dienst, u: &dyn Umwelt, zeit: Zeitpunkt) -> Antwort {
        let Ok(_dialog) = d.papierdialog.try_lock() else {
            let code = match self {
                Self::Papier(_) => "papierfreigabe_belegt",
                Self::Papierhalt(_) => "bereichshalt_dialog_belegt",
                Self::Sperre(Sperre::Kostenschutz, _) => "kostenschutz_dialog_belegt",
                Self::Sperre(Sperre::Kurse, _) => "kurssperre_dialog_belegt",
                Self::Ordner(_) | Self::Gatewayprogramm | Self::Test => "dialogtest_belegt",
            };
            return Antwort::meldung(code);
        };
        // Der Arbeiter prüft die Dialogsperre unter der Werkbanksperre.
        // In Gegenrichtung erst nach Erwerb der Dialogsperre prüfen.
        {
            let z = d.sperre();
            if z.neustart || z.auftrag_stand(werkbank::Art::Update).is_some() || d.update_offen() {
                return Antwort::Fehler(
                    409,
                    "Der Windows-Dialog kann erst nach Abschluss des Updates geöffnet werden."
                        .into(),
                );
            }
        }
        match self {
            Self::Papier(gesehen) => papier(d, u, &gesehen),
            Self::Papierhalt(gesehen) => papierhalt_aufheben(d, u, &gesehen, zeit),
            Self::Sperre(sperre, gesehen) => sperre_aufheben(d, u, sperre, &gesehen),
            Self::Ordner(bisher) => match u.sicherungsziel_waehlen() {
                Ok(Some(ziel)) if !ziel.trim().is_empty() => {
                    match d.sicherung_einstellen(&ziel, false, zeit, Some(&bisher)) {
                        Ok(()) => Antwort::meldung("sicherung_ziel"),
                        Err((code, text)) => Antwort::Fehler(code, text),
                    }
                }
                Ok(_) => Antwort::meldung("sicherung_dialog_abgebrochen"),
                Err(text) => Antwort::Fehler(503, text),
            },
            Self::Gatewayprogramm => match u.gatewayprogramm_waehlen() {
                Ok(Some(pfad)) => match depot_journal::gatewayprogramm::speichern(
                    &d.wurzel.join("daten"),
                    &pfad,
                ) {
                    Ok(()) => Antwort::meldung("gatewayprogramm_gesetzt"),
                    Err(_) => Antwort::Fehler(
                        409,
                        "Wähle die Datei ibgateway.exe aus deiner lokalen Gateway-Installation."
                            .into(),
                    ),
                },
                Ok(None) => Antwort::meldung("gatewayprogramm_abgebrochen"),
                Err(text) => Antwort::Fehler(503, text),
            },
            Self::Test => Antwort::meldung(match u.papierdialog_testen() {
                DialogErgebnis::Ja => "dialogtest_ja",
                DialogErgebnis::Nein => "dialogtest_nein",
                DialogErgebnis::NichtVerfuegbar => "dialogtest_fehler",
            }),
        }
    }
}

pub(crate) type Umgebung<'a> = (&'a Arc<Dienst>, &'a Arc<dyn Umwelt>);

pub(crate) fn post(
    d: &Dienst,
    u: &dyn Umwelt,
    hintergrund: Option<Umgebung<'_>>,
    pfad: &str,
    f: &[(String, String)],
    zeit: Zeitpunkt,
) -> Option<Vec<u8>> {
    let auftrag = match pfad {
        "/sicherung-ziel" if feld(f, "aktion") == Some("waehlen") => {
            match crate::sicherung::ziel_lesen(&d.wurzel) {
                Ok(ziel) => Auftrag::Ordner(ziel),
                Err(_) => {
                    return Some(seiten::fehler(
                        409,
                        "Das bisherige Sicherungsziel ist nicht lesbar.",
                    ));
                }
            }
        }
        "/ib-gateway/waehlen" => Auftrag::Gatewayprogramm,
        "/papierdialog-test" => Auftrag::Test,
        "/halt-aufheben" => {
            let Some(abdruck) = feld(f, "abdruck").filter(|s| {
                f.len() == 2 && s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
            }) else {
                return Some(seiten::haltfehler(
                    400,
                    "Der angezeigte Haltstand ist ungültig.",
                ));
            };
            Auftrag::Papierhalt(abdruck.into())
        }
        "/papierfreigabe" => {
            if feld(f, "geprueft") != Some("ja") {
                return Some(
                    Antwort::meldung("papierfreigabe_unbestaetigt").direkt("papierfreigabe"),
                );
            }
            let Some(abdruck) = feld(f, "abdruck")
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            else {
                return Some(seiten::fehler(
                    400,
                    "Die Freigabe ist veraltet. Öffne die Einrichtung und prüfe den aktuellen Stand.",
                ));
            };
            Auftrag::Papier(abdruck.into())
        }
        "/kostenschutz" | "/kurssperre" => {
            let sperre = if pfad == "/kostenschutz" {
                Sperre::Kostenschutz
            } else {
                Sperre::Kurse
            };
            if feld(f, "geprueft") != Some("ja") {
                return Some(sperre.meldung("unbestaetigt").direkt(sperre.anker()));
            }
            let Some(abdruck) = feld(f, "abdruck") else {
                return Some(seiten::fehler(
                    400,
                    "Die Sperre hat sich möglicherweise geändert. Öffne die Einrichtung erneut.",
                ));
            };
            Auftrag::Sperre(sperre, abdruck.into())
        }
        _ => return None,
    };
    let anker = auftrag.anker();
    Some(if let Some((dienst, umwelt)) = hintergrund {
        starten(dienst, umwelt, auftrag, zeit, anker)
    } else {
        auftrag.ausfuehren(d, u, zeit).direkt(anker)
    })
}

fn starten(
    d: &Arc<Dienst>,
    u: &Arc<dyn Umwelt>,
    auftrag: Auftrag,
    zeit: Zeitpunkt,
    anker: &'static str,
) -> Vec<u8> {
    let mut stand = d
        .desktopdialog
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(aktiv) = stand.as_ref().filter(|stand| stand.antwort.is_none()) {
        if aktiv.anker != anker && (aktiv.anker == "bereichshalt" || anker == "bereichshalt") {
            return seiten::fehler(409, "Schließe zuerst den offenen Windows-Dialog.");
        }
        return http::umleitung(&format!("/desktop-dialog?id={}", aktiv.kennung));
    }
    let kennung = crate::neues_token();
    let (dienst, umwelt, dialog) = (Arc::clone(d), Arc::clone(u), kennung.clone());
    *stand = Some(Stand {
        kennung: kennung.clone(),
        anker,
        antwort: None,
    });
    let faden = std::thread::Builder::new()
        .name("Desktop-Dialog".into())
        .spawn(move || {
            let antwort = auftrag.ausfuehren(&dienst, umwelt.as_ref(), zeit);
            let mut stand = dienst
                .desktopdialog
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(aktiv) = stand.as_mut().filter(|stand| stand.kennung == dialog) {
                aktiv.antwort = Some(antwort);
            }
        });
    if faden.is_err() {
        *stand = None;
        return seiten::fehler(503, "Der Windows-Dialog konnte nicht gestartet werden.");
    }
    http::umleitung(&format!("/desktop-dialog?id={kennung}"))
}

pub(crate) fn inhalt(d: &Dienst, id: &str) -> String {
    let stand = d
        .desktopdialog
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut html = seiten::marke(&d.start);
    let Some(aktiv) = stand.as_ref().filter(|stand| stand.kennung == id) else {
        html.push_str("<p>Dieses Dialogergebnis ist nicht mehr verfügbar.</p><a href=\"/einrichtung\">Zur Einrichtung</a>");
        return html;
    };
    let (klasse, text) = match &aktiv.antwort {
        None if aktiv.anker == "bereichshalt" => ("leise", "Bestätige am Windows-Rechner."),
        None => (
            "leise",
            "Die Antwort steht aus. Schau auf den Windows-Desktop. Du kannst dir Zeit lassen.",
        ),
        Some(Antwort::Meldung(code)) => {
            seiten::meldung(&format!("m={code}")).unwrap_or(("leise", "Der Dialog ist beendet."))
        }
        Some(Antwort::Fehler(_, text)) => ("offen", text.as_str()),
    };
    let _ = write!(
        html,
        "<p class=\"{klasse}\" role=\"status\">{}</p>",
        depot_lage::html::maskiere(text)
    );
    if aktiv.anker == "bereichshalt" {
        html.push_str("<a href=\"/papier/#bereichshalt\">Öffne den Papierbereich</a>");
    } else if aktiv.anker == "papierfreigabe" {
        html.push_str("<a href=\"/aufgaben#papierfreigabe\">Zurück zu deinen Aufgaben</a>");
    } else {
        let _ = write!(
            html,
            "<a href=\"{}#{}\">Zurück zur Einrichtung</a>",
            einrichtungsseite(aktiv.anker),
            aktiv.anker
        );
    }
    html
}

fn papierhalt_aufheben(d: &Dienst, u: &dyn Umwelt, gesehen: &str, zeit: Zeitpunkt) -> Antwort {
    use depot_journal::bereichshalt;
    let daten = d.wurzel.join("daten");
    let angebot = match bereichshalt::papier_angebot(&daten, zeit) {
        Ok(Some(angebot)) if angebot.abdruck() == gesehen => angebot,
        Ok(_) => {
            return Antwort::Fehler(409, "Der Halt hat sich geändert. Prüfe ihn erneut.".into());
        }
        Err(grund) => return Antwort::Fehler(409, grund),
    };
    let Some(bestaetigt) = u.papierhalt_bestaetigen(angebot.grund()) else {
        return Antwort::meldung("bereichshalt_nicht_bestaetigt");
    };
    match bereichshalt::papier_aufheben(&daten, gesehen, bestaetigt) {
        Ok(()) => {
            d.sperre().lage_veraltet = true;
            Antwort::meldung("bereichshalt_aufgehoben")
        }
        Err(grund) => Antwort::Fehler(409, grund),
    }
}

fn papier(d: &Dienst, u: &dyn Umwelt, gesehen: &str) -> Antwort {
    let Some(angebot) =
        depot_lage::papier_freigabe_angebot(&d.wurzel).filter(|angebot| angebot.abdruck == gesehen)
    else {
        return Antwort::meldung("papierfreigabe_geaendert");
    };
    let Some(bestaetigt_am) = u.papierfreigabe_bestaetigen(&angebot) else {
        return Antwort::meldung("papierfreigabe_unbestaetigt");
    };
    Antwort::meldung(d.papier_freigeben(gesehen, bestaetigt_am))
}

impl Sperre {
    fn anker(self) -> &'static str {
        match self {
            Self::Kostenschutz => "kostenschutz",
            Self::Kurse => "kurssperre",
        }
    }

    fn meldung(self, ausgang: &str) -> Antwort {
        Antwort::Meldung(format!("{}_{ausgang}", self.anker()))
    }
}

fn sperre_aufheben(d: &Dienst, u: &dyn Umwelt, sperre: Sperre, gesehen: &str) -> Antwort {
    {
        let z = d.sperre();
        if z.laufend.is_some() || !z.warteschlange.is_empty() || d.update_offen() {
            return sperre.meldung("belegt");
        }
        let pfad = match sperre {
            Sperre::Kostenschutz => kostenschutz::pfad(&d.wurzel),
            Sperre::Kurse => kostenschutz::kurse_pfad(&d.wurzel),
        };
        match werkbank::lies_falls_da(&pfad) {
            Ok(Some(inhalt)) if kostenschutz::abdruck(&inhalt) == gesehen => {}
            Ok(Some(_)) => return sperre.meldung("geaendert"),
            Ok(None) => return sperre.meldung("frei"),
            Err(_) => return sperre.meldung("fehler"),
        }
    }
    let Some(jetzt) = u.sperre_bestaetigen(sperre) else {
        return sperre.meldung("dialog_unbestaetigt");
    };
    // Unter der Sperre des Zustands startet kein Auftrag.
    let mut z = d.sperre();
    if z.laufend.is_some() || !z.warteschlange.is_empty() || d.update_offen() {
        return sperre.meldung("belegt");
    }
    let ausgang = match sperre {
        Sperre::Kostenschutz => kostenschutz::aufheben(&d.wurzel, gesehen, jetzt),
        Sperre::Kurse => kostenschutz::kurse_aufheben(&d.wurzel, gesehen, jetzt),
    };
    sperre.meldung(match ausgang {
        Ok(kostenschutz::Aufheben::Aufgehoben) => {
            z.lage_veraltet = true;
            "aufgehoben"
        }
        Ok(kostenschutz::Aufheben::Frei) => "frei",
        Ok(kostenschutz::Aufheben::Geaendert) => "geaendert",
        Err(_) => "fehler",
    })
}
