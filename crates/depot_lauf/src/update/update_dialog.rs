//! Systemwerkzeuge für Update-Dialog, Platzprüfung und Prozessabbruch.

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

#[cfg(any(windows, test))]
#[derive(Clone, Copy)]
enum Werkzeug {
    Dialog,
    Pruefbaum(u32),
}

#[cfg(any(windows, test))]
fn systembefehl(wurzel: &std::path::Path, werkzeug: Werkzeug) -> Option<std::process::Command> {
    use std::process::Command;
    if !wurzel.is_absolute() {
        return None;
    }
    let system = wurzel.join("System32");
    let programm = match werkzeug {
        Werkzeug::Dialog => system
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe"),
        Werkzeug::Pruefbaum(0) => return None,
        Werkzeug::Pruefbaum(_) => system.join("taskkill.exe"),
    };
    let mut befehl = Command::new(programm);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        befehl.creation_flags(0x0800_0000);
    }
    if let Werkzeug::Pruefbaum(pid) = werkzeug {
        // Keine zusätzliche Shell im Abbruchpfad. Das Zeitlimit gilt direkt
        // dem Werkzeug, das den eigenen Prüfbaum beendet.
        befehl
            .current_dir(system)
            .args(["/PID", &pid.to_string(), "/T", "/F"]);
    }
    Some(befehl)
}

#[cfg(windows)]
fn windowsbefehl(werkzeug: Werkzeug) -> Option<std::process::Command> {
    let wurzel = std::env::var_os("SystemRoot")?;
    systembefehl(std::path::Path::new(&wurzel), werkzeug)
}

pub(super) fn frei(p: &std::path::Path) -> std::io::Result<u64> {
    use std::io;
    #[cfg(not(windows))]
    use std::process::Command;
    #[cfg(windows)]
    let aus = windowsbefehl(Werkzeug::Dialog)
        .ok_or_else(|| io::Error::other("Windows-Pfad fehlt"))?
        .env("DEPOT_BAUPFAD", p)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[IO.DriveInfo]::new([IO.Path]::GetPathRoot($env:DEPOT_BAUPFAD)).AvailableFreeSpace",
        ])
        .output()?;
    #[cfg(not(windows))]
    let aus = Command::new("/bin/df")
        .env("LC_ALL", "C")
        .arg("-Pk")
        .arg(p)
        .output()?;
    let text = String::from_utf8_lossy(&aus.stdout);
    #[cfg(windows)]
    let bytes = text.trim().parse::<u64>().ok();
    #[cfg(not(windows))]
    let bytes = text
        .lines()
        .nth(1)
        .and_then(|z| z.split_whitespace().nth(3))
        .and_then(|s| s.parse::<u64>().ok())
        .and_then(|n| n.checked_mul(1024));
    bytes
        .filter(|_| aus.status.success())
        .ok_or_else(|| io::Error::other("Freier Speicherplatz unbekannt"))
}

#[cfg(windows)]
pub(crate) fn pruefbaum_stoppen(pid: u32) -> Option<std::io::Result<std::process::Child>> {
    Some(windowsbefehl(Werkzeug::Pruefbaum(pid))?.spawn())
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
    let Some(mut befehl) = windowsbefehl(Werkzeug::Dialog) else {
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

#[cfg(test)]
#[test]
fn abbruch_startet_das_systemwerkzeug_direkt() -> std::io::Result<()> {
    let ort = std::env::current_dir()?.join("Windows mit Leerzeichen");
    let system = ort.join("System32");
    let stop = systembefehl(&ort, Werkzeug::Pruefbaum(12345))
        .ok_or_else(|| std::io::Error::other("Abbruchbefehl fehlt"))?;
    assert_eq!(stop.get_program(), system.join("taskkill.exe").as_os_str());
    assert_eq!(stop.get_current_dir(), Some(system.as_path()));
    assert_eq!(
        stop.get_args().collect::<Vec<_>>(),
        ["/PID", "12345", "/T", "/F"]
    );
    assert!(systembefehl(&ort, Werkzeug::Pruefbaum(0)).is_none());
    assert!(systembefehl(std::path::Path::new("relativ"), Werkzeug::Pruefbaum(1)).is_none());
    let dialog = systembefehl(&ort, Werkzeug::Dialog)
        .ok_or_else(|| std::io::Error::other("Dialog fehlt"))?;
    assert_eq!(
        dialog.get_program(),
        system
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe")
            .as_os_str()
    );
    Ok(())
}
