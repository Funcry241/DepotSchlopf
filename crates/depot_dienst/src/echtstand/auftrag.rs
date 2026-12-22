//! Ausschließlich bestätigte Daten des zugeordneten Echtkontos. Kein Schreibzugriff.
use depot_journal::{
    AuftragsLage, AuftragsZustand as Z, Journal, Stand,
    bereich::{Bereich, Echt},
};
use depot_kern::{Cent, Zeitpunkt, messlatte::ibkr::LANGFRIST};
use depot_lage::{ausfuehrung::Richtung, html::maskiere, zeit_text};
use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Journalstand {
    Fehlt,
    Unlesbar,
    Offen,
    Ungeklaert,
    Abgeschlossen,
}

pub(super) struct Bericht {
    pub art: Journalstand,
    pub html: String,
    pub kurz: Option<crate::depotseite::Kurz>,
    pub fenster: bool,
}

impl Bericht {
    fn leer(art: Journalstand, text: &str) -> Self {
        Self {
            art,
            html: format!("<p>{text}</p>"),
            fenster: false,
            kurz: None,
        }
    }

    pub fn lesen(b: &Bereich<Echt>, jetzt: Zeitpunkt) -> Self {
        let pfad = b.daten().join("journal.txt");
        if matches!(Journal::eingerichtet(&pfad), Ok(false)) {
            return Self::leer(
                Journalstand::Fehlt,
                "Das Echtjournal wird beim ersten erfolgreichen Kontoabgleich eingerichtet.",
            );
        }
        Journal::pruefe_im_hintergrund(&pfad, 48 * 1024 * 1024, &mut || Ok(()), |s, _, _, _, _| {
            Self::aus_stand(s, b.konto(), jetzt)
        })
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            Self::leer(
                Journalstand::Unlesbar,
                "Auftragsstand nicht sicher lesbar. Keine Order erneut aufgeben.",
            )
        })
    }

    fn aus_stand(s: &Stand, konto: &str, jetzt: Zeitpunkt) -> Option<Self> {
        s.echte_reserve(konto).ok()??;
        let fenster = s.echtfenster_frei(jetzt.frankfurt_tag()?);
        let kurz = |auftrag: &str| {
            let werte = depot_kern::liste::beobachtungsliste().ok()?;
            let lage = depot_lage::depotstand(s, &werte);
            // Das Echtjournal belegt genau einen Topf. Kein Papier-Ersatzwert.
            let startgeld = s.startgeld_je_topf(depot_kern::TopfId::A);
            // Das vollständige Journal entscheidet, nicht die gekürzte Auftragsliste der Anzeige.
            let offen = s.offene_auftraege().next().is_some();
            Some(crate::depotseite::echt_kurz(
                lage, jetzt, auftrag, startgeld, offen,
            ))
        };
        if s.auftraege().is_empty() {
            return Some(Self {
                art: Journalstand::Abgeschlossen,
                kurz: kurz("Noch kein Auftrag"),
                html: "<p>Im Echtjournal ist noch kein Auftrag verzeichnet.</p>".into(),
                fenster,
            });
        }
        let (lage, abgeglichen) = s.letzter_echtauftrag()?;
        if lage.beleg.isin.als_str() != LANGFRIST.etf_isin || s.offene_auftraege().nth(1).is_some()
        {
            return None;
        }
        let art = match lage.zustand {
            Z::Unbekannt => Journalstand::Ungeklaert,
            z if z.offen() => Journalstand::Offen,
            Z::Verworfen => Journalstand::Abgeschlossen,
            _ if abgeglichen => Journalstand::Abgeschlossen,
            _ => return None,
        };
        Some(Self {
            art,
            html: zeile(lage, abgeglichen)? + &entscheidungen(s.auftraege()),
            kurz: kurz(&format!(
                "EUNL · {} · {} Stück · {}",
                richtung(lage),
                lage.beleg.stueck,
                zustand(lage)?
            )),
            fenster,
        })
    }
}

fn richtung(a: &AuftragsLage) -> &'static str {
    match a.beleg.richtung {
        Richtung::Kauf => "Kauf",
        Richtung::Verkauf => "Verkauf",
    }
}

