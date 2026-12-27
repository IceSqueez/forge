use std::sync::Arc;
use std::time::Duration;

use crate::gateway_support::{Harness, platform, received};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    Gateway, GatewayBuildError, GatewayFailure, GatewayProfile, GatewayRequest, GatewayTimings,
    HostRejection, InvalidRequest, Method, MultipartBody, RateLimitOutcome, RequestBody,
};
use forge_types::Secret;
use rstest::rstest;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn ok_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK))
        .mount(&server)
        .await;
    server
}

fn build(raw: &str, profile: GatewayProfile) -> Result<Gateway, GatewayBuildError> {
    Gateway::new(
        raw,
        Arc::new(RecordingRateLimiter::granting()),
        profile,
        None,
    )
}

fn guarded() -> GatewayProfile {
    GatewayProfile::user_directed(false)
}

mod base_url {
    use super::*;

    #[rstest]
    #[case::malformed_text("not a url", platform(), GatewayBuildError::MalformedBase)]
    #[case::relative("/relative/path", platform(), GatewayBuildError::MalformedBase)]
    #[case::mailto("mailto:ops@example.com", platform(), GatewayBuildError::MalformedBase)]
    #[case::http_remote("http://api.example.com", platform(), GatewayBuildError::InsecureBase)]
    #[case::http_literal("http://192.0.2.10", platform(), GatewayBuildError::InsecureBase)]
    #[case::ftp_loopback("ftp://127.0.0.1", platform(), GatewayBuildError::InsecureBase)]
    #[case::ws_loopback("ws://localhost", platform(), GatewayBuildError::InsecureBase)]
    #[case::user_password(
        "https://user:pw@api.example.com",
        platform(),
        GatewayBuildError::EmbeddedCredentials
    )]
    #[case::user_only(
        "https://user@api.example.com",
        platform(),
        GatewayBuildError::EmbeddedCredentials
    )]
    #[case::query(
        "https://api.example.com/v1?key=1",
        platform(),
        GatewayBuildError::QueryOrFragment
    )]
    #[case::fragment(
        "https://api.example.com/v1#top",
        platform(),
        GatewayBuildError::QueryOrFragment
    )]
    #[case::guarded_private_v4(
        "https://10.0.0.1",
        guarded(),
        GatewayBuildError::AddressRefused(HostRejection::PrivateOrSpecial)
    )]
    #[case::guarded_loopback(
        "http://127.0.0.1:8080",
        guarded(),
        GatewayBuildError::AddressRefused(HostRejection::PrivateOrSpecial)
    )]
    #[case::guarded_ula(
        "https://[fd00::1]",
        guarded(),
        GatewayBuildError::AddressRefused(HostRejection::PrivateOrSpecial)
    )]
    fn rejects_unsafe_shape(
        #[case] raw: &str,
        #[case] profile: GatewayProfile,
        #[case] expected: GatewayBuildError,
    ) {
        assert_eq!(build(raw, profile).unwrap_err(), expected);
    }

    #[rstest]
    #[case::https("https://api.example.com/v1", platform())]
    #[case::loopback_v4("http://127.0.0.1:9000", platform())]
    #[case::loopback_v4_range("http://127.8.0.1", platform())]
    #[case::localhost("http://localhost:9000/api", platform())]
    #[case::localhost_upper("http://LOCALHOST", platform())]
    #[case::loopback_v6("http://[::1]:9000", platform())]
    #[case::https_private_platform("https://10.0.0.1", platform())]
    #[case::https_private_allow_local("https://10.0.0.1", GatewayProfile::user_directed(true))]
    #[case::https_guarded("https://api.example.com", guarded())]
    fn accepts_safe_base(#[case] raw: &str, #[case] profile: GatewayProfile) {
        assert!(build(raw, profile).is_ok());
    }
}

mod request_path {
    use super::*;

    #[rstest]
    #[case::plain_join("/v1", "users", "/v1/users")]
    #[case::leading_slash("/v1", "/users", "/v1/users")]
    #[case::trailing_base_slash("/v1/", "users", "/v1/users")]
    #[case::doubled_slash("/v1/", "//users", "/v1/users")]
    #[case::root_base("", "users/42", "/users/42")]
    #[case::nested_base("/api/v2", "webhooks/1/abc", "/api/v2/webhooks/1/abc")]
    #[tokio::test]
    async fn appends_to_base_path(
        #[case] base_path: &str,
        #[case] path: &str,
        #[case] expected: &str,
    ) {
        let server = ok_server().await;
        let harness = Harness::new(&format!("{}{base_path}", server.uri()), platform());
        harness.ok(GatewayRequest::get(path)).await;
        let seen = received(&server).await;
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].url.path(), expected);
    }
}

