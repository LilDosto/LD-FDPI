//! LD FDPI — Tauri v2 backend.
//!
//! "Set & forget" design:
//!  * `%LOCALAPPDATA%\LD-FDPI\config.json` is read before the webview loads.
//!  * With `auto_connect` on, the engine + system proxy start during `setup`,
//!    without waiting for React.
//!  * A 15-second supervisor restarts the engine silently after a crash or wake.
//!  * Autostart is a Task Scheduler entry with `RunLevel = HighestAvailable`, so the
//!    elevated executable starts at logon without a UAC prompt.

pub mod auto_bypass;
pub mod autostart;
pub mod captive;
pub mod config;
pub mod eduroam;
pub mod engine;
pub mod pac_server;
pub mod proxy_sentinel;
pub mod supervisor;
pub mod updater;
pub mod redaction;
pub mod uwp;
#[cfg(target_os = "windows")]
pub mod wfp_killswitch;
pub mod winhttp;
pub mod wintun;

use config::AppConfig;
use engine::{EngineConfig, ProbeSummary};
use pac_server::PacHandle;
use proxy_sentinel::{RestoreReport, SystemProxyState};
use serde::Serialize;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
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

/// Global transition lock: serializes start/stop/restart so rapid UI clicks can
/// never spawn overlapping sidecars or race on the same port.
static TRANSITION: Mutex<()> = Mutex::new(());

/// Set during app exit or Windows session shutdown so background workers never
/// start the sidecar or re-apply the proxy while shutting down.
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// Set once OS emergency shutdown cleanup has run so `RunEvent::Exit` does not
/// repeat slow `HWND_BROADCAST` / BFE / `TRANSITION` waits after `WM_ENDSESSION`.
static EMERGENCY_CLEANUP_DONE: AtomicBool = AtomicBool::new(false);

/// Ensures `shutdown_all` executes strictly once across `CloseRequested`,
/// `WindowEvent::Destroyed`, tray `quit`, and `RunEvent::Exit`.
static SHUTDOWN_STARTED: AtomicBool = AtomicBool::new(false);

/// Lock-free mirror of `Runtime.tun_active` for panic and OS shutdown hooks.
static TUN_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);

/// Active UI language (`false` = Turkish default, `true` = English).
static UI_LANG_EN: AtomicBool = AtomicBool::new(false);

/// Hidden Win32 message window HWND (used for OS shutdown events and tray info).
static SHUTDOWN_HWND: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// Unix epoch seconds of last hidden disconnect balloon notification (60s cooldown).
static LAST_DROP_NOTIFY_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Wakes `start_supervisor` immediately on Windows power-resume (`WM_POWERBROADCAST`).
static SUPERVISOR_WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn supervisor_wake_pair() -> &'static (Mutex<bool>, Condvar) {
    SUPERVISOR_WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

fn notify_supervisor_wake() {
    let (mu, cv) = supervisor_wake_pair();
    let mut flag = lock(mu);
    *flag = true;
    cv.notify_all();
}

fn transition_guard() -> MutexGuard<'static, ()> {
    lock(&TRANSITION)
}

/// Test-only CLI hooks are inert unless this environment variable is present.
/// Normal shortcuts must not trigger disk I/O or startup races.
fn test_cli_enabled() -> bool {
    std::env::var_os("LD_FDPI_TEST_CLI").is_some()
}

/// Recovers a poisoned mutex instead of panicking (`unwrap` is forbidden here).
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn terminate_child(child: Child) {
    CHILD_PID.store(0, Ordering::SeqCst);
    engine::terminate_child(child);
}

fn terminate_sidecar(child: Child, was_tun: bool) {
    CHILD_PID.store(0, Ordering::SeqCst);
    if was_tun {
        engine::terminate_tun_child(child);
    } else {
        engine::terminate_child(child);
    }
}

fn set_tun_active_flag(active: bool) {
    TUN_ACTIVE_FLAG.store(active, Ordering::SeqCst);
}

fn kill_child_pid() {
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
}

fn emergency_shutdown_cleanup() {
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    if EMERGENCY_CLEANUP_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    let was_tun = TUN_ACTIVE_FLAG.swap(false, Ordering::SeqCst);
    kill_child_pid();
    proxy_sentinel::restore_for_os_shutdown();
    #[cfg(target_os = "windows")]
    wfp_killswitch::close_dynamic_fdpi_session_fast();
    if was_tun {
        std::thread::spawn(|| {
            let _ = wintun::cleanup_tun_residue();
        });
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> i32 {
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT, CTRL_LOGOFF_EVENT, CTRL_SHUTDOWN_EVENT,
    };
    if matches!(
        ctrl_type,
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        emergency_shutdown_cleanup();
    }
    0
}

#[cfg(target_os = "windows")]
fn install_shutdown_handler() {
    unsafe {
        let _ = windows_sys::Win32::System::Console::SetConsoleCtrlHandler(
            Some(console_ctrl_handler),
            1,
        );
    }
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn shutdown_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, WM_ENDSESSION, WM_POWERBROADCAST, WM_QUERYENDSESSION,
    };
    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;
    match msg {
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                emergency_shutdown_cleanup();
            }
            0
        }
        WM_POWERBROADCAST => {
            if matches!(wparam, PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC) {
                engine::invalidate_doh_cache();
                engine::invalidate_lan_ip_cache();
                notify_supervisor_wake();
            }
            1
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Hidden top-level Win32 window so Windows delivers WM_QUERYENDSESSION /
/// WM_ENDSESSION before terminating this GUI process on restart/shutdown.
#[cfg(target_os = "windows")]
fn start_windows_shutdown_listener() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::SetProcessShutdownParameters;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, GetMessageW, RegisterClassExW, TranslateMessage, MSG,
        WNDCLASSEXW, WS_OVERLAPPED,
    };

    unsafe {
        let _ = SetProcessShutdownParameters(0x3FF, 0);
    }
    std::thread::spawn(move || unsafe {
        let class_name: Vec<u16> = std::ffi::OsStr::new("LD_FDPI_ShutdownWatcher")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hinstance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.lpfnWndProc = Some(shutdown_wnd_proc);
        wc.hInstance = hinstance;
        wc.lpszClassName = class_name.as_ptr();
        let _ = RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            class_name.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        SHUTDOWN_HWND.store(hwnd as isize, Ordering::SeqCst);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    });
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
    let line = redaction::redact(&line);
    let log_path = engine::app_data_dir().join("panic.log");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
    {
        let _ = file.write_all(line.as_bytes());
    }
    eprintln!("[LD FDPI][PANIC] {line}");

    kill_child_pid();
    if TUN_ACTIVE_FLAG.swap(false, Ordering::SeqCst) {
        let _ = wintun::cleanup_tun_residue();
    }

    // Restores WinINet, WinHTTP (if we changed it) and clears the dirty sentinel.
    let _ = proxy_sentinel::restore_system_proxy(true);
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_fdpi_quic_block();
    // Restore an MTU left behind by a crash/panic.
    let _ = eduroam::restore_from_backup();

    // Do not continue running an elevated process in an unknown state.
    std::process::exit(1);
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| panic_cleanup(info)));
}

