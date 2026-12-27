@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
rem Autostart und daten\DepotSchlopf.vbs setzen DEPOTSCHLOPF_TRAY.
rem Beim bisherigen Doppelklick nur den Start ohne sichtbare Konsole uebergeben.
rem --konsole bleibt als ausdruecklicher Diagnoseweg verfuegbar.
set "DEPOT_START_ARG="
if /i "%~1"=="--konsole" goto konsole
if /i "%~1"=="--ohne-browser" set "DEPOT_START_ARG=--ohne-browser"
if not "%~1"=="" if not defined DEPOT_START_ARG exit /b 1
if "%DEPOTSCHLOPF_TRAY%"=="1" goto waechter
set "DEPOTSCHLOPF_TRAY=1"
set "DEPOTSCHLOPF_DIREKT=1"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -Command "$ErrorActionPreference='Stop'; $p=[Diagnostics.ProcessStartInfo]::new(); $p.FileName=[IO.Path]::Combine([Environment]::SystemDirectory,'cmd.exe'); $p.Arguments='/d /v:off /c .\DepotSchlopf.cmd '+$env:DEPOT_START_ARG; $p.WorkingDirectory=[Environment]::CurrentDirectory; $p.UseShellExecute=$false; $p.CreateNoWindow=$true; $null=[Diagnostics.Process]::Start($p)"
if not errorlevel 1 exit /b 0
echo [DepotSchlopf] Hintergrundstart fehlgeschlagen. Diagnose in dieser Konsole.
:konsole
set "DEPOTSCHLOPF_TRAY="
set "DEPOTSCHLOPF_DIREKT="
title DepotSchlopf - Diagnose
:waechter
rem Den geprueften Programmstand oder Cargo wie bisher verwenden. Der
rem Klammerblock bleibt auch bei einem Update der laufenden CMD vollstaendig.
set "FEHLERHINWEIS=Add-Type -AssemblyName System.Windows.Forms; [void][Windows.Forms.MessageBox]::Show('Start fehlgeschlagen. Bitte daten\start.log pruefen oder DepotSchlopf.cmd --konsole aufrufen.', 'DepotSchlopf')"
set "PRUEFE_BAUM=$ErrorActionPreference='Stop'; try { if (Test-Path -LiteralPath 'daten/update_offen.txt') { exit 2 }; $status=git status --porcelain; if ($LASTEXITCODE -ne 0 -or $status) { exit 2 }; $baum=git rev-parse --verify 'HEAD^{tree}'; if ($LASTEXITCODE -ne 0 -or $baum -cnotmatch '^(?:[0-9a-f]{40}|[0-9a-f]{64})$') { exit 2 }; if (('geprueft-v1;'+$baum) -cnotin (Get-Content -LiteralPath 'daten/geprueft.txt')) { exit 2 };"
set "PRUEFE_STAND=$name=$baum.Substring(0,16); if ((Get-Content -Raw -LiteralPath 'daten/programm/aktuell.txt').Trim() -cne $name) { exit 2 }; $ordner=Join-Path 'daten/programm' $name; $stand=@(Get-Content -LiteralPath (Join-Path $ordner 'stand.txt')); $programme=@('depot_waechter','depot_dienst','depot_sammler','depot_berater'); if ($stand[0] -ceq 'programm-v2') { $programme+='depot_auftrag' } elseif ($stand[0] -cne 'programm-v1') { exit 2 }; if ($stand.Count -ne ($programme.Count+2) -or $stand[1] -cne ('baum='+$baum)) { exit 2 };"
set "PRUEFE_DATEIEN=for ($i=0; $i -lt $programme.Count; $i++) { $programm=$programme[$i]; $m=[regex]::Match($stand[$i+2],('^'+$programm+'=([0-9a-f]{64})$')); if (!$m.Success) { exit 2 }; $pfad=Join-Path $ordner ($programm+'.exe'); if ((Get-FileHash -LiteralPath $pfad -Algorithm SHA256).Hash -ne $m.Groups[1].Value) { exit 2 } }; $waechter=(Resolve-Path -LiteralPath (Join-Path $ordner 'depot_waechter.exe')).Path } catch { exit 2 };"
set "STARTE_WAECHTER=if ($env:DEPOT_START_ARG) { & $waechter $env:DEPOT_START_ARG } else { & $waechter }; if ($LASTEXITCODE -eq 0) { exit 0 }; exit 1"
(
    if exist "daten\programm\aktuell.txt" (
        "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "%PRUEFE_BAUM% %PRUEFE_STAND% %PRUEFE_DATEIEN% %STARTE_WAECHTER%"
        if not errorlevel 2 (
            if not errorlevel 1 exit /b 0
            if defined DEPOTSCHLOPF_DIREKT "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "%FEHLERHINWEIS%"
            if not defined DEPOTSCHLOPF_TRAY pause
            exit /b 1
        )
    )
    where cargo >nul 2>&1
    if errorlevel 1 (
        echo [DepotSchlopf] FEHLER: Rust fehlt. Bitte einmal von https://rustup.rs installieren. 1>&2
    ) else (
        cargo run --quiet -p depot_dienst --bin depot_waechter -- %DEPOT_START_ARG%
        if not errorlevel 1 exit /b 0
    )
    if defined DEPOTSCHLOPF_DIREKT "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -NonInteractive -Command "%FEHLERHINWEIS%"
    if not defined DEPOTSCHLOPF_TRAY pause
    exit /b 1
)
