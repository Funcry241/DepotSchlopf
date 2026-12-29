//! Einrichtung und lesender Verbindungstest für das lokale IBKR Gateway.

pub(crate) mod historie;

use std::fmt::Write as _;
use std::path::PathBuf;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::ibkr_abruf;
use depot_journal::ibkr_kontobestaetigung;
use depot_journal::papierkauf::{Jahresrest, Kaufstatus, Sperrart};
use depot_kern::ibkr_papier::{KONTO_DATEI, kontonummer_gueltig, kursprobe_hinweis};
use depot_kern::{Cent, Zeitpunkt};
use depot_lage::html::maskiere;

use crate::http::{feld, formular, umleitung};
use crate::werkbank::{Anlass, Art, Dienst, Frueher, lies_falls_da};

const ABRUF_FEHLGESCHLAGEN: &str = "Der jüngste Papierabruf ist fehlgeschlagen.";
const ABRUFSTAND_UNLESBAR: &str = "Der gespeicherte Papierabrufstand ist unlesbar.";

fn letzter_erfolg(zeit: Zeitpunkt) -> String {
    format!(
        "Letzter erfolgreicher Papierabruf {}",
        depot_lage::zeit_text(zeit)
    )
}

fn datei(d: &Dienst) -> PathBuf {
    d.wurzel.join("daten").join(KONTO_DATEI)
}

pub(crate) fn konto(d: &Dienst) -> Option<String> {
    lies_falls_da(&datei(d))
        .ok()
        .flatten()
        .map(|wert| wert.trim().to_owned())
        .filter(|wert| kontonummer_gueltig(wert))
}

pub(crate) fn gespeichert(d: &Dienst) -> bool {
    konto(d).is_some()
}

pub(crate) fn einstiegslink(d: &Dienst) -> String {
    let mut s = crate::seiten::marke(&d.start);
    let text = match konto(d) {
        None => "IBKR-Papierkonto einrichten",
        Some(konto) => {
            let erfolgreich = ibkr_abruf::lesen(&d.wurzel, &konto)
                .ok()
                .flatten()
                .is_some_and(|stand| stand.erfolg.is_some() && !stand.fehlgeschlagen);
            if erfolgreich {
                return s;
            }
            "IBKR-Papierabruf testen"
        }
    };
    let _ = write!(s, "<p><a href=\"#ibkr-papier\">{text}</a></p>");
    s
}

pub(super) fn jahresrest_text(Jahresrest { gebuehren, orders }: Jahresrest) -> String {
    let betrag = i64::try_from(gebuehren.unsigned_abs()).ok().map(Cent);
    let text = match (gebuehren < 0, betrag) {
        (false, Some(betrag)) => format!("Rest {betrag}"),
        (true, Some(betrag)) => format!("um {betrag} überschritten"),
        (true, None) => "überschritten".into(),
        (false, None) => "Rest nicht darstellbar".into(),
    };
    let order_label = if orders == 1 { "Order" } else { "Orders" };
    format!("{text} · {orders} {order_label} bis 31.12.")
}

pub(super) fn kaufsperre_ziel(art: Sperrart) -> (&'static str, &'static str) {
    match art {
        Sperrart::Bereichshalt => ("/papier/#bereichshalt", "Halt prüfen"),
        Sperrart::Journalhalt => ("/papier/einrichtung#ibkr-abgleich", "Abgleich prüfen"),
        Sperrart::Kurssperre => ("/einrichtung#kurssperre", "Kurssperre prüfen"),
        Sperrart::KiHalt => ("/einrichtung#kostenschutz", "Kostenschutz prüfen"),
        Sperrart::Gebuehrenbudget | Sperrart::Orderzahl => (
            "/papier/depot#ibkr-papier-jahresbudget",
            "Gebührenbudget ansehen",
        ),
    }
}

