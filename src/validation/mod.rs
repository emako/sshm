use std::env;
use std::net::IpAddr;
use std::path::Path;

use anyhow::{anyhow, Result};

const SSH_TOKEN_CHARS: &[char] = &['h', 'p', 'r', 'u', 'n', 'C', 'd', 'i', 'k', 'l', 'L', 'T'];

fn contains_ssh_token(s: &str) -> bool {
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            if let Some(&next) = chars.peek() {
                if SSH_TOKEN_CHARS.contains(&next) {
                    return true;
                }
            }
        }
    }
    false
}

/// Validates a hostname (RFC 1123 labels, IP addresses, or OpenSSH `%` tokens).
pub fn validate_hostname(hostname: &str) -> bool {
    if hostname.is_empty() || hostname.len() > 253 {
        return false;
    }
    if hostname.starts_with('.') || hostname.ends_with('.') || hostname.contains(' ') {
        return false;
    }
    if contains_ssh_token(hostname) {
        return true;
    }
    // RFC 1123: labels separated by '.', each 1..=63 chars, alphanumeric start/end, middle alphanumeric or '-'
    for label in hostname.split('.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        let bytes = label.as_bytes();
        if !bytes[0].is_ascii_alphanumeric() || !bytes[bytes.len() - 1].is_ascii_alphanumeric() {
            return false;
        }
        if !bytes
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return false;
        }
    }
    true
}

/// Validates an IPv4 or IPv6 address.
pub fn validate_ip(ip: &str) -> bool {
    ip.parse::<IpAddr>().is_ok()
}

/// Validates a TCP port string (empty defaults to 22; otherwise 1..=65535).
pub fn validate_port(port: &str) -> bool {
    if port.is_empty() {
        return true;
    }
    if port.bytes().any(|b| !b.is_ascii_digit()) {
        return false;
    }
    matches!(port.parse::<u16>(), Ok(1..=65535))
}

/// Validates an SSH Host alias name (1..=50 chars, no whitespace or `#`).
pub fn validate_host_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 50 {
        return false;
    }
    !name.contains([' ', '\t', '\n', '\r', '#'])
}

/// Expands `$VAR` and `${VAR}` environment variables in a path.
/// Returns `(expanded, has_undefined)`.
fn expand_env_vars(input: &str) -> (String, bool) {
    let mut out = String::with_capacity(input.len());
    let mut has_undefined = false;
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'$' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                if let Some(close_rel) = input[i + 2..].find('}') {
                    let var_name = &input[i + 2..i + 2 + close_rel];
                    if !var_name.is_empty() {
                        match env::var(var_name) {
                            Ok(val) => out.push_str(&val),
                            Err(_) => {
                                has_undefined = true;
                                out.push('$');
                                out.push_str(var_name);
                            }
                        }
                        i = i + 2 + close_rel + 1;
                        continue;
                    }
                }
            } else if i + 1 < bytes.len()
                && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
            {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                let var_name = &input[start..end];
                match env::var(var_name) {
                    Ok(val) => out.push_str(&val),
                    Err(_) => {
                        has_undefined = true;
                        out.push('$');
                        out.push_str(var_name);
                    }
                }
                i = end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    (out, has_undefined)
}

/// Validates an identity file path (optional; accepts SSH tokens, env vars, `~/`, and existing files).
pub fn validate_identity_file(path: &str) -> bool {
    if path.is_empty() {
        return true;
    }
    if contains_ssh_token(path) {
        return true;
    }
    let (expanded, has_undefined) = expand_env_vars(path);
    if has_undefined {
        return true;
    }
    let resolved = if let Some(rest) = expanded.strip_prefix("~/") {
        let Ok(home) = crate::config::get_home_dir() else {
            return false;
        };
        home.join(rest)
    } else {
        Path::new(&expanded).to_path_buf()
    };
    resolved.exists()
}

