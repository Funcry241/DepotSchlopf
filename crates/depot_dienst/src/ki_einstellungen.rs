use depot_journal::bereich::{Bereich, Echt};
use depot_journal::kasse::modelltest::{self, bisher, freigegeben, nachweise};
use depot_journal::ki_einstellungen::{KiBudgetAufteilung, KiBudgetPaket, KiKontobereich};
use depot_journal::{Journal, KiStand, KiZweck, ki_einstellungen};
use depot_kern::gemini::TAGESGRENZE;
use depot_kern::json::zitiere;
use depot_kern::modelle::{
    BeraterEinstellung, KiEinstellungen, MAX_BERATER_AUFRUFE, Modell, Modellwahl, NeuroEmpfaenger,
};
use depot_kern::{BeraterId, Cent, Datum, Preis};
use depot_lage::html::maskiere;
use depot_lage::ki_kostenschaetzung::{AufrufkostenSchaetzung, schaetze};
use std::fmt::Write;

use crate::http::{feld, umleitung};
use crate::werkbank::{Dienst, schreibe_ganz};
use crate::{gemini, seiten};

const KEINE_SCHAETZUNG: &str = "Noch keine belastbare Schätzung";
const BUDGET_SEITE: &str = "/echt/ki-budget";
const BUDGET_BERATER: [(BeraterId, &str, &str); 2] = [
    (BeraterId::Dachs, "Dachs", "dachs"),
    (BeraterId::Maus, "Maus", "maus"),
];
const TAGE: [u64; 3] = [1, 30, 365];
const BERATUNG: &[KiZweck] = &[
    KiZweck::Erstmeinung,
    KiZweck::Zweitmeinung,
    KiZweck::Abstimmung,
    KiZweck::Vorbereitung,
    KiZweck::Simulation,
    KiZweck::Wochenrueckschau,
];

type Schaetzung = Option<(AufrufkostenSchaetzung, bool)>;

#[derive(Default)]
struct Schaubild {
    probe: Option<(usize, Datum)>,
    paket: Option<modelltest::Angebot>,
    belegt: Vec<Modellwahl>,
    dachs: Schaetzung,
    maus: Schaetzung,
    neuro: NeuroKosten,
}

#[derive(Default)]
struct NeuroKosten {
    heute: Option<usize>,
    dachs: Option<AufrufkostenSchaetzung>,
    maus: Option<AufrufkostenSchaetzung>,
}

impl NeuroKosten {
    fn projektion(&self, empfaenger: NeuroEmpfaenger, aufrufe: u64) -> Option<Cent> {
        match empfaenger {
            NeuroEmpfaenger::Aus => Some(Cent::NULL),
            NeuroEmpfaenger::Dachs => self.dachs?.fuer_aufrufe(aufrufe),
            NeuroEmpfaenger::Maus => self.maus?.fuer_aufrufe(aufrufe),
            NeuroEmpfaenger::Beide => {
                let maus = aufrufe.div_ceil(2);
                let dachs = aufrufe.checked_div(2)?;
                self.maus?
                    .fuer_aufrufe(maus)?
                    .checked_add(self.dachs?.fuer_aufrufe(dachs)?)
            }
        }
    }
}

pub(crate) fn speichern(d: &Dienst, formular: &[(String, String)]) -> Vec<u8> {
    let profil = |wer, modell, aufrufe| {
        ki_einstellungen::profil(wer, feld(formular, modell)?, feld(formular, aufrufe)?)
    };
    let limit = |name, maximum| ki_einstellungen::tagesgrenze(feld(formular, name)?, maximum);
    let (Some(dachs), Some(maus), Some(gemini), Some(neuroschlopf)) = (
        profil(BeraterId::Dachs, "dachs-modell", "dachs-aufrufe"),
        profil(BeraterId::Maus, "maus-modell", "maus-aufrufe"),
        limit("gemini-aufrufe", TAGESGRENZE),
        limit("neuro-aufrufe", ki_einstellungen::MAX_NEURO_AUFRUFE),
    ) else {
        return seiten::fehler(400, "Modell, Denktiefe oder Tageslimit ist ungültig.");
    };
    let wahlen = [dachs.auswahl, maus.auswahl];
    if !wahlen.iter().all(|w| bisher(w.modell()))
        && !Journal::pruefe_lesend(&d.wurzel.join("daten/journal.txt"), |s| {
            let belegt = nachweise(s.ki());
            wahlen.iter().all(|&w| freigegeben(w, &belegt))
        })
        .unwrap_or(false)
    {
        return seiten::fehler(
            400,
            "Für dieses Modell und diese Denktiefe fehlt eine bestätigte Abrechnung.",
        );
    }
    let neuro_empfaenger = feld(formular, "neuro-empfaenger").map(NeuroEmpfaenger::lies);
    if matches!(neuro_empfaenger, Some(None)) {
        return seiten::fehler(400, "Die Empfängerauswahl für NeuroSchlopf ist ungültig.");
    }
    let mut zustand = d.sperre();
    if zustand.neustart || zustand.auftrag_stand(crate::Art::Update).is_some() || d.update_offen() {
        return seiten::fehler(409, "Speichere die KI-Einstellungen nach dem Update.");
    }
    if zustand.auftrag_stand(crate::Art::Simulation).is_some()
        || zustand.auftrag_stand(crate::Art::Modelltest).is_some()
    {
        return seiten::fehler(
            409,
            "Speichere die KI-Einstellungen nach der Simulation oder dem Modelltest.",
        );
    }
    let daten = d.wurzel.join("daten");
    let e = KiEinstellungen {
        dachs,
        maus,
        gemini,
        neuroschlopf,
        neuro_empfaenger: neuro_empfaenger.flatten().unwrap_or_else(|| {
            ki_einstellungen::lesen(&daten)
                .unwrap_or_default()
                .neuro_empfaenger
        }),
    };
    if schreibe_ganz(
        &ki_einstellungen::pfad(&daten),
        &ki_einstellungen::als_text(e),
    )
    .is_err()
    {
        return seiten::fehler(500, "KI-Einstellungen konnten nicht gespeichert werden.");
    }
    zustand.lage_veraltet = true;
    umleitung("/papier/einrichtung?m=ki_einstellungen_gespeichert#ki-einstellungen")
}

