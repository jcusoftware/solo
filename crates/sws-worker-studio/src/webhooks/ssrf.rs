//! Pure-Rust SSRF validation for outbound webhook URLs.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    InvalidLength,
    InvalidCharacters,
    NotHttps,
    FragmentNotAllowed,
    EmptyAuthority,
    UserinfoNotAllowed,
    PortNotAllowed,
    InvalidHost,
    PrivateOrReservedIp,
    ReservedHostname,
}

impl UrlError {
    pub fn code(self) -> &'static str {
        match self {
            UrlError::InvalidLength => "webhook_url_invalid_length",
            UrlError::InvalidCharacters => "webhook_url_invalid_chars",
            UrlError::NotHttps => "webhook_url_not_https",
            UrlError::FragmentNotAllowed => "webhook_url_fragment_not_allowed",
            UrlError::EmptyAuthority => "webhook_url_empty_authority",
            UrlError::UserinfoNotAllowed => "webhook_url_userinfo_not_allowed",
            UrlError::PortNotAllowed => "webhook_url_port_not_allowed",
            UrlError::InvalidHost => "webhook_url_invalid_host",
            UrlError::PrivateOrReservedIp => "webhook_url_private_ip",
            UrlError::ReservedHostname => "webhook_url_reserved_host",
        }
    }
}

/// Validate an outbound webhook URL against strict HTTPS and SSRF rules.
pub fn validate_webhook_url(raw: &str) -> Result<String, UrlError> {
    if !(12..=512).contains(&raw.len()) {
        return Err(UrlError::InvalidLength);
    }
    if raw.bytes().any(|b| b <= 0x20 || b == 0x7f) {
        return Err(UrlError::InvalidCharacters);
    }
    let Some(after_scheme) = raw.strip_prefix("https://") else {
        return Err(UrlError::NotHttps);
    };
    if raw.contains('#') {
        return Err(UrlError::FragmentNotAllowed);
    }

    let authority = after_scheme.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(UrlError::EmptyAuthority);
    }
    if authority.contains('@') {
        return Err(UrlError::UserinfoNotAllowed);
    }

    if authority.starts_with('[') {
        let Some(end) = authority.find(']') else {
            return Err(UrlError::InvalidHost);
        };
        let inner = &authority[1..end];
        let rest = &authority[end + 1..];
        if !rest.is_empty() && rest != ":443" {
            return Err(UrlError::PortNotAllowed);
        }
        let Ok(ip6) = Ipv6Addr::from_str(inner) else {
            return Err(UrlError::InvalidHost);
        };
        if is_blocked_ipv6(ip6) {
            return Err(UrlError::PrivateOrReservedIp);
        }
        return Ok(raw.to_string());
    }

    if authority.contains(']') {
        return Err(UrlError::InvalidHost);
    }

    let host = match authority.split_once(':') {
        Some((h, port)) => {
            if port != "443" || h.is_empty() {
                return Err(if port != "443" {
                    UrlError::PortNotAllowed
                } else {
                    UrlError::InvalidHost
                });
            }
            h
        }
        None => authority,
    };

    if host.contains(':') || host.is_empty() {
        return Err(UrlError::InvalidHost);
    }

    let host_lower = host.to_ascii_lowercase();
    if host_lower.starts_with('.') || host_lower.ends_with('.') || host_lower.contains("..") {
        return Err(UrlError::InvalidHost);
    }
    if !host_lower
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
    {
        return Err(UrlError::InvalidHost);
    }

    if let Some(ip4) = parse_obfuscated_ipv4(&host_lower) {
        if is_blocked_ipv4(ip4) {
            return Err(UrlError::PrivateOrReservedIp);
        }
        return Ok(raw.to_string());
    }

    if !host_lower.contains('.') {
        return Err(UrlError::ReservedHostname);
    }
    if host_lower == "localhost"
        || host_lower.ends_with(".localhost")
        || host_lower.ends_with(".local")
        || host_lower.ends_with(".internal")
        || host_lower.ends_with(".home.arpa")
    {
        return Err(UrlError::ReservedHostname);
    }

    Ok(raw.to_string())
}

fn parse_inet_part(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x") {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') {
        if !part.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
            return None;
        }
        return u32::from_str_radix(part, 8).ok();
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}

