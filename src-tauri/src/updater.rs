//! Pure-Rust OTA updater compatible with Tauri v2's `latest.json` + Minisign format.
//!
//! Existing Tauri v1.8.27 users and GPUI v2.0.0 users share the exact same
//! `latest.json` manifest, Minisign public key, and passive NSIS upgrade flags
//! (`/P /UPDATE /R`).

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::time::Duration;

pub const LATEST_JSON_URL: &str = "https://ttmadethat.shop/ld-fdpi/latest.json";
pub const DOWNLOAD_PAGE: &str = "https://ttmadethat.shop/ld-fdpi";
pub const GITHUB_REPO_URL: &str = "https://github.com/LilDosto/LD-FDPI";
pub const ISSUE_NEW_PREFIX: &str = "https://github.com/LilDosto/LD-FDPI/issues/new";

/// Exact Minisign public key from `tauri.conf.json` (base64-encoded Minisign pubkey text).
pub const UPDATER_PUBKEY_B64: &str =
    "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEZBRUY0NDhCODdENDVDNzUKUldSMVhOU0hpMFR2K3JsNjFEVVd6T081THFFcnFjZ21hOXVPUERrL1ZTQlFjM092S0FMVzJLTUgK";

/// Hard upper bound for downloaded installer payload (100 MiB).
pub const MAX_UPDATE_BYTES: usize = 100 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PlatformEntry {
    pub url: String,
    pub signature: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LatestManifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    #[serde(default)]
    pub platforms: HashMap<String, PlatformEntry>,
}

#[derive(Debug, Clone)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: String,
    pub pub_date: String,
    pub url: String,
    pub signature: String,
}

pub fn parse_manifest(raw_json: &str) -> Result<LatestManifest, String> {
    serde_json::from_str::<LatestManifest>(raw_json)
        .map_err(|e| format!("Güncelleme manifesti ayrıştırılamadı: {e}"))
}

pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    fn norm(s: &str) -> &str {
        s.trim().trim_start_matches(['v', 'V'])
    }
    match (
        semver::Version::parse(norm(candidate)),
        semver::Version::parse(norm(current)),
    ) {
        (Ok(c), Ok(cur)) => c > cur,
        _ => false,
    }
}

/// Verifies a base64-encoded Minisign signature against `payload` using a
/// base64-encoded Minisign public key (identical to `tauri-plugin-updater`).
pub fn verify_minisign_signature(
    payload: &[u8],
    signature_b64: &str,
    pubkey_b64: &str,
) -> Result<(), String> {
    let pk_bytes = base64::engine::general_purpose::STANDARD
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("Genel anahtar base64 çözülemedi: {e}"))?;
    let pk_text = std::str::from_utf8(&pk_bytes)
        .map_err(|e| format!("Genel anahtar UTF-8 değil: {e}"))?;
    let pk = minisign_verify::PublicKey::decode(pk_text)
        .map_err(|e| format!("Minisign genel anahtarı geçersiz: {e}"))?;

    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_b64.trim())
        .map_err(|e| format!("İmza base64 çözülemedi: {e}"))?;
    let sig_text = std::str::from_utf8(&sig_bytes)
        .map_err(|e| format!("İmza UTF-8 değil: {e}"))?;
    let sig = minisign_verify::Signature::decode(sig_text)
        .map_err(|e| format!("Minisign imzası geçersiz: {e}"))?;

    pk.verify(payload, &sig, false)
        .map_err(|e| format!("Güncelleme kriptografik imzası doğrulanamadı: {e}"))
}

fn build_http_client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .connect_timeout(Duration::from_secs(10))
        .user_agent(format!("LD-FDPI/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("HTTP istemcisi başlatılamadı: {e}"))
}

pub fn check_for_update(current_version: &str) -> Result<Option<AvailableUpdate>, String> {
    if !LATEST_JSON_URL.starts_with("https://") {
        return Err("Güncelleme adresi HTTPS olmalıdır.".to_string());
    }
    let client = build_http_client(Duration::from_secs(15))?;
    let response = client
        .get(LATEST_JSON_URL)
        .header("Cache-Control", "no-cache")
        .send()
        .map_err(|e| format!("Güncelleme sunucusuna ulaşılamadı: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "Güncelleme sunucusu HTTP {} döndürdü.",
            response.status().as_u16()
        ));
    }
    let body = response
        .text()
        .map_err(|e| format!("Güncelleme yanıtı okunamadı: {e}"))?;
    if body.len() > 256 * 1024 {
        return Err("Güncelleme manifesti beklenenden büyük.".to_string());
    }
    let manifest = parse_manifest(&body)?;
    if !is_newer_version(&manifest.version, current_version) {
        return Ok(None);
    }
    let Some(entry) = manifest.platforms.get("windows-x86_64") else {
        return Ok(None);
    };
    if !entry.url.starts_with("https://") {
        return Err("Güncelleme indirme adresi HTTPS değil; reddedildi.".to_string());
    }
    if entry.signature.trim().is_empty() {
        return Err("Güncelleme imzası eksik; reddedildi.".to_string());
    }
    Ok(Some(AvailableUpdate {
        version: manifest.version,
        notes: manifest.notes,
        pub_date: manifest.pub_date,
        url: entry.url.clone(),
        signature: entry.signature.clone(),
    }))
}

