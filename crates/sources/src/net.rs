use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::{
    error::Error as StdError,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs},
};
use url::{Host, Url};

pub(crate) const BLOCKED_ADDRESS_MESSAGE: &str = "Blocked local or private address";

#[derive(Debug)]
pub(crate) struct BlockedAddressError;

impl fmt::Display for BlockedAddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(BLOCKED_ADDRESS_MESSAGE)
    }
}

impl StdError for BlockedAddressError {}

/// Returns true only for globally routable unicast IPv4 addresses.
fn is_global_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    let this_network = a == 0; // 0.0.0.0/8 (includes unspecified 0.0.0.0)
    let cgnat = a == 100 && (b & 0b1100_0000) == 64; // 100.64.0.0/10
    let ietf_protocol = a == 192 && b == 0 && c == 0; // 192.0.0.0/24
    let benchmarking = a == 198 && (b == 18 || b == 19); // 198.18.0.0/15
    let reserved = a >= 240; // 240.0.0.0/4 (includes broadcast 255.255.255.255)

    !this_network
        && !ip.is_private()
        && !cgnat
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ietf_protocol
        && [a, b, c] != [192, 88, 99] // deprecated 6to4 relay prefix
        && !ip.is_documentation()
        && !benchmarking
        && !ip.is_multicast()
        && !ip.is_broadcast()
        && !reserved
}

/// Returns true only for globally routable unicast IPv6 addresses, including
/// checking IPv4-mapped (`::ffff:0:0/96`) and NAT64 (`64:ff9b::/96`) embedded forms.
fn is_global_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_global_ipv4(v4);
    }
    let s = ip.segments();
    // NAT64 well-known prefix 64:ff9b::/96 -> inspect embedded IPv4
    if s[0] == 0x0064 && s[1] == 0xff9b && s[2..6] == [0; 4] {
        let v4 = Ipv4Addr::from((u32::from(s[6]) << 16) | u32::from(s[7]));
        return is_global_ipv4(v4);
    }
    // Require allocated global unicast space. Exclude transition mechanisms
    // (Teredo and 6to4 can encode private IPv4), benchmarks and documentation.
    (s[0] & 0xe000) == 0x2000
        && s[0] != 0x2002
        && !(s[0] == 0x2001 && (s[1] == 0 || s[1] == 0x0db8 || (s[1] == 2 && s[2] == 0)))
        && !(s[0] == 0x3fff && s[1] < 0x1000)
}

pub(crate) fn is_global_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_global_ipv4(v4),
        IpAddr::V6(v6) => is_global_ipv6(v6),
    }
}

/// Rejects localhost, local mDNS hostnames, and all IP-literal hosts.
pub(crate) fn check_public_host(url: &Url) -> Result<(), &'static str> {
    let Some(host) = url.host() else {
        return Err(BLOCKED_ADDRESS_MESSAGE);
    };
    match host {
        Host::Ipv4(_) | Host::Ipv6(_) => {
            Err("Blocked local or private address (IP literals are not allowed)")
        }
        Host::Domain(domain) => {
            let normalized = domain.trim_end_matches('.').to_ascii_lowercase();
            if normalized.is_empty()
                || normalized == "localhost"
                || normalized.ends_with(".localhost")
                || normalized == "localhost.localdomain"
                || normalized.ends_with(".local")
                || normalized.parse::<IpAddr>().is_ok()
            {
                return Err("Blocked local or private address (local hostnames are not allowed)");
            }
            Ok(())
        }
    }
}

