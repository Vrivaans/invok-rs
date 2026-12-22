use ipnet::IpNet;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use url::Url;

use crate::error::AppError;

const METADATA_HOSTNAMES: &[&str] = &[
    "metadata.google.internal",
    "metadata.goog",
    "metadata",
    "instance-data",
    "instance-data.ec2.internal",
];

#[derive(Debug, Clone)]
pub struct SsrfValidator {
    allow_private_networks: bool,
    allowed_hostnames: Vec<String>,
    allowed_cidrs: Vec<IpNet>,
}

impl SsrfValidator {
    pub fn new(allow_private_networks: bool, allowed_hosts: &[String]) -> Self {
        let mut allowed_hostnames = Vec::new();
        let mut allowed_cidrs = Vec::new();

        for raw in allowed_hosts {
            let entry = raw.trim().to_ascii_lowercase();
            if entry.is_empty() {
                continue;
            }
            if let Ok(cidr) = entry.parse::<IpNet>() {
                allowed_cidrs.push(cidr);
            } else if let Ok(ip) = entry.parse::<IpAddr>() {
                allowed_cidrs.push(IpNet::from(ip));
            } else {
                allowed_hostnames.push(entry);
            }
        }

        Self {
            allow_private_networks,
            allowed_hostnames,
            allowed_cidrs,
        }
    }

    pub async fn validate_url(&self, raw_url: &str) -> Result<Vec<SocketAddr>, AppError> {
        let url = Url::parse(raw_url)
            .map_err(|e| AppError::BadRequest(format!("Invalid URL '{raw_url}': {e}")))?;

        match url.scheme() {
            "http" | "https" => {}
            other => {
                return Err(AppError::BadRequest(format!(
                    "Unsupported URL scheme: {other}"
                )));
            }
        }

        let host_raw = url
            .host_str()
            .ok_or_else(|| AppError::BadRequest("URL missing host".to_string()))?;

        let host = normalize_host(host_raw);
        if host.is_empty() {
            return Err(AppError::BadRequest("URL host is empty".to_string()));
        }

        if is_blocked_metadata_hostname(&host) {
            return Err(AppError::SsrfBlocked(format!(
                "SSRF blocked: metadata hostname '{host}' is forbidden"
            )));
        }

        let port = url.port_or_known_default().unwrap_or(80);
        let addrs: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
            vec![SocketAddr::new(ip, port)]
        } else {
            tokio::net::lookup_host((host.as_str(), port))
                .await
                .map_err(|_| AppError::BadRequest(format!("Could not resolve host: {host}")))?
                .collect()
        };

        if addrs.is_empty() {
            return Err(AppError::BadRequest(format!(
                "Could not resolve host: {host}"
            )));
        }

        for addr in &addrs {
            self.check_ip(&host, addr.ip())?;
        }

        Ok(addrs)
    }

    pub fn check_ip(&self, host: &str, ip: IpAddr) -> Result<(), AppError> {
        if is_always_blocked_metadata_ip(ip) {
            return Err(AppError::SsrfBlocked(format!(
                "SSRF blocked: metadata IP {ip} is forbidden"
            )));
        }

        let is_allowlisted = self.is_host_allowlisted(host) || self.is_ip_allowlisted(ip);
        if !check_ip_policy(ip, self.allow_private_networks, is_allowlisted) {
            return Err(AppError::SsrfBlocked(format!(
                "SSRF blocked: private or internal IP address {ip} is not allowed"
            )));
        }

        Ok(())
    }

    fn is_host_allowlisted(&self, host: &str) -> bool {
        let norm = normalize_host(host);
        self.allowed_hostnames.iter().any(|pattern| {
            if let Some(suffix) = pattern.strip_prefix("*.") {
                norm == suffix || norm.ends_with(&format!(".{suffix}"))
            } else {
                norm == *pattern
            }
        })
    }

    fn is_ip_allowlisted(&self, ip: IpAddr) -> bool {
        let normalized = unwrap_to_v4(ip).map(IpAddr::V4).unwrap_or(ip);
        self.allowed_cidrs
            .iter()
            .any(|cidr| cidr.contains(&ip) || cidr.contains(&normalized))
    }
}

pub struct SsrfSafeResolver {
    validator: Arc<SsrfValidator>,
}

impl SsrfSafeResolver {
    pub fn new(validator: Arc<SsrfValidator>) -> Self {
        Self { validator }
    }
}

impl Resolve for SsrfSafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let validator = Arc::clone(&self.validator);
        Box::pin(async move {
            let host = normalize_host(name.as_str());
            if host.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Empty host",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            if is_blocked_metadata_hostname(&host) {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("SSRF blocked: metadata hostname '{host}' is forbidden"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            let resolved: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
                vec![SocketAddr::new(ip, 0)]
            } else {
                tokio::net::lookup_host((host.as_str(), 0))
                    .await
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                    .collect()
            };

            if resolved.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("Could not resolve host: {host}"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }

            for addr in &resolved {
                if let Err(err) = validator.check_ip(&host, addr.ip()) {
                    return Err(Box::new(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        err.to_string(),
                    ))
                        as Box<dyn std::error::Error + Send + Sync>);
                }
            }

            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

