#![expect(clippy::panic, reason = "test fixtures assert directly")]

use std::time::Duration;

use crate::gateway_support::{
    Harness, accept_request_head, platform, received, refused_base, silent_listener,
};
use forge_net::test_support::RecordingRateLimiter;
use forge_net::{
    CallClass, FailureContext, GatewayFailure, GatewayProfile, GatewayRequest, GatewayTimings,
    Method, RateLimitOutcome, ThrottleHintFamily, TransportKind,
};
use rstest::rstest;
use tokio_util::sync::CancellationToken;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

const NEVER: Duration = Duration::from_secs(3600);
const SHORT_TOTAL_BUDGET: Duration = Duration::from_millis(200);
const HANG_GUARD: Duration = Duration::from_secs(30);

fn catalog_default() -> GatewayProfile {
    GatewayProfile::platform_api(
        CallClass::Catalog,
        ThrottleHintFamily::RetryAfter,
        Duration::from_secs(5),
    )
}

fn transport_kind(failure: &GatewayFailure) -> TransportKind {
    match failure {
        GatewayFailure::Transport(transport) => transport.kind(),
        other => panic!("expected a transport failure, got {other:?}"),
    }
}

fn cancelled_token() -> CancellationToken {
    let token = CancellationToken::new();
    token.cancel();
    token
}

async fn serving(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(status))
        .mount(&server)
        .await;
    server
}

enum Upstream {
    Status(u16),
    Refused,
}

async fn upstream_base(upstream: Upstream) -> (Option<MockServer>, String) {
    match upstream {
        Upstream::Status(status) => {
            let server = serving(status).await;
            let base = server.uri();
            (Some(server), base)
        }
        Upstream::Refused => (None, refused_base()),
    }
}

mod transport {
    use super::*;

    #[tokio::test]
    async fn unanswered_request_times_out_once_total_budget_elapses() {
        let (_listener, base) = silent_listener();
        let profile = platform().with_timings(GatewayTimings {
            interactive_total: SHORT_TOTAL_BUDGET,
            ..GatewayTimings::DEFAULT
        });
        let harness = Harness::new(&base, profile);
        let started = tokio::time::Instant::now();

        let failure = tokio::time::timeout(HANG_GUARD, harness.fail(GatewayRequest::get("slow")))
            .await
            .expect("the total budget never fired");

        assert_eq!(
            (
                transport_kind(&failure),
                started.elapsed() >= SHORT_TOTAL_BUDGET
            ),
            (TransportKind::Timeout, true)
        );
    }

    #[tokio::test]
    async fn refused_connection_cause_carries_os_refusal() {
        let harness = Harness::new(&refused_base(), platform());

        let failure = harness.fail(GatewayRequest::get("x")).await;

        let GatewayFailure::Transport(transport) = failure else {
            panic!("expected a transport failure, got {failure:?}");
        };
        assert!(
            transport.cause().to_lowercase().contains("refused"),
            "{}",
            transport.cause()
        );
    }

    #[tokio::test]
    async fn refused_connection_fails_with_connect_kind() {
        let harness = Harness::new(&refused_base(), platform());
        let failure = harness.fail(GatewayRequest::get("x")).await;
        assert_eq!(transport_kind(&failure), TransportKind::Connect);
    }
}

mod cancellation {
    use super::*;

    #[tokio::test]
    async fn pre_cancelled_request_reaches_neither_limiter_nor_observer_nor_server() {
        let server = serving(200).await;
        let harness = Harness::new(&server.uri(), platform());
        let failure = harness
            .fail(GatewayRequest::get("x").cancel_on(cancelled_token()))
            .await;
        assert_eq!(failure, GatewayFailure::Cancelled);
        assert_eq!(harness.limiter.acquire_count(), 0);
        assert!(harness.observer.seen().is_empty());
        assert!(received(&server).await.is_empty());
    }

    #[tokio::test]
    async fn pending_response_yields_cancelled_without_observer() {
        let (listener, base) = silent_listener();
        let harness = Harness::new(&base, platform());
        let token = CancellationToken::new();
        let gateway = harness.gateway.clone();
        let request = GatewayRequest::get("pending").cancel_on(token.clone());
        let send = tokio::spawn(async move { gateway.send(request).await });
        let connection = tokio::task::spawn_blocking(move || accept_request_head(&listener))
            .await
            .unwrap();
        token.cancel();
        let outcome = send.await.unwrap();
        assert_eq!(outcome.unwrap_err(), GatewayFailure::Cancelled);
        assert_eq!(harness.limiter.acquire_count(), 1);
        assert!(harness.observer.seen().is_empty());
        drop(connection);
    }

