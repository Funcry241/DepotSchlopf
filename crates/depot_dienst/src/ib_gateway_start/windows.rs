//! Feste Windows-Aktionen. Der ausgewählte Pfad ist ein Datenwert und gelangt nicht in Befehlsquelltext.
use crate::papierdialog::powershell_dialog;
use std::process::Stdio;

const PRUEFUNG: &str = r"
function Test-Gateway([string]$name) {
    if ($name -notmatch '^[a-zA-Z]:\\' -or
        [IO.Path]::GetFileName($name) -ine 'ibgateway.exe') { return $false }
    $laufwerk = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($name))
    if ($laufwerk.DriveType -ne [IO.DriveType]::Fixed) { return $false }
    $datei = Get-Item -LiteralPath $name -Force
    if ($datei -isnot [IO.FileInfo]) { return $false }
    for ($teil = $datei; $null -ne $teil; ) {
        if (($teil.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) { return $false }
        if ($teil -is [IO.FileInfo]) { $teil = $teil.Directory } else { $teil = $teil.Parent }
    }
    return $true
}
";

pub(crate) fn waehlen() -> Result<Option<String>, String> {
    const DIALOG: &str = r"
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
Add-Type -AssemblyName System.Windows.Forms
$dialog = [System.Windows.Forms.OpenFileDialog]::new()
$fenster = [System.Windows.Forms.Form]::new()
$fenster.TopMost = $true
try {
    $dialog.Title = 'Lokales IB Gateway auswählen'
    $dialog.Filter = 'IB Gateway (ibgateway.exe)|ibgateway.exe'
    $dialog.CheckFileExists = $true
    if ($dialog.ShowDialog($fenster) -ne [System.Windows.Forms.DialogResult]::OK) { exit 2 }
    if (-not (Test-Gateway $dialog.FileName)) { exit 3 }
    [Console]::Write($dialog.FileName)
} finally {
    $dialog.Dispose()
    $fenster.Dispose()
}";
    let skript = format!("$ErrorActionPreference='Stop'\n{PRUEFUNG}\n{DIALOG}");
    let fehler =
        || "Wähle die Datei ibgateway.exe aus deiner lokalen Gateway-Installation.".to_owned();
    let ausgabe = powershell_dialog(&skript)
        .and_then(|mut befehl| befehl.stderr(Stdio::null()).output())
        .map_err(|_| fehler())?;
    match ausgabe.status.code() {
        Some(0) => String::from_utf8(ausgabe.stdout)
            .map(Some)
            .map_err(|_| fehler()),
        Some(2) => Ok(None),
        _ => Err(fehler()),
    }
}

pub(crate) fn starten(pfad: &str) -> Result<(), String> {
    const START: &str = r"
$name = $env:DEPOTSCHLOPF_GATEWAY_PROGRAMM
if (-not (Test-Gateway $name)) { exit 3 }
$sperre = [Threading.Mutex]::new($false, 'Local\DepotSchlopfIBGatewayStart')
try {
    if (-not $sperre.WaitOne(0)) { exit 0 }
    if ([Diagnostics.Process]::GetProcessesByName('ibgateway').Length -eq 0) {
        $start = [Diagnostics.ProcessStartInfo]::new()
        $start.FileName = $name
        $start.WorkingDirectory = [IO.Path]::GetDirectoryName($name)
        $start.UseShellExecute = $false
        $prozess = [Diagnostics.Process]::Start($start)
        $prozess.Dispose()
    }
    $sperre.ReleaseMutex()
} finally { $sperre.Dispose() }";
    let skript = format!("$ErrorActionPreference='Stop'\n{PRUEFUNG}\n{START}");
    let gestartet = powershell_dialog(&skript)
        .and_then(|mut befehl| {
            befehl
                .env("DEPOTSCHLOPF_GATEWAY_PROGRAMM", pfad)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
        })
        .is_ok_and(|status| status.success());
    if gestartet {
        Ok(())
    } else {
        Err("Prüfe in der Einrichtung, ob die gewählte ibgateway.exe noch auf dem lokalen Windows-Laufwerk liegt.".into())
    }
}

pub(crate) fn prozess_fehlt() -> bool {
    const PRUEFEN: &str = "$ErrorActionPreference='Stop'; if ([System.Diagnostics.Process]::GetProcessesByName('ibgateway').Length -eq 0) { exit 0 }; exit 2";
    powershell_dialog(PRUEFEN)
        .and_then(|mut befehl| befehl.stdout(Stdio::null()).stderr(Stdio::null()).status())
        .is_ok_and(|status| status.success())
}
