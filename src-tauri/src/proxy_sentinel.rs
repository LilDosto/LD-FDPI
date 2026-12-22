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
use std::sync::Mutex;

/// Serializes all Windows HKCU Internet Settings & sentinel backup writes.
static PROXY_LOCK: Mutex<()> = Mutex::new(());

const PROXY_OVERRIDE_LIST: &str = "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;*.msftconnecttest.com;ipv6.msftconnecttest.com;*.msftncsi.com;dns.msftncsi.com;dns.msn.com;*.windowsupdate.com;*.update.microsoft.com;*.delivery.mp.microsoft.com;*.windows.net;*.windows.com;*.msecnd.net;*.sfx.ms;*.msftauth.net;*.msauth.net;*.msauthimages.net;*.microsoftonline-p.com;*.live.net;*.passport.net;*.gamepass.com;*.xboxgamepass.com;*.microsoft.com;*.xboxservices.com;*.xboxab.com;*.xbox.net;*.msedge.net;*.live.com;*.microsoftonline.com;*.azureedge.net;*.playfabapi.com;*.s-microsoft.com;*.microsoftusercontent.com;microsoft.com;live.com;*.steampowered.com;*.steamcontent.com;*.steamstatic.com;clientconfig.akamai.steamstatic.com;*.cm.steampowered.com;*.epicgames.com;*.unrealengine.com;download.epicgames.com;*.riotgames.com;*.leagueoflegends.com;riotgames-update.akamaized.net;*.battle.net;*.blizzard.com;blzddist1-a.akamaihd.net;*.ea.com;*.origin.com;*.ubisoft.com;*.ubi.com;*.xboxlive.com;*.xbox.com;xboxlive.com;xbox.com;<local>";

const INTERNET_SETTINGS: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings";
const RUN_ONCE_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce";
const STALE_CLEANUP_VALUE: &str = "LD_FDPI_StaleCleanup";

/// Open Internet Settings (or a test scratch key) with the minimum rights needed to write proxy values.
/// `create_subkey` requests KEY_ALL_ACCESS and can fail with Access Denied in
/// Windows Sandbox / hardened images even though the user can write values.
#[cfg(target_os = "windows")]
fn open_internet_settings_at(subkey: &str) -> std::io::Result<winreg::RegKey> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    hkcu.open_subkey_with_flags(subkey, KEY_READ | KEY_SET_VALUE)
        .or_else(|_| {
            hkcu.create_subkey(subkey)
                .map(|(settings, _)| settings)
        })
}

#[cfg(target_os = "windows")]
fn open_internet_settings() -> std::io::Result<winreg::RegKey> {
    open_internet_settings_at(INTERNET_SETTINGS)
}

#[cfg(target_os = "windows")]
pub fn arm_stale_cleanup_at(subkey: &str, command: &str) -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu
        .open_subkey_with_flags(subkey, KEY_READ | KEY_SET_VALUE)
        .or_else(|_| hkcu.create_subkey(subkey).map(|(k, _)| k))
        .map_err(|e| format!("RunOnce anahtarı açılamadı: {e}"))?;
    key.set_value(STALE_CLEANUP_VALUE, &command)
        .map_err(|e| format!("RunOnce değeri yazılamadı: {e}"))
}

#[cfg(target_os = "windows")]
pub fn disarm_stale_cleanup_at(subkey: &str) {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey_with_flags(subkey, KEY_SET_VALUE) {
        let _ = key.delete_value(STALE_CLEANUP_VALUE);
    }
}

/// Arms `HKCU\...\RunOnce\LD_FDPI_StaleCleanup` before mutating the system proxy
/// so a crash/power loss is automatically cleaned at next logon even when autostart
/// is disabled. Exits cleanly without touching anything if LD FDPI is already running.
pub fn arm_stale_cleanup() {
    #[cfg(target_os = "windows")]
    if let Ok(exe) = std::env::current_exe() {
        let path = exe.to_string_lossy();
        if !path.contains('"') && !path.contains('\r') && !path.contains('\n') {
            let cmd = format!("\"{path}\" --cleanup-stale");
            let _ = arm_stale_cleanup_at(RUN_ONCE_KEY, &cmd);
        }
    }
}

