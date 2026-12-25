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

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn current_windows_user() -> String {
    let user = std::env::var("USERNAME").unwrap_or_default();
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let user = user.trim();
    let domain = domain.trim();
    if !domain.is_empty() && !user.is_empty() {
        format!("{domain}\\{user}")
    } else {
        user.to_string()
    }
}

fn task_xml(exe_path: &str, working_dir: &str) -> String {
    let cmd = xml_escape(exe_path);
    let dir = xml_escape(working_dir);
    let user = current_windows_user();
    let user_id_tag = if user.is_empty() {
        String::new()
    } else {
        format!("\n      <UserId>{}</UserId>", xml_escape(&user))
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>LD FDPI automatic DPI bypass startup</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>PT3S</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">{user_id_tag}
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>5</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{cmd}"</Command>
      <Arguments>--minimized</Arguments>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Returns true when `path` lives inside a Windows admin-protected `Program Files` directory.
pub fn is_admin_protected_dir(path: &std::path::Path) -> bool {
    if path
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let norm = resolved
        .to_string_lossy()
        .trim_start_matches("\\\\?\\")
        .replace('/', "\\")
        .to_ascii_lowercase();
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Ok(val) = std::env::var(var) {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                continue;
            }
            let canon_prefix = std::fs::canonicalize(trimmed)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| trimmed.to_string());
            let mut prefix = canon_prefix
                .trim_start_matches("\\\\?\\")
                .replace('/', "\\")
                .to_ascii_lowercase();
            if !prefix.ends_with('\\') {
                prefix.push('\\');
            }
            if norm.starts_with(&prefix) {
                return true;
            }
        }
    }
    false
}

/// Creates (or refreshes) the logon task with highest privileges and 24/7 resilience.
pub fn enable() -> Result<(), String> {
    let tr = task_command()?;
    let exe = std::env::current_exe().map_err(|e| format!("Uygulama yolu alınamadı: {e}"))?;
    #[cfg(all(target_os = "windows", not(debug_assertions)))]
    if !is_admin_protected_dir(&exe) {
        return Err(
            "Güvenlik: Yönetici otomatik başlatma görevi yalnızca Program Files altındaki kurulu uygulama için oluşturulur."
                .to_string(),
        );
    }
    let exe_str = exe.to_string_lossy().to_string();
    let working_dir = exe
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();

    // Store the temporary Task Scheduler XML inside admin-protected ProgramData
    // with `create_new(true)` + unique name to prevent user-writable TOCTOU/symlink races.
    let dir = crate::engine::program_data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let xml_path = dir.join(format!("autostart_task_{}_{}.xml", std::process::id(), nanos));
    let xml = task_xml(&exe_str, &working_dir);
    let mut xml_bytes = Vec::with_capacity(2 + xml.len() * 2);
    xml_bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in xml.encode_utf16() {
        xml_bytes.extend_from_slice(&unit.to_le_bytes());
    }
    let created = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&xml_path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, &xml_bytes));
    if created.is_ok() {
        let xml_path_str = xml_path.to_string_lossy().to_string();
        let res = run_schtasks(&["/Create", "/TN", TASK_NAME, "/XML", &xml_path_str, "/F"]);
        let _ = std::fs::remove_file(&xml_path);
        if res.is_ok() {
            return Ok(());
        }
    } else {
        let _ = std::fs::remove_file(&xml_path);
    }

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
        "0000:05",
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn program_files_protection_rejects_user_writable_dirs() {
        assert!(!is_admin_protected_dir(Path::new(
            r"C:\Users\alice\Downloads\ld-fdpi.exe"
        )));
        assert!(!is_admin_protected_dir(Path::new(
            r"C:\Temp\LD-FDPI\ld-fdpi.exe"
        )));
        if let Ok(pf) = std::env::var("ProgramFiles") {
            let inside = Path::new(&pf).join("LD FDPI").join("ld-fdpi.exe");
            assert!(is_admin_protected_dir(&inside));
            let traversal = Path::new(&pf).join("..").join("Temp").join("ld-fdpi.exe");
            assert!(!is_admin_protected_dir(&traversal));
        }
    }
}
