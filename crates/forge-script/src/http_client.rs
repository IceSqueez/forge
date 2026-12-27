use crate::error::ScriptError;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use forge_net::{
    CallClass, Gateway, GatewayFailure, GatewayRequest, GatewayResponse, HostRejection, Method,
    RequestBody, ResolvedTarget, TransportKind, ensure_public_ip_literal, is_loopback_host,
};
use tokio::runtime::Handle;

use crate::http_config::ScriptHttpConfig;

const HTTPS_SCHEME: &str = "https";
const HTTP_SCHEME: &str = "http";
const WILDCARD_PREFIX: &str = "*.";
const SCRIPT_CALL_CLASS: CallClass = CallClass::Media;
const NO_RUNTIME: &str = "no async runtime is available to run the request";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HttpResponse {
    pub status: u16,
    pub body: String,
    pub truncated: bool,
    pub headers: BTreeMap<String, String>,
    pub duration_ms: u64,
    pub url_normalized: String,
}

pub(crate) struct ScriptHttpClient {
    config: Arc<ScriptHttpConfig>,
    gateway: Gateway,
}

impl ScriptHttpClient {
    pub(crate) fn new(config: Arc<ScriptHttpConfig>) -> Result<Self, ScriptError> {
        let gateway = Gateway::user_directed(config.allow_local)
            .map_err(|error| ScriptError::HttpNetwork(error.to_string()))?;
        Ok(Self { config, gateway })
    }

    pub(crate) fn get(
        &self,
        url_str: &str,
        counter: &Arc<AtomicU32>,
    ) -> Result<HttpResponse, ScriptError> {
        self.call(
            GatewayRequest::absolute(Method::Get, url_str),
            url_str,
            counter,
        )
    }

    pub(crate) fn post(
        &self,
        url_str: &str,
        body: &str,
        counter: &Arc<AtomicU32>,
    ) -> Result<HttpResponse, ScriptError> {
        let request = GatewayRequest::absolute(Method::Post, url_str)
            .body(RequestBody::untyped(body.as_bytes().to_vec()));
        self.call(request, url_str, counter)
    }

    fn call(
        &self,
        request: GatewayRequest,
        url_str: &str,
        counter: &Arc<AtomicU32>,
    ) -> Result<HttpResponse, ScriptError> {
        let target = self.validate(url_str, counter)?;
        let runtime =
            Handle::try_current().map_err(|_| ScriptError::HttpNetwork(NO_RUNTIME.to_owned()))?;
        counter.fetch_add(1, Ordering::SeqCst);
        let request = request
            .class(SCRIPT_CALL_CLASS)
            .any_status_as_data()
            .truncate_body_at_cap()
            .body_cap(u64::from(self.config.max_response_bytes))
            .total_budget(Duration::from_millis(u64::from(self.config.timeout_ms)))
            .follow_redirects(false);
        let start = Instant::now();
        let response = runtime
            .block_on(self.gateway.send(request))
            .map_err(failure_error)?;
        Ok(script_response(response, start, normalize_url(&target)))
    }

    fn validate(
        &self,
        url_str: &str,
        counter: &Arc<AtomicU32>,
    ) -> Result<ResolvedTarget, ScriptError> {
        if counter.load(Ordering::SeqCst) >= self.config.max_calls_per_script {
            return Err(ScriptError::HttpRateLimitExceeded);
        }

        let target = ResolvedTarget::absolute(url_str)
            .map_err(|reason| ScriptError::HttpNetwork(reason.to_string()))?;
        let host = target.host();
        let scheme_permitted = match target.scheme() {
            HTTPS_SCHEME => true,
            HTTP_SCHEME => self.config.allow_local && is_loopback_host(host),
            _ => false,
        };
        if !scheme_permitted {
            return Err(ScriptError::HttpsRequired);
        }

        if !domain_allowed(host, &self.config.allowed_domains) {
            return Err(ScriptError::HttpDomainNotAllowed);
        }

        if !self.config.allow_local {
            ensure_public_ip_literal(host).map_err(rejection_error)?;
        }

        Ok(target)
    }
}

