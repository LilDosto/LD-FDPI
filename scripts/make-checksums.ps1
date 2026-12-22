param(
  [string]$BundleDir = (Join-Path $env:LOCALAPPDATA "ld-fdpi-build\target\release\bundle\nsis"),
  [string]$OutFile = (Join-Path (Resolve-Path "$PSScriptRoot\..") "SHA256SUMS.txt")
)

$ErrorActionPreference = "Stop"
if (-not (Test-Path $BundleDir)) {
  throw "NSIS bundle directory not found: $BundleDir"
}

$files = Get-ChildItem $BundleDir -File |
  Where-Object { $_.Extension -in @(".exe", ".sig") } |
  Sort-Object Name

if (-not $files) {
  throw "No .exe or .sig files found under $BundleDir"
}

$lines = foreach ($file in $files) {
  $hash = (Get-FileHash $file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
  "$hash  $($file.Name)"
}

$content = ($lines -join "`n") + "`n"
[IO.File]::WriteAllText($OutFile, $content, (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Wrote $OutFile ($($files.Count) entries, UTF-8 LF):"
$lines | ForEach-Object { Write-Host "  $_" }
