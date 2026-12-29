//! Kompakte Betriebsanzeigen und ein geschützter Einstieg in den Papier-Wiederanlauf.

use std::fmt::Write as _;
use std::path::Path;

use depot_journal::bereichshalt::{self, Haltangebot};
use depot_journal::papierkauf::{Kaufstand, Kaufstatus, Sperrart};
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::gemeinsam::{self, Befund, Bereichsstand};
use crate::ib_gateway_start::{self, Anmeldung};
use crate::ibkr_abgleich::{self, Anzeigenstand, Probenstand};
use crate::seiten::{self, Betriebsprofil};
use crate::werkbank::Dienst;

const PAPIER_HALT: &str = "/papier/#bereichshalt";
const ECHT_HALT: &str = "/echt/#bereichshalt";
const PAPIER_DEPOT: &str = "/papier/depot#ibkr-depot";
const PAPIER_ABGLEICH: &str = "/papier/einrichtung#ibkr-abgleich";
#[cfg(test)]
mod praxisproben_tests;

#[derive(Clone, Copy)]
struct Platz {
    id: &'static str,
    name: &'static str,
}

const BROKER: Platz = Platz {
    id: "broker",
    name: "Broker",
};
const ABGLEICH: Platz = Platz {
    id: "abgleich",
    name: "Abgleich",
};
const HALT: Platz = Platz {
    id: "halt",
    name: "Halt",
};
const KAEUFE: Platz = Platz {
    id: "kaeufe",
    name: "Käufe",
};
const FREIGABE: Platz = Platz {
    id: "freigabe",
    name: "Freigabe",
};
const TENTAKEL: Platz = Platz {
    id: "tentakel",
    name: "TENTAKEL",
};
const PAPIER: Platz = Platz {
    id: "papier",
    name: "Papiergeld",
};
const ECHT: Platz = Platz {
    id: "echt",
    name: "Echtgeld",
};
const NOTHALT: Platz = Platz {
    id: "nothalt",
    name: "Not-Halt",
};

#[derive(Clone, Copy)]
enum Licht {
    Blau,
    Lauf,
    Fehler,
    Gut,
    Halt,
    Neutral,
    Wartet,
}

impl Licht {
    fn klasse(self) -> &'static str {
        match self {
            Self::Blau => "blau",
            Self::Lauf => "lauf",
            Self::Fehler => "fehler",
            Self::Gut => "gut",
            Self::Halt => "halt",
            Self::Neutral => "neutral",
            Self::Wartet => "wartet",
        }
    }
}

struct Lampe {
    platz: Platz,
    licht: Licht,
    // Ohne Kurzbezeichnung steht der maskierte Grund direkt an der Lampe.
    wert: Option<&'static str>,
    grund: String,
    ziel: Option<(&'static str, &'static str)>,
    gemeinsam: bool,
}

impl Lampe {
    fn neu(
        platz: Platz,
        licht: Licht,
        wert: impl Into<Option<&'static str>>,
        grund: impl Into<String>,
    ) -> Self {
        Self {
            platz,
            licht,
            wert: wert.into(),
            grund: grund.into(),
            ziel: None,
            gemeinsam: false,
        }
    }

    fn link(mut self, ziel: &'static str, titel: &'static str) -> Self {
        self.ziel = Some((ziel, titel));
        self
    }

    fn gemeinsam(mut self) -> Self {
        self.gemeinsam = true;
        self
    }

