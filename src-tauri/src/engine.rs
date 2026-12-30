//! LD FDPI — SpoofDPI sidecar manager, process hygiene, and *real* connectivity probes.
//!
//! Ground truth (SpoofDPI v1.5.3 + Wintun TUN patched engine):
//!
//! ```text
//!   --clean                         ignore external TOML config files
//!   --no-tui --silent               headless sidecar mode
//!   --listen-addr <ip:port>         HTTP CONNECT listen address
//!   --app-mode <http|socks5|tun>    proxy or Wintun TUN mode
//!   --auto-configure-network        configure Wintun IP/routes/DNS (TUN mode only)
//!   --dns-mode doh                  use DNS-over-HTTPS
//!   --dns-https-url <https_url>     DoH endpoint URL
//!   --dns-cache                     bounded in-engine DNS cache
//!   --dns-qtype ipv4                resolve A records first
//!   --https-auto                    per-site adaptive bypass ladder
//!   --https-split-mode <sni|chunk>  ClientHello fragmentation mode
//!   --https-chunk-size <N>          chunk size in bytes
//!   --timeout <ms>                  TCP dial timeout in milliseconds
//!   --version, -v                   print version
//! ```

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
#[cfg(not(target_os = "windows"))]
use sysinfo::System;

/// Version of the bundled sidecar. Keep in sync with `scripts/build-engine.mjs`.
pub const ENGINE_VERSION: &str = "1.5.3";
/// SHA-256 of the verified SpoofDPI 1.5.3 + Wintun TUN Windows x64 engine binary.
/// The sidecar is **never** executed unless the on-disk file matches this pin.
pub const SIDECAR_SHA256: &str =
    "b0d6e68dcb5c2e0ccd07d6fbc1b4b95d1a2d2c19b6254be5aec9c20dfc4589c5";
/// A real SpoofDPI build is multi-MB. Anything smaller is a placeholder and must never be executed.
pub const MIN_SIDECAR_BYTES: u64 = 1_500_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineConfig {
    /// "normal" | "game" | "eduroam" (game/eduroam also route WinHTTP, best effort).
    pub connection_mode: String,
    /// 0 = legacy SNI split, 1 = chunk split, 2 = aggressive small chunks.
    pub bypass_mode: u8,
    /// Chunk size in bytes (4 / 8 / 16 in the UI).
    pub chunk_size: u16,
    /// "auto" | "cloudflare" | "google" | "adguard"
    pub doh_provider: String,
    /// FDPI compatibility: block app-scoped QUIC/UDP-443.
    pub quic_block: bool,
    pub lan_sharing: bool,
    pub proxy_port: u16,
    pub pac_port: u16,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            connection_mode: "normal".to_string(),
            bypass_mode: 1,
            chunk_size: 4,
            doh_provider: "auto".to_string(),
            quic_block: false,
            lan_sharing: false,
            proxy_port: 18080,
            pac_port: 18081,
        }
    }
}

impl EngineConfig {
    pub fn is_game_mode(&self) -> bool {
        self.connection_mode == "game"
    }

    pub fn is_eduroam(&self) -> bool {
        self.connection_mode == "eduroam"
    }

    /// Modes that also program WinHTTP (services/launchers that ignore WinINet).
    pub fn is_system_wide(&self) -> bool {
        self.is_game_mode() || self.is_eduroam()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolverBenchmark {
    pub id: String,
    pub name: String,
    pub ipv4: String,
    pub reachable: bool,
    pub latency_ms: u64,
}

/// Winner of the parallel Smart-DoH probe.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DohSelection {
    pub id: String,
    pub ipv4: String,
    pub median_ms: u64,
}

/// Result of a real end-to-end probe performed *through* the local proxy.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProbeSummary {
    pub proxy_ok: bool,
    pub discord_ok: bool,
    pub web_ok: bool,
    /// Direct physical-path TCP handshake to 1.1.1.1:443.
    pub network_ms: u64,
    /// Local proxy TCP + CONNECT request/response time.
    pub proxy_connect_ms: u64,
    /// TLS handshake time through the proxy.
    pub proxy_tls_ms: u64,
    /// CONNECT + TLS total; this is the proxy latency shown in the UI.
    pub proxy_total_ms: u64,
    /// Legacy total alias kept for old callers.
    pub connect_ms: u64,
    pub tls_ms: u64,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProxyProbe {
    pub proxy_ok: bool,
    pub tls_ok: bool,
    pub connect_ms: u64,
    pub tls_ms: u64,
    pub total_ms: u64,
    pub detail: String,
}

/// Only resolvers that actually answer on `https://<ip>/dns-query` are offered.
/// Quad9 (9.9.9.9) and Cisco OpenDNS (208.67.222.222) do not present an IP SAN
/// certificate, so SpoofDPI's IP-only DoH client gets a 502 for them.
pub fn doh_ipv4_for_provider(provider: &str) -> &'static str {
    match provider {
        "google" => "8.8.8.8",
        "adguard" => "94.140.14.14",
        _ => "1.1.1.1", // cloudflare (default)
    }
}

pub fn doh_url_for_provider(provider: &str) -> &'static str {
    match provider {
        "google" => "https://8.8.8.8/dns-query",
        "adguard" => "https://94.140.14.14/dns-query",
        _ => "https://1.1.1.1/dns-query",
    }
}

