#![expect(clippy::panic, reason = "test fixtures assert directly")]

use std::time::Duration;

use crate::gateway_streaming_support::{
    MemorySink, SinkRefused, UNLIMITED, stream, transport_kind,
};
use crate::gateway_support::{Harness, platform, received};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    CallClass, ExpectedRefusal, FailureContext, GatewayFailure, GatewayRequest, InvalidRequest,
    Method, RateLimitOutcome, RequestBody, StreamFailure, TransportKind,
};
use forge_types::Secret;
use rstest::rstest;
use serde_json::json;
use wiremock::matchers::{any, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const MAX_REDIRECT_HOPS: usize = 10;
const MASK: &str = "***";

async fn serving(template: ResponseTemplate) -> MockServer {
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

async fn request_to(server: &MockServer, at: &str) -> wiremock::Request {
    received(server)
        .await
        .into_iter()
        .find(|request| request.url.path() == at)
        .unwrap_or_else(|| panic!("no request reached {at}"))
}

fn header<'a>(request: &'a wiremock::Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
}

mod refused_request {
    use super::*;

    #[rstest]
    #[case::query_in_path(|_: &str| GatewayRequest::get("asset?v=1"), InvalidRequest::QueryInPath)]
    #[case::absolute_url(
        |uri: &str| GatewayRequest::absolute(Method::Get, format!("{uri}/asset")),
        InvalidRequest::AbsoluteUrlNotAllowed
    )]
    #[case::invalid_header_name(
        |_: &str| GatewayRequest::get("asset").header("bad name", "v"),
        InvalidRequest::InvalidHeader
    )]
    #[case::invalid_bearer(
        |_: &str| GatewayRequest::get("asset").bearer(Secret::new("tok\nen")),
        InvalidRequest::InvalidHeader
    )]
    #[tokio::test]
    async fn fails_before_limiter_or_network(
        #[case] request: fn(&str) -> GatewayRequest,
        #[case] expected: InvalidRequest,
    ) {
        let server = serving(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
        let uri = server.uri();
        let harness = Harness::new(&uri, platform());
        let streamed = stream(&harness.gateway, request(&uri), UNLIMITED).await;
        assert_eq!(streamed.failure(), GatewayFailure::InvalidRequest(expected));
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(received(&server).await.is_empty());
    }
}

mod budget {
    use super::*;

    const WAIT: Duration = Duration::from_millis(42_137);

    #[rstest]
    #[case::exhausted(RecordingRateLimiter::exhausted(), GatewayRequest::get("asset"), None)]
    #[case::failing(RecordingRateLimiter::failing(), GatewayRequest::get("asset"), None)]
    #[case::throttled_without_wait(
        RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled { wait_for: WAIT })),
        GatewayRequest::get("asset").without_limiter_wait(),
        Some(WAIT)
    )]
    #[tokio::test]
    async fn refusing_limiter_fails_with_budget_exhausted_without_sending(
        #[case] limiter: RecordingRateLimiter,
        #[case] request: GatewayRequest,
        #[case] expected: Option<Duration>,
    ) {
        let server = serving(ResponseTemplate::new(reqwest::StatusCode::OK)).await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let started = tokio::time::Instant::now();
        let streamed = stream(&harness.gateway, request, UNLIMITED).await;
        assert_eq!(
            streamed.failure(),
            GatewayFailure::BudgetExhausted {
                retry_after: expected
            }
        );
        assert!(started.elapsed() < WAIT);
        assert!(received(&server).await.is_empty());
    }
}

mod redirect {
    use super::*;

    async fn chained(hops: usize) -> MockServer {
        let server = MockServer::start().await;
        for hop in 0..hops {
            redirect(&server, &format!("/h{hop}"), 302, &format!("/h{}", hop + 1)).await;
        }
        land(&server, &format!("/h{hops}")).await;
        server
    }

    #[rstest]
    #[case::moved_permanently(301)]
    #[case::found(302)]
    #[case::see_other(303)]
    #[tokio::test]
    async fn streams_bodyless_get_into_sink(#[case] status: u16) {
        let server = MockServer::start().await;
        redirect(&server, "/start", status, "/landing").await;
        land(&server, "/landing").await;
        let harness = Harness::new(&server.uri(), platform());
        let streamed = stream(
            &harness.gateway,
            GatewayRequest::post("start").body(RequestBody::json(&json!({"a": 1})).unwrap()),
            UNLIMITED,
        )
        .await;
        assert_eq!(streamed.sink.bytes(), b"landed");
        let landing = request_to(&server, "/landing").await;
        assert_eq!(
            (landing.method.as_str(), landing.body.is_empty()),
            ("GET", true)
        );
    }

    #[tokio::test]
    async fn follows_ten_hops() {
        let server = chained(MAX_REDIRECT_HOPS).await;
        let harness = Harness::new(&server.uri(), platform());
        let streamed = stream(&harness.gateway, GatewayRequest::get("h0"), UNLIMITED).await;
        assert_eq!(streamed.sink.bytes(), b"landed");
    }