/// Validates all required and optional host fields.
pub fn validate_host(name: &str, hostname: &str, port: &str, identity: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(anyhow!("host name is required"));
    }
    if !validate_host_name(name) {
        return Err(anyhow!(
            "invalid host name: cannot contain spaces or special characters"
        ));
    }
    if hostname.trim().is_empty() {
        return Err(anyhow!("hostname/IP is required"));
    }
    if !validate_hostname(hostname) && !validate_ip(hostname) {
        return Err(anyhow!("invalid hostname or IP address format"));
    }
    if !validate_port(port) {
        return Err(anyhow!("port must be between 1 and 65535"));
    }
    if !identity.is_empty() && !validate_identity_file(identity) {
        return Err(anyhow!("identity file does not exist: {identity}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn test_validate_hostname() {
        let cases = [
            ("example.com", true),
            ("192.168.1.1", true),
            ("sub.example.com", true),
            ("localhost", true),
            ("", false),
            ("example .com", false),
            (".example.com", false),
            ("example.com.", false),
            ("invalid..hostname", false),
            ("my-server.com", true),
            ("1example.com", true),
            ("my-host-name-01.cwd.pub.domain.net", true),
            ("my--server.com", true),
            ("a.b.c.d.com", true),
            ("%h.server.com", true),
            ("server.com:%p", true),
            ("%r@server.com", true),
            ("%u.example.com", true),
            ("%n.domain.net", true),
            ("host-%C.com", true),
            ("%h.%u.server.com", true),
        ];
        for (input, want) in cases {
            assert_eq!(validate_hostname(input), want, "input={input:?}");
        }
        assert!(!validate_hostname(&"a".repeat(254)));
    }

    #[test]
    fn test_validate_ip() {
        assert!(validate_ip("192.168.1.1"));
        assert!(validate_ip("2001:db8::1"));
        assert!(validate_ip("127.0.0.1"));
        assert!(validate_ip("0.0.0.0"));
        assert!(!validate_ip("256.256.256.256"));
        assert!(!validate_ip(""));
        assert!(!validate_ip("example.com"));
    }

    #[test]
    fn test_validate_port() {
        assert!(validate_port(""));
        assert!(validate_port("1"));
        assert!(validate_port("22"));
        assert!(validate_port("80"));
        assert!(validate_port("65535"));
        assert!(!validate_port("0"));
        assert!(!validate_port("65536"));
        assert!(!validate_port("-1"));
        assert!(!validate_port("abc"));
        assert!(!validate_port("22 "));
    }

    #[test]
    fn test_validate_host_name() {
        assert!(validate_host_name("myserver"));
        assert!(validate_host_name("my-server"));
        assert!(validate_host_name("server1"));
        assert!(!validate_host_name(""));
        assert!(!validate_host_name(&"a".repeat(51)));
        assert!(!validate_host_name("my server"));
        assert!(!validate_host_name("my\tserver"));
        assert!(!validate_host_name("my\nserver"));
        assert!(!validate_host_name("my#server"));
    }

    #[test]
    fn test_validate_identity_and_host() {
        let dir = TempDir::new().unwrap();
        let key_path = dir.path().join("test_key");
        fs::write(&key_path, "dummy").unwrap();
        let key_str = key_path.to_string_lossy().to_string();

        assert!(validate_identity_file(""));
        assert!(validate_identity_file(&key_str));
        assert!(!validate_identity_file("/definitely/nonexistent/sshm_key_xyz"));
        assert!(validate_identity_file("$UNDEFINED_SSHM_VAR_XYZ_999/key"));
        assert!(validate_identity_file("%d/.ssh/id_rsa"));
        assert!(validate_identity_file("%h-key"));

        assert!(validate_host("myserver", "example.com", "22", "").is_ok());
        assert!(validate_host("myserver", "192.168.1.1", "2222", &key_str).is_ok());
        assert!(validate_host("myserver", "2001:db8::1", "22", "").is_ok());
        assert!(validate_host("", "example.com", "22", "").is_err());
        assert!(validate_host("my server", "example.com", "22", "").is_err());
        assert!(validate_host("myserver", "", "22", "").is_err());
        assert!(validate_host("myserver", "invalid..hostname", "22", "").is_err());
        assert!(validate_host("myserver", "example.com", "99999", "").is_err());
        assert!(validate_host("myserver", "example.com", "22", "/nonexistent_xyz").is_err());
        assert!(validate_host("myserver", "example.com", "22", "%d/.ssh/id_rsa").is_ok());
    }
}
