//! Gemeinsame Bedienplatte. Wegen der Sperren der Seiten erst nach dem Rendern einsetzen.
use crate::{Umwelt, werkbank::Dienst};
use depot_journal::{
    bereich::{Bereich, Echt},
    bereichshalt, ibkr_abruf,
};
use depot_kern::{BeraterId, Zeitpunkt};
use depot_lage::html::maskiere;
use std::fmt::Write as _;

// Ein SVG-Fragment für beide Größen. 19,98° ist fest und kein Messwert.
macro_rules! bogeninstrument {
    () => {
        r#"<g fill="none" stroke="currentColor">
<path stroke-width="6" d="M9 49A41 41 0 0 1 91 49V58Q91 85 61 85H9Z"/>
<g transform="rotate(-60 50 49)">
<path stroke-width="4" d="M50 9V18"/>
</g>
<g transform="rotate(-30 50 49)">
<path stroke-width="4" d="M50 9V18"/>
</g>
<path stroke-width="4" d="M50 9V20"/>
<g transform="rotate(30 50 49)">
<path stroke-width="4" d="M50 9V18"/>
</g>
<g transform="rotate(60 50 49)">
<path stroke-width="4" d="M50 9V18"/>
</g>
<g transform="rotate(19.98 50 53)">
<path fill="currentColor" stroke="none" d="M46 51L50 21L54 51Z"/>
</g>
<circle cx="50" cy="53" r="5" stroke-width="4"/>
<path stroke-width="6" d="M42 40H32A7.5 7.5 0 0 0 32 55H44M56 55H68A7.5 7.5 0 0 1 68 70H25"/>
</g>"#
    };
}
pub(crate) const WERKZEICHEN: &str = bogeninstrument!();

// Schmale Gravurschrift und Werkzeichen bleiben auch ohne installierte DIN-Schrift gleich.
pub const LOGO: &str = concat!(
    r#"<svg viewBox="0 0 246 38" width="246" height="38" aria-hidden="true">
<title>DepotSchlopf</title>
<g fill="none" stroke="currentColor">
<g transform="scale(0.38)">"#,
    bogeninstrument!(),
    r#"</g>
<path stroke-width="2.8" d="M49 8H54Q60 8 60 14V24Q60 30 54 30H49Z
M77 8H67V30H77M67 18H75
M83 31V8H89Q94 8 94 13V15Q94 20 89 20H83
M100 13A5.5 5.5 0 0 1 111 13V25A5.5 5.5 0 0 1 100 25Z
M116 8H129M122.5 8V31
M144 13C144 5.5 133.5 5.5 133.5 13C133.5 20 144.5 17 144.5 25C144.5 32.5 133 32.5 133 25
M161 14V13A5.5 5.5 0 0 0 150 13V25A5.5 5.5 0 0 0 161 25V24
M167 7V31M167 18H178M178 7V31
M185 7V30H195
M199 13A5.5 5.5 0 0 1 210 13V25A5.5 5.5 0 0 1 199 25Z
M217 31V8H223Q228 8 228 13V15Q228 20 223 20H217
M234 31V8H245M234 18H243"/>
</g></svg>"#
);

pub(super) fn get(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &crate::http::Anfrage,
    jetzt: Zeitpunkt,
    pfad: &str,
) -> Option<Vec<u8>> {
    let inhalt = match pfad {
        "/teil/takt" => return Some(crate::anzeige::takt(d, u, jetzt)),
        "/teil/staende" => return Some(crate::teilstand::antwort(d, u, jetzt, a)),
        "/teil/statuspanel" => {
            return Some(crate::statuspanel::antwort(
                d,
                &a.abfrage,
                jetzt,
                a.kopf("x-anzeigetakt") == Some("1"),
            ));
        }
        "/teil/auswertung" => crate::analyse::auswertung::html(d, jetzt, &a.abfrage),
        "/teil/chronik" => crate::analyse::chronik::html(d, u, jetzt, &a.abfrage),
        "/teil/instrumente" => crate::analyse::instrumente::html(d, jetzt, &a.abfrage),
        "/teil/echt-gateway" if a.pfad == pfad => crate::bereichsweb::gateway_teil(d),
        "/teil/echtstand" if a.pfad == pfad => {
            crate::anzeige::vor_abruf(d, u, jetzt);
            crate::echtstand::teil(d, jetzt)
        }
        "/teil/lage" => crate::lagezeile::html(d, u, jetzt, a.abfrage.strip_prefix("seite=")?)?,
        "/teil/front" => werte(d, u, jetzt),
        "/teil/klappe" => klappe(d, u, jetzt),
        "/teil/not-halt" => halt(d),
        _ => return None,
    };
    Some(crate::http::antwort(200, crate::HTML, inhalt.as_bytes()))
}

