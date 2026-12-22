# BypaxDPI changes to SpoofDPI

This directory contains a **modified version** of [SpoofDPI](https://github.com/xvzc/SpoofDPI) v1.5.3
(upstream commit `f31018f0a346004eedf99f761a186165cb4e8ae5`), licensed under the
**Apache License, Version 2.0** (see [`LICENSE`](LICENSE)).

Per Section 4 of the Apache License, this file states that the software has been changed.
Upstream copyright, license and attribution notices are retained. Every source file that was
changed or added by the BypaxDPI project begins with a line
`// Modified by the BypaxDPI project: ...`; files without that line are unchanged from upstream.
The authoritative record is those per-file notices plus the git history of this repository.

The built binary is distributed by BypaxDPI as `bypax-proxy`. It is **not** the official SpoofDPI
release and is not endorsed by the SpoofDPI authors. BypaxDPI's own code is MIT-licensed
(see the repository `LICENSE`); this modified engine keeps the Apache-2.0 license.

## Summary of changes (BypaxDPI project)

### Smart strategy ("Akıllı Seçici", `--https-auto`)
- `internal/desync/ladder.go` (new), `internal/desync/tls.go`: per-site strategy ladder. Starts with the
  lightest split (SNI), falls back to the configured chunk size and then to chunk 1 when the server does
  not answer; the next strategy races on a fresh connection and the first reply wins; remembers what works
  per host and, when two sites need the same fallback, for the whole network (forgotten after 30 min unconfirmed).
- `internal/config/cli.go`, `internal/config/types.go`: new flag `--https-auto` (`HTTPSOptions.Auto`).
- `internal/server/http/handler_https.go`, `internal/server/socks5/handler_connect.go`,
  `internal/server/tun/handler_tcp.go`: handlers use the ladder and forward the first response bytes.

### Connection reliability
- `internal/netutil/hedge.go` (new), `internal/netutil/dial.go`, `internal/dns/https.go`: hedged dialing
  (a parallel second SYN if no connection within 350 ms, up to 3 attempts).
- `internal/dns/client.go`: optional DNS cache (`--dns-cache`, record TTL capped at 5 min).
- `internal/dns/lookup.go` (new): DNS-over-HTTPS fallback chain (1.1.1.1, 8.8.8.8, 9.9.9.9); never falls back to the system resolver.
- `cmd/spoofdpi/main.go`: faster headless start-up (removed fixed start-up delays).

### Security hardening
- `internal/netutil/job_validate.go` (new), `internal/netutil/network_job.go`: network-job commands read from the
  state file are accepted only if they match a strict allow-list of `netsh interface ipv4 ...` patterns touching
  the BypaxTUN adapter; state file permissions 0600.

### Additional commands and test tooling
- `cmd/spoofdpi/probe.go`, `cmd/spoofdpi/verify.go` (new, Windows): `bypax-proxy probe` / `bypax-proxy verify`.
- `internal/nettest/dpisim/` (new): DPI simulator and shared hostile-network test suite; tests in
  `internal/server/http/` and `internal/server/socks5/`.
- Tests for the new code (`*_test.go`).

### Earlier BypaxDPI changes
- Windows TUN mode (Wintun) and TUN handlers under `internal/server/tun/`, platform-specific network
  helpers, config parsing/validation and connection helper changes (`internal/netutil/conn*.go`,
  `internal/config/parse.go`, `internal/config/validate.go`). See the per-file notices and git history.

### Dependencies
- `go.mod`: `github.com/jackpal/gateway` is now a direct dependency (was indirect). No new third-party modules.

### LAN client filter (open-proxy protection)
- `internal/netutil/clientfilter.go` (new), `internal/server/http/http.go`, `internal/server/socks5/socks5.go`:
  when the proxy listens on all interfaces (LAN sharing), connections from public (non-loopback, non-private,
  non-link-local) addresses are closed immediately.
