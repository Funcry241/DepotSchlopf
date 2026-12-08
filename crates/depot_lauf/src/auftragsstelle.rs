//! Einziger direkter Start der geprüften Auftragsstelle für die Papierprobe.

use std::path::Path;
use std::process::ExitCode;

pub(super) fn starten<'a>(wurzel: &Path, args: impl Iterator<Item = &'a String>) -> ExitCode {
    let Ok(exe) = depot_journal::programmbeleg::aktives_auftragsprogramm(&wurzel.join("daten"))
    else {
        eprintln!("[IBKR-Papier] Der aktive, geprüfte Stand enthält keine belegte Auftragsstelle.");
        return ExitCode::FAILURE;
    };
    match std::process::Command::new(exe)
        .current_dir(wurzel)
        .args(["ibkr", "papier", "probe"])
        .args(args)
        .status()
    {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(_) | Err(_) => ExitCode::FAILURE,
    }
}
