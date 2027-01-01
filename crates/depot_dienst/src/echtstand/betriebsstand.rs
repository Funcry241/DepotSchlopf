//! Lesender Export für die Fehlersuche. Keine Rohprotokolle, HTML-Seiten oder Kontodaten.
use super::{
    Art, Bereich, Dienst, Dienstlauf, Echt, Freigabe, Journalstand, Kontoart, Zeitplan, Zeitpunkt,
    auswerten,
};
use crate::ibkr_abgleich::Probenstand;
use depot_journal::ibkr_auftrag::Praxisprobe;
use std::fmt::Write as _;

fn version(s: &str) -> &str {
    if s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        s
    } else {
        "unbekannt"
    }
}

/// Pro Seitenaufruf einmal. Keine Auftragsplanung, keine Kontobestätigung.
pub(crate) fn generalprobe(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let version = version(d.version.as_deref().unwrap_or_default());
    let mut text = String::new();
    let links = echt(&mut text, d, jetzt);
    text.push_str("\nPapierkonto\n");
    papier(&mut text, d);
    let schluessel = crate::hello::budgetstatus(d).map_or("nicht prüfbar", |b| {
        if b.externer_schluessel {
            "registriert"
        } else {
            "fehlt"
        }
    });
    let _ = writeln!(text, "Externer Sicherheitsschlüssel · {schluessel}");
    if matches!(Bereich::<Echt>::laden(&d.wurzel.join("daten")), Ok(Some(_))) {
        text.push_str("\nLetzter Echtabgleich im Verlauf · keine aktuelle Bestätigung\n");
        abgleich(&mut text, d, version);
    }
    super::generalprobe::karte(version, jetzt, &text, &links)
}

pub(crate) fn bericht(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let stand = version(d.version.as_deref().unwrap_or_default());
    let mut s = format!(
        "DepotSchlopf · Betriebsstand · {jetzt}\nDienstversion · {stand}\nLokale Momentaufnahme ohne Brokerabruf. Keine Handelsfreigabe.\n\n1. Weg zum Echtgeld\n"
    );
    match crate::aktualisierung::laden(&d.wurzel) {
        Ok(v) => {
            if let Some(e) = v.iter().max_by_key(|e| e.zeit) {
                let _ = writeln!(
                    s,
                    "Letzter Updatebeleg · {} · {} · Ziel {}",
                    e.zeit,
                    e.phase.ergebnis().1,
                    version(&e.neu)
                );
            } else {
                s.push_str("Kein Updatebeleg vorhanden.\n");
            }
        }
        Err(_) => s.push_str("Updatebelege nicht lesbar.\n"),
    }
    echt(&mut s, d, jetzt);
    let schluessel = crate::hello::budgetstatus(d).map_or("nicht prüfbar", |b| {
        if b.externer_schluessel {
            "registriert"
        } else {
            "fehlt"
        }
    });
    let _ = writeln!(s, "Externer Sicherheitsschlüssel · {schluessel}");
    papier(&mut s, d);
    probenlauf(&mut s, d, jetzt);
    s.push_str("\n2. Letzter Echtabgleich · gefiltertes Laufprotokoll\n");
    abgleich(&mut s, d, stand);
    s.push_str("\n3. Lokale Modelle\n");
    s.push_str(&crate::lokale_ki::betriebsstand(d, jetzt));
    s.push_str(&crate::neuroschlopf::betriebsstand(d, jetzt));
    s
}

fn echt(s: &mut String, d: &Dienst, jetzt: Zeitpunkt) -> String {
    let b = match Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        Ok(Some(b)) => b,
        Ok(None) => {
            s.push_str("Kein Echtkonto zugeordnet.\n");
            return String::new();
        }
        Err(_) => {
            s.push_str("Echtkonto nicht lesbar.\n");
            return String::new();
        }
    };
    let (stand, belege) = auswerten(d, &b, jetzt);
    let a = stand.status;
    let _ = writeln!(s, "Handel · {} · {}", a.kopf, a.grund);
    let plan = match belege.plan {
        Zeitplan::An => "ein",
        Zeitplan::Aus => "aus",
        Zeitplan::Fehler => "nicht prüfbar",
    };
    let lesen = match belege.gateway.lesen {
        Some(true) => "ein",
        Some(false) => "aus",
        None => "nicht bestätigt",
    };
    let _ = writeln!(s, "Zeitplan · {plan} · Echt-Leseplan · {lesen}");
    let cash = match belege.gateway.art {
        Kontoart::Cash if belege.gateway.wertpapiersegment => "Cash im Wertpapierbereich (STKCASH)",
        Kontoart::Cash => "Cash bestätigt",
        Kontoart::Unbestaetigt => "nicht bestätigt",
        Kontoart::Fehlt => "Nachweis fehlt",
    };
    let _ = writeln!(s, "Kontoart · {cash}");
    if let Some(t) = belege.gateway.kontakt.filter(|t| *t <= jetzt) {
        let _ = writeln!(s, "Gateway 4001 · letzter Kontakt {t}");
    } else {
        s.push_str("Gateway 4001 · Kontakt nicht bestätigt\n");
    }
    nachweise(s, &belege, &a);
    s.push_str("Generalprobe · rein lokal, ohne Orderversand\n");
    s.push_str(&super::generalprobe::pruefen(&belege, &a, jetzt));
    stand.papierlinks
}