pub fn supported_doh_providers() -> [(&'static str, &'static str, &'static str); 3] {
    [
        ("cloudflare", "Cloudflare", "1.1.1.1"),
        ("google", "Google", "8.8.8.8"),
        ("adguard", "AdGuard", "94.140.14.14"),
    ]
}

/// Chunk size mapping for SpoofDPI 1.5.3 `--https-chunk-size`.
/// Turbo = 1 byte, Balanced = the chosen chunk (default 4), Strong = 1 byte (chunk-1).
pub fn window_size_for(cfg: &EngineConfig) -> u16 {
    match cfg.bypass_mode {
        0 => 1,
        1 => cfg.chunk_size.clamp(1, 64),
        _ => 1,
    }
}

fn push_common_spoofdpi_args(args: &mut Vec<String>, cfg: &EngineConfig) {
    let split_mode = if cfg.bypass_mode == 0 { "sni" } else { "chunk" };
    args.extend([
        "--dns-mode".to_string(),
        "doh".to_string(),
        "--dns-https-url".to_string(),
        doh_url_for_provider(&cfg.doh_provider).to_string(),
        "--dns-cache".to_string(),
        "--dns-qtype".to_string(),
        "ipv4".to_string(),
    ]);
    // Only Balanced (adaptive) uses --https-auto; Turbo (sni) and Strong (chunk-1) run directly.
    if cfg.bypass_mode == 1 {
        args.push("--https-auto".to_string());
    }
    args.extend([
        "--https-split-mode".to_string(),
        split_mode.to_string(),
        "--https-chunk-size".to_string(),
        window_size_for(cfg).to_string(),
        "--timeout".to_string(),
        "8000".to_string(),
    ]);
}

/// Builds the exact argv SpoofDPI 1.5.3 understands for HTTP CONNECT proxy mode.
///
/// `--auto-configure-network` is deliberately omitted here so LD FDPI exclusively
/// manages the Windows registry proxy and crash-safe sentinel.
pub fn build_spoofdpi_args(cfg: &EngineConfig) -> Vec<String> {
    let bind_addr = if cfg.lan_sharing { "0.0.0.0" } else { "127.0.0.1" };
    let mut args = vec![
        "--clean".to_string(),
        "--no-tui".to_string(),
        "--silent".to_string(),
        "--listen-addr".to_string(),
        format!("{bind_addr}:{}", cfg.proxy_port),
    ];
    push_common_spoofdpi_args(&mut args, cfg);
    args
}

/// Builds the exact argv for SpoofDPI 1.5.3 Wintun TUN mode (`Oyun Modu`).
pub fn build_spoofdpi_tun_args(cfg: &EngineConfig) -> Vec<String> {
    let mut args = vec![
        "--clean".to_string(),
        "--no-tui".to_string(),
        "--silent".to_string(),
        "--app-mode".to_string(),
        "tun".to_string(),
        "--auto-configure-network".to_string(),
        "--udp-idle-timeout".to_string(),
        "60000".to_string(),
    ];
    if cfg.quic_block {
        args.push("--block-quic".to_string());
    }
    push_common_spoofdpi_args(&mut args, cfg);
    args
}

pub fn app_data_dir() -> PathBuf {
    let dir = local_app_data_dir().join("LD-FDPI");
    let _ = fs::create_dir_all(&dir);
    dir
}

/// Real per-user local app data directory from the Win32 API.
///
/// `LOCALAPPDATA` is an environment variable; a manipulated environment must not be
/// able to redirect files written by this elevated process. Fallback is ProgramData
/// (admin-only), never a user-writable temp directory.
#[cfg(target_os = "windows")]
fn local_app_data_dir() -> PathBuf {
    use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_LOCAL_APPDATA};

    let mut buffer = [0u16; 260];
    let result = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            std::ptr::null_mut(),
            0,
            buffer.as_mut_ptr(),
        )
    };
    if result == 0 {
        let length = buffer
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(buffer.len());
        return PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    }
    PathBuf::from("C:\\ProgramData")
}

#[cfg(not(target_os = "windows"))]
fn local_app_data_dir() -> PathBuf {
    std::env::temp_dir()
}

/// Absolute path to a Windows system binary.
///
/// The application runs elevated; resolving `netsh`/`schtasks` through PATH or the
/// current directory would allow a user-writable `netsh.exe` to be executed with
/// administrator rights (binary planting / EoP). Never fall back to PATH.
pub fn system32_binary(name: &str) -> Result<PathBuf, String> {
    let path = windows_system32_dir().join(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "Sistem ikilisi bulunamadı: {} (PATH üzerinden çağrı yapılmaz).",
            path.display()
        ))
    }
}

/// Real system directory from the Win32 API (not the mutable `SystemRoot` env var).
#[cfg(target_os = "windows")]
fn windows_system32_dir() -> PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = [0u16; 260];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length > 0 && (length as usize) < buffer.len() {
        return PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
    }
    PathBuf::from("C:\\Windows\\System32")
}

#[cfg(not(target_os = "windows"))]
fn windows_system32_dir() -> PathBuf {
    PathBuf::from("/usr/bin")
}

/// Real Windows directory from `GetWindowsDirectoryW` (never `WINDIR` env var).
#[cfg(target_os = "windows")]
fn windows_dir() -> PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;

    let mut buffer = [0u16; 260];
    let length = unsafe { GetWindowsDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length > 0 && (length as usize) < buffer.len() {
        return PathBuf::from(String::from_utf16_lossy(&buffer[..length as usize]));
    }
    PathBuf::from("C:\\Windows")
}

#[cfg(not(target_os = "windows"))]
fn windows_dir() -> PathBuf {
    PathBuf::from("/usr/bin")
}

/// Absolute path to a binary directly inside the Windows directory (e.g. `explorer.exe`).
pub fn windows_binary(name: &str) -> Result<PathBuf, String> {
    let path = windows_dir().join(name);
    if path.is_file() {
        Ok(path)
    } else {
        Err(format!(
            "Windows ikilisi bulunamadı: {} (WINDIR/PATH üzerinden çağrı yapılmaz).",
            path.display()
        ))
    }
}

/// Admin-protected `C:\ProgramData\LD-FDPI` directory from `SHGetFolderPathW`.
#[cfg(target_os = "windows")]
pub fn program_data_dir() -> PathBuf {
    use windows_sys::Win32::UI::Shell::{SHGetFolderPathW, CSIDL_COMMON_APPDATA};

    let mut buffer = [0u16; 260];
    let result = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_COMMON_APPDATA as i32,
            std::ptr::null_mut(),
            0,
            buffer.as_mut_ptr(),
        )
    };
    let base = if result == 0 {
        let length = buffer
            .iter()
            .position(|value| *value == 0)
            .unwrap_or(buffer.len());
        PathBuf::from(String::from_utf16_lossy(&buffer[..length]))
    } else {
        PathBuf::from("C:\\ProgramData")
    };
    let dir = base.join("LD-FDPI");
    let _ = fs::create_dir_all(&dir);
    dir
}

#[cfg(not(target_os = "windows"))]
pub fn program_data_dir() -> PathBuf {
    app_data_dir()
}

pub fn engine_log_path() -> PathBuf {
    app_data_dir().join("spoofdpi.log")
}

/// Keep the app data directory bounded across months of use. Runs before the
/// sidecar starts, while no writer has the log open.
pub fn rotate_logs() {
    const MAX_BYTES: u64 = 5 * 1024 * 1024;
    for name in ["spoofdpi.log", "auto-recovery.log"] {
        let path = app_data_dir().join(name);
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if meta.len() <= MAX_BYTES {
            continue;
        }
        let old = path.with_extension("log.old");
        let _ = fs::remove_file(&old);
        let _ = fs::rename(&path, old);
    }
}

fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
}

fn candidate_paths() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut push = |p: PathBuf| {
        if !out.contains(&p) {
            out.push(p);
        }
    };

    if let Some(dir) = exe_dir() {
        // Bundled layout (Tauri strips the target triple): <install dir>/spoofdpi.exe
        push(dir.join("spoofdpi.exe"));
        push(dir.join("spoofdpi-x86_64-pc-windows-gnu.exe"));
        push(dir.join("spoofdpi-x86_64-pc-windows-msvc.exe"));
        push(dir.join("binaries").join("spoofdpi-x86_64-pc-windows-gnu.exe"));
        push(dir.join("binaries").join("spoofdpi-x86_64-pc-windows-msvc.exe"));
    }

    // Dev layout: `cargo tauri dev` runs the binary from target/{debug,release}.
    #[cfg(debug_assertions)]
    {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        push(manifest.join("binaries").join("spoofdpi-x86_64-pc-windows-gnu.exe"));
        push(manifest.join("binaries").join("spoofdpi-x86_64-pc-windows-msvc.exe"));
    }

    // Never search the process CWD in a release build: an elevated process can
    // be launched from a user-writable directory. The digest pin prevents
    // execution, but a planted file would still be a denial-of-service.
    #[cfg(debug_assertions)]
    if let Ok(cwd) = std::env::current_dir() {
        push(cwd.join("spoofdpi.exe"));
        push(cwd.join("binaries").join("spoofdpi-x86_64-pc-windows-gnu.exe"));
        push(cwd.join("src-tauri").join("binaries").join("spoofdpi-x86_64-pc-windows-gnu.exe"));
    }

    out
}

