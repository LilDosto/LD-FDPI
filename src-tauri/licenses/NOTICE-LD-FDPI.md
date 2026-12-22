# LD FDPI Changes to SpoofDPI 1.5.3

This directory (`engine-spoofdpi/`) contains the modified **SpoofDPI v1.5.3** source tree (Apache-2.0 License) staged for LD FDPI Phase 2 & Phase 3 builds, incorporating BypaxDPI's adaptive strategy ladder (`--https-auto`), hedged TCP dialing (`DialHedged`), DoH fallback chain + `--dns-cache`, LAN client peer filter (`clientfilter.go`), `dpisim` hostile DPI test suite, and Wintun TUN mode.

## Additional LD FDPI Hardening & Bug Fixes
- `internal/server/tun/tun_net_windows.go`:
  - Fixed `ipv4Pattern` regex bug (`\x08` literal backspace bytes replaced with `\b`) so `physicalDNSServers()` captures physical adapter DNS IPs and creates `/32` bypass-prevention routes cleanly.
  - Moved TUN state file from `%TEMP%` to `%LOCALAPPDATA%\LD-FDPI\ld-fdpi-tun.state`.
  - Renamed TUN adapter from `BypaxTUN` to `LD-TUN`.
  - Resolved `netsh.exe` via `%SystemRoot%\System32\netsh.exe`.
- `internal/netutil/job_validate.go`:
  - Updated Windows job allowlist to permit `LD-TUN` (and legacy `BypaxTUN` cleanup).
- `internal/executil/executil.go`:
  - Resolves bare `netsh` execution on Windows to `%SystemRoot%\System32\netsh.exe`.
