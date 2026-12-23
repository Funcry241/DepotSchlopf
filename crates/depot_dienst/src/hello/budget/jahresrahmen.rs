//! Persönliche Erhöhung eines kontogebundenen Jahresrahmens.

use std::fmt::Write as _;

use depot_journal::bereich::{Bereich, Papier};
use depot_journal::jahresrahmen::{
    Jahresrahmen, JahresrahmenAenderung, JahresrahmenBezug, JahresrahmenStand, KEIN_BELEG,
};
use depot_journal::ki_einstellungen::KiKontobereich;
use depot_kern::{Cent, Zeitpunkt, abdruck::sha256_hex, json::zitiere};
use depot_lage::html::maskiere;

use crate::seiten::{self, Betriebsprofil, Profilkopf};

use super::registerbeleg::Jahresauftrag;
use super::{
    Anfrage, Dienst, Fehler, HOST, IP_HOST, Kontext, Nachweis, ORIGIN, ProgrammPruefer,
    Registerverfahren, SecureRandom, SystemRandom, beleg, budget_post, hex_feld, hex_text, http,
    registerbeleg, webauthn,
};

#[derive(Clone, Copy)]
pub(super) enum Schritt {
    Seite,
    Anfrage,
    Antwort,
}

pub(super) fn route(pfad: &str) -> Option<(KiKontobereich, Schritt)> {
    let (bereich, rest) = pfad
        .strip_prefix("/papier/")
        .map(|r| (KiKontobereich::Papier, r))
        .or_else(|| {
            pfad.strip_prefix("/echt/")
                .map(|r| (KiKontobereich::Echt, r))
        })?;
    let schritt = match rest {
        "jahresrahmen" => Schritt::Seite,
        "jahresrahmen/anfrage" => Schritt::Anfrage,
        "jahresrahmen/antwort" => Schritt::Antwort,
        _ => return None,
    };
    Some((bereich, schritt))
}

fn seitenpfad(bereich: KiKontobereich) -> &'static str {
    match bereich {
        KiKontobereich::Papier => "/papier/jahresrahmen",
        KiKontobereich::Echt => "/echt/jahresrahmen",
    }
}

fn bereichsname(bereich: KiKontobereich) -> &'static str {
    match bereich {
        KiKontobereich::Papier => "IBKR-Papiergeld",
        KiKontobereich::Echt => "Echtgeld",
    }
}

#[derive(PartialEq, Eq)]
struct Ziel {
    bereich: KiKontobereich,
    konto: String,
    jahr: u16,
    kapital: Cent,
}

impl Ziel {
    fn lesen(d: &Dienst, bereich: KiKontobereich, jetzt: Zeitpunkt) -> Result<Self, Fehler> {
        let tag = jetzt.frankfurt_tag().ok_or(Fehler::NichtVerfuegbar)?;
        let daten = d.wurzel.join("daten");
        let (konto, kapital) = match bereich {
            KiKontobereich::Echt => {
                let b = beleg::lade_bereich(d)?;
                let kapital =
                    depot_journal::freigaben::abnahme::einsatz(&b).ok_or(Fehler::Stand)?;
                (b.konto().to_owned(), kapital)
            }
            KiKontobereich::Papier => {
                let papier = Bereich::<Papier>::laden(&daten).map_err(|_| Fehler::Papierjournal)?;
                let konto = papier.konto();
                let pfad = daten.join("ibkr-papier").join(konto).join("journal.txt");
                let kapital = depot_journal::Journal::pruefe_lesend(&pfad, |stand| {
                    stand.ibkr_papier_startkapital(konto)
                })
                .ok()
                .flatten()
                .ok_or(Fehler::Papierjournal)?;
                (konto.to_owned(), kapital)
            }
        };
        if kapital <= Cent::NULL {
            return Err(Fehler::Stand);
        }
        Ok(Self {
            bereich,
            konto,
            jahr: tag.jahr(),
            kapital,
        })
    }

    fn bezug(&self) -> JahresrahmenBezug<'_> {
        JahresrahmenBezug {
            bereich: self.bereich,
            konto: &self.konto,
            jahr: self.jahr,
        }
    }

    fn stand(&self, d: &Dienst) -> Result<JahresrahmenStand, Fehler> {
        let stand = JahresrahmenStand::laden(&d.wurzel.join("daten"), self.bezug())
            .map_err(|_| Fehler::Stand)?;
        if let Some(beleg) = &stand.beleg
            && registerbeleg::jahresrahmen_lesen(beleg).is_none()
        {
            return Err(Fehler::Stand);
        }
        Ok(stand)
    }
}

