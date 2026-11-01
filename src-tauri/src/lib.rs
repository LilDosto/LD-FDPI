//! LD FDPI — Tauri v2 backend.
//!
//! "Set & forget" design:
//!  * `%LOCALAPPDATA%\LD-FDPI\config.json` is read before the webview loads.
//!  * With `auto_connect` on, the engine + system proxy start during `setup`,
//!    without waiting for React.
//!  * A 15-second supervisor restarts the engine silently after a crash or wake.
//!  * Autostart is a Task Scheduler entry with `RunLevel = HighestAvailable`, so the
//!    elevated executable starts at logon without a UAC prompt.

pub mod autostart;
pub mod config;
pub mod engine;
pub mod pac_server;
pub mod proxy_sentinel;
pub mod winhttp;

use config::AppConfig;
use engine::{EngineConfig, ProbeSummary};
use pac_server::PacHandle;
use proxy_sentinel::{RestoreReport, SystemProxyState};
use serde::Serialize;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use sysinfo::{Pid, System};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, RunEvent, State, WindowEvent,
};

// ---------------------------------------------------------------------------
// Crash-safe state
// ---------------------------------------------------------------------------

/// PID of the currently running sidecar. The panic hook kills it without taking
/// any mutex (a panicking thread may still hold the state lock).
static CHILD_PID: AtomicU32 = AtomicU32::new(0);

/// Recovers a poisoned mutex instead of panicking (`unwrap` is forbidden here).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn terminate_child(child: Child) {
    CHILD_PID.store(0, Ordering::SeqCst);
    engine::terminate_child(child);
}

/// Last-resort fail-safe: runs before the process dies from a panic.
///
/// 1. kills the elevated sidecar by PID (Win32, no locks),
/// 2. restores the original proxy / WinHTTP configuration,
/// 3. writes a panic log and exits with a non-zero status.
fn panic_cleanup(info: &std::panic::PanicHookInfo<'_>) {
    let location = info
        .location()
        .map(|loc| format!("{}:{}", loc.file(), loc.line()))
        .unwrap_or_else(|| "unknown".to_string());
    let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic payload".to_string()
    };

    let line = format!("PANIC {location} :: {message}\n");
    let log_path = engine::app_data_dir().join("panic.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = file.write_all(line.as_bytes());
    }
    eprintln!("[LD FDPI][PANIC] {line}");

    let pid = CHILD_PID.swap(0, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    if pid != 0 {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, TerminateProcess, PROCESS_TERMINATE,
        };
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !handle.is_null() {
                let _ = TerminateProcess(handle, 1);
                let _ = windows_sys::Win32::Foundation::CloseHandle(handle);
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = pid;

    // Restores WinINet, WinHTTP (if we changed it) and clears the dirty sentinel.
    let _ = proxy_sentinel::restore_system_proxy(true);

    // Do not continue running an elevated process in an unknown state.
    std::process::exit(1);
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| panic_cleanup(info)));
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

pub struct Runtime {
    pub connected: bool,
    pub desired_connected: bool,
    pub connecting: bool,
    pub child: Option<Child>,
    pub config: EngineConfig,
    pub generation: u64,
    pub sidecar_path: Option<PathBuf>,
    pub last_probe: Option<ProbeSummary>,
    pub last_error: Option<String>,
    pub winhttp_applied: bool,
    pub recovered_once: bool,
}

pub struct AppState {
    pub inner: Arc<Mutex<Runtime>>,
    pub app_config: Arc<Mutex<AppConfig>>,
    pub pac: Mutex<Option<PacHandle>>,
    pub pac_running: Arc<AtomicBool>,
    pub sentinel_clean_boot: bool,
    pub sentinel_recovered: bool,
    pub autostart_effective: AtomicBool,
    pub autostart_error: Mutex<Option<String>>,
}

impl AppState {
    fn new(
        clean_boot: bool,
        recovered: bool,
        cfg: AppConfig,
        autostart_effective: bool,
        autostart_error: Option<String>,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Runtime {
                connected: false,
                desired_connected: cfg.auto_connect,
                connecting: false,
                child: None,
                config: cfg.engine_config(),
                generation: 0,
                sidecar_path: None,
                last_probe: None,
                last_error: None,
                winhttp_applied: false,
                recovered_once: false,
            })),
            app_config: Arc::new(Mutex::new(cfg)),
            pac: Mutex::new(None),
            pac_running: Arc::new(AtomicBool::new(false)),
            sentinel_clean_boot: clean_boot,
            sentinel_recovered: recovered,
            autostart_effective: AtomicBool::new(autostart_effective),
            autostart_error: Mutex::new(autostart_error),
        }
    }
}