fn is_real_pe(path: &Path) -> bool {
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    if !meta.is_file() || meta.len() < MIN_SIDECAR_BYTES {
        return false;
    }
    let mut header = [0u8; 2];
    match File::open(path).and_then(|mut f| f.read_exact(&mut header)) {
        Ok(()) => header == *b"MZ",
        Err(_) => false,
    }
}

/// Streaming SHA-256 of a file (6 MB sidecar, ~15 ms).
pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = File::open(path)
        .map_err(|e| format!("Dosya açılamadı ({}): {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| format!("Dosya okunamadı ({}): {e}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Locates the real engine and verifies its SHA-256 pin.
///
/// A file that exists but does not match the pin is treated as a **tampering
/// attempt**, not as a fallback candidate. Returns a detailed, user-facing error
/// instead of `Ok(None)` so the UI can never report a fake "connected" state.
pub fn resolve_sidecar() -> Result<PathBuf, String> {
    let candidates = candidate_paths();

    // Candidate order is authoritative: the first *real* PE (installed sidecar,
    // then dev fallbacks) must match the pin. A tampered installed sidecar is a
    // hard failure — we never fall back to a different copy after a mismatch.
    for path in &candidates {
        if !is_real_pe(path) {
            continue;
        }
        match sha256_file(path) {
            Ok(hash) if hash == SIDECAR_SHA256 => return Ok(path.clone()),
            Ok(hash) => {
                return Err(format!(
                    "GÜVENLİK HATASI: SpoofDPI ikilisinin SHA-256 özeti doğrulanamadı; motor \
                     başlatılmadı.\nYol: {}\nBeklenen: {}\nBulunan: {}\n\
                     Dosya değiştirilmiş olabilir. `npm run build:engine` ile resmî ikiliyi geri yükleyin.",
                    path.display(),
                    SIDECAR_SHA256,
                    hash
                ));
            }
            Err(e) => {
                return Err(format!(
                    "GÜVENLİK HATASI: SpoofDPI ikilisi okunamadı ({}): {e}",
                    path.display()
                ));
            }
        }
    }

    let mut report = String::from(
        "SpoofDPI motoru bulunamadı. `src-tauri/binaries/spoofdpi-x86_64-pc-windows-gnu.exe` \
         dosyası gerçek SpoofDPI 1.5.3 ikilisi olmalı.\n\
         Denenen yollar:\n",
    );
    for path in &candidates {
        let note = match fs::metadata(path) {
            Ok(m) if m.is_file() => format!("{} bayt (sahte/eksik)", m.len()),
            Ok(_) => "dizin".to_string(),
            Err(_) => "yok".to_string(),
        };
        report.push_str(&format!("  - {} [{note}]\n", path.display()));
    }
    report.push_str("Düzeltmek için: `npm run build:engine`");
    Err(report)
}

/// Reads `spoofdpi -v` once and caches it, for honest version reporting in the UI.
pub fn engine_version_string() -> String {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            if let Ok(path) = resolve_sidecar() {
                let mut cmd = Command::new(&path);
                cmd.arg("-v").stdin(Stdio::null());
                #[cfg(target_os = "windows")]
                {
                    use std::os::windows::process::CommandExt;
                    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
                }
                if let Ok(out) = cmd.output() {
                    let text = String::from_utf8_lossy(&out.stdout).to_string()
                        + &String::from_utf8_lossy(&out.stderr);
                    if let Some(line) = text
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("spoofdpi "))
                    {
                        return line.trim().to_string();
                    }
                }
            }
            format!("SpoofDPI {ENGINE_VERSION} (ikili doğrulanamadı)")
        })
        .clone()
}

static PROCESS_JOB: AtomicUsize = AtomicUsize::new(0);

/// Assigns the current process to an anonymous Win32 Job Object with
/// `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Child processes (`spoofdpi.exe`) inherit
/// the job and are terminated automatically by Windows even if LD FDPI crashes or
/// is killed from Task Manager.
#[cfg(target_os = "windows")]
pub fn bind_process_job_kill_on_close() -> bool {
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    if PROCESS_JOB.load(Ordering::SeqCst) != 0 {
        return true;
    }

    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return false;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok_info = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok_info == 0 || AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
            let _ = windows_sys::Win32::Foundation::CloseHandle(job);
            return false;
        }
        PROCESS_JOB.store(job as usize, Ordering::SeqCst);
        true
    }
}

#[cfg(not(target_os = "windows"))]
pub fn bind_process_job_kill_on_close() -> bool {
    false
}