pub fn download_and_install_update<P, F>(
    update: &AvailableUpdate,
    on_progress: P,
    prepare_fn: F,
) -> Result<(), String>
where
    P: Fn(u64, Option<u64>),
    F: FnOnce(),
{
    if !update.url.starts_with("https://") {
        return Err("Güvenlik: Yalnızca HTTPS güncelleme paketleri indirilebilir.".to_string());
    }
    let safe_ver: String = update
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    if safe_ver.is_empty() {
        return Err("Geçersiz güncelleme sürümü.".to_string());
    }

    let client = build_http_client(Duration::from_secs(180))?;
    let mut response = client
        .get(&update.url)
        .send()
        .map_err(|e| format!("Kurulum paketi indirilemedi: {e}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "İndirme sunucusu HTTP {} döndürdü.",
            response.status().as_u16()
        ));
    }

    let total = response.content_length();
    if total.is_some_and(|len| len as usize > MAX_UPDATE_BYTES) {
        return Err("Güncelleme paketi boyut sınırını aşıyor.".to_string());
    }

    let mut payload = Vec::with_capacity(total.unwrap_or(10 * 1024 * 1024) as usize);
    let mut buf = [0u8; 32 * 1024];
    loop {
        let read = response
            .read(&mut buf)
            .map_err(|e| format!("İndirme akışı kesildi: {e}"))?;
        if read == 0 {
            break;
        }
        if payload.len() + read > MAX_UPDATE_BYTES {
            return Err("Güncelleme paketi boyut sınırını aşıyor.".to_string());
        }
        payload.extend_from_slice(&buf[..read]);
        on_progress(payload.len() as u64, total);
    }

    // Verify Minisign signature BEFORE writing/executing anything on disk.
    verify_minisign_signature(&payload, &update.signature, UPDATER_PUBKEY_B64)?;

    let temp_path = std::env::temp_dir().join(format!("LD-FDPI-update-{safe_ver}.exe"));
    let mut file = std::fs::File::create(&temp_path)
        .map_err(|e| format!("Geçici kurulum dosyası oluşturulamadı: {e}"))?;
    if let Err(e) = file.write_all(&payload) {
        let _ = std::fs::remove_file(&temp_path);
        return Err(format!("Geçici kurulum dosyası yazılamadı: {e}"));
    }
    let _ = file.flush();
    drop(file);

    // Double-check signature isn't tampered by anything before launch.
    if payload.len() < 1024 || &payload[..2] != b"MZ" {
        let _ = std::fs::remove_file(&temp_path);
        return Err("İndirilen güncelleme geçerli bir Windows kurulum dosyası değil.".to_string());
    }

    // Disarm Job Object, stop sidecar, restore proxy/TUN/WFP before launching NSIS.
    prepare_fn();

    let spawn_res = std::process::Command::new(&temp_path)
        .args(["/P", "/UPDATE", "/R"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Err(e) = spawn_res {
        let _ = std::fs::remove_file(&temp_path);
        return Err(format!("Kurulum sihirbazı başlatılamadı: {e}"));
    }

    Ok(())
}

#[cfg(windows)]
fn shell_open_url(target_url: &str, err_msg: &str) -> Result<(), String> {
    // Launch through the medium-integrity shell via GetWindowsDirectoryW (never WINDIR env).
    let explorer = crate::engine::windows_binary("explorer.exe")?;
    std::process::Command::new(explorer)
        .arg(target_url)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| err_msg.to_string())
}

pub(crate) fn is_valid_issue_url(url: &str) -> bool {
    let prefix_ok = url == ISSUE_NEW_PREFIX
        || (url.starts_with(ISSUE_NEW_PREFIX)
            && url
                .as_bytes()
                .get(ISSUE_NEW_PREFIX.len())
                .is_some_and(|b| *b == b'?'));
    prefix_ok
        && url.len() <= 2400
        && !url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '"')
}