fn nachweise(s: &mut String, b: &super::Belege, a: &super::Anzeige) {
    let journal = match b.journal {
        Journalstand::Abgeschlossen => "abgeschlossen",
        Journalstand::Offen => "Auftrag offen",
        Journalstand::Ungeklaert => "Versand ungeklärt",
        Journalstand::Unlesbar => "nicht lesbar",
        Journalstand::Fehlt => "fehlt",
    };
    let papier = if b.lauf != Dienstlauf::Leerlauf {
        "Prüfung nach laufendem Vorgang"
    } else if b.papier {
        "belegt"
    } else {
        "nicht bestätigt"
    };
    let technik = if a.technik_belegt { "belegt" } else { "offen" };
    let person = match a.freigabe {
        Freigabe::Wartet => "wartet auf Prüfung",
        Freigabe::Schluessel => "Schlüssel einrichten",
        Freigabe::Faellig => "persönliche Bestätigung ausstehend",
        Freigabe::Gueltig => "gültig",
    };
    let _ = writeln!(
        s,
        "Echtjournal · {journal}\nPapierproben mit Nachabgleich · {papier}\nTechnische Abnahme dieser Version · {technik}\nPersönliche Freigabe · {person}"
    );
}

fn probe(p: Praxisprobe) -> &'static str {
    match p {
        Praxisprobe::Offen => "ausstehend",
        Praxisprobe::Journalbeleg => "im Journal belegt",
        Praxisprobe::StornoAusgefuehrt => "Stornoprobe wurde ausgeführt",
        Praxisprobe::FuellungNichtGefuellt => "nicht gefüllt",
        Praxisprobe::FuellungStornoLesendBelegt => "Storno lesend belegt",
        Praxisprobe::FuellungVollstaendigLesendBelegt => "Vollfüllung lesend belegt",
        Praxisprobe::FuellungAngehalten(_) => "angehalten",
    }
}

fn papier(s: &mut String, d: &Dienst) {
    use crate::ibkr_abgleich::Anzeigenstand as A;
    let (abgleich, proben) = crate::ibkr_abgleich::panelstand(d);
    let status = match abgleich {
        A::KeinAbgleich => "nicht belegt",
        A::KontoFehltNachHalt => "Konto fehlt nach Halt",
        A::JournalBelegt => "Journal belegt",
        A::JournalUnlesbar => "Journal unlesbar",
        A::Bereichshalt(_) | A::Journalhalt => "Halt",
        A::GatewayAnmeldung => "Anmeldung erforderlich",
        A::Fehlgeschlagen => "fehlgeschlagen",
        A::Laeuft => "läuft",
        A::Vorgemerkt => "vorgemerkt",
        A::Noetig => "nötig",
        A::Erfolgreich(tag) => &format!("erfolgreich · {tag}"),
    };
    let _ = writeln!(s, "Papierabgleich · {status}");
    match proben {
        Probenstand::NichtPruefbar(grund) => {
            let _ = writeln!(s, "Papierproben · {grund}");
        }
        Probenstand::Gelesen(a, b) => {
            let _ = writeln!(s, "Storno · {}\nFüllung · {}", probe(a), probe(b));
        }
    }
}

fn wartegrund(jetzt: Zeitpunkt, ende: Option<Zeitpunkt>) -> &'static str {
    let Some(ende) = ende else {
        return "Endzeit fehlt. Automatische Wiederholung gesperrt.\n";
    };
    match jetzt.sekunden_seit(ende) {
        None => {
            "Die Endzeit der letzten Papierprobe liegt in der Zukunft. Automatische Wiederholung gesperrt. Prüfe die Systemzeit.\n"
        }
        Some(s) if s < 1200 => "20 Minuten Mindestabstand noch nicht erreicht.\n",
        Some(_) => "",
    }
}

