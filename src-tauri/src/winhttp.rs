//! Best-effort system-wide proxy (WinHTTP) for the "Game / system-wide" mode.
//!
//! SpoofDPI 1.5.3 in proxy mode provides an HTTP CONNECT proxy; WinINet (browsers,
//! Discord) already uses it. Windows services, launchers and some games use
//! WinHTTP instead, so WinHTTP can mirror the proxy when Wintun TUN is not active.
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

pub(crate) fn parse_winhttp_dump_is_direct(dump: &str) -> Option<bool> {
    let lower = dump.to_ascii_lowercase();
    if !lower.contains("winhttp") {
        return None;
    }
    for line in lower.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.contains("set proxy") && trimmed.contains("proxy-server=") {
            return Some(false);
        }
    }
    Some(true)
}

pub(crate) fn is_ld_fdpi_loopback_dump(dump: &str, port: u16) -> bool {
    let lower = dump.to_ascii_lowercase();
    let port_quoted = format!("proxy-server=\"127.0.0.1:{port}\"");
    let port_unquoted = format!("proxy-server=127.0.0.1:{port}");
    for line in lower.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || !trimmed.contains("set proxy") {
            continue;
        }
        let is_loopback = trimmed.contains("proxy-server=\"127.0.0.1:")
            || trimmed.contains("proxy-server=127.0.0.1:");
        let matches_port = trimmed.contains(&port_quoted) || trimmed.contains(&port_unquoted);
        let has_legacy_ipv6 = trimmed.contains(";::1;");
        let has_our_marker = trimmed.contains("msftconnecttest.com") || has_legacy_ipv6;
        if is_loopback && (matches_port || has_legacy_ipv6) && has_our_marker {
            return true;
        }
    }
    false
}

/// Locale-independent WinHTTP direct check using `netsh winhttp dump` first,
/// falling back to localized `show proxy` only if dump output is unavailable.
/// `Some(true)` = direct, `Some(false)` = an existing proxy, `None` = unreadable.
pub fn is_direct() -> Option<bool> {
    if let Ok(dump) = run_netsh(&["winhttp", "dump"]) {
        if let Some(direct) = parse_winhttp_dump_is_direct(&dump) {
            return Some(direct);
        }
    }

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

const WINHTTP_BYPASS_LIST: &str =
    "localhost;127.0.0.1;[::1];*.msftconnecttest.com;ipv6.msftconnecttest.com;*.msftncsi.com;dns.msftncsi.com;dns.msn.com;*.windowsupdate.com;*.update.microsoft.com;*.delivery.mp.microsoft.com;*.windows.net;*.windows.com;*.msecnd.net;*.sfx.ms;*.msftauth.net;*.msauth.net;*.msauthimages.net;*.microsoftonline-p.com;*.live.net;*.passport.net;*.gamepass.com;*.xboxgamepass.com;*.microsoft.com;*.xboxservices.com;*.xboxab.com;*.xbox.net;*.msedge.net;*.live.com;*.microsoftonline.com;*.azureedge.net;*.playfabapi.com;*.s-microsoft.com;*.microsoftusercontent.com;microsoft.com;live.com;*.steampowered.com;*.steamcontent.com;*.steamstatic.com;clientconfig.akamai.steamstatic.com;*.cm.steampowered.com;*.epicgames.com;*.unrealengine.com;download.epicgames.com;*.riotgames.com;*.leagueoflegends.com;riotgames-update.akamaized.net;*.battle.net;*.blizzard.com;blzddist1-a.akamaihd.net;*.ea.com;*.origin.com;*.ubisoft.com;*.ubi.com;*.xboxlive.com;*.xbox.com;xboxlive.com;xbox.com;<local>";

fn can_write_winhttp(port: u16) -> Result<(), String> {
    if is_direct() == Some(true) {
        return Ok(());
    }
    if let Ok(dump) = run_netsh(&["winhttp", "dump"]) {
        if is_ld_fdpi_loopback_dump(&dump, port) {
            return Ok(());
        }
        if parse_winhttp_dump_is_direct(&dump) == Some(false) {
            return Err(
                "WinHTTP zaten bir proxy kullanıyor; mevcut kurumsal ayar korunuyor.".to_string(),
            );
        }
    }
    match is_direct() {
        Some(true) => Ok(()),
        Some(false) => Err(
            "WinHTTP zaten bir proxy kullanıyor; mevcut kurumsal ayar korunuyor.".to_string(),
        ),
        None => Err("WinHTTP durumu okunamadı; ayarlar korunuyor.".to_string()),
    }
}

pub fn apply(port: u16) -> Result<(), String> {
    can_write_winhttp(port)?;
    let netsh = crate::engine::system32_binary("netsh.exe")?;
    let mut cmd = Command::new(netsh);
    cmd.stdin(Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.arg("winhttp")
            .arg("set")
            .arg("proxy")
            .arg(format!("proxy-server=127.0.0.1:{port}"))
            .raw_arg(format!("bypass-list=\"{WINHTTP_BYPASS_LIST}\""));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let bypass = format!("bypass-list={WINHTTP_BYPASS_LIST}");
        cmd.args([
            "winhttp",
            "set",
            "proxy",
            &format!("proxy-server=127.0.0.1:{port}"),
            &bypass,
        ]);
    }
    let output = cmd
        .output()
        .map_err(|e| format!("netsh çalıştırılamadı: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "WinHTTP ayarı yazılamadı (çıkış kodu {:?}). Yönetici izni gerekli olabilir.",
            output.status.code()
        ))
    }
}