/// Installs the fail-safe hook as early as possible (also for CLI modes).
pub fn install_panic_hook_public() {
    install_panic_hook();
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

pub struct Runtime {
    pub connected: bool,
    pub desired_connected: bool,
    pub connecting: bool,
    pub degraded: bool,
    pub tun_active: bool,
    pub child: Option<Child>,
    pub config: EngineConfig,
    pub generation: u64,
    pub sidecar_path: Option<PathBuf>,
    pub last_probe: Option<ProbeSummary>,
    pub last_error: Option<String>,
    pub winhttp_applied: bool,
    pub recovered_once: bool,
    pub eduroam_interface: Option<String>,
    pub eduroam_original_mtu: Option<u16>,
}

#[derive(Clone)]
pub struct TrayMenuItems {
    pub show: MenuItem<tauri::Wry>,
    pub connect: MenuItem<tauri::Wry>,
    pub disconnect: MenuItem<tauri::Wry>,
    pub restore: MenuItem<tauri::Wry>,
    pub quit: MenuItem<tauri::Wry>,
}

pub struct AppState {
    pub inner: Arc<Mutex<Runtime>>,
    pub app_config: Arc<Mutex<AppConfig>>,
    pub pac: Mutex<Option<PacHandle>>,
    pub pac_running: Arc<AtomicBool>,
    pub lan_lock: tokio::sync::Mutex<()>,
    pub sentinel_clean_boot: bool,
    pub sentinel_recovered: bool,
    pub autostart_effective: AtomicBool,
    pub autostart_error: Mutex<Option<String>>,
    pub tray_items: Mutex<Option<TrayMenuItems>>,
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
                degraded: false,
                tun_active: false,
                child: None,
                config: cfg.engine_config(),
                generation: 0,
                sidecar_path: None,
                last_probe: None,
                last_error: None,
                winhttp_applied: false,
                recovered_once: false,
                eduroam_interface: None,
                eduroam_original_mtu: None,
            })),
            app_config: Arc::new(Mutex::new(cfg)),
            pac: Mutex::new(None),
            pac_running: Arc::new(AtomicBool::new(false)),
            lan_lock: tokio::sync::Mutex::new(()),
            sentinel_clean_boot: clean_boot,
            sentinel_recovered: recovered,
            autostart_effective: AtomicBool::new(autostart_effective),
            autostart_error: Mutex::new(autostart_error),
            tray_items: Mutex::new(None),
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
    pub tun_active: bool,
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
    pub tun_active: bool,
    pub engine_alive: bool,
    pub proxy_routed: bool,
    pub pac_running: bool,
    pub window_visible: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub network_ms: u64,
    pub proxy_connect_ms: u64,
    pub proxy_tls_ms: u64,
    pub proxy_total_ms: u64,
    pub last_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectResponse {
    pub connected: bool,
    pub tun_active: bool,
    pub proxy_ok: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub network_ms: u64,
    pub proxy_connect_ms: u64,
    pub proxy_tls_ms: u64,
    pub proxy_total_ms: u64,
    pub proxy_backup_saved: bool,
    pub sentinel_armed: bool,
    pub winhttp_applied: bool,
    pub cli_args: Vec<String>,
    pub engine_path: String,
    pub engine_version: String,
    pub doh_provider: String,
    pub doh_latency_ms: u64,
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
    pub tun_active: bool,
    pub latency_ms: u64,
    pub cli_args: Vec<String>,
    pub doh_provider: String,
    pub doh_latency_ms: u64,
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
pub struct RepairStep {
    pub id: String,
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairReport {
    pub success: bool,
    pub steps: Vec<RepairStep>,
    pub icmp_ok: bool,
    pub dns_ok: bool,
    pub https_ok: bool,
    pub summary: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UwpLoopbackResponse {
    pub enabled: bool,
    pub count: usize,
    pub message: String,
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
    if !matches!(cfg.chunk_size, 2 | 4 | 8 | 16) {
        return Err("Geçersiz chunk boyutu (yalnızca 2, 4, 8 veya 16).".to_string());
    }
    if !matches!(cfg.connection_mode.as_str(), "normal" | "game" | "eduroam") {
        return Err("Geçersiz çalışma modu.".to_string());
    }
    if !matches!(
        cfg.doh_provider.as_str(),
        "auto" | "cloudflare" | "google" | "adguard"
    ) {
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
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate};
    let mut sys = System::new();
    let pid = Pid::from_u32(std::process::id());
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    let mb = sys
        .process(pid)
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

/// Resolves `doh_provider = "auto"` with the parallel Smart-DoH probe.
/// Returns the concrete engine config plus the selection (for UI/logging).
fn resolve_engine_doh(mut cfg: EngineConfig) -> (EngineConfig, Option<engine::DohSelection>) {
    if cfg.doh_provider != "auto" {
        return (cfg, None);
    }
    match engine::select_fastest_doh() {
        Some(selection) => {
            cfg.doh_provider = selection.id.clone();
            (cfg, Some(selection))
        }
        None => {
            cfg.doh_provider = "cloudflare".to_string();
            (cfg, None)
        }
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
    SHUTTING_DOWN.store(true, Ordering::SeqCst);
    supervisor::force_disconnected();
    if EMERGENCY_CLEANUP_DONE.load(Ordering::SeqCst)
        || SHUTDOWN_STARTED.swap(true, Ordering::SeqCst)
    {
        release_active_instance_mutex();
        return;
    }
    if let Some(state) = app.try_state::<AppState>() {
        // Publish intent first and wake any blocked probes by killing the sidecar.
        {
            let mut rt = lock(&state.inner);
            rt.desired_connected = false;
        }
        kill_child_pid();

        // Bound wait on TRANSITION so quitting never freezes the GUI thread.
        let mut waited = 0u32;
        let _transition = loop {
            match TRANSITION.try_lock() {
                Ok(g) => break Some(g),
                Err(std::sync::TryLockError::Poisoned(p)) => break Some(p.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => {
                    if waited >= 40 {
                        break None;
                    }
                    waited += 1;
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        };

        let active_pac = if let Ok(mut pac) = state.pac.lock() {
            if let Some(handle) = pac.take() {
                handle.switch_to_direct();
                Some(handle)
            } else {
                None
            }
        } else {
            None
        };
        if active_pac.is_some() {
            std::thread::sleep(Duration::from_millis(180));
        }
        if let Some(handle) = active_pac {
            handle.stop();
        }
        state.pac_running.store(false, Ordering::SeqCst);

        let (port, child, was_tun) = {
            let mut rt = lock(&state.inner);
            let port = rt.config.proxy_port;
            let was_tun = rt.tun_active;
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.tun_active = false;
            (port, rt.child.take(), was_tun)
        };
        if let Some(child) = child {
            terminate_sidecar(child, was_tun);
        }
        set_tun_active_flag(false);
        if was_tun {
            let _ = wintun::cleanup_tun_residue();
        }
        // Restore a crash-safe MTU backup even if this instance did not apply it.
        let _ = eduroam::restore_from_backup();
        if proxy_sentinel::restore_system_proxy(false).is_err() {
            let _ = proxy_sentinel::force_disable_loopback(port);
        }
        proxy_sentinel::disarm_stale_cleanup();
        #[cfg(target_os = "windows")]
        let _ = wfp_killswitch::disable_fdpi_quic_block();
    }
    release_active_instance_mutex();
}

#[cfg(target_os = "windows")]
fn copy_wide_fixed<const N: usize>(dest: &mut [u16; N], text: &str) {
    let mut idx = 0usize;
    for unit in text.encode_utf16() {
        if idx + 1 >= N {
            break;
        }
        dest[idx] = unit;
        idx += 1;
    }
    dest[idx] = 0;
}

/// Shows a throttled Windows tray balloon ONLY when the main window is hidden
/// and an unexpected connection drop fails recovery while physical internet is up.
fn notify_tray_drop_if_hidden(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    {
        let visible = app
            .get_webview_window("main")
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(true);
        if visible {
            return;
        }
        let hwnd = SHUTDOWN_HWND.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let prev = LAST_DROP_NOTIFY_SECS.load(Ordering::SeqCst);
        if prev != 0 && now.saturating_sub(prev) < 60 {
            return;
        }
        LAST_DROP_NOTIFY_SECS.store(now, Ordering::SeqCst);

        let en = UI_LANG_EN.load(Ordering::SeqCst);
        let title = "LD FDPI";
        let body = if en {
            "DPI connection dropped in the background; retrying..."
        } else {
            "Arka planda DPI bağlantısı koptu; yeniden deneniyor..."
        };

        std::thread::spawn(move || unsafe {
            use windows_sys::Win32::UI::Shell::{
                Shell_NotifyIconW, NIF_INFO, NIF_STATE, NIIF_WARNING, NIM_ADD, NIM_DELETE,
                NIS_HIDDEN, NOTIFYICONDATAW,
            };

            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd as _;
            nid.uID = 0x4C44;
            nid.uFlags = NIF_STATE | NIF_INFO;
            nid.dwState = NIS_HIDDEN;
            nid.dwStateMask = NIS_HIDDEN;
            nid.dwInfoFlags = NIIF_WARNING;
            copy_wide_fixed(&mut nid.szInfoTitle, title);
            copy_wide_fixed(&mut nid.szInfo, body);

            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                std::thread::sleep(Duration::from_secs(6));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        });
    }
    #[cfg(not(target_os = "windows"))]
    let _ = app;
}

/// Keeps the FDPI proxy alive 24/7 across sleep/wake, network changes, proxy
/// resets and sidecar crashes without needlessly interrupting working traffic.
fn start_supervisor(
    app: AppHandle,
    inner: Arc<Mutex<Runtime>>,
    app_config: Arc<Mutex<AppConfig>>,
    pac_running: Arc<AtomicBool>,
) {
    std::thread::spawn(move || {
        let mut last_failure: Option<Instant> = None;
        let mut last_lan_ip = engine::detect_lan_ip();
        let mut ticks_since_probe: u32 = 0;
        let mut consecutive_probe_failures: u32 = 0;

        loop {
            let before_sleep = Instant::now();
            let before_wall = std::time::SystemTime::now();
            let (mu, cv) = supervisor_wake_pair();
            let woken_by_event = {
                let guard = lock(mu);
                let (mut flag, _) = cv
                    .wait_timeout_while(guard, Duration::from_secs(15), |fired| !*fired)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let fired = *flag;
                *flag = false;
                fired
            };
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                break;
            }
            let slept_mono = before_sleep.elapsed();
            let slept_wall = before_wall.elapsed().unwrap_or(slept_mono);
            let woke = woken_by_event
                || slept_mono > Duration::from_secs(25)
                || slept_wall > Duration::from_secs(25);

            let (desired, connecting, connected, degraded, tun_active, port, cfg) = {
                let rt = lock(&inner);
                (
                    rt.desired_connected,
                    rt.connecting,
                    rt.connected,
                    rt.degraded,
                    rt.tun_active,
                    rt.config.proxy_port,
                    rt.config.clone(),
                )
            };

            let current_ip = engine::detect_lan_ip();
            let network_changed = current_ip != "127.0.0.1" && current_ip != last_lan_ip;
            if current_ip != "127.0.0.1" {
                last_lan_ip = current_ip;
            }

            if !desired || connecting || SHUTTING_DOWN.load(Ordering::SeqCst) {
                continue;
            }
            if supervisor::current() == supervisor::NetMode::Transitioning {
                continue;
            }

            if let Some(failed_at) = last_failure {
                if !woke && !network_changed && failed_at.elapsed() < Duration::from_secs(15) {
                    continue;
                }
            }

            let lan_allowed = pac_running.load(Ordering::SeqCst);

            if woke || network_changed {
                engine::invalidate_doh_cache();
                if woke {
                    std::thread::sleep(Duration::from_secs(2));
                }
                if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&inner).desired_connected {
                    continue;
                }
                let alive = engine_alive(&inner);
                if !tun_active {
                    let routed = proxy_routed(port);
                    let socket_ok = engine::probe_local_port(port);
                    if alive && routed && socket_ok && engine::probe_health_fast(port) {
                        consecutive_probe_failures = 0;
                        ticks_since_probe = 0;
                        continue;
                    }
                }
                // In Wintun TUN mode, wake or NIC change invalidates BindDialer's defaultRoute;
                // fall through to restart TUN cleanly once the physical link is up.
                if !engine::physical_network_up() {
                    if !alive {
                        let _ = proxy_sentinel::clear_dead_loopback(port);
                        if tun_active {
                            let _ = wintun::cleanup_tun_residue();
                        }
                    }
                    continue;
                }
            }

            let alive = engine_alive(&inner);
            let mut routed = if tun_active { alive } else { proxy_routed(port) };
            // A PID can exist while the listener is dead (sleep/wake, Wi-Fi flap).
            let socket_ok = if tun_active { alive } else { engine::probe_local_port(port) };

            // Another tool (Clash/v2rayN/corporate PAC) took over the system proxy: do not fight it.
            if !tun_active && !routed && !woke && !network_changed {
                let external = proxy_sentinel::system_proxy_state()
                    .ok()
                    .map(|s| {
                        (s.proxy_enable == 1 && s.points_to_ld_fdpi_port.is_none())
                            || s.auto_config_url
                                .as_deref()
                                .is_some_and(|url| !url.trim().is_empty())
                    })
                    .unwrap_or(false);
                if external {
                    continue;
                }
                if alive && socket_ok && !SHUTTING_DOWN.load(Ordering::SeqCst) {
                    if proxy_sentinel::apply_system_proxy(port, cfg.is_system_wide()).is_ok() {
                        routed = proxy_routed(port);
                    }
                }
            }

            if !tun_active
                && cfg.is_system_wide()
                && alive
                && routed
                && socket_ok
                && !SHUTTING_DOWN.load(Ordering::SeqCst)
                && winhttp::is_direct() == Some(true)
            {
                let _ = winhttp::apply(port);
            }

            if alive && routed && socket_ok && !woke && !network_changed {
                ticks_since_probe += 1;
                if degraded || ticks_since_probe >= 4 {
                    ticks_since_probe = 0;
                    let healthy = if tun_active {
                        engine::probe_tun_connectivity().proxy_ok
                    } else {
                        engine::probe_health_fast(port)
                    };
                    if healthy {
                        let mut rt = lock(&inner);
                        rt.degraded = false;
                        rt.last_error = None;
                        consecutive_probe_failures = 0;
                        continue;
                    } else if engine::physical_network_up() {
                        consecutive_probe_failures += 1;
                        if !degraded && consecutive_probe_failures < 3 {
                            continue;
                        }
                    } else {
                        // Physical network is down; keep listener ready until link returns.
                        continue;
                    }
                } else {
                    continue;
                }
            }

            if !engine::physical_network_up() {
                if !alive {
                    let _ = proxy_sentinel::clear_dead_loopback(port);
                    if tun_active {
                        let _ = wintun::cleanup_tun_residue();
                    }
                }
                continue;
            }
            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                break;
            }

            engine::invalidate_doh_cache();
            let result = if alive && connected {
                match do_restart(inner.clone(), app_config.clone(), cfg.clone(), lan_allowed) {
                    Ok(_) => Ok(()),
                    Err(_) => {
                        do_start(inner.clone(), app_config.clone(), cfg, lan_allowed).map(|_| ())
                    }
                }
            } else {
                do_start(inner.clone(), app_config.clone(), cfg, lan_allowed).map(|_| ())
            };

            if let Err(e) = result {
                {
                    let mut rt = lock(&inner);
                    rt.last_error = Some(e);
                    rt.connected = false;
                }
                last_failure = Some(Instant::now());
                if desired && engine::physical_network_up() && !SHUTTING_DOWN.load(Ordering::SeqCst) {
                    notify_tray_drop_if_hidden(&app);
                }
            } else {
                last_failure = None;
                consecutive_probe_failures = 0;
                ticks_since_probe = 0;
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
    cfg: EngineConfig,
    lan_allowed: bool,
) -> Result<ConnectResponse, String> {
    // A single writer owns the network mode. Supervisor/tray/UI cannot overlap.
    let mode_guard = supervisor::begin(supervisor::NetMode::DpiActive, true)?;
    // Serialize all transitions: rapid UI clicks can never overlap sidecars.
    let _transition = transition_guard();

    // Clear orphaned sidecars before checking whether the preferred port is free
    // so an old spoofdpi.exe does not force port drift after a fast close/reopen.
    engine::hunt_zombie_processes();
    let _ = wait_for_port_release(cfg.proxy_port, false, Duration::from_millis(1500));

    let requested_provider = cfg.doh_provider.clone();
    let (mut cfg, auto_selection) = resolve_engine_doh(cfg);

    // Follow a loopback proxy that the OS/Sandbox already enforces (for
    // example 18080 from a previous LD-FDPI build). The engine must listen on
    // the same port Windows is actually using, not the configured default.
    if let Ok(state) = proxy_sentinel::system_proxy_state() {
        if state.proxy_enable == 1 {
            if let Some(port) = state.points_to_ld_fdpi_port {
                if port != cfg.proxy_port && engine::port_is_free(port, false) {
                    cfg.proxy_port = port;
                    if cfg.pac_port == port {
                        cfg.pac_port = port.saturating_add(1);
                    }
                }
            }
        }
    }

    // Never fight a foreign listener (Sandbox host-proxy forwarder, old
    // SpoofDPI, Clash, ...). Pick the next free port and make the engine own it.
    let preferred = cfg.proxy_port;
    for _ in 0..40 {
        if engine::port_is_free(cfg.proxy_port, false) {
            break;
        }
        cfg.proxy_port = cfg.proxy_port.saturating_add(1);
        if cfg.proxy_port >= 65535 {
            cfg.proxy_port = preferred;
            break;
        }
    }
    if cfg.pac_port == cfg.proxy_port {
        cfg.pac_port = cfg.proxy_port.saturating_add(1);
    }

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
        rt.desired_connected = true;
        rt.degraded = false;
        rt.last_error = None;
    }

    let mut result = Err("Hiçbir FDPI profili denenemedi.".to_string());
    let mut chosen_profile = None;
    let mut tun_fallback_warning: Option<String> = None;
    let last_profile = lock(&app_config).last_dpi_profile.min(2);
    let profile_order = [
        last_profile,
        (last_profile + 1) % 3,
        (last_profile + 2) % 3,
    ];

    if cfg.is_game_mode() && !cfg.lan_sharing {
        if !is_admin() {
            tun_fallback_warning = Some(
                "Wintun TUN için yönetici yetkisi gerekiyor; Oyun Proxy (WinHTTP) moduna geçildi."
                    .to_string(),
            );
        } else if let Err(dll_err) = wintun::verify_wintun_dll() {
            tun_fallback_warning = Some(format!(
                "Wintun TUN kullanılamıyor ({dll_err}); Oyun Proxy (WinHTTP) moduna geçildi."
            ));
        } else {
            let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
            engine::hunt_zombie_processes();
            let mut last_tun_err = String::new();
            for profile in profile_order {
                let profile_cfg = strategy_cfg(&cfg, profile);
                match try_start_tun_connect(&inner, &profile_cfg, true) {
                    Ok(response) => {
                        result = Ok(response);
                        chosen_profile = Some(profile);
                        break;
                    }
                    Err(error) => {
                        last_tun_err = error;
                    }
                }
            }
            if chosen_profile.is_none() {
                tun_fallback_warning = Some(format!(
                    "Wintun TUN (3 profil) başlatılamadı ({last_tun_err}); Oyun Proxy (WinHTTP) moduna geçildi."
                ));
            }
        }
    }

    let uwp_enabled = lock(&app_config).uwp_loopback;
    if chosen_profile.is_none() {
        for profile in profile_order {
            let profile_cfg = strategy_cfg(&cfg, profile);
            match do_start_proxy_inner(
                &inner,
                &profile_cfg,
                true,
                uwp_enabled,
                tun_fallback_warning.as_deref(),
            ) {
                Ok(response) => {
                    result = Ok(response);
                    chosen_profile = Some(profile);
                    break;
                }
                Err(error) => {
                    result = Err(error);
                    let _ = wait_for_port_release(
                        profile_cfg.proxy_port,
                        profile_cfg.lan_sharing,
                        Duration::from_secs(3),
                    );
                }
            }
        }
    }

    let mut result = result;
    let mut is_degraded = false;
    if chosen_profile.is_none() {
        let _ = wait_for_port_release(cfg.proxy_port, cfg.lan_sharing, Duration::from_secs(3));
        // Never leave the user without a working local proxy. The last resort
        // starts the base profile even if Discord TLS verification failed; the
        // UI receives an explicit warning and the engine stays available.
        let degraded_attempt =
            if cfg.is_game_mode() && !cfg.lan_sharing && is_admin() && wintun::verify_wintun_dll().is_ok() {
                try_start_tun_connect(&inner, &cfg, false).or_else(|_| {
                    do_start_proxy_inner(
                        &inner,
                        &cfg,
                        false,
                        uwp_enabled,
                        tun_fallback_warning.as_deref(),
                    )
                })
            } else {
                do_start_proxy_inner(
                    &inner,
                    &cfg,
                    false,
                    uwp_enabled,
                    tun_fallback_warning.as_deref(),
                )
            };
        match degraded_attempt {
            Ok(mut response) => {
                let note = "Discord TLS doğrulanamadı; temel profil açık bırakıldı. Gerekirse Bypass modunu değiştirin.";
                response.warning = Some(match response.warning {
                    Some(existing) => format!("{existing} {note}"),
                    None => note.to_string(),
                });
                result = Ok(response);
                is_degraded = true;
            }
            Err(error) => {
                result = Err(format!(
                    "Tüm FDPI profilleri başarısız oldu ve temel profil de açılamadı: {error}"
                ));
            }
        }
    }
    if let Ok(ref mut response) = result {
        if let Some(selection) = &auto_selection {
            response.doh_provider = selection.id.clone();
            response.doh_latency_ms = selection.median_ms;
        }
    }
    if let Some(profile) = chosen_profile {
        let mut persisted = lock(&app_config);
        persisted.last_dpi_profile = profile;
        let _ = persisted.save();
    }
    {
        let mut rt = lock(&inner);
        rt.connecting = false;
        rt.degraded = result.is_ok() && is_degraded;
        if let Err(ref e) = result {
            rt.last_error = Some(e.clone());
        }
    }

    if result.is_ok() {
        // Preserve the user's "auto" preference while persisting the rest.
        let mut persist = cfg.clone();
        persist.doh_provider = requested_provider;
        persist_engine_choice(&app_config, &persist);
        mode_guard.commit();
    } else {
        // Belt-and-braces: no failed start may leave a dead local proxy behind.
        let _ = proxy_sentinel::force_disable_loopback(cfg.proxy_port);
    }
    result
}

struct LoopbackProxyGuard {
    port: u16,
    armed: bool,
}

impl Drop for LoopbackProxyGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = proxy_sentinel::clear_loopback(self.port);
        }
    }
}

fn strategy_cfg(base: &EngineConfig, profile: u8) -> EngineConfig {
    let mut cfg = base.clone();
    match profile {
        1 => {
            cfg.bypass_mode = 1;
            cfg.chunk_size = 2;
            cfg.doh_provider = if base.doh_provider == "google" {
                "cloudflare".to_string()
            } else {
                "google".to_string()
            };
        }
        2 => {
            cfg.bypass_mode = 0;
            cfg.chunk_size = 1;
            // Never silently switch user DNS to ad-blocking AdGuard DNS, which blocks
            // Microsoft/Xbox Store & telemetry endpoints with 0.0.0.0.
            if cfg.doh_provider == "adguard" {
                cfg.doh_provider = "cloudflare".to_string();
            }
        }
        _ => {}
    }
    cfg
}

fn wait_for_port_release(port: u16, lan: bool, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    let mut ticks = 0u32;
    while Instant::now() < deadline {
        if engine::port_is_free(port, lan) {
            return true;
        }
        if ticks == 0 || ticks % 4 == 0 {
            engine::hunt_zombie_processes();
        }
        ticks += 1;
        std::thread::sleep(Duration::from_millis(150));
    }
    engine::port_is_free(port, lan)
}

fn try_start_tun_session(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
    require_discord: bool,
) -> Result<(Child, PathBuf, Vec<String>, ProbeSummary), String> {
    if !is_admin() {
        return Err("Wintun TUN için yönetici yetkisi gerekir.".to_string());
    }
    wintun::verify_wintun_dll()?;
    let _ = wintun::cleanup_tun_residue();
    let conflicting_route = wintun::has_conflicting_split_default_route();
    let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
    proxy_sentinel::arm_stale_cleanup();

    let (mut child, path, args) = engine::spawn_sidecar_tun(cfg)?;
    CHILD_PID.store(child.id(), Ordering::SeqCst);

    if let Err(e) = engine::wait_until_tun_ready(Duration::from_secs(10), &mut child) {
        terminate_sidecar(child, true);
        let _ = wintun::cleanup_tun_residue();
        proxy_sentinel::disarm_stale_cleanup();
        return Err(e);
    }
    std::thread::sleep(Duration::from_millis(400));
    let _ = engine::flush_dns_cache();

    let probe = engine::probe_tun_connectivity();
    if !probe.proxy_ok || (require_discord && !probe.discord_ok) {
        terminate_sidecar(child, true);
        let _ = wintun::cleanup_tun_residue();
        proxy_sentinel::disarm_stale_cleanup();
        let suffix = if conflicting_route {
            " (Başka bir VPN/TUN uygulaması aktif görünüyor; çakışmayı önlemek için kapatıp tekrar deneyin.)"
        } else {
            ""
        };
        return Err(format!("TUN bağlantısı doğrulanamadı: {}{}", probe.detail, suffix));
    }

    if !lock(inner).desired_connected || SHUTTING_DOWN.load(Ordering::SeqCst) {
        terminate_sidecar(child, true);
        let _ = wintun::cleanup_tun_residue();
        proxy_sentinel::disarm_stale_cleanup();
        return Err("Başlatma iptal edildi.".to_string());
    }

    Ok((child, path, args, probe))
}

fn try_start_tun_connect(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
    require_discord: bool,
) -> Result<ConnectResponse, String> {
    let (child, path, args, probe) = try_start_tun_session(inner, cfg, require_discord)?;
    let generation = {
        let mut rt = lock(inner);
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = true;
        rt.desired_connected = true;
        rt.tun_active = true;
        set_tun_active_flag(true);
        rt.child = Some(child);
        rt.config = cfg.clone();
        rt.sidecar_path = Some(path.clone());
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = false;
        rt.last_error = None;
        rt.eduroam_interface = None;
        rt.eduroam_original_mtu = None;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);
    let message = if probe.discord_ok {
        format!(
            "SpoofDPI {} Oyun Modu (Wintun TUN) başlatıldı; doğrulanan ağ çıkışı aktif.",
            engine::ENGINE_VERSION
        )
    } else {
        format!(
            "SpoofDPI {} Oyun Modu (Wintun TUN) başlatıldı; genel internet çıkışı aktif.",
            engine::ENGINE_VERSION
        )
    };
    Ok(ConnectResponse {
        connected: true,
        tun_active: true,
        proxy_ok: probe.proxy_ok,
        discord_verified: probe.discord_ok,
        web_verified: probe.web_ok,
        latency_ms: probe.connect_ms,
        network_ms: probe.network_ms,
        proxy_connect_ms: probe.proxy_connect_ms,
        proxy_tls_ms: probe.proxy_tls_ms,
        proxy_total_ms: probe.proxy_total_ms,
        proxy_backup_saved: false,
        sentinel_armed: true,
        winhttp_applied: false,
        cli_args: args,
        engine_path: path.display().to_string(),
        engine_version: engine::engine_version_string(),
        doh_provider: cfg.doh_provider.clone(),
        doh_latency_ms: 0,
        message,
        warning: None,
    })
}

fn do_start_proxy_inner(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
    require_discord: bool,
    uwp_loopback: bool,
    tun_fallback_warning: Option<&str>,
) -> Result<ConnectResponse, String> {
    // Any early return after this point must leave Windows without a dead
    // 127.0.0.1 proxy. On success the guard is disarmed below.
    let mut proxy_guard = LoopbackProxyGuard {
        port: cfg.proxy_port,
        armed: true,
    };
    // Remove a dead proxy left by a cancelled/raced previous start.
    let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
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

    let probe = if require_discord {
        engine::probe_discord_fast(cfg.proxy_port)
    } else {
        engine::probe_connectivity(cfg.proxy_port)
    };
    // The local proxy must accept connections. A site-specific 502 (Discord,
    // Cloudflare, Sandbox NAT) is a warning, not a reason to kill the engine.
    if !probe.proxy_ok && !engine::probe_local_port(cfg.proxy_port) {
        terminate_child(child);
        return Err(format!(
            "SpoofDPI dinlemeye başladı ancak yerel proxy bağlantısı kurulamadı.\n{}\n\
             Öneri: Bypass modunu değiştirin (Güçlü / 4 bayt) ve tekrar deneyin.",
            probe.detail
        ));
    }
    if require_discord && !probe.discord_ok {
        terminate_child(child);
        return Err(format!(
            "Bu FDPI profili Discord TLS el sıkışmasını geçemedi.\n{}",
            probe.detail
        ));
    }

    // The user may have quit/disconnected while we were waiting for the engine;
    // never apply a system proxy after shutdown was requested.
    if !lock(inner).desired_connected || SHUTTING_DOWN.load(Ordering::SeqCst) {
        terminate_child(child);
        let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
        return Err("Başlatma iptal edildi.".to_string());
    }

    // Eduroam profile: clamp MTU before redirecting traffic. A failure is a
    // warning, never a reason to leave the user offline.
    let mut eduroam_warning: Option<String> = None;
    let mut eduroam_interface: Option<String> = None;
    let mut eduroam_original_mtu: Option<u16> = None;
    if cfg.is_eduroam() {
        let wifi = eduroam::wifi_status();
        if wifi.is_eduroam && !wifi.interface.is_empty() {
            match eduroam::apply_mtu(&wifi.interface) {
                Ok(applied_mtu) => {
                    if applied_mtu.changed {
                        eduroam_interface = Some(applied_mtu.interface.clone());
                        eduroam_original_mtu = Some(applied_mtu.original_mtu);
                    }
                }
                Err(error) => {
                    eduroam_warning = Some(format!(
                        "Eduroam MTU 1400 uygulanamadı (yönetici izni gerekli olabilir): {error}"
                    ));
                }
            }
        } else {
            eduroam_warning = Some(
                "eduroam Wi-Fi algılanmadı. Mod yine de uygulandı; MTU ayarı atlandı.".to_string(),
            );
        }
    }

    // Engine is proven healthy: now (and only now) redirect Windows traffic.
    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_system_wide()) {
        Ok(a) => a,
        Err(e) => {
            if let (Some(interface), Some(original)) =
                (eduroam_interface.as_deref(), eduroam_original_mtu)
            {
                let _ = eduroam::restore_mtu(interface, original);
            }
            let _ = proxy_sentinel::restore_system_proxy(true);
            terminate_child(child);
            return Err(e);
        }
    };

    if is_admin() && uwp_loopback {
        let _ = uwp::ensure_scoped_exemptions_synced();
    }

    let mut quic_warning = None;
    if cfg.quic_block {
        match wfp_killswitch::enable_fdpi_quic_block() {
            Ok(0) => {
                quic_warning = Some(
                    "QUIC uyumluluk modu açık ancak bilinen tarayıcı/Discord yolu bulunamadı."
                        .to_string(),
                );
            }
            Ok(count) => {
                eprintln!("[LD-FDPI][WFP] FDPI QUIC block active for {count} app path(s)");
            }
            Err(error) => {
                quic_warning = Some(format!("QUIC uyumluluk filtresi uygulanamadı: {error}"));
            }
        }
    }

    let generation = {
        let mut rt = lock(inner);
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = true;
        rt.desired_connected = true;
        rt.tun_active = false;
        set_tun_active_flag(false);
        rt.child = Some(child);
        rt.config = cfg.clone();
        rt.sidecar_path = Some(path.clone());
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.eduroam_interface = eduroam_interface;
        rt.eduroam_original_mtu = eduroam_original_mtu;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    let mut warning = applied.warning.clone();
    if let Some(quic) = quic_warning {
        warning = Some(match warning {
            Some(existing) => format!("{existing} {quic}"),
            None => quic,
        });
    }
    let mut message = if probe.discord_ok {
        format!(
            "SpoofDPI {} başlatıldı; discord.com TLS el sıkışması proxy üzerinden doğrulandı. \
             Sistem proxy'si 127.0.0.1:{} adresine yönlendirildi.",
            engine::ENGINE_VERSION,
            cfg.proxy_port
        )
    } else {
        warning = Some(match warning {
            Some(w) => format!("discord.com TLS doğrulanamadı. {w}"),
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

    if cfg.is_system_wide() {
        message = if applied.winhttp_applied {
            format!(
                "{message} {}: WinHTTP + WinINet etkin.",
                if cfg.is_eduroam() {
                    "Eduroam Modu"
                } else {
                    "Oyun Modu"
                }
            )
        } else {
            format!(
                "{message} {} seçildi ancak WinHTTP uygulanamadı; WinINet aktif.",
                if cfg.is_eduroam() {
                    "Eduroam Modu"
                } else {
                    "Oyun Modu"
                }
            )
        };
    }

    if let Some(note) = eduroam_warning {
        warning = Some(match warning {
            Some(existing) => format!("{existing} {note}"),
            None => note,
        });
    }
    if let Some(tun_note) = tun_fallback_warning {
        warning = Some(match warning {
            Some(existing) => format!("{tun_note} {existing}"),
            None => tun_note.to_string(),
        });
    }

    proxy_guard.armed = false;
    Ok(ConnectResponse {
        connected: true,
        tun_active: false,
        proxy_ok: probe.proxy_ok,
        discord_verified: probe.discord_ok,
        web_verified: probe.web_ok,
        latency_ms: probe.connect_ms,
        network_ms: probe.network_ms,
        proxy_connect_ms: probe.proxy_connect_ms,
        proxy_tls_ms: probe.proxy_tls_ms,
        proxy_total_ms: probe.proxy_total_ms,
        proxy_backup_saved: applied.backup_saved,
        sentinel_armed: true,
        winhttp_applied: applied.winhttp_applied,
        cli_args: args,
        engine_path: path.display().to_string(),
        engine_version: engine::engine_version_string(),
        doh_provider: cfg.doh_provider.clone(),
        doh_latency_ms: 0,
        message,
        warning,
    })
}

fn wait_for_supervisor_idle(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while supervisor::current() == supervisor::NetMode::Transitioning && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(80));
    }
}

fn do_stop(inner: Arc<Mutex<Runtime>>) -> Result<DisconnectResponse, String> {
    // Publish disconnect intent immediately so any in-flight startup cancels early.
    {
        let mut rt = lock(&inner);
        rt.desired_connected = false;
        rt.last_error = None;
    }
    wait_for_supervisor_idle(Duration::from_millis(2500));
    let mode_guard = supervisor::begin(supervisor::NetMode::Disconnected, true)?;
    let _transition = transition_guard();

    let (child, was_connected, was_tun, eduroam_interface, eduroam_original_mtu, stopped_port) = {
        let mut rt = lock(&inner);
        let was = rt.connected;
        let was_tun = rt.tun_active;
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = false;
        rt.desired_connected = false;
        rt.degraded = false;
        rt.tun_active = false;
        rt.last_error = None;
        set_tun_active_flag(false);
        rt.winhttp_applied = false;
        (
            rt.child.take(),
            was,
            was_tun,
            rt.eduroam_interface.take(),
            rt.eduroam_original_mtu.take(),
            rt.config.proxy_port,
        )
    };

    if let Some(child) = child {
        terminate_sidecar(child, was_tun);
    }
    if was_tun {
        let _ = wintun::cleanup_tun_residue();
    }
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_fdpi_quic_block();

    if let (Some(interface), Some(original)) = (eduroam_interface.as_deref(), eduroam_original_mtu)
    {
        let _ = eduroam::restore_mtu(interface, original);
    }

    let report: RestoreReport = proxy_sentinel::restore_system_proxy(false)?;
    // Some Sandbox/host-policy environments re-assert the old loopback proxy
    // after restore. Engine is gone; never leave that dead port enabled.
    let dead_proxy_cleared = proxy_sentinel::force_disable_loopback(stopped_port);
    proxy_sentinel::disarm_stale_cleanup();
    let restored = report.restored() || dead_proxy_cleared;
    let external = report.status == "externalChangeKept" && !dead_proxy_cleared;

    let message = if dead_proxy_cleared {
        "Bağlantı kesildi. Ölü loopback proxy temizlendi (ProxyEnable=0).".to_string()
    } else if restored {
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

    mode_guard.commit();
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
    cfg: EngineConfig,
    lan_allowed: bool,
) -> Result<SoftRestartResponse, String> {
    // Wait briefly if boot auto-connect or another quick-toggle is finishing.
    wait_for_supervisor_idle(Duration::from_secs(3));
    if !lock(&inner).connected {
        return Ok(SoftRestartResponse {
            restarted: false,
            tun_active: false,
            latency_ms: 0,
            cli_args: Vec::new(),
            doh_provider: cfg.doh_provider,
            doh_latency_ms: 0,
            message: "Ayarlar kaydedildi; bir sonraki bağlantıda uygulanacak.".to_string(),
        });
    }
    let mode_guard = supervisor::begin(supervisor::NetMode::DpiActive, true)?;
    let _transition = transition_guard();

    let requested_provider = cfg.doh_provider.clone();
    let (mut cfg, auto_selection) = resolve_engine_doh(cfg);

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

    let mut result = do_restart_inner(&inner, &cfg);
    if let Ok(ref mut response) = result {
        if let Some(selection) = &auto_selection {
            response.doh_provider = selection.id.clone();
            response.doh_latency_ms = selection.median_ms;
        }
    }
    {
        let mut rt = lock(&inner);
        rt.connecting = false;
        if let Err(ref e) = result {
            rt.last_error = Some(e.clone());
        }
    }
    if result.is_ok() {
        let mut persist = cfg.clone();
        persist.doh_provider = requested_provider;
        persist_engine_choice(&app_config, &persist);
        mode_guard.commit();
    } else {
        drop(mode_guard);
        supervisor::force_disconnected();
    }
    result
}

fn do_restart_inner(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
) -> Result<SoftRestartResponse, String> {
    let (old_child, old_port, was_tun, old_eduroam_interface, old_eduroam_mtu) = {
        let mut rt = lock(inner);
        if !rt.connected {
            return Err("Canlı yenileme için önce bağlanın.".to_string());
        }
        let old_port = rt.config.proxy_port;
        let was_tun = rt.tun_active;
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = false;
        rt.desired_connected = true;
        rt.tun_active = false;
        set_tun_active_flag(false);
        rt.winhttp_applied = false;
        (
            rt.child.take(),
            old_port,
            was_tun,
            rt.eduroam_interface.take(),
            rt.eduroam_original_mtu.take(),
        )
    };

    // Release Windows loopback proxy BEFORE killing old_child so browsing stays
    // online directly instead of hanging on a dead port during sidecar restart.
    let _ = proxy_sentinel::clear_loopback(old_port);

    if let Some(child) = old_child {
        terminate_sidecar(child, was_tun);
    }
    if was_tun {
        let _ = wintun::cleanup_tun_residue();
    }
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_fdpi_quic_block();

    if old_port != cfg.proxy_port {
        let _ = proxy_sentinel::restore_system_proxy(true);
    }

    let mut tun_fallback_note: Option<String> = None;
    if cfg.is_game_mode() && !cfg.lan_sharing {
        match try_start_tun_session(inner, cfg, false) {
            Ok((child, path, args, probe)) => {
                if let (Some(interface), Some(original)) =
                    (old_eduroam_interface.as_deref(), old_eduroam_mtu)
                {
                    let _ = eduroam::restore_mtu(interface, original);
                }
                let _ = proxy_sentinel::restore_system_proxy(true);
                let generation = {
                    let mut rt = lock(inner);
                    rt.connected = true;
                    rt.desired_connected = true;
                    rt.degraded = false;
                    rt.tun_active = true;
                    set_tun_active_flag(true);
                    rt.child = Some(child);
                    rt.config = cfg.clone();
                    rt.sidecar_path = Some(path);
                    rt.last_probe = Some(probe.clone());
                    rt.winhttp_applied = false;
                    rt.last_error = None;
                    rt.eduroam_interface = None;
                    rt.eduroam_original_mtu = None;
                    rt.generation
                };
                arm_watchdog(inner.clone(), generation);
                return Ok(SoftRestartResponse {
                    restarted: true,
                    tun_active: true,
                    latency_ms: probe.connect_ms,
                    cli_args: args,
                    doh_provider: cfg.doh_provider.clone(),
                    doh_latency_ms: 0,
                    message: format!(
                        "Motor canlı olarak yenilendi (Oyun Modu Wintun TUN | DoH {}).",
                        cfg.doh_provider
                    ),
                });
            }
            Err(err) => {
                tun_fallback_note = Some(format!(
                    "Wintun TUN başlatılamadı ({err}); Oyun Proxy moduna geçildi."
                ));
            }
        }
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

    if !lock(inner).desired_connected || SHUTTING_DOWN.load(Ordering::SeqCst) {
        terminate_child(child);
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err("Başlatma iptal edildi.".to_string());
    }

    let mut eduroam_interface = old_eduroam_interface.clone();
    let mut eduroam_original_mtu = old_eduroam_mtu;
    let mut eduroam_note: Option<String> = None;

    if cfg.is_eduroam() {
        if eduroam_interface.is_none() {
            let wifi = eduroam::wifi_status();
            if wifi.is_eduroam && !wifi.interface.is_empty() {
                match eduroam::apply_mtu(&wifi.interface) {
                    Ok(applied_mtu) => {
                        if applied_mtu.changed {
                            eduroam_interface = Some(applied_mtu.interface.clone());
                            eduroam_original_mtu = Some(applied_mtu.original_mtu);
                        }
                    }
                    Err(error) => {
                        eduroam_note = Some(format!("Eduroam MTU uygulanamadı: {error}"));
                    }
                }
            }
        }
    } else if let (Some(interface), Some(original)) =
        (eduroam_interface.take(), eduroam_original_mtu.take())
    {
        let _ = eduroam::restore_mtu(&interface, original);
    }

    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_system_wide()) {
        Ok(a) => a,
        Err(e) => {
            if let (Some(interface), Some(original)) =
                (eduroam_interface.as_deref(), eduroam_original_mtu)
            {
                let _ = eduroam::restore_mtu(interface, original);
            }
            terminate_child(child);
            let _ = proxy_sentinel::restore_system_proxy(true);
            return Err(e);
        }
    };

    let mut quic_note = None;
    if cfg.quic_block {
        match wfp_killswitch::enable_fdpi_quic_block() {
            Ok(0) => quic_note = Some("QUIC modu: bilinen uygulama yolu bulunamadı.".to_string()),
            Ok(_) => {}
            Err(error) => quic_note = Some(format!("QUIC modu uygulanamadı: {error}")),
        }
    }

    let generation = {
        let mut rt = lock(inner);
        rt.connected = true;
        rt.desired_connected = true;
        rt.degraded = false;
        rt.tun_active = false;
        set_tun_active_flag(false);
        rt.child = Some(child);
        rt.config = cfg.clone();
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.eduroam_interface = eduroam_interface;
        rt.eduroam_original_mtu = eduroam_original_mtu;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    let mut message = format!(
        "Motor canlı olarak yenilendi (Mod {} | Chunk {} B | DoH {}).",
        cfg.connection_mode, cfg.chunk_size, cfg.doh_provider
    );
    if let Some(note) = eduroam_note {
        message = format!("{message} {note}");
    }
    if let Some(note) = quic_note {
        message = format!("{message} {note}");
    }
    if let Some(note) = tun_fallback_note {
        message = format!("{message} {note}");
    }

    Ok(SoftRestartResponse {
        restarted: true,
        tun_active: false,
        latency_ms: probe.connect_ms,
        cli_args: args,
        doh_provider: cfg.doh_provider.clone(),
        doh_latency_ms: 0,
        message,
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
            let was_tun = guard.tun_active;
            guard.tun_active = false;
            set_tun_active_flag(false);
            guard.last_error = Some("SpoofDPI süreci beklenmedik şekilde kapandı.".to_string());
            let interface = guard.eduroam_interface.take();
            let original_mtu = guard.eduroam_original_mtu.take();
            drop(guard);
            CHILD_PID.store(0, Ordering::SeqCst);
            if was_tun {
                let _ = wintun::cleanup_tun_residue();
                proxy_sentinel::disarm_stale_cleanup();
            }
            if let (Some(interface), Some(original)) = (interface.as_deref(), original_mtu) {
                let _ = eduroam::restore_mtu(interface, original);
            }
            let _ = proxy_sentinel::restore_system_proxy(false);
            break;
        }
    });
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

#[tauri::command]
async fn get_initial_state(state: State<'_, AppState>) -> Result<InitialStateResponse, String> {
    let (connected, desired, connecting, tun_active, path, last_error) = {
        let rt = lock(&state.inner);
        (
            rt.connected,
            rt.desired_connected,
            rt.connecting,
            rt.tun_active,
            rt.sidecar_path.clone(),
            rt.last_error.clone(),
        )
    };
    let app_cfg = lock(&state.app_config).clone();
    let pac_running = state.pac_running.load(Ordering::SeqCst);
    let autostart_effective = state.autostart_effective.load(Ordering::SeqCst);
    let autostart_error = lock(&state.autostart_error).clone();
    let sentinel_clean_last_boot = state.sentinel_clean_boot;
    let sentinel_recovered = state.sentinel_recovered;

    tauri::async_runtime::spawn_blocking(move || {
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
            tun_active,
            engine_found: resolved.is_ok(),
            engine_path,
            engine_version: engine::engine_version_string(),
            local_ip: engine::detect_lan_ip(),
            pac_running,
            config: app_cfg,
            autostart_effective,
            autostart_error,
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
            sentinel_clean_last_boot,
            sentinel_recovered,
            last_error,
        }
    })
    .await
    .map_err(|e| format!("İlk durum görevi çöktü: {e}"))
}

fn tray_menu_labels(en: bool) -> (&'static str, &'static str, &'static str, &'static str, &'static str) {
    if en {
        (
            "Open LD FDPI",
            "Connect",
            "Disconnect",
            "Emergency Proxy Repair (Sentinel)",
            "Safe Quit (Restore Proxy)",
        )
    } else {
        (
            "LD FDPI Arayüzünü Aç",
            "Bağlan",
            "Bağlantıyı Kes",
            "Acil Proxy Onarımı (Sentinel)",
            "Güvenli Çıkış (Proxy Geri Yükle)",
        )
    }
}

fn apply_ui_language(app: &AppHandle, state: &AppState, en: bool) {
    let (show_lbl, connect_lbl, disconnect_lbl, restore_lbl, quit_lbl) = tray_menu_labels(en);
    if let Ok(guard) = state.tray_items.lock() {
        if let Some(ref items) = *guard {
            let _ = items.show.set_text(show_lbl);
            let _ = items.connect.set_text(connect_lbl);
            let _ = items.disconnect.set_text(disconnect_lbl);
            let _ = items.restore.set_text(restore_lbl);
            let _ = items.quit.set_text(quit_lbl);
        }
    }
    if let Some(w) = app.get_webview_window("main") {
        let title = if en {
            "LD FDPI - Local Proxy & DPI Bypass"
        } else {
            "LD FDPI - Yerel Proxy & DPI Bypass"
        };
        let _ = w.set_title(title);
    }
    let (connected, connecting, tun_active, port, doh) = {
        let rt = lock(&state.inner);
        (
            rt.connected,
            rt.connecting,
            rt.tun_active,
            rt.config.proxy_port,
            rt.config.doh_provider.clone(),
        )
    };
    sync_tray_tooltip(app, connected, connecting, tun_active, port, &doh);
}

static LAST_TRAY_TOOLTIP: Mutex<String> = Mutex::new(String::new());

fn sync_tray_tooltip(
    app: &AppHandle,
    connected: bool,
    connecting: bool,
    tun_active: bool,
    port: u16,
    doh_provider: &str,
) {
    let en = UI_LANG_EN.load(Ordering::SeqCst);
    let doh_tag = doh_provider.to_ascii_uppercase();
    let tip = if connecting {
        if en {
            "LD FDPI — Connecting...".to_string()
        } else {
            "LD FDPI — Bağlanıyor...".to_string()
        }
    } else if connected && tun_active {
        if en {
            format!("LD FDPI — Connected (Wintun TUN · {doh_tag})")
        } else {
            format!("LD FDPI — Bağlı (Wintun TUN · {doh_tag})")
        }
    } else if connected {
        if en {
            format!("LD FDPI — Connected (127.0.0.1:{port} · {doh_tag})")
        } else {
            format!("LD FDPI — Bağlı (127.0.0.1:{port} · {doh_tag})")
        }
    } else if en {
        "LD FDPI — Local Proxy & DPI Bypass".to_string()
    } else {
        "LD FDPI — Yerel Proxy & DPI Bypass".to_string()
    };
    let changed = {
        let mut guard = lock(&LAST_TRAY_TOOLTIP);
        if *guard == tip {
            false
        } else {
            *guard = tip.clone();
            true
        }
    };
    if changed {
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_tooltip(Some(tip));
        }
    }
}

#[tauri::command]
fn set_ui_lang(app: AppHandle, state: State<'_, AppState>, lang: String) {
    let norm = if lang.eq_ignore_ascii_case("en") { "en" } else { "tr" };
    let en = norm == "en";
    UI_LANG_EN.store(en, Ordering::SeqCst);
    if let Ok(mut stored) = state.app_config.lock() {
        if stored.language != norm {
            stored.language = norm.to_string();
            let _ = stored.save();
        }
    }
    apply_ui_language(&app, &state, en);
}

#[tauri::command]
fn get_status(app: AppHandle, state: State<'_, AppState>) -> StatusResponse {
    let (connected, desired, connecting, tun_active, alive, port, doh, probe, last_error) = {
        let mut rt = lock(&state.inner);
        let alive = rt
            .child
            .as_mut()
            .map(|child| matches!(child.try_wait(), Ok(None)))
            .unwrap_or(false);
        (
            rt.connected,
            rt.desired_connected,
            rt.connecting,
            rt.tun_active,
            alive,
            rt.config.proxy_port,
            rt.config.doh_provider.clone(),
            rt.last_probe.clone(),
            rt.last_error.clone(),
        )
    };
    sync_tray_tooltip(&app, connected, connecting, tun_active, port, &doh);
    let window_visible = app
        .get_webview_window("main")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false);

    StatusResponse {
        is_connected: connected,
        desired_connected: desired,
        connecting,
        tun_active,
        engine_alive: alive,
        proxy_routed: if tun_active { alive } else { proxy_routed(port) },
        pac_running: state.pac_running.load(Ordering::SeqCst),
        window_visible,
        discord_verified: probe.as_ref().map(|p| p.discord_ok).unwrap_or(false),
        web_verified: probe.as_ref().map(|p| p.web_ok).unwrap_or(false),
        latency_ms: probe.as_ref().map(|p| p.connect_ms).unwrap_or(0),
        network_ms: probe.as_ref().map(|p| p.network_ms).unwrap_or(0),
        proxy_connect_ms: probe.as_ref().map(|p| p.proxy_connect_ms).unwrap_or(0),
        proxy_tls_ms: probe.as_ref().map(|p| p.proxy_tls_ms).unwrap_or(0),
        proxy_total_ms: probe.as_ref().map(|p| p.proxy_total_ms).unwrap_or(0),
        last_error,
    }
}

#[allow(dead_code)]
#[tauri::command]
async fn get_eduroam_status() -> Result<eduroam::EduroamStatus, String> {
    tauri::async_runtime::spawn_blocking(eduroam::status)
        .await
        .map_err(|e| format!("Eduroam durum görevi çöktü: {e}"))
}

#[allow(dead_code)]
#[tauri::command]
async fn connect_eduroam_wifi() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(eduroam::connect_wifi)
        .await
        .map_err(|e| format!("Eduroam bağlantı görevi çöktü: {e}"))?
}

#[allow(dead_code)]
#[tauri::command]
fn open_wifi_settings() -> Result<(), String> {
    eduroam::open_wifi_settings()
}


#[tauri::command]
fn open_download_page() -> Result<(), String> {
    updater::open_download_page()
}

#[tauri::command]
fn open_issue_url(url: String) -> Result<(), String> {
    updater::open_issue_url(&url)
}

#[tauri::command]
fn open_data_folder() -> Result<(), String> {
    let path = engine::app_data_dir();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let explorer = engine::windows_binary("explorer.exe")?;
        let mut command = std::process::Command::new(explorer);
        command.arg(path).stdin(std::process::Stdio::null());
        command.creation_flags(0x0800_0000);
        command
            .spawn()
            .map_err(|e| format!("Ayar klasörü açılamadı: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = path;
        Err("Bu platformda desteklenmiyor.".to_string())
    }
}

#[tauri::command]
async fn prepare_for_update(state: State<'_, AppState>) -> Result<(), String> {
    // Disarm KILL_ON_JOB_CLOSE first so the elevated updater installer spawned
    // before exit is not terminated when this process closes.
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine::disarm_process_job();
        let _ = do_stop(inner.clone());
        #[cfg(target_os = "windows")]
        let _ = wfp_killswitch::disable_fdpi_quic_block();
        let _ = wintun::cleanup_tun_residue();
        let port = lock(&inner).config.proxy_port;
        let _ = proxy_sentinel::force_disable_loopback(port);
        engine::hunt_zombie_processes();
    })
    .await
    .map_err(|e| format!("Güncelleme hazırlığı başarısız: {e}"))?;
    Ok(())
}

#[tauri::command]
fn rearm_after_update_abort() {
    engine::rearm_process_job();
}

#[tauri::command]
fn restart_app(app: tauri::AppHandle) {
    app.restart();
}

#[tauri::command]
async fn connect_without_login() -> Result<captive::CaptiveResult, String> {
    tauri::async_runtime::spawn_blocking(captive::connect_without_login)
        .await
        .map_err(|e| format!("Captive portal görevi çöktü: {e}"))?
}

#[tauri::command]
async fn auto_select_bypass() -> Result<auto_bypass::AutoBypassResult, String> {
    tauri::async_runtime::spawn_blocking(auto_bypass::select)
        .await
        .map_err(|e| format!("Otomatik bypass görevi çöktü: {e}"))?
}

#[tauri::command]
async fn cleanup_wfp_residue() -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(|| {
            let _ = wfp_killswitch::disable_fdpi_quic_block();
            wfp_killswitch::disable_killswitch()?;
            Ok("LD FDPI WFP kalıntıları temizlendi.".to_string())
        })
        .await
        .map_err(|e| format!("WFP onarım görevi çöktü: {e}"))?
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok("WFP yalnızca Windows'ta kullanılır.".to_string())
    }
}

#[tauri::command]
async fn full_network_repair(state: State<'_, AppState>) -> Result<RepairReport, String> {
    if let Ok(mut guard) = state.pac.lock() {
        if let Some(handle) = guard.take() {
            handle.stop();
        }
    }
    state.pac_running.store(false, Ordering::SeqCst);

    let inner = state.inner.clone();
    let app_config = state.app_config.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let mut steps = Vec::new();
        supervisor::force_disconnected();

        // 1. Active sidecar + scoped zombie processes + LAN firewall rule
        let (port, child) = {
            let mut rt = lock(&inner);
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.connecting = false;
            rt.degraded = false;
            rt.tun_active = false;
            set_tun_active_flag(false);
            (rt.config.proxy_port, rt.child.take())
        };
        if let Some(child) = child {
            terminate_child(child);
        }
        CHILD_PID.store(0, Ordering::SeqCst);
        let killed = engine::hunt_zombie_processes();
        let _ = engine::configure_lan_firewall_rule(false, port, 18081);
        steps.push(RepairStep {
            id: "sidecar".to_string(),
            name: "Motor, PAC ve Zombi Süreçler".to_string(),
            ok: true,
            detail: format!("Aktif oturum durduruldu; {killed} zombi süreç sonlandırıldı."),
        });

        // 2. System Proxy (WinINet + WinHTTP) + Sentinel + RunOnce
        let proxy_res = proxy_sentinel::restore_system_proxy(true);
        let dead_18080 = proxy_sentinel::clear_dead_loopback(18080);
        let dead_cfg = if port != 18080 {
            proxy_sentinel::clear_dead_loopback(port)
        } else {
            false
        };
        proxy_sentinel::disarm_stale_cleanup();
        let (proxy_ok, proxy_detail) = match proxy_res {
            Ok(report) => (
                true,
                if dead_18080 || dead_cfg {
                    format!("{} (ölü loopback proxy temizlendi)", report.message)
                } else {
                    report.message
                },
            ),
            Err(e) => {
                let cleared = proxy_sentinel::force_disable_loopback(port);
                (
                    cleared,
                    format!("Yedek hatası: {e}; zorla loopback temizliği={cleared}"),
                )
            }
        };
        steps.push(RepairStep {
            id: "proxy".to_string(),
            name: "Sistem Proxy (WinINet + WinHTTP) & RunOnce".to_string(),
            ok: proxy_ok,
            detail: proxy_detail,
        });

        // 3. WFP & QUIC filters
        #[cfg(target_os = "windows")]
        let (wfp_ok, wfp_detail) = {
            let q = wfp_killswitch::disable_fdpi_quic_block();
            let l = wfp_killswitch::disable_killswitch();
            match (q, l) {
                (Ok(()), Ok(())) => (
                    true,
                    "WFP QUIC (UDP/443) ve eski kalıcı filtreler temizlendi.".to_string(),
                ),
                (qe, le) => (
                    false,
                    format!("WFP temizliği kısmi (yönetici gerekebilir): QUIC={qe:?} Legacy={le:?}"),
                ),
            }
        };
        #[cfg(not(target_os = "windows"))]
        let (wfp_ok, wfp_detail) = (true, "WFP yalnızca Windows'ta geçerlidir.".to_string());
        steps.push(RepairStep {
            id: "wfp".to_string(),
            name: "WFP / QUIC Filtreleri".to_string(),
            ok: wfp_ok,
            detail: wfp_detail,
        });

        // 4. Virtual TUN adapter + split routes cleanup
        let (tun_ok, tun_detail) = match wintun::cleanup_tun_residue() {
            Ok(msg) => (true, msg),
            Err(e) => (false, e),
        };
        steps.push(RepairStep {
            id: "tun".to_string(),
            name: "Wintun / Sanal Adaptör & Rotalar".to_string(),
            ok: tun_ok,
            detail: tun_detail,
        });

        // 5. Eduroam MTU + Scoped UWP Loopback + DNS Flush
        let mtu_msg = eduroam::restore_from_backup()
            .unwrap_or_else(|| "MTU yedeği temiz.".to_string());
        let uwp_msg = match uwp::revert_scoped_exemptions() {
            Ok(n) => {
                if let Ok(mut saved) = app_config.lock() {
                    if saved.uwp_loopback || saved.lan_sharing {
                        saved.uwp_loopback = false;
                        saved.lan_sharing = false;
                        let _ = saved.save();
                    }
                }
                if n > 0 {
                    format!("{n} UWP muafiyeti geri alındı.")
                } else {
                    "UWP kalıntısı yok.".to_string()
                }
            }
            Err(e) => format!("UWP uyarısı: {e}"),
        };
        let dns_flushed = engine::flush_dns_cache();
        steps.push(RepairStep {
            id: "dns_mtu".to_string(),
            name: "DNS Önbelleği, MTU & UWP Temizliği".to_string(),
            ok: dns_flushed,
            detail: format!(
                "ipconfig /flushdns={} · {} · {}",
                if dns_flushed { "OK" } else { "uyarı" },
                mtu_msg,
                uwp_msg
            ),
        });

        // 6. Real post-repair connectivity verification (ICMP + DNS + HTTPS)
        let icmp_ok = engine::icmp_ping("1.1.1.1", 1500);
        let dns_ok = engine::dns_probe("1.1.1.1", 1800);
        let https_ok = {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                engine::system32_binary("curl.exe")
                    .ok()
                    .and_then(|curl| {
                        std::process::Command::new(curl)
                            .args(["-4", "-sS", "--max-time", "5", "https://1.1.1.1/cdn-cgi/trace"])
                            .stdin(std::process::Stdio::null())
                            .creation_flags(CREATE_NO_WINDOW)
                            .output()
                            .ok()
                    })
                    .map(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).contains("ip="))
                    .unwrap_or(false)
            }
            #[cfg(not(target_os = "windows"))]
            {
                icmp_ok || dns_ok
            }
        };
        let net_ok = icmp_ok || dns_ok || https_ok;
        steps.push(RepairStep {
            id: "verify".to_string(),
            name: "Bağlantı Doğrulaması (ICMP / DNS / HTTPS)".to_string(),
            ok: net_ok,
            detail: format!(
                "Ping(1.1.1.1)={} · DNS(1.1.1.1:53)={} · HTTPS(1.1.1.1:443)={}",
                if icmp_ok { "OK" } else { "Yok" },
                if dns_ok { "OK" } else { "Yok" },
                if https_ok { "OK" } else { "Yok" }
            ),
        });

        let success = proxy_ok && net_ok;
        let summary = if success {
            "Tam ağ onarımı tamamlandı; sistem proxy ve internet erişimi doğrulandı.".to_string()
        } else if proxy_ok {
            "Proxy ve kalıntılar temizlendi; ancak internet erişimi doğrulanamadı (Wi-Fi/modem kontrol edin).".to_string()
        } else {
            "Onarım kısmen tamamlandı; ayrıntılar için adımları inceleyin.".to_string()
        };

        RepairReport {
            success,
            steps,
            icmp_ok,
            dns_ok,
            https_ok,
            summary,
        }
    })
    .await
    .map_err(|e| format!("Tam ağ onarımı çöktü: {e}"))
}

