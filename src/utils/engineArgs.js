/**
 * Pure engine helpers — no DOM, no Tauri imports, so they can be unit-tested in Node
 * and reused by both the UI and the verification suite.
 *
 * These MUST stay byte-for-byte compatible with `src-tauri/src/engine.rs`.
 */

/** Real Windows build of SpoofDPI shipped as the sidecar. */
export const SPOOFDPI_VERSION = "0.12.2";

/**
 * SpoofDPI 0.12.2 builds its DoH URL as `https://<dns-addr>/dns-query`, where
 * `-dns-addr` must be a bare IP. Only these resolvers present a certificate that
 * covers their IP address; Quad9 and OpenDNS return 502 for an IP-based URL.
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
 * `-window-size`:
 *   0 => SpoofDPI's legacy strategy (1 byte, then the rest) — "SNI split"
 *   N => split the ClientHello into N-byte chunks
 */
export function windowSizeFor(config = {}) {
  const mode = Number(config.bypassMode) || 0;
  const chunk = Math.min(64, Math.max(1, Number(config.chunkSize) || 8));
  if (mode === 0) return 0;
  if (mode === 1) return chunk;
  return Math.min(4, chunk);
}

/** Exact argv for SpoofDPI 0.12.2. */
export function buildSpoofDpiArgs(config = {}) {
  const lan = Boolean(config.lanSharing);
  const port = Number(config.proxyPort) || 8080;
  return [
    "-listen-addr",
    lan ? "0.0.0.0" : "127.0.0.1",
    "-listen-port",
    String(port),
    "-dns-addr",
    getDohIpv4(config.dohProvider),
    "-enable-doh",
    "-system-proxy=false",
    "-window-size",
    String(windowSizeFor(config)),
    "-silent",
  ];
}

/** PAC script served by `pac_server.rs` (kept identical on purpose). */
export function generatePacScript(localIp = "192.168.1.42", proxyPort = 8080) {
  return `function FindProxyForURL(url, host) {
  if (isPlainHostName(host) ||
      shExpMatch(host, "*.local") ||
      isInNet(host, "10.0.0.0", "255.0.0.0") ||
      isInNet(host, "172.16.0.0", "255.240.0.0") ||
      isInNet(host, "192.168.0.0", "255.255.0.0") ||
      isInNet(host, "127.0.0.0", "255.0.0.0")) {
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
