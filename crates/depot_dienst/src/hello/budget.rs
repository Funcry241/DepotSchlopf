//! Persönlich bestätigte Aufteilung des KI-Budgets für Papiergeld und Echtgeld.

mod beleg;
pub(crate) mod erst;
pub(crate) mod jahresrahmen;
use depot_journal::freigaben::registerbeleg;
mod wechsel;

use depot_journal::Journal;
use depot_journal::ki_einstellungen::{KiBudgetAenderung, KiBudgetAufteilung, KiBudgetPaket};
use depot_kern::{Cent, Zeitpunkt, json::zitiere};
use ring::rand::{SecureRandom, SystemRandom};

use crate::http::{self, Anfrage};
use crate::werkbank::Dienst;

use self::beleg::{Kontext, ProgrammPruefer};
use super::schluesselregister::{Nachweis, Schluesselregister, Verfahren as Registerverfahren};
use super::{HOST, IP_HOST, ORIGIN, hex_feld, hex_text, webauthn};

const SEITE: &str = "/echt/ki-budget";
const ANFRAGE: &str = "/echt/ki-budget/anfrage";
const ANTWORT: &str = "/echt/ki-budget/antwort";

#[derive(Debug)]
enum Fehler {
    Konto,
    Programm,
    Stand,
    Anfrage,
    NeuAnfragen,
    Signatur,
    NichtVerfuegbar,
    Journal,
    Speichern,
    Budget,
    Papierjournal,
    SicherheitsschluesselFehlt,
    Jahresrahmen,
}

impl From<depot_journal::freigaben::beleg::Fehler> for Fehler {
    fn from(fehler: depot_journal::freigaben::beleg::Fehler) -> Self {
        match fehler {
            depot_journal::freigaben::beleg::Fehler::Stand => Self::Stand,
            depot_journal::freigaben::beleg::Fehler::Speichern => Self::Speichern,
        }
    }
}

impl Fehler {
    fn antwort(&self) -> Vec<u8> {
        let (status, text) = match self {
            Self::Konto => (409, "Ordne zuerst das Echtgeldkonto zu."),
            Self::Programm => (
                409,
                "Starte DepotSchlopf aus dem geprüften Programmstand und versuche es erneut.",
            ),
            Self::Stand => (
                409,
                "Der Stand für die Budgetfreigabe konnte nicht geprüft werden.",
            ),
            Self::Anfrage => (
                400,
                "Prüfe die Beträge und fordere eine neue Bestätigung an.",
            ),
            Self::NeuAnfragen => (
                409,
                "Der Stand hat sich geändert. Fordere eine neue Bestätigung an.",
            ),
            Self::Signatur => (
                409,
                "Der Nachweis für die Budgetfreigabe konnte nicht geprüft werden.",
            ),
            Self::NichtVerfuegbar => (503, "Die Budgetfreigabe ist derzeit nicht verfügbar."),
            Self::Journal => (
                409,
                "Das Kassenbuch ist nicht verfügbar. Warte gegebenenfalls auf den laufenden Auftrag.",
            ),
            Self::Speichern => (
                503,
                "Der Freigabeschlüssel konnte nicht gespeichert werden.",
            ),
            Self::Budget => (
                409,
                "Die Aufteilung konnte nicht gebucht werden. Prüfe die gebuchten und reservierten Beträge.",
            ),
            Self::Papierjournal => (
                409,
                "Für das IBKR-Papierkonto fehlt ein lesbarer Eröffnungsbeleg mit Startkapital.",
            ),
            Self::SicherheitsschluesselFehlt => (
                409,
                "Wähle einen aktiven FIDO2-Sicherheitsschlüssel für den Jahresrahmen.",
            ),
            Self::Jahresrahmen => (
                409,
                "Der Jahresrahmen konnte nicht erhöht werden. Prüfe den aktuellen Stand erneut.",
            ),
        };
        http::text(status, text)
    }
}

#[derive(Default)]
pub(crate) struct BudgetFreigabe {
    offen: Option<Offen>,
    wechsel: Option<wechsel::Offen>,
    jahresrahmen: Option<jahresrahmen::Offen>,
    erst: Option<erst::Offen>,
}