#[tauri::command]
async fn toggle_uwp_loopback(
    enabled: bool,
    state: State<'_, AppState>,
) -> Result<UwpLoopbackResponse, String> {
    let app_config = state.app_config.clone();
    let pac_running = state.pac_running.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let count = if enabled {
            if !is_admin() {
                return Err(
                    "Mağaza ve Xbox izni için yönetici yetkisi gerekir.".to_string(),
                );
            }
            uwp::enable_scoped_exemptions().unwrap_or(0)
        } else {
            uwp::revert_scoped_exemptions().unwrap_or(0)
        };

        {
            let mut cfg = lock(&app_config);
            cfg.uwp_loopback = enabled;
            cfg.lan_sharing = pac_running.load(Ordering::SeqCst);
            let _ = cfg.save();
        }

        let message = if enabled {
            if count > 0 {
                format!("{count} Microsoft Store / Xbox / Roblox paketi için dar kapsamlı loopback izni verildi.")
            } else {
                "Mağaza ve Xbox izni açıldı (yeni kurulan paketler bağlantıda otomatik eklenir)."
                    .to_string()
            }
        } else {
            format!("{count} UWP loopback izni geri alındı.")
        };

        Ok(UwpLoopbackResponse {
            enabled,
            count,
            message,
        })
    })
    .await
    .map_err(|e| format!("UWP görevi çöktü: {e}"))?
}

