//! Lesende Momentaufnahme für Frontplatte, Aufgaben und Echtdepot.
//! Kein Teil dieses Moduls wird vom Zeitplan oder vom Versand als Freigabe benutzt.
mod auftrag;
pub(crate) mod betriebsstand;
mod generalprobe;
mod kontoschritt;
pub(crate) use kontoschritt::{Kontoschritt, letzter_kontakt};
#[cfg(test)]
mod tests;

use crate::{
    anzeige,
    werkbank::{Art, Dienst},
};
use auftrag::{Bericht, Journalstand};
use depot_journal::{
    bereich::{Bereich, Echt},
    bereichshalt,
    freigaben::abnahme,
};
use depot_kern::{Boerse, Zeitpunkt};
use depot_lage::{html::maskiere, zeit_text};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Freigabe {
    Wartet,
    Schluessel,
    Faellig,
    Gueltig,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Anzeige {
    pub kopf: &'static str,
    pub grund: &'static str,
    pub freigabe: Freigabe,
    pub konto: Kontoschritt,
    journal: Journalstand,
    pub fehler: bool,
    pub zugeordnet: bool,
    pub technik_belegt: bool,
    pub kontakt_bis: Option<Zeitpunkt>,
}

impl Anzeige {
    pub fn offen(&self) -> bool {
        matches!(self.journal, Journalstand::Offen | Journalstand::Ungeklaert)
    }

    pub fn ungeklaert(&self) -> bool {
        self.journal == Journalstand::Ungeklaert
    }

    pub fn abgeglichen(&self) -> bool {
        self.journal == Journalstand::Abgeschlossen
    }

    pub fn veraltet(&self, jetzt: Zeitpunkt) -> bool {
        (self.kopf == "AKTIV" && !handelszeit(jetzt)) || self.kontakt_bis.is_some_and(|t| t < jetzt)
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct Stand {
    pub status: Anzeige,
    pub weg: String,
    depot: String,
    papierlinks: String,
    pub kurz: Option<crate::depotseite::Kurz>,
}

impl Stand {
    pub fn veraltet(&self, jetzt: Zeitpunkt) -> bool {
        self.status.veraltet(jetzt)
    }

    fn leer(fehler: bool) -> Self {
        let (kopf, grund) = if fehler {
            (
                "OFFEN",
                "Echtgeldstand nicht lesbar. Keine Order erneut aufgeben.",
            )
        } else {
            ("AUS", "Echtgeld nicht eingerichtet.")
        };
        Self {
            status: Anzeige {
                kopf,
                grund,
                freigabe: Freigabe::Wartet,
                konto: Kontoschritt::Keine,
                journal: if fehler {
                    Journalstand::Unlesbar
                } else {
                    Journalstand::Fehlt
                },
                fehler,
                zugeordnet: false,
                technik_belegt: false,
                kontakt_bis: None,
            },
            weg: if fehler {
                String::new()
            } else {
                r##"<div class="echtweg" id="echtweg"><h3>Weg zum Echtgeld</h3><p>Noch kein Echtkonto zugeordnet. <a href="#echtkonto">Echtkonto zuordnen</a></p></div>"##.into()
            },
            kurz: None,
            papierlinks: String::new(),
            depot: format!(r#"<p>{grund} <a href="/aufgaben">Aufgaben ansehen</a></p>"#),
        }
    }
}

pub(crate) fn teil(d: &Dienst, jetzt: Zeitpunkt) -> String {
    format!(
        "{}{}",
        crate::seiten::marke(&d.start),
        lesen(d, jetzt).depot
    )
}

pub(crate) fn lesen(d: &Dienst, jetzt: Zeitpunkt) -> Arc<Stand> {
    anzeige::baustein(
        d,
        jetzt,
        crate::anzeige::Baustein::Echtstand,
        |s| &mut s.echtstand,
        true,
        || aus_quelle(d, jetzt),
    )
    .unwrap_or_else(|| Arc::new(Stand::leer(true)))
}

pub(crate) fn aus_quelle(d: &Dienst, jetzt: Zeitpunkt) -> Arc<Stand> {
    Arc::new(match Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        Ok(Some(b)) => auswerten(d, &b, jetzt).0,
        Ok(None) => Stand::leer(false),
        Err(_) => Stand::leer(true),
    })
}

#[derive(PartialEq, Eq)]
enum Kontoart {
    Cash,
    Fehlt,
    Unbestaetigt,
}

#[derive(PartialEq, Eq)]
enum Zeitplan {
    Fehler,
    Aus,
    An,
}

#[derive(PartialEq, Eq)]
enum Dienstlauf {
    Update,
    Beschaeftigt,
    Vorgemerkt,
    Liest,
    Leerlauf,
}

struct Gateway {
    kontakt: Option<Zeitpunkt>,
    art: Kontoart,
    wertpapiersegment: bool,
    lesen: Option<bool>,
    halt: bool,
}

#[derive(PartialEq, Eq)]
enum Technik {
    Offen,
    Belegt,
}

impl Technik {
    fn pruefe(d: &Dienst, b: &Bereich<Echt>, jetzt: Zeitpunkt) -> Self {
        match d.version.as_deref() {
            Some(commit) if abnahme::technik_belegt(b, jetzt, commit) => Self::Belegt,
            _ => Self::Offen,
        }
    }
}

struct Belege {
    papier: bool,
    gateway: Gateway,
    plan: Zeitplan,
    lauf: Dienstlauf,
    fehler: bool,
    technik: Technik,
    journal: Journalstand,
    fenster: bool,
}

fn auswerten(d: &Dienst, b: &Bereich<Echt>, jetzt: Zeitpunkt) -> (Stand, Belege) {
    let daten = d.wurzel.join("daten");
    let bericht = Bericht::lesen(b, jetzt);
    let kontoart = b.letzte_gatewaykontoart();
    let identitaet = b.letzte_gatewayidentitaet();
    let plan = b.leseplan();
    let halt = bereichshalt::ist_bereichshalt(&daten, b.daten());
    let art = kontoart.as_ref().ok().and_then(Option::as_ref);
    let kontakt = letzter_kontakt(identitaet.as_ref().ok().copied().flatten(), art);
    let sperre = bereichshalt::pruefe_gemeinsam(&daten).is_err() || halt == Ok(true);
    let fehler = kontoart.is_err()
        || identitaet.is_err()
        || plan.is_err()
        || halt.is_err()
        || kontakt.is_some_and(|t| t > jetzt)
        || art.is_some_and(|k| k.zeit > jetzt)
        || bericht.art == Journalstand::Unlesbar;

    let update_offen = d.update_offen();
    let (zeitplan, lauf, verlauf) = {
        let z = d.sperre();
        let zeitplan = if z.automatik_fehler().is_some() || z.verlauf_vermerkfehler.is_some() {
            Zeitplan::Fehler
        } else if z.zeitplan.an {
            Zeitplan::An
        } else {
            Zeitplan::Aus
        };
        let lauf = if update_offen || z.neustart || z.auftrag_stand(Art::Update).is_some() {
            Dienstlauf::Update
        } else if z.auftrag_stand(Art::IbkrEchtKontoart).is_some()
            || z.auftrag_stand(Art::IbkrEchtAbgleich).is_some()
        {
            Dienstlauf::Liest
        } else if plan == Ok(Some(true)) && zeitplan == Zeitplan::An && z.echt_lesefenster.is_none()
        {
            Dienstlauf::Vorgemerkt
        } else if z.laufend.is_some() || !z.warteschlange.is_empty() {
            Dienstlauf::Beschaeftigt
        } else {
            Dienstlauf::Leerlauf
        };
        (zeitplan, lauf, auftrag::letzter_lauf(&z))
    };
    let papier = (lauf == Dienstlauf::Leerlauf)
        .then(|| abnahme::papieranzeige(&daten))
        .flatten();
    let belege = Belege {
        papier: papier.is_some(),
        gateway: Gateway {
            kontakt,
            wertpapiersegment: art.is_some_and(|a| a.rohwert.as_deref() == Some("STKCASH")),
            art: match art {
                Some(a) if a.ist_cash() && a.zeit <= jetzt => Kontoart::Cash,
                Some(a) if a.rohwert.is_some() => Kontoart::Unbestaetigt,
                _ => Kontoart::Fehlt,
            },
            lesen: plan.ok().flatten(),
            halt: sperre,
        },
        plan: zeitplan,
        lauf,
        fehler,
        technik: Technik::pruefe(d, b, jetzt),
        journal: bericht.art,
        fenster: bericht.fenster,
    };
    let freigabe = belege.freigabe(|| {
        papier.as_ref().map_or(Freigabe::Wartet, |nachweis| {
            crate::hello::freigabestand(d, b, jetzt, nachweis)
        })
    });
    let status = belege.betrieb(freigabe, jetzt);
    let (weg, papierlinks) = belege.weg_mit_nachweisen(d, &status);
    let titel = if freigabe == Freigabe::Gueltig {
        "Persönliche Freigabe für diesen Programmstand gültig."
    } else if status.offen() || status.fehler || belege.lauf != Dienstlauf::Leerlauf {
        "Freigabe derzeit nicht bestätigt."
    } else {
        "Handel noch nicht freigegeben."
    };
    let kurz = bericht.kurz.filter(|_| !status.fehler);
    let zahlen = kurz.as_ref().map_or("", |k| k.html.as_str());
    let depot = format!(
        r#"<div class="echtstatus"><p><strong>{}</strong> {titel}</p>
        <a href="/aufgaben#echtweg">Weg zum Echtgeld</a> · <a href="/aufgaben/erstfreigabe">Nachweise und Freigabe</a>
        {zahlen}{}{verlauf}</div>"#,
        maskiere(status.grund),
        bericht.html
    );
    let stand = Stand {
        status,
        weg,
        depot,
        papierlinks,
        kurz,
    };
    (stand, belege)
}

impl Belege {
    fn weg_mit_nachweisen(&self, d: &Dienst, status: &Anzeige) -> (String, String) {
        let mut zeilen = String::new();
        let mut weg = self.weg(status, || {
            let (licht, links) =
                crate::ibkr_abgleich::papierhinweise(d, self.lauf == Dienstlauf::Leerlauf);
            zeilen = links;
            licht
        });
        let papierlinks = crate::ibkr_abgleich::sperrgruende::liste(&zeilen);
        weg.push_str(&papierlinks);
        (weg, papierlinks)
    }

    fn freigabe(&self, pruefen: impl FnOnce() -> Freigabe) -> Freigabe {
        if self.fehler
            || self.gateway.halt
            || self.gateway.lesen != Some(true)
            || self.gateway.art != Kontoart::Cash
            || !self.papier
            || self.journal != Journalstand::Abgeschlossen
            || self.technik == Technik::Offen
            || self.lauf != Dienstlauf::Leerlauf
            || self.plan == Zeitplan::Fehler
        {
            return Freigabe::Wartet;
        }
        pruefen()
    }

    fn restschutz(&self, ungeklaert: bool) -> (&'static str, &'static str) {
        let kopf = if ungeklaert || self.gateway.halt || self.fehler {
            "HALT"
        } else {
            "WARTET"
        };
        let aktiv = !self.fehler && self.plan == Zeitplan::An && self.gateway.lesen == Some(true);
        let grund = match (ungeklaert, aktiv) {
            (true, false) => {
                "Versand ungeklärt. Keine Order erneut aufgeben. Restschutz nicht gesichert. Sofort bei IBKR prüfen."
            }
            (false, false) => {
                "Auftrag offen. Restschutz nicht gesichert. Sofort bei IBKR prüfen. Keine Order erneut aufgeben."
            }
            (true, true) => {
                "Versand ungeklärt. Keine Order erneut aufgeben. Der Dienst kann den eigenen Kaufrest stornieren. Status bei IBKR prüfen."
            }
            (false, true) => {
                "Auftrag offen. Der manuelle Abgleich liest nur. Bei Halt kann der Dienst den eigenen Kaufrest stornieren. Status bei IBKR prüfen."
            }
        };
        (kopf, grund)
    }

    fn betrieb(&self, freigabe: Freigabe, jetzt: Zeitpunkt) -> Anzeige {
        let ungeklaert = self.journal == Journalstand::Ungeklaert;
        let offen = ungeklaert || self.journal == Journalstand::Offen;
        let (kopf, grund) = if offen {
            self.restschutz(ungeklaert)
        } else if self.gateway.halt {
            ("HALT", "Echtgeld angehalten. Neue Aufträge sind gesperrt.")
        } else if self.fehler {
            (
                "OFFEN",
                "Nachweise nicht sicher lesbar. Keine Order erneut aufgeben.",
            )
        } else if self.lauf == Dienstlauf::Vorgemerkt {
            (
                "WARTET",
                "Prüfung vorgemerkt. DepotSchlopf gleicht das Echtkonto ab, sobald der Dienst frei ist.",
            )
        } else if self.lauf == Dienstlauf::Liest {
            (
                "PRÜFT",
                "Prüfung läuft. Warte das Ergebnis des Gateway-Abrufs ab.",
            )
        } else if self.gateway.art != Kontoart::Cash {
            ("HALT", "Cash-Konto am Echt-Gateway noch nicht bestätigt.")
        } else if self.lauf == Dienstlauf::Update {
            (
                "WARTET",
                "Nach dem Update prüft DepotSchlopf den neuen Programmstand.",
            )
        } else if self.gateway.lesen != Some(true) {
            ("AUS", "Automatischer Echtgeldabgleich ist ausgeschaltet.")
        } else if self.plan == Zeitplan::Fehler {
            (
                "HALT",
                "Zeitplan angehalten. Prüfe den letzten Fehler unter Papiergeld.",
            )
        } else if self.journal == Journalstand::Fehlt {
            ("WARTET", "Der erste erfolgreiche Echtabgleich fehlt.")
        } else if self.lauf != Dienstlauf::Leerlauf {
            (
                "PRÜFT",
                "Dienst beschäftigt. Die Freigabe wird nach dem Lauf geprüft.",
            )
        } else if !self.papier {
            (
                "WARTET",
                "Papiernachweise noch offen. Prüfe die einzelnen Schritte unter „Weg zum Echtgeld“.",
            )
        } else if self.technik == Technik::Offen {
            (
                "WARTET",
                "Aktueller technischer Nachweis für diese Version fehlt.",
            )
        } else {
            match freigabe {
                Freigabe::Schluessel => ("GESPERRT", "Externer Sicherheitsschlüssel fehlt."),
                Freigabe::Faellig => ("GESPERRT", "Deine Bestätigung für diese Version steht aus."),
                Freigabe::Wartet => (
                    "OFFEN",
                    "Der aktuelle Programmstand ist noch nicht bestätigt.",
                ),
                Freigabe::Gueltig if self.plan == Zeitplan::Aus => {
                    ("AUS", "Zeitplan ausgeschaltet. Kein automatischer Auftrag.")
                }
                Freigabe::Gueltig if !self.fenster => (
                    "WARTET",
                    "Auftragsfenster für heute oder für den Startmonat ausgeschöpft.",
                ),
                Freigabe::Gueltig if !handelszeit(jetzt) => (
                    "WARTET",
                    "Außerhalb des Startfensters. Prüfung an Xetra-Handelstagen ab 09:20 Uhr bis zehn Minuten vor Schluss.",
                ),
                Freigabe::Gueltig => (
                    "AKTIV",
                    "Automatik aktiv. Vor jeder Order werden Kurs, Deckung und Grenzen erneut geprüft.",
                ),
            }
        };
        Anzeige {
            kopf,
            grund,
            freigabe,
            konto: self.kontoschritt(),
            journal: self.journal,
            fehler: self.fehler,
            zugeordnet: true,
            technik_belegt: self.technik == Technik::Belegt,
            kontakt_bis: self
                .gateway
                .kontakt
                .filter(|&t| jetzt.sekunden_seit(t).is_some_and(|s| s <= 900))
                .and_then(|t| t.sekunden().checked_add(900))
                .and_then(Zeitpunkt::aus_sekunden),
        }
    }

    fn schritt(&self, status: &Anzeige) -> &'static str {
        if status.offen() {
            return r#" <a href="/echt/depot">Auftrag ansehen</a>"#;
        }
        if self.gateway.halt
            || self.fehler
            || matches!(
                self.lauf,
                Dienstlauf::Update | Dienstlauf::Liest | Dienstlauf::Vorgemerkt
            )
        {
            return "";
        }
        match status.konto {
            Kontoschritt::Einschalten => r##" <a href="#echt-abgleich">Abgleich einrichten</a>"##,
            Kontoschritt::Abgleichen => r##" <a href="#echt-abgleich">Echtkonto abgleichen</a>"##,
            Kontoschritt::Keine if self.plan == Zeitplan::Aus => " Der Zeitplan ist ausgeschaltet.",
            Kontoschritt::Keine if self.gateway.lesen != Some(true) => {
                r#" <a href="/echt/einrichtung#echt-gateway">Abgleich einrichten</a>"#
            }
            _ => "",
        }
    }

    // Nur bereits erhobene Befunde. Keine zweite Gateway-Abfrage, keine Freigabe.
    fn startdetails(&self) -> String {
        let lesen = match self.gateway.lesen {
            _ if self.fehler => "Nicht sicher feststellbar",
            Some(true) => "Eingeschaltet",
            Some(false) => "Ausgeschaltet",
            None => "Nicht bestätigt",
        };
        let zeitplan = match self.plan {
            Zeitplan::An => "Eingeschaltet",
            Zeitplan::Aus => "Ausgeschaltet",
            Zeitplan::Fehler => "Gestört",
        };
        let halt = match (self.gateway.halt, self.fehler) {
            (true, _) => "Gesperrt",
            (_, true) => "Nicht sicher feststellbar",
            _ => "Kein Bereichshalt festgestellt",
        };
        let journal = match self.journal {
            Journalstand::Fehlt => "Erster Abgleich fehlt",
            Journalstand::Unlesbar => "Nicht lesbar",
            Journalstand::Offen => "Auftrag offen · Rest und Ausführungen bei IBKR prüfen",
            Journalstand::Ungeklaert => "Versand ungeklärt · keine Order erneut aufgeben",
            Journalstand::Abgeschlossen => "Kein offener Auftrag im Journal",
        };
        format!(
            r#"<details id="startdetails"><summary>Startprüfung im Detail</summary>
            <dl><dt><a href="/echt/einrichtung#echt-gateway">Automatischer Leseabgleich</a></dt><dd>{lesen}</dd>
            <dt>Zeitplan</dt><dd>{zeitplan}</dd>
            <dt>Bereichshalt</dt><dd>{halt}</dd>
            <dt><a href="/echt/depot">Auftragsjournal</a></dt><dd>{journal}</dd></dl>
            <p>Der Leseabgleich erteilt keine Handelsfreigabe. Die persönliche Freigabe gilt für den geprüften Programmstand. Vor jeder Order gelten weitere Prüfungen.</p></details>"#
        )
    }

    fn gatewaylicht(&self, status: &Anzeige) -> &'static str {
        if matches!(status.konto, Kontoschritt::Anmelden { .. }) {
            "bernstein"
        } else if status.kontakt_bis.is_some() {
            "gut"
        } else if self.gateway.kontakt.is_some() {
            "blau"
        } else {
            "aus"
        }
    }

    fn weg(&self, status: &Anzeige, offen: impl FnOnce() -> (&'static str, String)) -> String {
        let papier = if self.lauf != Dienstlauf::Leerlauf {
            match offen() {
                alarm @ ("rot", _) => alarm,
                _ => ("blau", "Prüfung nach dem laufenden Vorgang".to_owned()),
            }
        } else if self.papier {
            ("gut", "Belegt".to_owned())
        } else {
            offen()
        };
        let kontakt = self.gateway.kontakt.map_or_else(
            || "Kein bestätigter Kontakt".into(),
            |t| {
                if status.kontakt_bis.is_some() {
                    format!("Kontakt bestätigt · {}", zeit_text(t))
                } else {
                    format!("Letzter Kontakt · {}", zeit_text(t))
                }
            },
        );
        let gateway = self.gatewaylicht(status);
        let (cash, wert, ziel) = if self.gateway.art == Kontoart::Cash {
            let text = if self.gateway.wertpapiersegment {
                "Wertpapierbereich"
            } else {
                "Bestätigt"
            };
            ("gut", text, "/echt/einrichtung#echt-gateway")
        } else {
            match status.konto {
                Kontoschritt::Anmelden { .. } => {
                    ("bernstein", "Echt-Gateway prüfen", "#echt-gateway")
                }
                Kontoschritt::Portal => ("bernstein", "Im Client Portal prüfen", "#echt-kontoart"),
                _ => (
                    "bernstein",
                    "Prüfung offen",
                    "/echt/einrichtung#echt-gateway",
                ),
            }
        };
        let technik = if self.technik == Technik::Belegt {
            ("gut", "Für diese Version belegt")
        } else {
            ("blau", "Nachweis für diese Version offen")
        };
        let (farbe, person, link) = match status.freigabe {
            Freigabe::Faellig => (
                "bernstein",
                "Mit YubiKey bestätigen",
                "http://localhost:47410/aufgaben/erstfreigabe",
            ),
            Freigabe::Schluessel => (
                "bernstein",
                "Schlüssel einrichten",
                "/echt/ki-budget#ki-budget",
            ),
            Freigabe::Gueltig => ("gut", "Gültig", "/aufgaben/erstfreigabe"),
            Freigabe::Wartet => ("blau", "Wartet auf Prüfung", "/aufgaben/erstfreigabe"),
        };
        let betriebslicht = match status.kopf {
            _ if status.ungeklaert() || status.fehler => "rot",
            "HALT" => "rot",
            "WARTET" | "PRÜFT" => "blau",
            "AKTIV" => "gut",
            "AUS" => "aus",
            _ => "bernstein",
        };
        let gatewayziel = if matches!(status.konto, Kontoschritt::Anmelden { .. }) {
            "#echt-gateway"
        } else {
            "/echt/einrichtung#echt-gateway"
        };
        let felder = [
            feld(
                "Papierhandel",
                papier.0,
                &papier.1,
                "/papier/einrichtung#echtgeld-nachweise",
            ),
            feld("Echt-Gateway · 4001", gateway, &kontakt, gatewayziel),
            feld("Cash-Konto", cash, wert, ziel),
            feld(
                "Technische Abnahme",
                technik.0,
                technik.1,
                "/aufgaben/erstfreigabe",
            ),
            feld("Persönliche Freigabe", farbe, person, link),
            feld("Echtgeldhandel", betriebslicht, status.kopf, "/echt/depot"),
        ]
        .concat();
        let schritt = self.schritt(status);
        let details = self.startdetails();
        format!(
            r#"<div class="echtweg" id="echtweg"><h3>Weg zum Echtgeld</h3><div class="echtfelder">{felder}</div><p>{}{schritt}</p>{details}<p><a href="/echt/einrichtung#generalprobe">Generalprobe ansehen</a></p></div>"#,
            maskiere(status.grund)
        )
    }
}

fn feld(titel: &str, licht: &str, wert: &str, ziel: &str) -> String {
    format!(
        r#"<a href="{ziel}"><span class="glas {licht}" aria-hidden="true"></span><strong>{titel}</strong><span>{}</span></a>"#,
        maskiere(wert)
    )
}

fn handelszeit(jetzt: Zeitpunkt) -> bool {
    jetzt.in_frankfurt().is_some_and(|(tag, h, m, ..)| {
        Boerse::Xetra.handelstag(tag)
            && (h, m) >= (9, 20)
            && Boerse::Xetra
                .schluss(tag)
                .and_then(|t| t.sekunden_seit(jetzt))
                .is_some_and(|s| s >= 600)
    })
}