fn probenlauf(s: &mut String, d: &Dienst, jetzt: Zeitpunkt) {
    let befund = crate::ibkr_abgleich::probenbedingung(d, jetzt).unwrap_or_else(|grund| grund);
    let _ = writeln!(s, "Papierprobe jetzt · {befund}");
    let art = Art::IbkrPapierproben;
    let (id, start, erfolg) = {
        let z = d.sperre();
        if z.automatik_fehler().is_some() || z.verlauf_vermerkfehler.is_some() {
            s.push_str("Automatik oder Verlaufsaufzeichnung gestört.\n");
        }
        if let Some(aktiv) = z.auftrag_stand(art) {
            let _ = writeln!(s, "Aktuelle Papierprobe · {aktiv}");
        }
        let Some(a) = z.verlauf.iter().find(|a| a.art == art) else {
            return s.push_str("Keine Papierprobe im verfügbaren Verlauf.\n");
        };
        s.push_str(wartegrund(jetzt, a.ende));
        (a.kennung.clone(), a.start, a.erfolg)
    };
    let status = match erfolg {
        Some(true) => "Lauf erfolgreich",
        Some(false) => "Lauf fehlgeschlagen",
        None => "Ausgang offen",
    };
    let _ = writeln!(s, "Letzte Papierprobe · {start} · {status}");
    if let Ok(log) = crate::protokoll::lesen(&d.wurzel, &id) {
        papierlog(s, &log, &id);
    } else {
        s.push_str("Protokoll der Papierprobe nicht lesbar.\n");
    }
}

fn papierlog(s: &mut String, log: &str, id: &str) {
    let mut zeilen = log.lines();
    let kopf = format!("Lauf {id} · {} · Version ", Art::IbkrPapierproben.name());
    let Some(v) = zeilen
        .next()
        .and_then(lauftext)
        .and_then(|z| z.strip_prefix(&kopf))
    else {
        return s.push_str("Papierprotokoll nicht eindeutig zugeordnet.\n");
    };
    let _ = writeln!(s, "Papierlaufversion · {}", version(v));
    let grund = zeilen
        .filter_map(lauftext)
        .filter_map(|z| z.strip_prefix("[IBKR-Papier] "))
        .next_back();
    let befund = match grund {
        Some(g) if g.starts_with("EUNL · AEB · ") => "EUNL · Xetra-Nachweis für AEB offen",
        Some("Kein zulässiges Limit oder Volumen für beide Papierproben.") => {
            "Limit oder Volumen unzulässig"
        }
        Some("Kein passendes EUNL-Limit für beide Papierproben.") => {
            "Limit oder Vorprüfung unklar"
        }
        Some("EUNL-Primärbörse fehlt.") => "EUNL-Primärbörse fehlt",
        Some("EUNL-Primärbörse weicht von IBIS und IBIS2 ab.") => "EUNL-Primärbörse abweichend",
        Some("EUNL-Kontrakt nicht eindeutig belegt.") => "EUNL-Kontrakt unklar",
        Some("Papier-Gateway nicht erreichbar.") => "Papier-Gateway nicht erreichbar",
        Some("SMART, Limitorder oder Handelsgruppe nicht bestätigt.") => "Handelsmerkmale unklar",
        Some("Verzögerte Kurse nicht vollständig belegt.") => "Kursbeleg unvollständig",
        Some("Papierkonto oder Leerstand nicht bestätigt.") => "Papierkonto oder Leerstand unklar",
        Some("Basissaldo als BASE mehrfach mit gleichem Betrag gemeldet.") => {
            "gleicher BASE-Saldo mehrfach gemeldet"
        }
        Some("Basissaldo als BASE mit widersprüchlichen Beträgen gemeldet.") => {
            "widersprüchliche BASE-Salden"
        }
        Some("Automatisch belegte Basiswährung nicht erneut bestätigt.") => {
            "EUR-Basis nicht erneut bestätigt"
        }
        Some("Papierverbindung vor Abschluss der Leerstandsprüfung beendet.") => {
            "Papierverbindung beendet"
        }
        Some(
            g @ ("Kein datierter EUR-Abrechnungssaldo für heute."
            | "Verfügbare EUR-Mittel fehlen."
            | "Kontosummen haben sich während des EUR-Abrechnungstests geändert."
            | "Gateway meldet Konto noch nicht bereit"),
        ) => g,
        Some("Papierkonto enthält Positionen.") => "Positionen vorhanden",
        Some("Papierkonto enthält offene Orders.") => "offene Orders vorhanden",
        Some("Papierkonto enthält Positionen und offene Orders.") => {
            "Positionen und offene Orders vorhanden"
        }
        Some("Zeit, Kursalter oder verfügbares Guthaben nicht bestätigt.") => {
            "Zeit, Kursalter oder Guthaben unklar"
        }
        Some("Kontobestätigung, Papierkonto oder Gateway-Zeit nicht belegt.") => {
            "Kontobestätigung, Konto oder Gateway-Zeit unklar"
        }
        Some(
            "Handelszeit laut Broker nicht bestätigt."
            | "Handelszeit oder Kurszeit außerhalb der bestätigten Sitzung.",
        ) => "Handelszeit oder Kurszeit unklar",
        Some("Kontobestätigung oder Abschlussabgleich fehlt.") => {
            "Kontobestätigung oder Abschlussabgleich fehlt"
        }
        _ => return s.push_str("Weitere Einzelheiten nur im lokalen Papierprotokoll.\n"),
    };
    let _ = writeln!(s, "Papierlauf · {befund}");
}

