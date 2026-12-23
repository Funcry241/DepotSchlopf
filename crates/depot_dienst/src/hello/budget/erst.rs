//! Einmalige, kurzlebige Browseranfrage für den konkret angezeigten Stand.
use super::{
    Anfrage, Dienst, HOST, ORIGIN, Registerverfahren, Schluesselregister, SecureRandom,
    SystemRandom, beleg, hex_feld, hex_text, http, webauthn,
};
use depot_journal::{
    bereich::{Bereich, Echt},
    freigaben::{
        abnahme::{self, Ziel},
        erstfreigabe,
    },
};
use depot_kern::{Zeitpunkt, abdruck::sha256_hex};
use depot_lage::html::maskiere;
use std::fmt::Write as _;

const ANFRAGE: &str = "/echt/erstfreigabe/anfrage";
const ANTWORT: &str = "/echt/erstfreigabe/antwort";
const NEU: &str = "Der Stand hat sich geändert. Öffne die Erstfreigabe erneut.";
const SCHLUESSEL: &str =
    "Richte einen FIDO2-Sicherheitsschlüssel für die persönliche Freigabe ein.";

pub(super) struct Offen {
    kennung: Vec<u8>,
    zufall: [u8; 32],
    zeit: Zeitpunkt,
    bindung: String,
}

fn ziel(d: &Dienst, b: &Bereich<Echt>, jetzt: Zeitpunkt) -> Result<Ziel, &'static str> {
    let ziel = abnahme::ziel(&d.wurzel, jetzt)?;
    if !abnahme::journal_bereit(b) || abnahme::einsatz(b) != Some(ziel.stand().betrag) {
        return Err("Echtjournal fehlt oder ein Auftrag ist noch offen.");
    }
    let programm =
        beleg::pruefe_programm(d).map_err(|_| "Aktiver Programmstand nicht bestätigt.")?;
    if programm.commit != ziel.commit
        || programm.beleg != ziel.build
        || Bereich::<Echt>::laden(&d.wurzel.join("daten"))
            .ok()
            .flatten()
            .as_ref()
            != Some(b)
    {
        return Err(NEU);
    }
    Ok(ziel)
}

/// Die Anzeige darf nur dann eine Bestätigung anbieten, wenn der Dialog
/// denselben Prüfgegenstand und einen externen Schlüssel verwenden kann.
pub(crate) fn freigabestand(
    d: &Dienst,
    b: &Bereich<Echt>,
    jetzt: Zeitpunkt,
    papier: &abnahme::Papieranzeige,
) -> crate::echtstand::Freigabe {
    use crate::echtstand::Freigabe;
    let Ok(programm) = beleg::pruefe_programm(d) else {
        return Freigabe::Wartet;
    };
    let Some(gueltig) = papier.signatur(&d.wurzel, jetzt, &programm.commit, &programm.beleg) else {
        return Freigabe::Wartet;
    };
    let Ok((_, register)) = beleg::lade_freigabestand(&d.wurzel.join("daten"), b) else {
        return Freigabe::Wartet;
    };
    if beleg::lade_bereich(d).as_ref().ok() != Some(b) {
        Freigabe::Wartet
    } else if !register.as_ref().is_some_and(hat_externen_schluessel) {
        Freigabe::Schluessel
    } else if gueltig {
        Freigabe::Gueltig
    } else {
        Freigabe::Faellig
    }
}

pub(crate) fn handelsbereit(d: &Dienst, jetzt: Zeitpunkt) -> bool {
    let Ok(b) = beleg::lade_bereich(d) else {
        return false;
    };
    ziel(d, &b, jetzt)
        .is_ok_and(|z| erstfreigabe::pruefe_gespeichert(&d.wurzel.join("daten"), z.stand(), jetzt))
}

pub(super) fn hat_externen_schluessel(r: &Schluesselregister) -> bool {
    r.aktive()
        .any(|(art, _)| art == Registerverfahren::Sicherheitsschluessel)
}

fn register(d: &Dienst, b: &Bereich<Echt>) -> Result<Schluesselregister, &'static str> {
    beleg::lade_freigabestand(&d.wurzel.join("daten"), b)
        .ok()
        .and_then(|(_, r)| r)
        .filter(hat_externen_schluessel)
        .ok_or(SCHLUESSEL)
}

fn bindung(b: &Bereich<Echt>, ziel: &Ziel, r: &Schluesselregister) -> String {
    sha256_hex(
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            b.konto(),
            ziel.stand().betrag.0,
            ziel.commit,
            ziel.build,
            ziel.festschreibung,
            ziel.abnahme,
            ziel.geldabdruck,
            ziel.voraussetzungen,
            r.abdruck()
        )
        .as_bytes(),
    )
}

