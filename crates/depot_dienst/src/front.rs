//! Gemeinsame Bedienplatte. Wegen der Sperren der Seiten erst nach dem Rendern einsetzen.
use crate::{Umwelt, werkbank::Dienst};
use depot_journal::{
    bereich::{Bereich, Echt},
    bereichshalt, ibkr_abruf,
};
use depot_kern::{BeraterId, Zeitpunkt};
use depot_lage::html::maskiere;
use std::fmt::Write as _;

pub const LOGO: &str = r##"<svg viewBox="0 0 220 38" width="220" height="38" aria-hidden="true"><defs><linearGradient id="silber" x2="0%" y2="100%"><stop stop-color="#f8fbff"/><stop offset=".42" stop-color="#d9dde0"/><stop offset=".54" stop-color="#9aa3a8"/><stop offset="1" stop-color="#e8ecee"/></linearGradient></defs><g transform="skewX(-7)" font-size="29" font-weight="800" letter-spacing="-.6"><text x="6" y="30" fill="#121314" textLength="205" lengthAdjust="spacingAndGlyphs">DepotSchlopf</text><text x="6" y="28" fill="url(#silber)" textLength="205" lengthAdjust="spacingAndGlyphs">DepotSchlopf</text></g></svg>"##;

pub(super) fn get(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &crate::http::Anfrage,
    jetzt: Zeitpunkt,
    pfad: &str,
) -> Option<Vec<u8>> {
    let inhalt = match pfad {
        "/teil/takt" => return Some(crate::anzeige::takt(d, jetzt)),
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
    format!(r#"<i data-start="{}" data-nothalt="{stand}"></i>"#, d.start)
}

pub(super) fn einsetzen(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt, antwort: Vec<u8>) -> Vec<u8> {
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
        r#"<section class="not-halt" id="not-halt"><form method="post" action="/not-halt" data-pilz><input type="hidden" name="t" value="{}"><button type="submit" aria-label="Not-Halt: Papiergeld und Echtgeld anhalten" aria-describedby="haltwirkung"><span></span>NOT-HALT</button><small id="haltwirkung">Neue Aufträge beider Bereiche stoppen</small><output role="status" aria-live="assertive"></output></form></section>"#,
        maskiere(&d.token)
    );
    let html =
        seite
            .replacen("<!--STOPP-->", &stopp, 1)
            .replacen("<!--WERTE-->", &werte(d, u, jetzt), 1);
    crate::http::antwort(status, crate::HTML, html.as_bytes())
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
            Ok(Some(_)) => "GESPERRT",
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
    match crate::gemeinsam::bereichsstaende(d).0.befund {
        crate::gemeinsam::Befund::Gut => "LÄUFT",
        _ => "OFFEN",
    }
}

pub(super) fn werte(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> String {
    let lampe = crate::aufgaben::lampe(d, u, jetzt);
    let zustand=crate::anzeige::baustein(d,jetzt,|s|&mut s.front,true,||{
        let p=betriebsart(d,jetzt,false);
        let e=betriebsart(d,jetzt,true);
        format!(r#"<div class="betriebspaar"><a href="/papier/" data-zustand="{p}">Papiergeld <b>{p}</b></a><a href="/echt/" data-zustand="{e}">Echtgeld <b>{e}</b></a></div>"#)
    }).unwrap_or_else(||"Stand ungeklärt".to_owned());
    format!("{}{zustand}{lampe}", crate::seiten::marke(&d.start))
}

fn kontakt(
    zeit: Option<Zeitpunkt>,
    jetzt: Zeitpunkt,
    fehler: bool,
    aufgabe: Option<&str>,
    eingerichtet: bool,
) -> String {
    let aktuell = zeit.is_some_and(|t| {
        jetzt
            .sekunden_seit(t)
            .is_some_and(|s| (0..=900).contains(&s))
    });
    let (licht, text) = if let Some(schritt) = aufgabe {
        ("bernstein", schritt)
    } else if fehler {
        ("bernstein", "Letzter Abruf fehlgeschlagen")
    } else if aktuell {
        ("gruen", "Kontakt bestätigt")
    } else if !eingerichtet {
        ("aus", "Nicht eingerichtet")
    } else {
        ("bernstein", "Verbindung ungeklärt")
    };
    let wann = zeit.filter(|t| *t <= jetzt).map_or_else(
        || "Kein bestätigter Kontakt".into(),
        |t| {
            let sekunden = jetzt.sekunden_seit(t).unwrap_or_default();
            let alter = match sekunden {
                0..=59 => "gerade eben".to_owned(),
                60..=3599 => format!("vor {} min", sekunden.div_euclid(60)),
                3600..=86399 => format!("vor {} h", sekunden.div_euclid(3600)),
                86_400..=172_799 => "vor 1 Tag".to_owned(),
                _ => format!("vor {} Tagen", sekunden.div_euclid(86400)),
            };
            format!("Letzter Kontakt {} · {alter}", depot_lage::zeit_text(t))
        },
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
    let papierkontakt = kontakt(
        papier.and_then(|s| s.erfolg.map(|a| a.0)),
        jetzt,
        papier.is_some_and(|s| s.fehlgeschlagen),
        papieraufgabe.then_some("Papierverbindung prüfen"),
        crate::ibkr_papier::gespeichert(d),
    );
    let konto = Bereich::<Echt>::laden(&daten);
    let eingerichtet = !matches!(konto, Ok(None));
    let echt = konto.ok().flatten();
    let echtkontakt = kontakt(
        echt.as_ref().and_then(|b| {
            b.letzte_gatewayidentitaet()
                .ok()
                .flatten()
                .max(b.letzte_gatewaykontoart().ok().flatten().map(|x| x.zeit))
        }),
        jetzt,
        false,
        echtaufgabe.then_some("Echt-Gateway anmelden"),
        eingerichtet,
    );
    let papierziel = if papieraufgabe {
        "/aufgaben#gateway"
    } else {
        "/papier/einrichtung#ibkr-papier"
    };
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
        r#"<div class="gatewaypaar"><div><b>Papiergeld · IB Gateway</b>{papierkontakt}<a href="{papierziel}">Verbindung prüfen</a>{papierknopf}</div><div><b>Echtgeld · IB Gateway</b>{echtkontakt}<a href="{echtziel}">Verbindung prüfen</a>{echtknopf}</div></div><small>Die Anzeige „API-Client getrennt“ kann auch nach einem abgeschlossenen Abruf erscheinen.</small>"#
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kontakt_braucht_aktuellen_beleg_ohne_fehler() -> Result<(), String> {
        let jetzt = Zeitpunkt::lies("2026-11-02T10:00:00Z").ok_or("Zeit")?;
        let vor = |s| {
            jetzt
                .sekunden()
                .checked_sub(s)
                .and_then(Zeitpunkt::aus_sekunden)
        };
        let feld = |s, fehler, aufgabe| kontakt(vor(s), jetzt, fehler, aufgabe, true);
        assert!(feld(900, false, None).contains("glas gruen"));
        assert!(feld(901, false, None).contains("glas bernstein"));
        assert!(feld(10800, false, None).contains("vor 3 h"));
        assert!(!feld(-1, false, None).contains("Kontakt bestätigt"));
        assert!(!feld(2, true, None).contains("Kontakt bestätigt"));
        assert!(feld(2, false, Some("Anmeldung nötig")).contains("Anmeldung nötig"));
        assert!(kontakt(None, jetzt, false, None, false).contains("glas aus"));
        Ok(())
    }
}
