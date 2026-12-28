//! Narrow, reversible UWP (Microsoft Store / AppContainer) loopback exemptions.
//!
//! Instead of invoking an external scripting shell or permanently exempting every
//! package on the system, this module reads `HKCU\...\AppContainer\Mappings` in
//! pure Rust, restricts matches to a small allowlist of Store/game/messenger apps,
//! tracks every applied SID in `%LOCALAPPDATA%\LD-FDPI\uwp_exemptions.json`, and
//! removes those exact exemptions on demand or during repair/uninstall.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
#[cfg(target_os = "windows")]
use std::time::{Duration, Instant};

/// Serializes all UWP loopback reads/writes so rapid UI toggles, startup sync,
/// and network repair never race on `uwp_exemptions.json` or `CheckNetIsolation`.
static UWP_LOCK: Mutex<()> = Mutex::new(());

fn lock_uwp() -> std::sync::MutexGuard<'static, ()> {
    UWP_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn is_valid_appcontainer_sid(sid: &str) -> bool {
    sid.starts_with("S-1-15-2-")
        && sid.len() <= 128
        && sid
            .chars()
            .all(|c| c.is_ascii_digit() || c == 'S' || c == '-')
}

/// Pure reconciliation helper for idempotent enable/revert state transitions.
pub(crate) fn merge_unique_sids(existing: &[String], added: &[String]) -> Vec<String> {
    let mut out = existing.to_vec();
    for sid in added {
        if is_valid_appcontainer_sid(sid) && !out.contains(sid) {
            out.push(sid.clone());
        }
    }
    out
}

const SCOPED_UWP_PREFIXES: &[&str] = &[
    "microsoft.windowsstore",
    "microsoft.storepurchaseapp",
    "microsoft.services.store.engagement",
    "microsoft.xbox",
    "microsoft.gamingapp",
    "microsoft.gamingservices",
    "microsoft.desktopappinstaller",
    "microsoft.aad.brokerplugin",
    "microsoft.accountscontrol",
    "microsoft.windows.cloudexperiencehost",
    "microsoft.windows.contentdeliverymanager",
    "robloxcorporation.roblox",
    "5319275a.whatsappdesktop",
    "telegrammessengerllp.telegramdesktop",
    "microsoft.win32webviewhost",
];

fn state_path() -> PathBuf {
    crate::engine::app_data_dir().join("uwp_exemptions.json")
}

