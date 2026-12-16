//! Lesemarke und Aufgaben sind unabhängig. Der Browser speichert nur die letzte
//! ausdrücklich bestätigte Nummer. Keine Journaltexte oder Kontonummern ausgeben.
use super::{Dienst, Umwelt, instrumente::journal};
use depot_journal::{
    Art, Stand,
    bereich::{Bereich, Echt},
    ki_einstellungen::KiKontobereich,
};
use depot_kern::{Zeitpunkt, abdruck::sha256_hex};
use std::fmt::Write as _;

fn titel(art: Art) -> Option<&'static str> {
    Some(match art {
        Art::PapierHalt => "Papierhandel angehalten",
        Art::PapierFreigabe => "Papierhandel freigegeben",
        Art::NotbremseFreigabe => "Notbremse zurückgesetzt",
        Art::Auftrag => "Auftrag vorbereitet",
        Art::Stopp => "Ausführung mit Schutz-Stopp",
        Art::Zustand => "Auftragsstand aktualisiert",
        Art::Beobachtung => "Beobachtung erfasst",
        Art::Begruendung => "Begründung hinterlegt",
        Art::Topf => "Bestand erfasst",
        Art::TopfUmbuchung => "Betrag umgebucht",
        Art::Ausstiegsabgleich => "Ausstieg abgeglichen",
        Art::IbkrPilot => "IBKR-Probekauf abgeglichen",
        Art::EchtVersand => "Echtgeldversand begonnen",
        Art::EchtAbgleich => "Echtkonto abgeglichen",
        Art::Abschluss => "Tag abgeschlossen",
        Art::Vorbereitung => "Vorbereitung gesichert",
        Art::IbkrPapierStart => "Anfangsbestand bestätigt",
        Art::IbkrPapierGeldbewegung => "Geldbewegung gebucht",
        Art::Kapitalmassnahme => "Kapitalmaßnahme verbucht",
        Art::Jahresrahmen => "Jahresrahmen geändert",
        Art::KiAbrechnung => "KI-Kosten gebucht",
        Art::KiAufruf => "KI-Aufruf belegt",
        Art::Ki => "KI-Kosten reserviert",
        Art::NeuroErgebnis => "NeuroSchlopf-Ergebnis gespeichert",
        Art::Aufloesung => "Prognose ausgewertet",
        Art::Weltprognose => "Prognose festgehalten",
        Art::Lehre => "Lernergebnis festgehalten",
        Art::Nachricht => "Nachricht eingegangen",
        Art::Termin => "Termin erfasst",
        Art::Kurs => "Kurs abgerufen",
        Art::RssAbruf
        | Art::Format
        | Art::Abrechnungstag
        | Art::Wissensstichtag
        | Art::KiBudget
        | Art::KiGrenzen => return None,
    })
}

fn zugeordnet(s: &Stand, art: Art, text: &str, nr: &mut usize, echt: bool) -> bool {
    let buchung = match art {
        Art::Ki => {
            let n = *nr;
            *nr = nr.saturating_add(1);
            Some(n)
        }
        Art::KiAufruf | Art::KiAbrechnung => text.split(';').next().and_then(|n| n.parse().ok()),
        Art::NeuroErgebnis => {
            depot_journal::neurofrage::NeuroErgebnis::lies(text).map(|e| e.buchung)
        }
        _ => return true,
    };
    buchung.and_then(|n| s.ki().buchungsbereich(n))
        == Some(if echt {
            KiKontobereich::Echt
        } else {
            KiKontobereich::Papier
        })
}

