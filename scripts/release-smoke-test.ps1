<#
.SYNOPSIS
  Read-only installed-application verification for LD FDPI.
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File scripts/release-smoke-test.ps1 -Phase Install
  powershell -ExecutionPolicy Bypass -File scripts/release-smoke-test.ps1 -Phase State -State Disconnected
  powershell -ExecutionPolicy Bypass -File scripts/release-smoke-test.ps1 -Phase Uninstalled
#>
param(
  [ValidateSet("Install", "State", "Uninstalled")]
  [string]$Phase = "Install",
  [ValidateSet("Disconnected", "Connected-Normal", "Connected-Game")]
  [string]$State = "Disconnected",
  [string]$InstallDir = "$env:ProgramFiles\LD FDPI"
)

$ErrorActionPreference = "Stop"
$WintunSha256 = "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce"
$failures = 0

function Assert-Check($Name, [bool]$Condition, [string]$Detail = "") {
  if ($Condition) {
    Write-Host "PASS  $Name" -ForegroundColor Green
  } else {
    Write-Host "FAIL  $Name — $Detail" -ForegroundColor Red
    $script:failures++
  }
}

if ($Phase -eq "Install") {
  $exe = Join-Path $InstallDir "ld-fdpi.exe"
  $dll = Join-Path $InstallDir "wintun.dll"
  $notices = Join-Path $InstallDir "licenses\THIRD_PARTY_NOTICES.txt"
  Assert-Check "Main binary installed" (Test-Path $exe) $exe
  Assert-Check "Wintun DLL installed" (Test-Path $dll) $dll
  Assert-Check "Licenses resource installed" (Test-Path $notices) $notices

  if (Test-Path $dll) {
    $dllHash = (Get-FileHash $dll -Algorithm SHA256).Hash.ToLowerInvariant()
    Assert-Check "Wintun SHA-256 match" ($dllHash -eq $WintunSha256) $dllHash
    $sig = Get-AuthenticodeSignature $dll
    Assert-Check "Wintun Authenticode valid (WireGuard LLC)" ($sig.Status -eq "Valid" -and $sig.SignerCertificate.Subject -match "WireGuard") "$($sig.Status): $($sig.SignerCertificate.Subject)"
  }

  if (Test-Path $InstallDir) {
    $acl = Get-Acl $InstallDir
    $unsafe = $acl.Access | Where-Object {
      $_.IdentityReference -match "\\(Users|Everyone|Authenticated Users)$" -and
      $_.AccessControlType -eq "Allow" -and
      ($_.FileSystemRights.ToString() -match "Write|Modify|FullControl")
    }
    Assert-Check "Install dir NTFS ACLs non-writable by Users" ($unsafe.Count -eq 0) (($unsafe | ForEach-Object { $_.IdentityReference }) -join ", ")
  }

  $regPaths = @(
    "HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*",
    "HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\*"
  )
  $entry = Get-ItemProperty $regPaths -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like "*LD FDPI*" } | Select-Object -First 1
  Assert-Check "Uninstall registry entry present" ($null -ne $entry) "Missing DisplayName=LD FDPI"

  $taskXml = cmd /c "schtasks /query /tn LD_FDPI_AutoStart /xml 2>nul" | Out-String
  if ($taskXml.Trim()) {
    Assert-Check "Autostart XML points under Program Files" ($taskXml -like "*$InstallDir*") "Task path outside $InstallDir"
  } else {
    Write-Host "INFO  LD_FDPI_AutoStart task not currently registered (optional until enabled)."
  }
}

if ($Phase -eq "State") {
  $hkcu = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings"
  $winhttp = (& "$env:SystemRoot\System32\netsh.exe" winhttp show proxy | Out-String)
  $tun = Get-NetAdapter -Name "LD-TUN" -ErrorAction SilentlyContinue
  if ($State -eq "Disconnected") {
    $isLoopback = ($hkcu.ProxyEnable -eq 1 -and "$($hkcu.ProxyServer)" -like "127.0.0.1:*")
    Assert-Check "No stale loopback proxy when Disconnected" (-not $isLoopback) "ProxyEnable=$($hkcu.ProxyEnable) ProxyServer=$($hkcu.ProxyServer)"
    Assert-Check "No LD-TUN adapter when Disconnected" ($null -eq $tun) "LD-TUN still exists"
  } elseif ($State -eq "Connected-Normal") {
    Assert-Check "Loopback WinINet proxy active" ($hkcu.ProxyEnable -eq 1 -and "$($hkcu.ProxyServer)" -like "127.0.0.1:*") "ProxyServer=$($hkcu.ProxyServer)"
    Assert-Check "WinHTTP left direct in Normal mode" ($winhttp -match "Direct|Doğrudan|Dogrudan") $winhttp.Trim()
  } elseif ($State -eq "Connected-Game") {
    $tunOk = ($null -ne $tun -and $tun.Status -eq "Up")
    $winhttpProxy = -not ($winhttp -match "Direct|Doğrudan|Dogrudan")
    Assert-Check "Game mode active via Wintun TUN or WinHTTP fallback" ($tunOk -or $winhttpProxy) "TUN=$tunOk WinHTTP=$($winhttp.Trim())"
  }
}

if ($Phase -eq "Uninstalled") {
  Assert-Check "Install dir removed" (-not (Test-Path $InstallDir)) $InstallDir
  $prevEap = $ErrorActionPreference
  $ErrorActionPreference = "Continue"
  $taskExists = (& "$env:SystemRoot\System32\schtasks.exe" /query /tn LD_FDPI_AutoStart 2>&1 | Out-String)
  Assert-Check "Scheduled task removed" ($LASTEXITCODE -ne 0 -or $taskExists -match "ERROR|cannot find|bulamıyor") $taskExists.Trim()
  $fw = (& "$env:SystemRoot\System32\netsh.exe" advfirewall firewall show rule name="LD_FDPI_LAN_Proxy" 2>&1 | Out-String)
  $ErrorActionPreference = $prevEap
  Assert-Check "LAN firewall rule removed" ($fw -match "No rules|kural yok") $fw.Trim()
  $hkcu = Get-ItemProperty "HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings"
  Assert-Check "No leftover loopback proxy after uninstall" (-not ($hkcu.ProxyEnable -eq 1 -and "$($hkcu.ProxyServer)" -like "127.0.0.1:*")) "ProxyServer=$($hkcu.ProxyServer)"
}

if ($failures -gt 0) { exit 1 }
Write-Host "ALL SMOKE CHECKS PASSED ($Phase)" -ForegroundColor Cyan
