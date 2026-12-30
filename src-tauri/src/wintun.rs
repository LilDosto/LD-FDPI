//! Wintun TUN runtime verification & residue cleanup.
//!
//! Ensures any bundled `wintun.dll` matches the official WireGuard 0.14.1 SHA-256
//! before TUN mode can ever be used, and cleans up stale `LD-TUN` / `BypaxTUN`
//! virtual adapter interfaces, split default routes (`0.0.0.0/1`, `128.0.0.0/1`),
//! DNS settings, and `%LOCALAPPDATA%\LD-FDPI\ld-fdpi-tun.state`.

use serde::Deserialize;
use std::fs;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[derive(Deserialize)]
struct TunJobEntry {
    #[serde(default)]
    reset: String,
}

#[derive(Deserialize)]
struct TunStateFile {
    #[serde(default)]
    jobs: Vec<TunJobEntry>,
}

/// Strictly extracts `(cidr, adapter)` pairs from `ld-fdpi-tun.state` `reset` entries
/// matching `netsh interface ipv4 delete route <valid_ipv4>/32 "<LD-TUN|BypaxTUN>"`.
pub fn parse_dns_reset_routes(raw_json: &str) -> Vec<(String, String)> {
    let Ok(parsed) = serde_json::from_str::<TunStateFile>(raw_json) else {
        return Vec::new();
    };
    let mut routes = Vec::new();
    for job in parsed.jobs {
        let rest = job.reset.trim();
        let Some(after_prefix) = rest.strip_prefix("netsh interface ipv4 delete route ") else {
            continue;
        };
        let mut parts = after_prefix.splitn(2, ' ');
        let Some(cidr) = parts.next() else {
            continue;
        };
        let Some(adapter_raw) = parts.next() else {
            continue;
        };
        let adapter = adapter_raw.trim().trim_matches('"');
        if !TUN_ADAPTER_NAMES.contains(&adapter) {
            continue;
        }
        let Some(ip_str) = cidr.strip_suffix("/32") else {
            continue;
        };
        if ip_str.parse::<Ipv4Addr>().is_err() {
            continue;
        }
        routes.push((cidr.to_string(), adapter.to_string()));
    }
    routes
}

/// Official Wintun 0.14.1 amd64 DLL SHA-256.
pub const WINTUN_SHA256: &str =
    "e5da8447dc2c320edc0fc52fa01885c103de8c118481f683643cacc3220dafce";

const TUN_ADAPTER_NAMES: [&str; 2] = ["LD-TUN", "BypaxTUN"];

pub fn tun_state_path() -> PathBuf {
    crate::engine::app_data_dir().join("ld-fdpi-tun.state")
}

pub fn tun_ready_path() -> PathBuf {
    crate::engine::app_data_dir().join("ld-fdpi-tun.state.ready")
}

/// Checks for `wintun.dll` next to the executable (or in `binaries/` during debug)
/// and strictly enforces the official SHA-256 hash.
pub fn verify_wintun_dll() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("wintun.dll"));
            #[cfg(debug_assertions)]
            candidates.push(dir.join("binaries").join("wintun.dll"));
        }
    }
    #[cfg(debug_assertions)]
    {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        candidates.push(manifest.join("binaries").join("wintun.dll"));
    }

    for path in &candidates {
        if !path.is_file() {
            continue;
        }
        let hash = crate::engine::sha256_file(path)?;
        if hash.eq_ignore_ascii_case(WINTUN_SHA256) {
            return Ok(path.clone());
        }
        return Err(format!(
            "GÜVENLİK HATASI: wintun.dll SHA-256 doğrulaması başarısız (beklenen {WINTUN_SHA256}, bulunan {hash})."
        ));
    }

    Err(
        "wintun.dll bulunamadı; sistem Normal (Proxy) Modu ile güvenli şekilde devam ediyor."
            .to_string(),
    )
}

#[cfg(target_os = "windows")]
fn run_netsh(args: &[&str]) -> Option<bool> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let netsh = crate::engine::system32_binary("netsh.exe").ok()?;
    Command::new(netsh)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .ok()
        .map(|s| s.success())
}

