//! Eine kurze, aus laufender Arbeit, Sperren und Zeitplänen abgeleitete Betriebsanzeige.

use crate::ib_gateway_start::Anmeldung;
use crate::ibkr_abgleich::Anzeigenstand;
use crate::seiten::UpdateSperre;
use crate::werkbank::{Art, Zustand};
use depot_kern::{Boerse, Datum};

#[derive(Default)]
pub(super) struct Kopf {
    pub(super) gateway_getrennt: bool,
    pub(super) zeitstrahl_sichtbar: bool,
    pub(super) papierabgleich: Anzeigenstand,
    naechster_abgleich: Option<(Datum, (u8, u8))>,
    uhr: Option<(u8, u8)>,
    pub(super) postausgang: Option<&'static str>,
}

impl Kopf {
    pub(super) fn aus(
        anmeldung: Anmeldung,
        papierabgleich: Anzeigenstand,
        stau: Option<bool>,
        naechster_abgleich: Option<(Datum, (u8, u8))>,
        uhr: Option<(u8, u8)>,
        zeitstrahl_sichtbar: bool,
    ) -> Self {
        Self {
            zeitstrahl_sichtbar,
            papierabgleich,
            naechster_abgleich,
            uhr,
            gateway_getrennt: matches!(anmeldung, Anmeldung::Noetig),
            postausgang: match stau {
                Some(true) => Some("Handy-Nachrichten stauen sich."),
                Some(false) => None,
                None => Some("Handy-Versandstatus unbekannt."),
            },
        }
    }
}

fn papierpause(z: &Zustand) -> Option<&'static str> {
    let lage = z.lage.as_ref().filter(|_| !z.lage_veraltet)?;
    match &lage.bild.betrieb {
        depot_lage::Betrieb::EingriffNoetig(_) => {
            Some("Der Papierbetrieb wartet auf deinen Eingriff.")
        }
        depot_lage::Betrieb::Pausiert(_) => Some("Der Papierbetrieb pausiert."),
        _ => None,
    }
}

/// Der erste noch anstehende Termin je Art, nach Frankfurter Sollzeit sortiert.
pub(crate) fn naechste_laeufe(
    z: &Zustand,
    tag: Datum,
    uhr: Option<(u8, u8)>,
    abgleich: Option<(Datum, (u8, u8))>,
) -> Vec<(Art, Datum, (u8, u8))> {
    if !z.zeitplan.an
        || z.neustart
        || z.automatik_fehler().is_some()
        || z.verlauf_vermerkfehler.is_some()
    {
        return Vec::new();
    }
    let morgen_abgelaufen = uhr
        .is_some_and(|uhr| crate::zeitplan::morgen_abgelaufen(&z.zeitplan, tag, uhr, &z.boersen));
    let mut erledigt = z.erledigt;
    for wartend in &z.warteschlange {
        if wartend.anlass == crate::werkbank::Anlass::Zeitplan {
            erledigt.setze(wartend.art, tag);
        }
    }
    let mut laeufe = Vec::new();
    // Bei gleicher Sollzeit hat der Papierabgleich Vorrang in der Anzeige.
    if let Some((datum, zeit)) = abgleich {
        laeufe.push((Art::IbkrAbgleich, datum, zeit));
    }
    for datum in std::iter::successors(Some(tag), |d| crate::zeitplan::tag_danach(*d)).take(8) {
        for (zeit, art, erledigt) in
            crate::zeitplan::geplante_abrufe(z.zeitplan, &erledigt, datum, &z.boersen)
        {
            if erledigt
                || (datum == tag && morgen_abgelaufen && matches!(art, Art::KurseVon(_)))
                || laeufe.iter().any(|(vorhanden, _, _)| *vorhanden == art)
            {
                continue;
            }
            laeufe.push((art, datum, zeit));
        }
    }
    laeufe.sort_by_key(|(_, datum, zeit)| (*datum, *zeit));
    laeufe
}

