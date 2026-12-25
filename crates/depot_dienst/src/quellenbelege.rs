//! Journalstand einmal beim Seitenaufbau, außerhalb der Dienstsperre.
//! Unveränderte Daten können bei neueren Abrufen ohne neuen Beleg bleiben.
use crate::werkbank::Dienst;
use depot_journal::Journal;
use depot_kern::{Datum, Zeitpunkt};
use depot_lage::{datum_text, html::maskiere, zeit_text};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(super) fn anzeige(d: &Dienst, jetzt: Zeitpunkt) -> String {
    let pfad = d.wurzel.join("daten/journal.txt");
    let belege = Journal::pruefe_lesend_begrenzt(&pfad, 32 * 1024 * 1024, |stand| {
        let mut kurse = BTreeMap::new();
        for k in stand.kurse() {
            let eintrag = kurse
                .entry(k.quelle())
                .or_insert((k.kurs().handelstag(), k.abruf()));
            *eintrag = (*eintrag).max((k.kurs().handelstag(), k.abruf()));
        }
        let mut termine = BTreeMap::new();
        for t in stand.termine() {
            let zeit = termine.entry(t.quelle()).or_insert(t.abruf());
            *zeit = (*zeit).max(t.abruf());
        }
        let mut meldungen = BTreeMap::new();
        for n in stand.nachrichten() {
            let eintrag = meldungen.entry(n.quelle()).or_insert((n.zeit(), n.abruf()));
            *eintrag = (*eintrag).max((n.zeit(), n.abruf()));
        }
        let mut s = String::new();
        for (quelle, (tag, abruf)) in kurse {
            zeile(&mut s, "Kurs", quelle, Some(tag), abruf);
        }
        for (quelle, abruf) in termine {
            zeile(&mut s, "Termin", quelle, None, abruf);
        }
        for (quelle, (zeit, abruf)) in &meldungen {
            zeile(&mut s, "Meldung", quelle, zeit.frankfurt_tag(), *abruf);
        }
        if !meldungen.contains_key(depot_kern::quelle::QUELLE_SEC) {
            s.push_str(
                "<tr><td>SEC</td><td colspan=\"2\">Keine Meldung im Journal belegt</td></tr>",
            );
        }
        s
    });
    let stand = zeit_text(jetzt);
    let mut html = format!(
        "<details id=\"quellenbelege\"><summary>Jüngste Belege je Quelle · Stand beim Öffnen {stand}</summary>"
    );
    if let Ok(zeilen) = belege {
        let _ = write!(
            html,
            "<p>Ein erfolgreicher Abruf ohne neue Daten erzeugt nicht immer einen Beleg. Für Termine steht hier der Abruf der letzten Änderung.</p><div class=\"breit\"><table><thead><tr><th>Quelle</th><th>Kurstag oder Meldedatum</th><th>Abruf zum Beleg</th></tr></thead><tbody>{zeilen}</tbody></table></div>"
        );
    } else {
        html.push_str("<p>Das Journal ist gerade nicht lesbar.</p>");
    }
    html.push_str("</details>");
    html
}

fn zeile(s: &mut String, art: &str, quelle: &str, tag: Option<Datum>, abruf: Zeitpunkt) {
    let _ = write!(
        s,
        "<tr><td>{art} · {}</td><td>{}</td><td>{}</td></tr>",
        maskiere(quelle),
        tag.map_or_else(|| "–".into(), datum_text),
        zeit_text(abruf)
    );
}