fn zustand(a: &AuftragsLage) -> Option<String> {
    let rest = a.beleg.stueck.checked_sub(a.gefuellt())?;
    Some(match a.zustand {
        Z::Unbekannt => "Versand ungeklärt".to_owned(),
        Z::Reserviert => "Reserviert".to_owned(),
        Z::Gesendet => "Versand begonnen, Bestätigung offen".to_owned(),
        Z::Angenommen | Z::Teilgefuellt => format!("{rest} Stück offen"),
        Z::Storniert => format!("{rest} Stück storniert"),
        Z::Verfallen => format!("{rest} Stück verfallen"),
        Z::Gefuellt => "Vollständig ausgeführt".to_owned(),
        Z::Abgelehnt => "Abgelehnt".to_owned(),
        Z::Verworfen => "Ohne Ausführung verworfen".to_owned(),
        Z::Alt => return None,
    })
}

pub(super) fn zeile(a: &AuftragsLage, abgeglichen: bool) -> Option<String> {
    let auftrag = &a.beleg;
    let art = richtung(a);
    let status = zustand(a)?;
    let abgleich = match (a.zustand, abgeglichen) {
        (Z::Verworfen, _) => "Keine Ausführung gebucht",
        (z, true) if !z.offen() => "Abgeschlossen",
        (_, true) => "Zwischenstand belegt",
        (_, false) => "Bestätigung offen",
    };
    let stueck = if !abgeglichen && a.zustand.offen() && a.ausfuehrungen.is_empty() {
        "Noch kein Beleg".to_owned()
    } else {
        format!("{} von {} Stück", a.gefuellt(), auftrag.stueck)
    };
    let gebuehr = if a.ausfuehrungen.is_empty() {
        "–".to_owned()
    } else {
        a.ausfuehrungen
            .iter()
            .try_fold(Cent::NULL, |summe, f| summe.checked_add(f.gebuehr))?
            .to_string()
    };
    let zeit = a
        .versand
        .map(|t| format!(" · {}", zeit_text(t)))
        .unwrap_or_default();
    let mut html = format!(
        r#"<div class="echtbeleg"><h3>EUNL · {art} · Auftrag {}{zeit}</h3>
        <dl><div><dt>Beauftragt</dt><dd>{} Stück · Limit {}</dd></div>
        <div><dt>Ausgeführt laut Beleg</dt><dd>{stueck}</dd></div>
        <div><dt>Gebühren gebucht</dt><dd>{gebuehr}</dd></div>
        <div><dt>Auftragsabgleich</dt><dd>{abgleich}</dd></div></dl><strong>{status}</strong>"#,
        auftrag.nr, auftrag.stueck, auftrag.limit
    );
    if a.zustand.offen() {
        html.push_str(r#"<p class="offen">Keine Order erneut aufgeben. <a href="/aufgaben/erstfreigabe">Auftragsreferenz mit IBKR vergleichen</a></p>"#);
    }
    if !a.ausfuehrungen.is_empty() {
        html.push_str(
            r#"<details id="echt-fuellungen"><summary>Einzelne Ausführungen</summary><ul>"#,
        );
        for f in &a.ausfuehrungen {
            let _ = write!(
                html,
                "<li>{} Stück zu {} · Gebühr {}</li>",
                f.stueck, f.kurs, f.gebuehr
            );
        }
        html.push_str("</ul></details>");
    }
    html.push_str("</div>");
    Some(html)
}

pub(super) fn entscheidungen(auftraege: &[AuftragsLage]) -> String {
    use depot_lage::ausfuehrung::Anlass;
    let mut html = String::from(
        "<details id=\"echt-entscheidungen\"><summary>Entscheidungsprotokoll · letzte EUNL-Aufträge</summary><p>Auftragsgrund und Ausführung sind getrennt. Das Startprofil verkauft bei einer Verlustgrenze nicht automatisch.</p><ol>",
    );
    for a in auftraege
        .iter()
        .rev()
        .filter(|a| a.beleg.isin.als_str() == LANGFRIST.etf_isin)
        .take(10)
    {
        let grund = match (a.beleg.richtung, a.beleg.anlass) {
            (Richtung::Kauf, Anlass::Umschichtung) => "Umschichtung zum Anlageziel",
            (_, Anlass::Umschichtung) => "Umschichtung",
            (_, Anlass::Abbau) => "Bestandsgrenze",
            (_, Anlass::AusstiegPositivliste) => "Wert außerhalb der Positivliste",
            (_, Anlass::Stopp) => "Schutzstopp",
            (_, Anlass::Notbremse) => "Notbremse",
            (_, Anlass::FristOhneBegruendung) => "Frist ohne Haltebegründung abgelaufen",
        };
        let status = zustand(a).unwrap_or_else(|| "Status ungeklärt".to_owned());
        let zeit = a
            .versand
            .map_or_else(|| "Versandzeit offen".to_owned(), zeit_text);
        let fuellung = if a.zustand.offen() && a.ausfuehrungen.is_empty() {
            "Ausführung ungeklärt".to_owned()
        } else {
            format!("{} von {} Stück ausgeführt", a.gefuellt(), a.beleg.stueck)
        };
        let _ = write!(
            html,
            "<li>#{} · {zeit} · {} · {grund} · {fuellung} · {status}</li>",
            a.beleg.nr,
            richtung(a)
        );
    }
    html.push_str("</ol></details>");
    html
}

// Im Speicher ohne Zeitstempel, nach einem Neustart im Dateiformat.
fn meldung(zeile: &str) -> &str {
    super::betriebsstand::lauftext(zeile).unwrap_or(zeile)
}

pub(super) fn haltegrund(zeile: &str) -> Option<&'static str> {
    let grund = meldung(zeile)
        .strip_prefix("[IBKR-Echt] EUNL halten. Kein Auftrag erforderlich.")?
        .trim();
    [
        "Abstand zum Anlageziel unter der Mindestschwelle.",
        "Kaufbudget nach Reserven und Zielgrenze zu klein.",
        "Stückzahl oder Limit außerhalb der Kaufgrenzen.",
        "Mindestvolumen oder Gebührenquote nicht erfüllt.",
        "Auftragsfenster ausgeschöpft.",
    ]
    .into_iter()
    .find(|&g| g == grund)
    .or(Some("Einzelgrund nicht protokolliert."))
}

