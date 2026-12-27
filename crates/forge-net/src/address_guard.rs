use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HostRejection {
    #[error("target resolves to a private or special address")]
    PrivateOrSpecial,
    #[error("target host did not resolve")]
    Unresolvable,
}

struct Ipv4Block {
    network: Ipv4Addr,
    prefix_len: u32,
}

impl Ipv4Block {
    const fn new(network: Ipv4Addr, prefix_len: u32) -> Self {
        Self {
            network,
            prefix_len,
        }
    }

    fn contains(&self, ip: Ipv4Addr) -> bool {
        let mask = u32::MAX
            .checked_shl(u32::BITS - self.prefix_len)
            .unwrap_or(0);
        u32::from(ip) & mask == u32::from(self.network) & mask
    }
}

const THIS_NETWORK: Ipv4Block = Ipv4Block::new(Ipv4Addr::new(0, 0, 0, 0), 8);
const SHARED_ADDRESS_SPACE: Ipv4Block = Ipv4Block::new(Ipv4Addr::new(100, 64, 0, 0), 10);
const BENCHMARKING: Ipv4Block = Ipv4Block::new(Ipv4Addr::new(198, 18, 0, 0), 15);
const RESERVED_FOR_FUTURE_USE: Ipv4Block = Ipv4Block::new(Ipv4Addr::new(240, 0, 0, 0), 4);
const SPECIAL_IPV4_BLOCKS: [Ipv4Block; 4] = [
    THIS_NETWORK,
    SHARED_ADDRESS_SPACE,
    BENCHMARKING,
    RESERVED_FOR_FUTURE_USE,
];

struct Ipv6Block {
    network: Ipv6Addr,
    prefix_len: u32,
}

impl Ipv6Block {
    const fn new(network: Ipv6Addr, prefix_len: u32) -> Self {
        Self {
            network,
            prefix_len,
        }
    }

    fn contains(&self, ip: Ipv6Addr) -> bool {
        let mask = u128::MAX
            .checked_shl(u128::BITS - self.prefix_len)
            .unwrap_or(0);
        u128::from(ip) & mask == u128::from(self.network) & mask
    }
}

const SITE_LOCAL: Ipv6Block = Ipv6Block::new(Ipv6Addr::new(0xfec0, 0, 0, 0, 0, 0, 0, 0), 10);
const NAT64_LOCAL_USE: Ipv6Block =
    Ipv6Block::new(Ipv6Addr::new(0x64, 0xff9b, 1, 0, 0, 0, 0, 0), 48);
const NON_PUBLIC_IPV6_BLOCKS: [Ipv6Block; 2] = [SITE_LOCAL, NAT64_LOCAL_USE];

const IPV4_OCTET_COUNT: usize = 4;

struct Ipv4Embedding {
    block: Ipv6Block,
    ipv4_octet_offset: usize,
}

impl Ipv4Embedding {
    fn extract(&self, ip: Ipv6Addr) -> Option<Ipv4Addr> {
        if !self.block.contains(ip) {
            return None;
        }
        let octets = ip.octets();
        let embedded: &[u8; IPV4_OCTET_COUNT] =
            octets.get(self.ipv4_octet_offset..)?.first_chunk()?;
        Some(Ipv4Addr::from(*embedded))
    }
}

const NAT64_WELL_KNOWN: Ipv4Embedding = Ipv4Embedding {
    block: Ipv6Block::new(Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96),
    ipv4_octet_offset: 12,
};
const SIX_TO_FOUR: Ipv4Embedding = Ipv4Embedding {
    block: Ipv6Block::new(Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
    ipv4_octet_offset: 2,
};
const IPV4_EMBEDDINGS: [Ipv4Embedding; 2] = [NAT64_WELL_KNOWN, SIX_TO_FOUR];

fn unbracket(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|inner| inner.strip_suffix(']'))
        .unwrap_or(host)
}