#[derive(PartialEq, Eq)]
struct Zeile {
    titel: &'static str,
    tag: Option<depot_kern::Datum>,
    nr: usize,
    anzahl: usize,
}
fn streifen(
    stand: &Stand,
    zeilen: &[(Art, String)],
    echt: bool,
    konto: &str,
    bis: usize,
) -> String {
    let mut folge = std::collections::VecDeque::<Zeile>::new();
    let mut bezug = None;
    let mut buchung = 0;
    let mut vorher = None;
    for (i, (art, text)) in zeilen.iter().take(bis).enumerate() {
        let tag = super::journal::datum(*art, text, &mut bezug, stand);
        let Some(titel) = titel(*art) else { continue };
        if !zugeordnet(stand, *art, text, &mut buchung, echt) {
            continue;
        }
        let nr = i.saturating_add(1);
        if let Some(letzte) = folge.front_mut()
            && letzte.titel == titel
            && letzte.tag == tag
            && letzte.nr.saturating_add(1) == nr
        {
            letzte.nr = nr;
            letzte.anzahl = letzte.anzahl.saturating_add(1);
        } else {
            folge.push_front(Zeile {
                titel,
                tag,
                nr,
                anzahl: 1,
            });
            if folge.len() > 40 {
                vorher = folge.pop_back().map(|z| z.nr);
            }
        }
    }
    let Some(erste) = folge.front() else {
        return "Noch keine Einträge.".into();
    };
    let ende = erste.nr;
    let anker = sha256_hex(format!("{echt}/{konto}/{:?}", zeilen.first()).as_bytes());
    let mut html = format!(r#"<div data-streifen="{anker}" data-bis="{ende}"><ol>"#);
    for z in folge {
        let tag = z
            .tag
            .map_or_else(String::new, |t| format!("{} · ", depot_lage::datum_text(t)));
        let n = if z.anzahl > 1 {
            format!(" × {}", z.anzahl)
        } else {
            String::new()
        };
        let _ = write!(
            html,
            r#"<li data-nr="{}"><span>#{}</span><span>{tag}{}{n}</span></li>"#,
            z.nr, z.nr, z.titel
        );
    }
    html.push_str("</ol>");
    if let Some(n) = vorher {
        let _ = write!(
            html,
            r#"<button type="button" data-frueher="{n}">Ältere Einträge</button>"#
        );
    }
    let _ = write!(
        html,
        r#"<button id="gelesen" type="button" data-gelesen="{ende}">Bis #{ende} gelesen</button><output aria-live="polite"></output></div>"#
    );
    html
}

pub(crate) fn html(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, abfrage: &str) -> String {
    let (profil, bis) = abfrage
        .split_once("&bis=")
        .map_or((abfrage, None), |(p, b)| (p, b.parse::<usize>().ok()));
    let (name, echt, konto) = match profil {
        "profil=echt" => (
            "Echtgeld",
            true,
            Bereich::<Echt>::laden(&d.wurzel.join("daten"))
                .ok()
                .flatten()
                .map(|b| b.konto().to_owned()),
        ),
        "profil=papier" => ("Papiergeld", false, crate::ibkr_papier::konto(d)),
        _ => return "Bereich ungeklärt".into(),
    };
    let lesen = || {
        journal(d, echt, |s, z| {
            streifen(
                s,
                z,
                echt,
                konto.as_deref().unwrap_or(""),
                bis.unwrap_or(z.len()),
            )
        })
        .unwrap_or_else(|| "OFFEN · Kein bestätigtes Journal verfügbar.".into())
    };
    let inhalt = if bis.is_some() {
        lesen()
    } else {
        crate::anzeige::baustein(
            d,
            jetzt,
            if echt {
                |s| &mut s.echt.chronik
            } else {
                |s| &mut s.papier.chronik
            },
            true,
            lesen,
        )
        .unwrap_or_else(|| "Journal wird aktualisiert …".into())
    };
    let aufgaben = crate::aufgaben::fuer_chronik(d, u, jetzt, name);
    format!(
        r#"{}<div class="streifen"><b>{name} · Neueste zuerst</b>{aufgaben}{inhalt}</div>"#,
        crate::seiten::marke(&d.start)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn abgrenzung_auf_angezeigte_nummer() {
        let s = Stand::default();
        let z = vec![
            (Art::Beobachtung, "2026-03-26;geheim".into()),
            (Art::Beobachtung, "2026-03-26;neu".into()),
        ];
        let vor = streifen(&s, &z, false, "DU123456", 1);
        let nach = streifen(&s, &z, false, "DU123456", 2);
        assert!(vor.contains("Bis #1 gelesen") && !vor.contains("#2"));
        assert!(nach.contains("Bis #2 gelesen") && nach.contains("× 2"));
        assert!(!vor.contains("geheim") && !vor.contains("DU123456"));
        assert_ne!(vor, streifen(&s, &z, true, "DU123456", 1));
        assert_ne!(vor, streifen(&s, &z, false, "DU234567", 1));
    }
}
