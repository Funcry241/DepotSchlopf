//! Manueller Einstieg für die abgesicherte Auftragsstelle.

#![forbid(
    unsafe_code,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::float_arithmetic,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::path::Path;
use std::process::ExitCode;

use depot_auftrag::Probe;
use depot_journal::AuftragsZustand;
use depot_journal::ibkr_auftrag::Pilotfehler;
use depot_kern::{Cent, Isin};
use depot_regelwerk::papierprobe::genehmige_papierprobe;

const AUFRUF: &str = r#"Aufruf:
  run.cmd ibkr papier probe storno <ISIN> <Stück> <Limit-Cent> "--papier-bestaetigt"
  run.cmd ibkr papier probe "fuellung" <ISIN> <Stück> <Limit-Cent> "--papier-bestaetigt"
  run.cmd ibkr papier probe wiederanlauf"#;

fn ausfuehren(wurzel: &Path, args: &[&str]) -> Result<AuftragsZustand, &'static str> {
    let ergebnis = match args {
        ["ibkr", "papier", "probe", "automatik"] => depot_auftrag::automatische_probe(wurzel),
        ["ibkr", "papier", "probe", "wiederanlauf"] => depot_auftrag::wiederanlauf(wurzel),
        [
            "ibkr",
            "papier",
            "probe",
            art,
            isin,
            stueck,
            limit,
            "--papier-bestaetigt",
        ] => {
            let probe = match *art {
                "storno" => Probe::Storno,
                "fuellung" => Probe::Fuellung,
                _ => return Err(AUFRUF),
            };
            let isin = Isin::neu(isin).map_err(|_| "ISIN ungültig.")?;
            let stueck = stueck.parse().map_err(|_| "Stückzahl ungültig.")?;
            let limit = Cent(limit.parse().map_err(|_| "Limit in Cent ungültig.")?);
            let genehmigung = genehmige_papierprobe(&isin, stueck, limit, probe.letzte_kennung())
                .ok_or("Die Probe überschreitet die Grenzen des Papierprofils.")?;
            depot_auftrag::starten(wurzel, probe, &genehmigung)
        }
        _ => return Err(AUFRUF),
    };
    ergebnis.map_err(|fehler| meldung(&fehler))
}

fn meldung(fehler: &Pilotfehler) -> &'static str {
    use depot_journal::ibkr_auftrag::Haltgrund;
    match fehler {
        Pilotfehler::Vorpruefung(grund) => grund,
        Pilotfehler::Bereich(_) => "Papierkonto oder geprüfter Programmstand passt nicht.",
        Pilotfehler::Bereichshalt(_) => "Papierprüfung angehalten. Sperrstatus prüfen.",
        Pilotfehler::Journal(_) => "Papierjournal nicht verfügbar. Journalstatus prüfen.",
        Pilotfehler::Halt(Haltgrund::StornoprobeAusgefuehrt) => {
            "Die Stornoprobe wurde ausgeführt. Papierjournal prüfen."
        }
        Pilotfehler::Halt(Haltgrund::FuellprobeTeilfuellung) => {
            "Teilfüllung belegt. Papierprobe angehalten. Rufe den lesenden Wiederanlauf auf."
        }
        Pilotfehler::Halt(Haltgrund::FuellprobeStornoUnbestaetigt) => {
            "Die Restorder könnte noch offen sein. Prüfe sie im IBKR Client Portal."
        }
        Pilotfehler::Halt(_) => "Papierprobe ungeklärt. Wiederanlauf aufrufen.",
    }
}

