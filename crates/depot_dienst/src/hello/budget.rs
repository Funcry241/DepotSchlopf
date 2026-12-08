//! Persönlich bestätigte Aufteilung des KI-Budgets für Papiergeld und Echtgeld.

mod beleg;

use depot_journal::Journal;
use depot_journal::ki_einstellungen::{KiBudgetAenderung, KiBudgetAufteilung, KiBudgetPaket};
use depot_kern::{Cent, json::zitiere};
use ring::rand::{SecureRandom, SystemRandom};

use crate::http::{self, Anfrage};
use crate::werkbank::Dienst;

use self::beleg::{Browserbeleg, Kontext, ProgrammPruefer};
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
                "Die Bestätigung mit Windows Hello konnte nicht geprüft werden.",
            ),
            Self::NichtVerfuegbar => (503, "Die Budgetfreigabe ist derzeit nicht verfügbar."),
            Self::Journal => (
                409,
                "Das Kassenbuch ist nicht verfügbar. Warte gegebenenfalls auf den laufenden Auftrag.",
            ),
            Self::Speichern => (
                503,
                "Der Windows-Hello-Schlüssel konnte nicht gespeichert werden.",
            ),
            Self::Budget => (
                409,
                "Die Aufteilung konnte nicht gebucht werden. Prüfe die gebuchten und reservierten Beträge.",
            ),
        };
        http::text(status, text)
    }
}

#[derive(Default)]
pub(crate) struct BudgetFreigabe {
    offen: Option<Offen>,
}

#[derive(Clone, Copy)]
enum Aktion {
    Registrieren,
    Aufteilen(KiBudgetPaket),
}

impl Aktion {
    fn aufgabe(self, k: &Kontext) -> String {
        match self {
            Self::Registrieren => format!("aktion=ki-budget-schluessel\n{}", k.grundlage),
            Self::Aufteilen(paket) => format!(
                "aktion=ki-budget\n{}neu={}\n",
                k.grundlage,
                beleg::betragsfolge(paket)
            ),
        }
    }