struct Grundlage {
    ziel: Ziel,
    stand: JahresrahmenStand,
    kontext: Kontext,
}

impl Grundlage {
    fn lesen(
        d: &Dienst,
        bereich: KiKontobereich,
        zeit: Zeitpunkt,
        programm: ProgrammPruefer,
    ) -> Result<Self, Fehler> {
        let ziel = Ziel::lesen(d, bereich, zeit)?;
        let stand = ziel.stand(d)?;
        let kontext = Kontext::unter_journalsperre(d, programm, &stand.budget)?;
        Ok(Self {
            ziel,
            stand,
            kontext,
        })
    }

    fn auftrag(&self, neu: Jahresrahmen) -> Jahresauftrag<'_> {
        Jahresauftrag {
            bezug: self.ziel.bezug(),
            alt: self.stand.rahmen,
            neu,
            kapital: self.ziel.kapital,
            erwartet: self.stand.beleg.as_ref().map_or(KEIN_BELEG, |b| &b.abdruck),
            register_erwartet: self.kontext.budget.register_abdruck(),
            register_konto: self.kontext.bereich.konto(),
        }
    }
}

pub(super) struct Offen {
    ziel: Ziel,
    neu: Jahresrahmen,
    aufgabe: String,
    zufall: [u8; 32],
    kennung: Vec<u8>,
}

#[derive(Clone, Copy)]
struct Zeitpruefung<'a> {
    jetzt: Zeitpunkt,
    uhr: &'a dyn Fn() -> Option<Zeitpunkt>,
    programm: ProgrammPruefer,
}

fn signaturaufgabe(k: &Kontext, a: Jahresauftrag<'_>, kennung: &[u8]) -> Result<String, Fehler> {
    let register = k
        .register
        .as_ref()
        .ok_or(Fehler::SicherheitsschluesselFehlt)?;
    Ok(registerbeleg::jahresaufgabe(
        a,
        register,
        &sha256_hex(k.grundlage.as_bytes()),
        kennung,
    ))
}

fn eingabe(f: &[(String, String)]) -> Result<Jahresrahmen, Fehler> {
    let ziffern = |name| {
        let mut felder = f.iter().filter(|(feld, _)| feld == name);
        let (_, wert) = felder.next()?;
        (felder.next().is_none() && !wert.is_empty() && wert.bytes().all(|b| b.is_ascii_digit()))
            .then_some(wert.as_str())
    };
    if f.len() != 5 {
        return Err(Fehler::Anfrage);
    }
    Ok(Jahresrahmen {
        orders: ziffern("orders")
            .and_then(|v| v.parse().ok())
            .ok_or(Fehler::Anfrage)?,
        gebuehren: ziffern("gebuehren")
            .and_then(|v| v.parse().ok())
            .map(Cent)
            .ok_or(Fehler::Anfrage)?,
        gesamtkosten: ziffern("gesamt")
            .and_then(|v| v.parse().ok())
            .map(Cent)
            .ok_or(Fehler::Anfrage)?,
    })
}

fn vorschau(ziel: &Ziel, alt: Jahresrahmen, neu: Jahresrahmen) -> String {
    let prozent = |kosten: Cent| {
        let kapital = i128::from(ziel.kapital.0);
        let bp = i128::from(kosten.0)
            .saturating_mul(10_000)
            .saturating_add(kapital / 2)
            .checked_div(kapital)
            .unwrap_or_default();
        format!("{},{:02} %", bp / 100, bp % 100)
    };
    let kapitalart = if ziel.bereich == KiKontobereich::Echt {
        "geplanten Startkapitals"
    } else {
        "belegten Startkapitals"
    };
    format!(
        "{} · Konto {} · Gilt bis 31.12.{}\n\
         Orders nach dem Erstkauf: {} → {}\n\
         Handelsgebühren: {} → {} ({} des {kapitalart})\n\
         KI und Handelsgebühren zusammen (Planwert): {} → {} ({} des {kapitalart})\n\
         Startkapital: {}",
        bereichsname(ziel.bereich),
        seiten::maskierte_kontonummer(&ziel.konto),
        ziel.jahr,
        alt.orders,
        neu.orders,
        alt.gebuehren,
        neu.gebuehren,
        prozent(neu.gebuehren),
        alt.gesamtkosten,
        neu.gesamtkosten,
        prozent(neu.gesamtkosten),
        ziel.kapital,
    )
}