fn parse_obfuscated_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let mut vals = [0u32; 4];
    for (i, p) in parts.iter().enumerate() {
        vals[i] = parse_inet_part(p)?;
    }
    let addr = match parts.len() {
        1 => vals[0],
        2 => {
            if vals[0] > 0xff || vals[1] > 0xff_ffff {
                return None;
            }
            (vals[0] << 24) | vals[1]
        }
        3 => {
            if vals[0] > 0xff || vals[1] > 0xff || vals[2] > 0xffff {
                return None;
            }
            (vals[0] << 24) | (vals[1] << 16) | vals[2]
        }
        4 => {
            if vals[0] > 0xff || vals[1] > 0xff || vals[2] > 0xff || vals[3] > 0xff {
                return None;
            }
            (vals[0] << 24) | (vals[1] << 16) | (vals[2] << 8) | vals[3]
        }
        _ => return None,
    };
    Some(Ipv4Addr::from(addr))
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    a == 0 // 0.0.0.0/8
        || a == 10 // 10.0.0.0/8
        || (a == 100 && (64..=127).contains(&b)) // 100.64.0.0/10 CGNAT
        || a == 127 // 127.0.0.0/8 loopback
        || (a == 169 && b == 254) // 169.254.0.0/16 link-local
        || (a == 172 && (16..=31).contains(&b)) // 172.16.0.0/12
        || (a == 192 && b == 0 && c == 0) // 192.0.0.0/24
        || (a == 192 && b == 0 && c == 2) // 192.0.2.0/24 TEST-NET-1
        || (a == 192 && b == 168) // 192.168.0.0/16
        || (a == 198 && (18..=19).contains(&b)) // 198.18.0.0/15 benchmarking
        || (a == 198 && b == 51 && c == 100) // 198.51.100.0/24 TEST-NET-2
        || (a == 203 && b == 0 && c == 113) // 203.0.113.0/24 TEST-NET-3
        || a >= 224 // 224.0.0.0/4 multicast + 240.0.0.0/4 reserved
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    let segs = ip.segments();
    ip.is_unspecified() // ::
        || ip.is_loopback() // ::1
        || (segs[0] & 0xfe00) == 0xfc00 // fc00::/7
        || (segs[0] & 0xffc0) == 0xfe80 // fe80::/10
        || (segs[0] & 0xff00) == 0xff00 // ff00::/8
        || (segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0xffff) // ::ffff:0:0/96
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // 2001:db8::/32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_https_urls() {
        for url in [
            "https://hooks.example.com/webhook",
            "https://api.partner.org:443/v1/events?source=solo",
            "https://1.1.1.1/hook",
            "https://[2606:4700:4700::1111]/hook",
            "https://[2606:4700:4700::1111]:443/hook",
        ] {
            assert_eq!(validate_webhook_url(url), Ok(url.to_string()), "{url}");
        }
    }

    #[test]
    fn rejects_non_https_and_malformed() {
        assert_eq!(
            validate_webhook_url("http://hooks.example.com/hook"),
            Err(UrlError::NotHttps)
        );
        assert_eq!(
            validate_webhook_url("https://a.b"),
            Err(UrlError::InvalidLength)
        );
        assert_eq!(
            validate_webhook_url(&format!("https://hooks.example.com/{}", "a".repeat(500))),
            Err(UrlError::InvalidLength)
        );
        assert_eq!(
            validate_webhook_url("https://hooks.example.com/hook\n"),
            Err(UrlError::InvalidCharacters)
        );
        assert_eq!(
            validate_webhook_url("https://hooks.example.com/hook#frag"),
            Err(UrlError::FragmentNotAllowed)
        );
        assert_eq!(
            validate_webhook_url("https://user:pass@hooks.example.com/hook"),
            Err(UrlError::UserinfoNotAllowed)
        );
        assert_eq!(
            validate_webhook_url("https://hooks.example.com:8443/hook"),
            Err(UrlError::PortNotAllowed)
        );
        assert_eq!(
            validate_webhook_url("https://[2606:4700:4700::1111]:8443/hook"),
            Err(UrlError::PortNotAllowed)
        );
    }

    #[test]
    fn rejects_reserved_hostnames() {
        for url in [
            "https://localhost/hook",
            "https://sub.localhost/hook",
            "https://printer.local/hook",
            "https://metadata.internal/hook",
            "https://router.home.arpa/hook",
            "https://intranet/hook",
        ] {
            assert_eq!(
                validate_webhook_url(url),
                Err(UrlError::ReservedHostname),
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_private_and_obfuscated_ipv4() {
        for url in [
            "https://0.0.0.0/hook",
            "https://10.0.0.1/hook",
            "https://100.64.0.1/hook",
            "https://127.0.0.1/hook",
            "https://169.254.169.254/latest/meta-data/",
            "https://172.16.0.1/hook",
            "https://192.0.0.1/hook",
            "https://192.0.2.1/hook",
            "https://192.168.1.1/hook",
            "https://198.18.0.1/hook",
            "https://198.51.100.1/hook",
            "https://203.0.113.1/hook",
            "https://224.0.0.1/hook",
            "https://240.0.0.1/hook",
            "https://255.255.255.255/hook",
            // Obfuscated forms
            "https://2130706433/hook",
            "https://0x7f000001/hook",
            "https://017700000001/hook",
            "https://127.1/hook",
            "https://127.0.1/hook",
            "https://0177.0.0.1/hook",
            "https://0x7f.0x0.0x0.0x1/hook",
            "https://10.1/hook",
            "https://192.168.1/hook",
        ] {
            assert_eq!(
                validate_webhook_url(url),
                Err(UrlError::PrivateOrReservedIp),
                "{url}"
            );
        }
    }

    #[test]
    fn rejects_private_and_reserved_ipv6() {
        for url in [
            "https://[::]/hook",
            "https://[::1]/hook",
            "https://[fc00::1]/hook",
            "https://[fd12:3456:789a::1]/hook",
            "https://[fe80::1]/hook",
            "https://[ff02::1]/hook",
            "https://[::ffff:127.0.0.1]/hook",
            "https://[::ffff:169.254.169.254]/hook",
            "https://[2001:db8::1]/hook",
        ] {
            assert_eq!(
                validate_webhook_url(url),
                Err(UrlError::PrivateOrReservedIp),
                "{url}"
            );
        }
    }
}
