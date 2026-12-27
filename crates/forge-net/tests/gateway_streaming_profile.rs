#![expect(clippy::unwrap_used, reason = "test fixtures assert directly")]

use std::sync::Arc;
use std::time::Duration;

use crate::gateway_streaming_support::{
    StubServer, UNLIMITED, redirect_to, sized_body, stream, transport_kind,
};
use crate::gateway_support::{RecordingObserver, platform, received, refused_base};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    CallClass, FailureObserver, Gateway, GatewayBuildError, GatewayFailure, GatewayProfile,
    GatewayRequest, InvalidRequest, Method, ThrottleHintFamily, TransportKind,
};
use forge_types::Secret;
use rstest::rstest;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const UNROUTABLE_HTTP: &str = "http://192.0.2.1/release/asset.bin";
const UNSPECIFIED_HOST: &str = "0.0.0.0";
const LOOPBACK_HOST: &str = "127.0.0.1";

fn refusing_off_loopback(scheme: &str) -> String {
    let refused = refused_base().replacen(LOOPBACK_HOST, UNSPECIFIED_HOST, 1);
    let authority = refused.trim_start_matches("http://");
    format!("{scheme}://{authority}/release/asset.bin")
}

fn trusted() -> GatewayProfile {
    GatewayProfile::absolute_https(
        CallClass::Media,
        ThrottleHintFamily::RetryAfter,
        Duration::from_secs(60),
    )
}

struct BaseLess {
    gateway: Gateway,
    limiter: Arc<RecordingRateLimiter>,
    observer: Arc<RecordingObserver>,
}

fn base_less(profile: GatewayProfile) -> BaseLess {
    let limiter = Arc::new(RecordingRateLimiter::granting());
    let observer = Arc::new(RecordingObserver::default());
    let gateway = Gateway::without_base(
        limiter.clone(),
        profile,
        Some(observer.clone() as Arc<dyn FailureObserver>),
    )
    .unwrap();
    BaseLess {
        gateway,
        limiter,
        observer,
    }
}

async fn ok_server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("asset"))
        .mount(&server)
        .await;
    server
}

#[derive(Clone, Copy)]
enum SendPath {
    Buffered,
    Streamed,
}

async fn failure_on(gateway: &Gateway, path: SendPath, request: GatewayRequest) -> GatewayFailure {
    match path {
        SendPath::Buffered => gateway.send(request).await.unwrap_err(),
        SendPath::Streamed => stream(gateway, request, UNLIMITED).await.failure(),
    }
}

#[derive(Clone, Copy)]
enum Credential {
    Bearer,
    ApiKey,
    Authorization,
}

fn with_credential(request: GatewayRequest, credential: Credential) -> GatewayRequest {
    match credential {
        Credential::Bearer => request.bearer(Secret::new("t")),
        Credential::ApiKey => request.api_key("x-api-key", Secret::new("k")),
        Credential::Authorization => request.authorization("token", Secret::new("t")),
    }
}

async fn redirected_from_start(location: &str) -> crate::gateway_streaming_support::Streamed {
    let start = StubServer::serving(redirect_to(location)).await;
    let trusted = base_less(trusted());
    stream(
        &trusted.gateway,
        GatewayRequest::absolute(Method::Get, format!("{}/latest", start.uri())),
        UNLIMITED,
    )
    .await
}

mod trusted_absolute {
    use super::*;

    #[tokio::test]
    async fn sends_https_to_non_loopback_host() {
        let trusted = base_less(trusted());

        let streamed = stream(
            &trusted.gateway,
            GatewayRequest::absolute(Method::Get, refusing_off_loopback("https")),
            UNLIMITED,
        )
        .await;

        let failure = streamed.failure();
        assert!(
            matches!(failure, GatewayFailure::Transport(_)),
            "{failure:?}"
        );
        assert_eq!(trusted.limiter.acquire_count(), 1);
    }

    #[rstest]
    #[case::ip_literal("127.0.0.1")]
    #[case::localhost_name("localhost")]
    #[tokio::test]
    async fn accepts_plain_http_on_loopback_host(#[case] host: &str) {
        let server = ok_server().await;
        let port = server.address().port();
        let trusted = base_less(trusted());
        let streamed = stream(
            &trusted.gateway,
            GatewayRequest::absolute(Method::Get, format!("http://{host}:{port}/asset")),
            UNLIMITED,
        )
        .await;
        assert_eq!(streamed.sink.bytes(), b"asset");
    }

    #[rstest]
    #[case::plain_http(UNROUTABLE_HTTP)]
    #[case::ftp_scheme("ftp://192.0.2.1/asset.bin")]
    #[tokio::test]
    async fn refuses_scheme_off_loopback_before_limiter(#[case] target: &str) {
        let trusted = base_less(trusted());
        let streamed = stream(
            &trusted.gateway,
            GatewayRequest::absolute(Method::Get, target),
            UNLIMITED,
        )
        .await;
        assert_eq!(
            streamed.failure(),
            GatewayFailure::InvalidRequest(InvalidRequest::UnsupportedScheme)
        );
        assert_eq!(trusted.limiter.acquire_count(), 0);
    }