fn jahresbudget(s: &mut String, rest: Jahresrest) {
    let klasse = if rest.ausgeschoepft() {
        " class=\"offen\""
    } else {
        ""
    };
    let _ = write!(
        s,
        "<p id=\"ibkr-papier-jahresbudget\"{klasse}><strong>Gebührenbudget</strong> · {}</p>",
        jahresrest_text(rest)
    );
}

pub(crate) fn depot(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let mut s = crate::seiten::marke(&d.start);
    s.push_str("<section id=\"ibkr-depot\"><h2>IBKR-Papierkonto</h2>");
    let konto = konto(d);
    let stand = konto
        .as_deref()
        .map(|konto| ibkr_abruf::lesen(&d.wurzel, konto))
        .transpose()
        .map(Option::flatten);
    let depotstand = konto
        .as_deref()
        .map(|konto| crate::ibkr_abgleich::papierdepot_stand(d, konto, jetzt))
        .transpose();
    match stand {
        Ok(Some(stand)) => {
            if let Some((zeit, betrag)) = stand.erfolg {
                match &depotstand {
                    Ok(depotstand) => {
                        let (bezeichnung, wert) = depotstand
                            .as_ref()
                            .and_then(|stand| stand.bargeld)
                            .map_or(("Broker-Bargeld", betrag), |wert| {
                                ("Bargeld im Handelsbudget", wert)
                            });
                        let _ = write!(
                            s,
                            "<p>{bezeichnung} <strong class=\"gross\">{wert}</strong></p>"
                        );
                    }
                    Err(_) => s.push_str(
                        "<p class=\"offen\">Das IBKR-Papierjournal ist gerade nicht lesbar.</p>",
                    ),
                }
                let _ = write!(s, "<p class=\"leise\">{}</p>", letzter_erfolg(zeit));
            } else {
                s.push_str("<p>Noch kein erfolgreicher Papierabruf.</p>");
            }
            if stand.fehlgeschlagen {
                let _ = write!(s, "<p class=\"offen\">{ABRUF_FEHLGESCHLAGEN}</p>");
            }
        }
        Ok(None) => s.push_str("<p>Noch kein Papierabruf.</p>"),
        Err(_) => {
            let _ = write!(s, "<p class=\"offen\">{ABRUFSTAND_UNLESBAR}</p>");
        }
    }
    let depotstand = depotstand.ok().flatten().unwrap_or_else(|| {
        crate::ibkr_abgleich::PapierdepotStand::ohne_journal(&d.wurzel.join("daten"), jetzt)
    });
    if let Kaufstatus::Gesperrt(sperre) = depotstand.kauf.status {
        let (ziel, titel) = kaufsperre_ziel(sperre.art);
        let _ = write!(
            s,
            "<p id=\"ibkr-papier-kaufstatus\" class=\"halt\"><strong>Käufe gesperrt</strong> · {} <a href=\"{ziel}\">{titel}</a></p>",
            maskiere(&sperre.grund)
        );
    }
    if let Some(rest) = depotstand.kauf.jahresrest {
        jahresbudget(&mut s, rest);
    }
    s.push_str("<p><a href=\"/papier/einrichtung#ibkr-papier\">Zum Papierabruf in den Einstellungen</a></p></section>");
    s
}

fn zurueck(meldung: &str) -> Vec<u8> {
    umleitung(&format!("/papier/einrichtung?ibkr={meldung}#ibkr-papier"))
}

fn kontobestaetigung_abdruck(d: &Dienst, konto: &str) -> String {
    depot_kern::abdruck::sha256_hex(
        format!("ibkr-kontobestaetigung;{};{konto}", d.token).as_bytes(),
    )
}

