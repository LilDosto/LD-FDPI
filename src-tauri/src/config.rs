//! Persistent application configuration (`%LOCALAPPDATA%\LD-FDPI\config.json`).
//!
//! This file is the source of truth for the "set & forget" behaviour: it is read
//! before the webview loads so Rust can auto-connect on boot, and it is written
//! whenever the user changes a setting.

use crate::engine::EngineConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

fn default_captive_assistant() -> bool {
    true
}

fn default_auto_optimize() -> bool {
    true
}

fn default_isp_profile() -> String {
    "auto".to_string()
}

fn default_language() -> String {
    "tr".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct AppConfig {
    pub version: u32,
    /// Create the elevated Task Scheduler entry at logon (no UAC prompt).
    pub auto_start: bool,
    /// Connect the FDPI proxy automatically when the app starts.
    pub auto_connect: bool,
    /// Hide to the system tray instead of quitting when the window is closed.
    pub minimize_to_tray: bool,
    pub lan_sharing: bool,
    /// Show the "connect without login" helper in Settings.
    #[serde(default = "default_captive_assistant")]
    pub captive_assistant: bool,
    /// Benchmark DNS + bypass modes before every manual connect.
    #[serde(default = "default_auto_optimize")]
    pub auto_optimize: bool,
    /// Whether the first-run ISP onboarding wizard has been completed or skipped.
    #[serde(default)]
    pub first_run_done: bool,
    /// Selected Turkish ISP preset ("auto" | "turknet" | "superonline" | "turktelekom" | "kablonet" | "vodafone" | "millenicom" | "custom").
    #[serde(default = "default_isp_profile")]
    pub isp_profile: String,
    /// Narrow, reversible UWP/Store loopback exemption toggle.
    #[serde(default)]
    pub uwp_loopback: bool,
    /// "normal" | "game" | "eduroam"
    pub connection_mode: String,
    /// 0 = SNI split, 1 = balanced, 2 = strong
    pub bypass_mode: u8,
    pub chunk_size: u16,
    pub doh_provider: String,
    /// Optional FDPI compatibility mode: block QUIC only for known browsers/Discord.
    #[serde(default)]
    pub quic_block: bool,
    /// Last successful FDPI strategy profile (0..2).
    #[serde(default)]
    pub last_dpi_profile: u8,
    /// "tr" | "en"
    #[serde(default = "default_language")]
    pub language: String,
    pub proxy_port: u16,
    pub pac_port: u16,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 6,
            // Set & forget: autostart, auto-connect and tray persistence are on by default.
            auto_start: true,
            auto_connect: true,
            minimize_to_tray: true,
            lan_sharing: false,
            captive_assistant: true,
            auto_optimize: true,
            first_run_done: false,
            isp_profile: "auto".to_string(),
            uwp_loopback: false,
            connection_mode: "normal".to_string(),
            bypass_mode: 1,
            chunk_size: 4,
            doh_provider: "auto".to_string(),
            quic_block: false,
            last_dpi_profile: 0,
            language: "tr".to_string(),
            proxy_port: 18080,
            pac_port: 18081,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        crate::engine::app_data_dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        let read = |p: &std::path::Path| {
            fs::metadata(p)
                .ok()
                .filter(|meta| meta.is_file() && meta.len() <= 64 * 1024)
                .and_then(|_| fs::read_to_string(p).ok())
                .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
                .and_then(|mut value| {
                    if let Some(obj) = value.as_object_mut() {
                        obj.remove("vpnAutoConnect");
                        obj.remove("wfpDnsBlock");
                        // Existing v6 configs upgrading to v1.8.15 already completed onboarding.
                        if !obj.contains_key("firstRunDone") {
                            obj.insert("firstRunDone".to_string(), serde_json::Value::Bool(true));
                        }
                    }
                    serde_json::from_value::<AppConfig>(value).ok()
                })
        };
        let parsed = read(&path).or_else(|| read(&path.with_extension("json.bak")));
        let existed = path.exists();
        let mut cfg = parsed.unwrap_or_else(|| {
            let mut fallback = Self::default();
            // A corrupt/foreign config must not silently auto-connect on boot.
            if existed {
                fallback.auto_connect = false;
            }
            fallback
        });
        if cfg.version < 2 {
            cfg.auto_connect = false;
            cfg.version = 6;
        } else if cfg.version < 6 {
            // Migrate from the VPN era to pure always-on FDPI defaults.
            cfg.auto_start = true;
            cfg.auto_connect = true;
            cfg.minimize_to_tray = true;
            cfg.version = 6;
            cfg.normalize();
            let _ = cfg.save();
            return cfg;
        }
        cfg.normalize();
        cfg
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Ayar klasörü oluşturulamadı ({}): {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Ayarlar serileştirilemedi: {e}"))?;
        // Atomic replace: a crash mid-write must never truncate config.json.
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, json)
            .map_err(|e| format!("Ayarlar yazılamadı ({}): {e}", tmp.display()))?;
        if path.exists() {
            let _ = fs::copy(&path, path.with_extension("json.bak"));
        }
        #[cfg(target_os = "windows")]
        if path.exists() {
            fs::remove_file(&path)
                .map_err(|e| format!("Eski ayar dosyası silinemedi ({}): {e}", path.display()))?;
        }
        if let Err(e) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("Ayarlar taşınamadı ({}): {e}", path.display()));
        }
        Ok(())
    }

    pub fn normalize(&mut self) {
        if self.proxy_port < 1024 {
            self.proxy_port = 18080;
        }
        if self.pac_port < 1024 || self.pac_port == self.proxy_port {
            self.pac_port = self.proxy_port.saturating_add(1).max(1025);
            if self.pac_port > u16::MAX - 1 {
                self.pac_port = 18081;
            }
        }
        if self.bypass_mode > 2 {
            self.bypass_mode = 1;
        }
        if !matches!(self.chunk_size, 2 | 4 | 8 | 16) {
            self.chunk_size = 4;
        }
        if !matches!(
            self.doh_provider.as_str(),
            "auto" | "cloudflare" | "google" | "adguard"
        ) {
            self.doh_provider = "auto".to_string();
        }
        if self.last_dpi_profile > 2 {
            self.last_dpi_profile = 0;
        }
        if !matches!(self.connection_mode.as_str(), "normal" | "game" | "eduroam") {
            self.connection_mode = "normal".to_string();
        }
        if !matches!(
            self.isp_profile.as_str(),
            "auto"
                | "turknet"
                | "superonline"
                | "turktelekom"
                | "kablonet"
                | "vodafone"
                | "millenicom"
                | "custom"
        ) {
            self.isp_profile = "auto".to_string();
        }
        if !self.language.eq_ignore_ascii_case("en") {
            self.language = "tr".to_string();
        } else {
            self.language = "en".to_string();
        }
        if self.version == 0 {
            self.version = 1;
        }
    }

    pub fn engine_config(&self) -> EngineConfig {
        EngineConfig {
            connection_mode: self.connection_mode.clone(),
            bypass_mode: self.bypass_mode,
            chunk_size: self.chunk_size,
            doh_provider: self.doh_provider.clone(),
            quic_block: self.quic_block,
            lan_sharing: self.lan_sharing,
            proxy_port: self.proxy_port,
            pac_port: self.pac_port,
        }
    }

    /// Copies the engine-facing selection back into the persisted config.
    pub fn update_from_engine(&mut self, cfg: &EngineConfig) {
        self.connection_mode = cfg.connection_mode.clone();
        self.bypass_mode = cfg.bypass_mode;
        self.chunk_size = cfg.chunk_size;
        self.doh_provider = cfg.doh_provider.clone();
        self.quic_block = cfg.quic_block;
        self.proxy_port = cfg.proxy_port;
        self.pac_port = cfg.pac_port;
        self.normalize();
    }
}
