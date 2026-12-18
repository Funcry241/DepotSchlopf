//! Optionaler Zusatz zur lokalen Papier-Erstmeinung. Nie eine weitere Anfrage.
use depot_journal::{AufrufErlaubnis, KiZweck};
use depot_kern::{
    Isin,
    json::{Json, erstes_objekt},
};
use depot_sim::{
    Lage,
    kandidatenschatten::quellengewinn::votum::{Voten, Wahl},
};

use super::{Anbieter, KiBerater, Netz, frage};

const ZUSATZ: &str = r#"
Nur für die Auswertung neuer Aktienkäufe mit Nachrichtenbelegen. Lass gedanklich jeweils alle Meldungen einer zitierten Quelle weg. Ergänze im Ziel eine Liste "ohne_quelle" mit einem Eintrag je Quelle, etwa [{"nr":2,"wahl":"bar"},{"nr":5,"wahl":"gleich"}]. nr ist eine von dir zitierte Ereignisnummer der Quelle. bar bedeutet kein Kauf und Geld behalten, gleich bedeutet unveränderter Kauf. Bei anderer oder unklarer Entscheidung lasse den Eintrag weg."#;

#[derive(Default)]
pub(super) enum Stand {
    #[default]
    Aus,
    Vormerkung,
    Antwort(Voten),
}

impl<N: Netz> KiBerater<N> {
    pub(super) fn quellenfrage(
        &mut self,
        mut f: String,
        system: &str,
        lage: &Lage<'_>,
        e: &AufrufErlaubnis,
    ) -> (String, bool) {
        // Erst nach allen übrigen Aufträgen am endgültigen Eingabedeckel prüfen.
        let gefragt = matches!(std::mem::take(&mut self.quellenprobe), Stand::Vormerkung)
            && self.vorbereitung.is_none()
            && !self.simulation
            && ergaenze(&mut f, system, lage, e);
        (f, gefragt)
    }

    pub(super) fn quellenauswertung(&self, gefragt: bool, text: Option<&String>) -> Stand {
        match text {
            Some(t) if gefragt && !self.geheim_im_gespraech(t) => Stand::Antwort(lies(t)),
            _ => Stand::Aus,
        }
    }
}

fn ergaenze(f: &mut String, system: &str, lage: &Lage<'_>, e: &AufrufErlaubnis) -> bool {
    if e.zweck() != KiZweck::Erstmeinung
        || !lage.ereignisse.iter().enumerate().any(|(i, t)| {
            t.starts_with("Nachricht ")
                && i.checked_add(1)
                    .is_some_and(|nr| frage::ereignis_sichtbar(nr, lage, f))
        })
    {
        return false;
    }
    let alt = f.len();
    f.push_str(ZUSATZ);
    if e.eingabe_passt(&Anbieter::anfrage_mit_modell(
        e.modellwahl(),
        e.deckel(),
        system,
        f,
    )) {
        return true;
    }
    f.truncate(alt);
    false
}

fn ziel(z: &Json) -> Option<(Isin, std::collections::BTreeMap<usize, Wahl>)> {
    let isin = Isin::neu(z.feld("isin")?.text()?.trim()).ok()?;
    let liste = z.feld("ohne_quelle")?.liste()?;
    if z.doppelte_felder() || liste.is_empty() || liste.len() > 5 {
        return None;
    }
    let mut wahlen = std::collections::BTreeMap::new();
    for eintrag in liste {
        let nr = usize::try_from(eintrag.feld("nr")?.ganz()?).ok()?;
        let w = Wahl::lies(eintrag.feld("wahl")?.text()?)?;
        if nr == 0 || eintrag.doppelte_felder() || wahlen.insert(nr, w).is_some() {
            return None;
        }
    }
    Some((isin, wahlen))
}

fn lies(text: &str) -> Voten {
    let Ok(objekt) = erstes_objekt(text) else {
        return Voten::new();
    };
    let mut voten = Voten::new();
    if !objekt.doppelte_felder()
        && let Some(ziele) = objekt.feld("ziele").and_then(Json::liste)
    {
        for (isin, stimmen) in ziele.iter().filter_map(ziel) {
            if voten.insert(isin, stimmen).is_some() {
                return Voten::new();
            }
        }
    }
    voten
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quellengewinn_optionale_antwort_bleibt_getrennt_vom_kauf() {
        let json = r#"{"ziele":[{"isin":"DE0007164600","belege":[1,2],"ohne_quelle":[{"nr":1,"wahl":"bar"},{"nr":2,"wahl":"gleich"}]}]}"#;
        let voten = lies(json);
        assert_eq!(
            voten.values().next().and_then(|v| v.get(&1)),
            Some(&Wahl::Bar)
        );
        assert_eq!(
            voten.values().next().and_then(|v| v.get(&2)),
            Some(&Wahl::Gleich)
        );
        for falsch in [
            json.replace("bar", "vielleicht"),
            json.replace("2,", "1,"),
            json.replace("1,", "0,"),
            json.replace("1,", r#"1,"nr":1,"#),
        ] {
            assert!(lies(&falsch).is_empty(), "{falsch}");
        }
    }
}