pub(super) fn letzter_lauf(z: &crate::werkbank::Zustand) -> String {
    use crate::werkbank::Art::{IbkrEchtAbgleich, IbkrEchtWiederanlauf, IbkrEchthandel};
    let mut html = String::new();
    for abgleich in [true, false] {
        let Some(a) = z.verlauf.iter().find(|a| {
            if abgleich {
                a.art == IbkrEchtAbgleich
            } else {
                matches!(a.art, IbkrEchthandel | IbkrEchtWiederanlauf)
            }
        }) else {
            continue;
        };
        let name = if abgleich {
            "Letzter Kontoabgleich"
        } else {
            "Letzte Auftragsprüfung"
        };
        let ergebnis = match a.erfolg {
            Some(true) if abgleich => "Erfolgreich",
            Some(true)
                if a.art == IbkrEchthandel
                    && a.protokoll.iter().any(|z| haltegrund(z).is_some()) =>
            {
                "EUNL halten · kein Auftrag erforderlich"
            }
            Some(true) => "Abgeschlossen",
            Some(false) => "Fehlgeschlagen · Verlauf prüfen",
            None => "Ausgang offen",
        };
        let _ = write!(
            html,
            r#"<p class="leise">{name} · {} · {ergebnis}</p>"#,
            maskiere(&zeit_text(a.ende.unwrap_or(a.start)))
        );
    }
    let mut liste = String::new();
    for a in z
        .verlauf
        .iter()
        .filter(|a| a.art == IbkrEchthandel)
        .take(10)
    {
        let zeit = zeit_text(a.ende.unwrap_or(a.start));
        let grund = match a.erfolg {
            Some(true) => a.protokoll.iter().find_map(|s| haltegrund(s)).map_or_else(
                || "Prüfung abgeschlossen · Richtung und Ausführung nur laut Journal".into(),
                |g| format!("Halten · {g}"),
            ),
            Some(false)
                if a.protokoll.iter().any(|s| {
                    meldung(s) == "[IBKR-Echt] Verlustgrenze erreicht. Echtgeld angehalten."
                }) =>
            {
                "Halt · Verlustgrenze erreicht".into()
            }
            Some(false) => "Prüfung fehlgeschlagen · keine Entscheidung ableiten".into(),
            None => "Ausgang offen".into(),
        };
        let _ = write!(liste, "<li>{zeit} · {grund}</li>");
    }
    if !liste.is_empty() {
        let _ = write!(
            html,
            "<details id=\"echt-handelspruefungen\"><summary>Letzte Handelsprüfungen im Dienstverlauf</summary><ol>{liste}</ol></details>"
        );
    }
    html
}