    fn schreibe(&self, s: &mut String) {
        let Platz { id, name } = self.platz;
        let klasse = self.licht.klasse();
        let grund = maskiere(&self.grund);
        let wert = self.wert.unwrap_or(&grund);
        let _ = write!(
            s,
            "<details id=\"statuslampe-{id}\" class=\"statuslampe statuslampe--{klasse}\">\
             <summary id=\"statuslampe-{id}-schalter\" title=\"{grund}\">\
             <span class=\"statuslampe-lichter\" aria-hidden=\"true\"><span class=\"statuslampe-licht statuslampe-licht--gut\"></span><span class=\"statuslampe-licht statuslampe-licht--halt\"></span></span>\
             <span class=\"statuslampe-name\">{name}</span>\
             <span class=\"statuslampe-wert\">{wert}</span>"
        );
        if self.gemeinsam {
            s.push_str("<span class=\"statuslampe-marke\">gemeinsam</span>");
        }
        s.push_str("</summary><div class=\"statuslampe-details\">");
        if self.wert.is_some() {
            let _ = write!(s, "<p>{grund}</p>");
        }
        if let Some((ziel, beschriftung)) = self.ziel {
            let _ = write!(
                s,
                "<a id=\"statuslampe-{id}-ziel\" href=\"{ziel}\">{beschriftung}</a>"
            );
        }
        s.push_str("</div></details>");
    }
}

fn klappe(s: &mut String, angebot: &Haltangebot) {
    // Ein anderer Halt erhält eine neue ID. Der Abruf übernimmt den offenen Zustand nur
    // für dieselbe ID. Der fürs POST verwendete Angebotsabdruck bleibt auf dem Zielpfad.
    let id = depot_kern::abdruck::sha256_hex(
        format!("statusklappe-v1;{}", angebot.abdruck()).as_bytes(),
    );
    let grund = maskiere(angebot.grund());
    let _ = write!(
        s,
        "<details class=\"statusklappe\" id=\"statusklappe-{id}\">\
         <summary id=\"statusklappe-{id}-schalter\">Schutzklappe · Papier-Halt</summary>\
         <div class=\"statusklappe-inhalt\"><p>{grund}. Du bestätigst den Wiederanlauf für Papier am Windows-Rechner.</p>\
         <a id=\"statusklappe-{id}-ziel\" class=\"aktion\" href=\"{PAPIER_HALT}\">Weiter zum Halt-Aufheben</a></div></details>"
    );
}

fn signal(s: &mut String, lampen: &[Lampe]) {
    let alarm = lampen
        .iter()
        .filter(|l| matches!(l.licht, Licht::Halt))
        .min_by_key(|l| match l.platz.id {
            "nothalt" => 0,
            "halt" => 1,
            _ => 2,
        });
    let art = alarm.map_or("", |l| l.platz.id);
    let _ = write!(
        s,
        r#"<div class="signal" data-signalart="{art}"><button type="button" id="signalton" aria-pressed="false" aria-label="Signalton bei Halt"><b aria-hidden="true">🔇</b> Signalton</button><div aria-live="polite">"#
    );
    if let Some(l) = alarm {
        let _ = write!(
            s,
            r#"<strong lang="en">I'm sorry, Otter. I'm afraid I can't do that.</strong><small>{}</small>"#,
            maskiere(&l.grund)
        );
    }
    s.push_str("</div></div>");
}

// Nur die Bereichslampen werden zwischengespeichert. TENTAKEL schließt
// das Raster in antwort() mit dem eigenen, kurz gültigen Befund ab.
fn lampen(s: &mut String, lampe: impl AsRef<[Lampe]>, angebot: Option<&Haltangebot>) {
    signal(s, lampe.as_ref());
    s.push_str("<div class=\"statuspanel-lampen\">");
    for l in lampe.as_ref() {
        let ist_halt = l.platz.id == HALT.id;
        s.push_str("<div class=\"statuspanel-gruppe\">");
        l.schreibe(s);
        if ist_halt && let Some(angebot) = angebot {
            klappe(s, angebot);
        }
        s.push_str("</div>");
    }
}

fn tentakel(farbe: &str, wert: &'static str) -> Lampe {
    let licht = match farbe {
        "gut" => Licht::Gut,
        "blau" => Licht::Blau,
        "bernstein" => Licht::Wartet,
        "rot" => Licht::Fehler,
        _ => Licht::Neutral,
    };
    Lampe::neu(
        TENTAKEL,
        licht,
        wert,
        "GPUSchlopf koordiniert die GPU der lokalen KI für Papiergeld und Echtgeld.",
    )
    .link("/einrichtung#tentakel", "Zur Statusprüfung")
}