pub fn normalize_host(host: &str) -> String {
    let mut s = host.trim().to_ascii_lowercase();
    if s.starts_with('[') && s.ends_with(']') && s.len() > 2 {
        s = s[1..s.len() - 1].to_string();
    }
    while s.ends_with('.') {
        s.pop();
    }
    s
}

pub fn is_blocked_metadata_hostname(host: &str) -> bool {
    let norm = normalize_host(host);
    METADATA_HOSTNAMES.iter().any(|m| *m == norm)
}

/// Pure IP allow/block policy suitable for exhaustive formal verification with Kani.
pub fn check_ip_policy(ip: IpAddr, allow_private_networks: bool, is_allowlisted: bool) -> bool {
    if is_always_blocked_metadata_ip(ip) {
        return false;
    }
    if allow_private_networks || is_allowlisted {
        return true;
    }
    !is_non_public_ip(ip)
}

fn is_always_blocked_metadata_ip(ip: IpAddr) -> bool {
    if let Some(v4) = unwrap_to_v4(ip) {
        let o = v4.octets();
        return matches!(
            o,
            [169, 254, 169, 254] | [169, 254, 170, 2] | [100, 100, 100, 200]
        );
    }
    if let IpAddr::V6(v6) = ip {
        return v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254];
    }
    false
}

fn unwrap_to_v4(ip: IpAddr) -> Option<Ipv4Addr> {
    match ip {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(v6) => {
            if let Some(mapped) = v6.to_ipv4_mapped() {
                return Some(mapped);
            }
            // IPv4-compatible ::a.b.c.d (excluding :: and ::1)
            let seg = v6.segments();
            if seg[0..6] == [0, 0, 0, 0, 0, 0] && (seg[6] != 0 || seg[7] > 1) {
                return Some(Ipv4Addr::from(((seg[6] as u32) << 16) | (seg[7] as u32)));
            }
            // NAT64 64:ff9b::/96
            if seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0] {
                return Some(Ipv4Addr::from(((seg[6] as u32) << 16) | (seg[7] as u32)));
            }
            None
        }
    }
}

pub fn is_non_public_ip(ip: IpAddr) -> bool {
    if let Some(v4) = unwrap_to_v4(ip) {
        return is_non_public_v4(v4);
    }
    match ip {
        IpAddr::V4(v4) => is_non_public_v4(v4),
        IpAddr::V6(v6) => is_non_public_v6(v6),
    }
}

fn is_non_public_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_unspecified()
        || o[0] == 0
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_private()
        || v4.is_multicast()
        || v4.is_broadcast()
        // CGNAT 100.64.0.0/10
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
        // IETF protocol assignments 192.0.0.0/24
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // Documentation TEST-NET-1 192.0.2.0/24
        || (o[0] == 192 && o[1] == 0 && o[2] == 2)
        // Benchmarking 198.18.0.0/15
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
        // Documentation TEST-NET-2 198.51.100.0/24
        || (o[0] == 198 && o[1] == 51 && o[2] == 100)
        // Documentation TEST-NET-3 203.0.113.0/24
        || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        // Reserved 240.0.0.0/4
        || o[0] >= 240
}

