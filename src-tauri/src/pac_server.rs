//! LD FDPI — Async, rate-limited PAC server for LAN sharing.
//!
//! Security properties:
//!  * **Loopback by default**: binds `127.0.0.1` unless LAN sharing is explicitly
//!    enabled. When enabled it binds `0.0.0.0`, but every accepted peer must be a
//!    loopback / RFC1918 / link-local address; public peers are dropped immediately.
//!  * **Bounded requests**: at most 4096 bytes are read and the whole request must
//!    arrive within 5 seconds (Slowloris / memory-exhaustion protection).
//!  * **Concurrency cap**: `Semaphore(50)` limits simultaneous clients.

use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

/// Maximum simultaneous PAC requests (anti-DDoS on shared networks).
pub const MAX_CONCURRENT: usize = 50;
/// Hard cap for an HTTP request (headers only; the PAC server ignores the body).
pub const MAX_REQUEST_BYTES: usize = 4096;
/// Total time allowed to receive the request.
pub const READ_TIMEOUT: Duration = Duration::from_secs(5);

pub struct PacHandle {
    running: Arc<AtomicBool>,
    direct_mode: Arc<AtomicBool>,
    task: tokio::task::JoinHandle<()>,
}

impl PacHandle {
    /// Switches served PAC responses to `DIRECT` with `max-age=0` when proxy stops.
    pub fn switch_to_direct(&self) {
        self.direct_mode.store(true, Ordering::SeqCst);
    }

    /// Switches served PAC responses back to the active local `PROXY`.
    pub fn switch_to_proxy(&self) {
        self.direct_mode.store(false, Ordering::SeqCst);
    }

    /// Stops the accept loop and closes the listening socket immediately.
    pub fn stop(self) {
        self.running.store(false, Ordering::SeqCst);
        self.task.abort();
    }
}

/// Passive `DIRECT` PAC script served while proxy protection is stopped.
pub fn pac_direct_script() -> &'static str {
    "function FindProxyForURL(url, host) {\n  return \"DIRECT\";\n}\n"
}

/// The PAC script served to clients. Kept in one place so the UI preview and the
/// HTTP response can never drift apart. Takes a validated `IpAddr` so no arbitrary
/// string can ever be interpolated into the JavaScript payload.
pub fn pac_script(local_ip: IpAddr, proxy_port: u16) -> String {
    let host_repr = match local_ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    format!(
        "function FindProxyForURL(url, host) {{\n  \
         // Fast string/subnet checks only: no dnsResolve/isInNet per request.\n  \
         if (isPlainHostName(host) || shExpMatch(host, \"*.local\") ||\n      \
             shExpMatch(host, \"*.localhost\") || shExpMatch(host, \"*.internal\")) {{\n    \
             return \"DIRECT\";\n  }}\n  \
         if (/^\\d{{1,3}}\\.\\d{{1,3}}\\.\\d{{1,3}}\\.\\d{{1,3}}$/.test(host)) {{\n    \
             var parts = host.split(\".\");\n    \
             var a = parseInt(parts[0], 10);\n    \
             var b = parseInt(parts[1], 10);\n    \
             if (a === 127 || a === 10 || (a === 192 && b === 168) ||\n         \
                 (a === 169 && b === 254) || (a === 172 && b >= 16 && b <= 31)) {{\n      \
                 return \"DIRECT\";\n    }}\n  }}\n  \
         // OS connectivity checks, bulk Windows updates & captive portal / eduroam stay DIRECT.\n  \
         if (shExpMatch(host, \"*.msftconnecttest.com\") || host === \"ipv6.msftconnecttest.com\" ||\n      \
             shExpMatch(host, \"*.msftncsi.com\") || shExpMatch(host, \"*.windowsupdate.com\") ||\n      \
             shExpMatch(host, \"*.delivery.mp.microsoft.com\") ||\n      \
             host === \"connectivitycheck.gstatic.com\" || host === \"connectivitycheck.android.com\" ||\n      \
             host === \"clients3.google.com\" || host === \"play.googleapis.com\" ||\n      \
             host === \"captive.apple.com\" || host === \"gsp1.apple.com\" ||\n      \
             host === \"connectivitycheck.samsung.com\" ||\n      \
             shExpMatch(host, \"*.edu\") || shExpMatch(host, \"*.edu.tr\") ||\n      \
             shExpMatch(host, \"*.ac.uk\") || shExpMatch(host, \"eduroam.org\") ||\n      \
             shExpMatch(host, \"*.eduroam.org\")) {{\n    \
             return \"DIRECT\";\n  }}\n  \
         return \"PROXY {host_repr}:{proxy_port}; DIRECT\";\n}}\n"
    )
}

