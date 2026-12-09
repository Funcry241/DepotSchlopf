//! Gemeinsame Anzeige der lokalen Papierproben in Statusleiste und Nachweisen.

use std::fmt::Write as _;

use depot_journal::ibkr_auftrag::{Haltgrund, Praxisprobe};

pub(crate) const NACHWEISE: &str = "/papier/einrichtung#echtgeld-nachweise";
const STORNO: &str = "/papier/einrichtung#papier-stornoprobe-halt";
const FUELLUNG: &str = "/papier/einrichtung#papier-fuellprobe-halt";
const GATEWAY: &str = "Gateway-Praxis unbestätigt";
const BELEG: &str = "Prüfe den Probenbeleg.";

#[derive(Clone, Copy)]
pub(crate) enum Probenstand {
    NichtPruefbar(&'static str),
    Gelesen(Praxisprobe, Praxisprobe),
}

#[derive(Clone, Copy)]
pub(crate) struct Probenanzeige {
    pub(crate) wert: &'static str,
    pub(crate) grund: &'static str,
    pub(crate) ziel: &'static str,
    handgriff: Option<&'static str>,
}

impl Probenanzeige {
    fn neutral(wert: &'static str, grund: &'static str) -> Self {
        Self {
            wert,
            grund,
            ziel: NACHWEISE,
            handgriff: None,
        }
    }

    pub(crate) fn angehalten(self) -> bool {
        self.handgriff.is_some()
    }

    fn zeige_halt(self, s: &mut String) {
        if let Some(handgriff) = self.handgriff {
            let id = self.ziel.rsplit('#').next().unwrap_or_default();
            let _ = write!(
                s,
                "<p id=\"{id}\" role=\"status\"><strong class=\"halt\">Halt · {}</strong>",
                self.wert
            );
            if self.grund != handgriff {
                let _ = write!(s, " · {}", self.grund);
            }
            let _ = write!(s, " {handgriff}</p>");
        }
    }
}

fn probe(p: Praxisprobe) -> Probenanzeige {
    let (grund, handgriff) = match p {
        Praxisprobe::Offen => return Probenanzeige::neutral("Ausstehend", ""),
        Praxisprobe::Journalbeleg => return Probenanzeige::neutral("Journal belegt", GATEWAY),
        Praxisprobe::FuellungNichtGefuellt => {
            return Probenanzeige::neutral(
                "Nicht gefüllt",
                "Storno belegt. Prüfe den Probenbeleg.",
            );
        }
        Praxisprobe::StornoAusgefuehrt => {
            let handgriff = "Prüfe die Ausführung im Papierkonto.";
            return Probenanzeige {
                wert: "Stornoprobe wurde ausgeführt",
                grund: handgriff,
                ziel: STORNO,
                handgriff: Some(handgriff),
            };
        }
        Praxisprobe::FuellungStornoLesendBelegt => (
            "Lesend geklärt. Storno ohne Sitzungsbestätigung, später lesend als storniert belegt.",
            BELEG,
        ),
        Praxisprobe::FuellungVollstaendigLesendBelegt => (
            "Lesend geklärt. Vollfüllung und Gebühren im lesenden Wiederanlauf belegt.",
            BELEG,
        ),
        Praxisprobe::FuellungAngehalten(grund) => {
            use Haltgrund as H;
            const STATUS: &str = "Prüfe den Status der Probe im IB Gateway für Papiergeld.";
            match grund {
                H::KeineAntwort => ("Der Broker hat nicht geantwortet.", STATUS),
                H::Unvollstaendig => ("Die Brokerantwort ist unvollständig.", STATUS),
                H::KeinEindeutigerAuftrag => (
                    "Der Auftrag lässt sich beim Broker nicht eindeutig zuordnen.",
                    STATUS,
                ),
                H::GebuehrAusstehend => (
                    "Die Gebühr der Ausführung steht aus.",
                    "Warte auf die Gebührenmeldung.",
                ),
                H::Korrektur => ("Die Ausführungsdaten wurden korrigiert.", STATUS),
                H::Widerspruch => ("Die Auftragsdaten widersprechen sich.", STATUS),
                H::StornoprobeAusgefuehrt => ("Die Stornoprobe wurde ausgeführt.", STATUS),
                H::FuellprobeTeilfuellung => (
                    "Eine Teilfüllung wurde gemeldet.",
                    "Starte den lesenden Wiederanlauf.",
                ),
                H::FuellprobeStornoUnbestaetigt => (
                    "Die Stornobestätigung fehlt.",
                    "Die Restorder ist möglicherweise offen. Prüfe sie im IBKR Client Portal.",
                ),
            }
        }
    };
    Probenanzeige {
        wert: "Füllprobe angehalten",
        grund,
        ziel: FUELLUNG,
        handgriff: Some(handgriff),
    }
}

impl Probenstand {
    pub(crate) fn anzeige(self) -> Probenanzeige {
        use Praxisprobe::{Journalbeleg, Offen};
        match self {
            Self::NichtPruefbar(grund) => Probenanzeige::neutral("Nicht prüfbar", grund),
            Self::Gelesen(Offen, Offen) => {
                Probenanzeige::neutral("Ausstehend", "Storno- und Füllprobe stehen aus.")
            }
            Self::Gelesen(Journalbeleg, Offen) => {
                Probenanzeige::neutral("Ausstehend", "Die Füllprobe steht aus.")
            }
            Self::Gelesen(Offen, Journalbeleg) => {
                Probenanzeige::neutral("Ausstehend", "Die Stornoprobe steht aus.")
            }
            Self::Gelesen(storno, fuellung) => {
                let storno = probe(storno);
                if storno.angehalten() {
                    storno
                } else {
                    probe(fuellung)
                }
            }
        }
    }

    pub(super) fn kurz(self, s: &mut String) {
        let anzeige = self.anzeige();
        if anzeige.angehalten() {
            if let Self::Gelesen(storno, fuellung) = self {
                probe(storno).zeige_halt(s);
                probe(fuellung).zeige_halt(s);
            }
        } else if matches!(
            self,
            Self::Gelesen(Praxisprobe::Journalbeleg, Praxisprobe::Journalbeleg)
        ) {
            let _ = write!(s, "<p>{}</p>", anzeige.wert);
        } else {
            let _ = write!(s, "<p>{} · {}</p>", anzeige.wert, anzeige.grund);
        }
    }

    pub(super) fn schritte(self, s: &mut String) {
        use Praxisprobe::{FuellungNichtGefuellt, Journalbeleg, Offen};
        let paar = match self {
            Self::NichtPruefbar(_) => [None, None],
            Self::Gelesen(s, f) => [Some(s), Some(f)],
        };
        for (name, p) in ["Stornoprobe", "Füllprobe"].into_iter().zip(paar) {
            let text = match p {
                None => "Aktuell nicht prüfbar",
                Some(Offen) => "Ausstehend",
                Some(Journalbeleg) => {
                    let _ = write!(
                        s,
                        "<dt>{name}</dt><dd>Journalbeleg vorhanden · {GATEWAY}</dd>"
                    );
                    continue;
                }
                Some(FuellungNichtGefuellt) => {
                    let a = probe(FuellungNichtGefuellt);
                    let _ = write!(s, "<dt>{name}</dt><dd>{}. {}</dd>", a.wert, a.grund);
                    continue;
                }
                // Halte stehen mit ihrem Handgriff vor den eingeklappten Details.
                Some(_) => continue,
            };
            let _ = write!(s, "<dt>{name}</dt><dd>{text}</dd>");
        }
    }
}
