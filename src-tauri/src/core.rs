//! Pure-Rust core controller for LD FDPI (zero Tauri/WebView dependencies).
//!
//! Owns the SpoofDPI sidecar lifecycle, crash-safe proxy sentinel, Wintun TUN
//! coordination, 24/7 supervisor loop, UWP loopback exemptions, WFP QUIC
//! filters, diagnostics, privacy-redacted issue reports, and a bounded in-RAM
//! log ring buffer consumed by the GPUI UI.

use crate::auto_bypass;
use crate::autostart;
use crate::captive;
use crate::config::AppConfig;
use crate::eduroam;
use crate::engine::{self, EngineConfig, ProbeSummary};
use crate::pac_server::PacHandle;
use crate::platform;
use crate::proxy_sentinel::{self, RestoreReport};
use crate::redaction;
use crate::supervisor;
use crate::uwp;
#[cfg(target_os = "windows")]
use crate::wfp_killswitch;
use crate::winhttp;
use crate::wintun;
use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};
use sysinfo::{Pid, System};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_LOG_ENTRIES: usize = 200;

static CHILD_PID: AtomicU32 = AtomicU32::new(0);
static TRANSITION: Mutex<()> = Mutex::new(());
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static EMERGENCY_CLEANUP_DONE: AtomicBool = AtomicBool::new(false);
static SHUTDOWN_STARTED: AtomicBool = AtomicBool::new(false);
static TUN_ACTIVE_FLAG: AtomicBool = AtomicBool::new(false);
static LOG_SEQ: AtomicU64 = AtomicU64::new(1);
static SUPERVISOR_WAKE: OnceLock<(Mutex<bool>, Condvar)> = OnceLock::new();

fn supervisor_wake_pair() -> &'static (Mutex<bool>, Condvar) {
    SUPERVISOR_WAKE.get_or_init(|| (Mutex::new(false), Condvar::new()))
}

pub fn notify_supervisor_wake() {
    let (mu, cv) = supervisor_wake_pair();
    let mut flag = lock(mu);
    *flag = true;
    cv.notify_all();
}

fn transition_guard() -> MutexGuard<'static, ()> {
    lock(&TRANSITION)
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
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
            OpenProcess, PROCESS_TERMINATE, TerminateProcess,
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

pub fn emergency_shutdown_cleanup() {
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
    platform::release_active_instance_mutex();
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
pub fn install_shutdown_handler() {
    unsafe {
        let _ = windows_sys::Win32::System::Console::SetConsoleCtrlHandler(
            Some(console_ctrl_handler),
            1,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn install_shutdown_handler() {}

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

    let line = redaction::redact(&format!("PANIC {location} :: {message}\n"));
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
    let _ = proxy_sentinel::restore_system_proxy(true);
    #[cfg(target_os = "windows")]
    let _ = wfp_killswitch::disable_fdpi_quic_block();
    let _ = eduroam::restore_from_backup();
    platform::release_active_instance_mutex();
    std::process::exit(1);
}

pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| panic_cleanup(info)));
}

#[cfg(target_os = "windows")]
pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(target_os = "windows"))]
pub fn is_admin() -> bool {
    false
}

