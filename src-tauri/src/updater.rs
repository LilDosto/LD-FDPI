//! Helpers for the signed Tauri updater UI.

pub const DOWNLOAD_PAGE: &str = "https://ttmadethat.shop/ld-fdpi";
pub const ISSUE_NEW_PREFIX: &str = "https://github.com/LilDosto/LD-FDPI/issues/new";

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
        || url.starts_with(ISSUE_NEW_PREFIX)
            && url
                .as_bytes()
                .get(ISSUE_NEW_PREFIX.len())
                .is_some_and(|b| *b == b'?');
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
}