#[tokio::test]
async fn encodes_query_pairs() {
    let server = ok_server().await;
    let harness = Harness::new(&server.uri(), platform());
    harness
        .ok(GatewayRequest::get("search")
            .query("q", "a b&c")
            .secret_query("key", Secret::new("k=1")))
        .await;
    let seen = received(&server).await;
    let pairs: Vec<(String, String)> = seen[0]
        .url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("q".to_owned(), "a b&c".to_owned()),
            ("key".to_owned(), "k=1".to_owned())
        ]
    );
}

mod invalid_request {
    use super::*;

    #[rstest]
    #[case::query_in_path(GatewayRequest::get("users?id=1"), InvalidRequest::QueryInPath)]
    #[case::fragment_in_path(GatewayRequest::get("users#frag"), InvalidRequest::QueryInPath)]
    #[case::absolute_url(
        GatewayRequest::absolute(Method::Get, "http://127.0.0.1:9/users"),
        InvalidRequest::AbsoluteUrlNotAllowed
    )]
    #[case::bad_header_name(
        GatewayRequest::get("users").header("bad name", "v"),
        InvalidRequest::InvalidHeader
    )]
    #[case::header_newline(
        GatewayRequest::get("users").header("x-trace", "line\nbreak"),
        InvalidRequest::InvalidHeader
    )]
    #[case::api_key_bad_name(
        GatewayRequest::get("users").api_key("bad header", Secret::new("k")),
        InvalidRequest::InvalidHeader
    )]
    #[case::bearer_newline(
        GatewayRequest::get("users").bearer(Secret::new("tok\nen")),
        InvalidRequest::InvalidHeader
    )]
    #[case::empty_scheme(
        GatewayRequest::get("users").authorization("", Secret::new("tok")),
        InvalidRequest::InvalidHeader
    )]
    #[case::scheme_space(
        GatewayRequest::get("users").authorization("O Auth", Secret::new("tok")),
        InvalidRequest::InvalidHeader
    )]
    #[case::scheme_token_newline(
        GatewayRequest::get("users").authorization("OAuth", Secret::new("tok\nen")),
        InvalidRequest::InvalidHeader
    )]
    #[case::raw_content_type(
        GatewayRequest::post("users").body(RequestBody::raw("text/plain\nx", b"x".to_vec())),
        InvalidRequest::InvalidContentType
    )]
    #[case::multipart_mime(
        GatewayRequest::post("users").body(MultipartBody::new().file(
            "file",
            "a.bin",
            "not a mime",
            b"x".to_vec(),
        )),
        InvalidRequest::InvalidContentType
    )]
    #[tokio::test]
    async fn fails_before_limiter(
        #[case] request: GatewayRequest,
        #[case] expected: InvalidRequest,
    ) {
        let server = ok_server().await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(request).await;
        assert_eq!(failure, GatewayFailure::InvalidRequest(expected));
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(received(&server).await.is_empty());
    }
}

mod sensitive_header {
    use super::*;

    async fn assert_refused_before_limiter(request: GatewayRequest) {
        let server = ok_server().await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness.fail(request).await;
        assert_eq!(
            failure,
            GatewayFailure::InvalidRequest(InvalidRequest::SensitiveHeader)
        );
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(received(&server).await.is_empty());
    }

    #[rstest]
    #[case::authorization("Authorization")]
    #[case::authorization_lower("authorization")]
    #[case::proxy_authorization("Proxy-Authorization")]
    #[case::proxy_authorization_lower("proxy-authorization")]
    #[case::cookie("Cookie")]
    #[case::cookie_upper("COOKIE")]
    #[tokio::test]
    async fn refuses_plain_header(#[case] name: &str) {
        assert_refused_before_limiter(GatewayRequest::get("users").header(name, "secret")).await;
    }

    #[rstest]
    #[case::authorization("Authorization")]
    #[case::authorization_upper("AUTHORIZATION")]
    #[case::authorization_lower("authorization")]
    #[case::proxy_authorization("Proxy-Authorization")]
    #[case::proxy_authorization_upper("PROXY-AUTHORIZATION")]
    #[case::proxy_authorization_lower("proxy-authorization")]
    #[tokio::test]
    async fn refuses_api_key_header(#[case] name: &str) {
        assert_refused_before_limiter(
            GatewayRequest::get("users").api_key(name, Secret::new("secret")),
        )
        .await;
    }
}

mod limiter {
    use super::*;