pub(super) fn lauftext(zeile: &str) -> Option<&str> {
    let (zeit, text) = zeile.strip_prefix('[')?.split_once("] ")?;
    Zeitpunkt::lies(zeit)?;
    Some(text)
}

fn abgleich(s: &mut String, d: &Dienst, stand: &str) {
    let (id, start, ende, erfolg) = {
        let z = d.sperre();
        if let Some(aktiv) = z.auftrag_stand(Art::IbkrEchtAbgleich) {
            let _ = writeln!(
                s,
                "Aktueller Abgleich {aktiv} Folgende Angaben betreffen nur den Verlauf."
            );
        }
        let Some(a) = z.verlauf.iter().find(|a| a.art == Art::IbkrEchtAbgleich) else {
            return s.push_str("Kein Echtabgleich im verfügbaren Verlauf.\n");
        };
        (a.kennung.clone(), a.start, a.ende, a.erfolg)
    };
    let ausgang = match erfolg {
        Some(true) => "erfolgreich",
        Some(false) => "fehlgeschlagen",
        None => "offen oder unterbrochen",
    };
    let _ = writeln!(s, "Start · {start} · Laufergebnis · {ausgang}");
    if let Some(t) = ende {
        let _ = writeln!(s, "Ende · {t}");
    }
    let Ok(log) = crate::protokoll::lesen(&d.wurzel, &id) else {
        return s.push_str("Laufprotokoll fehlt oder ist nicht lesbar.\n");
    };
    protokoll(s, &log, &id, stand);
}

fn protokoll(s: &mut String, log: &str, id: &str, stand: &str) {
    let mut zeilen = log.lines().filter_map(|z| {
        let (zeit, text) = z.strip_prefix('[')?.split_once("] ")?;
        Some((Zeitpunkt::lies(zeit)?, text))
    });
    let kopf = format!("Lauf {id} · Echtgeld abgleichen · Version ");
    let Some(v) = zeilen.next().and_then(|(_, z)| z.strip_prefix(&kopf)) else {
        return s.push_str("Laufprotokoll nicht eindeutig zugeordnet.\n");
    };
    let v = version(v);
    let _ = writeln!(s, "Laufversion · {v}");
    if v == "unbekannt" || v != stand {
        s.push_str("Kein Laufnachweis für die aktuelle Dienstversion.\n");
    }
    let mut kontrakt = false;
    for (zeit, z) in zeilen {
        let Some(text) = z.strip_prefix("[IBKR-Echt] ") else {
            continue;
        };
        let meldung = if let Some(befund) = text.strip_prefix("EUNL-Kontrakt · ") {
            kontrakt = true;
            let hinweis = eunl(befund);
            if befund.starts_with("offen · Rückfrage · ") {
                // Nur den festen Hinweis ergänzen. Keine Vertrags- oder Kontodaten übernehmen.
                let _ = writeln!(s, "{zeit} · {hinweis} · nach Rückfrage");
                continue;
            }
            hinweis
        } else if text
            == "Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Bestehende Sperren bleiben erhalten."
        {
            "Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Sperren bleiben erhalten."
        } else if text.starts_with("Technische Abnahme offen.") {
            abnahmegrund(text)
        } else if text.contains("E22 ·") {
            "E22 · Datierter EUR-Nachweis fehlt oder ist widersprüchlich."
        } else if text.starts_with("Fehler") {
            "Abgleichfehler · Einzelheiten nur im lokalen Protokoll."
        } else {
            continue;
        };
        let _ = writeln!(s, "{zeit} · {meldung}");
    }
    if !kontrakt {
        s.push_str("EUNL · keine Kontraktmeldung in diesem Lauf.\n");
    }
}