fn anfrage(g: Grundlage, f: &[(String, String)]) -> Result<(Offen, Vec<u8>), Fehler> {
    let neu = eingabe(f)?;
    let alt = g.stand.rahmen;
    if neu.orders < alt.orders
        || neu.gebuehren < alt.gebuehren
        || neu.gesamtkosten < alt.gesamtkosten
        || neu == alt
    {
        return Err(Fehler::Anfrage);
    }
    let kennung = hex_feld(f, "freigabe", webauthn::MAX_KENNUNG).ok_or(Fehler::Anfrage)?;
    if !g.kontext.register.as_ref().is_some_and(|register| {
        register.aktive().any(|(art, zugang)| {
            art == Registerverfahren::Sicherheitsschluessel && zugang.id == kennung
        })
    }) {
        return Err(Fehler::SicherheitsschluesselFehlt);
    }
    let aufgabe = signaturaufgabe(&g.kontext, g.auftrag(neu), &kennung)?;
    let mut zufall = [0; 32];
    SystemRandom::new()
        .fill(&mut zufall)
        .map_err(|_| Fehler::NichtVerfuegbar)?;
    let challenge = hex_text(&registerbeleg::jahreschallenge(&aufgabe, &zufall));
    let meldung = zitiere(&vorschau(&g.ziel, alt, neu));
    let antwort = format!(
        r#"{{"art":"bestaetigen","verfahren":"sicherheitsschluessel","challenge":"{challenge}","meldung":{meldung},"kennung":"{}"}}"#,
        hex_text(&kennung),
    );
    let offen = Offen {
        ziel: g.ziel,
        neu,
        aufgabe,
        zufall,
        kennung,
    };
    Ok((
        offen,
        http::antwort(200, "application/json", antwort.as_bytes()),
    ))
}

fn buchen(
    d: &Dienst,
    offen: &Offen,
    a: Jahresauftrag<'_>,
    zeit: Zeitpruefung<'_>,
    (register, beleg): (&str, &str),
) -> Result<(), Fehler> {
    let daten = d.wurzel.join("daten");
    let mut journal =
        depot_journal::Journal::oeffnen(&daten.join("journal.txt")).map_err(|_| Fehler::Journal)?;
    let aenderung = JahresrahmenAenderung {
        bezug: a.bezug,
        zeit: zeit.jetzt,
        alt: a.alt,
        neu: a.neu,
        kapital: a.kapital,
        erwartet: a.erwartet,
        register_erwartet: a.register_erwartet,
        register_konto: a.register_konto,
        register,
        beleg,
    };
    journal
        .setze_jahresrahmen(&daten, aenderung, |budget| {
            let Some(aktuell) = (zeit.uhr)().filter(|aktuell| *aktuell >= zeit.jetzt) else {
                return false;
            };
            Ziel::lesen(d, offen.ziel.bereich, aktuell).is_ok_and(|ziel| ziel == offen.ziel)
                && Kontext::unter_journalsperre(d, zeit.programm, budget).is_ok_and(|k| {
                    k.bereich.konto() == a.register_konto
                        && k.budget.register_abdruck() == a.register_erwartet
                        && signaturaufgabe(&k, a, &offen.kennung)
                            .is_ok_and(|text| text == offen.aufgabe)
                })
        })
        .map_err(|_| Fehler::Jahresrahmen)
}

