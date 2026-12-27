#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "test fixtures assert directly"
)]

use std::sync::Arc;
use std::time::Duration;

use crate::gateway_streaming_support::{
    Step, StubServer, UNLIMITED, sized_body, sized_head, stream,
};
use crate::gateway_support::{RecordingObserver, chunked_ok, platform, received, serve_raw_once};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    CallClass, FailureObserver, Gateway, GatewayFailure, GatewayProfile, GatewayRequest,
    GatewayTimings, HostRejection, InvalidRequest, Method, RedirectRefusal, ResolvedTarget,
    ThrottleHintFamily, TransportKind,
};
use rstest::rstest;
use wiremock::matchers::{any, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const BODY_CAP: u64 = 10;
const SHORT_BUDGET: Duration = Duration::from_millis(1);
const BODY_READ_BUDGET: Duration = Duration::from_millis(20);
const HANG_GUARD: Duration = Duration::from_secs(30);
const SHORT_CLASS_BUDGET: Duration = Duration::from_millis(200);

struct Directed {
    gateway: Gateway,
    limiter: Arc<RecordingRateLimiter>,
    observer: Arc<RecordingObserver>,
}

fn directed(allow_local: bool) -> Directed {
    let limiter = Arc::new(RecordingRateLimiter::granting());
    let observer = Arc::new(RecordingObserver::default());
    let gateway = Gateway::without_base(
        limiter.clone(),
        GatewayProfile::user_directed(allow_local),
        Some(observer.clone() as Arc<dyn FailureObserver>),
    )
    .unwrap();
    Directed {
        gateway,
        limiter,
        observer,
    }
}

fn trusted() -> GatewayProfile {
    GatewayProfile::absolute_https(
        CallClass::Media,
        ThrottleHintFamily::RetryAfter,
        Duration::from_secs(60),
    )
}

async fn answering(template: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(template)
        .mount(&server)
        .await;
    server
}

async fn redirect(server: &MockServer, from: &str, status: u16, location: &str) {
    Mock::given(path(from))
        .respond_with(ResponseTemplate::new(status).insert_header("Location", location))
        .mount(server)
        .await;
}

async fn land(server: &MockServer, at: &str) {
    Mock::given(path(at))
        .respond_with(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("landed"))
        .mount(server)
        .await;
}

fn get(url: String) -> GatewayRequest {
    GatewayRequest::absolute(Method::Get, url)
}

fn header_at(request: &wiremock::Request, name: &str) -> Option<String> {
    request
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn redirect_refusal(failure: &GatewayFailure) -> Option<RedirectRefusal> {
    match failure {
        GatewayFailure::Transport(transport) if transport.kind() == TransportKind::Redirect => {
            transport.redirect_refusal()
        }
        other => panic!("expected a redirect transport failure, got {other:?}"),
    }
}

mod guarded {
    use super::*;

    #[rstest]
    #[case::loopback_literal(|port: u16| format!("http://127.0.0.1:{port}/x"))]
    #[case::mapped_v4(|port: u16| format!("http://[::ffff:127.0.0.1]:{port}/x"))]
    #[case::nat64(|port: u16| format!("http://[64:ff9b::7f00:1]:{port}/x"))]
    #[case::localhost_name(|port: u16| format!("http://localhost:{port}/x"))]
    #[tokio::test]
    async fn refuses_private_first_hop(#[case] target: fn(u16) -> String) {
        let server = answering(ResponseTemplate::new(reqwest::StatusCode::OK)).await;

        let failure = directed(false)
            .gateway
            .send(get(target(server.address().port())))
            .await
            .unwrap_err();

        assert_eq!(
            failure,
            GatewayFailure::AddressRefused(HostRejection::PrivateOrSpecial)
        );
        assert!(received(&server).await.is_empty());
    }
}

mod local_allowed {
    use super::*;

    #[rstest]
    #[case::literal(|port: u16| format!("http://127.0.0.1:{port}/x"))]
    #[case::name(|port: u16| format!("http://localhost:{port}/x"))]
    #[tokio::test]
    async fn reaches_loopback_first_hop(#[case] target: fn(u16) -> String) {
        let server =
            answering(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("local"))
                .await;

        let response = directed(true)
            .gateway
            .send(get(target(server.address().port())))
            .await;

        assert_eq!(response.unwrap().body(), b"local");
    }

    #[tokio::test]
    async fn follows_redirect_to_loopback_name() {
        let server = MockServer::start().await;
        let port = server.address().port();
        redirect(
            &server,
            "/start",
            302,
            &format!("http://localhost:{port}/landing"),
        )
        .await;
        land(&server, "/landing").await;

        let response = directed(true)
            .gateway
            .send(get(format!("{}/start", server.uri())))
            .await
            .unwrap();

        assert_eq!(response.body(), b"landed");
    }
}

mod redirect_location {
    use super::*;

    #[rstest]
    #[case::ftp("ftp://127.0.0.1/file", RedirectRefusal::UnsupportedScheme)]
    #[case::mailto("mailto:someone@example.com", RedirectRefusal::UnsupportedScheme)]
    #[case::user_password("http://user:pw@127.0.0.1/x", RedirectRefusal::EmbeddedCredentials)]
    #[case::user_only("http://user@127.0.0.1/x", RedirectRefusal::EmbeddedCredentials)]
    #[case::malformed("http://[::1", RedirectRefusal::MalformedTarget)]
    #[tokio::test]
    async fn refused_with_typed_reason_without_following(
        #[case] location: &str,
        #[case] expected: RedirectRefusal,
    ) {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, location).await;

        let failure = directed(true)
            .gateway
            .send(get(format!("{}/start", server.uri())))
            .await
            .unwrap_err();

        assert_eq!(redirect_refusal(&failure), Some(expected));
        assert_eq!(received(&server).await.len(), 1);
    }

    #[tokio::test]
    async fn loop_refused_as_too_many_hops() {
        let server = MockServer::start().await;
        redirect(&server, "/loop", 302, "/loop").await;

        let failure = directed(true)
            .gateway
            .send(get(format!("{}/loop", server.uri())))
            .await
            .unwrap_err();

        assert_eq!(
            redirect_refusal(&failure),
            Some(RedirectRefusal::TooManyHops)
        );
    }
}

mod any_status_as_data {
    use super::*;

    #[rstest]
    #[case::multiple_choices(300)]
    #[case::not_modified(304)]
    #[case::use_proxy(305)]
    #[tokio::test]
    async fn returns_non_redirect_3xx_unfollowed(#[case] status: u16) {
        let server = MockServer::start().await;
        redirect(&server, "/start", status, "/landing").await;
        land(&server, "/landing").await;

        let response = directed(true)
            .gateway
            .send(get(format!("{}/start", server.uri())).any_status_as_data())
            .await
            .unwrap();

        assert_eq!(response.status(), status);
        assert_eq!(received(&server).await.len(), 1);
    }

    #[rstest]
    #[case::not_found(
        ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND).set_body_string("missing"),
        true,
        404,
        "missing"
    )]
    #[case::server_error(
        ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR).set_body_string("boom"),
        true,
        500,
        "boom"
    )]
    #[case::too_many_requests(
        ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
            .insert_header("Retry-After", "30")
            .set_body_string("slow down"),
        true,
        429,
        "slow down"
    )]
    #[case::unavailable(
        ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
            .insert_header("Retry-After", "30")
            .set_body_string("maintenance"),
        true,
        503,
        "maintenance"
    )]
    #[case::unfollowed_redirect(
        ResponseTemplate::new(reqwest::StatusCode::FOUND)
            .insert_header("Location", "/elsewhere")
            .set_body_string("moved"),
        false,
        302,
        "moved"
    )]
    #[tokio::test]
    async fn returns_final_status_with_body_without_feedback(
        #[case] template: ResponseTemplate,
        #[case] follow: bool,
        #[case] status: u16,
        #[case] body: &str,
    ) {
        let server = answering(template).await;
        let directed = directed(true);

        let response = directed
            .gateway
            .send(
                get(format!("{}/x", server.uri()))
                    .any_status_as_data()
                    .follow_redirects(follow),
            )
            .await
            .unwrap();

        assert_eq!(
            (response.status(), response.body()),
            (status, body.as_bytes())
        );
        assert!(directed.observer.seen().is_empty());
        assert!(directed.limiter.observed_throttles().is_empty());
    }

    #[tokio::test]
    async fn streams_error_body_into_sink() {
        let server = answering(
            ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND).set_body_string("missing"),
        )
        .await;
        let directed = directed(true);

        let streamed = stream(
            &directed.gateway,
            get(format!("{}/x", server.uri())).any_status_as_data(),
            UNLIMITED,
        )
        .await;

        assert_eq!(
            (streamed.response().status(), streamed.sink.bytes()),
            (404, b"missing".to_vec())
        );
    }
}

