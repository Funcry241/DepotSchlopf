//! Lesende Kurzansicht. Derselbe bestätigte Depotstand wie auf der Übersicht.
use crate::{Dienst, Umwelt, depotseite::Kurz, seiten::Betriebsprofil};
use depot_kern::{Cent, Zeitbezug, Zeitpunkt};
use depot_lage::{datum_text, html::maskiere, zeit_text};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Lage {
    pub papier: Option<Kurz>,
    pub termin: Option<String>,
    pub verlauf: Vec<i64>,
    vergleich: Option<(String, String)>,
    termine: bool,
    pub(super) lesefehler: bool,
}
impl Lage {
    pub(super) fn zeitabhaengig(&self) -> bool {
        self.papier.is_some() || self.termin.is_some() || self.termine || self.vergleich.is_some()
    }
}

pub(super) fn lesen(d: &Dienst, jetzt: Zeitpunkt) -> Arc<Lage> {
    crate::anzeige::baustein(
        d,
        jetzt,
        crate::anzeige::Baustein::Lage,
        |s| &mut s.lage,
        true,
        || {
            let papier = crate::depotseite::papier_kurz(d, jetzt);
            let stand = crate::analyse::instrumente::journal(d, false, |s, _| {
                let termine = s.aktuelle_termine();
                (
                    naechster(&termine, jetzt),
                    crate::papiervergleich::kurz(&d.wurzel.join("daten"), s, jetzt),
                    !termine.is_empty() || !s.toepfe().is_empty(),
                )
            });
            let lesefehler = stand.is_none()
                && d.wurzel
                    .join("daten/journal.txt")
                    .try_exists()
                    .unwrap_or(true);
            let (termin, vergleich, termine) = stand.unwrap_or((None, None, true));
            Arc::new(Lage {
                papier,
                termin,
                verlauf: vergleich
                    .as_ref()
                    .map(|a| a.verlauf.clone())
                    .unwrap_or_default(),
                vergleich: vergleich.map(|a| a.kurz),
                termine,
                lesefehler,
            })
        },
    )
    .unwrap_or_default()
}

fn naechster(
    termine: &std::collections::BTreeMap<&str, &depot_journal::TerminBeleg>,
    jetzt: Zeitpunkt,
) -> Option<String> {
    let heute = jetzt.frankfurt_tag()?;
    let t = termine
        .values()
        .copied()
        .filter(|b| b.abruf() <= jetzt)
        .map(depot_journal::TerminBeleg::termin)
        .filter_map(|t| {
            let zeit = t.zeit();
            let tag = zeit.tag()?;
            match zeit {
                Zeitbezug::Tag(_) if tag >= heute => Some((tag, None, t.titel())),
                Zeitbezug::Zeitpunkt(z) if z > jetzt => Some((tag, Some(z), t.titel())),
                _ => None,
            }
        })
        .min()?;
    let wann =
        t.1.map_or_else(|| format!("{} · Uhrzeit offen", datum_text(t.0)), zeit_text);
    Some(format!("{wann} · {}", t.2))
}

pub(super) fn ansicht(hier: &str, profil: Option<Betriebsprofil>) -> &'static str {
    if hier.contains("einrichtung") {
        "einrichtung"
    } else if hier.contains("neuroschlopf") {
        "neuro"
    } else if hier.contains("gespraeche") {
        "ki"
    } else if hier.contains("aufgaben") {
        "aufgaben"
    } else {
        match profil {
            Some(Betriebsprofil::Papiergeld) => "papier",
            Some(Betriebsprofil::Echtgeld) => "echt",
            None => "beide",
        }
    }
}

fn geld(w: Option<Cent>) -> String {
    w.map_or_else(|| "–".into(), |c| c.to_string())
}

fn depot(k: Option<&Kurz>, art: &str, name: &str) -> String {
    let wert = geld(k.and_then(|k| k.gesamt));
    let tag = geld(k.and_then(|k| k.heute));
    format!(
        r#"<a class="lage-{art}" href="/{art}/depot#teil"><span>{name} · Depotwert</span><strong>{wert}</strong><small>Heute {tag}</small></a>"#
    )
}

fn satz(
    d: &Dienst,
    jetzt: Zeitpunkt,
    seite: &str,
    p: Option<&Kurz>,
    e: Option<&Kurz>,
) -> Option<String> {
    let bilanz = |name: &str, k: Option<&Kurz>| match k.and_then(|k| k.erfolg) {
        Some(w) => format!("{name} seit Start {w}"),
        None => format!("{name} seit Start noch offen"),
    };
    Some(match seite {
        "neuro" => crate::neuroschlopf::kurz(d, jetzt)
            .unwrap_or_else(|| "Die erste Thesenprüfung steht aus".into()),
        "ki" => jetzt
            .frankfurt_tag()
            .and_then(|tag| d.gespraechscache.heute(&d.wurzel.join("daten"), tag))
            .map_or_else(
                || "Heutige KI-Aufrufe noch unbelegt".into(),
                |n| format!("KI-Aufrufe heute insgesamt {n}"),
            ),
        "papier" => bilanz("Papiergeld", p),
        "echt" => bilanz("Echtgeld", e),
        "beide" => format!("{} · {}", bilanz("Papiergeld", p), bilanz("Echtgeld", e)),
        "einrichtung" => "Einrichtung".to_owned(),
        "aufgaben" => "Deine nächsten Schritte".to_owned(),
        _ => return None,
    })
}

pub(super) fn html(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, seite: &str) -> Option<String> {
    let lage = lesen(d, jetzt);
    let aufgaben = crate::aufgaben::lesen(d, u, jetzt);
    let echt = crate::echtstand::lesen(d, jetzt);
    aus_stand(d, jetzt, seite, &lage, &echt, &aufgaben)
}

pub(super) fn aus_stand(
    d: &Dienst,
    jetzt: Zeitpunkt,
    seite: &str,
    lage: &Lage,
    echt: &crate::echtstand::Stand,
    aufgaben: &crate::aufgaben::Aufgabenstand,
) -> Option<String> {
    let (papierstand, echtstand) = (lage.papier.as_ref(), echt.kurz.as_ref());
    let text = maskiere(&satz(d, jetzt, seite, papierstand, echtstand)?);
    let papier = depot(papierstand, "papier", "Papiergeld");
    let echt = depot(echtstand, "echt", "Echtgeld");
    let (vorsprung, probe) = lage
        .vergleich
        .as_ref()
        .map_or(("–", "–"), |(v, m)| (v.as_str(), m.as_str()));
    let (art, aufgaben) = aufgaben.lagehinweis();
    Some(format!(
        r#"{echt}{papier}<a class="lage-papier" href="/#papier-weltvergleich"><span>Papier-Zwilling · gegen EUNL</span><strong>{vorsprung}</strong><small>Nach KI-Kosten · {probe}</small></a><p><span>{text}</span><a data-aufgabenstatus="{art}" href="/aufgaben">{aufgaben}</a></p>"#
    ))
}
