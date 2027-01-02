//! Lesbare Momentaufnahme des Papierdepots.

use std::fmt::Write as _;

use depot_kern::{Cent, Datum, Preis, Rundung, TopfId, Zeitpunkt};
use depot_lage::depotverlauf::{Tagespunkt, Zeitraum, depotverlauf, im_zeitraum};
use depot_lage::html::{geldwechsel, maskiere, prozent};
use depot_lage::{DepotLage, Tagesergebnis, Zugang, datum_text, zeit_text};

mod handelsbilanz;

fn geld(wert: Option<Cent>) -> String {
    wert.and_then(Preis::aus_cent)
        .map_or_else(|| "–".into(), |p| format!("{} €", p.euro_text()))
}

fn topf(id: TopfId) -> &'static str {
    match id {
        TopfId::A => "Dachs",
        TopfId::B => "Maus",
    }
}

fn anteil(wert: Option<Cent>, gesamt: Option<Cent>) -> String {
    let Some(bp) = wert
        .zip(gesamt.filter(|g| g.0 > 0))
        .and_then(|(wert, gesamt)| {
            u64::try_from(
                i128::from(wert.0)
                    .checked_mul(10_000)?
                    .checked_div(i128::from(gesamt.0))?,
            )
            .ok()
        })
    else {
        return "–".into();
    };
    format!(
        "{},{:02} % <meter min=\"0\" max=\"10000\" value=\"{}\" aria-label=\"Anteil am Depot\"></meter>",
        bp.checked_div(100).unwrap_or(0),
        bp.checked_rem(100).unwrap_or(0),
        bp.min(10_000)
    )
}

