//! Öffnet das lokal gewählte IB Gateway auf Wunsch des Nutzers.
use depot_journal::{gatewayprogramm, ibkr_abruf};
use depot_kern::Zeitpunkt;
use depot_lage::html::maskiere;

use crate::werkbank::{Art, Dienst};
use crate::{Umwelt, http, seiten};

#[cfg(windows)]
pub(super) mod windows;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Anmeldung {
    Offen,
    Noetig,
    Erledigt,
}

pub(crate) fn anmeldung(d: &Dienst, jetzt: Zeitpunkt) -> Anmeldung {
    let konto = crate::ibkr_papier::konto(d);
    anmeldung_fuer(d, konto.as_deref(), jetzt)
}

pub(super) fn anmeldung_fuer(d: &Dienst, konto: Option<&str>, jetzt: Zeitpunkt) -> Anmeldung {
    anmeldehinweis(d, konto, jetzt).map_or(Anmeldung::Offen, |(status, _)| status)
}

// Einmal lesen, damit Aufgaben und Lesbarkeit denselben Beleg beschreiben.
pub(super) fn anmeldehinweis(
    d: &Dienst,
    konto: Option<&str>,
    jetzt: Zeitpunkt,
) -> std::io::Result<(Anmeldung, bool)> {
    let stand = konto
        .map(|k| ibkr_abruf::lesen(&d.wurzel, k))
        .transpose()?
        .flatten();
    let Some(stand) = stand else {
        return Ok((Anmeldung::Offen, false));
    };
    let geschlossen = stand.fehlgeschlagen
        && matches!(
            stand.gatewayfehler,
            Some(ibkr_abruf::Gatewayfehler::Geschlossen(_))
        );
    Ok((einstufen(stand, jetzt), geschlossen))
}

pub(super) fn einstufen(stand: ibkr_abruf::Abrufstand, jetzt: Zeitpunkt) -> Anmeldung {
    let frisch = |zeit| jetzt.sekunden_seit(zeit).is_some_and(|s| s <= 900);
    if stand.fehlgeschlagen {
        if matches!(stand.gatewayfehler, Some(ibkr_abruf::Gatewayfehler::Geschlossen(zeit)) if frisch(zeit))
        {
            return Anmeldung::Noetig;
        }
    } else if stand.erfolg.is_some_and(|(zeit, _)| frisch(zeit)) {
        return Anmeldung::Erledigt;
    }
    Anmeldung::Offen
}

pub(crate) fn prozessabschluss(
    d: &Dienst,
    nr: u64,
    code: Option<i32>,
    uhr: fn() -> Option<Zeitpunkt>,
) -> std::io::Result<()> {
    if code != Some(i32::from(ibkr_abruf::EXIT_PORT_VERWEIGERT)) {
        return Ok(());
    }
    let auftrag = d
        .sperre()
        .laufend
        .as_ref()
        .filter(|a| a.nr == nr)
        .map(|a| (a.art, a.start));
    if let (Some(konto), Some((art, start)), Some(ende)) =
        (crate::ibkr_papier::konto(d), auftrag, uhr())
    {
        bestaetigen(&d.wurzel, &konto, art, start, ende, prozess_fehlt)?;
    }
    Ok(())
}

fn bestaetigen(
    wurzel: &std::path::Path,
    konto: &str,
    art: Art,
    start: Zeitpunkt,
    ende: Zeitpunkt,
    prozess_fehlt: impl FnOnce() -> bool,
) -> std::io::Result<()> {
    use depot_journal::postausgang::{Meldebereich, gateway_anmeldung};
    if !matches!(art, Art::IbkrPapier | Art::IbkrAbgleich) {
        return Ok(());
    }
    let neu = ibkr_abruf::lesen(wurzel, konto)?.and_then(|stand| stand.gatewayfehler);
    if let Some(ibkr_abruf::Gatewayfehler::PortVerweigert(zeit)) = neu
        && (start..=ende).contains(&zeit)
        && prozess_fehlt()
    {
        ibkr_abruf::gateway_geschlossen(wurzel, konto, zeit)?;
        let tag = zeit
            .frankfurt_tag()
            .ok_or_else(|| std::io::Error::other("Meldetag fehlt"))?;
        gateway_anmeldung(&wurzel.join("daten"), Meldebereich::Papier, tag)?;
    }
    Ok(())
}