pub fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    unbracket(host)
        .parse::<IpAddr>()
        .is_ok_and(|ip| ip.is_loopback())
}

pub(crate) fn is_local_host_literal(host: &str) -> bool {
    is_loopback_host(host)
        || unbracket(host)
            .parse::<IpAddr>()
            .is_ok_and(is_private_or_special)
}

pub fn ensure_public_ip_literal(host: &str) -> Result<(), HostRejection> {
    if host.is_empty() {
        return Err(HostRejection::Unresolvable);
    }
    match unbracket(host).parse::<IpAddr>() {
        Ok(ip) if is_private_or_special(ip) => Err(HostRejection::PrivateOrSpecial),
        Ok(_) | Err(_) => Ok(()),
    }
}

pub(crate) fn is_private_or_special(addr: IpAddr) -> bool {
    match addr {
        IpAddr::V4(ip) => is_private_or_special_v4(ip),
        IpAddr::V6(ip) => is_private_or_special_v6(ip),
    }
}

fn is_private_or_special_v4(ip: Ipv4Addr) -> bool {
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || SPECIAL_IPV4_BLOCKS.iter().any(|block| block.contains(ip))
}

fn is_private_or_special_v6(ip: Ipv6Addr) -> bool {
    if let Some(embedded) = ip.to_ipv4().or_else(|| embedded_ipv4(ip)) {
        return is_private_or_special_v4(embedded);
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        || NON_PUBLIC_IPV6_BLOCKS
            .iter()
            .any(|block| block.contains(ip))
}

fn embedded_ipv4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    IPV4_EMBEDDINGS
        .iter()
        .find_map(|embedding| embedding.extract(ip))
}

fn retain_public(
    addresses: impl IntoIterator<Item = SocketAddr>,
) -> Result<Vec<SocketAddr>, HostRejection> {
    let mut resolved_any = false;
    let public: Vec<SocketAddr> = addresses
        .into_iter()
        .inspect(|_| resolved_any = true)
        .filter(|addr| !is_private_or_special(addr.ip()))
        .collect();
    match (public.is_empty(), resolved_any) {
        (false, _) => Ok(public),
        (true, true) => Err(HostRejection::PrivateOrSpecial),
        (true, false) => Err(HostRejection::Unresolvable),
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PublicAddressResolver;

impl reqwest::dns::Resolve for PublicAddressResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let resolved = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|_| HostRejection::Unresolvable)?;
            let public = retain_public(resolved)?;
            let addrs: reqwest::dns::Addrs = Box::new(public.into_iter());
            Ok::<_, Box<dyn Error + Send + Sync>>(addrs)
        })
    }
}