fn is_non_public_v6(v6: Ipv6Addr) -> bool {
    let seg = v6.segments();
    v6.is_unspecified()
        || v6.is_loopback()
        || v6.is_multicast()
        // Link-local fe80::/10
        || (seg[0] & 0xffc0) == 0xfe80
        // Site-local fec0::/10
        || (seg[0] & 0xffc0) == 0xfec0
        // ULA fc00::/7
        || (seg[0] & 0xfe00) == 0xfc00
        // 6to4 2002::/16 (can embed arbitrary IPv4)
        || seg[0] == 0x2002
        // Teredo 2001:0000::/32
        || (seg[0] == 0x2001 && seg[1] == 0x0000)
        // Documentation 2001:db8::/32
        || (seg[0] == 0x2001 && seg[1] == 0x0db8)
        // Benchmarking 2001:0002::/48
        || (seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0x0000)
        // Discard-only 0100::/64
        || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0)
        // Local-use NAT64 64:ff9b:1::/48
        || (seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_metadata_even_when_private_allowed() {
        let v = SsrfValidator::new(true, &["169.254.169.254".to_string()]);
        assert!(v
            .check_ip("169.254.169.254", "169.254.169.254".parse().unwrap())
            .is_err());
        assert!(v
            .check_ip(
                "mapped",
                "::ffff:169.254.169.254".parse::<IpAddr>().unwrap()
            )
            .is_err());
        assert!(v
            .check_ip(
                "nat64",
                "64:ff9b::169.254.169.254".parse::<IpAddr>().unwrap()
            )
            .is_err());
        assert!(v
            .check_ip("aws-v6", "fd00:ec2::254".parse::<IpAddr>().unwrap())
            .is_err());
    }

    #[test]
    fn blocks_private_and_allows_public_and_allowlist() {
        let v = SsrfValidator::new(
            false,
            &["*.internal.example".to_string(), "10.1.0.0/16".to_string()],
        );
        assert!(v
            .check_ip("evil.com", "127.0.0.1".parse().unwrap())
            .is_err());
        assert!(v
            .check_ip("evil.com", "192.168.1.5".parse().unwrap())
            .is_err());
        assert!(v
            .check_ip("evil.com", "100.64.0.1".parse().unwrap())
            .is_err());
        assert!(v
            .check_ip("api.github.com", "140.82.121.3".parse().unwrap())
            .is_ok());
        assert!(v
            .check_ip("svc.internal.example", "192.168.1.5".parse().unwrap())
            .is_ok());
        assert!(v.check_ip("db.local", "10.1.5.5".parse().unwrap()).is_ok());
    }

    #[test]
    fn blocks_hardened_v4_and_v6_special_ranges() {
        let v = SsrfValidator::new(false, &[]);
        for ip in [
            "192.0.2.1",
            "198.51.100.42",
            "203.0.113.99",
            "2002:7f00:1::",
            "2001:0000:4136:e378:8000:63bf:3fff:fdd2",
            "2001:db8::1",
            "2001:2::1",
            "100::1",
            "64:ff9b:1::1",
        ] {
            assert!(
                v.check_ip("test.example", ip.parse().unwrap()).is_err(),
                "expected {ip} to be blocked"
            );
        }
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn proof_ssrf_metadata_always_blocked_v4() {
        let allow_private: bool = kani::any();
        let allowlisted: bool = kani::any();
        let meta_ips = [
            Ipv4Addr::new(169, 254, 169, 254),
            Ipv4Addr::new(169, 254, 170, 2),
            Ipv4Addr::new(100, 100, 100, 200),
        ];
        for v4 in meta_ips {
            assert!(!check_ip_policy(IpAddr::V4(v4), allow_private, allowlisted));
        }
    }

    #[kani::proof]
    fn proof_ssrf_metadata_always_blocked_v6_variants() {
        let allow_private: bool = kani::any();
        let allowlisted: bool = kani::any();
        let variants = [
            Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254),
            Ipv6Addr::new(0, 0, 0, 0, 0, 0xffff, 0xa9fe, 0xa9fe),
            Ipv6Addr::new(0, 0, 0, 0, 0, 0, 0xa9fe, 0xa9fe),
            Ipv6Addr::new(0x0064, 0xff9b, 0, 0, 0, 0, 0xa9fe, 0xa9fe),
        ];
        for v6 in variants {
            assert!(!check_ip_policy(IpAddr::V6(v6), allow_private, allowlisted));
        }
    }

    #[kani::proof]
    fn proof_ssrf_all_v4_private_and_metadata_blocked() {
        let o: [u8; 4] = kani::any();
        let v4 = Ipv4Addr::from(o);
        let allowed = check_ip_policy(IpAddr::V4(v4), false, false);

        if o == [169, 254, 169, 254] || o == [169, 254, 170, 2] || o == [100, 100, 100, 200] {
            assert!(!allowed);
        }
        if o[0] == 0
            || o[0] == 10
            || o[0] == 127
            || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
            || (o[0] == 169 && o[1] == 254)
            || (o[0] == 172 && (16..=31).contains(&o[1]))
            || (o[0] == 192 && o[1] == 168)
            || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2))
            || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
            || (o[0] == 198 && o[1] == 51 && o[2] == 100)
            || (o[0] == 203 && o[1] == 0 && o[2] == 113)
            || o[0] >= 224
        {
            assert!(!allowed);
        }
    }

    #[kani::proof]
    fn proof_ssrf_all_v6_internal_and_mapped_blocked() {
        let seg: [u16; 8] = kani::any();
        let v6 = Ipv6Addr::from(seg);
        let allowed = check_ip_policy(IpAddr::V6(v6), false, false);

        if seg == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254]
            || seg == [0, 0, 0, 0, 0, 0, 0, 0]
            || seg == [0, 0, 0, 0, 0, 0, 0, 1]
            || (seg[0] & 0xff00) == 0xff00
            || (seg[0] & 0xffc0) == 0xfe80
            || (seg[0] & 0xffc0) == 0xfec0
            || (seg[0] & 0xfe00) == 0xfc00
            || seg[0] == 0x2002
            || (seg[0] == 0x2001 && seg[1] == 0x0000)
            || (seg[0] == 0x2001 && seg[1] == 0x0db8)
            || (seg[0] == 0x2001 && seg[1] == 0x0002 && seg[2] == 0x0000)
            || (seg[0] == 0x0100 && seg[1] == 0 && seg[2] == 0 && seg[3] == 0)
            || (seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2] == 0x0001)
        {
            assert!(!allowed);
        }
        // Embedded metadata IPv4 in IPv4-mapped, IPv4-compatible, or NAT64
        if (seg[6] == 0xa9fe && seg[7] == 0xa9fe)
            && ((seg[0..6] == [0, 0, 0, 0, 0, 0xffff])
                || (seg[0..6] == [0, 0, 0, 0, 0, 0])
                || (seg[0] == 0x0064 && seg[1] == 0xff9b && seg[2..6] == [0, 0, 0, 0]))
        {
            assert!(!allowed);
        }
    }
}