    #[tokio::test]
    async fn refuses_redirect_to_plain_http_off_loopback() {
        let streamed = redirected_from_start(UNROUTABLE_HTTP).await;
        assert_eq!(transport_kind(&streamed.failure()), TransportKind::Redirect);
    }

    #[tokio::test]
    async fn follows_redirect_to_https_off_loopback() {
        let streamed = redirected_from_start(&refusing_off_loopback("https")).await;
        assert_ne!(transport_kind(&streamed.failure()), TransportKind::Redirect);
    }

    #[tokio::test]
    async fn follows_redirect_to_plain_http_on_loopback() {
        let landing = StubServer::serving(sized_body(&[b"asset"])).await;
        let streamed = redirected_from_start(&format!("{}/asset", landing.uri())).await;
        assert_eq!(streamed.sink.bytes(), b"asset");
    }

    #[rstest]
    #[case::path_target(|_: &str| GatewayRequest::get("by-path"), "/by-path")]
    #[case::absolute_target(
        |uri: &str| GatewayRequest::absolute(Method::Get, format!("{uri}/by-url")),
        "/by-url"
    )]
    #[tokio::test]
    async fn with_base_serves_target(
        #[case] request: fn(&str) -> GatewayRequest,
        #[case] expected_path: &str,
    ) {
        let server = ok_server().await;
        let gateway = Gateway::new(
            &server.uri(),
            Arc::new(RecordingRateLimiter::granting()),
            trusted(),
            None,
        )
        .unwrap();
        let streamed = stream(&gateway, request(&server.uri()), UNLIMITED).await;
        assert_eq!(streamed.sink.bytes(), b"asset");
        let paths: Vec<String> = received(&server)
            .await
            .iter()
            .map(|request| request.url.path().to_owned())
            .collect();
        assert_eq!(paths, vec![expected_path.to_owned()]);
    }
}

mod non_platform_profile {
    use super::*;

    #[rstest]
    #[tokio::test]
    async fn refuses_credential_before_limiter(
        #[values(trusted(), GatewayProfile::user_directed(true))] profile: GatewayProfile,
        #[values(SendPath::Buffered, SendPath::Streamed)] path: SendPath,
        #[values(Credential::Bearer, Credential::ApiKey, Credential::Authorization)]
        credential: Credential,
    ) {
        let server = ok_server().await;
        let target = format!("{}/asset", server.uri());
        let gateway = base_less(profile);
        let request = with_credential(GatewayRequest::absolute(Method::Get, target), credential);
        let failure = failure_on(&gateway.gateway, path, request).await;
        assert_eq!(
            failure,
            GatewayFailure::InvalidRequest(InvalidRequest::CredentialNotAllowed)
        );
        assert_eq!(gateway.limiter.acquire_count(), 0);
        assert_eq!(gateway.observer.seen().len(), 1);
        assert!(received(&server).await.is_empty());
    }
}

mod base_less_gateway {
    use super::*;

    #[test]
    fn build_refuses_platform_profile() {
        let built =
            Gateway::without_base(Arc::new(RecordingRateLimiter::granting()), platform(), None);
        assert_eq!(built.err(), Some(GatewayBuildError::BaseRequired));
    }

    #[rstest]
    #[case::user_directed_guarded(GatewayProfile::user_directed(false))]
    #[case::user_directed_local(GatewayProfile::user_directed(true))]
    #[case::trusted_absolute(trusted())]
    fn builds_for_absolute_capable_profile(#[case] profile: GatewayProfile) {
        let built =
            Gateway::without_base(Arc::new(RecordingRateLimiter::granting()), profile, None);
        assert!(built.is_ok());
    }

    #[rstest]
    #[tokio::test]
    async fn refuses_path_target_before_limiter(
        #[values(trusted(), GatewayProfile::user_directed(true))] profile: GatewayProfile,
        #[values(SendPath::Buffered, SendPath::Streamed)] path: SendPath,
    ) {
        let gateway = base_less(profile);
        let failure = failure_on(&gateway.gateway, path, GatewayRequest::get("asset")).await;
        assert_eq!(
            failure,
            GatewayFailure::InvalidRequest(InvalidRequest::PathWithoutBase)
        );
        assert_eq!(gateway.limiter.acquire_count(), 0);
    }

    #[test]
    fn resolve_path_fails_with_path_without_base() {
        let gateway = base_less(trusted());
        assert_eq!(
            gateway.gateway.resolve_path("asset").unwrap_err(),
            GatewayFailure::InvalidRequest(InvalidRequest::PathWithoutBase)
        );
    }
}

mod user_directed {
    use super::*;

    #[tokio::test]
    async fn sends_plain_http_to_non_loopback_host() {
        let directed = base_less(GatewayProfile::user_directed(true));

        let failure = directed
            .gateway
            .send(GatewayRequest::absolute(
                Method::Post,
                refusing_off_loopback("http"),
            ))
            .await
            .unwrap_err();

        assert!(
            matches!(failure, GatewayFailure::Transport(_)),
            "{failure:?}"
        );
        assert_eq!(directed.limiter.acquire_count(), 1);
    }
}