pub(crate) fn rahmen(profil: Option<Betriebsprofil>) -> String {
    let wert = match profil {
        Some(Betriebsprofil::Papiergeld) => "papier",
        Some(Betriebsprofil::Echtgeld) => "echt",
        None => "gemeinsam",
    };
    let mut s = format!(
        "<section id=\"statuspanel\" class=\"statuspanel\" data-teil=\"/teil/statuspanel?profil={wert}\" aria-label=\"Statusanzeige\"><!--STATUS-->"
    );
    s.push_str("</section>");
    s
}

fn papier_broker(d: &Dienst, jetzt: Zeitpunkt) -> Lampe {
    let abruf = crate::ibkr_papier::konto(d)
        .map(|k| depot_journal::ibkr_abruf::lesen(&d.wurzel, &k))
        .transpose();
    let Ok(abruf) = abruf else {
        return Lampe::neu(
            BROKER,
            Licht::Fehler,
            "Nicht lesbar",
            "Papierkontakt nicht lesbar.",
        )
        .link("/aufgaben#gateway", "Gateway ansehen");
    };
    let stand = abruf.flatten();
    let (licht, wert, grund) = match stand
        .map_or(Anmeldung::Offen, |s| ib_gateway_start::einstufen(s, jetzt))
    {
        Anmeldung::Erledigt => (
            Licht::Gut,
            "IBKR verbunden",
            "Ein aktueller Papierabruf belegt die Verbindung.",
        ),
        Anmeldung::Noetig => (
            Licht::Wartet,
            "Anmeldung nötig",
            "Papier-Gateway nicht verbunden. Starte es und bestätige die Anmeldung in der IBKR-App.",
        ),
        Anmeldung::Offen if stand.is_some_and(|s| s.fehlgeschlagen) => (
            Licht::Fehler,
            "Abruf gescheitert",
            "Letzter Abruf fehlgeschlagen.",
        ),
        Anmeldung::Offen if stand.and_then(|s| s.erfolg).is_some_and(|(t, _)| t > jetzt) => (
            Licht::Fehler,
            "Kontaktzeit prüfen",
            "Kontaktzeit liegt in der Zukunft.",
        ),
        Anmeldung::Offen if stand.and_then(|s| s.erfolg).is_some() => {
            (Licht::Blau, "Kontakt veraltet", "Neuer Abruf offen.")
        }
        Anmeldung::Offen => (
            Licht::Neutral,
            "Noch ungeprüft",
            "Verbindung noch nicht geprüft.",
        ),
    };
    let grund = match stand.and_then(|s| s.erfolg) {
        Some((zeit, _)) if zeit <= jetzt => {
            format!("{grund} Letzter Erfolg · {}", depot_lage::zeit_text(zeit))
        }
        _ => grund.to_owned(),
    };
    Lampe::neu(BROKER, licht, wert, grund).link("/aufgaben#gateway", "Gateway ansehen")
}

