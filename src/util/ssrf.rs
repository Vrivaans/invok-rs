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

        if self.allow_private_networks
            || self.is_host_allowlisted(host)
            || self.is_ip_allowlisted(ip)
        {
            return Ok(());
        }

        if is_non_public_ip(ip) {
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
        // Benchmarking 198.18.0.0/15
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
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
}
