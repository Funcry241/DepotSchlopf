//! Zwei feste C2-Schritte. Die Auftragsstelle prüft unmittelbar vor Versand erneut.
use super::{Probe, Versand, vorpruefung};
use depot_journal::{
    AuftragsZustand,
    bereich::{Bereich, Papier},
    ibkr_auftrag::{Papierpilot, Papierschritt, Pilotfehler, limitkorridor},
};
use depot_kern::{Cent, Isin, Rundung, messlatte::ibkr::LANGFRIST};
use depot_regelwerk::{GenehmigterAuftrag, papierprobe::papierprobe_nach_vortag};
use std::path::Path;

fn vorschlag(
    vortage: u64,
    probe: Probe,
    isin: &Isin,
    limit: Cent,
    brief: Cent,
) -> Option<GenehmigterAuftrag> {
    let maximum = u64::try_from(LANGFRIST.startkapital.0.checked_div(brief.0)?).ok()?;
    let fuellung =
        (1..=maximum).find_map(|n| papierprobe_nach_vortag(isin, n, brief, 1, vortage))?;
    if probe == Probe::Fuellung {
        return (brief == limit).then_some(fuellung);
    }
    // Die zweite Probe darf das Volumen der ersten auch zum Briefkurs nicht übersteigen.
    let volumen = brief.mal_stueck(fuellung.auftrag().stueck)?;
    let anzahl = volumen
        .0
        .checked_add(limit.0.checked_sub(1)?)?
        .checked_div(limit.0)?;
    papierprobe_nach_vortag(isin, u64::try_from(anzahl).ok()?, limit, 0, vortage)
}

pub fn automatische_probe(wurzel: &Path) -> Result<AuftragsZustand, Pilotfehler> {
    let b = Bereich::<Papier>::laden(&wurzel.join("daten")).map_err(Pilotfehler::Bereich)?;
    let pilot = Papierpilot::oeffnen(wurzel, b.konto())?;
    let stand = pilot.stand();
    let probe = match stand.papierschritt(b.konto()) {
        Some(Papierschritt::NurLesen) => {
            drop(pilot);
            return super::wiederanlauf(wurzel);
        }
        Some(Papierschritt::Storno) => Probe::Storno,
        Some(Papierschritt::Fuellung) => Probe::Fuellung,
        None => {
            return Err(Pilotfehler::Vorpruefung(
                "Keine weitere Papierprobe zulässig.",
            ));
        }
    };
    if depot_journal::ibkr_kontobestaetigung::lesen(&b)
        .ok()
        .flatten()
        .is_none()
        || depot_journal::papierabgleich::aktueller_abschluss(&b, stand).is_none()
    {
        return Err(Pilotfehler::Vorpruefung(
            "Kontobestätigung oder Abschlussabgleich fehlt.",
        ));
    }
    let fehler =
        || Pilotfehler::Vorpruefung("Kein zulässiges Limit oder Volumen für beide Papierproben.");
    let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|_| fehler())?;
    let sitzung = Versand::verbinde(&b)
        .map_err(|_| Pilotfehler::Vorpruefung("Papier-Gateway nicht erreichbar."))?;
    let jetzt =
        depot_sammler::jetzt().ok_or(Pilotfehler::Vorpruefung("Systemzeit nicht verfügbar."))?;
    let mut schritt = "";
    let kurse = vorpruefung::vorschlagskurse(sitzung.client(), &b, &isin, jetzt, &mut schritt)
        .map_err(|_| Pilotfehler::Vorpruefung(schritt))?;
    let k = &kurse;
    let brief = k.brief.mal_stueck(1, Rundung::Auf).ok_or_else(fehler)?;
    let limit = match probe {
        Probe::Storno => *limitkorridor(k.letzter_kurs).ok_or_else(fehler)?.start(),
        Probe::Fuellung => brief,
    };
    probe.pruefe_limit(limit, k).map_err(|_| fehler())?;
    Probe::Fuellung
        .pruefe_limit(brief, k)
        .map_err(|_| fehler())?;
    let auftrag =
        vorschlag(stand.vortage_unbelegt(), probe, &isin, limit, brief).ok_or_else(fehler)?;
    let mut broker = super::Broker {
        bereich: &b,
        sitzung,
        probe,
        genehmigung: &auftrag,
        leerstandsfehler: None,
        kontrakt: None,
        offen: None,
        sendeecho: None,
    };
    let mut pilot = pilot;
    match probe {
        Probe::Storno => {
            pilot.starte_stornoprobe_mit_uhr(&mut broker, &auftrag, depot_sammler::jetzt)
        }
        Probe::Fuellung => {
            pilot.starte_fuellprobe_mit_uhr(&mut broker, &auftrag, depot_sammler::jetzt)
        }
    }
    .map_err(|fehler| match (fehler, broker.leerstandsfehler) {
        (Pilotfehler::Vorpruefung(_), Some(grund)) => Pilotfehler::Vorpruefung(grund),
        (fehler, _) => fehler,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn beide_proben_versiegelt_mit_kleinerem_zweitvolumen() -> Result<(), String> {
        let isin = Isin::neu(LANGFRIST.etf_isin).map_err(|e| format!("{e:?}"))?;
        let a = vorschlag(0, Probe::Storno, &isin, Cent(12_800), Cent(12_940)).ok_or("Storno")?;
        let b =
            vorschlag(0, Probe::Fuellung, &isin, Cent(12_940), Cent(12_940)).ok_or("Füllung")?;
        assert!(a.ist_papierprobe() && b.ist_papierprobe());
        assert_eq!((a.auftrag().stueck, b.auftrag().stueck), (3, 2));
        assert_eq!((a.auftrag().kennung.nr(), b.auftrag().kennung.nr()), (1, 2));
        assert!(vorschlag(0, Probe::Storno, &isin, Cent(59_000), Cent(60_000)).is_none());
        Ok(())
    }
}
