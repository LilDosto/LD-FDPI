//! Captive-portal assistant.
//!
//! Public Wi-Fi portals are login walls. There is no universal way to bypass an
//! authenticated or paid portal, and MAC cloning would be unauthorized and
//! disruptive. This module does the part that is safe and useful:
//!   * tests direct HTTPS (no local proxy) to see whether internet is already open,
//!   * probes the OS/browser captive-portal endpoints over plain HTTP,
//!   * returns the portal URL and opens it in the default browser.
//!
//! It never sends credentials, never clones a MAC address and never changes the
//! selected Normal/Game/Eduroam engine configuration.

use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const PROBE_TIMEOUT: Duration = Duration::from_millis(1800);
const MAX_BODY: usize = 16 * 1024;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptiveResult {
    /// online | portal | eduroam | blocked
    pub state: String,
    pub internet: bool,
    pub ssid: String,
    pub is_eduroam: bool,
    pub portal_url: Option<String>,
    pub opened: bool,
    pub detail: String,
}

struct HttpProbe {
    status: u16,
    location: Option<String>,
    body: String,
}

fn valid_portal_url(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let Some(authority) = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .and_then(|rest| rest.split(['/', '?', '#']).next())
    else {
        return false;
    };
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && url.len() <= 2048
        && !authority.contains('@')
        && !url
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || ch == '"')
}

fn normalize_portal(location: &str, host: &str) -> Option<String> {
    let location = location.trim();
    if valid_portal_url(location) {
        return Some(location.to_string());
    }
    if location.starts_with('/') && !location.contains('\\') {
        let url = format!("http://{host}{location}");
        return valid_portal_url(&url).then_some(url);
    }
    None
}