/// Clears `KILL_ON_JOB_CLOSE` before launching an external updater installer so
/// the installer survives when LD FDPI exits.
#[cfg(target_os = "windows")]
pub fn disarm_process_job() {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };

    let raw = PROCESS_JOB.load(Ordering::SeqCst);
    if raw == 0 {
        return;
    }
    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = 0;
        let _ = SetInformationJobObject(
            raw as HANDLE,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn disarm_process_job() {}

/// Re-arms `KILL_ON_JOB_CLOSE` after an aborted/empty update check.
#[cfg(target_os = "windows")]
pub fn rearm_process_job() {
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::JobObjects::{
        JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let raw = PROCESS_JOB.load(Ordering::SeqCst);
    if raw == 0 {
        let _ = bind_process_job_kill_on_close();
        return;
    }
    unsafe {
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let _ = SetInformationJobObject(
            raw as HANDLE,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn rearm_process_job() {}

fn normalize_path_prefix(path: &Path) -> String {
    path.to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .replace('/', "\\")
        .to_ascii_lowercase()
}

/// Kills orphaned engine processes belonging to the current Windows session and
/// this installation's directories only (`CreateToolhelp32Snapshot` +
/// `ProcessIdToSessionId` + `QueryFullProcessImageNameW`).
#[cfg(target_os = "windows")]
pub fn hunt_zombie_processes() -> usize {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    let own_pid = std::process::id();
    let mut own_session: u32 = 0;
    if unsafe { ProcessIdToSessionId(own_pid, &mut own_session) } == 0 {
        return 0;
    }
    let allowed_dirs: Vec<String> = [exe_dir(), Some(app_data_dir())]
        .into_iter()
        .flatten()
        .map(|d| {
            let mut norm = normalize_path_prefix(&d);
            if !norm.ends_with('\\') {
                norm.push('\\');
            }
            norm
        })
        .collect();
    if allowed_dirs.is_empty() {
        return 0;
    }

    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return 0;
    }

    let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    let mut killed = 0usize;

    unsafe {
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let pid = entry.th32ProcessID;
                if pid != 0 && pid != own_pid {
                    let end = entry
                        .szExeFile
                        .iter()
                        .position(|c| *c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase();
                    if exe_name.contains("spoofdpi") {
                        let mut sess: u32 = 0;
                        if ProcessIdToSessionId(pid, &mut sess) != 0 && sess == own_session {
                            let handle = OpenProcess(
                                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
                                0,
                                pid,
                            );
                            if !handle.is_null() {
                                let mut buf = [0u16; 1024];
                                let mut len = buf.len() as u32;
                                if QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) != 0
                                {
                                    let full = normalize_path_prefix(Path::new(
                                        &String::from_utf16_lossy(&buf[..len as usize]),
                                    ));
                                    if allowed_dirs.iter().any(|dir| full.starts_with(dir))
                                        && TerminateProcess(handle, 1) != 0
                                    {
                                        let _ = WaitForSingleObject(handle, 2000);
                                        killed += 1;
                                    }
                                }
                                let _ = CloseHandle(handle);
                            }
                        }
                    }
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }

    killed
}

#[cfg(not(target_os = "windows"))]
pub fn hunt_zombie_processes() -> usize {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let own = std::process::id();
    let allowed_dirs: Vec<PathBuf> = [exe_dir(), Some(app_data_dir())]
        .into_iter()
        .flatten()
        .collect();
    let mut killed = 0usize;

    for (pid, process) in sys.processes() {
        if pid.as_u32() == own {
            continue;
        }
        let name = process.name().to_string_lossy().to_lowercase();
        if !name.contains("spoofdpi") {
            continue;
        }
        let Some(exe) = process.exe() else {
            continue;
        };
        if exe.as_os_str().is_empty() || !allowed_dirs.iter().any(|dir| exe.starts_with(dir)) {
            continue;
        }
        if process.kill() {
            killed += 1;
        }
    }
    killed
}

/// True when nothing is listening on the port.
///
/// LAN off => bind to loopback only, so the probe can never create a public
/// listener and matches the actual (loopback) engine binding.
pub fn port_is_free(port: u16, lan: bool) -> bool {
    let address = if lan { ("0.0.0.0", port) } else { ("127.0.0.1", port) };
    match TcpListener::bind(address) {
        Ok(listener) => {
            drop(listener);
            true
        }
        Err(_) => false,
    }
}

fn verify_sidecar_for_spawn() -> Result<PathBuf, String> {
    let path = resolve_sidecar()?;
    let integrity = sha256_file(&path)?;
    if integrity != SIDECAR_SHA256 {
        return Err(format!(
            "GÜVENLİK HATASI: Motor başlatılmadan hemen önce SHA-256 doğrulaması başarısız \
             oldu ({}). Süreç başlatılmadı.",
            path.display()
        ));
    }
    Ok(path)
}

fn spawn_verified_sidecar(
    path: PathBuf,
    args: Vec<String>,
    new_process_group: bool,
) -> Result<(Child, PathBuf, Vec<String>), String> {
    let log_path = engine_log_path();
    let log = File::create(&log_path)
        .map_err(|e| format!("Motor log dosyası oluşturulamadı ({}): {e}", log_path.display()))?;
    let log_err = log
        .try_clone()
        .map_err(|e| format!("Motor log dosyası çoğaltılamadı: {e}"))?;

    let mut cmd = Command::new(&path);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        let flags = if new_process_group {
            CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP
        } else {
            CREATE_NO_WINDOW
        };
        cmd.creation_flags(flags);
    }
    #[cfg(not(target_os = "windows"))]
    let _ = new_process_group;

    let child = cmd.spawn().map_err(|e| {
        format!(
            "SpoofDPI başlatılamadı.\nYol: {}\nArgümanlar: {}\nHata: {e}",
            path.display(),
            args.join(" ")
        )
    })?;

    // One notch above normal: keeps proxy packets responsive under CPU load.
    set_above_normal_priority(child.id());

    Ok((child, path, args))
}

/// Spawns the HTTP proxy sidecar with a hidden console and its own log file.
///
/// The SHA-256 pin is checked again immediately before `spawn` (the path was
/// already verified by `resolve_sidecar`) to narrow the replacement window.
pub fn spawn_sidecar(cfg: &EngineConfig) -> Result<(Child, PathBuf, Vec<String>), String> {
    let path = verify_sidecar_for_spawn()?;
    let args = build_spoofdpi_args(cfg);
    spawn_verified_sidecar(path, args, false)
}

/// Spawns the Wintun TUN sidecar for Oyun Modu (`--app-mode tun --auto-configure-network`)
/// inside its own process group so graceful shutdown can send `CTRL_BREAK_EVENT`.
pub fn spawn_sidecar_tun(cfg: &EngineConfig) -> Result<(Child, PathBuf, Vec<String>), String> {
    let path = verify_sidecar_for_spawn()?;
    let args = build_spoofdpi_tun_args(cfg);
    spawn_verified_sidecar(path, args, true)
}

/// Waits until the Wintun TUN engine creates `ld-fdpi-tun.state.ready` (after `ApplyJobs`)
/// without exiting.
pub fn wait_until_tun_ready(timeout: Duration, child: &mut Child) -> Result<u64, String> {
    let started = Instant::now();
    let ready_file = crate::wintun::tun_ready_path();

    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let log = tail_engine_log(6);
            return Err(format!(
                "Wintun TUN motoru erken kapandı ({status}). {}",
                if log.is_empty() { "Günlük boş." } else { &log }
            ));
        }
        if ready_file.is_file() {
            return Ok(started.elapsed().as_millis() as u64);
        }
        if started.elapsed() >= timeout {
            let log = tail_engine_log(6);
            return Err(format!(
                "Wintun TUN adaptörü {} saniye içinde hazır olmadı. {}",
                timeout.as_secs(),
                if log.is_empty() { "Günlük boş." } else { &log }
            ));
        }
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// A real local socket probe (not just a PID check) used by the supervisor.
pub fn probe_local_port(port: u16) -> bool {
    TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], port)),
        Duration::from_millis(500),
    )
    .is_ok()
}

