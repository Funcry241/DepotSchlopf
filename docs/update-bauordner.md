# Update bricht bei serde_core ab

Wenn Clippy im Update-Protokoll eine fehlende Datei unter
`bau-update\debug\build\serde_core-…\out\private.rs` meldet, kann Cargo
einen unvollständigen Bauordner weiterverwenden. Der abgelehnte Stand
wurde nicht eingespielt.

Warte, bis kein Update und keine Prüfung mehr läuft. Öffne PowerShell im
Projektordner und übernimm den genauen Pfad **bis einschließlich bau-update**
aus dem Fehler des aktuellen Laufs. Ersetze den Beispielpfad unten.

```powershell
$bau = 'C:\Beispiel\depotschlopf-0123456789abcdef\bau-update'
if ((Split-Path -Leaf $bau) -ne 'bau-update' -or !(Test-Path -LiteralPath $bau -PathType Container)) {
    throw 'Bitte den Bauordner aus dem Protokoll prüfen.'
}
cargo clean --target-dir "$bau" -p serde_core
if ($LASTEXITCODE -eq 0) { .\run.cmd update }
```

Cargo entfernt nur die Bauprodukte dieses Pakets im angegebenen Ziel.
Das Update führt die vollständige Prüfung erneut aus. Wenn der Fehler
wiederkehrt, bewahre das neue Protokoll auf und prüfe, ob während des
Baus ein anderes Programm den temporären Ordner bereinigt.