    #[tokio::test]
    async fn refuses_eleventh_hop_with_empty_sink() {
        let server = chained(MAX_REDIRECT_HOPS + 1).await;
        let harness = Harness::new(&server.uri(), platform());
        let streamed = stream(&harness.gateway, GatewayRequest::get("h0"), UNLIMITED).await;
        assert_eq!(transport_kind(&streamed.failure()), TransportKind::Redirect);
        assert!(streamed.sink.bytes().is_empty());
    }

    #[rstest]
    #[case::plain_http("http://192.0.2.1/plain-http")]
    #[case::ftp_scheme("ftp://192.0.2.1/file")]
    #[tokio::test]
    async fn refuses_disallowed_location_without_following(#[case] location: &str) {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, location).await;
        let harness = Harness::new(&server.uri(), platform());
        let streamed = stream(&harness.gateway, GatewayRequest::get("start"), UNLIMITED).await;
        assert_eq!(transport_kind(&streamed.failure()), TransportKind::Redirect);
        assert_eq!(received(&server).await.len(), 1);
    }

    struct OriginChain {
        origin: MockServer,
        other: MockServer,
        sink: Vec<u8>,
    }

    async fn same_then_cross_origin_chain() -> OriginChain {
        let origin = MockServer::start().await;
        let other = MockServer::start().await;
        redirect(&origin, "/start", 302, "/same").await;
        redirect(&origin, "/same", 302, &format!("{}/away", other.uri())).await;
        land(&other, "/away").await;
        let harness = Harness::new(&origin.uri(), platform());
        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("start")
                .header("x-trace", "trace-1")
                .bearer(Secret::new("asset-token")),
            UNLIMITED,
        )
        .await;
        OriginChain {
            origin,
            other,
            sink: streamed.sink.bytes(),
        }
    }

    #[tokio::test]
    async fn lands_after_same_origin_then_cross_origin_hop() {
        assert_eq!(same_then_cross_origin_chain().await.sink, b"landed");
    }

    #[tokio::test]
    async fn same_origin_hop_keeps_headers() {
        let chain = same_then_cross_origin_chain().await;
        let same = request_to(&chain.origin, "/same").await;
        assert_eq!(
            (header(&same, "x-trace"), header(&same, "authorization")),
            (Some("trace-1"), Some("Bearer asset-token"))
        );
    }

    #[tokio::test]
    async fn cross_origin_hop_strips_headers() {
        let chain = same_then_cross_origin_chain().await;
        let away = request_to(&chain.other, "/away").await;
        assert_eq!(
            (header(&away, "x-trace"), header(&away, "authorization")),
            (None, None)
        );
    }

    #[tokio::test]
    async fn unfollowed_redirect_is_unexpected_status_with_empty_sink() {
        let server = MockServer::start().await;
        redirect(&server, "/start", 302, "/landing").await;
        land(&server, "/landing").await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("start").follow_redirects(false),
            UNLIMITED,
        )
        .await;

        assert!(
            matches!(
                streamed.failure(),
                GatewayFailure::UnexpectedStatus { status: 302, .. }
            ),
            "{:?}",
            streamed.failure()
        );
        assert!(streamed.sink.bytes().is_empty());
        assert_eq!(received(&server).await.len(), 1);
    }
}

mod error_status {
    use super::*;

    #[rstest]
    #[case::unauthorized(ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED).set_body_string("who are you"))]
    #[case::forbidden_with_rate_limit_text(
        ResponseTemplate::new(reqwest::StatusCode::FORBIDDEN).set_body_string("rate limit exceeded")
    )]
    #[case::not_found(ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND).set_body_string("no such asset"))]
    #[case::unprocessable(
        ResponseTemplate::new(reqwest::StatusCode::UNPROCESSABLE_ENTITY).set_body_string("bad input")
    )]
    #[case::internal_error(
        ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR).set_body_string("server exploded")
    )]
    #[case::not_modified(ResponseTemplate::new(reqwest::StatusCode::NOT_MODIFIED))]
    #[case::throttled_with_retry_after(
        ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS)
            .insert_header("Retry-After", "12")
            .set_body_string("slow down")
    )]
    #[case::throttled_without_hint(
        ResponseTemplate::new(reqwest::StatusCode::TOO_MANY_REQUESTS).set_body_string("slow down")
    )]
    #[case::unavailable_with_retry_after(
        ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE)
            .insert_header("Retry-After", "7")
            .set_body_string("maintenance")
    )]
    #[case::unavailable_without_hint(
        ResponseTemplate::new(reqwest::StatusCode::SERVICE_UNAVAILABLE).set_body_string("maintenance")
    )]
    #[tokio::test]
    async fn classifies_like_buffered_send(#[case] template: ResponseTemplate) {
        let server = serving(template).await;
        let buffered = Harness::new(&server.uri(), platform());
        let streaming = Harness::new(&server.uri(), platform());

        let expected = buffered.fail(GatewayRequest::get("asset")).await;
        let streamed = stream(&streaming.gateway, GatewayRequest::get("asset"), UNLIMITED).await;

        assert_eq!(streamed.failure(), expected);
        assert_eq!(
            streaming.limiter.observed_throttles(),
            buffered.limiter.observed_throttles()
        );
        assert!(streamed.sink.bytes().is_empty());
    }

    #[tokio::test]
    async fn excerpt_masks_credential_with_extra_masked_secrets() {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::UNAUTHORIZED)
                .set_body_string("token asset-token rejected; key signed-key"),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("asset")
                .bearer(Secret::new("asset-token"))
                .mask(Secret::new("signed-key")),
            UNLIMITED,
        )
        .await;

        let failure = streamed.failure();
        assert_eq!(
            failure.excerpt().unwrap().as_str(),
            format!("token {MASK} rejected; key {MASK}")
        );
    }

    #[tokio::test]
    async fn excerpt_is_read_under_own_cap_instead_of_caller_cap() {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::INTERNAL_SERVER_ERROR)
                .set_body_string("server exploded"),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());

        let streamed = stream(&harness.gateway, GatewayRequest::get("asset"), 1).await;

        let failure = streamed.failure();
        assert!(
            matches!(failure, GatewayFailure::ServerError { status: 500, .. }),
            "{failure:?}"
        );
        assert_eq!(failure.excerpt().unwrap().as_str(), "server exploded");
    }
}

