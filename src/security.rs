//! Security boundary for `samp-bridge`.
//!
//! Enforces three invariants:
//! 1. Only loopback peers (`127.0.0.1` / `::1`) may talk to the bridge.
//! 2. Only allowed browser origins (`https://samp.my`, `https://www.samp.my`,
//!    or local loopback development origins) may pass CORS / WebSocket upgrade checks.
//! 3. Outbound game traffic is strictly limited to public routable IPv4 addresses;
//!    private LAN, loopback, link-local, CGNAT, multicast, and `.local`/`.lan`
//!    hostnames are rejected.

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs};

const LOCAL_SUFFIXES: &[&str] = &[
    "local",
    "localhost",
    "home",
    "lan",
    "internal",
    "invalid",
    "test",
    "example",
    "arpa",
    "onion",
];

/// Returns `true` only if `ip` is a globally routable unicast IPv4 address.
///
/// Blocks RFC 1918 private ranges, loopback (`127.0.0.0/8`), link-local
/// (`169.254.0.0/16`), RFC 6598 CGNAT (`100.64.0.0/10`), multicast/reserved
/// (`>= 224.0.0.0`), documentation prefixes, benchmarking (`198.18.0.0/15`),
/// and `0.0.0.0/8`.
pub fn is_public_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && ((b == 0 && c == 0) || (b == 88 && c == 99)))
        || (a == 198 && (b == 18 || b == 19)))
}

/// Validates a DNS hostname before resolution, rejecting single-label names,
/// malformed labels, and local/internal suffixes.
pub fn valid_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    let host = host.strip_suffix('.').unwrap_or(host);
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let last = labels[labels.len() - 1].to_ascii_lowercase();
    if LOCAL_SUFFIXES.contains(&last.as_str()) || !last.bytes().any(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    labels.iter().all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Resolves a `host:port` string and guarantees that the result is a public
/// IPv4 address with a non-zero port.
pub fn resolve_public_endpoint(raw: &str) -> Result<SocketAddrV4, &'static str> {
    let trimmed = raw.trim();
    if let Ok(addr) = trimmed.parse::<SocketAddrV4>() {
        if !is_public_ipv4(*addr.ip()) || addr.port() == 0 {
            return Err("target must be a public IPv4 address with non-zero port");
        }
        return Ok(addr);
    }
    let (host, port_str) = trimmed
        .rsplit_once(':')
        .ok_or("target must be in host:port format")?;
    let port: u16 = port_str
        .parse()
        .map_err(|_| "target port must be a valid u16")?;
    if port == 0 || !valid_hostname(host) {
        return Err("target must be a public IPv4 address or public hostname");
    }

    let bare = host.trim_end_matches('.');
    let fqdn = format!("{bare}.");
    let lookup = (fqdn.as_str(), port)
        .to_socket_addrs()
        .or_else(|_| (bare, port).to_socket_addrs())
        .map_err(|_| "failed to resolve target hostname")?;

    let mut seen = HashSet::new();
    for addr in lookup {
        if let SocketAddr::V4(v4) = addr {
            if seen.insert(v4) && is_public_ipv4(*v4.ip()) {
                return Ok(v4);
            }
        }
    }
    Err("target did not resolve to a public IPv4 address")
}