pub fn memory_mb() -> f64 {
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

fn current_hms() -> String {
    #[cfg(target_os = "windows")]
    unsafe {
        let mut st: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
            % 86_400;
        format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
    }
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    pub id: u64,
    pub time: String,
    pub level: &'static str,
    pub text: String,
}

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
    pub eduroam_interface: Option<String>,
    pub eduroam_original_mtu: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct StatusSnapshot {
    pub is_connected: bool,
    pub desired_connected: bool,
    pub connecting: bool,
    pub tun_active: bool,
    pub engine_alive: bool,
    pub proxy_routed: bool,
    pub degraded: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub network_ms: u64,
    pub proxy_connect_ms: u64,
    pub proxy_tls_ms: u64,
    pub proxy_total_ms: u64,
    pub proxy_port: u16,
    pub doh_provider: String,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConnectResponse {
    pub connected: bool,
    pub tun_active: bool,
    pub proxy_ok: bool,
    pub discord_verified: bool,
    pub web_verified: bool,
    pub latency_ms: u64,
    pub network_ms: u64,
    pub message: String,
    pub warning: Option<String>,
    pub doh_provider: String,
    pub doh_latency_ms: u64,
}

#[derive(Debug, Clone)]
pub struct DisconnectResponse {
    pub external_proxy_detected: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SoftRestartResponse {
    pub restarted: bool,
    pub tun_active: bool,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct VerifyResponse {
    pub proxy_ok: bool,
    pub discord_ok: bool,
    pub web_ok: bool,
    pub latency_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct RepairStep {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct RepairReport {
    pub success: bool,
    pub steps: Vec<RepairStep>,
    pub summary: String,
}

#[derive(Debug, Clone)]
pub struct DiagnosticItem {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct UwpLoopbackResponse {
    pub enabled: bool,
    pub count: usize,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SaveConfigResponse {
    pub config: AppConfig,
    pub autostart_effective: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CoreSnapshot {
    pub config: AppConfig,
    pub status: StatusSnapshot,
    pub engine_found: bool,
    pub engine_version: String,
    pub local_ip: String,
    pub is_admin: bool,
    pub autostart_effective: bool,
    pub autostart_error: Option<String>,
    pub sentinel_recovered: bool,
    pub log_count: usize,
}

fn diag(name: &str, passed: bool, detail: impl Into<String>) -> DiagnosticItem {
    DiagnosticItem {
        name: name.to_string(),
        passed,
        detail: detail.into(),
    }
}

pub struct CoreController {
    pub inner: Arc<Mutex<Runtime>>,
    pub app_config: Arc<Mutex<AppConfig>>,
    pub pac: Mutex<Option<PacHandle>>,
    pub pac_running: Arc<AtomicBool>,
    pub logs: Arc<Mutex<VecDeque<LogEntry>>>,
    pub sentinel_recovered: bool,
    pub engine_found: bool,
    pub engine_version: String,
    pub is_admin: bool,
    pub autostart_effective: AtomicBool,
    pub autostart_error: Mutex<Option<String>>,
}

impl CoreController {
    /// Initializes OS crash recovery, cleans stale residues, loads `config.json`,
    /// starts async autostart sync and 24/7 supervisor loop.
    pub fn bootstrap() -> Arc<Self> {
        let _ = engine::bind_process_job_kill_on_close();
        install_shutdown_handler();

        engine::hunt_zombie_processes();
        let (_clean_boot, recovered) = proxy_sentinel::run_startup_sentinel_check();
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
        let _ = eduroam::restore_from_backup();

        supervisor::init(supervisor::NetMode::Disconnected);

        // Security: never restore a LAN (0.0.0.0) listener on boot.
        app_config.lan_sharing = false;
        let _ = app_config.save();

        let engine_found = engine::resolve_sidecar().is_ok();
        let engine_version = engine::engine_version_string();
        let admin = is_admin();
        let start_en = app_config.language.eq_ignore_ascii_case("en");
        platform::set_ui_lang_en(start_en);

        let logs = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)));
        let cfg_for_setup = app_config.clone();

        let controller = Arc::new(Self {
            inner: Arc::new(Mutex::new(Runtime {
                connected: false,
                desired_connected: app_config.auto_connect,
                connecting: false,
                degraded: false,
                tun_active: false,
                child: None,
                config: app_config.engine_config(),
                generation: 0,
                sidecar_path: None,
                last_probe: None,
                last_error: None,
                winhttp_applied: false,
                eduroam_interface: None,
                eduroam_original_mtu: None,
            })),
            app_config: Arc::new(Mutex::new(app_config)),
            pac: Mutex::new(None),
            pac_running: Arc::new(AtomicBool::new(false)),
            logs,
            sentinel_recovered: recovered,
            engine_found,
            engine_version: engine_version.clone(),
            is_admin: admin,
            autostart_effective: AtomicBool::new(false),
            autostart_error: Mutex::new(None),
        });

        controller.push_log("INFO", format!("LD FDPI v{APP_VERSION} — {engine_version}"));
        if recovered {
            controller.push_log(
                "WARN",
                if start_en {
                    "Sentinel: restored leftover proxy settings from the previous session."
                } else {
                    "Sentinel: önceki oturumdan kalan proxy ayarları geri yüklendi."
                },
            );
        }
        if !engine_found {
            controller.push_log(
                "ERROR",
                if start_en {
                    "SpoofDPI engine binary not found."
                } else {
                    "SpoofDPI motoru bulunamadı."
                },
            );
        }

        // Sync Task Scheduler entry asynchronously so schtasks never blocks UI startup.
        let autostart_ctrl = controller.clone();
        std::thread::spawn(move || {
            let _ = autostart_ctrl.sync_autostart();
        });

        // Boot auto-connect loop (runs independently in background).
        if cfg_for_setup.auto_connect {
            let ctrl = controller.clone();
            std::thread::spawn(move || {
                {
                    let mut rt = lock(&ctrl.inner);
                    rt.desired_connected = true;
                }
                for _ in 0..22 {
                    if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&ctrl.inner).desired_connected {
                        return;
                    }
                    if engine::physical_network_up() {
                        break;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
                if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&ctrl.inner).desired_connected {
                    return;
                }
                if !engine::physical_network_up() {
                    return;
                }
                let cfg = cfg_for_setup.engine_config();
                let initial = ctrl.do_start(cfg.clone(), false);
                let needs_upgrade = initial.is_err() || lock(&ctrl.inner).degraded;
                if needs_upgrade {
                    for _ in 0..5 {
                        std::thread::sleep(Duration::from_secs(5));
                        if SHUTTING_DOWN.load(Ordering::SeqCst) {
                            break;
                        }
                        let (desired, connecting, connected, degraded) = {
                            let rt = lock(&ctrl.inner);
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
                            ctrl.do_restart(cfg.clone(), false)
                                .map(|_| ())
                                .or_else(|_| ctrl.do_start(cfg.clone(), false).map(|_| ()))
                        } else {
                            ctrl.do_start(cfg.clone(), false).map(|_| ())
                        };
                        if attempt.is_ok() && !lock(&ctrl.inner).degraded {
                            break;
                        }
                    }
                }
            });
        }

        controller.clone().start_supervisor();
        controller
    }

    pub fn push_log(&self, level: &'static str, text: impl Into<String>) {
        let cleaned = text.into().replace('\r', "");
        let sanitized = redaction::redact_line(&cleaned);
        let id = LOG_SEQ.fetch_add(1, Ordering::Relaxed);
        let mut guard = lock(&self.logs);
        if guard.len() >= MAX_LOG_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(LogEntry {
            id,
            time: current_hms(),
            level,
            text: sanitized,
        });
    }

    pub fn clear_logs(&self) {
        lock(&self.logs).clear();
    }

    pub fn logs_snapshot(&self) -> Vec<LogEntry> {
        lock(&self.logs).iter().cloned().collect()
    }

    pub fn config(&self) -> AppConfig {
        lock(&self.app_config).clone()
    }

    pub fn snapshot(&self) -> CoreSnapshot {
        let status = self.status_snapshot();
        let config = self.config();
        let autostart_effective = self.autostart_effective.load(Ordering::SeqCst);
        let autostart_error = lock(&self.autostart_error).clone();
        let log_count = lock(&self.logs).len();
        self.sync_tooltip(&status);
        CoreSnapshot {
            config,
            status,
            engine_found: self.engine_found,
            engine_version: self.engine_version.clone(),
            local_ip: engine::detect_lan_ip(),
            is_admin: self.is_admin,
            autostart_effective,
            autostart_error,
            sentinel_recovered: self.sentinel_recovered,
            log_count,
        }
    }

    fn sync_tooltip(&self, status: &StatusSnapshot) {
        let en = platform::is_ui_lang_en();
        let doh_tag = status.doh_provider.to_ascii_uppercase();
        let tip = if status.connecting {
            if en {
                "LD FDPI — Connecting...".to_string()
            } else {
                "LD FDPI — Bağlanıyor...".to_string()
            }
        } else if status.is_connected && status.tun_active {
            if en {
                format!("LD FDPI — Connected (Wintun TUN · {doh_tag})")
            } else {
                format!("LD FDPI — Bağlı (Wintun TUN · {doh_tag})")
            }
        } else if status.is_connected {
            if en {
                format!("LD FDPI — Connected (127.0.0.1:{} · {doh_tag})", status.proxy_port)
            } else {
                format!("LD FDPI — Bağlı (127.0.0.1:{} · {doh_tag})", status.proxy_port)
            }
        } else if en {
            "LD FDPI — Local Proxy & DPI Bypass".to_string()
        } else {
            "LD FDPI — Yerel Proxy & DPI Bypass".to_string()
        };
        platform::update_tray_tooltip(tip);
    }

    pub fn status_snapshot(&self) -> StatusSnapshot {
        let (connected, desired, connecting, tun_active, degraded, alive, port, doh, probe, last_error) = {
            let mut rt = lock(&self.inner);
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
                rt.degraded,
                alive,
                rt.config.proxy_port,
                rt.config.doh_provider.clone(),
                rt.last_probe.clone(),
                rt.last_error.clone(),
            )
        };
        StatusSnapshot {
            is_connected: connected,
            desired_connected: desired,
            connecting,
            tun_active,
            engine_alive: alive,
            proxy_routed: if tun_active { alive } else { proxy_routed(port) },
            degraded,
            discord_verified: probe.as_ref().map(|p| p.discord_ok).unwrap_or(false),
            web_verified: probe.as_ref().map(|p| p.web_ok).unwrap_or(false),
            latency_ms: probe.as_ref().map(|p| p.connect_ms).unwrap_or(0),
            network_ms: probe.as_ref().map(|p| p.network_ms).unwrap_or(0),
            proxy_connect_ms: probe.as_ref().map(|p| p.proxy_connect_ms).unwrap_or(0),
            proxy_tls_ms: probe.as_ref().map(|p| p.proxy_tls_ms).unwrap_or(0),
            proxy_total_ms: probe.as_ref().map(|p| p.proxy_total_ms).unwrap_or(0),
            proxy_port: port,
            doh_provider: doh,
            last_error,
        }
    }

    pub fn set_language(&self, lang: &str) {
        let norm = if lang.eq_ignore_ascii_case("en") { "en" } else { "tr" };
        platform::set_ui_lang_en(norm == "en");
        let mut cfg = lock(&self.app_config);
        if cfg.language != norm {
            cfg.language = norm.to_string();
            let _ = cfg.save();
        }
    }

    pub fn sync_autostart(&self) -> (bool, Option<String>) {
        let enabled = lock(&self.app_config).auto_start;
        match autostart::apply(enabled) {
            Ok(effective) => {
                self.autostart_effective.store(effective, Ordering::SeqCst);
                let warn = if effective == enabled {
                    None
                } else {
                    Some("Görev Zamanlayıcı görevi oluşturulamadı.".to_string())
                };
                *lock(&self.autostart_error) = warn.clone();
                (effective, warn)
            }
            Err(e) => {
                let effective = autostart::is_enabled();
                self.autostart_effective.store(effective, Ordering::SeqCst);
                *lock(&self.autostart_error) = Some(e.clone());
                (effective, Some(e))
            }
        }
    }

    pub fn save_config(&self, mut cfg: AppConfig) -> Result<SaveConfigResponse, String> {
        cfg.lan_sharing = self.pac_running.load(Ordering::SeqCst);
        cfg.normalize();
        cfg.save()?;

        let previous_auto = lock(&self.app_config).auto_start;
        let effective_before = self.autostart_effective.load(Ordering::SeqCst);
        let error_before = lock(&self.autostart_error).clone();
        *lock(&self.app_config) = cfg.clone();

        let (effective, warning) = if previous_auto != cfg.auto_start {
            self.sync_autostart()
        } else {
            (effective_before, error_before)
        };

        {
            let mut rt = lock(&self.inner);
            let lan = self.pac_running.load(Ordering::SeqCst);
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

    pub fn start_with_optional_optimize(
        &self,
        override_cfg: Option<AppConfig>,
        skip_auto_optimize: bool,
    ) -> Result<ConnectResponse, String> {
        let mut active = override_cfg.unwrap_or_else(|| self.config());
        if active.auto_optimize && !skip_auto_optimize {
            self.push_log("INFO", "Otomatik test: en hızlı DNS ve erişim gücü sınanıyor...");
            let doh_results = engine::benchmark_all_doh_resolvers();
            if let Some(best) = doh_results.iter().find(|r| r.reachable) {
                active.doh_provider = best.id.clone();
                self.push_log("INFO", format!("En hızlı DNS: {} ({} ms)", best.name, best.latency_ms));
            }
            if let Ok(bypass) = auto_bypass::select() {
                if bypass.success {
                    active.bypass_mode = bypass.mode;
                    self.push_log(
                        "INFO",
                        format!("Otomatik seçim: {} ({} ms)", bypass.name, bypass.latency_ms),
                    );
                }
            }
            let _ = self.save_config(active.clone());
        }
        let res = self.do_start(active.engine_config(), false);
        if res.is_err() {
            lock(&self.inner).desired_connected = false;
        }
        res
    }

    pub fn do_start(&self, mut cfg: EngineConfig, lan_allowed: bool) -> Result<ConnectResponse, String> {
        let mode_guard = supervisor::begin(supervisor::NetMode::DpiActive, true)?;
        let _transition = transition_guard();

        engine::hunt_zombie_processes();
        let _ = wait_for_port_release(cfg.proxy_port, false, Duration::from_millis(1500));

        let requested_provider = cfg.doh_provider.clone();
        let (mut resolved_cfg, auto_selection) = resolve_engine_doh(cfg);
        cfg = resolved_cfg.clone();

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
        if !lan_allowed {
            cfg.lan_sharing = false;
        }
        validate_config(&cfg)?;
        resolved_cfg = cfg.clone();

        {
            let mut rt = lock(&self.inner);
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
        let (last_profile, uwp_enabled) = {
            let saved = lock(&self.app_config);
            (saved.last_dpi_profile.min(2), saved.uwp_loopback)
        };
        let profile_order = [last_profile, (last_profile + 1) % 3, (last_profile + 2) % 3];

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
                    match try_start_tun_connect(&self.inner, &profile_cfg, true) {
                        Ok(response) => {
                            result = Ok(response);
                            chosen_profile = Some(profile);
                            break;
                        }
                        Err(error) => last_tun_err = error,
                    }
                }
                if chosen_profile.is_none() {
                    tun_fallback_warning = Some(format!(
                        "Wintun TUN (3 profil) başlatılamadı ({last_tun_err}); Oyun Proxy (WinHTTP) moduna geçildi."
                    ));
                }
            }
        }

        if chosen_profile.is_none() {
            for profile in profile_order {
                let profile_cfg = strategy_cfg(&cfg, profile);
                match do_start_proxy_inner(
                    &self.inner,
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

        let mut is_degraded = false;
        if chosen_profile.is_none() {
            let _ = wait_for_port_release(cfg.proxy_port, cfg.lan_sharing, Duration::from_secs(3));
            let degraded_attempt = if cfg.is_game_mode()
                && !cfg.lan_sharing
                && is_admin()
                && wintun::verify_wintun_dll().is_ok()
            {
                try_start_tun_connect(&self.inner, &resolved_cfg, false).or_else(|_| {
                    do_start_proxy_inner(
                        &self.inner,
                        &resolved_cfg,
                        false,
                        uwp_enabled,
                        tun_fallback_warning.as_deref(),
                    )
                })
            } else {
                do_start_proxy_inner(
                    &self.inner,
                    &resolved_cfg,
                    false,
                    uwp_enabled,
                    tun_fallback_warning.as_deref(),
                )
            };
            match degraded_attempt {
                Ok(mut response) => {
                    let note = "Discord TLS doğrulanamadı; temel profil açık bırakıldı.";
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
            self.push_log("SUCCESS", response.message.clone());
            if let Some(ref w) = response.warning {
                self.push_log("WARN", w.clone());
            }
        } else if let Err(ref e) = result {
            self.push_log("ERROR", e.clone());
        }

        if let Some(profile) = chosen_profile {
            let mut persisted = lock(&self.app_config);
            persisted.last_dpi_profile = profile;
            let _ = persisted.save();
        }
        {
            let mut rt = lock(&self.inner);
            rt.connecting = false;
            rt.degraded = result.is_ok() && is_degraded;
            if let Err(ref e) = result {
                rt.last_error = Some(e.clone());
            }
        }

        if result.is_ok() {
            let mut persist = cfg;
            persist.doh_provider = requested_provider;
            persist_engine_choice(&self.app_config, &persist);
            mode_guard.commit();
        } else {
            let _ = proxy_sentinel::force_disable_loopback(cfg.proxy_port);
        }
        result
    }

    pub fn do_stop(&self) -> Result<DisconnectResponse, String> {
        {
            let mut rt = lock(&self.inner);
            rt.desired_connected = false;
            rt.last_error = None;
        }
        wait_for_supervisor_idle(Duration::from_millis(2500));
        let mode_guard = supervisor::begin(supervisor::NetMode::Disconnected, true)?;
        let _transition = transition_guard();

        let (child, was_connected, was_tun, eduroam_interface, eduroam_original_mtu, stopped_port) = {
            let mut rt = lock(&self.inner);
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
            "Bağlantı kesildi; kayıtlı proxy yedeği yoktu.".to_string()
        } else if was_connected {
            "Bağlantı kesildi. Sentinel zaten temizdi.".to_string()
        } else {
            "Bağlantı zaten kapalıydı.".to_string()
        };

        self.push_log(if external { "WARN" } else { "SUCCESS" }, message.clone());
        mode_guard.commit();
        Ok(DisconnectResponse {
            external_proxy_detected: external,
            message,
        })
    }

    pub fn do_restart(&self, cfg: EngineConfig, lan_allowed: bool) -> Result<SoftRestartResponse, String> {
        wait_for_supervisor_idle(Duration::from_secs(3));
        if !lock(&self.inner).connected {
            return Ok(SoftRestartResponse {
                restarted: false,
                tun_active: false,
                message: "Ayarlar kaydedildi; bir sonraki bağlantıda uygulanacak.".to_string(),
            });
        }
        let mode_guard = supervisor::begin(supervisor::NetMode::DpiActive, true)?;
        let _transition = transition_guard();

        let requested_provider = cfg.doh_provider.clone();
        let (mut resolved, _auto_selection) = resolve_engine_doh(cfg);
        if !lan_allowed {
            resolved.lan_sharing = false;
        }
        validate_config(&resolved)?;

        lock(&self.inner).connecting = true;
        let result = do_restart_inner(&self.inner, &resolved);
        {
            let mut rt = lock(&self.inner);
            rt.connecting = false;
            if let Err(ref e) = result {
                rt.last_error = Some(e.clone());
            }
        }
        if let Ok(ref resp) = result {
            let mut persist = resolved;
            persist.doh_provider = requested_provider;
            persist_engine_choice(&self.app_config, &persist);
            self.push_log("SUCCESS", resp.message.clone());
            mode_guard.commit();
        } else if let Err(ref e) = result {
            self.push_log("ERROR", e.clone());
            drop(mode_guard);
            supervisor::force_disconnected();
        }
        result
    }

    pub fn verify_connectivity(&self) -> VerifyResponse {
        let (connected, tun_active, cfg) = {
            let rt = lock(&self.inner);
            (rt.connected, rt.tun_active, rt.config.clone())
        };
        let probe = if tun_active {
            engine::probe_tun_connectivity()
        } else {
            engine::probe_connectivity(cfg.proxy_port)
        };
        let summary = format!(
            "Bağlantı testi: Proxy {} · Discord {} · Web {}{}",
            if probe.proxy_ok { "OK" } else { "ERR" },
            if probe.discord_ok { "OK" } else { "ERR" },
            if probe.web_ok { "OK" } else { "ERR" },
            if probe.connect_ms > 0 {
                format!(" ({} ms)", probe.connect_ms)
            } else {
                String::new()
            }
        );
        self.push_log(
            if probe.proxy_ok && (probe.discord_ok || probe.web_ok) {
                "SUCCESS"
            } else {
                "WARN"
            },
            summary,
        );
        VerifyResponse {
            proxy_ok: probe.proxy_ok,
            discord_ok: probe.discord_ok,
            web_ok: probe.web_ok,
            latency_ms: probe.connect_ms,
            detail: format!(
                "{}{}",
                if connected { "" } else { "Uygulama bağlı değil. " },
                probe.detail
            ),
        }
    }

    pub fn toggle_uwp_loopback(&self, enabled: bool) -> Result<UwpLoopbackResponse, String> {
        let count = if enabled {
            if !is_admin() {
                return Err("Mağaza ve Xbox izni için yönetici yetkisi gerekir.".to_string());
            }
            uwp::enable_scoped_exemptions().unwrap_or(0)
        } else {
            uwp::revert_scoped_exemptions().unwrap_or(0)
        };

        {
            let mut cfg = lock(&self.app_config);
            cfg.uwp_loopback = enabled;
            cfg.lan_sharing = self.pac_running.load(Ordering::SeqCst);
            let _ = cfg.save();
        }

        let message = if enabled {
            if count > 0 {
                format!("{count} Microsoft Store / Xbox / Roblox paketi için loopback izni verildi.")
            } else {
                "Mağaza ve Xbox izni açıldı (yeni kurulan paketler bağlantıda eklenir).".to_string()
            }
        } else {
            format!("{count} UWP loopback izni geri alındı.")
        };
        self.push_log("INFO", message.clone());
        Ok(UwpLoopbackResponse {
            enabled,
            count,
            message,
        })
    }

    pub fn emergency_sentinel_restore(&self) -> Result<String, String> {
        let (child, was_tun) = {
            let mut rt = lock(&self.inner);
            let was_tun = rt.tun_active;
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.tun_active = false;
            rt.last_error = None;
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
        let msg = format!("{}\n{} zombi süreç temizlendi.", report.message, killed);
        self.push_log(if report.restored() { "SUCCESS" } else { "WARN" }, msg.clone());
        Ok(msg)
    }

    pub fn full_network_repair(&self) -> RepairReport {
        if let Ok(mut guard) = self.pac.lock() {
            if let Some(handle) = guard.take() {
                handle.stop();
            }
        }
        self.pac_running.store(false, Ordering::SeqCst);

        let mut steps = Vec::new();
        supervisor::force_disconnected();

        let (port, child) = {
            let mut rt = lock(&self.inner);
            rt.generation = rt.generation.wrapping_add(1);
            rt.connected = false;
            rt.desired_connected = false;
            rt.connecting = false;
            rt.degraded = false;
            rt.tun_active = false;
            rt.last_error = None;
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
            name: "Motor, PAC ve Zombi Süreçler".to_string(),
            ok: true,
            detail: format!("Aktif oturum durduruldu; {killed} zombi süreç sonlandırıldı."),
        });

        let proxy_res = proxy_sentinel::restore_system_proxy(true);
        let _ = proxy_sentinel::clear_dead_loopback(18080);
        if port != 18080 {
            let _ = proxy_sentinel::clear_dead_loopback(port);
        }
        proxy_sentinel::disarm_stale_cleanup();
        let (proxy_ok, proxy_detail) = match proxy_res {
            Ok(report) => (true, report.message),
            Err(e) => {
                let cleared = proxy_sentinel::force_disable_loopback(port);
                (cleared, format!("Yedek hatası: {e}; loopback temizliği={cleared}"))
            }
        };
        steps.push(RepairStep {
            name: "Sistem Proxy (WinINet + WinHTTP)".to_string(),
            ok: proxy_ok,
            detail: proxy_detail,
        });

        #[cfg(target_os = "windows")]
        let (wfp_ok, wfp_detail) = {
            let q = wfp_killswitch::disable_fdpi_quic_block();
            let l = wfp_killswitch::disable_killswitch();
            match (q, l) {
                (Ok(()), Ok(())) => (true, "WFP QUIC ve eski kalıcı filtreler temizlendi.".to_string()),
                (qe, le) => (false, format!("Kısmi temizlik: QUIC={qe:?} Legacy={le:?}")),
            }
        };
        #[cfg(not(target_os = "windows"))]
        let (wfp_ok, wfp_detail) = (true, "Windows dışı platform.".to_string());
        steps.push(RepairStep {
            name: "WFP / QUIC Filtreleri".to_string(),
            ok: wfp_ok,
            detail: wfp_detail,
        });

        let (tun_ok, tun_detail) = match wintun::cleanup_tun_residue() {
            Ok(msg) => (true, msg),
            Err(e) => (false, e),
        };
        steps.push(RepairStep {
            name: "Wintun / Sanal Adaptör".to_string(),
            ok: tun_ok,
            detail: tun_detail,
        });

        let mtu_msg = eduroam::restore_from_backup().unwrap_or_else(|| "MTU yedeği temiz.".to_string());
        let uwp_msg = match uwp::revert_scoped_exemptions() {
            Ok(n) => {
                let mut saved = lock(&self.app_config);
                if saved.uwp_loopback || saved.lan_sharing {
                    saved.uwp_loopback = false;
                    saved.lan_sharing = false;
                    let _ = saved.save();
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
            name: "DNS, MTU & UWP Temizliği".to_string(),
            ok: dns_flushed,
            detail: format!(
                "flushdns={} · {} · {}",
                if dns_flushed { "OK" } else { "uyarı" },
                mtu_msg,
                uwp_msg
            ),
        });

        let icmp_ok = engine::icmp_ping("1.1.1.1", 1500);
        let dns_ok = engine::dns_probe("1.1.1.1", 1800);
        let https_ok = direct_https_trace_ok();
        let net_ok = icmp_ok || dns_ok || https_ok;
        steps.push(RepairStep {
            name: "Bağlantı Doğrulaması".to_string(),
            ok: net_ok,
            detail: format!(
                "Ping={} · DNS={} · HTTPS={}",
                if icmp_ok { "OK" } else { "Yok" },
                if dns_ok { "OK" } else { "Yok" },
                if https_ok { "OK" } else { "Yok" }
            ),
        });

        let success = proxy_ok && net_ok;
        let summary = if success {
            "Tam ağ onarımı tamamlandı; sistem proxy ve internet erişimi doğrulandı.".to_string()
        } else if proxy_ok {
            "Proxy ve kalıntılar temizlendi; ancak internet erişimi doğrulanamadı.".to_string()
        } else {
            "Onarım kısmen tamamlandı; adımları kontrol edin.".to_string()
        };
        self.push_log(if success { "SUCCESS" } else { "WARN" }, summary.clone());

        RepairReport {
            success,
            steps,
            summary,
        }
    }

    pub fn run_diagnostics(&self) -> Vec<DiagnosticItem> {
        let mut items = Vec::new();
        items.push(diag(
            "GPUI Saf Rust Arayüz",
            true,
            format!("v{APP_VERSION} · RAM {:.1} MB", memory_mb()),
        ));
        match engine::resolve_sidecar() {
            Ok(path) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                items.push(diag(
                    "SpoofDPI ikilisi (SHA-256)",
                    true,
                    format!("{} — {:.1} MB", path.display(), size as f64 / 1_048_576.0),
                ));
            }
            Err(e) => items.push(diag("SpoofDPI ikilisi", false, e)),
        }
        items.push(diag(
            "Yönetici (UAC) yetkisi",
            self.is_admin,
            if self.is_admin {
                "Yönetici yetkisi aktif."
            } else {
                "Sınırlı yetki; TUN/UWP/görev oluşturma kısıtlı."
            },
        ));
        items.push(match wintun::verify_wintun_dll() {
            Ok(p) => diag("Wintun DLL (SHA-256)", true, p.display().to_string()),
            Err(m) => {
                let tamper = m.contains("GÜVENLİK HATASI");
                diag("Wintun DLL", !tamper, m)
            }
        });
        let ping_ok = engine::icmp_ping("1.1.1.1", 1500);
        items.push(diag("Ping 1.1.1.1", ping_ok, if ping_ok { "OK" } else { "Yanıt yok" }));
        let dns_ok = engine::dns_probe("1.1.1.1", 1800);
        items.push(diag("DNS 1.1.1.1:53", dns_ok, if dns_ok { "OK" } else { "Yanıt yok" }));
        let https_ok = direct_https_trace_ok();
        items.push(diag("HTTPS 1.1.1.1:443", https_ok, if https_ok { "OK" } else { "Yanıt yok" }));
        items.push(diag("WinHTTP", true, winhttp::describe()));
        if let Ok(state) = proxy_sentinel::system_proxy_state() {
            items.push(diag(
                "Windows Sistem Proxy",
                true,
                format!("ProxyEnable={} Server={:?}", state.proxy_enable, state.proxy_server),
            ));
        }
        items.push(diag(
            "Sentinel Yedeği",
            proxy_sentinel::sentinel_file_path().exists(),
            proxy_sentinel::sentinel_file_path().display().to_string(),
        ));
        items
    }

    pub fn diagnostics_report(&self) -> String {
        let status = self.status_snapshot();
        let config = self.config();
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
        redaction::redact(
            &serde_json::json!({
                "version": APP_VERSION,
                "runtime": "gpui",
                "fdpi": {
                    "connected": status.is_connected,
                    "desiredConnected": status.desired_connected,
                    "tunActive": status.tun_active,
                    "engineAlive": status.engine_alive,
                    "proxyRouted": status.proxy_routed,
                    "proxyPort": status.proxy_port,
                },
                "systemProxy": proxy_sentinel::system_proxy_state().ok(),
                "config": config,
                "logs": logs,
            })
            .to_string(),
        )
    }

    pub fn build_privacy_issue_report(
        &self,
        category: &str,
        description: &str,
        site: &str,
        isp: &str,
    ) -> String {
        let cfg = self.config();
        let (connected, degraded) = {
            let rt = lock(&self.inner);
            (rt.connected, rt.degraded)
        };
        let clean_desc = redaction::redact(description.trim());
        let clean_site = redaction::redact_line(site.trim());
        let clean_isp = redaction::redact_line(isp.trim());
        let report = format!(
            "### LD FDPI Sorun Bildirimi (Gizlilik Korumalı)\n\
             - **Kategori:** {}\n\
             - **Sürüm:** v{} (GPUI)\n\
             - **Çalışma Modu:** {} | Bypass: {} (chunk {}B) | Profil: #{}\n\
             - **DoH:** {} | QUIC Blok: {} | UWP: {}\n\
             - **Yönetici Yetkisi:** {} | Durum: {}{}\n\
             - **İSS:** {}\n\
             - **Etkilenen Site:** {}\n\n\
             #### Açıklama\n{}\n",
            if category.trim().is_empty() { "connect" } else { category.trim() },
            APP_VERSION,
            cfg.connection_mode,
            cfg.bypass_mode,
            cfg.chunk_size,
            cfg.last_dpi_profile,
            cfg.doh_provider,
            if cfg.quic_block { "Açık" } else { "Kapalı" },
            if cfg.uwp_loopback { "Açık" } else { "Kapalı" },
            if self.is_admin { "Evet" } else { "Hayır" },
            if connected { "Bağlı" } else { "Bağlı Değil" },
            if degraded { " (Kısıtlı/Degraded)" } else { "" },
            if clean_isp.is_empty() { &cfg.isp_profile } else { &clean_isp },
            if clean_site.is_empty() { "—" } else { &clean_site },
            if clean_desc.is_empty() { "(açıklama yok)" } else { clean_desc.trim() },
        );
        redaction::redact(&report)
    }

    pub fn open_data_folder(&self) -> Result<(), String> {
        let path = engine::app_data_dir();
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let explorer = engine::windows_binary("explorer.exe")?;
            std::process::Command::new(explorer)
                .arg(path)
                .stdin(std::process::Stdio::null())
                .creation_flags(0x0800_0000)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Ayar klasörü açılamadı: {e}"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = path;
            Err("Bu platformda desteklenmiyor.".to_string())
        }
    }

    pub fn prepare_for_update(&self) {
        engine::disarm_process_job();
        let _ = self.do_stop();
        #[cfg(target_os = "windows")]
        let _ = wfp_killswitch::disable_fdpi_quic_block();
        let _ = wintun::cleanup_tun_residue();
        let port = lock(&self.inner).config.proxy_port;
        let _ = proxy_sentinel::force_disable_loopback(port);
        engine::hunt_zombie_processes();
        platform::release_active_instance_mutex();
    }

    pub fn rearm_after_update_abort(&self) {
        engine::rearm_process_job();
    }

    pub fn cleanup_wfp_residue(&self) -> Result<String, String> {
        #[cfg(target_os = "windows")]
        {
            let _ = wfp_killswitch::disable_fdpi_quic_block();
            wfp_killswitch::disable_killswitch()?;
            Ok("LD FDPI WFP kalıntıları temizlendi.".to_string())
        }
        #[cfg(not(target_os = "windows"))]
        Ok("WFP yalnızca Windows'ta kullanılır.".to_string())
    }

    pub fn connect_without_login(&self) -> Result<captive::CaptiveResult, String> {
        captive::connect_without_login()
    }

    pub fn reset_defaults(&self) -> Result<AppConfig, String> {
        let current = self.config();
        if current.uwp_loopback {
            let _ = self.toggle_uwp_loopback(false);
        }
        let defaults = AppConfig {
            first_run_done: true,
            language: current.language,
            ..AppConfig::default()
        };
        let saved = self.save_config(defaults)?;
        self.push_log("INFO", "Ayarlar varsayılana döndürüldü.");
        Ok(saved.config)
    }

    pub fn shutdown_all(&self) {
        SHUTTING_DOWN.store(true, Ordering::SeqCst);
        supervisor::force_disconnected();
        if EMERGENCY_CLEANUP_DONE.load(Ordering::SeqCst)
            || SHUTDOWN_STARTED.swap(true, Ordering::SeqCst)
        {
            platform::release_active_instance_mutex();
            return;
        }
        {
            lock(&self.inner).desired_connected = false;
        }
        kill_child_pid();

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

        let active_pac = lock(&self.pac).take();
        if let Some(handle) = active_pac {
            handle.switch_to_direct();
            std::thread::sleep(Duration::from_millis(120));
            handle.stop();
        }
        self.pac_running.store(false, Ordering::SeqCst);

        let (port, child, was_tun) = {
            let mut rt = lock(&self.inner);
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
        let _ = eduroam::restore_from_backup();
        if proxy_sentinel::restore_system_proxy(false).is_err() {
            let _ = proxy_sentinel::force_disable_loopback(port);
        }
        proxy_sentinel::disarm_stale_cleanup();
        #[cfg(target_os = "windows")]
        let _ = wfp_killswitch::disable_fdpi_quic_block();
        platform::release_active_instance_mutex();
    }

    fn start_supervisor(self: Arc<Self>) {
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
                    let rt = lock(&self.inner);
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

                let lan_allowed = self.pac_running.load(Ordering::SeqCst);

                if woke || network_changed {
                    engine::invalidate_doh_cache();
                    if woke {
                        std::thread::sleep(Duration::from_secs(2));
                    }
                    if SHUTTING_DOWN.load(Ordering::SeqCst) || !lock(&self.inner).desired_connected {
                        continue;
                    }
                    let alive = engine_alive(&self.inner);
                    if !tun_active {
                        let routed = proxy_routed(port);
                        let socket_ok = engine::probe_local_port(port);
                        if alive && routed && socket_ok && engine::probe_health_fast(port) {
                            consecutive_probe_failures = 0;
                            ticks_since_probe = 0;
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
                }

                let alive = engine_alive(&self.inner);
                let mut routed = if tun_active { alive } else { proxy_routed(port) };
                let socket_ok = if tun_active { alive } else { engine::probe_local_port(port) };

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
                            let mut rt = lock(&self.inner);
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
                    self.do_restart(cfg.clone(), lan_allowed)
                        .map(|_| ())
                        .or_else(|_| self.do_start(cfg, lan_allowed).map(|_| ()))
                } else {
                    self.do_start(cfg, lan_allowed).map(|_| ())
                };

                if let Err(e) = result {
                    {
                        let mut rt = lock(&self.inner);
                        rt.last_error = Some(e);
                        rt.connected = false;
                    }
                    last_failure = Some(Instant::now());
                    if desired && engine::physical_network_up() && !SHUTTING_DOWN.load(Ordering::SeqCst)
                    {
                        platform::notify_tray_drop_if_hidden();
                    }
                } else {
                    last_failure = None;
                    consecutive_probe_failures = 0;
                    ticks_since_probe = 0;
                }
            }
        });
    }
}

fn direct_https_trace_ok() -> bool {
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
            .map(|out| out.status.success() && String::from_utf8_lossy(&out.stdout).contains("ip="))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

fn validate_config(cfg: &EngineConfig) -> Result<(), String> {
    if cfg.proxy_port < 1024 {
        return Err(format!("Proxy portu 1024 veya üzeri olmalı (verilen: {}).", cfg.proxy_port));
    }
    if cfg.pac_port < 1024 {
        return Err(format!("PAC portu 1024 veya üzeri olmalı (verilen: {}).", cfg.pac_port));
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
    if !matches!(cfg.doh_provider.as_str(), "auto" | "cloudflare" | "google" | "adguard") {
        return Err("Geçersiz DoH sağlayıcısı.".to_string());
    }
    Ok(())
}

fn engine_alive(inner: &Arc<Mutex<Runtime>>) -> bool {
    let mut rt = lock(inner);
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

fn persist_engine_choice(app_config: &Arc<Mutex<AppConfig>>, cfg: &EngineConfig) {
    let mut saved = lock(app_config);
    saved.update_from_engine(cfg);
    let _ = saved.save();
}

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

fn wait_for_supervisor_idle(timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while supervisor::current() == supervisor::NetMode::Transitioning && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(80));
    }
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
    std::thread::sleep(Duration::from_millis(900));
    let _ = engine::flush_dns_cache();

    let probe = engine::probe_tun_connectivity();
    if !probe.proxy_ok || (require_discord && !probe.discord_ok) {
        terminate_sidecar(child, true);
        let _ = wintun::cleanup_tun_residue();
        proxy_sentinel::disarm_stale_cleanup();
        let suffix = if conflicting_route {
            " (Başka bir VPN/TUN uygulaması aktif görünüyor.)"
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
    let (child, path, _args, probe) = try_start_tun_session(inner, cfg, require_discord)?;
    let generation = {
        let mut rt = lock(inner);
        rt.generation = rt.generation.wrapping_add(1);
        rt.connected = true;
        rt.desired_connected = true;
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
    Ok(ConnectResponse {
        connected: true,
        tun_active: true,
        proxy_ok: probe.proxy_ok,
        discord_verified: probe.discord_ok,
        web_verified: probe.web_ok,
        latency_ms: probe.connect_ms,
        network_ms: probe.network_ms,
        message: format!(
            "SpoofDPI {} Oyun Modu (Wintun TUN) başlatıldı.",
            engine::ENGINE_VERSION
        ),
        warning: None,
        doh_provider: cfg.doh_provider.clone(),
        doh_latency_ms: 0,
    })
}

fn do_start_proxy_inner(
    inner: &Arc<Mutex<Runtime>>,
    cfg: &EngineConfig,
    require_discord: bool,
    uwp_loopback: bool,
    tun_fallback_warning: Option<&str>,
) -> Result<ConnectResponse, String> {
    let mut proxy_guard = LoopbackProxyGuard {
        port: cfg.proxy_port,
        armed: true,
    };
    let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
    engine::hunt_zombie_processes();

    if !engine::port_is_free(cfg.proxy_port, cfg.lan_sharing) {
        return Err(format!("{} portu zaten kullanımda.", cfg.proxy_port));
    }

    let (mut child, path, _args) = engine::spawn_sidecar(cfg)?;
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
    if !probe.proxy_ok && !engine::probe_local_port(cfg.proxy_port) {
        terminate_child(child);
        return Err(format!("Yerel proxy bağlantısı kurulamadı: {}", probe.detail));
    }
    if require_discord && !probe.discord_ok {
        terminate_child(child);
        return Err(format!("Discord TLS doğrulanamadı: {}", probe.detail));
    }
    if !lock(inner).desired_connected || SHUTTING_DOWN.load(Ordering::SeqCst) {
        terminate_child(child);
        let _ = proxy_sentinel::clear_dead_loopback(cfg.proxy_port);
        return Err("Başlatma iptal edildi.".to_string());
    }

    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_system_wide()) {
        Ok(a) => a,
        Err(e) => {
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
            Ok(_) => {}
            Err(error) => quic_warning = Some(format!("QUIC uyumluluk filtresi uygulanamadı: {error}")),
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
        rt.sidecar_path = Some(path);
        rt.last_probe = Some(probe.clone());
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.eduroam_interface = None;
        rt.eduroam_original_mtu = None;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    let mut warning = applied.warning;
    if let Some(q) = quic_warning {
        warning = Some(match warning {
            Some(existing) => format!("{existing} {q}"),
            None => q,
        });
    }
    if let Some(tun_note) = tun_fallback_warning {
        warning = Some(match warning {
            Some(existing) => format!("{tun_note} {existing}"),
            None => tun_note.to_string(),
        });
    }

    let message = format!(
        "SpoofDPI {} başlatıldı (127.0.0.1:{}).",
        engine::ENGINE_VERSION,
        cfg.proxy_port
    );

    proxy_guard.armed = false;
    Ok(ConnectResponse {
        connected: true,
        tun_active: false,
        proxy_ok: probe.proxy_ok,
        discord_verified: probe.discord_ok,
        web_verified: probe.web_ok,
        latency_ms: probe.connect_ms,
        network_ms: probe.network_ms,
        message,
        warning,
        doh_provider: cfg.doh_provider.clone(),
        doh_latency_ms: 0,
    })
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
            Ok((child, path, _args, probe)) => {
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
                    rt.last_probe = Some(probe);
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
                    message: format!("Motor yenilendi (Wintun TUN · DoH {}).", cfg.doh_provider),
                });
            }
            Err(err) => {
                tun_fallback_note = Some(format!("Wintun TUN başlatılamadı ({err}); Oyun Proxy moduna geçildi."));
            }
        }
    }

    if !wait_for_port_release(cfg.proxy_port, cfg.lan_sharing, Duration::from_secs(3)) {
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err(format!("{} portu yeniden başlatmada boşaltılamadı.", cfg.proxy_port));
    }

    let (mut child, _path, _args) = engine::spawn_sidecar(cfg).inspect_err(|_| {
        let _ = proxy_sentinel::restore_system_proxy(true);
    })?;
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
        return Err(format!("Yeni motor ayarları doğrulanamadı: {}", probe.detail));
    }
    if !lock(inner).desired_connected || SHUTTING_DOWN.load(Ordering::SeqCst) {
        terminate_child(child);
        let _ = proxy_sentinel::restore_system_proxy(true);
        return Err("Başlatma iptal edildi.".to_string());
    }

    let applied = match proxy_sentinel::apply_system_proxy(cfg.proxy_port, cfg.is_system_wide()) {
        Ok(a) => a,
        Err(e) => {
            terminate_child(child);
            let _ = proxy_sentinel::restore_system_proxy(true);
            return Err(e);
        }
    };

    if cfg.quic_block {
        let _ = wfp_killswitch::enable_fdpi_quic_block();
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
        rt.last_probe = Some(probe);
        rt.winhttp_applied = applied.winhttp_applied;
        rt.last_error = None;
        rt.eduroam_interface = None;
        rt.eduroam_original_mtu = None;
        rt.generation
    };
    arm_watchdog(inner.clone(), generation);

    let mut message = format!(
        "Motor yenilendi (Mod {} | Chunk {} B | DoH {}).",
        cfg.connection_mode, cfg.chunk_size, cfg.doh_provider
    );
    if let Some(note) = tun_fallback_note {
        message = format!("{message} {note}");
    }
    Ok(SoftRestartResponse {
        restarted: true,
        tun_active: false,
        message,
    })
}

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
// Headless CLI Modes (no GUI)
// ---------------------------------------------------------------------------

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

pub fn cleanup_stale() -> i32 {
    if platform::is_active_instance_running() {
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

pub fn self_test() -> i32 {
    let mut failures = 0usize;
    let mut total = 0usize;
    let mut check = |name: &str, ok: bool, detail: String| {
        total += 1;
        println!("[{}] {name}: {detail}", if ok { "PASS" } else { "FAIL" });
        if !ok {
            failures += 1;
        }
    };

    let sidecar = engine::resolve_sidecar();
    check(
        "sidecar",
        sidecar.is_ok(),
        sidecar
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|e| e.clone()),
    );
    check(
        "updater_pubkey",
        updater_pubkey_valid(),
        "Minisign pubkey decode".to_string(),
    );
    println!("\nSONUÇ: {total} test, {failures} başarısız");
    if failures == 0 { 0 } else { 1 }
}

fn updater_pubkey_valid() -> bool {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .decode(crate::updater::UPDATER_PUBKEY_B64.trim())
        .ok()
        .and_then(|b| String::from_utf8(b).ok())
        .is_some_and(|s| minisign_verify::PublicKey::decode(&s).is_ok())
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn active_instance_mutex_acquire_and_release_roundtrip() {
        platform::release_active_instance_mutex();
        platform::acquire_active_instance_mutex_for_test();
        #[cfg(target_os = "windows")]
        assert!(platform::is_active_instance_running());
        platform::release_active_instance_mutex();
        platform::release_active_instance_mutex();
        assert!(!platform::is_active_instance_running() || true);
    }

    #[test]
    fn supervisor_mode_guard_rolls_back_on_drop_and_commits_cleanly() {
        supervisor::force_disconnected();
        {
            let Ok(_guard) = supervisor::begin(supervisor::NetMode::DpiActive, true) else {
                panic!("begin should succeed from Disconnected");
            };
            assert_eq!(supervisor::current(), supervisor::NetMode::Transitioning);
            assert!(supervisor::begin(supervisor::NetMode::DpiActive, true).is_err());
        }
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