    #[rstest]
    #[case::default_weight(GatewayRequest::get("a"), vec![1])]
    #[case::explicit_weight(GatewayRequest::get("a").weight(7), vec![7])]
    #[tokio::test]
    async fn receives_request_weight(#[case] request: GatewayRequest, #[case] expected: Vec<u32>) {
        let server = ok_server().await;
        let harness = Harness::new(&server.uri(), platform());
        harness.ok(request).await;
        assert_eq!(harness.limiter.acquired_weights(), expected);
    }

    #[rstest]
    #[case::exhausted(RecordingRateLimiter::exhausted())]
    #[case::failing(RecordingRateLimiter::failing())]
    #[tokio::test]
    async fn refusal_fails_with_budget_exhausted(#[case] limiter: RecordingRateLimiter) {
        let server = ok_server().await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let failure = harness.fail(GatewayRequest::get("a")).await;
        assert_eq!(
            failure,
            GatewayFailure::BudgetExhausted { retry_after: None }
        );
        assert!(received(&server).await.is_empty());
    }

    #[tokio::test]
    async fn no_wait_reports_exact_throttle_wait() {
        let server = ok_server().await;
        let wait = Duration::from_millis(42_137);
        let limiter =
            RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled { wait_for: wait }));
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let started = tokio::time::Instant::now();

        let failure = harness
            .fail(GatewayRequest::get("a").without_limiter_wait())
            .await;

        assert_eq!(
            failure,
            GatewayFailure::BudgetExhausted {
                retry_after: Some(wait)
            }
        );
        assert!(started.elapsed() < wait);
        assert_eq!(harness.limiter.acquire_count(), 1);
        assert!(received(&server).await.is_empty());
    }

    #[rstest]
    #[case::exhausted(RecordingRateLimiter::exhausted())]
    #[case::failing(RecordingRateLimiter::failing())]
    #[tokio::test]
    async fn no_wait_reports_no_hint(#[case] limiter: RecordingRateLimiter) {
        let server = ok_server().await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let failure = harness
            .fail(GatewayRequest::get("a").without_limiter_wait())
            .await;
        assert_eq!(
            failure,
            GatewayFailure::BudgetExhausted { retry_after: None }
        );
        assert!(received(&server).await.is_empty());
    }

    #[tokio::test]
    async fn no_wait_sends_once_granted_again() {
        let server = ok_server().await;
        let limiter =
            RecordingRateLimiter::granting().with_script([Ok(RateLimitOutcome::Throttled {
                wait_for: Duration::from_secs(60),
            })]);
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);

        let throttled = harness
            .gateway
            .send(GatewayRequest::get("a").without_limiter_wait())
            .await;
        let granted = harness
            .gateway
            .send(GatewayRequest::get("a").without_limiter_wait())
            .await;

        assert!(
            matches!(
                throttled,
                Err(GatewayFailure::BudgetExhausted {
                    retry_after: Some(_)
                })
            ),
            "{throttled:?}"
        );
        assert!(granted.is_ok(), "{granted:?}");
        assert_eq!(received(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn waiting_request_sends_after_throttle() {
        let server = ok_server().await;
        let wait = Duration::from_millis(20);
        let limiter = RecordingRateLimiter::granting()
            .with_script([Ok(RateLimitOutcome::Throttled { wait_for: wait })]);
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let started = tokio::time::Instant::now();

        harness.ok(GatewayRequest::get("a")).await;

        assert!(started.elapsed() >= wait);
        assert_eq!(harness.limiter.acquire_count(), 2);
        assert_eq!(received(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn waiting_request_fails_without_hint_when_throttle_persists() {
        let server = ok_server().await;
        let limiter = RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled {
            wait_for: Duration::from_secs(1),
        }));
        let profile = platform().with_timings(GatewayTimings {
            max_throttle_wait: Duration::from_millis(5),
            ..GatewayTimings::DEFAULT
        });
        let harness = Harness::with_limiter(&server.uri(), profile, limiter);

        let failure = harness.fail(GatewayRequest::get("a")).await;

        assert_eq!(
            failure,
            GatewayFailure::BudgetExhausted { retry_after: None }
        );
        assert!(harness.limiter.acquire_count() > 1);
        assert!(received(&server).await.is_empty());
    }
}

mod user_directed {
    use super::*;

    #[tokio::test]
    async fn absolute_url_drops_fragment() {
        let server = ok_server().await;
        let harness = Harness::new(&server.uri(), GatewayProfile::user_directed(true));
        let response = harness
            .ok(GatewayRequest::absolute(
                Method::Get,
                format!("{}/hook/path#section", server.uri()),
            ))
            .await;
        assert_eq!(response.status(), 200);
        let seen = received(&server).await;
        assert_eq!(seen[0].url.path(), "/hook/path");
    }

    #[rstest]
    #[case::ftp_scheme(|authority: &str| format!("ftp://{authority}/x"), InvalidRequest::UnsupportedScheme)]
    #[case::file_scheme(|_: &str| "file:///etc/passwd".to_owned(), InvalidRequest::MalformedUrl)]
    #[case::user_password(
        |authority: &str| format!("http://user:pw@{authority}/x"),
        InvalidRequest::EmbeddedCredentials
    )]
    #[case::user_only(
        |authority: &str| format!("http://user@{authority}/x"),
        InvalidRequest::EmbeddedCredentials
    )]
    #[case::garbage(|_: &str| "not a url".to_owned(), InvalidRequest::MalformedUrl)]
    #[tokio::test]
    async fn absolute_url_refused_before_limiter(
        #[case] raw: fn(&str) -> String,
        #[case] expected: InvalidRequest,
    ) {
        let server = ok_server().await;
        let harness = Harness::new(&server.uri(), GatewayProfile::user_directed(true));
        let failure = harness
            .fail(GatewayRequest::absolute(
                Method::Get,
                raw(&server.address().to_string()),
            ))
            .await;
        assert_eq!(failure, GatewayFailure::InvalidRequest(expected));
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(received(&server).await.is_empty());
    }

    #[rstest]
    #[case::private_v4("http://10.0.0.1/x")]
    #[case::private_https("https://192.168.1.1/x")]
    #[case::loopback_v6("http://[::1]:80/x")]
    #[tokio::test]
    async fn guarded_refuses_private_literal_before_limiter(#[case] raw: &str) {
        let harness = Harness::new("https://example.invalid", guarded());
        let failure = harness
            .fail(GatewayRequest::absolute(Method::Get, raw))
            .await;
        assert_eq!(
            failure,
            GatewayFailure::AddressRefused(HostRejection::PrivateOrSpecial)
        );
        assert_eq!(harness.limiter.acquire_count(), 0);
    }
}