pub(crate) fn host_rejection_cause(error: &(dyn Error + 'static)) -> Option<HostRejection> {
    let mut current = Some(error);
    while let Some(cause) = current {
        if let Some(rejection) = cause.downcast_ref::<HostRejection>() {
            return Some(*rejection);
        }
        current = cause.source();
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::dns::{Name, Resolve};
    use rstest::rstest;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    fn sock(s: &str) -> SocketAddr {
        SocketAddr::new(ip(s), 443)
    }

    mod is_private_or_special {
        use super::*;

        #[rstest]
        fn blocks_address(
            #[values(
                "127.0.0.1",
                "127.255.255.254",
                "::1",
                "10.0.0.1",
                "172.16.0.1",
                "192.168.1.1",
                "169.254.1.1",
                "169.254.169.254",
                "100.64.0.1",
                "fc00::1",
                "fe80::1",
                "224.0.0.1",
                "239.255.255.255",
                "ff02::1",
                "0.0.0.0",
                "0.0.0.1",
                "0.255.255.255",
                "::",
                "198.18.0.1",
                "198.19.255.255",
                "240.0.0.1",
                "255.255.255.254",
                "255.255.255.255",
                "::ffff:127.0.0.1",
                "::ffff:10.0.0.1",
                "::ffff:169.254.169.254",
                "::127.0.0.1",
                "64:ff9b::7f00:1",
                "64:ff9b::a00:1",
                "fec0::1",
                "2002:7f00:1::",
                "2002:a9fe:a9fe::",
                "64:ff9b:1::808:808",
                "64:ff9b:1::a00:1"
            )]
            addr: &str,
        ) {
            assert!(is_private_or_special(ip(addr)));
        }

        #[rstest]
        fn allows_public_address(
            #[values(
                "8.8.8.8",
                "1.1.1.1",
                "192.0.2.1",
                "198.51.100.1",
                "2606:4700::1",
                "::ffff:8.8.8.8",
                "64:ff9b::808:808",
                "2002:808:808::"
            )]
            addr: &str,
        ) {
            assert!(!is_private_or_special(ip(addr)));
        }

        #[rstest]
        fn blocks_ipv4_block_edge(
            #[values(
                "10.0.0.0",
                "10.255.255.255",
                "127.0.0.0",
                "169.254.0.0",
                "169.254.255.255",
                "192.168.0.0",
                "192.168.255.255",
                "224.0.0.0",
                "100.64.0.0",
                "100.127.255.255",
                "172.16.0.0",
                "172.31.255.255",
                "198.18.0.0",
                "198.19.255.255",
                "239.255.255.255",
                "240.0.0.0"
            )]
            addr: &str,
        ) {
            assert!(is_private_or_special(ip(addr)));
        }

        #[rstest]
        fn allows_ipv4_block_neighbour(
            #[values(
                "1.0.0.0",
                "9.255.255.255",
                "11.0.0.0",
                "126.255.255.255",
                "128.0.0.0",
                "169.253.255.255",
                "169.255.0.0",
                "192.167.255.255",
                "192.169.0.0",
                "100.63.255.255",
                "100.128.0.0",
                "172.15.255.255",
                "172.32.0.0",
                "198.17.255.255",
                "198.20.0.0",
                "223.255.255.255"
            )]
            addr: &str,
        ) {
            assert!(!is_private_or_special(ip(addr)));
        }

        #[rstest]
        fn blocks_ipv6_prefix_edge(
            #[values(
                "fc00::",
                "fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fe80::",
                "febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fec0::",
                "feff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "ff00::",
                "::ffff:0.0.0.0",
                "::ffff:100.64.0.0",
                "64:ff9b:1:ffff:ffff:ffff:ffff:ffff",
                "2002::",
                "2002:ffff:ffff:ffff:ffff:ffff:ffff:ffff"
            )]
            addr: &str,
        ) {
            assert!(is_private_or_special(ip(addr)));
        }

        #[rstest]
        fn allows_ipv6_prefix_neighbour(
            #[values(
                "fbff:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "fe00::1",
                "fe7f:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "::ffff:100.63.255.255",
                "64:ff9a::a00:1",
                "64:ff9b::1:a00:1",
                "64:ff9b:0:ffff:ffff:ffff:ffff:ffff",
                "64:ff9b:2::808:808",
                "2001:ffff:ffff:ffff:ffff:ffff:ffff:ffff",
                "2003::"
            )]
            addr: &str,
        ) {
            assert!(!is_private_or_special(ip(addr)));
        }
    }

    mod ensure_public_ip_literal {
        use super::*;

        #[rstest]
        #[case::bare_v4("10.0.0.1")]
        #[case::bare_v6("fe80::1")]
        #[case::bracketed_v6("[::1]")]
        fn rejects_private_literal(#[case] host: &str) {
            assert_eq!(
                ensure_public_ip_literal(host),
                Err(HostRejection::PrivateOrSpecial)
            );
        }

        #[rstest]
        #[case::localhost("localhost")]
        #[case::reserved_name("example.invalid")]
        fn defers_host_name(#[case] host: &str) {
            assert_eq!(ensure_public_ip_literal(host), Ok(()));
        }

        #[rstest]
        #[case::bare_v4("192.0.2.1")]
        #[case::bare_v6("2606:4700::1")]
        #[case::bracketed_v6("[2606:4700::1]")]
        fn accepts_public_literal(#[case] host: &str) {
            assert_eq!(ensure_public_ip_literal(host), Ok(()));
        }

        #[test]
        fn rejects_empty_host_as_unresolvable() {
            assert_eq!(
                ensure_public_ip_literal(""),
                Err(HostRejection::Unresolvable)
            );
        }
    }

    mod is_loopback_host {
        use super::*;

        #[rstest]
        #[case::localhost("localhost", true)]
        #[case::mixed_case_localhost("LocalHost", true)]
        #[case::v4_loopback("127.0.0.1", true)]
        #[case::v4_loopback_range("127.1.2.3", true)]
        #[case::bracketed_v6_loopback("[::1]", true)]
        #[case::bare_v6_loopback("::1", true)]
        #[case::mapped_v4_loopback("[::ffff:127.0.0.1]", false)]
        #[case::mapped_v4_loopback_hex("[::ffff:7f00:1]", false)]
        #[case::localhost_subdomain("localhost.example.com", false)]
        #[case::private_v4("10.0.0.1", false)]
        #[case::link_local_v6("[fe80::1]", false)]
        #[case::empty("", false)]
        fn classifies_host(#[case] host: &str, #[case] loopback: bool) {
            assert_eq!(is_loopback_host(host), loopback);
        }
    }

    mod retain_public {
        use super::*;

        #[test]
        fn reports_unresolvable_when_empty() {
            assert_eq!(
                retain_public(std::iter::empty()),
                Err(HostRejection::Unresolvable)
            );
        }

        #[test]
        fn reports_private_when_no_public_left() {
            assert_eq!(
                retain_public([sock("127.0.0.1"), sock("::1"), sock("10.0.0.1")]),
                Err(HostRejection::PrivateOrSpecial)
            );
        }

        #[test]
        fn keeps_public_in_order() {
            assert_eq!(
                retain_public([
                    sock("10.0.0.1"),
                    sock("192.0.2.1"),
                    sock("::ffff:127.0.0.1"),
                    sock("2606:4700::1"),
                ]),
                Ok(vec![sock("192.0.2.1"), sock("2606:4700::1")])
            );
        }
    }

    mod public_address_resolver {
        use super::*;

        #[tokio::test]
        async fn rejects_name_resolving_to_loopback() {
            let name: Name = "localhost".parse().unwrap();
            let Err(error) = PublicAddressResolver.resolve(name).await else {
                panic!("localhost must not resolve to a usable address");
            };
            assert_eq!(
                host_rejection_cause(error.as_ref()),
                Some(HostRejection::PrivateOrSpecial)
            );
        }

        #[tokio::test]
        async fn passes_public_literal_through() {
            let name: Name = "192.0.2.1".parse().unwrap();
            let Ok(addrs) = PublicAddressResolver.resolve(name).await else {
                panic!("a public literal must resolve");
            };
            let ips: Vec<IpAddr> = addrs.map(|addr| addr.ip()).collect();
            assert_eq!(ips, vec![ip("192.0.2.1")]);
        }
    }

    mod host_rejection_cause {
        use super::*;

        #[derive(Debug, thiserror::Error)]
        #[error("connect failed")]
        struct Wrapper(#[source] Box<dyn Error + Send + Sync>);

        #[test]
        fn finds_cause_through_nested_sources() {
            let nested = Wrapper(Box::new(Wrapper(Box::new(HostRejection::Unresolvable))));
            assert_eq!(
                host_rejection_cause(&nested),
                Some(HostRejection::Unresolvable)
            );
        }

        #[test]
        fn returns_none_for_unrelated_chain() {
            let unrelated = Wrapper(Box::new(std::io::Error::other("refused")));
            assert_eq!(host_rejection_cause(&unrelated), None);
        }
    }
}