fn papier_abgleich(stand: &Anzeigenstand, jetzt: Zeitpunkt) -> Lampe {
    use Anzeigenstand as A;
    let (licht, wert) = match stand {
        A::KontoFehltNachHalt | A::Noetig => (Licht::Wartet, "Fehlt"),
        A::Journalhalt => (Licht::Halt, "Abgleich angehalten"),
        A::Fehlgeschlagen => (Licht::Halt, "Gescheitert"),
        A::JournalUnlesbar => (Licht::Halt, "Journal unlesbar"),
        A::GatewayAnmeldung => (Licht::Wartet, "Gateway fehlt"),
        A::Bereichshalt(_) => (Licht::Fehler, "Pausiert"),
        A::JournalBelegt => (Licht::Blau, "Journal in Arbeit"),
        A::Vorgemerkt => (Licht::Blau, "Vorgemerkt"),
        A::Laeuft => (Licht::Lauf, "Läuft"),
        A::KeinAbgleich => (Licht::Neutral, "Noch ungeprüft"),
        A::Erfolgreich(tag) if Some(*tag) == jetzt.frankfurt_tag() => (Licht::Gut, "Stimmt"),
        A::Erfolgreich(_) => (Licht::Blau, "Neuer Abgleich offen"),
    };
    let (_, grund, (ziel, beschriftung)) = stand.meldung().unwrap_or_else(|| {
        (
            "leise",
            "Papierabgleich noch nicht belegt.".into(),
            (PAPIER_ABGLEICH, "Abgleich ansehen"),
        )
    });
    Lampe::neu(ABGLEICH, licht, wert, grund).link(ziel, beschriftung)
}

fn halt(status: &Result<(), String>, ist_gemeinsam: bool, ziel: &'static str) -> Lampe {
    let lampe = match status {
        Ok(()) => Lampe::neu(
            HALT,
            Licht::Gut,
            "Inaktiv",
            "Kein Halt in diesem Bereich belegt.",
        ),
        Err(grund) if grund.contains("Kontoart unbekannt") => Lampe::neu(
            HALT,
            Licht::Halt,
            "Aktiv",
            "Echtgeld bleibt gesperrt. Prüfe die Kontoart im IBKR Client Portal.",
        ),
        Err(grund) => Lampe::neu(HALT, Licht::Halt, "Aktiv", grund.clone()),
    }
    .link(ziel, "Handelsstatus ansehen");
    if ist_gemeinsam {
        lampe.gemeinsam()
    } else {
        lampe
    }
}

fn papier_kaeufe(stand: &Kaufstand) -> Lampe {
    let jahresrest = stand.jahresrest.map(|rest| {
        let text = crate::ibkr_papier::jahresrest_text(rest);
        format!("Gebührenbudget · {text} Das Budget sperrt keine Schutzverkäufe.")
    });
    match &stand.status {
        Kaufstatus::Gesperrt(sperre) => {
            let (ziel, titel) = crate::ibkr_papier::kaufsperre_ziel(sperre.art);
            let mut grund = sperre.grund.clone();
            if let Some(rest) = jahresrest {
                let _ = write!(grund, " {rest}");
            }
            Lampe::neu(KAEUFE, Licht::Halt, "Gesperrt", grund).link(ziel, titel)
        }
        Kaufstatus::KeineAllgemeineSperre => Lampe::neu(
            KAEUFE,
            Licht::Gut,
            "Budget verfügbar",
            jahresrest.unwrap_or_default(),
        )
        .link(PAPIER_DEPOT, "Gebührenbudget ansehen"),
        Kaufstatus::Ungeprueft => Lampe::neu(
            KAEUFE,
            Licht::Wartet,
            "Budget ungeprüft",
            "Für das Papierkonto fehlt ein belegter Jahresrest.",
        )
        .link(PAPIER_DEPOT, "Gebührenbudget ansehen"),
    }
}

fn papier_freigabe(proben: Probenstand) -> Lampe {
    let a = proben.anzeige();
    let (licht, link) = if a.angehalten() {
        (Licht::Halt, "Handgriff ansehen")
    } else {
        let licht = match proben {
            Probenstand::NichtPruefbar(ibkr_abgleich::JOURNAL_BELEGT) => Licht::Blau,
            Probenstand::NichtPruefbar(ibkr_abgleich::JOURNAL_UNLESBAR) => Licht::Fehler,
            Probenstand::NichtPruefbar(_) => Licht::Neutral,
            Probenstand::Gelesen(..) => Licht::Wartet,
        };
        (licht, "Papiernachweise ansehen")
    };
    Lampe::neu(FREIGABE, licht, a.wert, a.grund).link(a.ziel, link)
}