/// `ABOVE_NORMAL_PRIORITY_CLASS` for the sidecar (reduces jitter under load).
#[cfg(target_os = "windows")]
pub fn set_above_normal_priority(pid: u32) {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS, PROCESS_SET_INFORMATION,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if !handle.is_null() {
            let _ = SetPriorityClass(handle, ABOVE_NORMAL_PRIORITY_CLASS);
            let _ = windows_sys::Win32::Foundation::CloseHandle(handle);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_above_normal_priority(_pid: u32) {}

fn tail_engine_log(max_lines: usize) -> String {
    let raw = fs::read_to_string(engine_log_path()).unwrap_or_default();
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].join(" | ")
}

/// Waits until the engine is actually listening *and* still alive.
/// Detects the "wrong flag / port busy" crash instead of blindly reporting success.
pub fn wait_until_listening(
    port: u16,
    timeout: Duration,
    child: &mut Child,
) -> Result<u64, String> {
    let started = Instant::now();
    let addr = SocketAddr::from(([127, 0, 0, 1], port));

    loop {
        if let Ok(Some(status)) = child.try_wait() {
            let log = tail_engine_log(6);
            return Err(format!(
                "SpoofDPI başlatıldıktan hemen sonra kapandı (çıkış kodu {:?}).\n\
                 Port {} kullanımda olabilir veya motor argümanları reddetti.\nMotor logu: {}",
                status.code(),
                port,
                if log.is_empty() { "(boş)" } else { &log }
            ));
        }

        if TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok() {
            return Ok(started.elapsed().as_millis() as u64);
        }

        if started.elapsed() > timeout {
            let log = tail_engine_log(6);
            return Err(format!(
                "SpoofDPI {} saniye içinde {} portunu dinlemeye başlamadı.\nMotor logu: {}",
                timeout.as_secs(),
                port,
                if log.is_empty() { "(boş)" } else { &log }
            ));
        }

        std::thread::sleep(Duration::from_millis(100));
    }
}

fn read_http_head(stream: &mut TcpStream, max: usize) -> Result<String, String> {
    let mut buf = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while buf.len() < max {
        match stream.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                buf.push(byte[0]);
                if buf.len() >= 4 && &buf[buf.len() - 4..] == b"\r\n\r\n" {
                    break;
                }
            }
            Err(e) => return Err(format!("Proxy yanıtı okunamadı: {e}")),
        }
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

/// Connects to the local proxy, performs a CONNECT handshake and a full TLS
/// handshake (SChannel, certificate validated). Returns `(connect_ok, tls_ok, ms, detail)`.
pub fn probe_host_through_proxy(
    proxy_port: u16,
    host: &str,
    timeout: Duration,
) -> (bool, bool, u64, String) {
    let started = Instant::now();
    let addr = SocketAddr::from(([127, 0, 0, 1], proxy_port));
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(s) => s,
        Err(e) => {
            return (
                false,
                false,
                0,
                format!("Yerel proxy {proxy_port} portunda kabul etmiyor: {e}"),
            )
        }
    };

    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));

    let request = format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n");
    if let Err(e) = stream.write_all(request.as_bytes()) {
        return (false, false, 0, format!("CONNECT isteği yazılamadı: {e}"));
    }

    let head = match read_http_head(&mut stream, 1024) {
        Ok(h) => h,
        Err(e) => return (false, false, 0, e),
    };
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        let line = head.lines().next().unwrap_or("(boş yanıt)").trim().to_string();
        return (
            false,
            false,
            0,
            format!("Proxy {host}:443 için tünel açmadı: {line}"),
        );
    }
    let connect_ms = started.elapsed().as_millis() as u64;

    // Full TLS handshake through the tunnel using Windows SChannel. This validates
    // the certificate chain and proves the fragmented ClientHello is relayed intact.
    let tls_started = Instant::now();
    let connector = match native_tls::TlsConnector::builder().build() {
        Ok(c) => c,
        Err(e) => {
            return (
                true,
                false,
                connect_ms,
                format!("{host}: TLS istemcisi kurulamadı: {e}"),
            )
        }
    };

    match connector.connect(host, stream) {
        Ok(mut tls) => {
            let request = format!(
                "HEAD / HTTP/1.1\r\nHost: {host}\r\nUser-Agent: LD-FDPI-HealthCheck\r\nConnection: close\r\n\r\n"
            );
            let _ = tls.write_all(request.as_bytes());
            let mut buf = [0u8; 128];
            let n = tls.read(&mut buf).unwrap_or(0);
            let status = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or("(HTTP yanıtı yok)")
                .trim()
                .to_string();
            let tls_ms = tls_started.elapsed().as_millis() as u64;
            let ok = status.starts_with("HTTP/");
            (
                true,
                ok,
                connect_ms + tls_ms,
                format!("{host}: TLS el sıkışması tamam — {status}"),
            )
        }
        Err(e) => {
            let tls_ms = tls_started.elapsed().as_millis() as u64;
            (
                true,
                false,
                connect_ms + tls_ms,
                format!("{host}: TLS el sıkışması başarısız: {e} — DPI engelliyor olabilir"),
            )
        }
    }
}

/// Measures only the local proxy TCP + CONNECT phase (no TLS). Used to split
/// the UI's "proxy ms" into CONNECT and TLS components without pretending that
/// the direct 1.1.1.1 path is proxy latency.
fn probe_proxy_connect(
    proxy_port: u16,
    host: &str,
    timeout: Duration,
) -> (bool, u64, String) {
    let started = Instant::now();
    let addr = SocketAddr::from(([127, 0, 0, 1], proxy_port));
    let mut stream = match TcpStream::connect_timeout(&addr, timeout) {
        Ok(stream) => stream,
        Err(error) => {
            return (
                false,
                0,
                format!("Yerel proxy {proxy_port} portunda kabul etmiyor: {error}"),
            )
        }
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let request = format!("CONNECT {host}:443 HTTP/1.1\r\nHost: {host}:443\r\n\r\n");
    if let Err(error) = stream.write_all(request.as_bytes()) {
        return (false, 0, format!("CONNECT isteği yazılamadı: {error}"));
    }
    let head = match read_http_head(&mut stream, 1024) {
        Ok(head) => head,
        Err(error) => return (false, 0, error),
    };
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        let line = head.lines().next().unwrap_or("(boş yanıt)").trim().to_string();
        return (false, 0, format!("Proxy {host}:443 için tünel açmadı: {line}"));
    }
    (
        true,
        started.elapsed().as_millis() as u64,
        format!("CONNECT {host}:443 tamam"),
    )
}

/// A freshly spawned engine can answer the very first CONNECT with 502 while its
/// DoH resolver warms up. Retry once before declaring the tunnel broken.
fn probe_with_retry(
    proxy_port: u16,
    host: &str,
    timeout: Duration,
) -> (bool, bool, u64, String) {
    let first = probe_host_through_proxy(proxy_port, host, timeout);
    if first.1 {
        return first;
    }
    std::thread::sleep(Duration::from_millis(350));
    let second = probe_host_through_proxy(proxy_port, host, timeout);
    if second.1 {
        second
    } else {
        first
    }
}

/// TCP handshake latency to a literal IP. This is the UI's "ping" value: it
/// measures the network path, not the local proxy CONNECT time.
pub fn tcp_latency(host: &str, port: u16) -> Option<u64> {
    let addr: SocketAddr = format!("{host}:{port}").parse().ok()?;
    let started = Instant::now();
    TcpStream::connect_timeout(&addr, Duration::from_millis(1200))
        .ok()
        .map(|_| started.elapsed().as_millis() as u64)
}

/// Measures direct internet TCP connect RTT bypassing any local proxy:
/// primary `1.1.1.1:443`, fallback `8.8.8.8:443`. Zero PowerShell.
pub fn measure_direct_internet_rtt() -> Option<(u64, &'static str)> {
    if let Some(ms) = tcp_latency("1.1.1.1", 443) {
        return Some((ms.max(1), "1.1.1.1"));
    }
    if let Some(ms) = tcp_latency("8.8.8.8", 443) {
        return Some((ms.max(1), "8.8.8.8"));
    }
    None
}

/// ICMP echo to check direct physical-path reachability.
#[cfg(windows)]
pub fn icmp_ping(host: &str, timeout_ms: u32) -> bool {
    use std::net::Ipv4Addr;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    };

    let Ok(ip) = host.parse::<Ipv4Addr>() else {
        return false;
    };
    let handle: HANDLE = unsafe { IcmpCreateFile() };
    if handle == INVALID_HANDLE_VALUE {
        return false;
    }
    let request = [0u8; 32];
    let mut reply = [0u8; 1024];
    let sent = unsafe {
        IcmpSendEcho(
            handle,
            u32::from_be_bytes(ip.octets()),
            request.as_ptr().cast(),
            request.len() as u16,
            std::ptr::null(),
            reply.as_mut_ptr().cast(),
            reply.len() as u32,
            timeout_ms,
        )
    };
    unsafe { IcmpCloseHandle(handle) };
    sent > 0
}