fn profiltext(betrag: depot_kern::Cent) -> Option<String> {
    use depot_kern::messlatte::ibkr::{PLAN_ECHT, VERKAUF_MAX, echtprofil, kaufprofil};
    let p = echtprofil(betrag)?;
    let erster = kaufprofil(betrag, true)?.ordergebuehr_max;
    let verkauf = if p == &PLAN_ECHT {
        VERKAUF_MAX
    } else {
        p.ordergebuehr_max
    };
    let grenze = if p == &PLAN_ECHT {
        " Die Verkaufsgebühr reicht im Modell bis 11.500 € Orderwert. Darüber bleibt auch ein Schutzverkauf gesperrt."
    } else {
        ""
    };
    Some(format!(
        "<p>{betrag} Startkapital · bis zu 97 % abzüglich Kosten · {} Puffer. Gebühren je Auftrag einschließlich Teilfüllungen · erster Kauf höchstens {erster}, Folgekäufe {}, Verkauf {verkauf}.{grenze}</p>",
        p.gebuehrenpuffer, p.ordergebuehr_max
    ))
}

pub(crate) fn bedienung(d: &Dienst, b: &Bereich<Echt>, jetzt: Zeitpunkt) -> String {
    let mut text = format!(
        "<p>Konto {} · nur EUNL (IE00B4L5Y983). Ganze Stücke, EUR-Tageslimits. Die Automatik kann nach deiner Bestätigung kaufen. Die Notbremse sperrt neue Käufe. Sie verkauft nicht und begrenzt keine Verluste.</p>",
        maskiere(&crate::seiten::maskierte_kontonummer(b.konto()))
    );
    let ziel = match ziel(d, b, jetzt) {
        Ok(z) => z,
        Err(grund) => {
            let _ = write!(
                text,
                r#"<p>Versand gesperrt. {}</p><p><a href="/aufgaben#echtweg">Zum nächsten Schritt</a> · <a href="/echt/einrichtung#echt-gateway">Kontostand und Abgleich prüfen</a></p>"#,
                maskiere(grund)
            );
            return text;
        }
    };
    let Some(profil) = profiltext(ziel.stand().betrag) else {
        return "Versand gesperrt. Echtprofil fehlt.".into();
    };
    text.push_str(&profil);
    let _ = write!(
        text,
        "<p>Storno, Füllung und Abschlussabgleich belegt. Linux und Windows geprüft im Lauf {}. Vermerk zur Dachs-Prüfung {}.</p>",
        ziel.lauf, ziel.pruefvermerk
    );
    if let Some((zeit, zaehler)) =
        erstfreigabe::signaturstand(&d.wurzel.join("daten"), ziel.stand(), jetzt)
    {
        let _ = write!(
            text,
            r#"<p>Persönliche Freigabe für diesen Programmstand gültig. Benutzerprüfung bestätigt am {zeit} · Signaturzähler {zaehler}. Beim Ausschalten des Leseplans verfällt sie. Bereits erteilte Aufträge bleiben bestehen.</p><form method="post" action="/echt/leseabgleich"><input type="hidden" name="t" value="{}"><button name="modus" value="aus">Automatik stoppen und Freigabe verwerfen</button></form>"#,
            maskiere(&d.token)
        );
        return text;
    }
    let Ok(r) = register(d, b) else {
        let _ = write!(
            text,
            r#"<p>Versand gesperrt. {SCHLUESSEL}</p><a href="/echt/ki-budget">Schlüssel verwalten</a>"#
        );
        return text;
    };
    let mut auswahl = String::new();
    for (nr, (_, zugang)) in r
        .aktive()
        .filter(|(art, _)| *art == Registerverfahren::Sicherheitsschluessel)
        .enumerate()
    {
        let _ = write!(
            auswahl,
            r#"<option value="{}">Sicherheitsschlüssel {}</option>"#,
            hex_text(&zugang.id),
            nr.saturating_add(1)
        );
    }
    let _ = write!(
        text,
        r#"<p>Bis zu deiner persönlichen Bestätigung bleibt der Versand gesperrt. Jede installierte Version braucht eine eigene technische Abnahme. Bleiben die für den Handel maßgeblichen Programmteile und die Voraussetzungen deiner Freigabe unverändert, kann deine Bestätigung auch nach einem Update weitergelten.</p>
    <form method="post" action="{ANFRAGE}" data-erstfreigabe>
    <input type="hidden" name="t" value="{}"><input type="hidden" name="bindung" value="{}">
    <label>YubiKey <select name="freigabe">{auswahl}</select></label>
    <button type="submit" disabled>Automatischen Echtgeldhandel mit YubiKey freigeben</button>
    <p role="status">Für die Freigabe ist WebAuthn auf diesem Rechner nötig.</p><a href="http://localhost:47410/aufgaben/erstfreigabe">Lokal über localhost öffnen</a></form>"#,
        maskiere(&d.token),
        bindung(b, &ziel, &r)
    );
    text
}

