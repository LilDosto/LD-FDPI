//! LD FDPI — SpoofDPI sidecar manager, process hygiene, and *real* connectivity probes.
//!
//! Ground truth (SpoofDPI v0.12.2, the last official Windows x64 build):
//!
//! ```text
//!   -listen-addr string   IP address to listen on (default "127.0.0.1")
//!   -listen-port uint     port number to listen on (default 8080)
//!   -dns-addr string      dns address (default "8.8.8.8")
//!   -dns-port uint        port number for dns (default 53)
//!   -enable-doh           enable 'dns-over-https'
//!   -window-size uint     chunk size (0 => legacy 1-byte SNI split)
//!   -timeout uint         dial timeout in ms (0 => none)
//!   -system-proxy         enable system-wide proxy (default TRUE)
//!   -silent               do not print banner
//!   -debug                verbose logs
//!   -pattern regex        only bypass matching hosts
//!   -dns-ipv4-only        resolve only A records
//!   -cache-shards uint    dns cache shards
//!   -v                    print version
//! ```
//!
//! The previous implementation passed `-addr` and `-port`, which do **not** exist:
//! the engine exits immediately with `flag provided but not defined: -addr` (exit code 2).
//! It also mapped Quad9 / OpenDNS to `https://<ip>/dns-query`, which returns 502
//! because those resolvers have no certificate for the bare IP, so DNS died.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use sysinfo::System;

/// Version of the bundled sidecar. Keep in sync with `scripts/download-sidecar.js`.
pub const ENGINE_VERSION: &str = "0.12.2";
/// SHA-256 of the official SpoofDPI 0.12.2 Windows x64 release asset.
/// The sidecar is **never** executed unless the on-disk file matches this pin.
pub const SIDECAR_SHA256: &str =
    "16a5c81265d908d31aaf9be69d577ec91588282ae5c366cc73e8bff878a3ea5e";
/// A real SpoofDPI build is ~6 MB. Anything smaller is a placeholder and must never be executed.
pub const MIN_SIDECAR_BYTES: u64 = 1_500_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EngineConfig {
    /// "normal" | "game" (game also routes WinHTTP, best effort).
    pub connection_mode: String,
    /// 0 = legacy SNI split, 1 = chunk split, 2 = aggressive small chunks.
    pub bypass_mode: u8,
    /// Chunk size in bytes (4 / 8 / 16 in the UI).
    pub chunk_size: u16,
    /// "cloudflare" | "google" | "adguard"
    pub doh_provider: String,
    pub lan_sharing: bool,
    pub proxy_port: u16,
    pub pac_port: u16,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            connection_mode: "normal".to_string(),
            bypass_mode: 1,
            chunk_size: 8,
            doh_provider: "cloudflare".to_string(),
            lan_sharing: false,
            proxy_port: 8080,
            pac_port: 8081,
        }
    }
}

impl EngineConfig {
    pub fn is_game_mode(&self) -> bool {
        self.connection_mode == "game"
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

/// Result of a real end-to-end probe performed *through* the local proxy.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProbeSummary {
    pub proxy_ok: bool,
    pub discord_ok: bool,
    pub web_ok: bool,
    pub connect_ms: u64,
    pub tls_ms: u64,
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

pub fn supported_doh_providers() -> [(&'static str, &'static str, &'static str); 3] {
    [
        ("cloudflare", "Cloudflare", "1.1.1.1"),
        ("google", "Google", "8.8.8.8"),
        ("adguard", "AdGuard", "94.140.14.14"),
    ]
}

/// `-window-size` mapping. 0 is SpoofDPI's "legacy" strategy: 1 byte, then the rest.
pub fn window_size_for(cfg: &EngineConfig) -> u16 {
    match cfg.bypass_mode {
        0 => 0,
        1 => cfg.chunk_size.clamp(1, 64),
        _ => cfg.chunk_size.min(4).max(1),
    }
}

/// Builds the exact argv SpoofDPI 0.12.2 understands.
///
/// `-enable-doh` is mandatory: plain port-53 DNS is never used, so the ISP cannot
/// poison or MITM the resolution. `-dns-port` is deliberately omitted (it only
/// applies to plain DNS).
pub fn build_spoofdpi_args(cfg: &EngineConfig) -> Vec<String> {
    let bind_addr = if cfg.lan_sharing { "0.0.0.0" } else { "127.0.0.1" };
    let dns_addr = doh_ipv4_for_provider(&cfg.doh_provider);

    vec![
        "-listen-addr".to_string(),
        bind_addr.to_string(),
        "-listen-port".to_string(),
        cfg.proxy_port.to_string(),
        "-dns-addr".to_string(),
        dns_addr.to_string(),
        "-enable-doh".to_string(),
        "-system-proxy=false".to_string(), // LD FDPI owns the registry + WinInet refresh
        "-window-size".to_string(),
        window_size_for(cfg).to_string(),
        "-silent".to_string(),
    ]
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

pub fn engine_log_path() -> PathBuf {
    app_data_dir().join("spoofdpi.log")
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
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    push(manifest.join("binaries").join("spoofdpi-x86_64-pc-windows-gnu.exe"));
    push(manifest.join("binaries").join("spoofdpi-x86_64-pc-windows-msvc.exe"));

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
                     Dosya değiştirilmiş olabilir. `npm run setup:sidecar` ile resmî ikiliyi geri yükleyin.",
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
         dosyası gerçek SpoofDPI 0.12.2 ikilisi olmalı (yaklaşık 6 MB).\n\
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
    report.push_str("Düzeltmek için: `npm run setup:sidecar`");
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
                    if let Some(line) = text.lines().find(|l| l.to_lowercase().contains("spoofdpi v")) {
                        return line.trim().to_string();
                    }
                }
            }
            format!("SpoofDPI {ENGINE_VERSION} (ikili doğrulanamadı)")
        })
        .clone()
}

