//! Gemeinsame Bedienplatte. Wegen der Sperren der Seiten erst nach dem Rendern einsetzen.
use crate::{Umwelt, werkbank::Dienst};
use depot_journal::{
    bereich::{Bereich, Echt},
    bereichshalt, ibkr_abruf,
};
use depot_kern::{BeraterId, Zeitpunkt};
use depot_lage::html::maskiere;
use std::fmt::Write as _;

const EISBAEREN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" class="eisbaeren" preserveAspectRatio="none" viewBox="0 0 208 174" aria-hidden="true" focusable="false">
  <defs>
    <radialGradient id="fell" cx=".4" cy=".28" r=".75">
      <stop stop-color="#fffefa"/>
      <stop offset=".58" stop-color="#e4e9ec"/>
      <stop offset="1" stop-color="#93a1ac"/>
    </radialGradient>
    <radialGradient id="schnauze" cx=".5" cy=".7" r=".7">
      <stop stop-color="#fffcf4"/>
      <stop offset="1" stop-color="#c5cdd1"/>
    </radialGradient>
    <g id="eisbaer" fill="url(#fell)" transform="translate(28 27) rotate(-45) scale(.84)">
      <ellipse cx="-15" cy="-13" rx="7" ry="10" transform="rotate(-20 -15 -13)"/>
      <ellipse cx="15" cy="-13" rx="7" ry="10" transform="rotate(20 15 -13)"/>
      <ellipse rx="20" ry="23"/>
      <circle cy="-18" r="5"/>
      <path d="M-17 1Q-32 25-19 51Q-13 59-7 51L-10 12Z"/>
      <path d="M17 1Q32 10 29 36Q27 46 19 42L10 12Z"/>
      <ellipse cy="15" rx="18" ry="16"/>
      <circle cx="-13" cy="5" r="5"/>
      <circle cx="13" cy="5" r="5"/>
      <g fill="#b9a7a1">
        <circle cx="-13" cy="5" r="2.6"/>
        <circle cx="13" cy="5" r="2.6"/>
      </g>
      <ellipse cy="24" rx="9" ry="8" fill="url(#schnauze)"/>
      <g fill="#101921">
        <circle cx="-7" cy="17" r="1.9"/>
        <circle cx="7" cy="17" r="1.9"/>
        <ellipse cy="26" rx="4.7" ry="3.3"/>
      </g>
      <g fill="white">
        <circle cx="-7.5" cy="16.4" r=".65"/>
        <circle cx="6.5" cy="16.4" r=".65"/>
        <ellipse cx="-1" cy="25" rx="1.8" ry=".7"/>
      </g>
    </g>
  </defs>
  <use href="#eisbaer"/>
  <use href="#eisbaer" transform="translate(208 0) scale(-1 1)"/>
  <use href="#eisbaer" transform="translate(0 174) scale(1 -1)"/>
  <use href="#eisbaer" transform="translate(208 174) scale(-1 -1)"/>
</svg>"##;

// Schmale Gravurschrift und Werkzeichen bleiben auch ohne installierte DIN-Schrift gleich.
pub const LOGO: &str = r#"<svg viewBox="0 0 246 38" width="246" height="38" aria-hidden="true">
<title>DepotSchlopf</title>
<g fill="none" stroke="currentColor">
<circle cx="19" cy="19" r="17" stroke-width="2"/>
<path stroke-width="2.4" d="M11 9H18A10 10 0 0 1 18 29H11ZM24 14H12A2.5 2.5 0 0 0 12 19H22A2.5 2.5 0 0 1 22 24H11"/>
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
</g></svg>"#;

pub(super) fn get(
    d: &Dienst,
    u: &dyn Umwelt,
    a: &crate::http::Anfrage,
    jetzt: Zeitpunkt,
    pfad: &str,
) -> Option<Vec<u8>> {
    let inhalt = match pfad {
        "/teil/takt" => return Some(crate::anzeige::takt(d, jetzt)),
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
        "/teil/echtstand" if a.pfad == pfad => crate::echtstand::teil(d, jetzt),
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
    stand: Option<&str>,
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
{EISBAEREN}
<button type="submit" aria-label="Not-Halt: Papiergeld und Echtgeld anhalten" aria-describedby="haltwirkung"><span></span>NOT-HALT</button>
<small id="haltwirkung">Neue Aufträge beider Bereiche stoppen</small>
<div class="haltmeldung"><output role="status" aria-live="assertive"></output><span class="entriegelung">Zum Lösen: Halt aufheben</span></div>
</form></section>"#,
        maskiere(&d.token)
    );
    let mut html =
        seite
            .replacen("<!--STOPP-->", &stopp, 1)
            .replacen("<!--WERTE-->", &werte(d, u, jetzt), 1);
    if let Some((_, rest)) = html.split_once("<!--LAGE-")
        && let Some((seite, _)) = rest.split_once("-->")
        && let Some(lage) = crate::lagezeile::html(d, u, jetzt, seite)
    {
        html = html.replacen(&format!("<!--LAGE-{seite}-->"), &lage, 1);
    }
    for art in ["papier", "echt"] {
        let marke = format!("<!--MESSUNG-{art}-->");
        if html.contains(&marke) {
            let werte = crate::analyse::instrumente::html(d, jetzt, &format!("profil={art}"));
            html = html.replacen(&marke, &werte, 1);
        }
    }
    if status == 200
        && let Some(v) = stand
    {
        html = html.replacen(
            "</head>",
            &format!(r#"<meta name="erststand" content="{v}"></head>"#),
            1,
        );
    }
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
    // Nur der gemeinsame Not-Halt drückt den Pilz. Ein Bereichshalt kann
    // dieselbe Beschriftung „HALT“ tragen, ohne den Taster zu verriegeln.
    format!("{}{zustand}{lampe}", halt(d))
}

fn kontaktzeit(zeit: Option<Zeitpunkt>, jetzt: Zeitpunkt) -> Option<String> {
    let t = zeit?;
    let sekunden = jetzt.sekunden_seit(t)?;
    let alter = match sekunden {
        0..=59 => "gerade eben".to_owned(),
        60..=3599 => format!("vor {} min", sekunden.div_euclid(60)),
        3600..=86399 => format!("vor {} h", sekunden.div_euclid(3600)),
        86_400..=172_799 => "vor 1 Tag".to_owned(),
        _ => format!("vor {} Tagen", sekunden.div_euclid(86400)),
    };
    Some(format!("{} · {alter}", depot_lage::zeit_text(t)))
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
        ("bernstein", "Letzter Abruf fehlgeschlagen")
    } else if aufgabe {
        ("bernstein", "Papierverbindung prüfen")
    } else if !eingerichtet {
        ("aus", "Nicht eingerichtet")
    } else if frisch {
        ("gut", "Abruf erfolgreich")
    } else if erfolg.is_some() {
        ("bernstein", "Aktuell nicht geprüft")
    } else {
        ("bernstein", "Noch kein bestätigter Kontakt")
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
    } else {
        ("bernstein", "Aktuell nicht geprüft")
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
        assert!(
            feld(901).contains("glas bernstein") && feld(901).contains("Aktuell nicht geprüft")
        );
        assert!(feld(10800).contains("vor 3 h"));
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
        assert!(feld(stand, false).contains("gerade eben"));
        assert!(!feld(stand, true).contains("glas gut"));
        stand.fehlgeschlagen = true;
        let fehler = feld(stand, false);
        assert!(fehler.contains("Letzter Abruf fehlgeschlagen"));
        assert!(!fehler.contains("glas gut") && !fehler.contains("anmelden"));
        Ok(())
    }
}
