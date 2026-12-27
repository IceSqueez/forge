use std::collections::HashSet;
use std::net::{IpAddr, SocketAddr};

const SCHEMES: [&str; 2] = ["http", "https"];
const SCHEME_SEPARATOR: &str = "://";
const PORT_SEPARATOR: char = ':';
const IPV6_LITERAL_OPEN: char = '[';
const IPV6_LITERAL_CLOSE: char = ']';
const LOCALHOST: &str = "localhost";
const BEYOND_AUTHORITY_MARKERS: [char; 4] = ['/', '?', '#', '@'];

fn loopback_origins(port: u16) -> HashSet<String> {
    let mut origins = HashSet::new();
    for scheme in SCHEMES {
        origins.insert(format!("{scheme}://127.0.0.1:{port}"));
        origins.insert(format!("{scheme}://localhost:{port}"));
        origins.insert(format!("{scheme}://[::1]:{port}"));
    }
    origins
}

pub(crate) fn build_allowed_origins(bind_addr: SocketAddr, extra: &[String]) -> HashSet<String> {
    let mut origins = loopback_origins(bind_addr.port());
    for raw in extra {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            origins.insert(trimmed.to_ascii_lowercase());
        }
    }
    origins
}

pub(crate) fn is_origin_allowed(allowed: &HashSet<String>, origin_header: Option<&str>) -> bool {
    match origin_header {
        None => true,
        Some(raw) => allowed.contains(&raw.trim().to_ascii_lowercase()),
    }
}

pub(crate) fn accepts_origin(
    allowed: &HashSet<String>,
    origin_header: Option<&str>,
    host_header: Option<&str>,
) -> bool {
    is_origin_allowed(allowed, origin_header)
        || origin_matches_address_literal_host(origin_header, host_header)
}

pub(crate) fn accepts_host(allowed_origins: &HashSet<String>, host_header: &str) -> bool {
    let authority = host_header.trim().to_ascii_lowercase();
    if is_address_literal_authority(&authority) {
        return true;
    }
    let Some(name) = authority_host(&authority) else {
        return false;
    };
    allowed_origins
        .iter()
        .filter_map(|origin| origin_authority(origin))
        .filter_map(authority_host)
        .any(|allowed| allowed == name)
}

fn origin_authority(origin: &str) -> Option<&str> {
    SCHEMES.into_iter().find_map(|scheme| {
        origin
            .strip_prefix(scheme)
            .and_then(|rest| rest.strip_prefix(SCHEME_SEPARATOR))
    })
}

pub(crate) fn is_well_formed_origin(value: &str) -> bool {
    let trimmed = value.trim().to_ascii_lowercase();
    SCHEMES.into_iter().any(|scheme| {
        trimmed
            .strip_prefix(scheme)
            .and_then(|rest| rest.strip_prefix(SCHEME_SEPARATOR))
            .is_some_and(|authority| {
                !authority.is_empty() && !authority.contains(BEYOND_AUTHORITY_MARKERS)
            })
    })
}

fn origin_matches_address_literal_host(
    origin_header: Option<&str>,
    host_header: Option<&str>,
) -> bool {
    let (Some(origin), Some(host)) = (origin_header, host_header) else {
        return false;
    };
    let host = host.trim().to_ascii_lowercase();
    if !is_address_literal_authority(&host) {
        return false;
    }
    let origin = origin.trim().to_ascii_lowercase();
    SCHEMES.into_iter().any(|scheme| {
        origin
            .strip_prefix(scheme)
            .and_then(|rest| rest.strip_prefix(SCHEME_SEPARATOR))
            == Some(host.as_str())
    })
}

fn is_address_literal_authority(authority: &str) -> bool {
    match authority_host(authority) {
        Some(host) => host == LOCALHOST || host.parse::<IpAddr>().is_ok(),
        None => false,
    }
}

fn authority_host(authority: &str) -> Option<&str> {
    match authority.strip_prefix(IPV6_LITERAL_OPEN) {
        Some(rest) => {
            let (inside, after) = rest.split_once(IPV6_LITERAL_CLOSE)?;
            has_valid_optional_port(after).then_some(inside)
        }
        None => match authority.split_once(PORT_SEPARATOR) {
            Some((host, port)) => is_valid_port(port).then_some(host),
            None => Some(authority),
        },
    }
}

fn has_valid_optional_port(after: &str) -> bool {
    after.is_empty()
        || after
            .strip_prefix(PORT_SEPARATOR)
            .is_some_and(is_valid_port)
}

