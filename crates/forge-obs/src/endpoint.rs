use forge_types::Secret;

use crate::error::ObsError;

pub(crate) const DEFAULT_OBS_PORT: u16 = 4455;

#[derive(Debug, Clone)]
pub struct ObsEndpoint {
    pub host: String,
    pub port: u16,
    pub password: Option<Secret>,
}

impl ObsEndpoint {
    pub fn new(host: &str, port: u16, password: &str) -> Self {
        Self {
            host: host.to_owned(),
            port,
            password: (!password.is_empty()).then(|| Secret::new(password)),
        }
    }

    pub fn parse(address: &str, password: &str) -> Result<Self, ObsError> {
        let (host, port) = parse_endpoint(address)?;
        Ok(Self::new(&host, port, password))
    }

    pub fn url(&self) -> String {
        format!("ws://{}:{}", self.host, self.port)
    }

    pub(crate) fn password(&self) -> Option<&str> {
        self.password.as_ref().map(Secret::expose)
    }
}

pub(crate) fn parse_endpoint(endpoint: &str) -> Result<(String, u16), ObsError> {
    let invalid = || ObsError::Connect(format!("invalid endpoint '{endpoint}'"));
    let trimmed = endpoint.trim();
    if trimmed.starts_with("wss://") {
        return Err(ObsError::Connect(
            "TLS endpoints (wss://) are not supported".to_owned(),
        ));
    }
    let without_scheme = trimmed.strip_prefix("ws://").unwrap_or(trimmed);
    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();

    let (host, port_text) = if authority.starts_with('[') {
        let close = authority.find(']').ok_or_else(invalid)?;
        let (host, rest) = authority.split_at(close + 1);
        let port_text = match rest {
            "" => None,
            rest => Some(rest.strip_prefix(':').ok_or_else(invalid)?),
        };
        (host, port_text)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port_text)) => (host, Some(port_text)),
            None => (authority, None),
        }
    };

    if host.is_empty() || (!host.starts_with('[') && host.contains(':')) {
        return Err(invalid());
    }
    let port = match port_text {
        Some(text) => text
            .parse::<u16>()
            .map_err(|_| ObsError::Connect(format!("invalid port in endpoint '{endpoint}'")))?,
        None => DEFAULT_OBS_PORT,
    };
    Ok((host.to_owned(), port))
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    mod parse_endpoint {
        use super::*;

        #[rstest]
        #[case::ws_scheme("ws://localhost:4455", "localhost", 4455)]
        #[case::bare_ipv4("192.168.1.10:4455", "192.168.1.10", 4455)]
        #[case::bare_host("localhost", "localhost", DEFAULT_OBS_PORT)]
        #[case::ws_without_port("ws://localhost", "localhost", DEFAULT_OBS_PORT)]
        #[case::max_port("localhost:65535", "localhost", 65535)]
        #[case::zero_port("localhost:0", "localhost", 0)]
        #[case::padded("  ws://localhost:4456  ", "localhost", 4456)]
        #[case::trailing_slash("ws://localhost:4456/", "localhost", 4456)]
        #[case::slash_without_port("ws://localhost/", "localhost", DEFAULT_OBS_PORT)]
        #[case::path_query_fragment("localhost:4456/obs?token=x#frag", "localhost", 4456)]
        #[case::bracketed_ipv6("[::1]", "[::1]", DEFAULT_OBS_PORT)]
        #[case::bracketed_ipv6_port("[::1]:4456", "[::1]", 4456)]
        #[case::ws_ipv6_port("ws://[fe80::1]:4456/", "[fe80::1]", 4456)]
        fn splits_host_and_port(#[case] input: &str, #[case] host: &str, #[case] port: u16) {
            assert_eq!(parse_endpoint(input).unwrap(), (host.to_owned(), port));
        }

        #[rstest]
        #[case::wss_host("wss://obs.example.com:4456")]
        #[case::wss_padded("  wss://localhost")]
        fn rejects_tls(#[case] input: &str) {
            let Err(ObsError::Connect(reason)) = parse_endpoint(input) else {
                panic!("{input} was accepted");
            };
            assert!(reason.contains("TLS"), "{reason}");
        }

        #[rstest]
        #[case::empty("")]
        #[case::scheme_only("ws://")]
        #[case::port_only(":4455")]
        #[case::slash_only("/")]
        #[case::unbracketed_ipv6("::1")]
        #[case::unbracketed_ipv6_port("::1:4455")]
        #[case::unclosed_bracket("[::1")]
        #[case::port_without_colon("[::1]4455")]
        #[case::bracketed_empty_port("[::1]:")]
        #[case::bracketed_text_port("[::1]:notaport")]
        fn rejects_unusable_authority(#[case] input: &str) {
            assert!(matches!(parse_endpoint(input), Err(ObsError::Connect(_))));
        }

        #[rstest]
        #[case::text("localhost:notaport")]
        #[case::empty("localhost:")]
        #[case::one_over_max("localhost:65536")]
        #[case::negative("localhost:-1")]
        #[case::inner_space("localhost:44 55")]
        fn rejects_invalid_port(#[case] input: &str) {
            let Err(ObsError::Connect(reason)) = parse_endpoint(input) else {
                panic!("{input} was accepted");
            };
            assert!(reason.contains("invalid port"), "{reason}");
        }
    }
}