/// Validates the HTTP `Origin` header for local bridge requests.
///
/// Only loopback peers are ever accepted. Allowed origins are:
/// - `https://samp.my`
/// - `https://www.samp.my`
/// - `http://127.0.0.1[:port]` / `http://localhost[:port]` (local dev)
/// - Any explicit entries in `allowed`
pub fn origin_allowed(origin: &str, peer: IpAddr, allowed: &[String]) -> bool {
    if !peer.is_loopback() || origin.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let Some((scheme, rest)) = origin.split_once("://") else {
        return false;
    };
    if rest.contains('/') || rest.contains('?') || rest.contains('@') || rest.is_empty() {
        return false;
    }
    if scheme == "https"
        && (rest.eq_ignore_ascii_case("samp.my") || rest.eq_ignore_ascii_case("www.samp.my"))
    {
        return true;
    }
    if scheme == "http" {
        let (host_part, port_ok) = match rest.split_once(':') {
            Some((h, p)) => (h, !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
            None => (rest, true),
        };
        if port_ok
            && (host_part.eq_ignore_ascii_case("127.0.0.1")
                || host_part.eq_ignore_ascii_case("localhost"))
        {
            return true;
        }
    }
    !allowed.is_empty() && allowed.iter().any(|a| a.eq_ignore_ascii_case(origin))
}

/// Validates the HTTP `Host` header against DNS rebinding attacks.
pub fn host_is_loopback(host: &str) -> bool {
    if host.is_empty() || host.bytes().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()) {
        return false;
    }
    let host_only = if let Some(rest) = host.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return false;
        };
        if !tail.is_empty()
            && !tail
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
        ipv6
    } else {
        match host.split_once(':') {
            Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => h,
            Some(_) => return false,
            None => host,
        }
    };
    host_only.eq_ignore_ascii_case("127.0.0.1")
        || host_only.eq_ignore_ascii_case("localhost")
        || host_only == "::1"
}

/// Builds CORS + Private Network Access headers for allowed browser origins.
pub fn local_cors_headers(origin: &str, peer: IpAddr, allowed: &[String]) -> String {
    if !origin.is_empty() && origin_allowed(origin, peer, allowed) {
        format!(
            "Access-Control-Allow-Origin: {origin}\r\nVary: Origin\r\nAccess-Control-Allow-Methods: GET, OPTIONS\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Private-Network: true\r\n"
        )
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_non_public_ipv4() {
        assert!(!is_public_ipv4(Ipv4Addr::new(127, 0, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(10, 0, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(172, 16, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(169, 254, 1, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(224, 0, 0, 1)));
        assert!(!is_public_ipv4(Ipv4Addr::new(0, 0, 0, 0)));
        assert!(!is_public_ipv4(Ipv4Addr::new(198, 18, 0, 1)));
        assert!(is_public_ipv4(Ipv4Addr::new(1, 1, 1, 1)));
        assert!(is_public_ipv4(Ipv4Addr::new(8, 8, 8, 8)));
    }

    #[test]
    fn blocks_local_hostnames() {
        assert!(!valid_hostname("localhost"));
        assert!(!valid_hostname("router.local"));
        assert!(!valid_hostname("printer.lan"));
        assert!(!valid_hostname("corp.internal"));
        assert!(!valid_hostname("-bad.example.com"));
        assert!(valid_hostname("play.example-server.net"));
    }

    #[test]
    fn enforces_origin_and_peer_loopback() {
        let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let remote = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));

        assert!(origin_allowed("https://samp.my", loopback, &[]));
        assert!(origin_allowed("https://www.samp.my", loopback, &[]));
        assert!(origin_allowed("http://127.0.0.1:8080", loopback, &[]));
        assert!(origin_allowed("http://localhost:3000", loopback, &[]));

        assert!(!origin_allowed("https://samp.my", remote, &[]));
        assert!(!origin_allowed("https://evil.example", loopback, &[]));
        assert!(!origin_allowed("https://samp.my.evil.example", loopback, &[]));
        assert!(!origin_allowed("http://samp.my", loopback, &[]));
        assert!(!origin_allowed("https://samp.my/path", loopback, &[]));
    }

    #[test]
    fn enforces_loopback_host_header() {
        assert!(host_is_loopback("127.0.0.1:8789"));
        assert!(host_is_loopback("localhost:8789"));
        assert!(host_is_loopback("[::1]:8789"));
        assert!(!host_is_loopback("rebind.attacker.example:8789"));
        assert!(!host_is_loopback("127.0.0.1:notaport"));
    }
}