// ---------------------------------------------------------------------------
// Wire types
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitialStateResponse {
    pub is_connected: bool,
    pub desired_connected: bool,
    pub connecting: bool,
    pub engine_found: bool,
    pub engine_path: String,
    pub engine_version: String,
    pub local_ip: String,
    pub pac_running: bool,
    pub config: AppConfig,
    pub autostart_effective: bool,
    pub autostart_error: Option<String>,
    pub is_admin: bool,
    pub system_proxy: SystemProxyState,
    pub winhttp_status: String,
    pub memory_mb: f64,
    pub app_version: String,
    pub sentinel_clean_last_boot: bool,
    pub sentinel_recovered: bool,
    pub last_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusResponse {
    pub is_connected: bool,
    pub desired_connected: bool,
    pub connecting: bool,
    pub engine_alive: bool,
    pub proxy_routed: bool,
    pub pac_running: bool,
    pub window_visible: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub last_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectResponse {
    pub connected: bool,
    pub proxy_ok: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub proxy_backup_saved: bool,
    pub sentinel_armed: bool,
    pub winhttp_applied: bool,
    pub cli_args: Vec<String>,
    pub engine_path: String,
    pub engine_version: String,
    pub message: String,
    pub warning: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisconnectResponse {
    pub connected: bool,
    pub restored_original_proxy: bool,
    pub external_proxy_detected: bool,
    pub sentinel_disarmed: bool,
    pub status: String,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoftRestartResponse {
    pub restarted: bool,
    pub latency_ms: u64,
    pub cli_args: Vec<String>,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyResponse {
    pub proxy_ok: bool,
    pub discord_ok: bool,
    pub web_ok: bool,
    pub latency_ms: u64,
    pub resolver: String,
    pub engine_alive: bool,
    pub detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LanToggleResponse {
    pub enabled: bool,
    pub pac_url: String,
    pub manual_proxy: String,
    pub max_connections: usize,
    pub firewall_rule_updated: bool,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SentinelRestoreResponse {
    pub restored: bool,
    pub status: String,
    pub message: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveConfigResponse {
    pub config: AppConfig,
    pub autostart_effective: bool,
    pub warning: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticItem {
    pub id: String,
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

fn diag(id: &str, name: &str, passed: bool, detail: impl Into<String>) -> DiagnosticItem {
    DiagnosticItem {
        id: id.to_string(),
        name: name.to_string(),
        passed,
        detail: detail.into(),
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn validate_config(cfg: &EngineConfig) -> Result<(), String> {
    if cfg.proxy_port < 1024 {
        return Err(format!(
            "Proxy portu 1024 veya üzeri olmalı (verilen: {}).",
            cfg.proxy_port
        ));
    }
    if cfg.pac_port < 1024 {
        return Err(format!(
            "PAC portu 1024 veya üzeri olmalı (verilen: {}).",
            cfg.pac_port
        ));
    }
    if cfg.proxy_port == cfg.pac_port {
        return Err("Proxy portu ile PAC portu aynı olamaz.".to_string());
    }
    if !matches!(cfg.bypass_mode, 0..=2) {
        return Err("Geçersiz bypass modu (0, 1 veya 2 olmalı).".to_string());
    }
    if !matches!(cfg.chunk_size, 4 | 8 | 16) {
        return Err("Geçersiz chunk boyutu (yalnızca 4, 8 veya 16).".to_string());
    }
    if !matches!(cfg.connection_mode.as_str(), "normal" | "game") {
        return Err("Geçersiz çalışma modu.".to_string());
    }
    if !matches!(cfg.doh_provider.as_str(), "cloudflare" | "google" | "adguard") {
        return Err("Geçersiz DoH sağlayıcısı.".to_string());
    }
    Ok(())
}

fn engine_alive(inner: &Arc<Mutex<Runtime>>) -> bool {
    let mut rt = match inner.lock() {
        Ok(g) => g,
        Err(_) => return false,
    };
    match rt.child.as_mut() {
        Some(child) => matches!(child.try_wait(), Ok(None)),
        None => false,
    }
}

fn proxy_routed(port: u16) -> bool {
    proxy_sentinel::system_proxy_state()
        .map(|s| s.proxy_enable == 1 && s.points_to_ld_fdpi_port == Some(port))
        .unwrap_or(false)
}

#[cfg(target_os = "windows")]
fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(target_os = "windows"))]
fn is_admin() -> bool {
    false
}

fn memory_mb() -> f64 {
    let mut sys = System::new_all();
    sys.refresh_all();
    let mb = sys
        .process(Pid::from_u32(std::process::id()))
        .map(|p| (p.memory() as f64) / (1024.0 * 1024.0))
        .unwrap_or(0.0);
    (mb * 10.0).round() / 10.0
}

fn persist_engine_choice(app_config: &Arc<Mutex<AppConfig>>, cfg: &EngineConfig) {
    if let Ok(mut saved) = app_config.lock() {
        saved.update_from_engine(cfg);
        let _ = saved.save();
    }
}

/// Applies the saved autostart intent and updates the effective flag.
fn sync_autostart(state: &AppState) -> (bool, Option<String>) {
    let enabled = state
        .app_config
        .lock()
        .map(|c| c.auto_start)
        .unwrap_or(false);

    match autostart::apply(enabled) {
        Ok(effective) => {
            state.autostart_effective.store(effective, Ordering::SeqCst);
            if let Ok(mut err) = state.autostart_error.lock() {
                *err = if effective == enabled {
                    None
                } else {
                    Some("Görev Zamanlayıcı görevi oluşturulamadı.".to_string())
                };
            }
            (effective, None)
        }
        Err(e) => {
            let effective = autostart::is_enabled();
            state.autostart_effective.store(effective, Ordering::SeqCst);
            if let Ok(mut err) = state.autostart_error.lock() {
                *err = Some(e.clone());
            }
            (effective, Some(e))
        }
    }
}

fn shutdown_all(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut pac) = state.pac.lock() {
            if let Some(handle) = pac.take() {
                handle.stop();
            }
        }
        state.pac_running.store(false, Ordering::SeqCst);

        let child = {
            let mut rt = match state.inner.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.child.take()
        };
        if let Some(child) = child {
            terminate_child(child);
        }
        let _ = proxy_sentinel::restore_system_proxy(false);
    }
}

/// Keeps the tunnel alive without user interaction.
fn start_supervisor(
    inner: Arc<Mutex<Runtime>>,
    app_config: Arc<Mutex<AppConfig>>,
    pac_running: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut last_tick = Instant::now();
        let mut last_failure: Option<Instant> = None;

        loop {
            std::thread::sleep(Duration::from_secs(15));
            let now = Instant::now();
            let slept = now.duration_since(last_tick);
            last_tick = now;
            let woke = slept > Duration::from_secs(45);

            let (desired, connecting, connected, port, cfg, applied_game) = {
                let rt = lock(&inner);
                (
                    rt.desired_connected,
                    rt.connecting,
                    rt.connected,
                    rt.config.proxy_port,
                    rt.config.clone(),
                    rt.winhttp_applied,
                )
            };

            if !desired || connecting {
                continue;
            }

            // Simple backoff so a broken network does not spawn an engine every 15s.
            if let Some(failed_at) = last_failure {
                if failed_at.elapsed() < Duration::from_secs(30) {
                    continue;
                }
            }

            let lan_allowed = pac_running.load(Ordering::SeqCst);
            let alive = engine_alive(&inner);
            let routed = proxy_routed(port);
            let game_ok = !cfg.is_game_mode() || applied_game;

            if alive && routed && !woke && game_ok {
                continue;
            }

            // Another tool (Clash/v2rayN) took over the system proxy: do not fight it.
            if !routed && !woke {
                let external = proxy_sentinel::system_proxy_state()
                    .ok()
                    .and_then(|s| s.proxy_server)
                    .map(|s| !s.starts_with("127.0.0.1:") && s != format!("127.0.0.1:{port}"))
                    .unwrap_or(false);
                if external {
                    continue;
                }
            }

            let result = if alive && connected {
                do_restart(inner.clone(), app_config.clone(), cfg, lan_allowed).map(|_| ())
            } else {
                do_start(inner.clone(), app_config.clone(), cfg, lan_allowed).map(|_| ())
            };

            if let Err(e) = result {
                let mut rt = lock(&inner);
                rt.last_error = Some(e);
                rt.connected = false;
                last_failure = Some(Instant::now());
            } else {
                last_failure = None;
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Core operations (blocking, executed on a worker thread)
// ---------------------------------------------------------------------------

fn do_start(
    inner: Arc<Mutex<Runtime>>,
    app_config: Arc<Mutex<AppConfig>>,
    mut cfg: EngineConfig,
    lan_allowed: bool,
) -> Result<ConnectResponse, String> {
    // 0.0.0.0 is only possible while the LAN PAC/firewall layer is active.
    if !lan_allowed {
        cfg.lan_sharing = false;
    }
    validate_config(&cfg)?;

    {
        let mut rt = lock(&inner);
        if rt.connecting {
            return Err("Bağlantı zaten kuruluyor.".to_string());
        }
        if rt.connected {
            return Err("Zaten bağlısınız. Önce bağlantıyı kesin.".to_string());
        }
        rt.connecting = true;
        rt.last_error = None;
    }

    let result = do_start_inner(&inner, &cfg);
    {
        let mut rt = lock(&inner);
        rt.connecting = false;
        if let Err(ref e) = result {
            rt.last_error = Some(e.clone());
        }
    }

    if result.is_ok() {
        persist_engine_choice(&app_config, &cfg);
    }
    result
}

fn do_start_inner(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
) -> Result<ConnectResponse, String> {
    // Remove orphaned engines first so their listener does not look like a conflict.
    engine::hunt_zombie_processes();

    if !engine::port_is_free(cfg.proxy_port, cfg.lan_sharing) {
        return Err(format!(
            "{} portu zaten kullanımda. Clash/v2rayN gibi bir proxy veya eski bir SpoofDPI \
             süreci bu portu tutuyor olabilir. Ayarlardan farklı bir port seçin.",
            cfg.proxy_port
        ));
    }

    let (mut child, path, args) = engine::spawn_sidecar(cfg)?;
    CHILD_PID.store(child.id(), Ordering::SeqCst);

    if let Err(e) = engine::wait_until_listening(cfg.proxy_port, Duration::from_secs(8), &mut child)
    {
        terminate_child(child);
        return Err(e);
    }

    let probe = engine::probe_connectivity(cfg.proxy_port);
    if !probe.proxy_ok || (!probe.discord_ok && !probe.web_ok) {
        terminate_child(child);
        return Err(format!(
            "SpoofDPI dinlemeye başladı ancak proxy üzerinden doğrulanmış TLS bağlantısı kurulamadı.\n{}\n\
             Öneri: Bypass modunu değiştirin (Güçlü / 4 bayt) ve tekrar deneyin.",
            probe.detail
        ));
    }

    // Engine is proven healthy: now (and only now) redirect Windows traffic.
    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_game_mode()) {
        Ok(a) => a,
        Err(e) => {
            let _ = proxy_sentinel::restore_system_proxy(true);
            terminate_child(child);
            return Err(e);
        }
    };

    let generation = {
        let mut rt = lock(inner);
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = true;
        rt.desired_connected = true;
        rt.child = Some(child);
        rt.config = cfg.clone();
        rt.sidecar_path = Some(path.clone());
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    let mut warning = applied.warning.clone();
    let mut message = if probe.discord_ok {
        format!(
            "SpoofDPI {} başlatıldı; discord.com TLS el sıkışması proxy üzerinden doğrulandı. \
             Sistem proxy'si 127.0.0.1:{} adresine yönlendirildi.",
            engine::ENGINE_VERSION,
            cfg.proxy_port
        )
    } else {
        warning = Some(match warning {
            Some(w) => format!(
                "discord.com TLS doğrulanamadı. {w}"
            ),
            None => "discord.com için TLS yanıtı alınamadı; kontrol sitesi çalışıyor. \
                     Güçlü modu (4 bayt) deneyin."
                .to_string(),
        });
        format!(
            "SpoofDPI {} başlatıldı; genel internet erişimi doğrulandı ancak discord.com \
             doğrulanamadı.",
            engine::ENGINE_VERSION
        )
    };

    if cfg.is_game_mode() {
        message = if applied.winhttp_applied {
            format!("{message} Oyun Modu: WinHTTP + WinINet etkin.")
        } else {
            format!("{message} Oyun Modu seçildi ancak WinHTTP uygulanamadı; WinINet aktif.")
        };
    }

    Ok(ConnectResponse {
        connected: true,
        proxy_ok: probe.proxy_ok,
        discord_verified: probe.discord_ok,
        web_verified: probe.web_ok,
        latency_ms: probe.connect_ms,
        proxy_backup_saved: applied.backup_saved,
        sentinel_armed: true,
        winhttp_applied: applied.winhttp_applied,
        cli_args: args,
        engine_path: path.display().to_string(),
        engine_version: engine::engine_version_string(),
        message,
        warning,
    })
}

fn do_stop(inner: Arc<Mutex<Runtime>>) -> Result<DisconnectResponse, String> {
    let (child, was_connected) = {
        let mut rt = lock(&inner);
        let was = rt.connected;
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = false;
        rt.desired_connected = false;
        rt.winhttp_applied = false;
        (rt.child.take(), was)
    };

    if let Some(child) = child {
        terminate_child(child);
    }

    let report: RestoreReport = proxy_sentinel::restore_system_proxy(false)?;
    let restored = report.restored();
    let external = report.status == "externalChangeKept";

    let message = if restored {
        format!(
            "Bağlantı kesildi. Orijinal proxy ayarları geri yüklendi (ProxyEnable={}).",
            report.proxy_enable
        )
    } else if external {
        report.message.clone()
    } else if report.status == "noBackup" {
        "Bağlantı kesildi, ancak kayıtlı bir proxy yedeği bulunmadığı için sistem ayarlarına dokunulmadı."
            .to_string()
    } else if was_connected {
        "Bağlantı kesildi. Sentinel zaten temiz durumdaydı.".to_string()
    } else {
        "Bağlantı zaten kapalıydı.".to_string()
    };

    Ok(DisconnectResponse {
        connected: false,
        restored_original_proxy: restored,
        external_proxy_detected: external,
        sentinel_disarmed: restored || external || report.status == "noBackup",
        status: report.status,
        message,
    })
}

fn do_restart(
    inner: Arc<Mutex<Runtime>>,
    app_config: Arc<Mutex<AppConfig>>,
    mut cfg: EngineConfig,
    lan_allowed: bool,
) -> Result<SoftRestartResponse, String> {
    if !lan_allowed {
        cfg.lan_sharing = false;
    }
    validate_config(&cfg)?;

    {
        let mut rt = lock(&inner);
        if rt.connecting {
            return Err("Bağlantı zaten kuruluyor.".to_string());
        }
        rt.connecting = true;
    }

    let result = do_restart_inner(&inner, &cfg);
    {
        let mut rt = lock(&inner);
        rt.connecting = false;
        if let Err(ref e) = result {
            rt.last_error = Some(e.clone());
        }
    }
    if result.is_ok() {
        persist_engine_choice(&app_config, &cfg);
    }
    result
}

fn do_restart_inner(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
) -> Result<SoftRestartResponse, String> {
    let (old_child, old_port) = {
        let mut rt = lock(inner);
        if !rt.connected {
            return Err("Canlı yenileme için önce bağlanın.".to_string());
        }
        let old_port = rt.config.proxy_port;
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = false;
        rt.desired_connected = true;
        rt.winhttp_applied = false;
        (rt.child.take(), old_port)
    };

    if let Some(child) = old_child {
        terminate_child(child);
    }

    if old_port != cfg.proxy_port {
        let _ = proxy_sentinel::restore_system_proxy(true);
    }

    let wait_until = Instant::now() + Duration::from_secs(3);
    while !engine::port_is_free(cfg.proxy_port, cfg.lan_sharing) && Instant::now() < wait_until {
        std::thread::sleep(Duration::from_millis(100));
    }
    if !engine::port_is_free(cfg.proxy_port, cfg.lan_sharing) {
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err(format!(
            "{} portu yeniden başlatma sırasında boşaltılamadı.",
            cfg.proxy_port
        ));
    }

    let (mut child, _path, args) = match engine::spawn_sidecar(cfg) {
        Ok(v) => v,
        Err(e) => {
            let _ = proxy_sentinel::restore_system_proxy(true);
            return Err(e);
        }
    };
    CHILD_PID.store(child.id(), Ordering::SeqCst);

    if let Err(e) = engine::wait_until_listening(cfg.proxy_port, Duration::from_secs(8), &mut child)
    {
        terminate_child(child);
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err(e);
    }

    let probe = engine::probe_connectivity(cfg.proxy_port);
    if !probe.proxy_ok || (!probe.discord_ok && !probe.web_ok) {
        terminate_child(child);
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err(format!(
            "Yeni motor ayarları doğrulanamadı, sistem proxy'si geri alındı.\n{}",
            probe.detail
        ));
    }

    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_game_mode()) {
        Ok(a) => a,
        Err(e) => {
            terminate_child(child);
            let _ = proxy_sentinel::restore_system_proxy(true);
            return Err(e);
        }
    };

    let generation = {
        let mut rt = lock(inner);
        rt.connected = true;
        rt.desired_connected = true;
        rt.child = Some(child);
        rt.config = cfg.clone();
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    Ok(SoftRestartResponse {
        restarted: true,
        latency_ms: probe.connect_ms,
        cli_args: args,
        message: format!(
            "Motor canlı olarak yenilendi (Mod {} | Chunk {} B | DoH {}).",
            cfg.bypass_mode, cfg.chunk_size, cfg.doh_provider
        ),
    })
}

/// Watches the sidecar. If it dies, the system proxy is restored immediately
/// instead of leaving the machine without internet.
fn arm_watchdog(inner: Arc<Mutex<Runtime>>, generation: u64) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(2000));

        let mut guard = lock(&inner);
        if guard.generation != generation || !guard.connected {
            break;
        }

        let died = match guard.child.as_mut() {
            Some(child) => matches!(child.try_wait(), Ok(Some(_)) | Err(_)),
            None => true,
        };

        if died {
            guard.child = None;
            guard.connected = false;
            guard.last_error = Some("SpoofDPI süreci beklenmedik şekilde kapandı.".to_string());
            drop(guard);
            CHILD_PID.store(0, Ordering::SeqCst);
            let _ = proxy_sentinel::restore_system_proxy(false);
            break;
        }
    });
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
fn get_initial_state(state: State<'_, AppState>) -> InitialStateResponse {
    let (connected, desired, connecting, path, last_error) = {
        let rt = lock(&state.inner);
        (
            rt.connected,
            rt.desired_connected,
            rt.connecting,
            rt.sidecar_path.clone(),
            rt.last_error.clone(),
        )
    };
    let app_cfg = lock(&state.app_config).clone();
    let resolved = engine::resolve_sidecar();
    let engine_path = path
        .clone()
        .or_else(|| resolved.as_ref().ok().cloned())
        .map(|p| p.display().to_string())
        .unwrap_or_default();

    InitialStateResponse {
        is_connected: connected,
        desired_connected: desired,
        connecting,
        engine_found: resolved.is_ok(),
        engine_path,
        engine_version: engine::engine_version_string(),
        local_ip: engine::detect_lan_ip(),
        pac_running: state.pac_running.load(Ordering::SeqCst),
        config: app_cfg,
        autostart_effective: state.autostart_effective.load(Ordering::SeqCst),
        autostart_error: lock(&state.autostart_error).clone(),
        is_admin: is_admin(),
        system_proxy: proxy_sentinel::system_proxy_state().unwrap_or(SystemProxyState {
            proxy_enable: 0,
            proxy_server: None,
            proxy_override: None,
            auto_config_url: None,
            auto_detect: None,
            points_to_ld_fdpi_port: None,
        }),
        winhttp_status: winhttp::describe(),
        memory_mb: memory_mb(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        sentinel_clean_last_boot: state.sentinel_clean_boot,
        sentinel_recovered: state.sentinel_recovered,
        last_error,
    }
}

#[tauri::command]
fn get_status(app: AppHandle, state: State<'_, AppState>) -> StatusResponse {
    let (connected, desired, connecting, port, probe, last_error) = {
        let rt = lock(&state.inner);
        (
            rt.connected,
            rt.desired_connected,
            rt.connecting,
            rt.config.proxy_port,
            rt.last_probe.clone(),
            rt.last_error.clone(),
        )
    };
    let alive = engine_alive(&state.inner);
    let window_visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);

    StatusResponse {
        is_connected: connected,
        desired_connected: desired,
        connecting,
        engine_alive: alive,
        proxy_routed: proxy_routed(port),
        pac_running: state.pac_running.load(Ordering::SeqCst),
        window_visible,
        discord_verified: probe.as_ref().map(|p| p.discord_ok).unwrap_or(false),
        web_verified: probe.as_ref().map(|p| p.web_ok).unwrap_or(false),
        latency_ms: probe.as_ref().map(|p| p.connect_ms).unwrap_or(0),
        last_error,
    }
}

#[tauri::command]
fn save_config(
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<SaveConfigResponse, String> {
    let mut cfg = config;
    // LAN listening is only valid while the PAC/firewall layer is actually running.
    cfg.lan_sharing = state.pac_running.load(Ordering::SeqCst);
    cfg.normalize();
    cfg.save()?;

    let previous_auto = lock(&state.app_config).auto_start;
    let effective_before = state.autostart_effective.load(Ordering::SeqCst);
    let error_before = lock(&state.autostart_error).clone();

    {
        let mut stored = lock(&state.app_config);
        *stored = cfg.clone();
    }

    let (effective, warning) = if previous_auto != cfg.auto_start {
        sync_autostart(&state)
    } else {
        (effective_before, error_before)
    };

    {
        let mut rt = lock(&state.inner);
        let lan = state.pac_running.load(Ordering::SeqCst);
        rt.config = cfg.engine_config();
        rt.config.lan_sharing = lan;
        if !cfg.auto_connect && !rt.connected {
            rt.desired_connected = false;
        }
    }

    Ok(SaveConfigResponse {
        config: cfg,
        autostart_effective: effective,
        warning,
    })
}

#[tauri::command]
async fn start_connection(
    state: State<'_, AppState>,
    config: EngineConfig,
) -> Result<ConnectResponse, String> {
    let inner = state.inner.clone();
    let app_config = state.app_config.clone();
    let lan_allowed = state.pac_running.load(Ordering::SeqCst);
    let result = tauri::async_runtime::spawn_blocking(move || {
        do_start(inner.clone(), app_config, config, lan_allowed)
    })
    .await
    .map_err(|e| format!("Bağlantı görevi çöktü: {e}"))?;

    if result.is_err() {
        let mut rt = lock(&state.inner);
        rt.desired_connected = false;
    }
    result
}

#[tauri::command]
async fn stop_connection(state: State<'_, AppState>) -> Result<DisconnectResponse, String> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || do_stop(inner))
        .await
        .map_err(|e| format!("Bağlantı kesme görevi çöktü: {e}"))?
}

#[tauri::command]
async fn soft_restart_engine(
    state: State<'_, AppState>,
    config: EngineConfig,
) -> Result<SoftRestartResponse, String> {
    let inner = state.inner.clone();
    let app_config = state.app_config.clone();
    let lan_allowed = state.pac_running.load(Ordering::SeqCst);
    tauri::async_runtime::spawn_blocking(move || {
        do_restart(inner, app_config, config, lan_allowed)
    })
    .await
    .map_err(|e| format!("Yenileme görevi çöktü: {e}"))?
}

#[tauri::command]
async fn verify_connectivity(
    state: State<'_, AppState>,
    doh_provider: Option<String>,
    proxy_port: Option<u16>,
) -> Result<VerifyResponse, String> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (connected, cfg) = {
            let rt = lock(&inner);
            (rt.connected, rt.config.clone())
        };
        let port = proxy_port.unwrap_or(cfg.proxy_port);
        let alive = engine_alive(&inner);

        let probe = engine::probe_connectivity(port);
        let engine_alive = alive && probe.proxy_ok;

        Ok(VerifyResponse {
            proxy_ok: probe.proxy_ok,
            discord_ok: probe.discord_ok,
            web_ok: probe.web_ok,
            latency_ms: probe.connect_ms,
            resolver: doh_provider.unwrap_or(cfg.doh_provider),
            engine_alive,
            detail: format!(
                "{}{}",
                if connected { "" } else { "Uygulama bağlı değil. " },
                probe.detail
            ),
        })
    })
    .await
    .map_err(|e| format!("Doğrulama görevi çöktü: {e}"))?
}

#[tauri::command]
async fn benchmark_doh_resolvers() -> Result<Vec<engine::ResolverBenchmark>, String> {
    tauri::async_runtime::spawn_blocking(engine::benchmark_all_doh_resolvers)
        .await
        .map_err(|e| format!("DoH testi çöktü: {e}"))
}

#[tauri::command]
async fn toggle_lan_sharing(
    state: State<'_, AppState>,
    enabled: bool,
    proxy_port: u16,
    pac_port: u16,
) -> Result<LanToggleResponse, String> {
    if proxy_port == pac_port {
        return Err("Proxy portu ile PAC portu aynı olamaz.".to_string());
    }

    let local_ip = engine::detect_lan_ip();

    if let Ok(mut pac) = state.pac.lock() {
        if let Some(handle) = pac.take() {
            handle.stop();
        }
    }
    state.pac_running.store(false, Ordering::SeqCst);

    let firewall_ok = tauri::async_runtime::spawn_blocking(move || {
        engine::configure_lan_firewall_rule(enabled, proxy_port, pac_port)
    })
    .await
    .unwrap_or(false);

    let was_connected = {
        let mut rt = lock(&state.inner);
        rt.config.lan_sharing = enabled;
        rt.config.proxy_port = proxy_port;
        rt.config.pac_port = pac_port;
        rt.connected
    };

    if let Ok(mut saved) = state.app_config.lock() {
        saved.lan_sharing = enabled;
        saved.proxy_port = proxy_port;
        saved.pac_port = pac_port;
        let _ = saved.save();
    }

    let pac_url = format!("http://{local_ip}:{pac_port}/proxy.pac");
    let manual_proxy = format!("{local_ip}:{proxy_port}");

    if enabled {
        let handle = pac_server::start(local_ip.clone(), proxy_port, pac_port, enabled).await?;
        if let Ok(mut pac) = state.pac.lock() {
            *pac = Some(handle);
        }
        state.pac_running.store(true, Ordering::SeqCst);
    }

    if was_connected {
        let inner = state.inner.clone();
        let app_config = state.app_config.clone();
        let cfg_for_restart = {
            let rt = lock(&state.inner);
            rt.config.clone()
        };
        let result = tauri::async_runtime::spawn_blocking(move || {
            do_restart(inner, app_config, cfg_for_restart, enabled)
        })
        .await
        .map_err(|e| format!("LAN yeniden başlatma görevi çöktü: {e}"))?;

        if let Err(e) = result {
            if enabled {
                if let Ok(mut pac) = state.pac.lock() {
                    if let Some(handle) = pac.take() {
                        handle.stop();
                    }
                }
                state.pac_running.store(false, Ordering::SeqCst);
            }
            return Err(e);
        }
    }

    let mut notes = Vec::new();
    if enabled && !firewall_ok {
        notes.push(
            "Güvenlik duvarı kuralı eklenemedi (yönetici yetkisi gerekli). Diğer cihazlar için \
             Windows Güvenlik Duvarı'nda TCP portlarına izin verin."
                .to_string(),
        );
    }

    let message = if enabled {
        format!(
            "LAN paylaşımı açıldı. PAC: {}{}",
            pac_url,
            if notes.is_empty() {
                String::new()
            } else {
                format!(" — {}", notes.join(" "))
            }
        )
    } else {
        "LAN paylaşımı kapatıldı; proxy yeniden yalnızca 127.0.0.1 üzerinde dinliyor.".to_string()
    };

    Ok(LanToggleResponse {
        enabled,
        pac_url,
        manual_proxy,
        max_connections: pac_server::MAX_CONCURRENT,
        firewall_rule_updated: firewall_ok,
        message,
    })
}

#[tauri::command]
async fn emergency_sentinel_restore(
    state: State<'_, AppState>,
) -> Result<SentinelRestoreResponse, String> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let child = {
            let mut rt = lock(&inner);
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.child.take()
        };
        if let Some(child) = child {
            terminate_child(child);
        }
        let killed = engine::hunt_zombie_processes();
        let report = proxy_sentinel::restore_system_proxy(true)?;

        Ok(SentinelRestoreResponse {
            restored: report.restored(),
            status: report.status.clone(),
            message: format!(
                "{}\n{} zombi SpoofDPI süreci temizlendi.",
                report.message, killed
            ),
        })
    })
    .await
    .map_err(|e| format!("Sentinel onarım görevi çöktü: {e}"))?
}

#[tauri::command]
async fn run_diagnostics(state: State<'_, AppState>) -> Result<Vec<DiagnosticItem>, String> {
    let inner = state.inner.clone();
    let pac_running = state.pac_running.load(Ordering::SeqCst);
    let app_cfg = lock(&state.app_config).clone();
    let autostart_effective = state.autostart_effective.load(Ordering::SeqCst);
    let autostart_error = lock(&state.autostart_error).clone();

    tauri::async_runtime::spawn_blocking(move || {
        let mut items = Vec::new();

        items.push(diag(
            "ipc",
            "Tauri v2 IPC köprüsü",
            true,
            "Rust komutları yanıt veriyor.",
        ));

        let sidecar = engine::resolve_sidecar();
        match &sidecar {
            Ok(path) => {
                let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                items.push(diag(
                    "sidecar",
                    "SpoofDPI ikilisi",
                    true,
                    format!("{} — {:.1} MB", path.display(), size as f64 / 1_048_576.0),
                ));
            }
            Err(e) => items.push(diag("sidecar", "SpoofDPI ikilisi", false, e.clone())),
        }

        let version = engine::engine_version_string();
        items.push(diag(
            "engine_version",
            "Motor sürümü",
            version.contains(engine::ENGINE_VERSION),
            version,
        ));

        let cfg_path = AppConfig::path();
        items.push(diag(
            "config",
            "Ayar dosyası",
            cfg_path.exists(),
            cfg_path.display().to_string(),
        ));

        items.push(diag(
            "autostart",
            "Yönetici otomatik başlatma (Görev Zamanlayıcı)",
            autostart_effective,
            match autostart_error {
                Some(ref e) => format!("Görev aktif değil: {e}"),
                None => autostart::printable_command(autostart_effective),
            },
        ));

        items.push(diag(
            "admin",
            "Yönetici (UAC) yetkisi",
            is_admin(),
            if is_admin() {
                "Uygulama yönetici olarak çalışıyor.".to_string()
            } else {
                "Yönetici değil; WinHTTP/WinDivert ve görev oluşturma kısıtlı.".to_string()
            },
        ));

        let (connected, cfg) = {
            let rt = lock(&inner);
            (rt.connected, rt.config.clone())
        };

        match proxy_sentinel::system_proxy_state() {
            Ok(state) => {
                let points = state.points_to_ld_fdpi_port == Some(cfg.proxy_port);
                let passed = if connected {
                    state.proxy_enable == 1 && points
                } else {
                    state.points_to_ld_fdpi_port != Some(cfg.proxy_port) || state.proxy_enable == 0
                };
                items.push(diag(
                    "system_proxy",
                    "Windows sistem proxy (HKCU)",
                    passed,
                    format!(
                        "ProxyEnable={} ProxyServer={:?} PAC={}",
                        state.proxy_enable,
                        state.proxy_server,
                        if points { "bizde" } else { "değil" }
                    ),
                ));
            }
            Err(e) => items.push(diag("system_proxy", "Windows sistem proxy", false, e)),
        }

        items.push(diag(
            "winhttp",
            "WinHTTP (Oyun Modu)",
            if app_cfg.connection_mode == "game" {
                winhttp::is_direct() == Some(false)
            } else {
                true
            },
            winhttp::describe(),
        ));

        let backup_exists = proxy_sentinel::sentinel_file_path().exists();
        items.push(diag(
            "sentinel",
            "Çökme kurtarma yedeği",
            backup_exists,
            proxy_sentinel::sentinel_file_path().display().to_string(),
        ));

        if connected {
            let probe = engine::probe_connectivity(cfg.proxy_port);
            items.push(diag(
                "proxy_tls",
                "Proxy üzerinden TLS",
                probe.proxy_ok && probe.discord_ok,
                probe.detail,
            ));
        } else {
            items.push(diag(
                "proxy_tls",
                "Proxy üzerinden TLS",
                false,
                "Bağlı değil.",
            ));
        }

        if pac_running {
            match pac_server::fetch_pac_blocking(cfg.pac_port) {
                Ok(body) => items.push(diag(
                    "pac",
                    "LAN PAC sunucusu",
                    body.contains("FindProxyForURL"),
                    format!("http://0.0.0.0:{}/proxy.pac", cfg.pac_port),
                )),
                Err(e) => items.push(diag("pac", "LAN PAC sunucusu", false, e)),
            }
        } else {
            items.push(diag(
                "pac",
                "LAN PAC sunucusu",
                false,
                "Kapalı.",
            ));
        }

        let bench = engine::benchmark_all_doh_resolvers();
        let best = bench.iter().find(|b| b.reachable);
        items.push(diag(
            "doh",
            "DoH çözücüler",
            best.is_some(),
            best.map(|b| format!("En hızlı: {} — {} ms", b.name, b.latency_ms))
                .unwrap_or_else(|| "Hiçbir DoH uç noktasına ulaşılamadı.".to_string()),
        ));

        items
    })
    .await
    .map_err(|e| format!("Tanılama görevi çöktü: {e}"))
}

// ---------------------------------------------------------------------------
// App entry
// ---------------------------------------------------------------------------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let (clean_boot, recovered) = proxy_sentinel::run_startup_sentinel_check();
    engine::hunt_zombie_processes();

    let mut app_config = AppConfig::load();
    app_config.normalize();
    // SECURITY: never restore a LAN (0.0.0.0) listener at boot. LAN sharing must be
    // explicitly enabled for this session via the PAC/firewall toggle.
    app_config.lan_sharing = false;
    let _ = app_config.save();

    install_panic_hook();
    let _ = engine::resolve_sidecar();

    let (autostart_effective, autostart_error) = match autostart::apply(app_config.auto_start) {
        Ok(effective) => (effective, None),
        Err(e) => (autostart::is_enabled(), Some(e)),
    };

    let cfg_for_setup = app_config.clone();
    let state = AppState::new(
        clean_boot,
        recovered,
        app_config,
        autostart_effective,
        autostart_error,
    );

    let supervisor_inner = state.inner.clone();
    let supervisor_config = state.app_config.clone();
    let supervisor_pac = state.pac_running.clone();

    let built = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .manage(state)
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let minimize = window
                    .app_handle()
                    .try_state::<AppState>()
                    .and_then(|s| s.app_config.lock().ok().map(|c| c.minimize_to_tray))
                    .unwrap_or(true);

                if minimize {
                    let _ = window.hide();
                    api.prevent_close();
                } else {
                    let app = window.app_handle().clone();
                    shutdown_all(&app);
                    app.exit(0);
                }
            }
        })
        .setup(move |app| {
            let show_i = MenuItem::with_id(app, "show", "LD FDPI Arayüzünü Aç", true, None::<&str>)?;
            let connect_i = MenuItem::with_id(app, "connect", "Bağlan", true, None::<&str>)?;
            let disconnect_i = MenuItem::with_id(app, "disconnect", "Bağlantıyı Kes", true, None::<&str>)?;
            let restore_i = MenuItem::with_id(
                app,
                "restore",
                "Acil Proxy Onarımı (Sentinel)",
                true,
                None::<&str>,
            )?;
            let quit_i = MenuItem::with_id(
                app,
                "quit",
                "Güvenli Çıkış (Proxy Geri Yükle)",
                true,
                None::<&str>,
            )?;
            let menu = Menu::with_items(
                app,
                &[&show_i, &connect_i, &disconnect_i, &restore_i, &quit_i],
            )?;

            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("LD FDPI — Yerel Proxy & DPI Bypass")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                    "connect" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            let inner = state.inner.clone();
                            let app_config = state.app_config.clone();
                            let lan_allowed = state.pac_running.load(Ordering::SeqCst);
                            let cfg = lock(&state.app_config).engine_config();
                            std::thread::spawn(move || {
                                let mut rt = lock(&inner);
                                rt.desired_connected = true;
                                drop(rt);
                                let _ = do_start(inner, app_config, cfg, lan_allowed);
                            });
                        }
                    }
                    "disconnect" => {
                        if let Some(state) = app.try_state::<AppState>() {
                            let inner = state.inner.clone();
                            std::thread::spawn(move || {
                                let _ = do_stop(inner);
                            });
                        }
                    }
                    "restore" => {
                        let _ = proxy_sentinel::restore_system_proxy(true);
                        let _ = engine::hunt_zombie_processes();
                    }
                    "quit" => {
                        shutdown_all(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.unminimize();
                            let _ = w.set_focus();
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon((*icon).clone());
            }
            tray.build(app)?;

            let silent = std::env::args()
                .any(|a| a == "--minimized" || a == "--autostart");
            if !silent {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }

            // Auto-connect starts before React loads, as requested.
            if cfg_for_setup.auto_connect {
                let inner = supervisor_inner.clone();
                let app_config = supervisor_config.clone();
                let cfg = cfg_for_setup.engine_config();
                std::thread::spawn(move || {
                    let mut rt = lock(&inner);
                    rt.desired_connected = true;
                    drop(rt);
                    // LAN is deliberately off at boot; loopback only.
                    let _ = do_start(inner, app_config, cfg, false);
                });
            }

            start_supervisor(supervisor_inner, supervisor_config, supervisor_pac);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            get_status,
            save_config,
            start_connection,
            stop_connection,
            soft_restart_engine,
            verify_connectivity,
            benchmark_doh_resolvers,
            toggle_lan_sharing,
            emergency_sentinel_restore,
            run_diagnostics
        ])
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(error) => {
            eprintln!("[LD FDPI] Uygulama başlatılamadı: {error}");
            let _ = proxy_sentinel::restore_system_proxy(true);
            return;
        }
    };

    app.run(|app_handle, event| {
        if let RunEvent::Exit = event {
            shutdown_all(app_handle);
        }
    });
}