fn is_valid_port(port: &str) -> bool {
    port.bytes().all(|byte| byte.is_ascii_digit()) && port.parse::<u16>().is_ok()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn bind(raw: &str) -> SocketAddr {
        raw.parse().expect("socket addr")
    }

    fn six_loopback_origins(port: u16) -> HashSet<String> {
        HashSet::from([
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
            format!("http://[::1]:{port}"),
            format!("https://127.0.0.1:{port}"),
            format!("https://localhost:{port}"),
            format!("https://[::1]:{port}"),
        ])
    }

    fn allowlist_for_tests() -> HashSet<String> {
        build_allowed_origins(bind(ALLOWLIST_BIND), &[EXTRA_ORIGIN.to_owned()])
    }

    fn accepts(origin: &str, host: &str) -> bool {
        accepts_origin(&allowlist_for_tests(), Some(origin), Some(host))
    }

    const ALLOWLIST_BIND: &str = "127.0.0.1:8080";
    const ALLOWLIST_PORT: u16 = 8080;
    const EXTRA_ORIGIN: &str = "https://overlay.example.com";
    const LAN_AUTHORITY: &str = "192.168.1.4:8081";

    mod allowed_origins {
        use super::*;

        #[rstest]
        #[case::allowlist_bind(ALLOWLIST_BIND)]
        #[case::loopback_alias("127.0.0.5:8080")]
        #[case::wildcard("0.0.0.0:8080")]
        #[case::lan("192.0.2.10:8080")]
        #[case::ipv6("[2001:db8::1]:8080")]
        fn derives_six_loopback_origins_on_bind_port(#[case] raw: &str) {
            assert_eq!(
                build_allowed_origins(bind(raw), &[]),
                six_loopback_origins(ALLOWLIST_PORT)
            );
        }

        #[test]
        fn adds_extra_origins_trimmed_and_lowercased() {
            let extra = [
                "  https://Overlay.Example.COM  ".to_owned(),
                "\tHTTP://Dash.Test:3000\n".to_owned(),
            ];
            let mut expected = six_loopback_origins(8080);
            expected.insert("https://overlay.example.com".to_owned());
            expected.insert("http://dash.test:3000".to_owned());

            assert_eq!(
                build_allowed_origins(bind("127.0.0.1:8080"), &extra),
                expected
            );
        }

        #[rstest]
        #[case::none(&[])]
        #[case::empty(&[""])]
        #[case::whitespace(&["   ", "\t\n"])]
        fn ignores_blank_extra_origins(#[case] extra: &[&str]) {
            let extra: Vec<String> = extra.iter().map(|raw| (*raw).to_owned()).collect();

            assert_eq!(
                build_allowed_origins(bind("127.0.0.1:8080"), &extra),
                six_loopback_origins(8080)
            );
        }
    }

    mod origin_allowed {
        use super::*;

        #[rstest]
        #[case::empty_allowlist(HashSet::new())]
        #[case::populated_allowlist(allowlist_for_tests())]
        fn allows_absent_header(#[case] allowed: HashSet<String>) {
            assert!(is_origin_allowed(&allowed, None));
        }

        #[rstest]
        #[case::http_ipv4("http://127.0.0.1:8080")]
        #[case::https_ipv4("https://127.0.0.1:8080")]
        #[case::localhost("http://localhost:8080")]
        #[case::ipv6("http://[::1]:8080")]
        #[case::extra("https://overlay.example.com")]
        #[case::extra_mixed_case_padded("  HTTPS://Overlay.Example.COM  ")]
        fn allows_listed_origin(#[case] origin: &str) {
            assert!(is_origin_allowed(&allowlist_for_tests(), Some(origin)));
        }

        #[rstest]
        #[case::foreign_name("http://evil.example.com")]
        #[case::other_port("http://127.0.0.1:8081")]
        #[case::ws_scheme("ws://127.0.0.1:8080")]
        #[case::extra_wrong_scheme("http://overlay.example.com")]
        #[case::trailing_slash("http://127.0.0.1:8080/")]
        #[case::null("null")]
        #[case::empty("")]
        fn rejects_unlisted_origin(#[case] origin: &str) {
            assert!(!is_origin_allowed(&allowlist_for_tests(), Some(origin)));
        }
    }

    mod same_origin {
        use super::*;

        #[rstest]
        #[case::lan_http("http://192.168.1.4:8081", LAN_AUTHORITY)]
        #[case::lan_https("https://192.168.1.4:8081", LAN_AUTHORITY)]
        #[case::ipv6("http://[2001:db8::4]:8081", "[2001:db8::4]:8081")]
        #[case::ipv4_mapped("http://[::ffff:192.168.1.4]:8081", "[::ffff:192.168.1.4]:8081")]
        #[case::private_ten("http://10.0.0.5:9000", "10.0.0.5:9000")]
        #[case::localhost("http://localhost:9000", "localhost:9000")]
        #[case::no_port("http://192.168.1.4", "192.168.1.4")]
        #[case::port_zero("http://192.168.1.4:0", "192.168.1.4:0")]
        #[case::port_max("http://192.168.1.4:65535", "192.168.1.4:65535")]
        fn accepts_address_literal_authority(#[case] origin: &str, #[case] host: &str) {
            assert!(accepts(origin, host));
        }

        #[rstest]
        #[case::foreign("evil.example:8081")]
        #[case::mdns("forge.local:8081")]
        #[case::dotted_name("1.2.3.4.evil:8081")]
        #[case::ip_prefixed_name("192.168.1.4.evil.example:8081")]
        #[case::trailing_dot("192.168.1.4.:8081")]
        #[case::localhost_prefixed_name("localhost.evil.example:8081")]
        fn rejects_self_consistent_name_authority(#[case] authority: &str) {
            assert!(!accepts(&format!("http://{authority}"), authority));
        }

        #[rstest]
        #[case::foreign_https("https://evil.example")]
        #[case::foreign_http("http://evil.example:8081")]
        #[case::other_port("http://192.168.1.4:9999")]
        #[case::other_address("http://192.168.1.5:8081")]
        #[case::missing_port("http://192.168.1.4")]
        #[case::trailing_slash("http://192.168.1.4:8081/")]
        #[case::path("http://192.168.1.4:8081/overlays/alerts")]
        #[case::query("http://192.168.1.4:8081?q=1")]
        #[case::user("http://user@192.168.1.4:8081")]
        #[case::user_password("http://user:pass@192.168.1.4:8081")]
        #[case::ws_scheme("ws://192.168.1.4:8081")]
        #[case::file_scheme("file://192.168.1.4:8081")]
        #[case::scheme_relative("//192.168.1.4:8081")]
        #[case::no_scheme("192.168.1.4:8081")]
        #[case::null("null")]
        #[case::empty("")]
        fn rejects_authority_unequal_to_host(#[case] origin: &str) {
            assert!(!accepts(origin, LAN_AUTHORITY));
        }

        #[rstest]
        #[case::unbracketed_ipv6("2001:db8::4")]
        #[case::unbracketed_loopback("::1")]
        #[case::zone_id("[fe80::1%eth0]:8081")]
        #[case::encoded_zone_id("[fe80::1%25eth0]:8081")]
        #[case::junk_after_bracket("[2001:db8::4]x:8081")]
        #[case::unclosed_bracket("[2001:db8::4")]
        #[case::empty_brackets("[]:8081")]
        #[case::octal_octet("010.0.0.1:8081")]
        #[case::integer_address("3232235780:8081")]
        #[case::hex_address("0xc0a80104:8081")]
        #[case::empty("")]
        fn rejects_unusable_address_literal(#[case] host: &str) {
            assert!(!accepts(&format!("http://{host}"), host));
        }

        #[rstest]
        #[case::name_after_port("192.168.1.4:8081.evil.example")]
        #[case::localhost_name_after_port("localhost:8081.evil.example")]
        #[case::userinfo_after_port("192.168.1.4:8081@evil")]
        #[case::empty_port("192.168.1.4:")]
        #[case::negative("192.168.1.4:-1")]
        #[case::plus_sign("192.168.1.4:+8081")]
        #[case::over_u16("192.168.1.4:65536")]
        #[case::inner_space("192.168.1.4:80 81")]
        #[case::non_ascii_digit("192.168.1.4:8081\u{660}")]
        #[case::localhost_letters("localhost:x")]
        #[case::ipv6_letters("[2001:db8::4]:80x")]
        #[case::ipv6_empty_port("[2001:db8::4]:")]
        #[case::ipv6_over_u16("[2001:db8::4]:65536")]
        fn rejects_port_that_is_not_plain_u16(#[case] host: &str) {
            assert!(!accepts(&format!("http://{host}"), host));
        }

        #[rstest]
        #[case::ipv4_padded("  HTTP://192.168.1.4:8081  ", "\t192.168.1.4:8081\n")]
        #[case::ipv6_uppercase("HTTPS://[2001:DB8::4]:8081", "[2001:db8::4]:8081")]
        fn ignores_case_and_surrounding_whitespace(#[case] origin: &str, #[case] host: &str) {
            assert!(accepts(origin, host));
        }

        #[test]
        fn accepts_configured_origin_with_name_host() {
            assert!(accepts(EXTRA_ORIGIN, "overlay.example.com"));
        }
    }

    mod accepts_origin {
        use super::*;

        #[rstest]
        #[case::origin_without_host(Some("http://192.168.1.4:8081"), None, false)]
        #[case::absent_origin_with_host(None, Some(LAN_AUTHORITY), true)]
        #[case::absent_origin_without_host(None, None, true)]
        fn decides_without_full_pair(
            #[case] origin: Option<&str>,
            #[case] host: Option<&str>,
            #[case] accepted: bool,
        ) {
            assert_eq!(
                accepts_origin(&allowlist_for_tests(), origin, host),
                accepted
            );
        }
    }

    mod well_formed_origin {
        use super::*;

        #[rstest]
        #[case::ipv4_port("http://192.168.1.4:8081")]
        #[case::name("https://overlay.example.com")]
        #[case::no_port("http://localhost")]
        #[case::ipv6("http://[::1]:9515")]
        #[case::uppercase("HTTP://Overlay.Example.COM")]
        #[case::padded("  https://dash.test:3000  ")]
        fn accepts_bare_scheme_and_authority(#[case] origin: &str) {
            assert!(is_well_formed_origin(origin));
        }

        #[rstest]
        #[case::path("http://192.168.1.4:8081/overlays/alerts")]
        #[case::trailing_slash("http://192.168.1.4:8081/")]
        #[case::query("http://192.168.1.4:8081?q=1")]
        #[case::fragment("http://192.168.1.4:8081#frag")]
        #[case::userinfo("http://user:pass@192.168.1.4:8081")]
        #[case::http_without_authority("http://")]
        #[case::https_without_authority("https://")]
        #[case::ws_scheme("ws://192.168.1.4:8081")]
        #[case::file_scheme("file://192.168.1.4:8081")]
        #[case::scheme_relative("//192.168.1.4:8081")]
        #[case::single_slash("https:/dash.test")]
        #[case::unknown_scheme("httpx://dash.test")]
        #[case::null("null")]
        #[case::empty("")]
        fn rejects_anything_more_or_less(#[case] origin: &str) {
            assert!(!is_well_formed_origin(origin));
        }
    }

    mod host_allowed {
        use super::*;

        #[rstest]
        #[case::loopback_port("127.0.0.1:8080")]
        #[case::loopback("127.0.0.1")]
        #[case::lan_port_max("192.168.1.4:65535")]
        #[case::ipv6_loopback_port("[::1]:8080")]
        #[case::ipv6_loopback("[::1]")]
        #[case::ipv6_port_zero("[2001:db8::4]:0")]
        #[case::localhost("localhost")]
        #[case::localhost_port_zero("localhost:0")]
        #[case::localhost_uppercase("LOCALHOST:8080")]
        #[case::localhost_padded("  localhost:8080\t")]
        #[case::extra_origin_host("overlay.example.com")]
        #[case::extra_origin_other_port("overlay.example.com:8443")]
        #[case::extra_origin_mixed_case("Overlay.Example.COM:443")]
        fn accepts_host_rebinding_page_cannot_present(#[case] host: &str) {
            assert!(accepts_host(&allowlist_for_tests(), host));
        }

        #[rstest]
        #[case::foreign_port("evil.example:8080")]
        #[case::foreign("evil.example")]
        #[case::localhost_prefixed("localhost.evil.example:8080")]
        #[case::extra_prefixed("overlay.example.com.evil:8080")]
        #[case::extra_subdomain("evil.overlay.example.com")]
        #[case::extra_letters_port("overlay.example.com:abc")]
        #[case::extra_empty_port("overlay.example.com:")]
        #[case::localhost_empty_port("localhost:")]
        #[case::localhost_over_u16("localhost:65536")]
        #[case::localhost_plus_sign("localhost:+80")]
        #[case::ipv4_over_u16("127.0.0.1:65536")]
        #[case::unclosed_bracket("[::1")]
        #[case::zone_id("[fe80::1%25eth0]:8080")]
        #[case::origin_shaped("https://overlay.example.com")]
        #[case::empty("")]
        fn refuses_other_host(#[case] host: &str) {
            assert!(!accepts_host(&allowlist_for_tests(), host));
        }
    }
}