fn abnahmegrund(text: &str) -> &'static str {
    match text
        .strip_prefix("Technische Abnahme offen. ")
        .and_then(|t| t.strip_suffix(" · Der Handel bleibt gesperrt."))
    {
        Some("Installationsbeleg") => {
            "Technische Abnahme offen · lokaler Programmbeleg fehlt oder ist ungültig"
        }
        Some("Standwechsel") => {
            "Technische Abnahme offen · Programmstand nach Abruf geändert oder nicht lesbar"
        }
        Some("Netzausfall") => "Technische Abnahme offen · GitHub vorübergehend nicht erreichbar",
        Some("HTTPS-Abruf") => {
            "Technische Abnahme offen · HTTPS-Abruf abgelehnt oder fehlgeschlagen"
        }
        Some("Antwortformat") => {
            "Technische Abnahme offen · GitHub-Antwort ungültig oder mehrdeutig"
        }
        Some("Prüflauf") => {
            "Technische Abnahme offen · grüner main-Lauf für Commit und Dateibaum nicht belegt"
        }
        Some("Prüfjobs") => {
            "Technische Abnahme offen · Linux- und Windows-Prüfung nicht gemeinsam belegt"
        }
        Some("Abnahmevermerk") => {
            "Technische Abnahme offen · v2-Vermerk fehlt, ist ungültig oder mehrdeutig"
        }
        Some("main-Vergleich") => "Technische Abnahme offen · Zugehörigkeit zu main nicht belegt",
        _ => "Technische Abnahme im Lauf offen.",
    }
}