fn schaetzung(
    stand: &KiStand,
    anbieter: &str,
    auswahl: Modellwahl,
) -> Option<(AufrufkostenSchaetzung, bool)> {
    let modell = auswahl.modell();
    let wer = modell.berater();
    let vergleich = |tiefe| schaetze(stand, wer, anbieter, modell.kennung(), tiefe, BERATUNG);
    vergleich(Some(auswahl.denktiefe()))
        .map(|wert| (wert, false))
        .or_else(|| {
            (auswahl == Modellwahl::standard(wer))
                .then(|| vergleich(None).map(|wert| (wert, true)))
                .flatten()
        })
}

fn auswerten(stand: &KiStand, e: KiEinstellungen, tag: Option<Datum>) -> Schaubild {
    let neuro_schaetzung = |wer, anbieter, auswahl: Modellwahl| {
        schaetze(
            stand,
            wer,
            anbieter,
            auswahl.modell().kennung(),
            Some(auswahl.denktiefe()),
            &[KiZweck::Neurofrage],
        )
    };
    let belegt = nachweise(stand);
    Schaubild {
        paket: tag.and_then(|t| modelltest::sammelangebot(stand, t, &belegt)),
        probe: tag.map(|t| (stand.buchungen().len(), t)),
        belegt,
        dachs: schaetzung(stand, "anthropic", e.dachs.auswahl),
        maus: schaetzung(stand, "openai", e.maus.auswahl),
        neuro: NeuroKosten {
            heute: tag.map(|tag| {
                stand
                    .neurofragen()
                    .iter()
                    .filter(|v| v.datum == tag)
                    .count()
            }),
            dachs: neuro_schaetzung(BeraterId::Dachs, "anthropic", e.dachs.auswahl),
            maus: neuro_schaetzung(BeraterId::Maus, "openai", e.maus.auswahl),
        },
    }
}

fn zahlenfeld(s: &mut String, id: &str, name: &str, anzahl: usize, maximum: usize) {
    let _ = write!(
        s,
        "<input aria-label=\"{name} Aufrufe pro Tag\" type=\"number\" name=\"{id}\" min=\"0\" max=\"{maximum}\" step=\"1\" value=\"{anzahl}\" required>"
    );
}

fn geldwerte(aufrufe: usize, kosten: impl Fn(u64) -> Option<Cent>) -> Option<[String; 3]> {
    let [tag, monat, jahr] = TAGE.map(|tage| {
        let gesamt = u64::try_from(aufrufe).ok()?.checked_mul(tage)?;
        let cent = if gesamt == 0 {
            Cent::NULL
        } else {
            kosten(gesamt)?
        };
        if cent == Cent::NULL {
            Some("0 €".to_owned())
        } else {
            Some(format!("{} €", Preis::aus_cent(cent)?.euro_text()))
        }
    });
    Some([tag?, monat?, jahr?])
}

fn geldzeile(s: &mut String, werte: Option<[String; 3]>) {
    let unbekannt = werte.is_none();
    for wert in werte.unwrap_or_default() {
        let verborgen = if unbekannt { " hidden" } else { "" };
        let _ = write!(s, "<td data-kosten-zeit{verborgen}>{wert}</td>");
    }
    let verborgen = if unbekannt { "" } else { " hidden" };
    let _ = write!(
        s,
        "<td colspan=\"3\" data-kosten-unbekannt{verborgen}>{KEINE_SCHAETZUNG}</td>"
    );
}

// Vorschau und gespeicherte Ansicht verwenden dieselbe Rundung und Formatierung.
fn kostendaten(s: &mut String, modus: &str, maximum: usize, kosten: impl Fn(u64) -> Option<Cent>) {
    let _ = write!(s, " data-kosten-{modus}=\"[");
    for aufrufe in 0..=maximum {
        if aufrufe > 0 {
            s.push(',');
        }
        if let Some([tag, monat, jahr]) = geldwerte(aufrufe, &kosten) {
            let _ = write!(
                s,
                "[{},{},{}]",
                maskiere(&zitiere(&tag)),
                maskiere(&zitiere(&monat)),
                maskiere(&zitiere(&jahr))
            );
        } else {
            s.push_str("null");
        }
    }
    s.push_str("]\"");
}