// ---------------------------------------------------------------------------
// CLI modes (no GUI)
// ---------------------------------------------------------------------------

/// `ld-fdpi.exe --restore-only`: restore the WinINet/WinHTTP proxy and kill the
/// engine, then exit. Used by the NSIS uninstaller and by crash-recovery tests.
/// (The autostart task is removed separately by the uninstaller.)
pub fn restore_only() -> i32 {
    let killed = engine::hunt_zombie_processes();
    match proxy_sentinel::restore_system_proxy(true) {
        Ok(report) => {
            println!("{killed} zombi süreç temizlendi.");
            println!("{}", report.message);
            0
        }
        Err(e) => {
            eprintln!("Proxy geri yüklenemedi: {e}");
            1
        }
    }
}

/// `ld-fdpi.exe --print-autostart`: shows the exact Task Scheduler command and
/// attempts to apply it (used to validate quoting without admin rights).
pub fn print_autostart() -> i32 {
    println!("task={}", autostart::TASK_NAME);
    println!("command={}", autostart::printable_command(true));
    println!("enabled_before={}", autostart::is_enabled());
    match autostart::enable() {
        Ok(()) => println!("enable=OK"),
        Err(e) => println!("enable=ERR {e}"),
    }
    println!("enabled_after={}", autostart::is_enabled());
    0
}

