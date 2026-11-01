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
    task: tokio::task::JoinHandle<()>,
}

impl PacHandle {
    /// Stops the accept loop and closes the listening socket immediately.
    pub fn stop(self) {
        self.running.store(false, Ordering::SeqCst);
        self.task.abort();
    }
}

/// The PAC script served to clients. Kept in one place so the UI preview and the
/// HTTP response can never drift apart.
pub fn pac_script(local_ip: &str, proxy_port: u16) -> String {
    format!(
        "function FindProxyForURL(url, host) {{\n  \
         if (isPlainHostName(host) ||\n      \
             shExpMatch(host, \"*.local\") ||\n      \
             isInNet(host, \"10.0.0.0\", \"255.0.0.0\") ||\n      \
             isInNet(host, \"172.16.0.0\", \"255.240.0.0\") ||\n      \
             isInNet(host, \"192.168.0.0\", \"255.255.0.0\") ||\n      \
             isInNet(host, \"127.0.0.0\", \"255.0.0.0\")) {{\n    \
         return \"DIRECT\";\n  }}\n  \
         return \"PROXY {local_ip}:{proxy_port}; DIRECT\";\n}}\n"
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

enum RequestError {
    TooLarge,
    Io,
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> Result<(), RequestError> {
    let mut request = Vec::with_capacity(512);
    let mut chunk = [0u8; 512];

    loop {
        let read = socket.read(&mut chunk).await.map_err(|_| RequestError::Io)?;
        if read == 0 {
            return Ok(());
        }
        request.extend_from_slice(&chunk[..read]);
        if request.len() > MAX_REQUEST_BYTES {
            return Err(RequestError::TooLarge);
        }
        if request.windows(4).any(|window| window == b"\r\n\r\n") {
            return Ok(());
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

    let running = Arc::new(AtomicBool::new(true));
    let running_task = running.clone();
    let script = Arc::new(pac_script(&local_ip, proxy_port));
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

            let permit = match semaphore.clone().try_acquire_owned() {
                Ok(p) => p,
                Err(_) => {
                    // Over the limit: drop without allocating.
                    let _ = socket.shutdown().await;
                    continue;
                }
            };

            let body = script.clone();
            tokio::spawn(async move {
                let _permit = permit;

                match tokio::time::timeout(READ_TIMEOUT, read_request(&mut socket)).await {
                    Ok(Ok(())) => {
                        let response = format!(
                            "HTTP/1.1 200 OK\r\n\
                             Content-Type: application/x-ns-proxy-autoconfig; charset=utf-8\r\n\
                             Content-Length: {}\r\n\
                             Cache-Control: no-cache, no-store, must-revalidate\r\n\
                             X-Content-Type-Options: nosniff\r\n\
                             Connection: close\r\n\
                             \r\n{}",
                            body.len(),
                            body
                        );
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

    Ok(PacHandle { running, task })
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