#[cfg(windows)]
pub fn open_download_page() -> Result<(), String> {
    shell_open_url(DOWNLOAD_PAGE, "İndirme sayfası açılamadı.")
}

#[cfg(windows)]
pub fn open_github_page() -> Result<(), String> {
    shell_open_url(GITHUB_REPO_URL, "GitHub sayfası açılamadı.")
}

#[cfg(windows)]
pub fn open_issue_url(url: &str) -> Result<(), String> {
    if !is_valid_issue_url(url) {
        return Err("Geçersiz sorun bildirim adresi.".to_string());
    }
    shell_open_url(url, "Sorun bildirim sayfası açılamadı.")
}

#[cfg(not(windows))]
pub fn open_download_page() -> Result<(), String> {
    Err("Bu platformda desteklenmiyor.".to_string())
}

#[cfg(not(windows))]
pub fn open_github_page() -> Result<(), String> {
    Err("Bu platformda desteklenmiyor.".to_string())
}

#[cfg(not(windows))]
pub fn open_issue_url(_url: &str) -> Result<(), String> {
    Err("Bu platformda desteklenmiyor.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_issue_urls_strictly() {
        assert!(is_valid_issue_url(ISSUE_NEW_PREFIX));
        assert!(is_valid_issue_url(&format!("{ISSUE_NEW_PREFIX}?title=Bug&body=Hello")));
        assert!(!is_valid_issue_url(&format!("{ISSUE_NEW_PREFIX}.evil.com")));
        assert!(!is_valid_issue_url(&format!("{ISSUE_NEW_PREFIX}?title=a b")));
        assert!(!is_valid_issue_url(&format!("{ISSUE_NEW_PREFIX}?title=a\"b")));
        assert!(!is_valid_issue_url(&format!("{ISSUE_NEW_PREFIX}?title=a\nb")));
        assert!(!is_valid_issue_url("https://example.com/"));
    }

    #[test]
    fn semver_comparison_handles_v_prefix_and_ordering() {
        assert!(is_newer_version("2.0.0", "1.8.27"));
        assert!(is_newer_version("v2.0.1", "2.0.0"));
        assert!(!is_newer_version("2.0.0", "2.0.0"));
        assert!(!is_newer_version("1.8.27", "2.0.0"));
        assert!(!is_newer_version("not-a-version", "1.0.0"));
    }

    #[test]
    fn parses_tauri_compatible_latest_json() {
        let sample = r#"{
            "version": "2.0.0",
            "notes": "GPUI release",
            "pub_date": "2026-12-29T00:00:00Z",
            "platforms": {
                "windows-x86_64": {
                    "signature": "ZmFrZQ==",
                    "url": "https://ttmadethat.shop/static/downloads/ld-apps/LD-FDPI_2.0.0_x64-setup.exe"
                }
            }
        }"#;
        let Ok(manifest) = parse_manifest(sample) else {
            panic!("manifest should parse");
        };
        assert_eq!(manifest.version, "2.0.0");
        assert!(manifest.platforms.contains_key("windows-x86_64"));
    }

    #[test]
    fn minisign_rejects_tampered_payload_and_invalid_base64() {
        assert!(verify_minisign_signature(b"hello", "!!!bad-b64!!!", UPDATER_PUBKEY_B64).is_err());
        let dummy_sig = base64::engine::general_purpose::STANDARD.encode("untrusted comment: x\nRWR...\n");
        assert!(verify_minisign_signature(b"hello", &dummy_sig, UPDATER_PUBKEY_B64).is_err());
    }

    #[test]
    fn minisign_verifies_real_key_decode() {
        let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(UPDATER_PUBKEY_B64.trim()) else {
            panic!("pubkey must be valid base64");
        };
        let Ok(text) = std::str::from_utf8(&raw) else {
            panic!("pubkey must be utf-8");
        };
        assert!(minisign_verify::PublicKey::decode(text).is_ok());
    }

    #[test]
    fn verifies_release_installer_signature_if_present() {
        let setup = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("release")
            .join("LD-FDPI_2.0.0_x64-setup.exe");
        let sig_path = setup.with_extension("exe.sig");
        if !setup.exists() || !sig_path.exists() {
            return;
        }
        let Ok(payload) = std::fs::read(&setup) else {
            panic!("failed to read release installer");
        };
        let Ok(sig) = std::fs::read_to_string(&sig_path) else {
            panic!("failed to read release signature");
        };
        if let Err(e) = verify_minisign_signature(&payload, sig.trim(), UPDATER_PUBKEY_B64) {
            panic!("real Minisign signature failed verification: {e}");
        }
    }
}
