//! Redaction for logs and diagnostics.
//!
//! Ensures sensitive tokens, keys, credentials, Windows profile names, and
//! non-public/peer IP addresses never reach a log file, diagnostic report, or
//! privacy-first issue template.

const SECRET_KEYS: &[&str] = &[
    "privatekey",
    "presharedkey",
    "preshared_key",
    "token",
    "secret",
    "password",
    "authorization",
    "app_secret",
];

const SAFE_IPS: &[&str] = &[
    "127.0.0.1",
    "1.1.1.1",
    "1.0.0.1",
    "8.8.8.8",
    "8.8.4.4",
    "9.9.9.9",
    "94.140.14.14",
    "0.0.0.0",
];

fn mask_user_paths(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let lower = line.to_ascii_lowercase();
    let mut i = 0;
    while i < line.len() {
        if let Some(rel) = lower[i..].find(":\\users\\") {
            let prefix_start = i + rel;
            let name_start = prefix_start + ":\\users\\".len();
            if prefix_start > 0 {
                out.push_str(&line[i..name_start]);
            } else {
                out.push_str(&line[i..name_start]);
            }
            let rest = &line[name_start..];
            let name_len = rest
                .find(['\\', '/', ' ', '"', '\'', ',', ';', ')', '}'])
                .unwrap_or(rest.len());
            if name_len > 0 {
                out.push_str("[USER]");
                i = name_start + name_len;
                continue;
            }
            i = name_start;
            continue;
        }
        out.push_str(&line[i..]);
        break;
    }
    out
}

fn mask_ipv4s(line: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'.');
            let mut j = i;
            let mut dots = 0usize;
            while j < bytes.len() && (bytes[j].is_ascii_digit() || bytes[j] == b'.') {
                if bytes[j] == b'.' {
                    dots += 1;
                }
                j += 1;
            }
            let next_is_ident = j < bytes.len() && bytes[j].is_ascii_alphanumeric();
            let candidate = &line[i..j];
            if !prev_is_ident
                && !next_is_ident
                && dots == 3
                && candidate.parse::<std::net::Ipv4Addr>().is_ok()
            {
                if SAFE_IPS.contains(&candidate) {
                    out.push_str(candidate);
                } else {
                    out.push_str("[REDACTED_IP]");
                }
                i = j;
                continue;
            }
            out.push_str(candidate);
            i = j;
            continue;
        }
        let ch = line[i..].chars().next();
        if let Some(c) = ch {
            out.push(c);
            i += c.len_utf8();
        } else {
            break;
        }
    }
    out
}

pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let lower = line.to_ascii_lowercase();
        if SECRET_KEYS.iter().any(|key| lower.contains(key)) {
            // Keep only the key name so diagnostics remain useful.
            if let Some((key, _)) = line.split_once('=') {
                out.push_str(&mask_user_paths(key.trim()));
                out.push_str(" = [REDACTED]\n");
            } else if let Some((key, _)) = line.split_once(':') {
                out.push_str(&mask_user_paths(key.trim()));
                out.push_str(": [REDACTED]\n");
            } else {
                out.push_str("[REDACTED]\n");
            }
        } else {
            let masked_path = mask_user_paths(line);
            out.push_str(&mask_ipv4s(&masked_path));
            out.push('\n');
        }
    }
    out
}

pub fn redact_line(text: &str) -> String {
    redact(text).trim_end_matches('\n').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets_user_paths_and_private_ips() {
        let input = "token=abc123\npath=C:\\Users\\Alice\\AppData\\Local\\LD-FDPI\nip=192.168.1.42 dns=1.1.1.1 loop=127.0.0.1\n";
        let out = redact(input);
        assert!(!out.contains("abc123"));
        assert!(!out.contains("Alice"));
        assert!(out.contains("[USER]"));
        assert!(!out.contains("192.168.1.42"));
        assert!(out.contains("[REDACTED_IP]"));
        assert!(out.contains("1.1.1.1"));
        assert!(out.contains("127.0.0.1"));
    }
}
