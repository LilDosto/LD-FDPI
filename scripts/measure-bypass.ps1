<#
.SYNOPSIS
  Measures bypass success rate and TLS p50/p95 latency through LD FDPI (Proxy or direct Wintun TUN).
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts/measure-bypass.ps1 -Port 18080 -Count 20
  powershell -ExecutionPolicy Bypass -File scripts/measure-bypass.ps1 -Direct -Count 20
#>
param(
  [int]$Port = 18080,
  [int]$Count = 20,
  [switch]$Direct,
  [string[]]$Targets = @("https://discord.com", "https://www.cloudflare.com")
)

$curl = Join-Path $env:SystemRoot "System32\curl.exe"
if (-not (Test-Path $curl)) { Write-Error "System32 curl.exe not found"; exit 1 }

$results = @()
foreach ($url in $Targets) {
  $ok = 0
  $latencies = @()
  for ($i = 1; $i -le $Count; $i++) {
    $curlArgs = @("-4", "-sS", "-o", "NUL", "-w", "%{http_code} %{time_total}", "--max-time", "6")
    if ($Direct) {
      $curlArgs += @("--noproxy", "*")
    } else {
      $curlArgs += @("--proxy", "http://127.0.0.1:$Port")
    }
    $curlArgs += $url
    $out = & $curl @curlArgs 2>$null
    if ($LASTEXITCODE -eq 0 -and $out -match "^(\d+)\s+([0-9.,]+)") {
      $code = [int]$matches[1]
      $ms = [math]::Round([double]($matches[2] -replace ",", ".") * 1000, 1)
      if ($code -ge 200 -and $code -lt 500) {
        $ok++
        $latencies += $ms
      }
    }
  }
  $sorted = $latencies | Sort-Object
  $p50 = if ($sorted.Count -gt 0) { $sorted[[int]([math]::Floor(($sorted.Count - 1) * 0.5))] } else { 0 }
  $p95 = if ($sorted.Count -gt 0) { $sorted[[int]([math]::Floor(($sorted.Count - 1) * 0.95))] } else { 0 }
  $pct = [math]::Round(($ok * 100.0) / $Count, 1)
  $results += [pscustomobject]@{
    Mode = if ($Direct) { "TUN-Direct" } else { "Proxy:$Port" }
    Target = $url
    Success = "$ok/$Count ($pct%)"
    P50Ms = $p50
    P95Ms = $p95
  }
}

$results | Format-Table -AutoSize