#[cfg(target_os = "windows")]
pub fn cleanup_tun_residue() -> Result<String, String> {
    let mut cleaned = Vec::new();
    let state = tun_state_path();
    let had_state = state.exists();

    // Remove /32 physical DNS server routes recorded in ld-fdpi-tun.state BEFORE
    // removing /1 routes and disabling the virtual adapter.
    if had_state {
        if let Ok(raw) = fs::read_to_string(&state) {
            for (cidr, adapter) in parse_dns_reset_routes(&raw) {
                let _ = run_netsh(&["interface", "ipv4", "delete", "route", &cidr, &adapter]);
            }
        }
    }

    for adapter in TUN_ADAPTER_NAMES {
        if run_netsh(&["interface", "ipv4", "show", "interface", adapter]) == Some(true) {
            let _ = run_netsh(&["interface", "ipv4", "delete", "route", "0.0.0.0/1", adapter]);
            let _ = run_netsh(&["interface", "ipv4", "delete", "route", "128.0.0.0/1", adapter]);
            let _ = run_netsh(&["interface", "ipv6", "delete", "route", "::/1", adapter]);
            let _ = run_netsh(&["interface", "ipv6", "delete", "route", "8000::/1", adapter]);
            let _ = run_netsh(&[
                "interface",
                "ipv4",
                "set",
                "dnsservers",
                &format!("name={adapter}"),
                "source=dhcp",
            ]);
            let _ = run_netsh(&[
                "interface",
                "set",
                "interface",
                adapter,
                "admin=disable",
            ]);
            cleaned.push(adapter);
        }
    }

    let ready = tun_ready_path();
    if ready.exists() {
        let _ = fs::remove_file(&ready);
    }

    if had_state {
        let _ = fs::remove_file(&state);
    }

    if cleaned.is_empty() && !had_state {
        Ok("Sanal TUN adaptör kalıntısı bulunmadı.".to_string())
    } else if cleaned.is_empty() {
        Ok("TUN durum dosyası temizlendi.".to_string())
    } else {
        Ok(format!(
            "TUN adaptör kalıntıları temizlendi: {}",
            cleaned.join(", ")
        ))
    }
}

#[cfg(target_os = "windows")]
pub fn has_conflicting_split_default_route() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Ok(netsh) = crate::engine::system32_binary("netsh.exe") else {
        return false;
    };
    let Ok(output) = Command::new(netsh)
        .args(["interface", "ipv4", "show", "route"])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    String::from_utf8_lossy(&output.stdout).contains("0.0.0.0/1")
}

#[cfg(not(target_os = "windows"))]
pub fn has_conflicting_split_default_route() -> bool {
    false
}

#[cfg(not(target_os = "windows"))]
pub fn cleanup_tun_residue() -> Result<String, String> {
    let ready = tun_ready_path();
    if ready.exists() {
        let _ = fs::remove_file(&ready);
    }
    let state = tun_state_path();
    if state.exists() {
        let _ = fs::remove_file(&state);
    }
    Ok("TUN kalıntısı temizlendi.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wintun_constants_are_valid() {
        assert_eq!(WINTUN_SHA256.len(), 64);
        assert!(WINTUN_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(tun_state_path().ends_with("ld-fdpi-tun.state"));
        assert!(tun_ready_path().ends_with("ld-fdpi-tun.state.ready"));
    }

    #[test]
    fn parses_valid_dns_reset_routes_and_rejects_injection() {
        let sample = r#"{
            "jobs": [
                { "reset": "netsh interface ipv4 delete route 0.0.0.0/1 \"LD-TUN\"" },
                { "reset": "netsh interface ipv4 delete route 192.168.1.1/32 \"LD-TUN\"" },
                { "reset": "netsh interface ipv4 delete route 10.0.0.53/32 \"BypaxTUN\"" },
                { "reset": "netsh interface ipv4 delete route 8.8.8.8/32 \"Wi-Fi\"" },
                { "reset": "netsh interface ipv4 delete route 1.2.3.4/32 \"LD-TUN\" & calc" },
                { "reset": "not-a-netsh-command" }
            ]
        }"#;
        let parsed = parse_dns_reset_routes(sample);
        assert_eq!(
            parsed,
            vec![
                ("192.168.1.1/32".to_string(), "LD-TUN".to_string()),
                ("10.0.0.53/32".to_string(), "BypaxTUN".to_string()),
            ]
        );
    }
}