#[tauri::command]
async fn build_privacy_issue_report(
    category: String,
    description: String,
    site: String,
    isp: String,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let cfg = lock(&state.app_config).clone();
    let (connected, degraded) = {
        let rt = lock(&state.inner);
        (rt.connected, rt.degraded)
    };
    let profile = cfg.last_dpi_profile;
    let clean_desc = redaction::redact(description.trim());
    let clean_site = redaction::redact_line(site.trim());
    let clean_isp = redaction::redact_line(isp.trim());

    let report = format!(
        "### LD FDPI Sorun Bildirimi (Gizlilik Korumalı)\n\
         - **Kategori:** {}\n\
         - **Sürüm:** v{}\n\
         - **Çalışma Modu:** {} | Bypass: {} (chunk {}B) | Profil: #{}\n\
         - **DoH:** {} | QUIC Blok: {} | UWP: {}\n\
         - **Yönetici Yetkisi:** {} | Durum: {}{}\n\
         - **İSS:** {}\n\
         - **Etkilenen Site:** {}\n\n\
         #### Açıklama\n{}\n",
        if category.trim().is_empty() { "connect" } else { category.trim() },
        env!("CARGO_PKG_VERSION"),
        cfg.connection_mode,
        cfg.bypass_mode,
        cfg.chunk_size,
        profile,
        cfg.doh_provider,
        if cfg.quic_block { "Açık" } else { "Kapalı" },
        if cfg.uwp_loopback { "Açık" } else { "Kapalı" },
        if is_admin() { "Evet" } else { "Hayır" },
        if connected { "Bağlı" } else { "Bağlı Değil" },
        if degraded { " (Kısıtlı/Degraded)" } else { "" },
        if clean_isp.is_empty() { cfg.isp_profile } else { clean_isp },
        if clean_site.is_empty() { "—" } else { &clean_site },
        if clean_desc.is_empty() { "(açıklama yok)" } else { clean_desc.trim() },
    );
    Ok(redaction::redact(&report))
}