fn eunl(text: &str) -> &'static str {
    let befund = text
        .strip_suffix(" · Keine Handelsfreigabe.")
        .unwrap_or_default();
    match befund {
        "Xetra-Zuordnung bestätigt · IE00B4L5Y983 · EUR · AEB · IBIS · SMART" => {
            return "EUNL · Primärbörse AEB · Xetra-Zuordnung IBIS bestätigt · Routing SMART";
        }
        "Xetra-Zuordnung bestätigt · IE00B4L5Y983 · EUR · AEB · IBIS2 · SMART" => {
            return "EUNL · Primärbörse AEB · Xetra-Zuordnung IBIS2 bestätigt · Routing SMART";
        }
        "offen · EUNL · AEB · SMART-Kennung oder Handelsmerkmale unvollständig." => {
            return "EUNL · Primärbörse AEB · SMART-Kennung oder Handelsmerkmale unvollständig";
        }
        "offen · EUNL · AEB · Kein Xetra-Handelsplatz gemeldet." => {
            return "EUNL · Primärbörse AEB · kein Xetra-Handelsplatz gemeldet";
        }
        "offen · EUNL · AEB · Xetra-Handelsplatz nicht eindeutig zurückgemeldet." => {
            return "EUNL · Primärbörse AEB · Xetra-Handelsplatz nicht eindeutig zurückgemeldet";
        }
        "offen · EUNL · AEB · Xetra meldet eine andere conId." => {
            return "EUNL · Primärbörse AEB · Xetra meldet abweichende Kontraktkennung";
        }
        "offen · EUNL · AEB · Xetra-Abfrage fehlgeschlagen." => {
            return "EUNL · Primärbörse AEB · Xetra-Abfrage fehlgeschlagen";
        }
        "offen · EUNL · AEB · Xetra-Abfrage ohne eindeutigen Treffer." => {
            return "EUNL · Primärbörse AEB · Xetra-Abfrage ohne eindeutigen Treffer";
        }
        "offen · EUNL · AEB · Xetra-Nachweis fehlt oder widerspricht dem SMART-Kontrakt." => {
            return "EUNL · Primärbörse AEB · Xetra-Nachweis fehlt oder widerspricht SMART";
        }
        _ => {}
    }
    if let Some(rest) = befund.strip_prefix("bestätigt · IE00B4L5Y983 · EUR · ")
        && let Some((platz, id)) = rest.split_once(" · conId ")
        && id
            .strip_suffix(" · nach Rückfrage")
            .unwrap_or(id)
            .parse::<i32>()
            .is_ok_and(|n| n > 0)
    {
        return match (platz, id.ends_with(" · nach Rückfrage")) {
            ("IBIS", true) => "EUNL · nur nach Rückfrage · IE00B4L5Y983 · EUR · IBIS bestätigt",
            ("IBIS2", true) => "EUNL · nur nach Rückfrage · IE00B4L5Y983 · EUR · IBIS2 bestätigt",
            ("IBIS", false) => "EUNL · IE00B4L5Y983 · EUR · IBIS bestätigt",
            ("IBIS2", false) => "EUNL · IE00B4L5Y983 · EUR · IBIS2 bestätigt",
            _ => "EUNL · Primärbörse nicht bestätigt",
        };
    }
    if befund.contains("Andere Xetra-Zuordnung prüfen") {
        "EUNL · abweichende Primärbörse, andere Zuordnung im lokalen Protokoll prüfen"
    } else if befund.contains("Gegenprobe fehlgeschlagen") {
        "EUNL · abweichende Primärbörse, Gegenprobe fehlgeschlagen"
    } else if befund.contains("Gegenprobe widersprüchlich") {
        "EUNL · abweichende Primärbörse, Gegenprobe widersprüchlich"
    } else if befund.contains("Gegenprobe ohne eindeutigen Treffer")
        || befund.contains("Keine andere Xetra-Zuordnung belegt")
    {
        "EUNL · abweichende Primärbörse, keine eindeutige Alternative belegt"
    } else if befund.contains("Rückfrage fehlgeschlagen") {
        "EUNL · Rückfrage fehlgeschlagen"
    } else if befund.contains("Rückfrage meldet andere conId") {
        "EUNL · Rückfrage mit abweichender Kontraktkennung"
    } else if befund.contains("Rückfrage ergab 0 Treffer") {
        "EUNL · Primärbörse fehlt, Rückfrage ohne Treffer"
    } else if befund.contains("Rückfrage ergab ") {
        "EUNL · Primärbörse fehlt, Rückfrage nicht eindeutig"
    } else if befund.contains("Primärbörse fehlt") {
        "EUNL · Primärbörse fehlt"
    } else if befund.contains("Primärbörse ungültige Angabe") {
        "EUNL · ungültige Primärbörse"
    } else if befund.contains("Xetra als Handelsplatz gemeldet ja") {
        "EUNL · abweichende Primärbörse, Xetra nur als Handelsplatz gemeldet"
    } else if befund.contains("Xetra als Handelsplatz gemeldet nein") {
        "EUNL · abweichende Primärbörse, Xetra nicht als Handelsplatz gemeldet"
    } else if befund.contains("Primärbörse") {
        "EUNL · Primärbörse oder Kontraktkennung offen"
    } else if befund.contains("ISIN") {
        "EUNL · ISIN oder Währung offen"
    } else {
        "EUNL · nicht bestätigt"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endzeit_und_mindestabstand_sind_eindeutig() -> Result<(), &'static str> {
        let jetzt = Zeitpunkt::aus_sekunden(1_800_000_000).ok_or("Zeitpunkt")?;
        let abstand = |s| wartegrund(jetzt, Zeitpunkt::aus_sekunden(jetzt.sekunden() - s));
        assert!(wartegrund(jetzt, None).contains("Endzeit fehlt"));
        assert!(abstand(-1).contains("in der Zukunft"));
        assert!(abstand(-1).contains("gesperrt"));
        for sekunden in [0, 1199] {
            assert!(abstand(sekunden).contains("20 Minuten"));
        }
        assert!(abstand(1200).is_empty());
        Ok(())
    }

    #[test]
    fn aeb_nur_mit_vollstaendigem_zuordnungsbefund() {
        let ok = "Xetra-Zuordnung bestätigt · IE00B4L5Y983 · EUR · AEB · IBIS2 · SMART · Keine Handelsfreigabe.";
        assert!(eunl(ok).contains("IBIS2 bestätigt"));
        assert!(eunl(&ok.replace("IBIS2", "IBIS")).contains("IBIS bestätigt"));
        for z in [
            ok.replace("SMART", "AEB"),
            ok.replace("IBIS2", "LSEETF"),
            ok.replace("EUR", "USD"),
            format!("{ok} U61723"),
        ] {
            assert!(!eunl(&z).contains("bestätigt") || eunl(&z).contains("nicht bestätigt"));
            assert!(!eunl(&z).contains("U61723"));
        }
    }

    #[test]
    fn abnahme_und_gegenprobe_exportieren_nur_feste_gruende() {
        let t = "[2026-12-21T11:17:40Z]";
        let v = "a".repeat(40);
        let log = format!(
            "{t} Lauf 12-1 · Echtgeld abgleichen · Version {v}\n{t} [IBKR-Echt] Technische Abnahme offen. Abnahmevermerk · Der Handel bleibt gesperrt.\n{t} [IBKR-Echt] EUNL-Kontrakt · offen · conId 98765 · Primärbörse LSEETF · Andere Xetra-Zuordnung prüfen · kontrakte.txt · 12345 IE00B4L5Y983 · Keine Handelsfreigabe."
        );
        let mut s = String::new();
        protokoll(&mut s, &log, "12-1", &v);
        assert!(s.contains("v2-Vermerk") && s.contains("andere Zuordnung"));
        for privat in ["98765", "12345", "LSEETF", "bestätigt"] {
            assert!(!s.contains(privat));
        }
        assert_eq!(
            abnahmegrund("Technische Abnahme offen. U61723 · Der Handel bleibt gesperrt."),
            "Technische Abnahme im Lauf offen."
        );
    }

    #[test]
    fn abgelehnte_rueckfrage_bleibt_erkennbar_und_gefiltert() {
        let t = "[2026-12-21T11:17:40Z]";
        let v = "a".repeat(40);
        for (zusatz, erwartet) in [("", false), ("Rückfrage · ", true)] {
            let log = format!(
                "{t} Lauf 12-1 · Echtgeld abgleichen · Version {v}\n{t} [IBKR-Echt] EUNL-Kontrakt · offen · {zusatz}conId 98765 · Primärbörse LSEETF · Xetra als Handelsplatz gemeldet ja · U61723 · Keine Handelsfreigabe."
            );
            let mut s = String::new();
            protokoll(&mut s, &log, "12-1", &v);
            assert!(s.contains("abweichende Primärbörse"));
            assert_eq!(s.contains("nach Rückfrage"), erwartet);
            for privat in ["98765", "U61723", "LSEETF", "bestätigt"] {
                assert!(!s.contains(privat));
            }
        }
    }

    #[test]
    fn abgleich_ist_keine_freigabe_und_verschweigt_rohtexte() {
        let t = "[2026-12-21T11:17:40Z]";
        let log = format!(
            "{t} Lauf 12-1 · Echtgeld abgleichen · Version {}\n{t} [IBKR-Echt] Technische Abnahme offen. Der Handel bleibt gesperrt.\n{t} [IBKR-Echt] EUNL-Kontrakt · offen · conId 98765 · Primärbörse fehlt · Keine Handelsfreigabe.\n{t} [IBKR-Echt] Fehler · U61723 Kundenpfad\n{t} [IBKR-Echt] Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Bestehende Sperren bleiben erhalten.",
            "a".repeat(40)
        );
        let mut s = String::new();
        protokoll(&mut s, &log, "12-1", &"b".repeat(40));
        assert!(s.contains("Kein Laufnachweis"));
        assert!(s.contains("Technische Abnahme im Lauf offen"));
        assert!(s.contains("Primärbörse fehlt"));
        assert!(s.contains("stimmen überein"));
        assert!(!s.contains("U61723") && !s.contains("98765") && !s.contains("Kundenpfad"));
        s.clear();
        protokoll(&mut s, &log, "12-2", "unbekannt");
        assert!(!s.contains("stimmen überein"));
    }

    #[test]
    fn nur_eindeutige_kontraktmeldung_zaehlt() {
        let ok = "bestätigt · IE00B4L5Y983 · EUR · IBIS2 · conId 456 · nach Rückfrage · Keine Handelsfreigabe.";
        assert!(eunl(ok).contains("nur nach Rückfrage"));
        assert!(eunl(ok).ends_with("IBIS2 bestätigt"));
        for z in [
            ok.replace("IBIS2", "FREMD"),
            ok.replace("456", "0"),
            ok.replace("EUR", "USD"),
        ] {
            assert!(!eunl(&z).ends_with("IBIS2 bestätigt"));
        }
    }
}