/// Compact mobile-friendly HTML landing page served on `GET /` when QR is scanned.
pub fn mobile_setup_html(local_ip: IpAddr, proxy_port: u16, pac_port: u16) -> String {
    let host_repr = match local_ip {
        IpAddr::V4(v4) => v4.to_string(),
        IpAddr::V6(v6) => format!("[{v6}]"),
    };
    let pac_url = format!("http://{host_repr}:{pac_port}/proxy.pac");
    let manual = format!("{host_repr}:{proxy_port}");
    format!(
        "<!doctype html><html lang=\"tr\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>LD FDPI — Mobil LAN Kurulumu</title>\
         <style>body{{margin:0;font-family:system-ui,-apple-system,sans-serif;background:#090f18;color:#e6eef7;padding:20px}}\
         .card{{max-width:460px;margin:0 auto;background:#101b2a;border:1px solid #22354f;border-radius:16px;padding:18px}}\
         h1{{font-size:18px;margin:0 0 6px}}p{{font-size:13px;color:#9db2cc;line-height:1.5}}\
         code{{display:block;background:#070d16;border:1px solid #1e2f46;border-radius:10px;padding:10px;font-size:12px;color:#8fe3f5;word-break:break-all;margin:8px 0}}\
         button{{width:100%;padding:12px;border-radius:10px;border:0;background:#0ea5e9;color:#04101d;font-weight:700;font-size:14px;cursor:pointer}}\
         ol{{font-size:12px;color:#b8c8dc;padding-left:18px;line-height:1.6}}</style></head>\
         <body><div class=\"card\"><h1>LD FDPI · Mobil LAN Kurulumu</h1>\
         <p>Aynı Wi-Fi üzerinden DPI bypass kullanmak için PAC adresini kopyalayıp telefonun Wi-Fi Proxy ayarına yapıştırın.</p>\
         <code id=\"pac\">{pac_url}</code>\
         <button id=\"copyBtn\" onclick=\"var t=document.getElementById('pac').textContent;if(navigator.clipboard){{navigator.clipboard.writeText(t).then(function(){{copyBtn.textContent='Kopyalandi / Copied'}});}}else{{window.prompt('PAC URL:',t);}}\">PAC Adresini Kopyala</button>\
         <p><strong>Manuel Proxy:</strong> <code>{manual}</code></p>\
         <ol><li><strong>Android:</strong> Wi-Fi → Dişli → Proxy: Otomatik Proxy → PAC adresini yapıştır.</li>\
         <li><strong>iOS:</strong> Ayarlar → Wi-Fi → (i) → HTTP Proxy: Otomatik → URL'yi yapıştır.</li></ol>\
         </div></body></html>"
    )
}

/// Only loopback / private / link-local peers may use the LAN PAC server.
fn is_allowed_peer(ip: IpAddr, allow_lan: bool) -> bool {
    if !allow_lan {
        return ip.is_loopback();
    }
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetRoute {
    PacScript,
    MobileSetupHtml,
}

enum RequestError {
    TooLarge,
    MethodNotAllowed,
    NotFound,
    Io,
}

fn normalize_pac_path(raw: &str) -> &str {
    let trimmed = raw.split('?').next().unwrap_or(raw);
    if let Some(after_scheme) = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
    {
        if let Some(idx) = after_scheme.find('/') {
            return &after_scheme[idx..];
        }
        return "/";
    }
    trimmed
}

async fn read_request(
    socket: &mut tokio::net::TcpStream,
) -> Result<(bool, TargetRoute), RequestError> {
    let mut request = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];

    loop {
        let read = socket.read(&mut chunk).await.map_err(|_| RequestError::Io)?;
        if read == 0 {
            return Err(RequestError::Io);
        }
        request.extend_from_slice(&chunk[..read]);
        if request.len() > MAX_REQUEST_BYTES {
            return Err(RequestError::TooLarge);
        }
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            let line = String::from_utf8_lossy(&request)
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            let mut parts = line.split_whitespace();
            let method = parts.next().unwrap_or("");
            let path = normalize_pac_path(parts.next().unwrap_or(""));
            if method != "GET" && method != "HEAD" {
                return Err(RequestError::MethodNotAllowed);
            }
            let route = match path {
                "/proxy.pac" | "/wpad.dat" => TargetRoute::PacScript,
                "/" => TargetRoute::MobileSetupHtml,
                _ => return Err(RequestError::NotFound),
            };
            return Ok((method == "HEAD", route));
        }
    }
}