fn read_saved_sids() -> Vec<String> {
    let path = state_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

fn write_saved_sids(sids: &[String]) -> Result<(), String> {
    let path = state_path();
    if sids.is_empty() {
        let _ = fs::remove_file(&path);
        return Ok(());
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(sids)
        .map_err(|e| format!("UWP listesi serileştirilemedi: {e}"))?;
    fs::write(&tmp, json).map_err(|e| format!("UWP geçici dosyası yazılamadı: {e}"))?;
    #[cfg(target_os = "windows")]
    if path.exists() {
        let _ = fs::remove_file(&path);
    }
    if let Err(e) = fs::rename(&tmp, &path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("UWP listesi kaydedilemedi: {e}"));
    }
    Ok(())
}

pub fn active_count() -> usize {
    read_saved_sids().len()
}

pub fn matches_allowlisted_moniker(moniker: &str) -> bool {
    let lower = moniker.trim().to_ascii_lowercase();
    SCOPED_UWP_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

#[cfg(target_os = "windows")]
fn find_allowlisted_sids() -> Vec<String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let mut matched = Vec::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(mappings) = hkcu.open_subkey(
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppContainer\\Mappings",
    ) else {
        return matched;
    };

    for sub_name in mappings.enum_keys().flatten() {
        if !sub_name.starts_with("S-1-15-2-") {
            continue;
        }
        let Ok(sub) = mappings.open_subkey(&sub_name) else {
            continue;
        };
        let Ok(moniker) = sub.get_value::<String, _>("Moniker") else {
            continue;
        };
        if matches_allowlisted_moniker(&moniker) {
            matched.push(sub_name);
        }
    }
    matched
}

#[cfg(target_os = "windows")]
fn run_check_net_isolation(flag: &str, sid: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if !is_valid_appcontainer_sid(sid) {
        return false;
    }
    let Ok(exe) = crate::engine::system32_binary("CheckNetIsolation.exe") else {
        return false;
    };
    let param = format!("-p={sid}");
    let Ok(mut child) = Command::new(exe)
        .args(["LoopbackExempt", flag, &param])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
    else {
        return false;
    };

    // Bound execution to 5s so a stalled Windows service can never freeze UI/repair.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn enable_scoped_exemptions() -> Result<usize, String> {
    let _guard = lock_uwp();
    let sids = find_allowlisted_sids();
    let saved = read_saved_sids();
    let mut newly_applied = Vec::new();
    let mut ok_count = 0usize;

    for sid in sids {
        // CheckNetIsolation -a is idempotent; skip individual SID failures silently
        // instead of aborting the whole toggle when one package is mid-update.
        if run_check_net_isolation("-a", &sid) {
            newly_applied.push(sid);
            ok_count += 1;
        }
    }
    let merged = merge_unique_sids(&saved, &newly_applied);
    let _ = write_saved_sids(&merged);
    Ok(ok_count)
}

#[cfg(target_os = "windows")]
pub fn ensure_scoped_exemptions_synced() -> Result<usize, String> {
    let current = find_allowlisted_sids();
    let saved = read_saved_sids();
    if current.iter().any(|sid| !saved.contains(sid)) {
        return enable_scoped_exemptions();
    }
    Ok(0)
}

#[cfg(not(target_os = "windows"))]
pub fn ensure_scoped_exemptions_synced() -> Result<usize, String> {
    Ok(0)
}

#[cfg(target_os = "windows")]
pub fn revert_scoped_exemptions() -> Result<usize, String> {
    let _guard = lock_uwp();
    let saved = read_saved_sids();
    if saved.is_empty() {
        return Ok(0);
    }
    let mut removed = 0usize;
    for sid in &saved {
        // Best-effort idempotent removal: if a SID was already removed or the
        // package was uninstalled, do not keep a stale entry or fail the toggle.
        if run_check_net_isolation("-d", sid) {
            removed += 1;
        }
    }
    let _ = write_saved_sids(&[]);
    Ok(removed)
}

#[cfg(not(target_os = "windows"))]
pub fn enable_scoped_exemptions() -> Result<usize, String> {
    Ok(0)
}

#[cfg(not(target_os = "windows"))]
pub fn revert_scoped_exemptions() -> Result<usize, String> {
    let _ = fs::remove_file(state_path());
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_matches_known_packages_and_rejects_arbitrary() {
        assert!(matches_allowlisted_moniker(
            "Microsoft.WindowsStore_8wekyb3d8bbwe"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.GamingApp_8wekyb3d8bbwe"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.GamingServices_8wekyb3d8bbwe"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.StorePurchaseApp_8wekyb3d8bbwe"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.Services.Store.Engagement_8wekyb3d8bbwe"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.AAD.BrokerPlugin_cw5n1h2txyewy"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.AccountsControl_cw5n1h2txyewy"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.Windows.CloudExperienceHost_cw5n1h2txyewy"
        ));
        assert!(matches_allowlisted_moniker(
            "Microsoft.XboxGameCallableUI_cw5n1h2txyewy"
        ));
        assert!(matches_allowlisted_moniker("ROBLOXCORPORATION.ROBLOX_55nm5eh3cm0pr"));
        assert!(!matches_allowlisted_moniker("Contoso.ArbitraryApp_12345"));
    }

    #[test]
    fn sid_validation_and_idempotent_merge() {
        let valid = "S-1-15-2-123456-7890".to_string();
        let valid2 = "S-1-15-2-999999-1111".to_string();
        assert!(is_valid_appcontainer_sid(&valid));
        assert!(!is_valid_appcontainer_sid("S-1-5-21-1000"));
        assert!(!is_valid_appcontainer_sid("S-1-15-2-123 & calc"));

        let first = merge_unique_sids(&[], &[valid.clone(), valid2.clone(), "bad".to_string()]);
        assert_eq!(first, vec![valid.clone(), valid2.clone()]);
        // Second enable with overlapping SIDs must be idempotent (no duplicates).
        let second = merge_unique_sids(&first, &[valid.clone(), valid2.clone()]);
        assert_eq!(second, first);
    }
}