fn papier(s: &mut String, d: &Dienst, jetzt: Zeitpunkt, daten: &Path) {
    let haltstatus = bereichshalt::pruefe(daten, daten);
    let gemeinsam = bereichshalt::pruefe_gemeinsam(daten).is_err();
    let angebot = if haltstatus.is_err() {
        bereichshalt::papier_angebot(daten, jetzt).ok().flatten()
    } else {
        None
    };
    let depot = crate::ibkr_papier::konto(d)
        .and_then(|konto| ibkr_abgleich::papierdepot_stand(d, &konto, jetzt).ok())
        .unwrap_or_else(|| ibkr_abgleich::PapierdepotStand::ohne_journal(daten, jetzt));
    let (stand, proben) = ibkr_abgleich::panelstand(d);
    let (haltstatus, haltziel) = if let Kaufstatus::Gesperrt(sperre) = &depot.kauf.status
        && matches!(sperre.art, Sperrart::Bereichshalt | Sperrart::Journalhalt)
    {
        let (ziel, _) = crate::ibkr_papier::kaufsperre_ziel(sperre.art);
        (Err(sperre.grund.clone()), ziel)
    } else {
        (haltstatus, PAPIER_HALT)
    };
    lampen(
        s,
        [
            papier_broker(d, jetzt),
            papier_abgleich(&stand, jetzt),
            halt(&haltstatus, gemeinsam, haltziel),
            papier_kaeufe(&depot.kauf),
            papier_freigabe(proben),
        ],
        angebot.as_ref(),
    );
}

fn echtabgleich(d: &Dienst, stand: crate::echtstand::Anzeige) -> Lampe {
    let (licht, wert, grund) = {
        let z = d.sperre();
        let letzter = z
            .verlauf
            .iter()
            .find(|a| a.art == crate::Art::IbkrEchtAbgleich);
        if stand.fehler || stand.ungeklaert() {
            (Licht::Fehler, "Prüfung nötig", stand.grund.into())
        } else if stand.offen() {
            (Licht::Blau, "Auftrag offen", stand.grund.into())
        } else if z
            .aktive_auftraege()
            .any(|a| a.art == crate::Art::IbkrEchtAbgleich)
        {
            (Licht::Lauf, "Läuft", "Echtabgleich läuft.".into())
        } else if z.auftrag_stand(crate::Art::IbkrEchtAbgleich).is_some() {
            (Licht::Blau, "Vorgemerkt", "Echtabgleich vorgemerkt.".into())
        } else if let Some(a) = letzter
            && (stand.abgeglichen() || a.erfolg == Some(false))
        {
            let zeit = depot_lage::zeit_text(a.ende.unwrap_or(a.start));
            if a.erfolg == Some(true) {
                (
                    Licht::Gut,
                    "Letzter Abruf OK",
                    format!("Kontoabgleich am {zeit}."),
                )
            } else {
                (
                    Licht::Fehler,
                    if a.erfolg == Some(false) {
                        "Gescheitert"
                    } else {
                        "Offen"
                    },
                    format!("Kein bestätigter Abschluss beim Abruf am {zeit}."),
                )
            }
        } else {
            (
                Licht::Neutral,
                "Nicht geprüft",
                "Ein Echtgeldabgleich ist noch nicht belegt.".to_owned(),
            )
        }
    };
    Lampe::neu(ABGLEICH, licht, wert, grund).link("/echt/depot", "Echtdepot ansehen")
}

