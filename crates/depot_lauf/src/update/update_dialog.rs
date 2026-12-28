//! Bestätigung eines Updates mit geändertem Cargo.lock am Windows-Desktop.

#[cfg_attr(
    not(any(windows, test)),
    allow(dead_code, reason = "Nur der Windows-Dialog erzeugt Ja und Nein")
)]
#[derive(Debug)]
pub(super) enum Freigabe {
    Ja,
    Nein,
    NichtVerfuegbar,
}

#[cfg(windows)]
fn powershell() -> Option<std::process::Command> {
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    let system = PathBuf::from(std::env::var_os("SystemRoot")?);
    if !system.is_absolute() {
        return None;
    }
    let mut befehl = Command::new(
        system
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe"),
    );
    befehl.creation_flags(0x0800_0000);
    Some(befehl)
}

#[cfg(windows)]
pub(crate) fn pruefbaum_stoppen(pid: u32) -> Option<std::io::Result<std::process::Child>> {
    // Nur eine Prozessnummer aus dem laufenden Kind. Keine Eingaben aus dem Projekt.
    let mut befehl = powershell()?;
    Some(befehl.args(["-NoProfile", "-NonInteractive", "-Command",
        r#"$ErrorActionPreference='Stop'; & "$env:SystemRoot\System32\taskkill.exe" /PID $env:DEPOTSCHLOPF_PRUEFKIND /T /F; exit $LASTEXITCODE"#])
        .env("DEPOTSCHLOPF_PRUEFKIND", pid.to_string())
        .spawn())
}

#[cfg(windows)]
pub(super) fn bestaetigen(text: &str) -> Freigabe {
    const DIALOG: &str = "
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
$wahl = [System.Windows.Forms.MessageBox]::Show(
    $env:DEPOTSCHLOPF_UPDATE_DIALOG, 'DepotSchlopf - Update', 'YesNoCancel', 'Question', 'Button2', 'DefaultDesktopOnly')
if ($wahl -eq [System.Windows.Forms.DialogResult]::Yes) { exit 0 }
if ($wahl -eq [System.Windows.Forms.DialogResult]::No -or $wahl -eq [System.Windows.Forms.DialogResult]::Cancel) { exit 2 }
exit 1
";
    let Some(mut befehl) = powershell() else {
        return Freigabe::NichtVerfuegbar;
    };
    let status = befehl
        .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", DIALOG])
        .env("DEPOTSCHLOPF_UPDATE_DIALOG", text)
        .status();
    match status.ok().and_then(|status| status.code()) {
        Some(0) => Freigabe::Ja,
        Some(2) => Freigabe::Nein,
        _ => Freigabe::NichtVerfuegbar,
    }
}

#[cfg(not(windows))]
pub(super) fn bestaetigen(_text: &str) -> Freigabe {
    Freigabe::NichtVerfuegbar
}