#[cfg(test)]
#[test]
fn rueckfrage_und_abweichende_primaerboerse_bleiben_offen() {
    for (grund, erwartet) in [
        (
            "Primärbörse fehlt · Rückfrage meldet andere conId.",
            "abweichender Kontraktkennung",
        ),
        (
            "Primärbörse fehlt · Rückfrage ergab 0 Treffer.",
            "ohne Treffer",
        ),
        (
            "Primärbörse fehlt · Rückfrage ergab 2 Treffer.",
            "nicht eindeutig",
        ),
        (
            "Primärbörse LSEETF · Xetra als Handelsplatz gemeldet ja",
            "nur als Handelsplatz",
        ),
        (
            "Primärbörse LSEETF · Xetra als Handelsplatz gemeldet nein",
            "nicht als Handelsplatz",
        ),
    ] {
        let befund = eunl(&format!(
            "offen · conId 98765 · {grund} · Keine Handelsfreigabe."
        ));
        assert!(befund.contains(erwartet));
        assert!(!befund.contains("bestätigt") && !befund.contains("98765"));
    }
}

#[cfg(test)]
#[test]
fn papierlauf_nur_zugeordnet_und_ohne_rohdaten() {
    let t = "[2026-12-21T11:17:40Z]";
    let log = format!(
        "{t} Lauf 12-1 · IBKR-Papierproben automatisch prüfen · Version {}\n{t} [IBKR-Papier] EUNL-Primärbörse fehlt.",
        "a".repeat(40)
    );
    let mut s = String::new();
    papierlog(&mut s, &log, "12-1");
    assert!(s.contains("EUNL-Primärbörse fehlt"));
    s.clear();
    papierlog(&mut s, &log, "12-2");
    assert!(!s.contains("EUNL"));
    s.clear();
    papierlog(&mut s, &format!("{log} DU12345"), "12-1");
    assert!(!s.contains("DU12345") && !s.contains("EUNL"));
}

