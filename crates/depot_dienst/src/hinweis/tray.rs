//! Nur das lokale Windows-Symbol erhält die beiden anonymen Leitungen.
//! Weder im HTTP-Server noch im Dateisystem gibt es einen Beenden-Befehl.

use std::io::{self, BufRead, Write};
use std::path::Path;

use crate::autostart::{self, Stand};

fn zustand(wurzel: &Path) -> &'static str {
    match autostart::stand(wurzel) {
        Stand::An => "AN",
        Stand::Aus => "AUS",
        Stand::Fremd | Stand::NichtVerfuegbar | Stand::Veraltet { .. } => "PRUEFEN",
    }
}

/// Eine veraltete Menüanzeige darf weder eine andere Installation umstellen
/// noch einen zwischenzeitlich geänderten Eintrag entfernen.
fn befehl(wurzel: &Path, zeile: &str, beenden: &impl Fn() -> &'static str) -> &'static str {
    match zeile {
        "STATUS" => zustand(wurzel),
        "AN" if zustand(wurzel) == "AUS" && autostart::einrichten(wurzel).is_ok() => {
            zustand(wurzel)
        }
        "AUS" if zustand(wurzel) == "AN" && autostart::entfernen(wurzel).is_ok() => zustand(wurzel),
        "ENDE" => beenden(),
        _ => "PRUEFEN",
    }
}

fn bediene(
    wurzel: &Path,
    mut lesen: impl BufRead,
    mut schreiben: impl Write,
    beenden: &impl Fn() -> &'static str,
) -> io::Result<()> {
    let mut eingabe = String::new();
    loop {
        eingabe.clear();
        // Das Kind kennt nur vier kurze Wörter. EOF und abgeschnittene
        // Zeilen sind niemals die Zusage zum Beenden.
        if std::io::Read::take(&mut lesen, 16).read_line(&mut eingabe)? == 0 {
            return Ok(());
        }
        let zeile = eingabe
            .strip_suffix('\n')
            .ok_or(io::ErrorKind::InvalidData)?;
        let antwort = befehl(wurzel, zeile.strip_suffix('\r').unwrap_or(zeile), beenden);
        writeln!(schreiben, "{antwort}")?;
        schreiben.flush()?;
    }
}

#[cfg(windows)]
fn lauf(wurzel: &Path, beenden: &impl Fn() -> &'static str) -> io::Result<()> {
    let mut kind = super::tray_prozess(wurzel, SKRIPT)?;
    let eingang = kind.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let ausgang = kind.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let dialog = bediene(wurzel, io::BufReader::new(eingang), ausgang, beenden);
    // Die Oberfläche merkt das Ende des Dienstes selbst an der Leitung.
    // Auf keinen Fall einen anderen Dienst beenden oder übernehmen.
    kind.wait()?;
    dialog
}

#[cfg(windows)]
pub fn starten(wurzel: std::path::PathBuf, beenden: impl Fn() -> &'static str + Send + 'static) {
    std::thread::spawn(move || {
        for versuch in 0..3 {
            if versuch != 0 {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            let _ = lauf(&wurzel, &beenden);
            crate::waechter::start::melde(&wurzel, "Windows-Symbol nicht mehr verfügbar.");
        }
        // Der Autostart und Update-Neustarts bleiben auch im Fehlerfall
        // ohne Browser. Die Schaltwarte ist weiterhin manuell erreichbar.
        crate::waechter::start::melde(
            &wurzel,
            "Bitte Windows PowerShell und Windows Forms prüfen. Schaltwarte unter http://127.0.0.1:47410/",
        );
    });
}

// Es werden ausschließlich feste Adressen geöffnet. Der Pfad zum Protokoll
// kommt aus dem Arbeitsverzeichnis. Die Menüaktionen übertragen keine Pfade,
// Schlüssel, Kontodaten oder Shell-Befehle an den Dienst.
const SKRIPT: &str = r"
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
[Windows.Forms.Application]::EnableVisualStyles()
$besitzer = [Diagnostics.Process]::GetProcessById([int]$env:DEPOTSCHLOPF_DIENST_PID)
$null = $besitzer.Handle
$leser = [IO.StreamReader]::new([Console]::OpenStandardInput(), [Text.Encoding]::ASCII)
$script:antwort = $null
$anzeige = [Windows.Forms.NotifyIcon]::new()
$kontext = [Windows.Forms.ContextMenuStrip]::new()
$takt = [Windows.Forms.Timer]::new()
$bild = [Drawing.Bitmap]::new(32,32)
$stift = [Drawing.Graphics]::FromImage($bild)
$grund = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(15,44,67))
$akzent = [Drawing.SolidBrush]::new([Drawing.Color]::FromArgb(52,228,190))
$rand = [Drawing.Pen]::new([Drawing.Color]::FromArgb(214,245,249),2)
$symbol = $null
function Start-Seite([string]$ziel) {
    try {
        $info = [Diagnostics.ProcessStartInfo]::new($ziel)
        $info.UseShellExecute = $true
        $null = [Diagnostics.Process]::Start($info)
    } catch {
        $null = [Windows.Forms.MessageBox]::Show('Öffnen fehlgeschlagen. Schaltwarte unter http://127.0.0.1:47410/', 'DepotSchlopf')
    }
}
function Senden([string]$wort) {
    if ($script:wartet -or $besitzer.HasExited) { return }
    $script:wartet = $wort
    $auto.Enabled = $ende.Enabled = $false
    try {
        [Console]::WriteLine($wort)
        [Console]::Out.Flush()
        $script:antwort = $leser.ReadLineAsync()
        $takt.Interval = 100
    } catch { [Windows.Forms.Application]::ExitThread() }
}
try {
    $stift.SmoothingMode = 'AntiAlias'
    $stift.FillEllipse($grund,1,1,30,30)
    $stift.DrawEllipse($rand,1,1,30,30)
    $stift.SmoothingMode = 'None'
    $stift.FillRectangle([Drawing.Brushes]::White,8,17,4,6)
    $stift.FillRectangle([Drawing.Brushes]::White,14,12,4,11)
    $stift.FillRectangle($akzent,20,8,4,15)
    $symbol = [Drawing.Icon]::FromHandle($bild.GetHicon())
    $anzeige.Icon = $symbol
    $anzeige.Text = 'DepotSchlopf · Schaltwarte'
    $anzeige.ContextMenuStrip = $kontext
    $kopf = $kontext.Items.Add('DepotSchlopf')
    $kopf.Enabled = $false
    $null = $kontext.Items.Add('-')
    $seite = $kontext.Items.Add('Schaltwarte öffnen')
    $optionen = $kontext.Items.Add('Einstellungen')
    $auto = $optionen.DropDownItems.Add('Mit Windows starten')
    $protokoll = $kontext.Items.Add('Startprotokoll')
    $null = $kontext.Items.Add('-')
    $ende = $kontext.Items.Add('Kontrolliert beenden')
    $script:wartet = ''
    $seite.Add_Click({ Start-Seite 'http://127.0.0.1:47410/' })
    $einrichten = $optionen.DropDownItems.Add('Einrichtung öffnen')
    $einrichten.Add_Click({ Start-Seite 'http://127.0.0.1:47410/einrichtung' })
    $protokoll.Add_Click({
        $datei = [IO.Path]::Combine([Environment]::CurrentDirectory, 'daten', 'start.log')
        if ([IO.File]::Exists($datei)) {
            $editor = [IO.Path]::Combine([Environment]::SystemDirectory,'notepad.exe')
            try { $null = [Diagnostics.Process]::Start($editor, ([string][char]34 + $datei + [char]34)) }
            catch { $null = [Windows.Forms.MessageBox]::Show('Bitte daten\start.log im Projektordner öffnen.', 'DepotSchlopf') }
        } else { $null = [Windows.Forms.MessageBox]::Show('Noch kein Startprotokoll verfügbar.', 'DepotSchlopf') }
    })
    $kontext.Add_Opening({ Senden 'STATUS' })
    $auto.Add_Click({
        if ($auto.Checked) {
            if ([Windows.Forms.MessageBox]::Show('Autostart ausschalten und DepotSchlopf künftig von Hand starten?', 'DepotSchlopf', 'YesNo', 'Question', 'Button2') -eq 'Yes') {
                Senden 'AUS'
            }
        } else { Senden 'AN' }
    })
    $ende.Add_Click({
        if ([Windows.Forms.MessageBox]::Show('DepotSchlopf beenden? Bis zum nächsten Start laufen keine automatischen Aufgaben. Der Autostart bleibt unverändert.', 'DepotSchlopf', 'YesNo', 'Question', 'Button2') -eq 'Yes') {
            Senden 'ENDE'
        }
    })
    $anzeige.Add_MouseClick({
        if ($_.Button -eq [Windows.Forms.MouseButtons]::Left) { Start-Seite 'http://127.0.0.1:47410/' }
    })
    $takt.Add_Tick({
        if ($besitzer.HasExited) { [Windows.Forms.Application]::ExitThread(); return }
        if (!$script:wartet -or !$script:antwort.IsCompleted) { return }
        if ($script:antwort.IsFaulted) { [Windows.Forms.Application]::ExitThread(); return }
        $wert = $script:antwort.Result
        if ($null -eq $wert) { [Windows.Forms.Application]::ExitThread(); return }
        $script:antwort = $null
        $anlass = $script:wartet
        $script:wartet = ''
        $takt.Interval = 2000
        $ende.Enabled = $true
        if ($wert -eq 'AN' -or $wert -eq 'AUS') {
            $auto.Text = 'Mit Windows starten'
            $auto.Checked = ($wert -eq 'AN')
            $auto.Enabled = $true
        } elseif ($wert -eq 'PRUEFEN') {
            $auto.Checked = $false
            $auto.Text = 'Autostart in der Einrichtung prüfen'
            if ($anlass -ne 'STATUS') { Start-Seite 'http://127.0.0.1:47410/einrichtung#autostart' }
        } else {
            Senden 'STATUS'
            $text = 'Es läuft oder wartet noch ein Auftrag, eine Prüfung oder ein Dialog. Bitte nach Abschluss erneut versuchen.'
            if ($wert -eq 'START') { $text = 'Der Programmstand wird noch vorbereitet. Bitte nach Abschluss erneut versuchen.' }
            $null = [Windows.Forms.MessageBox]::Show($text, 'DepotSchlopf')
        }
    })
    $anzeige.Visible = $true
    Senden 'STATUS'
    $takt.Start()
    [Windows.Forms.Application]::Run()
} finally {
    $takt.Dispose()
    $anzeige.Visible = $false
    $anzeige.Dispose()
    $kontext.Dispose()
    if ($symbol) { $symbol.Dispose() }
    $rand.Dispose()
    $akzent.Dispose()
    $grund.Dispose()
    $stift.Dispose()
    $bild.Dispose()
    $leser.Dispose()
    $besitzer.Dispose()
}
";

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn nur_ein_vollstaendiger_befehl_kann_das_beenden_anfragen() -> io::Result<()> {
        let n = Cell::new(0_u32);
        let anfrage = || {
            n.set(n.get().saturating_add(1_u32));
            "BELEGT"
        };
        let mut aus = Vec::new();
        bediene(
            Path::new("."),
            &b"ENDE!\nende\nENDE\r\n"[..],
            &mut aus,
            &anfrage,
        )?;
        assert_eq!(aus, b"PRUEFEN\nPRUEFEN\nBELEGT\n");
        assert!(bediene(Path::new("."), &b"ENDE"[..], &mut aus, &anfrage).is_err());
        assert!(
            bediene(
                Path::new("."),
                &b"ENDE            \n"[..],
                &mut aus,
                &anfrage
            )
            .is_err()
        );
        assert_eq!(n.get(), 1);
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_baut_das_echte_menue_und_liest_die_leitung() -> io::Result<()> {
        // Derselbe Aufruf und dieselben Handler. Auf dem Prüfrechner kein
        // sichtbares Symbol, kein Browser, kein Autostart und kein Dienst.
        let probe = SKRIPT.replace("$anzeige.Visible = $true", "$anzeige.Visible = $false").replace(
            "[Windows.Forms.Application]::Run()",
            r"
            $uhr = [Diagnostics.Stopwatch]::StartNew()
            while ($script:wartet -and $uhr.Elapsed.TotalSeconds -lt 5) {
                [Windows.Forms.Application]::DoEvents()
                Start-Sleep -Milliseconds 20
            }
            if ($script:wartet -or !$auto.Checked -or !$ende.Enabled -or !$anzeige.Icon) { throw 'Menü' }
            ",
        );
        let mut kind = super::super::tray_prozess(&std::env::temp_dir(), &probe)?;
        let ausgang = kind.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let (melden, antwort) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let zeile = io::BufReader::new(ausgang).lines().next().transpose();
            let _ = melden.send(zeile);
        });
        let Ok(zeile) = antwort.recv_timeout(std::time::Duration::from_secs(30)) else {
            // Nur den eigens gestarteten PowerShell-Prüfprozess aufräumen.
            let _ = kind.kill();
            let _ = kind.wait();
            return Err(io::ErrorKind::TimedOut.into());
        };
        assert_eq!(zeile?.as_deref(), Some("STATUS"));
        kind.stdin
            .as_mut()
            .ok_or(io::ErrorKind::BrokenPipe)?
            .write_all(b"AN\n")?;
        assert!(kind.wait()?.success());
        Ok(())
    }

    #[test]
    fn symbol_oeffnet_nur_feste_lokale_seiten() {
        assert!(SKRIPT.contains("http://127.0.0.1:47410/einrichtung"));
        assert!(SKRIPT.contains("Kontrolliert beenden"));
        assert!(!SKRIPT.contains("Stop-Process"));
        assert!(!SKRIPT.contains("Invoke-Expression"));
    }
}