fn script_response(
    response: GatewayResponse,
    start: Instant,
    url_normalized: String,
) -> HttpResponse {
    HttpResponse {
        status: response.status(),
        truncated: response.truncated(),
        headers: response.headers().iter().cloned().collect(),
        body: String::from_utf8_lossy(response.body()).into_owned(),
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        url_normalized,
    }
}

fn rejection_error(rejection: HostRejection) -> ScriptError {
    match rejection {
        HostRejection::PrivateOrSpecial => ScriptError::HttpPrivateAddress,
        HostRejection::Unresolvable => ScriptError::HttpNetwork(rejection.to_string()),
    }
}

fn failure_error(failure: GatewayFailure) -> ScriptError {
    match failure {
        GatewayFailure::AddressRefused(rejection) => rejection_error(rejection),
        GatewayFailure::Transport(transport) if transport.kind() == TransportKind::Timeout => {
            ScriptError::HttpTimeout
        }
        GatewayFailure::Transport(transport) => {
            ScriptError::HttpNetwork(transport.cause().to_owned())
        }
        other => ScriptError::HttpNetwork(other.to_string()),
    }
}

fn normalize_url(target: &ResolvedTarget) -> String {
    format!("{}://{}{}", target.scheme(), target.host(), target.path())
}

fn domain_allowed(host: &str, allowed: &[String]) -> bool {
    if allowed.is_empty() {
        return false;
    }
    let host_lower = host.to_lowercase();
    allowed.iter().any(|d| {
        let d_lower = d.to_lowercase();
        if let Some(suffix) = d_lower.strip_prefix(WILDCARD_PREFIX) {
            host_lower == suffix || host_lower.ends_with(&format!(".{suffix}"))
        } else {
            d_lower == host_lower
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_net::InvalidRequest;
    use rstest::rstest;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn allowlisted(domains: &[&str]) -> Arc<ScriptHttpConfig> {
        Arc::new(ScriptHttpConfig {
            allowed_domains: domains.iter().map(|s| s.to_string()).collect(),
            ..ScriptHttpConfig::default()
        })
    }

    fn allowlisted_local(domains: &[&str]) -> Arc<ScriptHttpConfig> {
        Arc::new(ScriptHttpConfig {
            allowed_domains: domains.iter().map(|s| s.to_string()).collect(),
            allow_local: true,
            timeout_ms: 30_000,
            ..ScriptHttpConfig::default()
        })
    }

    fn fresh_counter() -> Arc<AtomicU32> {
        Arc::new(AtomicU32::new(0))
    }

    fn validate_url(client: &ScriptHttpClient, url: &str) -> Result<(), ScriptError> {
        client.validate(url, &fresh_counter()).map(|_| ())
    }

    async fn answering(template: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(template)
            .mount(&server)
            .await;
        server
    }

    async fn in_blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        tokio::task::spawn_blocking(work).await.unwrap()
    }

    async fn get_from(
        config: Arc<ScriptHttpConfig>,
        url: String,
    ) -> Result<HttpResponse, ScriptError> {
        in_blocking(move || {
            let client = ScriptHttpClient::new(config).unwrap();
            client.get(&url, &fresh_counter())
        })
        .await
    }

    fn local_server_config(server: &MockServer) -> Arc<ScriptHttpConfig> {
        allowlisted_local(&[server.address().ip().to_string().as_str()])
    }

    mod policy {
        use super::*;

        #[test]
        fn rejects_plain_http_url() {
            let client = ScriptHttpClient::new(allowlisted(&["example.com"])).unwrap();
            assert!(matches!(
                client.get("http://example.com/path", &fresh_counter()),
                Err(ScriptError::HttpsRequired)
            ));
        }

        #[test]
        fn rejects_domain_outside_allowlist() {
            let client = ScriptHttpClient::new(allowlisted(&["example.com"])).unwrap();
            assert!(matches!(
                client.get("https://other.com/", &fresh_counter()),
                Err(ScriptError::HttpDomainNotAllowed)
            ));
        }

        #[test]
        fn empty_allowlist_denies_all_domains() {
            let client = ScriptHttpClient::new(allowlisted(&[])).unwrap();
            assert!(matches!(
                client.get("https://example.com/", &fresh_counter()),
                Err(ScriptError::HttpDomainNotAllowed)
            ));
        }

        #[rstest]
        #[case::apex("https://example.com/")]
        #[case::subdomain_in_other_case("https://api.EXAMPLE.com/")]
        #[case::nested_subdomain("https://a.b.example.com/")]
        fn wildcard_entry_allows_matching_host(#[case] url: &str) {
            let client = ScriptHttpClient::new(allowlisted(&["*.Example.com"])).unwrap();
            assert!(!matches!(
                validate_url(&client, url),
                Err(ScriptError::HttpDomainNotAllowed)
            ));
        }

        #[rstest]
        #[case::shared_suffix("https://badexample.com/")]
        #[case::domain_as_prefix("https://example.com.evil.net/")]
        fn wildcard_entry_refuses_lookalikes(#[case] url: &str) {
            let client = ScriptHttpClient::new(allowlisted(&["*.Example.com"])).unwrap();
            assert!(matches!(
                validate_url(&client, url),
                Err(ScriptError::HttpDomainNotAllowed)
            ));
        }

        #[rstest]
        #[case::one_below_maximum(2, false)]
        #[case::at_maximum(3, true)]
        #[case::past_maximum(4, true)]
        fn call_limit_refuses_from_maximum_on(#[case] used: u32, #[case] refused: bool) {
            let config = Arc::new(ScriptHttpConfig {
                max_calls_per_script: 3,
                allowed_domains: vec!["example.com".into()],
                ..ScriptHttpConfig::default()
            });
            let client = ScriptHttpClient::new(config).unwrap();
            let outcome = client.validate("https://example.com/", &Arc::new(AtomicU32::new(used)));
            assert_eq!(
                matches!(outcome, Err(ScriptError::HttpRateLimitExceeded)),
                refused
            );
        }

        #[rstest]
        #[case::plain_http("http://example.com/")]
        #[case::unlisted_domain("https://other.com/")]
        #[case::private_address("https://10.0.0.1/")]
        #[case::userinfo("https://user:pw@example.com/")]
        #[case::malformed("not a url")]
        fn refused_call_does_not_consume_call_slot(#[case] url: &str) {
            let config = Arc::new(ScriptHttpConfig {
                max_calls_per_script: 1,
                allowed_domains: vec!["example.com".into(), "10.0.0.1".into()],
                ..ScriptHttpConfig::default()
            });
            let client = ScriptHttpClient::new(config).unwrap();
            let counter = fresh_counter();

            assert!(client.get(url, &counter).is_err());
            assert_eq!(counter.load(Ordering::SeqCst), 0);
        }

        #[rstest]
        #[case::malformed("not a url", InvalidRequest::MalformedUrl)]
        #[case::empty("", InvalidRequest::MalformedUrl)]
        #[case::userinfo(
            "https://user:hunter2@example.com/",
            InvalidRequest::EmbeddedCredentials
        )]
        fn invalid_url_fails_with_text_that_omits_url(
            #[case] url: &str,
            #[case] reason: InvalidRequest,
        ) {
            let client = ScriptHttpClient::new(allowlisted(&["example.com"])).unwrap();
            match client.get(url, &fresh_counter()).err() {
                Some(ScriptError::HttpNetwork(message)) => {
                    assert_eq!(message, reason.to_string());
                }
                other => panic!("expected a network error, got {other:?}"),
            }
        }

        #[test]
        fn imds_url_is_refused_as_private_address_without_allow_local() {
            let client = ScriptHttpClient::new(allowlisted(&["169.254.169.254"])).unwrap();
            assert!(matches!(
                client.get(
                    "https://169.254.169.254/latest/meta-data/",
                    &fresh_counter()
                ),
                Err(ScriptError::HttpPrivateAddress)
            ));
        }

        #[test]
        fn non_http_scheme_to_loopback_requires_https_even_with_allow_local() {
            let client = ScriptHttpClient::new(allowlisted_local(&["localhost"])).unwrap();
            assert!(matches!(
                validate_url(&client, "ftp://localhost/file"),
                Err(ScriptError::HttpsRequired)
            ));
        }

        #[rstest]
        #[case::name("localhost")]
        #[case::ipv4("127.0.0.1")]
        #[case::ipv6("[::1]")]
        fn plain_http_to_loopback_is_permitted_with_allow_local(#[case] host: &str) {
            let client = ScriptHttpClient::new(allowlisted_local(&[host])).unwrap();
            assert!(validate_url(&client, &format!("http://{host}:8080/")).is_ok());
        }

        #[rstest]
        #[case::private_ipv4("10.0.0.1")]
        #[case::mapped_loopback("[::ffff:127.0.0.1]")]
        fn plain_http_to_non_loopback_host_requires_https_with_allow_local(#[case] host: &str) {
            let client = ScriptHttpClient::new(allowlisted_local(&[host])).unwrap();
            assert!(matches!(
                validate_url(&client, &format!("http://{host}/")),
                Err(ScriptError::HttpsRequired)
            ));
        }
    }

    mod send {
        use super::*;

        #[test]
        fn call_outside_any_async_runtime_fails_as_network_error() {
            let client = ScriptHttpClient::new(allowlisted(&["example.com"])).unwrap();

            let outcome = client.get("https://example.com/", &fresh_counter()).err();

            assert!(
                matches!(&outcome, Some(ScriptError::HttpNetwork(message)) if message == NO_RUNTIME),
                "{outcome:?}"
            );
        }

        #[test]
        fn call_outside_any_async_runtime_keeps_call_slot() {
            let client = ScriptHttpClient::new(allowlisted(&["example.com"])).unwrap();
            let counter = fresh_counter();

            assert!(client.get("https://example.com/", &counter).is_err());
            assert_eq!(counter.load(Ordering::SeqCst), 0);
        }

        #[tokio::test]
        async fn https_localhost_is_refused_at_resolution_without_allow_local() {
            let outcome = get_from(
                allowlisted(&["localhost"]),
                "https://localhost:9/".to_owned(),
            )
            .await
            .err();

            assert!(
                matches!(outcome, Some(ScriptError::HttpPrivateAddress)),
                "{outcome:?}"
            );
        }

        #[tokio::test]
        async fn localhost_name_over_plain_http_is_reached_with_allow_local() {
            let server = answering(ResponseTemplate::new(200).set_body_string("hello")).await;
            let url = format!("http://localhost:{}/test", server.address().port());

            let result = get_from(allowlisted_local(&["localhost"]), url).await;

            assert_eq!(result.unwrap().status, 200);
        }

        #[tokio::test]
        async fn get_returns_status_body_and_headers() {
            let server = answering(
                ResponseTemplate::new(200)
                    .insert_header("x-trace", "t-1")
                    .set_body_string("hello"),
            )
            .await;

            let response = get_from(
                local_server_config(&server),
                format!("{}/test", server.uri()),
            )
            .await
            .unwrap();

            assert_eq!(
                (
                    response.status,
                    response.body.as_str(),
                    response.truncated,
                    response.headers.get("x-trace").map(String::as_str),
                ),
                (200, "hello", false, Some("t-1"))
            );
        }

        #[tokio::test]
        async fn get_reports_query_free_normalized_url() {
            let server = answering(ResponseTemplate::new(200)).await;
            let host = server.address().ip().to_string();

            let response = get_from(
                local_server_config(&server),
                format!("{}/test?token=QUERY-SECRET", server.uri()),
            )
            .await
            .unwrap();

            assert_eq!(response.url_normalized, format!("http://{host}/test"));
        }

        #[rstest]
        #[case::not_found(404, "missing")]
        #[case::unavailable(503, "down")]
        #[tokio::test]
        async fn error_status_comes_back_as_response(#[case] status: u16, #[case] body: &str) {
            let server = answering(ResponseTemplate::new(status).set_body_string(body)).await;

            let response = get_from(local_server_config(&server), format!("{}/x", server.uri()))
                .await
                .unwrap();

            assert_eq!((response.status, response.body.as_str()), (status, body));
        }

        #[tokio::test]
        async fn redirect_is_not_followed() {
            let server = answering(
                ResponseTemplate::new(302)
                    .insert_header("location", "/elsewhere")
                    .set_body_string("moved"),
            )
            .await;

            let response = get_from(local_server_config(&server), format!("{}/x", server.uri()))
                .await
                .unwrap();

            assert_eq!(
                (
                    response.status,
                    server.received_requests().await.unwrap().len()
                ),
                (302, 1)
            );
        }

        #[tokio::test]
        async fn post_sends_body_without_content_type() {
            let server = answering(ResponseTemplate::new(201)).await;
            let url = format!("{}/p", server.uri());
            let config = local_server_config(&server);

            let response = in_blocking(move || {
                let client = ScriptHttpClient::new(config).unwrap();
                client.post(&url, "payload-7", &fresh_counter())
            })
            .await
            .unwrap();

            let seen = server.received_requests().await.unwrap();
            assert_eq!(
                (
                    response.status,
                    seen[0].body.as_slice(),
                    seen[0].headers.get("content-type").is_some()
                ),
                (201, &b"payload-7"[..], false)
            );
        }

        #[tokio::test]
        async fn sent_call_consumes_slot_even_when_transport_fails() {
            const NEVER_LISTENING_PORT: u16 = 1;
            let config = Arc::new(ScriptHttpConfig {
                allowed_domains: vec!["127.0.0.1".into()],
                allow_local: true,
                max_calls_per_script: 1,
                ..ScriptHttpConfig::default()
            });

            let (first, second) = in_blocking(move || {
                let client = ScriptHttpClient::new(config).unwrap();
                let counter = fresh_counter();
                let url = format!("http://127.0.0.1:{NEVER_LISTENING_PORT}/");
                (
                    client.get(&url, &counter).err(),
                    client.get(&url, &counter).err(),
                )
            })
            .await;

            assert!(
                matches!(
                    (&first, &second),
                    (
                        Some(ScriptError::HttpNetwork(_)),
                        Some(ScriptError::HttpRateLimitExceeded)
                    )
                ),
                "{first:?} then {second:?}"
            );
        }

        #[tokio::test]
        async fn response_that_outlasts_timeout_fails_as_timeout() {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            tokio::spawn(async move {
                let mut held = Vec::new();
                while let Ok((stream, _)) = listener.accept().await {
                    held.push(stream);
                }
            });
            let config = Arc::new(ScriptHttpConfig {
                allowed_domains: vec!["127.0.0.1".into()],
                allow_local: true,
                timeout_ms: 200,
                ..ScriptHttpConfig::default()
            });

            let outcome = get_from(config, format!("http://127.0.0.1:{port}/"))
                .await
                .err();

            assert!(
                matches!(outcome, Some(ScriptError::HttpTimeout)),
                "{outcome:?}"
            );
        }

        #[rstest]
        #[case::at_cap(1024, false)]
        #[case::one_past_cap(1025, true)]
        #[case::far_past_cap(2048, true)]
        #[tokio::test]
        async fn response_is_truncated_only_past_configured_cap(
            #[case] length: usize,
            #[case] truncated: bool,
        ) {
            let server =
                answering(ResponseTemplate::new(200).set_body_string("x".repeat(length))).await;
            let config = Arc::new(ScriptHttpConfig {
                allowed_domains: vec![server.address().ip().to_string()],
                allow_local: true,
                max_response_bytes: 1024,
                timeout_ms: 30_000,
                ..ScriptHttpConfig::default()
            });

            let response = get_from(config, format!("{}/big", server.uri()))
                .await
                .unwrap();

            assert_eq!((response.truncated, response.body.len()), (truncated, 1024));
        }
    }
}