#[cfg(not(windows))]
pub fn icmp_ping(_host: &str, _timeout_ms: u32) -> bool {
    false
}

/// Direct UDP DNS probe used by diagnostics to test whether port 53 responds.
pub fn dns_probe(server: &str, timeout_ms: u64) -> bool {
    use std::net::UdpSocket;
    let Ok(addr) = format!("{server}:53").parse::<SocketAddr>() else {
        return false;
    };
    let Ok(socket) = UdpSocket::bind("0.0.0.0:0") else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = socket.set_write_timeout(Some(Duration::from_millis(timeout_ms)));
    let _ = socket.connect(addr);
    // Minimal DNS A query for example.com.
    let query: [u8; 29] = [
        0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x07, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 0x03, b'c', b'o', b'm',
        0x00, 0x00, 0x01, 0x00, 0x01,
    ];
    if socket.send(&query).is_err() {
        return false;
    }
    let mut reply = [0u8; 512];
    matches!(socket.recv(&mut reply), Ok(size) if size > 12)
}

/// Probes the host the app exists for (Discord) plus a neutral control host.
pub fn probe_connectivity(proxy_port: u16) -> ProbeSummary {
    let (proxy_ok, discord_ok, connect_ms, discord_detail) =
        probe_with_retry(proxy_port, "discord.com", Duration::from_secs(6));
    let (_, web_ok, _, web_detail) = if proxy_ok {
        probe_with_retry(proxy_port, "example.com", Duration::from_secs(5))
    } else {
        (false, false, 0, String::new())
    };

    // Use direct 1.1.1.1 TCP handshake for the network-path number, and split
    // the proxy total into CONNECT and TLS instead of reusing one ambiguous ms.
    let network_ms = if proxy_ok {
        tcp_latency("1.1.1.1", 443).unwrap_or(0)
    } else {
        0
    };
    let (connect_ok, proxy_connect_ms, _connect_detail) = if proxy_ok {
        probe_proxy_connect(proxy_port, "discord.com", Duration::from_secs(6))
    } else {
        (false, 0, String::new())
    };
    let proxy_tls_ms = if proxy_ok && connect_ok {
        connect_ms.saturating_sub(proxy_connect_ms)
    } else {
        0
    };
    let detail = if discord_ok {
        discord_detail
    } else if web_ok {
        format!("{discord_detail} | Kontrol: {web_detail}")
    } else {
        format!("{discord_detail} | Kontrol: {web_detail}")
    };

    ProbeSummary {
        proxy_ok,
        discord_ok,
        web_ok,
        network_ms,
        proxy_connect_ms,
        proxy_tls_ms,
        proxy_total_ms: connect_ms,
        connect_ms,
        tls_ms: proxy_tls_ms,
        detail,
    }
}

/// Fast, single-attempt health probe used by the supervisor (never blocks for 25s).
pub fn probe_health_fast(proxy_port: u16) -> bool {
    let (_, discord_tls, _, _) =
        probe_host_through_proxy(proxy_port, "discord.com", Duration::from_secs(4));
    if discord_tls {
        return true;
    }
    let (_, web_tls, _, _) =
        probe_host_through_proxy(proxy_port, "example.com", Duration::from_secs(3));
    web_tls
}

/// Fast single-host probe used during 3-profile selection so failed profiles fail fast.
pub fn probe_discord_fast(proxy_port: u16) -> ProbeSummary {
    // Give SpoofDPI 1.5.3 `--https-auto` ladder up to 8s on the initial probe so
    // blackhole DPI reaches rung 3 (chunk-1) before timing out.
    let first = probe_host_through_proxy(proxy_port, "discord.com", Duration::from_secs(8));
    let (proxy_ok, discord_ok, connect_ms, detail) = if first.1 {
        first
    } else {
        std::thread::sleep(Duration::from_millis(250));
        let second = probe_host_through_proxy(proxy_port, "discord.com", Duration::from_secs(6));
        if second.1 {
            second
        } else {
            first
        }
    };
    let network_ms = if proxy_ok {
        tcp_latency("1.1.1.1", 443).unwrap_or(0)
    } else {
        0
    };
    ProbeSummary {
        proxy_ok,
        discord_ok,
        web_ok: discord_ok,
        network_ms,
        proxy_connect_ms: connect_ms,
        proxy_tls_ms: 0,
        proxy_total_ms: connect_ms,
        connect_ms,
        tls_ms: 0,
        detail,
    }
}

#[cfg(target_os = "windows")]
fn probe_direct_https(url: &str, timeout_secs: &str) -> (bool, u64, String) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Ok(curl) = system32_binary("curl.exe") else {
        return (false, 0, "System32 curl.exe bulunamadı".to_string());
    };
    let started = Instant::now();
    let Ok(output) = Command::new(curl)
        .args([
            "-4",
            "--noproxy",
            "*",
            "-sS",
            "-I",
            "--max-time",
            timeout_secs,
            url,
        ])
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return (false, 0, format!("{url} doğrudan sorgusu çalıştırılamadı"));
    };
    let elapsed = started.elapsed().as_millis() as u64;
    if output.status.success() {
        (true, elapsed, format!("TUN {url} yanıtı {elapsed} ms"))
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        (false, elapsed, format!("TUN {url} başarısız ({elapsed} ms): {stderr}"))
    }
}

#[cfg(not(target_os = "windows"))]
fn probe_direct_https(_url: &str, _timeout_secs: &str) -> (bool, u64, String) {
    (false, 0, "TUN yalnızca Windows'ta desteklenir.".to_string())
}

/// Probes direct connectivity through the Wintun TUN adapter (`LD-TUN`) without proxy.
pub fn probe_tun_connectivity() -> ProbeSummary {
    let mut discord = probe_direct_https("https://discord.com", "5");
    for wait_ms in [600u64, 1200u64] {
        if discord.0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(wait_ms));
        // Flush Windows Dnscache before retrying: if the first probe ran before
        // Windows bound LD-TUN's DNS servers, Dnscache stores a negative cache
        // entry for discord.com that would otherwise fail every retry instantly.
        let _ = flush_dns_cache();
        let retry = probe_direct_https("https://discord.com", "5");
        if retry.0 {
            discord = retry;
            break;
        }
        discord = retry;
    }

    let mut web = probe_direct_https("https://example.com", "4");
    if !web.0 {
        std::thread::sleep(Duration::from_millis(500));
        let _ = flush_dns_cache();
        web = probe_direct_https("https://example.com", "4");
    }

    // If example.com succeeded (proving TUN + DoH are live), flush any stale
    // negative DNS cache entry and give discord.com one final clean attempt.
    if web.0 && !discord.0 {
        let _ = flush_dns_cache();
        std::thread::sleep(Duration::from_millis(300));
        let retry = probe_direct_https("https://discord.com", "5");
        if retry.0 {
            discord = retry;
        } else {
            discord = retry;
        }
    }
    let network_ms = tcp_latency("1.1.1.1", 443).unwrap_or(0);
    let ok_any = discord.0 || web.0;
    let detail = if discord.0 {
        discord.2
    } else {
        format!("{} | Kontrol: {}", discord.2, web.2)
    };

    ProbeSummary {
        proxy_ok: ok_any,
        discord_ok: discord.0,
        web_ok: web.0,
        network_ms,
        proxy_connect_ms: discord.1,
        proxy_tls_ms: 0,
        proxy_total_ms: discord.1,
        connect_ms: discord.1,
        tls_ms: 0,
        detail,
    }
}