fn lauf(art: Art) -> &'static str {
    match art {
        Art::Einrichten => "DepotSchlopf richtet das Papierjournal ein.",
        Art::Kurse => "DepotSchlopf holt die jüngsten Börsenkurse.",
        Art::Kursdiagnose => "DepotSchlopf prüft, warum der Kursabruf angehalten wurde.",
        Art::KurseVon(Boerse::Xetra) => "DepotSchlopf holt die Kurse von Xetra.",
        Art::KurseVon(Boerse::Nyse) => "DepotSchlopf holt die Kurse der US-Börsen.",
        Art::Termine => "DepotSchlopf holt die nächsten Börsentermine.",
        Art::Nachrichten => "DepotSchlopf liest die neuesten Schlagzeilen.",
        Art::EstrIndex => "DepotSchlopf holt den Vergleichszins für Bargeld.",
        Art::IbkrPapier => "DepotSchlopf prüft die Verbindung zum Papierkonto.",
        Art::IbkrEchtKontoart => "DepotSchlopf liest die Kontoart am Echt-Gateway.",
        Art::IbkrEchthandel => "DepotSchlopf prüft EUNL für das freigegebene Echtgeldkonto.",
        Art::IbkrEchtWiederanlauf => {
            "DepotSchlopf prüft den Echtauftrag und storniert bei Halt den eigenen Kaufrest."
        }
        Art::IbkrPapierproben => "DepotSchlopf prüft Storno und Füllung im Papierkonto.",
        Art::IbkrEchtAbgleich => {
            "DepotSchlopf vergleicht Bargeld, Positionen und Ausführungen mit dem Echt-Gateway."
        }
        Art::IbkrHistorienprobe => "DepotSchlopf prüft alte Xetra-Kurse am Papier-Gateway.",
        Art::IbkrKursprobe => "DepotSchlopf prüft den verzögerten Kursabruf am Papier-Gateway.",
        Art::IbkrJournal => "DepotSchlopf richtet das Journal für das IBKR-Papierkonto ein.",
        Art::IbkrAbgleich => "DepotSchlopf gleicht das Papierkonto mit IBKR ab.",
        Art::IbkrNeustartVorschau => "DepotSchlopf prüft den Startbestand bei IBKR.",
        Art::IbkrNeustart => "DepotSchlopf richtet das Papierjournal neu ein.",
        Art::IbkrGeldbewegung => "DepotSchlopf prüft die Geldbewegung auf dem Papierkonto.",
        Art::Gemini => "Gemini sortiert die eingegangenen Nachrichten.",
        Art::NeuroFrage => "NeuroSchlopf fragt die Berater nach passenden Belegen.",
        Art::NeuroAbrechnung => "DepotSchlopf verbucht die Kosten der Belegsuche.",
        Art::LokaleKi => "Die lokale KI untersucht Papierbelege.",
        Art::Vorbereiten => "DepotSchlopf bereitet den nächsten Handelstag vor.",
        Art::Wochenrueckschau => "DepotSchlopf schaut mit den Beratern auf die Woche zurück.",
        Art::Modelltest => "DepotSchlopf prüft die gewählten KI-Kombinationen im Papierbereich.",
        Art::Simulation => "DepotSchlopf probiert eine Entscheidung mit den Beratern durch.",
        Art::Papier => "DepotSchlopf berechnet den Handelstag im Papierdepot.",
        Art::Papierdiagnose => "DepotSchlopf prüft den Stand des Papierhandels.",
        Art::Sicherung => "DepotSchlopf sichert deine lokalen Daten.",
        Art::PapierAusgelassen => "Der geplante Papiertag ist ausgefallen.",
        Art::UpdatePruefen => "DepotSchlopf sucht nach einer neuen Version.",
        Art::Update => "DepotSchlopf spielt die neue Version ein.",
    }
}

pub(super) fn taetigkeit(
    z: &Zustand,
    tag: Option<Datum>,
    kurssperre: bool,
    update: Option<&UpdateSperre>,
    kopf: &Kopf,
) -> String {
    let mut aktiv = z.aktive_auftraege();
    if let Some(a) = aktiv.next() {
        let satz = lauf(a.art);
        return if aktiv.next().is_some() {
            format!(
                "{}, während Gemini die Nachrichten sortiert.",
                satz.trim_end_matches('.')
            )
        } else {
            satz.into()
        };
    }
    if z.neustart {
        return "DepotSchlopf bereitet den Neustart vor.".into();
    }
    if let Some(stand) = update {
        return match stand {
            UpdateSperre::Neustart => "DepotSchlopf wartet auf den Neustart.",
            UpdateSperre::Probe => "DepotSchlopf prüft, ob die neue Version läuft.",
            UpdateSperre::Unbestaetigt => {
                "DepotSchlopf wartet auf die Bestätigung der neuen Version."
            }
            UpdateSperre::NichtPruefbar | UpdateSperre::BestaetigungFehlgeschlagen(_) => {
                "Neustart noch nicht bestätigt."
            }
        }
        .into();
    }
    if kopf.gateway_getrennt {
        return "Der Papierabruf wartet auf die Verbindung zum IB Gateway.".into();
    }
    if kurssperre {
        return "Kursabruf angehalten.".into();
    }
    if z.automatik_fehler().is_some() {
        return "Der Zeitplan wartet, bis der gespeicherte Stand wieder lesbar ist.".into();
    }
    if !z.warteschlange.is_empty() {
        return "Der nächste Auftrag wartet.".into();
    }
    let hinweis = papierpause(z);
    if !z.zeitplan.an {
        return hinweis.unwrap_or("Der Zeitplan ist aus.").into();
    }
    if z.verlauf_vermerkfehler.is_some() {
        return hinweis
            .unwrap_or("Der Zeitplan wartet auf das letzte Ergebnis.")
            .into();
    }
    let Some(tag) = tag else {
        return hinweis
            .unwrap_or("DepotSchlopf wartet auf eine eindeutige Ortszeit für den Zeitplan.")
            .into();
    };
    if kopf.zeitstrahl_sichtbar {
        return hinweis.unwrap_or_default().into();
    }
    let plan = naechste_laeufe(z, tag, kopf.uhr, kopf.naechster_abgleich)
        .into_iter()
        .next();
    match plan {
        Some((art, datum, uhr)) => {
            let naechster = match art {
                Art::KurseVon(Boerse::Xetra) => "den nächsten Kursabruf von Xetra",
                Art::KurseVon(Boerse::Nyse) => "den nächsten Kursabruf der US-Börsen",
                Art::IbkrAbgleich => "den nächsten Papierabgleich mit IBKR",
                _ => "den nächsten Abruf der Börsentermine",
            };
            let voran = hinweis.map_or_else(String::new, |satz| format!("{satz} "));
            format!(
                "{voran}DepotSchlopf wartet auf {naechster} am {} um {} Uhr.",
                depot_lage::datum_text(datum),
                crate::zeitplan::uhrzeit_text(uhr)
            )
        }
        None => hinweis.unwrap_or("Kein Börsenlauf geplant.").into(),
    }
}