fn kontobestaetigung(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let Ok(papier) = Bereich::<Papier>::laden(&d.wurzel.join("daten")) else {
        return String::new();
    };
    let konto = crate::seiten::maskierte_kontonummer(papier.konto());
    let (klasse, meldung) = match ibkr_kontobestaetigung::lesen(&papier) {
        Ok(Some(tag)) => (
            "gut",
            format!(
                "Kontoangaben für Papierkonto {konto} am {} bestätigt.",
                depot_lage::datum_text(tag)
            ),
        ),
        Ok(None) => (
            "offen",
            format!("Bestätigung für Papierkonto {konto} ausstehend."),
        ),
        Err(_) => (
            "offen",
            format!("Bestätigung für Papierkonto {konto} unlesbar."),
        ),
    };
    let euro = jetzt.frankfurt_tag().is_some_and(|tag| {
        let mut cache = d
            .papierabgleich_lesecache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ibkr_kontobestaetigung::euro_belegt(&papier, tag, &mut cache)
    });
    let waehrung = if euro {
        r#"<p class="gut">Basiswährung EUR · heute im Papierabgleich belegt</p><input type="hidden" name="basis" value="abruf">"#
    } else {
        r#"<p>Der nächste Papierabgleich prüft die Basiswährung. Ohne eindeutigen Nachweis bitte selbst prüfen.</p><label><input type="checkbox" name="eur" value="ja" required> Basiswährung EUR</label>"#
    };
    format!(
        "<section id=\"ibkr-kontobestaetigung\"><h4>IBKR-Kontoangaben für Papierproben</h4>\
         <p class=\"{klasse}\" role=\"status\">{meldung}</p>\
         <details><summary>Kontoangaben bestätigen</summary>\
         <form method=\"post\" action=\"/ibkr-papier/kontobestaetigung\" data-aenderungen>\
         <input type=\"hidden\" name=\"t\" value=\"{}\">\
         <input type=\"hidden\" name=\"kontoabdruck\" value=\"{}\">\
         {waehrung}\
         <p>Tiered · Standardannahme für Papierproben · Gebührengrenze 2,18 € je Order. Bei abweichendem Tarif keine Proben starten.</p>\
         <label><input type=\"checkbox\" name=\"aktien_etf_rechte\" value=\"ja\" required> Aktien und ETFs erlaubt</label><p>Prüfe die Handelsberechtigungen des zugehörigen Echtgeldkontos für Deutschland. Ein Kursabruf allein genügt nicht.</p>\
         <button type=\"submit\">Bestätigung speichern</button></form></details></section>",
        maskiere(&d.token),
        kontobestaetigung_abdruck(d, papier.konto()),
    )
}

pub(crate) fn kontobestaetigung_speichern(
    d: &Dienst,
    felder: &[(String, String)],
    jetzt: Zeitpunkt,
) -> Vec<u8> {
    let bestaetigt = |name| feld(felder, name) == Some("ja");
    let eur_manuell = bestaetigt("eur");
    let rechte = bestaetigt("aktien_etf_rechte");
    let automatisch = feld(felder, "basis") == Some("abruf");
    if automatisch == eur_manuell
        || !rechte
        || felder
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "tiered" | "tarif"))
    {
        return crate::seiten::fehler(400, "Prüfe die noch offenen IBKR-Kontoangaben.");
    }
    let z = d.sperre();
    if z.neustart || z.auftrag_stand(Art::Update).is_some() || d.update_offen() {
        return crate::seiten::fehler(409, "Warte, bis das Update beendet ist.");
    }
    let Ok(papier) = Bereich::<Papier>::laden(&d.wurzel.join("daten")) else {
        return crate::seiten::fehler(409, "Speichere zuerst deine Papierkontonummer.");
    };
    if feld(felder, "kontoabdruck") != Some(kontobestaetigung_abdruck(d, papier.konto()).as_str()) {
        return crate::seiten::fehler(
            409,
            "Das Papierkonto hat sich geändert. Öffne die Einrichtung erneut.",
        );
    }
    let Some(tag) = jetzt.frankfurt_tag() else {
        return crate::seiten::fehler(409, "Das Bestätigungsdatum ist gerade nicht verfügbar.");
    };
    if ibkr_kontobestaetigung::mit_standardtarif(&papier, tag, eur_manuell, rechte).is_err() {
        return crate::seiten::fehler(
            409,
            "Nachweis fehlt oder Speichern fehlgeschlagen. Öffne die Einrichtung erneut.",
        );
    }
    umleitung("/papier/einrichtung#ibkr-kontobestaetigung")
}