/// Median of 3 parallel TCP:443 handshakes to a DoH endpoint.
fn probe_median(ip: &str) -> Option<u64> {
    let mut handles = Vec::with_capacity(3);
    for _ in 0..3 {
        let ip = ip.to_string();
        handles.push(std::thread::spawn(move || {
            let addr: SocketAddr = format!("{ip}:443").parse().ok()?;
            let start = Instant::now();
            TcpStream::connect_timeout(&addr, Duration::from_millis(700))
                .ok()
                .map(|_| start.elapsed().as_millis() as u64)
        }));
    }
    let mut values: Vec<u64> = handles
        .into_iter()
        .filter_map(|handle| handle.join().ok().flatten())
        .collect();
    if values.len() < 2 {
        return None;
    }
    values.sort_unstable();
    Some(values[values.len() / 2])
}

static DOH_CACHE: Mutex<Option<(DohSelection, Instant)>> = Mutex::new(None);

/// Clears the Smart-DoH selection cache so the next connection or heal re-measures.
pub fn invalidate_doh_cache() {
    let mut guard = DOH_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = None;
}

/// Fast physical-network check against known DoH endpoints (TCP/443, 700 ms).
pub fn physical_network_up() -> bool {
    supported_doh_providers().iter().any(|(_, _, ip)| {
        let Ok(addr) = format!("{ip}:443").parse::<SocketAddr>() else {
            return false;
        };
        TcpStream::connect_timeout(&addr, Duration::from_millis(700)).is_ok()
    })
}

/// Parallel Smart-DoH selection (3 handshakes per provider, median latency,
/// 10-minute cache). Only the fixed, IP-certificate-valid providers are eligible.
pub fn select_fastest_doh() -> Option<DohSelection> {
    {
        let guard = DOH_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((selection, at)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(600) {
                return Some(selection.clone());
            }
        }
    }

    let mut handles = Vec::new();
    for (id, _name, ip) in supported_doh_providers() {
        let id = id.to_string();
        let ip = ip.to_string();
        handles.push(std::thread::spawn(move || {
            probe_median(&ip).map(|median_ms| DohSelection {
                id,
                ipv4: ip,
                median_ms,
            })
        }));
    }

    let mut results: Vec<DohSelection> = handles
        .into_iter()
        .filter_map(|handle| handle.join().ok().flatten())
        .collect();
    results.sort_by_key(|selection| selection.median_ms);
    let best = results.into_iter().next();

    if let Some(selection) = &best {
        let mut guard = DOH_CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some((selection.clone(), Instant::now()));
    }
    best
}

/// Median-latency benchmark for the UI's "pick fastest" button.
pub fn benchmark_all_doh_resolvers() -> Vec<ResolverBenchmark> {
    let mut handles = Vec::new();
    for (id, name, ip) in supported_doh_providers() {
        handles.push(std::thread::spawn(move || {
            let median = probe_median(ip);
            ResolverBenchmark {
                id: id.to_string(),
                name: format!("{name} ({ip})"),
                ipv4: ip.to_string(),
                reachable: median.is_some(),
                latency_ms: median.unwrap_or(9999),
            }
        }));
    }

    let mut results: Vec<ResolverBenchmark> = handles
        .into_iter()
        .filter_map(|handle| handle.join().ok())
        .collect();
    results.sort_by_key(|benchmark| benchmark.latency_ms);
    results
}

const VIRTUAL_ADAPTER_KEYWORDS: &[&str] = &[
    "vmware",
    "vmnet",
    "virtualbox",
    "vbox",
    "docker",
    "vethernet",
    "wsl",
    "hyper-v",
    "hamachi",
    "radmin",
    "zerotier",
    "tailscale",
    "wireguard",
    "wintun",
    "bypaxtun",
    "ld-tun",
    "loopback",
    "teredo",
    "isatap",
    "nordlynx",
    "proton",
    "cloudflare",
    "warp",
    "tap-windows",
    "openvpn",
    "npcap",
    "bluetooth",
    "veth",
    "br-",
    "tun",
    "tap",
    "vpn",
];

pub fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    VIRTUAL_ADAPTER_KEYWORDS
        .iter()
        .any(|kw| lower.contains(kw))
}

pub fn is_virtual_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    ip.is_loopback()
        || ip.is_link_local()
        || ip.is_unspecified()
        || (a == 192 && b == 168) && ip.octets()[2] == 56
        || (a == 172 && b == 17)
        || (a == 100 && (64..=127).contains(&b))
        || a == 25
}

fn is_rfc1918_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

static LAN_IP_CACHE: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// Clears the 30s LAN IP cache (called immediately on OS resume / power event).
pub fn invalidate_lan_ip_cache() {
    let mut guard = LAN_IP_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = None;
}

/// Local physical LAN IPv4 used for LAN sharing, filtering out virtual adapters
/// (VMware, VirtualBox, Docker, WSL, Hyper-V, VPNs, Wintun) and caching for 30s.
pub fn detect_lan_ip() -> String {
    {
        let guard = LAN_IP_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((ip, at)) = guard.as_ref() {
            if at.elapsed() < Duration::from_secs(30) {
                return ip.clone();
            }
        }
    }

    let chosen = if let Ok(ifaces) = local_ip_address::list_afinet_netifas() {
        let mut rfc1918_pick = None;
        let mut general_pick = None;

        for (name, addr) in &ifaces {
            let IpAddr::V4(v4) = addr else {
                continue;
            };
            if is_virtual_adapter_name(name) || is_virtual_ipv4(*v4) {
                continue;
            }
            if is_rfc1918_ipv4(*v4) && rfc1918_pick.is_none() {
                rfc1918_pick = Some(v4.to_string());
                break;
            }
            if general_pick.is_none() {
                general_pick = Some(v4.to_string());
            }
        }

        rfc1918_pick
            .or(general_pick)
            .or_else(|| match local_ip_address::local_ip() {
                Ok(IpAddr::V4(v4)) if !v4.is_loopback() && !v4.is_link_local() => {
                    Some(v4.to_string())
                }
                _ => None,
            })
            .unwrap_or_else(|| "127.0.0.1".to_string())
    } else {
        match local_ip_address::local_ip() {
            Ok(IpAddr::V4(v4)) if !v4.is_loopback() => v4.to_string(),
            Ok(ip) => ip.to_string(),
            Err(_) => "127.0.0.1".to_string(),
        }
    };

    let mut guard = LAN_IP_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = Some((chosen.clone(), Instant::now()));
    chosen
}