#[derive(Clone, Copy)]
enum Aktion {
    Registrieren(Verfahren),
    Aufteilen(KiBudgetPaket),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verfahren {
    WindowsHello,
    Sicherheitsschluessel,
}

impl Verfahren {
    fn lies(text: &str) -> Option<Self> {
        match text {
            "windows-hello" => Some(Self::WindowsHello),
            "sicherheitsschluessel" => Some(Self::Sicherheitsschluessel),
            _ => None,
        }
    }

    fn kennung(self) -> &'static str {
        match self {
            Self::WindowsHello => "windows-hello",
            Self::Sicherheitsschluessel => "sicherheitsschluessel",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::WindowsHello => "Windows-Hello-Schlüssel",
            Self::Sicherheitsschluessel => "FIDO2-Sicherheitsschlüssel",
        }
    }

    fn als_registerverfahren(self) -> Registerverfahren {
        match self {
            Self::WindowsHello => Registerverfahren::Plattform,
            Self::Sicherheitsschluessel => Registerverfahren::Sicherheitsschluessel,
        }
    }

    fn vom_register(verfahren: Registerverfahren) -> Self {
        match verfahren {
            Registerverfahren::Plattform => Self::WindowsHello,
            Registerverfahren::Sicherheitsschluessel => Self::Sicherheitsschluessel,
        }
    }
}

impl Aktion {
    fn aufgabe(self, k: &Kontext, freigabe: Option<&[u8]>) -> String {
        match self {
            Self::Registrieren(verfahren) => format!(
                "aktion=ki-budget-schluessel\nverfahren={}\n{}",
                verfahren.kennung(),
                k.grundlage
            ),
            Self::Aufteilen(paket) => format!(
                "aktion=ki-budget-v2\n{}freigabe={}\nneu={}\n",
                k.grundlage,
                freigabe.map(hex_text).unwrap_or_default(),
                beleg::betragsfolge(paket)
            ),
        }
    }

    fn vorschau(self, k: &Kontext) -> String {
        let konto = crate::seiten::maskierte_kontonummer(k.bereich.konto());
        let stand = k.commit.get(..10).unwrap_or(&k.commit);
        match self {
            Self::Registrieren(verfahren) => format!(
                "{} für Konto {konto} einrichten · Stand {stand}",
                verfahren.name()
            ),
            Self::Aufteilen(p) => format!(
                "KI-Budget für Konto {konto} · Dachs Papier {} / Echt {} · Maus Papier {} / Echt {} · Stand {stand}",
                p.dachs.papier(),
                p.dachs.echt(),
                p.maus.papier(),
                p.maus.echt()
            ),
        }
    }
}

struct Offen {
    aktion: Aktion,
    aufgabe: String,
    zufall: [u8; 32],
    freigabe: Option<Vec<u8>>,
}

fn aufteilung(f: &[(String, String)]) -> Option<KiBudgetPaket> {
    let cent = |name| {
        let mut felder = f.iter().filter(|(feld, _)| feld == name);
        let (_, wert) = felder.next()?;
        if felder.next().is_some() || !wert.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        wert.parse().ok().map(Cent)
    };
    Some(KiBudgetPaket {
        dachs: KiBudgetAufteilung::neu(cent("dachs-papier")?, cent("dachs-echt")?)?,
        maus: KiBudgetAufteilung::neu(cent("maus-papier")?, cent("maus-echt")?)?,
    })
}