#[tauri::command]
async fn diagnostics_report(state: State<'_, AppState>) -> Result<String, String> {
    let (connected, desired, port) = {
        let rt = lock(&state.inner);
        (rt.connected, rt.desired_connected, rt.config.proxy_port)
    };
    let alive = engine_alive(&state.inner);
    let routed = proxy_routed(port);
    let config = lock(&state.app_config).clone();

    tauri::async_runtime::spawn_blocking(move || {
        let dir = engine::app_data_dir();
        let mut logs = String::new();
        for name in ["spoofdpi.log", "auto-recovery.log", "panic.log"] {
            logs.push_str(&format!("\n--- {name} ---\n"));
            if let Ok(text) = std::fs::read_to_string(dir.join(name)) {
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(50);
                logs.push_str(&lines[start..].join("\n"));
            }
        }
        Ok(redaction::redact(
            &serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "fdpi": {
                    "connected": connected,
                    "desiredConnected": desired,
                    "engineAlive": alive,
                    "proxyRouted": routed,
                    "proxyPort": port,
                },
                "systemProxy": proxy_sentinel::system_proxy_state().ok(),
                "config": config,
                "logs": logs,
            })
            .to_string(),
        ))
    })
    .await
    .map_err(|e| format!("Tanılama görevi çöktü: {e}"))?
}