/// Starts the PAC server. `allow_lan = false` binds loopback only; `true` binds
/// all interfaces but filters every accepted peer to private address space.
pub async fn start(
    local_ip: String,
    proxy_port: u16,
    pac_port: u16,
    allow_lan: bool,
) -> Result<PacHandle, String> {
    let bind_ip = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };

    // A previously aborted accept loop may still be releasing the socket for a few
    // milliseconds; retry briefly instead of failing a quick on/off/on toggle.
    let mut attempt = 0;
    let listener = loop {
        match TcpListener::bind((bind_ip, pac_port)).await {
            Ok(listener) => break listener,
            Err(e) if attempt < 10 => {
                attempt += 1;
                tokio::time::sleep(Duration::from_millis(50)).await;
                if attempt == 10 {
                    return Err(format!(
                        "PAC sunucusu {bind_ip}:{pac_port} portuna bağlanamadı: {e}"
                    ));
                }
            }
            Err(e) => {
                return Err(format!(
                    "PAC sunucusu {bind_ip}:{pac_port} portuna bağlanamadı: {e}"
                ))
            }
        }
    };

    let parsed_ip: IpAddr = local_ip
        .trim()
        .parse()
        .map_err(|_| format!("Geçersiz yerel IP adresi: {local_ip}"))?;
    let running = Arc::new(AtomicBool::new(true));
    let running_task = running.clone();
    let direct_mode = Arc::new(AtomicBool::new(false));
    let direct_task = direct_mode.clone();
    let script = Arc::new(pac_script(parsed_ip, proxy_port));
    let setup_html = Arc::new(mobile_setup_html(parsed_ip, proxy_port, pac_port));
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT));

    let task = tokio::spawn(async move {
        while running_task.load(Ordering::SeqCst) {
            let accepted = tokio::time::timeout(
                Duration::from_millis(300),
                listener.accept(),
            )
            .await;

            let (mut socket, peer) = match accepted {
                Ok(Ok(pair)) => pair,
                Ok(Err(_)) => break,
                Err(_) => continue, // timeout: re-check the stop flag
            };

            // Layer 2 (after the LocalSubnet firewall rule): reject public peers.
            if !is_allowed_peer(peer.ip(), allow_lan) {
                let _ = socket.shutdown().await;
                continue;
            }

            // PAC is tiny: disable Nagle so clients get the script immediately.
            let _ = socket.set_nodelay(true);

            let permit = match semaphore.clone().try_acquire_owned() {
                Ok(p) => p,
                Err(_) => {
                    // Over the limit: drop without allocating.
                    let _ = socket.shutdown().await;
                    continue;
                }
            };

            let body = script.clone();
            let html = setup_html.clone();
            let direct_flag = direct_task.clone();
            tokio::spawn(async move {
                let _permit = permit;

                match tokio::time::timeout(READ_TIMEOUT, read_request(&mut socket)).await {
                    Ok(Ok((is_head, TargetRoute::MobileSetupHtml))) => {
                        let headers = format!(
                            "HTTP/1.1 200 OK\r\n\
                             Content-Type: text/html; charset=utf-8\r\n\
                             Content-Length: {}\r\n\
                             Cache-Control: no-store\r\n\
                             X-Content-Type-Options: nosniff\r\n\
                             X-Frame-Options: DENY\r\n\
                             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'\r\n\
                             Connection: close\r\n\
                             \r\n",
                            html.len()
                        );
                        let _ = socket.write_all(headers.as_bytes()).await;
                        if !is_head {
                            let _ = socket.write_all(html.as_bytes()).await;
                        }
                    }
                    Ok(Ok((is_head, TargetRoute::PacScript))) => {
                        let is_direct = direct_flag.load(Ordering::SeqCst);
                        let (payload, cache_header) = if is_direct {
                            (
                                pac_direct_script(),
                                "no-cache, no-store, must-revalidate, max-age=0",
                            )
                        } else {
                            (body.as_str(), "public, max-age=60")
                        };
                        let headers = format!(
                            "HTTP/1.1 200 OK\r\n\
                             Content-Type: application/x-ns-proxy-autoconfig; charset=utf-8\r\n\
                             Content-Length: {}\r\n\
                             Cache-Control: {cache_header}\r\n\
                             X-Content-Type-Options: nosniff\r\n\
                             Connection: close\r\n\
                             \r\n",
                            payload.len()
                        );
                        let _ = socket.write_all(headers.as_bytes()).await;
                        if !is_head {
                            let _ = socket.write_all(payload.as_bytes()).await;
                        }
                    }
                    Ok(Err(RequestError::MethodNotAllowed)) => {
                        let response = "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response.as_bytes()).await;
                    }
                    Ok(Err(RequestError::NotFound)) => {
                        let response = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response.as_bytes()).await;
                    }
                    Ok(Err(RequestError::TooLarge)) => {
                        let response = "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response.as_bytes()).await;
                    }
                    _ => {
                        let response = "HTTP/1.1 408 Request Timeout\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response.as_bytes()).await;
                    }
                }

                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
                let _ = peer;
            });
        }
    });

    Ok(PacHandle {
        running,
        direct_mode,
        task,
    })
}