/// Kills orphaned engine processes left behind by a crashed session or a hard kill.
pub fn hunt_zombie_processes() -> usize {
    let mut sys = System::new_all();
    sys.refresh_all();
    let own = std::process::id();
    let mut killed = 0usize;

    for (pid, process) in sys.processes() {
        if pid.as_u32() == own {
            continue;
        }
        let name = process.name().to_string_lossy().to_lowercase();
        if name.contains("spoofdpi") && process.kill() {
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

/// Spawns the sidecar with a hidden console and its own log file.
///
/// The SHA-256 pin is checked again immediately before `spawn` (the path was
/// already verified by `resolve_sidecar`) to narrow the replacement window.
pub fn spawn_sidecar(cfg: &EngineConfig) -> Result<(Child, PathBuf, Vec<String>), String> {
    let path = resolve_sidecar()?;
    let integrity = sha256_file(&path)?;
    if integrity != SIDECAR_SHA256 {
        return Err(format!(
            "GÜVENLİK HATASI: Motor başlatılmadan hemen önce SHA-256 doğrulaması başarısız \
             oldu ({}). Süreç başlatılmadı.",
            path.display()
        ));
    }
    let args = build_spoofdpi_args(cfg);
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
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let child = cmd.spawn().map_err(|e| {
        format!(
            "SpoofDPI başlatılamadı.\nYol: {}\nArgümanlar: {}\nHata: {e}",
            path.display(),
            args.join(" ")
        )
    })?;

    Ok((child, path, args))
}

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

/// Probes the host the app exists for (Discord) plus a neutral control host.
pub fn probe_connectivity(proxy_port: u16) -> ProbeSummary {
    let (proxy_ok, discord_ok, connect_ms, discord_detail) =
        probe_with_retry(proxy_port, "discord.com", Duration::from_secs(6));
    let (_, web_ok, _, web_detail) = if proxy_ok {
        probe_with_retry(proxy_port, "www.cloudflare.com", Duration::from_secs(5))
    } else {
        (false, false, 0, String::new())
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
        connect_ms,
        tls_ms: 0,
        detail,
    }
}

/// TCP reachability of a resolver's DoH endpoint (used only for the benchmark list).
pub fn benchmark_all_doh_resolvers() -> Vec<ResolverBenchmark> {
    let mut handles = Vec::new();
    for (id, name, ip) in supported_doh_providers() {
        handles.push(std::thread::spawn(move || {
            let addr: SocketAddr = format!("{ip}:443")
                .parse()
                .unwrap_or_else(|_| SocketAddr::from(([1, 1, 1, 1], 443)));
            let start = Instant::now();
            let ok = TcpStream::connect_timeout(&addr, Duration::from_millis(2500)).is_ok();
            ResolverBenchmark {
                id: id.to_string(),
                name: format!("{name} ({ip})"),
                ipv4: ip.to_string(),
                reachable: ok,
                latency_ms: if ok {
                    (start.elapsed().as_millis() as u64).max(1)
                } else {
                    9999
                },
            }
        }));
    }

    let mut results: Vec<ResolverBenchmark> = handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .collect();
    results.sort_by_key(|r| r.latency_ms);
    results
}

/// Local IPv4 used for LAN sharing. Falls back to loopback when offline.
pub fn detect_lan_ip() -> String {
    match local_ip_address::local_ip() {
        Ok(IpAddr::V4(v4)) if !v4.is_loopback() => v4.to_string(),
        Ok(ip) => ip.to_string(),
        Err(_) => "127.0.0.1".to_string(),
    }
}

/// `netsh` rule scoped to the local subnet only. Returns whether the rule was
/// actually applied (it needs an elevated process; the UI reports the truth).
pub fn configure_lan_firewall_rule(enable: bool, proxy_port: u16, pac_port: u16) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let netsh = match system32_binary("netsh.exe") {
            Ok(path) => path,
            Err(_) => return false,
        };

        let _ = Command::new(&netsh)
            .args([
                "advfirewall",
                "firewall",
                "delete",
                "rule",
                "name=LD_FDPI_LAN_Share",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if !enable {
            return true;
        }

        let ports = format!("{proxy_port},{pac_port}");
        let status = Command::new(&netsh)
            .args([
                "advfirewall",
                "firewall",
                "add",
                "rule",
                "name=LD_FDPI_LAN_Share",
                "dir=in",
                "action=allow",
                "protocol=TCP",
                &format!("localport={ports}"),
                "remoteip=localsubnet",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        status.map(|s| s.success()).unwrap_or(false)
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