fn gesamtwert(schluessel: &str, lage: &DepotLage) -> String {
    let html = geldwechsel(schluessel, lage.gesamt);
    if let Tagesergebnis::Belegt { betrag, .. } = lage.tagesergebnis {
        html.replacen(
            "<span ",
            &format!(r#"<span data-tagesdelta="{}" "#, betrag.0),
            1,
        )
    } else {
        html
    }
}

fn kennzahlen(d: &DepotLage, jetzt: Zeitpunkt, text: &mut String) {
    let tag = match d.tagesergebnis {
        Tagesergebnis::OhneKurstag => "Kursdatum fehlt".into(),
        Tagesergebnis::OhneVortag => "noch kein Vortag".into(),
        Tagesergebnis::NichtBewertbar(tag) => format!("am {} nicht bewertbar", datum_text(tag)),
        Tagesergebnis::Belegt { tag, betrag, bp } => format!(
            "am {}: {} ({})",
            datum_text(tag),
            geldwechsel("depot-tagesergebnis", Some(betrag)),
            bp.map_or_else(|| "–".into(), prozent)
        ),
    };
    let kurstag = kursstand(d, jetzt);
    let _ = write!(
        text,
        "<section class=\"papierblick\"><h2>Auf einen Blick</h2><p>Gesamtwert <strong class=\"gross\">{}</strong></p>\
        <p>Tagesergebnis {tag}</p><p class=\"leise\">{kurstag}</p></section>",
        gesamtwert("depot-gesamt", d)
    );
}

fn kursstand(d: &DepotLage, jetzt: Zeitpunkt) -> String {
    d.kurse_vom.map_or_else(
        || "Schlusskurse nicht belegt".into(),
        |datum| {
            let alt = jetzt
                .frankfurt_tag()
                .and_then(|tag| crate::analyse::letzter_boersenschluss(jetzt, tag))
                .is_some_and(|tag| datum < tag);
            let hinweis = if alt {
                " <strong class=\"offen\">(veraltet)</strong>"
            } else {
                ""
            };
            format!(
                "Bewertet mit Schlusskursen vom {}{hinweis}",
                datum_text(datum)
            )
        },
    )
}

fn bargeld(d: &DepotLage) -> Option<Cent> {
    if d.toepfe.is_empty() {
        return None;
    }
    d.toepfe
        .iter()
        .try_fold(Cent::NULL, |summe, topf| summe.checked_add(topf.bargeld))
}

fn seit_start(lage: &DepotLage, startgeld: Option<Cent>, schluessel: &str) -> Option<String> {
    let (wert, start) = lage.gesamt.zip(startgeld)?;
    Some(format!(
        "{} ({})",
        geldwechsel(schluessel, Some(wert.checked_sub(start)?)),
        depot_lage::vergleich::rendite_bp(start, wert).map_or_else(|| "–".into(), prozent)
    ))
}

/// Nur nach bestätigter Kontobindung im Echtbericht. Vor dem ersten Schlusskurs
/// ist ein reiner Bargeldbestand bereits vollständig bewertet.
pub(crate) fn echt_kurz(
    mut lage: DepotLage,
    jetzt: Zeitpunkt,
    auftrag: &str,
    startgeld: Option<Cent>,
    auftrag_offen: bool,
) -> Kurz {
    if lage.gesamt.is_none()
        && !auftrag_offen
        && let [topf] = lage.toepfe.as_slice()
        && topf.topf == TopfId::A
        && topf.positionen.is_empty()
    {
        lage.gesamt = Some(topf.bargeld);
    }
    kurz(&lage, jetzt, "echt", auftrag, startgeld)
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Kurz {
    pub html: String,
    pub gesamt: Option<Cent>,
    pub heute: Option<Cent>,
    pub erfolg: Option<Cent>,
    pub rendite: Option<(i64, Option<Datum>)>,
}

/// Gleiche Bewertung und gleiche Bargeldsumme wie in den Depotdetails.
/// Der Echtgeld-Auftragsstatus kommt ausschließlich aus dem bestätigten Echtbericht.
fn kurz(
    lage: &DepotLage,
    jetzt: Zeitpunkt,
    profil: &str,
    auftrag: &str,
    startgeld: Option<Cent>,
) -> Kurz {
    let betrag = |feld: &str, wert: Option<Cent>| {
        wert.map_or_else(
            || "OFFEN".to_owned(),
            |c| geldwechsel(&format!("{profil}-{feld}"), Some(c)),
        )
    };
    let gesamt = lage.gesamt.map_or_else(
        || "OFFEN".to_owned(),
        |_| gesamtwert(&format!("{profil}-gesamt"), lage),
    );
    let bar = betrag("bargeld", bargeld(lage));
    let datum = if lage.gesamt.is_some()
        && lage.kurse_vom.is_none()
        && lage.toepfe.iter().all(|t| t.positionen.is_empty())
    {
        "Nur Bargeld · kein Kurs erforderlich".to_owned()
    } else {
        kursstand(lage, jetzt)
    };
    let ergebnis = seit_start(lage, startgeld, &format!("{profil}-start"))
        .unwrap_or_else(|| "OFFEN".to_owned());
    let tag = match lage.tagesergebnis {
        Tagesergebnis::Belegt {
            betrag: wert, tag, ..
        } => format!(
            "<div><dt>Ergebnis am {}</dt><dd>{}</dd></div>",
            datum_text(tag),
            betrag("tag", Some(wert))
        ),
        _ => String::new(),
    };
    let html = format!(
        r#"<dl class="depotwerte"><div><dt>Depotwert</dt><dd>{gesamt}</dd></div><div><dt>Bargeld</dt><dd>{bar}</dd></div><div><dt>Gewinn/Verlust seit Start</dt><dd>{ergebnis}</dd></div>{tag}</dl><p class="leise">{datum}</p><p class="letzter-auftrag"><strong>Letzter Auftrag</strong> {}</p>"#,
        maskiere(auftrag)
    );
    let heute = match lage.tagesergebnis {
        Tagesergebnis::Belegt { tag, betrag, .. } if Some(tag) == jetzt.frankfurt_tag() => {
            Some(betrag)
        }
        _ => None,
    };
    Kurz {
        html,
        rendite: rendite(lage, startgeld),
        gesamt: lage.gesamt,
        heute,
        erfolg: lage
            .gesamt
            .zip(startgeld)
            .and_then(|(g, s)| g.checked_sub(s)),
    }
}

pub(crate) fn rendite(lage: &DepotLage, startgeld: Option<Cent>) -> Option<(i64, Option<Datum>)> {
    lage.gesamt.zip(startgeld).and_then(|(wert, start)| {
        if lage.kurse_vom.is_none() && !lage.toepfe.iter().all(|t| t.positionen.is_empty()) {
            return None;
        }
        Some((
            depot_lage::vergleich::rendite_bp(start, wert)?,
            lage.kurse_vom,
        ))
    })
}

const PAPIERPROFIL: &str = "papier";

pub(crate) fn papier_kurz(d: &crate::Dienst, jetzt: Zeitpunkt) -> Option<Kurz> {
    let mut cache = d
        .depot_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut belegt = false;
    let kurz = depot_lage::mit_anzeigecache(&d.wurzel.join("daten"), &mut cache, |zugang, _| {
        let Zugang::Offen(s) = zugang else {
            belegt = matches!(zugang, Zugang::Belegt);
            return None;
        };
        if s.toepfe().is_empty() {
            return None;
        }
        let werte = depot_kern::liste::beobachtungsliste().ok()?;
        let lage = depot_lage::depotstand(s, &werte);
        let auftrag = lage.auftraege.first().map_or_else(
            || "Noch kein Auftrag".to_owned(),
            |a| format!("{} · {} × {} · {}", a.richtung, a.stueck, a.name, a.zustand),
        );
        Some(kurz(
            &lage,
            jetzt,
            PAPIERPROFIL,
            &auftrag,
            depot_lage::startgeld(s),
        ))
    });
    drop(cache);
    if belegt {
        crate::anzeige::pruefung::journal_belegt(d, false);
    }
    kurz
}

fn cash(d: &DepotLage, text: &mut String) -> Option<Cent> {
    let summe = |feld: fn(&depot_lage::TopfLage) -> Option<Cent>| {
        d.toepfe
            .iter()
            .try_fold(Cent::NULL, |summe, topf| summe.checked_add(feld(topf)?))
    };
    let bar = bargeld(d);
    let valuta = d
        .toepfe
        .iter()
        .filter_map(|topf| topf.naechste_valuta)
        .min()
        .map_or_else(String::new, |tag| format!(" (frei ab {})", datum_text(tag)));
    let _ = write!(
        text,
        "<section><h2>Cash-Konto</h2><dl><dt>Bargeld gesamt</dt><dd>{}</dd>\
        <dt>Frei für Käufe</dt><dd>{}</dd><dt>Vorgemerkt für offene Käufe</dt><dd>{}</dd>\
        <dt>Verkaufserlös vor Valuta, schon frei für Käufe</dt><dd>{}{valuta}</dd></dl></section>",
        geldwechsel("depot-bargeld", bar),
        geldwechsel("depot-frei", summe(|topf| topf.frei)),
        geldwechsel("depot-vorgemerkt", summe(|topf| topf.vorgemerkt)),
        geldwechsel(
            "depot-nicht-gutgeschrieben",
            summe(|topf| topf.nicht_gutgeschrieben)
        ),
    );
    bar
}

fn positionsergebnis(p: &depot_lage::Position) -> Option<(Preis, Preis)> {
    let einstand = Preis::aus_cent(p.einstand?)?;
    let wert = p.kurs?.mal_stueck_exakt(p.stueck)?;
    Some((wert.checked_sub(einstand)?, einstand))
}

fn kursvergleich(p: &depot_lage::Position, verlauf: &[Tagespunkt]) -> Option<String> {
    let [.., vor, jetzt] = verlauf else {
        return None;
    };
    let isin = depot_kern::Isin::neu(&p.isin).ok()?;
    let kurs = |punkt: &Tagespunkt| {
        punkt.gesamt?;
        if punkt.ersatz.contains(&isin) {
            return None;
        }
        let k = punkt.belege.get(&isin)?.kurs();
        Some((k.handelstag(), k.preis()))
    };
    let (tag, preis) = kurs(jetzt)?;
    let (basis, alt) = kurs(vor)?;
    if tag <= basis || preis != p.kurs? {
        return None;
    }
    let delta = preis.checked_sub(alt)?;
    let richtung = match delta.fein().cmp(&0) {
        std::cmp::Ordering::Less => "↓",
        std::cmp::Ordering::Greater => "↑",
        std::cmp::Ordering::Equal => "→",
    };
    Some(format!(
        r#" data-kursdelta="{richtung} {} € ggü. {}""#,
        delta.abs()?.euro_text(),
        datum_text(basis)
    ))
}

fn positionen(
    verlauf: &[Tagespunkt],
    d: &DepotLage,
    bar: Option<Cent>,
    startgeld: Option<Cent>,
    stand: Option<&depot_journal::Stand>,
    text: &mut String,
) {
    let mut zeilen: Vec<_> = d
        .toepfe
        .iter()
        .flat_map(|t| {
            t.positionen
                .iter()
                .map(|p| (t.topf, p, positionsergebnis(p)))
        })
        .collect();
    zeilen.sort_by_key(|(_, p, _)| std::cmp::Reverse(p.wert));
    let seit_start = seit_start(d, startgeld, "depot-start").unwrap_or_else(|| "–".to_owned());
    let summiere = |feld: fn(&depot_lage::Position) -> Option<Cent>| {
        zeilen
            .iter()
            .try_fold(Cent::NULL, |summe, (_, p, _)| summe.checked_add(feld(p)?))
    };
    let wertpapiere = summiere(|p| p.wert);
    let gesamteinstand = summiere(|p| p.einstand);
    let bewertet = zeilen.iter().filter(|(_, _, gv)| gv.is_some()).count();
    let ohne_kurs = zeilen.iter().filter(|(_, p, _)| p.kurs.is_none()).count();
    let unvollstaendig = zeilen.len().saturating_sub(bewertet);
    let offen = (bewertet > 0 || zeilen.is_empty())
        .then(|| {
            zeilen.iter().filter_map(|(_, _, gv)| *gv).try_fold(
                (Preis::NULL, Preis::NULL),
                |(gewinne, verluste), (gv, _)| {
                    Some(if gv < Preis::NULL {
                        (gewinne, verluste.checked_add(gv)?)
                    } else {
                        (gewinne.checked_add(gv)?, verluste)
                    })
                },
            )
        })
        .flatten();
    let auf_cent = |preis: Preis| preis.mal_stueck(1, Rundung::Ab);
    let offene_summe = offen
        .and_then(|(gewinne, verluste)| gewinne.checked_add(verluste))
        .and_then(auf_cent);

    let _ = write!(
        text,
        "<section><h2>Wo bin ich investiert?</h2><p>Seit Start {seit_start}</p>\
        <p>Offene Gewinne {} · Offene Verluste {} · Offen gesamt {}{}</p>",
        geldwechsel("depot-offene-gewinne", offen.and_then(|(g, _)| auf_cent(g))),
        geldwechsel(
            "depot-offene-verluste",
            offen.and_then(|(_, v)| auf_cent(v))
        ),
        geldwechsel("depot-offen-gesamt", offene_summe),
        if unvollstaendig > 0 && bewertet > 0 {
            " · Teilbewertung"
        } else {
            ""
        }
    );
    text.push_str(
        "<div class=\"breit\"><table><thead><tr>\
        <th>Wertpapier</th><th>Topf</th><th>Stück</th><th>Kurs</th><th>Wert</th><th>Anteil</th>\
        <th>Einstand</th><th>Gewinn/Verlust</th></tr></thead><tbody>",
    );
    for (id, p, ergebnis) in zeilen {
        positionszeile(id, p, ergebnis, d.gesamt, stand, verlauf, text);
    }
    positionsfuss(
        d.gesamt,
        bar,
        wertpapiere,
        gesamteinstand,
        offene_summe,
        (ohne_kurs, unvollstaendig),
        text,
    );
}

fn positionszeile(
    id: TopfId,
    p: &depot_lage::Position,
    ergebnis: Option<(Preis, Preis)>,
    gesamt: Option<Cent>,
    stand: Option<&depot_journal::Stand>,
    verlauf: &[Tagespunkt],
    text: &mut String,
) {
    let kurs = p
        .kurs
        .map_or_else(|| "–".into(), |kurs| format!("{} €", kurs.euro_text()));
    let kursinfo = p.kurs.map_or_else(String::new, |k| {
        let zusatz = kursvergleich(p, verlauf).unwrap_or_default();
        format!(
            r#" data-schluessel="{PAPIERPROFIL}/kurs/{id:?}/{}" data-roh="{}"{zusatz}"#,
            maskiere(&p.isin),
            k.fein()
        )
    });
    let einstand = p
        .einstand
        .map_or_else(|| "nicht belegt".into(), |einstand| geld(Some(einstand)));
    let gv = ergebnis
        .and_then(|(gv, einstand)| Some((gv.mal_stueck(1, Rundung::Ab)?, gv.in_bp_von(einstand))))
        .map_or_else(
            || "–".into(),
            |(wert, bp)| {
                bp.map_or_else(
                    || geld(Some(wert)),
                    |bp| format!("{} ({})", geld(Some(wert)), prozent(bp)),
                )
            },
        );
    let kennung = depot_kern::Isin::neu(&p.isin).ok();
    let kern = stand
        .and_then(|stand| {
            stand
                .toepfe()
                .get(&id)
                .zip(kennung.as_ref())
                .map(|(topf, isin)| depot_lage::kernanlage::ist_kernposition(stand, topf, isin))
        })
        .filter(|kern| *kern)
        .map_or("", |_| " · Kernanlage");
    let _ = write!(
        text,
        "<tr><td title=\"{}\">{}</td><td>{}</td><td>{}</td><td{kursinfo}>{kurs}</td>\
        <td>{}</td><td>{}</td><td>{einstand}</td><td>{gv}</td></tr>",
        maskiere(&p.isin),
        format_args!(
            "{}{kern}{}",
            maskiere(&p.name),
            depot_lage::html::stopp_text(p)
        ),
        topf(id),
        p.stueck,
        geld(p.wert),
        anteil(p.wert, gesamt)
    );
}

fn positionsfuss(
    gesamt: Option<Cent>,
    bar: Option<Cent>,
    wertpapiere: Option<Cent>,
    gesamteinstand: Option<Cent>,
    offene_summe: Option<Cent>,
    (ohne_kurs, unvollstaendig): (usize, usize),
    text: &mut String,
) {
    let _ = write!(
        text,
        "</tbody><tfoot>\
        <tr><th scope=\"row\" colspan=\"4\">Wertpapiere gesamt</th><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\
        <tr><th scope=\"row\" colspan=\"4\">Bargeld</th><td>{}</td><td>{}</td><td colspan=\"2\"></td></tr>",
        geld(wertpapiere),
        anteil(wertpapiere, gesamt),
        geld(gesamteinstand),
        geld(offene_summe),
        geld(bar),
        anteil(bar, gesamt)
    );
    if let Some(gesamt) = gesamt {
        let _ = write!(
            text,
            "<tr><th scope=\"row\" colspan=\"4\">Depot gesamt</th><td>{}</td><td colspan=\"3\"></td></tr>",
            geld(Some(gesamt))
        );
    }
    if unvollstaendig > 0 {
        text.push_str("<tr><td colspan=\"8\">Offene Ergebnisse nur für bewertbare Positionen");
        if ohne_kurs > 0 {
            let _ = write!(text, " · kein Kurs für {ohne_kurs}");
            text.push_str(if ohne_kurs == 1 {
                " Position"
            } else {
                " Positionen"
            });
        }
        let ohne_ergebnis = unvollstaendig.saturating_sub(ohne_kurs);
        if ohne_ergebnis > 0 {
            let _ = write!(text, " · kein Ergebnis für {ohne_ergebnis} weitere");
            text.push_str(if ohne_ergebnis == 1 {
                " Position"
            } else {
                " Positionen"
            });
        }
        text.push_str("</td></tr>");
    }
    text.push_str("</tfoot></table></div></section>");
}

fn orders(stand: &depot_journal::Stand, werte: &[depot_kern::liste::Wert], text: &mut String) {
    text.push_str("<section><h2>Offene Orders</h2>");
    if stand.offene_auftraege().next().is_none() {
        text.push_str("<p>Keine offenen Orders.</p></section>");
        return;
    }
    text.push_str(
        "<div class=\"breit\"><table><thead><tr><th scope=\"col\">Wertpapier</th>\
        <th scope=\"col\">Richtung</th><th scope=\"col\">Stück offen</th><th scope=\"col\">Limit</th>\
        <th scope=\"col\">Topf</th><th scope=\"col\">Zustand</th></tr></thead><tbody>",
    );
    for auftrag in stand.offene_auftraege() {
        let zeile = depot_lage::auftrag_zeile(auftrag, werte);
        let _ = write!(
            text,
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            maskiere(&zeile.name),
            zeile.richtung,
            auftrag.offen_stueck(),
            geld(Some(zeile.limit)),
            topf(zeile.topf),
            maskiere(&zeile.zustand)
        );
    }
    text.push_str("</tbody></table></div></section>");
}

fn zahlen_je_tag(punkte: &[Tagespunkt], text: &mut String) {
    text.push_str("<details id=\"depot-tageszahlen\"><summary>Zahlen je Tag</summary><div class=\"breit\"><table><thead><tr><th>Tag</th><th>Wertpapiere</th><th>Bargeld</th><th>Gesamt</th><th>Zum Vortag</th></tr></thead><tbody>");
    let mut vorher: Option<Cent> = None;
    for punkt in punkte {
        let gesamt = punkt.grund.as_ref().map_or_else(
            || geld(punkt.gesamt),
            |grund| format!("nicht bewertbar: {}", maskiere(grund)),
        );
        let aenderung = punkt
            .gesamt
            .zip(vorher)
            .and_then(|(wert, basis)| wert.checked_sub(basis));
        let _ = write!(
            text,
            "<tr><th scope=\"row\">{}</th><td>{}</td><td>{}</td><td>{gesamt}</td><td>{}</td></tr>",
            datum_text(punkt.tag),
            geld(punkt.wertpapiere),
            geld(punkt.bargeld),
            geld(aenderung)
        );
        vorher = punkt.gesamt;
    }
    text.push_str("</tbody></table></div></details>");
}

fn entwicklung(
    punkte: &[Tagespunkt],
    startgeld: Option<Cent>,
    zeitraum: Zeitraum,
    text: &mut String,
) {
    text.push_str("<section><h2>Entwicklung</h2><p aria-label=\"Zeitraum\">");
    for (auswahl, label) in [
        (Zeitraum::Monat, "1 Monat"),
        (Zeitraum::DreiMonate, "3 Monate"),
        (Zeitraum::Jahr, "1 Jahr"),
        (Zeitraum::Alles, "Alles"),
    ] {
        if auswahl != Zeitraum::Monat {
            text.push_str(" · ");
        }
        let aktiv = if auswahl == zeitraum {
            " aria-current=\"true\""
        } else {
            ""
        };
        let _ = write!(
            text,
            "<a href=\"/papier/depot?zeitraum={}\"{aktiv}>{label}</a>",
            auswahl.als_abfrage()
        );
    }
    text.push_str("</p>");
    if punkte.is_empty() {
        text.push_str(
            "<p>Im gewählten Zeitraum gibt es noch keinen abgeschlossenen Papiertag.</p></section>",
        );
        return;
    }
    text.push_str(
        "<p>Linien: Gesamt (durchgezogen) · Wertpapiere (gestrichelt) · Bargeld (gepunktet)",
    );
    if let Some(startgeld) = startgeld {
        let _ = write!(
            text,
            " · Startgeld {} (dünn gestrichelt)",
            geld(Some(startgeld))
        );
    } else {
        text.push_str(" · Startgeld nicht belegbar");
    }
    text.push_str("</p>");
    text.push_str(&depot_lage::diagramm::svg_mit_startgeld(punkte, startgeld));
    zahlen_je_tag(punkte, text);
    text.push_str("</section>");
}

fn reifezeile(text: &mut String, titel: &str, wert: &str, erfuellt: Option<bool>) {
    let (klasse, status) = match erfuellt {
        Some(true) => ("gut", "Erfüllt"),
        Some(false) => ("halt", "Offen"),
        None => ("offen", "Nicht belegt"),
    };
    let _ = write!(
        text,
        "<li><strong class=\"{klasse}\">{status}</strong> · {titel} · {wert}</li>"
    );
}

fn reifedatum(tag: Datum) -> String {
    format!("{:02}.{:02}.", tag.tag(), tag.monat())
}

fn reife_werte(text: &mut String, reife: &depot_lage::reife::Reife) {
    let paar = |(depot, korb)| format!("{} / Korb {}", prozent(depot), prozent(korb));
    let netto_status = reife.netto_erfuellt();
    let mut netto = reife.netto_tag.zip(reife.netto_bp).map_or_else(
        || "Kein vollständiger Nettovergleich".to_owned(),
        |(tag, werte)| format!("am {}: {}", reifedatum(tag), paar(werte)),
    );
    if netto_status.is_none() {
        if let Some(tag) = reife.letzter_vergleichstag {
            let grund = reife
                .luecken
                .iter()
                .find(|(datum, _)| *datum == tag)
                .map_or("Nettovergleich nicht berechenbar", |(_, grund)| grund);
            let _ = write!(netto, " · {} {}", reifedatum(tag), maskiere(grund));
        } else {
            netto.push_str(" · Kein Vergleichstag");
        }
    }
    reifezeile(
        text,
        "Netto über dem Korb nach gebuchten Ausführungskosten und KI-Kosten",
        &netto,
        netto_status,
    );
    let mut rueckgang = reife.rueckgang_bp.map_or_else(
        || "Kein belegbarer Rückgang".to_owned(),
        |werte| {
            if reife.luecken.is_empty() {
                paar(werte)
            } else {
                format!("Untergrenze {}", paar(werte))
            }
        },
    );
    if !reife.luecken.is_empty() {
        let _ = write!(rueckgang, " · Lücken: {}", reife.luecken.len());
        for (tag, grund) in reife.luecken.iter().take(5) {
            let _ = write!(rueckgang, " · {} {}", reifedatum(*tag), maskiere(grund));
        }
        if reife.luecken.len() > 5 {
            rueckgang.push_str(" · …");
        }
    } else if reife.letzter_vergleichstag.is_none() {
        rueckgang.push_str(" · Kein Vergleichstag");
    } else if reife.rueckgang_bp.is_none() {
        rueckgang.push_str(" · Berechnung fehlgeschlagen");
    }
    reifezeile(
        text,
        "Größter Rückgang höchstens wie beim Korb",
        &rueckgang,
        reife.rueckgang_erfuellt(),
    );
}

fn reifeampel(
    d: &crate::Dienst,
    stand: &depot_journal::Stand,
    werte: &[depot_kern::liste::Wert],
    jetzt: Zeitpunkt,
    text: &mut String,
) {
    let reife = depot_lage::reife::ermittle(stand, werte, &depot_kern::Grenzen::standard());
    text.push_str("<section id=\"papier-reife\"><h3>Papier-Ampel V8</h3><p>Zeigt, ob der interne Papierhandel trägt. Die Echtgeldfreigabe richtet sich nach <a href=\"https://github.com/Funcry241/DepotSchlopf/blob/main/docs/ARCHITEKTUR.md#18-festschreibung-startwerte\">Kapitel 18 der Architektur</a>.</p><ul>");
    reifezeile(
        text,
        "40 abgeschlossene Börsentage",
        &format!("{} von 40", reife.handelstage),
        Some(reife.genug_tage()),
    );
    let offen = if reife.offene_positionen == 1 {
        "offene Position"
    } else {
        "offene Positionen"
    };
    let kern = if reife.kernanlage {
        " · Kernanlage zählt nicht"
    } else {
        ""
    };
    reifezeile(
        text,
        "30 abgeschlossene Trades",
        &format!(
            "{} von 30 abgeschlossen (Verkäufe mit belegtem Netto) · {} {offen}{kern}",
            reife.trades, reife.offene_positionen
        ),
        Some(reife.genug_trades()),
    );
    reife_werte(text, &reife);
    match crate::analyse::reifebericht(d, stand, jetzt) {
        Ok(bericht) => {
            let titel = format!(
                "Prüfbericht ohne Rot ({}–{})",
                reifedatum(bericht.von),
                reifedatum(bericht.bis),
            );
            let punkte = match bericht.rote_punkte {
                0 => "0 rote Punkte".to_owned(),
                1 => "1 roter Punkt".to_owned(),
                anzahl => format!("{anzahl} rote Punkte"),
            };
            let wert = format!("{punkte} · <a href=\"/aufgaben#exporte\">Zum Analyse-Export</a>");
            reifezeile(text, &titel, &wert, Some(bericht.rote_punkte == 0));
        }
        Err(grund) => reifezeile(text, "Prüfbericht ohne Rot", grund, None),
    }
    text.push_str("</ul>");
    for (tag, grund) in &reife.ausgelassen {
        let _ = write!(
            text,
            "<p class=\"leise\">{} kein Vergleichstag: {}</p>",
            reifedatum(*tag),
            maskiere(grund),
        );
    }
    text.push_str("</section>");
}

pub fn inhalt(d: &crate::Dienst, jetzt: Zeitpunkt, zeitraum: Zeitraum) -> (String, bool) {
    let daten = d.wurzel.join("daten");
    let mut text = format!(
        "<section class=\"papierkopf\"><h2>Internes Papierdepot</h2><p class=\"leise\">Stand {}</p></section>",
        zeit_text(jetzt)
    );
    let mut cache = d
        .depot_lesecache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let lesbar = depot_lage::mit_anzeigecache(&daten, &mut cache, |zugang, _| {
        let stand = match zugang {
            Zugang::Offen(stand) if !stand.toepfe().is_empty() => stand,
            Zugang::NichtEingerichtet | Zugang::Offen(_) => {
                text.push_str("<p>Noch kein Depot: Es entsteht mit dem ersten Papiertag.</p>");
                return true;
            }
            Zugang::Belegt => {
                text.push_str("<p class=\"offen\">Journal in Benutzung. Der Depotstand wird beim nächsten Abruf geprüft.</p>");
                return false;
            }
            Zugang::Fehler(grund) => {
                let _ = write!(text, "<p class=\"halt\">Halt: {}</p>", maskiere(grund));
                return true;
            }
        };
        let Ok(werte) = depot_kern::liste::beobachtungsliste() else {
            text.push_str("<p class=\"halt\">Die Beobachtungsliste ist unlesbar.</p>");
            return true;
        };
        let lage = depot_lage::depotstand(stand, &werte);
        let startgeld = depot_lage::startgeld(stand);
        kennzahlen(&lage, jetzt, &mut text);
        depot_lage::html::splitbewertung(&lage, &mut text);
        let bar = cash(&lage, &mut text);
        let verlauf = depotverlauf(stand, &werte);
        positionen(&verlauf, &lage, bar, startgeld, Some(stand), &mut text);
        orders(stand, &werte, &mut text);
        depot_lage::html::ausfuehrungsbilanz(&lage, &mut text);
        let ab = jetzt.frankfurt_tag().and_then(|heute| zeitraum.ab(heute));
        let stand_tag = verlauf
            .iter()
            .map(|p| p.tag)
            .max()
            .map_or_else(String::new, |tag| {
                format!(
                    r#" data-fach="papier/depot" data-stand="{}{:02}{:02}""#,
                    tag.jahr(),
                    tag.monat(),
                    tag.tag()
                )
            });
        let _ = write!(
            text,
            r#"<details id="depot-rueckblick"><summary{stand_tag}>Entwicklung und Handelsbilanz</summary>"#
        );
        entwicklung(im_zeitraum(&verlauf, ab), startgeld, zeitraum, &mut text);
        if let Some(heute) = jetzt.frankfurt_tag() {
            depot_lage::leerlauf::html(stand, &verlauf, heute, &mut text);
        }
        handelsbilanz::abschnitt(
            stand,
            &werte,
            ab,
            &depot_kern::Grenzen::standard(),
            &mut text,
        );
        text.push_str("</details>");
        reifeampel(d, stand, &werte, jetzt, &mut text);
        text.push_str("<p class=\"leise\">Nur Papiergeld. Depotwerte zum abgerundeten Cent, Einstand aufgerundet. Offene Ergebnisse werden vor dem Abrunden summiert.</p>");
        true
    });
    (text, lesbar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_lage::{Position, TopfLage};

    fn lage() -> DepotLage {
        DepotLage {
            splitgesperrt: Vec::new(),
            kurse_vom: None,
            toepfe: vec![TopfLage {
                topf: TopfId::A,
                bargeld: Cent(500_000),
                frei: Some(Cent(499_000)),
                vorgemerkt: Some(Cent::NULL),
                nicht_gutgeschrieben: Some(Cent(1_000)),
                naechste_valuta: depot_kern::Datum::neu(2026, 11, 17),
                wert: None,
                positionen: vec![Position {
                    isin: "DE0007164600".into(),
                    name: "<b>X&Y</b>".into(),
                    stueck: 1,
                    wert: None,
                    kurs: None,
                    einstand: None,
                    gv: None,
                    gv_bp: None,
                    stoppkurs: None,
                    stoppabstand: None,
                }],
            }],
            gesamt: None,
            tagesergebnis: Tagesergebnis::OhneKurstag,
            letzter_abschluss: None,
            hoechststand: None,
            auftraege: Vec::new(),
            ausfuehrungen: Vec::new(),
            vergleich: None,
        }
    }

    #[test]
    fn reines_echtbargeld_verlangt_keinen_kurs_aber_einen_eindeutigen_stand() -> Result<(), String>
    {
        let jetzt = Zeitpunkt::lies("2026-12-17T10:00:00Z").ok_or("Zeitpunkt")?;
        let anzeige = |d: DepotLage, offen| echt_kurz(d, jetzt, "Probe", None, offen).html;
        let fehlt = "Depotwert</dt><dd>OFFEN";
        let mut d = lage();
        assert!(
            anzeige(d.clone(), false).contains(fehlt),
            "Position ohne Kurs"
        );
        let topf = d.toepfe.first_mut().ok_or("Topf A")?;
        topf.positionen.clear();
        assert!(anzeige(d.clone(), true).contains(fehlt), "Offener Auftrag");
        let bar = anzeige(d.clone(), false);
        assert!(bar.contains(r#"data-schluessel="echt-gesamt" data-wert="500000""#));
        assert!(bar.contains("Gewinn/Verlust seit Start</dt><dd>OFFEN"));
        assert!(!bar.contains("Schlusskurse nicht belegt"));
        d.toepfe.clear();
        let leer = anzeige(d, false);
        assert!(leer.contains(fehlt) && leer.contains("Bargeld</dt><dd>OFFEN"));
        Ok(())
    }

    #[test]
    fn depot_maskiert() {
        let mut html = String::new();
        positionen(&[], &lage(), None, None, None, &mut html);
        assert!(html.contains("&lt;b&gt;X&amp;Y&lt;/b&gt;"));
        assert!(!html.contains("<b>X&Y</b>"));
        assert_eq!(html.matches("DE0007164600").count(), 1);
        assert!(html.contains("title=\"DE0007164600\""));
    }

    fn bewertete_position(mut position: Position, kurs: &str, einstand: i64) -> Position {
        position.kurs = Preis::lies_euro(kurs);
        position.wert = position
            .kurs
            .and_then(|kurs| kurs.mal_stueck(1, Rundung::Ab));
        position.einstand = Some(Cent(einstand));
        position
    }

    #[test]
    fn positionssummen_zeigen_gewinn_verlust_und_runden_erst_nach_dem_addieren()
    -> Result<(), String> {
        let mut depot = lage();
        let topf = depot.toepfe.first_mut().ok_or("Testtopf fehlt")?;
        let muster = topf.positionen.first().ok_or("Testposition fehlt")?.clone();
        topf.positionen = vec![
            bewertete_position(muster.clone(), "10.005", 1_000),
            bewertete_position(muster.clone(), "10.005", 1_000),
            bewertete_position(muster.clone(), "10.005", 1_000),
            bewertete_position(muster.clone(), "9.99", 1_000),
            bewertete_position(muster, "10.00", 1_000),
        ];
        depot.gesamt = Some(Cent(504_999));
        let mut html = String::new();
        kennzahlen(
            &depot,
            Zeitpunkt::lies("2026-12-11T12:00:00Z").ok_or("Testzeit fehlt")?,
            &mut html,
        );
        positionen(
            &[],
            &depot,
            Some(Cent(500_000)),
            Some(Cent(500_000)),
            None,
            &mut html,
        );
        assert!(html.contains("data-schluessel=\"depot-offene-gewinne\" data-wert=\"1\""));
        assert!(html.contains("data-schluessel=\"depot-offene-verluste\" data-wert=\"-1\""));
        assert!(html.contains("data-schluessel=\"depot-offen-gesamt\" data-wert=\"0\""));
        assert!(html.contains("data-schluessel=\"depot-start\" data-wert=\"4999\""));
        assert_eq!(html.matches("Seit Start").count(), 1);
        assert!(html.contains("<tfoot>") && html.contains("Wertpapiere gesamt"));
        assert!(html.contains("Depot gesamt</th><td>5.049,99 €</td>"));
        Ok(())
    }

    #[test]
    fn positionssummen_melden_fehlende_kurse_und_unterscheiden_ein_leeres_depot()
    -> Result<(), String> {
        let mut depot = lage();
        let mut html = String::new();
        positionen(&[], &depot, Some(Cent(500_000)), None, None, &mut html);
        assert!(html.contains("kein Kurs für 1 Position"));
        assert!(html.contains("Offen gesamt –"));
        assert!(!html.contains("Depot gesamt</th>"));

        let topf = depot.toepfe.first_mut().ok_or("Testtopf fehlt")?;
        let muster = topf.positionen.first().ok_or("Testposition fehlt")?.clone();
        topf.positionen
            .push(bewertete_position(muster, "10.01", 1_000));
        html.clear();
        positionen(&[], &depot, Some(Cent(500_000)), None, None, &mut html);
        assert!(html.contains("kein Kurs für 1 Position"));
        assert!(html.contains("data-schluessel=\"depot-offen-gesamt\" data-wert=\"1\""));
        assert!(html.contains("Teilbewertung"));
        assert!(!html.contains("Depot gesamt</th>"));

        depot
            .toepfe
            .first_mut()
            .ok_or("Testtopf fehlt")?
            .positionen
            .clear();
        depot.gesamt = Some(Cent(500_000));
        html.clear();
        positionen(
            &[],
            &depot,
            Some(Cent(500_000)),
            Some(Cent(500_000)),
            None,
            &mut html,
        );
        assert!(html.contains("data-schluessel=\"depot-offen-gesamt\" data-wert=\"0\""));
        assert!(html.contains("Depot gesamt</th><td>5.000,00 €</td>"));
        assert!(!html.contains("nur für bewertbare Positionen"));
        Ok(())
    }

    #[test]
    fn depot_cash_valuta() {
        let mut html = String::new();
        assert_eq!(cash(&lage(), &mut html), Some(Cent(500_000)));
        assert!(
            html.contains("data-wert=\"1000\">10,00 €</span> (frei ab 17.11.2026)"),
            "{html}"
        );
    }

    #[test]
    fn papierampel_zeigt_alten_vergleich_und_hoechstens_fuenf_luecken() -> Result<(), String> {
        let datum = |tag| Datum::neu(2026, 11, tag).ok_or("Datum".to_owned());
        let reife = depot_lage::reife::Reife {
            netto_tag: Some(datum(3)?),
            netto_bp: Some((100, 50)),
            letzter_vergleichstag: Some(datum(11)?),
            rueckgang_bp: Some((0, 100)),
            luecken: [4, 5, 6, 9, 10, 11]
                .into_iter()
                .map(|tag| Ok((datum(tag)?, "Korbkurs <ISIN> fehlt".into())))
                .collect::<Result<_, String>>()?,
            ..Default::default()
        };
        let mut html = String::new();
        reife_werte(&mut html, &reife);
        assert_eq!(html.matches("Nicht belegt</strong>").count(), 2, "{html}");
        assert!(html.contains("am 03.11.: +1,00 % / Korb +0,50 %"), "{html}");
        assert!(
            html.contains("11.11. Korbkurs &lt;ISIN&gt; fehlt"),
            "{html}"
        );
        assert!(
            html.contains("Untergrenze ±0,00 % / Korb +1,00 %"),
            "{html}"
        );
        assert!(html.contains("Lücken: 6"), "{html}");
        let (_, luecken) = html.split_once("Lücken: 6").ok_or("Lücken fehlen")?;
        assert_eq!(luecken.matches("Korbkurs").count(), 5, "{html}");
        assert!(!luecken.contains("11.11."), "{html}");
        assert!(luecken.contains("· …"), "{html}");
        assert!(!html.contains("<ISIN>"), "{html}");
        Ok(())
    }

    #[test]
    fn zahlen_je_tag_markiert_fehlende_bewertung() -> Result<(), String> {
        let mut html = String::new();
        let punkt = Tagespunkt {
            tag: depot_kern::Datum::neu(2026, 11, 13).ok_or("Datum")?,
            wertpapiere: None,
            bargeld: Some(Cent(900_000)),
            gesamt: None,
            grund: Some("Kurs fehlt für <Siemens>".into()),
            kurstage: Vec::new(),
            wissen: None,
            belege: std::collections::BTreeMap::new(),
            kursbezug: std::collections::BTreeMap::new(),
            ersatz: Vec::new(),
            topfwerte: std::collections::BTreeMap::new(),
        };
        zahlen_je_tag(&[punkt], &mut html);
        assert!(html.contains("nicht bewertbar: Kurs fehlt für &lt;Siemens&gt;"));
        assert!(html.contains("<td>9.000,00 €</td>"));
        Ok(())
    }
}