fn eduroam_diagnostics_blocking() -> Vec<DiagnosticItem> {
    let wifi = eduroam::wifi_status();
    let mut items = Vec::new();

    items.push(diag(
        "eduroam_wifi",
        "Wi-Fi / SSID",
        wifi.connected,
        if wifi.connected {
            format!(
                "{} · {} · {}",
                wifi.ssid, wifi.interface, wifi.authentication
            )
        } else {
            "Kablosuz bağlantı yok".to_string()
        },
    ));
    items.push(diag(
        "eduroam_ssid",
        "eduroam algılama",
        wifi.is_eduroam,
        if wifi.is_eduroam {
            "eduroam ağındasınız".to_string()
        } else {
            format!(
                "SSID: {}",
                if wifi.ssid.is_empty() {
                    "—"
                } else {
                    &wifi.ssid
                }
            )
        },
    ));

    let enterprise = wifi.authentication.to_lowercase().contains("enterprise")
        || wifi.authentication.to_lowercase().contains("kurumsal")
        || wifi.authentication.to_lowercase().contains("802.1x");
    items.push(diag(
        "eduroam_8021x",
        "802.1X / kurumsal kimlik",
        enterprise,
        if enterprise {
            wifi.authentication.clone()
        } else {
            "Kurumsal kimlik doğrulama algılanmadı".to_string()
        },
    ));

    let mtu = if wifi.interface.is_empty() {
        None
    } else {
        eduroam::current_mtu(&wifi.interface)
    };
    items.push(diag(
        "eduroam_mtu",
        "Wi-Fi MTU",
        mtu.map(|value| value <= 1420).unwrap_or(false),
        mtu.map(|value| {
            format!(
                "{value} B{}",
                if value > 1420 {
                    " — Eduroam modu 1400'e indirir"
                } else {
                    ""
                }
            )
        })
        .unwrap_or_else(|| "Okunamadı".to_string()),
    ));

    let targets = [
        ("eduroam_discord_tcp", "Discord TCP 443", "discord.com", 443),
        (
            "eduroam_media_tcp",
            "Discord Media TCP 443",
            "discord.media",
            443,
        ),
        (
            "eduroam_voice_tcp",
            "Discord ses TCP 2087",
            "discord.media",
            2087,
        ),
    ];
    let mut handles = Vec::new();
    for (id, name, host, port) in targets {
        handles.push(std::thread::spawn(move || {
            let latency = eduroam::tcp_probe(host, port, Duration::from_millis(2500));
            (id, name, host, port, latency)
        }));
    }
    for handle in handles {
        if let Ok((id, name, host, port, latency)) = handle.join() {
            items.push(diag(
                id,
                name,
                latency.is_some(),
                match latency {
                    Some(ms) => format!("{host}:{port} · {ms} ms"),
                    None => format!("{host}:{port} · bağlantı kurulamadı"),
                },
            ));
        }
    }

    let udp_ok = eduroam::udp_stun_probe("stun.l.google.com", 19302, Duration::from_millis(1800));
    items.push(diag(
        "eduroam_voice_udp",
        "UDP / STUN (ses ön koşulu)",
        udp_ok,
        if udp_ok {
            "UDP çıkışı çalışıyor. Discord sesi ayrıca UDP 19294-19344 ve 50000-50100 kullanır; \
             kurum bu aralıkları engelliyorsa HTTP proxy sesi taşıyamaz."
                .to_string()
        } else {
            "UDP çıkışı engelli görünüyor. Discord metin/uygulama çalışabilir; ses çalışmaz."
                .to_string()
        },
    ));

    items
}