#[cfg(target_os = "windows")]
pub fn flush_dns_cache() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let Ok(ipconfig) = system32_binary("ipconfig.exe") else {
        return false;
    };
    Command::new(ipconfig)
        .args(["/flushdns"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(target_os = "windows"))]
pub fn flush_dns_cache() -> bool {
    false
}

/// `netsh` rules scoped by `remoteip=localsubnet` and `program=` path.
pub fn configure_lan_firewall_rule(enable: bool, proxy_port: u16, pac_port: u16) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let netsh = match system32_binary("netsh.exe") {
            Ok(path) => path,
            Err(_) => return false,
        };

        for rule_name in ["LD_FDPI_LAN_Share", "LD_FDPI_LAN_Proxy", "LD_FDPI_LAN_PAC"] {
            let _ = Command::new(&netsh)
                .args([
                    "advfirewall",
                    "firewall",
                    "delete",
                    "rule",
                    &format!("name={rule_name}"),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        if !enable {
            return true;
        }

        let mut all_ok = true;
        if let Ok(sidecar_path) = resolve_sidecar() {
            let prog = format!("program={}", sidecar_path.display());
            let lport = format!("localport={proxy_port}");
            let ok = Command::new(&netsh)
                .args([
                    "advfirewall",
                    "firewall",
                    "add",
                    "rule",
                    "name=LD_FDPI_LAN_Proxy",
                    "dir=in",
                    "action=allow",
                    "protocol=TCP",
                    &lport,
                    &prog,
                    "remoteip=localsubnet",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            all_ok &= ok;
        } else {
            all_ok = false;
        }

        if let Ok(exe_path) = std::env::current_exe() {
            let prog = format!("program={}", exe_path.display());
            let lport = format!("localport={pac_port}");
            let ok = Command::new(&netsh)
                .args([
                    "advfirewall",
                    "firewall",
                    "add",
                    "rule",
                    "name=LD_FDPI_LAN_PAC",
                    "dir=in",
                    "action=allow",
                    "protocol=TCP",
                    &lport,
                    &prog,
                    "remoteip=localsubnet",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            all_ok &= ok;
        } else {
            all_ok = false;
        }

        all_ok
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (enable, proxy_port, pac_port);
        false
    }
}

/// Terminates a child process and reaps it (avoids Windows zombie handles).
pub fn terminate_child(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Gracefully stops a Wintun TUN child via `CTRL_BREAK_EVENT` so Go can run
/// `defer netutil.ResetJobs`, falling back to `terminate_child` after 1.5s.
#[cfg(target_os = "windows")]
pub fn terminate_tun_child(mut child: Child) {
    use windows_sys::Win32::System::Console::{GenerateConsoleCtrlEvent, CTRL_BREAK_EVENT};
    let pid = child.id();
    let signalled = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, pid) != 0 };
    if signalled {
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    terminate_child(child);
}

#[cfg(not(target_os = "windows"))]
pub fn terminate_tun_child(child: Child) {
    terminate_child(child);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn filters_virtual_adapters_and_ips() {
        assert!(is_virtual_adapter_name("vEthernet (WSL)"));
        assert!(is_virtual_adapter_name("VMware Network Adapter VMnet8"));
        assert!(is_virtual_adapter_name("BypaxTUN"));
        assert!(is_virtual_adapter_name("LD-TUN"));
        assert!(!is_virtual_adapter_name("Wi-Fi"));
        assert!(!is_virtual_adapter_name("Ethernet"));

        assert!(is_virtual_ipv4(Ipv4Addr::new(192, 168, 56, 1)));
        assert!(is_virtual_ipv4(Ipv4Addr::new(172, 17, 0, 1)));
        assert!(is_virtual_ipv4(Ipv4Addr::new(169, 254, 10, 5)));
        assert!(!is_virtual_ipv4(Ipv4Addr::new(192, 168, 1, 42)));
        assert!(!is_virtual_ipv4(Ipv4Addr::new(10, 0, 0, 15)));
    }

    #[test]
    fn spoofdpi_153_args_match_contract() {
        let cfg = EngineConfig {
            proxy_port: 18080,
            bypass_mode: 1,
            chunk_size: 8,
            doh_provider: "cloudflare".to_string(),
            lan_sharing: false,
            ..EngineConfig::default()
        };
        assert_eq!(
            build_spoofdpi_args(&cfg),
            vec![
                "--clean",
                "--no-tui",
                "--silent",
                "--listen-addr",
                "127.0.0.1:18080",
                "--dns-mode",
                "doh",
                "--dns-https-url",
                "https://1.1.1.1/dns-query",
                "--dns-cache",
                "--dns-qtype",
                "ipv4",
                "--https-auto",
                "--https-split-mode",
                "chunk",
                "--https-chunk-size",
                "8",
                "--timeout",
                "8000",
            ]
        );
        let strong_cfg = EngineConfig {
            bypass_mode: 2,
            ..cfg.clone()
        };
        let strong_args = build_spoofdpi_args(&strong_cfg);
        assert!(!strong_args.iter().any(|a| a == "--https-auto"));
        assert!(strong_args.windows(2).any(|w| w == ["--https-chunk-size", "1"]));

        let turbo_cfg = EngineConfig {
            bypass_mode: 0,
            ..cfg.clone()
        };
        let turbo_args = build_spoofdpi_args(&turbo_cfg);
        assert!(!turbo_args.iter().any(|a| a == "--https-auto"));
        assert!(turbo_args.windows(2).any(|w| w == ["--https-split-mode", "sni"]));

        let tun_args = build_spoofdpi_tun_args(&cfg);
        assert!(tun_args.windows(2).any(|w| w == ["--app-mode", "tun"]));
        assert!(tun_args.iter().any(|a| a == "--auto-configure-network"));
        assert!(tun_args.windows(2).any(|w| w == ["--udp-idle-timeout", "60000"]));
        assert!(!tun_args.iter().any(|a| a == "--block-quic"));
        assert!(!tun_args.iter().any(|a| a == "--listen-addr"));

        let quic_tun_cfg = EngineConfig {
            quic_block: true,
            ..cfg.clone()
        };
        let quic_tun_args = build_spoofdpi_tun_args(&quic_tun_cfg);
        assert!(quic_tun_args.iter().any(|a| a == "--block-quic"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn isolated_job_object_can_configure_and_disarm() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };

        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            assert!(!job.is_null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            assert_ne!(
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ),
                0
            );
            info.BasicLimitInformation.LimitFlags = 0;
            assert_ne!(
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ),
                0
            );
            assert_ne!(CloseHandle(job), 0);
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn kill_on_close_job_terminates_assigned_child_when_closed() {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let Ok(ping) = system32_binary("PING.EXE") else {
            return;
        };
        let mut child = match Command::new(ping)
            .args(["-n", "20", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(c) => c,
            Err(_) => return,
        };

        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            assert!(!job.is_null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            assert_ne!(
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ),
                0
            );
            assert_ne!(AssignProcessToJobObject(job, child.as_raw_handle() as _), 0);
            assert_ne!(CloseHandle(job), 0);
        }

        let deadline = Instant::now() + Duration::from_secs(3);
        let exited = loop {
            match child.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                _ => break false,
            }
        };
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(exited, "Job handle closing must terminate assigned child");
    }
}