pub(crate) fn modelltest_starten(
    d: &Dienst,
    f: &[(String, String)],
    jetzt: depot_kern::Zeitpunkt,
) -> Vec<u8> {
    let (Some(id), Some(tag)) = (feld(f, "probe"), jetzt.frankfurt_tag()) else {
        return seiten::fehler(400, "Modelltest erneut auswählen.");
    };
    if f.len() != 2 || id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return seiten::fehler(400, "Ungültiger Modelltest.");
    }
    if !Journal::pruefe_lesend(&d.wurzel.join("daten/journal.txt"), |s| {
        s.seit_abschluss() == 0 && modelltest::bestaetigt(s.ki(), tag, id).is_some()
    })
    .unwrap_or(false)
    {
        return seiten::fehler(
            409,
            "Stand geändert oder Journal belegt. Öffne die KI-Einstellungen erneut.",
        );
    }
    if let Err(grund) = d.modelltest_von_hand(jetzt, id) {
        return seiten::fehler(409, grund);
    }
    umleitung("/papier/einrichtung?m=modelltest#ki-einstellungen")
}

fn testknopf(a: &Schaubild, m: Modell, t: depot_kern::modelle::Denktiefe) -> String {
    let w = Modellwahl::neu(m.berater(), m, t);
    let Some(plan) = a
        .probe
        .and_then(|(nr, tag)| modelltest::angebot(&a.belegt, nr, tag, Some(w?)))
    else {
        return t.name().to_owned();
    };
    format!(
        r#"<button type="submit" form="modelltest" name="probe" value="{}" aria-label="{} {} testen, höchstens {}">{} testen</button>"#,
        plan.kennung,
        m.name(),
        t.name(),
        plan.maximum,
        t.name()
    )
}

fn testformular(s: &mut String, a: &Schaubild, token: &str) {
    if a.probe.is_none() || modelltest::offen(&a.belegt).next().is_none() {
        return;
    }
    let _ = write!(
        s,
        r#"<form id="modelltest" method="post" action="/papier/modelltest"><input type="hidden" name="t" value="{token}">"#
    );
    if let Some(plan) = &a.paket {
        let _ = write!(
            s,
            r#"<p>Offene Kombinationen bis {} je Test · {} Aufrufe · zusammen höchstens {} aus dem Papierbudget</p><button type="submit" name="probe" value="{}">Alle günstigen Kombinationen prüfen</button>"#,
            modelltest::GUENSTIG,
            plan.wahlen.len(),
            plan.maximum,
            plan.kennung
        );
    }
    s.push_str("<p>Tests verbrauchen API-Guthaben und können die Aufrufe für NeuroSchlopf begrenzen. Das Paket überspringt heute bereits getestete Kombinationen. Einzeltests bleiben möglich.</p></form>");
}

fn beraterzeile(
    s: &mut String,
    wer: BeraterId,
    p: BeraterEinstellung,
    schaetzung: Option<(AufrufkostenSchaetzung, bool)>,
    auswertung: &Schaubild,
) {
    let belegt = &auswertung.belegt;
    let (name, kurz) = match wer {
        BeraterId::Dachs => ("Dachs", "dachs"),
        BeraterId::Maus => ("Maus", "maus"),
    };
    let kosten = |n| schaetzung?.0.fuer_aufrufe(n);
    let _ = write!(s, "<tr data-kostenlimit=\"{kurz}-aufrufe\"");
    kostendaten(s, "standard", MAX_BERATER_AUFRUFE, kosten);
    let _ = write!(
        s,
        "><th scope=\"row\">{name}</th><td><select name=\"{kurz}-modell\" aria-label=\"{name} Modell und Denktiefe\">"
    );
    let mut katalog = String::new();
    for &modell in Modell::fuer_berater(wer) {
        let grenze = depot_lage::ki_kostenschaetzung::aufrufgrenze(modell)
            .map_or_else(|| "offen".into(), |g| g.to_string());
        let erlaubt =
            |tiefe| Modellwahl::neu(wer, modell, tiefe).is_some_and(|w| freigegeben(w, belegt));
        let gesperrt: Vec<_> = modell
            .stufen()
            .iter()
            .filter(|&&t| !erlaubt(t))
            .map(|&t| testknopf(auswertung, modell, t))
            .collect();
        if !gesperrt.is_empty() {
            let _ = write!(
                katalog,
                "<li>{} · bis {grenze} je Test · {}</li>",
                modell.name(),
                gesperrt.join(" ")
            );
        }
        if gesperrt.len() == modell.stufen().len() {
            continue;
        }
        let _ = write!(
            s,
            r#"<optgroup label="{}" data-grenze="{grenze}">"#,
            modell.name()
        );
        for &tiefe in modell.stufen() {
            if !erlaubt(tiefe) {
                continue;
            }
            let gewaehlt = p.auswahl.modell() == modell && p.auswahl.denktiefe() == tiefe;
            let _ = write!(
                s,
                "<option value=\"{}:{}\"{}>{} · {}</option>",
                modell.kennung(),
                tiefe.kennung(),
                if gewaehlt { " selected" } else { "" },
                modell.name(),
                tiefe.name()
            );
        }
        s.push_str("</optgroup>");
    }
    s.push_str("</select>");
    if !katalog.is_empty() {
        let _ = write!(
            s,
            "<details><summary>Weitere Modelle und Denktiefen</summary><p>Ein Klick startet einen kostenpflichtigen Test im Papierbudget. Nach Antwort und Abrechnung wird die Kombination wählbar.</p><ul>{katalog}</ul></details>"
        );
    }
    if let Some((wert, vorlaeufig)) = schaetzung {
        let zusatz = if vorlaeufig {
            " · vorläufig, Denktiefe unbelegt"
        } else {
            ""
        };
        let _ = write!(
            s,
            "<br><small data-kostenbasis>{} abgerechnete Aufrufe{zusatz}</small>",
            wert.anzahl
        );
    }
    s.push_str("</td><td>");
    zahlenfeld(
        s,
        &format!("{kurz}-aufrufe"),
        name,
        p.max_aufrufe,
        MAX_BERATER_AUFRUFE,
    );
    s.push_str("</td>");
    geldzeile(s, geldwerte(p.max_aufrufe, kosten));
    s.push_str("</tr>");
}