pub(crate) fn speichern(d: &Dienst, wert: &str, aufgaben: bool) -> Vec<u8> {
    let antwort = |meldung| {
        if aufgaben {
            let (m, anker) = match meldung {
                "gespeichert" => ("papierkonto_gespeichert", ""),
                "format" => ("papierkonto_format", "#papierkonto"),
                _ => ("papierkonto_fehler", "#papierkonto"),
            };
            umleitung(&format!("/aufgaben?m={m}{anker}"))
        } else {
            zurueck(meldung)
        }
    };
    let konto = wert.trim();
    if !kontonummer_gueltig(konto) {
        return antwort("format");
    }
    if d.update_offen() {
        return antwort("belegt");
    }
    let mut z = d.sperre();
    if z.neustart
        || z.auftrag_stand(Art::Update).is_some()
        || [
            Art::IbkrPapier,
            Art::IbkrKursprobe,
            Art::IbkrHistorienprobe,
            Art::IbkrJournal,
            Art::IbkrAbgleich,
            Art::IbkrNeustartVorschau,
            Art::IbkrNeustart,
            Art::IbkrGeldbewegung,
        ]
        .into_iter()
        .any(|art| z.auftrag_stand(art).is_some())
    {
        return antwort("belegt");
    }
    if depot_journal::bereich::Bereich::<depot_journal::bereich::Papier>::einrichten(
        &d.wurzel.join("daten"),
        konto,
    )
    .is_err()
    {
        return antwort("schreibfehler");
    }
    z.ibkr_pruefung_ab_nr = z.naechste_nr;
    antwort("gespeichert")
}

pub(crate) fn testen(d: &Dienst) -> Vec<u8> {
    if !gespeichert(d) {
        return zurueck("format");
    }
    if d.update_offen() || d.einreihen(Art::IbkrPapier, Anlass::Hand).is_err() {
        return zurueck("belegt");
    }
    umleitung("/papier/einrichtung#ibkr-papier")
}

pub(crate) fn kursprobe_starten(d: &Dienst) -> Vec<u8> {
    if !gespeichert(d) {
        return zurueck("format");
    }
    let m = if d.update_offen() || d.einreihen(Art::IbkrKursprobe, Anlass::Hand).is_err() {
        "kursprobe_belegt"
    } else {
        "kursprobe"
    };
    umleitung(&format!("/papier/einrichtung?ibkr={m}#ibkr-kursprobe"))
}

pub(crate) fn kursprobe_status(d: &Dienst) -> String {
    let mut s = crate::seiten::marke(&d.start);
    let z = d.sperre();
    if !gespeichert(d) {
        s.push_str(
            "<button type=\"button\" disabled>Kursprobe</button>\
             <p>Speichere zuerst die Nummer des Papierkontos.</p>",
        );
        return s;
    }
    let art = Art::IbkrKursprobe;
    s.push_str(&crate::seiten::auftrag_knopf(
        &d.token,
        &z,
        art,
        "Kursprobe",
        false,
    ));
    if z.auftrag_stand(art).is_none() {
        let letzter = z
            .verlauf
            .iter()
            .find(|a| a.art == art && a.frueher == Frueher::Nein && a.nr >= z.ibkr_pruefung_ab_nr);
        let (klasse, meldung) = match letzter {
            Some(auftrag) if auftrag.erfolg == Some(true) => ("gut", "Kursbeleg erstellt."),
            Some(auftrag) => (
                "offen",
                auftrag
                    .hinweis
                    .as_deref()
                    .unwrap_or("Kein verwendbarer Kursbeleg. Starte die Probe erneut."),
            ),
            None => ("leise", "Bei diesem Dienststart noch nicht geprüft."),
        };
        let _ = write!(
            s,
            "<p class=\"{klasse}\" role=\"status\">{}</p>",
            maskiere(meldung)
        );
    }
    s
}