pub fn reset() -> Result<(), String> {
    run_netsh(&["winhttp", "reset", "proxy"]).map(|_| ())
}

/// Bounded WinHTTP reset for OS session shutdown (`WM_ENDSESSION`). Spawns
/// `netsh winhttp reset proxy` directly and waits at most `timeout`, killing
/// the child on timeout so Windows shutdown is never delayed.
pub fn reset_bounded(timeout: std::time::Duration) -> bool {
    let Ok(netsh) = crate::engine::system32_binary("netsh.exe") else {
        return false;
    };
    let mut cmd = Command::new(netsh);
    cmd.args(["winhttp", "reset", "proxy"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let Ok(mut child) = cmd.spawn() else {
        return false;
    };

    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_winhttp_dump_direct_and_proxy_in_any_locale() {
        let direct_dump = "# Geçerli WinHTTP Ara Sunucu Yapılandırması\n\npushd winhttp\n\nreset proxy\n\npopd\n";
        assert_eq!(parse_winhttp_dump_is_direct(direct_dump), Some(true));

        let proxy_dump = "pushd winhttp\nset proxy proxy-server=\"127.0.0.1:18080\" bypass-list=\"<local>\"\npopd\n";
        assert_eq!(parse_winhttp_dump_is_direct(proxy_dump), Some(false));

        assert_eq!(parse_winhttp_dump_is_direct("unrelated tool output"), None);
    }

    #[test]
    fn winhttp_bypass_list_covers_games_and_windows_delivery() {
        assert!(WINHTTP_BYPASS_LIST.contains("*.steamcontent.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.ea.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.delivery.mp.microsoft.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.windows.net"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.gamepass.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.msftauth.net"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.microsoft.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.xboxservices.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("*.playfabapi.com"));
        assert!(WINHTTP_BYPASS_LIST.contains("ipv6.msftconnecttest.com"));
        assert!(!WINHTTP_BYPASS_LIST.contains(";::1;"));
        assert!(WINHTTP_BYPASS_LIST.contains(";[::1];"));
        for entry in WINHTTP_BYPASS_LIST.split(';') {
            assert!(
                !entry.contains(':') || (entry.starts_with('[') && entry.ends_with(']')),
                "WinHTTP bypass entry contains unbracketed IPv6 colon: {entry}"
            );
        }
    }

    #[test]
    fn detects_legacy_or_active_ld_fdpi_winhttp_dump_without_touching_third_party() {
        let legacy_dump = "pushd winhttp\nset proxy proxy-server=\"127.0.0.1:18080\" bypass-list=\"localhost;127.0.0.1;::1;*.msftconnecttest.com\"\npopd\n";
        assert!(is_ld_fdpi_loopback_dump(legacy_dump, 18080));

        let corp_proxy = "pushd winhttp\nset proxy proxy-server=\"proxy.corp.local:8080\" bypass-list=\"*.corp.local\"\npopd\n";
        assert!(!is_ld_fdpi_loopback_dump(corp_proxy, 18080));

        let other_loopback = "pushd winhttp\nset proxy proxy-server=\"127.0.0.1:7890\" bypass-list=\"localhost;127.0.0.1\"\npopd\n";
        assert!(!is_ld_fdpi_loopback_dump(other_loopback, 18080));
    }
}

pub fn describe() -> String {
    match run_netsh(&["winhttp", "show", "proxy"]) {
        Ok(text) => text.lines().last().unwrap_or("(boş)").trim().to_string(),
        Err(e) => e,
    }
}