/// Blocking HTTP GET used by diagnostics / self-test (no async runtime needed).
pub fn fetch_pac_blocking(pac_port: u16) -> Result<String, String> {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};

    let addr = SocketAddr::from(([127, 0, 0, 1], pac_port));
    let mut stream = TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2))
        .map_err(|e| format!("PAC sunucusuna bağlanılamadı: {e}"))?;
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
    stream
        .write_all(b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .map_err(|e| format!("PAC isteği gönderilemedi: {e}"))?;

    let mut body = String::new();
    stream
        .read_to_string(&mut body)
        .map_err(|e| format!("PAC yanıtı okunamadı: {e}"))?;
    if !body.starts_with("HTTP/1.1 200") {
        return Err(format!(
            "PAC sunucusu beklenmeyen yanıt verdi: {}",
            body.lines().next().unwrap_or("(boş)")
        ));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};

    fn http_exchange(port: u16, req: &[u8]) -> String {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else {
            panic!("failed connecting to local test PAC server on {port}");
        };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.write_all(req);
        let mut buf = String::new();
        let _ = stream.read_to_string(&mut buf);
        buf
    }

    #[test]
    fn peer_filter_blocks_public_ips_even_when_lan_enabled() {
        assert!(is_allowed_peer(IpAddr::V4(Ipv4Addr::LOCALHOST), false));
        assert!(!is_allowed_peer(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), false));
        assert!(is_allowed_peer(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), true));
        assert!(is_allowed_peer(IpAddr::V4(Ipv4Addr::new(169, 254, 10, 5)), true));
        assert!(!is_allowed_peer(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)), true));
    }

    #[test]
    fn normalizes_pac_paths_and_html_escapes_setup_page() {
        assert_eq!(normalize_pac_path("http://192.168.1.5:18081/proxy.pac?v=1"), "/proxy.pac");
        assert_eq!(normalize_pac_path("/?foo=bar"), "/");
        let ip = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 5));
        let html = mobile_setup_html(ip, 18080, 18081);
        assert!(html.contains("http://192.168.1.5:18081/proxy.pac"));
        assert!(html.contains("192.168.1.5:18080"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn pac_server_serves_pac_html_direct_and_rejects_abuse() {
        let Ok(probe) = std::net::TcpListener::bind("127.0.0.1:0") else {
            panic!("ephemeral bind failed");
        };
        let Ok(addr) = probe.local_addr() else {
            panic!("local_addr failed");
        };
        let port = addr.port();
        drop(probe);

        let Ok(handle) = start("192.168.1.10".to_string(), 18080, port, false).await else {
            panic!("PAC server start failed");
        };

        let pac_res = http_exchange(
            port,
            b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        assert!(pac_res.contains("200 OK"));
        assert!(pac_res.contains("PROXY 192.168.1.10:18080; DIRECT"));
        assert!(pac_res.contains("Cache-Control: public, max-age=60"));

        let html_res = http_exchange(
            port,
            b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        assert!(html_res.contains("Content-Type: text/html; charset=utf-8"));
        assert!(html_res.contains("X-Frame-Options: DENY"));
        assert!(html_res.contains("Content-Security-Policy:"));
        assert!(html_res.contains("http://192.168.1.10:18081") || html_res.contains("/proxy.pac"));

        handle.switch_to_direct();
        let direct_res = http_exchange(
            port,
            b"GET /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
        );
        assert!(direct_res.contains("max-age=0"));
        assert!(direct_res.contains("return \"DIRECT\";"));

        let post_res = http_exchange(
            port,
            b"POST /proxy.pac HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(post_res.contains("405 Method Not Allowed"));

        let missing_res = http_exchange(
            port,
            b"GET /secret.txt HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert!(missing_res.contains("404 Not Found"));

        let huge_req = vec![b'A'; MAX_REQUEST_BYTES + 64];
        let large_res = http_exchange(port, &huge_req);
        assert!(large_res.contains("413 Payload Too Large"));

        handle.stop();
    }
}