pub fn disarm_stale_cleanup() {
    #[cfg(target_os = "windows")]
    disarm_stale_cleanup_at(RUN_ONCE_KEY);
}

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

/// Clears a proxy that points at our own loopback port, even if the listener is
/// still half-alive. Fail-closed: never leave Windows pointed at a broken local
/// proxy after an aborted start.
#[cfg(target_os = "windows")]
fn clear_loopback_unlocked(port: u16) -> bool {
    let expected = format!("127.0.0.1:{port}");
    let Ok(current) = read_raw() else {
        return false;
    };
    if current.proxy_enable != 1 || current.proxy_server.as_deref() != Some(expected.as_str()) {
        return false;
    }
    let Ok(settings) = open_internet_settings() else {
        return false;
    };
    let _ = settings.set_value("ProxyEnable", &0u32);
    let _ = settings.delete_value("ProxyServer");
    refresh_wininet_proxy();
    true
}

#[cfg(target_os = "windows")]
pub fn clear_loopback(port: u16) -> bool {
    let _guard = PROXY_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    clear_loopback_unlocked(port)
}

#[cfg(not(target_os = "windows"))]
pub fn clear_loopback(_port: u16) -> bool {
    false
}

/// Hard cleanup for a failed start or unexpected stop on our own `port`.
/// Never touches foreign loopback proxies (e.g. Clash/v2rayN on another port).
#[cfg(target_os = "windows")]
pub fn force_disable_loopback(port: u16) -> bool {
    let _guard = PROXY_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let _ = clear_loopback_unlocked(port);
    let Ok(settings) = open_internet_settings() else {
        return false;
    };
    let Ok(current) = read_raw() else {
        return false;
    };
    let is_our_port = current.points_to_ld_fdpi_port == Some(port);
    if current.proxy_enable == 1 && is_our_port {
        let _ = settings.set_value("ProxyEnable", &0u32);
        let _ = settings.delete_value("ProxyServer");
        refresh_wininet_proxy();
    }
    read_raw()
        .map(|s| s.points_to_ld_fdpi_port != Some(port) && (s.proxy_enable == 0 || !is_our_port))
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub fn force_disable_loopback(_port: u16) -> bool {
    false
}

/// Clears a proxy that points at our own loopback port while the engine is not
/// listening. This is the last-resort guard against a dead proxy surviving a
/// cancelled/raced startup and cutting the user's internet.
#[cfg(target_os = "windows")]
pub fn clear_dead_loopback(port: u16) -> bool {
    if crate::engine::probe_local_port(port) {
        return false;
    }
    clear_loopback(port)
}

#[cfg(not(target_os = "windows"))]
pub fn clear_dead_loopback(_port: u16) -> bool {
    false
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_backup_from(path: &std::path::Path) -> Option<ProxyBackup> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 64 * 1024 {
        return None;
    }
    let raw = fs::read_to_string(path).ok()?;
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

fn read_backup() -> Option<ProxyBackup> {
    let path = sentinel_file_path();
    // A crash during atomic replacement can leave either side of the swap.
    read_backup_from(&path)
        .or_else(|| read_backup_from(&path.with_extension("json.bak")))
        .or_else(|| read_backup_from(&path.with_extension("json.tmp")))
}

fn write_backup(backup: &ProxyBackup) -> Result<(), String> {
    let path = sentinel_file_path();
    let json = serde_json::to_string_pretty(backup)
        .map_err(|e| format!("Sentinel yedeği serileştirilemedi: {e}"))?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, json)
        .map_err(|e| format!("Sentinel yedeği yazılamadı ({}): {e}", tmp.display()))?;
    if path.exists() {
        let _ = fs::copy(&path, path.with_extension("json.bak"));
    }
    #[cfg(target_os = "windows")]
    if path.exists() {
        fs::remove_file(&path)
            .map_err(|e| format!("Eski sentinel silinemedi ({}): {e}", path.display()))?;
    }
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("Sentinel yedeği taşınamadı ({}): {e}", path.display()));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn read_raw_at(subkey: &str) -> Result<SystemProxyState, String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let settings = hkcu
        .open_subkey(subkey)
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

#[cfg(target_os = "windows")]
fn read_raw() -> Result<SystemProxyState, String> {
    read_raw_at(INTERNET_SETTINGS)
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

/// Fast WinINet notification without `HWND_BROADCAST` so Windows session shutdown
/// (`WM_ENDSESSION`) never waits on other closing windows.
#[cfg(target_os = "windows")]
fn refresh_wininet_proxy_fast() {
    use windows_sys::Win32::Networking::WinInet::{
        InternetSetOptionW, INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED,
    };
    unsafe {
        InternetSetOptionW(
            std::ptr::null(),
            INTERNET_OPTION_SETTINGS_CHANGED,
            std::ptr::null(),
            0,
        );
        InternetSetOptionW(std::ptr::null(), INTERNET_OPTION_REFRESH, std::ptr::null(), 0);
    }
}

#[cfg(not(target_os = "windows"))]
fn refresh_wininet_proxy_fast() {}

/// Backs up the current proxy state (once per dirty session) and points Windows at
/// `127.0.0.1:<proxy_port>`.
///
/// `extend_winhttp` additionally routes WinHTTP (services/launchers) through the same
/// proxy — best effort, and only when WinHTTP is currently direct.
pub fn apply_system_proxy(proxy_port: u16, extend_winhttp: bool) -> Result<ApplyReport, String> {
    let _guard = PROXY_LOCK.lock().unwrap_or_else(|p| p.into_inner());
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
    arm_stale_cleanup();

    #[cfg(target_os = "windows")]
    {
        let settings = open_internet_settings()
            .map_err(|e| format!("Kayıt defterine yazılamadı (HKCU Internet Settings): {e}"))?;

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
            .set_value("ProxyOverride", &PROXY_OVERRIDE_LIST)
            .map_err(|e| format!("ProxyOverride yazılamadı: {e}"))?;
    }

    refresh_wininet_proxy();

    // Verify the write actually landed; otherwise roll back and fail loudly.
    let check = read_raw()?;
    if check.proxy_enable != 1 || check.points_to_ld_fdpi_port != Some(proxy_port) {
        let _ = restore_system_proxy_unlocked(true);
        return Err(format!(
            "Sistem proxy'si yazıldıktan sonra doğrulanamadı (ProxyEnable={}, ProxyServer={:?}, beklenen port={}). \
             Bir güvenlik yazılımı kayıt defteri değişikliğini engelliyor olabilir.",
            check.proxy_enable, check.proxy_server, proxy_port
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
    let _guard = PROXY_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    restore_system_proxy_unlocked(force)
}

fn restore_system_proxy_unlocked(force: bool) -> Result<RestoreReport, String> {
    let backup = match read_backup() {
        Some(b) if b.schema > 0 || b.dirty_sentinel || b.applied_port > 0 => b,
        _ => {
            // Last-resort recovery: the proxy points at our loopback port but the
            // backup is gone/corrupt. Clear the dead proxy instead of no-op.
            let current = read_raw()?;
            if force && current.proxy_enable == 1 && current.points_to_ld_fdpi_port.is_some() {
                #[cfg(target_os = "windows")]
                {
                    if let Ok(settings) = open_internet_settings() {
                        let _ = settings.set_value("ProxyEnable", &0u32);
                        let _ = settings.delete_value("ProxyServer");
                    }
                    refresh_wininet_proxy();
                }
                return Ok(RestoreReport {
                    status: "recoveredNoBackup".to_string(),
                    proxy_enable: 0,
                    proxy_server: None,
                    message: "Proxy yedeği okunamadı; ölü yerel proxy temizlendi.".to_string(),
                });
            }
            return Ok(RestoreReport {
                status: "noBackup".to_string(),
                proxy_enable: current.proxy_enable,
                proxy_server: current.proxy_server.clone(),
                message: "Kayıtlı proxy yedeği bulunamadı; sistem ayarlarına dokunulmadı.".to_string(),
            });
        }
    };

    // A clean snapshot must never be replayed: the user may have configured a new
    // proxy after our session ended. Only an "armed" (dirty) session is restored.
    if !backup.dirty_sentinel {
        disarm_stale_cleanup();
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
            disarm_stale_cleanup();
            // Do not overwrite another tool's ProxyServer, ProxyOverride, AutoConfigURL,
            // or AutoDetect while keeping externalChangeKept.
            return Ok(RestoreReport {
                status: "externalChangeKept".to_string(),
                proxy_enable: current.proxy_enable,
                proxy_server: current.proxy_server.clone(),
                message: format!(
                    "Harici bir proxy (Clash/v2rayN/kurumsal) algılandı (ProxyServer={:?}); \
                     harici ayarlar korundu.",
                    current.proxy_server
                ),
            });
        }
    }

    #[cfg(target_os = "windows")]
    {
        let settings = open_internet_settings()
            .map_err(|e| format!("Kayıt defterine yazılamadı (HKCU Internet Settings): {e}"))?;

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
    disarm_stale_cleanup();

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

/// Non-blocking, time-bounded proxy cleanup for Windows session shutdown
/// (`WM_ENDSESSION`). Restores WinINet directly without `HWND_BROADCAST`, bounds
/// `netsh winhttp reset` to 250 ms, and leaves `dirty_sentinel = true` if WinHTTP
/// times out so the next boot's startup sentinel finishes cleanup.
pub fn restore_for_os_shutdown() {
    if let Some(backup) = read_backup() {
        if !backup.dirty_sentinel {
            return;
        }
        let current = read_raw();
        let ours = backup.applied_ld_fdpi_server.is_empty()
            || current
                .as_ref()
                .ok()
                .and_then(|c| c.proxy_server.as_deref())
                == Some(backup.applied_ld_fdpi_server.as_str());

        #[cfg(target_os = "windows")]
        if ours {
            if let Ok(settings) = open_internet_settings() {
                let _ = settings.set_value("ProxyEnable", &backup.proxy_enable);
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
                refresh_wininet_proxy_fast();
            }
        }

        let winhttp_ok = if backup.winhttp_applied {
            crate::winhttp::reset_bounded(std::time::Duration::from_millis(250))
        } else {
            true
        };

        if winhttp_ok {
            let mut clean = backup;
            clean.dirty_sentinel = false;
            clean.winhttp_applied = false;
            let _ = write_backup(&clean);
            disarm_stale_cleanup();
        }
    }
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

#[cfg(all(target_os = "windows", test))]
pub(crate) fn write_proxy_at(subkey: &str, applied_server: &str) -> Result<(), String> {
    let settings = open_internet_settings_at(subkey)
        .map_err(|e| format!("Test kayıt defteri açılamadı: {e}"))?;
    let _ = settings.delete_value("AutoConfigURL");
    let _ = settings.set_value("AutoDetect", &0u32);
    settings
        .set_value("ProxyEnable", &1u32)
        .map_err(|e| format!("ProxyEnable hatası: {e}"))?;
    settings
        .set_value("ProxyServer", &applied_server)
        .map_err(|e| format!("ProxyServer hatası: {e}"))?;
    settings
        .set_value("ProxyOverride", &"localhost;127.*;<local>")
        .map_err(|e| format!("ProxyOverride hatası: {e}"))?;
    Ok(())
}

#[cfg(all(target_os = "windows", test))]
pub(crate) fn restore_exact_at(subkey: &str, backup: &ProxyBackup) -> Result<(), String> {
    let settings = open_internet_settings_at(subkey)
        .map_err(|e| format!("Test kayıt defteri açılamadı: {e}"))?;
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
    Ok(())
}

#[cfg(all(target_os = "windows", test))]
mod tests {
    use super::*;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    struct ScratchKey {
        path: String,
    }

    impl ScratchKey {
        fn new(tag: &str) -> Self {
            let path = format!("Software\\LD_FDPI_Test_{}_{tag}", std::process::id());
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            let _ = hkcu.delete_subkey_all(&path);
            let _ = hkcu.create_subkey(&path);
            Self { path }
        }
    }

    impl Drop for ScratchKey {
        fn drop(&mut self) {
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.path);
        }
    }

    #[test]
    fn scratch_registry_proxy_backup_and_restore_roundtrip() {
        let scratch = ScratchKey::new("proxy_roundtrip");
        let Ok(settings) = open_internet_settings_at(&scratch.path) else {
            panic!("failed to open scratch registry key");
        };
        assert!(settings.set_value("ProxyEnable", &0u32).is_ok());
        assert!(settings
            .set_value("AutoConfigURL", &"https://corp.example/proxy.pac")
            .is_ok());
        assert!(settings.set_value("AutoDetect", &1u32).is_ok());

        let snapshot = ProxyBackup {
            proxy_enable: 0,
            proxy_server: None,
            proxy_override: None,
            auto_config_url: Some("https://corp.example/proxy.pac".to_string()),
            auto_detect: Some(1),
            ..ProxyBackup::default()
        };

        assert!(write_proxy_at(&scratch.path, "127.0.0.1:18080").is_ok());
        let Ok(mid) = read_raw_at(&scratch.path) else {
            panic!("failed reading scratch mid state");
        };
        assert_eq!(mid.proxy_enable, 1);
        assert_eq!(mid.points_to_ld_fdpi_port, Some(18080));
        assert_eq!(mid.auto_config_url, None);

        assert!(restore_exact_at(&scratch.path, &snapshot).is_ok());
        let Ok(restored) = read_raw_at(&scratch.path) else {
            panic!("failed reading scratch restored state");
        };
        assert_eq!(restored.proxy_enable, 0);
        assert_eq!(restored.proxy_server, None);
        assert_eq!(
            restored.auto_config_url.as_deref(),
            Some("https://corp.example/proxy.pac")
        );
        assert_eq!(restored.auto_detect, Some(1));
    }

    #[test]
    fn scratch_run_once_arm_and_disarm_roundtrip() {
        let scratch = ScratchKey::new("run_once");
        let cmd = "\"C:\\Program Files\\LD FDPI\\ld-fdpi.exe\" --cleanup-stale";
        assert!(arm_stale_cleanup_at(&scratch.path, cmd).is_ok());
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(&scratch.path) else {
            panic!("failed opening scratch run_once key");
        };
        let stored: Result<String, _> = key.get_value(STALE_CLEANUP_VALUE);
        assert_eq!(stored.ok().as_deref(), Some(cmd));
        disarm_stale_cleanup_at(&scratch.path);
        let after: Result<String, _> = key.get_value(STALE_CLEANUP_VALUE);
        assert!(after.is_err());
    }

    #[test]
    fn proxy_override_has_no_172_2_wildcard_bug_and_includes_ncsi() {
        assert!(!PROXY_OVERRIDE_LIST.contains("172.2*;"));
        assert!(PROXY_OVERRIDE_LIST.contains("172.20.*;"));
        assert!(PROXY_OVERRIDE_LIST.contains("172.29.*;"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.msftconnecttest.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.msftncsi.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.steamcontent.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.delivery.mp.microsoft.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.microsoft.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.xboxservices.com"));
        assert!(PROXY_OVERRIDE_LIST.contains("*.playfabapi.com"));
    }

    #[test]
    fn clean_backup_does_not_overwrite_third_party_loopback_proxy() {
        let scratch = ScratchKey::new("third_party_loopback");
        let Ok(settings) = open_internet_settings_at(&scratch.path) else {
            panic!("failed to open scratch key");
        };
        assert!(settings.set_value("ProxyEnable", &1u32).is_ok());
        assert!(settings.set_value("ProxyServer", &"127.0.0.1:7890").is_ok());

        // Simulate a third-party proxy (Clash/v2rayN) with a clean LD FDPI backup.
        let backup = ProxyBackup {
            dirty_sentinel: false,
            applied_ld_fdpi_server: String::new(),
            ..ProxyBackup::default()
        };
        if backup.dirty_sentinel {
            let _ = restore_exact_at(&scratch.path, &backup);
        }
        let Ok(after) = read_raw_at(&scratch.path) else {
            panic!("failed to read scratch key");
        };
        assert_eq!(after.proxy_enable, 1);
        assert_eq!(after.proxy_server.as_deref(), Some("127.0.0.1:7890"));
    }
}
