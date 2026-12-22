//! Helpers for the signed Tauri updater UI.

pub const DOWNLOAD_PAGE: &str = "https://ttmadethat.shop/ld-fdpi";
pub const ISSUE_NEW_PREFIX: &str = "https://github.com/LilDosto/LD-FDPI/issues/new";

#[cfg(windows)]
fn shell_open_url(target_url: &str, err_msg: &str) -> Result<(), String> {
    // Launch through the medium-integrity shell rather than spawning an elevated browser.
    let explorer = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("explorer.exe");
    std::process::Command::new(explorer)
        .arg(target_url)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|_| err_msg.to_string())
}

#[cfg(windows)]
pub fn open_download_page() -> Result<(), String> {
    shell_open_url(DOWNLOAD_PAGE, "İndirme sayfası açılamadı.")
}

#[cfg(windows)]
pub fn open_issue_url(url: &str) -> Result<(), String> {
    if !url.starts_with(ISSUE_NEW_PREFIX) || url.len() > 2400 {
        return Err("Geçersiz sorun bildirim adresi.".to_string());
    }
    shell_open_url(url, "Sorun bildirim sayfası açılamadı.")
}

#[cfg(not(windows))]
pub fn open_download_page() -> Result<(), String> {
    Err("Bu platformda desteklenmiyor.".to_string())
}

#[cfg(not(windows))]
pub fn open_issue_url(_url: &str) -> Result<(), String> {
    Err("Bu platformda desteklenmiyor.".to_string())
}