mod observer {
    use super::*;

    #[rstest]
    #[case::not_found(
        ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND),
        RecordingRateLimiter::granting(),
        UNLIMITED,
        GatewayFailure::NotFound { excerpt: Default::default() }
    )]
    #[case::oversized_body(
        ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("0123456789"),
        RecordingRateLimiter::granting(),
        9,
        GatewayFailure::ResponseTooLarge { cap: 9 }
    )]
    #[case::exhausted_budget(
        ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND),
        RecordingRateLimiter::exhausted(),
        UNLIMITED,
        GatewayFailure::BudgetExhausted { retry_after: None }
    )]
    #[tokio::test]
    async fn sees_failure_with_request_context(
        #[case] template: ResponseTemplate,
        #[case] limiter: RecordingRateLimiter,
        #[case] cap: u64,
        #[case] expected: GatewayFailure,
    ) {
        let server = serving(template).await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let request = GatewayRequest::get("asset")
            .class(CallClass::Media)
            .label("asset download");

        let streamed = stream(&harness.gateway, request, cap).await;

        assert_eq!(streamed.failure(), expected);
        assert_eq!(
            harness.observer.seen(),
            vec![(
                expected,
                FailureContext {
                    method: Method::Get,
                    class: CallClass::Media,
                    label: Some("asset download"),
                }
            )]
        );
    }

    #[tokio::test]
    async fn context_falls_back_to_profile_default_class() {
        let server = serving(ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND)).await;
        let harness = Harness::new(&server.uri(), platform());

        stream(&harness.gateway, GatewayRequest::get("asset"), UNLIMITED).await;

        let seen = harness.observer.seen();
        assert_eq!(
            seen.iter()
                .map(|(_, context)| context.class)
                .collect::<Vec<_>>(),
            vec![CallClass::Interactive]
        );
    }

    #[rstest]
    #[case::status_only(ExpectedRefusal::status(404), 0)]
    #[case::marker_in_other_case(ExpectedRefusal::status_with_excerpt(404, "RELEASE"), 0)]
    #[case::mismatched_marker(ExpectedRefusal::status_with_excerpt(404, "asset"), 1)]
    #[case::other_status(ExpectedRefusal::status(500), 1)]
    #[tokio::test]
    async fn sees_failure_unless_expected_refusal_matches(
        #[case] refusal: ExpectedRefusal,
        #[case] observed: usize,
    ) {
        let server = serving(
            ResponseTemplate::new(reqwest::StatusCode::NOT_FOUND)
                .set_body_string("no such release"),
        )
        .await;
        let harness = Harness::new(&server.uri(), platform());
        let streamed = stream(
            &harness.gateway,
            GatewayRequest::get("asset").expect_refusal(refusal),
            UNLIMITED,
        )
        .await;
        assert!(
            matches!(streamed.failure(), GatewayFailure::NotFound { .. }),
            "{:?}",
            streamed.failure()
        );
        assert_eq!(harness.observer.seen().len(), observed);
    }
}

mod sink_rejection {
    use super::*;

    #[tokio::test]
    async fn returns_sink_failure_without_observer() {
        let server =
            serving(ResponseTemplate::new(reqwest::StatusCode::OK).set_body_string("payload"))
                .await;
        let harness = Harness::new(&server.uri(), platform());
        let mut sink = MemorySink::refusing_chunk(0);

        let outcome = harness
            .gateway
            .send_streaming(
                GatewayRequest::get("asset"),
                UNLIMITED,
                &mut sink,
                |_| {},
                &tokio_util::sync::CancellationToken::new(),
            )
            .await;

        assert!(
            matches!(outcome, Err(StreamFailure::Sink(SinkRefused { chunk: 0 }))),
            "{outcome:?}"
        );
        assert!(harness.observer.seen().is_empty());
    }
}
