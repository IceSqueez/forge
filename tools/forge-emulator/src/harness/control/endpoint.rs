use std::net::{IpAddr, SocketAddr};

use crate::EmulatorError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlEndpoint {
    url: String,
}

impl ControlEndpoint {
    pub fn loopback(host: &str, port: u16) -> Result<Self, EmulatorError> {
        if port == 0 {
            return Err(EmulatorError::ZeroPort);
        }
        let authority = if host.eq_ignore_ascii_case("localhost") {
            format!("localhost:{port}")
        } else {
            let bare = host
                .strip_prefix('[')
                .and_then(|inner| inner.strip_suffix(']'))
                .unwrap_or(host);
            match bare.parse::<IpAddr>() {
                Ok(ip) if ip.is_loopback() => SocketAddr::new(ip, port).to_string(),
                _ => {
                    return Err(EmulatorError::NonLoopbackHost {
                        host: host.to_owned(),
                    });
                }
            }
        };
        Ok(Self {
            url: format!("ws://{authority}/ws/v1/"),
        })
    }

    pub fn url(&self) -> &str {
        &self.url
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    mod control_url {
        use super::*;

        #[rstest]
        #[case::ipv4_loopback("127.0.0.1", 8081, "ws://127.0.0.1:8081/ws/v1/")]
        #[case::ipv4_loopback_range("127.10.0.1", 1, "ws://127.10.0.1:1/ws/v1/")]
        #[case::localhost_max_port("localhost", 65535, "ws://localhost:65535/ws/v1/")]
        #[case::localhost_mixed_case("LocalHost", 8081, "ws://localhost:8081/ws/v1/")]
        #[case::ipv6_loopback("::1", 8081, "ws://[::1]:8081/ws/v1/")]
        #[case::bracketed_ipv6_loopback("[::1]", 8081, "ws://[::1]:8081/ws/v1/")]
        fn builds_versioned_url_for(#[case] host: &str, #[case] port: u16, #[case] expected: &str) {
            let endpoint = ControlEndpoint::loopback(host, port).unwrap();
            assert_eq!(endpoint.url(), expected);
        }

        #[rstest]
        #[case::documentation_address("192.0.2.1")]
        #[case::ipv4_unspecified("0.0.0.0")]
        #[case::ipv6_unspecified("::")]
        #[case::ipv4_mapped_loopback("::ffff:127.0.0.1")]
        #[case::public_name("example.com")]
        #[case::localhost_subdomain("localhost.example.com")]
        #[case::loopback_ip_subdomain("127.0.0.1.example.com")]
        #[case::empty("")]
        fn refuses_host(#[case] host: &str) {
            let refusal = ControlEndpoint::loopback(host, 8081);
            assert!(
                matches!(&refusal, Err(EmulatorError::NonLoopbackHost { host: echoed }) if echoed == host),
                "got {refusal:?}"
            );
        }

        #[test]
        fn refuses_port_zero() {
            assert!(matches!(
                ControlEndpoint::loopback("127.0.0.1", 0),
                Err(EmulatorError::ZeroPort)
            ));
        }
    }
}
