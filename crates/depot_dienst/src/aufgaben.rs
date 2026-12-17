//! Aufgaben, die der Eigentümer am Rechner oder auf dem Handy erledigt.

use std::{fmt::Write as _, path::Path};

use depot_journal::{Journal, JournalFehler, Stand};
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::ib_gateway_start::{self, Anmeldung};
use crate::seiten;
use crate::werkbank::Dienst;

const APP_BELEG: &str = "Otter hat die Installation der ntfy-App bestätigt.";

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
        Ok(()) => crate::http::umleitung("/aufgaben#ntfy-app"),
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

pub(crate) struct Aufgabe {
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

fn anzahl(aufgaben: &[Aufgabe]) -> usize {
    aufgaben
        .iter()
        .filter(|a| a.stand == StandDerAufgabe::Noetig)
        .count()
}

fn karten(aufgaben: &[Aufgabe]) -> String {
    use StandDerAufgabe::{Erledigt, Jederzeit, Noetig};
    let mut html = String::from(
        "<section><p><a href=\"/einrichtung\">Zurück zur Einrichtung</a></p><h2>Deine Aufgaben</h2>",
    );
    if anzahl(aufgaben) == 0 {
        html.push_str("<p>Du musst gerade nichts tun.</p>");
    }
    html.push_str(r#"<div class="aufgabengruppe">"#);
    for stand in [Noetig, Erledigt] {
        for a in aufgaben.iter().filter(|a| a.stand == stand) {
            a.zeigen(&mut html);
        }
    }
    html.push_str("</div>");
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

fn app(d: &Dienst) -> Option<Aufgabe> {
    let ort = d.wurzel.join("daten/aufgaben-journal.txt");
    let installiert = app_beleg(&ort).ok()?;
    let (info, aktion, stand) = if installiert {
        ("Installiert.", String::new(), StandDerAufgabe::Erledigt)
    } else {
        (
            "Installiere die ntfy-App und erlaube Mitteilungen.",
            format!(
                "<form method=\"post\" action=\"/aufgaben/ntfy-app\"><input type=\"hidden\" name=\"t\" value=\"{}\"><button>App ist installiert</button></form>",
                maskiere(&d.token)
            ),
            StandDerAufgabe::Noetig,
        )
    };
    Some(
        Aufgabe::neu(
            "ntfy-app",
            "ntfy-App installieren",
            "Gemeinsam",
            info,
            aktion,
        )
        .als(stand),
    )
}

fn papier(d: &Dienst, jetzt: Zeitpunkt, aufgaben: &mut Vec<Aufgabe>) {
    match ib_gateway_start::anmeldung(d, jetzt) {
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
        Anmeldung::Offen if crate::ib_gateway_start::alter_fehler(d) => {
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
    if !crate::ibkr_papier::gespeichert(d) {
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
    if let Some(angebot) = depot_lage::papier_freigabe_angebot(&d.wurzel)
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
    if crate::ibkr_papier::gespeichert(d) {
        let stand = rahmen_stand(papierrahmen_faellig(d, jetzt));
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

fn papierrahmen_faellig(d: &Dienst, jetzt: Zeitpunkt) -> bool {
    use depot_journal::jahresrahmen::papierrahmen_laden;
    let daten = d.wurzel.join("daten");
    let Some((konto, tag)) = crate::ibkr_papier::konto(d).zip(jetzt.frankfurt_tag()) else {
        return false;
    };
    let Ok(rahmen) = papierrahmen_laden(&daten, &konto, tag) else {
        return false;
    };
    let pfad = daten.join("ibkr-papier").join(konto).join("journal.txt");
    Journal::pruefe_lesend(&pfad, |s| {
        let Some(rest) = s.langfrist_orders_rest_mit_rahmen(tag, rahmen) else {
            return false;
        };
        let gebuehren = s.handelsbudget_rest_mit_rahmen(depot_kern::TopfId::A, tag, rahmen);
        rest.saturating_mul(5) <= rahmen.orders
            || gebuehren.saturating_mul(5) <= i128::from(rahmen.gebuehren.0)
    })
    .unwrap_or(false)
}

fn echt(d: &Dienst, aufgaben: &mut Vec<Aufgabe>) {
    use depot_journal::bereich::{Bereich, Echt, KONTOART_FEHLT};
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
        Ok(Some(bereich)) => {
            aufgaben.push(Aufgabe::neu("echt-erstfreigabe","Echtgeld-Erstfreigabe prüfen","Echtgeld",
                "Prüfe die Nachweise und deine persönliche Freigabe für den automatischen Handel mit EUNL.",
                r#"<a href="/aufgaben/erstfreigabe">Programmstand und offene Aufträge prüfen</a>"#.into()
            ).als(StandDerAufgabe::Jederzeit));
            if bereich
                .letzte_gatewaykontoart()
                .is_ok_and(|b| b.is_some_and(|x| x.rohwert.is_some() && !x.ist_cash()))
            {
                aufgaben.push(Aufgabe::neu("echt-kontoart","Im IBKR Client Portal die Kontoart prüfen","Echtgeld",
                    "Echtgeld bleibt gesperrt. DepotSchlopf konnte das Cash-Konto nicht bestätigen. Prüfe im IBKR Client Portal die Kontoart. Ist dort ein Cash-Konto hinterlegt, lies die Kontoart erneut ein.",
                    r#"<a href="/echt/einrichtung#echt-gateway">Kontoart erneut prüfen</a>"#.into()));
            } else if bereich.kontoart_ungelesen() == Ok(true) {
                aufgaben.push(Aufgabe::neu(
                    "echt-gateway",
                    "Echt-Gateway anmelden",
                    "Echtgeld",
                    KONTOART_FEHLT,
                    "<a href=\"/echt/einrichtung#echt-gateway\">Kontoprüfung öffnen</a>".into(),
                ));
            }
            if let Some((schluessel, beleg)) = crate::hello::budgetstatus(d) {
                let (titel, info, stand) = if !schluessel {
                    (
                        "Freigabeschlüssel einrichten",
                        "Registriere deinen persönlichen Sicherheitsschlüssel.",
                        StandDerAufgabe::Noetig,
                    )
                } else if !beleg {
                    (
                        "Erstes Echtgeld-KI-Budget bestätigen",
                        "Lege die Aufteilung fest und bestätige sie mit deinem Sicherheitsschlüssel.",
                        StandDerAufgabe::Noetig,
                    )
                } else {
                    ("KI-Budget ändern", "", StandDerAufgabe::Jederzeit)
                };
                aufgaben.push(Aufgabe::neu("echtgeld-ki-budget", titel, "Echtgeld", info,
                    "<a href=\"/echt/ki-budget#ki-budget\">KI-Budget und Freigabeschlüssel öffnen</a>".into()).als(stand));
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
        Err(_) => {}
    }
}

fn einrichtung(d: &Dienst, u: &dyn crate::Umwelt, aufgaben: &mut Vec<Aufgabe>) {
    use crate::werkbank::Art;
    use depot_lage::SchluesselStand;
    let daten = d.wurzel.join("daten");
    let journal_fehlt = matches!(Journal::eingerichtet(&daten.join("journal.txt")), Ok(false));
    let (protokoll, _) = crate::anbieterprotokoll(&daten);
    for wer in crate::schluessel::ALLE {
        let stand = crate::schluessel_stand(u.schluessel(wer), &protokoll, wer.protokoll());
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
    if journal_fehlt && z.auftrag_stand(Art::Einrichten).is_none() {
        aufgaben.push(Aufgabe::neu(
            "journal",
            "Papierjournal einrichten",
            "Papiergeld",
            "Lege das Journal für den Papierhandel an.",
            seiten::auftrag_knopf(&d.token, &z, Art::Einrichten, "Journal einrichten", false),
        ));
    }
    if !journal_fehlt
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
        && z.auftrag_stand(Art::Update).is_none()
        && !z.update_wartet_auf_ruhe()
        && freigabe != crate::update_angebot::Freigabe::Wartet
        && let Some(angebot) = z.update_angebot().filter(|a| a.passt(d.version.as_deref()))
    {
        let mut formular = String::new();
        seiten::zeige_update_angebot(&mut formular, &d.token, &z, angebot, freigabe);
        aufgaben.push(Aufgabe::neu(
            "update-entscheidung",
            "Neue Version prüfen",
            "Gemeinsam",
            "",
            formular,
        ));
    }
}

fn sammeln(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> Vec<Aufgabe> {
    let mut aufgaben = Vec::new();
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
    if depot_journal::bereichshalt::ist_kontoverwechslung(&d.wurzel.join("daten")) == Ok(true) {
        aufgaben.push(Aufgabe::neu("gateway-konten","In beiden IB Gateways das angemeldete Konto prüfen","Papiergeld und Echtgeld",
            "Die Zuordnung stimmt nicht. Neue Aufträge sind gesperrt. Prüfe beide Konten erneut und melde das falsche Konto im zugehörigen Gateway ab.",
            r#"<a href="/papier/einrichtung#ibkr-papier">Papier prüfen</a> · <a href="/echt/einrichtung#echt-gateway">Echt prüfen</a>"#.into()));
    }
    let ruhe = !d.sperre().update_wartet_auf_ruhe();
    if ruhe
        && !crate::desktopdialog::offen(d, "bereichshalt")
        && let Ok(Some(angebot)) =
            depot_journal::bereichshalt::papier_angebot(&d.wurzel.join("daten"), jetzt)
    {
        aufgaben.push(Aufgabe::neu("papier-halt", format!("Halt prüfen · {}", angebot.grund()), "Papiergeld",
            "Prüfe zuerst den Grund. Lass den Halt bestehen, solange du unsicher bist. Nur du kannst den Wiederanlauf am Windows-Rechner bestätigen.",
            r#"<a href="/papier/#bereichshalt">Papier-Halt ansehen</a>"#.into()));
    }
    papier(d, jetzt, &mut aufgaben);
    echt(d, &mut aufgaben);
    einrichtung(d, u, &mut aufgaben);
    aufgaben.extend(app(d));
    aufgaben
}

pub(super) fn get(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
    pfad: &str,
    abfrage: &str,
) -> Option<Vec<u8>> {
    let inhalt = match pfad {
        "/aufgaben/erstfreigabe" => return Some(erstfreigabe(d, jetzt)),
        "/aufgaben" => return Some(seite(d, u, jetzt, abfrage)),
        "/teil/aufgaben" => teil(d, u, jetzt),
        "/teil/aufgabenzahl" => zaehler(d, u, jetzt),
        _ => return None,
    };
    Some(crate::http::antwort(200, crate::HTML, inhalt.as_bytes()))
}

// Erst auf ausdrücklichen Aufruf das Manifest hashen und das Journal lesen.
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
            text.push_str("<p>Versand ungeklärt. Keinen Auftrag erneut aufgeben. Gleiche die Referenz mit IBKR ab.</p><ul>");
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

fn stand(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> std::sync::Arc<Vec<Aufgabe>> {
    let berechnen = || std::sync::Arc::new(sammeln(d, u, jetzt));
    crate::anzeige::baustein(d, jetzt, |s| &mut s.aufgaben, true, berechnen)
        .unwrap_or_else(berechnen)
}

pub(super) fn fuer_chronik(
    d: &Dienst,
    u: &dyn crate::Umwelt,
    jetzt: Zeitpunkt,
    bereich: &str,
) -> String {
    let mut html = String::new();
    for a in stand(d, u, jetzt).iter().filter(|a| {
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
            .iter()
            .any(|a| a.stand == StandDerAufgabe::Noetig && a.anker == id)
    };
    (offen("gateway"), offen("echt-gateway"))
}

pub(super) fn lampe(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    let liste = stand(d, u, jetzt);
    tafel(&liste)
}

fn rang(anker: &str) -> u8 {
    match anker {
        "gateway-konten" => 0,
        "papier-halt" | "papier-geldbewegung" | "echt-kontoart" => 1,
        "gateway" | "echt-gateway" => 2,
        "journal" | "papierkonto" => 3,
        "update-entscheidung" => 5,
        _ => 4,
    }
}

fn tafel(liste: &[Aufgabe]) -> String {
    let mut faellig: Vec<_> = liste
        .iter()
        .filter(|a| a.stand == StandDerAufgabe::Noetig)
        .collect();
    faellig.sort_by_key(|a| rang(a.anker));
    let n = faellig.len();
    let licht = if n > 0 { " an" } else { "" };
    let mut html = format!(
        r#"<div class="otterlampe{licht}" data-faellig="{n}" role="group" aria-label="Aufgaben"><span class="glas" aria-hidden="true"></span><div class="meldungen" aria-live="polite" aria-atomic="true">"#
    );
    if n == 0 {
        html.push_str(
            r#"<a id="tafel-alle" href="/aufgaben"><b>Otter</b>Keine fällige Aufgabe</a>"#,
        );
    }
    for (i, a) in faellig.iter().enumerate() {
        let ort = match a.anker {
            "gateway" if a.titel == "IB Gateway anmelden" => {
                "Im Papier-Gateway anmelden. Der Abgleich wartet.".into()
            }
            "echt-gateway" => "Im Echt-Gateway anmelden und die Kontoart prüfen.".into(),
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
    if n > 1 {
        html.push_str(r#"<div class="blaettern" hidden><button type="button" id="tafel-zurueck" aria-label="Vorige Aufgabe" data-richtung="-1">‹</button><button type="button" id="tafel-weiter" aria-label="Nächste Aufgabe" data-richtung="1">›</button></div>"#);
    }
    html.push_str("</div>");
    html
}

fn zaehler(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    match anzahl(&stand(d, u, jetzt)) {
        0 => String::new(),
        n => format!(" · {n}"),
    }
}

fn seite(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt, abfrage: &str) -> Vec<u8> {
    let html = seiten::gemeinsamer_rahmen(
        "/aufgaben",
        seiten::meldung(abfrage),
        &format!(
            "<div data-teil=\"/teil/aufgaben\">{}</div>",
            teil(d, u, jetzt)
        ),
        d.version.as_deref(),
        &crate::update_leiste(d),
        ("", ""),
    );
    crate::http::antwort(200, crate::HTML, html.as_bytes())
}

fn teil(d: &Dienst, u: &dyn crate::Umwelt, jetzt: Zeitpunkt) -> String {
    karten(&stand(d, u, jetzt))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tafel_priorisiert_nur_faellige_aufgaben() {
        let a = |id| Aufgabe::neu(id, "Prüfen & klären", "Echtgeld", "", String::new());
        let html = tafel(&[
            a("zeitplan"),
            a("gateway-konten"),
            a("app").als(StandDerAufgabe::Erledigt),
            a("budget").als(StandDerAufgabe::Jederzeit),
        ]);
        assert!(html.contains("Otter gefragt · 1/2"));
        assert!(html.contains("Echtgeld · Prüfen &amp; klären"));
        assert!(html.find("#gateway-konten") < html.find("#zeitplan"));
        assert_eq!(html.matches("data-meldung=").count(), 2);
        assert!(!tafel(&[a("gateway")]).contains("tafel-weiter"));
        assert!(!tafel(&[]).contains("otterlampe an"));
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
        let html = karten(&aufgaben);
        assert!(html.contains("Du musst gerade nichts tun."));
        assert!(html.contains("id=\"probe\"><summary>"));
    }
}