pub(super) fn halt(d: &Dienst) -> String {
    let stand = match depot_journal::bereichshalt::nothalt_aktiv(&d.wurzel.join("daten")) {
        Ok(true) => "gesetzt",
        Ok(false) => "frei",
        Err(_) => "offen",
    };
    format!(
        r#"<i hidden data-start="{}" data-nothalt="{stand}"></i>"#,
        maskiere(&d.start)
    )
}

pub(super) fn einsetzen(
    d: &Dienst,
    u: &dyn Umwelt,
    jetzt: Zeitpunkt,
    antwort: Vec<u8>,
    stand: Option<&(String, String)>,
    mehr_offen: bool,
) -> Vec<u8> {
    let Some((kopf, seite)) = std::str::from_utf8(&antwort)
        .ok()
        .and_then(|s| s.split_once("\r\n\r\n"))
        .filter(|(k, s)| {
            k.contains("\r\nContent-Type: text/html")
                && s.starts_with("<!doctype html>")
                && s.contains("<!--STOPP-->")
        })
    else {
        return antwort;
    };
    let Some(status) = kopf
        .split_ascii_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
    else {
        return antwort;
    };
    // Ablehnungen wegen fremder Herkunft oder ungültiger Formulardaten
    // enthalten nie das lokale Formulargeheimnis.
    if status == 403 {
        return antwort;
    }
    let stopp = format!(
        r#"<section class="not-halt" id="not-halt"><form method="post" action="/not-halt" data-pilz>
<input type="hidden" name="t" value="{}">
<button type="submit" aria-label="Not-Halt: Papiergeld und Echtgeld anhalten" aria-describedby="haltwirkung"><span>{}</span>NOT-HALT</button>
<small id="haltwirkung">Neue Aufträge beider Bereiche stoppen</small>
<div class="haltmeldung"><output role="status" aria-live="assertive"></output><span class="entriegelung">Zum Lösen: Halt aufheben</span></div>
</form></section>"#,
        maskiere(&d.token),
        crate::seiten::TASTZEICHEN
    );
    let ansicht = seite
        .split_once("<!--LAGE-")
        .and_then(|(_, rest)| rest.split_once("-->"))
        .map(|(name, _)| name);
    let (front, zeile) = kopf_aus_speicher(d, jetzt, ansicht).unwrap_or_else(|| {
        let front = werte(d, u, jetzt);
        let zeile = ansicht.and_then(|name| crate::lagezeile::html(d, u, jetzt, name));
        (front, zeile)
    });
    let lage = ansicht
        .zip(zeile)
        .map(|(name, html)| (format!("<!--LAGE-{name}-->"), html));
    let messung = ["papier", "echt"].into_iter().find_map(|art| {
        let marke = format!("<!--MESSUNG-{art}-->");
        seite.contains(&marke).then(|| {
            (
                marke,
                crate::analyse::instrumente::html(d, jetzt, &format!("profil={art}")),
            )
        })
    });
    let mehr = if mehr_offen && status == 200 {
        mehr_erststand(
            seite,
            |profil| crate::statuspanel::inhalt(d, profil, jetzt, true),
            || klappe(d, u, jetzt),
        )
    } else {
        None
    };
    let meta = stand.filter(|_| status == 200).map(|(v, teile)| {
        format!(r#"<meta name="erststand" content="{v}" data-teilversionen="{teile}"></head>"#)
    });
    let html = rahmen_fuellen(
        seite,
        meta.as_deref(),
        &front,
        &stopp,
        messung.as_ref(),
        mehr.as_ref(),
        lage.as_ref(),
    );
    crate::http::antwort(status, crate::HTML, html.as_bytes())
}

// Das Profil kommt aus der Seite. Bei Standwechsel bleibt Mehr für diese Seite
// geschlossen. Der nächste Seitenaufruf versucht es mit derselben Einstellung erneut.
fn mehr_erststand(
    seite: &str,
    panel: impl FnOnce(&str) -> Result<String, crate::statuspanel::Fehler>,
    klappe: impl FnOnce() -> String,
) -> Option<(String, String)> {
    let (_, rest) = seite.split_once(r#"data-teil="/teil/statuspanel?"#)?;
    let (profil, _) = rest.split_once('"')?;
    let status = panel(profil).ok()?;
    Some((klappe(), status))
}

// Beim Seitenwechsel die Quellen für beide Zeilen nur einmal prüfen. Nur einen
// vollständigen Stand übernehmen und vor allen weiteren Zugriffen entsperren.
fn kopf_aus_speicher(
    d: &Dienst,
    jetzt: Zeitpunkt,
    ansicht: Option<&str>,
) -> Option<(String, Option<String>)> {
    let s = crate::anzeige::lesen(d, jetzt);
    // Auch beim direkten Seitenwechsel ohne offenen Ereigniskanal nachprüfen.
    if s.aufgaben_faellig {
        return None;
    }
    let aufgaben = s.aufgaben.clone()?;
    let zustand = s.front.clone()?;
    let lage = s.lage.clone()?;
    let echt = s.echtstand.clone()?;
    drop(s);
    let front = mit_lampe(d, &zustand, &aufgaben.lampe(d, jetzt));
    let zeile = ansicht
        .and_then(|name| crate::lagezeile::aus_stand(d, jetzt, name, &lage, &echt, &aufgaben));
    Some((front, zeile))
}

// Reihenfolge aus rahmen_mit_kopf. Nur in der Vorlage suchen und den
// langen Seiteninhalt hinter dem Kopf genau einmal kopieren.
fn rahmen_fuellen(
    seite: &str,
    meta: Option<&str>,
    front: &str,
    stopp: &str,
    messung: Option<&(String, String)>,
    mehr: Option<&(String, String)>,
    lage: Option<&(String, String)>,
) -> String {
    let mut html = String::with_capacity(
        seite
            .len()
            .saturating_add(front.len())
            .saturating_add(stopp.len())
            .saturating_add(meta.map_or(0, str::len))
            .saturating_add(messung.map_or(0, |m| m.1.len()))
            .saturating_add(mehr.map_or(0, |(k, p)| k.len().saturating_add(p.len())))
            .saturating_add(lage.map_or(0, |l| l.1.len())),
    );
    let mut rest = seite;
    let mut einfuegen = |marke: &str, wert: &str| {
        if let Some((vor, nach)) = rest.split_once(marke) {
            html.push_str(vor);
            html.push_str(wert);
            rest = nach;
        }
    };
    if let Some(m) = meta {
        einfuegen("</head>", m);
    }
    einfuegen("<!--WERTE-->", front);
    einfuegen("<!--STOPP-->", stopp);
    if let Some((marke, wert)) = messung {
        einfuegen(marke, wert);
    }
    if let Some((klappe, panel)) = mehr {
        einfuegen(r#"<details id="mehr">"#, r#"<details id="mehr" open>"#);
        einfuegen("<!--KLAPPE-->", klappe);
        einfuegen("<!--STATUS-->", panel);
    } else {
        einfuegen("<!--KLAPPE-->", "");
        einfuegen("<!--STATUS-->", "");
    }
    if let Some((marke, wert)) = lage {
        einfuegen(marke, wert);
    }
    html.push_str(rest);
    html
}

fn betriebsart(d: &Dienst, jetzt: Zeitpunkt, echt: bool) -> &'static str {
    let daten = d.wurzel.join("daten");
    let ordner = if echt {
        daten.join("echt")
    } else {
        daten.clone()
    };
    if bereichshalt::nothalt_aktiv(&daten) == Ok(true)
        || bereichshalt::ist_kontoverwechslung(&daten) == Ok(true)
        || bereichshalt::ist_bereichshalt(&daten, &ordner) == Ok(true)
    {
        return "HALT";
    }
    if echt {
        return match Bereich::<Echt>::laden(&daten) {
            Ok(None) => "AUS",
            Ok(Some(_)) if bereichshalt::pruefe(&daten, &ordner).is_err() => "HALT",
            Ok(Some(_)) => crate::echtstand::lesen(d, jetzt).status.kopf,
            Err(_) => "OFFEN",
        };
    }
    let z = d.sperre();
    if z.zeitplan_fehler.is_some() || z.lage_veraltet {
        return "OFFEN";
    }
    if !z.zeitplan.an {
        return "AUS";
    }
    drop(z);
    if bereichshalt::pruefe(&daten, &ordner).is_err() {
        return "HALT";
    }
    if crate::ib_gateway_start::anmeldung(d, jetzt) != crate::ib_gateway_start::Anmeldung::Erledigt
    {
        return "OFFEN";
    }
    match crate::gemeinsam::bereichsstaende(d, jetzt).0.befund {
        crate::gemeinsam::Befund::Gut => "AKTIV",
        _ => "OFFEN",
    }
}

fn betriebspaar(p: &str, e: &str) -> String {
    // #780 G6: Beispiel für den geplanten EUNL-Anteil (9.700 € bei 5–7 % pro Jahr).
    let hinweis = if e == "AUS" {
        "<small title=\"Annahme: 9.700 € zu 5 bis 7 % pro Jahr\">EUNL-Beispiel (keine Prognose) · Möglicher entgangener Ertrag <span class=\"zahl\">ca. 40–57 €/Monat</span> · Schlechtes Jahr <span class=\"zahl\">−20 bis −40 %</span></small>"
    } else {
        ""
    };
    format!(
        r#"<div class="betriebspaar"><a href="/papier/" data-zustand="{p}">Papiergeld <b>{p}</b></a><a href="/echt/" data-zustand="{e}">Echtgeld <b>{e}</b></a>{hinweis}</div>"#
    )
}

#[test]
fn wartebeispiel_nur_bei_echtgeld_aus() {
    let bild = betriebspaar("AKTIV", "AUS");
    assert!(bild.contains("Echtgeld <b>AUS</b></a><small title=\"Annahme: 9.700 € zu 5 bis 7 % pro Jahr\">EUNL-Beispiel (keine Prognose) · Möglicher entgangener Ertrag <span class=\"zahl\">ca. 40–57 €/Monat</span> · Schlechtes Jahr <span class=\"zahl\">−20 bis −40 %</span></small></div>"));
    for echt in ["AKTIV", "HALT", "OFFEN", "PRÜFT", "GESPERRT", "WARTET"] {
        assert!(!betriebspaar("AUS", echt).contains("<small"));
    }
}

pub(super) fn werte(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let lampe = crate::aufgaben::lesen(d, u, jetzt).lampe(d, jetzt);
    let zustand = crate::anzeige::baustein(
        d,
        jetzt,
        crate::anzeige::Baustein::Front,
        |s| &mut s.front,
        true,
        || betriebspaar(betriebsart(d, jetzt, false), betriebsart(d, jetzt, true)),
    )
    .unwrap_or_else(|| "Stand ungeklärt".to_owned());
    mit_lampe(d, &zustand, &lampe)
}

fn mit_lampe(d: &Dienst, zustand: &str, lampe: &str) -> String {
    // Nur der gemeinsame Not-Halt drückt den Pilz. Ein Bereichshalt kann
    // dieselbe Beschriftung „HALT“ tragen, ohne den Taster zu verriegeln.
    format!("{}{zustand}{lampe}", halt(d))
}

fn kontaktzeit(zeit: Option<Zeitpunkt>, jetzt: Zeitpunkt) -> Option<String> {
    let t = zeit.filter(|t| *t <= jetzt)?;
    Some(format!(
        r#"{0} · <span data-zeit="{1}" data-zeitart="alter">–</span>"#,
        depot_lage::zeit_text(t),
        t.sekunden()
    ))
}

fn papierkontakt(
    stand: Option<ibkr_abruf::Abrufstand>,
    jetzt: Zeitpunkt,
    aufgabe: bool,
    eingerichtet: bool,
) -> String {
    use crate::ib_gateway_start::{Anmeldung, einstufen};

    let anmeldung = stand.map_or(Anmeldung::Offen, |s| einstufen(s, jetzt));
    let anmelden = aufgabe && anmeldung == Anmeldung::Noetig;
    let frisch = eingerichtet && !aufgabe && anmeldung == Anmeldung::Erledigt;
    let erfolg = kontaktzeit(stand.and_then(|s| s.erfolg.map(|a| a.0)), jetzt);
    let (licht, text) = if anmelden {
        ("bernstein", "Papier-Gateway anmelden")
    } else if stand.is_some_and(|s| s.fehlgeschlagen) {
        ("rot", "Letzter Abruf fehlgeschlagen")
    } else if aufgabe {
        ("bernstein", "Papierverbindung prüfen")
    } else if !eingerichtet {
        ("aus", "Nicht eingerichtet")
    } else if stand.and_then(|s| s.erfolg).is_some_and(|(t, _)| t > jetzt) {
        ("rot", "Kontaktzeit prüfen")
    } else if frisch {
        ("gut", "Abruf erfolgreich")
    } else if erfolg.is_some() {
        ("blau", "Aktuell nicht geprüft · Kontakt veraltet")
    } else {
        ("aus", "Noch kein bestätigter Kontakt")
    };
    let wann = match erfolg {
        Some(t) if frisch => format!("{t}<br>"),
        Some(t) => format!("Letzter erfolgreicher Abruf · {t}<br>"),
        None => String::new(),
    };
    let (ziel, link) = if anmelden {
        ("/aufgaben#gateway", "Zur Aufgabe")
    } else if aufgabe {
        ("/aufgaben#gateway", "Papierverbindung prüfen")
    } else {
        ("/papier/einrichtung#ibkr-papier", "Verbindung prüfen")
    };
    format!(
        r#"<p><span class="glas {licht}" aria-hidden="true"></span>{text}</p><small>{wann}Zwischen Abrufen kann das Gateway „API-Client getrennt“ anzeigen. Maßgeblich ist der letzte Abruf in DepotSchlopf.</small><a href="{ziel}">{link}</a>"#
    )
}

fn echtkontakt(
    zeit: Option<Zeitpunkt>,
    jetzt: Zeitpunkt,
    aufgabe: bool,
    eingerichtet: bool,
) -> String {
    let aktuell = zeit
        .and_then(|t| jetzt.sekunden_seit(t))
        .is_some_and(|s| s <= 900);
    let (licht, text) = if aufgabe {
        ("bernstein", "Echt-Gateway anmelden")
    } else if aktuell {
        ("gut", "Kontakt bestätigt")
    } else if !eingerichtet {
        ("aus", "Nicht eingerichtet")
    } else if zeit.is_none() {
        ("aus", "Noch kein bestätigter Kontakt")
    } else if zeit.is_some_and(|t| t > jetzt) {
        ("rot", "Kontaktzeit prüfen")
    } else {
        ("blau", "Aktuell nicht geprüft · Kontakt veraltet")
    };
    let wann = kontaktzeit(zeit, jetzt).map_or_else(
        || "Kein bestätigter Kontakt".into(),
        |t| format!("Letzter Kontakt {t}"),
    );
    format!(
        r#"<p><span class="glas {licht}" aria-hidden="true"></span>{text}</p><small>{wann}</small>"#
    )
}

fn klappe(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let (papieraufgabe, echtaufgabe) = crate::aufgaben::gateway_aufgaben(d, u, jetzt);
    let daten = d.wurzel.join("daten");
    let papier = crate::ibkr_papier::konto(d)
        .and_then(|konto| ibkr_abruf::lesen(&d.wurzel, &konto).ok().flatten());
    let papierkontakt = papierkontakt(
        papier,
        jetzt,
        papieraufgabe,
        crate::ibkr_papier::gespeichert(d),
    );
    let konto = Bereich::<Echt>::laden(&daten);
    let eingerichtet = !matches!(konto, Ok(None));
    let echt = konto.ok().flatten();
    let echtkontakt = echtkontakt(
        echt.as_ref().and_then(|b| {
            crate::echtstand::letzter_kontakt(
                b.letzte_gatewayidentitaet().ok()?,
                b.letzte_gatewaykontoart().ok()?.as_ref(),
            )
        }),
        jetzt,
        echtaufgabe,
        eingerichtet,
    );
    let echtziel = if echtaufgabe {
        "/aufgaben#echt-gateway"
    } else {
        "/echt/einrichtung#echt-gateway"
    };
    let papierknopf = crate::ib_gateway_start::fensterknopf(d, "papier", jetzt);
    let echtknopf = crate::ib_gateway_start::fensterknopf(d, "echt", jetzt);
    let mut s = crate::seiten::marke(&d.start);
    {
        let z = d.sperre();
        s.push_str(&crate::schmuck::aussagen(
            &z,
            jetzt.frankfurt_tag(),
            d.update_freigabe(&z) == crate::update_angebot::Freigabe::Wartet,
        ));
        for (wer, name) in [(BeraterId::Dachs, "dachs"), (BeraterId::Maus, "maus")] {
            let aktiv = z.berater_warten.contains(&wer) || z.neuro_wartet() == Some(wer);
            let zeit = z
                .letzter_einsatz
                .get(&wer)
                .filter(|t| **t <= jetzt)
                .map_or_else(String::new, |t| depot_lage::zeit_text(*t));
            let _ = write!(
                s,
                r#"<span hidden data-einsatz="{name}" data-aktiv="{aktiv}" data-zeit="{zeit}"></span>"#
            );
        }
    }
    let _ = write!(
        s,
        r#"<div class="gatewaypaar"><div><b>Papiergeld · IB Gateway</b>{papierkontakt}{papierknopf}</div><div><b>Echtgeld · IB Gateway</b>{echtkontakt}<a href="{echtziel}">Verbindung prüfen</a>{echtknopf}</div></div>"#
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn echtkontakt_braucht_aktuellen_beleg() -> Result<(), String> {
        let jetzt = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
        let vor = |s| {
            jetzt
                .sekunden()
                .checked_sub(s)
                .and_then(Zeitpunkt::aus_sekunden)
        };
        let feld = |s| echtkontakt(vor(s), jetzt, false, true);
        assert!(feld(900).contains("glas gut"));
        assert!(feld(901).contains("glas blau") && feld(901).contains("Aktuell nicht geprüft"));
        let kontakt = vor(10800).ok_or("Kontaktzeit")?;
        assert!(feld(10800).contains(&format!(
            r#"data-zeit="{}" data-zeitart="alter">–</span>"#,
            kontakt.sekunden()
        )));
        assert!(!feld(-1).contains("data-zeitart"));
        assert!(!feld(-1).contains("Kontakt bestätigt"));
        assert!(echtkontakt(vor(2), jetzt, true, true).contains("Echt-Gateway anmelden"));
        assert!(echtkontakt(None, jetzt, false, false).contains("glas aus"));
        Ok(())
    }

    #[test]
    fn papieraufgabe_und_fehler_haben_vorrang_vor_frischem_erfolg() -> Result<(), String> {
        let jetzt = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
        let mut stand = ibkr_abruf::Abrufstand {
            erfolg: Some((jetzt, depot_kern::Cent::NULL)),
            fehlgeschlagen: false,
            gatewayfehler: None,
        };
        let feld = |s, aufgabe| papierkontakt(Some(s), jetzt, aufgabe, true);
        let frisch = feld(stand, false);
        assert!(frisch.contains("glas gut") && frisch.contains("Abruf erfolgreich"));
        assert!(frisch.contains(&format!(
            r#"data-zeit="{}" data-zeitart="alter">–</span>"#,
            jetzt.sekunden()
        )));
        assert!(!feld(stand, true).contains("glas gut"));
        stand.fehlgeschlagen = true;
        let fehler = feld(stand, false);
        assert!(fehler.contains("Letzter Abruf fehlgeschlagen"));
        assert!(!fehler.contains("glas gut") && !fehler.contains("anmelden"));
        Ok(())
    }
}

#[test]
fn mehr_bleibt_bei_standwechsel_geschlossen() {
    let vorlage = r#"<details id="mehr"><!--KLAPPE--><section data-teil="/teil/statuspanel?profil=papier"><!--STATUS--></section></details>"#;
    let mut gelesen = false;
    let mehr = mehr_erststand(
        vorlage,
        |profil| {
            assert_eq!(profil, "profil=papier");
            Err(crate::statuspanel::Fehler::Standwechsel)
        },
        || {
            gelesen = true;
            "Gateway".into()
        },
    );
    assert!(!gelesen);
    let html = rahmen_fuellen(vorlage, None, "", "", None, mehr.as_ref(), None);
    assert_eq!(
        html,
        r#"<details id="mehr"><section data-teil="/teil/statuspanel?profil=papier"></section></details>"#
    );
}

#[test]
fn kopf_ersetzt_nur_vorlagen_und_laesst_das_formular_am_platz() {
    let vorlage = "<head></head><!--WERTE--><!--STOPP--><!--MESSUNG-echt--><!--LAGE-echt--><main>Inhalt</main>";
    let stopp = "<button>NOT-HALT</button>";
    let bild = rahmen_fuellen(
        vorlage,
        Some("<meta></head>"),
        "Werte",
        stopp,
        Some(&("<!--MESSUNG-echt-->".into(), "Zeiger".into())),
        None,
        Some(&("<!--LAGE-echt-->".into(), "Lage".into())),
    );
    assert_eq!(
        bild,
        "<head><meta></head>Werte<button>NOT-HALT</button>ZeigerLage<main>Inhalt</main>"
    );
    let ganz = rahmen_fuellen(
        "<!--WERTE--><!--STOPP--><main>Text</main>",
        None,
        "<!--STOPP-->",
        stopp,
        None,
        None,
        None,
    );
    assert_eq!(
        ganz,
        "<!--STOPP--><button>NOT-HALT</button><main>Text</main>"
    );
}
