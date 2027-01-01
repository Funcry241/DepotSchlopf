//! Rein lokale Vorprüfung. Die Auswertung hat weder Broker noch Auftragskanal.
use super::{
    Anzeige, Belege, Dienstlauf, Freigabe, Journalstand, Kontoart, Technik, Zeitplan, handelszeit,
};
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;
use std::fmt::Write as _;

pub(super) fn pruefen(b: &Belege, a: &Anzeige, jetzt: Zeitpunkt) -> String {
    let mut s = String::new();
    let kontakt = a.kontakt_bis.is_some_and(|bis| bis >= jetzt) && !b.fehler;
    let lesen = match (&b.plan, b.gateway.lesen, b.gateway.halt, b.fehler) {
        (_, _, true, _) => "Halt oder Sperre prüfen",
        (Zeitplan::Fehler, _, _, _) | (_, _, _, true) | (_, None, _, _) => "nicht sicher prüfbar",
        (Zeitplan::Aus, _, _, _) => "Zeitplan aus",
        (_, Some(false), _, _) => "ausgeschaltet",
        _ => "eingeplant · kein Nachweis eines erfolgreichen Abrufs",
    };
    let person = match a.freigabe {
        Freigabe::Gueltig => "für diese Version gültig",
        Freigabe::Wartet => "nicht bestätigt",
        Freigabe::Faellig => "persönliche Bestätigung ausstehend",
        Freigabe::Schluessel => "Schlüssel einrichten",
    };
    let _ = writeln!(
        s,
        "Leseabgleich · {lesen}\nPersönliche Freigabe · {person}\nHandelsautomatik · {} · {}",
        a.kopf, a.grund
    );
    let punkte = [
        ("Dienst frei", b.lauf == Dienstlauf::Leerlauf),
        ("Lokale Daten lesbar", !b.fehler),
        ("Kein Bereichshalt", !b.gateway.halt && !b.fehler),
        (
            "Automatischer Abgleich und Zeitplan an",
            b.gateway.lesen == Some(true) && b.plan == Zeitplan::An,
        ),
        ("Gatewaykontakt innerhalb von 15 Minuten", kontakt),
        ("Cash-Konto", b.gateway.art == Kontoart::Cash && !b.fehler),
        (
            "Echtjournal abgeschlossen",
            b.journal == Journalstand::Abgeschlossen,
        ),
        (
            "Papierproben mit anschließendem Abgleich",
            b.papier && b.lauf == Dienstlauf::Leerlauf,
        ),
        (
            "Technische v2-Abnahme dieser Version",
            b.technik == Technik::Belegt,
        ),
        ("Persönliche Freigabe", a.freigabe == Freigabe::Gueltig),
        (
            "Auftragsfenster verfügbar",
            b.journal == Journalstand::Abgeschlossen && b.fenster,
        ),
        ("Xetra-Startzeitfenster", handelszeit(jetzt)),
    ];
    let offen = punkte.iter().filter(|(_, ok)| !ok).count();
    let _ = writeln!(
        s,
        "\nLokale Prüfpunkte · {offen} von {} offen",
        punkte.len()
    );
    for (name, ok) in punkte {
        let _ = writeln!(s, "{} · {name}", if ok { "Belegt" } else { "Offen" });
    }
    s
}

pub(super) fn karte(stand: &str, zeit: Zeitpunkt, text: &str, papierlinks: &str) -> String {
    format!(
        r#"<details id="generalprobe"><summary>Generalprobe · nur lesen</summary>
    <p>Momentaufnahme beim Öffnen · {} · Version {}. Keine Order und keine Handelsfreigabe.</p>
    <pre>{}</pre>{papierlinks}
    <p>Der letzte EUNL-Befund ist historisch. Kontrakt, Livekurs, Deckung und Schutzgrenzen müssen vor einer Order erneut geprüft werden.</p>
    <p><a href="/aufgaben#echtweg">Startcheckliste</a> · <a href="/papier/einrichtung#echtgeld-nachweise">Papierproben</a> · <a href="/echt/einrichtung#echt-gateway">Gateway und Abgleich</a> · <a href="/aufgaben/erstfreigabe">Abnahme und Freigabe</a> · <a href="/echt/depot">Auftragsjournal</a></p></details>"#,
        depot_lage::zeit_text(zeit),
        maskiere(stand),
        maskiere(text)
    )
}
