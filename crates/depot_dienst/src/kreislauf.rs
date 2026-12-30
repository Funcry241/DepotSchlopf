//! Anzeigepriorität der Startseite. Ein Zustand gilt immer nur für das gewählte Konto.
use crate::werkbank::Art;

#[derive(Debug, Default)]
pub struct Signale {
    pub halt: bool,
    pub stoerung: bool,
    pub aufgabe: bool,
}
#[derive(Debug, Default)]
pub struct Lage {
    pub signale: Signale,
    pub lauf: Option<Art>,
    pub eingerichtet: bool,
    pub berater_warten: bool,
    pub abschluss_heute: bool,
}

impl Lage {
    pub fn anzeige(&self) -> (&'static str, &'static str) {
        if self.signale.halt {
            return ("halt", "");
        }
        let zustand = if self.signale.stoerung {
            "stoerung"
        } else if self.signale.aufgabe {
            "otter"
        } else if self.lauf.is_some() {
            "auftrag"
        } else if !self.eingerichtet {
            return ("unbelegt", "");
        } else {
            "ruhe"
        };
        let schritt = if self.berater_warten {
            "abwaegen"
        } else {
            match self.lauf {
                Some(
                    Art::Kurse
                    | Art::KurseVon(_)
                    | Art::Kursdiagnose
                    | Art::Termine
                    | Art::Nachrichten
                    | Art::EstrIndex
                    | Art::Gemini
                    | Art::IbkrPapier
                    | Art::IbkrKursprobe
                    | Art::IbkrHistorienprobe
                    | Art::IbkrAbgleich
                    | Art::IbkrEchtAbgleich
                    | Art::IbkrEchtKontoart,
                ) => "beobachten",
                Some(
                    Art::Vorbereiten
                    | Art::NeuroFrage
                    | Art::LokaleKi
                    | Art::Simulation
                    | Art::Modelltest,
                ) => "abwaegen",
                Some(
                    Art::Papier
                    | Art::IbkrEchthandel
                    | Art::IbkrEchtWiederanlauf
                    | Art::IbkrPapierproben
                    | Art::IbkrGeldbewegung,
                ) => "handeln",
                Some(Art::Wochenrueckschau | Art::NeuroAbrechnung) => "lernen",
                None if self.abschluss_heute => "wirkung",
                None if zustand == "ruhe" => "beobachten",
                Some(
                    Art::Einrichten
                    | Art::Sicherung
                    | Art::Update
                    | Art::UpdatePruefen
                    | Art::IbkrJournal
                    | Art::IbkrNeustart
                    | Art::IbkrNeustartVorschau
                    | Art::PapierAusgelassen
                    | Art::Papierdiagnose,
                )
                | None => "",
            }
        };
        (zustand, schritt)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn halt_schlaegt_alle_befunde_und_bleibt_im_bereich() {
        let papier = Lage {
            signale: Signale {
                halt: true,
                stoerung: true,
                aufgabe: true,
            },
            lauf: Some(Art::Papier),
            berater_warten: true,
            ..Lage::default()
        };
        let echt = Lage {
            eingerichtet: true,
            ..Lage::default()
        };
        assert_eq!(papier.anzeige(), ("halt", ""));
        assert_eq!(echt.anzeige(), ("ruhe", "beobachten"));
    }
    #[test]
    fn prioritaet_und_alle_schritte() {
        let mut z = Lage::default();
        assert_eq!(z.anzeige(), ("unbelegt", ""));
        z.eingerichtet = true;
        z.abschluss_heute = true;
        assert_eq!(z.anzeige(), ("ruhe", "wirkung"));
        for (art, schritt) in [
            (Art::Kurse, "beobachten"),
            (Art::LokaleKi, "abwaegen"),
            (Art::Papier, "handeln"),
            (Art::Wochenrueckschau, "lernen"),
            (Art::Sicherung, ""),
        ] {
            z.lauf = Some(art);
            assert_eq!(z.anzeige(), ("auftrag", schritt));
        }
        z.berater_warten = true;
        z.signale.aufgabe = true;
        assert_eq!(z.anzeige(), ("otter", "abwaegen"));
        z.signale.stoerung = true;
        assert_eq!(z.anzeige(), ("stoerung", "abwaegen"));
    }
}