#[allow(dead_code)]
#[tauri::command]
async fn run_eduroam_diagnostics() -> Result<Vec<DiagnosticItem>, String> {
    tauri::async_runtime::spawn_blocking(eduroam_diagnostics_blocking)
        .await
        .map_err(|e| format!("Eduroam tanılama görevi çöktü: {e}"))
}

#[tauri::command(async)]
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
    mut config: EngineConfig,
) -> Result<ConnectResponse, String> {
    // Never trust the webview/config file with raw sidecar parameters.
    config.proxy_port = config.proxy_port.clamp(1024, u16::MAX);
    config.pac_port = config.pac_port.clamp(1024, u16::MAX);
    if config.pac_port == config.proxy_port {
        config.pac_port = config.proxy_port.saturating_add(1).max(1025);
    }
    config.chunk_size = config.chunk_size.clamp(1, u16::MAX);
    if config.bypass_mode > 2 {
        config.bypass_mode = 1;
    }
    if !matches!(
        config.doh_provider.as_str(),
        "auto" | "cloudflare" | "google" | "adguard"
    ) {
        config.doh_provider = "auto".to_string();
    }
    let inner = state.inner.clone();
    let app_config = state.app_config.clone();
    let lan_allowed = state.pac_running.load(Ordering::SeqCst);
    if lan_allowed {
        if let Ok(pac) = state.pac.lock() {
            if let Some(handle) = pac.as_ref() {
                handle.switch_to_proxy();
            }
        }
    }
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
    if let Ok(pac) = state.pac.lock() {
        if let Some(handle) = pac.as_ref() {
            handle.switch_to_direct();
        }
    }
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
    tauri::async_runtime::spawn_blocking(move || do_restart(inner, app_config, config, lan_allowed))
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
        let (connected, tun_active, cfg) = {
            let rt = lock(&inner);
            (rt.connected, rt.tun_active, rt.config.clone())
        };
        let port = proxy_port.unwrap_or(cfg.proxy_port);
        let alive = engine_alive(&inner);

        let probe = if tun_active {
            engine::probe_tun_connectivity()
        } else {
            engine::probe_connectivity(port)
        };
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
                if connected {
                    ""
                } else {
                    "Uygulama bağlı değil. "
                },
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

#[allow(dead_code)]
#[tauri::command]
async fn toggle_lan_sharing(
    state: State<'_, AppState>,
    enabled: bool,
    proxy_port: u16,
    pac_port: u16,
) -> Result<LanToggleResponse, String> {
    // Serialize rapid LAN toggles; PAC start/stop and engine restart must not overlap.
    let _lan = state.lan_lock.lock().await;

    if proxy_port == pac_port {
        return Err("Proxy portu ile PAC portu aynı olamaz.".to_string());
    }
    if proxy_port < 1024 || pac_port < 1024 {
        return Err("LAN portları 1024 veya üzeri olmalı.".to_string());
    }

    let local_ip = engine::detect_lan_ip();

    if let Ok(mut pac) = state.pac.lock() {
        if let Some(handle) = pac.take() {
            handle.stop();
        }
    }
    state.pac_running.store(false, Ordering::SeqCst);

    // Bind the PAC HTTP listener before mutating firewall rules or persisted config
    // so a busy port leaves zero partial firewall/config state behind.
    if enabled {
        let handle = pac_server::start(local_ip.clone(), proxy_port, pac_port, enabled).await?;
        if let Ok(mut pac) = state.pac.lock() {
            *pac = Some(handle);
        }
        state.pac_running.store(true, Ordering::SeqCst);
    }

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
        let (child, was_tun) = {
            let mut rt = lock(&inner);
            let was_tun = rt.tun_active;
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.tun_active = false;
            set_tun_active_flag(false);
            (rt.child.take(), was_tun)
        };
        if let Some(child) = child {
            terminate_sidecar(child, was_tun);
        }
        #[cfg(target_os = "windows")]
        let _ = wfp_killswitch::disable_fdpi_quic_block();
        let _ = wintun::cleanup_tun_residue();
        let _ = eduroam::restore_from_backup();
        let killed = engine::hunt_zombie_processes();
        let report = proxy_sentinel::restore_system_proxy(true)?;
        let _ = engine::flush_dns_cache();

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

        let (connected, tun_active, cfg) = {
            let rt = lock(&inner);
            (rt.connected, rt.tun_active, rt.config.clone())
        };

        // Split network failures instead of blaming DNS for every outage:
        // ICMP, direct DNS, and HTTPS-TCP are separate observations.
        let ping_ok = engine::icmp_ping("1.1.1.1", 1500);
        items.push(diag(
            "net_icmp",
            "Ağ · ping 1.1.1.1",
            ping_ok,
            if ping_ok { "ICMP yanıtı alındı." } else { "ICMP yanıtı yok (WFP/route olabilir)." },
        ));
        let dns_ok = engine::dns_probe("1.1.1.1", 1800);
        items.push(diag(
            "net_dns",
            "DNS · 1.1.1.1:53",
            dns_ok,
            if dns_ok { "DNS yanıtı alındı." } else { "DNS yanıtı yok (DNS filtresi veya route)." },
        ));
        let curl_ok = {
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                engine::system32_binary("curl.exe")
                    .ok()
                    .and_then(|curl| {
                        std::process::Command::new(curl)
                            .args(["-4", "-sS", "--max-time", "5", "https://1.1.1.1/cdn-cgi/trace"])
                            .stdin(std::process::Stdio::null())
                            .creation_flags(0x0800_0000)
                            .output()
                            .ok()
                    })
                    .map(|output| {
                        output.status.success()
                            && String::from_utf8_lossy(&output.stdout).contains("ip=")
                    })
                    .unwrap_or(false)
            }
            #[cfg(not(target_os = "windows"))]
            {
                std::process::Command::new("curl")
                    .args(["-4", "-sS", "--max-time", "5", "https://1.1.1.1/cdn-cgi/trace"])
                    .stdin(std::process::Stdio::null())
                    .output()
                    .map(|output| {
                        output.status.success()
                            && String::from_utf8_lossy(&output.stdout).contains("ip=")
                    })
                    .unwrap_or(false)
            }
        };
        items.push(diag(
            "net_https",
            "TCP/HTTPS · 1.1.1.1:443",
            curl_ok,
            if curl_ok { "HTTPS yanıtı alındı." } else { "HTTPS yanıtı yok (TCP/WFP/route)." },
        ));
        items.push(match wintun::verify_wintun_dll() {
            Ok(path) => diag("wintun", "Wintun DLL (SHA-256)", true, path.display().to_string()),
            Err(msg) => {
                let is_tamper = msg.contains("GÜVENLİK HATASI") || msg.contains("SHA-256");
                diag(
                    "wintun",
                    if is_tamper {
                        "Wintun DLL (SHA-256)"
                    } else {
                        "Wintun / Proxy Modu"
                    },
                    !is_tamper,
                    msg,
                )
            }
        });

        match proxy_sentinel::system_proxy_state() {
            Ok(state) => {
                let points = state.points_to_ld_fdpi_port == Some(cfg.proxy_port);
                let passed = if tun_active {
                    state.points_to_ld_fdpi_port != Some(cfg.proxy_port) || state.proxy_enable == 0
                } else if connected {
                    state.proxy_enable == 1 && points
                } else {
                    state.points_to_ld_fdpi_port != Some(cfg.proxy_port) || state.proxy_enable == 0
                };
                items.push(diag(
                    "system_proxy",
                    "Windows sistem proxy (HKCU)",
                    passed,
                    if tun_active {
                        "Wintun TUN aktif (sistem proxy gerekmez).".to_string()
                    } else {
                        format!(
                            "ProxyEnable={} ProxyServer={:?} PAC={}",
                            state.proxy_enable,
                            state.proxy_server,
                            if points { "bizde" } else { "değil" }
                        )
                    },
                ));
            }
            Err(e) => items.push(diag("system_proxy", "Windows sistem proxy", false, e)),
        }

        items.push(diag(
            "winhttp",
            "WinHTTP (Oyun Modu)",
            if tun_active {
                true
            } else if app_cfg.connection_mode == "game" {
                winhttp::is_direct() == Some(false)
            } else {
                true
            },
            if tun_active {
                "Wintun TUN aktif (doğrudan L3/L4 tüneli)".to_string()
            } else {
                winhttp::describe()
            },
        ));

        let backup_exists = proxy_sentinel::sentinel_file_path().exists();
        items.push(diag(
            "sentinel",
            "Çökme kurtarma yedeği",
            backup_exists,
            proxy_sentinel::sentinel_file_path().display().to_string(),
        ));

        if connected {
            let probe = if tun_active {
                engine::probe_tun_connectivity()
            } else {
                engine::probe_connectivity(cfg.proxy_port)
            };
            items.push(diag(
                "proxy_tls",
                if tun_active {
                    "Wintun TUN üzerinden HTTPS"
                } else {
                    "Proxy üzerinden TLS"
                },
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
            items.push(diag("pac", "LAN PAC sunucusu", false, "Kapalı."));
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

#[cfg(target_os = "windows")]
fn init_app_user_model_id() {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new("com.ldfdpi.desktop")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}

const WINDOW_LOGICAL_WIDTH: f64 = 400.0;
const WINDOW_LOGICAL_HEIGHT: f64 = 740.0;

fn enforce_fixed_window_size(w: &tauri::WebviewWindow) {
    let _ = w.set_resizable(false);
    let _ = w.set_maximizable(false);
    let _ = w.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
        WINDOW_LOGICAL_WIDTH,
        WINDOW_LOGICAL_HEIGHT,
    )));
}

fn ensure_window_visible(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if let Some(icon) = app.default_window_icon() {
            let _ = w.set_icon((*icon).clone());
        }
        enforce_fixed_window_size(&w);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Per-session Win32 named mutex used by `--cleanup-stale` (RunOnce) to verify
/// whether a live LD FDPI instance owns the session before touching proxy/TUN state.
static ACTIVE_INSTANCE_LOCK: AtomicUsize = AtomicUsize::new(0);

#[cfg(target_os = "windows")]
fn acquire_active_instance_mutex() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    if ACTIVE_INSTANCE_LOCK.load(Ordering::SeqCst) != 0 {
        return;
    }
    let name: Vec<u16> = "Local\\LD_FDPI_ActiveInstance\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if !handle.is_null() {
            ACTIVE_INSTANCE_LOCK.store(handle as usize, Ordering::SeqCst);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn acquire_active_instance_mutex() {}

#[cfg(target_os = "windows")]
fn release_active_instance_mutex() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    let raw = ACTIVE_INSTANCE_LOCK.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = CloseHandle(raw as HANDLE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn release_active_instance_mutex() {}

#[cfg(target_os = "windows")]
fn is_active_instance_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::OpenMutexW;
    let name: Vec<u16> = "Local\\LD_FDPI_ActiveInstance\0".encode_utf16().collect();
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if !handle.is_null() {
            let _ = CloseHandle(handle);
            return true;
        }
        GetLastError() == ERROR_ACCESS_DENIED
    }
}

#[cfg(not(target_os = "windows"))]
fn is_active_instance_running() -> bool {
    false
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    init_app_user_model_id();
    install_panic_hook();

    let built = tauri::Builder::default()
        // Register single-instance FIRST so a second click returns to the tray
        // window immediately without touching the active sidecar or system proxy.
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            let silent = args.iter().any(|a| a == "--minimized" || a == "--autostart");
            if !silent {
                ensure_window_visible(app);
            }
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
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
            WindowEvent::Destroyed => {
                shutdown_all(window.app_handle());
            }
            _ => {}
        })
        .setup(move |app| {
            acquire_active_instance_mutex();
            let _ = engine::bind_process_job_kill_on_close();
            #[cfg(target_os = "windows")]
            {
                install_shutdown_handler();
                start_windows_shutdown_listener();
            }

            // Immediately after single-instance verification, kill any orphaned
            // sidecar and clear stale loopback proxy entries in milliseconds so
            // traffic recovers right away after a power loss or sudden reset.
            engine::hunt_zombie_processes();
            let (clean_boot, recovered) = proxy_sentinel::run_startup_sentinel_check();
            let _ = wintun::cleanup_tun_residue();

            let mut app_config = AppConfig::load();
            app_config.normalize();
            let _ = proxy_sentinel::clear_dead_loopback(18080);
            if app_config.proxy_port != 18080 {
                let _ = proxy_sentinel::clear_dead_loopback(app_config.proxy_port);
            }

            engine::rotate_logs();
            #[cfg(target_os = "windows")]
            {
                let _ = wfp_killswitch::disable_fdpi_quic_block();
                let _ = wfp_killswitch::disable_killswitch();
            }
            // A crash may have left the Wi-Fi MTU clamped.
            let _ = eduroam::restore_from_backup();

            supervisor::init(supervisor::NetMode::Disconnected);

            // SECURITY: never restore a LAN (0.0.0.0) listener at boot. LAN sharing must be
            // explicitly enabled for this session via the PAC/firewall toggle.
            app_config.lan_sharing = false;
            let _ = app_config.save();

            let _ = engine::resolve_sidecar();

            let start_en = app_config.language.eq_ignore_ascii_case("en");
            UI_LANG_EN.store(start_en, Ordering::SeqCst);

            let cfg_for_setup = app_config.clone();
            let state = AppState::new(clean_boot, recovered, app_config, false, None);
            let supervisor_inner = state.inner.clone();
            let supervisor_config = state.app_config.clone();
            let supervisor_pac = state.pac_running.clone();
            app.manage(state);

            // Sync Task Scheduler entry asynchronously so schtasks never stalls startup.
            let autostart_app = app.handle().clone();
            std::thread::spawn(move || {
                if let Some(state) = autostart_app.try_state::<AppState>() {
                    let _ = sync_autostart(&state);
                }
            });

            let (show_lbl, connect_lbl, disconnect_lbl, restore_lbl, quit_lbl) =
                tray_menu_labels(start_en);
            let show_i = MenuItem::with_id(app, "show", show_lbl, true, None::<&str>)?;
            let connect_i = MenuItem::with_id(app, "connect", connect_lbl, true, None::<&str>)?;
            let disconnect_i =
                MenuItem::with_id(app, "disconnect", disconnect_lbl, true, None::<&str>)?;
            let restore_i = MenuItem::with_id(app, "restore", restore_lbl, true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", quit_lbl, true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&show_i, &connect_i, &disconnect_i, &restore_i, &quit_i],
            )?;
            if let Some(st) = app.try_state::<AppState>() {
                if let Ok(mut guard) = st.tray_items.lock() {
                    *guard = Some(TrayMenuItems {
                        show: show_i.clone(),
                        connect: connect_i.clone(),
                        disconnect: disconnect_i.clone(),
                        restore: restore_i.clone(),
                        quit: quit_i.clone(),
                    });
                }
            }

            let initial_tooltip = if start_en {
                "LD FDPI — Local Proxy & DPI Bypass"
            } else {
                "LD FDPI — Yerel Proxy & DPI Bypass"
            };
            let mut tray = TrayIconBuilder::with_id("main-tray")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .tooltip(initial_tooltip)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        ensure_window_visible(app);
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
                        if let Some(state) = app.try_state::<AppState>() {
                            let inner = state.inner.clone();
                            std::thread::spawn(move || {
                                let (child, was_tun) = {
                                    let mut rt = lock(&inner);
                                    let was_tun = rt.tun_active;
                                    rt.generation = rt.generation.wrapping_add(1);
                                    rt.connected = false;
                                    rt.desired_connected = false;
                                    rt.tun_active = false;
                                    set_tun_active_flag(false);
                                    (rt.child.take(), was_tun)
                                };
                                if let Some(child) = child {
                                    terminate_sidecar(child, was_tun);
                                }
                                let _ = engine::hunt_zombie_processes();
                                #[cfg(target_os = "windows")]
                                let _ = wfp_killswitch::disable_fdpi_quic_block();
                                let _ = wintun::cleanup_tun_residue();
                                let _ = eduroam::restore_from_backup();
                                let _ = proxy_sentinel::restore_system_proxy(true);
                                let _ = engine::flush_dns_cache();
                            });
                        }
                    }
                    "quit" => {
                        shutdown_all(app);
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| match event {
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                    | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } => {
                        ensure_window_visible(tray.app_handle());
                    }
                    _ => {}
                });

            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon((*icon).clone());
            }
            tray.build(app)?;

            if let Some(w) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = w.set_icon((*icon).clone());
                }
                let title = if start_en {
                    "LD FDPI - Local Proxy & DPI Bypass"
                } else {
                    "LD FDPI - Yerel Proxy & DPI Bypass"
                };
                let _ = w.set_title(title);
                enforce_fixed_window_size(&w);
            }

            let silent = std::env::args().any(|a| a == "--minimized" || a == "--autostart");
            if !silent {
                ensure_window_visible(app.handle());
            }

            if test_cli_enabled() && std::env::args().any(|a| a == "--auto-dpi-cycle") {
                if let Some(state) = app.try_state::<AppState>() {
                    let inner = state.inner.clone();
                    let app_config = state.app_config.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_secs(5));
                        let mut rt = lock(&inner);
                        rt.desired_connected = true;
                        drop(rt);
                        let cfg = lock(&app_config).engine_config();
                        let started = do_start(inner.clone(), app_config, cfg, false);
                        std::thread::sleep(Duration::from_secs(6));
                        let stopped = do_stop(inner);
                        let text = format!(
                            "START={}\nSTOP={}\n",
                            match started {
                                Ok(response) => format!("OK {}", response.message),
                                Err(error) => format!("ERR {error}"),
                            },
                            match stopped {
                                Ok(response) => format!("OK {}", response.message),
                                Err(error) => format!("ERR {error}"),
                            }
                        );
                        let dir = engine::app_data_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(dir.join("auto-dpi-cycle-result.txt"), text);
                    });
                }
            }

            if test_cli_enabled() && std::env::args().any(|a| a == "--auto-start-dpi") {
                if let Some(state) = app.try_state::<AppState>() {
                    let inner = state.inner.clone();
                    let app_config = state.app_config.clone();
                    std::thread::spawn(move || {
                        // Let the webview finish its initial state sync first.
                        std::thread::sleep(Duration::from_secs(5));
                        let mut rt = lock(&inner);
                        rt.desired_connected = true;
                        drop(rt);
                        let cfg = lock(&app_config).engine_config();
                        let result = do_start(inner, app_config, cfg, false);
                        let text = match &result {
                            Ok(response) => format!("OK\n{}\n", response.message),
                            Err(error) => format!("ERR\n{error}\n"),
                        };
                        let dir = engine::app_data_dir();
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(dir.join("auto-dpi-result.txt"), text);
                    });
                }
            }

            // Wait for the network link at boot before probing 3 profiles, then
            // connect cleanly and retry briefly if startup landed degraded.
            if cfg_for_setup.auto_connect {
                let inner = supervisor_inner.clone();
                let app_config = supervisor_config.clone();
                let cfg = cfg_for_setup.engine_config();
                std::thread::spawn(move || {
                    {
                        let mut rt = lock(&inner);
                        rt.desired_connected = true;
                    }
                    for _ in 0..22 {
                        if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&inner).desired_connected {
                            return;
                        }
                        if engine::physical_network_up() {
                            break;
                        }
                        std::thread::sleep(Duration::from_secs(2));
                    }
                    if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&inner).desired_connected {
                        return;
                    }
                    if !engine::physical_network_up() {
                        return;
                    }

                    // LAN is deliberately off at boot; loopback only.
                    let initial = do_start(inner.clone(), app_config.clone(), cfg.clone(), false);
                    let needs_upgrade = initial.is_err() || lock(&inner).degraded;
                    if needs_upgrade {
                        for _ in 0..5 {
                            std::thread::sleep(Duration::from_secs(5));
                            if SHUTTING_DOWN.load(Ordering::SeqCst) {
                                break;
                            }
                            let (desired, connecting, connected, degraded) = {
                                let rt = lock(&inner);
                                (rt.desired_connected, rt.connecting, rt.connected, rt.degraded)
                            };
                            if !desired || (connected && !degraded) {
                                break;
                            }
                            if connecting || !engine::physical_network_up() {
                                continue;
                            }
                            engine::invalidate_doh_cache();
                            let attempt = if connected {
                                match do_restart(inner.clone(), app_config.clone(), cfg.clone(), false)
                                {
                                    Ok(_) => Ok(()),
                                    Err(_) => {
                                        do_start(inner.clone(), app_config.clone(), cfg.clone(), false)
                                            .map(|_| ())
                                    }
                                }
                            } else {
                                do_start(inner.clone(), app_config.clone(), cfg.clone(), false)
                                    .map(|_| ())
                            };
                            if attempt.is_ok() && !lock(&inner).degraded {
                                break;
                            }
                        }
                    }
                });
            }

            start_supervisor(
                app.handle().clone(),
                supervisor_inner,
                supervisor_config,
                supervisor_pac,
            );

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            get_status,
            set_ui_lang,
            save_config,
            start_connection,
            stop_connection,
            soft_restart_engine,
            verify_connectivity,
            benchmark_doh_resolvers,
            emergency_sentinel_restore,
            run_diagnostics,
            open_download_page,
            open_issue_url,
            open_data_folder,
            prepare_for_update,
            rearm_after_update_abort,
            restart_app,
            connect_without_login,
            auto_select_bypass,
            cleanup_wfp_residue,
            full_network_repair,
            toggle_uwp_loopback,
            build_privacy_issue_report,
            diagnostics_report
        ])
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(error) => {
            eprintln!("[LD FDPI] Uygulama başlatılamadı: {error}");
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
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_killswitch();
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_fdpi_quic_block();
    let _ = wintun::cleanup_tun_residue();
    let killed = engine::hunt_zombie_processes();
    let _ = eduroam::restore_from_backup();
    let _ = uwp::revert_scoped_exemptions();
    let res = proxy_sentinel::restore_system_proxy(true);
    let _ = proxy_sentinel::clear_dead_loopback(18080);
    proxy_sentinel::disarm_stale_cleanup();
    let _ = engine::flush_dns_cache();
    match res {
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

/// `ld-fdpi.exe --cleanup-stale`: triggered by Windows `RunOnce` on logon if a
/// previous session died before restoring network state. If LD FDPI is already
/// running (for example via autostart), it exits cleanly without touching state.
pub fn cleanup_stale() -> i32 {
    if is_active_instance_running() {
        return 0;
    }
    let _ = engine::hunt_zombie_processes();
    #[cfg(target_os = "windows")]
    {
        let _ = wfp_killswitch::disable_fdpi_quic_block();
        let _ = wfp_killswitch::disable_killswitch();
    }
    let _ = wintun::cleanup_tun_residue();
    let _ = eduroam::restore_from_backup();
    let cfg = AppConfig::load();
    let res = proxy_sentinel::restore_system_proxy(true);
    let _ = proxy_sentinel::clear_dead_loopback(18080);
    if cfg.proxy_port != 18080 {
        let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
    }
    proxy_sentinel::disarm_stale_cleanup();
    let _ = engine::flush_dns_cache();
    if res.is_ok() { 0 } else { 1 }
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
            terminate_child(child);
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
    CHILD_PID.store(child.id(), Ordering::SeqCst);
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

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn active_instance_mutex_acquire_and_release_roundtrip() {
        release_active_instance_mutex();
        acquire_active_instance_mutex();
        #[cfg(target_os = "windows")]
        assert!(is_active_instance_running());
        release_active_instance_mutex();
        // Calling release a second time must be a safe no-op.
        release_active_instance_mutex();
        assert_eq!(ACTIVE_INSTANCE_LOCK.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn supervisor_mode_guard_rolls_back_on_drop_and_commits_cleanly() {
        supervisor::force_disconnected();
        {
            let Ok(_guard) = supervisor::begin(supervisor::NetMode::DpiActive, true) else {
                panic!("begin should succeed from Disconnected");
            };
            assert_eq!(supervisor::current(), supervisor::NetMode::Transitioning);
            // Concurrent transition while in-flight must be rejected cleanly.
            assert!(supervisor::begin(supervisor::NetMode::DpiActive, true).is_err());
        }
        // Uncommitted guard drops back to Disconnected so retries never deadlock.
        assert_eq!(supervisor::current(), supervisor::NetMode::Disconnected);

        let Ok(guard) = supervisor::begin(supervisor::NetMode::DpiActive, true) else {
            panic!("retry after rollback must succeed");
        };
        guard.commit();
        assert_eq!(supervisor::current(), supervisor::NetMode::DpiActive);
        supervisor::force_disconnected();
        assert_eq!(supervisor::current(), supervisor::NetMode::Disconnected);
    }
}