impl BudgetFreigabe {
    fn anfrage(&mut self, k: &Kontext, f: &[(String, String)]) -> Result<String, Fehler> {
        let (aktion, verfahren, art, freigabe) = match &k.register {
            None if f.len() == 1 || f.len() == 2 => {
                let verfahren = if f.len() == 1 {
                    Verfahren::WindowsHello
                } else {
                    http::feld(f, "verfahren")
                        .and_then(Verfahren::lies)
                        .ok_or(Fehler::Anfrage)?
                };
                (
                    Aktion::Registrieren(verfahren),
                    verfahren,
                    "registrieren",
                    None,
                )
            }
            Some(register) if matches!(f.len(), 5 | 6) => {
                let (verfahren, id) = waehle_freigabe(register, f)?;
                (
                    Aktion::Aufteilen(aufteilung(f).ok_or(Fehler::Anfrage)?),
                    verfahren,
                    "bestaetigen",
                    Some(id),
                )
            }
            _ => return Err(Fehler::Anfrage),
        };
        let aufgabe = aktion.aufgabe(k, freigabe.as_deref());
        let mut zufall = [0; 32];
        SystemRandom::new()
            .fill(&mut zufall)
            .map_err(|_| Fehler::NichtVerfuegbar)?;
        let challenge = hex_text(&beleg::challenge(aufgabe.as_bytes(), &zufall));
        let meldung = zitiere(&aktion.vorschau(k));
        let kennung = freigabe.as_ref().map_or_else(String::new, |id| {
            format!(r#", "kennung":"{}""#, hex_text(id))
        });
        self.offen = Some(Offen {
            aktion,
            aufgabe,
            zufall,
            freigabe,
        });
        Ok(format!(
            r#"{{"art":"{art}","verfahren":"{}","challenge":"{challenge}","meldung":{meldung}{kennung}}}"#,
            verfahren.kennung()
        ))
    }

    fn antwort(
        &mut self,
        d: &Dienst,
        f: &[(String, String)],
        programm: ProgrammPruefer,
    ) -> Result<(&'static str, bool), Fehler> {
        let offen = self.offen.take().ok_or(Fehler::NeuAnfragen)?;
        let k = Kontext::lesen(d, programm)?;
        if offen.aufgabe != offen.aktion.aufgabe(&k, offen.freigabe.as_deref()) {
            return Err(Fehler::NeuAnfragen);
        }
        let challenge = beleg::challenge(offen.aufgabe.as_bytes(), &offen.zufall);
        let clientdaten = hex_feld(f, "clientdaten", 1_024).ok_or(Fehler::Signatur)?;
        let id = hex_feld(f, "kennung", webauthn::MAX_KENNUNG).ok_or(Fehler::Signatur)?;
        match (offen.aktion, &k.register) {
            (Aktion::Registrieren(verfahren), None) if f.len() == 4 => {
                let a = hex_feld(f, "attestierung", webauthn::MAX_ATTESTIERUNG)
                    .ok_or(Fehler::Signatur)?;
                let nachweis = webauthn::registriere_probe(&challenge, &clientdaten, &a, &id)
                    .ok_or(Fehler::Signatur)?;
                let zugang = beleg::Betriebsschluessel {
                    verfahren: verfahren.als_registerverfahren(),
                    nachweis,
                };
                beleg::schreibe_ersten_zugang(&k.bereich, &zugang, &offen.zufall)?;
                Ok(("Freigabeschlüssel eingerichtet.", false))
            }
            (Aktion::Aufteilen(paket), Some(register)) if f.len() == 5 => {
                if offen.freigabe.as_deref() != Some(id.as_slice()) {
                    return Err(Fehler::Signatur);
                }
                let authdaten = hex_feld(f, "authentifikatordaten", 256).ok_or(Fehler::Signatur)?;
                let signatur =
                    hex_feld(f, "signatur", webauthn::MAX_RSA_BYTES).ok_or(Fehler::Signatur)?;
                let nachweis = Nachweis {
                    id: &id,
                    clientdaten: &clientdaten,
                    authentifikatordaten: &authdaten,
                    signatur: &signatur,
                };
                let (register, beleg) = registerbeleg::budget(
                    register,
                    k.bereich.konto(),
                    paket,
                    &offen.aufgabe,
                    &offen.zufall,
                    &nachweis,
                )
                .ok_or(Fehler::Signatur)?;
                speichere_budget(d, programm, &k, paket, &register, &beleg, |jetzt| {
                    offen.aktion.aufgabe(jetzt, offen.freigabe.as_deref()) == offen.aufgabe
                })?;
                Ok(("KI-Budget gespeichert.", true))
            }
            _ => Err(Fehler::Anfrage),
        }
    }
}

fn waehle_freigabe(
    register: &Schluesselregister,
    felder: &[(String, String)],
) -> Result<(Verfahren, Vec<u8>), Fehler> {
    let mut aktiv = register.aktive();
    let (verfahren, zugang) = if felder.len() == 6 {
        let id = hex_feld(felder, "freigabe", webauthn::MAX_KENNUNG).ok_or(Fehler::Anfrage)?;
        aktiv.find(|(_, schluessel)| schluessel.id == id)
    } else {
        let erster = aktiv.next();
        if aktiv.next().is_some() {
            return Err(Fehler::Anfrage);
        }
        erster
    }
    .ok_or(Fehler::Anfrage)?;
    Ok((Verfahren::vom_register(verfahren), zugang.id.clone()))
}

fn speichere_budget(
    d: &Dienst,
    programm: ProgrammPruefer,
    k: &Kontext,
    paket: KiBudgetPaket,
    register: &Schluesselregister,
    beleg: &str,
    entspricht_aufgabe: impl FnOnce(&Kontext) -> bool,
) -> Result<(), Fehler> {
    let zeit = crate::jetzt().ok_or(Fehler::NichtVerfuegbar)?;
    let tag = zeit.datum().ok_or(Fehler::NichtVerfuegbar)?;
    let daten = d.wurzel.join("daten");
    let mut journal = Journal::oeffnen(&daten.join("journal.txt")).map_err(|_| Fehler::Journal)?;
    let aenderung = KiBudgetAenderung {
        konto: k.bereich.konto(),
        tag,
        erwartet: &k.budget.abdruck,
        paket,
        beleg,
    };
    journal
        .setze_ki_budget_mit_register(&daten, aenderung, &register.als_text(), |budget| {
            Kontext::unter_journalsperre(d, programm, budget)
                .is_ok_and(|jetzt| entspricht_aufgabe(&jetzt))
        })
        .map_err(|_| Fehler::Budget)
}

pub(super) fn behandle(d: &Dienst, a: &Anfrage) -> Option<Vec<u8>> {
    if !matches!(
        a.pfad.as_str(),
        SEITE | ANFRAGE | ANTWORT | wechsel::ANFRAGE | wechsel::REGISTRIERUNG | wechsel::ANTWORT
    ) {
        return None;
    }
    if a.methode == "GET" && a.pfad == SEITE && a.kopf("host") == Some(IP_HOST) {
        return Some(http::umleitung("http://localhost:47410/echt/ki-budget"));
    }
    if a.kopf("host") != Some(HOST) {
        return Some(http::text(403, "Öffne die Budgetfreigabe über localhost."));
    }
    Some(match (a.methode.as_str(), a.pfad.as_str()) {
        ("GET", SEITE) => budget_seite(d).unwrap_or_else(|e| e.antwort()),
        (
            "POST",
            ANFRAGE | ANTWORT | wechsel::ANFRAGE | wechsel::REGISTRIERUNG | wechsel::ANTWORT,
        ) => post(d, a),
        _ => http::text(
            405,
            "Diese Methode ist für die Budgetfreigabe nicht vorgesehen.",
        ),
    })
}

fn budget_seite(d: &Dienst) -> Result<Vec<u8>, Fehler> {
    let bereich = beleg::lade_bereich(d)?;
    let (budget, register) = beleg::lade_freigabestand(&d.wurzel.join("daten"), &bereich)?;
    let schluessel: Vec<_> = register
        .iter()
        .flat_map(Schluesselregister::aktive)
        .map(
            |(verfahren, zugang)| crate::ki_einstellungen::BudgetSchluesselZeile {
                kennung: hex_text(&zugang.id),
                verfahren: Verfahren::vom_register(verfahren).kennung(),
            },
        )
        .collect();
    let html = crate::ki_einstellungen::budget_seite(d, budget.paket, &schluessel);
    Ok(http::antwort(200, crate::HTML, html.as_bytes()))
}

fn post(d: &Dienst, a: &Anfrage) -> Vec<u8> {
    if a.kopf("origin") != Some(ORIGIN) {
        return http::text(
            403,
            "Die Budgetfreigabe akzeptiert nur ihre eigene Seite auf localhost.",
        );
    }
    let f = match super::super::geprueftes_formular(d, a) {
        Ok(f) => f,
        Err((status, grund)) => return http::text(status, grund),
    };
    budget_post(d, &a.pfad, &f, beleg::pruefe_programm).unwrap_or_else(|e| e.antwort())
}

fn budget_post(
    d: &Dienst,
    pfad: &str,
    f: &[(String, String)],
    programm: ProgrammPruefer,
) -> Result<Vec<u8>, Fehler> {
    budget_post_mit_zeitquelle(d, pfad, f, programm, &crate::jetzt)
}

#[cfg(test)]
fn budget_post_mit_uhr(
    d: &Dienst,
    pfad: &str,
    f: &[(String, String)],
    programm: ProgrammPruefer,
    jetzt: Zeitpunkt,
) -> Result<Vec<u8>, Fehler> {
    budget_post_mit_zeitquelle(d, pfad, f, programm, &|| Some(jetzt))
}

fn budget_post_mit_zeitquelle(
    d: &Dienst,
    pfad: &str,
    f: &[(String, String)],
    programm: ProgrammPruefer,
    uhr: &dyn Fn() -> Option<Zeitpunkt>,
) -> Result<Vec<u8>, Fehler> {
    let mut budget = d.hello_budget.lock().map_err(|_| Fehler::NichtVerfuegbar)?;
    budget.erst = None;
    let mut zustand = d.sperre();
    if zustand.neustart || zustand.auftrag_stand(crate::Art::Update).is_some() || d.update_offen() {
        budget.offen = None;
        budget.wechsel = None;
        budget.jahresrahmen = None;
        return Err(Fehler::Programm);
    }
    if let Some((bereich, schritt)) = jahresrahmen::route(pfad) {
        budget.offen = None;
        budget.wechsel = None;
        let (antwort, geschrieben) = jahresrahmen::post(
            &mut budget.jahresrahmen,
            d,
            (bereich, schritt),
            f,
            uhr,
            programm,
        )?;
        if geschrieben {
            zustand.lage_veraltet = true;
        }
        return Ok(antwort);
    }
    budget.jahresrahmen = None;
    if pfad == ANFRAGE {
        budget.offen = None;
        budget.wechsel = None;
        let k = Kontext::lesen(d, programm)?;
        let antwort = budget.anfrage(&k, f)?;
        Ok(http::antwort(200, "application/json", antwort.as_bytes()))
    } else if pfad != ANTWORT {
        budget.offen = None;
        let (antwort, geschrieben) = wechsel::post(&mut budget.wechsel, d, pfad, f, programm)?;
        if geschrieben {
            zustand.lage_veraltet = true;
        }
        Ok(antwort)
    } else {
        let (meldung, geschrieben) = budget.antwort(d, f, programm)?;
        if geschrieben {
            zustand.lage_veraltet = true;
        }
        Ok(http::text(200, meldung))
    }
}

pub(crate) struct Budgetstatus {
    pub(crate) schluessel_vorhanden: bool,
    pub(crate) externer_schluessel: bool,
    pub(crate) paket: KiBudgetPaket,
    pub(crate) bestaetigt: bool,
}

pub(crate) fn budgetstatus(d: &Dienst) -> Option<Budgetstatus> {
    budgetanzeige(d).ok()
}

/// Nur die Aufgabenliste und der lesende Export nutzen diese Anzeige.
pub(crate) fn budgetanzeige(d: &Dienst) -> Result<Budgetstatus, &'static str> {
    const FEHLER: &str = "Echtgeld · Prüfe KI-Budget und Freigabeschlüssel in der Einrichtung.";
    let konto = beleg::lade_bereich(d).map_err(|_| FEHLER)?;
    let daten = d.wurzel.join("daten");
    let pfad = daten.join("journal.txt");
    let (stand, register) = if Journal::eingerichtet(&pfad).map_err(|_| FEHLER)? {
        let budget = crate::anzeige::gemeinsames_journal(d, |s| {
            depot_journal::ki_einstellungen::budget_laden_mit_stand(&daten, s)
        })
        .map_err(|e| match e {
            depot_journal::JournalFehler::Belegt => crate::anzeige::BUDGET_BELEGT,
            _ => FEHLER,
        })?
        .map_err(|_| FEHLER)?;
        let register = beleg::lade_register(&budget, &konto).map_err(|_| FEHLER)?;
        (budget, register)
    } else {
        beleg::lade_freigabestand(&daten, &konto).map_err(|_| FEHLER)?
    };
    Ok(Budgetstatus {
        schluessel_vorhanden: register
            .as_ref()
            .is_some_and(|r| r.aktive().next().is_some()),
        externer_schluessel: register.as_ref().is_some_and(erst::hat_externen_schluessel),
        paket: stand.paket,
        bestaetigt: stand.beleg.is_some(),
    })
}

#[cfg(test)]
mod tests;
