//! Nur die Anzeige. Aus Auftragserfolg folgt keine bestätigte Aktivierung.
use crate::{
    aktualisierung::Phase,
    seiten::UpdateSperre,
    update_angebot::Freigabe,
    werkbank::{Anlass, Art, Auftrag, Dienst, Frueher, Zustand},
};
use depot_kern::Zeitpunkt;
use depot_lage::{html::maskiere, zeit_text};
use std::fmt::Write as _;

const UPDATE: &str = "/einrichtung#update";
const LAUF: &str = "/papier/#taetigkeit";

#[derive(Default)]
pub(super) struct Anzeige {
    pub schritt: String,
    pub links: String,
    pub anzahl: usize,
    pub verlauf: String,
    pub angebot: String,
    pub takt: &'static str,
    pub abschluss: u64,
}

impl Anzeige {
    fn melde(&mut self, id: &str, art: &str, titel: &str, text: &str, ziel: &str) {
        self.anzahl = self.anzahl.saturating_add(1);
        let _ = write!(
            self.links,
            r#"<a id="tafel-lauf-{0}" data-meldung="lauf-{0}" data-signal="{art}" href="{1}"><b>{2}</b><span>{3}</span><small>Details ansehen ›</small></a>"#,
            maskiere(id),
            maskiere(ziel),
            maskiere(titel),
            maskiere(text)
        );
    }
}

fn wichtig(art: Art, anlass: Anlass) -> bool {
    anlass == Anlass::Hand
        || matches!(
            art,
            Art::Update | Art::IbkrEchtAbgleich | Art::IbkrEchtWiederanlauf | Art::IbkrPapierproben
        )
}

fn update_phase(a: &Auftrag) -> &'static str {
    // Nur bekannte Phasen, keine Protokollinhalte in den Kopf übernehmen.
    for zeile in a.protokoll.iter().rev() {
        if zeile.starts_with("[Update] Gate im Prüfordner") {
            return "Programm und Tests werden geprüft.";
        }
        if zeile.starts_with("[Update] Kopie von ") {
            return "Prüfkopie wird erstellt.";
        }
        if zeile.starts_with("[Update] git fetch ") {
            return "Programmstand wird abgerufen.";
        }
    }
    "Installation läuft. Bitte nicht erneut starten."
}

fn update(d: &Dienst, z: &Zustand, b: &mut Anzeige) {
    if let Some(sperre) = crate::update_sperre(d, z) {
        let (art, text) = match sperre {
            UpdateSperre::Neustart => ("arbeit", "Der Dienst startet neu."),
            UpdateSperre::Probe => ("arbeit", "Abschlussprüfung läuft. Aktivierung noch offen."),
            UpdateSperre::Unbestaetigt => ("frage", "Neustart noch nicht bestätigt. Bitte prüfen."),
            UpdateSperre::NichtPruefbar | UpdateSperre::BestaetigungFehlgeschlagen(_) => (
                "fehler",
                "Aktivierung ungeklärt. Bitte prüfe das Dienstfenster.",
            ),
        };
        b.melde("wechsel", art, "Update", text, UPDATE);
    } else if z.neustart {
        b.melde("wechsel", "arbeit", "Update", "Neustart steht aus.", UPDATE);
    } else if let Some(a) = z.aktive_auftraege().find(|a| a.art == Art::Update) {
        b.melde(
            "installation",
            "arbeit",
            "Update läuft",
            update_phase(a),
            LAUF,
        );
    } else if z.auftrag_stand(Art::Update).is_some() {
        b.melde(
            "installation",
            "arbeit",
            "Update angenommen",
            "Start steht aus.",
            UPDATE,
        );
    } else {
        if let Some(angebot) = z.update_angebot().filter(|a| a.passt(d.version.as_deref())) {
            let status = d.update_freigabe(z);
            b.angebot = format!("{}-{status:?}", angebot.neu);
            match status {
                Freigabe::Wartet=>b.melde("pakete","frage","Windows wartet auf Dich","Prüfe die Softwarepakete im Windows-Dialog. Bei verdecktem Fenster hilft Alt + Tab.",UPDATE),
                Freigabe::Fehler=>b.melde("pakete","fehler","Paketfreigabe fehlgeschlagen","Prüfe den Update-Stand.",UPDATE),
                _=>{}
            }
        }
        if z.update_meldung.as_ref().is_some_and(|(fehler, _)| *fehler) {
            b.melde(
                "fehler",
                "fehler",
                "Update prüfen",
                "Kein bestätigter Abschluss. Öffne den Update-Verlauf.",
                UPDATE,
            );
        }
    }
}