pub(crate) fn kursprobe_antwort(
    ausgabe: impl std::io::BufRead,
) -> Option<Result<(), &'static str>> {
    let mut gelesen = false;
    let mut antwort = None;
    crate::protokoll::zeilen(ausgabe, |zeile| {
        antwort = if gelesen {
            None
        } else {
            kursprobe_zeile(&zeile)
        };
        gelesen = true;
    });
    antwort
}

fn kursprobe_zeile(zeile: &str) -> Option<Result<(), &'static str>> {
    let code = zeile.strip_prefix("[IBKR-Kursprobe] ")?;
    if code == "ok" {
        return Some(Ok(()));
    }
    kursprobe_hinweis(code).map(Err)
}

pub(crate) fn status(d: &Dienst) -> String {
    let mut s = crate::seiten::marke(&d.start);
    let Some(konto) = konto(d) else {
        s.push_str(
            "<button type=\"button\" disabled>Papierabruf testen</button>\
                    <p>Speichere zuerst die Nummer des Papierkontos.</p>",
        );
        return s;
    };
    let abrufstand = ibkr_abruf::lesen(&d.wurzel, &konto);
    let z = d.sperre();
    let knopf =
        crate::seiten::auftrag_knopf(&d.token, &z, Art::IbkrPapier, "Papierabruf testen", true);
    if z.auftrag_stand(Art::IbkrPapier).is_some() {
        s.push_str(&knopf);
        return s;
    }
    let (klasse, meldung) = match abrufstand {
        Ok(Some(stand)) if stand.fehlgeschlagen => ("offen", ABRUF_FEHLGESCHLAGEN.into()),
        Ok(Some(stand)) => match stand.erfolg {
            Some((zeit, _)) => ("gut", letzter_erfolg(zeit)),
            None => ("leise", "Noch kein erfolgreicher Papierabruf.".into()),
        },
        Ok(None) => ("gut", "✓ Papierkontonummer lokal gespeichert".into()),
        Err(_) => ("offen", ABRUFSTAND_UNLESBAR.into()),
    };
    let _ = write!(
        s,
        "<div class=\"aktionszeile papier-abgleich-zeile\">\
         <p role=\"status\" class=\"{klasse}\">{meldung}</p>{knopf}</div>"
    );
    if let Some(a) = z.verlauf.iter().find(|a| {
        a.art == Art::IbkrPapier && a.frueher == Frueher::Nein && a.nr >= z.ibkr_pruefung_ab_nr
    }) {
        let hinweis = a
            .hinweis
            .as_deref()
            .map_or_else(String::new, |text| format!("<p>{}</p>", maskiere(text)));
        let diagnose = a
            .protokoll
            .iter()
            .filter_map(|zeile| zeile.strip_prefix("[IBKR-Diagnose] "))
            .collect::<Vec<_>>()
            .join("\n");
        if !hinweis.is_empty() || !diagnose.is_empty() {
            let protokoll = if diagnose.is_empty() {
                String::new()
            } else {
                format!("<pre class=\"konsole\">{}</pre>", maskiere(&diagnose))
            };
            let _ = write!(
                s,
                "<details id=\"ibkr-gateway-diagnose\"><summary>Gateway-Diagnose</summary>\
                 <p class=\"leise\">Letzter manuell gestarteter Papierabruf dieses Dienststarts.</p>\
                 {hinweis}{protokoll}</details>"
            );
        }
    }
    s
}

