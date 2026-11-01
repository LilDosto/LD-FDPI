//! Persistent application configuration (`%LOCALAPPDATA%\LD-FDPI\config.json`).
//!
//! This file is the source of truth for the "set & forget" behaviour: it is read
//! before the webview loads so Rust can auto-connect on boot, and it is written
//! whenever the user changes a setting.

use crate::engine::EngineConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
pub struct AppConfig {
    pub version: u32,
    /// Create the elevated Task Scheduler entry at logon (no UAC prompt).
    pub auto_start: bool,
    /// Connect automatically when the app starts.
    pub auto_connect: bool,
    /// Hide to the system tray instead of quitting when the window is closed.
    pub minimize_to_tray: bool,
    pub lan_sharing: bool,
    /// "normal" | "game"
    pub connection_mode: String,
    /// 0 = SNI split, 1 = balanced, 2 = strong
    pub bypass_mode: u8,
    pub chunk_size: u16,
    pub doh_provider: String,
    pub proxy_port: u16,
    pub pac_port: u16,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            version: 1,
            // "Kur ve unut": these three are ON out of the box.
            auto_start: true,
            auto_connect: true,
            minimize_to_tray: true,
            lan_sharing: false,
            connection_mode: "normal".to_string(),
            bypass_mode: 1,
            chunk_size: 8,
            doh_provider: "cloudflare".to_string(),
            proxy_port: 8080,
            pac_port: 8081,
        }
    }
}

impl AppConfig {
    pub fn path() -> PathBuf {
        crate::engine::app_data_dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        // Reject oversized / non-regular files before parsing (no unbounded allocations).
        let mut cfg = fs::metadata(&path)
            .ok()
            .filter(|meta| meta.is_file() && meta.len() <= 64 * 1024)
            .and_then(|_| fs::read_to_string(&path).ok())
            .and_then(|raw| serde_json::from_str::<AppConfig>(&raw).ok())
            .unwrap_or_default();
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
        fs::write(&path, json)
            .map_err(|e| format!("Ayarlar yazılamadı ({}): {e}", path.display()))
    }

    pub fn normalize(&mut self) {
        if self.proxy_port < 1024 {
            self.proxy_port = 8080;
        }
        if self.pac_port < 1024 || self.pac_port == self.proxy_port {
            self.pac_port = self.proxy_port.saturating_add(1).max(1025);
            if self.pac_port > u16::MAX - 1 {
                self.pac_port = 8081;
            }
        }
        if self.bypass_mode > 2 {
            self.bypass_mode = 1;
        }
        if !matches!(self.chunk_size, 4 | 8 | 16) {
            self.chunk_size = 8;
        }
        if !matches!(self.doh_provider.as_str(), "cloudflare" | "google" | "adguard") {
            self.doh_provider = "cloudflare".to_string();
        }
        if self.connection_mode != "game" {
            self.connection_mode = "normal".to_string();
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
        self.proxy_port = cfg.proxy_port;
        self.pac_port = cfg.pac_port;
        self.normalize();
    }
}