fn http_get(host: &str, path: &str) -> Option<HttpProbe> {
    let addresses: Vec<_> = (host, 80).to_socket_addrs().ok()?.collect();
    for address in addresses {
        let mut stream = match TcpStream::connect_timeout(&address, PROBE_TIMEOUT) {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
        let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: LD-FDPI-Captive/1.0\r\nAccept: text/html,*/*\r\nConnection: close\r\n\r\n"
        );
        if stream.write_all(request.as_bytes()).is_err() {
            continue;
        }

        let mut bytes = Vec::with_capacity(1024);
        let mut buffer = [0u8; 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let remaining = MAX_BODY.saturating_sub(bytes.len());
                    if remaining == 0 {
                        break;
                    }
                    bytes.extend_from_slice(&buffer[..read.min(remaining)]);
                }
                Err(_) => break,
            }
        }
        if bytes.is_empty() {
            continue;
        }

        let text = String::from_utf8_lossy(&bytes);
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
        let status = head
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|value| value.parse::<u16>().ok())
            .unwrap_or(0);
        let location = head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("location")
                .then(|| value.trim().to_string())
                .filter(|value| !value.is_empty())
        });
        return Some(HttpProbe {
            status,
            location,
            body: body.to_string(),
        });
    }
    None
}

fn probe_matches(host: &str, path: &str, probe: &HttpProbe) -> bool {
    match (host, path) {
        ("www.msftconnecttest.com", "/connecttest.txt") => {
            probe.status == 200 && probe.body.contains("Microsoft Connect Test")
        }
        ("detectportal.firefox.com", "/canonical.html") => {
            probe.status == 200 && probe.body.contains("success")
        }
        ("connectivitycheck.gstatic.com", "/generate_204") => probe.status == 204,
        ("captive.apple.com", "/hotspot-detect.html") => {
            probe.status == 200 && probe.body.contains("Success")
        }
        _ => false,
    }
}

fn discover_portal() -> Option<String> {
    let probes = [
        ("www.msftconnecttest.com", "/connecttest.txt"),
        ("detectportal.firefox.com", "/canonical.html"),
        ("connectivitycheck.gstatic.com", "/generate_204"),
        ("captive.apple.com", "/hotspot-detect.html"),
    ];

    for (host, path) in probes {
        let Some(probe) = http_get(host, path) else {
            continue;
        };
        if probe_matches(host, path, &probe) {
            continue;
        }
        if let Some(location) = probe
            .location
            .as_deref()
            .and_then(|value| normalize_portal(value, host))
        {
            return Some(location);
        }
        // A portal commonly rewrites the probe with 200/302/511. If the response
        // is not the probe's expected payload it is treated as a portal wall.
        let body = probe.body.to_ascii_lowercase();
        if probe.status != 204
            && (probe.status == 511
                || probe.status >= 300
                || body.contains("<html")
                || body.contains("<form")
                || body.contains("captive")
                || body.contains("portal"))
        {
            let url = format!("http://{host}{path}");
            if valid_portal_url(&url) {
                return Some(url);
            }
        }
    }
    None
}

fn https_ok(host: &str, path: &str) -> bool {
    let Ok(addresses) = (host, 443).to_socket_addrs() else {
        return false;
    };
    let connector = match native_tls::TlsConnector::builder().build() {
        Ok(connector) => connector,
        Err(_) => return false,
    };
    for address in addresses {
        let stream = match TcpStream::connect_timeout(&address, PROBE_TIMEOUT) {
            Ok(stream) => stream,
            Err(_) => continue,
        };
        let _ = stream.set_read_timeout(Some(PROBE_TIMEOUT));
        let _ = stream.set_write_timeout(Some(PROBE_TIMEOUT));
        let Ok(mut tls) = connector.connect(host, stream) else {
            continue;
        };
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: LD-FDPI-Captive/1.0\r\nConnection: close\r\n\r\n"
        );
        if tls.write_all(request.as_bytes()).is_ok() {
            let mut byte = [0u8; 1];
            if tls.read(&mut byte).is_ok() {
                return true;
            }
        }
    }
    false
}

fn internet_open() -> bool {
    https_ok("discord.com", "/") || https_ok("www.cloudflare.com", "/")
}

fn open_url(url: &str) -> Result<(), String> {
    if !valid_portal_url(url) {
        return Err("Geçersiz portal adresi.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        // Launch through the medium-integrity shell, not the elevated process.
        let explorer = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("explorer.exe");
        std::process::Command::new(explorer)
            .arg(url)
            .stdin(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("Portal tarayıcıda açılamadı: {e}"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = url;
        Err("Bu özellik yalnızca Windows'ta kullanılabilir.".to_string())
    }
}

pub fn connect_without_login() -> Result<CaptiveResult, String> {
    let wifi = crate::eduroam::wifi_status();
    let internet = internet_open();
    if internet {
        return Ok(CaptiveResult {
            state: "online".to_string(),
            internet: true,
            ssid: wifi.ssid,
            is_eduroam: wifi.is_eduroam,
            portal_url: None,
            opened: false,
            detail: "Doğrudan HTTPS erişimi var; oturum açmadan internet kullanılabilir."
                .to_string(),
        });
    }

    if wifi.is_eduroam {
        return Ok(CaptiveResult {
            state: "eduroam".to_string(),
            internet: false,
            ssid: wifi.ssid,
            is_eduroam: true,
            portal_url: None,
            opened: false,
            detail: "eduroam 802.1X kullanır; kurum hesabıyla Windows oturumu gerekir. \
                     Oturum açmadan bu ağın kimlik doğrulaması atlanamaz."
                .to_string(),
        });
    }

    if let Some(portal_url) = discover_portal() {
        let opened = open_url(&portal_url).is_ok();
        return Ok(CaptiveResult {
            state: "portal".to_string(),
            internet: false,
            ssid: wifi.ssid,
            is_eduroam: false,
            portal_url: Some(portal_url),
            opened,
            detail: if opened {
                "Captive portal algılandı ve tarayıcıda açıldı. Ücretsiz/açık portalda \
                 Devam/Accept'a basın; şifre veya ücret isteyen duvar oturum açmadan atlanamaz."
                    .to_string()
            } else {
                "Captive portal algılandı ancak tarayıcıda açılamadı. Adresi kopyalayıp \
                 tarayıcıda açın."
                    .to_string()
            },
        });
    }

    Ok(CaptiveResult {
        state: "blocked".to_string(),
        internet: false,
        ssid: wifi.ssid,
        is_eduroam: false,
        portal_url: None,
        opened: false,
        detail: "Doğrudan HTTPS yok ve bilinen captive-portal yoklamaları yanıt vermedi. \
                 Wi-Fi bağlantısını, DNS'i veya ağın proxy'sini kontrol edin."
            .to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portal_url_validation() {
        assert!(valid_portal_url("http://portal.example/login"));
        assert!(valid_portal_url("https://portal.example/"));
        assert!(!valid_portal_url("file:///etc/passwd"));
        assert!(!valid_portal_url("javascript:alert(1)"));
        assert!(!valid_portal_url("http://portal.example/a b"));
    }

    #[test]
    fn relative_portal_location() {
        assert_eq!(
            normalize_portal("/login", "portal.example").as_deref(),
            Some("http://portal.example/login")
        );
        assert_eq!(normalize_portal("https://x.example/a", "h"), Some("https://x.example/a".to_string()));
        assert_eq!(normalize_portal("\\\\evil", "h"), None);
    }
}