mod truncate_body_at_cap {
    use super::*;

    #[rstest]
    #[case::under_cap(9, false)]
    #[case::at_cap(10, false)]
    #[case::one_over_cap(11, true)]
    #[case::far_over_cap(4096, true)]
    #[tokio::test]
    async fn keeps_first_cap_bytes_flagging_only_real_overflow(
        #[case] length: usize,
        #[case] truncated: bool,
    ) {
        let body = "x".repeat(length);
        let server =
            answering(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string(body)).await;

        let response = directed(true)
            .gateway
            .send(
                get(format!("{}/x", server.uri()))
                    .body_cap(BODY_CAP)
                    .truncate_body_at_cap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (response.truncated(), response.body().len()),
            (truncated, length.min(usize::try_from(BODY_CAP).unwrap()))
        );
    }

    #[tokio::test]
    async fn flags_chunked_body_past_cap() {
        let base = serve_raw_once(chunked_ok(&[b"123456".to_vec(), b"7890AB".to_vec()])).await;

        let response = directed(true)
            .gateway
            .send(
                get(format!("{base}/x"))
                    .body_cap(BODY_CAP)
                    .truncate_body_at_cap(),
            )
            .await
            .unwrap();

        assert_eq!(
            (response.body(), response.truncated()),
            (&b"1234567890"[..], true)
        );
    }
}