pub(crate) fn pruefungen(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let simulation = crate::seiten::papierdiagnose_teil(&d.token, &d.sperre());
    let abruf = status(d);
    let kursprobe = kursprobe_status(d);
    let historie = historie::status(d, jetzt);
    let (abgleich, hilfe, nachweise) = crate::ibkr_abgleich::pruefungsstand(d, jetzt);
    format!(
        "<details id=\"papierpruefung-werkzeuge\"><summary>Technische Details · Papierprüfungen</summary><div class=\"papierpruefungen-tabelle\"><table aria-label=\"Papierprüfungen\" role=\"table\">\
         <thead role=\"rowgroup\"><tr role=\"row\"><th scope=\"col\" role=\"columnheader\">Prüfung</th>\
         <th scope=\"col\" role=\"columnheader\">Was sie prüft</th>\
         <th scope=\"col\" role=\"columnheader\">Aktion und Ergebnis</th></tr></thead><tbody role=\"rowgroup\">\
         <tr id=\"papierdiagnose\" role=\"row\"><th scope=\"row\" role=\"rowheader\">Interne Simulation</th>\
         <td role=\"cell\">Spielt Kauf, Haltefrist und Verkauf durch. Kein KI-Budget nötig.</td><td role=\"cell\">{simulation}</td></tr>\
         <tr id=\"ibkr-abruf\" role=\"row\"><th scope=\"row\" role=\"rowheader\">IBKR-Kontoabruf</th>\
         <td role=\"cell\">Liest das Papierkonto und prüft den Bestand für die Ersteinrichtung.</td><td role=\"cell\">{abruf}</td></tr>\
         <tr id=\"ibkr-kursprobe\" role=\"row\"><th id=\"ibkr-gateway-details\" scope=\"row\" role=\"rowheader\">IBKR-Kursprobe</th>\
         <td role=\"cell\">Prüft am Papier-Gateway, ob für einen eingerichteten Xetra-Wert ein aktueller verzögerter Kurs mit Handelszeit ankommt.</td>\
         <td role=\"cell\">{kursprobe}</td></tr>\
         <tr id=\"ibkr-historienprobe\" role=\"row\"><th scope=\"row\" role=\"rowheader\">Xetra-Historie</th>\
         <td role=\"cell\">EUNL und Adidas am Papier-Gateway. Je eine Woche im Januar 2014 und heute zum Vergleich. Nur lesend, ohne Abo-Abschluss oder Import. Eine Stichprobe belegt keine lückenlose Historie.</td>\
         <td role=\"cell\">{historie}</td></tr>\
         <tr id=\"ibkr-abgleich\" role=\"row\"><th scope=\"row\" role=\"rowheader\">IBKR-Journalabgleich</th>\
         <td role=\"cell\">Vergleicht Bargeld, Positionen und offene Orders mit dem Journal.</td><td role=\"cell\">{abgleich}</td></tr>\
         </tbody></table></div></details>{hilfe}{nachweise}"
    )
}

pub(crate) fn kontoformular(token: &str, aufgaben: bool) -> String {
    let ziel = if aufgaben {
        "<input type=\"hidden\" name=\"ziel\" value=\"aufgaben\">"
    } else {
        ""
    };
    format!(
        "<form method=\"post\" action=\"/ibkr-papier\" data-aenderungen>\
         <input type=\"hidden\" name=\"t\" value=\"{}\">{ziel}\
         <div class=\"formularfelder\"><label>Papierkontonummer \
         <input name=\"konto\" required autocomplete=\"off\" spellcheck=\"false\" maxlength=\"23\" pattern=\"DUR?[0-9]{{1,20}}\"></label>\
         <button type=\"submit\" data-speichern-hervorheben>Papierkontonummer speichern</button></div></form>\
         <p class=\"leise\">Die Nummer bleibt lokal. Benutzername und Passwort gibst du im Gateway ein.</p>",
        maskiere(token),
    )
}

