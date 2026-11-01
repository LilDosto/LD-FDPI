//! LD FDPI — Native Windows system proxy manager with crash-safe backup / restore.
//!
//! Responsibilities:
//!  * Back up the *complete* HKCU Internet Settings proxy state before touching it.
//!  * Remove `AutoConfigURL` / `AutoDetect` while connected, because a PAC or WPAD
//!    configuration takes precedence over `ProxyServer` and would silently bypass us.
//!  * Push the change to every WinInet consumer with `InternetSetOptionW`
//!    (`INTERNET_OPTION_SETTINGS_CHANGED` + `INTERNET_OPTION_REFRESH`) and a
//!    `WM_SETTINGCHANGE` broadcast.
//!  * Restore the exact previous values on disconnect, on app exit, or on the next
//!    boot after a crash (dirty-state sentinel).
//!
//! Safety rule: if there is no valid backup on disk, restore is a **no-op**. The old
//! implementation fell back to `Default`, which disabled the proxy and deleted the
//! user's `ProxyServer` / `AutoConfigURL` values when the backup was missing.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const INTERNET_SETTINGS: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyBackup {
    pub schema: u32,
    pub dirty_sentinel: bool,
    pub proxy_enable: u32,
    pub proxy_server: Option<String>,
    pub proxy_override: Option<String>,
    pub auto_config_url: Option<String>,
    pub auto_detect: Option<u32>,
    pub applied_ld_fdpi_server: String,
    pub applied_port: u16,
    pub winhttp_applied: bool,
    pub timestamp_utc: u64,
}

