//! Eduroam / enterprise-Wi-Fi helpers.
//!
//! Eduroam itself is a federated 802.1X roaming service: authentication is done by
//! Windows with the user's institution credentials, and the visited institution
//! decides which destinations/ports are reachable. This module never handles
//! credentials and never bypasses authentication. It only:
//!   * detects the current SSID and whether it is `eduroam`,
//!   * can ask Windows to connect to an existing `eduroam` profile,
//!   * clamps the Wi-Fi MTU (1400) for enterprise/WPA2-Enterprise paths and restores it,
//!   * runs TCP/UDP reachability diagnostics (Discord text vs. voice).

use serde::{Deserialize, Serialize};
use std::fs;
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const EDUROAM_MTU: u16 = 1400;
const MAX_MTU: u16 = 9000;
const MIN_MTU: u16 = 576;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WifiStatus {
    pub available: bool,
    pub connected: bool,
    pub ssid: String,
    pub interface: String,
    pub authentication: String,
    pub is_eduroam: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EduroamStatus {
    pub wifi: WifiStatus,
    pub mtu: Option<u16>,
    pub target_mtu: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MtuApply {
    pub interface: String,
    pub original_mtu: u16,
    pub applied_mtu: u16,
    pub changed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MtuBackup {
    interface: String,
    original_mtu: u16,
    applied_mtu: u16,
}

fn run_netsh(args: &[&str]) -> Result<String, String> {
    let exe = crate::engine::system32_binary("netsh.exe")?;
    let mut command = Command::new(exe);
    command.args(args).stdin(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let output = command
        .output()
        .map_err(|e| format!("netsh çalıştırılamadı: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}{stderr}");

    if output.status.success() {
        Ok(combined)
    } else {
        Err(format!(
            "netsh {} başarısız (çıkış {:?}): {}",
            args.join(" "),
            output.status.code(),
            combined.trim()
        ))
    }
}

fn valid_interface(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && !name.contains('"')
        && !name.contains('\r')
        && !name.contains('\n')
}

/// Parses `netsh wlan show interfaces`.
///
/// SSID/BSSID tokens are language-independent on localized Windows builds; the
/// adapter name and authentication label are localized, so the parser is tolerant.
pub fn wifi_status() -> WifiStatus {
    let output = match run_netsh(&["wlan", "show", "interfaces"]) {
        Ok(text) => text,
        Err(_) => return WifiStatus::default(),
    };

    let mut status = WifiStatus::default();
    for line in output.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        let lower_key = key.to_lowercase();
        if key.eq_ignore_ascii_case("SSID") {
            status.ssid = value.to_string();
        } else if key.eq_ignore_ascii_case("BSSID") {
            // ignored
        } else if lower_key.contains("kimlik") || lower_key.contains("authentication") {
            status.authentication = value.to_string();
        } else if status.interface.is_empty()
            && (key.eq_ignore_ascii_case("name") || key.eq_ignore_ascii_case("ad"))
        {
            status.interface = value.to_string();
        }
    }

    if status.interface.is_empty() && !status.ssid.is_empty() {
        status.interface = "Wi-Fi".to_string();
    }
    if !valid_interface(&status.interface) {
        status.interface.clear();
    }

    status.available = !status.interface.is_empty() || !status.ssid.is_empty();
    status.connected = !status.ssid.is_empty();
    status.is_eduroam = status.ssid.to_lowercase().contains("eduroam");
    status
}

pub fn status() -> EduroamStatus {
    let wifi = wifi_status();
    let mtu = if valid_interface(&wifi.interface) {
        current_mtu(&wifi.interface)
    } else {
        None
    };
    EduroamStatus {
        wifi,
        mtu,
        target_mtu: EDUROAM_MTU,
    }
}

/// Current IPv4 MTU for an interface, parsed from `netsh interface ipv4 show subinterfaces`.
pub fn current_mtu(interface: &str) -> Option<u16> {
    if !valid_interface(interface) {
        return None;
    }
    let output = run_netsh(&["interface", "ipv4", "show", "subinterfaces"]).ok()?;
    for line in output.lines() {
        if !line.contains(interface) {
            continue;
        }
        for token in line.split_whitespace() {
            if let Ok(mtu) = token.parse::<u16>() {
                if (MIN_MTU..=MAX_MTU).contains(&mtu) {
                    return Some(mtu);
                }
            }
        }
    }
    None
}

fn backup_path() -> PathBuf {
    crate::engine::app_data_dir().join("eduroam_mtu_backup.json")
}

fn write_backup(backup: &MtuBackup) -> Result<(), String> {
    let path = backup_path();
    let json = serde_json::to_string_pretty(backup)
        .map_err(|e| format!("Eduroam MTU yedeği serileştirilemedi: {e}"))?;
    fs::write(&path, json).map_err(|e| format!("Eduroam MTU yedeği yazılamadı: {e}"))
}

fn clear_backup() {
    let _ = fs::remove_file(backup_path());
}

/// Clamps the interface MTU to 1400 (only if it is currently higher).
/// Writes a crash-safe backup before touching the adapter.
pub fn apply_mtu(interface: &str) -> Result<MtuApply, String> {
    if !valid_interface(interface) {
        return Err("Geçersiz Wi-Fi arayüz adı.".to_string());
    }
    let original = current_mtu(interface)
        .ok_or_else(|| format!("{interface} için IPv4 MTU okunamadı."))?;

    if original <= EDUROAM_MTU {
        return Ok(MtuApply {
            interface: interface.to_string(),
            original_mtu: original,
            applied_mtu: original,
            changed: false,
        });
    }

    let backup = MtuBackup {
        interface: interface.to_string(),
        original_mtu: original,
        applied_mtu: EDUROAM_MTU,
    };
    write_backup(&backup)?;

    let mtu_arg = format!("mtu={EDUROAM_MTU}");
    if let Err(error) = run_netsh(&[
        "interface",
        "ipv4",
        "set",
        "subinterface",
        interface,
        &mtu_arg,
        "store=active",
    ]) {
        clear_backup();
        return Err(format!("Eduroam MTU 1400 uygulanamadı: {error}"));
    }

    let actual = current_mtu(interface).unwrap_or(EDUROAM_MTU);
    Ok(MtuApply {
        interface: interface.to_string(),
        original_mtu: original,
        applied_mtu: actual,
        changed: actual != original,
    })
}

/// Restores the original MTU and removes the crash backup.
pub fn restore_mtu(interface: &str, original_mtu: u16) -> Result<(), String> {
    if !valid_interface(interface) {
        return Err("Geçersiz Wi-Fi arayüz adı.".to_string());
    }
    let mtu_arg = format!("mtu={original_mtu}");
    run_netsh(&[
        "interface",
        "ipv4",
        "set",
        "subinterface",
        interface,
        &mtu_arg,
        "store=active",
    ])?;
    clear_backup();
    Ok(())
}

/// Startup/panic recovery: restores an MTU left behind by a crash.
pub fn restore_from_backup() -> Option<String> {
    let path = backup_path();
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 16 * 1024 {
        let _ = fs::remove_file(&path);
        return None;
    }
    let raw = fs::read_to_string(&path).ok()?;
    let backup: MtuBackup = serde_json::from_str(&raw).ok()?;
    if !valid_interface(&backup.interface)
        || !(MIN_MTU..=MAX_MTU).contains(&backup.original_mtu)
    {
        let _ = fs::remove_file(&path);
        return None;
    }
    match restore_mtu(&backup.interface, backup.original_mtu) {
        Ok(()) => Some(format!(
            "Eduroam MTU geri yüklendi: {} -> {}",
            backup.applied_mtu, backup.original_mtu
        )),
        Err(_) => None,
    }
}

/// Connects to an existing Windows `eduroam` profile. It never asks for or stores
/// credentials; Windows handles 802.1X/EAP authentication.
pub fn connect_wifi() -> Result<String, String> {
    let before = wifi_status();
    if before.is_eduroam {
        return Ok(format!("Zaten eduroam ağındasınız ({}).", before.ssid));
    }
    if !before.available {
        return Err(
            "Kablosuz ağ arabirimi bulunamadı. Wi-Fi açık mı? Windows Ayarları > Ağ ve Internet > Wi-Fi."
                .to_string(),
        );
    }

    run_netsh(&["wlan", "connect", "name=eduroam"]).map_err(|error| {
        format!(
            "eduroam profili bulunamadı veya bağlantı başlatılamadı. Windows Ayarları > Wi-Fi \
             bölümünden eduroam'a bağlanın (kullanıcı adı/şifre Windows tarafından istenir).\n{error}"
        )
    })?;

    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(500));
        let current = wifi_status();
        if current.is_eduroam {
            return Ok(format!(
                "eduroam bağlantısı kuruldu: {} ({})",
                current.ssid, current.authentication
            ));
        }
    }
    Err(
        "eduroam bağlantısı 15 saniye içinde doğrulanamadı. Windows Wi-Fi ayarlarından profili \
         kontrol edin."
            .to_string(),
    )
}

/// Opens the Windows Wi-Fi settings page (for first-time 802.1X login).
pub fn open_wifi_settings() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        let operation: Vec<u16> = "open\0".encode_utf16().collect();
        let target: Vec<u16> = "ms-settings:network-wifi\0".encode_utf16().collect();
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                operation.as_ptr(),
                target.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if result as isize > 32 {
            Ok(())
        } else {
            Err("Windows Wi-Fi ayarları açılamadı.".to_string())
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("Bu özellik yalnızca Windows'ta kullanılabilir.".to_string())
    }
}

/// TCP handshake latency; tries every resolved address (IPv4 and IPv6).
pub fn tcp_probe(host: &str, port: u16, timeout: Duration) -> Option<u64> {
    let addresses: Vec<_> = (host, port).to_socket_addrs().ok()?.collect();
    for address in addresses {
        let start = Instant::now();
        if TcpStream::connect_timeout(&address, timeout).is_ok() {
            return Some(start.elapsed().as_millis() as u64);
        }
    }
    None
}

/// STUN binding request: proves outbound UDP works. Discord voice additionally
/// uses UDP 19294-19344 and 50000-50100, which this probe cannot guarantee.
pub fn udp_stun_probe(host: &str, port: u16, timeout: Duration) -> bool {
    let Ok(addresses) = (host, port).to_socket_addrs() else {
        return false;
    };
    let all: Vec<_> = addresses.collect();
    let Some(address) = all
        .iter()
        .find(|addr| addr.is_ipv4())
        .or_else(|| all.first())
        .copied()
    else {
        return false;
    };
    let bind_addr = if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let Ok(socket) = UdpSocket::bind(bind_addr) else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(timeout));

    let mut request = [0u8; 20];
    request[0] = 0x00;
    request[1] = 0x01; // Binding Request
    request[4..8].copy_from_slice(&[0x21, 0x12, 0xA4, 0x42]); // magic cookie
    request[8..20].copy_from_slice(&[
        0x4C, 0x44, 0x46, 0x44, 0x50, 0x49, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06,
    ]);

    if socket.send_to(&request, address).is_err() {
        return false;
    }
    let mut buffer = [0u8; 128];
    match socket.recv_from(&mut buffer) {
        Ok((length, _)) => length >= 20 && buffer[0] == 0x01 && buffer[1] == 0x01,
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_validation() {
        assert!(valid_interface("Wi-Fi"));
        assert!(!valid_interface(""));
        assert!(!valid_interface("bad\"name"));
    }
}