fn neurozeile(s: &mut String, e: KiEinstellungen, neuro: &NeuroKosten) {
    s.push_str("<tr data-kostenlimit=\"neuro-aufrufe\"");
    for wahl in NeuroEmpfaenger::ALLE {
        kostendaten(
            s,
            wahl.kennung(),
            ki_einstellungen::MAX_NEURO_AUFRUFE,
            |n| neuro.projektion(wahl, n),
        );
    }
    s.push_str(
        "><th scope=\"row\">NeuroSchlopf</th><td>Lokaler Vergleich · 0 €<br>\
         <label>Antwortet auf externe Fragen <select name=\"neuro-empfaenger\">",
    );
    for wahl in NeuroEmpfaenger::ALLE {
        let gewaehlt = if wahl == e.neuro_empfaenger {
            " selected"
        } else {
            ""
        };
        let _ = write!(
            s,
            "<option value=\"{}\"{gewaehlt}>{}</option>",
            wahl.kennung(),
            wahl.name()
        );
    }
    s.push_str(
        "</select></label><br><small>Ein Aufruf je Empfänger. Rückfragen zählen ebenfalls.</small></td><td>",
    );
    zahlenfeld(
        s,
        "neuro-aufrufe",
        "NeuroSchlopf",
        e.neuroschlopf,
        ki_einstellungen::MAX_NEURO_AUFRUFE,
    );
    if let Some(heute) = neuro.heute {
        let _ = write!(
            s,
            "<br><small>Heute {heute} von {} reserviert</small>",
            e.neuroschlopf
        );
    }
    s.push_str("</td>");
    geldzeile(
        s,
        geldwerte(e.neuroschlopf, |n| neuro.projektion(e.neuro_empfaenger, n)),
    );
    s.push_str("</tr>");
}

// Die Budgettabelle hat das Journal gerade gelesen. Für die Vorschau
// denselben bestätigten Stand ohne neue Dateisperre verwenden, solange
// Vermerk, Dateizeit, Länge, Prüffrist und Leselimit noch passen.
fn vorschau(d: &Dienst, e: KiEinstellungen, tag: Option<Datum>) -> Schaubild {
    const GRENZE: u64 = 32 * 1024 * 1024;
    let pfad = d.wurzel.join("daten/journal.txt");
    {
        let cache = d
            .depot_lesecache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Ok(stand) = cache.anzeige_bei_sperre(&pfad, GRENZE) {
            return auswerten(stand.ki(), e, tag);
        }
    }
    Journal::pruefe_im_hintergrund(&pfad, GRENZE, &mut || Ok(()), |stand, _, _, _, _| {
        auswerten(stand.ki(), e, tag)
    })
    .unwrap_or_default()
}

pub(crate) fn einrichtung(d: &Dienst, tag: Option<depot_kern::Datum>) -> String {
    let daten = d.wurzel.join("daten");
    let gespeichert = ki_einstellungen::lesen(&daten);
    let mut s = String::from("<section id=\"ki-einstellungen\"><h2>KI-Profil Papiergeld</h2>");
    let budget = budget_uebersicht(d, &mut s, tag, KiKontobereich::Papier);
    s.push_str(
        "<p>Die Schätzung geht von voller Nutzung aus. \
         Ein Monat zählt 30 Kalendertage, ein Jahr 365. Bei beiden Empfängern rechnet NeuroSchlopf mit abwechselnden Aufrufen.</p>",
    );
    if let Err(grund) = &gespeichert {
        let _ = write!(
            s,
            "<p class=\"halt\">{}. Neue Aufrufe sind pausiert. Speichere gültige Einstellungen.</p>",
            maskiere(grund)
        );
    }
    let e = gespeichert.as_ref().copied().unwrap_or_default();
    let auswertung = if gespeichert.is_ok() {
        vorschau(d, e, tag)
    } else {
        Schaubild::default()
    };
    if let Some(paket) = budget {
        for (wer, name, profil, wert) in [
            (BeraterId::Dachs, "Dachs", e.dachs, auswertung.dachs),
            (BeraterId::Maus, "Maus", e.maus, auswertung.maus),
        ] {
            let limit = paket.fuer(wer).papier();
            if let Some(monat) = wert.and_then(|(w, _)| {
                w.fuer_aufrufe(u64::try_from(profil.max_aufrufe).ok()?.checked_mul(30)?)
            }) && monat > limit
            {
                let _ = write!(
                    s,
                    "<p class=\"halt\">{name} · Bei voller Nutzung der gespeicherten Einstellungen wären es etwa {monat} im Monat. Das Papierbudget begrenzt die Ausgaben auf {limit}.</p>"
                );
            }
        }
    }
    let token = maskiere(&d.token);
    let _ = write!(
        s,
        "<form method=\"post\" action=\"/papier/ki-einstellungen\" data-aenderungen data-ki-einstellungen>\
         <input type=\"hidden\" name=\"t\" value=\"{token}\">\
         <p data-kostenstand role=\"status\">Kostenschätzung für gespeicherte Einstellungen.</p>\
         <table><thead><tr><th scope=\"col\">KI</th><th scope=\"col\">Modell, Denktiefe oder Empfänger</th>\
         <th scope=\"col\">Aufrufe pro Tag</th><th scope=\"col\">Kosten pro Tag</th>\
         <th scope=\"col\">pro Monat</th><th scope=\"col\">pro Jahr</th></tr></thead><tbody>"
    );
    beraterzeile(
        &mut s,
        BeraterId::Dachs,
        e.dachs,
        auswertung.dachs,
        &auswertung,
    );
    beraterzeile(
        &mut s,
        BeraterId::Maus,
        e.maus,
        auswertung.maus,
        &auswertung,
    );
    let gemini = gemini::budget(&daten, tag);
    let gratis = |_| Some(Cent::NULL);
    s.push_str("<tr data-kostenlimit=\"gemini-aufrufe\"");
    kostendaten(&mut s, "standard", TAGESGRENZE, gratis);
    let _ = write!(
        s,
        "><th scope=\"row\">Gemini</th><td>{}<br>{}</td><td>",
        depot_kern::gemini::MODELL,
        gemini.kontingent_text()
    );
    zahlenfeld(&mut s, "gemini-aufrufe", "Gemini", e.gemini, TAGESGRENZE);
    s.push_str("</td>");
    geldzeile(&mut s, geldwerte(e.gemini, gratis));
    s.push_str("</tr>");
    neurozeile(&mut s, e, &auswertung.neuro);
    s.push_str(
        "</tbody></table>\
         <p>Ein Tageslimit von 0 pausiert die jeweiligen externen Aufrufe. \
         Der Kostenschutz begrenzt Ausgaben zusätzlich. \
         Gemini kann im Gratis-Projekt weitere Anfragen ablehnen.</p>\
         <button type=\"submit\" data-speichern-hervorheben>KI-Einstellungen speichern</button>\
         <p data-speicherstand role=\"status\"></p></form>",
    );
    testformular(&mut s, &auswertung, &token);
    s.push_str("</section>");
    s
}