impl Default for ProxyBackup {
    fn default() -> Self {
        Self {
            schema: 2,
            dirty_sentinel: false,
            proxy_enable: 0,
            proxy_server: None,
            proxy_override: None,
            auto_config_url: None,
            auto_detect: None,
            applied_ld_fdpi_server: String::new(),
            applied_port: 0,
            winhttp_applied: false,
            timestamp_utc: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub backup_saved: bool,
    pub applied_server: String,
    pub previous_proxy_enable: u32,
    pub previous_proxy_server: Option<String>,
    pub previous_auto_config_url: Option<String>,
    pub winhttp_applied: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    /// `restored` | `externalChangeKept` | `noBackup`
    pub status: String,
    pub proxy_enable: u32,
    pub proxy_server: Option<String>,
    pub message: String,
}

impl RestoreReport {
    pub fn restored(&self) -> bool {
        self.status == "restored"
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemProxyState {
    pub proxy_enable: u32,
    pub proxy_server: Option<String>,
    pub proxy_override: Option<String>,
    pub auto_config_url: Option<String>,
    pub auto_detect: Option<u32>,
    pub points_to_ld_fdpi_port: Option<u16>,
}

pub fn sentinel_file_path() -> PathBuf {
    crate::engine::app_data_dir().join("sentinel_proxy_backup.json")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_backup() -> Option<ProxyBackup> {
    let path = sentinel_file_path();
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let raw = fs::read_to_string(&path).ok()?;
    let mut backup: ProxyBackup = serde_json::from_str(&raw).ok()?;

    // Defensive validation: a manipulated backup must not write arbitrary data.
    if backup.proxy_enable > 1 {
        backup.proxy_enable = 0;
    }
    if backup.applied_port != 0 && backup.applied_port < 1024 {
        return None;
    }
    if backup.applied_ld_fdpi_server.len() > 64 {
        return None;
    }
    if backup.proxy_server.as_ref().map(|s| s.len()).unwrap_or(0) > 2048 {
        return None;
    }
    if backup.proxy_override.as_ref().map(|s| s.len()).unwrap_or(0) > 4096 {
        return None;
    }
    if backup.auto_config_url.as_ref().map(|s| s.len()).unwrap_or(0) > 2048 {
        return None;
    }
    Some(backup)
}

fn write_backup(backup: &ProxyBackup) -> Result<(), String> {
    let path = sentinel_file_path();
    let json = serde_json::to_string_pretty(backup)
        .map_err(|e| format!("Sentinel yedeği serileştirilemedi: {e}"))?;
    fs::write(&path, json)
        .map_err(|e| format!("Sentinel yedeği yazılamadı ({}): {e}", path.display()))
}

#[cfg(target_os = "windows")]
fn read_raw() -> Result<SystemProxyState, String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let settings = hkcu
        .open_subkey(INTERNET_SETTINGS)
        .map_err(|e| format!("Kayıt defteri okunamadı: {e}"))?;

    let proxy_enable: u32 = settings.get_value("ProxyEnable").unwrap_or(0);
    let proxy_server: Option<String> = settings.get_value("ProxyServer").ok();
    let proxy_override: Option<String> = settings.get_value("ProxyOverride").ok();
    let auto_config_url: Option<String> = settings.get_value("AutoConfigURL").ok();
    let auto_detect: Option<u32> = settings.get_value("AutoDetect").ok();

    let points_to_ld_fdpi_port = proxy_server.as_ref().and_then(|s| {
        let trimmed = s.trim();
        let port = trimmed
            .rsplit_once(':')
            .map(|(_, p)| p.trim())
            .and_then(|p| p.parse::<u16>().ok())?;
        let host_ok = trimmed.starts_with("127.0.0.1:")
            || trimmed.starts_with("localhost:")
            || trimmed.starts_with("http=127.0.0.1:")
            || trimmed.starts_with("https=127.0.0.1:");
        if host_ok {
            Some(port)
        } else {
            None
        }
    });

    Ok(SystemProxyState {
        proxy_enable,
        proxy_server,
        proxy_override,
        auto_config_url,
        auto_detect,
        points_to_ld_fdpi_port,
    })
}

#[cfg(not(target_os = "windows"))]
fn read_raw() -> Result<SystemProxyState, String> {
    Ok(SystemProxyState {
        proxy_enable: 0,
        proxy_server: None,
        proxy_override: None,
        auto_config_url: None,
        auto_detect: None,
        points_to_ld_fdpi_port: None,
    })
}

pub fn system_proxy_state() -> Result<SystemProxyState, String> {
    read_raw()
}

/// Tells WinInet (Edge, WebView2, .NET, Discord's Chromium stack) that the proxy changed.
#[cfg(target_os = "windows")]
pub fn refresh_wininet_proxy() {
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    unsafe {
        InternetSetOptionW(
            std::ptr::null(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);

        // Some applications only listen for the shell broadcast.
        let mut result: usize = 0;
        let section: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0"
            .encode_utf16()
            .collect();
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            section.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut result,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn refresh_wininet_proxy() {}

/// Backs up the current proxy state (once per dirty session) and points Windows at
/// `127.0.0.1:<proxy_port>`.
///
/// `extend_winhttp` additionally routes WinHTTP (services/launchers) through the same
/// proxy — best effort, and only when WinHTTP is currently direct.
pub fn apply_system_proxy(proxy_port: u16, extend_winhttp: bool) -> Result<ApplyReport, String> {
    let current = read_raw()?;
    let applied_server = format!("127.0.0.1:{proxy_port}");

    // Reuse the pristine snapshot if a previous session crashed, otherwise capture now.
    let mut backup = match read_backup() {
        Some(prev) if prev.dirty_sentinel => prev,
        _ => ProxyBackup {
            schema: 2,
            dirty_sentinel: true,
            proxy_enable: current.proxy_enable,
            proxy_server: current.proxy_server.clone(),
            proxy_override: current.proxy_override.clone(),
            auto_config_url: current.auto_config_url.clone(),
            auto_detect: current.auto_detect,
            applied_ld_fdpi_server: applied_server.clone(),
            applied_port: proxy_port,
            winhttp_applied: false,
            timestamp_utc: now_secs(),
        },
    };

    // A stale dirty snapshot may still have WinHTTP pointed at us; clear it first.
    if backup.winhttp_applied {
        let _ = crate::winhttp::reset();
        backup.winhttp_applied = false;
    }

    backup.dirty_sentinel = true;
    backup.applied_ld_fdpi_server = applied_server.clone();
    backup.applied_port = proxy_port;
    // Arm the crash sentinel *before* touching WinHTTP so a crash is recoverable.
    backup.winhttp_applied = extend_winhttp;
    backup.timestamp_utc = now_secs();
    write_backup(&backup)?;

    #[cfg(target_os = "windows")]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (settings, _) = hkcu
            .create_subkey(INTERNET_SETTINGS)
            .map_err(|e| format!("Kayıt defterine yazılamadı: {e}"))?;

        // PAC / WPAD win over ProxyServer — they must be out of the way while we are active.
        let _ = settings.delete_value("AutoConfigURL");
        let _ = settings.set_value("AutoDetect", &0u32);

        settings
            .set_value("ProxyEnable", &1u32)
            .map_err(|e| format!("ProxyEnable yazılamadı: {e}"))?;
        settings
            .set_value("ProxyServer", &applied_server)
            .map_err(|e| format!("ProxyServer yazılamadı: {e}"))?;
        settings
            .set_value(
                "ProxyOverride",
                &"localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.2*;172.30.*;172.31.*;192.168.*;<local>",
            )
            .map_err(|e| format!("ProxyOverride yazılamadı: {e}"))?;
    }

    refresh_wininet_proxy();

    // Verify the write actually landed; otherwise roll back and fail loudly.
    let check = read_raw()?;
    if check.proxy_enable != 1 || check.proxy_server.as_deref() != Some(applied_server.as_str()) {
        let _ = restore_system_proxy(true);
        return Err(format!(
            "Sistem proxy'si yazıldıktan sonra doğrulanamadı (ProxyEnable={}, ProxyServer={:?}). \
             Bir güvenlik yazılımı kayıt defteri değişikliğini engelliyor olabilir.",
            check.proxy_enable, check.proxy_server
        ));
    }

    // Optional WinHTTP coverage (game / system-wide mode).
    let mut winhttp_applied = false;
    let mut warning = None;
    if extend_winhttp {
        match crate::winhttp::apply(proxy_port) {
            Ok(()) => winhttp_applied = true,
            Err(e) => {
                backup.winhttp_applied = false;
                let _ = write_backup(&backup);
                warning = Some(format!(
                    "WinHTTP sistem proxy'si uygulanamadı: {e} WinINet/Discord etkilenmedi."
                ));
            }
        }
    }

    Ok(ApplyReport {
        backup_saved: true,
        applied_server,
        previous_proxy_enable: backup.proxy_enable,
        previous_proxy_server: backup.proxy_server.clone(),
        previous_auto_config_url: backup.auto_config_url.clone(),
        winhttp_applied,
        warning,
    })
}

/// Restores the backed-up proxy state.
///
/// * `force = false` (normal disconnect): if another tool changed `ProxyServer`
///   while LD FDPI was running, leave it alone and just mark the sentinel clean.
/// * `force = true` (emergency / crash recovery / uninstall): always restore.
pub fn restore_system_proxy(force: bool) -> Result<RestoreReport, String> {
    let backup = match read_backup() {
        Some(b) if b.schema > 0 || b.dirty_sentinel || b.applied_port > 0 => b,
        _ => {
            return Ok(RestoreReport {
                status: "noBackup".to_string(),
                proxy_enable: 0,
                proxy_server: None,
                message: "Kayıtlı proxy yedeği bulunamadı; sistem ayarlarına dokunulmadı.".to_string(),
            })
        }
    };

    // A clean snapshot must never be replayed: the user may have configured a new
    // proxy after our session ended. Only an "armed" (dirty) session is restored.
    if !backup.dirty_sentinel {
        let current = read_raw()?;
        return Ok(RestoreReport {
            status: "alreadyClean".to_string(),
            proxy_enable: current.proxy_enable,
            proxy_server: current.proxy_server.clone(),
            message: "Geri yüklenecek etkin bir oturum yedeği yok (sentinel temiz).".to_string(),
        });
    }

    let current = read_raw()?;

    // WinHTTP belongs to us and is restored even if the WinINet settings were
    // changed by another tool in the meantime.
    if backup.winhttp_applied {
        let _ = crate::winhttp::reset();
    }

    if !force {
        let ours = backup.applied_ld_fdpi_server.is_empty()
            || current.proxy_server.as_deref() == Some(backup.applied_ld_fdpi_server.as_str());
        if !ours {
            let mut clean = backup.clone();
            clean.dirty_sentinel = false;
            clean.winhttp_applied = false;
            let _ = write_backup(&clean);
            return Ok(RestoreReport {
                status: "externalChangeKept".to_string(),
                proxy_enable: current.proxy_enable,
                proxy_server: current.proxy_server.clone(),
                message: format!(
                    "Harici bir proxy (Clash/v2rayN/kurumsal) algılandı (ProxyServer={:?}); \
                     ayarlarınız bozulmadan bırakıldı.",
                    current.proxy_server
                ),
            });
        }
    }

    #[cfg(target_os = "windows")]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let (settings, _) = hkcu
            .create_subkey(INTERNET_SETTINGS)
            .map_err(|e| format!("Kayıt defterine yazılamadı: {e}"))?;

        settings
            .set_value("ProxyEnable", &backup.proxy_enable)
            .map_err(|e| format!("ProxyEnable geri yüklenemedi: {e}"))?;

        match backup.proxy_server {
            Some(ref value) => {
                let _ = settings.set_value("ProxyServer", value);
            }
            None => {
                let _ = settings.delete_value("ProxyServer");
            }
        }
        match backup.proxy_override {
            Some(ref value) => {
                let _ = settings.set_value("ProxyOverride", value);
            }
            None => {
                let _ = settings.delete_value("ProxyOverride");
            }
        }
        match backup.auto_config_url {
            Some(ref value) => {
                let _ = settings.set_value("AutoConfigURL", value);
            }
            None => {
                let _ = settings.delete_value("AutoConfigURL");
            }
        }
        match backup.auto_detect {
            Some(value) => {
                let _ = settings.set_value("AutoDetect", &value);
            }
            None => {
                let _ = settings.delete_value("AutoDetect");
            }
        }
    }

    refresh_wininet_proxy();

    let after = read_raw()?;
    let matches = after.proxy_enable == backup.proxy_enable
        && after.proxy_server == backup.proxy_server
        && after.proxy_override == backup.proxy_override
        && after.auto_config_url == backup.auto_config_url
        && after.auto_detect == backup.auto_detect;

    if !matches {
        // Keep the sentinel dirty so a later run can retry the restore.
        return Err(format!(
            "Proxy ayarları yazıldı ancak doğrulanamadı. Beklenen: ProxyEnable={} ProxyServer={:?} \
             AutoConfigURL={:?}; okunan: ProxyEnable={} ProxyServer={:?} AutoConfigURL={:?}.",
            backup.proxy_enable,
            backup.proxy_server,
            backup.auto_config_url,
            after.proxy_enable,
            after.proxy_server,
            after.auto_config_url
        ));
    }

    let mut clean = backup.clone();
    clean.dirty_sentinel = false;
    clean.winhttp_applied = false;
    write_backup(&clean)?;

    Ok(RestoreReport {
        status: "restored".to_string(),
        proxy_enable: after.proxy_enable,
        proxy_server: after.proxy_server.clone(),
        message: format!(
            "Orijinal proxy ayarları geri yüklendi (ProxyEnable={}, ProxyServer={:?}).",
            after.proxy_enable, after.proxy_server
        ),
    })
}

/// Runs at process start. If the previous session left `dirty_sentinel = true`
/// (BSOD, power loss, Task Manager kill), the original proxy is restored immediately.
/// Returns `(clean_boot, recovered)`.
pub fn run_startup_sentinel_check() -> (bool, bool) {
    match read_backup() {
        Some(backup) if backup.dirty_sentinel => match restore_system_proxy(true) {
            Ok(report) if report.restored() => (false, true),
            _ => (false, false),
        },
        _ => (true, false),
    }
}

/// Human-readable one-liner used in the UI footer / diagnostics.
pub fn describe_current() -> String {
    match read_raw() {
        Ok(state) => format!(
            "ProxyEnable={} ProxyServer={:?} AutoConfigURL={:?}",
            state.proxy_enable, state.proxy_server, state.auto_config_url
        ),
        Err(e) => e,
    }
}