/// Returns true if any error in the cause chain is `BlockedAddressError`.
pub(crate) fn is_blocked_address_error(error: &(dyn StdError + 'static)) -> bool {
    let mut current: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(err) = current {
        if err.is::<BlockedAddressError>() {
            return true;
        }
        current = err.source();
    }
    false
}

/// DNS resolver that strips any non-global IP addresses before reqwest connects.
pub(crate) struct GlobalDnsResolver(pub Lookup);

/// Finds every address of a hostname, wanted or not.
pub(crate) type Lookup = fn(&str) -> std::io::Result<Vec<SocketAddr>>;

impl Default for GlobalDnsResolver {
    fn default() -> Self {
        Self(|host| Ok((host, 0u16).to_socket_addrs()?.collect()))
    }
}

impl Resolve for GlobalDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let lookup = self.0;
        Box::pin(async move {
            let resolved = tokio::task::spawn_blocking(move || lookup(&host))
                .await
                .map_err(|err| Box::new(err) as Box<dyn StdError + Send + Sync>)?
                .map_err(|err| Box::new(err) as Box<dyn StdError + Send + Sync>)?;

            if resolved.is_empty() {
                return Ok(Box::new(std::iter::empty()) as Addrs);
            }
            let global: Vec<SocketAddr> = resolved
                .into_iter()
                .filter(|addr| is_global_ip(addr.ip()))
                .collect();
            if global.is_empty() {
                return Err(Box::new(BlockedAddressError) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(global.into_iter()) as Addrs)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_ipv4_addresses() {
        let blocked = [
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "10.255.255.254",
            "100.64.0.1",
            "100.127.255.254",
            "127.0.0.1",
            "127.255.255.254",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.254",
            "192.0.0.1",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.0.1",
            "198.18.0.1",
            "198.19.255.254",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
            "239.255.255.255",
            "240.0.0.1",
            "255.255.255.255",
        ];
        for raw in blocked {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_global_ip(ip), "expected {raw} to be blocked");
        }

        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "100.63.255.255",
            "100.128.0.1",
            "140.82.121.4",
            "172.15.255.255",
            "172.32.0.1",
            "192.167.255.255",
            "192.169.0.1",
        ];
        for raw in allowed {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_global_ip(ip), "expected {raw} to be allowed");
        }
    }

    #[test]
    fn classifies_ipv6_and_mapped_addresses() {
        let blocked = [
            "::",
            "::1",
            "::127.0.0.1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:100.64.0.1",
            "::ffff:192.168.1.1",
            "::ffff:0.0.0.0",
            "::ffff:224.0.0.1",
            "::ffff:255.255.255.255",
            "64:ff9b::127.0.0.1",
            "64:ff9b::10.0.0.1",
            "64:ff9b:1::1.1.1.1",
            "100::1",
            "::ffff:0:127.0.0.1",
            "2002:7f00:1::1",
            "2001:0:1234::1",
            "3fff:fff::1",
            "4000::1",
            "fc00::1",
            "fd12:3456:789a::1",
            "fe80::1",
            "febf::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "2001:2::1",
        ];
        for raw in blocked {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(!is_global_ip(ip), "expected {raw} to be blocked");
        }

        let allowed = [
            "2606:4700:4700::1111",
            "2001:4860:4860::8888",
            "::ffff:1.1.1.1",
            "::ffff:93.184.216.34",
            "64:ff9b::1.1.1.1",
        ];
        for raw in allowed {
            let ip: IpAddr = raw.parse().unwrap();
            assert!(is_global_ip(ip), "expected {raw} to be allowed");
        }
    }

    #[test]
    fn check_public_host_blocks_localhost_and_ip_literals() {
        for raw in [
            "https://localhost/feed",
            "https://LOCALHOST./feed",
            "https://sub.localhost/feed",
            "https://localhost.localdomain/feed",
            "https://printer.local/feed",
            "https://127.0.0.1/feed",
            "https://10.0.0.1/feed",
            "https://169.254.169.254/latest/meta-data/",
            "https://1.1.1.1/feed",
            "https://[::1]/feed",
            "https://[::ffff:127.0.0.1]/feed",
            "https://2130706433/feed",
            "https://0x7f000001/feed",
        ] {
            let url = Url::parse(raw).unwrap();
            assert!(
                check_public_host(&url).is_err(),
                "expected {raw} to be rejected"
            );
        }

        for raw in [
            "https://api.github.com/repos/anthropics/claude-code/releases",
            "https://cursor.com/changelog/rss.xml",
            "https://docs.devin.ai/desktop/changelog",
        ] {
            let url = Url::parse(raw).unwrap();
            assert!(
                check_public_host(&url).is_ok(),
                "expected {raw} to be allowed"
            );
        }
    }

    #[tokio::test]
    async fn dns_resolver_blocks_localhost_resolution() {
        let name: Name = "localhost".parse().unwrap();
        let err = GlobalDnsResolver::default()
            .resolve(name)
            .await
            .err()
            .unwrap();
        assert!(
            is_blocked_address_error(err.as_ref()),
            "expected BlockedAddressError, got: {err}"
        );
    }
}
