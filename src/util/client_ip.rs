use axum::http::HeaderMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::config::ClientIpMode;

pub fn resolve_client_ip(
    mode: &ClientIpMode,
    headers: &HeaderMap,
    remote_addr: Option<IpAddr>,
) -> String {
    let normalized_remote = remote_addr.map(|ip| normalize_ip_addr(&ip.to_string()));

    let trust_proxy = match mode {
        ClientIpMode::Direct => false,
        ClientIpMode::Cloudflare => true,
        ClientIpMode::Auto => remote_addr.map(is_trusted_proxy_ip).unwrap_or(false),
    };

    if trust_proxy {
        if let Some(cf) = header_str(headers, "cf-connecting-ip") {
            if let Some(valid) = parse_valid_ip(cf) {
                return valid;
            }
        }
        if let Some(xff) = header_str(headers, "x-forwarded-for") {
            if let Some(first) = xff.split(',').next() {
                if let Some(valid) = parse_valid_ip(first) {
                    return valid;
                }
            }
        }
        if let Some(xri) = header_str(headers, "x-real-ip") {
            if let Some(valid) = parse_valid_ip(xri) {
                return valid;
            }
        }
    }

    normalized_remote.unwrap_or_else(|| "unknown".to_string())
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn parse_valid_ip(raw: &str) -> Option<String> {
    let mut s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((ip_part, _zone)) = s.split_once('%') {
        s = ip_part;
    }
    if s.starts_with('[') && s.ends_with(']') && s.len() > 2 {
        s = &s[1..s.len() - 1];
    }
    s.parse::<IpAddr>()
        .ok()
        .map(|ip| ip.to_string().to_ascii_lowercase())
}

fn normalize_ip_addr(raw: &str) -> String {
    parse_valid_ip(raw).unwrap_or_else(|| "unknown".to_string())
}

pub fn is_trusted_proxy_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_trusted_v4(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return is_trusted_v4(mapped);
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || is_ipv6_link_local(v6)
                || is_ipv6_ula(v6)
                || is_ipv6_site_local(v6)
        }
    }
}

fn is_trusted_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || o[0] == 0
        // CGNAT 100.64.0.0/10
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
}

fn is_ipv6_link_local(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

fn is_ipv6_site_local(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfec0
}

fn is_ipv6_ula(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn direct_mode_ignores_forwarded_headers() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
        let ip = resolve_client_ip(
            &ClientIpMode::Direct,
            &headers,
            Some("127.0.0.1".parse().unwrap()),
        );
        assert_eq!(ip, "127.0.0.1");
    }

    #[test]
    fn auto_mode_trusts_loopback_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.5, 10.0.0.1"),
        );
        let ip = resolve_client_ip(
            &ClientIpMode::Auto,
            &headers,
            Some("127.0.0.1".parse().unwrap()),
        );
        assert_eq!(ip, "203.0.113.5");
    }

    #[test]
    fn auto_mode_rejects_untrusted_remote() {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", HeaderValue::from_static("1.2.3.4"));
        let ip = resolve_client_ip(
            &ClientIpMode::Auto,
            &headers,
            Some("8.8.8.8".parse().unwrap()),
        );
        assert_eq!(ip, "8.8.8.8");
    }

    #[test]
    fn cloudflare_prefers_cf_header() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "cf-connecting-ip",
            HeaderValue::from_static("[2001:db8::1]%eth0"),
        );
        headers.insert("x-forwarded-for", HeaderValue::from_static("9.9.9.9"));
        let ip = resolve_client_ip(
            &ClientIpMode::Cloudflare,
            &headers,
            Some("8.8.8.8".parse().unwrap()),
        );
        assert_eq!(ip, "2001:db8::1");
    }
}
