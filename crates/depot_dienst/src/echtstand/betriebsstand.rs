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
    s.push_str("\n2. Letzter Echtabgleich · gefiltertes Laufprotokoll\n");
    abgleich(&mut s, d, stand);
    s.push_str("\n3. Lokale Modelle\n");
    s.push_str(&crate::lokale_ki::betriebsstand(d, jetzt));
    s.push_str(&crate::neuroschlopf::betriebsstand(d, jetzt));
    s
}

fn echt(s: &mut String, d: &Dienst, jetzt: Zeitpunkt) {
    let b = match Bereich::<Echt>::laden(&d.wurzel.join("daten")) {
        Ok(Some(b)) => b,
        Ok(None) => return s.push_str("Kein Echtkonto zugeordnet.\n"),
        Err(_) => return s.push_str("Echtkonto nicht lesbar.\n"),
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
            eunl(befund)
        } else if text
            == "Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Bestehende Sperren bleiben erhalten."
        {
            "Bargeld, Bestände und gemeldete Ausführungen stimmen überein. Sperren bleiben erhalten."
        } else if text.starts_with("Technische Abnahme offen.") {
            "Technische Abnahme im Lauf offen."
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

fn eunl(text: &str) -> &'static str {
    let befund = text
        .strip_suffix(" · Keine Handelsfreigabe.")
        .unwrap_or_default();
    if let Some(rest) = befund.strip_prefix("bestätigt · IE00B4L5Y983 · EUR · ")
        && let Some((platz, id)) = rest.split_once(" · conId ")
        && id
            .strip_suffix(" · nach Rückfrage")
            .unwrap_or(id)
            .parse::<i32>()
            .is_ok_and(|n| n > 0)
    {
        return match platz {
            "IBIS" => "EUNL · IE00B4L5Y983 · EUR · IBIS bestätigt",
            "IBIS2" => "EUNL · IE00B4L5Y983 · EUR · IBIS2 bestätigt",
            _ => "EUNL · Primärbörse nicht bestätigt",
        };
    }
    if befund.contains("Rückfrage fehlgeschlagen") {
        "EUNL · Rückfrage fehlgeschlagen"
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
        assert!(s.contains("Primärbörse oder Kontraktkennung offen"));
        assert!(s.contains("stimmen überein"));
        assert!(!s.contains("U61723") && !s.contains("98765") && !s.contains("Kundenpfad"));
        s.clear();
        protokoll(&mut s, &log, "12-2", "unbekannt");
        assert!(!s.contains("stimmen überein"));
    }

    #[test]
    fn nur_eindeutige_kontraktmeldung_zaehlt() {
        let ok = "bestätigt · IE00B4L5Y983 · EUR · IBIS2 · conId 456 · nach Rückfrage · Keine Handelsfreigabe.";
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