    #[tokio::test]
    async fn limiter_wait_yields_cancelled_without_sending() {
        let server = serving(200).await;
        let limiter =
            RecordingRateLimiter::answering(Ok(RateLimitOutcome::Throttled { wait_for: NEVER }));
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let token = CancellationToken::new();
        let gateway = harness.gateway.clone();
        let request = GatewayRequest::get("x").cancel_on(token.clone());
        let send = tokio::spawn(async move { gateway.send(request).await });
        while harness.limiter.acquire_count() == 0 {
            tokio::task::yield_now().await;
        }
        token.cancel();
        assert_eq!(send.await.unwrap().unwrap_err(), GatewayFailure::Cancelled);
        assert!(harness.observer.seen().is_empty());
        assert!(received(&server).await.is_empty());
    }
}

mod observer {
    use super::*;

    #[tokio::test]
    async fn stays_silent_on_success() {
        let server = serving(204).await;
        let harness = Harness::new(&server.uri(), platform());
        harness.ok(GatewayRequest::get("x").label("probe")).await;
        assert!(harness.observer.seen().is_empty());
    }

    #[rstest]
    #[case::unexpected_status_labelled_with_class(
        Upstream::Status(404),
        RecordingRateLimiter::granting(),
        GatewayRequest::post("x").class(CallClass::Media).label("tts.synthesize"),
        FailureContext { method: Method::Post, class: CallClass::Media, label: Some("tts.synthesize") },
    )]
    #[case::throttle_with_profile_default_class(
        Upstream::Status(429),
        RecordingRateLimiter::granting(),
        GatewayRequest::get("x"),
        FailureContext { method: Method::Get, class: CallClass::Catalog, label: None },
    )]
    #[case::invalid_request(
        Upstream::Status(404),
        RecordingRateLimiter::granting(),
        GatewayRequest::patch("x?bad").label("patch.bad"),
        FailureContext { method: Method::Patch, class: CallClass::Catalog, label: Some("patch.bad") },
    )]
    #[case::exhausted_budget(
        Upstream::Status(404),
        RecordingRateLimiter::exhausted(),
        GatewayRequest::delete("x").class(CallClass::OAuth),
        FailureContext { method: Method::Delete, class: CallClass::OAuth, label: None },
    )]
    #[case::refused_connection(
        Upstream::Refused,
        RecordingRateLimiter::granting(),
        GatewayRequest::put("x").label("upload"),
        FailureContext { method: Method::Put, class: CallClass::Catalog, label: Some("upload") },
    )]
    #[tokio::test]
    async fn sees_failure_once_with_request_context(
        #[case] upstream: Upstream,
        #[case] limiter: RecordingRateLimiter,
        #[case] request: GatewayRequest,
        #[case] context: FailureContext,
    ) {
        let (_server, base) = upstream_base(upstream).await;
        let harness = Harness::with_limiter(&base, catalog_default(), limiter);
        let failure = harness.fail(request).await;
        assert_eq!(harness.observer.seen(), vec![(failure, context)]);
    }
}

mod dispatched_calls {
    use super::*;

    #[rstest]
    #[case::answered(200, RecordingRateLimiter::granting(), GatewayRequest::get("x"), 1)]
    #[case::refused_upstream(500, RecordingRateLimiter::granting(), GatewayRequest::get("x"), 1)]
    #[case::refused_by_budget(200, RecordingRateLimiter::exhausted(), GatewayRequest::get("x"), 0)]
    #[case::cancelled_before_sending(
        200,
        RecordingRateLimiter::granting(),
        GatewayRequest::get("x").cancel_on(cancelled_token()),
        0
    )]
    #[tokio::test]
    async fn count_only_requests_past_budget(
        #[case] status: u16,
        #[case] limiter: RecordingRateLimiter,
        #[case] request: GatewayRequest,
        #[case] expected: u64,
    ) {
        let server = serving(status).await;
        let harness = Harness::with_limiter(&server.uri(), platform(), limiter);
        let sent = harness.gateway.send(request).await;
        drop(sent);

        assert_eq!(harness.gateway.dispatched_calls(), expected);
    }
}