fn schritt(zustand: AuftragsZustand, args: &[&str]) -> &'static str {
    let wiederanlauf = args == ["ibkr", "papier", "probe", "wiederanlauf"];
    match zustand {
        AuftragsZustand::Storniert if wiederanlauf => {
            "Storno im lesenden Wiederanlauf belegt. Prüfe den Haltstatus."
        }
        AuftragsZustand::Gefuellt if wiederanlauf => {
            "Füllung im lesenden Wiederanlauf belegt. Prüfe den Haltstatus."
        }
        AuftragsZustand::Storniert
            if matches!(args, ["ibkr", "papier", "probe", "fuellung", ..]) =>
        {
            "Nicht gefüllt. Storno belegt. Prüfe den Probenbeleg."
        }
        AuftragsZustand::Storniert => "Storno im Papierjournal belegt. Prüfe den Probenbeleg.",
        AuftragsZustand::Gefuellt => "Füllung im Papierjournal belegt. Prüfe die Ausführung.",
        AuftragsZustand::Teilgefuellt => "Teilfüllung belegt. Rufe den lesenden Wiederanlauf auf.",
        AuftragsZustand::Gesendet | AuftragsZustand::Unbekannt | AuftragsZustand::Angenommen => {
            "Die Probe ist noch nicht abgeschlossen. Rufe den lesenden Wiederanlauf auf."
        }
        AuftragsZustand::Reserviert => {
            "Die Probe ist reserviert. Rufe den lesenden Wiederanlauf auf."
        }
        AuftragsZustand::Verworfen => {
            "Ungesendete Reservierung freigegeben. Prüfe den Probenstand."
        }
        AuftragsZustand::Abgelehnt => "Der Broker hat die Probe abgelehnt. Prüfe den Probenbeleg.",
        AuftragsZustand::Verfallen => "Die Probe ist verfallen. Prüfe den Probenbeleg.",
        AuftragsZustand::Alt => "Der frühere Auftrag ist abgeschlossen. Prüfe den Probenbeleg.",
    }
}

fn echtlauf(nur_lesen: bool) -> ExitCode {
    use depot_journal::freigaben::abnahme;
    let Ok(wurzel) = std::env::current_dir() else {
        return ExitCode::FAILURE;
    };
    let neu = || depot_sammler::jetzt().and_then(|jetzt| abnahme::ziel(&wurzel, jetzt).ok());
    let ziel = if nur_lesen { None } else { neu() };
    match depot_auftrag::echtbroker::lauf(
        &wurzel.join("daten"),
        ziel.as_ref().map(abnahme::Ziel::stand),
        &|| {
            ziel.as_ref().is_some_and(|alt| {
                depot_sammler::jetzt().is_some_and(|zeit| abnahme::unveraendert(&wurzel, zeit, alt))
            })
        },
    ) {
        Ok(text) => {
            println!("[IBKR-Echt] {text}");
            ExitCode::SUCCESS
        }
        Err(text) => {
            eprintln!("[IBKR-Echt] {text}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    if args == ["ibkr", "echt", "schutzabgleich"] {
        let Ok(wurzel) = std::env::current_dir() else {
            return ExitCode::FAILURE;
        };
        return match depot_auftrag::echtbroker::schutzabgleich(&wurzel.join("daten")) {
            Ok(text) => {
                println!("[IBKR-Echt] {text}");
                ExitCode::SUCCESS
            }
            Err(text) => {
                eprintln!("[IBKR-Echt] {text}");
                ExitCode::FAILURE
            }
        };
    }
    if args == ["ibkr", "echt", "automatik"] || args == ["ibkr", "echt", "wiederanlauf"] {
        return echtlauf(args.last() == Some(&"wiederanlauf"));
    }
    let ergebnis = std::env::current_dir()
        .map_err(|_| "Projektordner nicht verfügbar.")
        .and_then(|wurzel| ausfuehren(&wurzel, &args));
    match ergebnis {
        Ok(zustand) => {
            println!("[IBKR-Papier] {}", schritt(zustand, &args));
            ExitCode::SUCCESS
        }
        Err(grund) => {
            eprintln!("[IBKR-Papier] {grund}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_nimmt_nur_ausdruecklich_bestaetigte_papierproben_an() {
        let wurzel = Path::new("unerreichbarer-projektordner");
        assert_eq!(
            ausfuehren(
                wurzel,
                &[
                    "ibkr",
                    "papier",
                    "probe",
                    "storno",
                    "DE0007164600",
                    "1",
                    "25000"
                ]
            ),
            Err(AUFRUF)
        );
        assert_eq!(
            ausfuehren(wurzel, &["ibkr", "echt", "probe", "wiederanlauf"]),
            Err(AUFRUF)
        );
    }

    #[test]
    fn unzulaessige_order_bleibt_vor_dem_kontozugriff_gesperrt() {
        assert_eq!(
            ausfuehren(
                Path::new("unerreichbarer-projektordner"),
                &[
                    "ibkr",
                    "papier",
                    "probe",
                    "fuellung",
                    "DE0007164600",
                    "1",
                    "100",
                    "--papier-bestaetigt"
                ]
            ),
            Err("Die Probe überschreitet die Grenzen des Papierprofils.")
        );
    }
}