fn prozess_fehlt() -> bool {
    #[cfg(windows)]
    {
        windows::prozess_fehlt()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn pfad(d: &Dienst) -> Option<String> {
    let pfad = gatewayprogramm::lesen(&d.wurzel.join("daten"))
        .ok()
        .flatten()?;
    #[cfg(windows)]
    if !std::path::Path::new(&pfad).is_file() {
        return None;
    }
    Some(pfad)
}

fn knopf(token: &str, aktion: &str, text: &str) -> String {
    format!(
        r#"<form method="post" action="/ib-gateway/{aktion}"><input type="hidden" name="t" value="{}"><button type="submit">{text}</button></form>"#,
        maskiere(token)
    )
}

const ANLEITUNG: &str = "<p>Wähle <code>ibgateway.exe</code> aus dem Installationsordner.</p>";

pub(crate) fn einrichtung(d: &Dienst) -> String {
    let (info, titel) = if pfad(d).is_some() {
        (
            "<p>Programmpfad gespeichert.</p>",
            "Gateway-Programm ändern",
        )
    } else {
        (ANLEITUNG, "Gateway-Programm wählen")
    };
    format!("{info}{}", knopf(&d.token, "waehlen", titel))
}

pub(crate) fn aktionen(d: &Dienst, token: &str) -> String {
    if pfad(d).is_some() {
        knopf(token, "starten", "IB Gateway starten")
    } else {
        format!(
            "{ANLEITUNG}{}",
            knopf(token, "waehlen", "Gateway-Programm wählen")
        )
    }
}

pub(crate) fn starten(d: &Dienst, u: &dyn Umwelt, jetzt: Zeitpunkt) -> Vec<u8> {
    if anmeldung(d, jetzt) != Anmeldung::Noetig {
        return http::umleitung("/aufgaben#gateway");
    }
    let Some(pfad) = pfad(d) else {
        return http::umleitung("/papier/einrichtung#ibkr-papier");
    };
    match u.gatewayprogramm_starten(&pfad) {
        Ok(()) => http::umleitung("/aufgaben?m=gateway_gestartet#gateway"),
        Err(text) => seiten::fehler(409, &text),
    }
}

fn zuordnung(d: &Dienst, bereich: &str, jetzt: Zeitpunkt) -> Option<(u16, Zeitpunkt)> {
    use depot_journal::bereich::{Bereich, Echt, Papier};
    let daten = d.wurzel.join("daten");
    if depot_journal::bereichshalt::ist_kontoverwechslung(&daten) != Ok(false) {
        return None;
    }
    let (port, zeit) = match bereich {
        "papier" => {
            let b = Bereich::<Papier>::laden(&daten).ok()?;
            let stand = ibkr_abruf::lesen(&d.wurzel, b.konto()).ok()??;
            if stand.fehlgeschlagen {
                return None;
            }
            (b.port(), stand.erfolg?.0)
        }
        "echt" => {
            let b = Bereich::<Echt>::laden(&daten).ok()??;
            (b.port(), b.letzte_gatewayidentitaet().ok()??)
        }
        _ => return None,
    };
    (jetzt.sekunden_seit(zeit)? <= 900).then_some((port, zeit))
}

pub(super) fn fensterknopf(d: &Dienst, bereich: &str, jetzt: Zeitpunkt) -> String {
    if !cfg!(windows) || zuordnung(d, bereich, jetzt).is_none() {
        let grund = if cfg!(windows) {
            "Das Fenster lässt sich diesem Konto noch nicht eindeutig zuordnen."
        } else {
            "Die Fenstersuche ist nur unter Windows verfügbar."
        };
        return format!(
            r#"<div class="fensterhilfe"><button type="button" disabled aria-describedby="grund-{bereich}">Fenster anzeigen</button><details id="grund-{bereich}"><summary>Warum deaktiviert?</summary>{grund}</details></div>"#
        );
    }
    let titel = if bereich == "echt" {
        "Echtfenster"
    } else {
        "Papierfenster"
    };
    format!(
        r#"<form method="post" action="/ib-gateway/fenster" data-fenster><input type="hidden" name="t" value="{}"><button name="bereich" value="{bereich}" aria-label="{titel} suchen und zeigen">Fenster anzeigen</button><output role="status"></output></form>"#,
        maskiere(&d.token)
    )
}

pub(super) fn fenster(d: &Dienst, bereich: Option<&str>, jetzt: Zeitpunkt) -> Vec<u8> {
    let beleg = bereich.and_then(|b| zuordnung(d, b, jetzt));
    #[cfg(windows)]
    if beleg.is_some_and(|(port, zeit)| windows::zeigen(port, zeit.sekunden())) {
        return http::antwort(200, "text/plain; charset=utf-8", b"Fenster gefunden.");
    }
    #[cfg(not(windows))]
    let _ = beleg;
    http::antwort(
        409,
        "text/plain; charset=utf-8",
        "Fenster nicht eindeutig zuordenbar. Prüfe das angemeldete Konto in der Kontoprüfung."
            .as_bytes(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use depot_kern::Cent;
    use std::{fs, io};

    #[test]
    fn gateway_meldung_braucht_portbeleg_im_lauf_und_fehlenden_prozess() -> io::Result<()> {
        let wurzel =
            std::env::temp_dir().join(format!("depotschlopf-gateway-{}", crate::neues_token()));
        let t = Zeitpunkt::lies("2026-12-03T08:30:00Z").ok_or(io::ErrorKind::InvalidInput)?;
        let spaeter = Zeitpunkt::lies("2026-12-03T08:31:00Z").ok_or(io::ErrorKind::InvalidInput)?;
        let post = wurzel.join("daten/postausgang/2026-12-03_gateway-anmeldung.json");
        ibkr_abruf::port_verweigert(&wurzel, "DU91", t)?;
        bestaetigen(&wurzel, "DU91", Art::IbkrAbgleich, spaeter, spaeter, || {
            true
        })?;
        bestaetigen(&wurzel, "DU91", Art::IbkrPapier, t, t, || false)?;
        bestaetigen(&wurzel, "DU92", Art::IbkrPapier, t, t, || true)?;
        bestaetigen(&wurzel, "DU91", Art::Papier, t, t, || true)?;
        assert!(!post.exists());
        for art in [Art::IbkrAbgleich, Art::IbkrPapier] {
            ibkr_abruf::port_verweigert(&wurzel, "DU91", t)?;
            bestaetigen(&wurzel, "DU91", art, t, t, || true)?;
            assert!(post.is_file());
            assert_eq!(
                ibkr_abruf::lesen(&wurzel, "DU91")?.and_then(|s| s.gatewayfehler),
                Some(ibkr_abruf::Gatewayfehler::Geschlossen(t))
            );
        }
        ibkr_abruf::vermerken(&wurzel, "DU91", Some((spaeter, Cent(123))))?;
        assert!(ibkr_abruf::gateway_geschlossen(&wurzel, "DU91", t).is_err());
        assert_eq!(
            ibkr_abruf::lesen(&wurzel, "DU91")?.and_then(|s| s.erfolg),
            Some((spaeter, Cent(123)))
        );
        fs::remove_dir_all(wurzel)
    }
}