pub(crate) fn einrichtung(
    d: &Dienst,
    abfrage: &str,
    konto_gespeichert: bool,
    jetzt: Zeitpunkt,
) -> String {
    let felder = formular(abfrage.as_bytes());
    let kennung = felder.as_ref().and_then(|f| feld(f, "ibkr"));
    let meldung = match kennung {
        Some("format") => Some(("offen", "Gib die Kontonummer aus dem Client Portal ein. Nach DU oder DUR folgen nur Ziffern.")),
        Some("schreibfehler") => Some(("halt", "Die Papierkontonummer konnte nicht gespeichert werden. Prüfe, ob der DepotSchlopf-Datenordner beschreibbar ist.")),
        Some("belegt") => Some(("offen", "Warte, bis der aktuelle Auftrag oder das Update beendet ist, und versuche es erneut.")),
        _ => None,
    }
    .map_or_else(String::new, |(klasse, text)| {
        format!("<p class=\"{klasse}\" role=\"status\">{text}</p>")
    });
    let hilfe = "<ol><li>Melde dich im <a href=\"https://www.interactivebrokers.com/sso/Login\">IBKR Client Portal</a> mit deinem normalen IBKR-Zugang an. \
         Unter <b>Einstellungen → Kontokonfiguration → Paper Trading Account</b> findest du die Kontonummer und kannst den Papierzugang einrichten.</li>\
         <li>Öffne das IBKR Gateway und wähle <b>IB API</b> und <b>Paper-Trading</b>. Melde dich dort mit dem Papierzugang an. \
         Falls es noch nicht installiert ist, <a href=\"https://ndcdyn.interactivebrokers.com/en/trading/ibgateway-latest.php\">lade das Gateway bei IBKR herunter</a>.</li>\
         <li>Prüfe im Gateway unter <b>Konfigurieren → Einstellungen → API → Einstellungen</b> den Socket-Port <b>4002</b>. \
         Aktiviere <b>Schreibgeschützte API</b> und <b>Nur Verbindungen vom lokalen Host zulassen</b>. Lass das Gateway geöffnet und warte auf <b>verbunden</b>.</li>\
         <li>Wähle im Gateway <b>Konfigurieren → Einstellungen → Sperren und schließen → Automatischer Neustart</b>. \
         Stelle <b>03:00 Uhr Ortszeit</b> ein. Im 12-Stunden-Format wählst du <b>03:00 AM</b>. Klicke auf <b>Übernehmen</b>.</li>\
         <li>Für die Ersteinrichtung braucht das Papierkonto mindestens <b>1.000 €</b> verfügbares EUR-Bargeld. Positionen und offene Orders müssen leer sein. Bei der Eröffnung erfasst DepotSchlopf das restliche Bargeld als Papierüberschuss außerhalb des Handelsbudgets.</li></ol>";
    let formular = kontoformular(&d.token, false);
    let pruefungen = pruefungen(d, jetzt);
    let inhalt = if konto_gespeichert {
        let offen = if meldung.is_empty() { "" } else { " open" };
        format!(
            "<details{offen}><summary>Papierkontonummer ändern</summary>{meldung}{formular}</details>\
             <details><summary>Hilfe zur Einrichtung</summary>{hilfe}</details>"
        )
    } else {
        format!("{hilfe}{meldung}<p><a href=\"/aufgaben#papierkonto\">Deine Aufgaben</a></p>")
    };
    let abgleich =
        crate::ibkr_abgleich::einrichtung(d, felder.as_deref().unwrap_or_default(), jetzt);
    let gateway = crate::ib_gateway_start::einrichtung(d);
    let kursprobe_meldung = if kennung == Some("kursprobe_belegt") {
        "<p class=\"offen\" role=\"status\">Die Kursprobe konnte gerade nicht gestartet werden. Warte, bis der laufende Auftrag oder das Update beendet ist.</p>"
    } else {
        ""
    };
    let kontobestaetigung = kontobestaetigung(d, jetzt);
    let anmeldung = "<p class=\"leise\">Lass das IBKR Gateway im Paper-Trading geöffnet. \
                       Empfohlener Neustart: <b>03:00 Uhr Ortszeit</b>. Nach dem IBKR-Wochenreset \
                       meldest du dich von Hand an.</p>";
    format!(
        "<section id=\"ibkr-papier\"><h2>Papierprüfungen</h2>\
         {kursprobe_meldung}\
         <div data-teil=\"/teil/papierpruefungen\">{pruefungen}</div>\
         <h3 id=\"ibkr-papierkonto\">IBKR-Papierkonto</h3>{inhalt}{anmeldung}{gateway}{abgleich}{kontobestaetigung}</section>"
    )
}