pub(crate) fn echt_einrichtung(d: &Dienst, tag: Option<Datum>) -> String {
    let e = ki_einstellungen::echt_profil();
    let mut s = String::from("<section id=\"ki-einstellungen\"><h2>KI-Profil Echtgeld</h2>");
    let _ = budget_uebersicht(d, &mut s, tag, KiKontobereich::Echt);
    s.push_str(
        "<p>Bestätige Änderungen am Monatsbudget mit Windows Hello oder einem registrierten FIDO2-Sicherheitsschlüssel.</p>\
         <table><thead><tr><th scope=\"col\">KI</th><th scope=\"col\">Modell und Denktiefe</th>\
         <th scope=\"col\">Aufrufe pro Tag</th></tr></thead><tbody>",
    );
    for (name, profil) in [("Dachs", e.dachs), ("Maus", e.maus)] {
        let _ = write!(
            s,
            "<tr><th scope=\"row\">{name}</th><td>{} · {}</td><td>{}</td></tr>",
            profil.auswahl.modell().name(),
            profil.auswahl.denktiefe().name(),
            profil.max_aufrufe,
        );
    }
    s.push_str("</tbody></table></section>");
    s
}

fn monatsstand(
    ki: &KiStand,
    tag: Datum,
    wer: BeraterId,
    bereich: KiKontobereich,
    limit: Cent,
) -> Option<String> {
    let belegt = ki.bereich_monatskosten(wer, tag, bereich).ok()?;
    let mut gebucht = Cent::NULL;
    for (nr, b) in ki.buchungen().iter().enumerate() {
        if b.berater == wer
            && b.datum.jahr() == tag.jahr()
            && b.datum.monat() == tag.monat()
            && ki.buchungsbereich(nr)? == bereich
            && ki.buchungsbeleg(nr)?.1
        {
            gebucht = gebucht.checked_add(b.reserviert)?;
        }
    }
    let offen = belegt.checked_sub(gebucht)?;
    let frei = limit.checked_sub(belegt)?;
    Some(format!(
        "<details><summary><strong>{frei} frei</strong></summary>\
         Budget {limit}<br>Gebucht {gebucht}<br>Reserviert {offen}</details>"
    ))
}

fn budget_tabelle(paket: KiBudgetPaket, stand: Option<(&KiStand, Datum)>) -> String {
    let mut s = String::from(
        "<div class=\"breit\"><table class=\"ki-budgets\"><caption>Monatsbudget je KI</caption><thead><tr><th scope=\"col\">KI</th><th scope=\"col\">Papiergeld</th><th scope=\"col\">Echtgeld</th></tr></thead><tbody>",
    );
    for (wer, name, _) in BUDGET_BERATER {
        let _ = write!(s, "<tr><th scope=\"row\">{name}</th>");
        for bereich in [KiKontobereich::Papier, KiKontobereich::Echt] {
            let limit = paket.fuer_bereich(wer, bereich);
            let info = stand
                .and_then(|(ki, tag)| monatsstand(ki, tag, wer, bereich, limit))
                .unwrap_or_else(|| format!("Budget {limit}<br>Verbrauch nicht belegt"));
            let _ = write!(s, "<td>{info}</td>");
        }
        s.push_str("</tr>");
    }
    s.push_str("</tbody></table></div>");
    s
}