struct SelfTestGuard {
    child: Option<Child>,
    proxy_applied: bool,
}

impl Drop for SelfTestGuard {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            engine::terminate_child(child);
        }
        if self.proxy_applied {
            let _ = proxy_sentinel::restore_system_proxy(true);
        }
    }
}

fn report(name: &str, ok: bool, detail: String, failures: &mut usize, total: &mut usize) {
    *total += 1;
    println!("[{}] {name}: {detail}", if ok { "PASS" } else { "FAIL" });
    if !ok {
        *failures += 1;
    }
}

/// `ld-fdpi.exe --self-test`: real engine + proxy + registry + config pipeline.
pub fn self_test() -> i32 {
    let mut failures = 0usize;
    let mut total = 0usize;

    let cfg_path = AppConfig::path();
    let mut cfg = AppConfig::load();
    cfg.normalize();
    let saved = cfg.save().is_ok() && cfg_path.exists();
    let reloaded = AppConfig::load();
    report(
        "config_roundtrip",
        saved && reloaded.auto_connect == cfg.auto_connect,
        cfg_path.display().to_string(),
        &mut failures,
        &mut total,
    );

    let original = proxy_sentinel::system_proxy_state().ok();
    println!(
        "Mevcut sistem proxy: ProxyEnable={:?} ProxyServer={:?}",
        original.as_ref().map(|s| s.proxy_enable),
        original.as_ref().and_then(|s| s.proxy_server.clone())
    );

    let sidecar = engine::resolve_sidecar();
    report(
        "sidecar",
        sidecar.is_ok(),
        match &sidecar {
            Ok(p) => p.display().to_string(),
            Err(e) => e.clone(),
        },
        &mut failures,
        &mut total,
    );
    let Ok(_sidecar_path) = sidecar else {
        println!("\nSidecar bulunamadı; kalan testler atlandı.");
        return 1;
    };

    let version = engine::engine_version_string();
    report(
        "engine_version",
        version.contains(engine::ENGINE_VERSION),
        version,
        &mut failures,
        &mut total,
    );

    let mut port = 18080u16;
    while !engine::port_is_free(port, false) && port < 18120 {
        port += 1;
    }
    report(
        "free_port",
        engine::port_is_free(port, false),
        format!("port {port}"),
        &mut failures,
        &mut total,
    );

    let cfg_engine = EngineConfig {
        proxy_port: port,
        pac_port: port + 1,
        ..EngineConfig::default()
    };

    let (mut child, path, args) = match engine::spawn_sidecar(&cfg_engine) {
        Ok(v) => v,
        Err(e) => {
            report("spawn", false, e, &mut failures, &mut total);
            return 1;
        }
    };
    println!("Motor: {} | Argümanlar: {}", path.display(), args.join(" "));

    let mut guard = SelfTestGuard {
        child: None,
        proxy_applied: false,
    };

    match engine::wait_until_listening(port, Duration::from_secs(8), &mut child) {
        Ok(ms) => report(
            "listen",
            true,
            format!("{ms} ms içinde {port} portunda"),
            &mut failures,
            &mut total,
        ),
        Err(e) => {
            report("listen", false, e, &mut failures, &mut total);
            engine::terminate_child(child);
            return 1;
        }
    }

    let probe = engine::probe_connectivity(port);
    report(
        "proxy_connect",
        probe.proxy_ok,
        probe.detail.clone(),
        &mut failures,
        &mut total,
    );
    report(
        "discord_tls",
        probe.discord_ok,
        format!("CONNECT {} ms", probe.connect_ms),
        &mut failures,
        &mut total,
    );
    report(
        "web_tls",
        probe.web_ok,
        "www.cloudflare.com üzerinden TLS".to_string(),
        &mut failures,
        &mut total,
    );

    match proxy_sentinel::apply_system_proxy(port, false) {
        Ok(applied) => {
            guard.proxy_applied = true;
            let current = proxy_sentinel::system_proxy_state().ok();
            let ok = current
                .as_ref()
                .map(|s| {
                    s.proxy_enable == 1
                        && s.proxy_server.as_deref() == Some(applied.applied_server.as_str())
                })
                .unwrap_or(false);
            report(
                "registry_write",
                ok,
                format!(
                    "ProxyEnable={:?} ProxyServer={:?}",
                    current.as_ref().map(|s| s.proxy_enable),
                    current.as_ref().and_then(|s| s.proxy_server.clone())
                ),
                &mut failures,
                &mut total,
            );
            report(
                "backup_written",
                proxy_sentinel::sentinel_file_path().exists(),
                proxy_sentinel::sentinel_file_path().display().to_string(),
                &mut failures,
                &mut total,
            );
        }
        Err(e) => report("registry_write", false, e, &mut failures, &mut total),
    }

    match proxy_sentinel::restore_system_proxy(true) {
        Ok(restored) => {
            guard.proxy_applied = false;
            let restored_enable = original.as_ref().map(|s| s.proxy_enable).unwrap_or(0);
            let restored_server = original.as_ref().and_then(|s| s.proxy_server.clone());
            report(
                "registry_restore",
                restored.proxy_enable == restored_enable
                    && restored.proxy_server == restored_server,
                format!(
                    "ProxyEnable={} ProxyServer={:?}",
                    restored.proxy_enable, restored.proxy_server
                ),
                &mut failures,
                &mut total,
            );
        }
        Err(e) => report("registry_restore", false, e, &mut failures, &mut total),
    }

    guard.child = Some(child);
    drop(guard);

    report(
        "cleanup",
        engine::port_is_free(port, false),
        format!("{port} portu serbest bırakıldı"),
        &mut failures,
        &mut total,
    );

    println!("\nSONUÇ: {total} test, {failures} başarısız");
    if failures == 0 {
        0
    } else {
        1
    }
}