fn antwort(
    d: &Dienst,
    offen: &Offen,
    g: &Grundlage,
    f: &[(String, String)],
    pruefung: Zeitpruefung<'_>,
) -> Result<Vec<u8>, Fehler> {
    let a = g.auftrag(offen.neu);
    if offen.ziel != g.ziel || signaturaufgabe(&g.kontext, a, &offen.kennung)? != offen.aufgabe {
        return Err(Fehler::NeuAnfragen);
    }
    if f.len() != 5 {
        return Err(Fehler::Anfrage);
    }
    let kennung = hex_feld(f, "kennung", webauthn::MAX_KENNUNG).ok_or(Fehler::Signatur)?;
    if kennung != offen.kennung {
        return Err(Fehler::Signatur);
    }
    let clientdaten = hex_feld(f, "clientdaten", 2_048).ok_or(Fehler::Signatur)?;
    let authentifikatordaten = hex_feld(f, "authentifikatordaten", 256).ok_or(Fehler::Signatur)?;
    let signatur = hex_feld(f, "signatur", webauthn::MAX_RSA_BYTES).ok_or(Fehler::Signatur)?;
    let nachweis = Nachweis {
        id: &kennung,
        clientdaten: &clientdaten,
        authentifikatordaten: &authentifikatordaten,
        signatur: &signatur,
    };
    let (register, beleg) = registerbeleg::jahresrahmen(
        g.kontext.register.as_ref().ok_or(Fehler::Signatur)?,
        a.register_konto,
        &offen.aufgabe,
        &offen.zufall,
        &nachweis,
    )
    .ok_or(Fehler::Signatur)?;
    buchen(d, offen, a, pruefung, (&register.als_text(), &beleg))?;
    let aktuell = zitiere(&aktueller_rahmen(offen.neu));
    let antwort = format!(
        r#"{{"meldung":"Jahresrahmen mit Sicherheitsschlüssel erhöht.","aktueller_rahmen":{aktuell}}}"#
    );
    Ok(http::antwort(200, "application/json", antwort.as_bytes()))
}

pub(super) fn post(
    sitzung: &mut Option<Offen>,
    d: &Dienst,
    (bereich, schritt): (KiKontobereich, Schritt),
    f: &[(String, String)],
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
    programm: ProgrammPruefer,
) -> Result<(Vec<u8>, bool), Fehler> {
    let offen = sitzung.take();
    let jetzt = uhr().ok_or(Fehler::NichtVerfuegbar)?;
    let grundlage = Grundlage::lesen(d, bereich, jetzt, programm)?;
    match schritt {
        Schritt::Anfrage => {
            let (offen, antwort) = anfrage(grundlage, f)?;
            *sitzung = Some(offen);
            Ok((antwort, false))
        }
        Schritt::Antwort => antwort(
            d,
            offen.as_ref().ok_or(Fehler::NeuAnfragen)?,
            &grundlage,
            f,
            Zeitpruefung {
                jetzt,
                uhr,
                programm,
            },
        )
        .map(|antwort| (antwort, true)),
        Schritt::Seite => Err(Fehler::Anfrage),
    }
}

pub(crate) fn behandle(d: &Dienst, a: &Anfrage, jetzt: Zeitpunkt) -> Option<Vec<u8>> {
    let (bereich, schritt) = route(&a.pfad)?;
    if matches!(schritt, Schritt::Seite) && a.methode == "GET" && a.kopf("host") == Some(IP_HOST) {
        return Some(http::umleitung(&format!("{ORIGIN}{}", seitenpfad(bereich))));
    }
    if a.kopf("host") != Some(HOST) {
        return Some(http::text(403, "Öffne den Jahresrahmen über localhost."));
    }
    Some(match (a.methode.as_str(), schritt) {
        ("GET", Schritt::Seite) => seite(d, bereich, jetzt).unwrap_or_else(|e| e.antwort()),
        ("POST", Schritt::Anfrage | Schritt::Antwort) => {
            if a.kopf("origin") != Some(ORIGIN) {
                return Some(http::text(
                    403,
                    "Bestätige den Jahresrahmen auf seiner Seite über localhost.",
                ));
            }
            match crate::geprueftes_formular(d, a) {
                Ok(f) => budget_post(d, &a.pfad, &f, beleg::pruefe_programm)
                    .unwrap_or_else(|e| e.antwort()),
                Err((status, grund)) => http::text(status, grund),
            }
        }
        _ => http::text(
            405,
            "Diese Methode ist für den Jahresrahmen nicht vorgesehen.",
        ),
    })
}

fn kurz(rahmen: Jahresrahmen) -> String {
    format!(
        "bis zu {} Orders nach dem Erstkauf · {} Gebührenbudget · {} Gesamtkostendeckel (Planwert)",
        rahmen.orders, rahmen.gebuehren, rahmen.gesamtkosten,
    )
}

fn aktueller_rahmen(rahmen: Jahresrahmen) -> String {
    format!("Aktueller Rahmen · {}", kurz(rahmen))
}