fn budget_uebersicht(
    d: &Dienst,
    s: &mut String,
    tag: Option<Datum>,
    bereich: KiKontobereich,
) -> Option<KiBudgetPaket> {
    let daten = d.wurzel.join("daten");
    let pfad = daten.join("journal.txt");
    let datenstand = if matches!(Journal::eingerichtet(&pfad), Ok(false)) {
        ki_einstellungen::budget_laden(&daten)
            .ok()
            .map(|b| (b.paket, budget_tabelle(b.paket, None)))
    } else {
        crate::anzeige::journal_lesend(d, |stand| {
            let paket = ki_einstellungen::budget_laden_mit_stand(&daten, stand)
                .ok()?
                .paket;
            Some((paket, budget_tabelle(paket, tag.map(|t| (stand.ki(), t)))))
        })
        .ok()
        .flatten()
    };
    let Some((paket, tabelle)) = datenstand else {
        s.push_str("<p class=\"halt\">Die gespeicherte Budgetaufteilung ist nicht verfügbar.</p>");
        return None;
    };
    s.push_str(&tabelle);
    s.push_str("<p>Das Monatsbudget jeder KI wird zwischen den beiden Bereichen aufgeteilt. Im aktuellen Echtgeldprofil gelten die EUNL-Regeln ohne KI-Beratung. Eine Budgetänderung aktiviert keine Aufrufe.</p>");
    if matches!(Bereich::<Echt>::laden(&daten), Ok(Some(_))) {
        let _ = write!(
            s,
            "<p><a href=\"{BUDGET_SEITE}\">KI-Budgets aufteilen</a></p>"
        );
    } else if bereich == KiKontobereich::Papier {
        s.push_str("<p>Die Aufteilung ist nach Einrichtung des Echtgeldkontos verfügbar.</p>");
    }
    Some(paket)
}

pub(crate) struct BudgetSchluesselZeile {
    pub kennung: String,
    pub verfahren: &'static str,
}

pub(crate) fn budget_seite(
    d: &Dienst,
    paket: KiBudgetPaket,
    schluessel: &[BudgetSchluesselZeile],
) -> String {
    let daten = d.wurzel.join("daten");
    let Ok(Some(konto)) = Bereich::<Echt>::laden(&daten) else {
        return seiten::echt_unterseite(
            None,
            BUDGET_SEITE,
            "KI-Budgets aufteilen",
            "<p>Richte zuerst das Echtgeldkonto ein.</p><p><a href=\"/echt/einrichtung\">Zur Einrichtung</a></p>",
            d.version.as_deref(),
        );
    };
    let inhalt = budget_formular(&d.token, paket, schluessel);
    seiten::echt_unterseite(
        Some(konto.konto()),
        BUDGET_SEITE,
        "KI-Budgets aufteilen",
        &inhalt,
        d.version.as_deref(),
    )
}

fn budget_formular(
    token: &str,
    paket: KiBudgetPaket,
    schluessel: &[BudgetSchluesselZeile],
) -> String {
    let token = maskiere(token);
    let schluessel_eingerichtet = !schluessel.is_empty();
    let deckel = KiBudgetAufteilung::default().papier();
    let mut s = format!(
        "<section id=\"ki-budget\" data-token=\"{token}\" data-deckel=\"{}\" data-schluessel=\"{schluessel_eingerichtet}\">\
         <p>Monatslimit je Berater für beide Bereiche zusammen · {deckel}</p>\
         <form method=\"post\" action=\"{BUDGET_SEITE}/anfrage\" data-ki-budget>\
         <table><thead><tr><th scope=\"col\">KI</th><th scope=\"col\">Papiergeld</th>\
         <th scope=\"col\">Echtgeld</th><th scope=\"col\">Freier Rest</th></tr></thead><tbody>",
        deckel.0,
    );
    for (wer, name, kurz) in BUDGET_BERATER {
        let werte = paket.fuer(wer);
        let _ = write!(
            s,
            "<tr data-budget-berater=\"{kurz}\"><th scope=\"row\">{name}</th>"
        );
        for (bereich, label, betrag) in [
            ("papier", "Papiergeld", werte.papier()),
            ("echt", "Echtgeld", werte.echt()),
        ] {
            s.push_str("<td>");
            if schluessel_eingerichtet {
                let _ = write!(
                    s,
                    "<span class=\"formularfelder\"><input name=\"{kurz}-{bereich}\" \
                     aria-label=\"{label} für {name} in Euro\" inputmode=\"decimal\" size=\"5\" \
                     maxlength=\"5\" value=\"{},{:02}\" required> €</span>",
                    betrag.0.div_euclid(100),
                    betrag.0.rem_euclid(100),
                );
            } else {
                let _ = write!(s, "{betrag}");
            }
            s.push_str("</td>");
        }
        let _ = write!(s, "<td data-budget-rest>{}</td></tr>", werte.freier_rest());
    }
    let beschriftung = if schluessel_eingerichtet {
        "Aufteilung prüfen"
    } else {
        "Schlüssel einrichten"
    };
    s.push_str("</tbody></table>");
    if schluessel_eingerichtet {
        freigabeschluessel(&mut s, "ki-budget-freigabe", schluessel);
    } else {
        budget_verfahren(&mut s, "ki-budget-verfahren", "ki-budget-pin");
    }
    let _ = write!(
        s,
        "<button id=\"ki-budget-vorbereiten\" type=\"submit\" disabled>{beschriftung}</button></form>\
         <p id=\"ki-budget-vorschlag\" aria-live=\"polite\" hidden></p>\
         <button id=\"ki-budget-bestaetigen\" class=\"primaer\" type=\"button\" hidden disabled>Bestätigen</button>\
         <p id=\"ki-budget-status\" role=\"status\" aria-live=\"polite\"></p>",
    );
    if schluessel_eingerichtet {
        budget_schluesselverwaltung(&mut s, schluessel);
    }
    s.push_str(
        "<noscript><p>Für die Budgetfreigabe ist JavaScript erforderlich.</p></noscript></section>",
    );
    s
}

