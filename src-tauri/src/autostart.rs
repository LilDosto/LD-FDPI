//! Elevated logon autostart through Windows Task Scheduler.
//!
//! An executable whose manifest requests `requireAdministrator` cannot be started
//! from `HKCU\...\Run` at logon: Windows blocks it (or pops UAC). A Task Scheduler
//! task with `RunLevel = HighestAvailable` starts the app elevated at logon without
//! a UAC prompt, which is exactly what "set & forget" needs.

use std::process::{Command, Stdio};

pub const TASK_NAME: &str = "LD_FDPI_AutoStart";

fn run_schtasks(args: &[&str]) -> Result<String, String> {
    // Absolute System32 path: never resolve schtasks through PATH/CWD (binary planting).
    let schtasks = crate::engine::system32_binary("schtasks.exe")?;
    let mut cmd = Command::new(schtasks);
    cmd.args(args).stdin(Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = cmd
        .output()
        .map_err(|e| format!("schtasks çalıştırılamadı: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();

    if output.status.success() {
        Ok(stdout)
    } else {
        // schtasks writes OEM-encoded (localized) text; do not surface mojibake
        // to the UI. The exit code is enough to explain the usual cause.
        Err(format!(
            "Görev Zamanlayıcı komutu başarısız (çıkış kodu {:?}). Yönetici izni gerekli olabilir.",
            output.status.code()
        ))
    }
}

/// `"C:\path\ld-fdpi.exe" --minimized`
///
/// The path is always quoted (unquoted task/service paths are an EoP vector) and
/// validated to be an existing absolute path without characters that could break
/// the Task Scheduler command line.
pub fn task_command() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("Uygulama yolu alınamadı: {e}"))?;
    if !exe.is_absolute() || !exe.is_file() {
        return Err("Geçersiz uygulama yolu; otomatik başlatma görevi oluşturulmadı.".to_string());
    }
    let path = exe.to_string_lossy();
    if path.contains('"') || path.contains('\r') || path.contains('\n') {
        return Err("Uygulama yolunda geçersiz karakter var.".to_string());
    }
    Ok(format!("\"{path}\" --minimized"))
}

pub fn is_enabled() -> bool {
    run_schtasks(&["/Query", "/TN", TASK_NAME]).is_ok()
}

/// Creates (or refreshes) the logon task with highest privileges.
pub fn enable() -> Result<(), String> {
    let tr = task_command()?;
    run_schtasks(&[
        "/Create",
        "/TN",
        TASK_NAME,
        "/TR",
        &tr,
        "/SC",
        "ONLOGON",
        "/RL",
        "HIGHEST",
        "/DELAY",
        "0000:20",
        "/F",
    ])
    .map(|_| ())
}

pub fn disable() -> Result<(), String> {
    if !is_enabled() {
        return Ok(());
    }
    run_schtasks(&["/Delete", "/TN", TASK_NAME, "/F"]).map(|_| ())
}

/// Applies the desired state and reports the *effective* result.
pub fn apply(enabled: bool) -> Result<bool, String> {
    if enabled {
        enable()?;
    } else {
        disable()?;
    }
    Ok(is_enabled())
}

/// Human-readable command used in logs and diagnostics.
pub fn printable_command(enabled: bool) -> String {
    if enabled {
        let tr = task_command().unwrap_or_else(|_| "\"<exe>\" --minimized".to_string());
        format!(
            "schtasks /Create /TN {TASK_NAME} /TR {tr} /SC ONLOGON /RL HIGHEST /DELAY 0000:20 /F"
        )
    } else {
        format!("schtasks /Delete /TN {TASK_NAME} /F")
    }
}