fn echt(s: &mut String, daten: &Path, d: &Dienst, jetzt: Zeitpunkt) {
    use crate::echtstand::Freigabe;
    use depot_journal::bereich::{Bereich, Echt, KONTOART_FEHLT, KONTOART_UNLESBAR};
    let stand = crate::echtstand::lesen(d, jetzt).status;
    let (farbe, freigabe) = match stand.freigabe {
        Freigabe::Gueltig => (Licht::Gut, "Gültig"),
        Freigabe::Faellig => (Licht::Wartet, "Bestätigung offen"),
        Freigabe::Schluessel => (Licht::Wartet, "Schlüssel fehlt"),
        Freigabe::Wartet if stand.fehler || stand.ungeklaert() => (Licht::Fehler, "Prüfung nötig"),
        Freigabe::Wartet if !stand.zugeordnet => (Licht::Neutral, "Fehlt"),
        Freigabe::Wartet => (Licht::Blau, "Ausstehend"),
    };
    let haltstatus = bereichshalt::pruefe(daten, &daten.join("echt"));
    let gemeinsam = bereichshalt::pruefe_gemeinsam(daten).is_err();
    let broker = match Bereich::<Echt>::laden(daten) {
        Ok(Some(bereich)) => match bereich.letzte_gatewaykontoart() {
            Ok(Some(beleg)) if beleg.ist_cash() && beleg.zeit <= jetzt => Lampe::neu(
                BROKER,
                Licht::Gut,
                "Cash bestätigt",
                format!("Letzte Kontoart-Abfrage: {}.", beleg.zeit),
            ),
            Ok(Some(beleg)) if beleg.rohwert.is_some() => Lampe::neu(
                BROKER,
                Licht::Wartet,
                "Kein Cash-Beleg",
                "DepotSchlopf konnte das Cash-Konto nicht bestätigen. Prüfe die Kontoart im IBKR Client Portal.",
            ),
            Ok(_) => Lampe::neu(BROKER, Licht::Wartet, "Kontoart fehlt", KONTOART_FEHLT),
            Err(_) => Lampe::neu(BROKER, Licht::Halt, "Kontoart unlesbar", KONTOART_UNLESBAR),
        }
        .link(match stand.konto {
            crate::echtstand::Kontoschritt::Portal => "/aufgaben#echt-kontoart",
            crate::echtstand::Kontoschritt::Anmelden{..} => "/aufgaben#echt-gateway",
            crate::echtstand::Kontoschritt::Einschalten | crate::echtstand::Kontoschritt::Abgleichen => "/aufgaben#echt-abgleich",
            crate::echtstand::Kontoschritt::Keine => "/echt/einrichtung#echt-gateway",
        }, "Kontoprüfung öffnen"),
        Ok(None) => Lampe::neu(
            BROKER,
            Licht::Neutral,
            "Echtkonto fehlt",
            "Echtgeld nicht eingerichtet.",
        )
        .link("/echt/einrichtung", "Echtkonto ansehen"),
        Err(_) => Lampe::neu(
            BROKER,
            Licht::Halt,
            "Echtkonto unlesbar",
            "Echtkonto nicht lesbar.",
        )
        .link("/echt/einrichtung", "Echtkonto ansehen"),
    };
    let mut haltlampe = halt(&haltstatus, gemeinsam, ECHT_HALT);
    if gemeinsam || bereichshalt::ist_bereichshalt(daten, &daten.join("echt")) == Ok(true) {
        haltlampe
            .grund
            .push_str(" Aufheben erst nach persönlicher Freigabe.");
    }
    lampen(
        s,
        [
            broker,
            echtabgleich(d, stand),
            haltlampe,
            Lampe::neu(
                KAEUFE,
                if stand.kopf == "HALT" || stand.fehler || stand.ungeklaert() {
                    Licht::Fehler
                } else if matches!(stand.kopf, "WARTET" | "PRÜFT") {
                    Licht::Blau
                } else if matches!(stand.kopf, "AKTIV" | "AUS") {
                    Licht::Neutral
                } else {
                    Licht::Wartet
                },
                if stand.kopf == "AKTIV" {
                    "Je Auftrag prüfen"
                } else if stand.kopf == "WARTET" {
                    "Wartet"
                } else {
                    "Gesperrt"
                },
                stand.grund,
            )
            .link("/echt/", "Jahresrahmen ansehen"),
            Lampe::neu(FREIGABE, farbe, freigabe, stand.grund).link(
                if stand.zugeordnet {
                    "/aufgaben#echtweg"
                } else {
                    "/aufgaben"
                },
                "Nachweise ansehen",
            ),
        ],
        None,
    );
}