#[cfg(test)]
#[test]
fn papierlauf_unterscheidet_basis_und_leerstand_ohne_freitext() {
    let t = "[2026-12-08T09:00:00Z]";
    let kopf = format!(
        "{t} Lauf 12-1 · IBKR-Papierproben automatisch prüfen · Version {}",
        "a".repeat(40)
    );
    let ausgabe = |grund: &str| {
        let mut s = String::new();
        let log = format!("{kopf}\n{t} [IBKR-Papier] {grund}\n{t} Lauf abgebrochen.");
        papierlog(&mut s, &log, "12-1");
        s
    };
    for grund in [
        "Kein datierter EUR-Abrechnungssaldo für heute.",
        "Verfügbare EUR-Mittel fehlen.",
        "Kontosummen haben sich während des EUR-Abrechnungstests geändert.",
        "Gateway meldet Konto noch nicht bereit",
    ] {
        assert!(ausgabe(grund).contains(&format!("Papierlauf · {grund}\n")));
        let fremd = ausgabe(&format!("{grund} DU12345 321.00"));
        assert!(fremd.contains("nur im lokalen Papierprotokoll"));
        assert!(!fremd.contains(grund) && !fremd.contains("DU12345") && !fremd.contains("321.00"));
    }
    let doppelt = "Basissaldo als BASE mehrfach mit gleichem Betrag gemeldet.";
    for (grund, kurz) in [
        (doppelt, "gleicher BASE-Saldo mehrfach gemeldet"),
        (
            "Basissaldo als BASE mit widersprüchlichen Beträgen gemeldet.",
            "widersprüchliche BASE-Salden",
        ),
        (
            "Automatisch belegte Basiswährung nicht erneut bestätigt.",
            "EUR-Basis nicht erneut bestätigt",
        ),
        (
            "Papierverbindung vor Abschluss der Leerstandsprüfung beendet.",
            "Papierverbindung beendet",
        ),
        ("Papierkonto enthält Positionen.", "Positionen vorhanden"),
        (
            "Papierkonto enthält offene Orders.",
            "offene Orders vorhanden",
        ),
        (
            "Papierkonto enthält Positionen und offene Orders.",
            "Positionen und offene Orders vorhanden",
        ),
        (
            "Papierkonto oder Leerstand nicht bestätigt.",
            "Papierkonto oder Leerstand unklar",
        ),
    ] {
        assert!(ausgabe(grund).contains(&format!("Papierlauf · {kurz}\n")));
    }
    let unbekannt = ausgabe(&format!("{doppelt} DU12345 321.00"));
    assert!(unbekannt.contains("nur im lokalen Papierprotokoll"));
    assert!(
        !unbekannt.contains("BASE")
            && !unbekannt.contains("DU12345")
            && !unbekannt.contains("321.00")
    );
}
