# Qwen-4-Kurzprobe: im DepotSchlopf-Ordner in einem NEUEN PowerShell-Fenster ausführen, danach Fenster schließen.
# Eigener Ollama auf Port 11439, nur lesend auf die Qwen-4-Testablage. Ändert nichts an Qwen 3.6 und am Nachtvergleich.
$ErrorActionPreference = 'Stop'
$modell = 'qwen4:35b-a3b-q4_K_M'
$sha = '2590105c1e3ff8b0af8a47323af2ad954b1d4d547ff93b56ec765f9967d397cd'
$d = Join-Path (Get-Location) 'daten'
$ablage = Join-Path $d 'lokal\qwen4-messung\eingang'
if (-not (Test-Path -LiteralPath $ablage)) { $ablage = Join-Path $d 'lokal\qwen4-messung\modelle' }
if (-not (Test-Path -LiteralPath $ablage)) { throw 'Keine Qwen-4-Testablage gefunden. Im DepotSchlopf-Ordner starten.' }
$tag = (Get-Content -Raw -LiteralPath (Join-Path $d 'lokal\ollama\laufzeit')).Trim()
$exe = Join-Path $d "lokal\ollama\$tag\ollama.exe"
$gpu = @(& nvidia-smi --query-gpu=name,uuid,memory.free --format=csv,noheader,nounits) | Where-Object { $_ -match 'P40' } | Select-Object -First 1
if (-not $gpu) { throw 'P40 nicht gefunden' }
$teile = $gpu -split ','
$uuid = $teile[1].Trim(); $frei = [int]$teile[2].Trim()
"Ollama $tag · P40 frei $frei MiB · Ablage $ablage"
if ($frei -lt 20480) { throw 'P40 belegt (unter 20 GB frei). Einige Minuten warten und erneut starten.' }
$env:CUDA_VISIBLE_DEVICES = $uuid; $env:OLLAMA_HOST = '127.0.0.1:11439'; $env:OLLAMA_MODELS = $ablage
$env:OLLAMA_NOPRUNE = '1'; $env:OLLAMA_NO_CLOUD = '1'; $env:OLLAMA_MAX_LOADED_MODELS = '1'; $env:OLLAMA_NUM_PARALLEL = '1'
$log = Join-Path $env:TEMP 'qwen4-probe.log'
$p = Start-Process -FilePath $exe -ArgumentList 'serve' -PassThru -WindowStyle Hidden -RedirectStandardError $log -RedirectStandardOutput "$log.out"
$u = 'http://127.0.0.1:11439'
try {
    $da = $false
    for ($i = 0; $i -lt 30 -and -not $da; $i++) { try { Invoke-RestMethod "$u/api/version" | Out-Null; $da = $true } catch { Start-Sleep 1 } }
    if (-not $da) { throw 'Ollama startet nicht' }
    $m = @((Invoke-RestMethod "$u/api/tags").models | Where-Object { $_.name -eq $modell })
    if ($m.Count -ne 1 -or $m[0].digest -ne $sha) { throw 'Qwen 4 fehlt oder falscher Abdruck' }
    'Qwen 4 gefunden, Abdruck passt. Laden dauert einige Minuten ...'
    $body = @{ model = $modell; stream = $false; think = $false; keep_alive = '2m'
        options = @{ num_ctx = 4096; num_predict = 40 }
        messages = @(@{ role = 'user'; content = 'Antworte nur mit {"code":"ok"}.' }) } | ConvertTo-Json -Depth 5
    $uhr = [Diagnostics.Stopwatch]::StartNew()
    $r = Invoke-RestMethod "$u/api/chat" -Method Post -ContentType 'application/json' -Body $body -TimeoutSec 1200
    $ps = @((Invoke-RestMethod "$u/api/ps").models)[0]
    $tps = if ($r.eval_duration -gt 0) { [math]::Round($r.eval_count / ($r.eval_duration / 1e9), 1) } else { 0 }
    "ERFOLG · Antwort: $($r.message.content.Trim()) · Laden $([math]::Round($r.load_duration / 1e9)) s · gesamt $([math]::Round($uhr.Elapsed.TotalSeconds)) s · $tps Token/s · GPU $([math]::Round($ps.size_vram / 1GB, 1)) von $([math]::Round($ps.size / 1GB, 1)) GB"
} catch {
    "FEHLER · $($_.Exception.Message)"
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 15 }
} finally {
    try { Invoke-RestMethod "$u/api/generate" -Method Post -ContentType 'application/json' -Body (@{ model = $modell; keep_alive = 0 } | ConvertTo-Json) | Out-Null } catch {}
    & taskkill /PID $p.Id /T /F | Out-Null
    'Probe-Ollama beendet.'
}