mod total_budget {
    use super::*;

    #[tokio::test]
    async fn times_out_unanswered_response() {
        let server = StubServer::serving(vec![Step::Hold]).await;

        let failure = tokio::time::timeout(
            HANG_GUARD,
            directed(true)
                .gateway
                .send(get(format!("{}/x", server.uri())).total_budget(SHORT_BUDGET)),
        )
        .await
        .expect("the total budget never fired")
        .unwrap_err();

        assert!(
            matches!(&failure, GatewayFailure::Transport(t) if t.kind() == TransportKind::Timeout),
            "{failure:?}"
        );
    }

    #[tokio::test]
    async fn outlasts_shorter_class_budget() {
        let mut steps = vec![Step::Wait(SHORT_CLASS_BUDGET * 2)];
        steps.extend(sized_body(&[b"late"]));
        let server = StubServer::serving(steps).await;
        let profile = GatewayProfile::user_directed(true).with_timings(GatewayTimings {
            interactive_total: SHORT_CLASS_BUDGET,
            ..GatewayTimings::DEFAULT
        });
        let gateway =
            Gateway::without_base(Arc::new(RecordingRateLimiter::granting()), profile, None)
                .unwrap();

        let response = gateway
            .send(get(format!("{}/x", server.uri())).total_budget(HANG_GUARD))
            .await
            .unwrap();

        assert_eq!(response.body(), b"late");
    }

    #[tokio::test]
    async fn bounds_body_read() {
        let server = StubServer::serving(vec![
            sized_head(10),
            Step::Send(b"half".to_vec()),
            Step::Hold,
        ])
        .await;

        let failure = directed(true)
            .gateway
            .send(
                get(format!("{}/x", server.uri()))
                    .total_budget(BODY_READ_BUDGET)
                    .truncate_body_at_cap(),
            )
            .await
            .unwrap_err();

        assert!(
            matches!(&failure, GatewayFailure::Transport(t) if t.kind() == TransportKind::Timeout),
            "{failure:?}"
        );
    }
}

mod user_headers {
    use super::*;

    #[tokio::test]
    async fn sends_credential_named_headers_in_any_case() {
        let server = answering(ResponseTemplate::new(reqwest::StatusCode::OK)).await;

        directed(true)
            .gateway
            .send(
                get(format!("{}/x", server.uri()))
                    .user_header("AUTHORIZATION", "Bearer user-token")
                    .user_header("Cookie", "sid=user-cookie")
                    .user_header("x-custom", "plain-value"),
            )
            .await
            .unwrap();

        let seen = &received(&server).await[0];
        assert_eq!(
            [
                header_at(seen, "authorization"),
                header_at(seen, "cookie"),
                header_at(seen, "x-custom"),
            ],
            [
                Some("Bearer user-token".to_owned()),
                Some("sid=user-cookie".to_owned()),
                Some("plain-value".to_owned()),
            ]
        );
    }

    #[tokio::test]
    async fn excerpt_masks_credential_values_whole_or_bare() {
        let echo =
            "whole=Bearer TOKEN-1 bare=TOKEN-1 cookie=sid=COOKIE-1 proxy=PROXY-1 plain=PLAIN-1";
        let server = answering(
            ResponseTemplate::new(reqwest::StatusCode::BAD_REQUEST).set_body_string(echo),
        )
        .await;

        let failure = directed(true)
            .gateway
            .send(
                get(format!("{}/x", server.uri()))
                    .user_header("Authorization", "Bearer TOKEN-1")
                    .user_header("COOKIE", "sid=COOKIE-1")
                    .user_header("proxy-authorization", "Basic PROXY-1")
                    .user_header("x-plain", "PLAIN-1"),
            )
            .await
            .unwrap_err();

        assert_eq!(
            failure.excerpt().unwrap().as_str(),
            "whole=*** bare=*** cookie=*** proxy=*** plain=PLAIN-1"
        );
    }

