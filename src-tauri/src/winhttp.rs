//! Best-effort system-wide proxy (WinHTTP) for the "Game / system-wide" mode.
//!
//! SpoofDPI 0.12.2 is an HTTP CONNECT proxy; WinINet (browsers, Discord) already
//! uses it. Windows services, launchers and some games use WinHTTP instead, so the
//! second mode installs the same proxy there as well.
//!
//! Safety rule: WinHTTP is only touched when the current configuration is
//! "Direct access". A corporate/existing WinHTTP proxy is never overwritten.
//! Because we only change a direct configuration, restoring is a plain reset.

use std::process::{Command, Stdio};

fn run_netsh(args: &[&str]) -> Result<String, String> {
    // Absolute System32 path: never resolve netsh through PATH/CWD (binary planting).
    let netsh = crate::engine::system32_binary("netsh.exe")?;
    let mut cmd = Command::new(netsh);
    cmd.args(args).stdin(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("netsh çalıştırılamadı: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .trim()
    .to_string();

    if output.status.success() {
        Ok(text)
    } else {
        // netsh is localized/OEM-encoded; return a readable message instead of mojibake.
        Err(format!(
            "WinHTTP ayarı yazılamadı (çıkış kodu {:?}). Yönetici izni gerekli olabilir.",
            output.status.code()
        ))
    }
}

/// `Some(true)` = direct, `Some(false)` = an existing proxy, `None` = unreadable.
pub fn is_direct() -> Option<bool> {
    let out = run_netsh(&["winhttp", "show", "proxy"]).ok()?;
    let lower = out.to_lowercase();
    if lower.contains("direct access")
        || lower.contains("doğrudan erişim")
        || lower.contains("dogrudan erisim")
        || lower.contains("no proxy server")
    {
        Some(true)
    } else if lower.contains("proxy server") || lower.contains("proxy sunucusu") {
        Some(false)
    } else {
        None
    }
}

pub fn apply(port: u16) -> Result<(), String> {
    match is_direct() {
        Some(true) => {
            let server = format!("proxy-server=127.0.0.1:{port}");
            run_netsh(&[
                "winhttp",
                "set",
                "proxy",
                &server,
                "bypass-list=localhost;127.0.0.1;::1",
            ])
            .map(|_| ())
        }
        Some(false) => Err(
            "WinHTTP zaten bir proxy kullanıyor; mevcut kurumsal ayar korunuyor.".to_string(),
        ),
        None => Err("WinHTTP durumu okunamadı; ayarlar korunuyor.".to_string()),
    }
}

pub fn reset() -> Result<(), String> {
    run_netsh(&["winhttp", "reset", "proxy"]).map(|_| ())
}

pub fn describe() -> String {
    match run_netsh(&["winhttp", "show", "proxy"]) {
        Ok(text) => text.lines().last().unwrap_or("(boş)").trim().to_string(),
        Err(e) => e,
    }
}
