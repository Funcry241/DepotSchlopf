//! Dieselben vier Zeilen in Schaltwarte und Analyseexport.
use depot_lage::papiervergleich::messpaket::Tafel;
use std::fmt::Write as _;

const TITEL: &str = "R2 · Entscheidungen nach 20 Börsentagen";
const HINWEIS: &str = "Ø je Entscheidungstag. Positive Werte sprechen für die erste Alternative. Die vier Werte lassen sich nicht addieren.";
const METHODE: &str = "Erst ab 60 vollständigen Paaren und 20 getrennten Zeitfenstern. Jeder Tag zählt gleich. Für die Einordnung zählen nur überschneidungsfreie Fenster, frühestes Ende zuerst. Ein Hinweis erfordert, dass das angenäherte 95-%-Band dieser Auswahl und der Gesamtmittelwert auf derselben Seite von null liegen. Das ist keine Handelsfreigabe.";

pub(super) fn html(s: &mut String, tafel: &Tafel) {
    let _ = write!(
        s,
        r#"<h4>{TITEL}</h4><table><thead><tr><th>Frage</th><th>Vergleich</th><th class="z">Ergebnis</th><th class="z">Fälle</th><th>Einordnung</th></tr></thead><tbody>"#
    );
    for z in tafel.zeilen() {
        let _ = write!(
            s,
            r#"<tr><th scope="row">{}</th><td>{}</td><td class="z">{}</td><td class="z">{}</td><td>{}</td></tr>"#,
            z.frage, z.vergleich, z.ergebnis, z.faelle, z.einordnung
        );
    }
    let _ = write!(
        s,
        "</tbody></table><p>{HINWEIS}</p><details><summary>Wann ist das Ergebnis belastbar?</summary><p>{METHODE}</p></details>"
    );
}

pub(super) fn bericht(s: &mut String, tafel: &Tafel) {
    let _ = writeln!(
        s,
        "\n### {TITEL}\n\n| Frage | Vergleich | Ergebnis | Fälle | Einordnung |\n|---|---|---:|---:|---|"
    );
    for z in tafel.zeilen() {
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} |",
            z.frage, z.vergleich, z.ergebnis, z.faelle, z.einordnung
        );
    }
    let _ = writeln!(s, "\n{HINWEIS} {METHODE}\n");
}

#[test]
fn vier_fragen_auch_ohne_daten() {
    let t = Tafel::default();
    let mut seite = String::new();
    let mut export = String::new();
    html(&mut seite, &t);
    bericht(&mut export, &t);
    for text in [seite, export] {
        assert_eq!(text.matches("noch zu früh").count(), 4);
        for frage in ["Kaufwahl", "Kaufzeitpunkt", "Verkauf", "Nichtstun"] {
            assert_eq!(text.matches(frage).count(), 1);
        }
    }
}