    #[rstest]
    #[case::credential("DEBUG-SECRET")]
    #[case::plain("DEBUG-PLAIN")]
    fn request_debug_omits_value(#[case] value: &str) {
        let request = get("https://example.com/x".to_owned())
            .user_header("Authorization", "Bearer DEBUG-SECRET")
            .user_header("x-plain", "DEBUG-PLAIN");

        let rendered = format!("{request:?}");

        assert!(!rendered.contains(value), "{rendered}");
    }

    async fn landed_headers(cross_origin: bool) -> wiremock::Request {
        let origin = MockServer::start().await;
        let other = MockServer::start().await;
        let landing = if cross_origin { &other } else { &origin };
        redirect(
            &origin,
            "/start",
            302,
            &format!("{}/landing", landing.uri()),
        )
        .await;
        land(landing, "/landing").await;

        directed(true)
            .gateway
            .send(
                get(format!("{}/start", origin.uri()))
                    .user_header("Authorization", "Bearer hop-token")
                    .user_header("cookie", "sid=hop-cookie")
                    .user_header("x-custom", "hop-plain"),
            )
            .await
            .unwrap();

        received(landing)
            .await
            .into_iter()
            .find(|request| request.url.path() == "/landing")
            .unwrap()
    }

    #[rstest]
    #[case::authorization("authorization")]
    #[case::cookie("cookie")]
    #[case::custom("x-custom")]
    #[tokio::test]
    async fn follow_same_origin_hop(#[case] name: &str) {
        let landed = landed_headers(false).await;
        assert!(header_at(&landed, name).is_some());
    }

    #[rstest]
    #[case::authorization("authorization")]
    #[case::cookie("cookie")]
    #[case::custom("x-custom")]
    #[tokio::test]
    async fn stripped_on_cross_origin_hop(#[case] name: &str) {
        let landed = landed_headers(true).await;
        assert!(header_at(&landed, name).is_none());
    }

    #[rstest]
    #[tokio::test]
    async fn refused_off_user_directed_before_limiter(
        #[values(platform(), trusted())] profile: GatewayProfile,
        #[values(false, true)] streaming: bool,
    ) {
        let server = answering(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
        let limiter = Arc::new(RecordingRateLimiter::granting());
        let gateway = Gateway::new(&server.uri(), limiter.clone(), profile, None).unwrap();
        let request = GatewayRequest::get("x").user_header("x-custom", "value");

        let failure = if streaming {
            stream(&gateway, request, UNLIMITED).await.failure()
        } else {
            gateway.send(request).await.unwrap_err()
        };

        assert_eq!(
            failure,
            GatewayFailure::InvalidRequest(InvalidRequest::UserHeaderNotAllowed)
        );
        assert_eq!(limiter.acquire_count(), 0);
        assert!(received(&server).await.is_empty());
    }
}

mod sensitive_header {
    use super::*;

    #[rstest]
    #[tokio::test]
    async fn refused_on_every_profile(
        #[values(platform(), trusted(), GatewayProfile::user_directed(true))]
        profile: GatewayProfile,
        #[values("Authorization", "proxy-authorization", "COOKIE")] name: &str,
    ) {
        let server = answering(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
        let gateway = Gateway::new(
            &server.uri(),
            Arc::new(RecordingRateLimiter::granting()),
            profile,
            None,
        )
        .unwrap();

        let failure = gateway
            .send(GatewayRequest::get("x").header(name, "secret"))
            .await
            .unwrap_err();

        assert_eq!(
            failure,
            GatewayFailure::InvalidRequest(InvalidRequest::SensitiveHeader)
        );
        assert!(received(&server).await.is_empty());
    }
}

mod resolved_target {
    use super::*;

    #[rstest]
    #[case::mixed_case_host("https://Example.COM:8443/a/b?q=1", ("https", "example.com", "/a/b"))]
    #[case::ipv6_port("http://[::1]:8080/", ("http", "[::1]", "/"))]
    #[case::ftp("ftp://files.example/x", ("ftp", "files.example", "/x"))]
    fn absolute_parses_scheme_host_path(#[case] raw: &str, #[case] expected: (&str, &str, &str)) {
        let target = ResolvedTarget::absolute(raw).unwrap();
        assert_eq!((target.scheme(), target.host(), target.path()), expected);
    }

    #[rstest]
    #[case::user_only("http://user@example.com/", InvalidRequest::EmbeddedCredentials)]
    #[case::user_password("https://user:pw@example.com/", InvalidRequest::EmbeddedCredentials)]
    #[case::not_url("not a url", InvalidRequest::MalformedUrl)]
    #[case::empty("", InvalidRequest::MalformedUrl)]
    fn absolute_rejects_unusable_url(#[case] raw: &str, #[case] expected: InvalidRequest) {
        assert_eq!(ResolvedTarget::absolute(raw).unwrap_err(), expected);
    }
}
