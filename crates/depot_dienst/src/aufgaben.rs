//! Aufgaben, die der Eigentümer am Rechner oder auf dem Handy erledigt.

use std::{fmt::Write as _, path::Path};

use depot_journal::ki_einstellungen::KiBudgetPaket;
use depot_journal::{Journal, JournalFehler, Stand};
use depot_kern::{Cent, Zeitpunkt};
use depot_lage::html::maskiere;

use crate::ib_gateway_start::{self, Anmeldung};
use crate::seiten;
use crate::werkbank::Dienst;

mod bild;
use bild::stand;
pub(crate) use bild::{Journalwartezeiten, Rueckblick};
mod zentrale;

const APP_BELEG: &str = "Otter hat die Installation der ntfy-App bestätigt.";
const UPDATE: &str = "update-entscheidung";

fn app_installiert(stand: &Stand) -> bool {
    stand
        .beobachtungen()
        .iter()
        .any(|(_, text)| text == APP_BELEG)
}

fn app_beleg(pfad: &Path) -> Result<bool, JournalFehler> {
    if Journal::eingerichtet(pfad)? {
        Journal::pruefe_lesend(pfad, app_installiert)
    } else {
        Ok(false)
    }
}

pub(super) fn app_bestaetigen(d: &Dienst, jetzt: Zeitpunkt) -> Vec<u8> {
    let Some(tag) = jetzt.frankfurt_tag() else {
        return seiten::gemeinsamer_fehler(409, "Das Datum für deine Bestätigung ist unklar.");
    };
    let pfad = d.wurzel.join("daten/aufgaben-journal.txt");
    // Auch zwei gleichzeitige erste Klicks dürfen nur einen Beleg anlegen.
    let _wache = d.sperre();
    let speichern = || -> Result<(), JournalFehler> {
        if !Journal::eingerichtet(&pfad)? {
            Journal::einrichten(&pfad)?;
        }
        let mut journal = Journal::oeffnen(&pfad)?;
        if !app_installiert(journal.stand()) {
            journal.beobachte(tag, APP_BELEG)?;
        }
        Ok(())
    };
    match speichern() {
        Ok(()) => crate::http::umleitung("/einrichtung#ntfy-app"),
        Err(_) => {
            seiten::gemeinsamer_fehler(409, "Bestätigung fehlgeschlagen. Versuche es erneut.")
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StandDerAufgabe {
    Noetig,
    Erledigt,
    Jederzeit,
}

#[derive(PartialEq, Eq)]
#[cfg_attr(test, derive(Default))]
pub(crate) struct Aufgabenstand {
    liste: Vec<Aufgabe>,
    nur_schluessel: Option<Anbieterstand>,
    weg: String,
    rueckblick: Option<String>,
    hinweise: Vec<&'static str>,
}

#[derive(PartialEq, Eq)]
struct Aufgabe {
    anker: &'static str,
    titel: String,
    bereich: &'static str,
    stand: StandDerAufgabe,
    anleitung: &'static str,
    aktion: String,
}

impl Aufgabe {
    fn neu(
        anker: &'static str,
        titel: impl Into<String>,
        bereich: &'static str,
        anleitung: &'static str,
        aktion: String,
    ) -> Self {
        Self {
            anker,
            titel: titel.into(),
            bereich,
            stand: StandDerAufgabe::Noetig,
            anleitung,
            aktion,
        }
    }

    fn als(mut self, stand: StandDerAufgabe) -> Self {
        self.stand = stand;
        self
    }

    fn zeigen(&self, html: &mut String) {
        use StandDerAufgabe::{Erledigt, Jederzeit, Noetig};
        let (zustand, offen) = match self.stand {
            Noetig => (" · Nötig", " open"),
            Erledigt => (" · Erledigt", ""),
            Jederzeit => ("", ""),
        };
        let _ = write!(
            html,
            "<details class=\"aufgabe\" id=\"{}\"{offen}><summary><strong>{}</strong> · {}{zustand}</summary>",
            self.anker,
            maskiere(&self.titel),
            self.bereich,
        );
        if !self.anleitung.is_empty() {
            let _ = write!(html, "<p>{}</p>", self.anleitung);
        }
        html.push_str(&self.aktion);
        html.push_str("</details>");
    }
}

pub(crate) fn kreisaufgabe(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
    bereich: &str,
) -> Option<String> {
    let s = stand(d, u, jetzt);
    if s.unvollstaendig() {
        return Some("Aufgabenstand ungeklärt".to_owned());
    }
    s.liste
        .iter()
        .find(|a| {
            a.stand == StandDerAufgabe::Noetig
                && (a.bereich == bereich || !matches!(a.bereich, "Papiergeld" | "Echtgeld"))
        })
        .map(|a| a.titel.clone())
}
fn anzahl(aufgaben: &[Aufgabe]) -> usize {
    aufgaben
        .iter()
        .filter(|a| a.stand == StandDerAufgabe::Noetig)
        .count()
}

#[cfg(test)]
fn karten(aufgaben: &[Aufgabe], hinweise: &[&str], weg: &str) -> String {
    aufgabenkarten(aufgaben, hinweise, weg, None)
}

fn aufgabenkarten(
    aufgaben: &[Aufgabe],
    hinweise: &[&str],
    weg: &str,
    vorher: Option<&str>,
) -> String {
    use StandDerAufgabe::{Erledigt, Jederzeit, Noetig};
    let mut html = String::from(
        "<section><p><a href=\"/einrichtung\">Zurück zur Einrichtung</a></p><h2>Deine Aufgaben</h2>",
    );
    html.push_str(weg);

    html.push_str(r#"<div class="aufgabenbefund" tabindex="0" aria-label="Stand der Aufgaben">"#);
    if !hinweise.is_empty() {
        rueckblick(&mut html, vorher);
        zeige_hinweise(&mut html, hinweise);
    } else if anzahl(aufgaben) == 0 {
        html.push_str(r#"<p class="erledigt">Du musst gerade nichts tun.</p>"#);
    }
    if hinweise.is_empty() && anzahl(aufgaben) > 0 {
        html.push_str("Offene Aufgaben zuerst");
    }
    html.push_str(
        r#"</div><div class="aufgabengruppe" tabindex="0" role="region" aria-label="Nötige und erledigte Aufgaben">"#,
    );
    let mut update = None;
    for stand in [Noetig, Erledigt] {
        for a in aufgaben.iter().filter(|a| a.stand == stand) {
            if a.anker == UPDATE {
                update = Some(a);
            } else {
                a.zeigen(&mut html);
            }
        }
    }
    html.push_str("</div>");
    // Das Angebot darf mit der Änderungsliste wachsen, ohne Haltmeldungen zu verschieben.
    if let Some(karte) = update {
        karte.zeigen(&mut html);
    }
    if aufgaben.iter().any(|a| a.stand == Jederzeit) {
        html.push_str("<details id=\"aufgaben-jederzeit\"><summary>Jederzeit</summary>");
        for a in aufgaben.iter().filter(|a| a.stand == Jederzeit) {
            a.zeigen(&mut html);
        }
        html.push_str("</details>");
    }
    html.push_str("</section>");
    html
}

pub(super) fn app_einrichtung(d: &Dienst) -> String {
    let ort = d.wurzel.join("daten/aufgaben-journal.txt");
    let inhalt: String = match app_beleg(&ort) {
        Ok(true) => "<p>Installation bestätigt.</p>".into(),
        Ok(false) => format!(
            r#"<p>Für Hinweise auf dem Handy kannst du die ntfy-App installieren und Mitteilungen erlauben.</p>
            <form method="post" action="/aufgaben/ntfy-app"><input type="hidden" name="t" value="{}"><button>App ist installiert</button></form>"#,
            maskiere(&d.token)
        ),
        Err(_) => "<p>Die Bestätigung der Installation ist nicht lesbar.</p>".into(),
    };
    format!(r#"<section id="ntfy-app"><h2>ntfy-App · optional</h2>{inhalt}</section>"#)
}

fn papierbestaetigung(
    d: &Dienst,
    jetzt: Zeitpunkt,
    aufgaben: &mut Vec<Aufgabe>,
    hinweise: &mut Vec<&'static str>,
) {
    use depot_journal::bereich::{Bereich, Papier};
    let status = Bereich::<Papier>::laden(&d.wurzel.join("daten"))
        .ok()
        .and_then(|b| {
            depot_journal::ibkr_kontobestaetigung::anzeige(&b, jetzt.frankfurt_tag()?).ok()
        });
    match status {
        Some(true) => (),
        Some(false) => aufgaben.push(Aufgabe::neu(
            "papier-merkmale",
            "Kontoangaben für Papierproben bestätigen",
            "Papiergeld",
            "Prüfe die Angaben zum Papierkonto vor der Storno- und Füllungsprobe.",
            r#"<a href="/papier/einrichtung#ibkr-kontobestaetigung">Kontoangaben prüfen</a>"#
                .into(),
        )),
        _ => hinweise.push("Papiergeld · Bestätigung der Kontoangaben nicht zuverlässig lesbar."),
    }
}

fn papier(
    d: &Dienst,
    jetzt: Zeitpunkt,
    aufgaben: &mut Vec<Aufgabe>,
    hinweise: &mut Vec<&'static str>,
) {
    let konto = crate::ibkr_papier::konto(d);
    let stand = ib_gateway_start::anmeldehinweis(d, konto.as_deref(), jetzt);
    if stand.is_err() {
        hinweise.push("Papier-Gateway · Letzter Abruf unklar. Prüfe die Papierverbindung.");
    }
    let (anmeldung, geschlossen) = stand.unwrap_or((Anmeldung::Offen, false));
    match anmeldung {
        Anmeldung::Noetig => aufgaben.push(Aufgabe::neu(
            "gateway",
            "IB Gateway anmelden",
            "Papiergeld",
            "Starte das Papier-Gateway und bestätige die Anmeldung in der IBKR-App.",
            ib_gateway_start::aktionen(d, &d.token),
        )),
        Anmeldung::Erledigt => aufgaben.push(
            Aufgabe::neu(
                "gateway",
                "IB Gateway anmelden",
                "Papiergeld",
                "Verbunden.",
                String::new(),
            )
            .als(StandDerAufgabe::Erledigt),
        ),
        Anmeldung::Offen if geschlossen => {
            aufgaben.push(Aufgabe::neu(
                "gateway",
                "In DepotSchlopf die Papierverbindung erneut prüfen",
                "Papiergeld",
                "Der letzte Fehler ist noch ungeklärt. Prüfe die Anmeldung mit einem neuen Abruf.",
                r#"<a href="/papier/einrichtung#ibkr-papier">Papierverbindung prüfen</a>"#.into(),
            ));
        }
        Anmeldung::Offen => {}
    }
    if konto.is_none() {
        aufgaben.push(Aufgabe::neu(
            "papierkonto",
            "Papierkontonummer speichern",
            "Papiergeld",
            "Die Nummer findest du im IBKR Client Portal unter Paper Trading Account.",
            crate::ibkr_papier::kontoformular(&d.token, true),
        ));
    }
    if let Some(formular) = crate::ibkr_abgleich::geldbewegung_aufgabe(d) {
        aufgaben.push(Aufgabe::neu("papier-geldbewegung", "Geldbewegung eintragen", "Papiergeld",
            "Der Abgleich hat eine Bargeldabweichung belegt. Trage Betrag und Datum der Bewegung ein.", formular));
    }
    if let Some(angebot) = crate::anzeige::papierangebot(d)
        && !crate::desktopdialog::offen(d, "papierfreigabe")
    {
        aufgaben.push(Aufgabe::neu(
            "papierfreigabe",
            "Papierfreigabe entscheiden",
            "Papiergeld",
            "",
            seiten::papierfreigabe_formular(&d.token, &angebot),
        ));
    }
    if let Some(konto) = konto {
        papierbestaetigung(d, jetzt, aufgaben, hinweise);
        let faellig = papierrahmen_faellig(d, jetzt, &konto);
        if let Err(grund) = faellig {
            hinweise.push(grund);
        }
        let stand = rahmen_stand(faellig.unwrap_or(false));
        aufgaben.push(
            Aufgabe::neu(
                "papier-jahresrahmen",
                "Papier-Jahresrahmen ansehen",
                "Papiergeld",
                "",
                "<a href=\"/papier/jahresrahmen\">Jahresrahmen öffnen</a>".into(),
            )
            .als(stand),
        );
    }
}

fn rahmen_stand(faellig: bool) -> StandDerAufgabe {
    if faellig {
        StandDerAufgabe::Noetig
    } else {
        StandDerAufgabe::Jederzeit
    }
}

fn papierrahmen_faellig(d: &Dienst, jetzt: Zeitpunkt, konto: &str) -> Result<bool, &'static str> {
    use depot_journal::jahresrahmen::papierrahmen_laden;
    let daten = d.wurzel.join("daten");
    let tag = jetzt
        .frankfurt_tag()
        .ok_or("Papier-Jahresrahmen · Datum unklar.")?;
    let pfad = daten.join("journal.txt");
    let rahmen = if depot_kern::ibkr_papier::kontonummer_gueltig(konto)
        && matches!(Journal::eingerichtet(&pfad), Ok(true))
    {
        crate::anzeige::gemeinsames_journal(d, |s| {
            s.jahresrahmen(
                depot_journal::ki_einstellungen::KiKontobereich::Papier,
                konto,
                tag,
            )
        })
    } else {
        papierrahmen_laden(&daten, konto, tag)
    }
    .map_err(|e| match e {
        JournalFehler::Belegt => RAHMEN_BELEGT,
        _ => "Papiergeld · Prüfe den gespeicherten Jahresrahmen.",
    })?;
    let pfad = daten.join("ibkr-papier").join(konto).join("journal.txt");
    if !Journal::eingerichtet(&pfad).map_err(|fehler| rahmen_fehler(&fehler))? {
        return Ok(false);
    }
    // Reine Anzeige wie bei den Praxisproben. Ein laufender Auftrag darf
    // das Journal offen halten. Änderungen während der Prüfung bleiben sichtbar.
    Journal::pruefe_im_hintergrund(&pfad, u64::MAX, &mut || Ok(()), |s, _, _, _, _| {
        let Some(rest) = s.langfrist_orders_rest_mit_rahmen(tag, rahmen) else {
            return false;
        };
        let gebuehren = s.handelsbudget_rest_mit_rahmen(depot_kern::TopfId::A, tag, rahmen);
        rest.saturating_mul(5) <= rahmen.orders
            || gebuehren.saturating_mul(5) <= i128::from(rahmen.gebuehren.0)
    })
    .map_err(|fehler| rahmen_fehler(&fehler))
}

const RAHMEN_BELEGT: &str = "Papiergeld · Das gemeinsame Journal ist gerade belegt. Der Jahresrahmen wird beim nächsten Abruf geprüft.";
const WECHSEL: &str = "Die Anzeige hat sich während des Lesens geändert. Der Dienst prüft erneut.";
const BELEGT: &str = "Das IBKR-Papierjournal ist gerade belegt. Prüfe den Jahresrahmen nach dem laufenden Auftrag erneut.";

fn rahmen_fehler(fehler: &JournalFehler) -> &'static str {
    match fehler {
        JournalFehler::Belegt => BELEGT,
        _ => "Papier-Jahresrahmen · Prüfe das IBKR-Papierjournal unter Papierabgleich.",
    }
}

fn kontoaufgabe(d: &Dienst, schritt: crate::echtstand::Kontoschritt) -> Option<Aufgabe> {
    use crate::echtstand::Kontoschritt;
    let (anker, titel, hinweis, automatisch) = match schritt {
        Kontoschritt::Keine => return None,
        Kontoschritt::Portal => {
            return Some(Aufgabe::neu("echt-kontoart", "Im IBKR Client Portal die Kontoart prüfen", "Echtgeld",
                "Profilmenü → Einstellungen → Kontokonfiguration → Kontoart. Lies die Angabe ab, ohne sie zu ändern.",
                r#"<p>Bei Margin bleibt der Handel gesperrt. Steht dort Cash, bitte den IBKR-Support um Klärung. Ein erneuter Abruf derselben Kennung hilft nicht.</p><a href="/echt/einrichtung#echt-kontoart-befund">Technischen Befund ansehen</a>"#.into()));
        }
        Kontoschritt::Anmelden { automatisch } => (
            "echt-gateway",
            "Echt-Gateway anmelden",
            depot_journal::bereich::KONTOART_FEHLT,
            automatisch,
        ),
        Kontoschritt::Einschalten => (
            "echt-abgleich",
            "Automatischen Echtabgleich einschalten",
            "Das Cash-Konto wurde erkannt. Der erste Abgleich steht noch aus.",
            true,
        ),
        Kontoschritt::Abgleichen => (
            "echt-abgleich",
            "Ersten Echtabgleich prüfen",
            "Prüfe die Anmeldung am Echt-Gateway (Port 4001). Der gewählte Einsatz muss vollständig abgerechnet und verfügbar sein. Bestände, Aufträge und Ausführungen müssen leer sein.",
            false,
        ),
    };
    let (ziel, name, wert, text, folge) = if automatisch {
        (
            "/echt/leseabgleich",
            "modus",
            "an",
            "Echtkonto prüfen und automatisch abgleichen",
            "Der Abgleich startet, sobald der Dienst frei ist. Danach läuft er bei jedem Start und an Xetra-Handelstagen ab 09:20 Uhr und nach Schluss.",
        )
    } else {
        (
            "/ausfuehren",
            "art",
            "ibkr_echt_abgleich",
            "Echtkonto einmal abgleichen",
            "Dieser Abruf lässt die Zeitpläne unverändert.",
        )
    };
    let aktion = format!(
        r#"<p>DepotSchlopf prüft Kontoart, Guthaben und Bestände. <strong>Keine Handelsfreigabe.</strong></p><details><summary>Umfang und Zeitpunkt</summary><p>{folge} DepotSchlopf prüft auch Aufträge und Ausführungen. Der normale Erstabgleich richtet 1.000 € ein. Für 10.000 € ist ein ausdrücklicher Profilwechsel nötig. Eine Einzahlung erhöht den Einsatz nicht.</p></details><form method="post" action="{ziel}"><input type="hidden" name="t" value="{}"><input type="hidden" name="ziel" value="aufgaben"><input type="hidden" name="{name}" value="{wert}"><button type="submit">{text}</button></form>"#,
        maskiere(&d.token),
    );
    Some(Aufgabe::neu(anker, titel, "Echtgeld", hinweis, aktion))
}

fn erstaufgabe(freigabe: crate::echtstand::Freigabe) -> Aufgabe {
    use crate::echtstand::Freigabe;
    let (titel, text, stand) = match freigabe {
        Freigabe::Faellig => (
            "Persönliche Freigabe mit YubiKey prüfen",
            "Für diese Version fehlt deine Bestätigung. Prüfe Konto, Betrag und Grenzen, bevor du den automatischen Handel erlaubst.",
            StandDerAufgabe::Noetig,
        ),
        Freigabe::Gueltig => (
            "Persönliche Freigabe gültig",
            "Die Freigabe gilt für den geprüften Programmstand.",
            StandDerAufgabe::Erledigt,
        ),
        _ => (
            "Echtgeld-Erstfreigabe prüfen",
            "Prüfe den Stand der Nachweise für den automatischen Handel mit EUNL.",
            StandDerAufgabe::Jederzeit,
        ),
    };
    let aktion = if freigabe == Freigabe::Faellig {
        r#"<a class="aktion" href="http://localhost:47410/aufgaben/erstfreigabe">Konto und Grenzen vor der Freigabe prüfen</a>"#
    } else {
        r#"<a class="aktion" href="/aufgaben/erstfreigabe">Nachweise und Freigabe öffnen</a>"#
    };
    Aufgabe::neu("echt-erstfreigabe", titel, "Echtgeld", text, aktion.into()).als(stand)
}

fn budgetaufgabe(paket: KiBudgetPaket, bestaetigt: bool) -> Aufgabe {
    use StandDerAufgabe::{Jederzeit, Noetig};
    let (titel, info, stand) = if paket.dachs.echt() == Cent::NULL
        && paket.maus.echt() == Cent::NULL
    {
        (
            "KI-Budget (optional)",
            "Dachs und Maus haben für Echtgeld jeweils 0 € im Monat. Für den EUNL-Handel ist kein KI-Budget nötig.",
            Jederzeit,
        )
    } else if bestaetigt {
        ("KI-Budget ändern", "", Jederzeit)
    } else {
        (
            "Erstes Echtgeld-KI-Budget bestätigen",
            "Lege die Aufteilung fest und bestätige sie mit deinem Sicherheitsschlüssel.",
            Noetig,
        )
    };
    Aufgabe::neu(
        "echtgeld-ki-budget",
        titel,
        "Echtgeld",
        info,
        r#"<a href="/echt/ki-budget#ki-budget">KI-Budget und Freigabeschlüssel öffnen</a>"#.into(),
    )
    .als(stand)
}

fn wechselaufgabe(
    d: &Dienst,
    b: &depot_journal::bereich::Bereich<depot_journal::bereich::Echt>,
) -> Option<Aufgabe> {
    let stand = b.wechselvorschau()?;
    let aktion = if b.leseautomatik().ok()? {
        r#"<a class="aktion" href="/echt/einrichtung#echt-gateway">Leseautomatik vor dem Wechsel ausschalten</a>"#.to_owned()
    } else {
        format!(
            r#"<form method="post" action="/echt/profilwechsel"><input type="hidden" name="t" value="{}"><input type="hidden" name="stand" value="{stand}"><label><input type="checkbox" name="einsatz" value="10000" required> 1.000-€-Journal archivieren und mit 10.000 € neu eröffnen</label> <button type="submit">10.000 € prüfen und einrichten</button></form>"#,
            maskiere(&d.token)
        )
    };
    Some(Aufgabe::neu("echtprofil","Auf 10.000 € wechseln","Echtgeld","Nur vor der ersten Order. Mindestens 10.000 € müssen abgerechnet und verfügbar sein. Keine Handelsfreigabe. Danach ist eine neue persönliche Signatur nötig.",aktion).als(StandDerAufgabe::Jederzeit))
}

fn echt(
    d: &Dienst,
    aufgaben: &mut Vec<Aufgabe>,
    status: crate::echtstand::Anzeige,
    hinweise: &mut Vec<&'static str>,
) {
    use crate::echtstand::Freigabe;
    use depot_journal::bereich::{Bereich, Echt};

    match Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        Ok(None) => aufgaben.push(
            Aufgabe::neu(
                "echtkonto",
                "Echtkonto zuordnen",
                "Echtgeld",
                "Trage die Kontonummer aus dem IBKR Client Portal ein.",
                crate::bereichsweb::echtkontoformular(&d.token),
            )
            .als(StandDerAufgabe::Jederzeit),
        ),
        Ok(Some(b)) => {
            aufgaben.extend(wechselaufgabe(d, &b));
            if status.fehler {
                hinweise.push(
                    "Echtgeld · Prüfe Kontostand, Uhrzeit und Nachweise unter Weg zum Echtgeld.",
                );
            }
            aufgaben.push(erstaufgabe(status.freigabe));
            if status.ungeklaert() {
                aufgaben.push(Aufgabe::neu("echt-versand","Offenen Auftrag bei IBKR prüfen","Echtgeld",
                    "Versand ungeklärt. Keine Order erneut aufgeben. Vergleiche die gespeicherte Referenz mit dem Auftrag bei IBKR.",
                    r#"<a class="aktion" href="/aufgaben/erstfreigabe">Auftragsreferenz ansehen</a>"#.into()));
            }
            aufgaben.extend(kontoaufgabe(d, status.konto));
            let budget = crate::hello::budgetanzeige(d);
            if let Err(grund) = budget {
                hinweise.push(grund);
            }
            if let Ok(budget) = budget {
                if !budget.externer_schluessel || status.freigabe == Freigabe::Schluessel {
                    let link = if budget.schluessel_vorhanden {
                        r#"<a href="/echt/ki-budget#ki-budget-schluessel-titel">Freigabeschlüssel verwalten</a>"#
                    } else {
                        r#"<a href="/echt/ki-budget#ki-budget">Sicherheitsschlüssel einrichten</a>"#
                    };
                    aufgaben.push(Aufgabe::neu(
                        "echt-schluessel",
                        "Freigabeschlüssel einrichten",
                        "Echtgeld",
                        "Wähle für die persönliche Erstfreigabe einen externen FIDO2-Sicherheitsschlüssel.",
                        link.into(),
                    ));
                }
                aufgaben.push(budgetaufgabe(budget.paket, budget.bestaetigt));
            }
            aufgaben.push(
                Aufgabe::neu(
                    "echt-jahresrahmen",
                    "Echtgeld-Jahresrahmen ansehen",
                    "Echtgeld",
                    "",
                    "<a href=\"/echt/jahresrahmen\">Jahresrahmen öffnen</a>".into(),
                )
                .als(StandDerAufgabe::Jederzeit),
            );
        }
        Err(_) => hinweise.push("Echtgeld · Prüfe die Zuordnung des Echtkontos."),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Anbieterstand {
    staende: [depot_lage::SchluesselStand; crate::schluessel::ALLE.len()],
    protokollfehler: bool,
}

impl Anbieterstand {
    fn lesen(d: &Dienst, u: &dyn crate::Umwelt) -> Self {
        let (protokoll, fehler) = crate::anbieterprotokoll(&d.wurzel.join("daten"));
        Self {
            staende: crate::schluessel::ALLE
                .map(|wer| crate::schluessel_stand(u.schluessel(wer), &protokoll, wer.protokoll())),
            protokollfehler: fehler != 0,
        }
    }
}

fn einrichtung(
    d: &Dienst,
    schluessel: Anbieterstand,
    aufgaben: &mut Vec<Aufgabe>,
    hinweise: &mut Vec<&'static str>,
) -> Option<Anbieterstand> {
    use crate::werkbank::Art;
    use depot_lage::SchluesselStand;
    let daten = d.wurzel.join("daten");
    let journal = Journal::eingerichtet(&daten.join("journal.txt"));
    if journal.is_err() {
        hinweise.push("Papiergeld · Prüfe das lokale Papierjournal und den zugehörigen Vermerk.");
    }
    if schluessel.protokollfehler {
        hinweise.push("Anbieterprotokoll · Prüfe die Einträge in anbieter.txt.");
    }
    let ohne_andere_hinweise = hinweise.is_empty();
    for (wer, stand) in crate::schluessel::ALLE.into_iter().zip(schluessel.staende) {
        if stand == SchluesselStand::Unbekannt {
            hinweise.push(match wer {
                crate::schluessel::Wer::Kursquelle => {
                    "Alpha Vantage · Prüfe den Schlüsselstatus in der Einrichtung."
                }
                crate::schluessel::Wer::KursquelleUs => {
                    "Tiingo · Prüfe den Schlüsselstatus in der Einrichtung."
                }
                crate::schluessel::Wer::Berater(depot_kern::BeraterId::Maus) => {
                    "Maus · Prüfe den Schlüsselstatus in der Einrichtung."
                }
                crate::schluessel::Wer::Berater(depot_kern::BeraterId::Dachs) => {
                    "Dachs · Prüfe den Schlüsselstatus in der Einrichtung."
                }
                crate::schluessel::Wer::Gemini => {
                    "Gemini · Prüfe den Schlüsselstatus in der Einrichtung."
                }
            });
        }
        if matches!(
            stand,
            SchluesselStand::Fehlt | SchluesselStand::Abgelehnt(_)
        ) {
            let mut formular = String::new();
            seiten::schluessel_formular(&mut formular, &d.token, wer, true);
            aufgaben.push(Aufgabe::neu(
                wer.kurz(),
                format!("{} · Schlüssel hinterlegen", wer.name()),
                "Gemeinsam",
                "",
                formular,
            ));
        }
    }
    let z = d.sperre();
    if matches!(journal, Ok(false)) && z.auftrag_stand(Art::Einrichten).is_none() {
        aufgaben.push(Aufgabe::neu(
            "journal",
            "Papierjournal einrichten",
            "Papiergeld",
            "Lege das Journal für den Papierhandel an.",
            seiten::auftrag_knopf(&d.token, &z, Art::Einrichten, "Journal einrichten", false),
        ));
    }
    if matches!(journal, Ok(true))
        && crate::ibkr_papier::gespeichert(d)
        && !z.zeitplan.an
        && z.einschalten_erlaubt().is_ok()
    {
        aufgaben.push(Aufgabe::neu("zeitplan", "Zeitplan einschalten", "Papiergeld",
            "DepotSchlopf verwendet die gespeicherten Uhrzeiten.",
            format!("<form method=\"post\" action=\"/zeitplan\"><input type=\"hidden\" name=\"t\" value=\"{}\"><input type=\"hidden\" name=\"ziel\" value=\"aufgaben\">\
                <button name=\"aktion\" value=\"an\">Zeitplan einschalten</button></form>", maskiere(&d.token))));
    }
    let sperre = crate::update_sperre(d, &z);
    let freigabe = d.update_freigabe(&z);
    if sperre.is_none()
        && z.frei_oder_updatesuche(freigabe)
        && freigabe != crate::update_angebot::Freigabe::Wartet
        && !(matches!(
            z.updateautomatik,
            crate::update_angebot::Automatik::Bereit
                | crate::update_angebot::Automatik::HandelsauftragOffen
        ) && freigabe == crate::update_angebot::Freigabe::Erteilt)
        && let Some(angebot) = z.update_angebot().filter(|a| a.passt(d.version.as_deref()))
    {
        let mut formular = String::new();
        seiten::zeige_update_angebot(&mut formular, &d.token, &z, angebot, freigabe);
        aufgaben.push(Aufgabe::neu(
            UPDATE,
            "Neue Version prüfen",
            "Gemeinsam",
            "",
            formular,
        ));
    }
    (ohne_andere_hinweise && !hinweise.is_empty()).then_some(schluessel)
}

fn sammeln(
    d: &Dienst,
    schluessel: Anbieterstand,
    jetzt: Zeitpunkt,
    echtstand: &crate::echtstand::Stand,
) -> Aufgabenstand {
    let mut aufgaben = Vec::new();
    if let Some(link) = crate::lokale_ki::hinweis(d) {
        aufgaben.push(Aufgabe::neu(
            "qwen4-hinweis",
            "Qwen 4",
            "Lokale Analysen",
            "",
            link,
        ));
    }
    aufgaben.push(
        Aufgabe::neu(
            "lokale-ki-schalter",
            "Lokale KI",
            "Papiergeld",
            "",
            crate::lokale_ki::aufgabenschalter(d),
        )
        .als(StandDerAufgabe::Jederzeit),
    );
    let daten = d.wurzel.join("daten");
    if let Some(warnung) = d.sperre().restwarnung() {
        aufgaben.push(Aufgabe::neu(
            "restschutz",
            warnung,
            "Echtgeld",
            "Keine Order erneut senden. Journal und Brokerstand abgleichen.",
            String::new(),
        ));
    }
    let verwechselt = depot_journal::bereichshalt::ist_kontoverwechslung(&daten);
    let mut hinweise = Vec::new();
    if verwechselt.is_err() {
        hinweise.push("Not-Halt · Der Status einer möglichen Kontoverwechslung ist unklar. Prüfe beide Gateways.");
    }
    if verwechselt == Ok(true) {
        aufgaben.push(Aufgabe::neu("gateway-konten","In beiden IB Gateways das angemeldete Konto prüfen","Papiergeld und Echtgeld",
            "Die Zuordnung stimmt nicht. Neue Aufträge sind gesperrt. Prüfe beide Konten erneut und melde das falsche Konto im zugehörigen Gateway ab.",
            r#"<a href="/papier/einrichtung#ibkr-papier">Papier prüfen</a> · <a href="/echt/einrichtung#echt-gateway">Echt prüfen</a>"#.into()));
    }
    let ruhe = !d.sperre().update_wartet_auf_ruhe();
    if ruhe && !crate::desktopdialog::offen(d, "bereichshalt") {
        let angebot = depot_journal::bereichshalt::papier_angebot(&daten, jetzt);
        if angebot.is_err() {
            hinweise.push("Papiergeld · Prüfe den Halt und den Wiederanlauf.");
        }
        if let Ok(Some(angebot)) = angebot {
            aufgaben.push(Aufgabe::neu("papier-halt", format!("Halt prüfen · {}", angebot.grund()), "Papiergeld",
            "Prüfe zuerst den Grund. Lass den Halt bestehen, solange du unsicher bist. Nur du kannst den Wiederanlauf am Windows-Rechner bestätigen.",
            r#"<a href="/papier/#bereichshalt">Papier-Halt ansehen</a>"#.into()));
        }
    }
    // Bei einem Lesefehler alle übrigen Quellen trotzdem auswerten.
    papier(d, jetzt, &mut aufgaben, &mut hinweise);
    echt(d, &mut aufgaben, echtstand.status, &mut hinweise);
    let nur_schluessel = einrichtung(d, schluessel, &mut aufgaben, &mut hinweise);
    Aufgabenstand {
        nur_schluessel,
        liste: aufgaben,
        weg: echtstand.weg.clone(),
        rueckblick: None,
        hinweise,
    }
}

pub(super) fn get(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
    pfad: &str,
    abfrage: &str,
) -> Option<Vec<u8>> {
    let inhalt = match pfad {
        "/aufgaben/betriebsstand.txt" => {
            let text = crate::echtstand::betriebsstand::bericht(d, jetzt);
            return Some(crate::http::antwort(
                200,
                "text/plain; charset=utf-8",
                text.as_bytes(),
            ));
        }
        "/aufgaben/erstfreigabe" => return Some(erstfreigabe(d, jetzt)),
        "/aufgaben" => return Some(seite(d, u, jetzt, abfrage)),
        "/teil/aufgaben" => teil(d, u, jetzt),
        "/teil/aufgabenliste" => uebersicht(d, u, jetzt),
        "/teil/aufgabenzahl" => zaehler(d, u, jetzt),
        _ => return None,
    };
    Some(crate::http::antwort(200, crate::HTML, inhalt.as_bytes()))
}

// Den eigentlichen Freigabedialog immer frisch und außerhalb des Anzeigespeichers prüfen.
fn erstfreigabe(d: &Dienst, jetzt: Zeitpunkt) -> Vec<u8> {
    use depot_journal::bereich::{Bereich, Echt};
    let Ok(Some(bereich)) = Bereich::<Echt>::laden(&d.wurzel.join("daten")) else {
        return seiten::gemeinsamer_fehler(409, "Kein bestätigtes Echtkonto vorhanden.");
    };
    let mut text = String::from("<section><h2>Echtgeld-Erstfreigabe</h2>");
    text.push_str(&crate::hello::bedienung(d, &bereich, jetzt));
    text.push_str(&crate::hello::echt_uebersicht(d, bereich.konto(), jetzt));
    match depot_journal::echtversand::offene_absichten(&bereich) {
        Ok(offen) if offen.is_empty() => {
            text.push_str("<p>Keine ungeklärte Versandabsicht im Journal. Der Broker wurde nicht abgefragt.</p>");
        }
        Ok(offen) => {
            if crate::echtstand::lesen(d, jetzt).status.ungeklaert() {
                text.push_str("<p>Versand ungeklärt. Keinen Auftrag erneut aufgeben. Gleiche die Referenz mit IBKR ab.</p><ul>");
            } else {
                text.push_str("<p>Auftragsabgleich noch offen. Keinen Auftrag erneut aufgeben. Gleiche die Referenz mit IBKR ab.</p><ul>");
            }
            for (a, _) in offen {
                let _ = write!(
                    text,
                    "<li>Auftrag {} · <code>{}</code></li>",
                    a.nr(),
                    maskiere(a.referenz())
                );
            }
            text.push_str("</ul>");
        }
        Err(_) => text.push_str("<p>Versandstatus nicht lesbar. Keine Order erneut aufgeben.</p>"),
    }
    if let Ok(ziel) = crate::programmstand::abnahmeziel(&d.wurzel) {
        let _ = write!(
            text,
            "<details><summary>Prüfgegenstand</summary><dl><dt>Commit</dt><dd>{}</dd><dt>Programmliste (SHA-256)</dt><dd>{}</dd><dt>Festschreibung (SHA-256)</dt><dd>{}</dd></dl></details>",
            ziel.commit, ziel.build, ziel.festschreibung
        );
    } else {
        text.push_str("<p>Der aktive Programmstand ist noch nicht nachgewiesen.</p>");
    }
    text.push_str(r#"<a href="/aufgaben">Zurück zu den Aufgaben</a></section>"#);
    let html = seiten::gemeinsamer_rahmen(
        "/aufgaben",
        None,
        &text,
        d.version.as_deref(),
        &crate::update_leiste(d),
        ("", ""),
    );
    crate::http::antwort(200, crate::HTML, html.as_bytes())
}

pub(super) fn fuer_chronik(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
    bereich: &str,
) -> String {
    let mut html = String::new();
    let bild = stand(d, u, jetzt);
    if bild.unvollstaendig() {
        let (art, text) = lage(anzahl(&bild.liste), &bild.hinweise);
        let _ = write!(
            html,
            r#"<a class="bitte" data-aufgabenstatus="{art}" href="/aufgaben">{text}</a>"#
        );
    }
    for a in bild.liste.iter().filter(|a| {
        a.stand == StandDerAufgabe::Noetig
            && (a.bereich == "Gemeinsam" || a.bereich.contains(bereich))
    }) {
        let _ = write!(
            html,
            r#"<a class="bitte" href="/aufgaben#{}">Otter gefragt · {} · {}</a>"#,
            a.anker,
            a.bereich,
            maskiere(&a.titel)
        );
    }
    html
}

pub(super) fn gateway_aufgaben(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
) -> (bool, bool) {
    let aufgaben = stand(d, u, jetzt);
    let offen = |id| {
        aufgaben
            .liste
            .iter()
            .any(|a| a.stand == StandDerAufgabe::Noetig && a.anker == id)
    };
    (offen("gateway"), offen("echt-gateway"))
}

fn lage(n: usize, hinweise: &[&str]) -> (&'static str, String) {
    if !hinweise.is_empty() {
        if hinweistitel(hinweise) == LESEFEHLER {
            return ("fehler", "Aufgaben unvollständig · prüfen".into());
        }
        if n == 0 {
            return ("lesen", "Daten werden aktualisiert".into());
        }
        return ("frage", "Offene Aufgaben ansehen".into());
    }
    match n {
        0 => ("frei", "Für dich ist nichts offen".into()),
        1 => ("frage", "1 Aufgabe für dich".into()),
        _ => ("frage", format!("{n} Aufgaben für dich")),
    }
}

pub(super) fn lesen(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
) -> std::sync::Arc<Aufgabenstand> {
    stand(d, u, jetzt)
}

impl Aufgabenstand {
    pub(super) fn lagehinweis(&self) -> (&'static str, String) {
        lage(anzahl(&self.liste), &self.hinweise)
    }

    pub(super) fn lampe(&self, d: &Dienst, jetzt: Zeitpunkt) -> String {
        bedienplatte(
            &self.liste,
            &self.hinweise,
            &zentrale::lesen(
                d,
                jetzt,
                self.hinweise.is_empty() && anzahl(&self.liste) == 0,
            ),
            self.kennung(),
        )
    }
}

fn rang(anker: &str) -> u8 {
    match anker {
        "gateway-konten" | "echt-versand" => 0,
        "papier-halt" | "papier-geldbewegung" | "echt-kontoart" => 1,
        "gateway" | "echt-gateway" => 2,
        "journal" | "papierkonto" => 3,
        UPDATE => 5,
        _ => 4,
    }
}

fn faellige(liste: &[Aufgabe]) -> Vec<&Aufgabe> {
    let mut faellig: Vec<_> = liste
        .iter()
        .filter(|a| a.stand == StandDerAufgabe::Noetig)
        .collect();
    faellig.sort_by_key(|a| rang(a.anker));
    faellig
}

#[cfg(test)]
fn tafel(liste: &[Aufgabe], hinweise: &[&str]) -> String {
    bedienplatte(liste, hinweise, &zentrale::Anzeige::default(), 0)
}

fn bedienplatte(
    liste: &[Aufgabe],
    hinweise: &[&str],
    anzeige: &zentrale::Anzeige,
    bild: u64,
) -> String {
    let vollstaendig = hinweise.is_empty();
    let faellig = faellige(liste);
    let n = faellig.len();
    let (art, _) = lage(n, hinweise);
    let licht = if n > 0 {
        " an"
    } else if vollstaendig {
        ""
    } else {
        " unklar"
    };
    let mut html = format!(
        r#"<div class="otterlampe{licht}" data-faellig="{n}" data-aufgabenbild="{bild}" data-luecke="{}" data-aufgabenstatus="{art}" data-angebot="{}" data-taktlicht="{}" data-abschluss="{}" role="group" aria-label="Aufgaben und Vorgänge"><button type="button" class="otter-verlauf" aria-label="Meldungen und Verlauf öffnen" aria-haspopup="dialog"><span class="glas" aria-hidden="true"></span>Verlauf</button><div class="meldungen" aria-live="polite" aria-atomic="true">"#,
        !vollstaendig,
        maskiere(&anzeige.angebot),
        anzeige.takt,
        anzeige.abschluss
    );
    html.push_str(&anzeige.links);
    if !vollstaendig {
        let (signal, titel) = if art == "fehler" {
            ("fehler", "Otter")
        } else {
            ("hinweis", "Status")
        };
        let _ = write!(
            html,
            r#"<a id="tafel-alle" data-meldung="lesefehler" data-signal="{signal}" class="offen" href="/aufgaben"><b>{titel}</b><span>{}</span></a>"#,
            hinweistitel(hinweise)
        );
    } else if n == 0 && anzeige.anzahl == 0 {
        let _ = write!(
            html,
            r#"<a id="tafel-alle" href="/aufgaben"><b>Otter</b><span>{}</span></a>"#,
            maskiere(&anzeige.schritt)
        );
    }
    for (i, a) in faellig.iter().enumerate() {
        let ort = match a.anker {
            "gateway" if a.titel == "IB Gateway anmelden" => {
                "Im Papier-Gateway anmelden. Der Abgleich wartet.".into()
            }
            "echt-gateway" => "Im Echt-Gateway anmelden und das Konto abgleichen.".into(),
            _ => maskiere(&a.titel),
        };
        let nr = i.saturating_add(1);
        let _ = write!(
            html,
            r#"<a id="tafel-{}" href="/aufgaben#{}" data-meldung="{}"><b>Otter gefragt · {nr}/{n}</b><span>{} · {ort}</span><small>Anleitung öffnen ›</small></a>"#,
            a.anker, a.anker, a.anker, a.bereich
        );
    }
    html.push_str("</div>");
    let zahl = n.saturating_add(anzeige.anzahl);
    if zahl > 1 || (zahl == 1 && !vollstaendig) {
        html.push_str(r#"<div class="blaettern" hidden><button type="button" id="tafel-zurueck" aria-label="Vorige Aufgabe" data-richtung="-1">‹</button><button type="button" id="tafel-weiter" aria-label="Nächste Aufgabe" data-richtung="1">›</button></div>"#);
    }
    let _ = write!(
        html,
        r#"<ol class="otter-historie" hidden>{}</ol></div>"#,
        anzeige.verlauf
    );
    html
}

const LESEFEHLER: &str = "Einzelne Aufgaben nicht lesbar";

fn hinweistitel(hinweise: &[&str]) -> &'static str {
    if hinweise == [BELEGT] {
        "Papierjournal in Benutzung"
    } else if hinweise == [WECHSEL] {
        "Aufgaben werden aktualisiert"
    } else if !hinweise.is_empty()
        && hinweise
            .iter()
            .all(|h| matches!(*h, BELEGT | RAHMEN_BELEGT | crate::anzeige::BUDGET_BELEGT))
    {
        "Journal in Benutzung"
    } else {
        LESEFEHLER
    }
}

fn zeige_hinweise(html: &mut String, hinweise: &[&str]) {
    let titel = hinweistitel(hinweise);
    let _ = write!(
        html,
        r#"<div class="offen" role="status"><strong>{titel}</strong><ul>"#
    );
    for hinweis in hinweise {
        let _ = write!(html, "<li>{}</li>", maskiere(hinweis));
    }
    html.push_str("</ul></div>");
}

fn grund(a: &Aufgabe) -> &'static str {
    match a.anker {
        "gateway-konten" => "Die Kontozuordnung stimmt nicht. Neue Aufträge sind gesperrt.",
        "papier-halt" => "Der Papierhandel ist angehalten. Prüfe den Grund vor der Wiederaufnahme.",
        "papierkonto" => "Die Kontonummer fehlt für den Abgleich mit IBKR.",
        "papierfreigabe" => "Für den Papierhandel steht deine Freigabe aus.",
        "papier-jahresrahmen" => "Die Zahl der übrigen Orders oder das Gebührenbudget ist knapp.",
        "journal" => "Ohne Journal kann DepotSchlopf keine Papiergeschäfte festhalten.",
        "zeitplan" => "Die geplanten Papierläufe sind ausgeschaltet.",
        "echt-kontoart" => "DepotSchlopf konnte das Cash-Konto noch nicht bestätigen.",
        "echt-gateway" => "DepotSchlopf konnte die Kontoart noch nicht einlesen.",
        "gateway" if a.titel == "IB Gateway anmelden" => {
            "Der Papierabgleich wartet auf die Anmeldung."
        }
        UPDATE => "Eine neue Version steht zur Entscheidung bereit.",
        "echt-schluessel" => "Für die Erstfreigabe ist ein externer Sicherheitsschlüssel nötig.",
        "echtgeld-ki-budget" => "Das KI-Budget benötigt deine persönliche Freigabe.",
        _ if crate::schluessel::Wer::aus_kurz(a.anker).is_some() => {
            "Der Zugangsschlüssel fehlt oder wurde abgelehnt."
        }
        _ => a
            .anleitung
            .split_inclusive('.')
            .next()
            .unwrap_or(a.anleitung),
    }
}

pub(super) fn uebersicht(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    kurzliste(&stand(d, u, jetzt), usize::MAX)
}

pub(super) fn startseite(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    kurzliste(&stand(d, u, jetzt), 3)
}

fn rueckblick(html: &mut String, vorher: Option<&str>) {
    if let Some(text) = vorher {
        let _ = write!(
            html,
            r#"<div class="aufgabenalt">Stand wird geprüft · {}</div>"#,
            maskiere(text)
        );
    }
}

fn kurzliste(stand: &Aufgabenstand, grenze: usize) -> String {
    let aufgaben = faellige(&stand.liste);
    let mut html = String::from(r#"<h3><a id="aufgaben-alle" href="/aufgaben">Deine Aufgaben</a>"#);
    if stand.hinweise.is_empty() || !aufgaben.is_empty() {
        let _ = write!(html, " ({})", aufgaben.len());
    }
    html.push_str("</h3>");
    let _ = write!(
        html,
        r#"<div class="aufgabenbefund" data-aufgabenbild="{}" role="status" tabindex="0" aria-label="Stand der Aufgaben">"#,
        stand.kennung()
    );
    if !stand.hinweise.is_empty() {
        rueckblick(&mut html, stand.rueckblick.as_deref());
        zeige_hinweise(&mut html, &stand.hinweise);
    } else if aufgaben.is_empty() {
        html.push_str(r#"<p class="erledigt">Alles erledigt</p>"#);
    } else {
        html.push_str("Die nächsten Schritte findest du unten.");
    }
    html.push_str("</div>");
    for a in aufgaben.iter().take(grenze) {
        let titel = maskiere(&a.titel);
        let _ = write!(
            html,
            r#"<div class="aufgabenschritt"><div><strong>{} · {titel}</strong><p>{}</p></div><a class="aktion" id="schritt-{}" href="/aufgaben#{}" aria-label="Öffnen · {} · {titel}">Öffnen ›</a></div>"#,
            a.bereich,
            maskiere(grund(a)),
            a.anker,
            a.anker,
            a.bereich
        );
    }
    if aufgaben.len() > grenze {
        html.push_str(r#"<a id="weitere-aufgaben" href="/aufgaben">Alle Aufgaben ansehen ›</a>"#);
    }
    html
}

fn zaehler(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    let bild = stand(d, u, jetzt);
    if bild.unvollstaendig() {
        return " · Stand offen".into();
    }
    match anzahl(&bild.liste) {
        0 => String::new(),
        n => format!(" · {n}"),
    }
}

// Nur gemeinsam mit dem datierten Beleg ändern. Hundertstel Basispunkte sind
// ein exakter Quotient, keine vorab gerundete Bildschirmzahl.
fn etf_zeile(vorteil: Option<(i64, i64)>) -> String {
    let ergebnis = match vorteil {
        Some((zaehler, nenner)) if nenner > 0 => {
            let urteil = if i128::from(zaehler) >= i128::from(nenner).saturating_mul(800) {
                "Wechselvorschlag prüfen · gesonderte Freigabe nötig"
            } else {
                "EUNL bleibt"
            };
            format!("{urteil} · Nettovorteil {zaehler}/{nenner} Hundertstel Basispunkte p. a.")
        }
        _ => "ETF-Vergleich offen · Nettovorteil noch unbelegt".to_owned(),
    };
    format!(
        r#"<p class="leise">Echtgeld · {ergebnis} · <a href="https://github.com/Funcry241/DepotSchlopf/blob/main/docs/etf-beleg.md" rel="noreferrer">Beleg zum ETF-Vergleich</a></p>"#
    )
}
#[test]
fn etf_schwelle_vor_rundung() {
    assert!(etf_zeile(None).contains("offen"));
    assert!(etf_zeile(Some((79999, 100))).contains("EUNL bleibt"));
    assert!(etf_zeile(Some((800, 1))).contains("Wechselvorschlag"));
    assert!(etf_zeile(Some((800, 0))).contains("offen"));
}
fn seite(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt, abfrage: &str) -> Vec<u8> {
    let analyse = crate::analyse::formular(d, crate::heute(jetzt));
    let etf = etf_zeile(None);
    let hinweis = if analyse.is_empty() {
        "Für die ZIP-Analyse fehlt das Tagesdatum."
    } else {
        "ZIP · Analyse des Papierhandels. Beide Dateien bleiben bei dir."
    };
    let export = format!(
        r#"{etf}<section id="exporte"><h2>Exporte für Maus und Dachs</h2>
    <div class="exportwahl"><a class="aktion" href="/aufgaben/betriebsstand.txt" download="DepotSchlopf-Betriebsstand.txt">Betriebsstand exportieren</a>{analyse}</div>
    <small>TXT · Stand, Abgleiche und lokale KI ohne Kontonummern. {hinweis}</small></section>"#
    );
    let html = seiten::gemeinsamer_rahmen(
        "/aufgaben",
        seiten::meldung(abfrage),
        &format!(
            "<div data-teil=\"/teil/aufgaben\">{}</div>{export}",
            teil(d, u, jetzt)
        ),
        d.version.as_deref(),
        &crate::update_leiste(d),
        ("", ""),
    );
    crate::http::antwort(200, crate::HTML, html.as_bytes())
}

fn teil(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    let stand = stand(d, u, jetzt);
    let karten = aufgabenkarten(
        &stand.liste,
        &stand.hinweise,
        &stand.weg,
        stand.rueckblick.as_deref(),
    );
    format!(
        r#"{}<div data-aufgabenbild="{}">{karten}</div>"#,
        seiten::marke(&d.start),
        stand.kennung()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nullbudget_bleibt_unter_jederzeit_und_zaehlt_nicht_als_aufgabe() -> Result<(), String> {
        use depot_journal::ki_einstellungen::KiBudgetAufteilung;
        let null = KiBudgetPaket::default();
        let anteil = KiBudgetAufteilung::neu(Cent::NULL, Cent(1)).ok_or("Testbudget")?;
        let dachs = KiBudgetPaket {
            dachs: anteil,
            ..null
        };
        let maus = KiBudgetPaket {
            maus: anteil,
            ..null
        };
        for (paket, bestaetigt, noetig) in [
            (null, false, false),
            (null, true, false),
            (dachs, false, true),
            (maus, false, true),
            (maus, true, false),
        ] {
            let stand = Aufgabenstand {
                liste: vec![budgetaufgabe(paket, bestaetigt)],
                hinweise: Vec::new(),
                weg: String::new(),
                nur_schluessel: None,
                rueckblick: None,
            };
            let ziel = "href=\"/aufgaben#echtgeld-ki-budget\"";
            let lampe = tafel(&stand.liste, &[]);
            let html = karten(&stand.liste, &[], "");
            assert_eq!(anzahl(&stand.liste), usize::from(noetig));
            assert_eq!(lampe.contains(ziel), noetig);
            assert_eq!(kurzliste(&stand, usize::MAX).contains(ziel), noetig);
            assert_eq!(html.contains("id=\"aufgaben-jederzeit\""), !noetig);
            assert_eq!(html.contains("KI-Budget (optional)"), paket == null);
            assert_eq!(html.matches("id=\"echtgeld-ki-budget\"").count(), 1);
            assert!(html.contains("href=\"/echt/ki-budget#ki-budget\""));
        }
        Ok(())
    }

    #[test]
    fn nur_eine_faellige_freigabe_ruft_den_otter() {
        use crate::echtstand::Freigabe::*;
        for (freigabe, n) in [(Wartet, 0), (Schluessel, 0), (Faellig, 1), (Gueltig, 0)] {
            let stand = Aufgabenstand {
                liste: vec![erstaufgabe(freigabe)],
                hinweise: Vec::new(),
                weg: String::new(),
                nur_schluessel: None,
                rueckblick: None,
            };
            let lampe = tafel(&stand.liste, &[]);
            let kurz = kurzliste(&stand, usize::MAX);
            let ziel = "href=\"/aufgaben#echt-erstfreigabe\"";
            assert_eq!(anzahl(&stand.liste), n);
            assert!(lampe.contains(&format!("data-faellig=\"{n}\"")));
            assert_eq!(lampe.matches(ziel).count(), n);
            assert_eq!(kurz.matches(ziel).count(), n);
            assert_eq!(
                lampe.contains("Echtgeld · Persönliche Freigabe mit YubiKey"),
                n == 1
            );
            let karte = karten(&stand.liste, &[], "");
            assert_eq!(karte.matches("id=\"echt-erstfreigabe\"").count(), 1);
            assert!(karte.contains("/aufgaben/erstfreigabe\""));
            assert_eq!(
                karte.contains("http://localhost:47410/aufgaben/erstfreigabe"),
                n == 1
            );
            assert!(!karte.contains("<form"));
        }
    }

    #[test]
    fn tafel_priorisiert_nur_faellige_aufgaben() {
        let a = |id| Aufgabe::neu(id, "Prüfen & klären", "Echtgeld", "", String::new());
        let html = tafel(
            &[
                a("zeitplan"),
                a("gateway-konten"),
                a("app").als(StandDerAufgabe::Erledigt),
                a("budget").als(StandDerAufgabe::Jederzeit),
            ],
            &[],
        );
        assert!(html.contains("Otter gefragt · 1/2"));
        assert!(html.contains("Echtgeld · Prüfen &amp; klären"));
        assert!(html.find("#gateway-konten") < html.find("#zeitplan"));
        assert_eq!(html.matches("data-meldung=").count(), 2);
        assert!(!tafel(&[a("gateway")], &[]).contains("tafel-weiter"));
        assert!(!tafel(&[], &[]).contains("otterlampe an"));
    }

    #[test]
    fn startseite_begrenzt_nur_die_anzeige_und_verschweigt_keinen_lesefehler() {
        let a = |id| Aufgabe::neu(id, "Prüfen", "Papier", "", String::new());
        let mut stand = Aufgabenstand {
            liste: vec![
                a("zeitplan"),
                a("gateway"),
                a("papierkonto"),
                a("echt-versand"),
                a("app").als(StandDerAufgabe::Erledigt),
                a("budget").als(StandDerAufgabe::Jederzeit),
            ],
            hinweise: Vec::new(),
            weg: String::new(),
            nur_schluessel: None,
            rueckblick: None,
        };
        let kurz = kurzliste(&stand, 3);
        assert!(kurz.contains("Deine Aufgaben</a> (4)") && kurz.contains("Alle Aufgaben ansehen"));
        assert_eq!(kurz.matches("class=\"aufgabenschritt\"").count(), 3);
        assert!(kurz.contains("#echt-versand") && !kurz.contains("#zeitplan"));
        assert!(kurzliste(&stand, usize::MAX).contains("#zeitplan"));
        stand.liste.clear();
        assert!(kurzliste(&stand, 3).contains("Alles erledigt"));
        stand.hinweise.push("Anbieterprotokoll");
        let fehler = kurzliste(&stand, 3);
        assert!(!fehler.contains("Alles erledigt") && fehler.contains(LESEFEHLER));
    }

    #[test]
    fn profilwechsel_nur_bei_lesepause_mit_bestaetigung() -> Result<(), String> {
        use depot_journal::bereich::{Bereich, Echt};
        use depot_kern::{Cent, Topf, TopfId};
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let b = Bereich::<Echt>::einrichten(&wurzel.join("daten"), "U61723")
            .map_err(|e| e.to_string())?;
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        b.belege_gatewaykontoart(jetzt, Some("CASH"))
            .map_err(|e| e.to_string())?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let pfad = b.daten().join("journal.txt");
        let topf = Topf::neu(TopfId::A, Cent(100_000)).map_err(|e| format!("{e:?}"))?;
        let start = format!(
            "echt-start-v1;{};0",
            depot_kern::abdruck::sha256_hex(b.konto().as_bytes())
        );
        let tag = jetzt.frankfurt_tag().ok_or("Tag")?;
        Journal::einrichten(&pfad)
            .and_then(|()| Journal::oeffnen(&pfad))
            .and_then(|mut j| {
                j.setze_topf(&topf)?;
                j.beobachte(tag, &start)
            })
            .map_err(|e| format!("{e:?}"))?;
        b.setze_leseautomatik(true).map_err(|e| e.to_string())?;
        assert!(
            !wechselaufgabe(&d, &b)
                .ok_or("Hinweis")?
                .aktion
                .contains("<form")
        );
        b.setze_leseautomatik(false).map_err(|e| e.to_string())?;
        let aktion = wechselaufgabe(&d, &b).ok_or("Aufgabe")?.aktion;
        assert!(aktion.contains("/echt/profilwechsel") && aktion.contains("required"));
        assert!(aktion.contains(&b.wechselstand().ok_or("Stand")?));
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn aufgaben_mit_exklusivem_schreiber_und_geprueftem_stand() -> Result<(), String> {
        use depot_journal::bereich::{Bereich, Echt};
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        std::fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        Bereich::<Echt>::einrichten(&daten, "U61723").map_err(|e| e.to_string())?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let lesen = || {
            let mut hinweise = Vec::new();
            let mut liste = Vec::new();
            echt(
                &d,
                &mut liste,
                crate::echtstand::lesen(&d, jetzt).status,
                &mut hinweise,
            );
            (hinweise, liste.iter().map(|a| a.anker).collect::<Vec<_>>())
        };
        let vorher = lesen();
        assert!(vorher.0.is_empty(), "{:?}", vorher.0);
        let schreiber = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        assert!(matches!(
            Journal::pruefe_lesend(&pfad, |_| ()),
            Err(JournalFehler::Belegt)
        ));
        let waehrend = lesen();
        drop(schreiber);
        let nachher = lesen();
        std::fs::write(&pfad, b"unbestaetigt").map_err(|e| e.to_string())?;
        let defekt = lesen();
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())?;
        assert_eq!(waehrend, vorher);
        assert_eq!(nachher, vorher);
        assert!(defekt.0.iter().any(|h| h.contains("KI-Budget")));
        Ok(())
    }

    #[test]
    fn jahresrahmen_bei_belegtem_gemeinsamen_journal() -> Result<(), String> {
        let wurzel = std::env::temp_dir().join(crate::neues_token());
        let daten = wurzel.join("daten");
        std::fs::create_dir_all(&daten).map_err(|e| e.to_string())?;
        let pfad = daten.join("journal.txt");
        let jetzt = Zeitpunkt::lies("2026-12-21T11:20:00Z").ok_or("Zeit")?;
        Journal::einrichten(&pfad).map_err(|e| format!("{e:?}"))?;
        let d = Dienst::neu(
            wurzel.clone(),
            "test".into(),
            Box::new(|_, _| std::process::Command::new("unbenutzt")),
            crate::lagerechner(std::sync::Arc::new(crate::System)),
        );
        let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        let kalt = papierrahmen_faellig(&d, jetzt, "DU123");
        if cfg!(windows) {
            assert_eq!(
                kalt,
                Err(
                    "Papiergeld · Das gemeinsame Journal ist gerade belegt. Der Jahresrahmen wird beim nächsten Abruf geprüft."
                )
            );
        } else {
            assert_eq!(kalt, Ok(false));
        }
        drop(sperre);
        assert_eq!(papierrahmen_faellig(&d, jetzt, "DU123"), Ok(false));
        let sperre = Journal::oeffnen(&pfad).map_err(|e| format!("{e:?}"))?;
        {
            let cache = d.depot_lesecache.lock().map_err(|e| e.to_string())?;
            assert!(cache.anzeige_bei_sperre(&pfad, u64::MAX).is_ok());
            assert!(cache.anzeige_bei_sperre(&pfad, 0).is_err());
            assert!(
                cache
                    .anzeige_bei_sperre(&daten.join("fremd"), u64::MAX)
                    .is_err()
            );
        }
        assert_eq!(papierrahmen_faellig(&d, jetzt, "DU123"), Ok(false));
        assert!(papierrahmen_faellig(&d, jetzt, "falsch").is_err());
        drop(sperre);
        std::fs::write(&pfad, b"unbestaetigt").map_err(|e| e.to_string())?;
        {
            let cache = d.depot_lesecache.lock().map_err(|e| e.to_string())?;
            assert!(cache.anzeige_bei_sperre(&pfad, u64::MAX).is_err());
        }
        assert!(papierrahmen_faellig(&d, jetzt, "DU123").is_err());
        drop(d);
        std::fs::remove_dir_all(wurzel).map_err(|e| e.to_string())
    }

    #[test]
    fn belegtes_journal_und_mehrere_quellen_bleiben_unterscheidbar() {
        let belegt = rahmen_fehler(&JournalFehler::Belegt);
        let karte = karten(&[], &[belegt], "");
        assert!(karte.contains("Papierjournal in Benutzung"));
        assert!(tafel(&[], &[belegt]).contains("Papierjournal in Benutzung"));
        assert!(!karte.contains(LESEFEHLER) && !karte.contains("Du musst gerade nichts tun."));
        let budget = crate::anzeige::BUDGET_BELEGT;
        assert_eq!(
            hinweistitel(&[RAHMEN_BELEGT, budget]),
            "Journal in Benutzung"
        );
        assert_eq!(hinweistitel(&[budget, "Defekt"]), LESEFEHLER);
        assert_eq!(hinweistitel(&[WECHSEL]), "Aufgaben werden aktualisiert");
        let fehler = rahmen_fehler(&JournalFehler::Halt("intern".into()));
        let seite = karten(&[], &[fehler, "Anbieterprotokoll"], "");
        assert!(seite.contains("IBKR-Papierjournal") && seite.contains("Anbieterprotokoll"));
        assert!(!seite.contains("intern"));
    }

    #[test]
    fn lagen_trennen_lesepause_aufgabe_und_fehler() {
        for (n, hinweise, art) in [
            (0, vec![], "frei"),
            (1, vec![], "frage"),
            (0, vec![BELEGT], "lesen"),
            (0, vec![WECHSEL], "lesen"),
            (1, vec![RAHMEN_BELEGT], "frage"),
            (0, vec![BELEGT, "Defekt"], "fehler"),
            (2, vec!["Defekt"], "fehler"),
        ] {
            let (zustand, text) = lage(n, &hinweise);
            assert_eq!(zustand, art);
            assert_eq!(text.contains("nichts offen"), art == "frei");
            assert_eq!(text.contains("prüfen"), art == "fehler");
        }
        assert!(tafel(&[], &[BELEGT]).contains("data-aufgabenstatus=\"lesen\""));
        assert!(tafel(&[], &["Defekt"]).contains("data-signal=\"fehler\""));
    }

    #[test]
    fn nur_faellige_aufgaben_zaehlen() {
        let aufgaben = [Aufgabe::neu(
            "probe",
            "Bestätigte Aufgabe",
            "Gemeinsam",
            "Erledigt.",
            String::new(),
        )
        .als(StandDerAufgabe::Erledigt)];
        let html = karten(&aufgaben, &[], "");
        assert!(html.contains("Du musst gerade nichts tun."));
        assert!(html.contains("id=\"probe\"><summary>"));
    }
}