fn budget_verfahren(s: &mut String, auswahl: &str, pin: &str) {
    let _ = write!(
        s,
        r#"<div class="formularfelder"><label>Verfahren (Browserauswahl)
           <select id="{auswahl}" name="verfahren" disabled>
             <option value="windows-hello">Windows Hello</option>
             <option value="sicherheitsschluessel">FIDO2-Sicherheitsschlüssel</option>
           </select>
         </label></div>
         <p id="{pin}" hidden>Falls gefragt: PIN für den Sicherheitsschlüssel festlegen.</p>"#,
    );
}

fn freigabeschluessel(s: &mut String, id: &str, schluessel: &[BudgetSchluesselZeile]) {
    let _ = write!(
        s,
        "<div class=\"formularfelder\"><label>Freigabeschlüssel \
         <select id=\"{id}\" name=\"freigabe\" required disabled>\
         <option value=\"\" selected disabled>Schlüssel wählen</option>"
    );
    schluesseloptionen(s, schluessel, "");
    s.push_str("</select></label></div>");
}

fn schluesseloptionen(s: &mut String, schluessel: &[BudgetSchluesselZeile], aktion: &str) {
    for (nr, eintrag) in (1..).zip(schluessel) {
        let verfahren = match eintrag.verfahren {
            "windows-hello" => "Windows Hello",
            "sicherheitsschluessel" => "FIDO2-Sicherheitsschlüssel",
            _ => continue,
        };
        let kennung = maskiere(&eintrag.kennung);
        let auswahl = maskiere(eintrag.verfahren);
        let _ = write!(
            s,
            "<option value=\"{kennung}\" data-verfahren=\"{auswahl}\">{aktion}Schlüssel {nr} · {verfahren}</option>"
        );
    }
}

fn budget_schluesselverwaltung(s: &mut String, schluessel: &[BudgetSchluesselZeile]) {
    let _ = write!(
        s,
        "<section aria-labelledby=\"ki-budget-schluessel-titel\">\
         <h2 id=\"ki-budget-schluessel-titel\">Freigabeschlüssel verwalten</h2>\
         <form id=\"ki-budget-schluesselformular\" method=\"post\" action=\"{BUDGET_SEITE}/schluessel/anfrage\">\
         <div class=\"formularfelder\"><label>Aktion \
         <select id=\"ki-budget-schluessel-bisher\" name=\"bisher\"{} disabled>",
        if schluessel.len() == 1 {
            ""
        } else {
            " required"
        }
    );
    if schluessel.len() == 1 {
        s.push_str("<option value=\"\">Zweiten Schlüssel hinzufügen</option>");
    } else {
        s.push_str("<option value=\"\" disabled selected>Schlüssel zum Ersetzen wählen</option>");
    }
    schluesseloptionen(s, schluessel, "Ersetzen: ");
    s.push_str("</select></label></div>");
    budget_verfahren(
        s,
        "ki-budget-schluessel-verfahren",
        "ki-budget-schluessel-pin",
    );
    freigabeschluessel(s, "ki-budget-schluessel-freigabe", schluessel);
    s.push_str(
        r#"<button id="ki-budget-schluessel-vorbereiten" type="submit" disabled>Schlüsseländerung prüfen</button></form>
         <p id="ki-budget-schluessel-vorschlag" aria-live="polite" hidden></p>
         <div class="formularfelder">
           <button id="ki-budget-schluessel-bestaetigen" class="primaer" type="button" disabled hidden>Bestätigen</button>
           <button id="ki-budget-schluessel-abbrechen" type="button" disabled hidden>Abbrechen</button>
         </div><p id="ki-budget-schluessel-status" role="status" aria-live="polite"></p></section>"#,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_zeigt_frei_nur_mit_monatsstand() -> Result<(), String> {
        let paket = KiBudgetPaket::default();
        let tag = Datum::lies("2026-12-01").ok_or("Datum fehlt")?;
        let tabelle = budget_tabelle(paket, Some((&KiStand::default(), tag)));
        assert_eq!(tabelle.matches("<details><summary>").count(), 4);
        assert_eq!(
            tabelle.matches(" frei</strong></summary>Budget ").count(),
            4
        );
        assert_eq!(
            tabelle
                .matches("Gebucht 0,00 €<br>Reserviert 0,00 €")
                .count(),
            4
        );
        let offen = budget_tabelle(paket, None);
        assert_eq!(offen.matches("Verbrauch nicht belegt").count(), 4);
        assert!(!offen.contains(" frei"));
        Ok(())
    }

    #[test]
    fn budget_und_verwaltung_zeigen_die_aktiven_schluessel_zur_auswahl() {
        let schluessel = [
            BudgetSchluesselZeile {
                kennung: "11".into(),
                verfahren: "windows-hello",
            },
            BudgetSchluesselZeile {
                kennung: "22".into(),
                verfahren: "sicherheitsschluessel",
            },
        ];
        let erstregistrierung = budget_formular("token", KiBudgetPaket::default(), &[]);
        assert!(erstregistrierung.contains("Schlüssel einrichten"));
        assert!(!erstregistrierung.contains("name=\"freigabe\""));
        let [erster, _] = &schluessel;
        let einer = budget_formular(
            "token",
            KiBudgetPaket::default(),
            std::slice::from_ref(erster),
        );
        assert!(einer.contains("Zweiten Schlüssel hinzufügen"));
        let beide = budget_formular("token", KiBudgetPaket::default(), &schluessel);
        assert!(beide.contains("id=\"ki-budget-freigabe\" name=\"freigabe\" required disabled"));
        assert!(
            beide.contains(
                "id=\"ki-budget-schluessel-freigabe\" name=\"freigabe\" required disabled"
            )
        );
        assert!(
            beide.contains("id=\"ki-budget-schluessel-bisher\" name=\"bisher\" required disabled")
        );
        assert!(beide.contains("value=\"11\" data-verfahren=\"windows-hello\""));
        assert!(beide.contains("value=\"22\" data-verfahren=\"sicherheitsschluessel\""));
        assert!(beide.contains("Ersetzen: Schlüssel 2 · FIDO2-Sicherheitsschlüssel"));
        assert!(beide.contains("Verfahren (Browserauswahl)"));
        assert!(!beide.contains("Zweiten Schlüssel hinzufügen"));
    }

    #[test]
    fn vorschau_verwendet_dieselben_belegten_kosten_und_rundet_je_zeitraum() {
        let schaetzung = AufrufkostenSchaetzung {
            anzahl: 2,
            gesamt: Cent(5),
        };
        let kosten = |n| schaetzung.fuer_aufrufe(n);
        assert_eq!(
            geldwerte(1, kosten),
            Some(["0,03 €", "0,75 €", "9,13 €"].map(str::to_owned))
        );
        let mut daten = String::new();
        kostendaten(&mut daten, "standard", 1, kosten);
        assert!(daten.contains("[&quot;0,03 €&quot;,&quot;0,75 €&quot;,&quot;9,13 €&quot;]"));
        assert_eq!(geldwerte(1, |_| None), None);
        assert_eq!(geldwerte(0, |_| None), Some(["0 €"; 3].map(str::to_owned)));
    }

    #[test]
    fn neuro_vorschau_berechnet_nur_die_gewaehlten_empfaenger() {
        let kosten = NeuroKosten {
            heute: None,
            dachs: None,
            maus: Some(AufrufkostenSchaetzung {
                anzahl: 1,
                gesamt: Cent(4),
            }),
        };
        let vorschau = |wahl| geldwerte(3, |n| kosten.projektion(wahl, n));
        assert_eq!(vorschau(NeuroEmpfaenger::Beide), None);
        assert_eq!(
            vorschau(NeuroEmpfaenger::Aus),
            Some(["0 €"; 3].map(str::to_owned))
        );
        assert_eq!(
            vorschau(NeuroEmpfaenger::Maus),
            Some(["0,12 €", "3,60 €", "43,80 €"].map(str::to_owned))
        );
    }
}