fn ergebnis(z: &Zustand, a: &Auftrag) -> (&'static str, &'static str) {
    if a.art == Art::Update {
        if let Some(e) = z
            .update_ergebnisse
            .iter()
            .rev()
            .find(|e| e.lauf == a.kennung)
        {
            return match e.phase {
                Phase::Bestaetigt => ("fertig", "Aktivierung bestätigt"),
                Phase::Rueckfall => ("fehler", "Zurückgesetzt · alter Stand aktiv"),
                Phase::Probe => ("arbeit", "Aktivierung noch offen"),
            };
        }
        if let Some(pause) = a.update_pause {
            return ("hinweis", pause.ergebnis().1);
        }
        if a.erfolg == Some(true) {
            return ("hinweis", "Keine bestätigte Aktivierung für diesen Lauf");
        }
    }
    match (a.frueher, a.erfolg) {
        (Frueher::Unterbrochen, _) | (_, None) => ("hinweis", "Abschluss ungeklärt"),
        (_, Some(false)) => ("fehler", "Auftrag fehlgeschlagen"),
        (_, Some(true)) => ("fertig", "Auftrag abgeschlossen"),
    }
}

// Nur den Börsenplan aus dem vorhandenen Stand lesen. Kein zusätzlicher Journalabruf.
fn schritt(z: &Zustand, jetzt: Zeitpunkt) -> String {
    if let Some(a) = z.aktive_auftraege().next() {
        return format!("Läuft · {}", a.art.name());
    }
    if let Some(a) = z.warteschlange.front() {
        return format!("Vorgemerkt · {}", a.art.name());
    }
    if z.neuro_wartet().is_some() {
        return "Warte auf die Antwort des Beraters".into();
    }
    if !z.zeitplan.an {
        return "Zeitplan aus".into();
    }
    if let Some((tag, h, m, ..)) = crate::ortszeit(jetzt)
        && let Some((art, datum, uhr)) =
            crate::betriebskopf::naechste_laeufe(z, tag, Some((h, m)), None)
                .first()
                .copied()
    {
        return format!(
            "Börsenplan · {} · {} um {} Uhr",
            art.name(),
            depot_lage::datum_text(datum),
            crate::zeitplan::uhrzeit_text(uhr)
        );
    }
    "Nächster Termin offen".into()
}

pub(super) fn lesen(d: &Dienst, jetzt: Zeitpunkt, frei: bool) -> Anzeige {
    let mut b = Anzeige::default();
    if crate::desktopdialog::wartet(d) {
        b.melde(
            "fenster",
            "frage",
            "Windows wartet auf Dich",
            "Prüfe das offene Fenster am Rechner. Mit Alt + Tab kannst du es finden.",
            "/aufgaben",
        );
    }
    let z = d.sperre();
    b.takt = if z.aktive_auftraege().next().is_some() || z.neuro_wartet().is_some() {
        "lauf"
    } else if z.automatik_status() == "an" && z.verlauf_vermerkfehler.is_none() && !z.neustart {
        "zyklus"
    } else {
        ""
    };
    if let Some(a) = z.verlauf.front()
        && ergebnis(&z, a).0 == "fertig"
        && a.frueher == Frueher::Nein
    {
        b.abschluss = a.nr;
    }
    update(d, &z, &mut b);
    for a in z
        .aktive_auftraege()
        .filter(|a| a.art != Art::Update && wichtig(a.art, a.anlass))
    {
        b.melde(a.art.kurz(), "arbeit", a.art.name(), "Auftrag läuft.", LAUF);
    }
    for a in z
        .warteschlange
        .iter()
        .filter(|a| a.art != Art::Update && wichtig(a.art, a.anlass))
    {
        b.melde(
            a.art.kurz(),
            "arbeit",
            a.art.name(),
            "Angenommen · wartet auf Start.",
            LAUF,
        );
    }
    for a in z
        .verlauf
        .iter()
        .filter(|a| wichtig(a.art, a.anlass))
        .take(8)
    {
        let (art, text) = ergebnis(&z, a);
        let zeit = z
            .update_ergebnisse
            .iter()
            .rev()
            .find(|e| a.art == Art::Update && e.lauf == a.kennung)
            .map_or_else(|| a.ende.unwrap_or(a.start), |e| e.zeit);
        let ziel = if a.art == Art::Update {
            UPDATE.to_owned()
        } else {
            format!("/protokoll?lauf={}", maskiere(&a.kennung))
        };
        if b.verlauf.is_empty()
            && b.anzahl == 0
            && jetzt
                .sekunden_seit(zeit)
                .is_some_and(|s| (0..60).contains(&s))
        {
            b.melde("ergebnis", art, a.art.name(), text, &ziel);
        }
        let _ = write!(
            b.verlauf,
            r#"<li><a href="{ziel}"><time>{}</time> · {} · {text}</a></li>"#,
            zeit_text(zeit),
            maskiere(a.art.name())
        );
    }
    if frei && b.anzahl == 0 {
        b.schritt = schritt(&z, jetzt);
    }
    b
}