fn post(
    dienst: &Dienst,
    jetzt: Zeitpunkt,
    anfrage: bool,
    felder: &[(String, String)],
) -> Result<Vec<u8>, &'static str> {
    let mut budget = dienst.hello_budget.lock().map_err(|_| NEU)?;
    let offen = budget.erst.take();
    let zustand = dienst.sperre();
    if zustand.neustart
        || zustand.laufend.is_some()
        || zustand.auftrag_stand(crate::Art::Update).is_some()
        || dienst.update_offen()
    {
        return Err(NEU);
    }
    let bereich = beleg::lade_bereich(dienst).map_err(|_| NEU)?;
    let ziel = ziel(dienst, &bereich, jetzt)?;
    let mut schluesselregister = register(dienst, &bereich)?;
    let bindung = bindung(&bereich, &ziel, &schluesselregister);
    let daten = dienst.wurzel.join("daten");
    if erstfreigabe::pruefe_gespeichert(&daten, ziel.stand(), jetzt) {
        return Err("Diese Freigabe ist bereits gültig.");
    }
    if anfrage {
        if felder.len() != 3 || http::feld(felder, "bindung") != Some(bindung.as_str()) {
            return Err(NEU);
        }
        let kennung = hex_feld(felder, "freigabe", webauthn::MAX_KENNUNG).ok_or(SCHLUESSEL)?;
        if !schluesselregister
            .aktive()
            .any(|(art, k)| art == Registerverfahren::Sicherheitsschluessel && k.id == kennung)
        {
            return Err(SCHLUESSEL);
        }
        let mut zufall = [0; 32];
        SystemRandom::new().fill(&mut zufall).map_err(|_| NEU)?;
        let challenge =
            hex_text(&erstfreigabe::challenge(&bereich, ziel.stand(), jetzt, &zufall).ok_or(NEU)?);
        let antwort = format!(
            r#"{{"art":"bestaetigen","verfahren":"sicherheitsschluessel","challenge":"{challenge}","kennung":"{}"}}"#,
            hex_text(&kennung)
        );
        budget.erst = Some(Offen {
            kennung,
            zufall,
            zeit: jetzt,
            bindung,
        });
        return Ok(http::antwort(200, "application/json", antwort.as_bytes()));
    }
    let alt = offen.ok_or(NEU)?;
    if felder.len() != 5
        || alt.bindung != bindung
        || !(0..=120).contains(&jetzt.sekunden_seit(alt.zeit).ok_or(NEU)?)
        || hex_feld(felder, "kennung", webauthn::MAX_KENNUNG).as_ref() != Some(&alt.kennung)
    {
        return Err(NEU);
    }
    let clientdaten = hex_feld(felder, "clientdaten", 2048).ok_or(NEU)?;
    let authentifikatordaten = hex_feld(felder, "authentifikatordaten", 256).ok_or(NEU)?;
    let signatur = hex_feld(felder, "signatur", webauthn::MAX_RSA_BYTES).ok_or(NEU)?;
    let beleg = erstfreigabe::Nachweis {
        bestaetigt_am: alt.zeit,
        zufall: &alt.zufall,
        kennung: &alt.kennung,
        clientdaten: &clientdaten,
        authentifikatordaten: &authentifikatordaten,
        signatur: &signatur,
    };
    let challenge =
        erstfreigabe::challenge(&bereich, ziel.stand(), alt.zeit, &alt.zufall).ok_or(NEU)?;
    schluesselregister
        .bestaetige(
            &challenge,
            &super::Nachweis {
                id: &alt.kennung,
                clientdaten: &clientdaten,
                authentifikatordaten: &authentifikatordaten,
                signatur: &signatur,
            },
        )
        .ok_or("Signatur oder Schlüsselzähler ungültig.")?;
    erstfreigabe::speichern(&daten, ziel.stand(), jetzt, &beleg)?;
    if !erstfreigabe::pruefe_gespeichert(&daten, ziel.stand(), jetzt) {
        return Err(NEU);
    }
    Ok(http::text(200, "Die persönliche Freigabe ist gespeichert."))
}

pub(crate) fn erst_post(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> Option<Vec<u8>> {
    if !matches!(a.pfad.as_str(), ANFRAGE | ANTWORT) {
        return None;
    }
    if a.methode != "POST" {
        return Some(http::text(405, "Nur persönliche Bestätigung erlaubt."));
    }
    if a.kopf("host") != Some(HOST) || a.kopf("origin") != Some(ORIGIN) {
        return Some(http::text(
            403,
            "Bestätige die Erstfreigabe lokal über localhost.",
        ));
    }
    Some(match crate::geprueftes_formular(d, a) {
        Ok(f) => post(d, jetzt, a.pfad == ANFRAGE, &f).unwrap_or_else(|e| http::text(409, e)),
        Err((status, text)) => http::text(status, text),
    })
}
