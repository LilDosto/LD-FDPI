<#
.SYNOPSIS
  Fires parallel burst HTTP/1.1 requests via curl -K through LD FDPI (Proxy or direct TUN) to detect stalls (>1500ms).
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts/stall-test.ps1 -Port 18080 -Total 60 -ParallelMax 10
  powershell -ExecutionPolicy Bypass -File scripts/stall-test.ps1 -Direct -Total 60
#>
param(
  [int]$Port = 18080,
  [int]$Total = 60,
  [int]$ParallelMax = 10,
  [switch]$Direct,
  [string]$Url = "https://discord.com/robots.txt"
)

$curl = Join-Path $env:SystemRoot "System32\curl.exe"
if (-not (Test-Path $curl)) { Write-Error "System32 curl.exe not found"; exit 1 }

$cfgPath = Join-Path $env:TEMP ("ld-fdpi-stall-{0}.cfg" -f $PID)
$lines = New-Object System.Collections.Generic.List[string]
$lines.Add("parallel")
$lines.Add("parallel-max = $ParallelMax")
for ($i = 1; $i -le $Total; $i++) {
  $lines.Add("url = `"$Url`"")
  $lines.Add("ipv4")
  $lines.Add("silent")
  $lines.Add("show-error")
  $lines.Add("http1.1")
  $lines.Add("header = `"Connection: close`"")
  $lines.Add("max-time = 6")
  $lines.Add("output = `"NUL`"")
  $lines.Add("write-out = `"%{http_code} %{time_total}\n`"")
  if ($Direct) {
    $lines.Add("noproxy = `"*`"")
  } else {
    $lines.Add("proxy = `"http://127.0.0.1:$Port`"")
  }
  $lines.Add("next")
}
[System.IO.File]::WriteAllLines($cfgPath, $lines, (New-Object System.Text.UTF8Encoding($false)))

$rawOut = & $curl -K $cfgPath 2>$null
Remove-Item $cfgPath -Force -ErrorAction SilentlyContinue

$ok = 0; $slow = 0; $err = 0; $latencies = @()
foreach ($line in $rawOut) {
  if ($line -match "^(\d+)\s+([0-9.,]+)" -and [int]$matches[1] -ge 200) {
    $ms = [math]::Round([double]($matches[2] -replace ",", ".") * 1000, 1)
    $latencies += $ms
    if ($ms -gt 1500) { $slow++ } else { $ok++ }
  } elseif (-not [string]::IsNullOrWhiteSpace($line)) {
    $err++
  }
}

$sorted = $latencies | Sort-Object
$p50 = if ($sorted.Count -gt 0) { $sorted[[int]([math]::Floor(($sorted.Count - 1) * 0.5))] } else { 0 }
$p95 = if ($sorted.Count -gt 0) { $sorted[[int]([math]::Floor(($sorted.Count - 1) * 0.95))] } else { 0 }
$modeLabel = if ($Direct) { "TUN-DIRECT" } else { "PROXY:$Port" }
Write-Output ("MODE={0} TOTAL={1} OK={2} SLOW(>1500ms)={3} ERR={4} P50={5}ms P95={6}ms" -f $modeLabel, $Total, $ok, $slow, $err, $p50, $p95)