mod resolve_path {
    use super::*;

    #[rstest]
    #[case::plain("https://api.example.com", "v1/x", "api.example.com", "/v1/x")]
    #[case::default_port("https://api.example.com:443", "/v1/x", "api.example.com", "/v1/x")]
    #[case::upper_host("https://API.Example.com", "/v1/x", "api.example.com", "/v1/x")]
    #[case::custom_port_base_path(
        "https://api.example.com:8443/base/",
        "/v1/x",
        "api.example.com:8443",
        "/base/v1/x"
    )]
    #[case::http_default_port("http://127.0.0.1:80", "v1", "127.0.0.1", "/v1")]
    #[case::http_custom_port("http://127.0.0.1:9000", "v1", "127.0.0.1:9000", "/v1")]
    #[case::ipv6("http://[::1]:9000", "v1", "[::1]:9000", "/v1")]
    #[case::spaces(
        "https://api.example.com/a b",
        "c d",
        "api.example.com",
        "/a%20b/c%20d"
    )]
    #[case::empty_path("https://api.example.com", "", "api.example.com", "/")]
    fn reports_host_header_with_path(
        #[case] base: &str,
        #[case] path: &str,
        #[case] host: &str,
        #[case] resolved: &str,
    ) {
        let target = build(base, platform()).unwrap().resolve_path(path).unwrap();
        assert_eq!((target.host_header(), target.path()), (host, resolved));
    }

    #[rstest]
    #[case::query("v1?x=1")]
    #[case::fragment("v1#top")]
    #[case::bare_query("?")]
    #[case::bare_fragment("#")]
    fn refuses_query_or_fragment(#[case] path: &str) {
        let gateway = build("https://api.example.com", platform()).unwrap();
        assert_eq!(
            gateway.resolve_path(path),
            Err(GatewayFailure::InvalidRequest(InvalidRequest::QueryInPath))
        );
    }

    #[rstest]
    #[case::root_base("", "v1/voices")]
    #[case::prefixed_base("/prefix", "/v1/voices")]
    #[case::spaces("/a b", "c d")]
    #[tokio::test]
    async fn matches_wire_request(#[case] base_path: &str, #[case] path: &str) {
        let server = ok_server().await;
        let base = format!("{}{base_path}", server.uri());
        let harness = Harness::new(&base, platform());
        let target = build(&base, platform())
            .unwrap()
            .resolve_path(path)
            .unwrap();

        harness.ok(GatewayRequest::get(path)).await;

        let seen = received(&server).await;
        let host = seen[0]
            .headers
            .get("host")
            .and_then(|value| value.to_str().ok());
        assert_eq!(
            (host, seen[0].url.path()),
            (Some(target.host_header()), target.path())
        );
    }
}