    fn vorschau(self, k: &Kontext) -> String {
        let konto = crate::seiten::maskierte_kontonummer(k.bereich.konto());
        let stand = k.commit.get(..10).unwrap_or(&k.commit);
        match self {
            Self::Registrieren => {
                format!("Windows-Hello-Schlüssel für Konto {konto} einrichten · Stand {stand}")
            }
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
        let (aktion, art, kennung) = match &k.zugang {
            None if f.len() == 1 => (Aktion::Registrieren, "registrieren", String::new()),
            Some(zugang) if f.len() == 5 => (
                Aktion::Aufteilen(aufteilung(f).ok_or(Fehler::Anfrage)?),
                "bestaetigen",
                format!(r#", "kennung":"{}""#, hex_text(&zugang.id)),
            ),
            _ => return Err(Fehler::Anfrage),
        };
        let aufgabe = aktion.aufgabe(k);
        let mut zufall = [0; 32];
        SystemRandom::new()
            .fill(&mut zufall)
            .map_err(|_| Fehler::NichtVerfuegbar)?;
        let challenge = hex_text(&beleg::challenge(aufgabe.as_bytes(), &zufall));
        let meldung = zitiere(&aktion.vorschau(k));
        self.offen = Some(Offen {
            aktion,
            aufgabe,
            zufall,
        });
        Ok(format!(
            r#"{{"art":"{art}","challenge":"{challenge}","meldung":{meldung}{kennung}}}"#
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
        if offen.aufgabe != offen.aktion.aufgabe(&k) {
            return Err(Fehler::NeuAnfragen);
        }
        let challenge = beleg::challenge(offen.aufgabe.as_bytes(), &offen.zufall);
        let clientdaten = hex_feld(f, "clientdaten", 1_024).ok_or(Fehler::Signatur)?;
        let id = hex_feld(f, "kennung", 1_023).ok_or(Fehler::Signatur)?;
        match (offen.aktion, &k.zugang) {
            (Aktion::Registrieren, None) if f.len() == 4 => {
                let a = hex_feld(f, "attestierung", 2_048).ok_or(Fehler::Signatur)?;
                let zugang = webauthn::registriere(&challenge, &clientdaten, &a, &id)
                    .ok_or(Fehler::Signatur)?;
                beleg::schreibe_ersten_zugang(&k.bereich, &zugang, &offen.zufall)?;
                Ok(("Windows-Hello-Schlüssel eingerichtet.", false))
            }
            (Aktion::Aufteilen(paket), Some(zugang)) if f.len() == 5 => {
                let authdaten = hex_feld(f, "authentifikatordaten", 256).ok_or(Fehler::Signatur)?;
                let signatur = hex_feld(f, "signatur", 80).ok_or(Fehler::Signatur)?;
                let beleg = Browserbeleg {
                    clientdaten: &clientdaten,
                    authentifikatordaten: &authdaten,
                    signatur: &signatur,
                };
                beleg
                    .bestaetige(&challenge, &id, zugang)
                    .ok_or(Fehler::Signatur)?;
                speichere_budget(d, programm, &offen, &k, paket, &beleg)?;
                Ok(("KI-Budget gespeichert.", true))
            }
            _ => Err(Fehler::Anfrage),
        }
    }
}

fn speichere_budget(
    d: &Dienst,
    programm: ProgrammPruefer,
    offen: &Offen,
    k: &Kontext,
    paket: KiBudgetPaket,
    browserbeleg: &Browserbeleg<'_>,
) -> Result<(), Fehler> {
    let zeit = crate::jetzt().ok_or(Fehler::NichtVerfuegbar)?;
    let tag = zeit.datum().ok_or(Fehler::NichtVerfuegbar)?;
    let daten = d.wurzel.join("daten");
    let mut journal = Journal::oeffnen(&daten.join("journal.txt")).map_err(|_| Fehler::Journal)?;
    let beleg = browserbeleg.als_beleg(zeit, offen.aufgabe.as_bytes(), &offen.zufall)?;
    let aenderung = KiBudgetAenderung {
        konto: k.bereich.konto(),
        tag,
        erwartet: &k.budget.abdruck,
        paket,
        beleg: &beleg,
    };
    journal
        .setze_ki_budget(&daten, aenderung, || {
            Kontext::lesen(d, programm)
                .is_ok_and(|jetzt| offen.aktion.aufgabe(&jetzt) == offen.aufgabe)
        })
        .map_err(|_| Fehler::Budget)
}

pub(super) fn behandle(d: &Dienst, a: &Anfrage) -> Option<Vec<u8>> {
    if !matches!(a.pfad.as_str(), SEITE | ANFRAGE | ANTWORT) {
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
        ("POST", ANFRAGE | ANTWORT) => post(d, a),
        _ => http::text(
            405,
            "Diese Methode ist für die Budgetfreigabe nicht vorgesehen.",
        ),
    })
}

fn budget_seite(d: &Dienst) -> Result<Vec<u8>, Fehler> {
    let bereich = beleg::lade_bereich(d)?;
    let (_, zugang) = beleg::lade_freigabestand(&d.wurzel.join("daten"), &bereich)?;
    let html = crate::ki_einstellungen::budget_seite(d, zugang.is_some());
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
    let mut budget = d.hello_budget.lock().map_err(|_| Fehler::NichtVerfuegbar)?;
    let mut zustand = d.sperre();
    if zustand.neustart || zustand.auftrag_stand(crate::Art::Update).is_some() || d.update_offen() {
        budget.offen = None;
        return Err(Fehler::Programm);
    }
    if pfad == ANFRAGE {
        budget.offen = None;
        let k = Kontext::lesen(d, programm)?;
        let antwort = budget.anfrage(&k, f)?;
        Ok(http::antwort(200, "application/json", antwort.as_bytes()))
    } else {
        let (meldung, geschrieben) = budget.antwort(d, f, programm)?;
        if geschrieben {
            zustand.lage_veraltet = true;
        }
        Ok(http::text(200, meldung))
    }
}

#[cfg(test)]
mod tests;