fn sammellampe(platz: Platz, stand: Bereichsstand) -> Lampe {
    let (licht, wert) = match stand.befund {
        Befund::Aus => (Licht::Neutral, None),
        Befund::Blau => (Licht::Blau, None),
        Befund::Lauf => (Licht::Lauf, None),
        Befund::Fehler => (Licht::Fehler, None),
        Befund::Gut => (Licht::Gut, Some("Abgleich belegt")),
        Befund::Freigegeben => (Licht::Gut, Some("Freigabe gültig")),
        Befund::Eingriff => (Licht::Halt, Some("Prüfung nötig")),
        Befund::Handgriff => (Licht::Wartet, Some("Prüfung nötig")),
        Befund::Gesperrt => (Licht::Wartet, Some("Freigabe fehlt")),
        Befund::Offen => (Licht::Wartet, None),
    };
    Lampe::neu(platz, licht, wert, stand.text).link(stand.ziel, "Bereich ansehen")
}

fn gemeinsame_lampen(s: &mut String, d: &Dienst, daten: &Path, jetzt: Zeitpunkt) {
    let (papier, echt) = gemeinsam::bereichsstaende(d, jetzt);
    let nothalt = match bereichshalt::pruefe_gemeinsam(daten) {
        Ok(()) => Lampe::neu(
            NOTHALT,
            Licht::Gut,
            "Inaktiv",
            "Kein gemeinsamer Not-Halt gesetzt.",
        ),
        Err(grund) => Lampe::neu(NOTHALT, Licht::Halt, "Aktiv", grund),
    }
    // Auf der gemeinsamen Seite ist alles gemeinsam; die Marke stünde doppelt zum Kopf.
    .link("/#not-halt", "Not-Halt ansehen");
    lampen(
        s,
        [
            sammellampe(PAPIER, papier),
            sammellampe(ECHT, echt),
            nothalt,
        ],
        None,
    );
}

#[derive(Debug)]
pub(super) enum Fehler {
    ProfilUnbekannt,
    Standwechsel,
}

pub(super) fn antwort(d: &Dienst, abfrage: &str, jetzt: Zeitpunkt, mit_takt: bool) -> Vec<u8> {
    match inhalt(d, abfrage, jetzt, mit_takt) {
        Ok(html) => crate::http::antwort(200, crate::HTML, html.as_bytes()),
        Err(Fehler::ProfilUnbekannt) => {
            seiten::Seitenbereich::Gemeinsam.fehler(404, "Statusbereich unbekannt")
        }
        Err(Fehler::Standwechsel) => crate::http::antwort(409, crate::HTML, b"Stand wird erneuert"),
    }
}

