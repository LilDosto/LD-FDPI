//! One-shot bypass-mode selector.
//!
//! Spawns the pinned SpoofDPI sidecar on a temporary loopback port for each
//! window size, probes a full Discord TLS handshake through it, and returns the
//! fastest working mode. It never changes the system proxy and never touches the
//! currently running engine.

use serde::Serialize;
use std::net::TcpListener;
use std::time::Duration;

use crate::engine::{self, EngineConfig};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBypassTest {
    pub mode: u8,
    pub name: String,
    pub reachable: bool,
    pub latency_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoBypassResult {
    pub mode: u8,
    pub name: String,
    pub latency_ms: u64,
    pub success: bool,
    pub tested: Vec<AutoBypassTest>,
}

fn free_loopback_port() -> Option<u16> {
    TcpListener::bind("127.0.0.1:0")
        .ok()?
        .local_addr()
        .ok()
        .map(|address| address.port())
}

fn wait_port_free(port: u16, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline {
        if engine::port_is_free(port, false) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    engine::port_is_free(port, false)
}

/// Tests Turbo/Balanced/Strong in order and picks the lowest-latency successful
/// Discord TLS handshake. Balanced is the safe fallback when every probe fails.
pub fn select() -> Result<AutoBypassResult, String> {
    let modes = [(0u8, "Turbo"), (1u8, "Dengeli"), (2u8, "Güçlü")];
    let mut tested = Vec::with_capacity(modes.len());
    let mut best: Option<(u8, String, u64)> = None;

    for (mode, name) in modes {
        let Some(port) = free_loopback_port() else {
            tested.push(AutoBypassTest {
                mode,
                name: name.to_string(),
                reachable: false,
                latency_ms: 0,
                detail: "Boş loopback portu bulunamadı.".to_string(),
            });
            continue;
        };
        let mut config = EngineConfig {
            bypass_mode: mode,
            chunk_size: 4,
            proxy_port: port,
            pac_port: port,
            ..EngineConfig::default()
        };

        let mut spawned = engine::spawn_sidecar(&config);
        if spawned.is_err() {
            wait_port_free(port, Duration::from_millis(2500));
            if let Some(retry_port) = free_loopback_port() {
                config.proxy_port = retry_port;
                config.pac_port = retry_port;
                spawned = engine::spawn_sidecar(&config);
            }
        }
        let (mut child, _log, _args) = match spawned {
            Ok(result) => result,
            Err(error) => {
                tested.push(AutoBypassTest {
                    mode,
                    name: name.to_string(),
                    reachable: false,
                    latency_ms: 0,
                    detail: error,
                });
                continue;
            }
        };

        let listening = engine::wait_until_listening(
            config.proxy_port,
            Duration::from_secs(8),
            &mut child,
        );
        let (reachable, latency_ms, detail) = match listening {
            Ok(_) => {
                let (_connect, mut tls, mut ms, mut detail) = engine::probe_host_through_proxy(
                    config.proxy_port,
                    "discord.com",
                    Duration::from_secs(6),
                );
                if !tls {
                    // Fresh DoH resolver can return a one-off 502 on the first CONNECT.
                    std::thread::sleep(Duration::from_millis(350));
                    let (_connect, retry_tls, retry_ms, retry_detail) =
                        engine::probe_host_through_proxy(
                            config.proxy_port,
                            "discord.com",
                            Duration::from_secs(6),
                        );
                    if retry_tls {
                        tls = true;
                        ms = retry_ms;
                        detail = retry_detail;
                    }
                }
                (tls, ms, detail)
            }
            Err(error) => (false, 0, error),
        };
        engine::terminate_child(child);
        wait_port_free(config.proxy_port, Duration::from_millis(2500));

        tested.push(AutoBypassTest {
            mode,
            name: name.to_string(),
            reachable,
            latency_ms,
            detail,
        });
        if reachable && best.as_ref().is_none_or(|(_, _, best_ms)| latency_ms < *best_ms) {
            best = Some((mode, name.to_string(), latency_ms));
        }
    }

    let (mode, name, latency_ms, success) = match best {
        Some((mode, name, latency_ms)) => (mode, name, latency_ms, true),
        None => (1, "Dengeli".to_string(), 0, false),
    };

    Ok(AutoBypassResult {
        mode,
        name,
        latency_ms,
        success,
        tested,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_port_is_loopback() {
        if let Some(port) = free_loopback_port() {
            assert!(port > 0);
        }
    }
}