#[cfg(test)]
mod modellbelege {
    use super::*;
    #[test]
    fn testformular_zeigt_kosten_und_laesst_die_auswahl_unberuehrt() -> Result<(), String> {
        let mut html = String::new();
        let mut a = Schaubild::default();
        testformular(&mut html, &a, "test");
        assert!(html.is_empty());
        let tag = Datum::neu(2026, 12, 22).ok_or("Tag")?;
        a.probe = Some((0, tag));
        a.paket = modelltest::sammelangebot(&KiStand::default(), tag, &a.belegt);
        testformular(&mut html, &a, "test");
        assert!(html.contains("11 Aufrufe · zusammen höchstens 0,22 €"));
        assert!(html.contains("Alle günstigen Kombinationen prüfen"));
        assert!(html.contains(r#"action="/papier/modelltest""#));
        let w = modelltest::offen(&[])
            .find(|w| w.modell() == Modell::Luna6)
            .ok_or("Luna")?;
        let knopf = testknopf(&a, w.modell(), w.denktiefe());
        assert!(knopf.contains(r#"form="modelltest" name="probe""#));
        assert!(knopf.contains("höchstens 0,02 €"));
        a.belegt = modelltest::angebot(&[], 0, tag, None)
            .ok_or("Paket")?
            .wahlen;
        a.paket = modelltest::sammelangebot(&KiStand::default(), tag, &a.belegt);
        html.clear();
        testformular(&mut html, &a, "test");
        assert!(!html.contains("Alle günstigen"));
        assert!(html.contains(r#"id="modelltest""#));
        assert!(!testknopf(&a, w.modell(), w.denktiefe()).contains("<button"));
        Ok(())
    }

    #[test]
    fn belege_gelten_nur_fuer_genau_eine_kombination() -> Result<(), String> {
        use depot_kern::modelle::Denktiefe;
        let mut neu = Vec::new();
        for wer in [BeraterId::Dachs, BeraterId::Maus] {
            for &m in Modell::fuer_berater(wer) {
                for &t in m.stufen() {
                    let w = Modellwahl::neu(wer, m, t).ok_or("Kombination")?;
                    if bisher(m) {
                        assert!(freigegeben(w, &[]));
                    } else {
                        neu.push(w);
                    }
                }
            }
        }
        let luna =
            Modellwahl::neu(BeraterId::Maus, Modell::Luna6, Denktiefe::Ohne).ok_or("Luna")?;
        assert!(neu.contains(&luna));
        for w in neu {
            assert!(!freigegeben(w, &[]));
            assert_eq!(freigegeben(w, &[luna]), w == luna);
        }
        Ok(())
    }
}