pub(super) fn inhalt(
    d: &Dienst,
    abfrage: &str,
    jetzt: Zeitpunkt,
    mit_takt: bool,
) -> Result<String, Fehler> {
    use crate::anzeige::Baustein;
    type Feld = fn(&mut crate::anzeige::Speicher) -> &mut Option<String>;
    let daten = d.wurzel.join("daten");
    let (typ, feld): (_, Feld) = match abfrage {
        "profil=papier" => (Baustein::PanelPapier, |s| &mut s.papier.panel),
        "profil=echt" => (Baustein::PanelEcht, |s| &mut s.echt.panel),
        "profil=gemeinsam" => (Baustein::PanelGemeinsam, |s| &mut s.gemeinsam),
        _ => return Err(Fehler::ProfilUnbekannt),
    };
    let mut html = crate::anzeige::baustein(d, jetzt, typ, feld, mit_takt, || {
        let mut html = seiten::marke(&d.start);
        match abfrage {
            "profil=papier" => papier(&mut html, d, jetzt, &daten),
            "profil=echt" => echt(&mut html, &daten, d, jetzt),
            _ => gemeinsame_lampen(&mut html, d, &daten, jetzt),
        }
        html
    })
    .ok_or(Fehler::Standwechsel)?;
    let (farbe, wert) = d.tentakel.wert();
    html.push_str(r#"<div class="statuspanel-gruppe">"#);
    tentakel(farbe, wert).schreibe(&mut html);
    html.push_str("</div></div>");
    Ok(html)
}

#[cfg(test)]
mod led_tests {
    use super::{BROKER, Lampe, Licht};

    /// Handlungsbedarf ist bernsteinfarben, Halt und Fehler sind rot.
    #[test]
    fn je_farbe_eine_led_und_licht_bleibt_einzige_quelle() {
        for (licht, klasse) in [
            (Licht::Blau, "blau"),
            (Licht::Lauf, "lauf"),
            (Licht::Fehler, "fehler"),
            (Licht::Gut, "gut"),
            (Licht::Halt, "halt"),
            (Licht::Neutral, "neutral"),
            (Licht::Wartet, "wartet"),
        ] {
            let mut kachel = String::new();
            Lampe::neu(BROKER, licht, "Wert", "Grund").schreibe(&mut kachel);
            assert!(kachel.contains(&format!("statuslampe--{klasse}\"")));
            assert_eq!(kachel.matches("statuslampe-licht--gut").count(), 1);
            assert_eq!(kachel.matches("statuslampe-licht--halt").count(), 1);
            assert_eq!(kachel.matches("class=\"statuslampe-licht ").count(), 2);
        }
        let stil = include_str!("assets/stil.css");
        assert!(stil.contains(".statuslampe--wartet .statuslampe-licht--halt"));
        assert!(stil.contains(".statuslampe--gut .statuslampe-licht--gut {"));
        assert!(stil.contains(".statuslampe--halt .statuslampe-licht--halt {"));
        assert!(!stil.contains(".statuslampe--gut .statuslampe-licht--halt"));
        assert!(!stil.contains(".statuslampe--halt .statuslampe-licht--gut"));
        assert!(!stil.contains(".statuslampe--neutral .statuslampe-licht"));
    }
}

#[test]
fn signal_folgt_dem_vorrangigen_halt() {
    let mut html = String::new();
    signal(&mut html, &[]);
    assert!(html.contains("aria-pressed=\"false\""));
    assert!(!html.contains("I'm sorry"));
    assert!(!html.contains("Statusleuchte"));
    assert!(html.contains("Signalton bei Halt"));
    html.clear();
    signal(
        &mut html,
        &[
            Lampe::neu(KAEUFE, Licht::Halt, "Gesperrt", "Budget"),
            Lampe::neu(NOTHALT, Licht::Halt, "Aktiv", "Stopp <alle>"),
        ],
    );
    assert!(html.contains("I'm sorry, Otter."));
    assert!(html.contains("Stopp &lt;alle&gt;"));
    assert!(!html.contains("Budget"));
}

#[test]
fn handlungsbedarf_bleibt_bernstein_und_halt_rot() -> Result<(), String> {
    use Anzeigenstand as A;
    let zeit = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeit")?;
    for stand in [A::Noetig, A::GatewayAnmeldung, A::KontoFehltNachHalt] {
        assert!(matches!(papier_abgleich(&stand, zeit).licht, Licht::Wartet));
    }
    for stand in [A::Journalhalt, A::JournalUnlesbar, A::Fehlgeschlagen] {
        assert!(matches!(papier_abgleich(&stand, zeit).licht, Licht::Halt));
    }
    for (befund, klasse) in [(Befund::Handgriff, "wartet"), (Befund::Eingriff, "halt")] {
        let stand = Bereichsstand {
            text: String::new(),
            ziel: "/papier/",
            befund,
        };
        assert_eq!(sammellampe(PAPIER, stand).licht.klasse(), klasse);
    }
    Ok(())
}
