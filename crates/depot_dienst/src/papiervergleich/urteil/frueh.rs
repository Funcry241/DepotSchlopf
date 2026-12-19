//! Ein vorläufiges Signal, keine Freigabe und kein zweiter Endpunkt.
//! Der Zustand wird aus den festen Tagen bis zum jeweiligen Berichtsstichtag
//! rekonstruiert. Dadurch sieht ein früherer Bericht keine spätere Rücknahme.
use super::{N, Probe, SKALA, START, dezimal};
use depot_kern::Datum;
use depot_lage::papiervergleich::Tag;

const MINDESTTAGE: usize = 40;
const SCHWELLE: i128 = 40 * SKALA;

#[derive(Debug, Default)]
pub(super) struct Verlauf {
    erstmals: Option<Datum>,
    aktiv: bool,
    ruecknahme: Option<Datum>,
    unter_eins: Option<Datum>,
}

impl Verlauf {
    pub(super) fn beobachte(&mut self, tag: &Tag, n: usize, r0: i128, r3: i128, frei: bool) {
        let netto = tag.forschung.netto;
        let bestaetigt = frei
            && tag.rang_vollstaendig
            && r0 >= SCHWELLE
            && r3 >= SCHWELLE
            && netto > START
            && netto > tag.halten.netto
            && netto > tag.mechanisch.netto
            && tag.forschung.nach_verkauf.is_some_and(|wert| wert > START);
        if self.erstmals.is_some() && (r0 < SKALA || r3 < SKALA) {
            self.unter_eins.get_or_insert(tag.tag);
        }
        if self.aktiv && !bestaetigt {
            self.ruecknahme = Some(tag.tag);
        }
        self.aktiv = (MINDESTTAGE..N).contains(&n) && bestaetigt;
        if self.aktiv {
            self.erstmals.get_or_insert(tag.tag);
        }
    }

    pub(super) fn hinweis(&self, p: &Probe, luecke: bool) -> String {
        let Some(seit) = self.erstmals else {
            return String::new();
        };
        let n = p.etf.differenzen.len();
        let status = if p.abbruch() {
            "Frühbefund zurückgenommen · Risikostopp".to_owned()
        } else if n >= N {
            "Frühprüfung beendet · Haupturteil maßgeblich".to_owned()
        } else if luecke {
            "Frühbefund ausgesetzt · Belege offen".to_owned()
        } else if self.aktiv {
            format!(
                "Mehrwert früh belegt (vorläufig) · e gegen R0 {}, gegen R3 {}, nach {n} Tagen",
                dezimal(p.etf.vorteil.e),
                dezimal(p.rang.vorteil.e)
            )
        } else {
            "Frühbefund zurückgenommen · Voraussetzungen entfallen".to_owned()
        };
        let widerruf = self
            .ruecknahme
            .map_or_else(String::new, |tag| format!(" · letzte Rücknahme {tag}"));
        let einbruch = self
            .unter_eins
            .map_or_else(String::new, |tag| format!(" · e-Vorteil unter 1 am {tag}"));
        format!(
            " {status}. Erstes Signal {seit}{widerruf}{einbruch}. Keine Echtgeldfreigabe. Entscheidung allein bei Otter."
        )
    }
}

#[cfg(test)]
mod tests;
