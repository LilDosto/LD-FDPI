/**
 * Pure engine helpers — no DOM, no Tauri imports, so they can be unit-tested in Node
 * and reused by both the UI and the verification suite.
 *
 * These MUST stay byte-for-byte compatible with `src-tauri/src/engine.rs`.
 */

/** Patched Windows build of SpoofDPI shipped as the sidecar. */
export const SPOOFDPI_VERSION = "1.5.3";

/**
 * DoH providers using IP-based URLs valid against TLS IP SANs.
 */
export const DOH_PROVIDERS = [
  { id: "cloudflare", name: "Cloudflare", ipv4: "1.1.1.1", url: "https://1.1.1.1/dns-query" },
  { id: "google", name: "Google", ipv4: "8.8.8.8", url: "https://8.8.8.8/dns-query" },
  { id: "adguard", name: "AdGuard", ipv4: "94.140.14.14", url: "https://94.140.14.14/dns-query" },
];

export function getDohIpv4(provider) {
  return DOH_PROVIDERS.find((p) => p.id === provider)?.ipv4 ?? "1.1.1.1";
}

export function getDohUrl(provider) {
  return DOH_PROVIDERS.find((p) => p.id === provider)?.url ?? DOH_PROVIDERS[0].url;
}

/**
 * Chunk size mapping for SpoofDPI 1.5.3 `--https-chunk-size`:
 *   0 (Turbo)    => 1-byte SNI split
 *   1 (Balanced) => chosen chunk (default 4)
 *   2 (Strong)   => 2-byte chunks
 */
export function windowSizeFor(config = {}) {
  const mode = Number(config.bypassMode) || 0;
  const chunk = Math.min(64, Math.max(1, Number(config.chunkSize) || 4));
  if (mode === 0) return 1;
  if (mode === 1) return chunk;
  return 1;
}

/** Exact argv for SpoofDPI 1.5.3 (must match `engine.rs::build_spoofdpi_args`). */
export function buildSpoofDpiArgs(config = {}) {
  const lan = Boolean(config.lanSharing);
  const mode = Number(config.bypassMode) || 0;
  const port = Number(config.proxyPort) || 8080;
  const bindAddr = lan ? "0.0.0.0" : "127.0.0.1";
  const splitMode = mode === 0 ? "sni" : "chunk";
  const args = [
    "--clean",
    "--no-tui",
    "--silent",
    "--listen-addr",
    `${bindAddr}:${port}`,
    "--dns-mode",
    "doh",
    "--dns-https-url",
    getDohUrl(config.dohProvider),
    "--dns-cache",
    "--dns-qtype",
    "ipv4",
  ];
  if (mode === 1) {
    args.push("--https-auto");
  }
  args.push(
    "--https-split-mode",
    splitMode,
    "--https-chunk-size",
    String(windowSizeFor(config)),
    "--timeout",
    "8000"
  );
  return args;
}

/** PAC script served by `pac_server.rs` (kept identical on purpose). */
export function generatePacScript(localIp = "192.168.1.42", proxyPort = 8080) {
  return `function FindProxyForURL(url, host) {
  // Fast string/subnet checks only: no dnsResolve/isInNet per request.
  if (isPlainHostName(host) || shExpMatch(host, "*.local") ||
      shExpMatch(host, "*.localhost") || shExpMatch(host, "*.internal")) {
    return "DIRECT";
  }
  if (/^\\d{1,3}\\.\\d{1,3}\\.\\d{1,3}\\.\\d{1,3}$/.test(host)) {
    var parts = host.split(".");
    var a = parseInt(parts[0], 10);
    var b = parseInt(parts[1], 10);
    if (a === 127 || a === 10 || (a === 192 && b === 168) ||
        (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31)) {
      return "DIRECT";
    }
  }
  // OS connectivity checks, bulk Windows updates & captive portal / eduroam stay DIRECT.
  if (shExpMatch(host, "*.msftconnecttest.com") || host === "ipv6.msftconnecttest.com" ||
      shExpMatch(host, "*.msftncsi.com") || shExpMatch(host, "*.windowsupdate.com") ||
      shExpMatch(host, "*.delivery.mp.microsoft.com") ||
      host === "connectivitycheck.gstatic.com" || host === "connectivitycheck.android.com" ||
      host === "clients3.google.com" || host === "play.googleapis.com" ||
      host === "captive.apple.com" || host === "gsp1.apple.com" ||
      host === "connectivitycheck.samsung.com" ||
      shExpMatch(host, "*.edu") || shExpMatch(host, "*.edu.tr") ||
      shExpMatch(host, "*.ac.uk") || shExpMatch(host, "eduroam.org") ||
      shExpMatch(host, "*.eduroam.org")) {
    return "DIRECT";
  }
  return "PROXY ${localIp}:${proxyPort}; DIRECT";
}
`;
}

/**
 * Real Tauri v2 detection. Tauri always injects `window.__TAURI_INTERNALS__`
 * (with `.invoke`) into the webview; a plain browser has neither.
 */
export function isTauriRuntime() {
  return (
    typeof window !== "undefined" &&
    typeof window.__TAURI_INTERNALS__ === "object" &&
    window.__TAURI_INTERNALS__ !== null &&
    typeof window.__TAURI_INTERNALS__.invoke === "function"
  );
}