pub(crate) fn echt_uebersicht(d: &Dienst, konto: &str, jetzt: Zeitpunkt) -> String {
    let rahmen = jetzt.frankfurt_tag().and_then(|tag| {
        Ziel {
            bereich: KiKontobereich::Echt,
            konto: konto.into(),
            jahr: tag.jahr(),
            kapital: depot_kern::messlatte::ibkr::LANGFRIST.startkapital,
        }
        .stand(d)
        .ok()
    });
    let text = rahmen.map_or_else(
        || "Der Jahresrahmen konnte nicht geprüft werden.".into(),
        |stand| {
            format!(
                "<strong>Geplanter Jahresrahmen</strong> · {}",
                kurz(stand.rahmen)
            )
        },
    );
    format!(
        "<p>{text}</p><p><a class=\"aktion\" href=\"/echt/jahresrahmen\">Jahresrahmen erhöhen</a></p>"
    )
}

fn seite(d: &Dienst, bereich: KiKontobereich, jetzt: Zeitpunkt) -> Result<Vec<u8>, Fehler> {
    let ziel = Ziel::lesen(d, bereich, jetzt)?;
    let stand = ziel.stand(d)?;
    let registerbereich = beleg::lade_bereich(d)?;
    let register = beleg::lade_register(&stand.budget, &registerbereich)?;
    let mut auswahl = String::new();
    for (nr, (_, schluessel)) in register
        .iter()
        .flat_map(super::Schluesselregister::aktive)
        .filter(|(art, _)| *art == Registerverfahren::Sicherheitsschluessel)
        .enumerate()
    {
        let _ = write!(
            auswahl,
            "<option value=\"{}\">Sicherheitsschlüssel {}</option>",
            hex_text(&schluessel.id),
            nr.saturating_add(1)
        );
    }
    let (profil, kapitalart) = match bereich {
        KiKontobereich::Papier => (Betriebsprofil::Papiergeld, "Belegtes Startkapital"),
        KiKontobereich::Echt => (Betriebsprofil::Echtgeld, "Geplantes Startkapital"),
    };
    let titel = "Jahresrahmen erhöhen";
    let pfad = seitenpfad(bereich);
    let eur = |betrag: Cent| format!("{},{:02}", betrag.0 / 100, betrag.0 % 100);
    let bedienung = if auswahl.is_empty() {
        "<p>Richte zuerst einen FIDO2-Sicherheitsschlüssel für persönliche Freigaben ein.</p>\
         <p><a href=\"/echt/ki-budget\">Freigabeschlüssel verwalten</a></p>"
            .into()
    } else {
        format!(
            "<form method=\"post\" action=\"{pfad}/anfrage\" class=\"formularfelder\" data-jahresrahmen-form>\
             <input type=\"hidden\" name=\"t\" value=\"{}\">\
             <label>Orders nach dem Erstkauf <input name=\"orders\" inputmode=\"numeric\" required value=\"{}\"></label>\
             <label>Gebührenbudget in EUR <input name=\"gebuehren\" inputmode=\"decimal\" required value=\"{}\"></label>\
             <label>KI und Gebühren in EUR <input name=\"gesamt\" inputmode=\"decimal\" required value=\"{}\"></label>\
             <label>Freigabeschlüssel <select name=\"freigabe\">{auswahl}</select></label>\
             <button type=\"submit\">Erhöhung prüfen</button></form>\
             <pre data-jahresrahmen-vorschau hidden></pre>\
             <button type=\"button\" data-jahresrahmen-bestaetigen hidden>Mit YubiKey bestätigen</button>\
             <p role=\"status\" data-jahresrahmen-status></p>",
            maskiere(&d.token),
            stand.rahmen.orders,
            eur(stand.rahmen.gebuehren),
            eur(stand.rahmen.gesamtkosten),
        )
    };
    let inhalt = format!(
        "{}<section data-jahresrahmen><h1>{titel}</h1><p>{} · Konto {} · bis 31.12.{}</p>\
         <p>{kapitalart} {}. Am 1. Januar gilt wieder der Profilwert.</p>\
         <p data-jahresrahmen-aktuell>{}</p>{bedienung}</section>",
        seiten::marke(&d.start),
        bereichsname(bereich),
        maskiere(&seiten::maskierte_kontonummer(&ziel.konto)),
        ziel.jahr,
        ziel.kapital,
        aktueller_rahmen(stand.rahmen),
    );
    let html = seiten::rahmen(
        pfad,
        None,
        None,
        &inhalt,
        d.version.as_deref(),
        (Profilkopf::neu(profil, Some(&ziel.konto)), "", ""),
        ("", ""),
    );
    Ok(http::antwort(200, crate::HTML, html.as_bytes()))
}
